# JANN Terminal — Design

The design system as it is in the app. Source of truth for the values: `ui/src/styles.scss` (`:root` and
`:root.theme-light`). The brand comes from the JANN Electronics brand guide: teal `#00E5CC` over deep black `#00080A`.

## Colors

### Dark theme (default)

| Token | Value | Use |
|---|---|---|
| `--bg` | `#00080a` | App background, window background, splash |
| `--surface` | `#061417` | Panels, cards |
| `--border` / `--border-hi` | `#0d2424` / `#16383a` | Soft and highlighted borders |
| `--accent` | `#00e5cc` | Brand teal: primary actions, selection, focus, active state |
| `--accent-dark` | `#006655` | Support and hover |
| `--accent-ink` | `#00e5cc` | Accent used as text |
| `--text` / `--text-dim` | `#d6f5f0` / `#6f918e` | Text and secondary text |
| `--danger` | `#ff2d55` | Errors, destructive actions |
| `--accent2` / `--warn` | `#0087ff` / `#ffb020` | Chart series only |
| `--titlebar` | `#07090b` | The app's own title bar |

### Light theme (`:root.theme-light`)

| Token | Value |
|---|---|
| `--bg` / `--surface` | `#f4f6f8` / `#ffffff` |
| `--border` / `--border-hi` | `#dfe4ea` / `#c2cbd4` |
| `--accent` / `--accent-dark` / `--accent-ink` | `#00b39e` / `#008576` / `#007a6b` |
| `--text` / `--text-dim` | `#0d1a1a` / `#5a6b7b` |
| `--danger` | `#e11d48` |
| `--titlebar` | `#ffffff` |

**The console in the light theme** is grey (`--term-bg: #aab4bc`) with **white text and vivid ANSI colors**, chosen so
the output stands out. It is not darkened "for contrast": if there is a real reading problem, propose it first.

## Typography

| Token | Font | Use |
|---|---|---|
| `--sans` | Rajdhani | Interface text, names, titles |
| `--mono` | Share Tech Mono | Console, numbers, technical data |

The fonts are bundled in `ui/src/fonts/` (and the splash's in `desktop/splash/fonts/`): the app works without
internet.

## Icons

- The SVG sprite in `ui/src/index.html`: `<svg class="icon"><use href="#ic-name" /></svg>`. Feather style:
  `viewBox="0 0 24 24"`, `stroke="currentColor"`, `stroke-width="2"`, round caps and joins.
- **Never emojis or Unicode glyphs as icons.** If one is missing, add a `<symbol id="ic-…">` in the same style.
  Typographic characters inside text (▾ ‹ ✓ Δ ↑↓) are fine.
- App icon: `branding/jann-terminal-logo.svg` (JANN frame with a teal prompt), generated for every platform with
  `npm run icons`.

## Layout

- **Title bar:** on Windows the app draws its own (`--titlebar`); dialogs open below it, so the window can always be
  moved or closed. On Linux the system one stays.
- **Small windows (≤ 768 px):** one console at a time; the console header and filter tabs move into the side menu;
  every panel or setting opens **in the same side column** (left, translucent), never as a modal on top or as a
  column that opens another modal. Exceptions: the search bar and quick commands (they need the console visible) and
  the flash panel (full screen).
- **Flash panel:** a column beside the console when the console is at least 1000 px wide (a container query, so it
  follows the console's width, not the number of consoles); below that it covers the console.
- **Hover is not touch:** hover-only effects go inside `@media (hover: hover)`, and no control is reachable only by
  hover.

## Splash

720×400 card on deep black with a radial gradient, a tilted screenshot of the app (`desktop/splash/fondo.png`) on the
right, the JANN logo, "JANN **TERMINAL**" in Rajdhani, the version (from `package.json`) and
"© <year> JANN ELECTRONICS".
