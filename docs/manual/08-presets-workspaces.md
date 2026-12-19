# 8. Presets, workspaces and the bench

[← Crash decoding](07-crashes.md) · [Manual](README.md) · [Next: Remote access and phones →](09-remote-and-mobile.md)

Presets and workspaces save setups so you do not build them again:

| | Preset | Workspace |
|-|--------|-----------|
| **Covers** | One console's setup | Every console at once |
| **Contains** | Filters and charts, colors, quick commands, command sequences, serial settings, alerts, view, chip | Each console's name and setup, plus the board it uses |
| **Use it to** | Set up a console for a kind of board ("motor controller") | Restore a whole bench ("3 boards of test bench A") |

Both are stored in the app, so every viewer sees the same list. Both can be
exported to a file and imported on another computer.

## Presets

Open **⚙ → PRESETS**.

![Presets](../images/settings-presets.png)

- **SAVE THIS CONSOLE AS PRESET:** type a name (the console name is used if you
  leave it empty), tick the parts to save, and click **SAVE PRESET**.
- **APPLY** replaces those parts of this console with the preset's. Parts the
  preset does not contain are kept. Serial settings apply on the next connection.
- **EXPORT** saves the preset as a `.jann-preset.json` file.
- **DELETE** removes it from the library.
- **IMPORT FILE…** adds a preset file to the library. Profile files exported by
  older versions (`.jann-profile.json`) work too.

When the library has presets, **+** (add a console) offers **Empty console** or a
new console **from a preset**, already set up:

![New console from a preset](../images/add-console.png)

Font size and alert sound are not part of presets, because each device keeps its
own.

## Workspaces

Click the **workspaces** button in the header (on a phone: ☰ → **Workspaces**).

![Workspaces](../images/workspaces.png)

- **SAVE:** type a name and save every console: names, setups, and the board
  each one is connected to.
- **LOAD** replaces the current consoles with the workspace's. If boards are
  connected, the app asks first, because they will be disconnected. Then it
  **connects the boards that are plugged in by themselves**, recognizing each one
  by its USB identity (even if its COM number changed), or by port name.
- After loading, a report lists each console as *connected*, *board not found*
  or *no board*.
- **EXPORT FILE…** saves the current consoles as a `.jann-workspace.json` file.
- **IMPORT FILE…** reads a workspace file and shows its name and consoles.
  Click **LOAD THIS WORKSPACE** to load it, as with **LOAD**.

## The bench

The **bench** button in the header (on a phone: ☰ → **Bench**) shows every
board in one place, from the moment it was connected:

![The bench](../images/bench.png)

- **UP:** time since the last boot, or since it was connected if no boot was
  seen yet.
- **BOOTS:** boots seen in the output (the ROM's `rst:` line), with the count by
  reset reason under them: `POWERON ×1 · TG1WDT_SYS_RESET ×3`.
- **CRASHES**, **BROWNOUT** (the power dipped) and **RECONN.** (the board
  dropped and came back by itself).
- The last line the board sent, and how long ago.

The app counts these, so every viewer sees the same numbers, and they keep
counting with the panel closed. They start again when you connect the board,
or with **RESET COUNTERS** (for every board; the consoles and their crash lists
are not touched). Click a board to show its console.

**EXPORT REPORT…** saves a Markdown file: a table with every board, then each
one's resets, the crash reports in its console and its last line. Use it to
close a test run.

[← Crash decoding](07-crashes.md) · [Manual](README.md) · [Next: Remote access and phones →](09-remote-and-mobile.md)
