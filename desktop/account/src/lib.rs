//! Signing in to the Actuaria account (the one market.actuaria.io uses) from Actuaria Studio Essentials, kept
//! apart from the Tauri app so it builds and tests without the webview.
//!
//! The account is a Keycloak realm, `market` on auth.actuaria.io. The app is a public OAuth client (no secret:
//! anything shipped in the app can be read out of it) and signs in the way RFC 8252 asks a native app to: in the
//! user's own browser, never a webview of the app's, with the authorization code flow and PKCE (S256), and the
//! code handed back to a one-shot listener on the loopback interface (`http://127.0.0.1:<port>/callback`).
//!
//! What the app keeps is a [`Session`]: the refresh token (an offline token, so the sign-in lasts across launches),
//! and who it is for. The app stores it in the OS keychain; nothing here touches the disk.

pub mod claims;
pub mod loopback;
pub mod oidc;
pub mod token;

use serde::{Deserialize, Serialize};
use std::time::{Duration, Instant};

pub use claims::Identity;

/// The realm's issuer. Tokens and endpoints come from this one host only (see `token::post`).
pub const ISSUER: &str = "https://auth.actuaria.io/realms/market";
/// The host of [`ISSUER`].
pub const AUTH_HOST: &str = "auth.actuaria.io";
/// The app's client in the realm: public, standard flow only, PKCE S256 required, redirect `http://127.0.0.1/*`.
pub const CLIENT_ID: &str = "studio-essentials";
/// What the app asks for: who the user is (`openid email`) and a refresh token that outlives the browser's
/// session (`offline_access`).
pub const SCOPE: &str = "openid email offline_access";
/// The account's own pages, where the user manages it (opened in the browser).
pub const ACCOUNT_URL: &str = "https://account.actuaria.io/account";

/// A signed-in user, as the app keeps it between launches.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Session {
    pub refresh_token: String,
    pub sub: String,
    pub email: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// The user started another sign-in, or cancelled this one.
    Cancelled,
    /// No answer from the browser in time.
    TimedOut,
    /// The sign-in page said no (the user cancelled there, or the account can't use the app).
    Denied(String),
    /// The refresh token is no longer good: signed out elsewhere, revoked, or expired.
    InvalidGrant,
    /// The sign-in server could not be reached.
    Network(String),
    /// An answer that doesn't hold up (wrong issuer, audience, nonce, a malformed token...).
    Invalid(String),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::Cancelled => write!(f, "Sign-in was cancelled."),
            Error::TimedOut => write!(f, "Sign-in timed out. Try again."),
            Error::Denied(why) => write!(f, "Sign-in didn't complete: {why}"),
            Error::InvalidGrant => write!(f, "Your sign-in has expired. Sign in again."),
            Error::Network(e) => write!(f, "Couldn't reach the Actuaria account: {e}"),
            Error::Invalid(e) => write!(f, "The Actuaria account answered unexpectedly: {e}"),
        }
    }
}

impl std::error::Error for Error {}

/// How long a sign-in waits for the browser.
pub const SIGN_IN_TIMEOUT: Duration = Duration::from_secs(10 * 60);

/// Sign in: listen on the loopback interface, hand `open_browser` the authorization URL, wait for the code (until
/// `cancelled()` or the timeout), exchange it and check the ID token. Blocks; run it on its own thread.
pub fn sign_in(
    open_browser: impl FnOnce(&str) -> Result<(), String>,
    cancelled: impl Fn() -> bool,
    timeout: Duration,
) -> Result<Session, Error> {
    let listener = loopback::Loopback::bind().map_err(|e| Error::Network(format!("no loopback port: {e}")))?;
    let request = oidc::Request::new(listener.redirect_uri()).map_err(Error::Invalid)?;
    open_browser(request.authorize_url().as_str()).map_err(|e| Error::Network(format!("couldn't open the browser: {e}")))?;
    let code = listener.wait(&request.state, Instant::now() + timeout, &cancelled)?;
    if cancelled() {
        return Err(Error::Cancelled);
    }
    let tokens = token::exchange(&code, &request.pkce.verifier, &request.redirect_uri)?;
    let id_token = tokens.id_token.ok_or_else(|| Error::Invalid("no ID token".into()))?;
    let who = claims::identity(&id_token, Some(&request.nonce), claims::now())?;
    let refresh_token = tokens.refresh_token.ok_or_else(|| Error::Invalid("no refresh token".into()))?;
    Ok(Session { refresh_token, sub: who.sub, email: who.email })
}

/// Check a kept session with the server (at launch). Returns it updated: the refresh token if the server rotated
/// it, the email if it changed. [`Error::InvalidGrant`] means the session is over.
pub fn resume(session: &Session) -> Result<Session, Error> {
    let tokens = token::refresh(&session.refresh_token)?;
    let mut next = session.clone();
    if let Some(rt) = tokens.refresh_token {
        next.refresh_token = rt;
    }
    if let Some(id) = tokens.id_token {
        let who = claims::identity(&id, None, claims::now())?;
        if who.sub != session.sub {
            return Err(Error::Invalid("the refreshed token is for someone else".into()));
        }
        next.email = who.email;
    }
    Ok(next)
}

/// Revoke the session's refresh token at the server (sign out). The app forgets the session either way.
pub fn sign_out(session: &Session) -> Result<(), Error> {
    token::revoke(&session.refresh_token)
}
