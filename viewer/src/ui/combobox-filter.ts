// What the searchable pick list (Combobox.tsx) shows for what's typed. Pure functions, checked by combobox.check.ts.

export interface Opt {
  value: string;
  label: string;
  /** Shown as a header above its run of options; matched like the label. */
  group?: string;
}

/** A run of options under one header (or none). */
export interface Section {
  group?: string;
  options: Opt[];
}

/** Lists longer than this get a search box; shorter ones stay plain selects. */
export const SEARCH_FROM = 10;
export const searchable = (n: number) => n > SEARCH_FROM;

const norm = (s: string) => s.toLocaleLowerCase();

/** Whether `o` fits `query`: case-insensitive substring of its label or its group. An empty query fits all. */
export function matches(o: Opt, query: string): boolean {
  const q = norm(query.trim());
  return !q || norm(o.label).includes(q) || (!!o.group && norm(o.group).includes(q));
}

/** The options that fit, in their order, cut into runs by group; a group with no fit isn't shown. */
export function filterOptions(opts: Opt[], query: string): Section[] {
  const out: Section[] = [];
  for (const o of opts) {
    if (!matches(o, query)) continue;
    const last = out[out.length - 1];
    if (last && last.group === o.group) last.options.push(o);
    else out.push({ group: o.group, options: [o] });
  }
  return out;
}

/** `text` cut into pieces, `hit` on each case-insensitive occurrence of `query`. */
export function highlight(text: string, query: string): { text: string; hit: boolean }[] {
  const q = norm(query.trim());
  if (!q) return [{ text, hit: false }];
  const low = norm(text);
  const out: { text: string; hit: boolean }[] = [];
  let at = 0;
  for (let i = low.indexOf(q); i !== -1; i = low.indexOf(q, i + q.length)) {
    if (i > at) out.push({ text: text.slice(at, i), hit: false });
    out.push({ text: text.slice(i, i + q.length), hit: true });
    at = i + q.length;
  }
  if (at < text.length) out.push({ text: text.slice(at), hit: false });
  return out;
}

/** The active row after a move of `delta` among `n` rows, wrapping at both ends; -1 when there are none. */
export function moveActive(i: number, delta: number, n: number): number {
  if (n <= 0) return -1;
  if (i < 0) return delta > 0 ? 0 : n - 1;
  return (((i + delta) % n) + n) % n;
}
