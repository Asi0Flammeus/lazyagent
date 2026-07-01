//! Agent discovery: scan `/proc` for agent processes, compute live CPU% (from
//! jiffies deltas over wall-clock, no blocking sleep), resident RAM, uptime and
//! the tmux pane each one lives in.

use crate::config::Config;
use crate::tmux;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Agent {
    pub pid: i32,
    pub tool: String,
    pub project: String,
    pub name: String,
    pub uptime: String,
    pub secs: u64,
    pub cpu: u16,
    pub ram_mb: u64,
    pub running: bool,
    /// Seconds since this pane last produced output (small while active).
    pub since_output: u64,
    pub target: Option<String>,
    /// Remote host label (ssh destination) — `None` for local agents.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub host: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Fleet {
    pub agents: Vec<Agent>,
    pub running: usize,
    pub cpu_pct: u32,
    pub ram_gb: f64,
}

impl Fleet {
    pub fn count(&self) -> usize {
        self.agents.len()
    }
    pub fn idle(&self) -> usize {
        self.agents.len() - self.running
    }

    /// Build a fleet from raw agents: oldest first (a stable mental ordering
    /// that doesn't jump around) and aggregate counters.
    pub fn from_agents(mut agents: Vec<Agent>) -> Fleet {
        agents.sort_by(|a, b| b.secs.cmp(&a.secs));
        let running = agents.iter().filter(|a| a.running).count();
        let cpu_pct = agents.iter().map(|a| a.cpu as u32).sum();
        let ram_gb =
            (agents.iter().map(|a| a.ram_mb).sum::<u64>() as f64 / 1024.0 * 10.0).round() / 10.0;
        Fleet {
            agents,
            running,
            cpu_pct,
            ram_gb,
        }
    }

    /// Fold another (remote) fleet into this one: append its agents, restore
    /// ordering, recompute the aggregates.
    pub fn absorb(&mut self, other: Fleet) {
        let mut agents = std::mem::take(&mut self.agents);
        agents.extend(other.agents);
        *self = Fleet::from_agents(agents);
    }
}

/// One raw process that matched a configured agent matcher.
struct Proc {
    pid: i32,
    ppid: i32,
    tool: String,
    jiffies: u64,
    starttime: u64,
    ram_mb: u64,
    project: String,
}

pub struct Detector {
    cfg: Config,
    clk_tck: f64,
    btime: u64,
    home: String,
    /// pid → (jiffies, sampled_at) for CPU-delta computation.
    prev: HashMap<i32, (u64, Instant)>,
}

impl Detector {
    pub fn new(cfg: Config) -> Self {
        Detector {
            cfg,
            clk_tck: read_clk_tck(),
            btime: read_btime(),
            home: std::env::var("HOME").unwrap_or_default(),
            prev: HashMap::new(),
        }
    }

    /// Record a CPU baseline without producing a snapshot, so the very first
    /// `scan()` already shows meaningful CPU%.
    pub fn prime(&mut self) {
        let now = Instant::now();
        for p in self.collect_procs() {
            self.prev.insert(p.pid, (p.jiffies, now));
        }
    }

    /// Full scan → a fresh fleet snapshot. Updates CPU baselines.
    pub fn scan(&mut self) -> Fleet {
        let now = Instant::now();
        let now_epoch = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);

        let procs = self.collect_procs();
        let agent_pids: HashSet<i32> = procs.iter().map(|p| p.pid).collect();
        let panes = tmux::pane_map();

        let mut agents = Vec::new();
        let mut alive = HashSet::new();
        for p in &procs {
            alive.insert(p.pid);
            // Drop forked workers whose parent is itself an agent.
            if agent_pids.contains(&p.ppid) {
                continue;
            }

            let cpu = match self.prev.get(&p.pid) {
                Some((prev_j, prev_t)) => {
                    let dt = now.duration_since(*prev_t).as_secs_f64();
                    if dt > 0.0 {
                        let dj = p.jiffies.saturating_sub(*prev_j) as f64;
                        ((dj / self.clk_tck / dt) * 100.0).round().max(0.0) as u16
                    } else {
                        0
                    }
                }
                None => 0,
            };

            let secs = self.uptime_secs(p.starttime, now_epoch);
            let (uptime, _) = fmt_uptime(secs);
            let (target, name, activity) = resolve_pane(p.pid, &panes);
            // "active" = the pane produced output recently (streaming tokens, an
            // animated spinner, tool output) or the process is CPU-bound. CPU
            // alone misses agents that are busy but I/O-bound on the model API.
            let active = match activity {
                Some(act) => {
                    now_epoch.saturating_sub(act) < self.cfg.active_secs || cpu >= self.cfg.run_cpu
                }
                None => cpu >= self.cfg.run_cpu,
            };
            let since_output = activity.map(|a| now_epoch.saturating_sub(a)).unwrap_or(0);

            agents.push(Agent {
                pid: p.pid,
                tool: p.tool.clone(),
                project: p.project.clone(),
                name: name.unwrap_or_else(|| p.project.clone()),
                uptime,
                secs,
                cpu,
                ram_mb: p.ram_mb,
                running: active,
                since_output,
                target,
                host: None,
            });
        }

        // Refresh baselines; forget processes that are gone.
        for p in &procs {
            self.prev.insert(p.pid, (p.jiffies, now));
        }
        self.prev.retain(|pid, _| alive.contains(pid));

        Fleet::from_agents(agents)
    }

    fn collect_procs(&self) -> Vec<Proc> {
        let mut out = Vec::new();
        let dir = match std::fs::read_dir("/proc") {
            Ok(d) => d,
            Err(_) => return out,
        };
        for entry in dir.flatten() {
            let name = entry.file_name();
            let pid: i32 = match name.to_str().and_then(|s| s.parse().ok()) {
                Some(p) => p,
                None => continue,
            };
            if let Some(p) = self.probe(pid) {
                out.push(p);
            }
        }
        out
    }

    /// Read one pid and classify it against the matchers.
    fn probe(&self, pid: i32) -> Option<Proc> {
        let comm = std::fs::read_to_string(format!("/proc/{pid}/comm")).ok()?;
        let comm = comm.trim_end();

        // Lazily read cmdline only when a matcher needs a substring test.
        let mut cmdline: Option<String> = None;
        let tool = self.cfg.matchers.iter().find_map(|m| {
            if m.comm != comm {
                return None;
            }
            match &m.contains {
                None => Some(m.tool.clone()),
                Some(needle) => {
                    let cl = cmdline.get_or_insert_with(|| read_cmdline(pid));
                    cl.contains(needle.as_str()).then(|| m.tool.clone())
                }
            }
        })?;

        let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
        let (ppid, jiffies, starttime) = parse_stat(&stat)?;
        let ram_mb = read_rss_mb(pid);
        let project = self.project_name(pid);

        Some(Proc {
            pid,
            ppid,
            tool,
            jiffies,
            starttime,
            ram_mb,
            project,
        })
    }

    fn project_name(&self, pid: i32) -> String {
        match std::fs::read_link(format!("/proc/{pid}/cwd")) {
            Ok(path) => {
                let s = path.to_string_lossy();
                if s == self.home {
                    "~".to_string()
                } else {
                    path.file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_else(|| "?".to_string())
                }
            }
            Err(_) => "?".to_string(),
        }
    }

    fn uptime_secs(&self, starttime: u64, now_epoch: u64) -> u64 {
        let start_epoch = self.btime + (starttime as f64 / self.clk_tck) as u64;
        now_epoch.saturating_sub(start_epoch)
    }
}

/// Climb the ppid chain (up to 8 hops) until we hit a pid that owns a tmux pane.
/// Returns (target, window name, last-activity epoch).
fn resolve_pane(
    pid: i32,
    panes: &HashMap<i32, crate::tmux::PaneInfo>,
) -> (Option<String>, Option<String>, Option<u64>) {
    let mut p = pid;
    for _ in 0..8 {
        if let Some(info) = panes.get(&p) {
            return (
                Some(info.target.clone()),
                Some(info.window.clone()),
                Some(info.activity),
            );
        }
        match read_ppid(p) {
            Some(pp) if pp > 1 => p = pp,
            _ => break,
        }
    }
    (None, None, None)
}

fn read_cmdline(pid: i32) -> String {
    std::fs::read(format!("/proc/{pid}/cmdline"))
        .map(|b| {
            b.split(|&c| c == 0)
                .map(|s| String::from_utf8_lossy(s).into_owned())
                .collect::<Vec<_>>()
                .join(" ")
        })
        .unwrap_or_default()
}

fn read_ppid(pid: i32) -> Option<i32> {
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    parse_stat(&stat).map(|(ppid, _, _)| ppid)
}

/// Resident set size in MiB, from `/proc/<pid>/status` (VmRSS, kB).
fn read_rss_mb(pid: i32) -> u64 {
    std::fs::read_to_string(format!("/proc/{pid}/status"))
        .ok()
        .and_then(|s| {
            s.lines().find_map(|l| {
                l.strip_prefix("VmRSS:")
                    .and_then(|r| r.split_whitespace().next())
                    .and_then(|kb| kb.parse::<u64>().ok())
                    .map(|kb| kb / 1024)
            })
        })
        .unwrap_or(0)
}

/// Extract (ppid, utime+stime, starttime) from a `/proc/<pid>/stat` line.
/// `comm` (field 2) is parenthesized and may contain spaces/parens, so we split
/// after the final ')'. Fields after it start at field 3 (state).
fn parse_stat(stat: &str) -> Option<(i32, u64, u64)> {
    let close = stat.rfind(')')?;
    let rest = &stat[close + 1..];
    let f: Vec<&str> = rest.split_whitespace().collect();
    // rest[0]=state(3), [1]=ppid(4), [11]=utime(14), [12]=stime(15), [19]=starttime(22)
    let ppid = f.get(1)?.parse().ok()?;
    let utime: u64 = f.get(11)?.parse().ok()?;
    let stime: u64 = f.get(12)?.parse().ok()?;
    let starttime: u64 = f.get(19)?.parse().ok()?;
    Some((ppid, utime + stime, starttime))
}

/// Compact uptime: "26m" / "4h12" / "2d3h". Returns (label, seconds).
fn fmt_uptime(secs: u64) -> (String, u64) {
    (human_dur(secs), secs)
}

/// Human-readable duration: "26m" / "4h12" / "2d3h".
pub fn human_dur(secs: u64) -> String {
    let d = secs / 86_400;
    let h = (secs % 86_400) / 3_600;
    let m = (secs % 3_600) / 60;
    if d > 0 {
        format!("{d}d{h}h")
    } else if h > 0 {
        format!("{h}h{m:02}")
    } else {
        format!("{m}m")
    }
}

fn read_clk_tck() -> f64 {
    // sysconf(_SC_CLK_TCK); 100 on every mainstream Linux. Avoid a libc dep.
    100.0
}

fn read_btime() -> u64 {
    std::fs::read_to_string("/proc/stat")
        .ok()
        .and_then(|s| {
            s.lines().find_map(|l| {
                l.strip_prefix("btime ")
                    .and_then(|v| v.trim().parse::<u64>().ok())
            })
        })
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::{fmt_uptime, parse_stat, Agent, Fleet};

    fn agent(pid: i32, secs: u64, cpu: u16, ram_mb: u64, running: bool) -> Agent {
        Agent {
            pid,
            tool: "omp".into(),
            project: "p".into(),
            name: "n".into(),
            uptime: String::new(),
            secs,
            cpu,
            ram_mb,
            running,
            since_output: 0,
            target: None,
            host: None,
        }
    }

    #[test]
    fn parse_stat_basic() {
        let line = "1234 (bash) S 1000 1 1 0 -1 4194560 100 0 0 0 12 5 0 0 20 0 3 0 987654 0";
        assert_eq!(parse_stat(line), Some((1000, 17, 987654)));
    }

    #[test]
    fn parse_stat_comm_with_spaces_and_parens() {
        // comm field may contain spaces and parens; we split after the final ')'.
        let line = "42 (my (weird) proc) R 7 1 1 0 -1 0 0 0 0 0 3 4 0 0 20 0 1 0 555 0";
        assert_eq!(parse_stat(line), Some((7, 7, 555)));
    }

    #[test]
    fn fmt_uptime_formats() {
        assert_eq!(fmt_uptime(1560).0, "26m");
        assert_eq!(fmt_uptime(15120).0, "4h12");
        assert_eq!(fmt_uptime(183_600).0, "2d3h"); // 2*86400 + 3*3600
        assert_eq!(fmt_uptime(0).0, "0m");
    }

    #[test]
    fn absorb_merges_remote_fleet_and_recomputes_totals() {
        let mut local = Fleet::from_agents(vec![agent(1, 100, 10, 512, true)]);
        let mut remote = Fleet::from_agents(vec![
            agent(1, 900, 5, 1024, false), // same pid as local — must coexist
            agent(2, 50, 90, 512, true),
        ]);
        for a in &mut remote.agents {
            a.host = Some("crqpt".into());
        }
        local.absorb(remote);

        assert_eq!(local.count(), 3);
        assert_eq!(local.running, 2);
        assert_eq!(local.cpu_pct, 105);
        assert_eq!(local.ram_gb, 2.0);
        // Oldest first across hosts.
        let secs: Vec<u64> = local.agents.iter().map(|a| a.secs).collect();
        assert_eq!(secs, vec![900, 100, 50]);
    }

    #[test]
    fn agent_json_roundtrip_keeps_host() {
        // What a remote `--json` emits must parse back on the client.
        let fleet = Fleet::from_agents(vec![agent(7, 60, 0, 100, false)]);
        let json = serde_json::to_string(&fleet).unwrap();
        assert!(!json.contains("host")); // None is skipped on the wire
        let parsed: Fleet = serde_json::from_str(&json).unwrap();
        assert_eq!(parsed.agents[0].pid, 7);
        assert_eq!(parsed.agents[0].host, None);
    }
}
