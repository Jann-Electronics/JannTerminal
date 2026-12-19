# Branding

The source of the app icon. Every icon the app uses is generated from here with one command:

```bash
npm run icons     # scripts/icons.mjs
```

| File | What it is |
|---|---|
| `jann-terminal-logo.svg` | The app icon: a terminal prompt (›_) in the JANN frame. Used from 48 px up, and as `ui/public/icon.svg`. |
| `jann-terminal-logo-small.svg` | Its small variant, up to 32 px: full bleed, no outline and a bigger prompt, so it stays readable in a browser tab or the taskbar. Also `ui/public/favicon.svg`. |
| `icons.json` | The manifest for `tauri icon`: which file and which background color. |

Generated (do not edit by hand): `desktop/icons/` (window, taskbar, executable) and `ui/public/favicon.ico`,
`favicon.svg`, `icon.svg`.

## Colors

| Color | Hex | Where |
|---|---|---|
| Teal | `#00E5CC` | The chevron and the frame's outline |
| Pale teal | `#EAFFFB` | The cursor |
| Deep black | `#00080A` | The background (`bg_color`), same as the window, the splash and the app |
| Dark teal | `#0B3233` | The start of the background gradient |

The splash does not use this icon: it shows the JANN logo (`desktop/splash/logo.png`).
