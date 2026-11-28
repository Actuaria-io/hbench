// Check of New run's "Browse…" for the download folder (not bundled into the app): from viewer/,
// `npx rolldown src/desktop/folder-pick.check.ts --platform node --format esm --file /tmp/folder-pick.check.mjs && node /tmp/folder-pick.check.mjs`.
import { canPickFolder, folderPicker } from "./folder-pick";

const failed: string[] = [];
const check = (ok: boolean, what: string) => ok || failed.push(what);
const settle = () => new Promise((r) => setTimeout(r, 0));

// A page with listeners, as the app's window is.
function fakeWindow(desktop: boolean) {
  const listeners = new Map<string, Set<() => void>>();
  const win = {
    __ACTUARIA_DESKTOP__: desktop ? { version: "0.5.3", platform: "linux" } : undefined,
    __ACTUARIA_FOLDER__: undefined as { path: string | null; error?: string } | undefined,
    addEventListener: (t: string, l: () => void) => void (listeners.get(t) ?? listeners.set(t, new Set()).get(t)!).add(l),
    removeEventListener: (t: string, l: () => void) => void listeners.get(t)?.delete(l),
    // What folder_pick.rs evaluates in the page.
    answer(path: string | null, error?: string) {
      win.__ACTUARIA_FOLDER__ = error ? { path, error } : { path };
      listeners.get("actuaria:folder")?.forEach((l) => l());
    },
    listening: () => listeners.get("actuaria:folder")?.size ?? 0,
  };
  return win;
}

// A browser, and the `?desktop` preview (which sets no __ACTUARIA_DESKTOP__): no Browse button, no request.
check(!canPickFolder({}), "a browser has no folder picker");
const preview = fakeWindow(false);
check(!canPickFolder(preview as never), "the desktop preview hides Browse");
let previewAsks = 0;
check((await folderPicker(preview as never, () => previewAsks++)()).path === null && previewAsks === 0, "the preview never asks the app");

// The app: one request, whose answer fills the field.
const app = fakeWindow(true);
check(canPickFolder(app as never), "the desktop app shows Browse");
let asks = 0;
const pick = folderPicker(app as never, () => asks++);
const first = pick();
const again = pick();
check(first === again && asks === 1, "a second click while the picker is open asks nothing new");
app.answer("/home/ann/test-sets");
check((await first).path === "/home/ann/test-sets" && !(await first).error, "the chosen folder comes back");
check(app.listening() === 0, "the page stops listening once answered");

// Closing the picker leaves the field as it was.
const closed = pick();
check(asks === 2, "the next click asks again");
app.answer(null);
check((await closed).path === null && !(await closed).error, "a closed picker gives no folder");

// A folder the app can't pass on exactly (a name that isn't UTF-8): no folder, and why.
const odd = pick();
app.answer(null, "That folder's name can't be used here; pick another.");
const oddAnswer = await odd;
check(oddAnswer.path === null && oddAnswer.error === "That folder's name can't be used here; pick another.", "an unusable folder says why");
await settle();
if (failed.length) throw new Error(`folder-pick.check failed: ${failed.join("; ")}`);
console.log("folder-pick.check: ok");
