//! A job's report as one HTML page that stands alone: no scripts, no outside files. It is what the share page
//! sends out: results and each trial's trajectory. Logs, files and env values stay out, and known secrets are
//! scrubbed from the page.

use super::*;
use serde_json::Value;
use std::collections::BTreeMap;
use std::fmt::Write as _;

const DASH: &str = "—";
/// Up to this many metrics across a job's evals, each gets a column of the results table.
const WIDE_METRICS: usize = 6;

fn esc(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            c => out.push(c),
        }
    }
    out
}

fn score(v: &Value) -> String {
    v.as_f64().map_or(DASH.into(), |n| format!("{n:.3}"))
}

/// 1234 → 1.2k, 3_400_000 → 3.4M.
fn compact(n: Option<f64>) -> String {
    let Some(n) = n else { return DASH.into() };
    let a = n.abs();
    for (div, unit) in [(1e9, "B"), (1e6, "M"), (1e3, "k")] {
        if a >= div {
            let v = n / div;
            let text = if v >= 100.0 { format!("{v:.0}") } else { format!("{v:.1}").trim_end_matches(".0").to_string() };
            return format!("{text}{unit}");
        }
    }
    format!("{n:.0}")
}

fn usd(n: Option<f64>) -> String {
    match n {
        None => DASH.into(),
        Some(0.0) => "$0".into(),
        Some(n) if n.abs() < 0.01 => format!("${n:.4}"),
        Some(n) => format!("${n:.2}"),
    }
}

/// 950 → "950ms", 65_000 → "1m 05s", 3_725_000 → "1h 02m".
fn duration(ms: Option<f64>) -> String {
    let Some(ms) = ms.filter(|m| m.is_finite() && *m >= 0.0) else { return DASH.into() };
    if ms < 1000.0 {
        return format!("{ms:.0}ms");
    }
    let s = ms / 1000.0;
    if s < 60.0 {
        return if s < 10.0 { format!("{s:.1}s") } else { format!("{s:.0}s") };
    }
    let m = (s / 60.0).floor();
    if m < 60.0 {
        return format!("{m:.0}m {:02.0}s", (s % 60.0).floor());
    }
    format!("{:.0}h {:02.0}m", (m / 60.0).floor(), m % 60.0)
}

fn between(start: &Value, end: &Value) -> Option<f64> {
    Some((ts(&parse_dt(end)?) - ts(&parse_dt(start)?)) * 1000.0)
}

fn model(provider: &Value, name: &Value) -> String {
    match (provider.as_str().filter(|p| !p.is_empty()), name.as_str().filter(|n| !n.is_empty())) {
        (Some(p), Some(n)) => format!("{p}/{n}"),
        (None, Some(n)) => n.into(),
        _ => DASH.into(),
    }
}

/// A reward between 0 and 1 as a bar beside its number.
fn reward_cell(v: &Value) -> String {
    let Some(n) = v.as_f64() else { return format!("<td class=\"num faint\">{DASH}</td>") };
    let bar = if (0.0..=1.0).contains(&n) {
        format!("<span class=\"bar\"><i style=\"width:{:.0}%\"></i></span>", n * 100.0)
    } else {
        String::new()
    };
    format!("<td class=\"num\">{bar}{n:.3}</td>")
}

fn card(out: &mut String, label: &str, value: &str, sub: &str) {
    let _ = write!(
        out,
        "<div class=\"card\"><span class=\"card__label\">{}</span><span class=\"card__value\">{}</span>",
        esc(label),
        esc(value)
    );
    if !sub.is_empty() {
        let _ = write!(out, "<span class=\"card__sub\">{}</span>", esc(sub));
    }
    out.push_str("</div>");
}

/// What ran, from the job's config: names and counts only.
fn setup(cfg: &Value) -> Vec<(&'static str, String)> {
    let mut rows = vec![];
    let agents: Vec<String> = cfg["agents"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|a| {
            let name = agent_name_from_config(a);
            match a["model_name"].as_str().filter(|m| !m.is_empty()) {
                Some(m) => format!("{name} · {m}"),
                None => name,
            }
        })
        .collect();
    if !agents.is_empty() {
        rows.push(("Agents", agents.join(", ")));
    }
    let datasets: Vec<String> = cfg["datasets"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|d| match (d["name"].as_str(), d["version"].as_str(), d["path"].as_str()) {
            (Some(n), Some(v), _) => format!("{n}@{v}"),
            (Some(n), None, _) => n.into(),
            (None, _, Some(p)) => name_of(std::path::Path::new(p)),
            _ => "dataset".into(),
        })
        .collect();
    if !datasets.is_empty() {
        rows.push(("Datasets", datasets.join(", ")));
    }
    if let Some(n) = cfg["tasks"].as_array().map(Vec::len).filter(|n| *n > 0) {
        rows.push(("Tasks given directly", n.to_string()));
    }
    if let Some(n) = cfg["n_attempts"].as_i64() {
        rows.push(("Attempts per task", n.to_string()));
    }
    if let Some(n) = cfg["n_concurrent_trials"].as_i64() {
        rows.push(("Trials at a time", n.to_string()));
    }
    if let Some(t) = cfg["environment"]["type"].as_str() {
        rows.push(("Environment", t.into()));
    }
    if let Some(m) = cfg["timeout_multiplier"].as_f64().filter(|m| (*m - 1.0).abs() > f64::EPSILON) {
        rows.push(("Timeout multiplier", format!("{m}")));
    }
    rows
}

/// Longest text of one message, argument or tool result the report keeps.
const MAX_TEXT: usize = 8000;

fn clip(s: &str) -> String {
    if s.len() <= MAX_TEXT {
        return esc(s);
    }
    let mut end = MAX_TEXT;
    while !s.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}\n… {} more characters", esc(&s[..end]), s.len() - end)
}

/// A message or tool result as text: a string as is, content parts joined, anything else as JSON.
fn text_of(v: &Value) -> String {
    match v {
        Value::Null => String::new(),
        Value::String(s) => s.clone(),
        Value::Array(parts) => parts
            .iter()
            .map(|p| match p["type"].as_str() {
                Some("text") => p["text"].as_str().unwrap_or_default().to_string(),
                Some("image") | Some("image_url") => "[image]".into(),
                _ => p.as_str().map_or_else(|| p.to_string(), String::from),
            })
            .collect::<Vec<_>>()
            .join("\n"),
        v => serde_json::to_string_pretty(v).unwrap_or_default(),
    }
}

/// A trajectory and, in a multi-step trial, the step it is of.
type StepTrajectory = (Option<String>, Value);

/// A trial's trajectories: its own, or one per step of a multi-step trial.
fn trial_trajectories(trial_dir: &std::path::Path) -> Vec<StepTrajectory> {
    if let Some(t) = super::jobs::trajectory_of(trial_dir, &trial_dir.join("agent")) {
        return vec![(None, t)];
    }
    let mut steps: Vec<_> = std::fs::read_dir(trial_dir.join("steps")).into_iter().flatten().flatten().map(|e| e.path()).collect();
    steps.sort();
    steps.into_iter().filter_map(|d| Some((Some(name_of(&d)), super::jobs::trajectory_of(&d, &d.join("agent"))?))).collect()
}

/// An ATIF trajectory's steps: who spoke, what was said, the tools called and what they returned.
fn trajectory(out: &mut String, t: &Value) {
    for step in t["steps"].as_array().into_iter().flatten() {
        let source = step["source"].as_str().unwrap_or("step");
        let _ = write!(
            out,
            "<div class=\"step step--{}\"><div class=\"step__head\"><span class=\"step__src\">{}</span><span>#{}</span>",
            esc(source),
            esc(source),
            step["step_id"]
        );
        if let Some(d) = parse_dt(&step["timestamp"]) {
            let _ = write!(out, "<span>{}</span>", d.format("%H:%M:%S"));
        }
        out.push_str("</div>");
        if let Some(r) = step["reasoning_content"].as_str().filter(|r| !r.trim().is_empty()) {
            let _ = write!(out, "<details><summary>reasoning</summary><div class=\"text faint\">{}</div></details>", clip(r));
        }
        let message = text_of(&step["message"]);
        if !message.trim().is_empty() {
            let _ = write!(out, "<div class=\"text\">{}</div>", clip(&message));
        }
        let results: Vec<&Value> = step["observation"]["results"].as_array().into_iter().flatten().collect();
        let mut shown = vec![false; results.len()];
        for call in step["tool_calls"].as_array().into_iter().flatten() {
            let args = match &call["arguments"] {
                Value::String(s) => s.clone(),
                v => serde_json::to_string_pretty(v).unwrap_or_default(),
            };
            let _ = write!(
                out,
                "<div class=\"call\"><span class=\"call__name\">{}</span><pre>{}</pre>",
                esc(call["function_name"].as_str().unwrap_or("tool")),
                clip(&args)
            );
            let id = call["tool_call_id"].as_str();
            for (i, r) in results.iter().enumerate() {
                if !shown[i] && id.is_some() && r["source_call_id"].as_str() == id {
                    shown[i] = true;
                    let _ = write!(out, "<details><summary>result</summary><pre>{}</pre></details>", clip(&text_of(&r["content"])));
                }
            }
            out.push_str("</div>");
        }
        for r in results.iter().zip(&shown).filter(|(_, s)| !**s).map(|(r, _)| r) {
            let _ = write!(out, "<details><summary>observation</summary><pre>{}</pre></details>", clip(&text_of(&r["content"])));
        }
        out.push_str("</div>");
    }
}

/// An eval's key, its metrics in order (`pass@k` last) and the eval itself.
type EvalRow<'a> = (&'a String, Vec<(String, &'a Value)>, &'a Value);

const STYLE: &str = r#"
:root{color-scheme:light dark;--bg:#f7f8fa;--surface:#fff;--ink:#1c2230;--muted:#5c6577;--faint:#8b93a3;--line:#e3e6ec;--accent:#3d5fd9;--good:#1f8a4c;--good-wash:#e3f4ea;--bad:#c8372d;--bad-wash:#fbe9e7;--warn-wash:#fbf1d9;--warn:#8a6100}
@media (prefers-color-scheme:dark){:root{--bg:#12151c;--surface:#1a1e27;--ink:#e9ecf2;--muted:#a0a8b8;--faint:#727b8c;--line:#2a303c;--accent:#8aa2ff;--good:#5fd08a;--good-wash:#17301f;--bad:#f08379;--bad-wash:#3a1d1a;--warn-wash:#352a10;--warn:#e5bd5c}}
*{box-sizing:border-box}
body{margin:0;background:var(--bg);color:var(--ink);font:14px/1.5 ui-sans-serif,system-ui,-apple-system,"Segoe UI",Roboto,sans-serif}
main{max-width:1120px;margin:0 auto;padding:32px 24px 48px}
h1{font-size:26px;line-height:1.2;margin:4px 0 10px;overflow-wrap:anywhere}
h2{font-size:15px;margin:36px 0 12px}
.kicker{margin:0;color:var(--muted);font-size:12px;letter-spacing:.08em;text-transform:uppercase}
.meta{margin:0;color:var(--muted);display:flex;flex-wrap:wrap;gap:6px 14px;align-items:center}
.chip{display:inline-block;padding:1px 9px;border-radius:999px;font-size:12px;font-weight:600;background:var(--line);color:var(--ink)}
.chip--good{background:var(--good-wash);color:var(--good)}
.chip--bad{background:var(--bad-wash);color:var(--bad)}
.chip--warn{background:var(--warn-wash);color:var(--warn)}
.cards{display:grid;grid-template-columns:repeat(auto-fill,minmax(160px,1fr));gap:12px;margin-top:24px}
.card{background:var(--surface);border:1px solid var(--line);border-radius:10px;padding:12px 14px;display:flex;flex-direction:column;gap:2px;min-width:0}
.card__label{color:var(--muted);font-size:12px}
.card__value{font-size:22px;font-weight:600;font-variant-numeric:tabular-nums}
.card__sub{color:var(--faint);font-size:12px;overflow-wrap:anywhere}
.table{background:var(--surface);border:1px solid var(--line);border-radius:10px;overflow-x:auto}
table{border-collapse:collapse;width:100%;font-size:13px}
th,td{padding:7px 12px;text-align:left;border-bottom:1px solid var(--line);white-space:nowrap}
th{color:var(--muted);font-weight:500;font-size:12px}
tr:last-child td{border-bottom:0}
td.wrap{white-space:normal;overflow-wrap:anywhere;min-width:180px}
.num{text-align:right;font-variant-numeric:tabular-nums}
.mono{font-family:ui-monospace,SFMono-Regular,Menlo,Consolas,monospace;font-size:12px}
.faint{color:var(--faint)}
.bad{color:var(--bad)}
.bar{display:inline-block;width:56px;height:6px;border-radius:3px;background:var(--line);margin-right:8px;vertical-align:middle;overflow:hidden}
.bar i{display:block;height:100%;background:var(--accent)}
dl{display:grid;grid-template-columns:max-content 1fr;gap:6px 20px;margin:0;background:var(--surface);border:1px solid var(--line);border-radius:10px;padding:14px 16px}
dt{color:var(--muted)}
dd{margin:0;overflow-wrap:anywhere}
details{margin-top:12px}
summary{cursor:pointer;color:var(--muted);margin-bottom:10px}
footer{margin-top:40px;color:var(--faint);font-size:12px}
.traj{background:var(--surface);border:1px solid var(--line);border-radius:10px;padding:10px 14px;margin-top:8px}
.traj>summary{margin:0;color:var(--ink);display:flex;flex-wrap:wrap;gap:4px 12px;align-items:center}
.traj[open]>summary{margin-bottom:10px}
.step{border-top:1px solid var(--line);padding:10px 0}
.step__head{display:flex;gap:10px;align-items:baseline;color:var(--muted);font-size:12px;margin-bottom:4px}
.step__src{font-weight:600;text-transform:uppercase;letter-spacing:.06em;font-size:11px}
.step--agent .step__src{color:var(--accent)}
.text{white-space:pre-wrap;overflow-wrap:anywhere;margin:4px 0}
pre{margin:4px 0;padding:8px 10px;background:var(--bg);border:1px solid var(--line);border-radius:6px;white-space:pre-wrap;overflow-wrap:anywhere;font:12px/1.45 ui-monospace,SFMono-Regular,Menlo,Consolas,monospace;max-height:420px;overflow-y:auto}
.call{margin-top:6px}
.call__name{font-family:ui-monospace,SFMono-Regular,Menlo,Consolas,monospace;font-size:12px;font-weight:600}
.step details{margin-top:4px}
.step summary{margin-bottom:4px;font-size:12px}
"#;

impl App {
    /// The job's report page.
    pub(super) fn report_html(&self, job: &str) -> std::result::Result<String, Err> {
        let dir = self.existing_job(job)?;
        let result = job_result(&dir).ok_or_else(|| err(409, format!("Job '{job}' has no results yet.")))?;
        let stats = &result["stats"];
        let trials = self.trial_summaries(job)?;
        let tasks = self.task_summaries(job);
        let cfg = job_config(&dir).unwrap_or(Value::Null);
        let int = |v: &Value| v.as_i64().unwrap_or(0);

        let mut h = String::with_capacity(64 * 1024);
        let _ = write!(
            h,
            "<!doctype html><html lang=\"en\"><head><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\
             <title>{} · hbench report</title><style>{STYLE}</style></head><body><main>",
            esc(job)
        );

        // Head: name, state, when, how long.
        let (chip, state) = if truthy(&result["finished_at"]) {
            ("chip--good", "finished")
        } else if truthy(&result["stopped_at"]) {
            ("chip--warn", "stopped")
        } else {
            ("", "running")
        };
        let end = if truthy(&result["finished_at"]) { &result["finished_at"] } else { &result["updated_at"] };
        let _ = write!(
            h,
            "<header><p class=\"kicker\">hbench report</p><h1>{}</h1><p class=\"meta\"><span class=\"chip {chip}\">{state}</span>",
            esc(job)
        );
        if let Some(d) = parse_dt(&result["started_at"]) {
            let _ = write!(h, "<span>started {} UTC</span>", d.format("%b %-d %Y, %H:%M"));
        }
        let _ = write!(
            h,
            "<span>{}</span><span>{} trials</span></p></header>",
            duration(between(&result["started_at"], end)),
            int(&result["n_total_trials"])
        );

        // Headline numbers.
        h.push_str("<section class=\"cards\">");
        if let Some(m) = mean_reward(stats) {
            let missing = m.trials - m.with_reward;
            let sub = match missing {
                0 => format!("{} finished trials", m.trials),
                _ => format!("{} finished trials · {missing} without a reward, counted as 0", m.trials),
            };
            card(&mut h, "mean reward", &format!("{:.3}", m.mean), &sub);
        }
        let mut extra = vec![];
        for (k, label) in [
            ("n_running_trials", "running"),
            ("n_pending_trials", "pending"),
            ("n_cancelled_trials", "cancelled"),
            ("n_retries", "retries"),
        ] {
            if int(&stats[k]) > 0 {
                extra.push(format!("{} {label}", int(&stats[k])));
            }
        }
        card(&mut h, "completed", &format!("{}/{}", int(&stats["n_completed_trials"]), int(&result["n_total_trials"])), &extra.join(" · "));
        card(&mut h, "errored", &int(&stats["n_errored_trials"]).to_string(), "");
        let (input, cache, output) =
            (stats["n_input_tokens"].as_f64(), stats["n_cache_tokens"].as_f64(), stats["n_output_tokens"].as_f64());
        if input.is_some() || output.is_some() {
            let uncached = input.map(|i| i - cache.unwrap_or(0.0));
            let total = uncached.unwrap_or(0.0) + cache.unwrap_or(0.0) + output.unwrap_or(0.0);
            card(
                &mut h,
                "tokens",
                &compact(Some(total)),
                &format!("{} in · {} cached · {} out", compact(uncached), compact(cache), compact(output)),
            );
        }
        if let Some(cost) = stats["cost_usd"].as_f64() {
            let done = int(&stats["n_completed_trials"]);
            let per = if done > 0 { format!("{} per trial", usd(Some(cost / done as f64))) } else { String::new() };
            card(&mut h, "cost", &usd(Some(cost)), &per);
        }
        h.push_str("</section>");

        // Each eval's metrics: one table when the evals share a few metrics, a list per eval when there are many.
        let evals: Vec<EvalRow> = stats["evals"]
            .as_object()
            .into_iter()
            .flatten()
            .map(|(key, e)| {
                let mut metrics: Vec<(String, &Value)> = vec![];
                for m in e["metrics"].as_array().into_iter().flatten() {
                    metrics.extend(m.as_object().into_iter().flatten().map(|(k, v)| (k.clone(), v)));
                }
                metrics.extend(e["pass_at_k"].as_object().into_iter().flatten().map(|(k, v)| (format!("pass@{k}"), v)));
                (key, metrics, e)
            })
            .collect();
        let mut names: Vec<&str> = vec![];
        for (name, _) in evals.iter().flat_map(|(_, metrics, _)| metrics) {
            if !names.contains(&name.as_str()) {
                names.push(name);
            }
        }
        if !evals.is_empty() {
            let wide = names.len() <= WIDE_METRICS;
            h.push_str("<h2>Results</h2><div class=\"table\"><table><tr><th>Agent, model, dataset</th><th class=\"num\">Trials</th><th class=\"num\">Errors</th>");
            for name in names.iter().filter(|_| wide) {
                let _ = write!(h, "<th class=\"num\">{}</th>", esc(name));
            }
            h.push_str("</tr>");
            for (key, metrics, e) in &evals {
                let errs = int(&e["n_errors"]);
                let _ = write!(
                    h,
                    "<tr><td class=\"wrap mono\">{}</td><td class=\"num\">{}</td><td class=\"num{}\">{errs}</td>",
                    esc(key),
                    int(&e["n_trials"]),
                    if errs > 0 { " bad" } else { "" }
                );
                for name in names.iter().filter(|_| wide) {
                    let v = metrics.iter().find(|(n, _)| n == name).map_or(&Value::Null, |(_, v)| *v);
                    let _ = write!(h, "<td class=\"num\">{}</td>", score(v));
                }
                h.push_str("</tr>");
            }
            h.push_str("</table></div>");
            for (key, metrics, _) in evals.iter().filter(|(_, metrics, _)| !wide && !metrics.is_empty()) {
                let _ = write!(
                    h,
                    "<details><summary>{} metrics of <span class=\"mono\">{}</span></summary><div class=\"table\"><table><tr><th>Metric</th><th class=\"num\">Value</th></tr>",
                    metrics.len(),
                    esc(key)
                );
                for (name, v) in metrics {
                    let _ = write!(h, "<tr><td class=\"mono\">{}</td><td class=\"num\">{}</td></tr>", esc(name), score(v));
                }
                h.push_str("</table></div></details>");
            }
        }

        // Errors by type.
        let mut errors: BTreeMap<&str, usize> = BTreeMap::new();
        for t in &trials {
            if let Some(e) = t["error_type"].as_str().filter(|e| !e.is_empty()) {
                *errors.entry(e).or_default() += 1;
            }
        }
        if !errors.is_empty() {
            h.push_str("<h2>Errors</h2><p class=\"meta\">");
            for (e, n) in &errors {
                let _ = write!(h, "<span><span class=\"chip chip--bad\">{}</span> {n}×</span>", esc(e));
            }
            h.push_str("</p>");
        }

        let rows = setup(&cfg);
        if !rows.is_empty() {
            h.push_str("<h2>Setup</h2><dl>");
            for (k, v) in rows {
                let _ = write!(h, "<dt>{k}</dt><dd>{}</dd>", esc(&v));
            }
            h.push_str("</dl>");
        }

        if !tasks.is_empty() {
            let _ = write!(
                h,
                "<h2>Tasks <span class=\"faint\">{}</span></h2><div class=\"table\"><table><tr><th>Task</th><th>Agent</th><th>Model</th><th class=\"num\">Trials</th><th class=\"num\">Errors</th><th class=\"num\">Reward</th><th class=\"num\">Time</th><th class=\"num\">Tokens</th><th class=\"num\">Cost</th></tr>",
                tasks.len()
            );
            for t in &tasks {
                let errs = int(&t["n_errors"]);
                let _ = write!(
                    h,
                    "<tr><td class=\"wrap\">{}</td><td>{}</td><td>{}</td><td class=\"num\">{}</td><td class=\"num{}\">{errs}</td>{}<td class=\"num\">{}</td><td class=\"num\">{}</td><td class=\"num\">{}</td></tr>",
                    esc(t["task_name"].as_str().unwrap_or(DASH)),
                    esc(t["agent_name"].as_str().unwrap_or(DASH)),
                    esc(&model(&t["model_provider"], &t["model_name"])),
                    int(&t["n_trials"]),
                    if errs > 0 { " bad" } else { "" },
                    reward_cell(&t["avg_reward"]),
                    duration(t["avg_duration_ms"].as_f64()),
                    compact(t["avg_tokens"].as_f64()),
                    usd(t["avg_cost_usd"].as_f64()),
                );
            }
            h.push_str("</table></div>");
        }

        if !trials.is_empty() {
            let _ = write!(
                h,
                "<h2>Trials <span class=\"faint\">{}</span></h2><div class=\"table\"><table><tr><th>Trial</th><th>Agent</th><th>Model</th><th class=\"num\">Reward</th><th>Error</th><th class=\"num\">Time</th><th class=\"num\">Tokens</th><th class=\"num\">Cost</th></tr>",
                trials.len()
            );
            for t in &trials {
                let tokens =
                    ["input_tokens", "cached_input_tokens", "output_tokens"].iter().filter_map(|k| t[*k].as_f64()).reduce(|a, b| a + b);
                let error = match t["error_type"].as_str().filter(|e| !e.is_empty()) {
                    Some(e) => format!("<span class=\"chip chip--bad\">{}</span>", esc(e)),
                    None => String::new(),
                };
                let _ = write!(
                    h,
                    "<tr><td class=\"wrap mono\">{}</td><td>{}</td><td>{}</td>{}<td>{error}</td><td class=\"num\">{}</td><td class=\"num\">{}</td><td class=\"num\">{}</td></tr>",
                    esc(t["name"].as_str().unwrap_or(DASH)),
                    esc(t["agent_name"].as_str().unwrap_or(DASH)),
                    esc(&model(&t["model_provider"], &t["model_name"])),
                    reward_cell(&t["reward"]),
                    duration(between(&t["started_at"], &t["finished_at"])),
                    compact(tokens),
                    usd(t["cost_usd"].as_f64()),
                );
            }
            h.push_str("</table></div>");
        }

        let trajectories: Vec<(&Value, Vec<StepTrajectory>)> = trials
            .iter()
            .filter_map(|t| {
                let name = t["name"].as_str()?;
                let found = trial_trajectories(&dir.join(name));
                (!found.is_empty()).then_some((t, found))
            })
            .collect();
        if !trajectories.is_empty() {
            let _ = write!(h, "<h2>Trajectories <span class=\"faint\">{}</span></h2>", trajectories.len());
            for (t, found) in &trajectories {
                let steps: usize = found.iter().map(|(_, tr)| tr["steps"].as_array().map_or(0, Vec::len)).sum();
                let reward = match t["reward"].as_f64() {
                    Some(r) => format!("<span>reward {r:.3}</span>"),
                    None => String::new(),
                };
                let error = match t["error_type"].as_str().filter(|e| !e.is_empty()) {
                    Some(e) => format!("<span class=\"chip chip--bad\">{}</span>", esc(e)),
                    None => String::new(),
                };
                let _ = write!(
                    h,
                    "<details class=\"traj\"><summary><span class=\"mono\">{}</span><span class=\"faint\">{}</span>{reward}{error}<span class=\"faint\">{steps} steps</span></summary>",
                    esc(t["name"].as_str().unwrap_or(DASH)),
                    esc(t["task_name"].as_str().unwrap_or("")),
                );
                for (step_name, tr) in found {
                    if let Some(n) = step_name {
                        let _ = write!(h, "<p class=\"kicker\">step {}</p>", esc(n));
                    }
                    trajectory(&mut h, tr);
                }
                h.push_str("</details>");
            }
        }

        let _ = write!(
            h,
            "<footer>Made {} UTC with hbench {}. Logs and files stay on the machine that ran the job.</footer></main></body></html>",
            chrono::Utc::now().format("%b %-d %Y, %H:%M"),
            crate::build_info::VERSION
        );
        Ok(crate::redact::text(&h))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_read_like_the_viewer() {
        assert_eq!(compact(Some(950.0)), "950");
        assert_eq!(compact(Some(1234.0)), "1.2k");
        assert_eq!(compact(Some(3_000_000.0)), "3M");
        assert_eq!(compact(Some(250_000.0)), "250k");
        assert_eq!(compact(None), DASH);
        assert_eq!(usd(Some(0.0)), "$0");
        assert_eq!(usd(Some(0.004)), "$0.0040");
        assert_eq!(usd(Some(4.5)), "$4.50");
        assert_eq!(duration(Some(950.0)), "950ms");
        assert_eq!(duration(Some(65_000.0)), "1m 05s");
        assert_eq!(duration(Some(3_725_000.0)), "1h 02m");
        assert_eq!(duration(None), DASH);
    }

    #[test]
    fn text_is_escaped() {
        assert_eq!(esc("<a href=\"x\">&'"), "&lt;a href=&quot;x&quot;&gt;&amp;&#39;");
    }
}
