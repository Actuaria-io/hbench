# Actuaria Studio Essentials

The Actuaria.io studio as a desktop app, Actuaria Studio Essentials: hbench's viewer in a native window with a VS Code-style layout. Built
with [Tauri 2](https://tauri.app).

## How it works

- The app bundles `hbench` (Tauri `externalBin`) and runs `hbench view <folder>` on a loopback port, preferring
  47810–47829 so the page's saved state (theme, side bar, tabs) persists across launches.
- The window shows that viewer. The viewer sees `window.__ACTUARIA_DESKTOP__` and swaps its web top bar for the
  desktop chrome in `viewer/src/desktop/`:
  - an activity bar;
  - an explorer of jobs and their trials;
  - editor tabs with breadcrumbs;
  - a status bar.

  The Actuaria theme comes from actuaria.io's tokens and the Geist fonts. Add `?desktop` to a viewer URL to
  preview the layout in a browser.
- There is no IPC. Native menus call `window.__actuaria.command(..)`. The page asks for native actions (open
  folder, reveal, theme, external links) by navigating to `/__actuaria/<action>`, which the app intercepts and
  never loads. Links to other sites open in the default browser. A test in `src-tauri/src/main.rs`
  (`the_page_gets_no_ipc`) fails if a capability grants anything or the app defines a command.
- Apps started from Finder don't get your shell profile. The app reads the login shell's environment once at
  startup, the way VS Code does, so hbench finds `docker` and the model API keys you export in `~/.zshrc`.
- On Unix, hbench runs under a small `sh` watchdog tied to a pipe the app holds. If the app quits, crashes or is
  killed, the server stops.
- Settings (`settings.json`) live in the app config dir and the server log (`hbench-view.log`) in the app log dir.
  On first launch the app opens `~/Actuaria`.
- Signing in to the Actuaria account (the one market.actuaria.io uses) is optional: the account button at the foot
  of the activity bar. Like the account site and the Marketplace, it offers **Continue with Google**, **Continue with
  GitHub**, **Continue with email** and **Create account**; all are the same sign-in, and only the first page
  Keycloak shows differs.
  Sign-in happens in the default browser, against Keycloak (`auth.actuaria.io`, realm
  `market`), with the authorization code flow and PKCE; the browser hands the code back to a one-shot listener on
  `127.0.0.1` (RFC 8252). The app keeps the refresh token (an offline token) in the OS keychain (Keychain,
  Credential Manager, the Secret Service) and checks it at launch; the page only ever sees the email address.
  **Sign out** forgets the token and revokes it. The protocol lives in `desktop/account`, which builds and tests
  without the webview; see [Account sign-in](#account-sign-in) for the client the realm needs.
- When a run finishes, the app shows a toast if its window is focused, or a system notification if it is in
  the background.
- The window title names the open tab and the folder, e.g. `Compare — my-evals`.
- The app updates itself. A few seconds after launch, then every four hours, it reads the latest release's
  `latest.json` and, when there is a newer version, the page shows a prompt: **Update now** downloads the package,
  checks its signature against the public key in `tauri.conf.json`, swaps it in, and asks to restart. **Later**
  hides the prompt and leaves an **Update to X.Y.Z** action in the status bar; that version is not prompted for
  again at launch. **Check for Updates…** (app menu on macOS, Help elsewhere) checks on demand. On Windows the
  installer takes over at once and relaunches the app; on Linux the `.deb` or `.rpm` is installed through
  `pkexec`. Debug builds never check; `ACTUARIA_UPDATE_DEMO=9.9.9 npm run dev` fakes an update to try the flow,
  and `?desktop&update=9.9.9` does the same in the browser preview.

## Shortcuts

| Shortcut | Action |
| --- | --- |
| ⌘N | New run |
| ⌘O | Open folder |
| ⌘⇧R | Reveal the folder in Finder |
| ⌘W / ⌥⌘T | Close tab / close other tabs |
| ⌘⇧W | Close window |
| ⌘⇧] / ⌘⇧[ | Next / previous tab |
| ⌘[ / ⌘] | Back / forward |
| ⌘P, ⌘⇧P, ⌘K | Command palette |
| ⌘1 / ⌘2 / ⌘3 | Jobs / Compare / New run |
| ⌘B | Toggle the side bar |
| ⌘⇧L | Toggle light / dark |
| ⌘= / ⌘- / ⌘0 | Zoom in / out / reset |

In the explorer, arrow keys move between rows, Right and Left expand and collapse a job, and Enter opens the row.

## Build

You need Rust, Node 22+ and, on macOS, Xcode command line tools. The app runs on macOS 13 or later (the layout
uses CSS container queries).

```sh
cd desktop
npm install
npm run dev     # debug hbench + app with hot Rust rebuilds
npm run build   # release hbench + the .app and .dmg in src-tauri/target/release/bundle/
```

Debug builds (`npm run dev`) keep their own settings and log (`settings.dev.json`, `hbench-view.dev.log`) and
run beside an installed copy of the app without handing over to it. Quit the packaged app before `npm run build`
replaces it.

**Preview builds.** CI's Desktop App jobs keep the debug app they build as an artifact for 7 days, for every pull
request and push (`Actuaria-Studio-Essentials-…-preview`), so a change can be tried before it is approved. The
Preview Build Report job lists them in the run's summary with the commits, changed files and description and, when
the account panel changed, its screenshots (kept on the `ci-previews` branch so they show); on the repository's own
pull requests the report is also one comment that each push updates. To build a branch without a pull request:
`gh workflow run ci.yml --ref <branch>`. They are unsigned and never update; signing and the update feeds stay with
the release.

`npm run sidecar` builds hbench and copies it to `src-tauri/binaries/hbench-<target triple>`, where Tauri picks
it up. hbench embeds the viewer from `viewer/dist`. After changing `viewer/src`, run `npm run build` in `viewer/`
first.

Building the `.dmg` arranges its window through Finder. If that step times out (no automation permission, e.g.
over SSH), build with `CI=true npm run build`, which skips the cosmetic layout.

Icons come from `assets/icon.png`, actuaria.io's mark on the app's violet, a 1024px render of `assets/icon.svg`
(any SVG renderer will do, e.g. headless Chrome with `--default-background-color=00000000`). Regenerate every
size from it with `npm run icons`.

## Releases

The app's version is hbench's. `scripts/set-version.sh` (run by the Release workflow, see
[docs/RELEASING.md](../docs/RELEASING.md)) writes it into `src-tauri/Cargo.toml`, `src-tauri/Cargo.lock` and
`src-tauri/tauri.conf.json` along with hbench's own files, and each release build sets it again from the tag.

Tagging an hbench release (`vX.Y.Z`) also builds the app. `.github/workflows/release.yml` builds the app
for Apple Silicon and Intel around that release's own `hbench` binary, gives it the release's version, and
attaches `Actuaria-Studio-Essentials-vX.Y.Z-<target>.dmg` to the GitHub release, listed in `SHA256SUMS`. It does the
same for Linux, as a `.deb` and an `.rpm` per architecture.

Signing happens in a separate job that runs only `scripts/package-macos.sh` (Apple's tools, no npm or cargo
code). It reads these secrets of the `release` environment:

| Secret | What it is |
| --- | --- |
| `APPLE_CERTIFICATE` | A "Developer ID Application" certificate exported as `.p12`, base64-encoded |
| `APPLE_CERTIFICATE_PASSWORD` | That `.p12`'s password |
| `APPLE_API_KEY` | The contents of an App Store Connect API key (`.p8`), used to notarize |
| `APPLE_API_KEY_ID` | The key's ID |
| `APPLE_API_ISSUER` | The key's issuer ID |

Until they are set, the `.dmg` is ad-hoc signed and the job warns: the app runs, but Gatekeeper blocks a
downloaded copy until the user allows it in System Settings. With the certificate alone it is signed but not
notarized. A desktop failure does not hold back the hbench release.

To package a local build the same way: `scripts/package-macos.sh "<Actuaria Studio Essentials.app>" <out.dmg>`.

### Updates

Each release also carries what the in-app updater needs: `Actuaria-Studio-Essentials-vX.Y.Z-<target>.app.tar.gz` (the signed macOS
app, written by `package-macos.sh`), a `.sig` for it and for each Windows installer and Linux package, and
`latest.json`, which lists them. The `desktop-updater` job makes the signatures and the manifest with
`scripts/sign-updates.sh`, and is the only job that sees the updater key, two more secrets of the `release`
environment:

| Secret | What it is |
| --- | --- |
| `TAURI_SIGNING_PRIVATE_KEY` | The private key from `npx tauri signer generate` (the file's contents) |
| `TAURI_SIGNING_PRIVATE_KEY_PASSWORD` | Its password |

Its public key is `plugins.updater.pubkey` in `src-tauri/tauri.conf.json`. Each signature names the version it
was made for and the app requires that, so an old package can't be passed off as a new one. Losing the private key
means installed apps can't be updated any more: rotating it takes a release whose app carries the new public key,
signed with the old one. Without the secrets the release ships without `latest.json` and the job warns.

Before this name the app was called Actuaria. Its executable is still `Actuaria` and its identifier and data are
unchanged, so an update carries settings over. The installers file an install under the app's name, though, so
an update from Actuaria takes care of the old install: on macOS it replaces the bundle in place (which keeps
its `Actuaria.app` file name); the `.deb` and `.rpm` replace the `actuaria` package; and the Windows installer
silently uninstalls the old app after installing (`src-tauri/windows/hooks.nsh`).

## Platforms

- **macOS** (13 or later): `.dmg` for Apple Silicon and Intel, signed and notarized by the release.
- **Linux**: `.deb` and `.rpm` for x86_64 and aarch64, built on Ubuntu 22.04, so they need its glibc (2.35) and
  WebKitGTK 4.1 or newer: Ubuntu 22.04+, Debian 12+, Fedora 38+. They are not signed; verify them with
  `SHA256SUMS`. The package installs `Actuaria` and the bundled `hbench` in
  `/usr/bin`. To build locally: `sh scripts/linux-deps.sh`, then `npm run sidecar && npx tauri build --bundles deb,rpm`.
- **Windows** (10 or later, x86_64): an installer, `Actuaria-Studio-Essentials-vX.Y.Z-x86_64-pc-windows-msvc-setup.exe`, that
  installs for the current user. It is not Authenticode-signed, so SmartScreen warns on first run; verify it
  with `SHA256SUMS`. The app has been built in CI but not yet launched on Windows.
  Unlike on macOS and Linux, a crash or a kill of the app leaves its `hbench view` running; a normal quit
  stops it.

## Account sign-in

The app signs in to the Actuaria account (Keycloak realm `market` on `auth.actuaria.io`) as the public client
`studio-essentials`. The client is defined in Actuaria-io/eval-infra, `tofu/keycloak/clients.tf`, and managed
there only. Gate B step B1a(4) enabled it (Actuaria-io/eval-infra#328), and step B9 opened whoami's public route
at `api.actuaria.io` (Actuaria-io/eval-infra#339).
What the app relies on:

| Setting | Value | In the app |
| --- | --- | --- |
| Flow | Authorization code, PKCE `S256`, in the system browser | `desktop/account/src/oidc.rs` |
| Entry | One flow for signing in and creating an account (`Intent`): Keycloak's sign-in page; `kc_idp_hint=google` or `kc_idp_hint=github` (eval-infra#333); or `prompt=create`, its registration form, open while the realm's registration gate is (eval-infra `var.self_registration`). The page names one of `signin`, `google`, `github`, `create` and passes nothing else | `Intent` in `oidc.rs` |
| Redirect URI | `http://127.0.0.1/callback` (Keycloak takes any port on a loopback redirect, RFC 8252 §7.3); the callback must carry the realm's `iss` (RFC 9207) | `loopback.rs` |
| Scopes | `basic` by default; `offline_access` and `organization` optional. The app asks for `openid offline_access`: any other scope is refused with `invalid_scope`, and no `organization` scope means the personal context | `SCOPE` in `lib.rs` |
| DPoP | The realm's client policy refuses a code redemption, refresh or revocation without a proof, and binds the refresh token to the proof's key. The app makes a P-256 key at each sign-in and keeps it with the refresh token | `dpop.rs`, `token.rs` |
| Refresh tokens | Offline, rotated on every use (reuse 0), 7 days idle, 30 days at most | `resume` in `lib.rs` |
| Consent | Required: the person grants the scopes on Keycloak's page once | |
| Identity | The ID token carries `sub` and no email address. The app shows the context the market API's whoami names (`https://api.actuaria.io/whoami`: "Personal", or a company's name). If whoami doesn't answer, the app shows only "Signed in" | `whoami.rs` |

Test the sign-in against Keycloak 26.8.2 with a realm that holds the client as eval-infra defines it, enabled
(`desktop/account/tests/keycloak/realm-market.json`), a scripted browser and a stand-in whoami: one test signs in,
the other creates an account through `prompt=create` and signs in with it. The test realm opens registration with
the address as the username, as eval-infra's realm does, but does not verify addresses (it has no mail). It needs
Docker:

```sh
cd desktop/account && sh tests/keycloak/run.sh
```

Keep `realm-market.json` in step with `clients.tf` when the client changes. Debug builds keep their own keychain
entry (`io.actuaria.studio.dev`), so they never touch the installed app's sign-in.
