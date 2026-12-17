# Wave 1b — 5 Local Features Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Ship wave 1b of Aster's 1,000-feature roadmap — five local, verifiable features (#989 undo, #590 money saved, #50 weekly time & data saved, #952 rewind, #52 workspaces) plus logo integration — on Windows with a green build.

**Architecture:** Single Rust owner thread owns all `src/` and `crates/` changes (storage, IPC, app.rs) to avoid merge conflicts on shared files. UI owner handles `assets/ui/`. One feature subagent per feature coordinates Rust-side + UI-side. Logo agent handles icon integration. Build agent verifies cargo test + Windows package.

**Tech Stack:** Rust (tao, webview2/com/webkitgtk), serde/serde_json, Vanilla JS frontend, Windows target x86_64-pc-windows-gnu.

**Spec:** `docs/superpowers/specs/2026-12-17-wave-1b-5-local-features-design.md`

## Global Constraints

- Do not rename or remove anything in `crates/storage/src/lib.rs` public API — only add.
- Windows is the ship target; Linux must keep compiling.
- Build green (`cargo test` pass) after each feature.
- Logo: `assets/brand/aster-icon-master.png` becomes the app icon.

## Review Focus

1. Undo stack TTL expires after 30s — expired entries must not restore.
2. Money saved estimate uses blocked tracker count × per-tracker rate, not real transactions.
3. Weekly rollup keyed by ISO week — week boundaries must not double-count.
4. Rewind full-text search must handle empty history gracefully (no crash, empty results).
5. Workspace switch must not lose tabs from the previous workspace (session persistence).

---

## Task Decomposition

### Task 1: Logo integration (app icon)

**Files:**
- Modify: `assets/brand/aster-icon-master.png` (already copied from user)
- Modify: `src/app.rs` — set window icon from logo
- Modify: `assets/brand/aster.ico` if regenerable from PNG

**Interfaces:**
- Consumes: logo PNG at `assets/brand/aster-icon-master.png`
- Produces: window displays Aster logo as icon on Windows + Linux

- [ ] Step 1: Verify logo PNG copied correctly at `assets/brand/aster-icon-master.png`
- [ ] Step 2: Add window icon setup in `src/app.rs` window creation (WebView2/tao icon)
- [ ] Step 3: Build and verify icon appears on window
- [ ] Step 4: Commit

### Task 2: Storage backbone — all feature storage additions

**Files:**
- Modify: `crates/storage/src/lib.rs` — add structs + methods for all 5 features

**Interfaces:**
- Consumes: existing `Settings`, `HistoryEntry`, `BlockedTracker` types
- Produces: new types/methods:
  - `UndoStack` with `push`, `pop`, `expire_older_than(30s)`
  - `MoneySaved` per-site totals + grand total
  - `WeeklySaved` ISO-week-keyed time/data rollup
  - `RewindIndex` full-text index over today's history + content
  - `WorkspaceSession` named group + tab persistence

- [ ] Step 1: Add `UndoEntry` struct + `UndoStack` with TTL expiry
- [ ] Step 2: Add `MoneySavedEntry` + `money_saved_total()` / `money_saved_by_site()`
- [ ] Step 3: Add `WeeklySaved` rollup keyed by ISO week
- [ ] Step 4: Add `RewindIndex` with `index_entry()` and `search_today()`
- [ ] Step 5: Add `WorkspaceSession` with create/switch/persist
- [ ] Step 6: Unit tests for each storage type (cargo test -p aster-storage)
- [ ] Step 7: Commit

### Task 3: IPC contract — UiCommand variants for all 5 features

**Files:**
- Modify: `src/ipc.rs` — add `UiCommand` enum variants

**Interfaces:**
- Consumes: nothing new
- Produces: `UiCommand` variants:
  - `UndoCloseTab`, `MoneySavedReport`, `WeeklySavedReport`, `RewindSearch { query }`
  - `WorkspaceCreate { name }`, `WorkspaceSwitch { id }`, `WorkspaceList`

- [ ] Step 1: Add `UndoCloseTab` variant
- [ ] Step 2: Add `MoneySavedReport` variant
- [ ] Step 3: Add `WeeklySavedReport` variant
- [ ] Step 4: Add `RewindSearch { query: String }` variant
- [ ] Step 5: Add `WorkspaceCreate { name }`, `WorkspaceSwitch { id }`, `WorkspaceList` variants
- [ ] Step 6: Build check (cargo check)
- [ ] Step 7: Commit

### Task 4: Feature #989 — 30-second undo for tab closes

**Files:**
- Modify: `src/app.rs` — handle `UndoCloseTab`, maintain undo stack, restore tab
- Modify: `assets/ui/app.js` — undo toast UI + restore button + keyboard shortcut

**Interfaces:**
- Consumes: `UndoStack` from Task 2, `UndoCloseTab` from Task 3
- Produces: toast after tab close with 30s restore button; `Ctrl+Shift+Z` shortcut

- [ ] Step 1: Rust side — push closed tab to undo stack on close, 30s TTL
- [ ] Step 2: Rust side — `handle_command(UndoCloseTab)` restores most recent undoable close
- [ ] Step 3: UI side — toast component with restore button, auto-dismiss after 30s
- [ ] Step 4: UI side — wire `send('UndoCloseTab')` to restore button
- [ ] Step 5: UI side — keyboard shortcut `Ctrl+Shift+Z` / `Cmd+Shift+Z`
- [ ] Step 6: Test undo flow end-to-end
- [ ] Step 7: Commit

### Task 5: Feature #590 — Money saved report

**Files:**
- Modify: `src/app.rs` — handle `MoneySavedReport`, return per-site + total
- Modify: `assets/ui/app.js` — money saved page (panel in insights or standalone)

**Interfaces:**
- Consumes: `MoneySaved` storage from Task 2, `MoneySavedReport` from Task 3
- Produces: page showing $ saved per site + grand total estimate

- [ ] Step 1: Rust side — `money_saved_by_site()` + `money_saved_total()` from blocked tracker counts
- [ ] Step 2: Rust side — `handle_command(MoneySavedReport)` returns JSON to UI
- [ ] Step 3: UI side — money saved page: site list + dollar amounts + total
- [ ] Step 4: Wire into insights/rewind nav or standalone page
- [ ] Step 5: Test money saved report displays correctly
- [ ] Step 6: Commit

### Task 6: Feature #50 — Weekly time & data saved

**Files:**
- Modify: `src/app.rs` — handle `WeeklySavedReport`, return weekly rollup
- Modify: `assets/ui/app.js` — weekly saved page with week-over-week chart/table

**Interfaces:**
- Consumes: `WeeklySaved` storage from Task 2, `WeeklySavedReport` from Task 3
- Produces: page showing weekly time/data saved vs baseline

- [ ] Step 1: Rust side — weekly rollup keyed by ISO week, time + data saved
- [ ] Step 2: Rust side — `handle_command(WeeklySavedReport)` returns JSON
- [ ] Step 3: UI side — weekly page: current week + previous weeks, totals
- [ ] Step 4: Wire into nav
- [ ] Step 5: Test weekly rollup correctness (week boundaries)
- [ ] Step 6: Commit

### Task 7: Feature #952 — Rewind (search everything seen today)

**Files:**
- Modify: `src/app.rs` — handle `RewindSearch`, search today's history + content
- Modify: `assets/ui/app.js` — rewind page (already exists as stub), search bar + results

**Interfaces:**
- Consumes: `RewindIndex` from Task 2, `RewindSearch { query }` from Task 3
- Produces: search results list from today's browsing history + page content

- [ ] Step 1: Rust side — index history entries + page content on navigation
- [ ] Step 2: Rust side — `handle_command(RewindSearch)` returns matching results
- [ ] Step 3: UI side — rewind page: search input, results list with favicon + title + URL + snippet
- [ ] Step 4: Handle empty history gracefully (empty state, no crash)
- [ ] Step 5: Test rewind search returns correct results for today's entries
- [ ] Step 6: Commit

### Task 8: Feature #52 — Workspaces (named tab groups)

**Files:**
- Modify: `src/app.rs` — handle `WorkspaceCreate/Switch/List`, session persistence
- Modify: `src/tabs.rs` — workspace-aware tab model
- Modify: `assets/ui/app.js` — workspace switcher UI + tab group per workspace

**Interfaces:**
- Consumes: `WorkspaceSession` from Task 2, workspace UiCommands from Task 3
- Produces: named workspaces with separate sessions, switchable via UI

- [ ] Step 1: Rust side — `WorkspaceSession` create/switch/list with session persistence
- [ ] Step 2: Rust side — tab model workspace-aware (tabs belong to workspace)
- [ ] Step 3: UI side — workspace switcher dropdown/button in chrome
- [ ] Step 4: UI side — create workspace dialog, switch workspace action
- [ ] Step 5: Test workspace switch preserves tabs per workspace
- [ ] Step 6: Commit

### Task 9: Build verification + Windows package + full test suite

**Files:**
- Modify: none (verification only)

**Interfaces:**
- Consumes: all completed tasks above
- Produces: green `cargo test`, Windows package built, logo verified

- [ ] Step 1: Run `cargo test` — all tests pass (153+)
- [ ] Step 2: Run `cargo check` for Linux target
- [ ] Step 3: Build Windows package via `scripts/package-windows.sh`
- [ ] Step 4: Verify logo appears as app icon
- [ ] Step 5: Ship report (features built, test count, build artifacts)
- [ ] Step 6: Commit

---

## Execution Note

This plan uses subagent-driven development. Each task above is implemented by a subagent; a reviewer checks each task before the next dependent task starts. Tasks 2-3 (storage + IPC) are prerequisites for all feature tasks and must complete first. Tasks 4-8 can proceed in parallel once Tasks 2-3 are done. Task 9 runs last.