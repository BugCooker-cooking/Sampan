// Run with node apps/desktop/e2e/icon.mjs. Every icon comes from public/icon.svg.
// The web shows it as it is and Windows gets pictures of it. macOS gets its parts
// as layers, and lights, darkens or tints them the way the user likes their icons.
import { execFileSync } from "node:child_process";
import { copyFileSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { fileURLToPath } from "node:url";

const svg = readFileSync(new URL("../public/icon.svg", import.meta.url), "utf8");
const icons = fileURLToPath(new URL("../src-tauri/icons", import.meta.url));
const tool = fileURLToPath(import.meta.resolve("@tauri-apps/cli/tauri.js"));

const temp = mkdtempSync(join(tmpdir(), "sampan-icons-"));
try {
  for (const [inset, outputs] of [
    [124, ["icon.icns"]],
    [32, ["icon.ico", "32x32.png", "128x128.png", "128x128@2x.png", "icon.png"]],
  ]) {
    // Extend the 1024-unit viewBox around the artwork. The Dock gets an
    // 824-pixel tile on a 1024-pixel canvas, the taskbar a tighter fit.
    const side = 1024 + 2 * inset;
    const input = join(temp, "input.svg");
    const dir = join(temp, String(inset));
    const frame = `width="1024" height="1024" viewBox="-${inset} -${inset} ${side} ${side}"`;
    writeFileSync(input, svg.replace('viewBox="0 0 1024 1024"', frame));
    execFileSync(process.execPath, [tool, "icon", input, "-o", dir], { cwd: temp, stdio: "pipe" });
    for (const name of outputs) copyFileSync(join(dir, name), join(icons, name));
  }
  if (process.platform === "darwin") layers();
  else console.log("Left Assets.car as it was, which takes a Mac with Xcode 26");
} finally {
  rmSync(temp, { recursive: true, force: true });
}

/** An Icon Composer document, compiled into the catalog that Info.plist points to. */
function layers() {
  const document = join(temp, "Sampan.icon");
  mkdirSync(join(document, "Assets"), { recursive: true });
  const down = (...colors) => ({
    "linear-gradient": colors.map((rgb) => `display-p3:${rgb.join(",")},1`),
    orientation: { start: { x: 0.5, y: 0 }, stop: { x: 0.5, y: 1 } },
  });
  const white = down([1, 1, 1], [0.93, 0.955, 1]);
  const layer = (name, fill) => {
    const path = svg.match(new RegExp(`<path id="${name}" d="[^"]+"/>`))[0];
    writeFileSync(join(document, "Assets", `${name}.svg`), `<svg xmlns="http://www.w3.org/2000/svg" width="1024" height="1024" viewBox="0 0 1024 1024">${path}</svg>`);
    return { name, "image-name": `${name}.svg`, glass: true, fill };
  };
  const group = (translucent, layers) => ({
    layers, specular: true, shadow: { kind: "layer-color", opacity: 0.5 }, translucency: { enabled: translucent, value: 0.2 },
  });
  writeFileSync(join(document, "icon.json"), JSON.stringify({
    fill: down([0.36, 0.74, 1], [0.13, 0.25, 0.9]),
    // The sky would turn the orange brown if it came through.
    groups: [group(false, [layer("middle", down([1, 0.77, 0.27], [1, 0.5, 0.06]))]), group(true, ["hull", "foot", "head"].map((name) => layer(name, white)))],
    "supported-platforms": { squares: ["macOS"] },
  }));
  execFileSync("xcrun", ["actool", document, "--compile", temp, "--app-icon", "Sampan", "--platform", "macosx", "--target-device", "mac",
    "--minimum-deployment-target", "13.0", "--optimization", "space", "--output-partial-info-plist", join(temp, "partial.plist")], { stdio: "pipe" });
  copyFileSync(join(temp, "Assets.car"), join(icons, "Assets.car"));
}
