// The key an agent needs to reach its model, as New run asks for it. Pure functions, checked by
// credentials.check.ts. What the server knows comes from `GET /api/run/options` → `credentials`: the env vars any one
// of which lets each fixed-provider agent run (the preflight's list, src/agents/installed/mod.rs credential_envs), the
// API key vars of each provider the pick list offers, and which of those are set where `hbench view` runs. Names
// only: no value ever reaches the page.

import type { RunCredentials } from "../../lib/types";
import type { AgentDraft, Draft, KV } from "./form";
import { takesModel } from "./pick";

/** Names hbench treats as secrets (src/config.rs is_sensitive_key). */
const SECRET_NAME = /(KEY|SECRET|PASSWORD|CREDENTIAL|AUTH|TOKEN$|TOKEN[^S])/i;
export const isSecretName = (k: string) => SECRET_NAME.test(k);
const isTemplate = (v: string) => /^\$\{.+\}$/.test(v.trim());
/** A value a saved run's config withheld ("****", "sk-a****xyz"): loading that run brings back no usable key. */
export const isRedacted = (v: string) => /^.{0,4}\*{4}.{0,3}$/.test(v.trim());

/** A Claude subscription token instead of an API key (`claude setup-token`), for claude-code. */
export const SUBSCRIPTION = { token: "CLAUDE_CODE_OAUTH_TOKEN", force: "CLAUDE_FORCE_OAUTH" };

/** How the form names a key, and where to get one. Unknown names show as the variable itself. */
const KEYS: Record<string, { label: string; url?: string }> = {
  ANTHROPIC_API_KEY: { label: "Anthropic API key", url: "https://console.anthropic.com/settings/keys" },
  OPENAI_API_KEY: { label: "OpenAI API key", url: "https://platform.openai.com/api-keys" },
  GEMINI_API_KEY: { label: "Gemini API key", url: "https://aistudio.google.com/apikey" },
  GOOGLE_API_KEY: { label: "Google AI API key", url: "https://aistudio.google.com/apikey" },
  DEEPSEEK_API_KEY: { label: "DeepSeek API key", url: "https://platform.deepseek.com/api_keys" },
  MOONSHOT_API_KEY: { label: "Moonshot API key", url: "https://platform.moonshot.ai/console/api-keys" },
  XAI_API_KEY: { label: "xAI API key", url: "https://console.x.ai" },
  MISTRAL_API_KEY: { label: "Mistral API key", url: "https://console.mistral.ai/api-keys" },
  OPENROUTER_API_KEY: { label: "OpenRouter API key", url: "https://openrouter.ai/settings/keys" },
  [SUBSCRIPTION.token]: { label: "Claude subscription token" },
};
export const keyInfo = (name: string) => KEYS[name] ?? { label: name };

/** Providers whose models run without a key (a local Ollama). */
const KEYLESS = new Set(["ollama"]);

export interface KeyNeed {
  /** Any one of these lets the agent run; the first is the one the form asks for. */
  names: string[];
  /** The agent can't start without one: hbench's preflight refuses it. Otherwise only its trials would fail. */
  required: boolean;
}

/** The key an agent needs for its model, or null when it needs none the form can name (no model, a self-hosted
 * server, a provider the pick list doesn't know). */
export function keyNeed(a: AgentDraft, creds: RunCredentials | undefined): KeyNeed | null {
  if (!creds || !a.name || !takesModel(a.name) || a.server) return null;
  const fixed = creds.agents[a.name];
  if (fixed?.length) return { names: fixed, required: true };
  const provider = a.model.includes("/") ? a.model.split("/")[0].trim() : "";
  const names = creds.providers[provider];
  return names?.length && !KEYLESS.has(provider) ? { names, required: false } : null;
}

const typed = (env: KV[], name: string) => env.find((x) => x.k.trim() === name)?.v ?? "";
const usable = (v: string) => !!v.trim() && !isRedacted(v);

export type KeySource = { kind: "typed"; name: string } | { kind: "computer"; name: string } | { kind: "missing"; redacted: boolean };

/** Where the agent's key comes from: typed in the form (its env), this computer's environment, or nowhere. A typed
 * `${VAR}` reads VAR from that environment, so it counts only when VAR is set there. */
export function keySource(a: AgentDraft, need: KeyNeed, creds: RunCredentials): KeySource {
  let redacted = false;
  for (const name of need.names) {
    const v = typed(a.env, name);
    if (!v.trim()) continue;
    if (isRedacted(v)) {
      redacted = true;
      continue;
    }
    if (!isTemplate(v)) return { kind: "typed", name };
    const ref = v.trim().slice(2, -1).split(":-")[0];
    if (creds.set.includes(ref)) return { kind: "typed", name };
  }
  const onComputer = need.names.find((n) => creds.set.includes(n));
  return onComputer ? { kind: "computer", name: onComputer } : { kind: "missing", redacted };
}

/** The env rows with `name` set to `value` ("" removes it), keeping the others in place. */
export function withEnv(env: KV[], name: string, value: string): KV[] {
  const rest = env.filter((x) => x.k.trim() !== name);
  if (!value) return rest;
  const i = env.findIndex((x) => x.k.trim() === name);
  const row = { k: name, v: value };
  return i < 0 ? [...rest, row] : [...rest.slice(0, i), row, ...rest.slice(i)];
}

/** Whether the agent uses a Claude subscription token rather than an API key. */
export const usesSubscription = (a: AgentDraft) => usable(typed(a.env, SUBSCRIPTION.token)) || typed(a.env, SUBSCRIPTION.force).trim() !== "";

/** The error that keeps an agent from starting, if any: a required key that is neither typed nor set here. */
export function keyError(a: AgentDraft, creds: RunCredentials | undefined): string | undefined {
  const need = keyNeed(a, creds);
  if (!need?.required || !creds) return undefined;
  const src = keySource(a, need, creds);
  if (src.kind !== "missing") return undefined;
  return usesSubscription(a) ? `${a.name} needs a Claude subscription token.` : `${a.name} needs an ${keyInfo(need.names[0]).label}.`;
}

/** The draft as the browser keeps it between visits: rows holding a secret left out, `${VAR}` templates kept. A
 * key is typed again after the page is reloaded rather than sitting in localStorage. A row is dropped, not emptied:
 * an empty value would still be sent, and could hide the key set on this computer. */
export function persistable(d: Draft): Draft {
  const strip = (env: KV[]) => env.filter((x) => !(isSecretName(x.k) && x.v.trim() && !isTemplate(x.v)));
  return {
    ...d,
    agents: d.agents.map((a) => ({ ...a, env: strip(a.env), server: a.server && { ...a.server, key: isTemplate(a.server.key) ? a.server.key : "" } })),
    env: { ...d.env, env: strip(d.env.env) },
    verifier: { ...d.verifier, env: strip(d.verifier.env) },
  };
}
