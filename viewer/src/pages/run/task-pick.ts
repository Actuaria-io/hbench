// New run's task checkboxes. The draft keeps the tasks picked by hand as `dataset.picked`: null (or missing) runs every
// task, a list runs those tasks. The run request is the one hbench already takes: every task is no filter, a list is
// an include list of exact names (`task_names`), each escaped so the glob matcher (registry::filter_names in src/)
// matches that task alone. The glob patterns stay, under "Advanced: patterns", and apply only while every task is
// checked: picking by hand turns them off, and patterns turn the checkboxes off.

/** Tasks picked by hand; null or undefined = every task. */
export type Picked = string[] | null | undefined;

/** `name` as a glob that matches only `name`: `*`, `?` and `[` each in a class of its own. */
export const globEscape = (name: string) => name.replace(/[*?[]/g, (c) => `[${c}]`);

/** The exact name a glob matches, when it matches only one (as [`globEscape`] writes them); else null. */
export function literalOf(glob: string): string | null {
  let out = "";
  for (let i = 0; i < glob.length; i++) {
    const c = glob[i];
    if (c === "[") {
      const inner = glob[i + 1];
      if (glob[i + 2] === "]" && inner !== undefined && "*?[".includes(inner)) {
        out += inner;
        i += 2;
        continue;
      }
      return null;
    }
    if (c === "*" || c === "?") return null;
    out += c;
  }
  return out;
}

/** Every include glob as an exact name, or null if any of them is a real pattern. */
export function literalNames(globs: unknown): string[] | null {
  if (!Array.isArray(globs) || !globs.length || !globs.every((g) => typeof g === "string")) return null;
  const names = globs.map(literalOf);
  return names.every((n): n is string => n !== null && n !== "") ? names : null;
}

export const picksByHand = (p: Picked): p is string[] => Array.isArray(p);

/** How many of `names` are picked. */
export function pickedCount(p: Picked, names: string[]): number {
  if (!picksByHand(p)) return names.length;
  const set = new Set(p);
  return names.filter((n) => set.has(n)).length;
}

/** The All checkbox: checked, mixed (indeterminate) or clear. */
export function allState(p: Picked, names: string[]): "all" | "some" | "none" {
  const n = pickedCount(p, names);
  return n === 0 ? "none" : n === names.length ? "all" : "some";
}

/** All, clicked: every task when it was mixed or clear, none when every task was checked. */
export const toggleAll = (p: Picked, names: string[]): Picked => (allState(p, names) === "all" ? [] : null);

/** Check or clear `which` (one name or several); back to "every task" when that is what's left. */
export function setPicked(p: Picked, names: string[], which: string | string[], on: boolean): Picked {
  const set = new Set(picksByHand(p) ? p : names);
  for (const n of Array.isArray(which) ? which : [which]) {
    if (on) set.add(n);
    else set.delete(n);
  }
  const next = names.filter((n) => set.has(n)); // the dataset's order
  return next.length === names.length ? null : next;
}

/** Drop picked names the dataset (this version) doesn't have; the same value when nothing changes. */
export function prune(p: Picked, names: string[]): Picked {
  if (!picksByHand(p)) return p;
  const known = new Set(names);
  const kept = p.filter((n) => known.has(n));
  if (kept.length === names.length && names.length > 0) return null;
  return kept.length === p.length ? p : kept;
}

/** The names a filter box shows: those containing every word typed, any case. */
export function filterNames(names: string[], query: string): string[] {
  const words = query.toLowerCase().split(/\s+/).filter(Boolean);
  if (!words.length) return names;
  return names.filter((n) => {
    const l = n.toLowerCase();
    return words.every((w) => l.includes(w));
  });
}

/** Lists long enough to get a filter box. */
export const FILTER_FROM = 10;

/** The section header: "28 of 28 selected". */
export const selectedLabel = (p: Picked, names: string[]) => `${pickedCount(p, names)} of ${names.length} selected`;
