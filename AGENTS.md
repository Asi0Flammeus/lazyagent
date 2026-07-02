# AGENTS.md

Guidance for AI coding agents working in this repository. The primary job most
agents are handed here is **help a user install and run lazyagent** — so start
there, then the dev notes if you're changing code.

## What lazyagent is

A [lazygit](https://github.com/jesseduffield/lazygit)-style terminal UI (Rust +
[ratatui](https://ratatui.rs)) that monitors the AI coding agents running across
a user's **tmux** panes and jumps straight to them. Single binary, `lazyagent`.

## Hard requirements (check before promising anything)

- **Linux only.** Detection reads `/proc` (`/proc/<pid>/stat`,
  `/proc/<pid>/status` `VmRSS`, `/proc/stat`). macOS/Windows are unsupported —
  if `uname -s` isn't `Linux`, stop and say so.
- **tmux.** The tool maps agents to panes and jumps via tmux; useless without it.
- **Rust toolchain** (`cargo`, stable, edition 2021) to build from source.
- **Truecolor terminal** (recommended) for the live ANSI pane preview.
- **ssh + key-based auth** (optional) only for the remote-hosts feature.

## Installing it for a user

Follow **[INSTALL.md](INSTALL.md)** — it is an ordered, verify-as-you-go
playbook (preflight → Rust → `cargo install --path .` → PATH → tmux keybinding →
end-to-end check). Do not improvise; each step has a check that proves it
worked. Key facts:

- Install: `cargo install --path .` → binary lands in `~/.cargo/bin`.
- tmux binding: `bind o display-popup -E -B -w 85% -h 80% "lazyagent"`.
- Verify: `lazyagent --version`, then `lazyagent --json` from inside tmux.
- Config (optional): `~/.config/lazyagent/config.toml` — see
  [README.md](README.md#configuration).

If an agent isn't detected, it likely doesn't match a built-in matcher; add a
`[[matchers]]` entry in the config rather than changing code.

## Repo orientation (for code changes)

- `src/main.rs` — entry point, CLI flags (`--json`, `-h`, `-V`), event loop.
- `src/agent.rs` — `/proc` scanning, CPU/RAM/uptime, ppid→pane resolution.
- `src/tmux.rs` — tmux queries (`list-panes -a`, `capture-pane`) and jumping.
- `src/remote.rs` — ssh-based remote host polling and jumping.
- `src/preview.rs` — background pane-capture thread.
- `src/app.rs` — app state, keybindings, sort/filter/find, refresh cadence.
- `src/ui.rs` — ratatui rendering (fleet table, preview, subscriptions).
- `src/subs.rs` — optional subscription-usage panel.
- `src/config.rs` — TOML config + defaults + built-in matchers.
- `src/theme.rs` — colours.

## Working conventions

- Build/check: `cargo build`, `cargo clippy`, `cargo test` (unit tests live in
  `src/agent.rs`). Run these before claiming a code change works.
- Keep it Linux/`/proc`-native and dependency-light; don't add crates for things
  the standard library or an existing dependency already covers.
- The `--json` output is a stable contract: it's how remote hosts are polled
  (`ssh <host> lazyagent --json`). Don't break its shape without updating
  `remote.rs`.
- Docs to keep in sync when behaviour changes: `README.md` and `INSTALL.md`.
- Screenshot for the README lives at `docs/screenshot.png`.
- No agent-attribution footers in commits or PRs.
