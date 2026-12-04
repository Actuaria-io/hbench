// Checks for credentials.ts (not bundled): `npx tsx src/pages/run/credentials.check.ts` from viewer/.
import type { RunCredentials } from "../../lib/types";
import { isRedacted, keyError, keyNeed, keySource, persistable, usesSubscription, withEnv } from "./credentials";
import { emptyDraft, newAgent } from "./form";

const check = (ok: boolean, what: string) => {
  if (!ok) throw new Error(`credentials.ts: ${what}`);
};

const creds: RunCredentials = {
  agents: { "claude-code": ["ANTHROPIC_API_KEY", "ANTHROPIC_AUTH_TOKEN", "CLAUDE_CODE_OAUTH_TOKEN", "ANTHROPIC_BASE_URL"] },
  providers: { anthropic: ["ANTHROPIC_API_KEY"], openai: ["OPENAI_API_KEY"], ollama: ["OLLAMA_API_KEY"] },
  set: [],
};
const agent = (name: string, model = "", env: { k: string; v: string }[] = []) => ({ ...newAgent(name), model, env });

// What each agent needs.
check(keyNeed(agent("claude-code", "anthropic/claude-opus-5-5"), creds)?.required === true, "claude-code's key is required");
check(keyNeed(agent("terminus-2", "openai/gpt-6-luna"), creds)?.names[0] === "OPENAI_API_KEY", "a provider model asks for its provider's key");
check(keyNeed(agent("terminus-2", "openai/gpt-6-luna"), creds)?.required === false, "and does not block the run");
check(keyNeed(agent("terminus-2", "ollama/llama3"), creds) === null, "a local Ollama needs no key");
check(keyNeed(agent("oracle"), creds) === null, "an agent without a model needs no key");
check(keyNeed({ ...agent("terminus-2", "my-model"), server: { url: "http://localhost:8000", key: "", served_by: "" } }, creds) === null, "a self-hosted server has its own key field");
check(keyNeed(agent("claude-code"), undefined) === null, "nothing is asked before the options load");

// Where the key comes from.
const cc = (env: { k: string; v: string }[]) => agent("claude-code", "anthropic/claude-opus-5-5", env);
const need = keyNeed(cc([]), creds)!;
check(keySource(cc([]), need, creds).kind === "missing", "no key anywhere");
check(keyError(cc([]), creds) === "claude-code needs an Anthropic API key.", "and the run is blocked");
check(keySource(cc([{ k: "ANTHROPIC_API_KEY", v: "sk-ant-1" }]), need, creds).kind === "typed", "a typed key");
check(keyError(cc([{ k: "ANTHROPIC_API_KEY", v: "sk-ant-1" }]), creds) === undefined, "lets the run start");
check(keySource(cc([{ k: "CLAUDE_CODE_OAUTH_TOKEN", v: "sk-ant-oat-1" }]), need, creds).kind === "typed", "any accepted variable counts");
const onComputer = { ...creds, set: ["ANTHROPIC_API_KEY"] };
check(keySource(cc([]), need, onComputer).kind === "computer", "a key set on this computer");
check(keyError(cc([]), onComputer) === undefined, "lets the run start");
check(keySource(cc([{ k: "ANTHROPIC_API_KEY", v: "${MY_KEY}" }]), need, creds).kind === "missing", "a template whose variable is not set is no key");
check(keySource(cc([{ k: "ANTHROPIC_API_KEY", v: "${ANTHROPIC_API_KEY}" }]), need, onComputer).kind === "typed", "a template whose variable is set is one");
const loaded = keySource(cc([{ k: "ANTHROPIC_API_KEY", v: "sk-a****xyz" }]), need, creds);
check(loaded.kind === "missing" && loaded.redacted, "a loaded run's hidden key is no key, and says so");
check(isRedacted("****") && isRedacted("sk-a****xyz") && !isRedacted("sk-ant-api03-abc"), "hidden copies are told from keys");

// A Claude subscription instead of an API key.
const sub = cc([{ k: "CLAUDE_FORCE_OAUTH", v: "1" }]);
check(usesSubscription(sub), "the subscription switch");
check(keyError(sub, creds) === "claude-code needs a Claude subscription token.", "asks for the token");

// Editing the rows.
const rows = [{ k: "A", v: "1" }, { k: "ANTHROPIC_API_KEY", v: "old" }, { k: "B", v: "2" }];
check(JSON.stringify(withEnv(rows, "ANTHROPIC_API_KEY", "new")) === JSON.stringify([{ k: "A", v: "1" }, { k: "ANTHROPIC_API_KEY", v: "new" }, { k: "B", v: "2" }]), "a key is replaced in place");
check(withEnv(rows, "ANTHROPIC_API_KEY", "").length === 2, "and removed when emptied");
check(withEnv([], "X_API_KEY", "v")[0].k === "X_API_KEY", "or added");

// What the browser keeps.
const d = emptyDraft();
d.agents[0] = cc([{ k: "ANTHROPIC_API_KEY", v: "sk-ant-1" }, { k: "DEBUG", v: "1" }, { k: "OPENAI_API_KEY", v: "${OPENAI_API_KEY}" }]);
d.agents[0].server = { url: "http://localhost:8000", key: "secret", served_by: "" };
d.env.env = [{ k: "GH_TOKEN", v: "ghp-1" }, { k: "LANG", v: "C" }];
d.verifier.env = [{ k: "JUDGE_API_KEY", v: "j-1" }];
const kept = JSON.stringify(persistable(d));
for (const secret of ["sk-ant-1", "secret", "ghp-1", "j-1"]) check(!kept.includes(`"${secret}"`), `${secret} is not kept`);
check(kept.includes('"DEBUG"') && kept.includes('"LANG"') && kept.includes("${OPENAI_API_KEY}"), "the rest is");
check(d.agents[0].env.length === 3, "the draft itself is not changed");

console.log("credentials.ts ok");
