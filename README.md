# JANN Terminal

**Serial monitor, plotter and flasher for ESP32 boards.** Several boards at
once, live charts from your logs, decoded crash reports, one-click flashing.
Any PC or phone on your network can open the same session.

![JANN Terminal](docs/images/overview.png)

## Features

- **Several boards at once:** up to 8 consoles, one at a time or side by side.
  If a board is unplugged, it reconnects by itself when plugged back in, even if
  its COM number changed.
- **Filters:** turn one noisy log into sub-consoles (plain text, whole word or
  regex) and hide chatty lines from the main view.
- **Live charts:** any `name: number` in your logs becomes a plot. It has
  pause, A/B cursors (Δt, Δ, and the slope between them with its R²),
  statistics (min, max, avg, σ), an oscilloscope-style trigger, PNG export, and
  CSV snapshot or continuous recording.
- **Crash decoding:** ESP-IDF panics are caught and shown with function, file and
  line from your `.elf`. The app warns you when the `.elf` does not match the
  running firmware. A core dump saved on the flash can be read and decoded the
  same way.
- **Flashing:** single binary or full image (bootloader, partitions, app,
  filesystem) with built-in esptool, or straight from an ESP-IDF or PlatformIO
  build folder, with its addresses and its `.elf`. Your files are re-read from
  disk on every flash, and the same firmware can go to several boards at once.
- **Connection profiles:** DTR, RTS, RESET and BOOT work as each kind of port
  needs (USB-serial chip, USB-Serial/JTAG, TinyUSB, Arduino…), proposed from the
  USB identity. The speed of an unknown board can be found for you.
- **Flash tools:** read the partition table, back up the whole flash or one
  partition into a `.bin`, and erase the flash or a single partition (NVS…).
- **Alerts and colors:** sounds for crashes, brownouts, reboots, silence or any
  text; highlight rules for the lines that matter.
- **Commands:** history, quick-command buttons, **broadcast** to several
  boards at once, and **command sequences** (send, wait, wait for a line,
  repeat) that the app runs by itself.
- **Session logs:** everything a board sends, saved to a file, with or without
  its colors. A saved log opens back in a console, read-only, with search,
  filters, charts and crash decoding.
- **Bench:** every board's uptime, resets by reason, crashes, brownouts and last
  line in one place, exportable as a report.
- **Presets and workspaces:** save a console's setup, or a whole bench of boards,
  and restore it in one click.
- **Shared and remote:** one server and many viewers, from a desktop window, a
  browser or a phone (`hostname.local`). Setups, output and actions sync live.
  It also runs headless on a Raspberry Pi. An optional PIN keeps the network
  out, and the access panel lists the devices connected.
- **Chip profiles:** **ESP32 (auto)** for any Espressif board (the exact chip is
  detected when flashing), or **Generic serial** for any other device.
- **Claude and scripts:** an MCP server and a command line tool let Claude or
  your scripts read output, send commands, wait for patterns, read crashes and
  flash boards. The desktop app registers it in Claude with one click, and other
  AI agents can use it too.

![From a filter to a live chart](docs/images/filter-chart.gif)

## Quick start

**Windows:** download `JANN-Terminal.exe` from the
[releases](../../releases) and run it. **Linux:** download
`JANN-Terminal-linux-x64` (desktop) or `JANN-Terminal-Server-linux-x64`
(headless; `-arm64` for a Raspberry Pi), make it executable (`chmod +x`) and run it.

**From source** (Windows, Linux, macOS; Node and [Rust](https://rustup.rs)):

```bash
npm install
npm run desktop     # the app window
npm run server      # headless: open http://<host>:8081 from any device
```

On Linux, add your user to the `dialout` group to access serial ports.

Then click **CONN** in a console, pick the port, and you are reading the board.

## Where your data is kept

Consoles and their setup, presets, workspaces and `.elf` copies are kept per user, on the machine that runs the
server:

| OS | User data | Window data (desktop app only) |
|----|-----------|--------------------------------|
| Windows | `%LOCALAPPDATA%\JANN Terminal` | `%LOCALAPPDATA%\com.jannelectronics.terminal` |
| Linux | `~/.local/share/JANN Terminal` | `~/.local/share/com.jannelectronics.terminal` |
| macOS | `~/Library/Application Support/JANN Terminal` | `~/Library/Application Support/com.jannelectronics.terminal` |

Session logs and CSV recordings go where you choose (started from a browser: the Desktop of the machine running the
app). To see or delete the data, use **App data** in the desktop app; see the
[reference](docs/manual/10-reference.md#where-data-is-stored).

## Documentation

- **[User manual](docs/manual/README.md):**
  - [getting started](docs/manual/01-getting-started.md);
  - [consoles](docs/manual/02-consoles.md);
  - [commands](docs/manual/03-console-and-commands.md);
  - [filters and charts](docs/manual/04-filters-and-charts.md);
  - [alerts and logs](docs/manual/05-alerts-colors-logs.md);
  - [flashing](docs/manual/06-flashing.md);
  - [crash decoding](docs/manual/07-crashes.md);
  - [presets and workspaces](docs/manual/08-presets-workspaces.md);
  - [remote access and phones](docs/manual/09-remote-and-mobile.md);
  - [reference](docs/manual/10-reference.md);
  - [MCP and the command line](docs/manual/11-claude-and-cli.md).
- **[Developer guide](docs/DEVELOPERS.md):**
  - architecture and API;
  - adding a chip family;
  - testing without hardware;
  - building and releasing.
- **Product and design:** [PRODUCT.md](PRODUCT.md) (who it is for and its principles) and [DESIGN.md](DESIGN.md).
- **Contributing:** [CONTRIBUTING.md](CONTRIBUTING.md). Security problems: [SECURITY.md](SECURITY.md).
- **For agents:** [CLAUDE.md](CLAUDE.md).

## Building

```bash
npm run build:desktop   # → release/JANN-Terminal.exe (or -linux-x64…), with the window
npm run build:server    # → release/JANN-Terminal-Server…, no WebView needed (headless Pi)
npm run mcp             # the MCP bridge for Claude (--mcp); .mcp.json registers it in this repository
```

The executable is self-contained: the web UI is embedded and flashing is built
in. Pushing a `v*` tag builds the Windows and Linux binaries in GitHub Actions and
attaches them to the release. See the
[developer guide](docs/DEVELOPERS.md#building-and-releasing).

## License

Copyright (C) 2026 JANN Electronics

JANN Terminal is free software: you can redistribute it and/or modify it under
the terms of the **GNU General Public License v3.0** as published by the Free
Software Foundation. See [LICENSE](LICENSE) for the full text.

This program is distributed in the hope that it will be useful, but WITHOUT ANY
WARRANTY; without even the implied warranty of MERCHANTABILITY or FITNESS FOR A
PARTICULAR PURPOSE.

The fonts are not under the GPL: Rajdhani and Share Tech Mono use the SIL Open Font License 1.1
([Rajdhani](ui/public/licenses/OFL-Rajdhani.txt),
[Share Tech Mono](ui/public/licenses/OFL-ShareTechMono.txt)).
