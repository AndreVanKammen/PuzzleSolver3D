# Releases, Web Bundle, PWA & Deployment

On-demand reference for building and deploying the website, PWA offline caching, cross-platform desktop release builds, and self-hosted downloads.

## Web Bundle & Server Deployment
- Build: `cd crates/puzzlesolver-ui && trunk build --release` → outputs to `dist/`.
- Trunk copies static files referenced via `<link data-trunk rel="copy-file" ... />` in `crates/puzzlesolver-ui/index.html`:
  - `download.html`, `release-notes.html`, `manifest.webmanifest`, `sw.js`
  - `assets/icons/app_icon.png`, `icon-192.png`, `icon-512.png`, `icon-512-maskable.png`
- Deploy web app (do **not** pass `--delete` here so `/var/www/puzzle.kmn.info/html/downloads/` is preserved; uses `ksshaskpass`, do not pass `BatchMode=yes`):
  ```bash
  rsync -avz --exclude='.trunk-lock' dist/ andre@192.168.1.20:/var/www/puzzle.kmn.info/html/
  ```

## PWA Support (Android & iOS)
- `crates/puzzlesolver-ui/manifest.webmanifest` — standalone display, `#181a20` background/theme, `icon-192.png`, `icon-512.png`, and `icon-512-maskable.png` (368×368 icon centered in safe zone).
- `crates/puzzlesolver-ui/sw.js` — cache `puzzlesolver3d-v1`:
  - **Skips `/downloads/`** so large desktop archives and `manifest.json` always hit the network.
  - **Network-first** for navigations / HTML / `manifest.webmanifest` (picks up new hashed `.wasm`/`.js` immediately when online).
  - **Cache-first** with runtime caching for `.wasm`, `.js`, `.png`, `.css` (instant offline repeat launches).
  - When making a breaking cache layout change, bump `CACHE_NAME` in `sw.js` so old caches are purged on `activate`.

## Download Page & Web-Only UI
- `crates/puzzlesolver-ui/download.html` — auto-detects OS/architecture (`navigator.userAgentData` + fallback), highlights the matching platform card, fetches `./downloads/manifest.json` (`cache: "no-store"`) for version, date, and file sizes, and links its clickable top-right version pill to `./release-notes.html`.
- `crates/puzzlesolver-ui/release-notes.html` — dedicated release notes page fetching `./downloads/manifest.json` and `./downloads/release-notes.md` (`cache: "no-store"`), also linked from the clickable top-right version badge in the app menu bar.
- **Automatic release notes**: place release notes in `docs/RELEASE_vX.Y.Z.md`; `package-downloads` in `.github/workflows/build-releases.yml` (and `./scripts/deploy-downloads.sh` as a fallback) automatically copies the matching `docs/RELEASE_<ver>.md` (or latest `docs/RELEASE_*.md`) into `downloads/release-notes.md` so `download.html` updates on every release.
- Web-only Download triggers in `crates/puzzlesolver-ui/src/app.rs` are gated with `#[cfg(target_arch = "wasm32")]` (toolbar next to `Info` using `ToolbarIcon::Download`, `File` menu, `Help` menu, and mobile hamburger menu) and open `./download.html` via `ctx.open_url(egui::OpenUrl::new_tab("./download.html"))`.
- Includes collapsible unsigned-app first-run notes (Windows SmartScreen, macOS Gatekeeper `xattr -cr` expanded by default, Linux `tar -xzf`).

## GitHub Actions Desktop Releases (`.github/workflows/build-releases.yml`)
- The GitHub repo is **private** (free tier: 2,000 Linux-equiv. min/month; multipliers: 1× Linux, 2× Windows, 10× macOS).
- Triggers **only** on `workflow_dispatch` (optional `version` input) or `v*.*.*` tags so ordinary pushes consume 0 minutes.
- Uses Node 24-native actions (`actions/checkout@v6`, `actions/upload-artifact@v7`, `actions/download-artifact@v8`) and `Swatinem/rust-cache@v2`.
- Jobs:
  - `build-windows` (`windows-latest`) → `PuzzleSolver3D-windows-x64.zip`
  - `build-macos` (`macos-latest` — note `macos-14` was retired Nov 2026) → builds **both** `aarch64-apple-darwin` and `x86_64-apple-darwin` on one runner with `MACOSX_DEPLOYMENT_TARGET=11.0`, generates `AppIcon.icns`, wraps `.app` bundles with `Info.plist`, runs ad-hoc `codesign --force --deep --sign - "$app"`, zips with `ditto` → `PuzzleSolver3D-macos-arm64.zip`, `PuzzleSolver3D-macos-x64.zip`
  - `build-linux` (`ubuntu-22.04` with GTK3/X11/Wayland/OpenGL dev libs) → `PuzzleSolver3D-linux-x64.tar.gz`
  - `package-downloads` (`ubuntu-latest`) → combines all 4 archives + generated `manifest.json` into a single `PuzzleSolver3D-downloads` artifact.

## Deploying Desktop Downloads
- Script: `./scripts/deploy-downloads.sh [unzipped-downloads-dir]`
  - With no arg, downloads the latest successful `PuzzleSolver3D-downloads` artifact via `gh run download`.
  - Runs `rsync -avz --delete --chmod=D755,F644` to `andre@192.168.1.20:/var/www/puzzle.kmn.info/html/downloads/`.
  - **Important:** `--chmod=D755,F644` is required so nginx (`www-data`) can read `downloads/` (otherwise `mktemp -d`'s `0700` causes HTTP 403 / *"File wasn't available on site"*).
