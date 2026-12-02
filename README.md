# Store Day Tracker

A phone app (installable web app / PWA) for store managers: log the close-of-day register
transaction count each morning, see trends, plan staffing by weekday, and track tasks.
Works offline and installs to the home screen on iPhone and Android, with no app store needed.

- **Rust core** (`core/`) compiled to WebAssembly: data model and validation, analytics,
  staffing tiers, 7-day forecast, import/export. 18 unit tests.
- **UI shell** (`web/`): plain HTML/CSS/JS, mobile-first, no CDNs, so it works offline.
- **Data** stays on each phone (localStorage). Backups can be shared as JSON or saved as CSV for Excel.

## Cigarette count (Count tab)

Rebuilt from the standalone Cig Count app (© Craft2Press LLC). Walk each section (Main Racks,
Cage Cartons ×10, Loose Packs, Display), type one number per row, tap **Done** to move on.
Finished counts are kept in history with the change vs. the previous count, and can be copied or
shared as CSV. Sections are editable under **Count → Count sections**.

## Build

Requires Rust (`rustup`), the `wasm32-unknown-unknown` target, `wasm-bindgen-cli` 0.2.130, and Node.

```powershell
.\build.ps1 -Test        # run tests, build wasm into web\pkg, stamp new app version
node tools\serve.mjs     # http://localhost:8080
```

The `web\` folder is the whole app. Upload it to any **HTTPS** static host
(GitHub Pages, Cloudflare Pages, Netlify). HTTPS is required for install and offline use.
Each build stamps a new version, so installed phones show an "Update" prompt.

## Rolling out to managers

1. Host `web\` and send managers the link.
2. iPhone: open it in Safari, then Share → Add to Home Screen. Android: open it in Chrome, then ⋮ → Install app.
3. Each manager fills in **More → Store profile** (store #, name, region).
4. Backups: **More → Share backup…** sends a JSON file (e.g. by email or Teams) to the RM or to yourself.

Data from the original single-file HTML tracker is migrated automatically when it's opened
in the same browser.

## Roadmap: regional manager view

The data is already shaped for this: every backup carries the store profile and a stable
per-device ID, and entries carry `updatedAt` timestamps. Next step: a small Rust (axum)
sync server that reuses `day_tracker_core`, with manager sign-in and an RM dashboard that
compares the stores in a region.
