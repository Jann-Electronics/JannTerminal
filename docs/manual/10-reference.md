# 10. Reference

[← Remote access and phones](09-remote-and-mobile.md) · [Manual](README.md) · [Next: MCP and the command line →](11-claude-and-cli.md)

## Keyboard shortcuts

| Keys | Where | Action |
|------|-------|--------|
| **Ctrl+F** | console | Open search. |
| **Enter / Shift+Enter**, **F3 / Shift+F3** | search | Next / previous match. |
| **Esc** | search, forms, panels | Close. On a chart: clear cursors A/B. |
| **Ctrl+C** | console | Copy the selected text. |
| **Ctrl + mouse wheel**, **Ctrl + / Ctrl −** | console | Font size. **Ctrl+0** resets it. |
| **↑ / ↓** | command input | Command history. |
| **Enter** | command input, broadcast | Send. |
| **Enter / Esc** | confirmation dialogs | Accept / cancel (a click outside also cancels). |

## Where data is stored

| What | Where |
|------|-------|
| Console setups, console list, presets, workspaces, `.elf` list | User data folder (below) |
| `.elf` files uploaded from a browser or dragged in (copies) | User data folder, `uploads/elf/`; deleted when no console uses them |
| The app's own diagnostic log, `jann-terminal.log` | User data folder; starts fresh when it is over 1 MB |
| The desktop window's cache and display preferences | Window data folder (below) |
| Session logs and CSV recordings started from a browser | Desktop of the machine running the app |
| PNG images, CSV snapshots, flash backups and exported presets / workspaces, from a browser | The browser's downloads, on the device you are using |
| A flash backup not saved yet | The server's memory, until the next read or until the console closes |
| Theme, font size, chart and grid sizes, remembered flash files | The browser, per device |

Firmware `.bin` files are flashed from memory and never saved.

In the desktop app, every file you save (logs, CSV, PNG, flash backups, exports)
goes where you choose in the *Save as* dialog.

JANN Terminal has no installer: it is a single file. It creates two folders:

| OS | User data folder (settings and saved items) | Window data folder (desktop app) |
|----|------|------|
| Windows | `%LOCALAPPDATA%\JANN Terminal` | `%LOCALAPPDATA%\com.jannelectronics.terminal` |
| Linux | `~/.local/share/JANN Terminal` | `~/.local/share/com.jannelectronics.terminal` |
| macOS | `~/Library/Application Support/JANN Terminal` | `~/Library/Application Support/com.jannelectronics.terminal` |

### App data

In the desktop app, open **App data** with the folder button in the header
(in a small window: side menu › **App data**). It is not available from a
browser or a phone. It shows both folders with their size, and **OPEN FOLDER**
shows one in the file manager.

![App data](../images/app-data.png)

The first time the app starts it shows a notice saying where the data is kept:

![First start notice](../images/app-data-notice.png)

**DELETE AND EXIT** asks for confirmation, closes the app and deletes both
folders: consoles and their setup, presets, workspaces and `.elf` copies are
lost, and the next start is like the first one. Session logs and CSV recordings
on the Desktop are kept. To remove JANN Terminal completely, delete the program
file afterwards.

To do it by hand, close the app and delete the two folders in the table.

## Environment variables

| Variable | Effect |
|----------|--------|
| `JANN_PORT` | Server port (default `8081`). If it is taken, the desktop app tries the next 20 ports; the server mode does not. |
| `JANN_HEADLESS=1` | Server mode, same as `--server`. |
| `JANN_LOCAL_ONLY=1` | Desktop mode listens on `127.0.0.1` only (not reachable from the network). |
| `JANN_PIN` | Sets the [PIN](09-remote-and-mobile.md#access-pin-and-devices) at start (a headless server). For the MCP bridge (`--mcp`) and `jann_cli.py`, the PIN they sign in with. |
| `JANN_BROWSER=1` | On Windows, open the browser instead of the native window. |
| `JANN_NATIVE_TITLEBAR=1` | Keep the standard Windows title bar instead of the app's own. |

## Troubleshooting

**The port is not in the list.** Check the cable: many USB cables carry power
only. Check the driver (CP210x, CH34x, FTDI). On Linux, check that your user is
in the `dialout` group.

**"Access denied" or the port is busy.** Another program has it open: Arduino
IDE, PlatformIO monitor, another JANN Terminal… Close it and click **CONN**
again.

**Garbage characters.** The baud rate does not match the firmware. The ESP32 ROM
prints its boot messages at 115200.

**Flashing fails to connect.** Lower the flash baud to 115200. On boards without
auto-reset, hold **BOOT** (IO0) while pressing **RESET**, or use the **BOOT**
button in ⚙ → SERIAL, then flash.

**Crash frames show `??`.** No `.elf` is loaded, or it is not the firmware that
crashed. Look for the "does not match" warning in the crash report.

**The phone says it lost the connection.** It reconnects by itself when the
screen turns on again. If the PC changed IP, use the `hostname.local` address.

**`hostname.local` does not open.** Some networks or older Android versions do
not resolve mDNS names. Use the IP address instead.

**The address has another port (`:8082`).** Another JANN Terminal was already
running on `8081`, so this one took the next free port. Use the address shown in
the header.

**The window does not open, or the app closes at start.** Look at
`jann-terminal.log` in the [user data folder](#where-data-is-stored). The
desktop app has no console, so its startup errors go there.

[← Remote access and phones](09-remote-and-mobile.md) · [Manual](README.md) · [Next: MCP and the command line →](11-claude-and-cli.md)
