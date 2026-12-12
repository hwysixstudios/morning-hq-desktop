# Morning HQ for Mac and Windows

A small native shell (Tauri 2) around the live site, https://dash.eekemini.com.
The window loads the site itself, so anything deployed to Cloudflare Pages shows up the next
time the app opens. No reinstall needed for UI changes.

## What the shell adds

- Mac menu bar (File › Quick Add ⌘N, Sync ⌘S, View › Reload ⌘R) and a menu bar extra with the ek mark
- Windows tray icon (click to open, right-click for the menu)
- Global quick add from anywhere: ⌘⇧Space on Mac, Ctrl+Shift+Space on Windows
- Native notifications: the site's `new Notification(...)` goes to macOS / Windows notifications,
  plus a "Good morning, ek" summary at 6:00 AM (toggle: Morning Notification)
- Open at Login toggle. On Windows it's on from the first run, and a start at login opens full screen
  (F11 or Esc leaves full screen, or Full Screen On/Off in the tray)
- Closing the window keeps the app in the menu bar / tray; quit from the menu
- The title bar follows the site's light/dark theme-color
- Links that leave the app (anything not dash.eekemini.com or the Cloudflare Access login) open in
  the default browser
- Self-updates for the shell (Check for Updates…, plus a quiet check every 6 hours)

## Sign-in

The Cloudflare Access login happens inside the window, the same as in a browser. The
`CF_Authorization` cookie is kept in the app's own web storage, so you sign in once per
Access session length. On the Mac the app presents a Safari user agent so Google sign-in
(if Access uses it) doesn't reject the embedded web view.

## Build locally (Mac)

Needs Rust (`rustup`) and Bun.

```bash
cd desktop
bun install
bunx tauri build --bundles app,dmg
```

Output: `src-tauri/target/release/bundle/dmg/Morning HQ_<version>_aarch64.dmg`.
`bunx tauri dev` runs it without bundling.

## Releases (Mac + Windows)

`.github/workflows/release.yml` builds a universal Mac .dmg and a Windows -setup.exe on GitHub
Actions and publishes them, with `latest.json` for the updater.

1. Bump `version` in `src-tauri/tauri.conf.json` (and `Cargo.toml`).
2. Push a tag: `git tag v1.0.1 && git push --tags`.

The updater signing key lives at `~/.tauri/morning-hq.key` on the Mac (never commit it). Its
contents go in the repo secret `TAURI_SIGNING_PRIVATE_KEY`:

```bash
gh secret set TAURI_SIGNING_PRIVATE_KEY < ~/.tauri/morning-hq.key
```

## Unsigned builds

There's no Apple Developer ID or Windows code-signing certificate yet, so:

- Mac: the first time, right-click Morning HQ in Applications › Open › Open. (Builds made on
  this Mac open normally.)
- Windows: SmartScreen shows "Windows protected your PC" › More info › Run anyway.

Adding a $99/yr Apple Developer ID later removes the Mac prompt; the workflow just needs the
certificate secrets.
