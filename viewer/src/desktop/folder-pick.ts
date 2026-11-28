// New run's "Browse…" beside the download folder. In the desktop app it asks for `/__actuaria/pick-folder`, which
// opens the OS folder picker and answers with `window.__ACTUARIA_FOLDER__` and an `actuaria:folder` event
// (desktop/src-tauri/src/folder_pick.rs). The route takes nothing from the page. Outside the app (a browser, or the
// `?desktop` preview) there is no picker, so the button isn't shown.

declare global {
  interface Window {
    __ACTUARIA_FOLDER__?: { path: string | null; error?: string };
  }
}

type Win = Pick<Window, "__ACTUARIA_DESKTOP__" | "__ACTUARIA_FOLDER__" | "addEventListener" | "removeEventListener">;

/** Whether this page runs in the desktop app, which has a folder picker. The preview doesn't. */
export const canPickFolder = (win: Partial<Win>) => !!win.__ACTUARIA_DESKTOP__;

/** The folder chosen; neither when the user closed the picker; `error` when the app can't use the folder picked. */
export interface Picked {
  path: string | null;
  error?: string;
}

/**
 * The picker for `win`; `ask` sends the app the request (`native("pick-folder")`). One request at a time: asking
 * again while the picker is open gets the same answer.
 */
export function folderPicker(win: Win, ask: () => void): () => Promise<Picked> {
  let pending: Promise<Picked> | null = null;
  return () => {
    if (!canPickFolder(win)) return Promise.resolve({ path: null });
    if (pending) return pending;
    pending = new Promise((resolve) => {
      const answered = () => {
        win.removeEventListener("actuaria:folder", answered);
        const a = win.__ACTUARIA_FOLDER__;
        pending = null;
        resolve({ path: typeof a?.path === "string" && a.path ? a.path : null, ...(typeof a?.error === "string" ? { error: a.error } : {}) });
      };
      win.addEventListener("actuaria:folder", answered);
      ask();
    });
    return pending;
  };
}
