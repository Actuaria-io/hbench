// The ask for a GitHub star. A card in the update prompt's corner and style, shown until it is answered (the
// answer is kept in localStorage); the welcome screen keeps a "Star hbench on GitHub" row for good. The link is a
// plain one: the app opens links to other sites in the browser (see desktop/src-tauri/src/main.rs).
// In the browser preview, `?desktop&star` shows the card again after it was answered.
import { useEffect, useState } from "react";
import * as Icon from "../ui/icons";

export const REPO_URL = "https://github.com/Actuaria-io/hbench";

const KEY = "hb:star";
if (new URLSearchParams(location.search).has("star")) localStorage.removeItem(KEY);

const listeners = new Set<() => void>();

/** The ask is answered (starred or not): the card does not come back. */
export function starred() {
  localStorage.setItem(KEY, "1");
  listeners.forEach((l) => l());
}

/** The card, bottom right above the status bar. */
export function StarPrompt() {
  const [open, setOpen] = useState(() => !localStorage.getItem(KEY));
  // The welcome screen's row answers it too.
  useEffect(() => {
    const close = () => setOpen(false);
    listeners.add(close);
    return () => void listeners.delete(close);
  }, []);
  if (!open) return null;
  return (
    <section className="dk-update dk-star" role="region" aria-label="Star on GitHub" onKeyDown={(e) => e.key === "Escape" && starred()}>
      <span className="dk-update__icon">
        <Icon.Star size={16} />
      </span>
      <div className="dk-update__main">
        <div className="dk-update__head">
          <strong>Star hbench on GitHub</strong>
        </div>
        <div className="dk-update__body">hbench is open source. If it is useful to you, a star helps others find it.</div>
        <div className="dk-update__actions">
          <button className="btn btn--sm btn--ghost" onClick={starred}>
            No thanks
          </button>
          <a className="btn btn--sm btn--primary" href={REPO_URL} target="_blank" rel="noreferrer" onClick={starred}>
            <Icon.Star size={12} /> Star on GitHub
          </a>
        </div>
      </div>
      <button className="dk-icon dk-update__close" aria-label="Close" title="Close" onClick={starred}>
        <Icon.Close size={12} />
      </button>
    </section>
  );
}
