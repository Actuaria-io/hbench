//! `/__actuaria/pick-folder`: New run's "Browse…" beside Download dir. The app opens the OS folder picker and hands
//! the page the folder the user chose (or none) as `window.__ACTUARIA_FOLDER__` with an `actuaria:folder` event, the
//! way run_link.rs hands over a run link. The route takes nothing from the page: no path, no title, no start folder.
//! It only opens the picker, one at a time; a request while one is open is dropped (that picker's answer is the
//! one the page waits for). The page asks on a click; the app can't tell a click from a script, so what a script
//! could do with this is open the picker, which the user then closes.

use serde::Serialize;
use std::sync::atomic::{AtomicBool, Ordering};
use tauri::AppHandle;
use tauri_plugin_dialog::DialogExt;

/// Whether a picker is open.
static OPEN: AtomicBool = AtomicBool::new(false);

/// A picker held open; dropping it lets the next one open.
struct Open<'a>(&'a AtomicBool);

impl Drop for Open<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::SeqCst);
    }
}

/// Take `gate`, unless a picker holds it.
fn begin(gate: &AtomicBool) -> Option<Open<'_>> {
    gate.compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst).ok().map(|_| Open(gate))
}

#[derive(Serialize)]
struct Answer {
    /// The folder chosen; None when the user closed the picker.
    path: Option<String>,
}

/// The script that hands `answer` to the page.
fn script(answer: &Answer) -> String {
    let json = serde_json::to_string(answer).unwrap_or_else(|_| "{\"path\":null}".into());
    format!("window.__ACTUARIA_FOLDER__ = {json}; window.dispatchEvent(new Event(\"actuaria:folder\"));")
}

/// Open the folder picker (blocks until it closes; page_action runs this on its own thread) and answer the page.
pub fn action(app: &AppHandle) {
    let Some(_open) = begin(&OPEN) else { return };
    let mut dialog = app.dialog().file().set_title("Choose where test sets download");
    if let Some(w) = crate::main_window(app) {
        dialog = dialog.set_parent(&w);
    }
    let path = dialog.blocking_pick_folder().and_then(|p| p.into_path().ok()).map(|p| p.to_string_lossy().into_owned());
    if let Some(w) = crate::main_window(app) {
        let _ = w.eval(script(&Answer { path }));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Barrier};

    #[test]
    fn one_picker_at_a_time() {
        let gate = AtomicBool::new(false);
        let first = begin(&gate).expect("the first picker opens");
        assert!(begin(&gate).is_none(), "a second request while one is open is dropped");
        drop(first);
        let again = begin(&gate);
        assert!(again.is_some(), "once it closes, the next one opens");
    }

    #[test]
    fn racing_requests_open_one_picker() {
        let gate = Arc::new(AtomicBool::new(false));
        let start = Arc::new(Barrier::new(8));
        let opened: Vec<bool> = (0..8)
            .map(|_| {
                let (g, s) = (gate.clone(), start.clone());
                std::thread::spawn(move || {
                    s.wait();
                    let held = begin(&g);
                    let ok = held.is_some();
                    // Hold it until every thread has tried.
                    std::thread::sleep(std::time::Duration::from_millis(50));
                    ok
                })
            })
            .collect::<Vec<_>>()
            .into_iter()
            .map(|t| t.join().unwrap())
            .collect();
        assert_eq!(opened.iter().filter(|o| **o).count(), 1);
        assert!(!gate.load(Ordering::SeqCst), "the gate opens again when the picker closes");
    }

    #[test]
    fn the_path_reaches_the_page_as_json() {
        let s = script(&Answer { path: Some("C:\\Users\\ann\\\"x\"</script>".into()) });
        assert!(s.starts_with("window.__ACTUARIA_FOLDER__ = {\"path\":\"C:\\\\Users\\\\ann\\\\\\\"x\\\"</script>\"};"), "{s}");
        assert!(script(&Answer { path: None }).contains("{\"path\":null}"));
    }
}
