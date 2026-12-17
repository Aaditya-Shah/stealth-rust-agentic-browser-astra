# Aster — "build all 1,000 features" (wave build)

User (Aaditya) wants the full "Aster: 1,000 features" doc built
(https://claude.ai/artifact/5RwB9hdcZofHVTGfWpG5Kg, slug 5RwB9hdcZofHVTGfWpG5Kg).
250 + 50 are already folded into the 1,000. Build in WAVES, ship a fresh Windows build +
report after each, use the doc's feature numbers. Keep the build green every wave.
FIRM REFUSAL: do NOT build serve-your-own-page-under-another-domain (domain impersonation —
deceives the real site's third-party visitors). Honest local "edit as HTML" already built (round 3).
Fold/drop duplicates and say so.

## Build hygiene
- cargo from /home/user with `--manifest-path /mnt/project-files/rust-browser/Cargo.toml`
- CARGO_TARGET_DIR: target-main (debug/test), target-win (windows release), target-crates (leaf)
- Windows package: `CARGO_TARGET_DIR=/home/user/target-win bash scripts/package-windows.sh`
  then build aster-ctl.exe separately (`-p aster-agentbridge --bin aster-ctl --target x86_64-pc-windows-gnu`),
  copy into dist/Aster-0.1.0-windows-x64/, re-zip, re-sha. Source zip: rsync-exclude target*/dist/.git, zip.
- rustfmt-on-save linter rewrites app.rs after each Edit → re-read target lines right before each Edit.
- Headless UI check: xvfb-run -a --server-args="-screen 0 1280x800x24", env
  LIBGL_ALWAYS_SOFTWARE=1 WEBKIT_DISABLE_COMPOSITING_MODE=1 WEBKIT_DISABLE_DMABUF_RENDERER=1 GALLIUM_DRIVER=llvmpipe,
  run target-main/debug/aster, sleep ~9, `import -window root shot.png`.
- UI is single-owner app.js (195KB) + index.html + style.css. Let ONE UI subagent wire all three
  against a LOCKED Rust contract. Thread owns all Rust.

## DONE — wave 1a (2026-12-17), shipped + reported
- #189 Table→spreadsheet: content_script::TABLE_EXPORT, IPC exportTables, palette "Export Tables to Spreadsheet"
- #955 Page→podcast (read aloud): content_script::READ_ALOUD (speechSynthesis), IPC readAloud, palette "Read This Page Aloud"
- #134 Privacy audit: app.rs blocked_by_site HashMap + record_block() in NavigationBlocked/SubresourceBlocked arms,
  answer_request "privacyAudit" kind, UI page aster://privacy (PAGES.privacy=pagePrivacy, INTERNAL_META.privacy)
- #1 Memory limit: storage Settings.max_awake_tabs (0=no limit, 0..=512), apply arm + KEYS,
  app.rs enforce_awake_cap() called from activate() and sleep_idle_tabs(), settings row "Keep at most this many tabs loaded" key maxAwakeTabs
- 153 tests pass. dist zips refreshed (windows 4.8MB incl aster-ctl.exe sha 901c588e..., source 2.6MB sha 488357a4...). NOT run on real Windows.

## NEXT — wave 1b (remaining 16 signature picks)
Prefer self-contained LOCAL features first (verifiable without an API key), then AI ones (need user's own API key at runtime):
LOCAL, verifiable:
- #952 Rewind — search everything seen today (history + page text today). Build on storage history.
- #590 Money saved report — compute from blocked trackers / data saved estimate.
- #50 Weekly time & data saved — stats report page/view.
- #989 30-second undo for anything — undo stack for closed tabs / recent destructive UI actions.
- #52 Workspaces (work/study/personal) — named tab-group sets / profiles in model+storage.
- #404 Sync by QR code — generate a QR encoding bookmarks/settings for another device to scan.
- #264 Research boards — canvas page to drop pages/quotes/images (local, heavy UI).
- #954 Page to slides — extract headings/sections → simple slide view (local-ish).
- #975 Magic box — sort messy tabs (heuristic by host/topic; AI optional).
- #51 Split view (2–4 panes) — tile multiple content webviews (heavy, core work).
- #251 Page memory — cache page snapshots so pages open offline (heavy storage).
AI (need API key): #75 Ask all tabs, #151 Offline AI sidebar, #185 step-by-step agent (partly in round-3 bridge),
  #951 Magic wand, #557 Review pros & cons.
Suggested next sub-wave (1b-local, lowest risk): #989 undo, #590 money saved, #50 weekly report, #952 rewind, #52 workspaces.

## Then
20 areas × 50 features down the doc (first area "Speed and memory"). Fold/drop dups, say so, use doc numbers in reports.
