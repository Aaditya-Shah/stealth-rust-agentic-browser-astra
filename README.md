<p align="center">
  <img src="assets/brand/logo.svg" alt="Aster logo" width="128">
</p>

<h1 align="center">Aster</h1>

<p align="center">
  <b>A light, fast, beautiful desktop browser written in Rust.</b><br>
  Vertical tabs • tracker blocking • Chrome extensions • session restore • sleeping tabs
</p>

<p align="center">
  <a href="https://github.com/Aaditya-Shah/aster/releases"><img src="https://img.shields.io/github/v/release/Aaditya-Shah/aster?label=latest&color=blue" alt="Latest release"></a>
  <a href="https://github.com/Aaditya-Shah/aster/actions"><img src="https://img.shields.io/github/actions/workflow/status/Aaditya-Shah/aster/ci.yml?label=CI" alt="CI"></a>
  <a href="LICENSE"><img src="https://img.shields.io/github/license/Aaditya-Shah/aster?color=green" alt="License"></a>
  <a href="https://github.com/Aaditya-Shah/aster/commits/main"><img src="https://img.shields.io/github/last-commit/Aaditya-Shah/aster/main?color=purple" alt="Last commit"></a>
  <a href="#"><img src="https://img.shields.io/badge/platform-windows%20%7C%20linux-lightgrey" alt="Platform"></a>
  <a href="#"><img src="https://img.shields.io/badge/made%20with-rust-orange" alt="Made with Rust"></a>
</p>

---

Aster is a browser shell written **from scratch in Rust** on top of the web engine your operating system already has: Microsoft Edge WebView2 on Windows and WebKitGTK on Linux. Aster draws its own interface and owns everything around the page: tabs and tab groups, the address bar and suggestions, history, bookmarks, downloads, session restore, tracker blocking and extension management. Pages are rendered by the platform engine, so sites behave as they do in Edge or other WebKit browsers.

The goal is a calm, keyboard-friendly browser that stays light by putting idle tabs to sleep and not spending a web engine on its own pages. The Windows zip is about **3 MB**.

> **Status:** early (version 0.1.0). Windows is the main target. Build the Windows zip yourself with the script below, or grab a release once published.

## ✨ Features

- **Vertical tabs** in a sidebar (left, right, or hidden), with pinned tabs, drag to reorder, and **tab groups** with names, colours and collapsing.
- **Command palette** (Ctrl+K) to search open tabs, history, bookmarks and commands, plus address bar suggestions from the same sources.
- **Sleeping tabs**: background tabs idle for 20 minutes release their web page and wake when you click them. Tabs playing audio stay awake.
- **Built-in tracker blocking**, on by default, using an embedded list of about 500 tracker and ad domains. On Windows every subresource request is blocked before it leaves the machine; on Linux navigations to tracker hosts are blocked. A per-page and total count is shown.
- **HTTPS-only mode** (optional), with an exception for local addresses.
- **Reader mode** (Ctrl+Shift+R) for a clean reading view of articles.
- **Focus mode** (Ctrl+Shift+F) hides the interface around the page.
- **Find in page**, per-tab zoom, mute tabs, duplicate tabs, reopen closed tabs, print, DevTools.
- **Session restore**: tabs, groups and the active tab come back after a restart. Restored tabs load lazily.
- **Themes**: light, dark or system, an accent colour, compact mode, start page wallpapers, reduced motion.
- **Bookmarks, history and downloads** pages, a choice of six search engines (Google, DuckDuckGo, Bing, Brave Search, Startpage, Ecosia) and a configurable downloads folder.
- **Chrome extensions** (Windows): load unpacked folders, `.crx` files or Chrome Web Store links. They run inside WebView2 with real limits.

## 🖼️ Screenshots

| | |
|---|---|
| ![Vertical tabs with groups, light theme](docs/screenshots/01-browser-light.png) | ![Command palette, dark theme](docs/screenshots/05-palette-dark.png) |
| Vertical tabs with groups and sleeping tabs | Command palette (Ctrl+K) |
| ![Start page, dark theme](docs/screenshots/04-newtab-dark.png) | ![Extensions page, dark theme](docs/screenshots/09-extensions-dark.png) |
| Start page | Extensions page with compatibility notes |

More screenshots are in [`docs/screenshots/`](docs/screenshots/).

## ⬇️ Download and run on Windows

Requirements: 64-bit Windows 10 or 11 with the **Microsoft Edge WebView2 Runtime** (built in on Windows 11 and most up-to-date Windows 10 PCs; otherwise install the Evergreen runtime from Microsoft).

1. Get `Aster-<version>-windows-x64.zip` (build it with [`scripts/package-windows.sh`](scripts/package-windows.sh) or [`scripts/build-windows.ps1 -Package`](scripts/build-windows.ps1) until releases are published).
2. Extract the whole folder. Keep `WebView2Loader.dll` next to `aster.exe`.
3. Run `aster.exe`. There is no installer. Because the exe is not code-signed, SmartScreen may show "Windows protected your PC": choose **More info**, then **Run anyway**.

Your data (settings, history, bookmarks, session, website data, extensions) is stored in `%LOCALAPPDATA%\Aster`. To uninstall, delete the extracted folder and, if you want, that profile folder.

## 🛠️ Build from source

You need Rust (stable) from [rustup.rs](https://rustup.rs).

### Windows, native (MSVC)

Prerequisites: Visual Studio 2022 Build Tools with the "Desktop development with C++" workload, and the WebView2 Runtime.

```powershell
powershell -ExecutionPolicy Bypass -File scripts\build-windows.ps1          # build
powershell -ExecutionPolicy Bypass -File scripts\build-windows.ps1 -Run     # build and start
powershell -ExecutionPolicy Bypass -File scripts\build-windows.ps1 -Package # build and zip into dist\
```

The script runs `cargo build --release` and copies `WebView2Loader.dll` from the `webview2-com-sys` build output next to `target\release\aster.exe`, which needs it to start.

### Windows, cross-compiled from Linux

```sh
sudo apt install mingw-w64          # MinGW-w64 linker and windres (for the icon)
rustup target add x86_64-pc-windows-gnu
scripts/package-windows.sh          # honours CARGO_TARGET_DIR
```

This builds `aster.exe` and writes `dist/Aster-<version>-windows-x64/` and `dist/Aster-<version>-windows-x64.zip` plus a `.sha256` file.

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

## 📂 Project layout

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

## 🏗️ Architecture

Aster runs one undecorated window with one **chrome webview** that draws the whole interface and one **content webview per awake tab**. The interface and the Rust core talk through a small JSON protocol ([PROTOCOL.md](docs/PROTOCOL.md)). All state lives on the main thread; engine callbacks post events to the tao event loop.

Memory is kept down by sleeping idle tabs, restoring sessions lazily and drawing internal pages without a web engine. The interface only accepts IPC from its own origin, web pages can send only four kinds of message, and the interface runs under a strict Content-Security-Policy.

Details: [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md).

## 🔌 Chrome extensions

On Windows, Aster loads unpacked Manifest V2 and V3 Chrome extensions into WebView2. Content scripts, background service workers, storage, messaging and `declarativeNetRequest` blockers generally work. Each installed extension gets a Full, Partial or Unsupported rating with notes. Linux (WebKitGTK) cannot run Chrome extensions.

Details: [docs/EXTENSIONS.md](docs/EXTENSIONS.md).

## 🗺️ Roadmap

- **Android** using wry and tao's Android support: plan in [docs/ANDROID.md](docs/ANDROID.md).
- **macOS** (WKWebView): code paths exist, not built or tested yet.
- **CEF backend** (Chromium Embedded Framework) as an option for full Chrome extension support.
- Subresource tracker blocking on Linux.
- Bookmark folders and import from other browsers.
- Sync between devices.
- Signed Windows releases and an installer.

## 🤝 Contributing

Contributions are welcome! Please see [CONTRIBUTING.md](CONTRIBUTING.md) for how to get started, and [CODE_OF_CONDUCT.md](CODE_OF_CONDUCT.md) for our community standards.

See [SECURITY.md](SECURITY.md) for how to report security issues.

## 📄 License

This project is licensed under the [MIT License](LICENSE).

Third-party components: `WebView2Loader.dll` is part of the Microsoft Edge WebView2 SDK and is redistributed under its license. The Rust crates Aster uses and their licenses are listed in `LICENSE-NOTES.txt` inside the zip built by `scripts/package-windows.sh`.
