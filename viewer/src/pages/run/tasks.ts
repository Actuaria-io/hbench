// The task names of the test set New run has picked, for its checkboxes: `/api/run/catalog/tasks` opens the set's
// manifest (from the blob cache when its details already did). Loaded once per name and version for the app session.
import { useEffect, useSyncExternalStore } from "react";
import { enc, getJson } from "../../lib/api";

export type TasksState = { status: "idle" } | { status: "loading" } | { status: "ready"; names: string[] } | { status: "error"; message: string };

type Fetch = (name: string, version: string) => Promise<{ tasks: string[] }>;

export function tasksStore(fetch: Fetch) {
  const states = new Map<string, TasksState>();
  const listeners = new Set<() => void>();
  let version = 0;
  const emit = () => {
    version++;
    listeners.forEach((l) => l());
  };
  const key = (name: string, v: string) => `${name}@${v}`;
  const state = (name: string, v: string): TasksState => states.get(key(name, v)) ?? { status: "idle" };

  const load = (name: string, v: string) => {
    if (state(name, v).status !== "idle") return;
    const k = key(name, v);
    states.set(k, { status: "loading" });
    emit();
    fetch(name, v)
      .then((r) => states.set(k, Array.isArray(r.tasks) ? { status: "ready", names: r.tasks } : { status: "error", message: "The registry sent no task list." }))
      .catch((e: unknown) => states.set(k, { status: "error", message: (e instanceof Error && e.message) || "The task list didn't load." }))
      .finally(emit);
  };
  const retry = (name: string, v: string) => {
    if (state(name, v).status !== "error") return;
    states.delete(key(name, v));
    load(name, v);
  };
  const subscribe = (l: () => void) => (listeners.add(l), () => void listeners.delete(l));
  return { state, load, retry, subscribe, version: () => version };
}

const store = tasksStore((name, v) => getJson(`/api/run/catalog/tasks?name=${enc(name)}${v ? `&version=${enc(v)}` : ""}`));

/** The task names of `name` at `version` (loading them when needed); undefined `name` = none to show. */
export function useTaskNames(name: string | undefined, version: string) {
  useSyncExternalStore(store.subscribe, store.version);
  useEffect(() => void (name && store.load(name, version)), [name, version]);
  return {
    state: name ? store.state(name, version) : ({ status: "idle" } as TasksState),
    retry: () => name && store.retry(name, version),
  };
}
