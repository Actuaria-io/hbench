// What the share page reads (src/viewer/share.rs answers it) and which step each way of sharing is at.

/** A program a way of sharing needs: where it is on this machine (null: not here) and where to get it. */
export interface Tool {
  path: string | null;
  site: string;
}

export interface ShareTools {
  cloudflared: Tool & { installable: boolean };
  orca: Tool;
  /** `signed_in` is null when Claude Code didn't say; `install` is the command that installs it here. */
  claude: Tool & { signed_in?: boolean | null; artifacts_off?: boolean; install: string };
}

export interface ShareState {
  /** Whether the job has results to make a report from. */
  ready: boolean;
  bytes: number | null;
  /** `checked`: the link was seen to open before it was shown. */
  tunnel: { url: string; started_at: string; checked?: boolean } | null;
  orca: { url: string; shared_at: string; updated_at: string; expires_at: string | null } | null;
}

/** A link that is out, as `GET /api/share/links` lists it. */
export interface SharedLink {
  kind: "tunnel" | "orca";
  /** What names it when revoking: the job for a public link, its share folder for an Orca artifact. */
  id: string;
  job: string;
  /** The jobs folder the job was shared from, when it was recorded. */
  folder: string | null;
  /** Whether the job is one this app shows now. */
  here: boolean;
  url: string;
  shared_at: string;
  expires_at: string | null;
  expired: boolean;
}

/** When a link stops working by itself. */
export function endsWhen(link: SharedLink, now = Date.now()): string {
  if (link.kind === "tunnel") return "when the app closes";
  if (link.expired) return "expired";
  return expiresIn(link.expires_at, now) || "—";
}

/** What `POST .../share/claude` answers: the report's file and the command that has Claude Code publish it. */
export interface ClaudeHandoff {
  file: string;
  command: string;
}

export type ClaudeStep = "install" | "sign-in" | "turn-on" | "ready";

/**
 * What stands between this machine and a Claude Code artifact, first thing first. Only a clear "not signed in" asks
 * for a sign-in: when Claude Code didn't say, the command is offered and Claude Code says so itself.
 */
export function claudeStep(tool: ShareTools["claude"]): ClaudeStep {
  if (!tool.path) return "install";
  if (tool.signed_in === false) return "sign-in";
  if (tool.artifacts_off) return "turn-on";
  return "ready";
}

/** "in 30 days", "tomorrow", "today"; "" when there is no date or it has passed. */
export function expiresIn(iso: string | null | undefined, now = Date.now()): string {
  const t = iso ? Date.parse(iso) : NaN;
  if (!Number.isFinite(t) || t <= now) return "";
  const days = Math.round((t - now) / 86_400_000);
  return days === 0 ? "today" : days === 1 ? "tomorrow" : `in ${days} days`;
}
