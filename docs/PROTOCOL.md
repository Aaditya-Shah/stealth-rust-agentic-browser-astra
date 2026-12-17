# Aster UI <-> Rust protocol (v1)

This is the contract between the browser UI (HTML/CSS/JS in `assets/ui/`, rendered in the
"chrome" webview) and the Rust core (`src/`). Both sides must follow it exactly.

## Architecture

- One native window (tao), **undecorated** (custom title bar drawn by the UI).
- **Chrome webview**: fills the whole window. Draws sidebar (vertical tabs), toolbar,
  native-style window buttons (Windows 11 caption buttons on Windows, GNOME-style on Linux,
  traffic lights only on macOS), overlays (command palette, menus, toasts) and **all internal
  pages** (new tab, settings, history, bookmarks, downloads, extensions, about).
  Loaded from the custom protocol `asterui` (files embedded in the binary):
  `asterui://localhost/index.html` on Linux/macOS, `http://asterui.localhost/index.html` on
  Windows/Android (wry's convention). UI files: `index.html`, `style.css`, `app.js`, `logo.svg`.
- **Content webviews**: one per *awake* web tab, created as children of the window, sitting
  on top of the chrome webview inside the "content rect" the UI reports. Only the active tab's
  webview is visible. Internal pages (`aster://...`) have NO content webview: the UI renders them
  itself in the content rect, and the core hides all content webviews.
- **Sleeping tabs**: background tabs idle longer than `settings.sleepTabsAfterMins` have their
  webview destroyed (memory freed). The tab keeps url/title/favicon and wakes on activation.
  Restored-session tabs start asleep (lazy loading). Pinned tabs never sleep... they do sleep,
  but are listed first.
- When the UI shows a full-window overlay (command palette, menu that overlaps content,
  dialogs), it sends `setContentVisible {visible:false}` and back to `true` on close, because
  native child webviews always draw above the chrome webview.

## Transport

- UI -> Rust: `window.ipc.postMessage(JSON.stringify({cmd: "...", ...fields}))`
- Rust -> UI: Rust calls `window.Aster.receive(<json object>)`. The UI must define
  `window.Aster = { receive(msg) {...} }` before sending `ready`.
- All field names are camelCase. Tab and group ids are integers (JS numbers).

## Data shapes (Rust -> UI)

```ts
Tab = {
  id: number, url: string,          // url "aster://newtab", "aster://settings", ... for internal pages
  title: string, favicon: string|null, // favicon: absolute URL or data: URL
  loading: boolean, pinned: boolean, group: number|null,
  sleeping: boolean, canGoBack: boolean, canGoForward: boolean,
  blocked: number,                    // trackers blocked on the current page
  themeColor: string|null,            // page's <meta name=theme-color>, for toolbar tint
  zoom: number,                       // 1.0 = 100%
  secure: boolean,                    // https
  audible: boolean, muted: boolean
}
Group = { id: number, name: string, color: string, collapsed: boolean }
State = { tabs: Tab[], groups: Group[], activeId: number|null,
          focusMode: boolean, isMaximized: boolean, platform: "windows"|"linux"|"android"|"macos",
          memory: { awakeTabs: number, sleepingTabs: number } }
Settings = see aster_storage::Settings (camelCase fields)
```

## Rust -> UI messages (`window.Aster.receive(msg)`)

| type | fields | when |
|---|---|---|
| `state` | `state: State` | after `ready`, and whenever tabs/groups/active tab/window change (send the whole State; it is small) |
| `tab` | `tab: Tab` | a single tab changed (title, loading, url, favicon...). UI merges by id |
| `settings` | `settings: Settings` | after `ready` and after any setting changes |
| `response` | `reqId: number, ok: boolean, data: any, error?: string` | reply to a `request` |
| `bookmarked` | `url: string, bookmarked: boolean` | after toggleBookmark, and on every active-tab url change |
| `download` | `download: DownloadEntry` | download started / finished |
| `toast` | `text: string, kind: "info"|"success"|"error"` | short notification |
| `command` | `action: string` | a keyboard shortcut was pressed inside a web page; UI runs the same action it runs for its own shortcut (see Shortcuts) |
| `find` | `matches: number` (optional) | find-in-page result |

## UI -> Rust commands (`{cmd, ...}`)

Window:
- `ready` – UI loaded. Rust replies with `settings`, `state`.
- `windowMinimize`, `windowToggleMaximize`, `windowClose`
- `windowDrag` – start dragging the window (UI sends on mousedown in empty title-bar area)
- `windowResize {edge}` – edge: "n","s","e","w","ne","nw","se","sw" (UI has 5px invisible edge zones)
- `setContentRect {x, y, width, height}` – CSS pixels relative to the window's top-left
  (Rust converts with the scale factor). Sent on load and whenever layout changes (sidebar
  toggle, resize, focus mode, animations' end).
- `setContentVisible {visible}` – hide/show the active content webview (for overlays).

Tabs:
- `newTab {url?: string, background?: boolean}` – url omitted => `aster://newtab`
- `closeTab {id}`; `reopenClosedTab`
- `activateTab {id}`
- `navigate {input: string, id?: number}` – raw address-bar text; Rust resolves URL vs search
  (aster_storage::omnibox::resolve_input). Internal `aster://` urls are just set on the tab.
- `back`, `forward`, `reload`, `stop`, `home` (act on active tab)
- `moveTab {id, index}` – reorder (index in the full tabs array)
- `pinTab {id, pinned}`; `muteTab {id, muted}`; `duplicateTab {id}`; `sleepTab {id}`
- `closeOtherTabs {id}`
- `createGroup {name, color, tabIds: number[]}` -> Rust replies with new `state`
- `updateGroup {id, name?, color?, collapsed?}`; `removeGroup {id}` (tabs stay, ungrouped)
- `setTabGroup {id, group: number|null}`
- `zoom {delta}` (+0.1 / -0.1) ; `zoomReset`
- `findInPage {text, forward: boolean}` ; `stopFind`
- `devtools` ; `print` ; `readerMode` (toggles a clean reading view of the active page)
- `toggleFocusMode`

Data:
- `request {reqId, kind, query?, limit?}` – Rust answers with `response {reqId, ok, data}`.
  kinds: `history` (data: HistoryEntry[] filtered by query), `bookmarks` (Bookmark[]),
  `downloads` (DownloadEntry[]), `suggest` (Suggestion[] for query — also include matching
  open tabs as `{kind:"tab", title, url, score, tabId}`), `extensions`
  ({config, items: ExtensionInfo[], needsRestart, engineSupport: {extensions: bool, notes: string}}),
  `stats` ({blockedTotal, rules, awakeTabs, sleepingTabs, version}).
- `toggleBookmark {url?, title?}` – default: active tab
- `removeBookmark {id}`; `removeHistory {url}`; `clearHistory`; `clearDownloads`
- `openDownload {id}`; `showDownloadInFolder {id}`
- `setSetting {key, value}` ; `resetSettings`
- `clearBrowsingData` (cookies/cache of the web engine + history)

Extensions:
- `installExtensionFolder` – Rust opens a native folder picker (if available) or uses `path`
  field when given: `{path?: string}`
- `installExtensionCrx {path?: string}`
- `installFromWebStore {input}` – Web Store URL or 32-char id
- `toggleExtension {id, enabled}` ; `removeExtension {id}` ; `setExtensionConfig {config}`
- `restartBrowser` – restart to apply extension changes (Rust saves session first)

Content webview -> Rust (sent by the init script injected into every web page; Rust must
only accept these 4 from content webviews, never the commands above):
- `{cmd:"pageMeta", favicon, themeColor, title}`
- `{cmd:"shortcut", action}` – see Shortcuts
- `{cmd:"blockedCount", count}` – optional
- `{cmd:"findResult", matches}`

## Shortcuts (Ctrl on Windows/Linux)

| keys | action id |
|---|---|
| Ctrl+T | `newTab` |
| Ctrl+W | `closeTab` |
| Ctrl+Shift+T | `reopenClosedTab` |
| Ctrl+L / Alt+D / F6 | `focusAddressBar` |
| Ctrl+K | `commandPalette` |
| Ctrl+R / F5 | `reload` |
| Alt+Left / Alt+Right | `back` / `forward` |
| Ctrl+Tab / Ctrl+Shift+Tab | `nextTab` / `prevTab` |
| Ctrl+1..8 / Ctrl+9 | `tab1`..`tab8` / `lastTab` |
| Ctrl+D | `toggleBookmark` |
| Ctrl+H | `history` |
| Ctrl+J | `downloads` |
| Ctrl+Shift+B | `bookmarks` |
| Ctrl+, | `settings` |
| Ctrl+F | `find` |
| Ctrl+S (with Shift) | `toggleSidebar` (Ctrl+Shift+S) |
| Ctrl+Shift+F | `toggleFocusMode` |
| Ctrl+= / Ctrl+- / Ctrl+0 | `zoomIn` / `zoomOut` / `zoomReset` |
| Ctrl+Shift+R | `readerMode` |
| F12 / Ctrl+Shift+I | `devtools` |
| Ctrl+P | `print` |
| Esc | `escape` (closes overlays) |

The UI owns the mapping from action id to behaviour. When focus is inside a web page, the
content init script catches these keys, calls `preventDefault()` and posts
`{cmd:"shortcut", action}`; Rust forwards it to the UI as `{type:"command", action}` (and for
`focusAddressBar`, `find` and `commandPalette` the core also moves keyboard focus to the chrome
webview).

Tabs: pinning a tab removes it from its group; `setTabGroup` and `createGroup` ignore pinned tabs;
empty groups are removed.

## Internal URLs

`aster://newtab`, `aster://settings`, `aster://history`, `aster://bookmarks`,
`aster://downloads`, `aster://extensions`, `aster://about`. The UI renders these.
