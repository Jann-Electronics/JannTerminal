# 2. Consoles and boards

[← Getting started](01-getting-started.md) · [Manual](README.md) · [Next: Console and commands →](03-console-and-commands.md)

## Consoles

A **console** is one board's window: its output, filters, charts, commands and
settings. The app starts with one console.

- **Add:** click **+** in the app header (in a small window, at the end of the
  console tabs). Up to 8 consoles. If you have saved
  [presets](08-presets-workspaces.md#presets), **+** asks whether you want an
  empty console or one set up from a preset.

  ![Add a console](../images/add-console.png)

- **Rename:** double-click the tab (or the console's title in the side-by-side
  view), or press and hold the tab on a touch screen. The name is shared with
  every viewer and used in logs, toasts and crash reports.
- **Close:** the **×** on the tab (or on the console's title in the side-by-side
  view). If a board is connected, the app asks first. Closing a console
  disconnects its board and drops everything that belonged to it: session log,
  CSV recordings, `.elf` and settings. The last console cannot be closed.
- **One or all:** with two or more consoles, the view buttons in the header
  switch between **one console at a time** (the tabs switch) and **all consoles
  side by side**.

### Side-by-side view

All consoles share the window in a grid: two columns, or three for five or more
consoles on a wide screen.

- The console tabs are hidden. Each console shows its **title** at the left of
  its header instead: the connection dot, the name and **×**.
- **Drag the border** between two consoles to make one bigger. Double-click a
  border to give them all the same size again. Each device remembers the sizes.
- The keyboard shortcuts (**Ctrl+F**, font size, **Esc** on a chart) act on the
  last console you clicked.

## Connecting a board

Click **CONN** in the console header. The port list opens and refreshes by
itself, so plugging a board in makes it appear. There is no scan button.

![Port selection](../images/port-select.png)

Click a port to connect right away with the console's
[serial settings](#serial-settings). Ports used by another console are marked
**IN USE** with that console's name and cannot be picked.

Once connected, **CONN** becomes **DISC**, and the status bar shows the port,
baud and frame.

### Unplugged boards

If the cable is pulled, the console shows a notice and the button changes to
**RECON…**. When the board is plugged back in, the app reconnects by itself.
It recognizes the board by its USB identity (VID, PID and serial number), even
if Windows gives it a different COM number. Click **RECON…** to stop waiting.

Disconnecting with **DISC** is treated as intentional, and the app does not
reconnect.

## Serial settings

Open **⚙ → SERIAL**, or click the port in the status bar.

![Serial settings](../images/settings-serial.png)

| Setting | Notes |
|---------|-------|
| **CHIP** | What the board is. See [Chip profile](#chip-profile). |
| **LINE END** | Appended to every command you send: CR+LF, LF, CR or NONE. |
| **BAUD** | Any value from 50 to 10,000,000. Common rates are suggested. |
| **FIND THE SPEED** | With the board connected: finds the baud it talks at. See [Unknown speed](#unknown-speed). |
| **DATA BITS / PARITY / STOP BITS** | 5–8 bits; parity None, Even, Odd, Mark or Space; 1, 1.5 or 2 stop bits. |
| **FLOW** | None, RTS/CTS, XON/XOFF or DSR/DTR. |
| **CONNECTION** | How the board is plugged in. It sets DTR / RTS and what RESET and BOOT do. See [Connection](#connection). |
| **BOARD** | **RESET** reboots the board; **BOOT** reboots it into its bootloader (download mode). |
| **LINES** | The DTR / RTS levels now. **MANUAL** shows buttons to set them by hand. |

Baud, frame and flow apply to the next connection. Disconnect first to change
them.

### Unknown speed

If the console shows garbage, the baud is wrong. Click
**FIND THE SPEED**: the app listens at the usual speeds in turn (115200,
921600, 460800, 230400, 74880, 57600, 38400, 19200, 9600, 1500000), about
0.7 s each, and keeps the one that reads as clean text. The port is not
closed, so the board is not reset. The board must be printing meanwhile; if it
is quiet, reset it or make it print, then try again. If no speed reads clearly,
the one it had stays. The speed found applies for every viewer and is saved for
the next connection.

### Connection

What the DTR and RTS lines do depends on how the board is
plugged in, so each console has a connection profile. **Auto** (the default)
proposes one from the USB identity, shown next to it once connected; pick
another if it is wrong. The profile sets the lines when the port opens, on every
reconnection (after a reset, a flash or a replug) and after RESET / BOOT.

| Connection | Examples | Lines at rest | RESET | BOOT |
|------------|----------|---------------|-------|------|
| USB-serial chip with ESP auto-reset | CP210x, CH340, CH9102 or FTDI on an ESP32 DevKit | both off | EN pulse | Restart with IO0 low |
| USB-serial adapter, no auto-reset | An adapter wired only to TX / RX / GND | both off | — | — |
| ESP32 USB-Serial/JTAG | C3, C6, H2, S3 on their own USB port (ESP-IDF console, Arduino `HWCDC`) | both off | Chip reset (it does not leave download mode) | Download mode |
| ESP32 USB-OTG (TinyUSB) | S2 / S3 with Arduino `USBCDC` or esp_tinyusb | both on | — | 1200 baud touch |
| Native USB CDC | RP2040, SAMD, Leonardo (32U4), nRF52 | both on | — | 1200 baud touch |
| Arduino AVR | Uno, Nano | both off | DTR pulse | — |

On a USB CDC in the firmware (TinyUSB, native USB) the board prints nothing
while DTR is off, so these profiles keep both lines on. Their lines only lead to
the bootloader, so there is no RESET: send the firmware's own restart command. The speed does not
matter there: **FIND THE SPEED** is off, and 1200 baud is refused, because it
restarts the board into its bootloader. **BOOT** does that on purpose: the port
goes away and comes back as the bootloader, and the console shows
"reconnecting". A device with several CDCs (a terminal and a UART bridge) gives
one port per interface; RESET and BOOT are only on the first one, and FIND THE
SPEED works on the others, where the speed sets the real UART.

![A board with USB in its firmware: both lines on, no RESET](../images/connection-profile.png)

With **MANUAL**, the hint under the DTR / RTS buttons says what the current pair
does on this connection (for example, held in reset). Reconnecting, RESET or
BOOT put the lines back at rest.

## Chip profile

The **CHIP** setting tells the app what the board is. Each profile decides which
features apply:

| Profile | Flash | Crash decoding | Boot counter |
|---------|:-----:|:--------------:|:------------:|
| **ESP32 (auto)** (default): any Espressif board | ✓ | ✓ | ✓ |
| Generic serial | — | — | — |

Choose **Generic serial** for any other device (a GPS, a modem, an Arduino). The
features that do not apply are hidden: the flash button, the ELF section and
indicator, the boot counter, and the crash, brownout and reboot alerts. With
Generic serial, an automatic connection takes a USB-serial chip as an adapter
without the ESP auto-reset circuit.

With **ESP32 (auto)** there is no variant to choose: the exact chip (ESP32, S2,
S3, C3, C6…) is detected when flashing, and the bootloader goes where that chip
expects it (`0x1000` on the ESP32 and ESP32-S2, `0x0000` on the S3, C3 and C6).

The chip is part of the console's settings. It is shared with other viewers and
saved in presets and workspaces.

[← Getting started](01-getting-started.md) · [Manual](README.md) · [Next: Console and commands →](03-console-and-commands.md)
