// Check of the share page's steps (not bundled into the app): from viewer/,
// `npx rolldown src/pages/job/share-view.check.ts --platform node --format esm --file /tmp/share-view.check.mjs && node /tmp/share-view.check.mjs`.
import { claudeStep, endsWhen, expiresIn, type SharedLink } from "./share-view";

const failed: string[] = [];
const check = (ok: boolean, what: string) => ok || failed.push(what);

const tool = { path: "/usr/local/bin/claude", site: "", install: "" };
check(claudeStep({ ...tool, path: null, signed_in: true }) === "install", "no program: install comes first");
check(claudeStep({ ...tool, signed_in: false, artifacts_off: true }) === "sign-in", "sign-in comes before the setting");
check(claudeStep({ ...tool, signed_in: true, artifacts_off: true }) === "turn-on", "artifacts turned off is said");
check(claudeStep({ ...tool, signed_in: true, artifacts_off: false }) === "ready", "signed in with artifacts on is ready");
check(claudeStep({ ...tool, signed_in: null }) === "ready" && claudeStep(tool) === "ready", "an unknown sign-in doesn't block the command");

const now = Date.parse("2026-01-01T00:00:00Z");
check(expiresIn("2026-01-31T00:00:00Z", now) === "in 30 days", "days are counted");
check(expiresIn("2026-01-02T06:00:00Z", now) === "tomorrow" && expiresIn("2026-01-01T06:00:00Z", now) === "today", "the last two days have names");
check(expiresIn("2025-12-31T00:00:00Z", now) === "" && expiresIn(null, now) === "" && expiresIn("soon", now) === "", "no date and a past date say nothing");

const link: SharedLink = { kind: "orca", id: "j-abc", job: "j", folder: "/jobs", here: true, url: "https://x", shared_at: "2026-01-01T00:00:00Z", expires_at: "2026-01-31T00:00:00Z", expired: false };
check(endsWhen(link, now) === "in 30 days", "an artifact ends when it expires");
check(endsWhen({ ...link, expired: true }, now) === "expired", "an expired artifact says so");
check(endsWhen({ ...link, expires_at: null }, now) === "—", "no date, no claim");
check(endsWhen({ ...link, kind: "tunnel", expires_at: null }, now) === "when the app closes", "a public link ends with the app");

if (failed.length) throw new Error(`share-view.check failed: ${failed.join("; ")}`);
console.log("share-view.check: ok");
