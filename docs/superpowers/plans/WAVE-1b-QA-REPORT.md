# Wave 1b QA Report — 5 Local Features (#989, #590, #50, #952, #52)

**Repo:** E:\PROJECTS\RUST\Aster\Aster-0.1.0-source  
**Branch:** master  
**Reviewed against:** commits through `33febdaeac3eeccbf65bc76d0d7a0897801efc89` (HEAD, "feat(rust): wave 1b storage + app handlers")  
**Design spec:** docs/superpowers/specs/2026-12-17-wave-1b-5-local-features-design.md  
**Plan:** docs/superpowers/plans/2026-12-17-wave-1b-5-local-features-plan.md  
**Review date:** 2026-12-17

---

## Executive summary

All five features have **Rust-side storage types and `handle_command` arms** and the IPC contract variants are all present, but **only #989 (undo) is functionally wired end-to-end — and even that has a broken keyboard shortcut.** #590 (money saved), #50 (weekly saved), #952 (rewind), and #52 (workspaces) are each broken or only partially wired between Rust and the UI. None of the five features is fully correct, consistent, and complete against the spec as committed.

> **Environmental note:** `cargo test` / `cargo check` could not be executed in this environment. The local Rust toolchain fails with `dlltool ... CreateProcess ... STATUS_ACCESS_VIOLATION` when compiling `windows-sys`/`getrandom` (a pre-existing MinGW/toolchain issue, unrelated to wave 1b code). Test coverage below is therefore a **static review of test code**, not executed results.

---

## Commit inventory (wave 1b)

| Commit | Summary |
|--------|---------|
| `e8bfb98` | feat(plan): design doc, implementation plan, logo |
| `8e8ba7f` | chore: baseline source tree + wave 1b IPC contract (UiCommand variants) |
| `40563f3` | feat(ui): 30-second undo close tab toast + restore shortcut |
| `d98e87f` | feat(ui): money saved report page (#590) |
| `15daebf` | feat(ui): rewind page with search bar and today's results |
| `383a2ac` | feat(ui): add Weekly Saved page (feature #50) |
| `33febda` | feat(rust): wave 1b storage + app handlers (#989, #590, #50, #952, #52) |

---

## Feature-by-feature findings

### #989 Undo — 30s TTL undo stack, toast, restore button, Ctrl+Shift+Z
**Status: mostly functional, 1 bug**

| Spec item | Finding |
|-----------|---------|
| `UndoStack` with `push`/`pop`, 30s TTL | ✅ `crates/storage/src/lib.rs`: `UndoEntry` + `UndoStack`, `UNDO_TTL_MILLIS = 30_000`, `push` drops expired entries first, `pop` returns most recent non-expired. Tests: `undo_stack_pop_order_and_ttl`. |
| Closed tab pushed to undo stack on close | ✅ `src/app.rs::close_tab` pushes `UndoEntry` to `storage.undo_stack` before dropping the webview. |
| `handle_command(UndoCloseTab)` restores tab | ✅ Present (`src/app.rs`), pops most recent non-expired entry and reopens it. |
| Toast with Restore button, auto-dismiss after 30s | ✅ `assets/ui/app.js`: `showUndoToast` / generic `toast()` renders Restore button (`cmd: 'undoCloseTab'`), `ms: 30000`. Clicking Restore works end-to-end. |
| `Ctrl+Shift+Z` / `Cmd+Shift+Z` shortcut | ⚠️ **BUG** — JS matcher recognizes `KeyZ`+shift+mod → action `undoCloseTab` (app.js:1048), but `ACTIONS['undoCloseTab']` calls `send('UndoCloseTab')` (**PascalCase**) at app.js:970. The UI wire format is camelCase (`undoCloseTab`, per `#[serde(rename_all = "camelCase")]` in `src/ipc.rs`), so `{"cmd":"UndoCloseTab"}` fails deserialization and is logged as "bad UI command". **Ctrl+Shift+Z does nothing.** Fix: `send('undoCloseTab')`. |
| Unit tests | ✅ Storage-layer TTL/order tests exist. No `app.rs` integration test for the `UndoCloseTab` arm. |

**Verdict:** Restore-button flow works; keyboard shortcut is broken by a case mismatch.

---

### #590 Money saved — per-site + total USD estimate
**Status: NOT functional end-to-end**

| Spec item | Finding |
|-----------|---------|
| Storage: `MoneySavedEntry`, `money_saved_total()`, `money_saved_by_site()`, `add_blocked()`, persistence to `money_saved.json` | ✅ `crates/storage/src/lib.rs` has a complete persisted money-saved system (`MoneySavedEntry`, `money_saved: HashMap`, `add_blocked`, `money_saved_total`, `money_saved_by_site`, `load_money_saved`, `USD_PER_TRACKER`, `usd_for`) plus tests (~line 2820). |
| `handle_command(MoneySavedReport)` returns JSON | ✅ Present in `src/app.rs` (sends `moneySavedReport` with `totalBlocked`/`totalUsd`/`usdPerTracker`/`sites`). |
| **But** `app.rs` does **not use** storage's money-saved system | ❌ `app.rs` duplicates the logic with its own App-level `blocked_total`/`blocked_by_site` (`money_saved_total()`, `money_saved_by_site()` at app.rs:1998-2019). `record_block()` (app.rs:1985) updates only App-level state and **never calls `storage.add_blocked()`**, so `storage.money_saved` is loaded from disk but never updated at runtime → money saved is **not persisted** across restarts and the storage methods are dead code from `app.rs`. |
| UI `pageMoneySaved` | ❌ `app.js:2977` calls `request('MoneySavedReport')`, which routes through `UiCommand::Request { kind: "MoneySavedReport" }` → `answer_request()` (src/app.rs:2042) has **no "MoneySavedReport" kind** → returns `"unknown request kind"` error → promise rejects → `draw(null)` → page shows empty. |
| UI receive handling | ❌ `window.Aster.receive` switch (app.js:3033) has **no `case 'moneySavedReport'`**, so even `send('MoneySavedReport')` would be logged as an unknown message and ignored. (A `moneySavedReport` mock case exists only inside `installMock()`, the dev-only standalone backend at app.js:3310.) |

**Verdict:** Money saved page displays no data in a real build. The Rust handler sends a message the UI never handles; the UI instead uses a request kind that doesn't exist.

---

### #50 Weekly time & data saved — ISO-week rollup, UI page
**Status: NOT functional end-to-end**

| Spec item | Finding |
|-----------|---------|
| Storage: `WeeklySavedEntry`, `iso_week()`, `add_weekly_saved()`, `weekly_saved()`, persistence | ✅ `crates/storage/src/lib.rs`: `WeeklySavedEntry`, `iso_week()` with known-date tests (`iso_week_matches_known_dates`), `add_weekly_saved` (accumulates, no double-count), `weekly_saved()` (newest first), persisted to `weekly_saved.json`, tests `weekly_saved_accumulates_and_sorts_newest_first` / `weekly_saved_roundtrips_to_disk`. |
| `handle_command(WeeklySavedReport)` returns JSON | ✅ Present in `src/app.rs` (sends `weeklySavedReport` from `storage.weekly_saved()`). |
| UI `pageWeeklySaved` | ❌ `app.js:3008` calls `request('WeeklySavedReport')` → `answer_request` has **no "WeeklySavedReport" kind** → error → `draw(null)` → "No weekly data yet". |
| UI receive handling | ❌ No `case 'weeklySavedReport'` in `window.Aster.receive`. |
| Week-boundary correctness | ✅ Storage logic is sound (`iso_week` Monday–Sunday, accumulates per week). Not exercised through the UI. |

**Verdict:** Weekly saved page displays no data in a real build. Same `request()`-vs-direct-message + missing receive-case defect pattern as #590.

---

### #952 Rewind — search today's history + content
**Status: partially works, but bypasses the Rewind machinery**

| Spec item | Finding |
|-----------|---------|
| Storage: `RewindEntry`, `RewindIndex`, `index_entry()` (dedupe by URL), `search_today()` (today-only, all terms, empty-safe) | ✅ `crates/storage/src/lib.rs`: complete in-memory index, dedupe by URL, today-only UTC filter, case-insensitive multi-term matching across url/title/content_snippet, empty query returns all today's entries, never crashes. Tests cover dedupe/today-filter/empty-history (~line 1984). |
| Index populated on navigation | ✅ `src/app.rs::on_page_load` calls `storage.index_entry(&u, &t, "", now_millis())` on finished http/https loads. (`content_snippet` is `""` — body-text capture noted as a follow-up in the code comment.) |
| `handle_command(RewindSearch { query })` | ✅ Present in `src/app.rs` (sends `rewind` from `storage.search_today()`). |
| UI `pageRewind` | ⚠️ `app.js:2902` uses `request('history', { query, limit })` — the **generic history API**, filtered client-side by today — **not** `send('RewindSearch')` / `storage.search_today`. On form submit it calls `send('RewindSearch', ...)` (app.js:2911) but the response is ignored (no `case 'rewind'` in receive), and `fetchResults` still uses `request('history')`. So the `RewindSearch` command + `RewindIndex` + `index_entry` are **dead code from the UI perspective**. |
| Empty history graceful | ✅ UI renders "Nothing yet today" empty state; `search_today` returns empty vector. |
| Full-text over page content | ⚠️ `content_snippet` is always `""` today; spec/code note this is a follow-up. Acceptable as a known limitation, but the UI doesn't use the index at all. |

**Verdict:** Rewind page shows today's pages via the history API (functional-ish), but it does **not** use the `RewindSearch`/`RewindIndex` machinery as designed. The Rust index work is unused by the UI.

---

### #52 Workspaces — named tab groups, switchable, session persistence
**Status: NOT wired end-to-end (storage only)**

| Spec item | Finding |
|-----------|---------|
| Storage: `WorkspaceSession`, `save_workspace`/`load_workspace`/`remove_workspace`/`workspaces`, persistence to `workspaces.json` | ✅ `crates/storage/src/lib.rs`: complete + test `workspace_roundtrip`. |
| `handle_command(WorkspaceCreate/Switch/List)` | ❌ **MISSING** — `src/app.rs::handle_command` (app.rs:1468-1970) has sections for window/tabs/data/extensions/providers/agent/devtools/page-tools but **no workspace arms**. The IPC variants exist (`src/ipc.rs:224-232`) but are never handled. |
| Workspace-aware tab model (`src/tabs.rs`) | ❌ **No workspace changes in `src/tabs.rs`** (grep found zero matches). Tabs are not assigned to/persisted per workspace. |
| UI workspace switcher | ⚠️ Chrome exists: `index.html` `#btn-workspace` (`data-act="workspaceMenu"`), `workspaceMenu()` (app.js:1353), `createWorkspaceDialog()` → `send('WorkspaceCreate', { name })` (app.js:1420), workspace listed in `ACTIONS` (app.js:991, 1831). |
| **But** UI sends PascalCase commands | ❌ `send('WorkspaceSwitch', ...)` (app.js:1360) and `send('WorkspaceCreate', ...)` (app.js:1420) use **PascalCase**; wire format is camelCase (`workspaceSwitch`/`workspaceCreate`) → fail deserialization. |
| **But** no state sync | ❌ `state_json()` (app.rs:593-604) does **not** include workspaces; `applyState` reads `st.workspaces`/`st.activeWorkspaceId` (app.js:643-644) but they are never sent by Rust → `S.workspaces` stays empty → workspace menu lists nothing. No `case 'workspaces'` receive handler. |
| Session persistence per workspace | ❌ Not implemented: no workspace-aware tabs, no per-workspace session save/restore. Switching would lose tabs (violates plan review focus #5). |

**Verdict:** Workspace storage exists, but there is no Rust command handler, no state sync, no tab persistence, and the UI commands won't deserialize. Feature #52 is not functional.

---

## Cross-cutting issues

1. **Command case mismatches (wire format).** `UiCommand` uses `#[serde(rename_all = "camelCase")]`, so the wire names are `undoCloseTab`, `workspaceSwitch`, `workspaceCreate`, `reopenClosedTab`, etc. The UI calls `send('UndoCloseTab')` (app.js:970), `send('WorkspaceSwitch', ...)` (app.js:1360), `send('WorkspaceCreate', ...)` (app.js:1420) — all PascalCase — which fail to deserialize. Correct examples: `send('reopenClosedTab')` (app.js:969), toast `cmd: 'undoCloseTab'` (app.js:1473).

2. **`request()` vs direct `send()` for reports.** The money/weekly UI pages use `request('MoneySavedReport')` / `request('WeeklySavedReport')`, which route through `UiCommand::Request { kind }` → `answer_request()`. Neither kind exists in `answer_request`, so both pages error out. The Rust side instead handles `UiCommand::MoneySavedReport` / `UiCommand::WeeklySavedReport` as direct commands that emit `moneySavedReport` / `weeklySavedReport` messages — but the UI `receive` switch has no cases for those message types. The UI must either `send('MoneySavedReport')` + add `case 'moneySavedReport'`, or expose the data through an existing `request` kind (e.g. fold into `insights`).

3. **Duplicated money-saved logic.** `app.rs` re-implements `money_saved_total()` / `money_saved_by_site()` / `usd_for` / `USD_PER_TRACKER` using App-level `blocked_total`/`blocked_by_site`, duplicating `crates/storage/src/lib.rs`'s persisted `MoneySavedEntry` / `add_blocked` / `money_saved_total` / `money_saved_by_site`. `record_block()` never writes to storage, so the storage copy is never populated or persisted.

4. **Missing `app.rs` integration tests.** Storage layer has unit tests for undo/weekly/rewind/money/workspaces, but there are no tests exercising `handle_command` arms (UndoCloseTab, MoneySavedReport, WeeklySavedReport, RewindSearch, or the missing workspace arms).

5. **Build not verifiable.** `cargo test`/`cargo check` cannot run here due to the broken toolchain (`dlltool` `STATUS_ACCESS_VIOLATION` on `windows-sys`/`getrandom`). This is environmental and pre-existing; it blocks build-green verification required by the plan (Task 9).

---

## Correct / complete (spec-conformant) items

- IPC contract: all `UiCommand` variants present (`src/ipc.rs:212-232`) — undo, moneySavedReport, weeklySavedReport, rewindSearch, workspaceCreate, workspaceSwitch, workspaceList.
- Storage types: `UndoStack`/`UndoEntry` (30s TTL), `WeeklySavedEntry` + `iso_week()`, `RewindIndex`/`RewindEntry`, `WorkspaceSession` — all with unit tests, none remove/rename existing public API (constraint honored).
- `handle_command` arms present for: `UndoCloseTab`, `MoneySavedReport`, `WeeklySavedReport`, `RewindSearch`.
- Undo toast (Restore button, 30s auto-dismiss) works via click; `close_tab` pushes to undo stack.
- Rewind index populated on page load; empty-history safe.
- Money saved estimate formula documented (`USD_PER_TRACKER` derived from 55_000 bytes × $8/GB) and explicitly labeled as an estimate, not real transactions (spec §Constraints/#590).

---

## Missing / broken (requires fixes)

| # | Item | Fix needed |
|---|------|-----------|
| 1 | #989 Ctrl+Shift+Z shortcut broken | `app.js:970` `send('UndoCloseTab')` → `send('undoCloseTab')`. |
| 2 | #590 money saved page shows no data | Change `pageMoneySaved` to `send('MoneySavedReport')` and add `case 'moneySavedReport'` to `receive`, OR add a `request` kind. Prefer routing through storage: `record_block()` → `storage.add_blocked()` so data persists. |
| 3 | #50 weekly saved page shows no data | Same pattern as #2 for `WeeklySavedReport` / `weeklySavedReport`. |
| 4 | #952 rewind bypasses RewindIndex | Wire `pageRewind` to `send('RewindSearch')` + handle `case 'rewind'` in `receive`, using `storage.search_today` results; stop relying on `request('history')` for the search path. |
| 5 | #52 workspaces not wired | Add `handle_command` arms for `WorkspaceCreate`/`WorkspaceSwitch`/`WorkspaceList` in `app.rs`; include workspaces in `state_json()`/`applyState`; fix UI command case; make `tabs.rs` workspace-aware and persist per-workspace sessions. |
| 6 | Money-saved duplicated between `app.rs` and `storage` | Drive `MoneySavedReport` from `storage.money_saved_total()`/`money_saved_by_site()` and call `storage.add_blocked()` in `record_block()`. |
| 7 | No `handle_command` integration tests | Add tests for the command arms (or an end-to-end undo test). |
| 8 | Build green not verifiable here | Fix local toolchain; run `cargo test -p aster-storage` and `cargo test` (plan Task 9). |

---

## Overall verdict

**Are all 5 features fully wired end-to-end? No.**

- #989 Undo: substantially wired, but the Ctrl+Shift+Z shortcut is broken (case mismatch); Restore button works.
- #590 Money saved: **not functional** (UI uses nonexistent request kind; no receive case; storage persistence bypassed).
- #50 Weekly saved: **not functional** (same pattern).
- #952 Rewind: **partially functional** (shows today's history via the generic history API) but does not use the `RewindSearch`/`RewindIndex` machinery built on the Rust side.
- #52 Workspaces: **not wired** (storage complete; no command handler, no state sync, no tab persistence, UI commands malformed).

**Commit hash reviewed:** `33febdaeac3eeccbf65bc76d0d7a0897801efc89` (HEAD).

**Recommended next step:** Fix items 1–6 above, then run `cargo test -p aster-storage` and `cargo test` (once the toolchain is repaired), and re-review before shipping wave 1b.
