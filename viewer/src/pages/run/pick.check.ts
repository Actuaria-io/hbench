// Check of New run's picks (not bundled into the app): from viewer/,
// `npx rolldown src/pages/run/pick.check.ts --platform node --format esm --file /tmp/pick.check.mjs && node /tmp/pick.check.mjs`.
import { cleanupOf, envKeyError, errorGroups, gitUrlError, hostsError, httpUrlError, isTypedModel, jobNameError, modelError, otherEnvKwargs, retryable, retryLists, retryPicks, takesModel, withCleanup, ERROR_LABELS } from "./pick";
import { DEFAULT_EXCLUDE, draftErrors, emptyDraft, fromConfig, newAgent, toConfig } from "./form";

const failed: string[] = [];
const check = (ok: boolean, what: string) => ok || failed.push(what);

// ---- models
const providers = [
  { id: "anthropic", models: ["claude-opus-5-5"] },
  { id: "openrouter", models: [] },
];
check(!isTypedModel("", providers), "the agent's default is on the list");
check(!isTypedModel("anthropic/claude-opus-5-5", providers), "a listed model is picked, not typed");
check(isTypedModel("openrouter/qwen/qwen3-coder", providers) && isTypedModel("opus", providers), "others are typed");
check(!modelError("openrouter/qwen/qwen3-coder") && !modelError("opus") && !modelError(""), "names and aliases pass");
check(!!modelError("gpt 5") && !!modelError("/gpt-5") && !!modelError("openai/"), "spaces and empty halves are refused");
check(!takesModel("oracle") && !takesModel("nop") && takesModel("claude-code"), "oracle and nop take no model");

// ---- retries: the same lists hbench reads (RetryConfig::should_retry), as checkboxes and back
const kinds = retryable(["AgentTimeoutError", "ApiRateLimitError", "CancelledError", "RuntimeError"]);
check(!kinds.includes("CancelledError"), "a cancelled run is never offered for retry");
let p = retryPicks("", "AgentTimeoutError, OldError", kinds);
check(p.others && p.retried.join() === "ApiRateLimitError,RuntimeError", "no include list: everything not excluded is retried");
let l = retryLists(["ApiRateLimitError"], true, kinds, "", "AgentTimeoutError, OldError");
check(l.include === "" && l.exclude === "AgentTimeoutError, RuntimeError, OldError", "clearing one excludes it; an unknown name stays excluded");
l = retryLists(["ApiRateLimitError"], false, kinds, "", l.exclude);
check(l.include === "ApiRateLimitError", "'errors not listed' off: an include list of the checked ones");
p = retryPicks(l.include, l.exclude, kinds);
check(!p.others && p.retried.join() === "ApiRateLimitError", "and it reads back the same");
p = retryPicks("", DEFAULT_EXCLUDE, retryable(Object.keys(ERROR_LABELS)));
check(p.others && !p.retried.includes("AgentTimeoutError") && p.retried.includes("ApiRateLimitError"), "the default lists: timeouts aren't retried, rate limits are");
const groups = errorGroups(["ApiRateLimitError", "Mystery", "AgentTimeoutError"]);
check(groups.map((g) => g.group).join() === "Model provider,Agent,Other" && groups[2].kinds[0] === "Mystery", "errors are grouped; unknown ones under Other");

// ---- what happens to a trial's containers
check(cleanupOf({ delete: true, kwargs: "" }) === "remove" && cleanupOf({ delete: false, kwargs: "" }) === "keep-images", "delete on or off");
check(cleanupOf({ delete: true, kwargs: '{"keep_containers": true}' }) === "keep", "keep_containers wins");
let e = withCleanup({ delete: true, kwargs: '{"x": 1}' }, "keep");
check(e.delete && JSON.parse(e.kwargs).keep_containers === true && JSON.parse(e.kwargs).x === 1, "keep sets keep_containers and keeps other kwargs");
e = withCleanup(e, "keep-images");
check(!e.delete && JSON.parse(e.kwargs).keep_containers === undefined && otherEnvKwargs(e.kwargs).join() === "x", "keep-images clears it");
check(withCleanup({ delete: true, kwargs: '{"keep_containers": true}' }, "remove").kwargs === "", "no kwargs left: empty");

// ---- typed values
check(!hostsError("api.example.com, *.pypi.org, 10.0.0.1, 10.0.0.0/8, ::1"), "hosts, wildcards, IPs and CIDRs pass");
for (const bad of ["https://x.com", "x.com:443", "a.*.com", "x.com/path", "-bad.com", "10.0.0.0/40"]) check(!!hostsError(bad), `${bad} is refused`);
check(!envKeyError("OPENAI_API_KEY") && !!envKeyError("1X") && !!envKeyError("A-B") && !envKeyError(""), "env var names");
check(!jobNameError("opus-vs-gpt_1.2") && !jobNameError("") && !!jobNameError("../x") && !!jobNameError("a/b") && !!jobNameError(".hidden"), "run names name a folder");
check(!gitUrlError("https://github.com/org/t.git") && !gitUrlError("git@github.com:org/t.git") && !!gitUrlError("github.com/org/t"), "git addresses");
check(!httpUrlError("https://x.com/registry.json") && !!httpUrlError("x.com/registry.json"), "registry URLs");

// ---- the draft refuses what the fields flag, and the config round-trips the picks
const d = emptyDraft();
d.dataset.name = "terminal-bench";
d.dataset.version = "2.0";
d.agents = [{ ...newAgent("claude-code"), model: "gpt 5", n_concurrent: "9", extra_allowed_hosts: "https://x.com", env: [{ k: "1X", v: "" }] }];
d.job.job_name = "a/b";
const errs = draftErrors(d, {});
check(errs.length === 5, `five problems flagged, got: ${errs.join(" | ")}`);
const g = emptyDraft();
g.dataset.name = "terminal-bench";
g.dataset.version = "2.0";
const kept = withCleanup(g.env, "keep");
g.env.delete = kept.delete;
g.env.kwargs = kept.kwargs;
const lists = retryLists(["ApiRateLimitError"], false, kinds, "", "");
g.retry.include_exceptions = lists.include;
g.retry.exclude_exceptions = lists.exclude;
const back = fromConfig(toConfig(g, {}), {});
check(cleanupOf(back.env) === "keep", "the container choice survives Load");
check(retryPicks(back.retry.include_exceptions, back.retry.exclude_exceptions, kinds).retried.join() === "ApiRateLimitError", "the retry picks survive Load");
check(draftErrors(back, {}).length === 0, "and the loaded draft is valid");

if (failed.length) throw new Error(`pick.check failed: ${failed.join("; ")}`);
console.log("pick.check: ok");
