# lazyagent

A [lazygit](https://github.com/jesseduffield/lazygit)-style terminal UI to
monitor — and jump straight to — the AI coding agents running across your tmux
panes. Hit your prefix + `o` and a popup shows every agent, its live CPU/RAM,
uptime and a preview of what it's doing. Move with `j`/`k`, press `Enter`, and
tmux drops you on that agent's pane.

Built for people who run several agents at once (Claude Code, Pi, Oh-My-Pi, …)
and keep losing track of which pane is which.

![lazyagent — monitoring a fleet of AI coding agents across tmux panes, with a live pane preview and subscription-usage panel](docs/screenshot.png)

## Requirements

- **Linux.** Detection reads the `/proc` filesystem — `/proc/<pid>/stat` for
  CPU/uptime, `/proc/<pid>/status` (`VmRSS`) for RAM, `/proc/stat` for boot
  time. macOS and Windows are **not** supported.
- **tmux.** lazyagent lives inside tmux: it maps each agent to its
  `session:window.pane` via `tmux list-panes -a`, mirrors panes with
  `capture-pane`, and jumps by retargeting your client. No tmux, no lazyagent.
- **A Rust toolchain** (`cargo`, stable — edition 2021) to build and install
  from source.
- **A truecolor terminal** *(recommended).* The live preview replays real
  24-bit ANSI colours; a `TERM` with truecolor support (e.g. `tmux-256color`
  with the `Tc`/`RGB` capability) renders it faithfully.
- **ssh with key-based auth** *(optional).* Only for the remote-hosts feature —
  each remote machine also needs `lazyagent` installed. See
  [Remote hosts](#remote-hosts).

## Features

- **Live fleet view** — every agent with CPU%, resident RAM, uptime and a
  running/idle dot driven by real pane output (see below), not a CPU guess.
- **Jump to pane** — `Enter` selects the agent's `session:window.pane` and
  retargets your client (across sessions if needed). In a tmux popup it closes
  right onto the pane.
- **Realtime pane preview** — a background thread mirrors the selected agent's
  pane every `preview_ms` (default 100ms) with its real ANSI colours, so you
  watch it work live without the capture ever blocking input.
- **Subscription usage** *(optional)* — plug in a command that reports your LLM
  quota (5-hour / weekly windows) and see it alongside the fleet.
- **Zero-config** — sensible defaults; a small TOML file if you want to tweak.
- **Scriptable** — `lazyagent --json` prints the detected fleet for your own
  status bars / scripts.
- **Remote hosts** *(optional)* — monitor agents on other machines over ssh:
  each configured host is polled with `ssh <host> lazyagent --json`, its agents
  appear in the same list under a HOST column, the preview mirrors remote panes,
  and `Enter` opens (or reuses) a local window running `ssh -t <host> tmux
  attach` landed on the right pane.
- **Attention view** — when an agent finishes (running→idle) it's flagged `▲`,
  counted as "waiting" in the header, given an idle-for timer, and (in smart
  sort) pushed to the top — so you always see who needs you first.
- **Sort, filter & find** — cycle sort with `s`, filter to running/waiting with
  `f`, and fuzzy-find by name/project with `/`.

## Install

See the [Requirements](#requirements) above, then from a clone of the repo:

```sh
cargo install --path .
# or, once published:
# cargo install lazyagent
```

This drops the `lazyagent` binary in `~/.cargo/bin` (make sure it's on your
`PATH`). For a step-by-step walkthrough — including installing the Rust
toolchain, wiring the tmux keybinding, and verifying the install — see
[INSTALL.md](INSTALL.md).

## tmux setup

Add a popup binding (uses your existing prefix — e.g. `C-a`, so this is
`C-a o`):

```tmux
bind o display-popup -E -B -w 85% -h 80% "lazyagent"
```

Reload with `tmux source-file ~/.tmux.conf`. `-E` closes the popup when you
quit or jump; `-B` drops tmux's popup border so lazyagent's own frame is flush.

## Keys

| Key | Action |
| --- | --- |
| `j` / `k`, `↓` / `↑` | Move selection |
| `g` / `G` | Top / bottom |
| `Enter`, `l` | Jump to the agent's tmux pane |
| `/` | Fuzzy-find agents (Enter jumps, Esc cancels) |
| `s` | Cycle sort — smart / uptime / cpu / name |
| `f` | Cycle filter — all / running / waiting |
| `p` | Toggle the pane preview |
| `z` | Zoom the preview fullscreen |
| `Ctrl-u` / `Ctrl-d`, `PgUp` / `PgDn` | Scroll the preview history |
| `r` | Force refresh |
| `q`, `Esc` | Quit |

## How detection works

lazyagent scans `/proc` for processes matching its **matchers**, reads CPU from
`/proc/<pid>/stat` jiffy deltas and RAM from `VmRSS`, then climbs each process's
parent chain against `tmux list-panes -a` to find the pane it lives in. Forked
worker children of an agent are collapsed into their parent.

**Running vs idle is decided by output, not CPU.** An agent whose tmux window
produced output within `active_secs` (default 3s) is *running* — streaming
tokens and animated spinners keep it there while it works, and it flips to
*idle* the instant it parks at a prompt waiting for you. Coding agents are
I/O-bound on the model API (near-0% CPU even while busy), so CPU is only a
fallback (`run_cpu`). Note the signal is per tmux *window*; agents sharing one
window can't be told apart.

**Attention** flags agents that just went running→idle (finished / waiting for
input): a `▲` marker, a "waiting" count in the header, and — in the default
*smart* sort — a spot at the top. It clears when you select or jump to the
agent, or when it starts working again.

## Configuration

Optional file at `~/.config/lazyagent/config.toml`. All keys are optional.

```toml
active_secs = 3        # idle if the pane had no output for this long (primary running/idle signal)
run_cpu = 8            # fallback: live-CPU% that also counts as running
refresh_ms = 1500      # fleet refresh cadence (ms)
subs_refresh_s = 60    # subscription refresh cadence (s)
preview = true         # show the pane-preview panel on startup
preview_ms = 100       # preview capture + redraw cadence (ms); lower = snappier
preview_history = 300  # scrollback lines captured for the preview (Ctrl-u/d scrolls)
subs_cmd = "my-usage-script"   # optional; see below

# Remote hosts to monitor over ssh (optional; see below).
hosts = ["crqpt"]
remote_refresh_ms = 2000   # remote fleet poll cadence (ms)
remote_preview_ms = 500    # remote pane-preview capture cadence (ms)

# Which processes count as agents. Omit to use the built-in defaults:
#   claude, pi, omp, and `bun` whose command line contains
#   "pi-coding-agent" or "/omp".
[[matchers]]
comm = "claude"        # exact /proc/<pid>/comm
tool = "claude"        # label shown in the table

[[matchers]]
comm = "bun"
contains = "pi-coding-agent"  # cmdline must contain this substring
tool = "omp"
```

### Subscription panel

Set `subs_cmd` to any command that prints this JSON on stdout:

```json
{
  "available": true,
  "claude": { "h5": 42, "h5r": "3h28", "wk": 21, "wkr": "4d16h" },
  "gpt":    { "h5": 0,  "h5r": "?",    "wk": 0,  "wkr": "?" }
}
```

`h5`/`wk` are used-percent of the 5-hour / weekly windows; `h5r`/`wkr` are
humanized times until reset. The command runs on a background thread, so a slow
probe never blocks the UI; the panel stays hidden until it returns
`available: true`.

### Remote hosts

Add ssh destinations (anything your `~/.ssh/config` resolves) to `hosts` and
lazyagent monitors the agents running *on those machines* alongside your local
ones:

```toml
hosts = ["crqpt", { ssh = "user@10.0.0.2", cmd = "~/bin/lazyagent --json" }]
```

Each host needs `lazyagent` installed (it is its own backend: the poll is just
`ssh <host> lazyagent --json`) and key-based auth (`BatchMode=yes` — no
password prompts). The default remote command prepends `~/.cargo/bin` and
`~/.local/bin` to `PATH`, since non-interactive ssh shells usually miss them;
the table form overrides the command entirely.

All ssh traffic shares a multiplexed control socket (`ControlMaster=auto`,
`ControlPersist=120`), so only the first connection pays a handshake — polls
and preview captures after that are cheap round-trips. Remote panes are
captured at `remote_preview_ms` instead of `preview_ms`.

A HOST column appears in the table as soon as a remote agent is visible, and
the preview title gains an `@ host` suffix. If a host stops answering, its
agents are dropped (never shown stale) and the header shows `✗ <host>`.
Jumping to a remote agent retargets the remote tmux (window, pane, and any
client attached there), then reuses a local tmux window named after the host if
you have one, or opens a new one running `ssh -t <host> tmux attach`. Remote
agents that don't live in a tmux pane are listed and previewable as
"no tmux pane", same as local ones.

## License

MIT — see [LICENSE](LICENSE).
