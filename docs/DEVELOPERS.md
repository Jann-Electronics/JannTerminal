# JANN Terminal — Developer Guide

How the code is organized, how the pieces talk to each other, and how to work on
it: running, testing without hardware, adding a chip, building, and regenerating
the docs. For using the app, see the [user manual](manual/README.md).

## Contents

1. [Architecture](#architecture)
2. [Repository layout](#repository-layout)
3. [Running in development](#running-in-development)
4. [Server and window (`desktop/`, Rust)](#server-and-window-desktop-rust)
5. [HTTP and WebSocket API](#http-and-websocket-api)
6. [UI (`ui/`)](#ui-ui)
7. [Chip profiles: adding a board family](#chip-profiles-adding-a-board-family)
8. [Testing without hardware](#testing-without-hardware)
9. [Building and releasing](#building-and-releasing)
10. [Regenerating the documentation images](#regenerating-the-documentation-images)
11. [Conventions](#conventions)

---

## Architecture

```text
 ┌──────────── browser / desktop window (any number of viewers) ──────────────┐
 │  ui/ (Angular, xterm.js + uPlot), built into dist/ and embedded              │
 └──────────▲───────────────────────────▲───────────────────────▲─────────────┘
       REST │ /api/...        WebSocket │ /ws/state       WebSocket │ /ws/{port}
            │                (consoles, setup)          (lines, crashes, flash)
 ┌──────────┴───────────────────────────┴───────────────────────┴─────────────┐
 │  desktop/ (Rust): one executable                                           │
 │   server.rs: axum (HTTP + WebSocket), the UI embedded in the binary        │
 │   ports.rs: one reader thread per port (serialport), reconnect watcher     │
 │   state.rs: consoles, setup, labels ── JSON files in the user data folder  │
 │   logs.rs: writer thread (session logs + CSV) ── crash decoder thread      │
 │   chips.rs (profiles) ── crash.rs (.elf decoding) ── flash.rs (espflash)   │
 │   desktop.rs: the app window (Tauri), only in the desktop build            │
 └────────────────────────────────────────────────────────────────────────────┘
```

- **One server, many viewers.** The server owns the serial ports and all shared
  state. Every page (the desktop window, other browsers, phones) is a client and
  sees the same thing. Nothing about the boards lives only in a page.
- **The desktop app is the same page.** `main.rs` starts the server and opens a
  Tauri window pointing at it (`http://127.0.0.1:<port>/`). `--server` skips the
  window. The window adds what a browser can't: native dialogs and the controls of
  the page's own title bar (`window.rs`).
- **Two builds from one crate.** The default build has the window (feature
  `desktop`, which needs a WebView: WebView2 on Windows, WebKitGTK on Linux).
  `--no-default-features` builds the server only, for a headless Raspberry Pi.
- **One version, one set of scripts.** `package.json` at the root holds the
  version of every binary and every command (`npm run …`). The UI (`ui/`,
  Angular) builds into `dist/` (not versioned), which the executable embeds.

## Repository layout

| Path | What |
|------|------|
| `desktop/src/main.rs` | Entry point: modes (desktop, `--server`, `--demo`), port selection, shutdown. |
| `desktop/src/server.rs` | The HTTP and WebSocket API, and the embedded UI. |
| `desktop/src/state.rs` | The shared state (`Shared`, `PortState`), the console snapshot and persistence. |
| `desktop/src/ports.rs` | Connect, the reader threads, auto-reconnect, crash capture and decoding. |
| `desktop/src/serial.rs` | Opening ports, listing them with their USB identity, DTR / RTS. |
| `desktop/src/link.rs` | Connection profiles: DTR / RTS at rest, RESET / BOOT, detection from the USB identity. |
| `desktop/src/chips.rs` | Chip profiles: everything that depends on the board family (see [below](#chip-profiles-adding-a-board-family)). |
| `desktop/src/coredump.rs` | ESP-IDF core dumps from the flash (ELF format): the crashed task, the cause, the Xtensa backtrace walked through the saved stack. |
| `desktop/src/crash.rs` | Crash parsing (ESP-IDF panic output) and `.elf` decoding (`ElfDecoder`: addr2line + gimli). |
| `desktop/src/flash.rs` | Jobs on the board's flash with espflash: write, erase, read back, read the partition table. |
| `desktop/src/partitions.rs` | The ESP-IDF partition table: parsing, sector alignment, the demo boards' table. |
| `desktop/src/logs.rs` | Session logs and CSV recordings (writer thread). |
| `desktop/src/access.rs` | Access from the network: the optional PIN and its sessions, the guard on every request, the device list. |
| `desktop/src/sequence.rs` | Command sequences: parsing a console's `seq` setup, and the run thread (send, wait, wait for a line, repeat). |
| `desktop/src/logfile.rs` | A saved log opened in a console: parsed back (times, colors) into a read-only port `log-<n>`. |
| `desktop/src/library.rs` | Consoles, presets and workspaces. |
| `desktop/src/window.rs` | The Tauri window: splash, main window and title bar commands. |
| `desktop/src/desktop.rs` | The window's own commands: dialogs, App data and the MCP panel's registration in Claude. |
| `desktop/src/mcp.rs` | The MCP server: `POST /mcp` and the `--mcp` bridge (see [below](#mcp-server)). |
| `desktop/src/claude.rs` | Register the MCP bridge in Claude Code and Claude Desktop (desktop window only). |
| `desktop/src/appdata.rs` | The app's folders on this PC: their size and "Delete app data and exit" (desktop build only). |
| `desktop/src/demo.rs` | Demo mode: simulated boards (see [testing without hardware](#testing-without-hardware)). |
| `desktop/tauri.conf.json`, `capabilities/`, `build.rs` | Tauri setup: which commands the page may call; the version from `package.json`; the app identifier (`JANN_IDENTIFIER`, names the window's data folder). |
| `desktop/splash/` | The splash shown while the window loads (Tauri's own assets: `index.html`, `fondo.png`, `logo.png`, `fonts/`). |
| `ui/` | The UI source (Angular). |
| `package.json`, `angular.json` | The version of every binary, the scripts (`npm run …`) and the UI build. |
| `dist/` | The UI build (`npm run build`), embedded in the executable. Not versioned. |
| `scripts/` | `build-desktop.mjs`: release build, UI + executable → `release/JANN-Terminal…`; `icons.mjs`: the icons from `branding/`; `common.mjs`: what they share (name, version, paths). |
| `branding/` | The source of the app icon (SVG, with a small variant for 16–32 px) and `icons.json`. |
| `desktop/icons/` | The window, taskbar and executable icons, generated by `npm run icons`. |
| `release/` | Generated binaries. Not versioned. |
| `packaging/` | The systemd unit for headless servers (Raspberry Pi). |
| `.github/` | Issue forms and the pull request template. |
| `.github/workflows/build.yml` | CI: Windows and Linux binaries, attached to releases on `v*` tags. |
| `tools/` | Dev tools: documentation capture, and `jann_cli.py` (command line). |
| `docs/` | User manual, this guide, images. |

## Running in development

Needs Node and Rust (`rustup`); on Windows also the MSVC build tools.

```bash
npm install
npm run desktop               # builds the UI, then the server + window
npm run server                # headless, on 0.0.0.0:8081
npm run demo                  # simulated boards, on port 8799
npm test                      # unit tests, UI and Rust (no hardware)
npm run icons                 # the app icons, from branding/
cd desktop && cargo clippy --all-targets   # also with --no-default-features (server only)
```

Restart it for changes to Rust code. In a debug build the UI is read from
`dist/` on disk (in release it is embedded), so after `npm run build` a reload
shows the new UI. While working on the UI, the Angular dev server reloads on
save and proxies `/api` and `/ws` to the server on port 8081:

```bash
npm start                   # http://localhost:4200 (with npm run server running)
```

Environment variables: `JANN_PORT`, `JANN_HEADLESS=1`, `JANN_LOCAL_ONLY=1`, `JANN_PIN`,
`JANN_BROWSER=1`, `JANN_NATIVE_TITLEBAR=1` (see the [reference](manual/10-reference.md#environment-variables)).

The window's page can be inspected from Chrome: start the app with
`WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS=--remote-debugging-port=9222` and open
`chrome://inspect`.

## Server and window (`desktop/`, Rust)

**Shared state.** Everything lives in one `Mutex<Shared>` (`state.rs`). The rule:
never do blocking I/O while holding it (opening or closing a port, waiting for a
thread, sleeping); take what is needed out of the lock and do it after. The
handlers that touch ports run on blocking threads (`spawn_blocking`), not on the
async runtime.

**Ports and readers.** `Shared::ports` holds one `PortState` per serial port ever
opened:

- the open connection (`Conn`: the control half `PortIo` and the reader thread);
- the frame settings `cfg`;
- a `buffer` (the last lines with `seq` numbers: `Shared::settings.buffer`, 5000 by default);
- the WebSocket clients;
- the flashing and reconnect flags;
- the board's `usb_id` (VID:PID:serial);
- crash collection state.

Each port has a reader thread (`ports.rs`). It never blocks on a read: on Windows
`serialport` opens the COM without overlapped I/O, and a read waiting for data
would stall every write (commands, RESET) until its timeout. It asks how many
bytes arrived and reads only those, else sleeps 2 ms. For each line it:

1. appends to the buffer and broadcasts `line` to the port's WebSockets;
2. counts it in the port's `BoardStats` (boots by reason with the chip's boot
   line, brownouts, crashes, the last line);
3. feeds the crash collector and the CSV recordings;
4. hands the chunk to the session log writer.

**Connection profiles** (`link.rs`, spec in `docs/jann-terminal-dtr-rts-spec.md`).
What DTR / RTS do depends on how the board is plugged in, so each console has a
profile: USB-serial chip with the ESP auto-reset circuit, adapter without it,
ESP32 USB-Serial/JTAG, ESP32 USB-OTG with TinyUSB, native USB CDC of other MCUs,
Arduino AVR. The console's choice is `link` in its `serial` setup section
(`auto` by default); `auto` proposes one from the VID:PID and, for 303a:1001
(the S3 Arduino core reuses the USB-Serial/JTAG PID for TinyUSB), from the USB
descriptor's name (`PortEntry::usb_desc`; on Windows the bus-reported
description, read with SetupAPI). Unknown descriptor: USB-Serial/JTAG, the safe
guess for the hardware.

`App::open_link` resolves the profile on every opening (connect, the watcher's
reconnections, after flashing) and opens with its levels at rest: (0,0) except
on a USB CDC in the firmware, which needs (1,1) to send (DTR first; RTS first is
a step of Arduino's restart into the bootloader). `Conn::shutdown` drops RTS,
then DTR. A CDC terminal refuses 1200 baud, which restarts it into the
bootloader, and has no FIND THE SPEED. The port's `LinkState` (profile, `auto`,
`secondary` = not the first interface of a device with several CDCs) goes in the
state snapshot as `link`; a change of the choice with the port open moves the
lines to the new levels (`server::relink`). The USB identity carries the
interface (`vid:pid:serial#2`), so each CDC of one device reconnects to its own
console.

**Consoles (slots).** `Shared::consoles` is the list of console ids (stable, not
positions; up to `MAX_CONSOLES = 8`). `slot_to_port` maps a console to its port,
and `slot_labels` holds the names. `build_state()` is the snapshot sent to every
viewer through `/ws/state` on any change (`broadcast_state()`). It also carries
`buffer`, the lines kept per console: the UI keeps as many
(`StoreService.bufferMax`, also the xterm scrollback), and `now`, the server's
clock, so a viewer whose clock differs converts the server's times
(`StoreService.skew`).

**Access.** `access::guard` (an axum middleware on the whole router) runs on
every request: a request from loopback is always let in; with a PIN set, any
other request to `/api/*`, `/ws/*` or `/__demo/*` needs a session (the
`jann_session` cookie, HttpOnly and SameSite=Lax, or `Authorization: Bearer`
for the CLI) and gets 401 otherwise. A request to those paths whose `Origin`
is another site gets 403 (`access::cross_site`), PIN or not: a browser always
sends `Origin` from another site, so a web page can't drive the boards, not even
from this machine (which needs no PIN). No `Origin` (CLI, curl) and pages on
this machine (the dev server) are fine. The page itself and `/api/auth*` stay
open, so a device without a session can show the PIN screen (`PinGate`). The
guard puts an `Auth` (local, session, IP) in the request; every WebSocket
`Client` keeps it, so a new PIN or a signed-out session closes the sockets
that are no longer allowed (`App::kick_unallowed`, with `signed_out` first on
the state channel). `App::access` has its own lock, never taken while holding
`s`. The device list is the open `/ws/state` channels (a page says which
console it shows with `{"type":"view"}`) and the API clients (a user agent that
is not a browser) seen in the last two minutes.

**Autobaud.** While a speed is tried, the reader thread also copies each raw
chunk into the connection's `Probe` (only while `probe.on`; otherwise it costs
one atomic load). The lines it reads at a wrong speed still go to the console as
usual. The demo boards talk at 115200: at any other speed, `PipeReader` mangles
their bytes, so the console shows garbage as with a real board.

**Command sequences.** `sequence::start` reads the named sequence from the
console's `seq` setup and runs it in a thread of its own (`seq-<slot>`), one
per console. The thread never holds the lock while it waits or writes: a send
takes the port's `PortIo` out of the lock and writes with the console's line
ending (echoed to every viewer with `origin: "seq"`), a wait sleeps in 50 ms
ticks, and a wait-for reads the port's buffer for lines after the last command
sent (by `seq` number, so the reader thread is not involved). It checks the
stop flag, the app exit and the console on every tick; a board the user
disconnects ends the run, one that comes back by itself is waited for. The run
(`Shared::seq_runs`, also the last one that ended) goes to every viewer in the
state as `seq`, at most every 250 ms while it runs.

**Bench counters.** `PortState::stats` (`BoardStats`) counts since the user
connected the board (or `POST /api/bench/reset`): boots by reset reason
(`Chip::boot_reason`), brownouts, crashes, reconnects by the watcher, lines and
the last one. A boot broadcasts the state, which carries the brief part
(`stats`: boots, last boot, the last resets) for the status bar of every viewer;
`GET /api/bench` returns everything, and the UI reads it every 2 s while the
bench panel is open (`BenchService`).

**Shared setup.** `slot_setup[slot][section]` holds each console's settings, in
the sections of `SETUP_SECTIONS`: filters, highlights, quick, seq, alerts,
serial, view, chip. The server stores them as opaque JSON and does not interpret
them, except `chip` and `seq` (a sequence is read when it is run). A change from one viewer is
`POST /api/slots/{slot}/setup`, saved atomically to `slot-setup.json`, and
broadcast as `{"type": "setup", ...}` with the sender's `origin`, so the sender
does not apply its own change twice.

**Persistence.** JSON files in the user data folder (`util::Paths`):

| File | Contents |
|------|----------|
| `slot-setup.json` | Shared setup. |
| `consoles.json` | Console ids and names. |
| `settings.json` | Server settings: lines kept per console (`buffer`). |
| `access.json` | The PIN and the session tokens, as salted SHA-256 hashes. |
| `elf-slots.json` | Which `.elf` each console uses. |
| `presets/*.json` | Preset library. |
| `workspaces/*.json` | Workspace library. |

Writes go to a temporary file plus a rename, so a crash never leaves half a
file.

The data folder also holds `uploads/elf/` (the `.elf` copies uploaded from a
browser or dragged in), the diagnostic log `jann-terminal.log` and the
first-run notice marker `data-notice.seen`. The app keeps it small:

- firmware `.bin` files are not written to disk (see Flashing); at startup
  `util::init_log` deletes the loose files older versions left in `uploads/`;
- `App::elf_prune` deletes the copies in `uploads/elf/` that no console uses,
  after every mapping change and once `elf_restore` has re-attached the previous
  session's files (files younger than a minute are skipped: an upload writes its
  copy before attaching it). An `.elf` attached by path is outside that folder
  and never touched;
- at startup the log starts fresh when it is over 1 MB.

**Background threads.**

- `log-writer` (`logs.rs`): writes session logs and CSV rows from a queue,
  flushes every second, and closes the files on exit.
- `bt-decoder` (`ports.rs`): decodes crash blocks with the console's chip profile
  and `.elf`. It sends a `crash` message and writes the decoded stack to the
  session log.
- `port-watcher`: reconnects boards that dropped, by `usb_id`, so it survives a
  COM rename.

**Crash decoding.** `ElfDecoder` (`crash.rs`) reads the `.elf` with `object` and
`addr2line` (file and line), and names the function from the compile unit's
DWARF tree with `gimli` (`Ns::Class::method`, the readable name). The index of a
compile unit is built on its first lookup.

**Opened logs.** `logfile::open` turns a saved session log into a port of its
own, `log-<n>`, that is never opened: its buffer holds the file's last lines
with the times they were read, and its crash blocks go to the decoder with
`source: "log"`. Viewers attach to it through `/ws/{port}` as to a board, and
the state carries `log: {name, total, shown}`; the UI treats it as a stream
without a connection (`Panel.logFile`). Disconnecting the port, connecting a
board in the console or opening another file drops it. The watcher, flashing
and sending ignore it: it has no connection and is not a system port.

**Build folders.** `core/build-folder.ts` reads an ESP-IDF build
(`flasher_args.json`, `project_description.json`) or a PlatformIO env
(`firmware.bin`, `idedata.json`) through `BuildFs`: a folder handle
(`dirHandleFs`, re-read on every FLASH by `FlashService.refreshBuild`) or a
`webkitdirectory` file list (`fileListFs`). It returns the slots with their
addresses and the `.elf`, which `FlashService` sends to the console's ELF when
it changed. Tests: `build-folder.spec.ts`.

**Flashing.** `POST /api/ports/{port}/flash` keeps the uploaded binaries in
memory (nothing is written to disk), releases the serial port, and flashes in a thread with espflash (in-process, no
external tool). Its output goes out as `flash_output` messages in esptool's
words, then `flash_done`, then the port is reopened. espflash's own log messages
reach the same output (`FlashLogger`).

A batch (**ALSO FLASH**) needs nothing on the server: the UI posts the same
form to each picked console's port, every board flashes in its own thread, and
each console follows its own stream. The console that started it keeps the list
of results (`Panel.batchRun`); the others show who started it (`batchFrom`).

Every job on the flash is a `FlashJob` with a `FlashOp`: `Write`, `EraseAll`,
`Erase` (a sector-aligned region), `Read` and `Partitions`. They share
`flash::start` (the console lock, `flash_status`, the reconnect), and
`flash_start` / `flash_done` carry the job's kind (`op`). Reads go through the
stub in 256 KB `READ_FLASH` commands, each checked against its MD5, so the
progress can move between them. A read is kept in memory (`Shared::flash_reads`,
as `Bytes`) until a viewer downloads it or the desktop window saves it through
`/flash/read/save` (loopback only, `.bin`); the parsed partition table goes to
`Shared::flash_parts`. Both go with `flash_done` to every viewer of the port and
are dropped when the console closes.

`FlashOp::CoreDump` reads the table and then the `coredump` partition.
`coredump::parse` checks the header and the checksum (CRC32 or SHA256, dump
formats 1.0 to 1.4) and reads the ELF core inside: the `CORE` notes (each
task's registers; `pr_pid` is the TCB), `ESP_CORE_DUMP_INFO` (the app SHA256),
`ESP_EXTRA_INFO` (crashed TCB, EXCCAUSE, EXCVADDR) and `ESP_PANIC_DETAILS`, and
the PT_LOAD memory (TCBs, stacks). The Xtensa backtrace follows
`esp_backtrace_get_next_frame`: each frame's caller PC and SP are 16 and 12
bytes under its SP. The result goes to the crash worker as a `CrashJob` with a
ready `info` and `source: "coredump"`, so it is decoded with the console's
`.elf` like a serial crash. The parse runs before `run` takes the state lock:
it writes to the output, which takes that lock too. `coredump::Fixture` builds
dumps for the tests and the demo boards.

**Splash.** The window opens hidden behind a splash (`desktop/splash/`, the
app's own Tauri assets, embedded). When the page has loaded (`on_page_load`),
the window shows and the splash closes; the splash stays at least 1 s, and the
window shows after 10 s whatever happens. The splash is a live page: it asks
Tauri for the version (`core:app:allow-version`, `capabilities/splash.json`)
and writes the year itself, so neither goes stale.

**Desktop window.** `window.rs` and `desktop.rs` expose commands to the page through Tauri's
`invoke`: the title bar (`window.rs`: `window_frame`, `window_cmd`, `window_maximized`,
`window_theme`, used by `ui/src/app/core/window-frame.ts`), native dialogs (`pick_log_path`,
`pick_elf_path`, `pick_save_path`, `save_text_file`, `save_data_url`) and App data
(`app_data_info`, `app_data_open`, `app_data_notice`, `app_data_wipe`). The page is served by
the app's own server, which Tauri counts as a remote origin: a new command must
also be listed in `build.rs` and allowed in `capabilities/default.json`, or the
page gets "not allowed". Every call has a browser fallback in the page
(`ui/src/app/core/desktop.ts`).

**App data.** The App data panel (`app-data-panel`, service `core/app-data.ts`)
exists only in the desktop window: the commands are Tauri-only, with no HTTP
endpoint, so remote viewers cannot see or delete anything. It lists two folders,
both resolved by the app, never sent by the page: the data folder
(`Paths::data`) and the window's WebView2 data (`app_local_data_dir()`, named
after the identifier in `tauri.conf.json`). `app_data_notice` creates
`data-notice.seen` with `create_new`, so the first-run notice (`data-notice`)
shows once per user. `app_data_wipe` checks both folders, calls
`util::stop_writes()` (from then on the log, `write_atomic` and `.elf` uploads
write nothing to the data folder) and exits; on `RunEvent::Exit`, after
`shutdown`, `appdata::wipe_on_exit` deletes them. On Windows, what WebView2
still locks is left to the same exe started hidden as
`--wipe-app-data <pid> <folders…>` (handled first thing in `main`): it waits
for the app to end and retries for up to 20 s. The path guard
(`appdata::check_target`, run in both processes) accepts only a plain absolute
path, directly inside the system's local data folder, named `JANN Terminal` or
the app identifier, not a link, and not containing home, the Desktop, the logs
folder or the running exe. Session logs and CSV recordings are never touched.

**Security notes.** The server listens on the LAN with no authentication.
Endpoints that write files to a path chosen by the client (logs, CSV, `.elf` by
path) only accept requests from the same machine (loopback), and only for the
expected extensions.

## HTTP and WebSocket API

All under the same origin. Port ids are the device names (`COM5`, `ttyUSB0`).

**Consoles and state**

| Method | Path | Purpose |
|--------|------|---------|
| GET | `/api/state` | Snapshot of every console (same as the `/ws/state` message). |
| GET | `/api/host` | Hostname, IP, and mDNS name and port for the header. |
| POST | `/api/consoles?preset=` | Add a console, optionally from a preset. |
| POST | `/api/consoles/{slot}/close` | Close a console and drop its data. |
| POST | `/api/slots/{slot}/label?label=` | Rename. |
| GET | `/api/setup` | Every console's shared setup. |
| GET | `/api/auth` | This device: `required` (a PIN is set), `ok`, `local`, `session`. Always open. |
| POST | `/api/auth/login` | `{"pin"}` → a session: the cookie, and `token` for `Authorization: Bearer`. Wrong PINs lock the address for a while. |
| POST | `/api/auth/logout` | End this device's session. |
| POST | `/api/auth/pin` | `{"pin"}` sets or changes the PIN, `{"pin": ""}` removes it. Every session ends. |
| POST | `/api/auth/forget` | `{"session": id}` signs that device out, `{"all": true}` every device but this one. |
| GET | `/api/devices` | The pages connected now, the recent API clients, and the sessions. |
| GET | `/api/bench` | Every console's board: `stats` (since, boots, reasons, last boot, crashes, brownouts, reconnects, lines, last line) and the server's `now`. |
| POST | `/api/bench/reset?slot=` | Start the counters again, of one console or (no `slot`) every one. |
| POST | `/api/slots/{slot}/seq/run?name=` | Run one of the console's sequences (from its `seq` setup). |
| POST | `/api/slots/{slot}/seq/stop` | Stop the console's run. |
| POST | `/api/settings?buffer=` | Lines kept per console (1000, 2000, 5000, 10000 or 20000): every buffer is trimmed and the state (`buffer`) tells every viewer. |
| POST | `/api/slots/{slot}/setup` | Replace some sections: `{"sections": {...}, "origin": "<client id>"}`. |
| GET | `/api/chips` | Chip profile catalog (capabilities, flash layout, boot regex). |

**Ports**

| Method | Path | Purpose |
|--------|------|---------|
| GET | `/api/ports/scan` | Available serial ports. |
| POST | `/api/ports/{port}/connect?baud=&slot=&bytesize=&parity=&stopbits=&flow=` | Open a port in a console. |
| POST | `/api/ports/{port}/disconnect` | Close it (no auto-reconnect). |
| POST | `/api/ports/{port}/send?cmd=&line_ending=&origin=` | Write a command with the console's line ending (or `crlf`, `lf`, `cr`, `none`), echoed to every viewer. The page uses the WebSocket instead. |
| POST | `/api/ports/{port}/lines?dtr=&rts=` | Drive DTR and RTS. |
| POST | `/api/ports/{port}/reset?mode=run\|boot` | Reset the way the connection profile does it: a line sequence, or the 1200 baud touch (BOOT on USB CDC: it waits up to 3 s for the port to go away, else puts the speed and lines back and fails). |
| POST | `/api/ports/{port}/autobaud` | Find the board's speed: the open port listens at each rate (`ports::AUTOBAUD_RATES`, changed in place with `PortIo::set_baud`, so no reset), 0.7 s each, and keeps the first that reads as text (`text_score`). Returns `baud` and what each rate gave. |
| GET | `/api/ports/{port}/buffer?since=&limit=` | Buffered lines: all of them, only the ones after a `seq`, or the last N. |
| POST | `/api/ports/{port}/clear` | Clear the line buffer. |
| GET | `/api/ports/{port}/crashes` | The last decoded crash reports. |
| POST | `/api/ports/{port}/crashes/clear` | Forget stored crash reports. |
| POST | `/api/ports/{port}/flash?mode=single\|full&chip=&baud=&<slot>_addr=` | Multipart upload, starts flashing. |
| GET | `/api/ports/{port}/flash/status` | Output, kind (`op`) and result of the last job, plus the last `partitions` and `read`. |
| POST | `/api/ports/{port}/flash/partitions?offset=` | Read the partition table (default `0x8000`). |
| POST | `/api/ports/{port}/flash/read?offset=&size=&name=` | Read a region into memory (no `size`: up to the end of the flash). |
| GET | `/api/ports/{port}/flash/read/data` | The last read, as a `.bin` download. |
| POST | `/api/ports/{port}/flash/read/save?path=` | Save the last read to a path (same machine only, `.bin`). |
| POST | `/api/ports/{port}/flash/erase?what=all` or `?offset=&size=&label=` | Erase the whole flash or a sector-aligned region. |
| POST | `/api/ports/{port}/flash/coredump?table=&name=` | Read the `coredump` partition and decode it into a crash report. |
| POST | `/mcp` | The MCP server (JSON-RPC, see [MCP server](#mcp-server)). |

**Per-console files**

| Method | Path | Purpose |
|--------|------|---------|
| POST | `/api/slots/{slot}/log/start?path=&name=&ansi=`, `/log/stop` | Session log (`ansi=1`: keep the color codes). |
| POST | `/api/slots/{slot}/log/open` | Multipart `file`: show a saved log in the console (read-only). Close it with the port's `/disconnect`. |
| POST | `/api/slots/{slot}/csv/start?pattern=&regex=&case=&word=&path=&name=`, `/csv/stop?id=` | CSV recording. |
| POST | `/api/slots/{slot}/elf` (upload), `/elf/path?path=`, `/elf/clear` | Attach or detach an `.elf`. |

**Libraries**

| Method | Path | Purpose |
|--------|------|---------|
| GET | `/api/presets`, `/api/presets/get?name=` | List or read presets. |
| POST | `/api/presets/save` (JSON doc), `/apply?slot=&name=`, `/delete?name=` | Manage presets. |
| GET | `/api/workspaces`, `/api/workspaces/current?name=` | List, or the current consoles as a workspace document. |
| POST | `/api/workspaces/save?name=`, `/load?name=`, `/apply` (JSON doc), `/delete?name=` | Manage workspaces. |

**WebSockets**

- `/ws/state`, app-wide. It sends:
  - `{"type": "state", "slots": [...], "event": {...}}` on every change;
  - `{"type": "setup", "slot", "sections", "origin"}`.
- `/ws/{port}?since=<seq>`, per port. On connect it sends the buffered lines
  after `since` as `history` (so a reconnecting page only gets what it missed),
  plus stored `crash` reports with `replay: true`. Then it streams:
  - `line {seq, ts, line, raw}`;
  - `crash {report}` (`report.source`: `serial`, or `coredump` when read from the flash);
  - `cleared`;
  - `echo {cmd, origin, from}`;
  - `flash_output {line}` and `flash_done {success, code, op, partitions?, read?}`;
  - `reconnected`.

  The page sends `{"type": "cmd", "cmd", "lineEnding", "origin"}` to write to the
  board.

## UI (`ui/`)

An Angular 22 app (standalone components, zoneless, signals). `npm run build` writes the
bundle to `dist/`, which the executable embeds and serves at `/`. xterm.js (+ fit and search
addons) and uPlot come from npm, fonts from `ui/src/fonts/`, so the built
app works offline.

```text
ui/src/
  index.html          SVG icon sprite (ic-*) + <app-root>
  styles.scss         theme tokens, fonts and the styles shared by several components
  app/app.ts          root: header, broadcast bar, tabs, grid, app overlays
  app/core/           state and logic: one service per domain (connection.ts, charts.ts…),
                      the models (panel.model.ts, chart.model.ts) and pure helpers
  app/features/       the screens, one folder per component:
                        app level: header, tabs, grid, workspaces, app data, first-run notice, modals
                        one console: header, filter tabs, console + chart, quick bar, input, status bar,
                        side menu, settings drawer and its sections (settings/)
  app/shared/         reusable pieces: confirm dialog, toast, directives (Autofocus, AnchoredPop)
                      and formatting pipes
```

Each component has its own folder with `.ts`, `.html` and `.css` (Angular v20
naming: `panel-header.ts`, class `PanelHeader`). Styles are encapsulated per
component; only what several components share stays in `styles.scss`. Confirm
questions use `ConfirmService.ask()` (an in-app dialog), never `confirm()`.

**State.** `StoreService.panels` holds one `Panel` (`core/panel.model.ts`) per
console, matching the server's `consoles`. `ConnectionService.applyState` adds
and removes panels to follow the server. `StoreService.onCreate` hooks run for
each new panel (load filters, quick commands, alerts…), and `console-area`
calls `TerminalService.initPanel` once the xterm element exists.

**Change detection.** The app is zoneless (`provideZonelessChangeDetection`)
and every component is `OnPush`. Everything a template shows is a signal: the
`Panel` model (`core/panel.model.ts`), `ChartState` and the services' own state.
The serial stream stays in plain fields (line buffer, sockets, xterm) and is
published once per animation frame by bumping `p.uiTick`, so a fast board never
runs change detection per line. Filters and highlights are immutable objects:
an edit replaces them in their signal array.

**Components** inject the services they use (no facade). Services that hook into
every console are created eagerly in `app.config.ts`. `window.__jann` exposes the
services for automated checks and debugging (`app/debug-handle.ts`): read
state as `__jann.store.panels()[0].connected()`.

**Line pipeline.** A `line` message goes to `ConnectionService.ingestLine`. It
keeps the panel's line buffer, writes to xterm (respecting pause, the active
filter and hide-in-ALL), and feeds the charts (`ChartsService.feed`), the
triggers, alerts, highlights and the boot counter. Rendering is batched.

**Setup sync.** Each domain service registers its section with
`SetupSyncService.register({key, label, get, set, ...})`. The same registry is
used by presets (save and apply), by sync (`push(p, key)` debounces a change
and posts it; `apply` applies a remote one, skipping unchanged sections) and at
startup (`loadShared`). To add a shared per-console setting:

1. register a section from its service;
2. add its key to `SETUP_SECTIONS` in `desktop/src/state.rs`;
3. call `sync.push(p, "<key>")` wherever it changes.

**Chip capabilities.** `ChipsService` holds the catalog from `/api/chips`. Gate
chip-specific UI with `chips.can(p, "<cap>")`, and use `chips.chipOf(p)` for the
profile's data (flash slots, boot regex, name).

**Layout.** Each console (`console-panel`) has its header, filter tabs, console
and chart (`console-area`), quick bar, input and status bar. Settings live in
one drawer per console (`p.drawer` = section key, `DRAWER_SECTIONS` in
`core/panel-ui.ts`). In grid view each console shows its own name and close
button, and the borders between consoles resize the grid
(`ConsoleGrid.startResize`, sizes in `LayoutService`). The flash panel sits in
`.panel-main` next to the console's body: an `@container` rule in
`flash-panel.css` makes it a column on consoles 1000 px wide or more, and an
overlay below that. Below 768 px a different layout applies (see
[conventions](#conventions)).

**Type checking.** `strictTemplates` is on, so `npm run build` catches template
typos.

## Chip profiles: adding a board family

Everything that depends on the board lives in `desktop/src/chips.rs`. A profile
is a `Chip`:

```rust
pub struct Chip {
    id, name, family,               // family: Esp32 | Generic
    caps: Caps,                     // flash, crash, elf, boots (bool each)
    boot_re, boot_hint,             // JS regex for the boot counter (group 1 = reason)
    flash_slots, single_targets,    // flash layout shown in the UI
    flash_bauds, flash_baud, flash_settle,
}
// behavior, by family: crash_start(text) / crash_end(text), boot_reason(text), brownout(text)
```

`esp32()` is the complete example: espflash flashing, ROM boot lines and ESP-IDF
panic parsing. `generic()` is the minimal one: every capability off. RESET and
BOOT belong to the connection profile (`link.rs`), not to the chip.

To add a family:

1. Add a `Family` variant and its profiles to `PROFILES`.
2. Give it its behavior in the `match`es of `Chip` (crash markers, reset) and,
   if it can be flashed, a path in `flash.rs` (today espflash, ESP32 only).
3. The UI picks it up from `/api/chips`: the CHIP selector, the hidden features
   and the flash layout follow its `caps` and data.

Things to keep in mind:

- The crash parser returns a `CrashInfo` (`reason`, `fault_addr`, `corrupted`,
  `pc`, `backtrace`, `elf_sha`). `ElfDecoder` is generic, so a Cortex-M
  HardFault parser only needs to extract addresses.
- `crash_start` and `crash_end` run on the reader thread for every line. Keep
  them to one cheap regex.
- The line sequences of RESET / BOOT (`link.rs`) are esptool's; on
  USB-Serial/JTAG a normal reset first clears the download mode flag with
  (0,0), as espflash does. Every sequence ends at the profile's levels at rest.
- Every line change goes through `PortIo::set_lines`: it never passes through
  DTR=0 + RTS=1 on the way, and writes the first line again for the Windows
  drivers that only send one line's change along with the other.

## Testing without hardware

`jann-terminal --demo` (`npm run demo`) runs the real app with
**simulated boards** (`demo.rs`): `COM5`, an ESP32-S3 motor controller, and
`COM7`, an ESP32-C3 sensor node, producing realistic ESP-IDF output, plus a
silent `COM9` (CP210x) and a silent `COM11` (an ESP32-S3 with TinyUSB, to see the
connection profile detection). Its data folder is a fresh temporary one, so your real setup is
never touched, and it shows a fake host name and IP.

```bash
npm run demo                                                   # http://127.0.0.1:8799
curl -X POST "http://127.0.0.1:8799/__demo/crash?port=COM5"     # inject a panic + reboot
curl -X POST "http://127.0.0.1:8799/__demo/boot?port=COM5"      # inject a ROM boot banner
curl -X POST "http://127.0.0.1:8799/__demo/pause?port=COM7&on=1"  # stop / resume a feed
```

Commands sent to a simulated board come back as received lines, which makes it
easy to check echo, broadcast and quick commands. The boards can be
disconnected and connected again, and flashing them prints a pretend esptool
run. A fake `.elf` decoder is attached to the first console, so crash reports
show decoded frames.

Open several browser windows (or a phone, using your PC's IP and port 8799) to
test syncing between viewers.

**Unit tests.** `npm test` runs the UI tests (Vitest through `ng test`, files `*.spec.ts` next to the code, for
example `core/util.spec.ts` for the filter rules and formats) and then the Rust tests (`cargo test`). In CI the Rust
tests run after the build, because the server embeds `dist/`.

**Automated UI checks** use Chrome headless through `puppeteer-core`. See
`tools/capture_docs.js` for patterns: driving the app through `window.__jann`
(the services; state in signals), clicking, recording frames. Install the tools once:

```bash
cd tools && npm install
```

`CHROME_PATH` selects the browser (default: Chrome on Windows).

**A real `.elf`.** `cargo test real_elf -- --ignored --nocapture` (in `desktop/`) with
`JANN_TEST_ELF=<path>` and `JANN_TEST_ADDRS=0x4200...,0x4201...` prints function,
file and line for those addresses.

What the demo cannot cover, and must be checked on real hardware: flashing,
RESET/BOOT timing, USB unplug and replug, native dialogs in the desktop window,
and audio on phones.

## Building and releasing

```bash
npm run build:desktop     # → release/JANN-Terminal.exe (Windows) / -linux-x64 / -linux-arm64…
npm run build:server      # → release/JANN-Terminal-Server…: no window, no WebView (headless Pi)
npm run release           # both
```

`scripts/build-desktop.mjs` builds the UI, then `cargo build --release` in `desktop/`
(with `--no-default-features` for the server), and copies the result to
`release/`. The executable is
self-contained: the UI is embedded and flashing is in-process. The Windows
build uses the system's WebView2 (Windows 10 and 11 have it). On Linux the
desktop build needs WebKitGTK at build time and at run time
(`libwebkit2gtk-4.1-dev`, `libudev-dev` to build), while the server-only build
needs neither WebView nor a display.

**CI.** `.github/workflows/build.yml` builds the Windows exe, the Linux desktop
binary and the Linux server-only binary (x86_64 and ARM64, for a Raspberry Pi) on every `v*` tag and attaches them to
the GitHub release. It can also be run by hand from the Actions tab: the binaries are
then artifacts of the run, kept for one day.

```bash
git tag v1.0.0 && git push origin v1.0.0
```

Bump `version` in `package.json` before tagging (it is the only version: `desktop/build.rs` and `tauri.conf.json` read it).

## Regenerating the documentation images

Every picture in `docs/images/` is produced by a script against the demo server,
so they can be refreshed after UI changes:

```bash
npm run demo                               # terminal 1 (restart it for a clean run)
cd tools && node capture_docs.js           # terminal 2: PNGs → docs/images/
python make_gifs.py                        # GIFs and the phone collage
```

`capture_docs.js` accepts a subset: `desk`, `window` (the desktop window, with
made-up answers from Tauri), `light`, `mobile`, `gifs` (for
example `node capture_docs.js gifs`). Restart the demo server before each run:
the script builds its demo setup (filters, quick commands, presets…) from
scratch, and running it twice on the same server duplicates them.

The splash of the desktop app (`desktop/splash/index.html`) shows a copy of
`docs/images/overview.png` as `desktop/splash/fondo.png`, tilted and faded.
When the overview changes, copy it over:

```bash
cp docs/images/overview.png desktop/splash/fondo.png
```

The version and the year are filled in at runtime; there is nothing to
regenerate after a version bump.

The app icon is drawn as SVG in `branding/` (the logo, and a small variant for
16–32 px). `npm run icons` generates from it the window, taskbar and executable
icons (`desktop/icons/`) and the web favicon (`ui/public/`); see
`branding/README.md`. The splash shows the JANN logo
(`desktop/splash/logo.png`), not the app icon:

```bash
npm run icons
```

## MCP server

`desktop/src/mcp.rs`. The tools live in the app's server, with two ways in:

- `POST /mcp` (a route in `server.rs`, behind `access::guard` like `/api/`):
  MCP over HTTP with JSON answers, no sessions or server-sent events.
  `initialize`, `ping`, `tools/list` and `tools/call`.
- `--mcp` (`main.rs`, before anything prints): a stdio bridge for clients that
  launch a process. It answers `initialize` and `tools/list` from the same table,
  so it starts before the app, and forwards each `tools/call` to `/mcp` at
  `JANN_URL`, signing in with `JANN_PIN` when the app answers 401. Its HTTP client
  is a small one in the same file (plain HTTP only).

A tool calls the app's own API in process (`Api::req`: the router's `oneshot`
with the caller's address and `Authorization`), so it passes the same checks and
does the same as the page's buttons. To add one: a row in `TOOLS` (name,
description, parameters and its effect, read, change or destructive, which
become the MCP annotations) and its case in `call`. The descriptions are what
Claude reads: write them for that reader. User documentation:
[manual/11-claude-and-cli.md](manual/11-claude-and-cli.md).

`claude.rs` (desktop window only, through `desktop.rs` commands) registers the
bridge in Claude Code (its CLI: `claude mcp add jann --scope user`) and in Claude
Desktop (its config file, keeping a `.bak` copy). The release executables have
no version in their names (`build-desktop.mjs`), because the clients keep that
path.

Try it against the demo server:

```bash
npm run demo
set JANN_URL=http://127.0.0.1:8799          # PowerShell: $env:JANN_URL=...
npm run mcp                                 # then one JSON-RPC message per line
```

## Command line

`tools/jann_cli.py` is a client of the HTTP API (standard library only, Python
3.10+; not part of the executable). The `Jann` class wraps the API: console
lookup by name, number, `#id` or port, reading with `since`, sending, collecting
replies until a regex, flash upload and status polling. `main()` is the argparse
CLI.

```bash
python tools/jann_cli.py consoles
python tools/jann_cli.py send 1 "sys -status"
```

## Conventions

**Commits.** In English, with a prefix and a short description in the imperative: `feat: add a search bar`. Prefixes:
`feat:`, `fix:`, `docs:`, `chore:`, `refactor:`, `test:`. One subject per commit; a body only when the reason is not
obvious.

- **UI text in English.** Code comments in English.
- **Icons:** use the SVG sprite (`<svg class="icon"><use href="#ic-name" /></svg>`).
  Never emojis or Unicode glyphs as icons. Add a new `<symbol id="ic-...">` in the
  same stroke style when one is missing.
- **Small windows (≤ 768 px):**
  - one console at a time;
  - the console header and filter tabs move into the side menu;
  - every setting opens **in the same side column**, never as a modal on top.

  Check every new feature at phone width.
- **Where CSS goes:** in the component's `.css` when the element is in its
  template; use `:host(...)` for the component's own element and
  `:host-context(.theme-light)` (or a parent's class) for outside conditions.
  Rules for elements that several components render, or that reach into a child
  component, stay in `styles.scss`. Elements created outside templates (xterm,
  the uPlot tooltip, the flash log's colored spans) are styled globally too.
- **CSS order:** in `styles.scss` the `@media (max-width: 768px)` block comes before
  many base rules, so a mobile override there often needs higher specificity or
  `!important`.
- **Template state:** read and write signals (`p.connected()`, `p.cmd.set(…)`);
  `[(ngModel)]` binds a writable signal directly. Don't add plain fields that a
  template shows: with zoneless change detection they would not refresh.
- **Hover is not touch:** wrap hover-only effects in `@media (hover: hover)`,
  and never hide a control behind hover without another way to reach it.
- **Shared vs local:** anything about a board or console belongs on the server
  and is synced. Only per-device preferences (theme, font size, sound, layout)
  go in `localStorage`.
- **Files written by the server** go through the writer thread or an atomic
  replace. Never block the serial reader threads.
