//! `/__actuaria/pick-folder`: New run's "Browse…" beside Download dir. The app opens the OS folder picker and hands
//! the page the folder the user chose (or none) as `window.__ACTUARIA_FOLDER__` with an `actuaria:folder` event, the
//! way run_link.rs hands over a run link. The route takes nothing from the page: no path, no title, no start folder.
//! It only opens the picker, one at a time, and not again for [`COOLDOWN`] after one closes: a request while one is
//! open, or just after, is dropped. The page asks on a click; the app can't tell a click from a script, so what a
//! script could do with this is open the picker, which the user then closes, and the cooldown stops it reopening
//! the picker in a loop. The same gate holds the File menu's Open Folder… picker (`/__actuaria/open-folder`).

use serde::Serialize;
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::{Duration, Instant};
use tauri::AppHandle;
use tauri_plugin_dialog::DialogExt;

/// How long after a picker closes before the page can open another.
pub(crate) const COOLDOWN: Duration = Duration::from_millis(1500);

/// Whether a picker is open, and when the last one closed.
#[derive(Default)]
pub(crate) struct Gate(Mutex<(bool, Option<Instant>)>);

/// The app's folder pickers (this one and Open Folder…): one at a time, with [`COOLDOWN`] between them.
pub(crate) static PICKERS: Gate = Gate(Mutex::new((false, None)));

/// A picker held open; dropping it starts the cooldown.
pub(crate) struct Open<'a>(&'a Gate);

impl Drop for Open<'_> {
    fn drop(&mut self) {
        self.0.close_at(Instant::now());
    }
}

impl Gate {
    /// The picker closed at `at`.
    fn close_at(&self, at: Instant) {
        *self.0.lock().unwrap_or_else(|e| e.into_inner()) = (false, Some(at));
    }

    /// Take the gate at `now`, unless a picker is open or one closed less than [`COOLDOWN`] before.
    fn begin_at(&self, now: Instant) -> Option<Open<'_>> {
        let mut g = self.0.lock().unwrap_or_else(|e| e.into_inner());
        let cooling = g.1.is_some_and(|closed| now.saturating_duration_since(closed) < COOLDOWN);
        if g.0 || cooling {
            return None;
        }
        g.0 = true;
        Some(Open(self))
    }

    pub(crate) fn begin(&self) -> Option<Open<'_>> {
        self.begin_at(Instant::now())
    }
}

/// What a folder name the page can't use says.
const NOT_UTF8: &str = "That folder's name can't be used here; pick another.";

#[derive(Serialize, Debug, PartialEq)]
struct Answer {
    /// The folder chosen; None when the user closed the picker or its name can't be used.
    path: Option<String>,
    /// Why there's no folder, when the user picked one.
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<&'static str>,
}

/// The answer for the folder picked: its path exactly, never a lossy copy of it.
fn answer(picked: Option<PathBuf>) -> Answer {
    match picked.map(|p| p.into_os_string().into_string()) {
        None => Answer { path: None, error: None },
        Some(Ok(path)) => Answer { path: Some(path), error: None },
        Some(Err(_)) => Answer { path: None, error: Some(NOT_UTF8) },
    }
}

/// The script that hands `answer` to the page.
fn script(answer: &Answer) -> String {
    let json = serde_json::to_string(answer).unwrap_or_else(|_| "{\"path\":null}".into());
    format!("window.__ACTUARIA_FOLDER__ = {json}; window.dispatchEvent(new Event(\"actuaria:folder\"));")
}

/// Open the folder picker (blocks until it closes; page_action runs this on its own thread) and answer the page.
pub fn action(app: &AppHandle) {
    let Some(_open) = PICKERS.begin() else { return };
    let mut dialog = app.dialog().file().set_title("Choose where test sets download");
    if let Some(w) = crate::main_window(app) {
        dialog = dialog.set_parent(&w);
    }
    let picked = dialog.blocking_pick_folder().and_then(|p| p.into_path().ok());
    if let Some(w) = crate::main_window(app) {
        let _ = w.eval(script(&answer(picked)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Barrier};

    fn gate() -> Gate {
        Gate(Mutex::new((false, None)))
    }

    #[test]
    fn one_picker_at_a_time() {
        let g = gate();
        let t0 = Instant::now();
        let first = g.begin_at(t0).expect("the first picker opens");
        assert!(g.begin_at(t0).is_none(), "a second request while one is open is dropped");
        drop(first);
        let closed = Instant::now();
        assert!(g.begin_at(closed).is_none(), "right after it closes, a request is dropped");
        assert!(g.begin_at(closed + COOLDOWN - Duration::from_millis(1)).is_none(), "still cooling down");
        assert!(g.begin_at(closed + COOLDOWN).is_some(), "after the cooldown the next one opens");
    }

    #[test]
    fn a_script_cant_reopen_the_picker_in_a_loop() {
        // A request every 200 ms for 3 s, each picker closed at once: one picker per cooldown at most.
        let g = gate();
        let start = Instant::now();
        let mut opened = 0;
        for i in 0..15u32 {
            let at = start + Duration::from_millis(200) * i;
            if let Some(open) = g.begin_at(at) {
                opened += 1;
                // Closed 10 ms later.
                std::mem::forget(open);
                g.close_at(at + Duration::from_millis(10));
            }
        }
        assert_eq!(opened, 2, "3 s of requests open a picker at 0 s and 1.6 s only");
    }

    #[test]
    fn racing_requests_open_one_picker() {
        let g = Arc::new(gate());
        let start = Arc::new(Barrier::new(8));
        let opened: Vec<bool> = (0..8)
            .map(|_| {
                let (g, s) = (g.clone(), start.clone());
                std::thread::spawn(move || {
                    s.wait();
                    let held = g.begin();
                    let ok = held.is_some();
                    // Hold it until every thread has tried.
                    std::thread::sleep(Duration::from_millis(50));
                    ok
                })
            })
            .collect::<Vec<_>>()
            .into_iter()
            .map(|t| t.join().unwrap())
            .collect();
        assert_eq!(opened.iter().filter(|o| **o).count(), 1);
        assert!(!g.0.lock().unwrap().0, "the gate is free again (after its cooldown) when the picker closes");
    }

    #[test]
    fn the_path_reaches_the_page_as_json() {
        let s = script(&answer(Some(PathBuf::from("C:\\Users\\ann\\\"x\"</script>"))));
        assert!(s.starts_with("window.__ACTUARIA_FOLDER__ = {\"path\":\"C:\\\\Users\\\\ann\\\\\\\"x\\\"</script>\"};"), "{s}");
        assert!(script(&answer(None)).contains("{\"path\":null}"));
    }

    #[cfg(unix)]
    #[test]
    fn a_folder_name_that_isnt_utf8_is_refused_not_changed() {
        use std::os::unix::ffi::OsStrExt;
        let odd = PathBuf::from(std::ffi::OsStr::from_bytes(b"/home/ann/caf\xe9"));
        assert_eq!(answer(Some(odd)), Answer { path: None, error: Some(NOT_UTF8) });
        assert!(script(&answer(Some(PathBuf::from("/home/ann/x")))).contains("{\"path\":\"/home/ann/x\"}"));
    }
}
