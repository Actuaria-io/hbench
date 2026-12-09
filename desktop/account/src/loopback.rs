//! The redirect's end: a listener on 127.0.0.1 at a port the OS picks (RFC 8252, section 7.3), which waits for
//! the browser's `GET /callback?code=..&state=..` and answers it with a page saying to go back to the app.
//!
//! Anything else that connects is answered and otherwise ignored: other paths, and callbacks whose `state` isn't
//! this attempt's (so another local program can't feed the app a code of its own, nor end the wait). A callback with
//! this attempt's `state` must also name the realm as its `iss` (RFC 9207; Keycloak sends it): one that names
//! another issuer, or none, ends the attempt without redeeming the code (a mix-up).

use std::io::{ErrorKind, Read, Write};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::time::{Duration, Instant};
use url::Url;

use crate::Error;

/// The most a request may send before its headers end.
const MAX_REQUEST: usize = 8 * 1024;
/// How long a connection may take to send its request (a browser's idle preconnect is dropped after this).
const READ_TIMEOUT: Duration = Duration::from_secs(3);

pub struct Loopback {
    listener: TcpListener,
    port: u16,
}

impl Loopback {
    pub fn bind() -> std::io::Result<Loopback> {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
        let port = listener.local_addr()?.port();
        listener.set_nonblocking(true)?;
        Ok(Loopback { listener, port })
    }

    pub fn redirect_uri(&self) -> String {
        format!("http://127.0.0.1:{}/callback", self.port)
    }

    /// Wait for this attempt's callback and return its code.
    pub fn wait(self, state: &str, issuer: &str, deadline: Instant, cancelled: &dyn Fn() -> bool) -> Result<String, Error> {
        loop {
            if cancelled() {
                return Err(Error::Cancelled);
            }
            if Instant::now() >= deadline {
                return Err(Error::TimedOut);
            }
            match self.listener.accept() {
                Ok((stream, _)) => {
                    if let Some(outcome) = serve(stream, state, issuer) {
                        return outcome;
                    }
                }
                Err(e) if e.kind() == ErrorKind::WouldBlock || e.kind() == ErrorKind::Interrupted => {
                    std::thread::sleep(Duration::from_millis(100));
                }
                Err(e) => return Err(Error::Network(format!("the loopback listener failed: {e}"))),
            }
        }
    }
}

/// What one request to the listener amounts to.
#[derive(Debug, PartialEq, Eq)]
pub enum Verdict {
    /// Not the callback: 404, keep waiting.
    NotFound,
    /// The callback, but not this attempt's or not well formed: 400, keep waiting.
    Ignore,
    /// This attempt's code.
    Code(String),
    /// This attempt, refused by the sign-in page.
    Failed(String),
}

/// Judge a request target (`/callback?...`) against the attempt's `state` and the realm's issuer.
pub fn judge(target: &str, state: &str, issuer: &str) -> Verdict {
    if !target.starts_with('/') || target.starts_with("//") {
        return Verdict::NotFound;
    }
    let Ok(u) = Url::parse(&format!("http://127.0.0.1{target}")) else { return Verdict::NotFound };
    if u.path() != "/callback" {
        return Verdict::NotFound;
    }
    let mut pairs: Vec<(String, String)> = u.query_pairs().into_owned().collect();
    pairs.sort();
    // Each parameter once: a repeated one is not a callback this app takes.
    if pairs.windows(2).any(|w| w[0].0 == w[1].0) {
        return Verdict::Ignore;
    }
    let get = |k: &str| pairs.iter().find(|(n, _)| n == k).map(|(_, v)| v.as_str());
    if get("state") != Some(state) || state.is_empty() {
        return Verdict::Ignore;
    }
    if get("iss") != Some(issuer) {
        return Verdict::Failed("the answer didn't come from the Actuaria account.".into());
    }
    if let Some(err) = get("error") {
        let why = match (err, get("error_description")) {
            ("access_denied", _) => "you cancelled it on the sign-in page.".to_string(),
            (_, Some(d)) if !d.trim().is_empty() => format!("{}.", clip(d.trim(), 200)),
            (e, _) => format!("{}.", clip(e, 80)),
        };
        return Verdict::Failed(why);
    }
    match get("code") {
        Some(c) if !c.is_empty() && c.len() <= 2048 => Verdict::Code(c.to_string()),
        _ => Verdict::Ignore,
    }
}

fn clip(s: &str, max: usize) -> String {
    s.chars().filter(|c| !c.is_control()).take(max).collect()
}

/// Read one request's target from `stream`, answer it, and say whether the wait is over.
fn serve(mut stream: TcpStream, state: &str, issuer: &str) -> Option<Result<String, Error>> {
    let _ = stream.set_nonblocking(false);
    let _ = stream.set_read_timeout(Some(READ_TIMEOUT));
    let _ = stream.set_write_timeout(Some(READ_TIMEOUT));
    let target = read_target(&mut stream)?;
    let verdict = judge(&target, state, issuer);
    let (status, page, outcome) = match verdict {
        Verdict::NotFound => ("404 Not Found", page_not_found(), None),
        Verdict::Ignore => ("400 Bad Request", page_ignored(), None),
        Verdict::Code(c) => ("200 OK", page_done(), Some(Ok(c))),
        Verdict::Failed(why) => ("200 OK", page_failed(), Some(Err(Error::Denied(why)))),
    };
    let _ = respond(&mut stream, status, &page);
    outcome
}

/// The target of a `GET` request line, if the request is one.
fn read_target(stream: &mut impl Read) -> Option<String> {
    let mut buf = Vec::with_capacity(1024);
    let mut chunk = [0u8; 1024];
    while !buf.windows(4).any(|w| w == b"\r\n\r\n") {
        let n = stream.read(&mut chunk).ok()?;
        if n == 0 {
            break;
        }
        buf.extend_from_slice(&chunk[..n]);
        if buf.len() > MAX_REQUEST {
            return None;
        }
    }
    parse_request_line(&buf)
}

pub fn parse_request_line(buf: &[u8]) -> Option<String> {
    let line_end = buf.windows(2).position(|w| w == b"\r\n")?;
    let line = std::str::from_utf8(&buf[..line_end]).ok()?;
    let mut parts = line.split(' ');
    match (parts.next(), parts.next(), parts.next(), parts.next()) {
        (Some("GET"), Some(target), Some(v), None) if v.starts_with("HTTP/1.") => Some(target.to_string()),
        _ => None,
    }
}

fn respond(stream: &mut TcpStream, status: &str, body: &str) -> std::io::Result<()> {
    let head = format!(
        "HTTP/1.1 {status}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nCache-Control: no-store\r\n\
         Referrer-Policy: no-referrer\r\nX-Content-Type-Options: nosniff\r\n\
         Content-Security-Policy: default-src 'none'; style-src 'unsafe-inline'; frame-ancestors 'none'\r\nConnection: close\r\n\r\n",
        body.len()
    );
    stream.write_all(head.as_bytes())?;
    stream.write_all(body.as_bytes())?;
    stream.flush()
}

fn page(title: &str, body: &str) -> String {
    format!(
        r#"<!doctype html><html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width, initial-scale=1"><title>{title}</title>
<style>
:root{{color-scheme:light dark;--bg:#f7f4fa;--ink:#1d1424;--muted:#6b6175;--accent:#6d28d9}}
@media (prefers-color-scheme:dark){{:root{{--bg:#0c0612;--ink:#f1edf5;--muted:#a59cb0;--accent:#a78bfa}}}}
body{{margin:0;min-height:100vh;display:grid;place-items:center;background:var(--bg);color:var(--ink);font:16px/1.5 system-ui,-apple-system,"Segoe UI",sans-serif;padding:0 16px}}
main{{max-width:28rem;text-align:center}}h1{{font-size:1.375rem;margin:0 0 .5rem}}p{{color:var(--muted);margin:0}}b{{color:var(--accent);font-weight:600}}
</style></head><body><main><h1>{title}</h1><p>{body}</p></main></body></html>"#
    )
}

fn page_done() -> String {
    page("You're signed in", "Return to <b>Actuaria Studio Essentials</b>. You can close this tab.")
}
fn page_failed() -> String {
    page("Sign-in failed", "Return to <b>Actuaria Studio Essentials</b> to try again.")
}
fn page_ignored() -> String {
    page("This sign-in has expired", "Start again from <b>Actuaria Studio Essentials</b>.")
}
fn page_not_found() -> String {
    page("Not found", "Nothing here.")
}

#[cfg(test)]
mod tests {
    use super::*;

    const ISS: &str = "https://auth.actuaria.io/realms/market";
    const I: &str = "iss=https%3A%2F%2Fauth.actuaria.io%2Frealms%2Fmarket";

    /// `judge` with the realm's issuer, its `iss` added to the query unless the query names one.
    fn j(target: &str, state: &str) -> Verdict {
        let t = if target.contains("iss=") || !target.starts_with("/callback?") { target.to_string() } else { format!("{target}&{I}") };
        judge(&t, state, ISS)
    }

    #[test]
    fn takes_only_this_attempts_code() {
        let s = "st4te";
        assert_eq!(j("/callback?state=st4te&code=abc&session_state=x", s), Verdict::Code("abc".into()));
        assert_eq!(j("/callback?code=abc&state=other", s), Verdict::Ignore);
        assert_eq!(j("/callback?code=abc", s), Verdict::Ignore);
        assert_eq!(j("/callback?state=st4te", s), Verdict::Ignore);
        assert_eq!(j("/callback?state=st4te&code=", s), Verdict::Ignore);
        assert_eq!(j("/callback?state=st4te&code=a&code=b", s), Verdict::Ignore);
        assert_eq!(j("/callback?state=st4te&state=st4te&code=a", s), Verdict::Ignore);
        assert_eq!(j("/callback?state=&code=a", ""), Verdict::Ignore);
        assert_eq!(j("/favicon.ico", s), Verdict::NotFound);
        assert_eq!(j("/callback/x?state=st4te&code=a", s), Verdict::NotFound);
        assert_eq!(j("//evil.com/callback?state=st4te&code=a", s), Verdict::NotFound);
        assert_eq!(j("http://evil.com/callback?state=st4te&code=a", s), Verdict::NotFound);
    }

    #[test]
    fn an_error_ends_the_attempt_only_with_its_state() {
        let s = "st4te";
        assert_eq!(j("/callback?state=st4te&error=access_denied", s), Verdict::Failed("you cancelled it on the sign-in page.".into()));
        assert_eq!(j("/callback?state=st4te&error=invalid_scope&error_description=Bad%20scope", s), Verdict::Failed("Bad scope.".into()));
        assert_eq!(j("/callback?state=st4te&error=temporarily_unavailable", s), Verdict::Failed("temporarily_unavailable.".into()));
        assert_eq!(j("/callback?state=nope&error=access_denied", s), Verdict::Ignore);
    }

    #[test]
    fn this_attempts_callback_must_name_the_realm() {
        let s = "st4te";
        let mixed = Verdict::Failed("the answer didn't come from the Actuaria account.".into());
        assert_eq!(judge("/callback?state=st4te&code=abc", s, ISS), mixed, "no iss");
        assert_eq!(judge("/callback?state=st4te&code=abc&iss=https%3A%2F%2Fevil.example%2Frealms%2Fmarket", s, ISS), mixed);
        assert_eq!(judge(&format!("/callback?state=st4te&code=abc&{I}&{I}"), s, ISS), Verdict::Ignore, "iss twice");
        // Someone else's callback with a wrong iss neither completes nor ends the wait.
        assert_eq!(judge("/callback?state=other&code=abc", s, ISS), Verdict::Ignore);
    }

    #[test]
    fn parses_only_get_request_lines() {
        assert_eq!(parse_request_line(b"GET /callback?x=1 HTTP/1.1\r\nHost: a\r\n\r\n").as_deref(), Some("/callback?x=1"));
        assert_eq!(parse_request_line(b"POST /callback HTTP/1.1\r\n\r\n"), None);
        assert_eq!(parse_request_line(b"GET /callback\r\n\r\n"), None);
        assert_eq!(parse_request_line(b"GET /a b HTTP/1.1\r\n\r\n"), None);
        assert_eq!(parse_request_line(b"GET /callback HTTP/1.1"), None);
    }

    fn get(port: u16, target: &str) -> String {
        let mut s = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).unwrap();
        write!(s, "GET {target} HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n").unwrap();
        let mut out = String::new();
        s.read_to_string(&mut out).unwrap();
        out
    }

    #[test]
    fn waits_through_strays_for_the_callback() {
        let l = Loopback::bind().unwrap();
        let uri = l.redirect_uri();
        let port: u16 = uri.trim_start_matches("http://127.0.0.1:").trim_end_matches("/callback").parse().unwrap();
        let waiter = std::thread::spawn(move || l.wait("s1", ISS, Instant::now() + Duration::from_secs(20), &|| false));
        assert!(get(port, "/favicon.ico").starts_with("HTTP/1.1 404"));
        assert!(get(port, "/callback?state=s0&code=forged").starts_with("HTTP/1.1 400"));
        // An idle connection (a browser's preconnect) doesn't hold the listener for good.
        let idle = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).unwrap();
        let ok = get(port, &format!("/callback?state=s1&code=c0de&{I}"));
        assert!(ok.starts_with("HTTP/1.1 200"), "{ok}");
        assert!(ok.contains("Referrer-Policy: no-referrer"));
        drop(idle);
        assert_eq!(waiter.join().unwrap(), Ok("c0de".into()));
    }

    #[test]
    fn stops_when_cancelled_or_late() {
        let l = Loopback::bind().unwrap();
        assert_eq!(l.wait("s", ISS, Instant::now() + Duration::from_secs(20), &|| true), Err(Error::Cancelled));
        let l = Loopback::bind().unwrap();
        assert_eq!(l.wait("s", ISS, Instant::now(), &|| false), Err(Error::TimedOut));
    }
}
