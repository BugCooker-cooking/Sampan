// Draws the app icon from `public/icon.svg`: `node e2e/icon.mjs && npx tauri icon icon.png`
import { readFileSync } from "node:fs";
import { chromium } from "playwright-core";

const svg = readFileSync(new URL("../public/icon.svg", import.meta.url), "utf8");
const browser = await chromium.launch({ channel: "chrome" });
const page = await browser.newPage({ viewport: { width: 1024, height: 1024 } });
// macOS wants a margin of about ten percent around the shape.
await page.setContent(`<style>*{margin:0}svg{display:block;width:824px;margin:100px}</style>${svg}`);
await page.screenshot({ path: "icon.png", omitBackground: true });
await browser.close();
