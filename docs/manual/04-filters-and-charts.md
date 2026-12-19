# 4. Filters and charts

[← Console and commands](03-console-and-commands.md) · [Manual](README.md) · [Next: Alerts, colors and logs →](05-alerts-colors-logs.md)

## Filters

A filter is a **sub-console**: a tab that shows only the lines matching a
pattern. **ALL** always shows everything.

![Filter tabs and the new-filter form](../images/filters.png)

Click **+** after the last tab, type the pattern, and press **Enter** or **OK**.
The options are:

| Option | Meaning |
|--------|---------|
| *(none)* | The line contains the text (ignoring case). |
| **W** | Whole word: `pid` does not match `rapid`. |
| **.\*** | Regular expression (JavaScript syntax), e.g. `temp=\d+`. |
| **Aa** | Case sensitive. |
| **⊘ ALL** | Hide matching lines from the ALL tab. They still show in this filter's tab. Useful for silencing chatty logs. |

Each tab shows how many buffered lines match. Filters apply to the whole buffer,
so a new filter immediately shows past lines too.

On each filter tab:

- **chart icon:** turn its chart on or off;
- **eye:** hide its lines from ALL;
- **pencil:** edit;
- **×:** delete.

Filters belong to the console. They are shared with other viewers and saved in
presets.

## Charts

Any filter can plot the numbers in its lines. The app finds every `name: number`
or `name=number` pair. For example, this line gives three series:

```text
D (107380) IMotor: Channel 0 -> Current: 0.0470 A - Filtered: 0.0482 A - Raw: 375
```

The series are `Current`, `Filtered` and `Raw`. With a plain-text filter, the
app reads from where the filter matches on, so the log prefix (time, level) is
left out. The filter text itself can be a name: a filter `Env: Temperature` on
`Env: Temperature: 29.06 °C - Humidity: 37.64 %` plots both `Temperature` and
`Humidity`.

Click the chart icon on the
filter tab and the console splits into text and chart. Drag the line between
them to give the chart more or less room, and double-click it to go back to the
default. Each device remembers the split of each console.

![From a filter to a live chart](../images/filter-chart.gif)

If the filter's lines have no `name: number` pairs, the chart says
**No plottable data** and explains the expected format.

![Chart with cursors A and B and the slope between them](../images/chart.png)

### Toolbar

| Control | What it does |
|---------|--------------|
| **Pause** | Freeze the chart to look at it. Data keeps arriving, and on resume the chart catches up from the console buffer. |
| **Expand** | The chart takes the whole console (the text is hidden). Click again to split. |
| **Y AUTO / MANUAL** | Automatic Y range, or a fixed range: **MANUAL** shows a min and a max box to type it. |
| **PTS** | How many points the window shows (10–5000). |
| **Hz** | How many points per second are arriving. |
| **TRIG** | Trigger capture. See below. |
| **EXPORT ▾** | PNG image, CSV snapshot or CSV recording. See below. |
| **series chips** | Click to hide or show a series. Hiding a series with another scale (like `Raw` above) lets the others fill the chart. In a narrow console, the chips become a **SERIES ▾** list with a checkbox per series. |

**Hover** the chart to read every series at that point (on a phone, touch and
drag).

### Measuring: cursors A and B

Click the chart to place cursor **A**, then click again for **B**. The bar below
shows the time between them (**Δt**) and the number of points. A third click
starts again with a new A. **×** or **Esc** clears the cursors. Pause the chart
first if the signal moves too fast to click.

With both cursors placed, the table under the chart switches to **A–B**. For
each series it shows:

| Column | Meaning |
|--------|---------|
| **A**, **B** | The value at each cursor. |
| **Δ** | The change from A to B. |
| **slope /s** | How fast the series changes, in units per second. It is a least-squares fit over every point between A and B, on their real arrival times, so one noisy point at either end does not throw it off. |
| **R²** | How straight the data is: `1` means perfectly linear, values near `0` mean the slope says little (noise, or a curve). |

The fitted line of each visible series is drawn dashed between A and B, so you
can see what the slope describes. The **STATS** and **A–B** buttons in the bar
switch the table between the window statistics and this one.

### Statistics

Without cursors (or with **STATS** selected), the table under the chart shows
**last, min, max, avg and σ** (standard deviation) for each series, over the
points in the window. Change **PTS** to change the window.

### Trigger

Like an oscilloscope, the trigger catches the moment a signal crosses a level.

![Trigger settings](../images/chart-trigger.png)

1. Click **TRIG**.
2. Choose the **series**, the **edge** (↑ rising, ↓ falling or ↕ both) and the
   **LEVEL**. A dashed line shows the level on the chart.
3. **PRE %** is how much of the window is kept from before the trigger point.
4. Click **ARM**. The state shows **armed…**, then **capturing…** when the level
   is crossed. When the window is full, the chart freezes with the event in
   place and shows **triggered**.

**DISARM** cancels a trigger that is waiting.

### Exporting

![Export menu](../images/chart-export.png)

- **PNG IMAGE:** the chart as it looks now, with a title.
- **CSV SNAPSHOT:** every matching line still in the console buffer, with one
  column per series.
- **RECORD CSV:** writes every new matching line to a CSV file until you stop it.
  The button turns into **● REC** and the status bar shows **● CSV**. Several
  recordings can run at once.

CSV files have the columns `time, elapsed_s, <series…>`. `time` is the moment
each line arrived, to the millisecond. The columns are fixed by the first line
recorded. A series that shows up later is not recorded, and you are told when
the recording stops.

Where the files go:

| | Desktop app | Browser |
|-|-------------|---------|
| **PNG image**, **CSV snapshot** | A *Save as* dialog. | Downloaded by the browser, on the device you are using. |
| **Record CSV** | A *Save as* dialog. | Written on the machine running the app, in its Desktop folder (the recording runs there). |

[← Console and commands](03-console-and-commands.md) · [Manual](README.md) · [Next: Alerts, colors and logs →](05-alerts-colors-logs.md)
