<p align="center">
  <img src="assets/brand/aster-icon-master.png" alt="Aster logo" width="112">
</p>

<h1 align="center">Aster</h1>

<p align="center">
  A light, fast desktop browser with vertical tabs, written in Rust.<br>
  Windows 10/11 and Linux.
</p>

---

Aster is a browser shell written from scratch in Rust on top of the web engine your operating
system already has: Microsoft Edge WebView2 on Windows and WebKitGTK on Linux. Aster draws its own
interface and owns everything around the page: tabs and tab groups, the address bar and
suggestions, history, bookmarks, downloads, session restore, tracker blocking and extension
management. Pages are rendered by the platform engine, so sites behave as they do in Edge or
other WebKit browsers. The goal is a calm, keyboard-friendly browser that stays light by putting
idle tabs to sleep and not spending a web engine on its own pages.

> **Status:** early (version 0.1.0). Windows is the main target. There are no published releases
> yet; build the Windows zip yourself with the script below.

## Screenshots

| | |
|---|---|
| ![Vertical tabs with groups, light theme](docs/screenshots/01-browser-light.png) | ![Command palette, dark theme](docs/screenshots/05-palette-dark.png) |
| Vertical tabs with groups and sleeping tabs | Command palette (Ctrl+K) |
| ![Start page, dark theme](docs/screenshots/04-newtab-dark.png) | ![Extensions page, dark theme](docs/screenshots/09-extensions-dark.png) |
| Start page | Extensions page with compatibility notes |

These images come from the interface running in a normal browser with its built-in mock
backend, so the web pages in them are placeholders. They show the Windows window controls.
[`docs/screenshots/real-linux-newtab.png`](docs/screenshots/real-linux-newtab.png) is the real app
running on Linux.

Window controls follow the platform: Windows 11 style minimise, maximise/restore and close at the
top right on Windows, round GNOME-style buttons on Linux, and traffic lights only on macOS.

## Features

- **Vertical tabs** in a sidebar (left or right, or hidden), with pinned tabs, drag to reorder,
  and **tab groups** with names, colours and collapsing.
- **Command palette** (Ctrl+K) to search open tabs, history, bookmarks and commands, and
  address bar suggestions from the same sources.
- **Sleeping tabs**: background tabs idle for 20 minutes (configurable, or never) release their
  web page and wake when you click them. Tabs playing audio stay awake. The sidebar shows how
  many tabs are awake and asleep.
- **Built-in tracker blocking**, on by default, using an embedded list of about 500 tracker and
  ad domains. On Windows it blocks every subresource request (scripts, images, XHR/fetch,
  iframes, websockets) before it leaves the machine; on Linux it blocks navigations to tracker
  hosts. A per-page and total count is shown.
- **HTTPS-only mode** (optional), with an exception for local addresses.
- **Reader mode** (Ctrl+Shift+R) for a clean reading view of articles.
- **Focus mode** (Ctrl+Shift+F) hides the interface around the page.
- **Find in page**, **per-tab zoom** with a default zoom setting, mute tabs, duplicate tabs,
  reopen closed tabs, print, DevTools.
- **Session restore**: tabs, groups and the active tab come back after a restart. Restored tabs
  load lazily, only when you open them.
- **Themes**: light, dark or system, an accent colour, compact mode, start page wallpapers,
  reduced motion.
- **Bookmarks, history and downloads** pages, a choice of six search engines (Google,
  DuckDuckGo, Bing, Brave Search, Startpage, Ecosia) and a configurable downloads folder.
- **Chrome extensions** (Windows): load unpacked folders, `.crx` files or Chrome Web Store
  links. They run inside WebView2 with real limits; see [Chrome extensions](#chrome-extensions).

## Wave 1b

Five new local-first features shipped in this wave:

- **Undo close tab (#989)** — Closing a tab shows a 30-second undo toast; restore it with a keyboard shortcut before it disappears.
- **Money saved report (#590)** — A Money Saved page tallies the trackers and ads blocked and the data saved, updated as you browse.
- **Weekly Saved (#50)** — A Weekly Saved page surfaces your saved pages week by week so you can return to what you set aside.
- **Rewind (#952)** — A Rewind page with a search bar shows today's results, letting you jump back to recently visited pages.
- **Workspaces (#52)** — Workspaces let you group tabs and saved pages into separate named spaces you can switch between.

## Keyboard shortcuts

Shortcuts work both in the interface and while a web page has focus. On Linux and Windows "Ctrl"
is the Control key.

| Action | Shortcut |
|---|---|
| New tab | Ctrl+T |
| Close tab | Ctrl+W |
| Reopen closed tab | Ctrl+Shift+T |
| Focus address bar | Ctrl+L, Alt+D or F6 |
| Command palette | Ctrl+K |
| Reload | Ctrl+R or F5 |
| Back / Forward | Alt+Left / Alt+Right |
| Next / previous tab | Ctrl+Tab / Ctrl+Shift+Tab |
| Go to tab 1-8 / last tab | Ctrl+1 ... Ctrl+8 / Ctrl+9 |
| Bookmark this page | Ctrl+D |
| History | Ctrl+H |
| Downloads | Ctrl+J |
| Bookmarks | Ctrl+Shift+B |
| Settings | Ctrl+, |
| Find in page | Ctrl+F |
| Show / hide sidebar | Ctrl+Shift+S |
| Focus mode | Ctrl+Shift+F |
| Zoom in / out / reset | Ctrl+= (or Ctrl++) / Ctrl+- / Ctrl+0 |
| Reader mode | Ctrl+Shift+R |
| DevTools | F12 or Ctrl+Shift+I |
| Print | Ctrl+P |
| Close menus and overlays | Esc |

## Download and run on Windows

Requirements: 64-bit Windows 10 or 11 with the **Microsoft Edge WebView2 Runtime**. Windows 11
has it built in and most up-to-date Windows 10 PCs already have it; otherwise install the
Evergreen runtime from [Microsoft](https://developer.microsoft.com/microsoft-edge/webview2/).

1. Get `Aster-<version>-windows-x64.zip` (build it with
   [`scripts/package-windows.sh`](scripts/package-windows.sh) or
   [`scripts/build-windows.ps1 -Package`](scripts/build-windows.ps1) until releases are published).
2. Extract the whole folder. Keep `WebView2Loader.dll` next to `aster.exe`.
3. Run `aster.exe`. There is no installer. Because the exe is not code-signed, SmartScreen may
   show "Windows protected your PC": choose **More info**, then **Run anyway**.

Your data (settings, history, bookmarks, session, website data, extensions) is stored in
`%LOCALAPPDATA%\Aster`. To uninstall, delete the extracted folder and, if you want, that profile
folder.

## Build from source

You need Rust (stable) from [rustup.rs](https://rustup.rs).

### Windows, native (MSVC)

Prerequisites: Visual Studio 2022 Build Tools with the "Desktop development with C++" workload,
and the WebView2 Runtime.

```powershell
powershell -ExecutionPolicy Bypass -File scripts\build-windows.ps1          # build
powershell -ExecutionPolicy Bypass -File scripts\build-windows.ps1 -Run     # build and start
powershell -ExecutionPolicy Bypass -File scripts\build-windows.ps1 -Package # build and zip into dist\
```

The script runs `cargo build --release` and copies `WebView2Loader.dll` from the
`webview2-com-sys` build output next to `target\release\aster.exe`, which needs it to start.

### Windows, cross-compiled from Linux

```sh
sudo apt install mingw-w64          # MinGW-w64 linker and windres (for the icon)
rustup target add x86_64-pc-windows-gnu
scripts/package-windows.sh          # honours CARGO_TARGET_DIR
```

This builds `aster.exe` and writes `dist/Aster-<version>-windows-x64/` and
`dist/Aster-<version>-windows-x64.zip` (with `aster.exe`, `WebView2Loader.dll`,
`README-WINDOWS.txt` and `LICENSE-NOTES.txt`) plus a `.sha256` file. Running it again rebuilds
the folder and zip from scratch.

### Linux

```sh
# Debian / Ubuntu 22.04+
sudo apt install build-essential pkg-config libwebkit2gtk-4.1-dev libgtk-3-dev libxdo-dev
scripts/run-linux.sh                # cargo run --release; extra arguments go to Aster
```

Aster works on X11 and Wayland. On Linux the profile is `~/.local/share/Aster`.

### Tests and debugging

```sh
cargo test --workspace              # unit tests (storage, extensions, core)
ASTER_DEBUG=1 cargo run             # log IPC and tab lifecycle to stderr
ASTER_UI_DIR=assets/ui cargo run    # load the interface from disk: edit, then reload
```

## Project layout

```
src/                 the browser core (window, tabs, webviews, IPC, platform glue)
  app.rs             App: event loop, tab operations, UI command handling
  tabs.rs            tab and group model
  content.rs         page webviews, navigation policy, downloads
  content_script.rs  script injected into pages (shortcuts, metadata, find, reader mode)
  ipc.rs, events.rs  messages between the interface, pages and the core
  shortcuts.rs       keyboard shortcut table
  ui_assets.rs       embedded interface, custom protocol, CSP
  platform.rs        Windows/Linux specifics, WebView2-only features
crates/storage/      settings, history, bookmarks, downloads, session, address bar, tracker blocker
crates/extensions/   Chrome extension installation, CRX parsing, compatibility check
assets/ui/           the interface: index.html, style.css, app.js
assets/brand/        logo, icons, Windows resources
docs/                PROTOCOL.md, ARCHITECTURE.md, EXTENSIONS.md, ANDROID.md, screenshots
scripts/             build and packaging scripts
build.rs             embeds icon and version info into aster.exe
```

## Architecture

Aster runs one undecorated window with one **chrome webview** that draws the whole interface
(sidebar, toolbar, window buttons, overlays and the internal `aster://` pages) and one **content
webview per awake tab**, placed on top of the chrome webview in the area the interface reserves
for the page. The interface and the Rust core talk through a small JSON protocol
([PROTOCOL.md](docs/PROTOCOL.md)). All state lives on the main thread; engine callbacks and worker
threads only post events to the tao event loop.

Memory is kept down by sleeping idle tabs, restoring sessions lazily and drawing internal pages
without a web engine. The interface only accepts IPC from its own origin, web pages can send only
four kinds of message, and the interface runs under a strict Content-Security-Policy.

Details: [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md).

## Why not a from-scratch engine?

A web engine that renders today's web correctly is millions of lines of code: HTML parsing, CSS
layout, a JavaScript engine with a JIT, media, fonts, accessibility, security sandboxing and
thousands of web platform APIs. Chromium, Gecko and WebKit have each taken large teams many
years. A new engine written by a small project would not render most real sites well.

So Aster is a from-scratch Rust browser **shell** on the platform's engine. Everything you
interact with is Aster's own code; the page itself is rendered by the engine Windows or your
Linux distribution keeps updated with security fixes. This is the same approach many modern
browsers take by building on Chromium or a system WebView, and it keeps Aster small: the Windows
zip is about 3 MB.

## Chrome extensions

On Windows, Aster loads unpacked Manifest V2 and V3 Chrome extensions into WebView2. Content
scripts, background service workers, storage, messaging and `declarativeNetRequest` blockers
generally work. Toolbar popups and buttons, context menu items, side panels, DevTools pages,
new tab overrides, notifications and several `chrome.*` APIs do not, because WebView2 has no
browser UI for extensions. Each installed extension gets a Full, Partial or Unsupported rating
with notes. Linux (WebKitGTK) cannot run Chrome extensions. Changes apply after a restart.

Details, including the files and settings involved: [docs/EXTENSIONS.md](docs/EXTENSIONS.md).

## Roadmap

- **Android** using wry and tao's Android support: plan in [docs/ANDROID.md](docs/ANDROID.md).
- **macOS** (WKWebView): the code has macOS paths but is not built or tested yet.
- **CEF backend** (Chromium Embedded Framework) as an option for full Chrome extension support,
  including popups, toolbar buttons and `chrome.tabs`.
- Subresource tracker blocking on Linux.
- Bookmark folders and import from other browsers.
- Sync between devices.
- Signed Windows releases and an installer.

## License

All rights reserved. No open-source license has been chosen yet; until one is added, the code may
not be copied, modified or redistributed without permission. Choose a license (for example MIT,
Apache-2.0 or MPL-2.0) and add a `LICENSE` file before publishing.

Third-party components: `WebView2Loader.dll` is part of the Microsoft Edge WebView2 SDK and is
redistributed under its license. The Rust crates Aster uses and their licenses are listed in
`LICENSE-NOTES.txt` inside the zip built by `scripts/package-windows.sh`.
