//! `hbench run` with no tasks given: pick the tasks, agent and model on the terminal (arrow keys), then print the
//! equivalent command so the next run can skip the questions.

use crate::agents::installed::codex;
use crate::agents::model_server::ServerSetup;
use crate::config::{DatasetConfig, TaskRef};
use crate::task::Task;
use crate::{RunArgs, agents, oci, registry};
use anyhow::{Context, Result, bail};
use dialoguer::console::{Term, style};
use dialoguer::theme::ColorfulTheme;
use dialoguer::{Confirm, Input, MultiSelect, Password, Select};
use std::path::{Path, PathBuf};

/// The Hbench mark and wordmark, as in the README; also above `hbench`'s top-level help.
pub const LOGO: &str = "\
▝▜█▄▗▟█▀ ▗▟█  ██╗  ██╗██████╗ ███████╗███╗   ██╗ ██████╗██╗  ██╗
▙▖▝▜█▀ ▗▟█▀   ██║  ██║██╔══██╗██╔════╝████╗  ██║██╔════╝██║  ██║
▀█▙▖ ▗▟██▙    ███████║██████╔╝█████╗  ██╔██╗ ██║██║     ███████║
  ▀███▀ ▝▜█▄  ██╔══██║██╔══██╗██╔══╝  ██║╚██╗██║██║     ██╔══██║
 ▗▟█▀ ▄█▙▖▝▜  ██║  ██║██████╔╝███████╗██║ ╚████║╚██████╗██║  ██║
▟█▀ ▄█▛▘▀█▙▖  ╚═╝  ╚═╝╚═════╝ ╚══════╝╚═╝  ╚═══╝ ╚═════╝╚═╝  ╚═╝";

/// Agents offered first, with the model suggested for each (None = the agent takes no model or has no default).
pub(crate) const TOP_AGENTS: &[(&str, &str, Option<&str>)] = &[
    ("claude-code", "Claude Code · Anthropic", Some("anthropic/claude-opus-5-5")),
    ("codex", "Codex · OpenAI", Some("openai/gpt-6.1-sol")),
    ("gemini-cli", "Gemini CLI · Google", Some("google/gemini-3-pro")),
    ("opencode", "OpenCode · any provider", None),
    ("terminus-2", "Terminus 2 · any provider", None),
    ("deepseek-harness", "DeepSeek harness", Some("deepseek/deepseek-v4-flash")),
    ("oracle", "Oracle · runs each task's reference solution", None),
];

/// Providers offered for the model, with their models; an empty list asks for the model name.
// ponytail: a hand-picked list (the bundled price table is stale and has thousands of entries); "other…" and
// "custom…" reach every other provider and model.
pub(crate) const PROVIDERS: &[(&str, &[&str])] = &[
    ("anthropic", &["claude-opus-5-5", "claude-fable-5-1", "claude-sonnet-5-5", "claude-haiku-5-5"]),
    ("openai", &["gpt-6.1-sol", "gpt-6-astra", "gpt-6-luna", "gpt-5.6-sol"]),
    ("google", &["gemini-3-pro", "gemini-3.5-flash"]),
    ("deepseek", &["deepseek-v4-flash", "deepseek-v4-pro"]),
    ("moonshot", &["kimi-k2.6"]),
    ("xai", &["grok-4"]),
    ("mistral", &["devstral-latest", "mistral-large-latest"]),
    ("openrouter", &[]),
    ("ollama", &[]),
];

enum Source {
    Path(String),
    /// `name@version` in `registry`: its flag (`--registry`, `--registry-url` or `--registry-path`) and value, or
    /// None when the command line named the registry.
    Dataset {
        registry: Option<(&'static str, String)>,
        dataset: String,
    },
}

enum Tasks {
    All,
    First(usize),
    Pick(Vec<String>),
}

/// What the questions chose; None where the command line had already chosen, so it is not asked or overridden.
struct Answers {
    source: Source,
    tasks: Option<Tasks>,
    agent: Option<String>,
    model: Option<String>,
    /// Agent env for a self-hosted endpoint, and what served the model.
    local: Option<Local>,
}

/// A self-hosted model server the agent talks to.
struct Local {
    env: Vec<EnvAnswer>,
    /// Agent options the server needs (`--ak`).
    kwargs: &'static [(&'static str, &'static str)],
    /// What served the model (`--model-served-by`), if given.
    served_by: Option<String>,
}

/// An `--ae` value; `shown` is what the printed command carries (a `$VAR` for a secret).
struct EnvAnswer {
    name: String,
    value: String,
    shown: String,
}

/// Host env holding a self-hosted server's API key, if it has one.
const SELF_HOSTED_KEY_ENV: &str = "SELF_HOSTED_API_KEY";

/// A Claude Pro/Max token, which claude-code takes instead of an API key.
const CLAUDE_TOKEN_ENV: &str = "CLAUDE_CODE_OAUTH_TOKEN";

/// Where to create each provider's API key. The web form has the same list (viewer/src/pages/run/credentials.ts).
const KEY_PAGES: &[(&str, &str)] = &[
    ("ANTHROPIC_API_KEY", "https://console.anthropic.com/settings/keys"),
    ("OPENAI_API_KEY", "https://platform.openai.com/api-keys"),
    ("GEMINI_API_KEY", "https://aistudio.google.com/apikey"),
    ("GOOGLE_API_KEY", "https://aistudio.google.com/apikey"),
    ("DEEPSEEK_API_KEY", "https://platform.deepseek.com/api_keys"),
    ("MOONSHOT_API_KEY", "https://platform.moonshot.ai/console/api-keys"),
    ("XAI_API_KEY", "https://console.x.ai"),
    ("MISTRAL_API_KEY", "https://console.mistral.ai/api-keys"),
    ("OPENROUTER_API_KEY", "https://openrouter.ai/settings/keys"),
];

fn key_page(name: &str) -> Option<&'static str> {
    KEY_PAGES.iter().find(|(n, _)| *n == name).map(|(_, url)| *url)
}

/// How to get `agent` a credential, for a run that has none.
pub(crate) fn credential_hint(agent: &str) -> Option<String> {
    let names = agents::installed::credential_envs(agent)?;
    let page = key_page(names.first()?).map(|url| format!("Create a key at {url}"));
    let plan = match agent {
        "claude-code" => Some(format!("With a Claude Pro or Max plan: run `claude setup-token` and set {CLAUDE_TOKEN_ENV}")),
        "codex" if codex::login_file().is_file() => {
            Some(format!("To use the Codex login on this computer: set {}=1", codex::FORCE_AUTH_JSON.env))
        }
        "codex" => Some(format!("With a ChatGPT plan: run `codex login`, then set {}=1", codex::FORCE_AUTH_JSON.env)),
        _ => None,
    };
    let lines: Vec<String> = page.into_iter().chain(plan).collect();
    (!lines.is_empty()).then(|| lines.join("\n"))
}

/// The env vars any one of which lets `agent` reach `model`; empty when it needs none that hbench knows of.
fn key_names(agent: &str, model: Option<&str>) -> Vec<&'static str> {
    if let Some(names) = agents::installed::credential_envs(agent) {
        return names;
    }
    match model.and_then(|m| m.split_once('/')) {
        // A local Ollama wants no key.
        Some((p, _)) if p != "ollama" => agents::model_connection::provider(p).map(|a| a.api_key_envs.to_vec()).unwrap_or_default(),
        _ => vec![],
    }
}

/// The first of `names` that has a value, in the environment or in the `--ae` flags.
fn key_set<'n>(a: &RunArgs, names: &[&'n str]) -> Option<&'n str> {
    names
        .iter()
        .copied()
        .find(|n| std::env::var(n).is_ok_and(|v| !v.is_empty()) || a.agent_env.iter().any(|(k, v)| k == n && !v.is_empty()))
}

/// Ways on from an agent that has no credentials.
#[derive(Clone, Copy, Debug, PartialEq)]
enum KeyChoice {
    CodexLogin,
    ApiKey,
    ClaudePlan,
    SelfHosted,
    OtherAgent,
    Oracle,
    /// Only for an agent whose credentials hbench can't list.
    Without,
}

fn key_choices(agent: &str, asked_agent: bool, asked_model: bool) -> Vec<KeyChoice> {
    use KeyChoice::*;
    let known = agents::installed::credential_envs(agent).is_some();
    [
        (CodexLogin, agent == "codex"),
        (ApiKey, true),
        (ClaudePlan, agent == "claude-code"),
        (SelfHosted, asked_model && agents::model_server::server_setup(agent).is_some()),
        (OtherAgent, asked_agent),
        (Oracle, asked_agent),
        (Without, !known),
    ]
    .into_iter()
    .filter_map(|(c, offered)| offered.then_some(c))
    .collect()
}

enum KeyAnswer {
    /// Agent env to add; None runs without.
    Env(Option<EnvAnswer>),
    SelfHosted(ServerSetup),
    OtherAgent,
    Oracle,
}

/// `agent` has none of `names`: ask how to go on.
fn ask_key(t: &ColorfulTheme, agent: &str, names: &[&'static str], asked_agent: bool, asked_model: bool) -> Result<KeyAnswer> {
    let choices = key_choices(agent, asked_agent, asked_model);
    let key = names[0];
    eprintln!("\n  {}", style(format!("{agent} needs an account or API key, and none is set here")).yellow());
    loop {
        let login = codex::login_file();
        let row = |name: &str, about: &str| format!("{name:<27}{}", style(about).dim());
        let labels: Vec<String> = choices
            .iter()
            .map(|c| match c {
                KeyChoice::CodexLogin if login.is_file() => row("Use my Codex login", "found in ~/.codex/auth.json"),
                KeyChoice::CodexLogin => row("Use my ChatGPT plan", "run `codex login` in another terminal, then pick this"),
                KeyChoice::ApiKey => row("Paste an API key", key_page(key).unwrap_or(key)),
                KeyChoice::ClaudePlan => row("Use my Claude plan", "Pro or Max, with a token from `claude setup-token`"),
                KeyChoice::SelfHosted => row("Use my own model server", "llama.cpp, vLLM, LM Studio, MLX…"),
                KeyChoice::OtherAgent => row("Pick another agent", ""),
                KeyChoice::Oracle => row("Try hbench without a model", "runs each task's reference solution; no key"),
                KeyChoice::Without => row("Go on without a key", "the agent gets its credentials another way"),
            })
            .collect();
        let choice = choices[Select::with_theme(t).with_prompt("How to connect").items(&labels).default(0).interact()?];
        let secret = |name: &str, prompt: &str| -> Result<KeyAnswer> {
            let value = Password::with_theme(t)
                .with_prompt(prompt)
                .validate_with(|s: &String| if s.trim().is_empty() { Err("paste it, or press Ctrl-C to stop") } else { Ok(()) })
                .interact()?;
            eprintln!("  {}", style(format!("used for this run only; to keep it: export {name}=...")).dim());
            // Not shown in the printed command, which finds the exported variable by itself.
            Ok(KeyAnswer::Env(Some(EnvAnswer { name: name.into(), value: value.trim().into(), shown: String::new() })))
        };
        return match choice {
            KeyChoice::CodexLogin if !login.is_file() => {
                eprintln!("  {}", style(format!("no login in {} yet: run `codex login` first", login.display())).yellow());
                continue;
            }
            KeyChoice::CodexLogin => {
                eprintln!("  {}", style("the login is copied into each trial's container").dim());
                Ok(KeyAnswer::Env(Some(EnvAnswer { name: codex::FORCE_AUTH_JSON.env.into(), value: "1".into(), shown: "1".into() })))
            }
            KeyChoice::ApiKey => secret(key, key),
            KeyChoice::ClaudePlan => {
                eprintln!("  {}", style("run `claude setup-token` in another terminal, sign in, and paste the token it prints").dim());
                secret(CLAUDE_TOKEN_ENV, "Token")
            }
            KeyChoice::SelfHosted => match agents::model_server::server_setup(agent) {
                Some(setup) => Ok(KeyAnswer::SelfHosted(setup)),
                None => continue,
            },
            KeyChoice::OtherAgent => Ok(KeyAnswer::OtherAgent),
            KeyChoice::Oracle => Ok(KeyAnswer::Oracle),
            KeyChoice::Without => Ok(KeyAnswer::Env(None)),
        };
    }
}

/// What `agent` would run with on this computer, for the agent list: a key that is set, or a Codex login.
fn agent_status(a: &RunArgs, agent: &str) -> Option<String> {
    if agent == "oracle" {
        return Some("no key needed".into());
    }
    if let Some(n) = key_set(a, &agents::installed::credential_envs(agent)?) {
        return Some(format!("{n} set"));
    }
    (agent == "codex" && codex::login_file().is_file()).then(|| "Codex login found".into())
}

/// Ask for the task source, tasks, agent and model, and fill them into `a`.
pub async fn fill(a: &mut RunArgs) -> Result<()> {
    // Ctrl-C ends the process mid-prompt: show the cursor the prompts hid, exit 130.
    let on_ctrl_c = tokio::spawn(async {
        if tokio::signal::ctrl_c().await.is_ok() {
            let _ = Term::stderr().show_cursor();
            eprintln!();
            std::process::exit(130);
        }
    });
    let r = ask(a).await;
    on_ctrl_c.abort();
    let _ = Term::stderr().show_cursor();
    // The signal can also land as an interrupted read.
    r.map_err(|e| match e.downcast_ref::<dialoguer::Error>() {
        Some(dialoguer::Error::IO(io)) if io.kind() == std::io::ErrorKind::Interrupted => crate::Cancelled.into(),
        _ => e,
    })
}

/// `f`'s result, with `what` shown on a line of its own while it runs.
async fn busy<T>(what: &str, f: impl std::future::Future<Output = T>) -> T {
    eprintln!("  {}", style(format!("{what}…")).dim());
    let r = f.await;
    let _ = Term::stderr().clear_last_lines(1);
    r
}

/// The task names of OCI dataset `name@version` in `registry`.
async fn oci_tasks(registry: &str, name: &str, version: &str) -> Result<Vec<String>> {
    let d = DatasetConfig { name: Some(name.into()), version: Some(version.into()), registry: Some(registry.into()), ..Default::default() };
    Ok(oci::dataset_tasks(&d).await?.iter().map(TaskRef::display_name).collect())
}

/// Pick `name@version` among the versions of dataset `name` in OCI registry `registry`, with its task names.
async fn pick_oci_version(t: &ColorfulTheme, registry: &str, name: &str) -> Result<(String, Vec<String>)> {
    let versions = busy("looking up its versions", oci::versions(registry, name)).await?;
    let v = match versions.as_slice() {
        [] => bail!("{registry} has no versions of {name}"),
        [v] => v.clone(),
        _ => versions[Select::with_theme(t).with_prompt("Version").items(&versions).default(versions.len() - 1).interact()?].clone(),
    };
    let tasks = busy("reading the dataset", oci_tasks(registry, name, &v)).await?;
    Ok((format!("{name}@{v}"), tasks))
}

/// Pick a dataset in OCI registry `registry` (`oci://` or `oci-layout:`): one it lists (a layout dir lists itself,
/// a registry its dataset index), or any other by name.
async fn pick_oci(t: &ColorfulTheme, registry: &str) -> Result<(String, Vec<String>)> {
    let listed = if registry.starts_with(oci::LAYOUT_SCHEME) {
        busy("reading the datasets", oci::list(registry)).await?
    } else {
        match busy("reading the dataset index", oci::indexed(registry)).await {
            Ok(Some(datasets)) => datasets,
            Ok(None) => {
                eprintln!("  {}", style(format!("{registry} lists no datasets (no public dataset index); name one")).dim());
                vec![]
            }
            Err(e) => {
                eprintln!("  {}", style(format!("could not read {registry}'s dataset index: {e:#}")).dim());
                vec![]
            }
        }
    };
    let found: Vec<(String, Vec<String>)> = listed
        .into_iter()
        .map(|d| (format!("{}@{}", d.config.name, d.config.version), d.layers.into_iter().map(|l| l.name).collect()))
        .collect();
    let mut labels: Vec<String> = found.iter().map(|(id, ts)| format!("{id:<28}{}", style(format!("{} tasks", ts.len())).dim())).collect();
    let other = !registry.starts_with(oci::LAYOUT_SCHEME);
    if other {
        labels.push(format!("{:<28}{}", "Another dataset…", style("by name").dim()));
    }
    if found.is_empty() && !other {
        bail!("{registry} has no datasets");
    }
    let i = Select::with_theme(t).with_prompt("Dataset").items(&labels).default(0).max_length(12).interact()?;
    match found.get(i) {
        Some(f) => Ok(f.clone()),
        None => {
            let name: String = Input::with_theme(t).with_prompt("Dataset name").interact_text()?;
            pick_oci_version(t, registry, name.trim()).await
        }
    }
}

/// The `hbench run` flag and value for a registry as typed: an OCI registry (`oci://`, or a bare
/// `<host>/<namespace>`) or a directory of OCI image layouts goes to `--registry`, a registry.json to
/// `--registry-url` (http or https) or `--registry-path` (a file).
fn registry_flag(typed: &str) -> Result<(&'static str, String)> {
    let typed = typed.trim();
    if typed.starts_with(oci::REGISTRY_SCHEME) || typed.starts_with(oci::LAYOUT_SCHEME) {
        oci::Location::parse(typed)?;
        return Ok(("--registry", typed.to_string()));
    }
    if typed.starts_with("https://") || typed.starts_with("http://") {
        return Ok(("--registry-url", typed.to_string()));
    }
    let path = Path::new(typed);
    if path.is_file() {
        return Ok(("--registry-path", typed.to_string()));
    }
    if path.is_dir() {
        let holds_layouts =
            std::fs::read_dir(path).with_context(|| format!("reading {typed}"))?.flatten().any(|e| e.path().join("oci-layout").is_file());
        if holds_layouts {
            return Ok(("--registry", format!("{}{typed}", oci::LAYOUT_SCHEME)));
        }
        if path.join("oci-layout").is_file() {
            bail!("{typed} is one OCI image layout; give the directory that holds it");
        }
        bail!("{typed} holds no OCI image layouts (<dir>/<dataset>/oci-layout); for a folder of tasks, pick \"Tasks in a local folder\"");
    }
    if typed.ends_with(".json") {
        bail!("{typed}: no such file");
    }
    let host = typed.split('/').next().unwrap_or_default();
    let looks_like_path = typed.starts_with(['.', '/', '~']);
    let looks_like_host =
        host == "localhost" || host.contains(':') || (host.contains('.') && !host.starts_with('.') && !host.ends_with('.'));
    let spec = format!("{}{typed}", oci::REGISTRY_SCHEME);
    if !looks_like_path && looks_like_host && oci::Location::parse(&spec).is_ok() {
        return Ok(("--registry", spec));
    }
    bail!(
        "{typed:?} is not a registry: give oci://<registry>/<namespace> (or <registry>/<namespace>), a directory of OCI image layouts, or a registry.json's URL or path"
    )
}

/// Pick a dataset in the registry.json at `registry` (`flag` says whether it is a URL or a path), with its task names.
async fn pick_registry_json(t: &ColorfulTheme, flag: &str, registry: &str) -> Result<(String, Vec<String>)> {
    let is_path = flag == "--registry-path";
    let datasets = busy("reading the registry", async {
        if is_path { registry::load(None, Some(Path::new(registry))) } else { registry::load(Some(registry), None) }
    })
    .await?;
    if datasets.is_empty() {
        bail!("registry {registry} has no datasets");
    }
    let labels: Vec<String> = datasets
        .iter()
        .map(|d| format!("{:<28}{}", format!("{}@{}", d.name, d.version), style(format!("{} tasks", d.tasks.len())).dim()))
        .collect();
    let d = &datasets[Select::with_theme(t).with_prompt("Dataset").items(&labels).default(0).max_length(12).interact()?];
    Ok((format!("{}@{}", d.name, d.version), d.tasks.iter().map(|t| t.name.clone()).collect()))
}

async fn ask(a: &mut RunArgs) -> Result<()> {
    let t = ColorfulTheme::default();
    eprintln!();
    for l in LOGO.lines() {
        eprintln!("  {}", style(l).cyan().bold());
    }
    eprintln!("\n  {}\n", style("set up a run · ↑↓ to move, Enter to pick").dim());

    let given_registry = match (&a.registry.registry, &a.registry.registry_url, &a.registry.registry_path) {
        (Some(r), _, _) => Some(("--registry", r.clone())),
        (_, Some(u), _) => Some(("--registry-url", u.clone())),
        (_, _, Some(p)) => Some(("--registry-path", p.display().to_string())),
        _ => None,
    };
    let (source, tasks) = match given_registry {
        Some((flag, registry)) => {
            let (dataset, tasks) =
                if flag == "--registry" { pick_oci(&t, &registry).await? } else { pick_registry_json(&t, flag, &registry).await? };
            (Source::Dataset { registry: None, dataset }, tasks)
        }
        None => pick_source(&t).await?,
    };
    let tasks = if a.n_tasks.is_some() || !a.include.is_empty() { None } else { Some(pick_tasks(&t, tasks)?) };

    let (asked_agent, asked_model) = (a.agent.is_none(), a.models.is_empty());
    let (agent, model, local, key) = loop {
        let (agent, suggested) = match &a.agent {
            Some(n) => (n.clone(), TOP_AGENTS.iter().find(|(name, _, _)| name == n).and_then(|(_, _, m)| *m)),
            None => pick_agent(&t, a)?,
        };
        let (model, local) = if matches!(agent.as_str(), "oracle" | "nop") || !asked_model {
            (None, None)
        } else {
            let (m, local) = pick_model(&t, &agent, suggested).await?;
            (Some(m), local)
        };
        let names = key_names(&agent, model.as_deref().or(a.models.first().map(String::as_str)));
        if local.is_some() || names.is_empty() || key_set(a, &names).is_some() {
            break (agent, model, local, None);
        }
        match ask_key(&t, &agent, &names, asked_agent, asked_model)? {
            KeyAnswer::Env(key) => break (agent, model, local, key),
            KeyAnswer::SelfHosted(setup) => {
                let (m, local) = pick_self_hosted(&t, setup).await?;
                break (agent, Some(m), Some(local), None);
            }
            KeyAnswer::Oracle => break ("oracle".into(), None, None, None),
            KeyAnswer::OtherAgent => {}
        }
    };

    let typed = std::iter::once("hbench".to_string()).chain(std::env::args().skip(1).map(|w| shell_quote(&w))).collect();
    let mut cmd = apply(a, Answers { source, tasks, agent: asked_agent.then_some(agent), model, local }, typed);
    if let Some(k) = key {
        if !k.shown.is_empty() {
            cmd.extend(["--ae".into(), format!("{}={}", k.name, k.shown)]);
        }
        a.agent_env.push((k.name, k.value));
    }
    eprintln!("\n  {}\n  {}\n", style("Same run without the questions:").dim(), style(cmd.join(" ")).cyan());
    if !Confirm::with_theme(&t).with_prompt("Start").default(true).interact()? {
        bail!("aborted");
    }
    eprintln!();
    Ok(())
}

/// The task source, from the default registry, a local folder or another registry, with its task names.
async fn pick_source(t: &ColorfulTheme) -> Result<(Source, Vec<String>)> {
    let default_registry = registry::default_registry();
    let sources = [
        format!("{:<26}{}", "Default datasets", style(default_registry.trim_start_matches(oci::REGISTRY_SCHEME)).dim()),
        format!("{:<26}{}", "Tasks in a local folder", style("a task, or a folder of tasks").dim()),
        format!("{:<26}{}", "Another registry", style("an OCI registry or layout, or a registry.json (URL or path)").dim()),
    ];
    Ok(match Select::with_theme(t).with_prompt("What to run").items(&sources).default(0).interact()? {
        0 => {
            let (dataset, tasks) = pick_oci(t, &default_registry).await?;
            (Source::Dataset { registry: Some(("--registry", default_registry)), dataset }, tasks)
        }
        1 => {
            let def = if Path::new("examples/tasks").is_dir() { "examples/tasks" } else { "." };
            let p: String = Input::with_theme(t).with_prompt("Folder").default(def.into()).interact_text()?;
            let tasks = if Task::is_task_dir(Path::new(&p)) {
                vec![]
            } else {
                let mut v: Vec<String> = std::fs::read_dir(&p)
                    .with_context(|| format!("reading {p}"))?
                    .flatten()
                    .filter(|e| Task::is_task_dir(&e.path()))
                    .map(|e| e.file_name().to_string_lossy().into_owned())
                    .collect();
                v.sort();
                if v.is_empty() {
                    bail!("{p} has no tasks (directories with a task.toml)");
                }
                v
            };
            (Source::Path(p), tasks)
        }
        _ => {
            let typed: String = Input::with_theme(t)
                .with_prompt("Registry")
                .validate_with(|s: &String| registry_flag(s).map(|_| ()).map_err(|e| e.to_string()))
                .interact_text()?;
            let (flag, registry) = registry_flag(&typed)?;
            let (dataset, tasks) =
                if flag == "--registry" { pick_oci(t, &registry).await? } else { pick_registry_json(t, flag, &registry).await? };
            (Source::Dataset { registry: Some((flag, registry)), dataset }, tasks)
        }
    })
}

/// One of the top agents, or any other; with the model it suggests.
fn pick_agent(t: &ColorfulTheme, a: &RunArgs) -> Result<(String, Option<&'static str>)> {
    let mut labels: Vec<String> = TOP_AGENTS
        .iter()
        .map(|(n, d, _)| {
            let status = agent_status(a, n).map(|s| format!("  {}", style(s).green())).unwrap_or_default();
            format!("{n:<17}{}{status}", style(d).dim())
        })
        .collect();
    labels.push(format!("{:<17}{}", "more…", style("every other agent").dim()));
    let i = Select::with_theme(t).with_prompt("Agent").items(&labels).default(0).interact()?;
    Ok(match TOP_AGENTS.get(i) {
        Some((n, _, m)) => (n.to_string(), *m),
        None => {
            let all = agents::agent_names_by_popularity();
            let n = all[Select::with_theme(t).with_prompt("Agent").items(&all).default(0).max_length(12).interact()?];
            (n.to_string(), None)
        }
    })
}

/// All of `names`, the first few, or the ones ticked; nothing to ask for a single task (no names).
fn pick_tasks(t: &ColorfulTheme, names: Vec<String>) -> Result<Tasks> {
    if names.len() <= 1 {
        return Ok(Tasks::All);
    }
    let items = [format!("All {} tasks", names.len()), "The first few".into(), "Pick tasks…".into()];
    Ok(match Select::with_theme(t).with_prompt("Tasks").items(&items).default(0).interact()? {
        0 => Tasks::All,
        1 => {
            let max = names.len();
            let n: usize = Input::with_theme(t)
                .with_prompt("How many")
                .default(5.min(max))
                .validate_with(move |n: &usize| if (1..=max).contains(n) { Ok(()) } else { Err(format!("1 to {max}")) })
                .interact_text()?;
            Tasks::First(n)
        }
        _ => loop {
            let picked = MultiSelect::with_theme(t)
                .with_prompt(format!("Tasks {}", style("(space ticks, Enter confirms)").dim()))
                .items(&names)
                .max_length(15)
                .interact()?;
            if !picked.is_empty() {
                break Tasks::Pick(picked.into_iter().map(|i| names[i].clone()).collect());
            }
            eprintln!("  {}", style("tick at least one task").yellow());
        },
    })
}

/// Fill the answers into `a`; returns the equivalent command line: `typed`, the command as typed, with them added.
fn apply(a: &mut RunArgs, ans: Answers, mut cmd: Vec<String>) -> Vec<String> {
    match ans.source {
        Source::Path(p) => {
            cmd.extend(["-p".into(), shell_quote(&p)]);
            a.path = Some(p.into());
        }
        Source::Dataset { registry, dataset } => {
            cmd.extend(["-d".into(), dataset.clone()]);
            a.dataset = Some(dataset);
            if let Some((flag, registry)) = registry {
                cmd.extend([flag.into(), shell_quote(&registry)]);
                match flag {
                    "--registry-path" => a.registry.registry_path = Some(PathBuf::from(registry)),
                    "--registry-url" => a.registry.registry_url = Some(registry),
                    _ => a.registry.registry = Some(registry),
                }
            }
        }
    }
    match ans.tasks {
        None | Some(Tasks::All) => {}
        Some(Tasks::First(n)) => {
            cmd.extend(["-l".into(), n.to_string()]);
            a.n_tasks = Some(n);
        }
        Some(Tasks::Pick(names)) => {
            for n in &names {
                cmd.extend(["-i".into(), shell_quote(n)]);
            }
            a.include = names;
        }
    }
    if let Some(agent) = ans.agent {
        cmd.extend(["-a".into(), agent.clone()]);
        a.agent = Some(agent);
    }
    if let Some(m) = ans.model {
        cmd.extend(["-m".into(), shell_quote(&m)]);
        a.models = vec![m];
    }
    if let Some(local) = ans.local {
        for e in local.env {
            cmd.extend(["--ae".into(), format!("{}={}", e.name, e.shown)]);
            a.agent_env.push((e.name, e.value));
        }
        for (k, v) in local.kwargs {
            if !a.agent_kwargs.iter().any(|(set, _)| set == k) {
                cmd.extend(["--ak".into(), format!("{k}={v}")]);
                a.agent_kwargs.push((k.to_string(), v.to_string()));
            }
        }
        if a.model_served_by.is_none()
            && let Some(by) = local.served_by
        {
            cmd.extend(["--model-served-by".into(), by.clone()]);
            a.model_served_by = Some(by);
        }
    }
    cmd
}

/// A provider from [`PROVIDERS`] (marked when its key is set), then one of its models; "other…" and "custom…" are
/// typed. "self-hosted" asks for an OpenAI-compatible server instead and returns the env that points `agent` at it.
async fn pick_model(t: &ColorfulTheme, agent: &str, suggested: Option<&str>) -> Result<(String, Option<Local>)> {
    let (sp, sm) = suggested.and_then(|m| m.split_once('/')).unzip();
    let mut labels: Vec<String> = PROVIDERS
        .iter()
        .map(|(p, _)| {
            let envs = agents::model_connection::provider(p).map_or(&[][..], |a| a.api_key_envs);
            match envs.iter().find(|n| std::env::var(n).is_ok_and(|v| !v.is_empty())) {
                Some(n) => format!("{p:<12}{}", style(format!("{n} set")).green()),
                None => p.to_string(),
            }
        })
        .collect();
    // Not for an agent that reaches only its maker's service (gemini-cli, cursor-cli…).
    let server = agents::model_server::server_setup(agent);
    let offer_self_hosted = server.is_some();
    if offer_self_hosted {
        labels.push(format!("{:<12}{}", "self-hosted", style("llama.cpp, vLLM, LM Studio, MLX… (OpenAI-compatible URL)").dim()));
    }
    labels.push(format!("{:<12}{}", "other…", style("type provider/name").dim()));
    let def = PROVIDERS.iter().position(|(p, _)| Some(*p) == sp).unwrap_or(0);
    let i = Select::with_theme(t).with_prompt("Provider").items(&labels).default(def).interact()?;
    let Some((p, models)) = PROVIDERS.get(i) else {
        if let Some(setup) = server.filter(|_| i == PROVIDERS.len()) {
            let (m, local) = pick_self_hosted(t, setup).await?;
            return Ok((m, Some(local)));
        }
        return Ok((Input::with_theme(t).with_prompt("Model (provider/name)").interact_text()?, None));
    };
    let mut items: Vec<&str> = models.to_vec();
    items.push("custom…");
    let i = if models.is_empty() {
        models.len()
    } else {
        let def = models.iter().position(|m| Some(*m) == sm).unwrap_or(0);
        Select::with_theme(t).with_prompt("Model").items(&items).default(def).interact()?
    };
    let name = match models.get(i) {
        Some(m) => m.to_string(),
        None => Input::<String>::with_theme(t).with_prompt(format!("Model ({p}/…)")).interact_text()?,
    };
    Ok((format!("{p}/{name}"), None))
}

/// The server root of a model server URL as typed (`host:port`, with or without scheme or `/v1`).
pub(crate) fn server_root(typed: &str) -> String {
    let u = typed.trim().trim_end_matches('/');
    let u = u.strip_suffix("/v1").unwrap_or(u);
    if u.contains("://") { u.to_string() } else { format!("http://{u}") }
}

/// `root` as the agent's container reaches it: this machine's loopback becomes `host.docker.internal`.
pub(crate) fn from_container(root: &str) -> String {
    let (scheme, rest) = root.split_once("://").unwrap_or(("http", root));
    let (authority, path) = rest.find('/').map_or((rest, ""), |i| rest.split_at(i));
    let host_end = if authority.starts_with('[') {
        authority.find(']').map_or(authority.len(), |i| i + 1)
    } else {
        authority.find(':').unwrap_or(authority.len())
    };
    let (host, port) = authority.split_at(host_end);
    let host = if matches!(host, "localhost" | "127.0.0.1" | "0.0.0.0" | "[::1]") { "host.docker.internal" } else { host };
    format!("{scheme}://{host}{port}{path}")
}

/// The model ids `GET {root}/v1/models` lists, with the response's `Server` header; None when the server refuses
/// `key` (or wants one).
pub(crate) async fn server_models(root: &str, key: Option<&str>) -> Result<Option<(Vec<String>, Option<String>)>> {
    let _ = rustls::crypto::ring::default_provider().install_default();
    let client = reqwest::Client::builder().timeout(std::time::Duration::from_secs(5)).build()?;
    let mut req = client.get(format!("{root}/v1/models"));
    if let Some(k) = key {
        req = req.bearer_auth(k);
    }
    let resp = req.send().await?;
    if resp.status() == reqwest::StatusCode::UNAUTHORIZED {
        return Ok(None);
    }
    let resp = resp.error_for_status()?;
    let server = resp.headers().get(reqwest::header::SERVER).and_then(|v| v.to_str().ok()).map(String::from);
    let body: serde_json::Value = serde_json::from_slice(&resp.bytes().await?)?;
    let ids = body["data"].as_array().into_iter().flatten().filter_map(|m| m["id"].as_str().map(String::from)).collect();
    Ok(Some((ids, server)))
}

/// Whether `s` is a valid `--model-served-by` label: 1-64 letters, digits and `. _ - : +`.
fn served_by_ok(s: &str) -> bool {
    (1..=64).contains(&s.len()) && s.chars().all(|c| c.is_ascii_alphanumeric() || "._-:+".contains(c))
}

/// A `--model-served-by` guess from a `Server` header (`llama.cpp`, `uvicorn`, `TensorFold/1.2` → `tensorfold`).
pub(crate) fn served_by_guess(server: &str) -> Option<String> {
    let name = server.split(['/', ' ']).next()?.to_lowercase();
    served_by_ok(&name).then_some(name)
}

/// A self-hosted server's URL and model, and what served it; the model, env and options that point the agent at it,
/// as `setup` says.
async fn pick_self_hosted(t: &ColorfulTheme, setup: ServerSetup) -> Result<(String, Local)> {
    let typed: String = Input::with_theme(t).with_prompt("Server URL").default("http://localhost:8080".into()).interact_text()?;
    let root = server_root(&typed);
    let from_env = std::env::var(SELF_HOSTED_KEY_ENV).ok().filter(|k| !k.is_empty());
    // Where the key came from decides how the printed command carries it.
    let (mut key, mut typed_key) = (from_env, false);
    let (ids, server) = loop {
        match busy("asking it for its models", server_models(&root, key.as_deref())).await {
            Ok(Some(found)) => break found,
            Ok(None) => {
                let why = if key.is_some() { "the server refused that API key" } else { "the server wants an API key" };
                eprintln!("  {}", style(why).yellow());
                key = Some(Password::with_theme(t).with_prompt("API key").interact()?);
                typed_key = true;
            }
            Err(e) => {
                eprintln!("  {}", style(format!("could not list {root}/v1/models: {e:#}")).yellow());
                break (vec![], None);
            }
        }
    };
    let id = match ids.as_slice() {
        [id] => {
            eprintln!("  {} {}", style("serving").dim(), style(id).cyan());
            id.clone()
        }
        [] => Input::with_theme(t).with_prompt("Model name").interact_text()?,
        _ => ids[Select::with_theme(t).with_prompt("Model").items(&ids).default(0).max_length(12).interact()?].clone(),
    };
    let inside = if setup.from_host { root.clone() } else { from_container(&root) };
    if inside != root {
        eprintln!("  {}", style(format!("the agent's container reaches it at {inside}")).dim());
        if cfg!(target_os = "linux") {
            eprintln!(
                "  {}",
                style("on Linux, bind the server to 0.0.0.0 and use this machine's IP if host.docker.internal doesn't resolve").dim()
            );
        }
    }
    let (base_name, key_name) = (setup.base_url_env, setup.api_key_env);
    let base = if setup.v1 { format!("{inside}/v1") } else { inside };
    let key = match key {
        Some(k) => {
            if typed_key {
                eprintln!("  {}", style(format!("to skip the key question next time: export {SELF_HOSTED_KEY_ENV}=...")).dim());
            }
            // Never print the key itself.
            EnvAnswer { name: key_name.into(), value: k, shown: format!("\"${SELF_HOSTED_KEY_ENV}\"") }
        }
        // Agents want some key even when the server checks none.
        None => EnvAnswer { name: key_name.into(), value: "no-key".into(), shown: "no-key".into() },
    };
    let env = vec![EnvAnswer { name: base_name.into(), shown: shell_quote(&base), value: base }, key];
    let by: String = Input::with_theme(t)
        .with_prompt(format!("Served by {}", style("(recorded with each trial, e.g. llama.cpp, vllm; blank to skip)").dim()))
        .default(server.as_deref().and_then(served_by_guess).unwrap_or_default())
        .allow_empty(true)
        .validate_with(
            |s: &String| {
                if s.trim().is_empty() || served_by_ok(s.trim()) { Ok(()) } else { Err("1-64 letters, digits and . _ - : +") }
            },
        )
        .interact_text()?;
    let served_by = Some(by.trim().to_string()).filter(|b| !b.is_empty());
    Ok((setup.model_name(&id), Local { env, kwargs: setup.kwargs, served_by }))
}

fn shell_quote(s: &str) -> String {
    if !s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric() || "-_./@:=".contains(c)) {
        s.to_string()
    } else {
        format!("'{}'", s.replace('\'', r"'\''"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::registry::DEFAULT_REGISTRY;
    use clap::Parser;

    #[test]
    fn suggested_models_are_listed_and_providers_known() {
        for (agent, _, m) in TOP_AGENTS {
            if let Some((p, name)) = m.and_then(|m| m.split_once('/')) {
                assert!(PROVIDERS.iter().any(|(q, ms)| *q == p && ms.contains(&name)), "{agent}: {p}/{name} not in PROVIDERS");
            }
        }
        for (p, _) in PROVIDERS {
            assert!(agents::model_connection::provider(p).is_some(), "{p} has no model_connection entry");
        }
    }

    #[test]
    fn a_missing_key_offers_what_the_agent_can_use() {
        use KeyChoice::*;
        assert_eq!(key_choices("codex", true, true), [CodexLogin, ApiKey, SelfHosted, OtherAgent, Oracle]);
        assert_eq!(key_choices("claude-code", true, true), [ApiKey, ClaudePlan, SelfHosted, OtherAgent, Oracle]);
        // What the command line chose is not asked again.
        assert_eq!(key_choices("claude-code", false, false), [ApiKey, ClaudePlan]);
        assert_eq!(key_choices("gemini-cli", false, true), [ApiKey]);
        assert_eq!(key_choices("opencode", false, false), [ApiKey, Without]);

        assert_eq!(key_names("codex", None)[0], "OPENAI_API_KEY");
        assert_eq!(key_names("opencode", Some("deepseek/deepseek-v4-pro")), ["DEEPSEEK_API_KEY"]);
        for (agent, model) in [("oracle", None), ("opencode", Some("ollama/qwen3")), ("opencode", Some("no-such-provider/x"))] {
            assert!(key_names(agent, model).is_empty(), "{agent} {model:?}");
        }

        let mut a = run_args();
        assert_eq!(key_set(&a, &["HBENCH_T_UNSET_KEY"]), None);
        a.agent_env.push(("HBENCH_T_UNSET_KEY".into(), "k".into()));
        assert_eq!(key_set(&a, &["OTHER_T_KEY", "HBENCH_T_UNSET_KEY"]), Some("HBENCH_T_UNSET_KEY"));
    }

    #[test]
    fn key_pages_match_the_web_form() {
        let web = include_str!("../viewer/src/pages/run/credentials.ts");
        for (name, url) in KEY_PAGES {
            assert!(web.lines().any(|l| l.trim().starts_with(&format!("{name}:")) && l.contains(&format!("\"{url}\""))), "{name}: {url}");
        }
        assert!(credential_hint("claude-code").unwrap().contains("claude setup-token"));
        assert!(credential_hint("codex").unwrap().contains("CODEX_FORCE_AUTH_JSON=1"));
        assert_eq!(credential_hint("opencode"), None);
    }

    #[test]
    fn a_typed_registry_goes_to_the_flag_its_kind_takes() {
        let dir = std::env::temp_dir().join(format!("hbench-wizard-{}", uuid::Uuid::new_v4().simple()));
        let layouts = dir.join("layouts");
        std::fs::create_dir_all(layouts.join("hello")).unwrap();
        std::fs::write(layouts.join("hello/oci-layout"), r#"{"imageLayoutVersion":"1.0.0"}"#).unwrap();
        let tasks = dir.join("tasks");
        std::fs::create_dir_all(&tasks).unwrap();
        let registry_json = dir.join("registry.json");
        std::fs::write(&registry_json, "[]").unwrap();
        let text = |p: &Path| p.display().to_string();

        let cases = [
            ("oci://ghcr.io/node-q/hbench-datasets", ("--registry", "oci://ghcr.io/node-q/hbench-datasets".to_string())),
            ("  ghcr.io/node-q/hbench-datasets ", ("--registry", "oci://ghcr.io/node-q/hbench-datasets".into())),
            ("localhost:5000/team", ("--registry", "oci://localhost:5000/team".into())),
            ("https://example.com/registry.json", ("--registry-url", "https://example.com/registry.json".into())),
            (&text(&registry_json), ("--registry-path", text(&registry_json))),
            (&text(&layouts), ("--registry", format!("oci-layout:{}", text(&layouts)))),
        ];
        for (typed, expected) in cases {
            assert_eq!(registry_flag(typed).unwrap(), expected, "{typed}");
        }
        let layout_spec = format!("oci-layout:{}", text(&layouts));
        assert_eq!(registry_flag(&layout_spec).unwrap(), ("--registry", layout_spec.clone()));

        for typed in [text(&tasks), text(&layouts.join("hello")), "no-such-registry".into(), "oci://".into(), "./missing.json".into()] {
            assert!(registry_flag(&typed).is_err(), "{typed} should be refused");
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn self_hosted_urls() {
        assert_eq!(server_root("localhost:8080"), "http://localhost:8080");
        assert_eq!(server_root(" http://10.0.0.5:8080/v1/ "), "http://10.0.0.5:8080");
        assert_eq!(from_container("http://localhost:8080"), "http://host.docker.internal:8080");
        assert_eq!(from_container("http://127.0.0.1:8080/llm"), "http://host.docker.internal:8080/llm");
        assert_eq!(from_container("http://[::1]:8080"), "http://host.docker.internal:8080");
        assert_eq!(from_container("https://gpu.lan:8443"), "https://gpu.lan:8443");
        assert_eq!(served_by_guess("llama.cpp").as_deref(), Some("llama.cpp"));
        assert_eq!(served_by_guess("TensorFold/1.2.2 (darwin)").as_deref(), Some("tensorfold"));
        assert_eq!(served_by_guess("naïve"), None);
    }

    #[test]
    fn a_self_hosted_answer_sets_agent_env_and_served_by() {
        let mut a = run_args();
        let env = vec![
            EnvAnswer { name: "OPENAI_BASE_URL".into(), value: "http://h:8080/v1".into(), shown: "http://h:8080/v1".into() },
            EnvAnswer { name: "OPENAI_API_KEY".into(), value: "sekrit".into(), shown: "\"$SELF_HOSTED_API_KEY\"".into() },
        ];
        let ans = Answers {
            source: Source::Path("t".into()),
            tasks: None,
            agent: Some("codex".into()),
            model: Some("openai/qwen".into()),
            local: Some(Local { env, kwargs: &[("llm_type", "openai")], served_by: Some("llama.cpp".into()) }),
        };
        assert_eq!(
            apply(&mut a, ans, typed(&["hbench", "run"])).join(" "),
            "hbench run -p t -a codex -m openai/qwen --ae OPENAI_BASE_URL=http://h:8080/v1 --ae OPENAI_API_KEY=\"$SELF_HOSTED_API_KEY\" --ak llm_type=openai --model-served-by llama.cpp"
        );
        assert_eq!(a.agent_env[1], ("OPENAI_API_KEY".to_string(), "sekrit".to_string()));
        assert_eq!(a.agent_kwargs, [("llm_type".to_string(), "openai".to_string())]);
        assert_eq!(a.model_served_by.as_deref(), Some("llama.cpp"));
    }

    fn run_args() -> Box<RunArgs> {
        let crate::Cmd::Run(a) = crate::Cli::parse_from(["hbench", "run"]).cmd else { panic!() };
        a
    }

    fn typed(words: &[&str]) -> Vec<String> {
        words.iter().map(|w| w.to_string()).collect()
    }

    #[test]
    fn answers_fill_the_run_args() {
        let mut a = run_args();
        let ans = Answers {
            source: Source::Dataset { registry: Some(("--registry", DEFAULT_REGISTRY.into())), dataset: "terminal-bench@2.0.1".into() },
            tasks: Some(Tasks::First(3)),
            agent: Some("codex".into()),
            model: Some("openai/gpt-5".into()),
            local: None,
        };
        let cmd = apply(&mut a, ans, typed(&["hbench", "run"])).join(" ");
        assert_eq!(cmd, "hbench run -d terminal-bench@2.0.1 --registry oci://ghcr.io/node-q/hbench-datasets -l 3 -a codex -m openai/gpt-5");
        assert_eq!((a.dataset.as_deref(), a.registry.registry.as_deref()), (Some("terminal-bench@2.0.1"), Some(DEFAULT_REGISTRY)));
        assert_eq!((a.agent.as_deref(), a.models.as_slice(), a.n_tasks), (Some("codex"), &["openai/gpt-5".to_string()][..], Some(3)));

        let mut a = run_args();
        let ans = Answers {
            source: Source::Dataset { registry: Some(("--registry-url", "https://x/registry.json".into())), dataset: "tb@2.0".into() },
            tasks: Some(Tasks::Pick(vec!["fix-git".into(), "a b".into()])),
            agent: Some("oracle".into()),
            model: None,
            local: None,
        };
        assert_eq!(
            apply(&mut a, ans, typed(&["hbench", "run"])).join(" "),
            "hbench run -d tb@2.0 --registry-url https://x/registry.json -i fix-git -i 'a b' -a oracle"
        );
        assert_eq!((a.registry.registry_url.as_deref(), a.include.len(), a.n_tasks), (Some("https://x/registry.json"), 2, None));

        let mut a = run_args();
        let ans = Answers {
            source: Source::Path("my tasks".into()),
            tasks: Some(Tasks::All),
            agent: Some("oracle".into()),
            model: None,
            local: None,
        };
        assert_eq!(apply(&mut a, ans, typed(&["hbench", "run"])).join(" "), "hbench run -p 'my tasks' -a oracle");
        assert_eq!(a.path, Some(PathBuf::from("my tasks")));
    }

    #[test]
    fn flags_on_the_command_line_are_kept_and_shown() {
        let words = ["hbench", "run", "-n", "4", "--registry", "oci://r.example/ns", "-a", "claude-code", "-m", "anthropic/x", "-l", "2"];
        let crate::Cmd::Run(mut a) = crate::Cli::parse_from(words).cmd else { panic!() };
        let ans = Answers {
            source: Source::Dataset { registry: None, dataset: "tb@2.0".into() },
            tasks: None,
            agent: None,
            model: None,
            local: None,
        };
        assert_eq!(
            apply(&mut a, ans, typed(&words)).join(" "),
            "hbench run -n 4 --registry oci://r.example/ns -a claude-code -m anthropic/x -l 2 -d tb@2.0"
        );
        assert_eq!((a.dataset.as_deref(), a.registry.registry.as_deref()), (Some("tb@2.0"), Some("oci://r.example/ns")));
        assert_eq!((a.agent.as_deref(), a.models.as_slice(), a.n_tasks), (Some("claude-code"), &["anthropic/x".to_string()][..], Some(2)));
    }
}
