# 9. Remote access and phones

[← Presets, workspaces and the bench](08-presets-workspaces.md) · [Manual](README.md) · [Next: Reference →](10-reference.md)

## Opening the app from another device

The app listens on the local network. From any PC, tablet or phone on the same
network, open the address shown in the header:

- **by name:** `http://<hostname>.local:8081` (announced with mDNS, so you do not
  need to know the IP);
- **by IP:** `http://192.168.x.x:8081`.

Click a badge in the header to copy it. On small screens the address is in the
status bar.

A typical setup is a Raspberry Pi (or any PC) next to the boards, running in
[server mode](01-getting-started.md#running-the-app), and everyone opening it
from their own computer or phone.

> **Security:** without a PIN, anyone on the network can see and control the
> consoles, flash boards included. On a shared network, set a
> [PIN](#access-pin-and-devices). To keep the desktop app local-only, start it
> with `JANN_LOCAL_ONLY=1`.

## Access: PIN and devices

The **access** button in the header (a padlock; on a phone: ☰ → **Access**)
shows who has the app open and lets you protect it with a PIN.

![Access](../images/access.png)

**Protection.** Off by default: anyone on the network can open the app. Type a
PIN (4 to 32 characters) and **SET PIN**:

- Every other device must enter the PIN once. It stays signed in (a year, or
  until you sign it out or change the PIN).
- The computer running the app never asks for it: the desktop window and a
  browser on that same machine always get in.
- **CHANGE PIN** signs every other device out. **REMOVE PIN** opens the app to
  the network again.
- After 5 wrong PINs, that address waits 30 seconds before trying again, and
  longer after more.
- On a headless server (a Raspberry Pi), start it with `JANN_PIN=1234` to set
  the PIN without a screen. Only a hash of the PIN is kept.

With or without a PIN, the app refuses requests sent by other websites open in
a browser, so a web page can't send commands to your boards.

A device without the PIN sees this screen instead of the app:

![The PIN screen](../images/access-pin.png)

**Connected now** lists every page with the app open (this computer, browsers,
phones) with its address, since when, and which console it is looking at, plus
the [Claude and command-line](11-claude-and-cli.md) clients that made a request
in the last two minutes.

**Signed in** (with a PIN) lists the devices that entered it. **SIGN OUT** ends
one; that device sees the PIN screen right away. **SIGN OUT EVERY OTHER DEVICE**
ends all but yours. On a device signed in from the network, **THIS DEVICE ›
SIGN OUT** signs it out.

## What every viewer shares

Everything about the boards is shared live, without reloading:

- serial output, connection state, console names, and adding or closing consoles;
- each console's setup: filters, charts, colors, quick commands, command
  sequences, serial settings, alerts, view, chip;
- clearing a console, and the commands sent (they show in everyone's echo);
- flashing in progress (progress and lock) and crash reports;
- session logs, CSV recordings and `.elf` files, which run on the server.

Each device keeps its own:

- theme, font size, alert sound on/off, one-or-all view;
- which tab and filter it is looking at, pause and scroll.

If the connection drops (Wi-Fi, a phone locking its screen, switching apps), the
page reconnects by itself and fills in the lines it missed.

## Phones and small windows

Below 768 px wide (phones, or a narrow window on a PC), the layout changes to
leave the space to the console:

- One console at a time. The console tabs stay at the top.
- The console header and filter tabs move into a **side menu**. Open it with the
  menu button at the left of the status bar.
- The app's own panels (**Broadcast**, **Workspaces**, **Bench**, **Access**,
  **Theme**) are at the end of that menu, under **APP**.
- Settings open in the **same side column**, with **‹** to go back to the menu.
- With a chart on, a button in the status bar switches between **text and
  chart**.

![Phone: console, menu, chart and settings](../images/mobile.png)

![Phone side menu](../images/mobile-menu.gif)

Touch gestures:

- **Select text:** press and hold on a line, then drag. Tapping the console never
  opens the keyboard.
- **Rename a console:** press and hold its tab.
- **Close a console:** select its tab first, then tap its **×**.
- **Edit a quick command:** press and hold it.

[← Presets, workspaces and the bench](08-presets-workspaces.md) · [Manual](README.md) · [Next: Reference →](10-reference.md)
