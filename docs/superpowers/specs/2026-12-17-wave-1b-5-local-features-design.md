# Wave 1b Design Doc — 5 Local Features (#989, #590, #50, #952, #52)

**Date:** 2026-12-17
**Project:** Aster browser (Rust, WebView2 Windows / WebKitGTK Linux)
**Status:** Approved — proceeding to implementation
**Scope:** Wave 1b of the 1,000-feature roadmap. All 5 features are local, no external API keys, all verifiable on a fresh Windows build.

---

## Intent / Why

Ship the next slice of the 1,000-feature doc — five local, verifiable features that build entirely on existing Aster primitives (closed-tab stack, tracker blocker counters, storage history, GroupInfo model, session storage). Keep the build green every wave. Use the provided logo (`assets/brand/aster-icon-master.png`) as the app icon.

## Features

| # | Feature | Builds on | User-facing behavior |
|---|---------|-----------|---------------------|
| #989 | 30-second undo for anything | `reopenClosedTab` / closed-tab stack | Toast after close with 30s restore button |
| #590 | Money saved report | `blocked_by_site` HashMap + `blocked_total` | Per-site tracker-blocked dollar estimate + total |
| #50 | Weekly time & data saved | Storage history + blocked counts | Weekly rollup of time/data saved vs baseline |
| #952 | Rewind | Storage history (search everything seen today) | Full-text search over today's history + page content |
| #52 | Workspaces | `GroupInfo` model + session storage | Named tab groups, switchable, separate sessions |

## Non-Goals

- AI features (#75 ask all tabs, #151 offline AI sidebar, #951 magic wand) — need user's API key, not verifiable
- Cross-device sync, server components
- macOS/Android builds
- Domain impersonation / serve-your-own-page-under-another-domain (firm refusal, already built honest local edit-as-HTML instead)

## Constraints

- Do **not** rename or remove anything in `crates/storage/src/lib.rs` public API — only add.
- Windows is the ship target; Linux must keep compiling.
- Build green (`cargo test` pass) after each feature.
- Single Rust owner thread touches all `src/` and `crates/` changes (avoids merge conflicts on shared files).
- UI owner handles `assets/ui/` (app.js, index.html, style.css) against the locked Rust contract.

## Approaches Considered

1. **All 16 wave-1b features at once** — rejected. Includes AI features not verifiable without an API key.
2. **User picks individual features** — rejected. Working notes already ranked these 5 as lowest-risk sub-wave.
3. **5 local features in one wave** — **selected.**

## How (Builder Calls)

- **Rust owner:** Add storage fields/methods + `UiCommand` variants + `handle_command` arms in `app.rs`. Owns `crates/storage/src/lib.rs`, `src/ipc.rs`, `src/app.rs`.
- **UI owner:** Add pages/panels in `app.js`, wire commands, update `index.html`/`style.css`. Owns `assets/ui/`.
- **Feature subagents:** One per feature for Rust-side logic, coordinated by the Rust owner.
- **Logo:** `assets/brand/aster-icon-master.png` becomes the app icon (Windows `aster.ico` + Linux window icon).
- **Storage layout:** New files under the profile dir; weekly rollups keyed by ISO week; undo stack with 30s TTL.

## Left to the Builder

- Exact field names, UI copy, toast timing, storage file layout, icon sizing.

---

This design is approved. Proceed to plan and implementation.