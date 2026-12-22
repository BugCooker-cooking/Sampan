// Run with node apps/desktop/e2e/icon.mjs. The web, Dock and Windows icons
// share the vector source. Only the outer margins differ between platforms.
import { execFileSync } from "node:child_process";
import { copyFileSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { fileURLToPath } from "node:url";

const svg = readFileSync(new URL("../public/icon.svg", import.meta.url), "utf8");
const icons = fileURLToPath(new URL("../src-tauri/icons", import.meta.url));
const tool = fileURLToPath(import.meta.resolve("@tauri-apps/cli/tauri.js"));

const temp = mkdtempSync(join(tmpdir(), "sampan-icons-"));
try {
  for (const [inset, outputs] of [
    [31, ["icon.icns"]],
    [8, ["icon.ico", "32x32.png", "128x128.png", "128x128@2x.png", "icon.png"]],
  ]) {
    // Extend the 256-unit viewBox around the artwork. The Dock gets an
    // 824-pixel tile on a 1024-pixel canvas, the taskbar a tighter fit.
    const side = 256 + 2 * inset;
    const input = join(temp, "input.svg");
    const dir = join(temp, String(inset));
    const frame = `width="1024" height="1024" viewBox="-${inset} -${inset} ${side} ${side}"`;
    writeFileSync(input, svg.replace('viewBox="0 0 256 256"', frame));
    execFileSync(process.execPath, [tool, "icon", input, "-o", dir], { cwd: temp });
    for (const name of outputs) copyFileSync(join(dir, name), join(icons, name));
  }
} finally {
  rmSync(temp, { recursive: true, force: true });
}
