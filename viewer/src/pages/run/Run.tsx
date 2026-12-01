// /run — pick a domain, a dataset from its catalog, then the agent; launch `hbench run` and follow the launch
// until the job page has data. The step is in the URL: ?domain=<id> lists a domain's datasets, ?step= names
// another, and a bare /run goes to the agent step once the draft has something to run.
import { Fragment, useCallback, useEffect, useMemo, useState } from "react";
import { Link, useNavigate, useSearchParams } from "react-router";
import "./run.css";
import * as Icon from "../../ui/icons";
import { CodeView } from "../../ui/content";
import { Empty, ErrorBox, Loading, PageHead, Spinner } from "../../ui/kit";
import { useToast } from "../../ui/overlay";
import { ApiError, enc, send, useApi } from "../../lib/api";
import { ago } from "../../lib/fmt";
import { useDebounced, useStored } from "../../lib/state";
import type { Catalog, CatalogDataset, KwargSpec, Obj, RunOptions, RunStatus } from "../../lib/types";
import { useCommands, useTitle, type Command } from "../../shell";
import { Area, Check, Choice, KvRows, KwargField, Num, Section, Select, ShowAllErrors, Text } from "./fields";
import { ModelPicker } from "./ModelPicker";
import { RetryPicker } from "./RetryPicker";
import { cleanupOf, envKeyError, gitUrlError, hostsError, httpUrlError, jobNameError, otherEnvKwargs, takesModel, withCleanup, type Cleanup } from "./pick";
import { CUSTOM, DatasetCatalog, DomainGrid, domainHref, useCatalog } from "./catalog";
import { useDetails } from "./details";
import { draftErrors, emptyDraft, fromConfig, hasSource, jsonError, newAgent, numError, sourceError, sourceLabel, takesServer, toConfig, versionError, type AgentDraft, type Draft, type Source } from "./form";
import { NEW_SERVER, ServerPanel } from "./server";
import { openedNotice, pickFromLink, resolve, settle, useRunRequest } from "../../desktop/run-link";

type History = { job_name: string; config: Obj }[];
type Step = "domain" | "dataset" | "configure";
const CONFIGURE = "/run?step=configure";

/** The catalog's entry for the dataset the draft runs, unless the draft names it by hand or in another registry. */
function catalogEntry(d: Draft, catalog: Catalog | undefined): CatalogDataset | undefined {
  const ds = d.dataset;
  if (d.source !== "dataset" || ds.manual || ds.registry_url.trim() || ds.registry_path.trim()) return undefined;
  return catalog?.datasets.find((x) => x.name === ds.name.trim());
}

export default function Run() {
  useTitle("New run");
  const navigate = useNavigate();
  const [params] = useSearchParams();
  const options = useApi<RunOptions>("/api/run/options");
  const catalog = useCatalog();
  const history = useApi<History>("/api/run/history?limit=20");
  const models = useApi<{ models: string[] }>("/api/run/models");
  const [draft, setDraft] = useStored<Draft>("run:draft", emptyDraft());
  const [launched, setLaunched] = useState<string | null>(null);
  const [submitError, setSubmitError] = useState<ApiError | Error | null>(null);
  const [submitted, setSubmitted] = useState(false);
  const [busy, setBusy] = useState(false);
  const toast = useToast();

  const specs = useMemo(() => options.data?.agent_kwargs ?? {}, [options.data]);
  const up = useCallback(
    (fn: (d: Draft) => void) => {
      const next = structuredClone(draft);
      fn(next);
      setDraft(next);
    },
    [draft, setDraft],
  );
  const load = useCallback(
    (cfg: Obj, name: string) => {
      setDraft(fromConfig(cfg, specs));
      setSubmitted(false);
      setSubmitError(null);
      navigate(CONFIGURE);
      toast({ text: `Loaded the settings of ${name}.` });
    },
    [setDraft, specs, toast, navigate],
  );

  const entry = catalogEntry(draft, catalog.data);
  const details = useDetails();
  // The picked dataset's details load if its domain's list didn't load them.
  useEffect(() => void (entry && details.load([entry])), [entry, details]);
  // A picked dataset always runs a version the registry has.
  useEffect(() => {
    if (entry && !draft.dataset.version.trim()) up((d) => void (d.dataset.version = entry.version));
  }, [entry, draft.dataset.version, up]);

  // A run link from the Marketplace (desktop app): pick its test set once the catalogue is here, show it in its
  // domain's list, and say where it came from. Nothing starts: the user still presses Run.
  const request = useRunRequest();
  const [notice, setNotice] = useState<{ ok: boolean; text: string } | null>(null);
  const [reveal, setReveal] = useState<string | null>(null);
  useEffect(() => {
    if (!request) return;
    // Each way out shows its outcome first, then settles: only then is the app told the link was taken.
    if ("error" in request) {
      setNotice({ ok: false, text: request.error });
      return settle();
    }
    if (!catalog.data) {
      if (!catalog.error) return;
      setNotice({ ok: false, text: `The catalogue didn't load, so ${request.dataset} wasn't picked. Open the link again.` });
      return settle();
    }
    const r = resolve(catalog.data, request.dataset, request.version);
    if ("error" in r) {
      setNotice({ ok: false, text: r.error });
      return settle();
    }
    setDraft(pickFromLink(draft, r.entry, r.version, entry));
    setSubmitted(false);
    setSubmitError(null);
    setNotice({ ok: true, text: openedNotice(r.entry, r.version) });
    setReveal(r.entry.name);
    navigate(domainHref(r.entry.domain));
    settle();
  }, [request, catalog.data, catalog.error, draft, entry, setDraft, navigate]);
  // Once its card is drawn, bring the picked set into view and give it focus.
  useEffect(() => {
    if (!reveal) return;
    const card = document.querySelector<HTMLElement>(`[data-dataset="${CSS.escape(reveal)}"]`);
    if (!card) return;
    setReveal(null);
    card.scrollIntoView({ block: "center" });
    card.focus({ preventScroll: true });
  });

  const domainParam = params.get("domain");
  const stepParam = params.get("step");
  const step: Step = domainParam ? "dataset" : stepParam === "configure" ? "configure" : stepParam === "domain" ? "domain" : hasSource(draft) ? "configure" : "domain";
  // Where the draft's source sits in the catalog, for the way back from the agent step.
  const draftDomain = draft.source !== "dataset" || draft.dataset.manual || (hasSource(draft) && catalog.data && !entry) ? CUSTOM : entry?.domain;
  const domainId = domainParam ?? draftDomain;

  const pick = (d: CatalogDataset) => {
    up((x) => {
      // Task filters and download settings belong to the dataset they were set for.
      if (catalogEntry(x, catalog.data)?.name !== d.name) x.dataset = { ...emptyDraft().dataset, name: d.name, version: d.version };
      x.source = "dataset";
    });
    setSubmitted(false);
    setNotice(null);
    navigate(CONFIGURE);
  };
  const pickCustom = (source: Source) => {
    up((x) => {
      if (source === "dataset") {
        // A dataset already named by hand stays; one picked from the catalog makes way for a name.
        if (x.source !== "dataset" || catalogEntry(x, catalog.data)) x.dataset = emptyDraft().dataset;
        x.dataset.manual = true;
      }
      x.source = source;
    });
    setSubmitted(false);
    setNotice(null);
    navigate(CONFIGURE);
  };

  const commands: Command[] = useMemo(() => {
    const last = history.data?.[0];
    return last ? [{ id: "run:last", label: `Load last run (${last.job_name})`, group: "This page", run: () => load(last.config, last.job_name) }] : [];
  }, [history.data, load]);
  useCommands(commands);

  const config = useMemo(() => toConfig(draft, specs), [draft, specs]);
  const errors = draftErrors(draft, specs);
  if (draft.env.type !== "docker") errors.push("hbench runs docker environments only.");

  const start = async () => {
    setSubmitted(true);
    setSubmitError(null);
    if (errors.length) return;
    setBusy(true);
    try {
      const r = await send<{ job_name: string }>("POST", "/api/run", config);
      setLaunched(r.job_name);
      history.reload();
    } catch (e) {
      setSubmitError(e as Error);
    } finally {
      setBusy(false);
    }
  };

  // Server errors that belong to one field are shown there too.
  const serverMsg = submitError?.message ?? "";
  const jobNameServerError = /already exists/.test(serverMsg) ? serverMsg : undefined;
  const sourceServerError = /dataset, a task, or a local path/.test(serverMsg) ? serverMsg : undefined;

  const opts = options.data;
  const head = (
    <>
      <PageHead
        crumbs={[{ to: "/", label: "Jobs" }]}
        title="New run"
        meta={
          opts && (
            <span>
              Writes to <span className="mono">{opts.jobs_dir}</span>
            </span>
          )
        }
      />
      <Steps step={step} domainId={domainId} ready={hasSource(draft)} />
      {notice && (
        <div className={`run-linknote${notice.ok ? "" : " run-linknote--bad"}`} role={notice.ok ? "status" : "alert"}>
          {notice.ok ? <Icon.Check size={14} /> : <Icon.Alert size={14} />}
          <span className="trunc">{notice.text}</span>
          <button type="button" className="btn btn--sm btn--ghost" aria-label="Dismiss" onClick={() => setNotice(null)}>
            <Icon.Close size={12} />
          </button>
        </div>
      )}
      {launched && <LaunchPanel job={launched} onDismiss={() => setLaunched(null)} />}
    </>
  );

  if (step === "domain") {
    return (
      <div className="page">
        {head}
        <div className="run-pick">
          <div className="run-pick__intro">
            <h2>What do you want to benchmark?</h2>
            <p className="muted">Pick a domain to see its datasets, then choose the agent to run them.</p>
          </div>
          <DomainGrid catalog={catalog} />
        </div>
      </div>
    );
  }
  if (step === "dataset") {
    return (
      <div className="page">
        {head}
        <DatasetCatalog
          catalog={catalog}
          domainId={domainId ?? CUSTOM}
          picked={entry?.name}
          custom={hasSource(draft) && draftDomain === CUSTOM ? draft.source : undefined}
          onPick={pick}
          onCustom={pickCustom}
        />
      </div>
    );
  }
  if (options.error) return <div className="page">{head}<ErrorBox error={options.error} title="Couldn't load the run options" onRetry={options.reload} /></div>;
  if (!opts) return <div className="page">{head}<Loading label="Loading agents and environments…" /></div>;

  return (
    <div className="page">
      {head}
      {submitError && (
        <div style={{ marginBottom: "var(--space-md)" }}>
          <ErrorBox error={submitError} title="The run didn't start" />
        </div>
      )}
      {submitted && errors.length > 0 && (
        <div className="error-box" role="alert" style={{ marginBottom: "var(--space-md)" }}>
          <strong>Fix {errors.length === 1 ? "this" : `these ${errors.length}`} before starting</strong>
          <ul className="run-errlist">
            {[...new Set(errors)].map((e) => (
              <li key={e}>{e}</li>
            ))}
          </ul>
        </div>
      )}
      <ShowAllErrors.Provider value={submitted}>
        <div className="run-grid">
          <form
            className="run-form"
            onSubmit={(e) => {
              e.preventDefault();
              start();
            }}
            noValidate
          >
            <SourceSection draft={draft} up={up} entry={entry} changeTo={draftDomain ? domainHref(draftDomain) : "/run?step=domain"} serverError={sourceServerError} />
            <section className="run-block" aria-labelledby="run-agents">
              <div className="run-block__head">
                <h2 id="run-agents">Agent</h2>
                <span className="muted run-block__note">Each agent runs every task.</span>
              </div>
              {draft.agents.map((a, i) => (
                <AgentCard
                  key={i}
                  index={i}
                  agent={a}
                  agents={opts.agents}
                  opts={opts}
                  suggestions={models.data?.models}
                  specs={specs[a.name] ?? []}
                  removable={draft.agents.length > 1}
                  onChange={(next) => up((d) => void (d.agents[i] = next))}
                  onRemove={() => up((d) => void d.agents.splice(i, 1))}
                />
              ))}
              <div>
                <button type="button" className="btn btn--sm" onClick={() => up((d) => void d.agents.push(newAgent(d.agents[d.agents.length - 1]?.name ?? "oracle")))}>
                  <Icon.Plus size={12} /> Add agent
                </button>
              </div>
            </section>
            <EnvSection draft={draft} up={up} opts={opts} />
            <JobSection draft={draft} up={up} opts={opts} jobNameServerError={jobNameServerError} />
            <div className="run-submit">
              <button
                type="button"
                className="btn btn--ghost"
                onClick={() => {
                  setDraft(emptyDraft());
                  setSubmitted(false);
                  setSubmitError(null);
                  navigate("/run?step=domain");
                }}
              >
                Start over
              </button>
              <span className="toolbar__spacer" />
              {submitted && errors.length > 0 ? <span className="run-submit__msg">{errors.length} to fix</span> : <RunSize draft={draft} entry={entry} />}
              <button type="submit" className="btn btn--primary" disabled={busy} data-state={busy ? "loading" : undefined}>
                {busy ? <Spinner label="Starting" /> : <Icon.Play size={13} />}
                {busy ? "Starting…" : "Start run"}
              </button>
            </div>
          </form>
          <aside className="run-aside">
            <Preview config={config} />
            <HistoryList history={history.data} error={history.error} onLoad={load} />
          </aside>
        </div>
      </ShowAllErrors.Provider>
    </div>
  );
}

type Up = (fn: (d: Draft) => void) => void;

// ---------------------------------------------------------------- task source

function SourceSection({ draft, up, entry, changeTo, serverError }: { draft: Draft; up: Up; entry?: CatalogDataset; changeTo: string; serverError?: string }) {
  const ds = draft.dataset;
  const [pickMsg, setPickMsg] = useState<string>();
  const [picking, setPicking] = useState(false);
  const browse = async () => {
    setPicking(true);
    setPickMsg(undefined);
    try {
      const r = await send<{ path: string | null }>("POST", "/api/run/pick-directory");
      if (r.path) up((d) => void (d.path = r.path!));
    } catch (e) {
      setPickMsg(`${(e as Error).message} Type the path instead.`);
    } finally {
      setPicking(false);
    }
  };
  const err = serverError ?? sourceError(draft);
  const details = useDetails();
  const info = entry && details.state(entry);
  const nTasks = info?.status === "ready" ? info.details.n_tasks : undefined;
  const filters = [ds.task_names.trim() && `only ${ds.task_names.trim()}`, ds.exclude_task_names.trim() && `not ${ds.exclude_task_names.trim()}`, ds.n_tasks.trim() && `first ${ds.n_tasks.trim()}`].filter(Boolean).join(" · ");
  const download = [ds.registry_url, ds.registry_path, ds.download_dir, ds.overwrite && "re-download"].filter(Boolean).join(" · ");
  return (
    <section className="run-block" aria-labelledby="run-source">
      <div className="run-block__head">
        <h2 id="run-source">{draft.source === "dataset" ? "Dataset" : draft.source === "path" ? "Local folder" : "Git task"}</h2>
        <Link to={changeTo} className="btn btn--sm">
          Change
        </Link>
      </div>
      {draft.source === "dataset" && (
        <>
          {entry ? (
            <DatasetSummary entry={entry} version={ds.version} onVersion={(v) => up((d) => void (d.dataset.version = v))} />
          ) : (
            <div className="run-row run-row--name">
              <Text label="Dataset" required value={ds.name} onChange={(v) => up((d) => void (d.dataset.name = v))} placeholder="terminal-bench" mono error={err} help="Its name in the registry." />
              <Text label="Version" value={ds.version} onChange={(v) => up((d) => void (d.dataset.version = v))} placeholder="2.0" mono error={versionError(draft)} help="The default registry needs one." />
            </div>
          )}
          <Section title="Tasks to run" summary={filters || (entry && nTasks !== undefined && ds.version === entry.version ? `all ${nTasks}` : "all")}>
            <div className="run-row">
              <Text label="Include tasks" value={ds.task_names} onChange={(v) => up((d) => void (d.dataset.task_names = v))} placeholder="*api*, test_*" mono help="Comma-separated names or globs." />
              <Text label="Exclude tasks" value={ds.exclude_task_names} onChange={(v) => up((d) => void (d.dataset.exclude_task_names = v))} placeholder="slow_*" mono help="Applied after include." />
              <Num label="Max tasks" value={ds.n_tasks} onChange={(v) => up((d) => void (d.dataset.n_tasks = v))} placeholder="all" error={numError(ds.n_tasks, { int: true, min: 1 })} help="Blank = every task." />
            </div>
          </Section>
          <Section title={entry ? "Download" : "Registry & download"} summary={download || (entry ? "default cache" : "default registry")}>
            {!entry && (
              <div className="run-row">
                <Text label="Registry URL" value={ds.registry_url} onChange={(v) => up((d) => void (d.dataset.registry_url = v))} placeholder="https://example.com/registry.json" mono error={httpUrlError(ds.registry_url)} help="A registry.json on the web, instead of the default registry." />
                <Text label="Registry file" value={ds.registry_path} onChange={(v) => up((d) => void (d.dataset.registry_path = v))} placeholder="/path/to/registry.json" mono help="Or a registry.json on this machine: its full path." />
              </div>
            )}
            <Text label="Download dir" value={ds.download_dir} onChange={(v) => up((d) => void (d.dataset.download_dir = v))} placeholder="~/.cache/…" mono help="Blank = the default cache." />
            <Check label="Re-download the dataset even if it's cached" checked={ds.overwrite} onChange={(v) => up((d) => void (d.dataset.overwrite = v))} />
          </Section>
        </>
      )}
      {draft.source === "path" && (
        <div className="run-row run-row--browse">
          <Text
            label="Folder"
            required
            value={draft.path}
            onChange={(v) => up((d) => void (d.path = v))}
            placeholder="/path/to/tasks or /path/to/one-task"
            mono
            error={err}
            help={pickMsg ?? "A task folder (task.toml), a folder of tasks, or task sources (task.yaml) taskbuild builds first."}
          />
          <button type="button" className="btn run-browse" onClick={browse} disabled={picking} data-state={picking ? "loading" : undefined}>
            {picking ? <Spinner label="Waiting for the folder picker" /> : <Icon.Folder size={14} />} Browse…
          </button>
        </div>
      )}
      {draft.source === "git" && (
        <>
          <Text label="Repository URL" required value={draft.git.git_url} onChange={(v) => up((d) => void (d.git.git_url = v))} placeholder="https://github.com/org/tasks.git" mono error={gitUrlError(draft.git.git_url) ?? err} />
          <div className="run-row">
            <Text label="Task folder in the repository" required value={draft.git.path} onChange={(v) => up((d) => void (d.git.path = v))} placeholder="tasks/hello-world" mono help="The folder that holds task.toml, from the repository's top." />
            <Text label="Commit" value={draft.git.git_commit_id} onChange={(v) => up((d) => void (d.git.git_commit_id = v))} placeholder="a1b2c3d" mono help="A commit hash. Blank: the latest on the default branch." />
          </div>
        </>
      )}
    </section>
  );
}

/** The dataset picked from the catalog: what it is, and which of its versions runs. */
function DatasetSummary({ entry, version, onVersion }: { entry: CatalogDataset; version: string; onVersion: (v: string) => void }) {
  const details = useDetails();
  const info = details.state(entry);
  // Newest first; a version the registry no longer lists (an old run's) stays selectable.
  const versions = [...entry.versions].reverse();
  if (version && !versions.includes(version)) versions.push(version);
  return (
    <div className="panel run-ds">
      <div className="run-ds__head">
        <Icon.Layers size={15} />
        <strong className="mono ink run-ds__name">{entry.name}</strong>
        {versions.length > 1 ? (
          <select className="select run-ds__version" aria-label="Version" value={version} onChange={(e) => onVersion(e.target.value)}>
            {versions.map((v) => (
              <option key={v} value={v}>
                {v}
              </option>
            ))}
          </select>
        ) : (
          <span className="chip">{version || entry.version}</span>
        )}
        {version === entry.version && info.status === "ready" && (
          <span className="num run-ds__tasks">
            {info.details.n_tasks} task{info.details.n_tasks === 1 ? "" : "s"}
          </span>
        )}
      </div>
      {info.status === "ready" ? (
        <>
          {info.details.description && <p className="run-ds__desc">{info.details.description}</p>}
          <p className="run-ds__meta">
            {[info.details.creator, info.details.license].filter(Boolean).join(" · ")}
            {info.details.upstream_url && (
              <a className="link" href={info.details.upstream_url} target="_blank" rel="noreferrer">
                Source <Icon.External size={11} />
              </a>
            )}
          </p>
        </>
      ) : info.status === "error" ? (
        <p className="run-ds__desc">
          The details of this set didn't load: <span className="mono">{info.message}</span>{" "}
          <button type="button" className="btn btn--sm" onClick={() => details.retry(entry)}>
            <Icon.Refresh size={12} /> Retry
          </button>
        </p>
      ) : (
        <span className="cat-skel__lines" aria-busy="true">
          <span className="cat-skel" style={{ width: "100%" }} aria-hidden="true" />
          <span className="cat-skel" style={{ width: "60%" }} aria-hidden="true" />
        </span>
      )}
    </div>
  );
}

/** Where the launcher is: domain, dataset, agent. Steps already reachable are links. */
function Steps({ step, domainId, ready }: { step: Step; domainId?: string; ready: boolean }) {
  const items: { id: Step; label: string; to?: string }[] = [
    { id: "domain", label: "Domain", to: "/run?step=domain" },
    { id: "dataset", label: "Dataset", to: domainId ? domainHref(domainId) : undefined },
    { id: "configure", label: "Agent", to: ready ? CONFIGURE : undefined },
  ];
  const at = items.findIndex((i) => i.id === step);
  return (
    <nav className="run-steps" aria-label="Steps">
      {items.map((it, i) => {
        const body = (
          <>
            <span className="run-steps__n">{i < at ? <Icon.Check size={11} /> : i + 1}</span>
            {it.label}
          </>
        );
        return (
          <Fragment key={it.id}>
            {i > 0 && <Icon.Chevron size={12} className="run-steps__sep" />}
            {it.to && i !== at ? (
              <Link to={it.to} className="run-steps__item" data-done={i < at}>
                {body}
              </Link>
            ) : (
              <span className="run-steps__item" aria-current={i === at ? "step" : undefined} aria-disabled={i !== at || undefined}>
                {body}
              </span>
            )}
          </Fragment>
        );
      })}
    </nav>
  );
}

/** How many trials the draft starts, when the catalog says how many tasks the dataset has. */
function RunSize({ draft, entry }: { draft: Draft; entry?: CatalogDataset }) {
  const ds = draft.dataset;
  const details = useDetails();
  const info = entry && details.state(entry);
  if (draft.source !== "dataset" || !entry || ds.version !== entry.version || info?.status !== "ready") return null;
  const n = info.details.n_tasks;
  const whole = (s: string, fallback: number) => (Number.isInteger(Number(s)) && Number(s) > 0 ? Number(s) : fallback);
  const tasks = Math.min(n, whole(ds.n_tasks, n));
  const runs = draft.agents.length * whole(draft.job.n_attempts, 1);
  const filtered = !!(ds.task_names.trim() || ds.exclude_task_names.trim());
  const trials = tasks * runs;
  return (
    <span className="run-submit__size num" title={`${tasks} tasks × ${draft.agents.length} agent${draft.agents.length === 1 ? "" : "s"} × ${whole(draft.job.n_attempts, 1)} attempt${whole(draft.job.n_attempts, 1) === 1 ? "" : "s"}`}>
      {filtered && "up to "}
      {trials.toLocaleString()} trial{trials === 1 ? "" : "s"}
    </span>
  );
}

// ---------------------------------------------------------------- agents

/** What the agents that are not a product do. */
const AGENT_NOTES: Record<string, string> = {
  oracle: "Runs each task's reference solution: checks the setup, needs no model.",
  nop: "Does nothing: the score of an untouched environment.",
};

function AgentCard({ index, agent, agents, opts, suggestions, specs, removable, onChange, onRemove }: { index: number; agent: AgentDraft; agents: string[]; opts: RunOptions; suggestions?: string[]; specs: KwargSpec[]; removable: boolean; onChange: (a: AgentDraft) => void; onRemove: () => void }) {
  const set = (patch: Partial<AgentDraft>) => onChange({ ...agent, ...patch });
  const nSet = Object.values(agent.kwargs).filter((v) => v.trim()).length;
  const advanced = [agent.n_concurrent && `${agent.n_concurrent} at a time`, agent.skills.trim() && "skills", agent.custom.length && `${agent.custom.length} custom options`, agent.env.length && `${agent.env.length} env vars`].filter(Boolean).join(" · ");
  const offerServer = takesServer(agent.name);
  const onServer = !!agent.server && offerServer;
  // Switching where the model comes from starts its name over: a provider/model name means nothing to a server.
  const useServer = (on: boolean) => set({ server: on ? (agent.server ?? NEW_SERVER) : null, model: "" });
  // An agent with an options schema refuses any option it doesn't declare, so custom ones are for the others.
  const offerCustom = !specs.length || agent.custom.length > 0;
  const [pickMsg, setPickMsg] = useState<string>();
  const [picking, setPicking] = useState(false);
  const addSkill = async () => {
    setPicking(true);
    setPickMsg(undefined);
    try {
      const r = await send<{ path: string | null }>("POST", "/api/run/pick-directory");
      if (r.path) set({ skills: [agent.skills.trim(), r.path].filter(Boolean).join(", ") });
    } catch (e) {
      setPickMsg(`${(e as Error).message} Type the path instead.`);
    } finally {
      setPicking(false);
    }
  };
  return (
    <div className="run-agent">
      <div className="run-row run-row--agent">
        <Select label={`Agent ${index + 1}`} value={agent.name} onChange={(name) => onChange({ ...agent, name, kwargs: {} })} options={agents} help={AGENT_NOTES[agent.name]} />
        {!takesModel(agent.name) ? (
          <div className="field run-modelsrc">
            <span className="field__label">Model</span>
            <div className="run-modelsrc__line muted">Not used: this agent needs no model.</div>
          </div>
        ) : onServer ? (
          <div className="field run-modelsrc">
            <span className="field__label">Model</span>
            <div className="run-modelsrc__line">
              <Icon.Server size={13} /> Self-hosted server
              <button type="button" className="run-linkbtn" onClick={() => useServer(false)}>
                Use a provider model
              </button>
            </div>
          </div>
        ) : (
          <ModelPicker
            key={agent.name}
            value={agent.model}
            onChange={(model) => set({ model })}
            providers={opts.providers}
            suggested={opts.suggested_models[agent.name]}
            suggestions={suggestions}
            help={
              offerServer && (
                <button type="button" className="run-linkbtn" onClick={() => useServer(true)}>
                  Use a self-hosted server instead
                </button>
              )
            }
          />
        )}
        {removable && (
          <button type="button" className="btn btn--ghost btn--icon run-agent__remove" aria-label={`Remove agent ${index + 1}`} title="Remove agent" onClick={onRemove}>
            <Icon.Trash size={14} />
          </button>
        )}
      </div>
      {onServer && <ServerPanel agent={agent} onChange={onChange} />}
      <Section title={`${agent.name} options`} summary={specs.length ? (nSet ? `${nSet} set` : `${specs.length} available`) : "none declared"} open={specs.some((s) => s.required)}>
        {specs.length ? (
          <div className="run-kwargs">
            {specs.map((s) => (
              <KwargField key={s.key} spec={s} value={agent.kwargs[s.key] ?? ""} onChange={(v) => set({ kwargs: { ...agent.kwargs, [s.key]: v } })} />
            ))}
          </div>
        ) : (
          <p className="muted run-note">This agent declares no options. Add your own under Advanced agent options.</p>
        )}
      </Section>
      <Section title="Advanced agent options" summary={advanced || undefined}>
        <div className="run-row">
          <Num label="Trials at a time (this agent)" value={agent.n_concurrent} onChange={(v) => set({ n_concurrent: v })} placeholder="the run's limit" min={1} step="1" error={numError(agent.n_concurrent, { int: true, min: 1 })} help="At most the run's trials at a time." />
          <Num label="Time limit (s)" value={agent.override_timeout_sec} onChange={(v) => set({ override_timeout_sec: v })} placeholder="the task's" min={0} step="any" error={numError(agent.override_timeout_sec, { min: 0 })} help="Replaces each task's agent time limit." />
        </div>
        <div className="run-row">
          <Num label="Install time limit (s)" value={agent.override_setup_timeout_sec} onChange={(v) => set({ override_setup_timeout_sec: v })} placeholder="default" min={0} step="any" error={numError(agent.override_setup_timeout_sec, { min: 0 })} help="How long installing the agent may take." />
          <Num label="Longest time limit (s)" value={agent.max_timeout_sec} onChange={(v) => set({ max_timeout_sec: v })} placeholder="no cap" min={0} step="any" error={numError(agent.max_timeout_sec, { min: 0 })} help="A task's time limit is cut to this." />
        </div>
        <div className="run-row run-row--browse">
          <Text label="Skills" value={agent.skills} onChange={(v) => set({ skills: v })} placeholder="/path/to/skills/review, /path/to/skills/tests" mono help="Skill folders on this machine, separated by commas. Browse adds one." />
          <button type="button" className="btn run-browse" onClick={addSkill} disabled={picking} data-state={picking ? "loading" : undefined}>
            {picking ? <Spinner label="Waiting for the folder picker" /> : <Icon.Folder size={14} />} Browse…
          </button>
        </div>
        {pickMsg && (
          <p className="field__help is-error run-note-tight" role="alert">
            {pickMsg}
          </p>
        )}
        <Text label="Extra allowed hosts" value={agent.extra_allowed_hosts} onChange={(v) => set({ extra_allowed_hosts: v })} placeholder="api.example.com, *.pypi.org" mono error={hostsError(agent.extra_allowed_hosts)} help="Hosts this agent may reach besides the task's, separated by commas." />
        {offerCustom && <KvRows label="Custom options" rows={agent.custom} onChange={(custom) => set({ custom })} keyPlaceholder="option" valuePlaceholder='value or JSON, e.g. 3 or {"a":1}' />}
        <KvRows label="Environment variables" rows={agent.env} onChange={(env) => set({ env })} valuePlaceholder="value or ${HOST_VAR}" keyError={envKeyError} help="Secrets are written to config.json as ${KEY} templates or redacted." />
      </Section>
    </div>
  );
}

// ---------------------------------------------------------------- environment

const CLEANUP: { value: Cleanup; label: string; help: string }[] = [
  { value: "remove", label: "Remove its containers, built images and volumes", help: "Frees the most disk space." },
  { value: "keep-images", label: "Remove its containers, keep the images", help: "The next run of the same task starts faster." },
  { value: "keep", label: "Stop its containers and keep them", help: "To look inside with docker afterwards; they use disk until you remove them." },
];

/** Settings hbench saves in config.yaml but doesn't act on yet (JobConfig::unread_settings in src/config.rs). */
const UNREAD = "Saved in config.yaml; hbench doesn't act on it yet.";

function EnvSection({ draft, up, opts }: { draft: Draft; up: Up; opts: RunOptions }) {
  const e = draft.env;
  const cleanup = cleanupOf(e);
  const overrides = [e.override_cpus && `${e.override_cpus} CPU`, e.override_memory_mb && `${e.override_memory_mb} MB`, e.override_gpus && `${e.override_gpus} GPU`].filter(Boolean);
  const summary = [e.type, e.force_build && "rebuild", cleanup === "keep" ? "keep containers" : cleanup === "keep-images" && "keep images", ...overrides].filter(Boolean).join(" · ");
  const policies = opts.resource_modes.length ? opts.resource_modes : ["auto"];
  const otherKwargs = otherEnvKwargs(e.kwargs);
  return (
    <Section title="Environment & resources" summary={summary}>
      <Select label="Environment" value={e.type} onChange={(v) => up((d) => void (d.env.type = v))} options={e.type === "docker" ? ["docker"] : ["docker", e.type]} help={e.type === "docker" ? "Each trial runs in its own Docker container." : <span className="run-warn">hbench runs docker only; this type fails validation.</span>} />
      <Check label="Rebuild each task's image, even if one is already built" checked={e.force_build} onChange={(v) => up((d) => void (d.env.force_build = v))} />
      <Choice
        label="When a trial ends"
        value={cleanup}
        onChange={(c) =>
          up((d) => {
            const next = withCleanup(d.env, c);
            d.env.delete = next.delete;
            d.env.kwargs = next.kwargs;
          })
        }
        options={CLEANUP}
      />
      <div className="run-row run-row--4">
        <Num label="CPUs" value={e.override_cpus} onChange={(v) => up((d) => void (d.env.override_cpus = v))} placeholder="the task's" min={1} step="1" error={numError(e.override_cpus, { int: true, min: 1 })} />
        <Num label="Memory (MB)" value={e.override_memory_mb} onChange={(v) => up((d) => void (d.env.override_memory_mb = v))} placeholder="the task's" min={256} step="256" error={numError(e.override_memory_mb, { int: true, min: 256 })} />
        <Num label="Storage (MB)" value={e.override_storage_mb} onChange={(v) => up((d) => void (d.env.override_storage_mb = v))} placeholder="the task's" min={256} step="256" error={numError(e.override_storage_mb, { int: true, min: 256 })} help={UNREAD} />
        <Num label="GPUs" value={e.override_gpus} onChange={(v) => up((d) => void (d.env.override_gpus = v))} placeholder="the task's" min={0} step="1" error={numError(e.override_gpus, { int: true, min: 0 })} />
      </div>
      <div className="run-row">
        <Select label="CPU limit policy" value={e.cpu_policy} onChange={(v) => up((d) => void (d.env.cpu_policy = v))} options={policies} help={UNREAD} />
        <Select label="Memory limit policy" value={e.memory_policy} onChange={(v) => up((d) => void (d.env.memory_policy = v))} options={policies} help={UNREAD} />
      </div>
      <Text label="Extra allowed hosts" value={e.extra_allowed_hosts} onChange={(v) => up((d) => void (d.env.extra_allowed_hosts = v))} placeholder="registry.npmjs.org, *.github.com" mono error={hostsError(e.extra_allowed_hosts)} help="Hosts every trial may reach besides the task's, separated by commas." />
      {otherKwargs.length > 0 && (
        <Area label="Other environment settings (JSON)" value={e.kwargs} onChange={(v) => up((d) => void (d.env.kwargs = v))} error={jsonError(e.kwargs, true)} help={`hbench reads only keep_containers (set above); it ignores ${otherKwargs.join(", ")}.`} />
      )}
      <KvRows label="Environment variables" rows={e.env} onChange={(env) => up((d) => void (d.env.env = env))} keyError={envKeyError} help="Set inside every trial's container." />
    </Section>
  );
}

// ---------------------------------------------------------------- job, retries, verifier

function JobSection({ draft, up, opts, jobNameServerError }: { draft: Draft; up: Up; opts: RunOptions; jobNameServerError?: string }) {
  const j = draft.job;
  const r = draft.retry;
  const v = draft.verifier;
  const jobSummary = [j.job_name || "named by date", `${j.n_attempts || 1} attempt${j.n_attempts === "1" || !j.n_attempts ? "" : "s"} per task`, `${j.n_concurrent_trials || 4} at a time`, j.install_only && "install only"].filter(Boolean).join(" · ");
  const sameAsAbove = j.timeout_multiplier.trim() || "1";
  return (
    <>
      <Section title="Run settings" summary={jobSummary} open={!!jobNameServerError || !!jobNameError(j.job_name)}>
        <Text label="Run name" value={j.job_name} onChange={(x) => up((d) => void (d.job.job_name = x))} placeholder="e.g. opus-vs-gpt-insurance" mono error={jobNameServerError ?? jobNameError(j.job_name)} help="Names the run's folder. Blank: the date and time." />
        <div className="run-row">
          <Num label="Attempts per task" value={j.n_attempts} onChange={(x) => up((d) => void (d.job.n_attempts = x))} min={1} step="1" error={numError(j.n_attempts, { int: true, min: 1 })} help="Each agent tries every task this many times." />
          <Num label="Trials at a time" value={j.n_concurrent_trials} onChange={(x) => up((d) => void (d.job.n_concurrent_trials = x))} min={1} step="1" error={numError(j.n_concurrent_trials, { int: true, min: 1 })} help="Containers running at once." />
          <Num label="Time limit ×" value={j.timeout_multiplier} onChange={(x) => up((d) => void (d.job.timeout_multiplier = x))} min={0} step="0.5" error={numError(j.timeout_multiplier, { min: 0 })} help="Multiplies every time limit: 2 doubles them." />
        </div>
        <div className="run-row run-row--4">
          <Num label="Agent run ×" value={j.agent_timeout_multiplier} onChange={(x) => up((d) => void (d.job.agent_timeout_multiplier = x))} placeholder={sameAsAbove} min={0} step="0.5" error={numError(j.agent_timeout_multiplier, { min: 0 })} />
          <Num label="Checks ×" value={j.verifier_timeout_multiplier} onChange={(x) => up((d) => void (d.job.verifier_timeout_multiplier = x))} placeholder={sameAsAbove} min={0} step="0.5" error={numError(j.verifier_timeout_multiplier, { min: 0 })} />
          <Num label="Agent install ×" value={j.agent_setup_timeout_multiplier} onChange={(x) => up((d) => void (d.job.agent_setup_timeout_multiplier = x))} placeholder={sameAsAbove} min={0} step="0.5" error={numError(j.agent_setup_timeout_multiplier, { min: 0 })} />
          <Num label="Image build ×" value={j.environment_build_timeout_multiplier} onChange={(x) => up((d) => void (d.job.environment_build_timeout_multiplier = x))} placeholder={sameAsAbove} min={0} step="0.5" error={numError(j.environment_build_timeout_multiplier, { min: 0 })} />
        </div>
        <p className="field__help run-note-tight">One step's time limit ×; blank uses Time limit × above.</p>
        <div className="run-checks">
          <Check label="Install only: set up the agent, skip the run and the checks" checked={j.install_only} onChange={(x) => up((d) => void (d.job.install_only = x))} />
          <Check label="Debug logging" help={UNREAD} checked={j.debug} onChange={(x) => up((d) => void (d.job.debug = x))} />
        </div>
        <Area label="Extra instructions" value={j.extra_instructions} onChange={(x) => up((d) => void (d.job.extra_instructions = x))} placeholder="Answer in English." help="One per line; added to every task's instruction." />
        <Area label="Extra instruction files" value={j.extra_instruction_paths} onChange={(x) => up((d) => void (d.job.extra_instruction_paths = x))} placeholder="/path/to/style.md" rows={2} help="Files on this machine, one full path per line; their text is added to every task's instruction." />
      </Section>
      <Section title="Retries" summary={Number(r.max_retries) > 0 ? `up to ${r.max_retries}` : "off"}>
        <div className="run-row">
          <Num label="Max retries" value={r.max_retries} onChange={(x) => up((d) => void (d.retry.max_retries = x))} min={0} step="1" error={numError(r.max_retries, { int: true, min: 0 })} help="Per trial. 0: a failed trial isn't run again." />
          <Num label="Wait growth ×" value={r.wait_multiplier} onChange={(x) => up((d) => void (d.retry.wait_multiplier = x))} min={0} step="0.5" error={numError(r.wait_multiplier, { min: 0 })} help="Each wait is this times the one before." />
        </div>
        <div className="run-row">
          <Num label="First wait (s)" value={r.min_wait_sec} onChange={(x) => up((d) => void (d.retry.min_wait_sec = x))} min={0} step="any" error={numError(r.min_wait_sec, { min: 0 })} />
          <Num label="Longest wait (s)" value={r.max_wait_sec} onChange={(x) => up((d) => void (d.retry.max_wait_sec = x))} min={0} step="any" error={numError(r.max_wait_sec, { min: 0 })} />
        </div>
        <RetryPicker
          off={!(Number(r.max_retries) > 0)}
          kinds={opts.error_kinds}
          include={r.include_exceptions}
          exclude={r.exclude_exceptions}
          onChange={(l) =>
            up((d) => {
              d.retry.include_exceptions = l.include;
              d.retry.exclude_exceptions = l.exclude;
            })
          }
        />
      </Section>
      <Section title="Checks (verifier)" summary={v.disable ? "off" : [v.override_timeout_sec && `${v.override_timeout_sec}s`, "on"].filter(Boolean).join(" · ")}>
        <Check label="Skip the checks: run the agent but don't score it" checked={v.disable} onChange={(x) => up((d) => void (d.verifier.disable = x))} />
        <div className="run-row">
          <Num label="Time limit (s)" value={v.override_timeout_sec} onChange={(x) => up((d) => void (d.verifier.override_timeout_sec = x))} placeholder="the task's" min={0} step="any" error={numError(v.override_timeout_sec, { min: 0 })} help="Replaces each task's check time limit." />
          <Num label="Longest time limit (s)" value={v.max_timeout_sec} onChange={(x) => up((d) => void (d.verifier.max_timeout_sec = x))} placeholder="no cap" min={0} step="any" error={numError(v.max_timeout_sec, { min: 0 })} help="A task's check time limit is cut to this." />
        </div>
        {v.kwargs.trim() && <Area label="Checks settings (JSON)" value={v.kwargs} onChange={(x) => up((d) => void (d.verifier.kwargs = x))} error={jsonError(v.kwargs, true)} help={`From a loaded run. ${UNREAD} Clear it to drop it.`} />}
        <KvRows label="Environment variables" rows={v.env} onChange={(env) => up((d) => void (d.verifier.env = env))} keyError={envKeyError} help="Set while the checks run." />
      </Section>
    </>
  );
}

// ---------------------------------------------------------------- preview, history, launch status

function Preview({ config }: { config: Obj }) {
  const body = useDebounced(config, 350);
  const [yaml, setYaml] = useState<string>();
  const [err, setErr] = useState<string>();
  useEffect(() => {
    let live = true;
    send<string>("POST", "/api/run/config.yaml", body)
      .then((t) => live && (setYaml(t), setErr(undefined)))
      .catch((e) => live && setErr(e.message));
    return () => {
      live = false;
    };
  }, [body]);
  const download = () => {
    if (!yaml) return;
    const a = document.createElement("a");
    a.href = URL.createObjectURL(new Blob([yaml], { type: "application/x-yaml" }));
    a.download = "config.yaml";
    a.click();
    URL.revokeObjectURL(a.href);
  };
  return (
    <div className="panel run-preview">
      <div className="panel__head">
        <span className="label">config.yaml</span>
        <button type="button" className="btn btn--sm" onClick={download} disabled={!yaml}>
          <Icon.Download size={13} /> Download
        </button>
      </div>
      <div className="panel__body run-preview__body">
        <p className="run-cli mono">
          <span className="faint">$</span> hbench run -c config.yaml
        </p>
        {err ? <p className="field__help is-error">{err}</p> : yaml ? <CodeView code={yaml} lang="yaml" lines={false} maxHeight="52vh" /> : <span className="skeleton" />}
      </div>
    </div>
  );
}

function HistoryList({ history, error, onLoad }: { history?: History; error?: Error; onLoad: (c: Obj, name: string) => void }) {
  return (
    <div className="panel">
      <div className="panel__head">
        <span className="label">Recent runs</span>
        {history?.[0] && (
          <button type="button" className="btn btn--sm" onClick={() => onLoad(history[0].config, history[0].job_name)}>
            Load last run
          </button>
        )}
      </div>
      {error ? (
        <div className="panel__body">
          <ErrorBox error={error} />
        </div>
      ) : !history ? (
        <div className="panel__body">
          <span className="skeleton" />
        </div>
      ) : history.length === 0 ? (
        <div className="panel__body">
          <Empty title="No runs yet">Started runs show up here so you can reuse their settings.</Empty>
        </div>
      ) : (
        <ul className="run-history">
          {history.map((h) => {
            const agents = (h.config.agents ?? []).map((a: Obj) => [a.name, a.model_name].filter(Boolean).join(" · ")).join(", ");
            return (
              <li key={h.job_name}>
                <div className="run-history__text">
                  <Link to={`/jobs/${enc(h.job_name)}`} className="link mono trunc">
                    {h.job_name}
                  </Link>
                  <span className="muted trunc">
                    {sourceLabel(h.config)} · {agents || "—"}
                  </span>
                </div>
                <button type="button" className="btn btn--sm" onClick={() => onLoad(h.config, h.job_name)} aria-label={`Load settings of ${h.job_name}`}>
                  Load
                </button>
              </li>
            );
          })}
        </ul>
      )}
    </div>
  );
}

function LaunchPanel({ job, onDismiss }: { job: string; onDismiss: () => void }) {
  const navigate = useNavigate();
  const status = useApi<RunStatus>(`/api/run/${enc(job)}/status`, { poll: 1500 });
  const [stopping, setStopping] = useState(false);
  const [stopErr, setStopErr] = useState<string>();
  const [startedAt] = useState(() => new Date().toISOString());
  const s = status.data;
  useEffect(() => {
    if (s?.job_ready) navigate(`/jobs/${enc(job)}`);
  }, [s?.job_ready, job, navigate]);
  const failed = s && !s.running && s.returncode != null && s.returncode !== 0;
  const stop = async () => {
    setStopping(true);
    try {
      await send("DELETE", `/api/run/${enc(job)}`);
      status.reload();
    } catch (e) {
      setStopErr((e as Error).message);
    } finally {
      setStopping(false);
    }
  };
  return (
    <section className={`panel run-launch${failed ? " run-launch--bad" : ""}`} aria-live="polite">
      <div className="panel__head">
        <span className="run-launch__state">
          {failed ? <Icon.Alert size={14} /> : s?.running !== false ? <span className="dot dot--live" /> : <Icon.Check size={14} />}
          <strong className="ink">{failed ? `Run exited with code ${s!.returncode}` : s?.running === false ? "Run finished" : "Preparing run"}</strong>
          <span className="mono muted trunc">{job}</span>
          <span className="faint">started {ago(startedAt)}</span>
        </span>
        <span className="toolbar" style={{ margin: 0 }}>
          <Link to={`/jobs/${enc(job)}`} className="btn btn--sm">
            Open job <Icon.ArrowRight size={12} />
          </Link>
          {s?.running && (
            <button type="button" className="btn btn--sm btn--danger" onClick={stop} disabled={stopping}>
              <Icon.Stop size={12} /> {stopping ? "Stopping…" : "Stop"}
            </button>
          )}
          {!s?.running && (
            <button type="button" className="btn btn--ghost btn--icon btn--sm" aria-label="Dismiss" onClick={onDismiss}>
              <Icon.Close size={13} />
            </button>
          )}
        </span>
      </div>
      <div className="panel__body">
        {stopErr && <p className="field__help is-error">{stopErr}</p>}
        {status.error && !s ? (
          <ErrorBox error={status.error} />
        ) : (
          <>
            {!failed && <p className="muted run-note">The job page opens as soon as the run writes its first results.</p>}
            {s?.log_tail ? <CodeView code={s.log_tail} lang="bash" lines={false} wrap maxHeight="18rem" /> : <p className="faint mono run-note">waiting for output…</p>}
          </>
        )}
      </div>
    </section>
  );
}
