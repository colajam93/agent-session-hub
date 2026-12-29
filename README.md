# Agent Session Hub

A local web viewer for Claude Code and Codex CLI sessions. Browse past sessions, see which ones are running, and resume them in a terminal.

It ships as a single binary: a Rust (axum) server with the React frontend embedded.

## Features

- One list of Claude Code and Codex sessions across all projects, with search and live updates
- Resume a session in a new terminal, or copy the resume command
- Running, working, and waiting-for-reply badges (Claude Code only)
- Archive and "later" marks, stored separately from the agents' own data
- Preview of the first and last messages of a session
- Remaining Codex usage, read from the local logs
- Remaining Claude usage, after [a one-time setup](#claude-usage)
- Start `claude`, `codex`, or a shell in any [ghq](https://github.com/x-motemen/ghq) repository
- Optionally wrap a launch in `aws-vault exec`; profiles that look like production are hidden

## Supported environments

| Environment | Terminals |
|---|---|
| WSL | Windows Terminal |
| Linux | Terminator, Rio, foot |

The server runs on WSL or Linux and reads sessions stored there.

On WSL, it also lists the sessions of Claude Code running natively on Windows, found under `/mnt/c/Users/*/.claude`. They resume in a Windows Terminal tab that uses the `PowerShell` profile and runs `pwsh.exe`, without going through WSL. For these sessions:

- Whether a session is running is checked with PowerShell, by the pid and the start time of its process, and shown as unknown if the check fails
- An AWS profile cannot be used

If [ghq](https://github.com/x-motemen/ghq) is installed on Windows, its repositories are also listed for starting `claude` or PowerShell in the same kind of tab. Codex is started in WSL only.

## Build and run

Install [mise](https://mise.jdx.dev/) and a C linker, which Rust needs (`build-essential` on Ubuntu), then:

```bash
mise trust
mise install
mise run build
./backend/target/release/agent-session-hub
```

This opens <http://127.0.0.1:8765/>. There is no authentication, so keep it bound to localhost.

To block requests from other websites, the server only accepts `localhost`, an IP address, or the `--host` value as the host name, and rejects requests from any other origin.

| Option | Description |
|---|---|
| `--host <addr>` | Address to bind (default `127.0.0.1`) |
| `--port <port>` | Port to listen on (default `8765`) |
| `--no-open` | Do not open a browser |
| `--terminal <name>` | `auto`, `windows-terminal`, `terminator`, `foot`, or `rio` |
| `--wt-profile <name>` | Windows Terminal profile for WSL sessions and new launches |

`auto` picks Windows Terminal, Terminator, or Rio, in that order. foot must be selected explicitly.

## Configuration

| Variable | Description | Default |
|---|---|---|
| `CCS_AGENT` | Agents to show: `all`, `claude`, or `codex` | `all` |
| `CCS_HOME` | Claude Code data directory | `~/.claude` |
| `CCS_CODEX_HOME` | Codex data directory | `$CODEX_HOME`, then `~/.codex` |
| `CCS_TERMINAL` | Same as `--terminal` | `auto` |
| `CCS_WT_PROFILE` | Same as `--wt-profile` | Windows Terminal default |
| `CCS_CAN_TERMINAL` | Set to `0` to disable launching terminals | auto-detected |
| `CCS_STATE` | File that stores archive and "later" marks. Claude usage is stored in `claude-usage` next to it | `~/.cache/agent-session-hub/state.json` |
| `CCS_AWS_CONFIG` | AWS config file to read profiles from | `$AWS_CONFIG_FILE`, then `~/.aws/config` |
| `CCS_WIN_CLAUDE` | Set to `0` to hide the sessions and repositories of Windows | shown |
| `CCS_WIN_CLAUDE_HOME` | Claude Code data directory on Windows, as a WSL path | first `/mnt/c/Users/*/.claude` with a `projects` directory |
| `CCS_WIN_WT_PROFILE` | Windows Terminal profile for Windows sessions and repositories | `PowerShell` |
| `CCS_WIN_GHQ` | ghq on Windows, as a WSL path | found with `where ghq` |

Agents are started through `$SHELL -ic`, so `claude` and `codex` must be on the `PATH` of your interactive shell.

## Claude usage

Claude Code does not log its usage limits. It only passes them to its [status line](https://code.claude.com/docs/en/statusline) command, so set this binary as that command in `~/.claude/settings.json`:

```json
{
  "statusLine": {
    "type": "command",
    "command": "~/.local/bin/agent-session-hub claude-statusline"
  }
}
```

It saves the 5-hour and weekly limits for the viewer and shows what remains in the status line. To keep a status line you already have, pass its input on from your script:

```bash
input=$(cat)
printf '%s' "$input" | ~/.local/bin/agent-session-hub claude-statusline > /dev/null 2>&1
```

The limits appear after the first response in a session, and only for claude.ai subscriptions. They are updated only while Claude Code is in use. If you set `CCS_STATE` for the server, set it for this command too.

## Run as a systemd user service

```bash
mise run install
mkdir -p ~/.config/systemd/user ~/.config/agent-session-hub
cp agent-session-hub.service.sample ~/.config/systemd/user/agent-session-hub.service
cp -i agent-session-hub.env.sample ~/.config/agent-session-hub/environment
systemctl --user daemon-reload
systemctl --user enable --now agent-session-hub
```

To start it at boot without logging in, run `loginctl enable-linger "$USER"`.

On Linux, the service needs your desktop session's variables to open a terminal:

```bash
systemctl --user import-environment DISPLAY WAYLAND_DISPLAY XAUTHORITY DBUS_SESSION_BUS_ADDRESS
systemctl --user restart agent-session-hub
```

If your input method does not work in terminals opened by the service, set its variables in `~/.config/agent-session-hub/environment`.

## Development

```bash
mise run test
pnpm -C frontend dev
```

The dev server proxies `/api` to port 8765. Backend tests need `frontend/dist`, so run `mise run build` once first.

## License

[MIT](LICENSE)
