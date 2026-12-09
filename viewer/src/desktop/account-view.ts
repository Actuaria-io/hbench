// The Actuaria account, the sign-in market.actuaria.io uses. The desktop app signs in through the browser, keeps the
// token in the OS keychain and sends this page only the state and the context the market's whoami named ("Personal",
// or a company's name; null until whoami answers), as `window.__ACTUARIA_ACCOUNT__`
// with an `actuaria:account` event (desktop/src-tauri/src/account.rs). The page asks with
// `/__actuaria/account?do=signin|cancel|signout|manage|dismiss` (Account.tsx). Kept free of the bridge so
// account-view.check.ts runs in node.

export type AccountState = "signed-out" | "signing-in" | "signed-in";

export interface AccountView {
  state: AccountState;
  context: string | null;
  error: string | null;
}

declare global {
  interface Window {
    __ACTUARIA_ACCOUNT__?: AccountView;
  }
}

export const SIGNED_OUT: AccountView = { state: "signed-out", context: null, error: null };

const clean = (v: unknown, max: number): string | null => {
  if (typeof v !== "string") return null;
  // eslint-disable-next-line no-control-regex
  const s = v.replace(/[\u0000-\u001f\u007f]/g, "").trim();
  return s ? s.slice(0, max) : null;
};

/** What the app pushed, made safe to show: anything unexpected reads as signed out. */
export function accept(v: unknown): AccountView {
  if (!v || typeof v !== "object") return SIGNED_OUT;
  const { state, context, error } = v as Record<string, unknown>;
  if (state !== "signed-out" && state !== "signing-in" && state !== "signed-in") return SIGNED_OUT;
  return { state, context: state === "signed-out" ? null : clean(context, 100), error: state === "signing-in" ? null : clean(error, 300) };
}
