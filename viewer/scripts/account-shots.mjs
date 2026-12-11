// Screenshots of the Actuaria account panel (src/desktop/Account.tsx) in each of its states, for reviewing a change
// to it: from viewer/, `npm run shots:account [-- <out dir>]` (default: shots/). It serves src/ with Vite and opens the
// browser preview (`?desktop`), where sign-in is faked, in headless Chrome: the installed Google Chrome, or the
// browser at CHROME_PATH. CI runs it on pull requests that change src/desktop/ and keeps the PNGs.
import { mkdir } from "node:fs/promises";
import { resolve } from "node:path";
import { chromium } from "playwright-core";
import { createServer } from "vite";

const out = resolve(process.argv[2] ?? "shots");
await mkdir(out, { recursive: true });

const server = await createServer({ logLevel: "warn", server: { port: 0, strictPort: false } });
await server.listen();
const base = server.resolvedUrls.local[0];
const browser = await chromium.launch(process.env.CHROME_PATH ? { executablePath: process.env.CHROME_PATH } : { channel: "chrome" });

const failed = [];
try {
  const page = await browser.newPage({ viewport: { width: 1100, height: 720 }, deviceScaleFactor: 2, reducedMotion: "reduce" });
  page.on("pageerror", (e) => failed.push(`page error: ${e.message}`));
  // No hbench server behind the preview: an empty folder.
  await page.route("**/api/**", (r) => r.fulfill({ status: 404, contentType: "application/json", body: '{"detail":"Not found"}' }));
  // The fake sign-in finishes on a timer; the clock is stopped so the signing-in state holds for its picture.
  await page.clock.install();
  await page.goto(`${base}?desktop`);

  const panel = page.getByRole("dialog", { name: "Actuaria account" });
  const button = page.locator(".dk-account > button");
  // The activity bar's foot and the panel, which opens beside it.
  const shot = async (name, ...expect) => {
    for (const text of expect)
      await panel
        .getByText(text, { exact: true })
        .waitFor({ timeout: 5000 })
        .catch(() => failed.push(`${name}: no "${text}"`));
    const p = await panel.boundingBox();
    const b = await button.boundingBox();
    const top = Math.max(0, Math.min(p.y, b.y) - 16);
    const clip = { x: 0, y: top, width: p.x + p.width + 16, height: Math.max(p.y + p.height, b.y + b.height) + 16 - top };
    await page.screenshot({ path: `${out}/${name}.png`, clip });
    console.log(`${name}.png`);
  };

  await button.click();
  await shot("1-signed-out", "Sign in or create an account", "Continue with Google", "Continue with email", "Create account");
  if (await panel.getByText("Continue with GitHub", { exact: true }).isVisible()) console.log("  (offers Continue with GitHub)");

  await page.clock.pauseAt(new Date(Date.now() + 1000));
  await panel.getByRole("button", { name: "Continue with Google" }).click();
  await shot("2-signing-in", "Continue in your browser", "Reopen page", "Cancel");

  await page.clock.runFor(2000);
  await shot("3-signed-in", "Personal", "Actuaria account", "My account", "Sign out");

  // A sign-in that fails: the app sends signed out with the reason, and the panel opens to show it.
  await panel.getByRole("button", { name: "Sign out" }).click();
  await button.click();
  await panel.getByRole("button", { name: "Continue with email" }).click();
  await page.keyboard.press("Escape");
  await page.evaluate(() => {
    window.__ACTUARIA_ACCOUNT__ = { state: "signed-out", intent: null, context: null, error: "Sign-in timed out. Try again." };
    window.dispatchEvent(new Event("actuaria:account"));
  });
  await shot("4-error", "Sign-in timed out. Try again.", "Continue with Google", "Continue with email");
} finally {
  await browser.close();
  await server.close();
}

if (failed.length) {
  console.error(`account panel:\n  ${failed.join("\n  ")}`);
  process.exit(1);
}
console.log(`saved in ${out}`);
