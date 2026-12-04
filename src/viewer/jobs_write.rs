//! Jobs mode: state-changing routes (delete, analyze, launch).

use super::*;
use anyhow::{Result, bail};
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

impl App {
    pub(super) fn jobs_write(&self, method: &str, segs: &[&str], req: &Req) -> Res {
        let body = || -> std::result::Result<Value, Err> {
            if req.body.is_empty() {
                return Ok(Value::Null);
            }
            serde_json::from_slice(req.body).map_err(|e| err(422, format!("request body is not valid JSON: {e}")))
        };
        match (method, segs) {
            ("DELETE", ["jobs", job]) => {
                let dir = self.existing_job(job)?;
                std::fs::remove_dir_all(&dir).map_err(|e| err(500, format!("Failed to delete job: {e}")))?;
                ok_json(json!({"status": "ok", "message": format!("Job '{job}' deleted")}))
            }
            ("POST", ["jobs", job, "stop"]) => self.stop(job),
            ("POST", ["jobs", job, "summarize"]) => {
                let dir = self.existing_job(job)?;
                let b = body()?;
                let mut args = analyze_args(&b);
                args.extend(["-n".into(), b.get("n_concurrent").and_then(Value::as_i64).unwrap_or(32).to_string()]);
                if b.get("only_failed").and_then(Value::as_bool).unwrap_or(false) {
                    args.push("--failing".into());
                }
                let report = self.run_analyze(&dir, args)?;
                let Some(report) = report else { return ok_json(json!({"n_trials_analyzed": 0})) };
                std::fs::write(dir.join("analysis.json"), serde_json::to_string_pretty(&report).unwrap())
                    .map_err(|e| err(500, e.to_string()))?;
                let n = report["results"].as_array().into_iter().flatten().filter(|r| !truthy(&r["error"])).count();
                ok_json(json!({"n_trials_analyzed": n}))
            }
            ("POST", ["jobs", job, "trials", trial, "summarize"]) => {
                let dir = self.existing_trial(job, trial)?;
                let report = self.run_analyze(&dir, analyze_args(&body()?))?.ok_or_else(|| err(500, "analysis produced no report"))?;
                let r = &report["results"][0];
                if let Some(e) = r["error"].as_str().filter(|e| !e.is_empty()) {
                    return Err(err(500, e));
                }
                ok_json(json!({"summary": r["summary"]}))
            }
            ("POST", ["run"]) => self.launch(body()?),
            ("POST", ["run", "config.yaml"]) => {
                let b = body()?;
                if !b.is_object() {
                    return Err(err(422, "Body must be a JSON object."));
                }
                let text = serde_yaml_ng::to_string(&normalize_local_paths(b)).map_err(|e| err(500, e.to_string()))?;
                Ok(Resp { status: 200, ctype: "application/x-yaml".into(), body: text.into_bytes(), headers: vec![] })
            }
            ("POST", ["run", "server-models"]) => server_models(&body()?),
            ("POST", ["run", "pick-directory"]) => match native_pick_directory() {
                Ok(p) => ok_json(json!({"path": p})),
                Err(e) => Err(err(501, e.to_string())),
            },
            ("DELETE", ["run", job]) => {
                if !self.stop_launched(job) {
                    return Err(err(404, "No running launch for this job."));
                }
                ok_json(json!({"stopped": true}))
            }
            _ => Err(err(405, "Method Not Allowed")),
        }
    }

    /// `hbench analyze <path>`; returns its `analysis.json` report.
    fn run_analyze(&self, path: &Path, args: Vec<String>) -> std::result::Result<Option<Value>, Err> {
        let exe = std::env::current_exe().map_err(|e| err(500, e.to_string()))?;
        let out = std::process::Command::new(exe)
            .arg("analyze")
            .arg(path)
            .args(args)
            .arg("-o")
            .arg(&self.folder)
            .output()
            .map_err(|e| err(500, e.to_string()))?;
        let stdout = String::from_utf8_lossy(&out.stdout);
        if stdout.contains("No trial directories found")
            || stdout.contains("trial directories found") && !out.status.success() && !stdout.contains("Report: ")
        {
            return Ok(None);
        }
        let report = stdout.lines().find_map(|l| l.strip_prefix("Report: ")).map(PathBuf::from).and_then(|p| read_json(&p));
        match report {
            Some(r) => Ok(Some(r)),
            None => Err(err(500, stdout.lines().rev().find(|l| !l.trim().is_empty()).unwrap_or("analysis failed").trim().to_string())),
        }
    }

    fn launch(&self, data: Value) -> Res {
        if !data.is_object() {
            return Err(err(422, "Body must be a JSON object."));
        }
        let mut data = normalize_local_paths(data);
        data["jobs_dir"] = json!(self.folder.to_string_lossy());
        let mut raw = data.clone();
        crate::config::migrate_legacy(&mut raw);
        let cfg: crate::config::JobConfig =
            crate::config::strict_value(raw).map_err(|e| err(422, format!("Invalid run configuration: {e:#}")))?;
        if cfg.datasets.is_empty() && cfg.tasks.is_empty() {
            return Err(err(422, "Specify a dataset, a task, or a local path to run."));
        }
        if let Some(e) = cfg.datasets.iter().find_map(crate::registry::task_names_error) {
            return Err(err(422, e));
        }
        let job_name = cfg.job_name.clone();
        if !plain_folder_name(&job_name)
            || std::path::absolute(self.folder.join(&job_name)).ok().as_deref().and_then(Path::parent) != Some(self.folder.as_path())
        {
            return Err(err(
                422,
                "A run name is 1-100 letters, digits, . _ and -, starting with a letter or digit (it names the run's folder).",
            ));
        }
        data["job_name"] = json!(job_name);
        let mut runs = self.runs.lock().unwrap();
        if self.folder.join(&job_name).exists() || runs.contains_key(&job_name) {
            return Err(err(409, format!("A job named '{job_name}' already exists.")));
        }
        let work = std::env::temp_dir().join(format!("hbench-launch-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&work).map_err(|e| err(500, e.to_string()))?;
        let config_path = work.join("config.json");
        // Secrets typed in the form reach the run through its environment; the file on disk holds only their names.
        let secrets = move_secrets_to_env(&mut data);
        std::fs::write(&config_path, data.to_string()).map_err(|e| err(500, e.to_string()))?;
        let log_path = work.join("launch.log");
        let log = std::fs::File::create(&log_path).map_err(|e| err(500, e.to_string()))?;
        let exe = std::env::current_exe().map_err(|e| err(500, e.to_string()))?;
        let stop_file = work.join("stop");
        let child = std::process::Command::new(exe)
            .args(["run", "-c"])
            .arg(&config_path)
            .args(["-y", "--quiet"])
            .env(crate::STOP_FILE_ENV, &stop_file)
            .envs(&secrets)
            .stdout(log.try_clone().map_err(|e| err(500, e.to_string()))?)
            .stderr(log)
            .stdin(std::process::Stdio::null())
            .spawn()
            .map_err(|e| err(500, e.to_string()))?;
        runs.insert(job_name.clone(), LaunchedRun { child, log_path, stop_file });
        ok_json(json!({"job_name": job_name}))
    }
}

impl App {
    /// Cancel a run this viewer launched as hbench's Ctrl-C does (trials stop, containers are torn down): SIGINT,
    /// or on Windows, which cannot send one to another process, the run's stop file. `false` if none is running.
    fn stop_launched(&self, job: &str) -> bool {
        let mut runs = self.runs.lock().unwrap();
        let Some(run) = runs.get_mut(job) else { return false };
        if run.child.try_wait().ok().flatten().is_some() {
            return false;
        }
        if cfg!(unix) {
            let _ = std::process::Command::new("kill").args(["-INT", &run.child.id().to_string()]).status();
        } else {
            let _ = std::fs::write(&run.stop_file, b"");
        }
        true
    }

    /// `POST /api/jobs/<job>/stop`: cancel a running job, whoever started it. A run launched here gets its signal;
    /// any other `hbench run` watches its job dir for [`crate::JOB_STOP_FILE`]. Asking again force-quits.
    fn stop(&self, job: &str) -> Res {
        let dir = self.existing_job(job)?;
        if !self.stop_launched(job) {
            std::fs::write(dir.join(crate::JOB_STOP_FILE), b"").map_err(|e| err(500, format!("Couldn't ask the run to stop: {e}")))?;
        }
        ok_json(json!({"stopping": true}))
    }
}

fn analyze_args(b: &Value) -> Vec<String> {
    let g = |k: &str, d: &str| b.get(k).and_then(s).unwrap_or(d).to_string();
    vec!["-a".into(), g("agent", "codex"), "-m".into(), g("model", "openai/gpt-6-luna"), "-e".into(), g("environment", "docker")]
}

/// Local-path normalization: a bare dataset path that is a valid task dir becomes a `tasks` entry.
fn normalize_local_paths(mut data: Value) -> Value {
    let Some(datasets) = data.get("datasets").and_then(Value::as_array).cloned() else { return data };
    let mut remaining = vec![];
    let mut tasks: Vec<Value> = data.get("tasks").and_then(Value::as_array).cloned().unwrap_or_default();
    for ds in datasets {
        let path = ds.get("path").and_then(s).filter(|p| !p.is_empty());
        let bare = path.is_some() && !ds.get("name").is_some_and(truthy) && !ds.get("repo").is_some_and(truthy);
        match path {
            Some(p) if bare && crate::analyze::is_valid_task_dir(Path::new(p)) => tasks.push(json!({"path": p})),
            _ => remaining.push(ds),
        }
    }
    data["datasets"] = Value::Array(remaining);
    if !tasks.is_empty() {
        data["tasks"] = Value::Array(tasks);
    }
    data
}

fn native_pick_directory() -> Result<Option<String>> {
    let run = |cmd: &str, args: &[&str]| -> Result<Option<String>> {
        let out = std::process::Command::new(cmd).args(args).output()?;
        let p = String::from_utf8_lossy(&out.stdout).trim().to_string();
        Ok((out.status.success() && !p.is_empty()).then_some(p))
    };
    if cfg!(target_os = "macos") {
        return run("osascript", &["-e", "POSIX path of (choose folder with prompt \"Select a folder\")"]);
    }
    if cfg!(windows) {
        let script = "Add-Type -AssemblyName System.Windows.Forms; $d = New-Object System.Windows.Forms.FolderBrowserDialog; \
                      $d.Description = 'Select a folder'; if ($d.ShowDialog() -eq 'OK') { $d.SelectedPath }";
        return run("powershell", &["-NoProfile", "-STA", "-Command", script]);
    }
    if cfg!(target_os = "linux") {
        let which = |c: &str| std::process::Command::new("which").arg(c).output().is_ok_and(|o| o.status.success());
        if which("zenity") {
            return run("zenity", &["--file-selection", "--directory"]);
        }
        if which("kdialog") {
            return run("kdialog", &["--getexistingdirectory"]);
        }
        bail!("Install zenity or kdialog to use the folder picker.");
    }
    bail!("No native folder picker for platform {:?}.", std::env::consts::OS)
}

/// `POST /api/run/server-models` `{url, key?}`: what a self-hosted, OpenAI-compatible model server serves, for the
/// launcher's "Self-hosted server" model choice (the `hbench run` wizard asks the same way, see `wizard.rs`). The
/// key may be a `${VAR}` from this process's environment. `needs_key` when the server wants one (or refuses it).
fn server_models(b: &Value) -> Res {
    let url = b["url"].as_str().map(str::trim).filter(|u| !u.is_empty()).ok_or_else(|| err(422, "Give the server's URL."))?;
    let key = match b["key"].as_str().map(str::trim).filter(|k| !k.is_empty()) {
        Some(k) => match k.strip_prefix("${").and_then(|k| k.strip_suffix('}')) {
            Some(var) => Some(std::env::var(var).map_err(|_| err(422, format!("{var} is not set where hbench view runs.")))?),
            None => Some(k.to_string()),
        },
        None => None,
    };
    let root = crate::wizard::server_root(url);
    let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().map_err(|e| err(500, e.to_string()))?;
    let base = json!({"root": root, "container_root": crate::wizard::from_container(&root)});
    match runtime.block_on(crate::wizard::server_models(&root, key.as_deref())) {
        Ok(Some((models, server))) => {
            let served_by = server.as_deref().and_then(crate::wizard::served_by_guess);
            let mut r = base;
            r["models"] = json!(models);
            r["server"] = json!(server);
            r["served_by"] = json!(served_by);
            ok_json(r)
        }
        Ok(None) => {
            let mut r = base;
            r["needs_key"] = json!(true);
            r["key_refused"] = json!(key.is_some());
            ok_json(r)
        }
        Err(e) => Err(err(502, format!("Couldn't list the models at {root}/v1/models: {e:#}"))),
    }
}

/// A run's name names its folder in the jobs folder: 1-100 of `A-Z a-z 0-9 . _ -`, starting with a letter or digit
/// (so no separators, `..`, hidden folders or control characters). New run's page checks the same (`jobNameError`).
fn plain_folder_name(name: &str) -> bool {
    (1..=100).contains(&name.len())
        && name.starts_with(|c: char| c.is_ascii_alphanumeric())
        && name.chars().all(|c| c.is_ascii_alphanumeric() || "._-".contains(c))
}

/// Replaces every secret value in a run's env maps (`agents[].env`, `environment.env`, `verifier.env`, as
/// [`crate::config::is_sensitive_key`] names them; templates and empty values stay) with a `${VAR}` template, and
/// returns the vars to start the run with. A secret keeps its own name unless that name is already set to another
/// value, here or in this process's environment (which the run inherits), in which case it gets one of its own.
fn move_secrets_to_env(data: &mut Value) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    let mut n = 0;
    if let Some(agents) = data.get_mut("agents").and_then(Value::as_array_mut) {
        for env in agents.iter_mut().filter_map(|a| a.get_mut("env")?.as_object_mut()) {
            template_secrets(env, &mut out, &mut n);
        }
    }
    for section in ["environment", "verifier"] {
        if let Some(env) = data.get_mut(section).and_then(|s| s.get_mut("env")).and_then(Value::as_object_mut) {
            template_secrets(env, &mut out, &mut n);
        }
    }
    out
}

fn template_secrets(env: &mut Map<String, Value>, out: &mut BTreeMap<String, String>, n: &mut usize) {
    for (k, v) in env.iter_mut() {
        let Some(value) = v.as_str().map(str::to_string) else { continue };
        if value.is_empty() || (value.starts_with("${") && value.ends_with('}')) || !crate::config::is_sensitive_key(k) {
            continue;
        }
        let taken = |out: &BTreeMap<String, String>, name: &str| match out.get(name) {
            Some(x) => *x != value,
            None => std::env::var(name).is_ok_and(|x| x != value),
        };
        let mut name = k.clone();
        while taken(out, &name) {
            *n += 1;
            name = format!("HBENCH_SECRET_{n}");
        }
        out.insert(name.clone(), value);
        *v = Value::String(format!("${{{name}}}"));
    }
}

#[cfg(test)]
mod secret_tests {
    use super::*;

    #[test]
    fn secrets_leave_the_launch_config_for_the_run_environment() {
        let mut data = json!({
            "agents": [
                {"name": "claude-code", "env": {"ANTHROPIC_API_KEY": "sk-typed-1", "DEBUG": "1", "OPENAI_API_KEY": "${OPENAI_API_KEY}"}},
                {"name": "codex", "env": {"ANTHROPIC_API_KEY": "sk-typed-2", "OPENAI_API_KEY": ""}},
                {"name": "oracle"}
            ],
            "environment": {"env": {"GH_TOKEN": "ghp-typed", "LANG": "C"}},
            "verifier": {"env": {"HBENCH_TEST_ONLY_SECRET_NOT_SET_ANYWHERE_KEY": "v1"}}
        });
        let env = move_secrets_to_env(&mut data);
        let text = data.to_string();
        for secret in ["sk-typed-1", "sk-typed-2", "ghp-typed", "v1"] {
            assert!(!text.contains(&format!("\"{secret}\"")), "{secret} is still in the config: {text}");
        }
        // Templates, empty values and names that hold no secret stay as typed.
        assert_eq!(data["agents"][0]["env"]["DEBUG"], "1");
        assert_eq!(data["agents"][0]["env"]["OPENAI_API_KEY"], "${OPENAI_API_KEY}");
        assert_eq!(data["agents"][1]["env"]["OPENAI_API_KEY"], "");
        assert_eq!(data["environment"]["env"]["LANG"], "C");
        // Each template resolves to what was typed, two different values under one name included.
        let resolve = |v: &Value| env[v.as_str().unwrap().trim_start_matches("${").trim_end_matches('}')].clone();
        assert_eq!(resolve(&data["agents"][0]["env"]["ANTHROPIC_API_KEY"]), "sk-typed-1");
        assert_eq!(resolve(&data["agents"][1]["env"]["ANTHROPIC_API_KEY"]), "sk-typed-2");
        assert_ne!(data["agents"][0]["env"]["ANTHROPIC_API_KEY"], data["agents"][1]["env"]["ANTHROPIC_API_KEY"]);
        assert_eq!(resolve(&data["environment"]["env"]["GH_TOKEN"]), "ghp-typed");
        assert_eq!(resolve(&data["verifier"]["env"]["HBENCH_TEST_ONLY_SECRET_NOT_SET_ANYWHERE_KEY"]), "v1");
        assert_eq!(
            data["verifier"]["env"]["HBENCH_TEST_ONLY_SECRET_NOT_SET_ANYWHERE_KEY"],
            "${HBENCH_TEST_ONLY_SECRET_NOT_SET_ANYWHERE_KEY}"
        );
    }
}
