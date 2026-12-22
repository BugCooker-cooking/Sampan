import assert from "node:assert/strict";
import { copyFileSync, existsSync, mkdirSync, readdirSync } from "node:fs";
import { homedir } from "node:os";
import { basename, join } from "node:path";

/** The driver, wherever it is. */
function findDriver() {
  const below = (folder, depth) => {
    if (!existsSync(folder)) return undefined;
    const entries = readdirSync(folder, { withFileTypes: true });
    const jar = entries.find((e) => /^sqlite-jdbc-[\d.]+\.jar$/.test(e.name));
    if (jar) return join(folder, jar.name);
    for (const entry of depth > 0 ? entries.filter((e) => e.isDirectory()) : []) {
      const found = below(join(folder, entry.name), depth - 1);
      if (found) return found;
    }
  };
  return below(join(homedir(), ".m2/repository/org/xerial/sqlite-jdbc"), 1) ?? below("/Applications/Android Studio.app/Contents/plugins/android/lib", 0);
}

export function prepareSqlite(app) {
  const driver = findDriver();
  if (!driver) {
    assert.ok(!process.env.SAMPAN_REQUIRE_JDBC, "SAMPAN_REQUIRE_JDBC is set, but there is no driver for SQLite");
    console.log("skipped: there is no driver for SQLite on this computer");
    return false;
  }
  // It goes where Sampan keeps those that it downloads.
  const version = /([\d.]+)\.jar$/.exec(driver)[1];
  const place = join(app.tmp, "sampan/data/drivers/org/xerial/sqlite-jdbc", version);
  mkdirSync(place, { recursive: true });
  copyFileSync(driver, join(place, basename(driver)));
  return true;
}
