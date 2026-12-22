import assert from "node:assert/strict";
import { writeFileSync } from "node:fs";

export default async function completionEdit({ app, page, check, mod, file, openFile, placeAfter }) {
  // The editor may have drawn parameter hints by the time we read a call.
  const lines = () => page.locator(".editor-box .cm-content").first().evaluate((node) => {
    const clone = node.cloneNode(true);
    for (const hint of clone.querySelectorAll(".cm-hint")) hint.remove();
    return [...clone.querySelectorAll(".cm-line")].map((line) => line.textContent).join("\n");
  });
  const complete = async (after, expected, key) => {
    await placeAfter(after);
    await page.keyboard.press("Control+Space");
    const first = page.locator(".cm-tooltip-autocomplete li").first();
    await first.waitFor();
    assert.match(await first.innerText(), expected);
    await page.keyboard.press(key);
    await first.waitFor({ state: "detached" });
  };
  await check("Tab replaces the identifier suffix without losing existing arguments", async () => {
    writeFileSync(file("core/src/main/java/shop/core/Suggest.java"), `package shop.core;
import static java.lang.Math.max;
class Suggest {
    String text(String s) { return s.substr旧的(1, 3); }
    int clamp(int a) { return max(0, a); }
    LocalDateTiWrong value;
}
`);
    await app.open();
    await page.locator(".status-bar", { hasText: "个类" }).waitFor();
    await openFile("Suggest.java");
    await complete("s.substr", /^substring\(/, "Tab");
    assert.match(await lines(), /s\.substring\(1, 3\);/);
  });

  await check("accepting an exact static import by Enter never duplicates the suffix", async () => {
    await complete("return ma", /^max\(/, "Enter");
    assert.match(await lines(), /return max\(0, a\);/);
  });

  await check("one undo removes the new import and restores the original identifier", async () => {
    await complete("LocalDateTi", /^LocalDateTime\b/, "Tab");
    const after = await lines();
    assert.match(after, /import java\.time\.LocalDateTime;/);
    assert.match(after, /LocalDateTime value;/);
    await page.keyboard.press(mod + "+z");
    const before = await lines();
    assert.doesNotMatch(before, /import java\.time/);
    assert.match(before, /LocalDateTiWrong value;/);
    assert.match(before, /s\.substring\(1, 3\);/);
  });
}
