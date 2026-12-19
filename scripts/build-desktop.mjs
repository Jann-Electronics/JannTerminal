// Release binary (npm run build:desktop / build:server): builds the UI (dist/) and the executable (desktop/), and
// leaves it in release/.
//
//   node scripts/build-desktop.mjs            → release/JANN-Terminal[.exe | -linux-x64…]          (app window)
//   node scripts/build-desktop.mjs --server   → release/JANN-Terminal-Server[.exe | -linux-arm64…]  (no WebView)
//
// The name has no version: Claude Code and Claude Desktop keep the executable's path to start its MCP bridge
// (`--mcp`), and that path must still work after an update. The version is in the tag and the GitHub release.
//
// The executable is self-contained: the UI is embedded. The desktop one uses the system WebView (WebView2 on
// Windows, WebKitGTK on Linux); the server one needs no WebView (headless Raspberry Pi).
import { join } from "node:path";
import { crate, platformSuffix, product, root, run, toRelease } from "./common.mjs";

const server = process.argv.includes("--server");

run("npm run build");
run(`cargo build --release${server ? " --no-default-features" : ""}`, join(root, "desktop"));

const win = process.platform === "win32";
const exe = join(root, "desktop", "target", "release", win ? `${crate}.exe` : crate);
toRelease(exe, `${product}${server ? "-Server" : ""}${platformSuffix}${win ? ".exe" : ""}`);
