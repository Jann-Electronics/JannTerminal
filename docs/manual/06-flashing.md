# 6. Flashing firmware

[← Alerts, colors and logs](05-alerts-colors-logs.md) · [Manual](README.md) · [Next: Crash decoding →](07-crashes.md)

JANN Terminal flashes ESP32-family boards with **esptool**, which is built in, so
nothing else needs to be installed. The board must be connected in the console.
The console's [chip profile](02-consoles.md#chip-profile) must be **ESP32
(auto)**; the exact chip is detected when the flash starts.

Click **⚡** in the console header to open the flash panel. Click it again (or
**CLOSE**) to close it. A flash in progress can't be stopped: the panel stays
open until it ends.

On a wide console (one console at a time in a large window) the panel opens as a
column on the right and the console stays in view, so the board's boot after
flashing can be read live. On a narrower console it covers the console; the
output is kept and shows when the panel closes.

![The flash panel beside the console](../images/flash-column.png)

The panel has three tabs: **SINGLE BIN** and **FULL FLASH** write firmware, and
**TOOLS** reads the partition table, backs up and erases the flash
([below](#tools-backups-and-erasing)).

## Single binary

Writes one `.bin` file.

![Single binary](../images/flash-single.png)

1. Choose the target:
   - **FIRMWARE** at `0x10000`;
   - **FILESYSTEM** (LittleFS / SPIFFS image) at `0xc90000`;
   - **CUSTOM**, which lets you type any address.
2. Drop the `.bin` on the box (it lights up while you drag over it), or click it
   to choose the file.
3. Choose the flash baud (921600 by default, the fastest) and click
   **FLASH NOW**.

## Full flash

Writes a complete image: bootloader, partition table, OTA data, application and
filesystem.

![Full flash](../images/flash-full.png)

Each row has an editable address. The bootloader's says **auto**: it goes where
the detected chip expects it; type an address only to override that. Drop each
file on its row, or click the row to choose it. Bootloader,
partitions and firmware are required. OTA data and filesystem are optional.

### From a build folder

**FROM BUILD FOLDER…** fills every row at once from your project's build:

![Files and addresses taken from an ESP-IDF build](../images/flash-build.png)

- **ESP-IDF:** pick the project folder or its `build` folder. The app reads
  `flasher_args.json`: each file with its address, as `idf.py flash` writes
  them, plus an extra image (SPIFFS, LittleFS, FAT) flashed with the project.
- **PlatformIO:** pick the project folder (the environment with the newest
  build is used) or `.pio/build/<env>`. It takes `bootloader.bin`,
  `partitions.bin` and `firmware.bin`; the addresses come from `idedata.json`
  when it is there (the PlatformIO IDE writes it), else the bootloader's stays
  **auto**. `boot_app0.bin` (OTA data) lives in the PlatformIO framework, not in
  the build, so it is not flashed.
- The `.elf` of the same build is loaded into the console for
  [crash decoding](07-crashes.md), so it always matches the firmware on the
  board.
- In Chrome, Edge and the desktop app, the folder is **read again on every
  FLASH NOW** (↻): rebuild and flash, with the files, the addresses and the
  `.elf` of the new build. Other browsers read it once: pick it again after a
  rebuild.
- The line above the rows shows the build (`ESP-IDF · motor-fw · motor-fw.elf`)
  and any warning. **×** stops reading the folder (the files stay); picking a
  row by hand does the same.

## Remembered files

The app remembers the file chosen for each target, per console.

- **FIRMWARE** and **FILESYSTEM** are the same slots in both modes. A file chosen
  in Single mode is already there in Full mode, and removing it removes it from
  both.
- When the browser allows it (Chrome / Edge, and the desktop app), the file is
  **re-read from disk on every flash**, shown with the ↻ icon. Rebuild your
  firmware and click **FLASH NOW** again: you always flash the latest build
  without picking the file again.
- **×** removes a remembered file.

## Several boards at once

To put the same firmware on more boards, connect each one in its own console
and set them to the same chip profile. Under the files, **ALSO FLASH** lists
those consoles; click the ones to flash too (**ALL** picks every one). The
button becomes **FLASH 3 BOARDS** (or as many as you picked).

![Flashing two boards at once](../images/flash-batch.png)

- The files, addresses and baud of the console where you click are used for
  all of them. The boards flash at the same time, each on its own port.
- Each picked console opens its own flash panel with its esptool output,
  marked **Batch: flashing the firmware picked on …**.
- A list under the files shows how each one went: **FLASHING…**, **✓ DONE**
  or **✗ FAILED**. One board failing does not stop the others.
- A crossed-out name is a console that is not connected or is busy with
  another flash job: it is skipped.

## While flashing

- The esptool output scrolls in the panel. At the end it shows
  **✓ FLASH SUCCESSFUL** or **✗ FLASH FAILED — CHECK OUTPUT**.
- The serial port is released for esptool and **reconnected automatically** when
  it finishes, so you see the new firmware boot.
- **Other viewers** see the console locked with **REMOTE FLASHING…** and a
  read-only panel with the live progress. Connecting, disconnecting and sending
  commands to that board are blocked until it finishes.

## Tools: backups and erasing

The **TOOLS** tab works on what is already on the board's flash. Every action
resets the board into its bootloader, like a flash, and restarts it when done;
while it runs the console is locked the same way.

![Flash tools](../images/flash-tools.png)

- **READ PARTITION TABLE** reads the table at `0x8000` and lists each partition
  with its type, address and size. Every viewer of the board gets the list, and
  it stays until the console is closed.
- **READ** on a partition backs it up into a `.bin` (for example `nvs`, to keep
  the board's settings and calibration before testing something).
- **ERASE** on a partition erases only that region. It asks first and says what
  is lost: erasing **nvs** resets the saved settings and Wi-Fi credentials but
  keeps the firmware; erasing an **app** partition leaves the board unable to
  boot from it until it is flashed again.
- **READ CORE DUMP** reads the crash the firmware saved on the flash and opens
  its decoded report (see [Core dump from the flash](07-crashes.md#core-dump-from-the-flash)).
- **BACKUP ENTIRE FLASH** reads the whole flash, as large as the chip reports
  (4 MB, 16 MB…). On a large flash it takes a few minutes; the progress shows
  in the output.
- **ERASE ENTIRE FLASH** erases everything, bootloader included. The board does
  not boot until you flash it again.

A read stays on the server until the next read or until the console closes.
**SAVE .BIN** saves it: in the desktop app with a *Save as* dialog, in a browser
or a phone as a download. To put a backup back, flash it with **SINGLE BIN** →
**CUSTOM** at the address it was read from (`0x0` for a full backup).

The flash baud selector also sets the speed of reads. If a read or an erase
fails to connect, the same advice as for flashing applies (see
[Troubleshooting](10-reference.md#troubleshooting)).

[← Alerts, colors and logs](05-alerts-colors-logs.md) · [Manual](README.md) · [Next: Crash decoding →](07-crashes.md)
