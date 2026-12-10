//! Signing in to the Actuaria account (the one market.actuaria.io uses) from Actuaria Studio Essentials, kept
//! apart from the Tauri app so it builds and tests without the webview.
//!
//! The account is a Keycloak realm, `market` on auth.actuaria.io. The app is a public OAuth client (no secret:
//! anything shipped in the app can be read out of it) and signs in the way RFC 8252 asks a native app to: in the
//! user's own browser, never a webview of the app's, with the authorization code flow and PKCE (S256), and the
//! code handed back to a one-shot listener on the loopback interface (`http://127.0.0.1:<port>/callback`).
//!
//! The realm's client (`studio-essentials`) is defined in Actuaria-io/eval-infra, `tofu/keycloak/clients.tf`:
//! the `basic` scope by default and `offline_access` optional (so the app asks for `openid offline_access`, nothing
//! more), consent required, and the refresh token DPoP-bound by the realm's client policy (`dpop.rs`). Its ID token
//! carries `sub` and no email address; who is signed in, as the market knows them, comes from whoami (`whoami.rs`).
//!
//! What the app keeps is a [`Session`]: the refresh token (an offline token, so the sign-in lasts across launches),
//! the DPoP key it is bound to, whom it is for and the context whoami last named. The app stores it in the OS
//! keychain; nothing here touches the disk.

pub mod claims;
pub mod dpop;
mod http;
pub mod loopback;
pub mod oidc;
pub mod token;
pub mod whoami;

use serde::{Deserialize, Serialize};
use std::time::{Duration, Instant};

pub use claims::Identity;
pub use oidc::{Intent, Server};

/// The realm's issuer. Tokens and endpoints come from this one host only (see `token::post`).
pub const ISSUER: &str = "https://auth.actuaria.io/realms/market";
/// The host of [`ISSUER`].
pub const AUTH_HOST: &str = "auth.actuaria.io";
/// The app's client in the realm: public, standard flow only, PKCE S256 required, the one redirect
/// `http://127.0.0.1/callback` (Keycloak takes any port on a loopback redirect).
pub const CLIENT_ID: &str = "studio-essentials";
/// What the app asks for: an ID token (`openid`) and a refresh token that outlives the browser's session
/// (`offline_access`). Nothing else is allowed to the client; no organisation scope, so the token is for the
/// personal context (sign-in-products.md 5.5).
pub const SCOPE: &str = "openid offline_access";
/// The market API's whoami.
pub const WHOAMI_URL: &str = "https://api.actuaria.io/whoami";
/// The account's own pages, where the user manages it (opened in the browser).
pub const ACCOUNT_URL: &str = "https://account.actuaria.io/account";

/// A signed-in user, as the app keeps it between launches. Its `Debug` shows neither the token nor the key.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Session {
    pub refresh_token: String,
    /// The DPoP key the refresh token is bound to (PKCS#8 PEM).
    pub dpop_key: String,
    pub sub: String,
    /// The context whoami last named ("Personal", or a company's name); `None` until whoami has answered.
    pub context: Option<String>,
}

impl std::fmt::Debug for Session {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Session").field("sub", &self.sub).field("context", &self.context).finish_non_exhaustive()
    }
}

impl Session {
    fn key(&self) -> Option<dpop::Key> {
        dpop::Key::from_pem(&self.dpop_key)
    }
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

/// How long a sign-in waits for the browser (sign-in-products.md 7.2, step 4).
pub const SIGN_IN_TIMEOUT: Duration = Duration::from_secs(5 * 60);

/// Sign in, or create the account and sign in with it (`intent`: the page Keycloak opens on; the rest is the same):
/// listen on the loopback interface, hand `open_browser` the authorization URL, wait for the code (until
/// `cancelled()` or the timeout), exchange it with a new DPoP key, check the ID token, and ask whoami for the
/// context, which also makes a new account's personal organisation. Blocks; run it on its own thread.
pub fn sign_in(
    server: &Server,
    intent: Intent,
    open_browser: impl FnOnce(&str) -> Result<(), String>,
    cancelled: impl Fn() -> bool,
    timeout: Duration,
) -> Result<Session, Error> {
    let key = dpop::Key::generate().map_err(Error::Invalid)?;
    let listener = loopback::Loopback::bind().map_err(|e| Error::Network(format!("no loopback port: {e}")))?;
    let request = oidc::Request::new(listener.redirect_uri(), intent).map_err(Error::Invalid)?;
    open_browser(request.authorize_url(server).as_str()).map_err(|e| Error::Network(format!("couldn't open the browser: {e}")))?;
    let code = listener.wait(&request.state, &server.issuer, Instant::now() + timeout, &cancelled)?;
    if cancelled() {
        return Err(Error::Cancelled);
    }
    let tokens = token::exchange(server, &key, &code, &request.pkce.verifier, &request.redirect_uri)?;
    let id_token = tokens.id_token.ok_or_else(|| Error::Invalid("no ID token".into()))?;
    let who = claims::identity(&id_token, &server.issuer, Some(&request.nonce), claims::now())?;
    let refresh_token = tokens.refresh_token.ok_or_else(|| Error::Invalid("no refresh token".into()))?;
    let context = whoami::current(server, &tokens.access_token).ok().flatten();
    Ok(Session { refresh_token, dpop_key: key.to_pem().map_err(Error::Invalid)?.to_string(), sub: who.sub, context })
}

/// Check a kept session with the server (at launch). Returns it updated: the refresh token if the server rotated
/// it, the context if whoami answered. [`Error::InvalidGrant`] means the session is over (a kept session whose key
/// is missing or damaged is over too, and its token is not sent).
pub fn resume(server: &Server, session: &Session) -> Result<Session, Error> {
    let key = session.key().ok_or(Error::InvalidGrant)?;
    let tokens = token::refresh(server, &key, &session.refresh_token)?;
    let mut next = session.clone();
    if let Some(rt) = tokens.refresh_token {
        next.refresh_token = rt;
    }
    if let Some(id) = tokens.id_token {
        let who = claims::identity(&id, &server.issuer, None, claims::now())?;
        if who.sub != session.sub {
            return Err(Error::Invalid("the refreshed token is for someone else".into()));
        }
    }
    if let Ok(context) = whoami::current(server, &tokens.access_token) {
        next.context = context;
    }
    Ok(next)
}

/// Revoke the session's refresh token at the server (sign out). The app forgets the session either way; without its
/// key the token can't be used, or revoked, by anyone.
pub fn sign_out(server: &Server, session: &Session) -> Result<(), Error> {
    match session.key() {
        Some(key) => token::revoke(server, &key, &session.refresh_token),
        None => Ok(()),
    }
}

#[cfg(test)]
mod e2e;
