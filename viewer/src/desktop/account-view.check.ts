// Check of the account state the page takes from the app (not bundled into the app): from viewer/,
// `npx rolldown src/desktop/account-view.check.ts --platform node --format esm --file /tmp/account-view.check.mjs && node /tmp/account-view.check.mjs`.
import { accept, initial, SIGNED_OUT } from "./account-view";

const failed: string[] = [];
const check = (ok: boolean, what: string) => ok || failed.push(what);
const same = (a: unknown, b: unknown) => JSON.stringify(a) === JSON.stringify(b);

// Anything malformed is signed out.
for (const v of [undefined, null, 3, "signed-in", {}, { state: "admin" }, { state: "signed-in" }, { state: "signed-in", email: "  " }, { state: "signed-in", email: 7 }])
  check(same(accept(v), SIGNED_OUT), `${JSON.stringify(v)} reads as signed out`);

check(same(accept({ state: "signed-in", email: "ada@example.com", error: null }), { state: "signed-in", email: "ada@example.com", error: null }), "signed in");
check(same(accept({ state: "signed-out", email: "ada@example.com", error: "Your sign-in has expired." }), { state: "signed-out", email: null, error: "Your sign-in has expired." }), "signed out shows no email, keeps the error");
check(same(accept({ state: "signing-in", email: null, error: "stale" }), { state: "signing-in", email: null, error: null }), "no error while signing in");

// Control characters go, lengths are capped, and nothing else the app might add comes through.
const odd = accept({ state: "signed-in", email: "ada\u0000@exa\nmple.com", error: "x".repeat(1000), token: "secret" });
check(odd.email === "ada@example.com", "control characters stripped");
check(odd.error?.length === 300, "the error is capped");
check(!("token" in odd), "unknown fields dropped");
check(accept({ state: "signed-in", email: "a".repeat(400) }).email?.length === 254, "the email is capped");

check(initial("ada@example.com") === "A", "initial");
check(initial("_x@example.com") === "X", "initial skips punctuation");
check(initial("élise@example.com") === "É", "initial takes letters beyond ASCII");
check(initial(null) === "?", "no email");

if (failed.length) throw new Error(`account-view.check failed: ${failed.join("; ")}`);
console.log("account-view.check: ok");
