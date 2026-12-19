# 3. Console and commands

[← Consoles and boards](02-consoles.md) · [Manual](README.md) · [Next: Filters and charts →](04-filters-and-charts.md)

## Reading the output

The console header holds the controls you use all the time:

| Button | What it does |
|--------|--------------|
| **Pause** | Freezes what you see. Data keeps arriving, and is still filtered, charted and logged. The button counts the lines waiting (`▷ +120`). Click it again to catch up. |
| **Auto-scroll** | Follow the newest line. It turns off by itself when you scroll up to read, and back on when you return to the bottom. |
| **Search** | Find text in the console (also **Ctrl+F**). |
| **Clear** | Empty this console's buffer, for every viewer. |
| **VIEW ▾** | Display options. See below. |

Each console keeps its last 5000 lines: filters, CSV snapshots and charts work
on them, and anyone who opens the app later or reloads the page gets them. To
keep more or fewer, see
[Console history](05-alerts-colors-logs.md#console-history).

**Copying text:** select with the mouse and press **Ctrl+C**. On a touch screen,
press and hold, then drag to select. The console is read-only: typing goes to the
command input, never to the board by accident.

### VIEW options

![VIEW menu](../images/view-menu.png)

- **ANSI:** render the board's colors (ESP-IDF logs color I/W/E levels).
- **TIME:**
  - **OFF**;
  - **CLOCK:** arrival time of each line, to the millisecond;
  - **Δt:** time since the previous line in this tab, useful to check how often
    something is printed.
- **ECHO:** show the commands you send, in yellow.
- **FONT:** size of the console text. **Ctrl + mouse wheel** over the console,
  or **Ctrl + / Ctrl −**, also work, and **Ctrl+0** resets it. Each device keeps
  its own size.

### Search

![Search](../images/search.png)

Every match is highlighted, and the counter shows `current / total`.

- **Enter** or **↓** goes to the next match; **Shift+Enter** or **↑** to the
  previous one. **F3** also works.
- **W**: whole word. **.\***: regular expression. **Aa**: case sensitive.
- **Esc** closes the search.

## Sending commands

Type in the input at the bottom and press **Enter** or **SEND**. The console's
**LINE END** setting is appended (CR+LF by default). **↑ / ↓** browse your
history, and the clock button lists it.

## Quick commands

Quick commands are buttons for the commands you send all the time. Show or hide
the row with the bookmark button in the input bar.

![Quick commands](../images/commands.png)

- **Click** a button to send its command.
- **+** adds one. It takes the text already typed in the input, if any.
- **Edit:** click the pencil button on the right to enter edit mode. Every
  button then shows a pencil and an **×**. Click a button to edit its name and
  command, or **×** to delete it. Click **✓** (or press Esc) when done.
- **Shortcut:** right-click a button, or press and hold it on a touch screen,
  to edit it directly.

![Editing quick commands](../images/quick-edit.png)

Quick commands belong to the console. They are shared with other viewers and
saved in presets.

## Broadcast

Broadcast sends one command to several boards at once, for example to read the
status of every board on the bench.

Click the **broadcast** button in the header (on a phone: ☰ → **Broadcast**). A
bar opens above the console tabs:

![Broadcast bar](../images/broadcast.png)

- **SEND TO** lists every console. It starts with the connected ones selected.
  Click a console to add or remove it, and **ALL** to select or clear all of them.
- The bar has its **own input and history**, separate from each console's.
- **SEND ×N** sends to the N selected consoles that are connected. Each board
  gets the command with its own line ending, and each console echoes it.
  Disconnected consoles and consoles being flashed are skipped.
- Close the bar with **×**, **Esc** or the header button.

![Broadcast in action](../images/broadcast.gif)

## Command sequences

A sequence sends commands one after another, with waits, and repeats them: for
example, reboot the board and wait for `ready`, 100 times. Open **⚙ → SEQ**.

![Command sequences](../images/sequences.png)

Each sequence is a list of steps:

| Step | What it does |
|------|--------------|
| **SEND** | Sends a command, with the console's line ending. |
| **WAIT** | Waits a number of milliseconds. |
| **WAIT FOR** | Waits until a line contains a text (or matches a regular expression, with **regex**), for at most the time given. It looks at the lines that came after the last command sent, so an answer that comes fast is not missed. |

- **REPEAT** runs the steps that many times. `0` repeats them until you stop it.
- **Stop when a WAIT FOR is not seen:** on, the run ends at the first text that
  does not come in time. Off, that pass counts as failed and the next one
  starts, so a long test reports how many passes failed.
- **RUN** starts it on the board, **STOP** ends it. While it runs, the status bar
  shows its name and pass (`▷ reboot loop 12/100`); click it to open the panel.
- When it ends, the panel keeps the last run: done, stopped, or where it failed
  (`pass 37, step 2: "ready" not seen in 10 s`).

The app runs the sequences, not the page: a run goes on with the browser or the
phone closed, and every viewer sees the same progress and can stop it. The
sequences are part of the console's setup, so presets and workspaces carry them.

A sequence only sends text. It does not flash, reset or disconnect the board;
for a reboot, send the firmware's own command (`sys -reboot`, `restart`…).
Disconnecting the board or closing the console ends the run. If the board drops
for a moment (a reboot over native USB) and comes back by itself, the run waits
for it. Pair a long run with [the bench](08-presets-workspaces.md#the-bench),
which counts the boots and crashes, and a [session log](05-alerts-colors-logs.md#session-log).

[← Consoles and boards](02-consoles.md) · [Manual](README.md) · [Next: Filters and charts →](04-filters-and-charts.md)
