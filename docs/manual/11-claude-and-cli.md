# 11. MCP (Claude and other AI agents) and the command line

[← Reference](10-reference.md) · [Manual](README.md)

JANN Terminal has an MCP server, so Claude (Claude Code, Claude Desktop or any
MCP client) can work with your boards. Ask in plain language, for example
*"send `sys -status` to the motor board and tell me if the current is above
0.07 A"*, or *"flash build/app.bin to console 2 and wait for it to boot"*.

A command line tool, `tools/jann_cli.py`, does the same from any terminal: quick
commands for scripts and CI, or an interactive terminal attached to a console.

Both work through the running app, so the app must be open (desktop or
`--server`). Everything they do shows up live in every window: commands appear
in the console echo, and logs, flashes and crashes look exactly as if you had
used the buttons.

## Set up Claude

In the desktop window, open **MCP** (its icon in the header; in a small window,
the side menu). It shows whether JANN Terminal is registered in Claude Code and
in Claude Desktop, and registers it with one click:

![The MCP panel](../images/mcp.png)

- **Claude Code:** registered for all your projects. Start a new Claude Code
  session to use it.
- **Claude Desktop:** the `jann` entry is added to its config file, and the
  previous file is kept as `claude_desktop_config.json.bak`. Restart Claude
  Desktop to use it.

Both clients start `JANN-Terminal.exe --mcp`, a small bridge that passes
Claude's requests to the open app. Claude keeps the executable's path: the file
name has no version, so replacing it with a newer one keeps the registration.
After moving it to another folder, register again.

### Other agents

Any MCP client can use the same server: VS Code (Copilot), Cursor, Codex and
others. The panel's **OTHER AGENTS** block has the entry to paste into the
agent app's MCP settings (click it to copy). It is the same command the Claude
buttons register. Under it is the address for apps that connect by URL.

### By hand

Claude Code:

```bash
claude mcp add jann --scope user -- "C:/path/to/JANN-Terminal.exe" --mcp
```

Claude Desktop (`claude_desktop_config.json`) or other MCP clients:

```json
{
  "mcpServers": {
    "jann": { "command": "C:/path/to/JANN-Terminal.exe", "args": ["--mcp"] }
  }
}
```

The bridge talks to the app at `http://127.0.0.1:8081`. For another port or
another machine, set `JANN_URL` (for example `http://jann-bench.local:8081`),
and `JANN_PIN` if that app has a
[PIN](09-remote-and-mobile.md#access-pin-and-devices):

```bash
claude mcp add jann --scope user -e JANN_URL=http://jann-bench.local:8081 -e JANN_PIN=1234 -- "C:/path/to/JANN-Terminal.exe" --mcp
```

A client that connects to MCP servers by URL can use the app's endpoint
directly, `http://<app address>:8081/mcp` (from another machine, only when the
app has no PIN).

### Skill (how-to for the AI)

`.claude/skills/jann-terminal/SKILL.md` teaches an AI agent how to use these
tools well: rebooting when the board has no DTR/RTS reset, finding a
firmware's CLI commands, diagnosing boot errors, crashes and flashing. Claude
Code picks it up when working in this repository; copy the folder to
`~/.claude/skills/` to have it everywhere. Other agents can read it as a plain
Markdown guide.

## What Claude can do

| Tool | What it does |
|------|--------------|
| `list_consoles` | Consoles with chip, port, baud, log and `.elf`. |
| `list_ports` | Serial ports on the machine running the app. |
| `read_output` | Recent output of a console, optionally filtered by a regex, or only lines after a given sequence number. |
| `send_command` | Send a command and return what the board printed. It can wait for a regex (`until_pattern`) and override the console's line ending. |
| `wait_for` | Wait until a line matches a regex, for example `ready` or `IP:`. |
| `broadcast` | Send one command to several or all connected consoles and collect each reply. |
| `connect` / `disconnect` | Open or close a port in a console. |
| `find_speed` | Find the baud a connected board talks at (it must be printing), and keep it. |
| `reset_board` | Reboot (`run`) or reboot into the bootloader (`boot`), and return the boot output. |
| `get_crashes` | Decoded crash reports: function, file and line. |
| `sequence` | List a console's [command sequences](03-console-and-commands.md#command-sequences) and its current or last run, run one by name, or stop it. |
| `bench_summary` | Every board's [bench numbers](08-presets-workspaces.md#the-bench): uptime, boots by reason, crashes, brownouts, reconnects and the last line. |
| `flash_firmware` | Flash one `.bin` or a full image, wait for the result, and return the log tail. The paths are on the machine running the app. |
| `session_log` | Start or stop the session log. |
| `clear_console`, `add_console`, `rename_console` | Manage consoles. `add_console` can start the new console from a saved [preset](08-presets-workspaces.md#presets). |

A console can be referenced by its **name** (or part of it), its **tab number**
(`1`, `2`…), its id (`#0`) or its **port** (`COM5`).

These tools act on real hardware: Claude can flash, reset and disconnect boards.
The tools that do are marked as destructive, so Claude asks for your permission,
and the MCP server tells Claude to confirm with you when you did not ask for it
explicitly. Keep that in mind on shared benches.

## Command line

It needs Python 3.10+ and nothing else. The app's address comes from `--url` or
`JANN_URL` (default `http://127.0.0.1:8081`), and the PIN of an app on another
machine from `--pin` or `JANN_PIN`.

```bash
python tools/jann_cli.py consoles                       # list consoles
python tools/jann_cli.py ports                          # list serial ports
python tools/jann_cli.py read "Motor ctrl" -n 30        # last 30 lines
python tools/jann_cli.py read 2 --grep "hum="           # only matching lines
python tools/jann_cli.py send 1 "sys -status" --wait 1.5
python tools/jann_cli.py send 1 "wifi -connect" --until "IP:" --wait 15   # exit code 1 if not seen
python tools/jann_cli.py send 1 "AT" --eol cr           # line ending for this command only (crlf|lf|cr|none)
python tools/jann_cli.py wait 1 "rst:0x" --timeout 30   # wait for a reboot
python tools/jann_cli.py reset 1 [--boot]
python tools/jann_cli.py crashes 1 -n 3
python tools/jann_cli.py bench                          # every board: uptime, boots, crashes, last line
python tools/jann_cli.py seq 1                          # the console's sequences and its run
python tools/jann_cli.py seq 1 run "reboot loop"        # start one (stop: seq 1 stop)
python tools/jann_cli.py flash 1 build/app.bin [--addr 0x10000]
python tools/jann_cli.py flash 1 bootloader=bl.bin partitions=pt.bin app=app.bin
python tools/jann_cli.py log 1 start|stop [--path C:/logs/run.log]
python tools/jann_cli.py connect 2 COM7 [--baud 921600]
python tools/jann_cli.py disconnect 2
python tools/jann_cli.py clear 1                        # empty the console, for every viewer
python tools/jann_cli.py broadcast "sys -status"
python tools/jann_cli.py attach "Motor ctrl"            # interactive terminal
```

`attach` turns your terminal into a console: the board's output scrolls live, and
every line you type is sent, with the console's line ending. Press **Ctrl+C** to
leave. Several terminals and the app window can be attached to the same board at
once.

Exit codes are `0` for success, `1` when a `--until` or `wait` pattern was not
seen or a flash failed, and `2` for errors (the app is not reachable, there is no
such console…). This makes the commands usable in scripts and CI.

[← Reference](10-reference.md) · [Manual](README.md)
