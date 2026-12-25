//! Sharing a job's report (`report.rs`) outside this machine.
//!
//! - A public link: the viewer's web app showing that one job, read-only, on a listener of its own with
//!   `cloudflared tunnel --url` in front of it (`shared_view`). The viewer's own port is never tunnelled: requests
//!   through a tunnel arrive from loopback, so they could start runs. The link lives while this viewer runs, and
//!   is handed out once it opens.
//! - An Orca artifact: `orca artifacts share <file>`, which keeps the page on the user's Orca account.
//! - A Claude Code artifact. Claude Code publishes artifacts only from a session its user drives (not from
//!   `claude -p`), so hbench writes the page to a file and gives the command that publishes it.
//!
//! `links` lists what is out (this viewer's public links, and every Orca artifact shared from this machine) so
//! each can be taken down from one page.
//!
//! Each needs a program on this machine. `tools` says which are here; cloudflared can be fetched into hbench's
//! cache folder.

use super::*;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};

/// Threads serving a public link: the web app fires a handful of requests at once.
const SHARE_WORKERS: usize = 4;
/// How long cloudflared may take to print its link.
const TUNNEL_START: Duration = Duration::from_secs(40);
/// After the link is printed, how long to wait for the tunnel's first connection, so the link opens when shown.
const TUNNEL_CONNECT: Duration = Duration::from_secs(15);
/// How long Cloudflare may take to start serving a link it has made.
const TUNNEL_SERVE: Duration = Duration::from_secs(90);
const ORCA_TIMEOUT: Duration = Duration::from_secs(120);
const DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(300);
const CLOUDFLARED_RELEASES: &str = "https://github.com/cloudflare/cloudflared/releases/latest";
const ORCA_SITE: &str = "https://orca.dev";
const CLAUDE_SITE: &str = "https://code.claude.com/docs/en/quickstart";
const CLAUDE_TIMEOUT: Duration = Duration::from_secs(10);

/// A public link to one job's report: the page's listener and the cloudflared in front of it.
pub(super) struct Tunnel {
    url: String,
    started_at: String,
    /// Whether the link was seen to open before it was handed out (see [`served`]).
    checked: bool,
    child: std::process::Child,
    server: Arc<tiny_http::Server>,
}

impl Drop for Tunnel {
    fn drop(&mut self) {
        // Closing its stdin is what ends cloudflared on Unix (see `spawn_cloudflared`).
        drop(self.child.stdin.take());
        let _ = self.child.kill();
        let _ = self.child.wait();
        unblock_all(&self.server);
    }
}

#[derive(Default)]
pub(super) struct Shares {
    tunnels: Mutex<HashMap<String, Tunnel>>,
}

fn share_root() -> PathBuf {
    crate::env::cache_root().join("share")
}

/// Where hbench keeps programs it fetched itself.
fn bin_dir() -> PathBuf {
    crate::env::cache_root().join("bin")
}

/// `name` on PATH, in hbench's own bin folder, or where package managers put programs: a desktop app's PATH
/// often lacks those.
fn find_program(name: &str) -> Option<PathBuf> {
    let exts: &[&str] = if cfg!(windows) { &[".exe", ".cmd", ".bat"] } else { &[""] };
    let mut dirs: Vec<PathBuf> = std::env::var_os("PATH").map(|p| std::env::split_paths(&p).collect()).unwrap_or_default();
    dirs.push(bin_dir());
    if cfg!(unix) {
        dirs.extend(["/opt/homebrew/bin", "/usr/local/bin"].map(PathBuf::from));
        dirs.extend(crate::fsutil::home_dir().map(|h| h.join(".local").join("bin")));
    }
    dirs.iter().flat_map(|d| exts.iter().map(move |e| d.join(format!("{name}{e}")))).find(|p| p.is_file())
}

/// Orca's CLI. On Linux it is `orca-ide`: a bare `orca` there is usually the GNOME screen reader.
fn find_orca() -> Option<PathBuf> {
    if let Some(p) = std::env::var_os("ORCA_CLI_COMMAND").map(PathBuf::from).filter(|p| p.is_file()) {
        return Some(p);
    }
    if cfg!(target_os = "linux") {
        return find_program("orca-ide");
    }
    find_program("orca").or_else(|| {
        let bundle = Path::new("Orca.app").join("Contents").join("Resources").join("bin").join("orca");
        let roots = [Some(PathBuf::from("/Applications")), crate::fsutil::home_dir().map(|h| h.join("Applications"))];
        roots.into_iter().flatten().map(|r| r.join(&bundle)).find(|p| p.is_file())
    })
}

/// The cloudflared release file for this machine, when Cloudflare publishes one.
fn cloudflared_asset() -> Option<&'static str> {
    match (std::env::consts::OS, std::env::consts::ARCH) {
        ("macos", "aarch64") => Some("cloudflared-darwin-arm64.tgz"),
        ("macos", "x86_64") => Some("cloudflared-darwin-amd64.tgz"),
        ("linux", "x86_64") => Some("cloudflared-linux-amd64"),
        ("linux", "aarch64") => Some("cloudflared-linux-arm64"),
        ("windows", "x86_64") => Some("cloudflared-windows-amd64.exe"),
        _ => None,
    }
}

/// `program` run to its end, or None when it can't start, fails or takes longer than `limit`.
fn output_within(mut cmd: Command, limit: Duration) -> Option<std::process::Output> {
    let mut child = cmd.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().ok()?;
    let started = Instant::now();
    while child.try_wait().ok()?.is_none() {
        if started.elapsed() > limit {
            let _ = child.kill();
            let _ = child.wait();
            return None;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    child.wait_with_output().ok().filter(|o| o.status.success())
}

/// What `claude auth status` and the user's Claude Code settings say about publishing artifacts: whether the
/// session is a claude.ai sign-in (an API key can't publish), and whether artifacts are turned off.
fn claude_state(program: &Path) -> Value {
    let mut cmd = Command::new(program);
    cmd.args(["auth", "status"]);
    let status = output_within(cmd, CLAUDE_TIMEOUT).and_then(|o| serde_json::from_slice::<Value>(&o.stdout).ok());
    let Some(status) = status else { return json!({"signed_in": null, "artifacts_off": false}) };
    let settings = status["configDirectory"].as_str().and_then(|d| read_json(&Path::new(d).join("settings.json")));
    json!({
        "signed_in": status["loggedIn"].as_bool().unwrap_or(false) && status["authMethod"].as_str() == Some("claude.ai"),
        "artifacts_off": settings.is_some_and(|s| s["enableArtifact"].as_bool() == Some(false) || s["disableArtifact"].as_bool() == Some(true)),
    })
}

fn tools() -> Value {
    let path = |p: &Option<PathBuf>| p.as_ref().map(|p| p.to_string_lossy().into_owned());
    let claude = find_program("claude");
    let mut claude_tool = claude.as_deref().map_or_else(|| json!({}), claude_state);
    claude_tool["path"] = json!(path(&claude));
    claude_tool["site"] = json!(CLAUDE_SITE);
    claude_tool["install"] =
        json!(if cfg!(windows) { "irm https://claude.ai/install.ps1 | iex" } else { "curl -fsSL https://claude.ai/install.sh | bash" });
    json!({
        "cloudflared": {"path": path(&find_program("cloudflared")), "installable": cloudflared_asset().is_some(), "site": CLOUDFLARED_RELEASES},
        "orca": {"path": path(&find_orca()), "site": ORCA_SITE},
        "claude": claude_tool,
    })
}

/// The command that has Claude Code publish `file`, quoted for the user's shell.
fn claude_command(file: &Path) -> String {
    let prompt = format!("Publish the file {} as an artifact, exactly as it is.", file.display());
    if cfg!(windows) { format!("claude \"{prompt}\"") } else { format!("claude {}", crate::env::quote(&prompt)) }
}

/// Fetches cloudflared's latest release into hbench's bin folder.
fn install_cloudflared() -> anyhow::Result<PathBuf> {
    use anyhow::{Context, bail};
    let asset = cloudflared_asset().context("Cloudflare publishes no cloudflared for this machine")?;
    let url = format!("{CLOUDFLARED_RELEASES}/download/{asset}");
    let _ = rustls::crypto::ring::default_provider().install_default();
    let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build()?;
    let bytes = runtime.block_on(async {
        let client =
            reqwest::Client::builder().user_agent(format!("hbench/{}", crate::build_info::VERSION)).timeout(DOWNLOAD_TIMEOUT).build()?;
        let resp = client.get(&url).send().await?.error_for_status()?;
        anyhow::Ok(resp.bytes().await?)
    });
    let bytes = bytes.with_context(|| format!("downloading {url}"))?;
    let program = if asset.ends_with(".tgz") {
        let mut tar = tar::Archive::new(flate2::read::GzDecoder::new(&bytes[..]));
        let mut found = None;
        for entry in tar.entries()? {
            let mut entry = entry?;
            if entry.path()?.file_name().is_some_and(|n| n == "cloudflared") {
                let mut out = vec![];
                std::io::Read::read_to_end(&mut entry, &mut out)?;
                found = Some(out);
                break;
            }
        }
        found.with_context(|| format!("{asset} holds no cloudflared"))?
    } else {
        bytes.to_vec()
    };
    let dir = bin_dir();
    std::fs::create_dir_all(&dir)?;
    let dest = dir.join(if cfg!(windows) { "cloudflared.exe" } else { "cloudflared" });
    let part = dir.join(format!("cloudflared.{}.part", uuid::Uuid::new_v4().simple()));
    std::fs::write(&part, program)?;
    crate::fsutil::set_mode(&part, 0o755)?;
    std::fs::rename(&part, &dest).inspect_err(|_| drop(std::fs::remove_file(&part)))?;
    // A file that doesn't run here is worse than none: the page would offer a link it can't make.
    if !Command::new(&dest).arg("--version").stdin(Stdio::null()).output().is_ok_and(|o| o.status.success()) {
        let _ = std::fs::remove_file(&dest);
        bail!("the downloaded cloudflared doesn't run on this machine");
    }
    Ok(dest)
}

/// `cloudflared tunnel --url http://127.0.0.1:<port>`, with its output on a pipe.
///
/// On Unix it runs under a small `sh` that ends it when this process's end of its stdin closes, so a viewer that
/// is killed doesn't leave a tunnel behind. The part that waits for that keeps none of cloudflared's output open:
/// the pipe closes when cloudflared exits, which is how an early exit is noticed.
fn spawn_cloudflared(program: &Path, port: u16) -> std::io::Result<std::process::Child> {
    let args = ["tunnel", "--no-autoupdate", "--url"];
    let target = format!("http://127.0.0.1:{port}");
    let mut cmd = if cfg!(unix) {
        let mut c = Command::new("sh");
        c.args(["-c", r#"exec 3<&0; "$@" </dev/null & child=$!; (read _ <&3; kill "$child") >/dev/null 2>&1 & wait "$child""#, "sh"])
            .arg(program);
        c
    } else {
        Command::new(program)
    };
    cmd.args(args).arg(target).stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::piped()).spawn()
}

/// The `https://<name>.trycloudflare.com` in a line of cloudflared's output.
fn tunnel_url(line: &str) -> Option<String> {
    line.split(|c: char| c.is_whitespace() || c == '|')
        .find(|w| w.starts_with("https://") && w.ends_with(".trycloudflare.com") && w.len() > "https://.trycloudflare.com".len())
        .map(String::from)
}

/// Why no link came, from the last line cloudflared printed before it exited.
fn tunnel_failure(last: &str) -> String {
    let said = last.rsplit(" ERR ").next().unwrap_or(last).trim();
    if said.contains("status 429") {
        return "Cloudflare is making no new links for this machine right now: too many were asked for. Try again in a minute.".into();
    }
    format!("cloudflared stopped before the link was ready{}", if said.is_empty() { ".".into() } else { format!(": {said}") })
}

/// What a public link serves: the viewer's web app, read-only and showing one job. Everything else 404s.
fn shared_view(app: &App, job: &str, req: &Req) -> Resp {
    let not_found = || Resp { status: 404, ctype: "text/plain; charset=utf-8".into(), body: b"Not Found".to_vec(), headers: vec![] };
    let path = req.url.split('?').next().unwrap_or_default();
    if !matches!(req.method, "GET" | "HEAD") {
        return Resp { status: 405, ctype: "text/plain; charset=utf-8".into(), body: b"Read-only".to_vec(), headers: vec![] };
    }
    if path == "/" {
        let to = format!("/jobs/{}", url_encode(job));
        return Resp { status: 302, ctype: "text/plain; charset=utf-8".into(), body: vec![], headers: vec![("Location", to)] };
    }
    let Some(api) = path.strip_prefix("/api/") else { return handle(app, req) };
    let segs: Vec<String> = api.split('/').map(|x| pct_decode(x, false)).collect();
    let segs: Vec<&str> = segs.iter().map(String::as_str).collect();
    match segs.as_slice() {
        ["health"] => handle(app, req),
        // No local folder, and the web app hides what a visitor can't do.
        ["config"] => Resp {
            status: 200,
            ctype: "application/json".into(),
            body: serde_json::to_vec(&json!({"folder": "", "mode": "jobs", "environments": [], "shared_job": job})).unwrap(),
            headers: vec![],
        },
        // The jobs list holds only this job.
        ["jobs"] => {
            let mut r = handle(app, req);
            if let Ok(mut page) = serde_json::from_slice::<Value>(&r.body)
                && let Some(items) = page["items"].as_array_mut()
            {
                items.retain(|j| j["name"] == job);
                let n = items.len();
                page["total"] = json!(n);
                page["total_pages"] = json!(1);
                r.body = serde_json::to_vec(&page).unwrap_or_default();
            }
            r
        }
        ["jobs", j, rest @ ..] if *j == job && rest.first() != Some(&"share") => handle(app, req),
        _ => not_found(),
    }
}

fn url_encode(s: &str) -> String {
    s.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => (b as char).to_string(),
            _ => format!("%{b:02X}"),
        })
        .collect()
}

/// Local paths in a shared response: the jobs folder becomes `.`, the home folder `~`; known secrets are scrubbed.
fn scrub_local(body: Vec<u8>, folder: &str, home: Option<&str>) -> Vec<u8> {
    let Ok(text) = String::from_utf8(body) else { return vec![] };
    let mut text = text.replace(folder, ".");
    if let Some(h) = home.filter(|h| h.len() > 1) {
        text = text.replace(h, "~");
    }
    crate::redact::text(&text).into_bytes()
}

/// Ends every thread serving `server`: each `unblock` wakes only one.
fn unblock_all(server: &tiny_http::Server) {
    for _ in 0..SHARE_WORKERS {
        server.unblock();
    }
}

/// Serves `shared_view` of `job` on a loopback port of its own until the server is unblocked. Its viewer is
/// read-only (`App` not bound to loopback), so even a route let through can't start, stop or delete anything.
fn serve_job(folder: PathBuf, job: String) -> std::io::Result<(Arc<tiny_http::Server>, u16)> {
    let server = tiny_http::Server::http(("127.0.0.1", 0)).map_err(std::io::Error::other)?;
    let port = server.server_addr().to_ip().map(|a| a.port()).ok_or_else(|| std::io::Error::other("no port"))?;
    let server = Arc::new(server);
    let app = Arc::new(App::new(folder.clone(), Mode::Jobs, false));
    let folder = Arc::new(folder.to_string_lossy().into_owned());
    let home = Arc::new(std::env::var("HOME").ok());
    let job = Arc::new(job);
    for _ in 0..SHARE_WORKERS {
        let (listener, app, folder, home, job) = (server.clone(), app.clone(), folder.clone(), home.clone(), job.clone());
        std::thread::spawn(move || {
            let header = |k: &str, v: &str| tiny_http::Header::from_bytes(k.as_bytes(), v.as_bytes()).ok();
            for rq in listener.incoming_requests() {
                let method = rq.method().as_str().to_uppercase();
                let url = rq.url().to_string();
                let r = shared_view(&app, &job, &Req { method: &method, url: &url, origin: None, host: None, body: &[] });
                let text = ["application/json", "text/"].iter().any(|t| r.ctype.starts_with(t));
                let body = if text { scrub_local(r.body, &folder, home.as_deref()) } else { r.body };
                let mut resp = tiny_http::Response::from_data(body).with_status_code(r.status);
                resp.add_header(header("Content-Type", &r.ctype).unwrap());
                for (k, v) in &r.headers {
                    if let Some(h) = header(k, v) {
                        resp.add_header(h);
                    }
                }
                // Search engines are asked to stay away; nothing is cached on the way.
                for (k, v) in [
                    ("X-Robots-Tag", "noindex, nofollow"),
                    ("Referrer-Policy", "no-referrer"),
                    ("Cache-Control", "no-store"),
                    ("Connection", "close"),
                ] {
                    if let Some(h) = header(k, v) {
                        resp.add_header(h);
                    }
                }
                let _ = rq.respond(resp);
            }
        });
    }
    Ok((server, port))
}

fn start_tunnel(program: &Path, folder: PathBuf, job: &str) -> std::result::Result<Tunnel, Err> {
    let (server, port) =
        serve_job(folder, job.to_string()).map_err(|e| err(500, format!("Couldn't open a port for the shared view: {e}")))?;
    let mut child = spawn_cloudflared(program, port).map_err(|e| {
        unblock_all(&server);
        err(500, format!("Couldn't start {}: {e}", program.display()))
    })?;
    let stderr = child.stderr.take().expect("stderr is piped");
    let (tx, rx) = mpsc::channel::<String>();
    // Reads cloudflared's output for as long as it runs, so its pipe never fills.
    std::thread::spawn(move || {
        for line in BufReader::new(stderr).lines().map_while(std::io::Result::ok) {
            let _ = tx.send(line);
        }
    });
    let mut tunnel = Tunnel { url: String::new(), started_at: iso_utc(chrono::Utc::now()), checked: false, child, server };
    let mut last = String::new();
    let mut deadline = Instant::now() + TUNNEL_START;
    loop {
        match rx.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
            Ok(line) => {
                if tunnel.url.is_empty() {
                    if let Some(url) = tunnel_url(&line) {
                        tunnel.url = url;
                        deadline = Instant::now() + TUNNEL_CONNECT;
                    }
                } else if line.contains("Registered tunnel connection") {
                    break;
                }
                if !line.trim().is_empty() {
                    last = line;
                }
            }
            // Its link is known; the first connection is only slow.
            Err(mpsc::RecvTimeoutError::Timeout) if !tunnel.url.is_empty() => break,
            Err(mpsc::RecvTimeoutError::Timeout) => {
                return Err(err(504, "cloudflared gave no link in time. Check this machine's connection and try again."));
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                return Err(err(502, tunnel_failure(&last)));
            }
        }
    }
    let child = &mut tunnel.child;
    match served(&tunnel.url, || matches!(child.try_wait(), Ok(None))) {
        Some(true) => tunnel.checked = true,
        // Cloudflare never served it: a link that doesn't open is not handed out.
        Some(false) => return Err(err(504, "Cloudflare made a link but didn't start serving it. Try again in a minute.")),
        None => {}
    }
    Ok(tunnel)
}

/// Waits until the link opens, which is some seconds, at times most of a minute, after cloudflared prints it. Until
/// then its name is not in DNS, and a machine that asks for it too early is told it doesn't exist and remembers
/// that for a minute: the link looks dead to whoever opened it at once.
///
/// The check goes to Cloudflare's edge at the address of `trycloudflare.com` itself, so nothing here asks DNS for
/// the new name. `Some(true)`: it opened. `Some(false)`: it didn't in time, or cloudflared ended. `None`: the edge
/// couldn't be reached from here to check, so nothing is known.
fn served(url: &str, mut running: impl FnMut() -> bool) -> Option<bool> {
    use std::net::ToSocketAddrs;
    let host = url.strip_prefix("https://")?;
    let edge = ("trycloudflare.com", 443).to_socket_addrs().ok()?.next()?;
    let _ = rustls::crypto::ring::default_provider().install_default();
    let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().ok()?;
    let client = reqwest::Client::builder().resolve(host, edge).timeout(Duration::from_secs(8)).build().ok()?;
    let deadline = Instant::now() + TUNNEL_SERVE;
    let mut reached = false;
    runtime.block_on(async {
        while Instant::now() < deadline && running() {
            match client.get(url).send().await {
                Ok(r) if r.status().is_success() => return Some(true),
                // The edge answers for a name it doesn't serve yet (530).
                Ok(_) => reached = true,
                Err(_) => {}
            }
            tokio::time::sleep(Duration::from_secs(1)).await;
        }
        reached.then_some(false)
    })
}

/// `orca artifacts <verb> <file> --json`: its `result`, or what it said went wrong.
fn orca_artifacts(program: &Path, verb: &str, file: &Path) -> std::result::Result<Value, Err> {
    let mut child = Command::new(program)
        .args(["artifacts", verb])
        .arg(file)
        .arg("--json")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| err(500, format!("Couldn't start {}: {e}", program.display())))?;
    let started = Instant::now();
    while child.try_wait().map_err(|e| err(500, e.to_string()))?.is_none() {
        if started.elapsed() > ORCA_TIMEOUT {
            let _ = child.kill();
            let _ = child.wait();
            return Err(err(504, "Orca didn't answer in time. Check that Orca is running, then try again."));
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    let out = child.wait_with_output().map_err(|e| err(500, e.to_string()))?;
    let stdout = String::from_utf8_lossy(&out.stdout);
    let parsed = serde_json::from_str::<Value>(stdout.trim()).ok();
    if let Some(v) = parsed.as_ref().filter(|v| out.status.success() && v["ok"].as_bool() != Some(false)) {
        return Ok(v.get("result").cloned().unwrap_or_else(|| v.clone()));
    }
    Err(err(502, format!("Orca: {}", orca_error(parsed.as_ref(), &stdout, &String::from_utf8_lossy(&out.stderr)))))
}

/// What Orca said went wrong: its JSON error's message and next step, else its output.
fn orca_error(parsed: Option<&Value>, stdout: &str, stderr: &str) -> String {
    let e = parsed.map(|v| &v["error"]);
    let text = |k: &str| e.and_then(|e| e[k].as_str()).map(str::trim).filter(|s| !s.is_empty());
    let message = text("message").or_else(|| e.and_then(Value::as_str));
    let parts: Vec<&str> = [message, text("nextStep").or(text("next_step"))].into_iter().flatten().collect();
    if !parts.is_empty() {
        return parts.join(" ");
    }
    let raw = if stderr.trim().is_empty() { stdout } else { stderr };
    let line = raw.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or("it gave no reason");
    line.chars().take(400).collect()
}

/// The first string under `key`, however deep: Orca's replies nest the link beside the artifact's details.
fn find_str<'a>(v: &'a Value, key: &str) -> Option<&'a str> {
    match v {
        Value::Object(m) => m.get(key).and_then(Value::as_str).or_else(|| m.values().find_map(|x| find_str(x, key))),
        Value::Array(a) => a.iter().find_map(|x| find_str(x, key)),
        _ => None,
    }
}

/// A share folder's Orca record, when it holds a link.
fn orca_record_in(dir: &Path) -> Option<Value> {
    read_json(&dir.join("orca.json")).filter(|r| r["url"].as_str().is_some_and(|u| !u.is_empty()))
}

/// The page a share folder sent to Orca, which is how Orca knows the artifact.
fn shared_page(dir: &Path) -> Option<PathBuf> {
    sorted_entries(dir).into_iter().find(|p| p.is_file() && p.extension().is_some_and(|e| e == "html"))
}

/// The share folder `id` names, when it is one: a folder right under `root` that holds a link.
fn link_dir(root: &Path, id: &str) -> Option<PathBuf> {
    let plain = !id.is_empty() && !id.starts_with('.') && !id.contains(['/', '\\']);
    Some(root.join(id)).filter(|d| plain && orca_record_in(d).is_some())
}

/// Every Orca link under `root`, as (folder name, job, record). A record from before jobs were written into it
/// takes the job's name from its page's.
fn orca_links(root: &Path) -> Vec<(String, String, Value)> {
    sorted_entries(root)
        .into_iter()
        .filter_map(|dir| {
            let record = orca_record_in(&dir)?;
            let from_page = || shared_page(&dir).and_then(|p| p.file_stem().map(|n| n.to_string_lossy().into_owned()));
            let job = record["job"].as_str().map(String::from).or_else(from_page)?;
            Some((name_of(&dir), job, record))
        })
        .collect()
}

fn expired(record: &Value) -> bool {
    parse_dt(&record["expires_at"]).is_some_and(|d| d <= chrono::Utc::now())
}

/// Takes the link in `dir` down: Orca deletes the artifact (unless it has expired, or `forget` says to only drop
/// the record), then the record and the page go.
fn orca_revoke(dir: &Path, forget: bool) -> std::result::Result<(), Err> {
    if let (Some(record), Some(page)) = (orca_record_in(dir), shared_page(dir))
        && !forget
        && !expired(&record)
    {
        let program = find_orca().ok_or_else(|| err(409, "Orca is not installed."))?;
        orca_artifacts(&program, "unshare", &page).map_err(|(status, detail)| {
            // Orca says the same when the artifact is already deleted and when another profile shared it.
            if detail.as_str().is_some_and(|d| d.contains("has not been shared")) {
                err(409, "Orca has no artifact for this report under the Orca profile in use: the link is already gone, or another profile shared it.")
            } else {
                (status, detail)
            }
        })?;
    }
    let _ = std::fs::remove_file(dir.join("orca.json"));
    if let Some(page) = shared_page(dir) {
        let _ = std::fs::remove_file(page);
    }
    // Gone when nothing else is in it.
    let _ = std::fs::remove_dir(dir);
    Ok(())
}

impl App {
    /// The folder that holds what was sent out for `job`: the page Orca was given (it knows an artifact by its
    /// file) and the link it answered. The job's own folder stays as its manifest describes it.
    fn share_dir(&self, job: &str) -> PathBuf {
        let digest = Sha256::digest(self.folder.join(job).to_string_lossy().as_bytes());
        let tag: String = digest.iter().take(6).map(|b| format!("{b:02x}")).collect();
        share_root().join(format!("{job}-{tag}"))
    }

    fn orca_record(&self, job: &str) -> Option<Value> {
        orca_record_in(&self.share_dir(job))
    }

    /// Every link that is out: this viewer's public links, and each Orca artifact hbench shared from this
    /// machine, whichever folder its job is in. `here` says the job is one this viewer shows.
    fn links(&self) -> Value {
        let here = |job: &str| !job.contains('/') && self.folder.join(job).is_dir();
        let mut links: Vec<Value> = self
            .shares
            .tunnels
            .lock()
            .unwrap()
            .iter()
            .map(|(job, t)| {
                json!({
                    "kind": "tunnel", "id": job, "job": job, "folder": self.folder.to_string_lossy(), "here": here(job), "url": t.url,
                    "shared_at": t.started_at, "expires_at": null, "expired": false,
                })
            })
            .collect();
        links.extend(orca_links(&share_root()).into_iter().map(|(id, job, r)| {
            json!({
                "kind": "orca", "id": id, "job": job, "folder": r["folder"], "here": here(&job) && name_of(&self.share_dir(&job)) == id,
                "url": r["url"], "shared_at": r["shared_at"], "expires_at": r["expires_at"], "expired": expired(&r),
            })
        }));
        links.sort_by(|a, b| b["shared_at"].as_str().cmp(&a["shared_at"].as_str()));
        json!({"links": links})
    }

    fn link_revoke(&self, kind: &str, id: &str, forget: bool) -> Res {
        match kind {
            "tunnel" => {
                // Taken out under the lock, stopped after it: stopping waits for cloudflared to exit.
                let stopped = self.shares.tunnels.lock().unwrap().remove(id);
                drop(stopped.ok_or_else(|| err(404, "That link is not open."))?);
            }
            "orca" => orca_revoke(&link_dir(&share_root(), id).ok_or_else(|| err(404, "No such shared link."))?, forget)?,
            _ => return Err(err(404, "No such shared link.")),
        }
        ok_json(self.links())
    }

    fn share_state(&self, job: &str) -> Res {
        self.existing_job(job)?;
        let page = self.report_html(job).ok();
        let tunnels = self.shares.tunnels.lock().unwrap();
        ok_json(json!({
            "ready": page.is_some(),
            "bytes": page.map(|p| p.len()),
            "tunnel": tunnels.get(job).map(|t| json!({"url": t.url, "started_at": t.started_at, "checked": t.checked})),
            "orca": self.orca_record(job),
        }))
    }

    /// Sharing answers only where runs can be started: it runs programs and says where they are.
    fn share_allowed(&self) -> std::result::Result<(), Err> {
        if self.bound_to_loopback { Ok(()) } else { Err(err(403, "Sharing is off: the viewer is not bound to a loopback address.")) }
    }

    pub(super) fn share_get(&self, segs: &[&str]) -> Option<Res> {
        Some(match segs {
            ["share", "tools"] => self.share_allowed().and_then(|_| ok_json(tools())),
            ["share", "links"] => self.share_allowed().and_then(|_| ok_json(self.links())),
            ["jobs", job, "share"] => self.share_allowed().and_then(|_| self.share_state(job)),
            ["jobs", job, "report.html"] => self.report_html(job).map(|page| Resp {
                status: 200,
                ctype: "text/html; charset=utf-8".into(),
                body: page.into_bytes(),
                headers: vec![("Content-Security-Policy", "default-src 'none'; style-src 'unsafe-inline'".into())],
            }),
            _ => return None,
        })
    }

    pub(super) fn share_write(&self, method: &str, segs: &[&str]) -> Option<Res> {
        Some(match (method, segs) {
            ("POST", ["share", "tools", "cloudflared", "install"]) => match install_cloudflared() {
                Ok(_) => ok_json(tools()),
                Err(e) => Err(err(502, format!("Couldn't install cloudflared: {e:#}"))),
            },
            ("DELETE", ["share", "links", kind, id]) => self.link_revoke(kind, id, false),
            // Drops hbench's record of a link Orca no longer answers for; the link itself is not touched.
            ("DELETE", ["share", "links", kind, id, "record"]) => self.link_revoke(kind, id, true),
            ("POST", ["jobs", job, "share", "tunnel"]) => self.tunnel_start(job),
            ("DELETE", ["jobs", job, "share", "tunnel"]) => {
                // Taken out under the lock, stopped after it: stopping waits for cloudflared to exit.
                let stopped = self.shares.tunnels.lock().unwrap().remove(*job);
                drop(stopped);
                self.share_state(job)
            }
            ("POST", ["jobs", job, "share", "claude"]) => self.claude_prepare(job),
            ("POST", ["jobs", job, "share", "orca"]) => self.orca_share(job),
            ("DELETE", ["jobs", job, "share", "orca"]) => self.orca_unshare(job),
            _ => return None,
        })
    }

    fn tunnel_start(&self, job: &str) -> Res {
        let dir = self.existing_job(job)?;
        job_result(&dir).ok_or_else(|| err(409, format!("Job '{job}' has no results yet.")))?;
        if self.shares.tunnels.lock().unwrap().contains_key(job) {
            return self.share_state(job);
        }
        let program = find_program("cloudflared").ok_or_else(|| err(409, "cloudflared is not installed."))?;
        let tunnel = start_tunnel(&program, self.folder.clone(), job)?;
        // Two requests at once: the first link stays, this one is dropped (and its tunnel stopped).
        self.shares.tunnels.lock().unwrap().entry(job.to_string()).or_insert(tunnel);
        self.share_state(job)
    }

    fn orca_share(&self, job: &str) -> Res {
        let page = self.report_html(job)?;
        let program = find_orca().ok_or_else(|| err(409, "Orca is not installed."))?;
        let dir = self.share_dir(job);
        std::fs::create_dir_all(&dir).map_err(|e| err(500, e.to_string()))?;
        let file = dir.join(format!("{job}.html"));
        std::fs::write(&file, page).map_err(|e| err(500, e.to_string()))?;
        // Orca knows the artifact by this file: sharing it again sends the new page to the same link.
        let known = self.orca_record(job);
        let result = orca_artifacts(&program, if known.is_some() { "update" } else { "share" }, &file)?;
        let url = find_str(&result, "shareUrl").or_else(|| known.as_ref().and_then(|k| k["url"].as_str()));
        let url = url.ok_or_else(|| err(502, "Orca shared the report but gave no link. Find it with `orca artifacts list`."))?;
        let record = json!({
            "job": job,
            "folder": self.folder.to_string_lossy(),
            "url": url,
            "shared_at": known.as_ref().map_or_else(|| json!(iso_utc(chrono::Utc::now())), |k| k["shared_at"].clone()),
            "updated_at": iso_utc(chrono::Utc::now()),
            "expires_at": find_str(&result, "expiresAt"),
        });
        std::fs::write(dir.join("orca.json"), serde_json::to_string_pretty(&record).unwrap()).map_err(|e| err(500, e.to_string()))?;
        self.share_state(job)
    }

    fn orca_unshare(&self, job: &str) -> Res {
        self.existing_job(job)?;
        orca_revoke(&self.share_dir(job), false)?;
        self.share_state(job)
    }

    /// Writes the page where Claude Code can read it and answers the command that publishes it.
    fn claude_prepare(&self, job: &str) -> Res {
        let page = self.report_html(job)?;
        let dir = self.share_dir(job).join("claude");
        std::fs::create_dir_all(&dir).map_err(|e| err(500, e.to_string()))?;
        let file = dir.join(format!("{job}.html"));
        std::fs::write(&file, page).map_err(|e| err(500, e.to_string()))?;
        ok_json(json!({"file": file.to_string_lossy(), "command": claude_command(&file)}))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tunnel_link_is_read_from_cloudflareds_output() {
        let line = "2026-01-02T00:00:00Z INF |  https://rough-snow-1234.trycloudflare.com                                     |";
        assert_eq!(tunnel_url(line).as_deref(), Some("https://rough-snow-1234.trycloudflare.com"));
        assert_eq!(tunnel_url("INF Thank you for trying Cloudflare Tunnel. See https://www.cloudflare.com/website-terms/"), None);
        assert_eq!(tunnel_url("INF https://.trycloudflare.com"), None);
    }

    #[cfg(unix)]
    #[test]
    fn the_claude_command_is_one_shell_word_after_the_program() {
        assert_eq!(
            claude_command(Path::new("/tmp/it's here/job.html")),
            r#"claude 'Publish the file /tmp/it'\''s here/job.html as an artifact, exactly as it is.'"#
        );
    }

    #[test]
    fn shared_links_are_listed_from_their_folders_and_named_only_by_them() {
        let root = std::env::temp_dir().join(format!("hbench-share-{}", uuid::Uuid::new_v4()));
        let put = |rel: &str, text: &str| {
            let p = root.join(rel);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, text).unwrap();
        };
        put(
            "new-aaaa/orca.json",
            r#"{"job":"new","folder":"/jobs","url":"https://share.example/1","shared_at":"2026-01-02T00:00:00Z","expires_at":"2999-01-01T00:00:00Z"}"#,
        );
        put("new-aaaa/new.html", "<p>new</p>");
        // A record from before the job was written into it.
        put(
            "old.job-bbbb/orca.json",
            r#"{"url":"https://share.example/2","shared_at":"2026-01-01T00:00:00Z","expires_at":"2026-01-02T00:00:00Z"}"#,
        );
        put("old.job-bbbb/old.job.html", "<p>old</p>");
        // Not links: only a Claude Code handoff, and a record without a link.
        put("handoff-cccc/claude/handoff.html", "<p>x</p>");
        put("empty-dddd/orca.json", r#"{"url":""}"#);
        put("orca.json", r#"{"url":"https://share.example/3"}"#);

        let links = orca_links(&root);
        let seen: Vec<(&str, &str, bool)> = links.iter().map(|(id, job, r)| (id.as_str(), job.as_str(), expired(r))).collect();
        assert_eq!(seen, [("new-aaaa", "new", false), ("old.job-bbbb", "old.job", true)]);

        assert_eq!(link_dir(&root, "new-aaaa"), Some(root.join("new-aaaa")));
        for id in ["", ".", "..", "../new-aaaa", "new-aaaa/..", "handoff-cccc", "empty-dddd", "nope", "new-aaaa/claude"] {
            assert_eq!(link_dir(&root, id), None, "{id:?}");
        }

        // An expired link is forgotten without asking Orca; the folder goes with it.
        orca_revoke(&root.join("old.job-bbbb"), false).unwrap();
        assert!(!root.join("old.job-bbbb").exists());
        orca_revoke(&root.join("new-aaaa"), true).unwrap();
        assert!(orca_links(&root).is_empty());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_tunnel_that_never_opened_says_why() {
        let limited = "2026-01-02T00:00:00Z ERR quick tunnel provisioning failed with status 429: [10000] Tunnelstore request failed";
        assert!(tunnel_failure(limited).starts_with("Cloudflare is making no new links"));
        assert_eq!(
            tunnel_failure("2026-01-02T00:00:00Z ERR dial tcp: no route to host"),
            "cloudflared stopped before the link was ready: dial tcp: no route to host"
        );
        assert_eq!(tunnel_failure(""), "cloudflared stopped before the link was ready.");
    }

    #[test]
    fn orca_link_is_found_at_any_depth() {
        let v = json!({"artifact": {"slug": "abc", "expiresAt": "2027-01-01T00:00:00Z"}, "shareUrl": "https://share.orca.dev/abc"});
        assert_eq!(find_str(&v, "shareUrl"), Some("https://share.orca.dev/abc"));
        assert_eq!(find_str(&v, "expiresAt"), Some("2027-01-01T00:00:00Z"));
        assert_eq!(find_str(&json!({"artifacts": [{"shareUrl": "u"}]}), "shareUrl"), Some("u"));
        assert_eq!(find_str(&json!({"ok": true}), "shareUrl"), None);
    }

    #[test]
    fn orca_errors_say_what_orca_said() {
        let v = json!({"ok": false, "error": {"code": "not_signed_in", "message": "Sign in to Orca first.", "nextStep": "Run orca open."}});
        assert_eq!(orca_error(Some(&v), "", ""), "Sign in to Orca first. Run orca open.");
        assert_eq!(orca_error(None, "", "\nUnknown command: artifacts\nmore"), "Unknown command: artifacts");
        assert_eq!(orca_error(None, "", ""), "it gave no reason");
    }

    #[test]
    fn a_public_link_serves_one_job_read_only() {
        let root = std::env::temp_dir().join(format!("hbench-shared-view-{}", uuid::Uuid::new_v4()));
        let write = |p: &str, s: &str| {
            let p = root.join(p);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, s).unwrap();
        };
        let done = r#"{"id":"00000000-0000-0000-0000-000000000001","started_at":"2026-01-02T00:00:00Z","finished_at":"2026-01-02T00:01:00Z","n_total_trials":0,"stats":{}}"#;
        for job in ["mine", "other"] {
            write(&format!("{job}/config.json"), r#"{"job_name":"n"}"#);
            write(&format!("{job}/result.json"), done);
        }
        write("secret.txt", "top secret");
        let root = root.canonicalize().unwrap();
        let (server, port) = serve_job(root.clone(), "mine".into()).unwrap();
        let call = |method: &str, path: &str| {
            use std::io::{Read, Write};
            let mut s = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
            write!(s, "{method} {path} HTTP/1.1\r\nHost: x\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").unwrap();
            let mut out = String::new();
            s.read_to_string(&mut out).unwrap();
            out
        };
        let status = |method: &str, path: &str| call(method, path)[9..12].to_string();

        let home = call("GET", "/");
        assert!(home.starts_with("HTTP/1.1 302") && home.contains("Location: /jobs/mine"), "{home}");
        let page = call("GET", "/jobs/mine");
        assert!(page.starts_with("HTTP/1.1 200") && page.contains("X-Robots-Tag: noindex") && page.contains("<div id=\"root\">"), "{page}");
        let config = call("GET", "/api/config");
        assert!(config.contains(r#""shared_job":"mine""#) && config.contains(r#""folder":"""#), "{config}");
        let jobs = call("GET", "/api/jobs");
        assert!(jobs.contains(r#""name":"mine""#) && !jobs.contains("other"), "{jobs}");
        let job = call("GET", "/api/jobs/mine");
        assert!(job.starts_with("HTTP/1.1 200") && !job.contains(root.to_string_lossy().as_ref()), "{job}");
        for path in ["/api/jobs/other", "/api/jobs/mine/share", "/api/share/links", "/api/run/options", "/api/compare", "/api/jobs/filters"]
        {
            assert_eq!(status("GET", path), "404", "{path}");
        }
        for (method, path) in [("POST", "/api/jobs/mine/stop"), ("POST", "/api/jobs/mine/summarize"), ("DELETE", "/api/jobs/mine")] {
            assert_eq!(status(method, path), "405", "{method} {path}");
        }
        assert!(!call("GET", "/../secret.txt").contains("top secret"));
        unblock_all(&server);
    }
}
