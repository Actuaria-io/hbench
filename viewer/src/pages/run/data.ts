// What New run reads when it opens. The shell loads these ahead (`prefetch`), so the page's first open shows its
// agents, datasets and recent runs at once instead of a moment later.
export const OPTIONS = "/api/run/options";
export const CATALOG = "/api/run/catalog";
export const HISTORY = "/api/run/history?limit=20";
export const MODELS = "/api/run/models";
export const RUN_DATA = [OPTIONS, CATALOG, HISTORY, MODELS];
