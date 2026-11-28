// New run's "Browse…" beside the download folder. In the desktop app it asks for `/__actuaria/pick-folder`, which
// opens the OS folder picker and answers with `window.__ACTUARIA_FOLDER__` and an `actuaria:folder` event
// (desktop/src-tauri/src/folder_pick.rs). The route takes nothing from the page. Outside the app (a browser, or the
// `?desktop` preview) there is no picker, so the button isn't shown.

declare global {
  interface Window {
    __ACTUARIA_FOLDER__?: { path: string | null };
  }
}

type Win = Pick<Window, "__ACTUARIA_DESKTOP__" | "__ACTUARIA_FOLDER__" | "addEventListener" | "removeEventListener">;

/** Whether this page runs in the desktop app, which has a folder picker. The preview doesn't. */
export const canPickFolder = (win: Partial<Win>) => !!win.__ACTUARIA_DESKTOP__;

/**
 * The picker for `win`; `ask` sends the app the request (`native("pick-folder")`). One request at a time: asking
 * again while the picker is open gets the same answer. Resolves to the folder chosen, or null when the user closed
 * the picker.
 */
export function folderPicker(win: Win, ask: () => void): () => Promise<string | null> {
  let pending: Promise<string | null> | null = null;
  return () => {
    if (!canPickFolder(win)) return Promise.resolve(null);
    if (pending) return pending;
    pending = new Promise((resolve) => {
      const answered = () => {
        win.removeEventListener("actuaria:folder", answered);
        const path = win.__ACTUARIA_FOLDER__?.path;
        pending = null;
        resolve(typeof path === "string" && path ? path : null);
      };
      win.addEventListener("actuaria:folder", answered);
      ask();
    });
    return pending;
  };
}
