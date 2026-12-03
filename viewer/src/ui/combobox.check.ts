// Check of the searchable pick list's filtering (not bundled into the app): from viewer/,
// `npx rolldown src/ui/combobox.check.ts --platform node --format esm --file /tmp/combobox.check.mjs && node /tmp/combobox.check.mjs`.
import { filterOptions, highlight, matches, moveActive, searchable, SEARCH_FROM } from "./combobox-filter";
import { modelOptions } from "../pages/run/ModelPicker";

const failed: string[] = [];
const check = (ok: boolean, what: string) => ok || failed.push(what);

const opts = [
  { value: "", label: "Agent's default model" },
  { value: "anthropic/claude-opus-5-5", label: "anthropic/claude-opus-5-5", group: "anthropic" },
  { value: "anthropic/claude-haiku-5-5", label: "anthropic/claude-haiku-5-5", group: "anthropic" },
  { value: "openai/gpt-6.1-sol", label: "openai/gpt-6.1-sol", group: "openai" },
  { value: "mistral/devstral-latest", label: "mistral/devstral-latest", group: "mistral" },
  { value: "other", label: "Other model…" },
];

// Filtering: case-insensitive substrings of the label or the group, order kept, groups as headers.
const all = filterOptions(opts, "");
check(all.length === 5 && all.flatMap((s) => s.options).length === opts.length, "an empty query shows everything");
check(all.map((s) => s.group ?? "-").join() === "-,anthropic,openai,mistral,-", "groups stay in order, one header each");
check(filterOptions(opts, "  ").flatMap((s) => s.options).length === opts.length, "blanks are an empty query");
const opus = filterOptions(opts, "OPUS");
check(opus.length === 1 && opus[0].group === "anthropic" && opus[0].options[0].value === "anthropic/claude-opus-5-5", "case-insensitive substring, under its header");
check(filterOptions(opts, "5-5").flatMap((s) => s.options).length === 2, "a match anywhere in the label");
const byGroup = filterOptions([{ value: "x", label: "Rate limited", group: "Model provider" }, { value: "y", label: "Agent ran out of time", group: "Agent" }], "provider");
check(byGroup.length === 1 && byGroup[0].options[0].value === "x", "the group's name matches its options");
check(filterOptions(opts, "zzz").length === 0, "nothing fits: no sections (the list says No matches)");
check(matches(opts[5], "other") && !matches(opts[5], "opus"), "Other model… is found by name");

// Highlights: every occurrence, case kept.
const h = highlight("anthropic/claude-Opus", "o");
check(h.filter((p) => p.hit).length === 2 && h.map((p) => p.text).join("") === "anthropic/claude-Opus", "every match marked, text unchanged");
check(highlight("abc", "").length === 1 && !highlight("abc", "")[0].hit, "no query, no marks");
check(highlight("aaa", "aa").filter((p) => p.hit).length === 1, "matches don't overlap");

// Arrow keys wrap; with no rows there's no active one.
check(moveActive(-1, 1, 3) === 0 && moveActive(-1, -1, 3) === 2, "the first arrow lands on an end");
check(moveActive(2, 1, 3) === 0 && moveActive(0, -1, 3) === 2 && moveActive(1, 1, 3) === 2, "arrows wrap");
check(moveActive(0, 1, 0) === -1, "no rows, nothing active");

// Short lists stay plain selects.
check(!searchable(SEARCH_FROM) && searchable(SEARCH_FROM + 1), "search from eleven options");

// The model picker's list: default first, provider groups, Other model… last, the suggestion marked.
const m = modelOptions([{ id: "anthropic", models: ["claude-opus-5-5"] }, { id: "openai", models: ["gpt-6.1-sol"] }], "openai/gpt-6.1-sol");
check(m[0].value === "" && m[m.length - 1].label === "Other model…" && m[1].group === "anthropic", "model list order");
check(m.find((o) => o.value === "openai/gpt-6.1-sol")?.label === "openai/gpt-6.1-sol (suggested)", "the suggestion is marked");
check(filterOptions(m, "suggested").flatMap((s) => s.options).length === 1, "and can be searched for");

if (failed.length) throw new Error(`combobox.check failed: ${failed.join("; ")}`);
console.log("combobox.check: ok");
