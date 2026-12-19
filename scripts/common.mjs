// What the build scripts share. Name, version and paths come from package.json and desktop/tauri.conf.json: they
// are not repeated in each script.
import { execSync } from "node:child_process";
import { copyFileSync, existsSync, mkdirSync, readFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

export const root = join(dirname(fileURLToPath(import.meta.url)), "..");
const read = (file) => JSON.parse(readFileSync(join(root, file), "utf8"));

const pkg = read("package.json");
export const version = pkg.version;
/** Technical name: the Rust crate's and the compiled executable's */
export const crate = pkg.name;
/** Visible name without spaces: "JANN Terminal" → "JANN-Terminal" */
export const product = existsSync(join(root, "desktop", "tauri.conf.json"))
  ? read("desktop/tauri.conf.json").productName.replaceAll(" ", "-")
  : crate;

/** "" on Windows; "-linux-x64", "-linux-arm64" (Raspberry Pi), "-macos-arm64" elsewhere */
export const platformSuffix =
  process.platform === "win32"
    ? ""
    : `-${{ linux: "linux", darwin: "macos" }[process.platform] ?? process.platform}-${process.arch}`;

/** Runs a command; throws if it fails, so a script never copies an old binary to release/ */
export const run = (cmd, cwd = root) => execSync(cmd, { cwd, stdio: "inherit" });

/** Copies the binary to release/<name> and prints the path */
export function toRelease(from, name) {
  const out = join(root, "release", name);
  mkdirSync(dirname(out), { recursive: true });
  copyFileSync(from, out);
  console.log(`\n${name}: ${out}`);
  return out;
}
