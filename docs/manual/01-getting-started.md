# 1. Getting started

[← Manual](README.md) · [Next: Consoles and boards →](02-consoles.md)

## Running the app

JANN Terminal is one program with three ways to run it:

| Mode | How | What you get |
|------|-----|--------------|
| **Desktop, Windows** | Double-click `JANN-Terminal.exe` | A native window. |
| **Desktop, Linux** | `./JANN-Terminal-linux-x64` | A native window. |
| **Server (headless)** | add `--server`, or `JANN-Terminal-Server-linux-…` | No window. Open it from any device at `http://<host>:8081`. |

In every mode the app also listens on the network. Other PCs and phones can
open it at the address shown in the header (see
[Remote access](09-remote-and-mobile.md)).

You can open the desktop app twice, for example to keep two benches apart. The
second one finds port `8081` taken and uses the next free one (`8082`…); the
header shows the address each one uses. Each instance has its own consoles, so
they must use different serial ports.

Closing the desktop window disconnects every board and closes any running
session log, so the ports are free for other programs right away.

There is no installer. The app keeps its settings in your user's app data
folder; see [Where data is stored](10-reference.md#where-data-is-stored) to
find, open or delete it.

### From source

```bash
npm install
npm run desktop                             # window
npm run server                              # headless server
```

It needs Node and [Rust](https://rustup.rs). On Linux the window also needs
WebKitGTK (`libwebkit2gtk-4.1-dev`) and `libudev-dev`; the server alone builds
without them: `npm run build:server`.

On Linux, your user must be in the `dialout` group to open serial ports:
`sudo usermod -aG dialout $USER` (log out and in again).

### Raspberry Pi: start on boot

The `packaging/jann-terminal.service` unit runs the server at boot:

```bash
sudo mkdir -p /opt/jann-terminal && sudo cp -r . /opt/jann-terminal/
sudo cp packaging/jann-terminal.service /etc/systemd/system/
sudo systemctl daemon-reload
sudo systemctl enable --now jann-terminal
journalctl -u jann-terminal -f      # logs
```

The service user must be in the `dialout` group. Then open
`http://<pi-hostname>.local:8081` from any device.

## A tour of the screen

The screen has three bands: the app header, the console tabs, and the selected
console.

![Header, console tabs and console header](../images/header.png)

**Header**, from left to right:

- **Host badges:** the addresses other devices use to reach this app, by name
  (`hostname.local:port`) and by IP. Click one to copy it.
- **+:** add a console. See [Consoles](02-consoles.md#consoles).
- **Broadcast:** send one command to several consoles. See
  [Console and commands](03-console-and-commands.md#broadcast).
- **Workspaces:** save or load every console at once. See
  [Presets and workspaces](08-presets-workspaces.md#workspaces).
- **Bench:** every board's uptime, resets, crashes and last line in one place.
  See [the bench](08-presets-workspaces.md#the-bench).
- **Access** (a padlock): the devices connected, and the PIN. See
  [Access](09-remote-and-mobile.md#access-pin-and-devices).
- **App data** (a folder, desktop app only): where the app keeps its settings.
  See [App data](10-reference.md#app-data).
- **MCP** (a plug, desktop app only): let Claude and other AI agents use the consoles.
  See [MCP](11-claude-and-cli.md).
- **Theme:** dark or light.
- **View:** one console at a time, or all of them side by side. These two
  buttons appear once there are two or more consoles.

**Console tabs**, below the header: one tab per console, with a dot that shows
whether its board is connected. Click a tab to show that console. The selected
tab, or any tab under the mouse, shows an **×** to close it.

In the side-by-side view, the tabs are gone: each console shows its name and
**×** at the left of its own header. See
[Side-by-side view](02-consoles.md#side-by-side-view).

In a small window the header is hidden: **+** goes to the end of the tabs, and
the rest to the side menu. See
[Phones and small windows](09-remote-and-mobile.md#phones-and-small-windows).

In the Windows desktop app, the header is also the window's title bar: drag it
to move the window, and use the buttons at the right to minimize, maximize or
close. The **Workspaces** button is replaced by a summary in the middle, such as
*2 consoles · 2 connected*, which opens the workspaces when clicked. (Set
`JANN_NATIVE_TITLEBAR=1` to keep the standard Windows title bar instead.)

![The header as the title bar of the desktop app](../images/title-bar.png)

Each console has, from top to bottom:

1. **Console header:** pause, auto-scroll, search, clear, **VIEW ▾**,
   flash (⚡), settings (⚙) and **CONN / DISC**.
2. **Filter tabs:** **ALL** plus one tab per filter, with the number of
   matching lines.
3. **The console:** the serial output, with an optional chart next to it.
4. **Quick commands:** one-click commands (optional).
5. **Command input.**
6. **Status bar.**

![Status bar](../images/statusbar.png)

The **status bar** is the board at a glance. Click any item to open its setting:

| Item | Meaning |
|------|---------|
| `● COM5 · 115200 8N1` | Port, baud and frame. Opens the serial settings. |
| `22 l/s · 1.7 kB/s` | Incoming lines and bytes per second. |
| `DTR○ RTS○` | The DTR and RTS lines as set now (`●` on, `○` off). See [Connection](02-consoles.md#connection). |
| `↻ 0 · up 0:08` | Board boots since it was connected, and time since the last boot (or connection). The same for every viewer; see [the bench](08-presets-workspaces.md#the-bench). |
| `▷ ping loop 12/100` | The [command sequence](03-console-and-commands.md#command-sequences) that is running, and its pass. |
| `⚠ 1` | Crash reports. Opens the last one. |
| `● CSV` | A chart is being recorded to CSV (`● CSV ×2` with two recordings). |
| `LOG` | Session log (`● LOG` while saving). |
| brush, `2` | Highlight rules. |
| `ELF ✓` | The `.elf` used to decode crashes. |
| bell | Alerts on or off. It rings when an alert fires, and a red badge counts the alerts you have not seen yet (opening the alerts clears it). |

### Light theme

The theme button switches between dark and light. Each device remembers its own
choice.

![Light theme](../images/overview-light.png)

[← Manual](README.md) · [Next: Consoles and boards →](02-consoles.md)
