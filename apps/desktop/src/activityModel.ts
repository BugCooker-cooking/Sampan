import type { Activity } from "./bindings/Activity";
import type { ActivityFile } from "./bindings/ActivityFile";
import type { ActivityLocation } from "./bindings/ActivityLocation";

/** Events can overtake RPC answers, even the answer that started a session. */
export function isNewer(lastSession: number, current: Activity | null, session: number, next: Activity | null): boolean {
  if (session !== lastSession) return session > lastSession;
  if (!current) return false; // already cleared
  return !next || next.revision > current.revision;
}

/** A progress update alone must never move the editor. */
export function latest(state: Activity, since = 0): ActivityFile | ActivityLocation | undefined {
  const file = state.files[0];
  const place = state.location;
  const target = place && place.revision > (file?.revision ?? 0) ? place : file;
  return target && target.revision > since ? target : undefined;
}

export const reviewed = (seen: Record<string, number>, file: ActivityFile) => seen[file.path] === file.revision;

/** Keep no revision once the file reverts, is renamed, or changes again. */
export function currentReviews(seen: Record<string, number>, files: ActivityFile[]) {
  if (!Object.keys(seen).length) return seen;
  return Object.fromEntries(files.filter((file) => reviewed(seen, file)).map((file) => [file.path, file.revision]));
}

export function nextFile(files: ActivityFile[], path: string, direction: -1 | 0 | 1) {
  const at = files.findIndex((f) => f.path === path);
  return files[at < 0 ? 0 : (at + direction + files.length) % files.length];
}
