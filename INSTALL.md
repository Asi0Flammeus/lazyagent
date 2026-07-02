# Installing lazyagent

This guide is written so a **coding agent can install lazyagent for a user**,
step by step, verifying each stage before moving on. A human can follow it too —
just run the commands. Every step includes the check that proves it worked.

lazyagent is a Rust TUI that monitors AI coding agents running in **tmux** on
**Linux**. Confirm the environment before doing anything else.

---

## 0. Preflight — confirm the platform

lazyagent only works on Linux with tmux. Bail out early if either is missing.

```sh
# Must be Linux (reads /proc). macOS/Windows are unsupported.
uname -s            # expect: Linux
test -d /proc && echo "proc ok" || echo "NO /proc — unsupported"

# tmux is mandatory.
command -v tmux || echo "tmux MISSING — install it first"
```

If `uname -s` is not `Linux`, **stop**: lazyagent cannot run here. Tell the
user macOS/Windows are unsupported (detection relies on the `/proc`
filesystem).

If tmux is missing, install it with the system package manager, then re-check:

```sh
# Debian/Ubuntu
sudo apt-get update && sudo apt-get install -y tmux
# Fedora
sudo dnf install -y tmux
# Arch
sudo pacman -S --noconfirm tmux
```

---

## 1. Ensure a Rust toolchain

Building needs stable `cargo` (edition 2021).

```sh
command -v cargo && cargo --version
```

If `cargo` is missing, install via rustup (non-interactive), then load it into
the current shell:

```sh
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y
. "$HOME/.cargo/env"
cargo --version     # verify it's now on PATH
```

---

## 2. Build and install the binary

From a clone of this repository:

```sh
# If not already cloned:
# git clone https://github.com/Asi0Flammeus/lazyagent && cd lazyagent

cargo install --path .
```

This compiles in release mode and drops the `lazyagent` binary in
`~/.cargo/bin`.

**Verify:**

```sh
lazyagent --version    # e.g. "lazyagent 0.1.0"
```

If that prints `command not found`, `~/.cargo/bin` is not on `PATH` — fix it in
step 3.

---

## 3. Ensure `~/.cargo/bin` is on `PATH`

```sh
case ":$PATH:" in
  *":$HOME/.cargo/bin:"*) echo "PATH ok" ;;
  *) echo 'export PATH="$HOME/.cargo/bin:$PATH"' >> "$HOME/.$(basename "$SHELL")rc" ;;
esac
```

Then reload the shell (`exec $SHELL`) or open a new terminal and re-run
`lazyagent --version`.

`rustup` normally appends this line during install; only add it if the check
above says it's missing.

---

## 4. Wire the tmux keybinding

lazyagent is meant to open as a tmux popup on your prefix + `o`. Append the
binding to `~/.tmux.conf` (skip if it's already there):

```sh
grep -q 'display-popup.*lazyagent' "$HOME/.tmux.conf" 2>/dev/null \
  || echo 'bind o display-popup -E -B -w 85% -h 80% "lazyagent"' >> "$HOME/.tmux.conf"

# Reload if a tmux server is running:
tmux source-file "$HOME/.tmux.conf" 2>/dev/null || true
```

- `-E` closes the popup when you quit or jump to a pane.
- `-B` drops tmux's own popup border so lazyagent's frame sits flush.
- The trigger is your existing prefix + `o` (e.g. `C-a o` or `C-b o`).

---

## 5. Verify end to end

```sh
# 1) Binary runs and reports a version.
lazyagent --version

# 2) It can see your fleet as JSON (run this from inside a tmux session,
#    ideally with an agent or two running). Empty list is fine if nothing
#    is running — it should still be valid JSON, not an error.
lazyagent --json
```

Then, inside tmux, press your **prefix + `o`**: the lazyagent popup should
appear listing any detected agents. `j`/`k` to move, `Enter` to jump, `q` to
quit.

If `lazyagent --json` returns an empty agent list even though an agent is
running, its process may not match a built-in matcher — see
[Configuration](README.md#configuration) to add a custom `[[matchers]]` entry.

---

## 6. Optional extras

- **Subscription panel** — set `subs_cmd` in `~/.config/lazyagent/config.toml`
  to a command that prints the quota JSON described in the
  [README](README.md#subscription-panel).
- **Remote hosts** — to monitor agents on other machines, install lazyagent on
  each remote too, ensure key-based ssh (`BatchMode=yes`, no password prompts),
  and list the hosts under `hosts = [...]`. See
  [Remote hosts](README.md#remote-hosts).

Config lives at `~/.config/lazyagent/config.toml` and is entirely optional; the
defaults work out of the box.

---

## Troubleshooting

| Symptom | Cause / fix |
| --- | --- |
| `lazyagent: command not found` | `~/.cargo/bin` not on `PATH` — see step 3. |
| Builds fail with edition/compiler errors | Rust too old — `rustup update stable`. |
| Empty agent list in `--json` | Not run inside tmux, no agents running, or process doesn't match a matcher — add one in `config.toml`. |
| Popup opens but is empty | Same as above; also confirm agents share the tmux server you launched the popup from. |
| Preview colours look wrong/washed | Terminal lacks truecolor — enable it (e.g. `tmux-256color` + `Tc`/`RGB`). |
| Remote host shows `✗ host` | ssh can't reach it non-interactively, or `lazyagent` isn't installed/on `PATH` there. |
