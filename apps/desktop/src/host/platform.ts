import { invoke } from "@tauri-apps/api/core";
import { call, inDesktopApp } from "./api";

export const isMac = /mac/i.test(navigator.platform);

/** Asks for a folder with the system's dialog. Returns `undefined` in a browser. */
export async function pickFolder(title: string): Promise<string | null | undefined> {
  if (!inDesktopApp) return undefined;
  const { open } = await import("@tauri-apps/plugin-dialog");
  return open({ directory: true, title });
}

/** Asks for a file with the system's dialog. Returns `undefined` in a browser. */
export async function pickFile(title: string, extensions: string[]): Promise<string | null | undefined> {
  if (!inDesktopApp) return undefined;
  const { open } = await import("@tauri-apps/plugin-dialog");
  return open({ directory: false, multiple: false, title, filters: extensions.length ? [{ name: extensions.join(", "), extensions }] : [] });
}

/** Asks where to put a new file with the system's dialog. Returns `undefined` in a browser. */
export async function pickNewFile(title: string, path: string, extension: string): Promise<string | null | undefined> {
  if (!inDesktopApp) return undefined;
  const { save } = await import("@tauri-apps/plugin-dialog");
  return save({ title, defaultPath: path, filters: [{ name: extension.toUpperCase(), extensions: [extension] }] });
}

/** Names what is in the menu bar of macOS, which does not know the language of the page. */
export async function nameMenu(words: Record<string, string>): Promise<void> {
  if (inDesktopApp && isMac) await invoke("name_menu", { words });
}

export async function setWindowTitle(title: string): Promise<void> {
  document.title = title;
  if (inDesktopApp) {
    const { getCurrentWindow } = await import("@tauri-apps/api/window");
    await getCurrentWindow().setTitle(title);
  }
}

/** Tells the user that something waits for them, if they look at another window. */
export async function drawAttention(): Promise<void> {
  if (!inDesktopApp || document.hasFocus()) return;
  const { getCurrentWindow, UserAttentionType } = await import("@tauri-apps/api/window");
  await getCurrentWindow().requestUserAttention(UserAttentionType.Informational);
}

export const homeFolder = async () => (await call("app.info", {})).home;

/** `/` and `\` both separate folders on Windows. */
export const baseName = (path: string) => path.split(/[\\/]/).pop() ?? path;
export const folderOf = (path: string) => path.replace(/[\\/][^\\/]*$/, "");
export const joinPath = (folder: string, name: string) => {
  const separator = folder.includes("\\") ? "\\" : "/";
  return folder.replace(/[\\/]$/, "") + separator + name.replace(/[\\/]/g, separator);
};
export const extensionOf = (path: string) => /\.([^.\\/]+)$/.exec(path)?.[1]?.toLowerCase() ?? "";

export function relativePath(root: string, path: string): string {
  return path.startsWith(root) ? path.slice(root.length).replace(/^[\\/]/, "").replace(/\\/g, "/") : path;
}
