//! The Actuaria account: the one sign-in market.actuaria.io uses (Keycloak at auth.actuaria.io), optional. The
//! protocol is in the `actuaria-account` crate (desktop/account); this keeps the state, the OS keychain entry and the
//! page's view of it.
//!
//! The page asks with `/__actuaria/account?do=signin|google|github|create|cancel|signout|manage|dismiss` and gets
//! `window.__ACTUARIA_ACCOUNT__` (`state`: signed-out | signing-in | signed-in, `intent` while signing in, `context`,
//! `error`) with an `actuaria:account` event. Tokens never reach the page: it sees the context whoami named
//! ("Personal", or a company's name; null until whoami answers) and nothing else.
//!
//! Signing in and creating an account are one flow (`acct::Intent`): `signin` opens Keycloak's sign-in page,
//! `google` and `github` go straight to that provider, `create` opens the registration form. The page names one of
//! these words and nothing more: no address or other text of the page's reaches the authorization request.
//!
//! Sign-in happens in the default browser, which comes back to a one-shot listener on 127.0.0.1. The refresh token
//! (an offline token, DPoP-bound to a key made at sign-in and kept with it) is kept in the OS keychain (Keychain on macOS, Credential Manager on Windows, the Secret Service
//! on Linux); without a keychain the sign-in lasts until the app quits. At launch the kept session is checked with
//! the server: a revoked or expired one is forgotten, and offline the app stays signed in.

use actuaria_account::{self as acct, Error, Intent, Server, Session};
use serde::Serialize;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use tauri::{AppHandle, Manager};
use tauri_plugin_opener::OpenerExt;

/// The keychain entry: one per build kind, as settings are (debug builds don't touch the installed app's sign-in).
const KEYCHAIN_SERVICE: &str = if crate::DEV { "io.actuaria.studio.dev" } else { "io.actuaria.studio" };
const KEYCHAIN_USER: &str = "actuaria-account";

#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
struct View {
    /// signed-out | signing-in | signed-in
    state: &'static str,
    /// While signing in: where it started (signin | google | github | create), so the page can say what to finish.
    #[serde(skip_serializing_if = "Option::is_none")]
    intent: Option<&'static str>,
    context: Option<String>,
    error: Option<String>,
}

impl View {
    fn of(session: Option<&Session>, error: Option<String>) -> View {
        match session {
            Some(s) => View { state: "signed-in", intent: None, context: s.context.clone(), error },
            None => View { state: "signed-out", intent: None, context: None, error },
        }
    }
}

#[derive(Default)]
struct Inner {
    session: Option<Session>,
    /// The sign-in under way, if any: its cancel flag and where it started. A newer attempt or a cancel replaces it,
    /// and the replaced attempt's outcome is dropped.
    attempt: Option<(Arc<AtomicBool>, Intent)>,
    error: Option<String>,
}

impl Inner {
    fn view(&self) -> View {
        if let Some((_, intent)) = self.attempt {
            let context = self.session.as_ref().and_then(|s| s.context.clone());
            return View { state: "signing-in", intent: Some(word(intent)), context, error: None };
        }
        View::of(self.session.as_ref(), self.error.clone())
    }
}

#[derive(Default)]
pub struct Accounts(Mutex<Inner>);

const CREATE_TIMED_OUT: &str = "We stopped waiting for the browser. If you created your account, sign in with it now.";

fn word(intent: Intent) -> &'static str {
    match intent {
        Intent::SignIn => "signin",
        Intent::Google => "google",
        Intent::GitHub => "github",
        Intent::Create => "create",
    }
}

fn keychain() -> Option<keyring::Entry> {
    keyring::Entry::new(KEYCHAIN_SERVICE, KEYCHAIN_USER).ok()
}

fn load() -> Option<Session> {
    let raw = keychain()?.get_password().ok()?;
    serde_json::from_str(&raw).ok()
}

fn store(app: &AppHandle, s: &Session) {
    let ok = serde_json::to_string(s).ok().zip(keychain()).map(|(json, k)| k.set_password(&json));
    if !matches!(ok, Some(Ok(()))) {
        crate::app_log(app, "account: no keychain; the sign-in lasts until the app quits");
    }
}

fn forget() {
    if let Some(k) = keychain() {
        let _ = k.delete_credential();
    }
}

/// Send the account state to the page (also on each page load).
pub fn push(app: &AppHandle) {
    let view = app.state::<Accounts>().0.lock().unwrap().view();
    let json = serde_json::to_string(&view).unwrap_or_else(|_| "null".into());
    if let Some(w) = app.get_webview_window(crate::MAIN) {
        let _ = w.eval(format!("window.__ACTUARIA_ACCOUNT__ = {json}; window.dispatchEvent(new Event(\"actuaria:account\"));"));
    }
}

/// At launch: take the kept session, show it, and check it with the server in the background.
pub fn setup(app: &AppHandle) {
    let app = app.clone();
    std::thread::spawn(move || {
        let Some(kept) = load() else { return };
        app.state::<Accounts>().0.lock().unwrap().session = Some(kept.clone());
        push(&app);
        let checked = acct::resume(&Server::actuaria(), &kept);
        {
            let st = app.state::<Accounts>();
            let mut i = st.0.lock().unwrap();
            // Signed out or in again meanwhile: that wins.
            if i.session.as_ref() != Some(&kept) {
                return;
            }
            match checked {
                Ok(next) => {
                    if next != kept {
                        store(&app, &next);
                    }
                    i.session = Some(next);
                }
                Err(Error::InvalidGrant) => {
                    forget();
                    i.session = None;
                    i.error = Some(Error::InvalidGrant.to_string());
                    crate::app_log(&app, "account: the kept sign-in has ended; signed out");
                }
                // Offline, or the server is having a moment: stay signed in.
                Err(e) => crate::app_log(&app, &format!("account: couldn't check the sign-in: {e}")),
            }
        }
        push(&app);
    });
}

/// `/__actuaria/account?do=..` from the page. Runs on page_action's thread.
pub fn action(app: &AppHandle, what: &str) {
    if let Some(intent) = Intent::from_action(what) {
        sign_in(app, intent);
        push(app);
        return;
    }
    match what {
        "cancel" => {
            let st = app.state::<Accounts>();
            let mut i = st.0.lock().unwrap();
            if let Some((flag, _)) = i.attempt.take() {
                flag.store(true, Ordering::SeqCst);
            }
        }
        "signout" => sign_out(app),
        "manage" => {
            let _ = app.opener().open_url(acct::ACCOUNT_URL, None::<&str>);
        }
        "dismiss" => app.state::<Accounts>().0.lock().unwrap().error = None,
        _ => return,
    }
    push(app);
}

/// Sign in, or create the account and sign in with it: the same flow either way, from the page `intent` names.
fn sign_in(app: &AppHandle, intent: Intent) {
    let flag = Arc::new(AtomicBool::new(false));
    {
        let st = app.state::<Accounts>();
        let mut i = st.0.lock().unwrap();
        if let Some((old, _)) = i.attempt.replace((flag.clone(), intent)) {
            old.store(true, Ordering::SeqCst);
        }
        i.error = None;
    }
    let app = app.clone();
    std::thread::spawn(move || {
        let opener = app.clone();
        let result = acct::sign_in(
            &Server::actuaria(),
            intent,
            |url| opener.opener().open_url(url, None::<&str>).map_err(|e| e.to_string()),
            || flag.load(Ordering::SeqCst),
            acct::SIGN_IN_TIMEOUT,
        );
        {
            let st = app.state::<Accounts>();
            let mut i = st.0.lock().unwrap();
            // A newer attempt or a cancel took over: this one's outcome is dropped. A session it got anyway isn't
            // revoked, for the reason below.
            if !i.attempt.as_ref().is_some_and(|(a, _)| Arc::ptr_eq(a, &flag)) {
                return;
            }
            i.attempt = None;
            match result {
                Ok(s) => {
                    store(&app, &s);
                    crate::app_log(&app, &format!("account: signed in ({})", word(intent)));
                    // A session this one replaces is only dropped, not revoked: Keycloak may hold both under
                    // the same browser session, and revoking one would end the other.
                    i.session = Some(s);
                }
                Err(Error::Cancelled) => {}
                // A new account waits on its address being confirmed, which may outlast the wait here; the account
                // is made all the same, and a sign-in with it finishes the job.
                Err(Error::TimedOut) if intent == Intent::Create => {
                    crate::app_log(&app, "account: creating an account timed out");
                    i.error = Some(CREATE_TIMED_OUT.into());
                }
                Err(e) => {
                    crate::app_log(&app, &format!("account: sign-in failed: {e}"));
                    i.error = Some(e.to_string());
                }
            }
        }
        push(&app);
        if let Some(w) = app.get_webview_window(crate::MAIN) {
            let _ = w.unminimize();
            let _ = w.show();
            let _ = w.set_focus();
        }
    });
}

fn sign_out(app: &AppHandle) {
    let session = {
        let st = app.state::<Accounts>();
        let mut i = st.0.lock().unwrap();
        if let Some((flag, _)) = i.attempt.take() {
            flag.store(true, Ordering::SeqCst);
        }
        i.error = None;
        i.session.take()
    };
    // Forgotten here at once; the server is told after (best effort: offline, the token stays valid there until
    // it expires, but the app no longer has it).
    forget();
    push(app);
    if let Some(s) = session {
        match acct::sign_out(&Server::actuaria(), &s) {
            Ok(()) => crate::app_log(app, "account: signed out"),
            Err(e) => crate::app_log(app, &format!("account: signed out here; the server wasn't told: {e}")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn session(sub: &str) -> Session {
        Session { refresh_token: "r".into(), dpop_key: "k".into(), sub: sub.into(), context: Some("Personal".into()) }
    }

    #[test]
    fn the_page_sees_the_state_and_the_context_only() {
        let mut i = Inner::default();
        assert_eq!(serde_json::to_value(i.view()).unwrap(), serde_json::json!({"state":"signed-out","context":null,"error":null}));
        i.session = Some(session("ada"));
        let v = serde_json::to_value(i.view()).unwrap();
        assert_eq!(v, serde_json::json!({"state":"signed-in","context":"Personal","error":null}));
        assert!(!v.to_string().contains("\"r\"") && !v.to_string().contains("\"k\""), "no token or key in the view");
        assert!(!v.to_string().contains("ada"), "no subject in the view");
        i.session.as_mut().unwrap().context = None;
        assert_eq!(serde_json::to_value(i.view()).unwrap()["context"], serde_json::Value::Null, "signed in before whoami answers");
        i.attempt = Some((Arc::new(AtomicBool::new(false)), Intent::Create));
        i.error = Some("old".into());
        assert_eq!(i.view().state, "signing-in");
        assert_eq!(i.view().intent, Some("create"), "the page can say it is an account being made");
        assert_eq!(i.view().error, None);
        i.attempt = None;
        assert!(serde_json::to_value(i.view()).unwrap().get("intent").is_none(), "no intent once it is over");
    }
}
