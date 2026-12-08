// The account button at the foot of the activity bar and its panel: sign in to the Actuaria account (the one the
// Marketplace uses), see who is signed in, open the account's page, sign out. The app does the work
// (desktop/src-tauri/src/account.rs); this only shows its state (account.ts) and sends the choices.
// In the browser preview (`?desktop`), sign-in is faked.
import { useEffect, useRef, useState } from "react";
import * as Icon from "../ui/icons";
import { useToast } from "../ui/overlay";
import { desktopInfo, native } from "./bridge";
import { accept, SIGNED_OUT, type AccountView } from "./account-view";

type Choice = "signin" | "cancel" | "signout" | "manage" | "dismiss";

// ---- Browser preview: the app's states, faked.
let fakeTimer: ReturnType<typeof setTimeout> | undefined;
function setFake(v: AccountView) {
  window.__ACTUARIA_ACCOUNT__ = v;
  window.dispatchEvent(new Event("actuaria:account"));
}
function fakeChoice(c: Choice) {
  clearTimeout(fakeTimer);
  if (c === "signin") {
    setFake({ state: "signing-in", context: null, error: null });
    fakeTimer = setTimeout(() => setFake({ state: "signed-in", context: "Personal", error: null }), 1500);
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
        : "Sign in to your Actuaria account";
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
              <p className="dk-account__text">Finish signing in on the page that opened.</p>
              <div className="dk-account__actions">
                <button className="btn btn--sm btn--ghost" onClick={() => act("cancel")}>
                  Cancel
                </button>
                <button className="btn btn--sm" onClick={() => act("signin")} autoFocus>
                  Reopen page
                </button>
              </div>
            </>
          ) : (
            <>
              <p className="dk-account__title">Actuaria account</p>
              <p className="dk-account__text">Use your Marketplace account.</p>
              {a.error && (
                <p className="dk-account__error" role="alert">
                  <Icon.Alert size={12} />
                  <span>{a.error}</span>
                </p>
              )}
              <div className="dk-account__actions">
                <button className="btn btn--sm btn--primary" onClick={() => act("signin")} autoFocus>
                  Sign in
                </button>
              </div>
            </>
          )}
        </div>
      )}
    </div>
  );
}
