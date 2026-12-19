---
name: jann-terminal
description: Operate serial boards (mostly ESP32) through JANN Terminal — read their output, send CLI commands, reset, flash firmware, read decoded crashes, record logs and diagnose boot errors. Use whenever the user asks to look at, talk to, reboot, flash or debug a board, console, COM port or "B1/B2…", or when the jann MCP tools (mcp__jann__*) or tools/jann_cli.py are available.
---

# Operating boards through JANN Terminal

JANN Terminal is a serial monitor / plotter / flasher. Each **console** is one
board's window (output, filters, charts, commands). You drive it through the
`jann` MCP tools or the `tools/jann_cli.py` command line. Both work through the
running app, so **the app must be open** (desktop window or `--server`; a tool
answering "not reachable" means it is closed: ask the user to open it), and everything you do appears live in every window the user has
open: your commands show in the console echo, flashes and crashes look as if a
person had pressed the buttons.

## Golden rules

1. **Real hardware.** Flashing, resetting, disconnecting and firmware commands
   that move outputs (motors, valves, relays, `test`, `control`…) act on a real
   bench. Do them only when the user asked; otherwise propose and wait. Reading
   (`read_output`, `list_*`, `get_crashes`, `status`/`info`/`help` commands) is
   always fine.
2. **Read before you act.** Start with `list_consoles` to see what exists, what
   is connected and which chip each console has.
3. **Verify every action** by its output, never by the tool's "sent": look for
   the board's own confirmation, a boot banner, or a status command afterwards.
4. **Report faithfully.** If a reset did not reboot, a command was unknown or a
   pattern was not seen, say so and say what you will try next.

## Referencing a console

Any tool's `console` argument accepts the **name** (or part of it, e.g.
`Motor`), the **tab number** (`1`, `2`…), the **id** (`#0`) or the **port**
(`COM5`). Default names are `B1`, `B2`…

## Tools (MCP)

| Tool | Use it to |
|------|-----------|
| `list_consoles` | See consoles: number, name, id, chip, connected?, port, baud, log, `.elf`. |
| `list_ports` | See serial ports on the app's machine and which are in use. |
| `read_output(console, lines=50, pattern="", since_seq=-1)` | Recent output (ANSI removed). `pattern` = case-insensitive regex filter. The result reports `last seq N`: pass it as `since_seq` next time to read only new lines. |
| `send_command(console, command, wait_seconds=1.5, until_pattern="", line_ending="")` | Send a line and return what the board printed. With `until_pattern` it returns as soon as a line matches (wait_seconds = max wait) and says whether it matched. |
| `wait_for(console, pattern, timeout_seconds=10)` | Block until a new line matches (e.g. `IP:`, `ready`, `rst:0x`). |
| `broadcast(command, consoles="")` | Same command to several consoles (comma-separated; empty = all connected). |
| `connect(console, port, baud=0)` / `disconnect(console)` | Open / close a port. A manual disconnect does not auto-reconnect. |
| `reset_board(console, mode="run"\|"boot", wait_seconds=2)` | Reboot the way the console's connection profile does it (`boot` = download mode): DTR/RTS on a USB-serial chip or USB-Serial/JTAG; on a USB CDC in the firmware (TinyUSB, RP2040) only `boot` works (the 1200 baud touch). Returns the boot output. |
| `find_speed(console)` | Garbage in the output = wrong baud: listens at the usual speeds on the open port (no reset) and keeps the one that reads as text. The board must be printing. |
| `get_crashes(console, last=1)` | Decoded crash reports (function, file, line when an `.elf` is loaded). |
| `sequence(console, action="list"\|"run"\|"stop", name="")` | Command sequences saved in a console (send / wait / wait for a line, repeated) and the current or last run. `run` starts one by name; the app runs it, so it goes on by itself. Sequences only send text. |
| `bench_summary()` | Every board since it was connected: uptime since the last boot, boots by reset reason, crashes, brownouts, reconnects, last line. Start here on a bench of several boards. |
| `flash_firmware(console, bin_path, address \| bootloader, partitions, otadata, app, filesystem, baud=921600)` | Flash; waits for the result and returns the log tail. Paths are on the machine running the app. |
| `session_log(console, "start"\|"stop", path="")` | Save the whole session to a file. |
| `clear_console`, `add_console(name, preset)`, `rename_console` | Manage consoles. |

The command line mirrors them (exit code 0 ok, 1 pattern not seen / flash
failed, 2 error):

```bash
python tools/jann_cli.py consoles
python tools/jann_cli.py read 1 -n 50 --grep "error|warn"
python tools/jann_cli.py send 1 "help" --wait 2
python tools/jann_cli.py send 1 "wifi -connect" --until "IP:" --wait 15
python tools/jann_cli.py wait 1 "rst:0x" --timeout 30
python tools/jann_cli.py reset 1 [--boot]
python tools/jann_cli.py flash 1 build/app.bin [--addr 0x10000]
python tools/jann_cli.py flash 1 bootloader=bl.bin partitions=pt.bin app=app.bin
```

The app address comes from `--url` / `JANN_URL` (default
`http://127.0.0.1:8081`); it can be another machine (`http://host.local:8081`).
An app on another machine may have a PIN: `--pin` / `JANN_PIN` (an error says so
when it is missing; ask the user for it, never guess).

## Recipes

### Talk to a firmware CLI you don't know
1. `send_command(c, "help", wait_seconds=2)` — most firmwares list their commands.
2. For one command's options: `help <cmd>`, `help <cmd> -d 3`, `<cmd> -h` or
   `<cmd> --help` (try in that order).
3. Prefer `status` / `info` / `print` / `cfg` subcommands to learn the state
   before changing anything.
4. Changes are often RAM-only until saved: look for a save flag (e.g. `-s`,
   `-save`) or a `save`/`commit` command, and confirm with a status read.
5. An `Unknown command` reply means try another name — don't guess repeatedly
   with commands that could act on hardware.

### Reboot a board
1. `reset_board(c)` and check the output for a boot banner (`ESP-ROM`,
   `rst:0x…`, the app's init lines) or an uptime counter starting over.
2. If it fails as not available, or the output just continues (uptime keeps
   growing), the board has no reset through its connection (a plain adapter,
   or a USB port in the firmware). `list_consoles` shows the connection profile.
   Use the firmware's own command instead — find it with `help`
   (typical names: `restart`, `reboot`, `reset`, `sys -reboot`) and send it
   with `until_pattern="rst:0x|ESP-ROM"` and `wait_seconds≈6`.
3. Otherwise ask the user to press the board's reset button.

### Diagnose errors after a boot
1. Reboot as above, then read the boot with a filter:
   `read_output(c, lines=400, pattern="^(E|W) \\(|error|fail|ESP-ROM|rst:|abort|panic|Guru")`.
2. Read **context** around each error (the lines just before it — what was
   initializing) with a timestamp-range pattern, e.g. `\((5\d\d|6\d\d)\)` for
   ESP-IDF timestamps 500–699 ms.
3. Classify: shutdown noise of the restart itself (WiFi `ASSOC_LEAVE`, socket
   closed), benign warnings ("already set", "already mounted"), configuration
   (empty/disabled settings, expired schedules), missing hardware (I2C/RS-485
   devices not answering), real faults.
4. Confirm hypotheses with read-only status commands before concluding; note
   that a boot dump may hide stored strings (show them blank) — verify with the
   module's own `status`.
5. Report per error: the line, what it means, likely causes, how to verify,
   how to fix; and list what is *not* a problem.

### Crashes
`get_crashes(c, last=3)` gives decoded backtraces. If frames show no
file/line, the console has no `.elf` (or it does not match the firmware): ask
the user to load the matching `.elf` in the console's ELF settings. Point to
the first frame inside the user's own code (not ESP-IDF / toolchain / ROM).

### Flash
Only when asked. Single binary: `flash_firmware(c, bin_path="…/app.bin")`
(default address from the chip profile, or `address="0x10000"`). Full image:
pass `bootloader`, `partitions`, `app` (and optionally `otadata`,
`filesystem`). Check the returned log for `Hash of data verified` / success,
then `wait_for(c, "rst:0x|ESP-ROM", 15)` to see it boot.

### Watch for something over time
Use `wait_for` for a single event, or poll `read_output(c, since_seq=N)` with
the last sequence number to get only new lines without re-reading everything.

## Reading ESP32 output

- ESP-IDF log lines: `L (ms) TAG: message` — `E` error, `W` warning, `I` info,
  `D`/`V` debug. The number is milliseconds since boot (a reboot restarts it).
- Boot: `ESP-ROM:esp32s3-…` then `rst:0xN (REASON),boot:0x..`. Reasons:
  `POWERON` power-up, `RTC_SW_CPU_RST`/`SW_CPU_RESET` software restart,
  `TG*WDT`/`*WDT*` watchdog, `BROWNOUT` power dip, `DEEPSLEEP` wake.
- `Guru Meditation Error` / `abort()` / `Backtrace:` = crash → `get_crashes`.
- `ESP_ERR_INVALID_STATE` on I2C usually means the driver/bus isn't ready or
  the device is absent; Modbus `Transaction error` repeated for one address
  means that slave isn't answering (wiring A/B, baud, address, power).
- Values like `name: 12.3` / `name=12` in lines are what the app's live charts
  plot (a filter selects the lines).

## Answer style

Summarize, don't paste walls of log: quote only the lines that matter, then
the meaning and the next step. Use the user's language.
