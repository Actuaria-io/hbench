// Check of the account state the page takes from the app (not bundled into the app): from viewer/,
// `npx rolldown src/desktop/account-view.check.ts --platform node --format esm --file /tmp/account-view.check.mjs && node /tmp/account-view.check.mjs`.
import { accept, SIGNED_OUT } from "./account-view";

const failed: string[] = [];
const check = (ok: boolean, what: string) => ok || failed.push(what);
const same = (a: unknown, b: unknown) => JSON.stringify(a) === JSON.stringify(b);

// Anything malformed is signed out.
for (const v of [undefined, null, 3, "signed-in", {}, { state: "admin" }, { state: "Signed-In" }])
  check(same(accept(v), SIGNED_OUT), `${JSON.stringify(v)} reads as signed out`);

check(same(accept({ state: "signed-in", context: "Personal", error: null }), { state: "signed-in", context: "Personal", error: null }), "signed in");
// Signed in before whoami has answered (or while it isn't open yet): no context, still signed in.
check(same(accept({ state: "signed-in", context: null, error: null }), { state: "signed-in", context: null, error: null }), "signed in without a context");
check(same(accept({ state: "signed-in", context: 7 }), { state: "signed-in", context: null, error: null }), "a context that isn't text is dropped");
check(same(accept({ state: "signed-out", context: "Personal", error: "Your sign-in has expired." }), { state: "signed-out", context: null, error: "Your sign-in has expired." }), "signed out shows no context, keeps the error");
check(same(accept({ state: "signing-in", context: null, error: "stale" }), { state: "signing-in", context: null, error: null }), "no error while signing in");

// Control characters go, lengths are capped, and nothing else the app might add comes through.
const odd = accept({ state: "signed-in", context: "Acme\u0000 L\ntd", error: "x".repeat(1000), token: "secret", email: "ada@example.com" });
check(odd.context === "Acme Ltd", "control characters stripped");
check(odd.error?.length === 300, "the error is capped");
check(!("token" in odd) && !("email" in odd), "unknown fields dropped");
check(accept({ state: "signed-in", context: "a".repeat(400) }).context?.length === 100, "the context is capped");

if (failed.length) throw new Error(`account-view.check failed: ${failed.join("; ")}`);
console.log("account-view.check: ok");
