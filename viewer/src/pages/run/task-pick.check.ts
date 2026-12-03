// Check of New run's task checkboxes (not bundled into the app): from viewer/,
// `npx rolldown src/pages/run/task-pick.check.ts --platform node --format esm --file /tmp/task-pick.check.mjs && node /tmp/task-pick.check.mjs`.
// What the checkboxes pick must be a run request hbench already takes (src/registry.rs, filter_names).
import { draftErrors, emptyDraft, fromConfig, taskPickError, toConfig, type Draft } from "./form";
import { allState, filterNames, globEscape, literalNames, literalOf, prune, selectedLabel, setPicked, toggleAll } from "./task-pick";

const failed: string[] = [];
const check = (ok: boolean, what: string) => ok || failed.push(what);
const same = (a: unknown, b: unknown) => JSON.stringify(a) === JSON.stringify(b);

const names = ["hello-world", "api-auth", "api-rate*limit", "x[1]", "q?"];
const draft = (picked: Draft["dataset"]["picked"], patterns: Partial<Draft["dataset"]> = {}): Draft => {
  const d = emptyDraft();
  d.dataset = { ...d.dataset, name: "terminal-bench", version: "2.0", picked, ...patterns };
  return d;
};
const sent = (d: Draft) => {
  const ds = toConfig(d, {}).datasets[0];
  return { task_names: ds.task_names, exclude_task_names: ds.exclude_task_names, n_tasks: ds.n_tasks };
};

// All checked: no filter at all, as before.
check(same(sent(draft(null)), { task_names: null, exclude_task_names: null, n_tasks: null }), "all checked sends no filter");
check(same(sent(draft(undefined)), sent(draft(null))), "a draft saved before checkboxes sends no filter");
check(allState(null, names) === "all" && selectedLabel(null, names) === "5 of 5 selected", "All starts checked: 5 of 5 selected");

// A subset: exact names, escaped so each glob matches that task alone; patterns wait.
const two = setPicked(setPicked(setPicked(null, names, "hello-world", false), names, "x[1]", false), names, "q?", false);
check(same(two, ["api-auth", "api-rate*limit"]), "unchecking leaves the rest, in the dataset's order");
check(allState(two, names) === "some" && selectedLabel(two, names) === "2 of 5 selected", "some checked: All is mixed");
const subset = draft(two, { task_names: "hello-*", exclude_task_names: "slow_*", n_tasks: "3" });
check(same(sent(subset), { task_names: ["api-auth", "api-rate[*]limit"], exclude_task_names: null, n_tasks: null }), "a subset sends exact names; patterns are off");
check(draftErrors(subset, {}).length === 0 && !taskPickError(subset), "a subset is runnable");
check(same(sent(draft(["x[1]", "q?"])).task_names, ["x[[]1]", "q[?]"]), "[ and ? escaped");

// Patterns, while every task is checked, go as they did.
check(same(sent(draft(null, { task_names: "api-*, hello-world", exclude_task_names: "slow_*", n_tasks: "2" })), { task_names: ["api-*", "hello-world"], exclude_task_names: ["slow_*"], n_tasks: 2 }), "patterns with All checked");

// None checked: Run is off, with a message.
const none = toggleAll(null, names);
check(same(none, []) && allState(none, names) === "none" && selectedLabel(none, names) === "0 of 5 selected", "All unchecked: none");
check(taskPickError(draft(none)) === "Pick at least one task to run.", "none checked says why Run is off");
check(draftErrors(draft(none), {}).includes("Pick at least one task to run."), "none checked blocks the run");
// Never `task_names: []` (which hbench once read as every task, and now refuses): no dataset at all, nothing to run.
const noneCfg = toConfig(draft(none), {});
check(noneCfg.datasets.length === 0 && noneCfg.tasks.length === 0, "none checked sends nothing to run");
check(!JSON.stringify(noneCfg).includes('"task_names":[]'), "none checked never sends task_names: []");

// Names with a comma or a line break (a registry.json set) stay whole: the pick is a list end to end.
const odd = ["a, b", "c\nd", "e"];
const oddCfg = toConfig(draft(["a, b", "c\nd"]), {}).datasets[0];
check(same(oddCfg.task_names, ["a, b", "c\nd"]), "names with commas and line breaks go as they are");
const oddBack = fromConfig(toConfig(draft(["a, b", "c\nd"]), {}), {});
check(same(oddBack.dataset.picked, ["a, b", "c\nd"]) && oddBack.dataset.task_names === "", "and load back as they are");
check(same(prune(["a, b"], odd), ["a, b"]) && same(setPicked(["a, b"], odd, "e", true), ["a, b", "e"]), "and select as they are");

// The tri-state All: mixed or clear → every task; all → none. Checking the last one is "every task" again.
check(toggleAll(two, names) === null, "a mixed All checks every task");
check(toggleAll([], names) === null, "a clear All checks every task");
check(setPicked(two, names, ["hello-world", "x[1]", "q?"], true) === null, "checking the rest is All again");
check(allState(["not-in-this-version"], names) === "none", "names the set doesn't have don't count");

// Another version (or an old run) keeps only the tasks the set has.
check(same(prune(["api-auth", "gone"], names), ["api-auth"]), "prune drops unknown names");
const kept = ["api-auth"];
check(prune(kept, names) === kept && prune(null, names) === null, "prune leaves a good pick alone");
check(prune([...names, "gone"], names) === null, "a pick of every task is All");

// A loaded run: exact names come back as checkboxes, real patterns as patterns.
for (const n of [...names, "[!x]", "a]b"]) check(literalOf(globEscape(n)) === n, `round trip ${n}`);
check(literalOf("api-*") === null && literalOf("t?") === null && literalOf("[ab]") === null, "globs aren't names");
check(literalNames(["a", "b"]) !== null && literalNames(["a", "b*"]) === null && literalNames([]) === null, "literalNames");
const back = fromConfig(toConfig(subset, {}), {});
check(same(back.dataset.picked, two) && back.dataset.task_names === "", "a subset loads as checkboxes");
const globbed = fromConfig(toConfig(draft(null, { task_names: "api-*" }), {}), {});
check(globbed.dataset.picked === null && globbed.dataset.task_names === "api-*", "patterns load as patterns");
const capped = fromConfig(toConfig(draft(null, { task_names: "api-auth", n_tasks: "1" }), {}), {});
check(capped.dataset.picked === null && capped.dataset.task_names === "api-auth", "names with a max stay patterns");

// The filter box.
check(same(filterNames(names, "API"), ["api-auth", "api-rate*limit"]) && same(filterNames(names, " api  limit "), ["api-rate*limit"]) && filterNames(names, "") === names, "filter by words, any case");

if (failed.length) throw new Error(`task-pick.check failed: ${failed.join("; ")}`);
console.log("task-pick.check: ok");
