// The app icons for every platform, generated from branding/ (npm run icons) with `tauri icon`, in a temporary
// folder. Two sources: the logo, and its small variant (up to 32 px: full bleed, no outline and a bigger prompt, so
// it stays readable in a browser tab or the taskbar). Copies only what the app uses:
//   the .png files and icon.icns → desktop/icons/          (32x32.png from the small variant)
//   icon.ico                     → desktop/icons/ and ui/public/favicon.ico   (16–32 px small variant, 48–256 px logo)
//   the logo / the small variant → ui/public/icon.svg / ui/public/favicon.svg
import { copyFileSync, mkdirSync, mkdtempSync, readFileSync, readdirSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { root, run } from "./common.mjs";

const SMALL = [16, 24, 32];
const LARGE = [48, 64, 128, 256];

const manifest = join(root, "branding", "icons.json");
const logo = join(root, "branding", JSON.parse(readFileSync(manifest, "utf8")).default);
const small = logo.replace(/\.svg$/, "-small.svg");
const icons = join(root, "desktop", "icons");
const pub = join(root, "ui", "public");

/** ICO with PNG entries (Windows Vista and later, every browser) */
function ico(pngs) {
  const head = Buffer.alloc(6 + 16 * pngs.length);
  head.writeUInt16LE(1, 2);
  head.writeUInt16LE(pngs.length, 4);
  let off = head.length;
  pngs.forEach(({ size, data }, i) => {
    const e = 6 + 16 * i;
    head[e] = size % 256; // 0 means 256
    head[e + 1] = size % 256;
    head.writeUInt16LE(1, e + 4); // planes
    head.writeUInt16LE(32, e + 6); // bits per pixel
    head.writeUInt32LE(data.length, e + 8);
    head.writeUInt32LE(off, e + 12);
    off += data.length;
  });
  return Buffer.concat([head, ...pngs.map((p) => p.data)]);
}

/** Renders `svg` at these sizes into `dir` ({size}x{size}.png) */
const render = (svg, sizes, dir) => run(`npx tauri icon "${svg}" ${sizes.map((s) => `-p ${s}`).join(" ")} -o "${dir}"`);

const tmp = mkdtempSync(join(tmpdir(), "icons-"));
try {
  const [all, s, l] = ["all", "small", "large"].map((d) => join(tmp, d));
  run(`npx tauri icon "${manifest}" -o "${all}"`);
  render(small, SMALL, s);
  render(logo, LARGE, l);

  mkdirSync(icons, { recursive: true });
  for (const f of readdirSync(all)) {
    if (/\.(png|icns)$/.test(f)) copyFileSync(join(all, f), join(icons, f));
  }
  copyFileSync(join(s, "32x32.png"), join(icons, "32x32.png"));

  const pngs = [...SMALL.map((n) => [s, n]), ...LARGE.map((n) => [l, n])].map(([dir, size]) => ({
    size,
    data: readFileSync(join(dir, `${size}x${size}.png`)),
  }));
  writeFileSync(join(icons, "icon.ico"), ico(pngs));
  copyFileSync(join(icons, "icon.ico"), join(pub, "favicon.ico"));
  copyFileSync(logo, join(pub, "icon.svg"));
  copyFileSync(small, join(pub, "favicon.svg"));
  console.log(`\nicons: ${icons}, ui/public/favicon.ico, favicon.svg, icon.svg`);
} finally {
  rmSync(tmp, { recursive: true, force: true });
}
