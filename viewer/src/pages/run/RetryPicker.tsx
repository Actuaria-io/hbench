// Which errors a failed trial is retried on, as checkboxes: every error name hbench raises (from
// /api/run/options), in plain words and groups, with "All listed errors" and "Errors not listed". It edits the
// draft's include/exclude lists (pick.ts turns one into the other).
import { useEffect, useId, useRef } from "react";
import { ERROR_LABELS, errorGroups, retryLists, retryPicks, retryable } from "./pick";

const NOTHING = "To retry nothing, set Max retries to 0";

export function RetryPicker({ off, kinds: all, include, exclude, onChange }: { off?: boolean; kinds: string[]; include: string; exclude: string; onChange: (lists: { include: string; exclude: string }) => void }) {
  const kinds = retryable(all);
  const { retried, others } = retryPicks(include, exclude, kinds);
  const set = (next: string[], nextOthers = others) => onChange(retryLists(next, nextOthers, kinds, include, exclude));
  const allOn = retried.length === kinds.length;
  // With "Errors not listed" off, the last listed error can't be cleared: no list says "retry nothing".
  const lastOne = !others && retried.length === 1;
  const id = useId();
  const allBox = useRef<HTMLInputElement>(null);
  useEffect(() => {
    if (allBox.current) allBox.current.indeterminate = retried.length > 0 && !allOn;
  });
  if (off)
    return (
      <div className="run-picklist">
        <span className="field__label">Retry a trial that fails with</span>
        <span className="field__help">Set Max retries above 0 to choose which errors are retried.</span>
      </div>
    );
  return (
    <fieldset className="run-picklist" aria-describedby={`${id}-help`}>
      <legend className="field__label">Retry a trial that fails with</legend>
      <div className="run-picklist__top">
        <label className="check">
          <input ref={allBox} type="checkbox" checked={allOn} disabled={allOn && !others} title={allOn && !others ? NOTHING : undefined} onChange={() => set(allOn ? [] : kinds)} />
          All listed errors
        </label>
        <label className="check">
          <input type="checkbox" checked={others} disabled={others && retried.length === 0} title={others && retried.length === 0 ? NOTHING : undefined} onChange={() => set(retried, !others)} />
          Errors not listed here <span className="faint run-picklist__code">(errors from older hbench versions or other tools)</span>
        </label>
        <span className="muted run-picklist__count">
          {retried.length} of {kinds.length} retried
        </span>
      </div>
      <div className="run-picklist__groups">
        {errorGroups(kinds).map((g) => (
          <fieldset key={g.group} className="run-picklist__group">
            <legend>{g.group}</legend>
            {g.kinds.map((k) => {
              const on = retried.includes(k);
              return (
                <label key={k} className="check" title={k}>
                  <input type="checkbox" checked={on} disabled={on && lastOne} title={on && lastOne ? NOTHING : undefined} onChange={() => set(on ? retried.filter((x) => x !== k) : [...retried, k])} />
                  <span>
                    {ERROR_LABELS[k]?.[1] ?? k} <span className="mono faint run-picklist__code">{k}</span>
                  </span>
                </label>
              );
            })}
          </fieldset>
        ))}
      </div>
      <span id={`${id}-help`} className="field__help">
        Cleared errors fail the trial at once. To retry nothing, set Max retries to 0. A cancelled run is never retried.
      </span>
    </fieldset>
  );
}
