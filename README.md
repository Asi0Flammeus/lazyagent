# lazyagent

A [lazygit](https://github.com/jesseduffield/lazygit)-style terminal UI to
monitor — and jump straight to — the AI coding agents running across your tmux
panes. Hit your prefix + `o` and a popup shows every agent, its live CPU/RAM,
uptime and a preview of what it's doing. Move with `j`/`k`, press `Enter`, and
tmux drops you on that agent's pane.

Built for people who run several agents at once (Claude Code, Pi, Oh-My-Pi, …)
and keep losing track of which pane is which.

```text
╭ lazyagent · 5 agents ───────────────────────────────────────────────────────────╮
│ ● 2 running   ·   3 idle   ·   CPU 37%   ·   RAM 2.8G                             │
╰──────────────────────────────────────────────────────────────────────────────────╯
╭ Agents (5) ─────────────────────────────────╮╭ omp · fix-cloud ─────────────────╮
│    TOOL    AGENT              UP    CPU  RAM ││ server probe written             │
│▍● omp     fix-cloud          1h58  12%  571M││ ⟨Wall: 0.23s | Timeout: 300s⟩    │
│ ○ omp     reduce-server-cost 1h48   5%  636M││                                  │
│ ○ omp     change-ajelex-imag 1h36   4%  458M││ The CLAUDE.md file is updated …  │
│ ○ omp     bec-pr-review      1h33   2%  717M│╰──────────────────────────────────╯
│ ● omp     ghost              36m   14%  451M│╭ Subscriptions ───────────────────╮
│                                             ││claude 5h ▓▓▓▓▓▓░░░░░░░  42% ·3h28 │
│                                             ││claude wk ▓▓▓░░░░░░░░░░  21% ·4d16h│
│                                             ││gpt    wk ▓▓▓▓▓▓▓▓▓░░░░  63% ·5d4h │
╰─────────────────────────────────────────────╯╰──────────────────────────────────╯
 j/k move · g/G top/bottom · ⏎ jump · p preview · r refresh · q quit
```

## Features

- **Live fleet view** — every agent with CPU%, resident RAM, uptime and a
  running/idle dot. CPU is a real jiffies delta over wall-clock, no blocking
  sleeps.
- **Jump to pane** — `Enter` selects the agent's `session:window.pane` and
  retargets your client (across sessions if needed). In a tmux popup it closes
  right onto the pane.
- **Pane preview** — a live `capture-pane` of the selected agent, with its real
  ANSI colours.
- **Subscription usage** *(optional)* — plug in a command that reports your LLM
  quota (5-hour / weekly windows) and see it alongside the fleet.
- **Zero-config** — sensible defaults; a small TOML file if you want to tweak.
- **Scriptable** — `lazyagent --json` prints the detected fleet for your own
  status bars / scripts.

## Install

Requires a Rust toolchain and `tmux`.

```sh
cargo install --path .
# or, once published:
# cargo install lazyagent
```

This drops `lazyagent` in `~/.cargo/bin`.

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
| `p` | Toggle the pane preview |
| `r` | Force refresh |
| `q`, `Esc` | Quit |

## How detection works

lazyagent scans `/proc` for processes matching its **matchers**, computes CPU
from `/proc/<pid>/stat` jiffy deltas and RAM from `VmRSS`, then climbs each
process's parent chain against `tmux list-panes -a` to find the pane it lives
in. Forked worker children of an agent are collapsed into their parent.

## Configuration

Optional file at `~/.config/lazyagent/config.toml`. All keys are optional.

```toml
run_cpu = 8            # live-CPU% at/above which an agent is "running"
refresh_ms = 1500      # fleet refresh cadence (ms)
subs_refresh_s = 60    # subscription refresh cadence (s)
preview = true         # show the pane-preview panel on startup
subs_cmd = "my-usage-script"   # optional; see below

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

## License

MIT — see [LICENSE](LICENSE).
