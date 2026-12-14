// Round-trip check for form.ts (not bundled): `npx tsx src/pages/run/form.check.ts` from viewer/.
import { draftErrors, emptyDraft, fromConfig, hasSource, newAgent, toConfig, versionError, type AgentDraft } from "./form";
import type { AgentServers, KwargSpec } from "../../lib/types";

const d = emptyDraft();
d.dataset.name = "terminal-bench";
d.dataset.version = "2.0";
d.agents[0] = { ...newAgent("aider"), model: "openai/gpt-5", kwargs: { thinking_tokens: "2000", cache_prompts: "true" }, custom: [{ k: "x", v: "[1]" }] };
const specs: Record<string, KwargSpec[]> = { aider: [{ key: "thinking_tokens", kind: "int" }, { key: "cache_prompts", kind: "bool" }] };
const c = toConfig(d, specs);
console.assert(c.agents[0].kwargs.thinking_tokens === 2000 && c.agents[0].kwargs.cache_prompts === true && c.agents[0].kwargs.x[0] === 1, "kwargs typed");
const back = fromConfig(c, specs);
console.assert(back.dataset.name === "terminal-bench" && back.agents[0].kwargs.thinking_tokens === "2000" && back.agents[0].custom[0].k === "x", "round trip");
console.assert(draftErrors(emptyDraft(), {}).includes("Name a registry dataset."), "source required");
const noVersion = emptyDraft();
noVersion.dataset.name = "terminal-bench";
console.assert(!hasSource(emptyDraft()) && hasSource(noVersion), "a named dataset is a source");
console.assert(draftErrors(noVersion, {}).length === 1 && !!versionError(noVersion), "the default registry needs a version");
noVersion.dataset.registry_url = "https://example.com/registry.json";
console.assert(draftErrors(noVersion, {}).length === 0, "a registry.json dataset may leave the version out");
// A self-hosted server: the model, env and options that point each agent at it (as /api/run/options says), and back.
const openai = { model_prefix: "openai/", base_url_env: "OPENAI_BASE_URL", v1: true, api_key_env: "OPENAI_API_KEY", kwargs: [], from_host: false };
const servers: AgentServers = {
  codex: openai,
  "terminus-2": { ...openai, from_host: true },
  "nemo-agent": { ...openai, kwargs: [["llm_type", "openai"]] },
  "cline-cli": { ...openai, model_prefix: "openai:" },
  "claude-code": { ...openai, model_prefix: "", base_url_env: "ANTHROPIC_BASE_URL", v1: false, api_key_env: "ANTHROPIC_API_KEY" },
  "cursor-cli": null,
  oracle: null,
};
const sh = emptyDraft();
sh.dataset.name = "terminal-bench";
sh.dataset.version = "2.0";
const on = (name: string, model = "qwen3-coder") => ({ ...newAgent(name), model, server: { url: "localhost:8080/v1", key: "", served_by: "tensorfold" }, env: [{ k: "FOO", v: "1" }] });
const cfg = (a: AgentDraft) => toConfig({ ...sh, agents: [a] }, {}, servers).agents[0];
const a0 = cfg(on("codex"));
console.assert(a0.model_name === "openai/qwen3-coder" && a0.model_served_by === "tensorfold", "server model");
console.assert(a0.env.OPENAI_BASE_URL === "http://host.docker.internal:8080/v1" && a0.env.OPENAI_API_KEY === "no-key" && a0.env.FOO === "1", "server env");
const shb = fromConfig({ agents: [a0] }, {}, servers).agents[0];
console.assert(shb.server?.url === "http://localhost:8080" && shb.model === "qwen3-coder" && shb.server.served_by === "tensorfold" && shb.env.length === 1, "server round trip");
console.assert(cfg(on("some-new-agent")).model_name === "openai/qwen3-coder", "an agent the list doesn't name is pointed at OpenAI's API");
console.assert(cfg(on("terminus-2")).env.OPENAI_BASE_URL === "http://localhost:8080/v1", "an agent that calls the model from this machine keeps its loopback");
console.assert(cfg(on("cline-cli")).model_name === "openai:qwen3-coder", "cline names a model provider:model");
const nemo = cfg(on("nemo-agent"));
console.assert(nemo.kwargs.llm_type === "openai", "the options a server needs are set");
console.assert(cfg({ ...on("nemo-agent"), custom: [{ k: "llm_type", v: "litellm" }] }).kwargs.llm_type === "litellm", "unless the form sets them");
const nemoBack = fromConfig({ agents: [nemo] }, {}, servers).agents[0];
console.assert(!!nemoBack.server && !nemoBack.custom.length && !Object.keys(nemoBack.kwargs).length, "and they are not loaded as the form's own");
const cursor = cfg(on("cursor-cli", "x/y"));
console.assert(cursor.model_name === "x/y" && !("OPENAI_BASE_URL" in cursor.env), "an agent that can't take a server ignores one");
const cc = cfg({ ...on("claude-code"), server: { url: "http://gpu.lan:8000", key: "k", served_by: "" } });
console.assert(cc.model_name === "qwen3-coder" && cc.env.ANTHROPIC_BASE_URL === "http://gpu.lan:8000" && cc.env.ANTHROPIC_API_KEY === "k" && !("model_served_by" in cc), "claude-code server");
const loaded = (model_name: string, env: Record<string, string>) => fromConfig({ agents: [{ name: "claude-code", model_name, env }] }, {}, servers).agents[0];
const gpu = { ANTHROPIC_BASE_URL: "http://gpu.lan:8000", ANTHROPIC_API_KEY: "k" };
for (const m of ["qwen3-coder", "mlx-community/Qwen3", "/models/q.gguf"]) {
  const a = loaded(m, gpu);
  console.assert(a.model === m && a.server?.url === "http://gpu.lan:8000" && a.server.key === "k" && !a.env.length, `claude-code server round trip: ${m}`);
}
console.assert(loaded("anthropic/qwen3-coder", gpu).model === "qwen3-coder", "an older run's prefix comes off");
console.assert(loaded("openrouter/anthropic/claude-x", { ANTHROPIC_BASE_URL: "http://gw", ANTHROPIC_AUTH_TOKEN: "t" }).server === null, "a gateway with its own credential is not a server");
sh.agents[0] = on("codex", "");
console.assert(draftErrors(sh, {}, servers).includes("Pick the model the server serves."), "server model required");
sh.agents[0] = on("oracle", "");
console.assert(toConfig(sh, {}, servers).agents[0].model_name === null && draftErrors(sh, {}, servers).length === 0, "oracle ignores a server");
console.log("form.ts ok");
