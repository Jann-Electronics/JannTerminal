# JANN Terminal — User Manual

Everything about using JANN Terminal, from the first connection to crash
decoding. If you want to change the code, see the
[developer guide](../DEVELOPERS.md) instead.

![JANN Terminal with two boards](../images/overview.png)

## Contents

1. [Getting started](01-getting-started.md): install, run, and a tour of the screen.
2. [Consoles and boards](02-consoles.md): add consoles, connect boards, serial settings, connection and chip
   profiles.
3. [Console and commands](03-console-and-commands.md): reading output, search, sending commands, quick commands, broadcast,
   command sequences.
4. [Filters and charts](04-filters-and-charts.md): sub-consoles, live plots, cursors and slope, trigger, CSV.
5. [Alerts, colors and logs](05-alerts-colors-logs.md): sound alerts, highlight rules, session logs.
6. [Flashing firmware](06-flashing.md): single binary, full flash or straight from a build folder, with esptool;
   flash backups, erasing and the partition table.
7. [Crash decoding](07-crashes.md): panics decoded into function, file and line.
8. [Presets, workspaces and the bench](08-presets-workspaces.md): save and reuse console setups and whole benches;
   every board's uptime, resets and crashes in one place.
9. [Remote access and phones](09-remote-and-mobile.md): several viewers, sync, small screens.
10. [Reference](10-reference.md): keyboard shortcuts, data folders, settings, troubleshooting.
11. [MCP and the command line](11-claude-and-cli.md): drive the app from Claude, other AI agents or a terminal.

## In one minute

- Each **console** shows one board. Add consoles with **+** (up to 8) and
  click **CONN** to pick a serial port.
- **Filters** turn a console into sub-consoles (tabs). Any filter can **plot**
  the `key: number` values in its lines.
- The **⚙** button opens the console settings: serial, session log, alerts,
  colors, `.elf` for crash decoding, and presets.
- The **status bar** at the bottom shows the board at a glance. Each item opens
  its setting.
- Other devices on the network can open the same app (by IP or
  `hostname.local`) and see and control the same consoles live.
