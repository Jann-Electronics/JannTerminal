# JANN Terminal: DTR/RTS handling by type of USB connection

Specification to implement in JANN Terminal. Date: 2026-12-07.

## 1. Goal

Replace the free DTR / RTS buttons with **connection profiles**. Each console has a profile that defines:

- the state of DTR and RTS **before opening** the port and on **every reconnection**;
- the sequences of the **RESET** and **BOOT** buttons;
- which features are enabled (for example, "Find the speed").

Problems it solves:

- Boards that enter download mode by accident (DTR stayed active on a converter with auto-reset).
- Boards with native USB (TinyUSB) that show no logs and do not answer the CLI because the console opened with DTR off.
- Reconnections after a reset or a flash that leave the lines in a state other than the expected one.

## 2. Convention

- `DTR=1` / `RTS=1` = line **active**. On a USB-UART converter that puts the pin at 0 V.
- It is the same convention as `ser.dtr = True` in pyserial, and the one esptool uses.
- Sequences use the syntax of esptool's `custom_reset_sequence`: `D` = DTR, `R` = RTS, `W` = wait in seconds, separated by `|`. Example: `D0|R1|W0.1|R0`.

## 3. Why DTR/RTS mean different things

- **USB-UART converter with an auto-reset circuit:** the lines move physical pins (EN and the boot pin: GPIO0 on ESP32/S3, GPIO9 on C3). A wrong combination leaves the board in reset or makes it start in download mode.
- **Built-in USB-Serial/JTAG of the ESP32:** the silicon takes RTS as a core reset and uses DTR to force download mode.
- **Native USB with TinyUSB or another CDC in the firmware:** the firmware decides.
  - In Arduino, DTR means "terminal present": without DTR the firmware drops everything it writes.
  - A specific sequence of the lines, or opening at 1200 bps, restarts it into the bootloader.

## 4. Profiles

| # | Profile | Examples | DTR / RTS on opening | What each line does | Output without DTR? |
| --- | --- | --- | --- | --- | --- |
| 1 | Converter with ESP auto-reset | CP210x, CH340, CH9102, FTDI on an ESP32 / S3 / C3 DevKit | 0 / 0 | RTS alone: EN low (board in reset). DTR alone: boot pin low (download on the next reset). Both equal: nothing | Yes |
| 2 | Converter without auto-reset | Loose adapter with only TX / RX / GND | 0 / 0 | Nothing (unless wired by the user) | Yes |
| 3 | USB-Serial/JTAG of the ESP32 | C3, C6, H2, S3 with `ARDUINO_USB_MODE=1` (`HWCDC`), ESP-IDF USB-Serial/JTAG console, ROM in download mode | 0 / 0 | RTS: core reset (does not read the boot pins again). DTR: takes part in forcing download mode | Yes |
| 4 | USB-OTG with TinyUSB | S2 / S3 with `ARDUINO_USB_MODE=0` (`USBCDC`), esp_tinyusb. | 1 / 1 (DTR first) | DTR = port open. The sequence RTS alone, both, DTR alone, none, or line coding at 1200 bps: restart into the bootloader (if the firmware allows it on that port) | **No** |
| 5 | Native CDC of other MCUs | RP2040, SAMD21/51, ATmega32U4, nRF52 with Arduino or pico-sdk | 1 / 1 (DTR first) | DTR = port open. 1200 bps: bootloader | Generally not |
| 6 | AVR with reset by DTR | Arduino Uno / Nano (16U2 or CH340 with a capacitor to RESET) | 0 / 0 (option: reset on opening) | DTR edge: reset pulse | Yes |

Summary:

- Profiles 1, 3 and 6 are protected by keeping the lines at rest (0/0).
- Profiles 4 and 5 need DTR active to work.

## 5. Behavior of each profile

### Profile 1: converter with ESP auto-reset

- The two-transistor circuit only acts when DTR and RTS differ.
- Safe states at rest: 0/0 and 1/1. Use 0/0, because going from 0/0 to 1/1 means passing through a dangerous intermediate state.
- Holding RTS alone keeps the board in reset.
- Holding DTR alone is not noticed while it runs, but the next reset leaves it in download mode. This is the symptom "the board entered boot mode".
- RTS/CTS flow control always disabled, because it moves RTS on its own.
- Separate DTR and RTS buttons: hidden. Only in advanced mode, with a notice of the resulting state.

### Profile 2: converter without auto-reset

- Lines at 0/0.
- RESET and BOOT disabled.
- If the user wired DTR or RTS to something, they can define their own sequence (see section 8).

### Profile 3: USB-Serial/JTAG of the ESP32

- Same care as profile 1: the peripheral implements the reset by RTS in silicon.
- The output does not depend on DTR.
- The reset by RTS does not read the boot pins again: if the board was left in download mode, a RESET keeps it there. Leaving it takes a watchdog reset (esptool `--after watchdog-reset`) or a physical reset.

### Profile 4: USB-OTG with TinyUSB

- Open with DTR=1 and then RTS=1.
  - Without DTR, Arduino drops everything that is written (`USBCDC::write` requires DTR).
  - Without RTS, `USBCDC` does not count as connected (`bool(Serial)` is false).
- Never activate RTS before DTR: it is the first step of the sequence that restarts into the bootloader.
- When reconnecting after a reset or a flash, apply DTR=1 and RTS=1 again. The port goes away and comes back, and Windows reopens it with the lines off.
- A device can expose several CDCs. Example: terminal on `MI_00`, bridge to a UART on `MI_02`.
  - Each interface is a console with the same profile.
  - BOOT is only offered on the interface that accepts the restart (the terminal's).
- On a CDC that bridges to a UART, the baud rate chosen in the console changes the speed of the real UART.

### Profile 5: native CDC of other MCUs

- Same as profile 4: DTR=1 and RTS=1 on opening and on reconnecting.
- pico-sdk and the Arduino cores for native AVR and SAMD do not send without DTR.
- Opening at 1200 bps sends them to the bootloader: that speed is forbidden except inside the BOOT button.

### Profile 6: AVR with reset by DTR

- By default, open with DTR=0 so it does not reset.
- "Reset on opening" option: activates DTR when connecting, like the Arduino Serial Monitor.

## 6. Automatic detection of the profile

The console proposes a profile from the VID/PID and the USB descriptors.

- The user can change it by hand.
- The choice is saved **per device** (USB serial number `iSerial` + interface number), not per COM number.

| VID:PID | Device | Proposed profile |
| --- | --- | --- |
| 10C4:EA60 | Silicon Labs CP210x | 1 if the chosen chip is an ESP, otherwise 2 |
| 1A86:7523 | WCH CH340 | 1 if ESP; 6 if AVR; otherwise 2 |
| 1A86:55D4 | WCH CH9102 | 1 if ESP, otherwise 2 |
| 0403:6001 / 6010 / 6014 / 6015 | FTDI FT232R / FT2232 / FT232H / FT231X | 1 if ESP, otherwise 2 |
| 303A:1001 | Espressif: USB-Serial/JTAG **or** TinyUSB on an S3 with Arduino | 3 or 4 (see below) |
| 303A:0002 | Espressif S2 (ROM or TinyUSB with Arduino) | 4 |
| 2E8A:000A | RP2040 (pico-sdk, arduino-pico) | 5 |
| 2341:0043 | Arduino Uno R3 (16U2) | 6 |
| 2341:8036 | Arduino Leonardo (32U4) | 5 |

### The ambiguous case 303A:1001

The Arduino core for the S3 defines `USB_PID 0x1001` in TinyUSB mode too, the same PID as the USB-Serial/JTAG. The descriptors tell them apart:

- **USB-Serial/JTAG, profile 3:** product "USB JTAG/serial debug unit", a single CDC plus a vendor interface (class 0xFF) for JTAG.
- **TinyUSB, profile 4:** the product the firmware defined (for example, "My Board"), "TinyUSB CDC" interfaces and sometimes several CDCs.
- **On Windows:** the bus name is read with SetupAPI (`DEVPKEY_Device_BusReportedDeviceDesc`) and the interface number comes from the instance ID (`MI_00`, `MI_02`).

Recommendation for your own firmware: assign it its own PID. Espressif gives its customers PIDs under its VID 303A (repository `espressif/usb-pids`). With that the detection is direct, and the console can know which interface is the terminal and which one the bridge.

## 7. Implementation rules

1. **Set the lines before opening.**
   - The operating system or the driver usually activates DTR and RTS on opening, and that is enough to reset a board of profile 1.
   - In pyserial: assign `dtr` and `rts` before `open()`.
   - In Win32: `fDtrControl` and `fRtsControl` in the same `SetCommState` as the opening.
2. **Change the lines in a safe order.**
   - Profiles 1, 3 and 6: do not leave 0/0 except inside the RESET / BOOT sequences.
   - Profiles 4 and 5: on opening, DTR first and RTS after. On closing, RTS first and DTR after.
3. **Write RTS after changing DTR on Windows.**
   - The Windows CDC driver only sends the state of the lines to the device when RTS is written (that is why esptool repeats RTS).
   - A change of DTR alone may never reach the board.
4. **Apply the profile again on every reconnection.**
   - After a reset, a flash or a deep sleep, native USB ports go away and enumerate again.
   - The console reopens them with the profile's lines, never with the system's.
5. **1200 bps only inside the BOOT button.**
   - On profiles 4 and 5, opening at or changing to 1200 bps restarts into the bootloader.
   - "Find the speed" is disabled on those profiles (the baud rate of a CDC does not affect the communication).
   - On the other profiles, "Find the speed" never tries 1200.
6. **Detect download mode instead of connecting as if nothing happened.**
   - An S3 in download mode shows up as USB-Serial/JTAG, often with another COM.
   - The console shows it as "in download mode" and offers a way out (watchdog reset or physical reset).
7. **Linux: disable HUPCL on profiles 1, 3 and 6.** On closing, the driver drops the lines and can reset the board (`stty -F /dev/ttyUSB0 -hupcl`).
8. **Show the real state of the lines** in each console's bar (for example, DTR on, RTS off).

## 8. RESET and BOOT sequences

All of them start and end in the profile's state at rest.

| Profile | RESET (to the application) | BOOT (to download mode) |
| --- | --- | --- |
| 1. Converter with ESP auto-reset | `D0\|R1\|W0.1\|R0` | `D0\|R1\|W0.1\|D1\|R0\|W0.05\|D0` |
| 2. Converter without auto-reset | Not available (or a custom sequence) | Not available (or a custom sequence) |
| 3. USB-Serial/JTAG | `D0\|R0\|W0.1\|R1\|W0.2\|R0` (does not leave a download mode entered with the boot pin) | `R0\|D0\|W0.1\|D1\|R0\|W0.1\|R1\|D0\|R1\|W0.1\|D0\|R0` |
| 4. USB-OTG with TinyUSB | The CLI's `restart` command | Open at 1200 bps, close and wait for download mode to appear (S3: 303A:1001) |
| 5. Native CDC of other MCUs | The firmware's own command, if it has one | Open at 1200 bps, close and wait for the bootloader |
| 6. AVR with reset by DTR | `D1\|W0.05\|D0` | Does not apply: the bootloader runs after every reset |

Notes:

- Profile 3: RESET goes through 0/0 first because that clears the download mode flag (ESP32-S3 TRM, table 33.4-4; ESP32-C3 TRM, table 30.4-2). If DTR was left active and the flag is still set, the reset starts the chip in download mode.
- Profile 3: the second `R1` of BOOT is esptool's trick to make Windows propagate DTR (rule 3).
- Profiles 4 and 5: the port goes away on restarting. The console changes to "reconnecting" and applies rule 4.
- Each profile must accept a custom sequence for boards with non-standard circuits (profile 2 with DTR or RTS wired, or capacitors on EN that need longer waits).

## 9. Acceptance criteria (bench tests)

A profile is accepted when it passes these tests without the boot counter of `bench_summary` going up unexpectedly.

- [ ] Open and close the console 20 times: zero resets that were not asked for (profiles 1, 3, 6).
- [ ] After opening, the board answers the CLI without touching any line (all).
- [ ] Flash and wait for the reconnection: the CLI answers without clicks (profiles 3, 4, 5).
- [ ] RESET leaves the board running the application; BOOT leaves it in download mode and the console says so.
- [ ] From download mode, the action the console offers goes back to the application (profile 3).
- [ ] "Find the speed" does not restart any board and does not appear on profiles 4 and 5.
- [ ] Device with two CDCs: each interface is recognized separately and BOOT only appears on the terminal.
- [ ] The line indicator in the bar matches the levels the firmware reports.

## 10. Sources

- esptool, Advanced Options (reset by RTS on USB-Serial/JTAG, watchdog-reset): https://docs.espressif.com/projects/esptool/en/latest/esp32c61/esptool/advanced-options.html
- esptool, Boot Mode Selection (DTR/RTS active low, auto-reset): https://docs.espressif.com/projects/esptool/en/latest/esp32/advanced-topics/boot-mode-selection.html
- esptool, Configuration File (syntax of D/R/W sequences): https://docs.espressif.com/projects/esptool/en/latest/esptool/configuration-file.html
- ESP32-S3 Technical Reference Manual, sections 33.3.2 and 33.4 (what DTR/RTS do on USB-Serial/JTAG, reset sequences): https://www.espressif.com/sites/default/files/documentation/esp32-s3_technical_reference_manual_en.pdf
- ESP32-C3 Technical Reference Manual, sections 30.3.1 and 30.4 (the same for the C3): https://www.espressif.com/sites/default/files/documentation/esp32-c3_technical_reference_manual_en.pdf
- espflash, reset.rs (classic and USB-JTAG sequences): https://docs.rs/crate/espflash/4.4.0/source/src/connection/reset.rs
- Code of arduino-esp32 3.3.7: `cores/esp32/USBCDC.cpp` (DTR, restart sequence, 1200 bps) and `variants/esp32s3/pins_arduino.h` (`USB_PID 0x1001`).
