// What New run (and the analysis forms) offer as picks instead of typed text, and the checks on what is still typed.
// Pure functions, checked by pick.check.ts. The lists come from `GET /api/run/options`: `providers` and
// `suggested_models` (the `hbench run` wizard's, src/wizard.rs) and `error_kinds` (src/env.rs ErrorKind).

export interface Provider {
  id: string;
  models: string[];
}

/** Agents that take no model at all. */
const NO_MODEL = new Set(["oracle", "nop"]);
export const takesModel = (agent: string) => !NO_MODEL.has(agent);

/** Every `provider/model` the pick list offers. */
export const listedModels = (providers: Provider[]) => providers.flatMap((p) => p.models.map((m) => `${p.id}/${m}`));

/** A model the pick list doesn't hold, so it shows as typed ("Other model"). "" is the agent's default: listed. */
export const isTypedModel = (model: string, providers: Provider[]) => !!model.trim() && !listedModels(providers).includes(model.trim());

/** What's wrong with a typed model name, if anything. Bare names and aliases are fine: some agents take them. */
export function modelError(model: string): string | undefined {
  const m = model.trim();
  if (!m) return undefined;
  if (/\s/.test(m)) return "A model name has no spaces, e.g. openrouter/qwen/qwen3-coder.";
  if (m.startsWith("/") || m.endsWith("/")) return "Write it as provider/model, e.g. openrouter/qwen/qwen3-coder.";
  return undefined;
}

// ---------------------------------------------------------------- retries

const list = (s: string) =>
  s
    .split(/[,\n]/)
    .map((x) => x.trim())
    .filter(Boolean);

/** Never retried whatever the lists say (RetryConfig::should_retry), so not offered. */
const NEVER_RETRIED = new Set(["CancelledError"]);
export const retryable = (kinds: string[]) => kinds.filter((k) => !NEVER_RETRIED.has(k));

/**
 * The retry lists as picks: which listed errors are retried, and whether errors not listed are (`others`, which
 * is what an empty include list means). An error is retried when it isn't excluded and, if there is an include
 * list, is on it.
 */
export function retryPicks(include: string, exclude: string, kinds: string[]): { retried: string[]; others: boolean } {
  const inc = list(include);
  const exc = list(exclude);
  const others = inc.length === 0;
  return { retried: kinds.filter((k) => !exc.includes(k) && (others || inc.includes(k))), others };
}

/**
 * The picks back as the include and exclude lists. Names not in `kinds` (from an older config) stay on the list
 * they were on. With `others` off and nothing retried there is no list that says so: the caller doesn't offer it.
 */
export function retryLists(retried: string[], others: boolean, kinds: string[], include: string, exclude: string): { include: string; exclude: string } {
  const unknownInc = list(include).filter((n) => !kinds.includes(n));
  const unknownExc = list(exclude).filter((n) => !kinds.includes(n));
  const off = kinds.filter((k) => !retried.includes(k));
  return {
    include: others ? "" : [...kinds.filter((k) => retried.includes(k)), ...unknownInc].join(", "),
    exclude: [...off, ...unknownExc].join(", "),
  };
}

/** Each error name in plain words, and the group it shows in. A name not here shows as itself under "Other". */
export const ERROR_LABELS: Record<string, [group: string, label: string]> = {
  ApiRateLimitError: ["Model provider", "Rate limited"],
  ApiOverloadedError: ["Model provider", "Provider overloaded"],
  ApiInternalServerError: ["Model provider", "Provider server error"],
  ApiConnectionError: ["Model provider", "Couldn't reach the provider"],
  ApiConnectionClosedError: ["Model provider", "Connection closed mid-answer"],
  ApiResponseStalledError: ["Model provider", "Answer stalled"],
  NetworkConnectionError: ["Model provider", "Network connection failed"],
  ApiBadRequestError: ["Model provider", "Request refused as malformed"],
  ApiUsageLimitError: ["Model provider", "Usage limit or quota reached"],
  ApiProviderResourceNotFoundError: ["Model provider", "Provider resource not found"],
  ModelNotFoundError: ["Model provider", "Model not found"],
  UnsupportedModelParametersError: ["Model provider", "Model rejected a setting"],
  ContextWindowExceededError: ["Model provider", "Context window full"],
  OutputTokenExceededError: ["Model provider", "Answer too long"],
  UnknownApiError: ["Model provider", "Other provider error"],
  AgentSetupError: ["Agent", "Agent install failed"],
  AgentSetupTimeoutError: ["Agent", "Agent install ran out of time"],
  AgentTimeoutError: ["Agent", "Agent ran out of time"],
  NonZeroAgentExitCodeError: ["Agent", "Agent exited with an error"],
  AgentAuthenticationError: ["Agent", "Agent's key refused"],
  AgentSafetyRefusalError: ["Agent", "Model refused for safety"],
  EnvironmentError: ["Container", "Container error"],
  EnvironmentStartError: ["Container", "Container didn't start"],
  EnvironmentStartTimeoutError: ["Container", "Container start ran out of time"],
  HealthcheckError: ["Container", "Health check failed"],
  AddTestsDirError: ["Checks", "Couldn't copy the checks in"],
  DownloadVerifierDirError: ["Checks", "Couldn't copy the check results out"],
  VerifierTimeoutError: ["Checks", "Checks ran out of time"],
  VerifierOutputParseError: ["Checks", "Couldn't read the checks' output"],
  RewardFileEmptyError: ["Checks", "Checks wrote an empty score"],
  RewardFileNotFoundError: ["Checks", "Checks wrote no score"],
  RegradeError: ["Checks", "Regrade failed"],
  RuntimeError: ["Other", "Unexpected error"],
  TimeoutError: ["Other", "Another step ran out of time"],
};

/** `kinds` in groups, in the order of ERROR_LABELS' groups; kinds it doesn't know go last, under "Other". */
export function errorGroups(kinds: string[]): { group: string; kinds: string[] }[] {
  const order = [...new Set(Object.values(ERROR_LABELS).map(([g]) => g))];
  const groups = new Map(order.map((g) => [g, [] as string[]]));
  for (const k of kinds) groups.get(ERROR_LABELS[k]?.[0] ?? "Other")!.push(k);
  return [...groups].filter(([, ks]) => ks.length).map(([group, ks]) => ({ group, kinds: ks }));
}

// ---------------------------------------------------------------- what happens to a trial's containers

export type Cleanup = "remove" | "keep-images" | "keep";

const objOf = (json: string): Record<string, unknown> => {
  try {
    const v = json.trim() ? JSON.parse(json) : {};
    return v && typeof v === "object" && !Array.isArray(v) ? v : {};
  } catch {
    return {};
  }
};

/**
 * `environment.delete` and the `keep_containers` kwarg as one choice (DockerEnvironment::stop in src/env.rs):
 * stop and keep the containers, remove them but keep the images, or remove containers, images and volumes.
 */
export function cleanupOf(env: { delete: boolean; kwargs: string }): Cleanup {
  const k = objOf(env.kwargs).keep_containers;
  if (k === true || k === "true") return "keep";
  return env.delete ? "remove" : "keep-images";
}

export function withCleanup(env: { delete: boolean; kwargs: string }, c: Cleanup): { delete: boolean; kwargs: string } {
  const kw = objOf(env.kwargs);
  delete kw.keep_containers;
  if (c === "keep") kw.keep_containers = true;
  return { delete: c !== "keep-images", kwargs: Object.keys(kw).length ? JSON.stringify(kw, null, 2) : "" };
}

/** Environment kwargs other than `keep_containers` (which hbench reads; it reads no others). */
export const otherEnvKwargs = (json: string) => Object.keys(objOf(json)).filter((k) => k !== "keep_containers");

// ---------------------------------------------------------------- typed values that stay typed

const LABEL = /^[a-z0-9](?:[a-z0-9-]{0,61}[a-z0-9])?$/;
const IPV4 = /^(\d{1,3})\.(\d{1,3})\.(\d{1,3})\.(\d{1,3})$/;
const isIp = (s: string) => {
  const m = IPV4.exec(s);
  if (m) return m.slice(1).every((x) => Number(x) <= 255);
  return s.includes(":") && /^[0-9a-f:.]+$/.test(s);
};

/** The allowed-hosts rules of src/task.rs normalize_hosts: hostnames, `*.suffix`, IPs and CIDRs, no URLs or ports. */
export function hostsError(s: string): string | undefined {
  for (const raw of list(s)) {
    const h = raw.toLowerCase().replace(/\.+$/, "");
    const hint = "Use host names like api.example.com or *.example.com, IP addresses or CIDR ranges.";
    if (h.includes("/")) {
      const [addr, bits] = h.split("/", 2);
      if (!isIp(addr) || !/^\d+$/.test(bits) || Number(bits) > (addr.includes(":") ? 128 : 32)) return `"${raw}" isn't a host. ${hint}`;
      continue;
    }
    if (isIp(h)) continue;
    if (h.includes(":") || h.includes("[")) return `"${raw}" has a port or a scheme. ${hint}`;
    const name = h.startsWith("*.") ? h.slice(2) : h;
    if (name.includes("*")) return `"${raw}": a wildcard goes only at the start, as *.example.com.`;
    if (!name || !name.split(".").every((l) => LABEL.test(l))) return `"${raw}" isn't a host. ${hint}`;
  }
  return undefined;
}

/** An environment variable's name. */
export function envKeyError(k: string): string | undefined {
  return k.trim() && !/^[A-Za-z_][A-Za-z0-9_]*$/.test(k.trim()) ? "Letters, digits and _ only, not starting with a digit." : undefined;
}

/** A job name names its folder under the jobs folder. */
export function jobNameError(s: string): string | undefined {
  const n = s.trim();
  if (!n) return undefined;
  if (n.length > 100) return "At most 100 characters.";
  return /^[A-Za-z0-9][A-Za-z0-9._-]*$/.test(n) ? undefined : "Letters, digits, . _ and - only (it names a folder).";
}

/** A git repository's address: a URL, or scp-style `git@host:org/repo.git`. */
export function gitUrlError(s: string): string | undefined {
  const u = s.trim();
  if (!u) return undefined;
  return /^(https?|ssh|git|file):\/\/\S+$/.test(u) || /^[\w.-]+@[\w.-]+:\S+$/.test(u) ? undefined : "Give the repository's address, e.g. https://github.com/org/tasks.git.";
}

/** A registry.json's URL. */
export function httpUrlError(s: string): string | undefined {
  const u = s.trim();
  if (!u) return undefined;
  return /^https?:\/\/\S+$/.test(u) ? undefined : "Give a web address starting with https://.";
}

/** A number within the bounds an agent option declares. */
export function boundsError(n: number, min?: number, max?: number): string | undefined {
  if (min != null && n < min) return `Must be at least ${min}.`;
  if (max != null && n > max) return `Must be at most ${max}.`;
  return undefined;
}
