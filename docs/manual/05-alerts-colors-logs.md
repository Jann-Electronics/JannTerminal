# 5. Alerts, colors and logs

[← Filters and charts](04-filters-and-charts.md) · [Manual](README.md) · [Next: Flashing firmware →](06-flashing.md)

## Alerts

Alerts get your attention when something happens on a board while you look
elsewhere. Open **⚙ → ALERTS**, or click the bell in the status bar.

![Alerts](../images/settings-alerts.png)

- **ALERTS ON / OFF** turns alerts on for this console.
- **SOUND ON / OFF** turns sound on for this device. Each device chooses its own,
  so a phone can stay quiet while the PC beeps.

**Built-in alerts:**

| Alert | Fires when |
|-------|------------|
| **Crash** | The board panics, aborts or a watchdog fires (a crash report arrives). |
| **Brownout** | The ESP32 brownout detector triggers (power dip). |
| **Reboot** | The board boots again (the ROM `rst:` line). |
| **Silence > N s** | The board sends nothing for N seconds. Useful to catch hangs that do not crash. |

Crash, Brownout and Reboot need a chip profile that supports them (the ESP32
family).

**Custom alerts** fire when a line contains your text, for example
`MQTT disconnected`. Type it, choose a sound, and click **ADD**.

Every alert has its own **sound**: Critical, Warning, Info or None. Choosing one
plays it so you can hear it. When an alert fires, a toast shows the line, the
bell in the status bar rings, and the counter next to the rule goes up. A red
badge on the bell counts the alerts you have not seen. It clears when you open
the alerts.
**RESET COUNTERS** sets them back to zero. The same alert does not repeat for a
few seconds, so a flood of lines does not become a flood of sounds.

## Highlight colors

Highlight rules color text in every tab of the console without creating a tab.
Open **⚙ → COLORS**, or click the brush in the status bar.

![Highlight rules](../images/settings-colors.png)

Click **+ NEW RULE**, type the pattern (with **W**, **.\*** and **Aa** as in
filters), and choose:

- **TEXT** and/or **BG** colors;
- **Whole line** or **Only the match**.

The preview shows the result before you save. Each rule has an on/off checkbox,
an edit button and a delete button.

In this example, `mqtt` lines are colored as a whole, and the regular expression
`rpm=\d+` colors only the match:

![Highlighted output](../images/highlights.png)

## Session log

The session log saves **everything** a console receives to a text file: the
lines already in the buffer, then every new line, until you stop it or close the
app. Open **⚙ → LOG**, or click **LOG** in the status bar.

![Session log](../images/settings-log.png)

- **START LOG…** begins. In the desktop app, a *Save as* dialog opens. From a
  browser, the file is saved on the machine running the app, in its Desktop
  folder. The default name is the console name plus the date and time.
- While saving, the status bar shows a pulsing **● LOG**.
- **STOP LOG** closes the file.

The log belongs to the console, not to the port. You can start it before
connecting, and it keeps running across disconnections and reconnections, with
a marker line for each one. Logs are written in the background and closed
properly when the app exits.

Each line starts with the date and time it arrived:
`2026-10-31 14:05:09.123 | I (1234) app: ready`.

### Colors

**Keep colors (ANSI codes)** saves the board's color codes in the file. An
opened log then looks exactly as it did live, but a text editor shows the codes
as `[0;32m`. Without it (the default), the file is plain text. The choice is
remembered on each device and applies to the next log you start.

### Opening a saved log

**OPEN LOG…** (in the same section) shows a `.log` or `.txt` file in a console.
You can also drop the file on a console.

![A saved log opened in a console](../images/log-open.png)

- It opens in this console if it has no board. Otherwise, it opens in a new
  console named after the file.
- It is read-only. Search, filters, charts, highlight colors and the ⚠ crash
  list work on it as on a live board, and every viewer sees it.
- Each line keeps the time it was saved with, so the timestamps, Δt and the
  chart time axis show when it really happened.
- A log saved with colors shows them. A plain log gets the ESP-IDF colors back
  (errors red, warnings yellow, info green).
- Crashes in the file are decoded with the console's `.elf`. They are listed
  under ⚠ without an alert.
- A console keeps its last 5000 lines (see below): for a longer file, those
  are the ones shown, and the status bar says so (`5000/15000 lines`).
- **CLOSE** in the console header (or **CLOSE LOG**) empties the console.
  Connecting a board there closes the log too.

### Console history

**CONSOLE HISTORY** (in the same section) sets how many lines each console
keeps: 1K, 2K, 5K (the default), 10K or 20K. Search, filters, charts, CSV
snapshots and opened logs work on those lines, and a page opened later gets
them all.

- It applies to every console and every viewer, and the app remembers it.
- Fewer lines drops the oldest ones right away, for everyone.
- More lines use more memory, on the machine running the app and in every
  page that shows the consoles.

[← Filters and charts](04-filters-and-charts.md) · [Manual](README.md) · [Next: Flashing firmware →](06-flashing.md)
