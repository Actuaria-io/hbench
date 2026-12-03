// New run's "Tasks to run" (a checkbox per task, with the glob patterns under "Advanced: patterns") and "Download"
// (the download folder, with Browse… in the desktop app). The selection rules are in task-pick.ts.
import { useEffect, useId, useState, type ReactNode } from "react";
import * as Icon from "../../ui/icons";
import { native } from "../../desktop/bridge";
import { canPickFolder, folderPicker } from "../../desktop/folder-pick";
import type { CatalogDataset } from "../../lib/types";
import { Check, Num, Section, Text } from "./fields";
import { numError, taskPickError, type Draft } from "./form";
import { FILTER_FROM, allState, filterNames, picksByHand, pickedCount, prune, selectedLabel, setPicked, toggleAll } from "./task-pick";
import { useTaskNames } from "./tasks";
import { httpUrlError } from "./pick";

type Up = (fn: (d: Draft) => void) => void;

const patternsSet = (ds: Draft["dataset"]) => !!(ds.task_names.trim() || ds.exclude_task_names.trim() || ds.n_tasks.trim());

/** What the patterns pick, in a few words. */
const patternSummary = (ds: Draft["dataset"]) =>
  [ds.task_names.trim() && `only ${ds.task_names.trim()}`, ds.exclude_task_names.trim() && `not ${ds.exclude_task_names.trim()}`, ds.n_tasks.trim() && `first ${ds.n_tasks.trim()}`].filter(Boolean).join(" · ");

export function TasksSection({ draft, up, entry, nTasks }: { draft: Draft; up: Up; entry?: CatalogDataset; nTasks?: number }) {
  const ds = draft.dataset;
  const tasks = useTaskNames(entry?.name, ds.version || entry?.version || "");
  const names = tasks.state.status === "ready" ? tasks.state.names : undefined;

  // Picks from another version (or an older run) keep only the tasks this version has.
  useEffect(() => {
    if (!names) return;
    const next = prune(ds.picked, names);
    if (next !== ds.picked) up((d) => void (d.dataset.picked = next));
  }, [names, ds.picked, up]);

  const byHand = picksByHand(ds.picked);
  if (!entry) {
    // A dataset named by hand or in another registry: no task list to show, only the patterns. Tasks picked by hand
    // (an earlier run's) stay a list of names, never rejoined into pattern text.
    return (
      <Section title="Tasks to run" summary={byHand ? `${ds.picked!.length} picked` : patternSummary(ds) || "all"}>
        {byHand && <PickedNames draft={draft} up={up} />}
        <Patterns draft={draft} up={up} off={byHand} />
      </Section>
    );
  }
  const summary = patternsSet(ds) && !byHand ? patternSummary(ds) : names ? selectedLabel(ds.picked, names) : nTasks !== undefined ? `all ${nTasks}` : "all";
  return (
    <Section title="Tasks to run" summary={summary}>
      <TaskList draft={draft} up={up} names={names} state={tasks.state} retry={tasks.retry} />
      <details className="run-adv" open={patternsSet(ds) || undefined}>
        <summary className="run-adv__summary">
          <Icon.Chevron size={11} className="run-section__chev" />
          Advanced: patterns
        </summary>
        <Patterns draft={draft} up={up} off={byHand} />
      </details>
    </Section>
  );
}

function TaskList({ draft, up, names, state, retry }: { draft: Draft; up: Up; names?: string[]; state: ReturnType<typeof useTaskNames>["state"]; retry: () => void }) {
  const ds = draft.dataset;
  const [query, setQuery] = useState("");
  const filterId = useId();
  const patternsOn = patternsSet(ds) && !picksByHand(ds.picked);
  const pick = (next: Draft["dataset"]["picked"]) => up((d) => void (d.dataset.picked = next));

  let body: ReactNode;
  if (state.status === "error") {
    body = (
      <p className="task-pick__note" role="alert">
        The task list didn't load: <span className="mono">{state.message}</span>{" "}
        <button type="button" className="btn btn--sm" onClick={retry}>
          <Icon.Refresh size={12} /> Retry
        </button>
      </p>
    );
  } else if (!names) {
    body = (
      <div className="task-pick__list" aria-busy="true">
        <span className="sr-only">Loading the task list…</span>
        {[72, 54, 64, 48, 60].map((w, i) => (
          <span key={i} className="task-pick__skel" aria-hidden="true">
            <span className="cat-skel" style={{ width: 14 }} />
            <span className="cat-skel" style={{ width: `${w}%` }} />
          </span>
        ))}
      </div>
    );
  } else {
    const all = allState(ds.picked, names);
    const shown = filterNames(names, query);
    const picked = new Set(picksByHand(ds.picked) ? ds.picked : names);
    body = (
      <>
        <div className="task-pick__bar">
          <label className="check task-pick__all">
            <input type="checkbox" checked={all === "all"} ref={(el) => void (el && (el.indeterminate = all === "some"))} onChange={() => pick(toggleAll(ds.picked, names))} />
            All tasks
          </label>
          {names.length >= FILTER_FROM && (
            <span className="search task-pick__filter">
              <Icon.Search size={13} />
              <input id={filterId} className="input" type="search" placeholder="Filter by name" aria-label="Filter tasks by name" value={query} onChange={(e) => setQuery(e.target.value)} />
            </span>
          )}
        </div>
        {query.trim() && shown.length > 0 && (
          <div className="task-pick__shown">
            <span className="num">{shown.length} shown</span>
            <button type="button" className="btn btn--ghost btn--sm" onClick={() => pick(setPicked(ds.picked, names, shown, true))}>
              Check these
            </button>
            <button type="button" className="btn btn--ghost btn--sm" onClick={() => pick(setPicked(ds.picked, names, shown, false))}>
              Clear these
            </button>
          </div>
        )}
        <ul className="task-pick__list" aria-label="Tasks">
          {shown.map((n) => (
            <li key={n}>
              <label className="check">
                <input type="checkbox" checked={picked.has(n)} onChange={(e) => pick(setPicked(ds.picked, names, n, e.target.checked))} />
                <span className="mono trunc" title={n}>
                  {n}
                </span>
              </label>
            </li>
          ))}
          {shown.length === 0 && <li className="task-pick__none">No task names contain "{query.trim()}".</li>}
        </ul>
        {taskPickError(draft) ? (
          <p className="task-pick__note is-error" role="alert">
            {taskPickError(draft)}
          </p>
        ) : patternsOn ? null : (
          <p className="task-pick__note" aria-live="polite">
            {pickedCount(ds.picked, names) === names.length ? `Every task runs, ${names.length} in all.` : `${pickedCount(ds.picked, names)} of ${names.length} tasks run.`}
          </p>
        )}
      </>
    );
  }
  return (
    <div className="task-pick">
      {patternsOn && (
        <p className="task-pick__note">
          The patterns below pick the tasks.{" "}
          <button
            type="button"
            className="run-linkbtn"
            onClick={() =>
              up((d) => {
                d.dataset.task_names = d.dataset.exclude_task_names = d.dataset.n_tasks = "";
              })
            }
          >
            Clear them
          </button>{" "}
          to pick tasks by hand.
        </p>
      )}
      <fieldset className="task-pick__set" disabled={patternsOn}>
        <legend className="sr-only">Pick the tasks to run</legend>
        {body}
      </fieldset>
    </div>
  );
}

/** Tasks picked by hand that no task list here can show: their names, and the way back to every task. */
function PickedNames({ draft, up }: { draft: Draft; up: Up }) {
  const picked = draft.dataset.picked ?? [];
  return (
    <div className="task-pick">
      <p className="task-pick__note">
        This run picks {picked.length} task{picked.length === 1 ? "" : "s"} by name.{" "}
        <button type="button" className="run-linkbtn" onClick={() => up((d) => void (d.dataset.picked = null))}>
          Run every task instead
        </button>
      </p>
      <ul className="task-pick__list" aria-label="Tasks picked">
        {picked.map((n) => (
          <li key={n}>
            <span className="mono trunc" title={n}>
              {n}
            </span>
          </li>
        ))}
      </ul>
      {taskPickError(draft) && (
        <p className="task-pick__note is-error" role="alert">
          {taskPickError(draft)}
        </p>
      )}
    </div>
  );
}

function Patterns({ draft, up, off }: { draft: Draft; up: Up; off?: boolean }) {
  const ds = draft.dataset;
  return (
    <fieldset className="run-adv__body" disabled={off}>
      <legend className="sr-only">Patterns</legend>
      {off && <p className="task-pick__note">Patterns are off while you pick tasks by hand. Check All tasks to use them.</p>}
      <div className="run-row">
        <Text label="Include tasks" value={ds.task_names} onChange={(v) => up((d) => void (d.dataset.task_names = v))} placeholder="*api*, test_*" mono help="Names or globs, comma-separated." />
        <Text label="Exclude tasks" value={ds.exclude_task_names} onChange={(v) => up((d) => void (d.dataset.exclude_task_names = v))} placeholder="slow_*" mono help="Applied after include." />
        <Num label="Max tasks" value={ds.n_tasks} onChange={(v) => up((d) => void (d.dataset.n_tasks = v))} placeholder="all" error={off ? undefined : numError(ds.n_tasks, { int: true, min: 1 })} help="Blank: every task." />
      </div>
    </fieldset>
  );
}

const pickFolder = folderPicker(window, () => native("pick-folder"));

export function DownloadSection({ draft, up, entry }: { draft: Draft; up: Up; entry?: CatalogDataset }) {
  const ds = draft.dataset;
  const [picking, setPicking] = useState(false);
  const [pickError, setPickError] = useState<string>();
  const canBrowse = canPickFolder(window);
  const browse = async () => {
    setPicking(true);
    setPickError(undefined);
    try {
      const { path, error } = await pickFolder();
      if (path) up((d) => void (d.dataset.download_dir = path));
      setPickError(error);
    } finally {
      setPicking(false);
    }
  };
  const summary = [ds.registry_url, ds.registry_path, ds.download_dir, ds.overwrite && "re-download"].filter(Boolean).join(" · ");
  return (
    <Section title={entry ? "Download" : "Registry & download"} summary={summary || (entry ? "default cache" : "default registry")}>
      {!entry && (
        <div className="run-row">
          <Text label="Registry URL" value={ds.registry_url} onChange={(v) => up((d) => void (d.dataset.registry_url = v))} placeholder="https://example.com/registry.json" mono error={httpUrlError(ds.registry_url)} help="A registry.json on the web, instead of the default registry." />
          <Text label="Registry file" value={ds.registry_path} onChange={(v) => up((d) => void (d.dataset.registry_path = v))} placeholder="/path/to/registry.json" mono help="Or a registry.json on this machine: its full path." />
        </div>
      )}
      <div className={canBrowse ? "run-row run-row--browse" : undefined}>
        <Text
          label="Download folder"
          value={ds.download_dir}
          onChange={(v) => up((d) => void (d.dataset.download_dir = v))}
          placeholder="Default cache"
          mono
          help={
            pickError ? (
              <span className="run-pick-error" role="alert">
                {pickError}
              </span>
            ) : ds.download_dir.trim() ? (
              <>
                The test set downloads here.{" "}
                <button type="button" className="run-linkbtn" onClick={() => up((d) => void (d.dataset.download_dir = ""))}>
                  Use default
                </button>
              </>
            ) : (
              "Leave it blank to use the default cache."
            )
          }
        />
        {canBrowse && (
          <button type="button" className="btn run-browse" onClick={browse} disabled={picking} data-state={picking ? "loading" : undefined}>
            <Icon.Folder size={14} /> {picking ? "Choosing…" : "Browse…"}
          </button>
        )}
      </div>
      <Check label="Download the test set again, even if it's cached" checked={ds.overwrite} onChange={(v) => up((d) => void (d.dataset.overwrite = v))} />
    </Section>
  );
}
