# 7. Crash decoding

[← Flashing firmware](06-flashing.md) · [Manual](README.md) · [Next: Presets, workspaces and the bench →](08-presets-workspaces.md)

When an ESP32 crashes, it prints a panic report (`Guru Meditation Error…`,
`abort()`, a watchdog, a stack overflow…) with a backtrace of raw addresses.
JANN Terminal detects that report, collects it, and opens it in a window. With
the firmware's `.elf` loaded, every address becomes **function, file and line**.

![A crash arrives](../images/crash.gif)

## Loading the .elf

The quickest way: **drag the `.elf` file onto the console**. The console shows
*"Drop an .elf to decode this console's crashes"* while you drag.

You can also open **⚙ → ELF** (or click **ELF** in the status bar) and drop it on
the box there, or click the box to choose it. Use the `.elf` from your build, for
example `build/<project>.elf` (ESP-IDF) or `.pio/build/<env>/firmware.elf`
(PlatformIO).

![ELF section](../images/settings-elf.png)

- The status bar shows **ELF …** while it is indexed, **ELF ✓** when ready, and
  **ELF ✕** if the file could not be read.
- In the desktop app, an `.elf` **chosen with the box** is used from where it is:
  when you rebuild the firmware, the next crash picks up the new file by itself.
  A dragged `.elf` is copied, so drag it again after rebuilding.
- **REMOVE** detaches it.

The `.elf` belongs to the console and is remembered between sessions.

## The crash report

![Crash report](../images/crash.png)

- **Title:** the reason (for example `LoadProhibited`), the time, and the faulting
  address.
- **STACK:** the program counter (`PC`) and every backtrace frame (`#0`, `#1`…),
  with function, source file and line. Frames from your application are marked
  in color.
- **RAW OUTPUT:** the report exactly as the board printed it.
- **‹ ›** browse the last 10 crashes of this console.
- **COPY** copies the whole report as text, to paste into an issue or a chat.

The app also warns you when the decoding cannot be trusted:

- **No .elf loaded:** you see addresses only.
- **The .elf does not match:** the firmware prints its ELF SHA256 when it
  crashes. If it differs from the loaded `.elf`, the decoded lines may be wrong.
  Load the `.elf` of the firmware that is actually running.

After a crash, the status bar shows **⚠ N**. Click it to reopen the last report.
The decoded stack is also written to the [session log](05-alerts-colors-logs.md#session-log),
if one is running.

Crash decoding needs a chip profile that supports it (the ESP32 family).

## Core dump from the flash

A crash nobody was watching (a board on a long run, or not connected when it
failed) can still be read if the firmware saves a **core dump** to its flash. In
ESP-IDF that is `CONFIG_ESP_COREDUMP_ENABLE_TO_FLASH` (ELF format, the
default), with a `coredump` partition in the partition table. For other
frameworks, check that the firmware saves core dumps to the flash: **READ
PARTITION TABLE** shows whether there is a `coredump` partition.

Open **⚡ → TOOLS** and click **READ CORE DUMP**. The board is reset into its
bootloader, the `coredump` partition is read and the board restarts. The report
opens in the same window as a serial crash, titled **CORE DUMP**:

![Core dump report](../images/crash-coredump.png)

- **STACK:** the crashed task's `PC` and its backtrace (Xtensa chips: ESP32,
  ESP32-S2, ESP32-S3), decoded with the console's `.elf` like a serial crash.
  On RISC-V chips (ESP32-C3, C6, H2…) it shows `MEPC` and `RA`.
- **CORE DUMP SUMMARY:** the chip, the crashed task, the exception, the panic
  message (`assert failed…`, `abort()`), the backtrace addresses, the tasks and
  the ELF SHA256 of the firmware that crashed, checked against the loaded
  `.elf`.

It opens only on the device that asked for it, without the crash alert, and it
stays in the console's list of crashes (**⚠ N**) for every viewer.

The partition is also kept as a `.bin`: **SAVE .BIN** saves it, for
`idf.py coredump-info -c <file.bin> --core-format raw`, which also shows every
task's stack. The core dump stays on the flash until the next crash replaces it:
**ERASE** on the `coredump` row of the partition table clears it, so the next
read only finds a new crash. If the partition is empty, the panel says **NO CORE
DUMP STORED ON THE BOARD**.

[← Flashing firmware](06-flashing.md) · [Manual](README.md) · [Next: Presets, workspaces and the bench →](08-presets-workspaces.md)
