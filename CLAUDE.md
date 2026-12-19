# Instructions for agents

JANN Terminal: serial monitor, plotter and flasher for ESP32 boards. One Rust executable owns the
ports and the state and serves the UI; the desktop window, browsers and phones are clients. Product:
`PRODUCT.md`; design: `DESIGN.md`; how the code works: `docs/DEVELOPERS.md`.

## General rules

- Only `ui/src/app/core/desktop.ts` (dialogs, App data) and `ui/src/app/core/window-frame.ts` (the title bar,
  over `desktop/src/window.rs`) talk to the window (Tauri); in a browser they do nothing and every use
  has a browser fallback. Everything else goes through the server API (`core/api.ts`). The window commands are declared in
  `desktop/build.rs` and allowed in `desktop/capabilities/` (the page comes from the local server, so Tauri treats it
  as remote).
- `npm test` (UI and Rust) before calling something done. What could not be tried on real boards is reported as not
  verified.
- Commit messages: a prefix (`feat:`, `fix:`, `docs:`, `chore:`, `refactor:`, `test:`) and the description in English.

## JANN Terminal rules

- **UI text, code comments, docs and commits in English.**
- **One server, many viewers.** Anything about a board or console lives on the server and is synced; only per-device
  preferences (theme, font size, sound, layout) go in `localStorage`.
- **Never lose output.** Never block the serial reader threads; files written by the server go through the writer
  thread or an atomic replace.
- **Real hardware is sensitive.** Flashing, resets and disconnects are explicit actions, never side effects. The same
  holds for the MCP tools (`desktop/src/mcp.rs`) and `tools/jann_cli.py` (see `.claude/skills/jann-terminal/SKILL.md`).
- **Works at phone width.** Every feature works in a small window, in a single column; settings open in the side
  column, never as a modal on top.
- **Signals for template state** (zoneless, every component `OnPush`): no plain fields that a template shows.
- **Test without hardware** with `npm run demo` (simulated boards, a temporary data folder).
- The identifier `com.jannelectronics.terminal` does not change: the user data and window data are tied to it.
