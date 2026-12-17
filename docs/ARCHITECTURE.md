# Aster architecture

Aster is a browser shell written in Rust. It draws its own interface and manages tabs, history,
bookmarks, downloads, sessions, tracker blocking and extensions itself. Web pages are rendered by
the operating system's web engine through [wry](https://github.com/tauri-apps/wry) (webviews)
and [tao](https://github.com/tauri-apps/tao) (windows and the event loop):

| Platform | Web engine | Status |
|---|---|---|
| Windows 10/11 | Microsoft Edge WebView2 (Chromium) | Main target |
| Linux | WebKitGTK 4.1 | Works; no Chrome extensions, navigation-level tracker blocking only |
| macOS | WKWebView | Code paths exist (`PLATFORM = "macos"`), not built or tested |
| Android | Android System WebView | Planned, see [ANDROID.md](ANDROID.md) |

The contract between the interface and the Rust core is [PROTOCOL.md](PROTOCOL.md). This page
describes how the pieces fit together.

## Contents

- [Window and webviews](#window-and-webviews)
- [Processes](#processes)
- [Source layout](#source-layout)
- [Event flow](#event-flow)
- [Memory strategy](#memory-strategy)
- [Persistence](#persistence)
- [Privacy features](#privacy-features)
- [Security](#security)
- [Platform differences](#platform-differences)
- [Development aids](#development-aids)

## Window and webviews

Aster has one native window (tao), created **without OS decorations**. Everything you see is
drawn by webviews stacked inside it:

```
+-------------------------------------------------------------+
| chrome webview (fills the whole window)                     |
|  +-----------+  +------------------------------------------+|
|  | sidebar:  |  | content rect                             ||
|  | tabs,     |  |   +------------------------------------+ ||
|  | groups,   |  |   | content webview of the active tab  | ||
|  | toolbar,  |  |   | (child webview on top of chrome)   | ||
|  | window    |  |   +------------------------------------+ ||
|  | buttons   |  |                                          ||
|  +-----------+  +------------------------------------------+|
+-------------------------------------------------------------+
```

- **Chrome webview.** One webview that fills the window and renders the whole interface from
  `assets/ui/` (`index.html`, `style.css`, `app.js`, `logo.png`): vertical tab sidebar, toolbar,
  window buttons, command palette, menus, toasts, dialogs, and all internal pages
  (`aster://newtab`, `settings`, `history`, `bookmarks`, `downloads`, `extensions`, `about`).
  The files are compiled into the binary and served over the custom protocol `asterui`
  (`http://asterui.localhost/` on Windows, `asterui://localhost/` on Linux).
- **Content webviews.** One per *awake* web tab, created as child webviews placed on top of the
  chrome webview inside the "content rect" that the interface reports (`setContentRect`). Only
  the active tab's webview is visible.
- **Internal pages have no content webview.** For an `aster://` URL the core hides every content
  webview and the interface draws the page itself in the content rect.
- **Overlays.** Native child webviews always paint above the chrome webview, so when the
  interface opens something that overlaps the page (command palette, a menu, a dialog) it sends
  `setContentVisible {visible:false}` and shows the page again when the overlay closes.
- **Window controls.** Because the window is undecorated, the interface draws the minimise,
  maximise and close buttons in the platform's own style (Windows 11 caption buttons at the top
  right on Windows, GNOME-style on Linux, traffic lights only on macOS) and asks the core to start a native drag (`windowDrag`) or resize
  (`windowResize {edge}`).

## Processes

Aster itself is a single process with a single thread that owns all state (plus short-lived
worker threads, below). The web engines run their own processes:

- **Windows:** WebView2 starts its usual Edge process tree (browser, GPU, renderer and utility
  processes). All webviews share one WebView2 environment and one user data folder
  (`<profile>\WebView2`). The chrome webview uses a separate WebView2 profile named `AsterUI`, so
  website data and extensions never touch the interface.
- **Linux:** WebKitGTK runs web content in its own web processes. The interface and the content
  webviews use separate data folders (`<profile>/webkit-ui` and `<profile>/webkit`).

Worker threads are used only for blocking work that must not freeze the window: native file and
folder pickers (`rfd`) and downloading a CRX from the Chrome Web Store (`ureq`). They report back
by posting an event to the event loop.

## Source layout

```
src/
  main.rs            entry point; ASTER_DEBUG logging switch
  app.rs             App: window, chrome webview, tabs, event loop, command handling
  tabs.rs            tab and group model; the protocol's Tab / Group / State shapes
  content.rs         building content webviews and their handlers; navigation policy; downloads
  content_script.rs  JavaScript injected into pages: shortcuts, page metadata, find, mute, reader mode
  ipc.rs             UI <-> core message types (serde), content message whitelist
  events.rs          UserEvent: everything handlers and threads post to the event loop
  shortcuts.rs       keyboard shortcut table, shared with the content script
  ui_assets.rs       embedded UI files, custom protocol handler, CSP, UI origin check
  platform.rs        OS glue: profile folder, icon, child webview hosting, theme, files,
                     relaunch, WebView2-only features (subresource blocking, mute, extension pruning)
crates/storage/      aster-storage: settings, history, bookmarks, downloads, session,
                     omnibox (address bar input -> URL or search), suggestions, tracker blocker
crates/extensions/   aster-extensions: Chrome extension install/store/enable, CRX parsing,
                     extension ids, manifest reading, compatibility analysis
assets/ui/           the interface (HTML/CSS/JS), embedded at build time
assets/brand/        logo, icons, Windows resource script and manifest
build.rs             embeds the icon, version info and manifest into aster.exe (Windows only)
```

The two library crates have no dependency on wry or tao and are unit-tested on their own
(`cargo test -p aster-storage`, `cargo test -p aster-extensions`).

### What each module does

- **`app.rs`** creates the window, the chrome webview and the shared web context, restores the
  session, and runs the tao event loop. `App` owns all state: the tab model, storage, the
  extension manager, the content rect, pending UI updates and timers. It handles every UI
  command, every engine event, and decides when tabs sleep and when data is saved.
- **`tabs.rs`** holds `TabModel` (tabs in display order, groups, active tab, a stack of the
  last 25 closed tabs) and `Tab` (protocol data plus the optional webview, a *generation*
  counter, last-active time, per-tab zoom, reader mode flag and the page host used by the
  blocker). Pinned tabs are kept first.
- **`content.rs`** builds a content webview with the init script, IPC, navigation, page-load,
  title, new-window and download handlers. Its navigation policy allows `http`, `https`, `ws`,
  `wss`, `about`, `data`, `blob` and `file`; upgrades `http` to `https` in HTTPS-only mode
  (except local and private addresses); refuses navigations to tracker hosts; and refuses other
  schemes (`mailto:`, `aster:` from a page, ...). Popups and `target=_blank` open as new tabs.
  Downloads are saved to the downloads folder with a sanitised, unique file name.
- **`content_script.rs`** is the script injected at document start into every frame. It catches
  browser shortcuts inside pages, reports favicon, theme colour, title, SPA URL changes and
  whether media is playing, and provides find-in-page and mute helpers. Reader mode is a separate
  script that builds a clean reading view inside a closed shadow root, so page CSS can't affect it.
- **`ipc.rs`** defines the serde types for UI commands (`UiCommand`), the four messages pages may
  send (`ContentMessage`) and builders for messages to the UI.
- **`ui_assets.rs`** serves the embedded UI files with their MIME types, `no-store` caching,
  `nosniff` and a Content-Security-Policy on the HTML.
- **`platform.rs`** hides OS differences. On Linux, child webviews live in a `gtk::Fixed` inside
  the tao window (this works on both X11 and Wayland); on Windows they are child windows.
- **`aster-storage`** loads and saves the JSON files of the profile, resolves address bar input
  (`omnibox::resolve_input`), ranks suggestions, and contains the tracker blocker: an embedded
  list of about 500 tracker and ad domains matched against a host and its parent domains, with
  first-party requests allowed.
- **`aster-extensions`** is described in [EXTENSIONS.md](EXTENSIONS.md).

## Event flow

Everything runs on the main thread inside the tao event loop. wry handlers and worker threads
never touch application state: they post a `UserEvent` through the `EventLoopProxy`, and `App`
handles it on the next loop iteration.

```
            window.ipc.postMessage(JSON)                       evaluate_script(
 chrome    --------------------------------> UserEvent::UiIpc   "window.Aster.receive({...})")
 webview                                            |                    ^
 (UI)                                               v                    |
                                     +-----------------------------+     |
 content   pageMeta / shortcut /     |   App (main thread)         |-----+
 webview  -------------------------> |   on_user_event()           |
 (page)    findResult / blockedCount |   - updates TabModel        |  wry calls on content
           UserEvent::ContentIpc     |   - Storage, extensions     |  webviews: load_url,
                                     |   - marks tabs/state dirty  |  go_back, zoom, set_bounds,
 engine    PageLoad, TitleChanged,   |                             |  set_visible, ...
 handlers  NewWindow, Download*,  -> |   on_events_cleared():      |
           NavigationBlocked, ...    |   - flush UI updates        |
                                     |   - save session (debounced)|
 worker    Picked, WebStoreFetched ->|   - flush storage, sleep    |
 threads                             +-----------------------------+
```

1. **UI to core.** The interface sends `{cmd, ...}` JSON with `window.ipc.postMessage`. The chrome
   webview's IPC handler checks the origin and posts `UserEvent::UiIpc`. `App` parses it into a
   `UiCommand` and acts on it. Data requests (`request {reqId, kind}`) are answered with a
   `response` carrying the same `reqId`.
2. **Core to UI.** The core runs `window.Aster.receive(<json>)` in the chrome webview. Messages
   produced before the interface has sent `ready` are queued (up to 64) and delivered after it.
3. **Batching.** Handlers only mark tabs or the whole state as dirty. Once per loop iteration
   (`MainEventsCleared`) the core sends either one full `state` message or one `tab` message per
   changed tab. The full state is small, so it is simply resent when tabs, groups or the active
   tab change.
4. **Pages to core.** The init script posts at most four kinds of message. Engine callbacks
   (page load, title, new window, downloads, navigation decisions) arrive as their own events.
5. **Stale events.** Every event from a content webview carries a `Source {tab, generation}`.
   A tab's generation changes whenever its webview is created or destroyed, and events whose
   generation doesn't match the tab's current webview are dropped. This makes sleeping, waking
   and closing tabs safe while events from the old webview are still in the queue.
6. **Timers.** The loop runs with `ControlFlow::WaitUntil(next_deadline)`, where the deadline is
   the earliest of: the next sleep check (every 30 s), the next storage flush (every 60 s) and
   the debounced session save (1.5 s after the last change). On Linux a 1-second GLib timeout
   wakes the loop, because tao's GTK backend otherwise blocks until the next event.
7. **Keyboard shortcuts** are handled by the interface when it has focus. When a page has focus,
   the init script matches the same table (`shortcuts.rs`, embedded as JSON), prevents the page
   from seeing the key, and posts `{cmd:"shortcut", action}`; the core forwards it to the
   interface as `{type:"command", action}` so both paths run the same code.

## Memory strategy

A webview with a loaded page is the most expensive thing a browser has. Aster keeps as few as
possible:

- **Sleeping tabs.** Every 30 seconds, background tabs that have been inactive for longer than
  `sleepTabsAfterMins` (default 20, `0` = never) have their webview destroyed. The tab keeps its
  URL, title and favicon and shows a moon icon; it reloads when you activate it. The active tab
  and tabs playing audio never sleep. You can also put a tab to sleep from its context menu
  (`sleepTab`).
- **Lazy session restore.** Restored tabs start asleep. Only the active tab gets a webview at
  startup, so restoring 50 tabs costs about as much as opening one.
- **Internal pages without webviews.** The new tab page, settings, history, bookmarks,
  downloads, extensions and about pages are drawn by the chrome webview that already exists. A
  new tab costs no web engine resources until you navigate to a website.
- **One shared environment.** All content webviews share one web context and, on Windows, one
  WebView2 environment, so the engine's browser and GPU processes are shared.
- **Cheap blocking.** The tracker list is parsed once per process into a set that borrows from
  the embedded text; matching a URL does not allocate.
- **Visible counts.** The sidebar footer shows how many tabs are awake and asleep
  (`State.memory`).

## Persistence

All data lives in the profile folder:

| Platform | Profile folder |
|---|---|
| Windows | `%LOCALAPPDATA%\Aster` |
| Linux | `$XDG_DATA_HOME/Aster`, usually `~/.local/share/Aster` |

If that folder can't be created, Aster falls back to `./aster-data`.

```
settings.json    Settings (theme, accent, search engine, blocking, sleep time, ...)
history.json     up to 20,000 entries, de-duplicated by URL
bookmarks.json
downloads.json   up to 1,000 entries
session.json     open tabs, groups and the active tab
extensions/      see EXTENSIONS.md
WebView2/        Windows: WebView2 user data (cookies, cache, site storage, extensions)
webkit/          Linux: WebKitGTK data for web pages
webkit-ui/       Linux: WebKitGTK data for the interface
```

Files are written atomically (write to a temporary file, then rename). A file that can't be
parsed is moved aside to `<name>.bak` and defaults are used, so a corrupt file never stops the
browser from starting and is never silently lost. The session is saved 1.5 s after a change and
on exit; other data is flushed every 60 s and on exit. Downloads that were still running when
Aster closed are marked as failed on the next start.

## Privacy features

- **Tracker blocking** (on by default). Navigations to known tracker hosts are refused on every
  platform. On Windows every subresource request (scripts, images, XHR/fetch, iframes,
  websockets) also goes through WebView2's `WebResourceRequested` event and blocked requests are
  answered locally with an empty 403, so they never leave the machine. With WebView2 runtime
  1.0.2420 or newer this includes requests made by iframes and workers. WebKitGTK offers no
  per-request hook through wry, so on Linux only navigations (including iframe navigations) are
  blocked. Requests to the page's own site are never blocked.
- **HTTPS-only mode** (off by default) upgrades `http://` addresses to `https://`, except
  `localhost`, `.local`, single-word host names and private IP ranges.
- **Clear browsing data** clears history and the web engine's cookies and cache.

## Security

- **UI IPC origin check.** The chrome webview's IPC handler accepts messages only when the
  request comes from the embedded UI origin (`ui_assets::is_ui_origin`). The chrome webview's
  navigation handler only allows the UI origin and `about:`; any other link clicked in the
  interface is opened as a normal tab instead of replacing the interface.
- **Content IPC whitelist.** Any web page can call `window.ipc.postMessage`, so content webviews
  are treated as untrusted. Their messages are parsed only as one of four `ContentMessage`
  variants (`pageMeta`, `shortcut`, `blockedCount`, `findResult`); anything else, or anything
  larger than 256 KB, is ignored. None of the UI commands can be sent from a page. Shortcut
  actions are checked against the shortcut table, messages from a stale webview are dropped by
  the generation check, and a URL reported by `pageMeta` (for single-page-app navigation) is
  accepted only when it has the same origin as the page.
- **Content-Security-Policy** on the interface: `default-src 'self'; script-src 'self'`, no
  inline or remote scripts, `object-src 'none'`, `frame-src 'none'`, `base-uri 'none'`,
  `form-action 'none'`. Remote images are allowed so favicons can be shown. Page titles and
  other page-supplied text are treated as untrusted by the interface.
- **Separation.** On Windows the interface runs in its own WebView2 profile (`AsterUI`), so
  extensions and website data can't reach it. Pages can't navigate to `aster://` URLs.
- **Engine updates.** Security fixes to the web engine come from the OS: Windows updates the
  Evergreen WebView2 runtime, Linux distributions update WebKitGTK.
- **Extensions** are unpacked with path traversal, symlink, size and file-count checks. See
  [EXTENSIONS.md](EXTENSIONS.md).

## Platform differences

| | Windows (WebView2) | Linux (WebKitGTK) |
|---|---|---|
| Child webviews | child windows (`build_as_child`) | `gtk::Fixed` in the tao window (X11 and Wayland) |
| Tracker blocking | navigations and all subresources | navigations only |
| Chrome extensions | yes, with limits | installed and managed, but not run |
| Mute | native (`ICoreWebView2_8::IsMuted`), covers iframes and WebAudio | script-based, media elements only |
| Page colour scheme (`prefers-color-scheme`) | set from Aster's theme setting | not set by Aster (engine default) |
| Downloads of non-displayable types | handled by the engine | forced to download via a response policy hook |
| Icon and version info | embedded resource (`build.rs`, `assets/brand/aster.rc`) | window icon from the embedded PNG |

## Development aids

- `ASTER_DEBUG=1` logs IPC traffic and lifecycle events (tab wake and sleep, profile path) to
  stderr. Release builds on Windows have no console window; use a debug build to see the output.
- `ASTER_UI_DIR=<folder>` serves the interface files from disk instead of the embedded copies,
  so you can edit `assets/ui/` and reload without rebuilding. Only the embedded file names are
  served.
- DevTools are enabled for both web pages (F12 or Ctrl+Shift+I) and the interface.
- The interface can also run in an ordinary browser without the Rust core: when `window.ipc`
  is missing, `app.js` installs a small mock backend with sample tabs and stand-in pages. The
  screenshots in `docs/screenshots/` were taken this way.
