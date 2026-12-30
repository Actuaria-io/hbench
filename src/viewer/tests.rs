use super::tasks::task_config_dump;
use super::*;
use serde_json::{Value, json};
use std::path::Path;

fn get(app: &App, url: &str) -> (u16, Value) {
    let r = handle(app, &Req { method: "GET", url, origin: None, host: Some("127.0.0.1:8080"), body: b"" });
    (r.status, serde_json::from_slice(&r.body).unwrap_or_else(|_| Value::String(String::from_utf8_lossy(&r.body).into_owned())))
}

fn write(p: &Path, s: &str) {
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(p, s).unwrap();
}

fn trial(dir: &Path, task: &str, reward: Option<f64>, err: Option<&str>, started: &str, finished: Option<&str>, cost: f64) {
    let r = json!({
        "id": uuid::Uuid::new_v4(), "task_name": task, "trial_name": name_of(dir), "trial_uri": "", "task_id": {"path": task}, "source": "ds", "task_checksum": "",
        "config": {"task": {"path": task}, "agent": {"name": "claude-code", "kwargs": {"reasoning_effort": "high"}}},
        "agent_info": {"name": "claude-code", "version": "2", "model_info": {"name": "m", "provider": "anthropic"}},
        "agent_result": {"n_input_tokens": 100, "n_cache_tokens": 30, "n_output_tokens": 5, "cost_usd": cost},
        "verifier_result": reward.map(|r| json!({"rewards": {"reward": r, "aux": 2}})),
        "exception_info": err.map(|e| json!({"exception_type": e})), "started_at": started, "finished_at": finished,
    });
    write(&dir.join("result.json"), &r.to_string());
}

/// jobs/{old,new}: new has 3 trials over 2 tasks (one errored), plus one in-progress trial (config only).
fn fixture() -> App {
    let root = std::env::temp_dir().join(format!("hbench-view-{}", uuid::Uuid::new_v4()));
    let new = root.join("2026-01-02__00-00-00");
    write(
        &new.join("config.json"),
        r#"{"job_name":"n","agents":[{"name":"claude-code","model_name":"anthropic/m"}],"datasets":[{"name":"ds","version":2}]}"#,
    );
    write(
        &new.join("result.json"),
        r#"{"id":"00000000-0000-0000-0000-000000000001","started_at":"2026-01-02T00:00:00Z","finished_at":null,"n_total_trials":4,"stats":{"n_trials":3,"n_errors":1,"evals":{"k":{"metrics":[{"mean":0.5}]}},"n_input_tokens":300,"n_cache_tokens":90,"cost_usd":0.6}}"#,
    );
    trial(&new.join("a__1"), "a", Some(1.0), None, "2026-01-02T00:00:00Z", Some("2026-01-02T00:00:10Z"), 0.1);
    trial(&new.join("a__2"), "a", Some(0.0), Some("AgentTimeoutError"), "2026-01-02T00:00:00Z", Some("2026-01-02T00:00:30Z"), 0.2);
    trial(&new.join("b__1"), "b", Some(0.75), None, "2026-01-02T00:00:00Z", Some("2026-01-02T00:00:20Z"), 0.3);
    write(&new.join("c__1/config.json"), r#"{"task":{"path":"/t/c"},"trial_name":"c__1","agent":{"name":"oracle"}}"#);
    write(&new.join("a__1/agent/x.txt"), "a\r\nb");
    write(&root.join("2025-01-01__00-00-00/config.json"), "{}");
    write(&root.join("secret.txt"), "top secret");
    App::new(root.canonicalize().unwrap(), Mode::Jobs, true)
}

#[test]
fn jobs_list_sort_filter_paginate() {
    let app = fixture();
    let (_, j) = get(&app, "/api/jobs");
    assert_eq!((j["total"].as_i64(), j["total_pages"].as_i64()), (Some(2), Some(1)));
    let first = &j["items"][0];
    assert_eq!(first["name"], "2026-01-02__00-00-00");
    assert_eq!(
        (first["n_completed_trials"].as_i64(), first["n_errored_trials"].as_i64(), first["total_input_tokens"].as_i64()),
        (Some(3), Some(1), Some(210))
    );
    assert_eq!(
        (first["datasets"].clone(), first["providers"].clone(), first["models"].clone()),
        (json!(["ds"]), json!(["anthropic"]), json!(["m"]))
    );
    assert_eq!(j["items"][1]["agents"], json!(["oracle"])); // default agent, no result -> sorted last
    assert_eq!(get(&app, "/api/jobs?q=ANTHROPIC").1["total"], 1);
    assert_eq!(get(&app, "/api/jobs?agent=oracle&agent=nope").1["items"][0]["name"], "2025-01-01__00-00-00");
    let p = get(&app, "/api/jobs?page=2&page_size=1").1;
    assert_eq!((p["items"][0]["name"].as_str(), p["total_pages"].as_i64()), (Some("2025-01-01__00-00-00"), Some(2)));
    assert_eq!(get(&app, "/api/jobs?page_size=101").0, 422);
    assert_eq!(get(&app, "/api/jobs/filters").1["agents"], json!([{"value": "claude-code", "count": 1}, {"value": "oracle", "count": 1}]));
}

#[test]
fn task_and_trial_summaries() {
    let app = fixture();
    let job = "2026-01-02__00-00-00";
    let (_, t) = get(&app, &format!("/api/jobs/{job}/tasks?sort_by=avg_reward&sort_order=desc"));
    let names: Vec<&str> = t["items"].as_array().unwrap().iter().map(|x| x["task_name"].as_str().unwrap()).collect();
    assert_eq!(names, ["c", "b", "a"]); // in-progress group (avg None) first when descending
    let a = &t["items"][2];
    assert_eq!(
        (a["n_trials"].as_i64(), a["n_errors"].as_i64(), a["avg_reward"].as_f64(), a["avg_duration_ms"].as_f64()),
        (Some(2), Some(1), Some(0.5), Some(20000.0))
    );
    assert_eq!(
        (a["avg_input_tokens"].as_f64(), a["avg_tokens"].as_f64(), a["evals"]["aux"]["metrics"][0]["aux"].as_f64()),
        (Some(70.0), Some(105.0), Some(2.0))
    );
    assert_eq!(a["exception_types"], json!(["AgentTimeoutError"]));
    let (_, tr) = get(&app, &format!("/api/jobs/{job}/trials?sort_by=cost_usd&sort_order=desc"));
    let names: Vec<&str> = tr["items"].as_array().unwrap().iter().map(|x| x["name"].as_str().unwrap()).collect();
    assert_eq!(names, ["c__1", "b__1", "a__2", "a__1"]); // None first when descending
    assert_eq!((tr["items"][1]["reward"].as_f64(), tr["items"][1]["reasoning_effort"].as_str()), (Some(0.75), Some("high")));
    assert_eq!(get(&app, &format!("/api/jobs/{job}/trials?reasoning_effort=__missing__")).1["total"], 1);
    assert_eq!(
        get(&app, &format!("/api/jobs/{job}/tasks/filters")).1["reasoning_efforts"],
        json!([{"value": "__missing__", "count": 1}, {"value": "high", "count": 3}])
    );
    let nav = get(&app, &format!("/api/jobs/{job}/trials/a__2/navigation")).1;
    assert_eq!((nav["previous"].as_str(), nav["next"].as_str(), nav["total"].as_i64()), (Some("a__1"), Some("b__1"), Some(4)));
    let partial = get(&app, &format!("/api/jobs/{job}/trials/c__1")).1;
    assert_eq!(
        (partial["task_name"].as_str(), partial["agent_info"]["name"].as_str(), partial["finished_at"].is_null()),
        (Some("c"), Some("oracle"), true)
    );
    assert_eq!(get(&app, &format!("/api/jobs/{job}/trials/a__1/files/agent/x.txt")).1, "a\nb");
    let cmp = get(&app, &format!("/api/compare?job={job}")).1;
    assert_eq!(cmp["tasks"][0]["task_name"], "b"); // highest avg reward first
}

#[test]
fn path_guards_and_spa() {
    let app = fixture();
    let job = "2026-01-02__00-00-00";
    for url in [
        format!("/api/jobs/{job}/trials/a__1/files/../../../secret.txt"),
        format!("/api/jobs/{job}/trials/a__1/files/%2E%2E/%2E%2E/%2E%2E/secret.txt"),
    ] {
        let (s, body) = get(&app, &url);
        assert_eq!(s, 403, "{url} -> {body}");
    }
    assert_eq!(get(&app, "/api/jobs/..").0, 400);
    assert_eq!(get(&app, "/api/jobs/nope").0, 404);
    assert_eq!(get(&app, &format!("/api/jobs/{job}/trials/a__1/verifier-output?step=../../..")).0, 400);
    let r = handle(
        &app,
        &Req {
            method: "DELETE",
            url: &format!("/api/jobs/{job}"),
            origin: Some("http://evil.example"),
            host: Some("127.0.0.1:8080"),
            body: b"",
        },
    );
    assert_eq!(r.status, 403);
    assert!(app.folder.join(job).exists());
    let page = handle(&app, &Req { method: "GET", url: "/jobs/x/trials/y", origin: None, host: None, body: b"" });
    assert!(String::from_utf8(page.body).unwrap().contains(r#"<div id="root">"#));
}

#[test]
fn write_routes_need_a_loopback_bind() {
    let local = fixture();
    let exposed = App::new(local.folder.clone(), Mode::Jobs, false);
    let job = "2026-01-02__00-00-00";
    let delete = |app: &App, origin: Option<&str>, host: &str| {
        let url = format!("/api/jobs/{job}");
        handle(app, &Req { method: "DELETE", url: &url, origin, host: Some(host), body: b"" })
    };
    for (origin, host) in [(None, "10.0.0.5:8080"), (Some("http://10.0.0.5:8080"), "10.0.0.5:8080"), (None, "127.0.0.1:8080")] {
        let r = delete(&exposed, origin, host);
        assert_eq!(r.status, 403, "{origin:?} {host}");
        assert!(String::from_utf8_lossy(&r.body).contains("read-only"));
    }
    let r = handle(&exposed, &Req { method: "POST", url: "/api/run", origin: None, host: Some("10.0.0.5:8080"), body: b"{}" });
    assert_eq!(r.status, 403);
    assert!(exposed.folder.join(job).exists());
    assert_eq!(get(&exposed, &format!("/api/jobs/{job}")).0, 200);
    assert_eq!(delete(&local, None, "127.0.0.1:8080").status, 200);
    assert!(!local.folder.join(job).exists());
}

#[test]
fn stopping_a_job_leaves_the_runs_stop_request() {
    let app = fixture();
    let job = "2026-01-02__00-00-00";
    let post = |url: &str| handle(&app, &Req { method: "POST", url, origin: None, host: Some("127.0.0.1:8080"), body: b"" });
    // Not launched here: the request goes to the job dir, which every `hbench run` watches.
    let r = post(&format!("/api/jobs/{job}/stop"));
    assert_eq!(r.status, 200);
    assert!(app.folder.join(job).join(crate::JOB_STOP_FILE).exists());
    assert_eq!(post("/api/jobs/no-such-job/stop").status, 404);
}

#[test]
fn loopback_hosts() {
    for h in ["127.0.0.1", "127.0.0.2", "::1", "[::1]", "localhost", "LOCALHOST"] {
        assert!(is_loopback_host(h), "{h}");
    }
    for h in ["0.0.0.0", "::", "10.0.0.5", "example.com", ""] {
        assert!(!is_loopback_host(h), "{h}");
    }
}

#[test]
fn task_config_dump_fills_defaults_and_migrates() {
    let c = task_config_dump(
        "version = \"1.0\"\n[environment]\nmemory = \"2G\"\nos = \"LINUX\"\nallow_internet = false\n[agent]\ntimeout_sec = 600\n",
    )
    .unwrap();
    assert_eq!(
        (c["schema_version"].as_str(), c["environment"]["memory_mb"].as_i64(), c["environment"]["os"].as_str()),
        (Some("1.0"), Some(2048), Some("linux"))
    );
    assert_eq!(c["environment"]["network_mode"], "no-network");
    assert!(c["environment"].get("allow_internet").is_none() && c["agent"]["timeout_sec"].is_f64());
    assert_eq!(c["artifacts"], json!([]));
}

#[test]
fn server_models_lists_a_self_hosted_servers_models() {
    use std::io::{Read, Write};
    let app = fixture();
    let post = |body: &str| {
        let r = handle(
            &app,
            &Req { method: "POST", url: "/api/run/server-models", origin: None, host: Some("127.0.0.1:8080"), body: body.as_bytes() },
        );
        (r.status, serde_json::from_slice::<Value>(&r.body).unwrap_or_default())
    };
    assert_eq!(post("{}").0, 422);
    assert_eq!(post(r#"{"url":"localhost:1","key":"${HBENCH_TEST_UNSET_KEY}"}"#).0, 422);
    // A one-shot server per request: 401 without the key, its models with it.
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let server = std::thread::spawn(move || {
        for _ in 0..2 {
            let (mut s, _) = listener.accept().unwrap();
            let mut buf = [0u8; 4096];
            let n = s.read(&mut buf).unwrap();
            let req = String::from_utf8_lossy(&buf[..n]).to_lowercase();
            let resp = if req.contains("authorization: bearer k") {
                let body = r#"{"data":[{"id":"qwen3"}]}"#;
                format!(
                    "HTTP/1.1 200 OK\r\nServer: TensorFold/1.2\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                )
            } else {
                "HTTP/1.1 401 Unauthorized\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_string()
            };
            s.write_all(resp.as_bytes()).unwrap();
        }
    });
    let (status, r) = post(&format!(r#"{{"url":"localhost:{port}/v1"}}"#));
    assert_eq!(status, 200);
    assert_eq!(r["needs_key"], true);
    assert_eq!(r["container_root"], format!("http://host.docker.internal:{port}"));
    let (status, r) = post(&format!(r#"{{"url":"localhost:{port}","key":"k"}}"#));
    assert_eq!(status, 200);
    assert_eq!(r["models"], serde_json::json!(["qwen3"]));
    assert_eq!(r["served_by"], "tensorfold");
    server.join().unwrap();
}

#[test]
fn a_run_with_an_empty_include_list_is_refused() {
    let app = fixture();
    let body = br#"{"datasets": [{"name": "fmla-leave", "version": "1.0.1", "task_names": []}], "agents": [{"name": "oracle"}]}"#;
    let r = handle(&app, &Req { method: "POST", url: "/api/run", origin: None, host: Some("127.0.0.1:8080"), body });
    assert_eq!(r.status, 422);
    assert!(String::from_utf8_lossy(&r.body).contains("task_names is empty"));
}

#[test]
fn run_options_carry_the_pick_lists() {
    let (status, o) = get(&fixture(), "/api/run/options");
    assert_eq!(status, 200);
    // How each agent is pointed at a self-hosted server, for every agent offered; null where it can't be.
    let servers = o["agent_servers"].as_object().unwrap();
    assert_eq!(servers.len(), o["agents"].as_array().unwrap().len());
    assert_eq!(
        servers["nemo-agent"],
        json!({"model_prefix": "openai/", "base_url_env": "OPENAI_BASE_URL", "v1": true, "api_key_env": "OPENAI_API_KEY",
               "kwargs": [["llm_type", "openai"]], "from_host": false})
    );
    assert_eq!((&servers["claude-code"]["model_prefix"], &servers["claude-code"]["v1"]), (&json!(""), &json!(false)));
    assert!(servers["cursor-cli"].is_null() && servers["oracle"].is_null());
    let anthropic = o["providers"].as_array().unwrap().iter().find(|p| p["id"] == "anthropic").expect("anthropic is offered");
    assert!(anthropic["models"].as_array().is_some_and(|m| !m.is_empty()));
    let claude = o["suggested_models"]["claude-code"].as_str().unwrap();
    assert!(
        claude.starts_with("anthropic/") && anthropic["models"].as_array().unwrap().iter().any(|m| claude.ends_with(m.as_str().unwrap()))
    );
    assert!(o["suggested_models"].get("oracle").is_none(), "an agent without a model has no suggestion");
    // Which credentials each agent and provider takes, and which are set: names only.
    let creds = &o["credentials"];
    assert_eq!(creds["agents"]["claude-code"][0], "ANTHROPIC_API_KEY");
    assert!(creds["agents"]["claude-code"].as_array().unwrap().iter().any(|n| n == "CLAUDE_CODE_OAUTH_TOKEN"));
    assert!(creds["agents"].get("terminus-2").is_none(), "an agent that takes any provider's model has no fixed list");
    assert_eq!(creds["providers"]["openai"][0], "OPENAI_API_KEY");
    assert!(
        creds["set"]
            .as_array()
            .unwrap()
            .iter()
            .all(|n| n.as_str().is_some_and(|n| n.chars().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_')))
    );
    let kinds: Vec<&str> = o["error_kinds"].as_array().unwrap().iter().filter_map(Value::as_str).collect();
    assert!(kinds.contains(&"AgentTimeoutError") && kinds.contains(&"ApiRateLimitError") && kinds.len() > 30);
    // A number option's bounds, even inside an anyOf with null.
    let temperature = o["agent_kwargs"]["goose"].as_array().unwrap().iter().find(|s| s["key"] == "temperature").unwrap();
    assert_eq!((temperature["minimum"].as_f64(), temperature["maximum"].as_f64()), (Some(0.0), Some(1.0)));
}

#[test]
fn a_run_name_must_be_a_plain_folder_name() {
    let app = fixture();
    let launch = |name: &str| {
        let body = json!({"job_name": name, "datasets": [{"path": "/nonexistent"}]}).to_string();
        handle(&app, &Req { method: "POST", url: "/api/run", origin: None, host: Some("127.0.0.1:8080"), body: body.as_bytes() })
    };
    let long = "a".repeat(101);
    for bad in ["", "..", ".", ".hidden", "../escape", "a/b", "a\\b", "/abs", "a\nb", "a\u{7}b", "-flag", "a b", long.as_str()] {
        let r = launch(bad);
        assert_eq!(r.status, 422, "{bad:?}: {}", String::from_utf8_lossy(&r.body));
        assert!(String::from_utf8_lossy(&r.body).contains("run name"), "{bad:?}");
    }
    assert!(!app.folder.parent().unwrap().join("escape").exists());
    // A plain name passes the check: this one exists already, so the launch stops at the 409.
    assert_eq!(launch("2026-01-02__00-00-00").status, 409);
}

#[test]
fn a_stopped_job_is_not_running() {
    let app = fixture();
    let job = "2026-01-02__00-00-00";
    let dir = app.folder.join(job);
    let state = |app: &App| {
        let summary = get(app, "/api/jobs").1["items"][0]["stopped_at"].clone();
        let result = get(app, &format!("/api/jobs/{job}")).1["stopped_at"].clone();
        let nav = get(app, &format!("/api/jobs/{job}/trials/a__1/navigation")).1["finished"].clone();
        (summary.is_null(), result.is_null(), nav)
    };
    // Unfinished, no log, no lock: a run by an older hbench, still going.
    assert_eq!(state(&app), (true, true, json!(false)));
    // An older hbench stopped by a stop request leaves its log ending "job cancelled".
    write(&dir.join("job.log"), "[04:10:54.655] trial b__1 started\n[04:19:23.294] job cancelled\n");
    assert_eq!(state(&app), (false, false, json!(true)));
    assert_eq!(get(&app, &format!("/api/jobs/{job}")).1["stopped_at"], get(&app, &format!("/api/jobs/{job}")).1["updated_at"]);
    // The run lock decides when there is one: held is running, whatever the log says; left behind is stopped.
    write(&dir.join("job.log"), "[04:10:54.655] trial b__1 started\n");
    write(&dir.join(crate::job::RUN_LOCK_FILE), "");
    assert_eq!(state(&app), (false, false, json!(true)));
    let held = std::fs::File::open(dir.join(crate::job::RUN_LOCK_FILE)).unwrap();
    held.lock().unwrap();
    assert_eq!(state(&app), (true, true, json!(false)));
    drop(held);
    assert_eq!(state(&app), (false, false, json!(true)));
}

#[test]
fn report_is_one_page_of_results_and_trajectories() {
    let app = fixture();
    write(
        &app.folder.join("2026-01-02__00-00-00/a__1/agent/trajectory.json"),
        r#"{"schema_version":"ATIF-v1.4","agent":{"name":"claude-code","version":"1"},"steps":[
            {"step_id":1,"source":"user","message":"Fix <b>the</b> bug"},
            {"step_id":2,"source":"agent","message":"Looking","reasoning_content":"think first",
             "tool_calls":[{"tool_call_id":"c1","function_name":"Bash","arguments":{"command":"ls -la"}}],
             "observation":{"results":[{"source_call_id":"c1","content":"total 0"}]}}]}"#,
    );
    let r = handle(
        &app,
        &Req { method: "GET", url: "/api/jobs/2026-01-02__00-00-00/report.html", origin: None, host: Some("127.0.0.1:8080"), body: b"" },
    );
    let page = String::from_utf8(r.body).unwrap();
    assert_eq!((r.status, r.ctype.as_str()), (200, "text/html; charset=utf-8"));
    assert!(r.headers.iter().any(|(k, v)| *k == "Content-Security-Policy" && v.starts_with("default-src 'none'")));
    for shown in [
        "2026-01-02__00-00-00",
        "a__1",
        "b__1",
        "AgentTimeoutError",
        "claude-code",
        "ds@2",
        "0.750",
        "Trajectories",
        "Fix &lt;b&gt;the&lt;/b&gt; bug",
        "think first",
        "Bash",
        "ls -la",
        "total 0",
    ] {
        assert!(page.contains(shown), "{shown} is in the report");
    }
    // Nothing of this machine, and nothing a browser would fetch or run.
    for kept in [app.folder.to_string_lossy().as_ref(), "x.txt", "<script", "<b>", "src=", "href=", "url("] {
        assert!(!page.contains(kept), "{kept} is not in the report");
    }
    assert_eq!(get(&app, "/api/jobs/nope/report.html").0, 404);
    // A folder without results has no report.
    assert_eq!(get(&app, "/api/jobs/2025-01-01__00-00-00/report.html").0, 409);
}

#[test]
fn sharing_is_off_where_runs_are() {
    let open = App::new(fixture().folder, Mode::Jobs, false);
    for url in ["/api/share/tools", "/api/share/links", "/api/jobs/2026-01-02__00-00-00/share"] {
        assert_eq!(get(&open, url).0, 403, "{url}");
    }
    for url in
        ["/api/jobs/2026-01-02__00-00-00/share/tunnel", "/api/jobs/2026-01-02__00-00-00/share/orca", "/api/share/tools/cloudflared/install"]
    {
        let r = handle(&open, &Req { method: "POST", url, origin: None, host: Some("10.0.0.5:8080"), body: b"" });
        assert_eq!(r.status, 403, "{url}");
    }
    let r =
        handle(&open, &Req { method: "DELETE", url: "/api/share/links/tunnel/x", origin: None, host: Some("10.0.0.5:8080"), body: b"" });
    assert_eq!(r.status, 403);
    let app = fixture();
    let revoke = |url: &str| handle(&app, &Req { method: "DELETE", url, origin: None, host: Some("127.0.0.1:8080"), body: b"" }).status;
    assert_eq!(revoke("/api/share/links/tunnel/2026-01-02__00-00-00"), 404, "no link is open for it");
    assert_eq!(revoke("/api/share/links/orca/..%2F.."), 404);
    assert_eq!(revoke("/api/share/links/ftp/x"), 404);
    let (status, state) = get(&app, "/api/jobs/2026-01-02__00-00-00/share");
    assert_eq!((status, state["ready"].as_bool(), state["tunnel"].is_null()), (200, Some(true), true));
    assert_eq!(get(&app, "/api/jobs/nope/share").0, 404);
}

#[test]
fn config_says_when_the_viewer_is_read_only() {
    let app = fixture();
    assert_eq!(get(&app, "/api/config").1["read_only"], json!(false));
    let read_only = App::new(app.folder, Mode::Jobs, false);
    assert_eq!(get(&read_only, "/api/config").1["read_only"], json!(true));
}

#[test]
fn corrupt_job_files_are_422_not_500() {
    let app = fixture();
    let job = "2026-01-02__00-00-00";
    // A trial with no trajectory file at all is fine: 200 null.
    assert_eq!(get(&app, &format!("/api/jobs/{job}/trials/a__1/trajectory")).0, 200);
    // Unparseable user data is a 4xx, not a server error.
    write(&app.folder.join(job).join("a__1/agent/trajectory.json"), "{{{ not json at all");
    let (status, body) = get(&app, &format!("/api/jobs/{job}/trials/a__1/trajectory"));
    assert_eq!((status, body["detail"].as_str()), (422, Some("Failed to parse trajectory.json")));
    write(&app.folder.join(job).join("analysis.json"), "not json either");
    assert_eq!(get(&app, &format!("/api/jobs/{job}/analysis")).0, 422);
}

/// One trial scored 1, one 0, one with other metrics but no `reward`: every surface says the same reward.
#[test]
fn one_reward_for_the_home_page_the_tasks_and_the_report() {
    let job = |rewards: [Value; 3]| {
        let root = std::env::temp_dir().join(format!("hbench-reward-{}", uuid::Uuid::new_v4()));
        let mut results = vec![];
        for (i, rw) in rewards.into_iter().enumerate() {
            let dir = root.join(format!("j/t__{i}"));
            trial(&dir, "t", None, None, "2026-01-02T00:00:00Z", Some("2026-01-02T00:00:10Z"), 0.1);
            let mut r: Value = serde_json::from_str(&std::fs::read_to_string(dir.join("result.json")).unwrap()).unwrap();
            r["verifier_result"] = json!({"rewards": rw});
            write(&dir.join("result.json"), &r.to_string());
            results.push(r);
        }
        let mut stats: std::collections::BTreeMap<String, std::collections::BTreeMap<String, Vec<String>>> = Default::default();
        for r in &results {
            for (k, v) in r["verifier_result"]["rewards"].as_object().unwrap() {
                stats.entry(k.clone()).or_default().entry(v.to_string()).or_default().push(r["trial_name"].as_str().unwrap().into());
            }
        }
        write(&root.join("j/config.json"), r#"{"job_name":"j","agents":[{"name":"claude-code"}]}"#);
        let result = json!({"id": uuid::Uuid::nil(), "started_at": "2026-01-02T00:00:00Z", "finished_at": "2026-01-02T00:01:00Z", "n_total_trials": 3,
            "stats": {"n_completed_trials": 3, "evals": {"k": {"n_trials": 3, "metrics": [{"acc": 0.333}], "reward_stats": stats}}}});
        write(&root.join("j/result.json"), &result.to_string());
        App::new(root.canonicalize().unwrap(), Mode::Jobs, true)
    };
    let app = job([json!({"reward": 1}), json!({"reward": 0.0}), json!({"acc": 1, "partial": 0.5})]);
    let mean = 1.0 / 3.0;
    assert_eq!(get(&app, "/api/jobs").1["items"][0]["mean_reward"].as_f64(), Some(mean));
    assert_eq!(get(&app, "/api/jobs/j/tasks").1["items"][0]["avg_reward"].as_f64(), Some(mean));
    let trials = get(&app, "/api/jobs/j/trials?sort_by=name&sort_order=asc").1;
    assert_eq!((trials["items"][0]["reward"].as_f64(), &trials["items"][2]["reward"]), (Some(1.0), &Value::Null));
    assert_eq!(trials["items"][2]["evals"]["acc"]["metrics"][0]["acc"], 1.0);
    let page = app.report_html("j").ok().unwrap();
    assert!(page.contains(
        "<span class=\"card__value\">0.333</span><span class=\"card__sub\">3 finished trials · 1 without a reward, counted as 0</span>"
    ));

    // No trial has a `reward`: no number on the home page, and no mean reward card.
    let app = job([json!({"acc": 1}), json!({"acc": 0}), json!({"acc": 1})]);
    assert_eq!(get(&app, "/api/jobs").1["items"][0]["mean_reward"], Value::Null);
    assert!(!app.report_html("j").ok().unwrap().contains("mean reward"));
}

#[test]
fn a_download_keeps_its_header_whatever_the_file_is_called() {
    assert_eq!(attachment("a b.png"), "attachment; filename=\"a b.png\"");
    assert_eq!(attachment("é.svg"), "attachment; filename=\"_.svg\"; filename*=UTF-8''%C3%A9.svg");
    assert_eq!(attachment("a\"b.png"), "attachment; filename=\"a_b.png\"; filename*=UTF-8''a%22b.png");
    let split = attachment("x\r\nSet-Cookie: a=b.svg");
    assert_eq!(split, "attachment; filename=\"x__Set-Cookie: a=b.svg\"; filename*=UTF-8''x%0D%0ASet-Cookie%3A%20a%3Db.svg");
    for name in ["é.svg", "x\r\ny.svg", "\u{7f}\t\0.svg"] {
        assert!(tiny_http::Header::from_bytes(&b"Content-Disposition"[..], attachment(name)).is_ok(), "{name:?}");
    }
}
