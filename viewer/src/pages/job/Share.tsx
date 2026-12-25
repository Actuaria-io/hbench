// Share a job's report outside this machine: a public link through cloudflared, an Orca artifact, or a Claude
// Code artifact. Each needs a program here; the page says which are missing and how to get them.
import { useState, type ReactNode } from "react";
import { Link, useParams } from "react-router";
import { ApiError, p, send, useApi } from "../../lib/api";
import * as fmt from "../../lib/fmt";
import type { JobResult } from "../../lib/types";
import { NotFound, useTitle } from "../../shell";
import * as Icon from "../../ui/icons";
import { CopyButton, Empty, ErrorBox, PageHead, SkeletonRows } from "../../ui/kit";
import { claudeStep, expiresIn, type ClaudeHandoff, type ShareState, type ShareTools } from "./share-view";
import { jobHref } from "./util";
import "./share.css";

export default function Share() {
  const job = useParams().jobName!;
  useTitle(`Share ${job}`);
  const res = useApi<JobResult>(p("jobs", job));
  const loadedTools = useApi<ShareTools>("/api/share/tools");
  const loaded = useApi<ShareState>(p("jobs", job, "share"));
  // What the last action answered, which is newer than what the page loaded.
  const [answered, setAnswered] = useState<ShareState>();
  const [installed, setInstalled] = useState<ShareTools>();
  const state = answered ?? loaded.data;
  const tools = installed ?? loadedTools.data;
  const recheck = () => {
    setInstalled(undefined);
    loadedTools.reload();
  };

  if (res.error instanceof ApiError && res.error.status === 404) return <NotFound what="Job" />;
  const r = res.data;
  const live = !!r && !r.finished_at && !r.stopped_at;
  const error = loaded.error ?? loadedTools.error;
  const report = p("jobs", job, "report.html");

  return (
    <div className="page">
      <PageHead
        crumbs={[
          { to: "/", label: "Jobs" },
          { to: jobHref(job), label: job },
        ]}
        title="Share report"
        meta={state?.bytes != null && <span className="num">one page · {fmt.bytes(state.bytes)}</span>}
        actions={
          <>
            <Link className="btn" to="/shared">
              <Icon.List size={14} /> All shared links
            </Link>
            {state?.ready && !live && (
              <a className="btn" href={report} target="_blank" rel="noreferrer">
                <Icon.External size={14} /> Open report
              </a>
            )}
          </>
        }
      />
      {live ? (
        <Empty title="This run is still going">Share its report once it has finished.</Empty>
      ) : error && !state ? (
        <ErrorBox error={error} title="Sharing isn't available" />
      ) : !state || !tools ? (
        <SkeletonRows rows={4} />
      ) : !state.ready ? (
        <Empty title="Nothing to share yet">This job has no results.</Empty>
      ) : (
        <div className="share">
          <div className="share__options">
            <p className="muted share__lead">
              A public link shows this job in hbench's web view, read-only. The Orca and Claude Code artifacts send the report on the right: scores, tasks, trials, tokens, cost and each trial's trajectory, with no logs or files. Known keys are scrubbed from both.
            </p>
            <PublicLink job={job} state={state} tools={tools} onState={setAnswered} onTools={setInstalled} />
            <OrcaArtifact job={job} state={state} tools={tools} onState={setAnswered} onRecheck={recheck} />
            <ClaudeArtifact job={job} tools={tools} onRecheck={recheck} />
          </div>
          <aside className="share__preview" aria-label="Report preview">
            <span className="label">What is shared</span>
            <iframe title={`Report of ${job}`} src={report} sandbox="" />
          </aside>
        </div>
      )}
    </div>
  );
}

/** One request at a time, with what it said when it failed. */
function useAction() {
  const [busy, setBusy] = useState<string>();
  const [failed, setFailed] = useState<{ title: string; error: Error }>();
  const run = async (what: string, title: string, work: () => Promise<void>) => {
    setBusy(what);
    setFailed(undefined);
    try {
      await work();
    } catch (e) {
      setFailed({ title, error: e as Error });
    } finally {
      setBusy(undefined);
    }
  };
  return { busy, run, error: failed && <ErrorBox error={failed.error} title={failed.title} /> };
}

function Option({ title, via, chip, children }: { title: string; via: string; chip?: ReactNode; children: ReactNode }) {
  return (
    <section className="panel share-option">
      <header className="share-option__head">
        <h2>{title}</h2>
        <span className="faint mono">{via}</span>
        <span className="toolbar__spacer" />
        {chip}
      </header>
      <div className="share-option__body">{children}</div>
    </section>
  );
}

/** A link with its copy and open buttons. */
function LinkRow({ url }: { url: string }) {
  return (
    <div className="share-link">
      <input className="input mono" readOnly value={url} aria-label="Link" onFocus={(e) => e.currentTarget.select()} />
      <CopyButton text={url} label="Copy link" small={false} />
      <a className="btn btn--icon" href={url} target="_blank" rel="noreferrer" aria-label="Open link" title="Open link">
        <Icon.External size={14} />
      </a>
    </div>
  );
}

function Busy({ on, children }: { on: boolean; children: ReactNode }) {
  return (
    <>
      {on && <span className="spinner" />} {children}
    </>
  );
}

const NOT_INSTALLED = <span className="chip">not installed</span>;

interface Shared {
  job: string;
  state: ShareState;
  tools: ShareTools;
  onState: (s: ShareState) => void;
}

function PublicLink({ job, state, tools, onState, onTools }: Shared & { onTools: (t: ShareTools) => void }) {
  const { busy, error, run } = useAction();
  const tool = tools.cloudflared;
  const path = p("jobs", job, "share", "tunnel");
  return (
    <Option title="Public link" via="cloudflared tunnel" chip={state.tunnel ? <span className="chip chip--good">live</span> : !tool.path && NOT_INSTALLED}>
      {state.tunnel ? (
        <>
          <LinkRow url={state.tunnel.url} />
          <p className="muted">
            Anyone with this link can open this job in hbench's web view, with no sign-in. It shows this job only and changes nothing, and works while this app stays open; a new link is made each time.
          </p>
          {state.tunnel.checked === false && <p className="muted">The link couldn't be checked from this machine. If it doesn't open yet, give it a minute: a new link takes a while to start working.</p>}
          <div className="share-option__actions">
            <button className="btn btn--sm" disabled={!!busy} onClick={() => run("stop", "Couldn't stop the link", async () => onState(await send<ShareState>("DELETE", path)))}>
              <Busy on={busy === "stop"}>Stop sharing</Busy>
            </button>
          </div>
        </>
      ) : tool.path ? (
        <>
          <p className="muted">A temporary link on trycloudflare.com that anyone can open, with no account. It shows this job as hbench view does, trials, trajectories, logs and files included, read-only and with no other job, and stops when you stop it or close the app.</p>
          <div className="share-option__actions">
            <button className="btn btn--primary" disabled={!!busy} onClick={() => run("start", "Couldn't create the link", async () => onState(await send<ShareState>("POST", path)))}>
              <Busy on={busy === "start"}>{busy === "start" ? "Creating link…" : "Create public link"}</Busy>
            </button>
            {busy === "start" && <span className="muted share-option__wait">Waiting until the link opens. This can take up to a minute.</span>}
          </div>
        </>
      ) : (
        <>
          <p className="muted">
            A temporary public link needs Cloudflare's <code className="ink">cloudflared</code>.{" "}
            {tool.installable ? "Install downloads it (about 40 MB) from its GitHub releases into hbench's cache folder; nothing else on this machine changes." : "There is no download for this machine."}
          </p>
          <div className="share-option__actions">
            {tool.installable && (
              <button className="btn btn--primary" disabled={!!busy} onClick={() => run("install", "Couldn't install cloudflared", async () => onTools(await send<ShareTools>("POST", "/api/share/tools/cloudflared/install")))}>
                <Busy on={busy === "install"}>{busy === "install" ? "Installing…" : "Install cloudflared"}</Busy>
              </button>
            )}
            <a className="btn" href={tool.site} target="_blank" rel="noreferrer">
              <Icon.External size={14} /> Releases
            </a>
          </div>
        </>
      )}
      {error}
    </Option>
  );
}

function OrcaArtifact({ job, state, tools, onState, onRecheck }: Shared & { onRecheck: () => void }) {
  const { busy, error, run } = useAction();
  const tool = tools.orca;
  const path = p("jobs", job, "share", "orca");
  const share = (what: string) => run(what, "Couldn't share the report", async () => onState(await send<ShareState>("POST", path)));
  const expires = expiresIn(state.orca?.expires_at);
  return (
    <Option title="Orca artifact" via="orca artifacts share" chip={state.orca ? <span className="chip chip--good">shared</span> : !tool.path && NOT_INSTALLED}>
      {state.orca ? (
        <>
          <LinkRow url={state.orca.url} />
          <p className="muted">
            Anyone with this link can open the report. It is kept on your Orca account{expires && `, and expires ${expires}`}. Last sent {fmt.ago(state.orca.updated_at)}.
          </p>
          <div className="share-option__actions">
            <button className="btn btn--sm" disabled={!!busy || !tool.path} onClick={() => share("update")}>
              <Busy on={busy === "update"}>Send again</Busy>
            </button>
            <button className="btn btn--sm" disabled={!!busy || !tool.path} onClick={() => run("remove", "Couldn't stop sharing", async () => onState(await send<ShareState>("DELETE", path)))}>
              <Busy on={busy === "remove"}>Stop sharing</Busy>
            </button>
          </div>
        </>
      ) : tool.path ? (
        <>
          <p className="muted">Uploads the report to your Orca account and gives a link anyone can open. The link stays up with this app closed, until it expires or you stop sharing.</p>
          <div className="share-option__actions">
            <button className="btn btn--primary" disabled={!!busy} onClick={() => share("share")}>
              <Busy on={busy === "share"}>{busy === "share" ? "Sharing…" : "Share as Orca artifact"}</Busy>
            </button>
          </div>
        </>
      ) : (
        <>
          <p className="muted">Orca keeps the report on your Orca account and gives a link that stays up with this app closed. Orca is not on this machine.</p>
          <div className="share-option__actions">
            <a className="btn btn--primary" href={tool.site} target="_blank" rel="noreferrer">
              <Icon.External size={14} /> Get Orca
            </a>
            <button className="btn" onClick={onRecheck}>
              <Icon.Refresh size={14} /> Check again
            </button>
          </div>
        </>
      )}
      {error}
    </Option>
  );
}

/** A command to run in a terminal, with its copy button. */
function Command({ text }: { text: string }) {
  return (
    <div className="share-command">
      <code className="mono">{text}</code>
      <CopyButton text={text} label="Copy command" small={false} />
    </div>
  );
}

function ClaudeArtifact({ job, tools, onRecheck }: { job: string; tools: ShareTools; onRecheck: () => void }) {
  const { busy, error, run } = useAction();
  const [handoff, setHandoff] = useState<ClaudeHandoff>();
  const tool = tools.claude;
  const step = claudeStep(tool);
  const again = (
    <button className="btn" onClick={onRecheck}>
      <Icon.Refresh size={14} /> Check again
    </button>
  );
  return (
    <Option title="Claude Code artifact" via="claude" chip={step === "install" ? NOT_INSTALLED : step !== "ready" && <span className="chip chip--warn">needs setup</span>}>
      {step === "install" ? (
        <>
          <p className="muted">Claude Code publishes the report as a private page on your claude.ai account, which you can then share. It is not on this machine. Install it by running this in a terminal:</p>
          <Command text={tool.install} />
          <div className="share-option__actions">
            <a className="btn" href={tool.site} target="_blank" rel="noreferrer">
              <Icon.External size={14} /> Install guide
            </a>
            {again}
          </div>
        </>
      ) : step === "sign-in" ? (
        <>
          <p className="muted">
            Claude Code publishes artifacts only when signed in with a claude.ai account (an API key can't). Run <code className="ink">claude</code> in a terminal, then <code className="ink">/login</code>.
          </p>
          <div className="share-option__actions">{again}</div>
        </>
      ) : step === "turn-on" ? (
        <>
          <p className="muted">
            Artifacts are turned off in your Claude Code settings. Run <code className="ink">claude</code> in a terminal, open <code className="ink">/config</code> and turn the Artifacts row on.
          </p>
          <div className="share-option__actions">{again}</div>
        </>
      ) : handoff ? (
        <>
          <p className="muted">Run this in a terminal. Claude Code publishes the report and prints its link; the page is private to you until you share it from its header.</p>
          <Command text={handoff.command} />
        </>
      ) : (
        <>
          <p className="muted">
            Claude Code publishes artifacts only from a session you run yourself, so this takes one command in a terminal: hbench writes the report to a file and gives you the command; Claude Code prints the link.
          </p>
          <div className="share-option__actions">
            <button className="btn btn--primary" disabled={!!busy} onClick={() => run("prepare", "Couldn't write the report", async () => setHandoff(await send<ClaudeHandoff>("POST", p("jobs", job, "share", "claude"))))}>
              <Busy on={busy === "prepare"}>Get the command</Busy>
            </button>
          </div>
        </>
      )}
      {error}
    </Option>
  );
}
