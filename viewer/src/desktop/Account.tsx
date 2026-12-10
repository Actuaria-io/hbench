// The account button at the foot of the activity bar and its panel: sign in to the Actuaria account (the one the
// Marketplace uses) or create one, see who is signed in, open the account's page, sign out. The app does the work
// (desktop/src-tauri/src/account.rs); this only shows its state (account-view.ts) and sends the choices.
// Signing in and creating an account are one flow in the browser, offered as the account site and the Marketplace
// offer it (actuaria-registry `_signin_block.html`): Google or GitHub, an address, or a new account.
// In the browser preview (`?desktop`), sign-in is faked.
import { useEffect, useRef, useState } from "react";
import * as Icon from "../ui/icons";
import { useToast } from "../ui/overlay";
import { desktopInfo, native } from "./bridge";
import { accept, SIGNED_OUT, type AccountIntent, type AccountView } from "./account-view";

type Choice = AccountIntent | "cancel" | "signout" | "manage" | "dismiss";
const isIntent = (c: Choice): c is AccountIntent => c === "signin" || c === "google" || c === "github" || c === "create";

/** Google's mark, as the account site shows it on "Continue with Google". */
function GoogleMark() {
  return (
    <svg className="dk-account__google" viewBox="0 0 48 48" width="14" height="14" aria-hidden="true">
      <path
        fill="#EA4335"
        d="M24 9.5c3.54 0 6.71 1.22 9.21 3.6l6.85-6.85C35.9 2.38 30.47 0 24 0 14.62 0 6.51 5.38 2.56 13.22l7.98 6.19C12.43 13.72 17.74 9.5 24 9.5z"
      />
      <path
        fill="#4285F4"
        d="M46.98 24.55c0-1.57-.15-3.09-.38-4.55H24v9.02h12.94c-.58 2.96-2.26 5.48-4.78 7.18l7.73 6c4.51-4.18 7.09-10.36 7.09-17.65z"
      />
      <path
        fill="#FBBC05"
        d="M10.53 28.59c-.48-1.45-.76-2.99-.76-4.59s.27-3.14.76-4.59l-7.98-6.19C.92 16.46 0 20.12 0 24c0 3.88.92 7.54 2.56 10.78l7.97-6.19z"
      />
      <path
        fill="#34A853"
        d="M24 48c6.48 0 11.93-2.13 15.89-5.81l-7.73-6c-2.15 1.45-4.92 2.3-8.16 2.3-6.26 0-11.57-4.22-13.47-9.91l-7.98 6.19C6.51 42.62 14.62 48 24 48z"
      />
    </svg>
  );
}

/** GitHub's mark, as the account site shows it on "Continue with GitHub" (actuaria-registry `_github.svg`). */
function GitHubMark() {
  return (
    <svg className="dk-account__github" viewBox="0 0 496 512" width="14" height="14" aria-hidden="true">
      <path
        fill="currentColor"
        d="M165.9 397.4c0 2-2.3 3.6-5.2 3.6-3.3.3-5.6-1.3-5.6-3.6 0-2 2.3-3.6 5.2-3.6 3-.3 5.6 1.3 5.6 3.6zm-31.1-4.5c-.7 2 1.3 4.3 4.3 4.9 2.6 1 5.6 0 6.2-2s-1.3-4.3-4.3-5.2c-2.6-.7-5.5.3-6.2 2.3zm44.2-1.7c-2.9.7-4.9 2.6-4.6 4.9.3 2 2.9 3.3 5.9 2.6 2.9-.7 4.9-2.6 4.6-4.6-.3-1.9-3-3.2-5.9-2.9zM244.8 8C106.1 8 0 113.3 0 252c0 110.9 69.8 205.8 169.5 239.2 12.8 2.3 17.3-5.6 17.3-12.1 0-6.2-.3-40.4-.3-61.4 0 0-70 15-84.7-29.8 0 0-11.4-29.1-27.8-36.6 0 0-22.9-15.7 1.6-15.4 0 0 24.9 2 38.6 25.8 21.9 38.6 58.6 27.5 72.9 20.9 2.3-16 8.8-27.1 16-33.7-55.9-6.2-112.3-14.3-112.3-110.5 0-27.5 7.6-41.3 23.6-58.9-2.6-6.5-11.1-33.3 2.6-67.9 20.9-6.5 69 27 69 27 20-5.6 41.5-8.5 62.8-8.5s42.8 2.9 62.8 8.5c0 0 48.1-33.6 69-27 13.7 34.7 5.2 61.4 2.6 67.9 16 17.7 25.8 31.5 25.8 58.9 0 96.5-58.9 104.2-114.8 110.5 9.2 7.9 17 22.9 17 46.4 0 33.7-.3 75.4-.3 83.6 0 6.5 4.6 14.4 17.3 12.1C428.2 457.8 496 362.9 496 252 496 113.3 383.5 8 244.8 8z"
      />
    </svg>
  );
}

/** What to finish on the page that opened, by where it started. */
const FINISH: Record<AccountIntent, string> = {
  signin: "Finish signing in on the page that opened.",
  google: "Finish signing in with Google on the page that opened.",
  github: "Finish signing in with GitHub on the page that opened.",
  create: "Create your account on the page that opened. If it asks you to confirm your email, open the link in that browser.",
};

// ---- Browser preview: the app's states, faked.
let fakeTimer: ReturnType<typeof setTimeout> | undefined;
function setFake(v: AccountView) {
  window.__ACTUARIA_ACCOUNT__ = v;
  window.dispatchEvent(new Event("actuaria:account"));
}
function fakeChoice(c: Choice) {
  clearTimeout(fakeTimer);
  if (isIntent(c)) {
    setFake({ state: "signing-in", intent: c, context: null, error: null });
    fakeTimer = setTimeout(() => setFake({ state: "signed-in", intent: null, context: "Personal", error: null }), 1500);
  } else if (c === "cancel" || c === "signout") setFake(SIGNED_OUT);
  else if (c === "dismiss") setFake({ ...accept(window.__ACTUARIA_ACCOUNT__), error: null });
  else console.info("[desktop preview] open the account page");
}

function choose(c: Choice) {
  if (desktopInfo) native("account", { do: c });
  else fakeChoice(c);
}

export function useAccount(): AccountView {
  const [view, setView] = useState<AccountView>(() => accept(window.__ACTUARIA_ACCOUNT__));
  useEffect(() => {
    const read = () => setView(accept(window.__ACTUARIA_ACCOUNT__));
    read();
    window.addEventListener("actuaria:account", read);
    return () => window.removeEventListener("actuaria:account", read);
  }, []);
  return view;
}

export function AccountButton() {
  const a = useAccount();
  const toast = useToast();
  const [open, setOpen] = useState(false);
  const root = useRef<HTMLDivElement>(null);
  const button = useRef<HTMLButtonElement>(null);

  // Signing in finishes in the browser: say so here, unless the panel already shows it.
  const was = useRef(a.state);
  useEffect(() => {
    if (was.current === "signing-in" && a.state === "signed-in" && !open) toast({ text: "Signed in to your Actuaria account" }, 5000);
    // A failed sign-in opens the panel to say why.
    if (was.current === "signing-in" && a.state === "signed-out" && a.error) setOpen(true);
    was.current = a.state;
  }, [a, open, toast]);

  // An error, once seen in the panel, goes when the panel closes.
  const shown = useRef(false);
  useEffect(() => {
    if (open) shown.current = !!a.error;
    else if (shown.current) {
      shown.current = false;
      choose("dismiss");
    }
  }, [open, a.error]);

  useEffect(() => {
    if (!open) return;
    const away = (e: PointerEvent) => root.current && !root.current.contains(e.target as Node) && setOpen(false);
    const esc = (e: KeyboardEvent) => {
      if (e.key !== "Escape") return;
      e.stopPropagation();
      setOpen(false);
      button.current?.focus();
    };
    document.addEventListener("pointerdown", away, true);
    document.addEventListener("keydown", esc, true);
    return () => {
      document.removeEventListener("pointerdown", away, true);
      document.removeEventListener("keydown", esc, true);
    };
  }, [open]);

  const label =
    a.state === "signed-in"
      ? `Actuaria account: signed in${a.context ? ` (${a.context})` : ""}`
      : a.state === "signing-in"
        ? "Actuaria account: signing in"
        : "Sign in or create an Actuaria account";
  const act = (c: Choice, close = false) => {
    choose(c);
    if (close) setOpen(false);
  };

  return (
    <div className="dk-account" ref={root}>
      <button
        ref={button}
        className="dk-activity__btn"
        data-kind="page"
        data-active={open}
        aria-label={label}
        title={label}
        aria-haspopup="dialog"
        aria-expanded={open}
        onClick={() => setOpen((o) => !o)}
      >
        {a.state === "signed-in" ? (
          <span className="dk-account__avatar">
            <Icon.User size={14} />
          </span>
        ) : (
          <Icon.User size={20} />
        )}
        {a.state === "signing-in" && <span className="dk-spin dk-account__badge" aria-hidden="true" />}
        {a.state !== "signing-in" && a.error && <span className="dk-account__dot" aria-hidden="true" />}
      </button>
      {open && (
        <div className="dk-account__panel" role="dialog" aria-label="Actuaria account">
          {a.state === "signed-in" ? (
            <>
              <div className="dk-account__who">
                <span className="dk-account__avatar dk-account__avatar--lg" aria-hidden="true">
                  <Icon.User size={18} />
                </span>
                <span className="dk-account__id">
                  <strong className="trunc" title={a.context ?? ""}>
                    {a.context ?? "Signed in"}
                  </strong>
                  <span>Actuaria account</span>
                </span>
              </div>
              <div className="dk-account__items">
                <button className="dk-account__item" onClick={() => act("manage", true)} autoFocus>
                  My account <Icon.External size={12} />
                </button>
                <button className="dk-account__item" onClick={() => act("signout", true)}>
                  Sign out
                </button>
              </div>
            </>
          ) : a.state === "signing-in" ? (
            <>
              <p className="dk-account__title">Continue in your browser</p>
              <p className="dk-account__text">{FINISH[a.intent ?? "signin"]}</p>
              <div className="dk-account__actions">
                <button className="btn btn--sm btn--ghost" onClick={() => act("cancel")}>
                  Cancel
                </button>
                <button className="btn btn--sm" onClick={() => act(a.intent ?? "signin")} autoFocus>
                  Reopen page
                </button>
              </div>
            </>
          ) : (
            <>
              <p className="dk-account__title">Sign in or create an account</p>
              <p className="dk-account__text">One Actuaria account for Essentials and the Marketplace. It opens in your browser.</p>
              {a.error && (
                <p className="dk-account__error" role="alert">
                  <Icon.Alert size={12} />
                  <span>{a.error}</span>
                </p>
              )}
              <div className="dk-account__choices">
                <button className="btn btn--sm" onClick={() => act("google")}>
                  <GoogleMark />
                  Continue with Google
                </button>
                <button className="btn btn--sm" onClick={() => act("github")}>
                  <GitHubMark />
                  Continue with GitHub
                </button>
                <button className="btn btn--sm btn--primary" onClick={() => act("signin")} autoFocus>
                  Continue with email
                </button>
              </div>
              <p className="dk-account__create">
                <span>New to Actuaria?</span>
                <button className="dk-account__link" onClick={() => act("create")}>
                  Create account
                </button>
              </p>
            </>
          )}
        </div>
      )}
    </div>
  );
}
