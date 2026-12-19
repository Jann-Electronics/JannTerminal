# JANN Terminal — Product

## What it is

A serial monitor, plotter and flasher for ESP32 boards (and any other serial device). One executable: it opens as
a desktop window, and the same session can be opened from any browser or phone on the network.

## Who uses it

- **Firmware developers** working with one or several ESP32 boards on a bench: reading logs, sending commands,
  flashing and decoding crashes without switching tools.
- **Test benches and long runs:** several boards connected for hours, sometimes on a headless Raspberry Pi, watched
  from another PC or a phone.
- **Claude and scripts**, through the app's MCP server and the command line tool (`tools/jann_cli.py`).

## What it is for

- Read several boards at once, and keep reading when a board is unplugged and plugged back in.
- Turn noisy logs into something readable: filters, highlights, alerts and live charts from `name: number` lines.
- Find out why a board crashed: panics decoded with function, file and line from the `.elf`.
- Flash a binary or a full image in one click, with the files re-read from disk every time.

## Principles

- **One server, many viewers.** The server owns the ports and the shared state; every window, browser and phone is
  a client and sees the same thing. Nothing about the boards lives only in one page.
- **Never lose output.** Reading a board must not stop or block because of the UI, a slow viewer or the disk.
- **Real hardware is sensitive.** Flashing, resets and disconnects act on real boards: they are explicit actions,
  never side effects.
- **Works offline and self-contained.** One executable with the UI embedded; no installer, no internet needed.
- **Usable at phone width.** Every feature works in a small window, in a single column (see `DESIGN.md`).
