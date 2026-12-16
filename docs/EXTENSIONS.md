# Chrome extensions in Aster

Aster can install and manage Chrome extensions on every platform, but only the **Windows**
build can run them. This page explains what works, what doesn't, and why.

- [How it works](#how-it-works)
- [What works and what doesn't (Windows)](#what-works-and-what-doesnt-windows)
- [Linux](#linux)
- [Installing an extension](#installing-an-extension)
- [Where the files live](#where-the-files-live)
- [extensions.json](#extensionsjson)
- [Applying changes: restart](#applying-changes-restart)
- [The path to full compatibility](#the-path-to-full-compatibility)

## How it works

On Windows, web pages are rendered by Microsoft Edge WebView2, which is Chromium. WebView2 can
load **unpacked** Chrome extensions (Manifest V2 and V3) into a browser profile through its
`AddBrowserExtension` API. Aster uses this via wry's `with_extensions_path`:

1. Aster keeps every installed extension, unpacked, in its own store folder.
2. At startup it builds an `active/` folder that contains exactly the **enabled** extensions,
   one subfolder each (`ExtensionManager::active_dir`).
3. That folder is handed to WebView2 when the first content webview is created. WebView2 loads
   every subfolder into the web profile, where the extensions run alongside the pages.
4. WebView2 remembers added extensions in the profile, so after loading Aster removes any it
   still has from an earlier run that are no longer enabled (`platform::webview2::prune_extensions`).

If loading the extension folder fails, Aster retries without extensions so pages always open,
and prints the error to stderr.

WebView2 is an embeddable web view, not a full browser. It runs the extension code, but it has
none of the browser UI that extensions plug into: no toolbar, no popups, no extension context
menu items, no side panel. Several browser-level `chrome.*` APIs are missing too, and those that
exist don't know about Aster's own tabs, history or bookmarks.

## What works and what doesn't (Windows)

This section mirrors the compatibility check in
[`crates/extensions/src/compat.rs`](../crates/extensions/src/compat.rs). Aster runs that check
on every installed extension and shows the result on the Extensions page as **Full**,
**Partial** or **Unsupported**, with notes. The notes come from the code below, so this list and
the app say the same thing.

### Generally works

- **Content scripts** (`content_scripts`): scripts and CSS injected into pages.
- **Background scripts**: MV3 service workers (`background.service_worker`), MV2 background
  scripts and background pages.
- **Request-blocking rules** via `declarative_net_request` rule resources (how most MV3 ad
  blockers work).
- `chrome.storage`, `chrome.runtime` messaging and many other non-UI APIs.

An extension counts as **Full** when it has at least one of the three things above and nothing
from the lists below. Typical examples: dark-mode and page-styling extensions, many content
blockers, page tweakers.

### Partly works ("Partial")

These features exist but are limited:

| Feature / permission | What happens |
|---|---|
| `action`, `browser_action`, `page_action` | There is no extension toolbar, so the button can't be clicked and its popup can't be opened |
| `commands` | The extension's keyboard shortcuts aren't registered |
| `tabs` | `chrome.tabs` only partly works: WebView2 doesn't know Aster's tabs, so creating, moving or listing tabs may fail |
| `activeTab` | Normally granted by clicking the toolbar button, which doesn't exist |
| `webRequestBlocking` | Legacy (MV2) and may be unavailable; `declarativeNetRequest` is the supported way to block |
| `history`, `bookmarks`, `topSites`, `sessions`, `readingList`, `tabGroups`, `search` | The API doesn't see Aster's own data (Aster keeps its own history, bookmarks, tabs, groups and search setting) |
| `browsingData`, `management`, `privacy`, `proxy`, `contentSettings`, `fontSettings`, `favicon`, `pageCapture` | May be unavailable or limited |
| `background` permission | Running after Aster closes isn't supported |
| Manifest V2 | Loads today, but Chromium is phasing MV2 out and newer WebView2 runtimes may refuse it |
| `options_page` / `options_ui` | The options page exists but has no menu entry to open it (marked as information, not a limitation) |

### Doesn't work

Any of these makes the extension at least **Partial**; the ones that change the browser itself
make it **Unsupported**.

| Feature / permission | Note |
|---|---|
| `contextMenus`, `menus` | No extension items in the right-click menu |
| `notifications` | `chrome.notifications` isn't available |
| `identity`, `identity.email` | Account sign-in isn't available |
| `downloads` (and `.open`, `.shelf`, `.ui`) | Aster manages downloads itself |
| `nativeMessaging` | No messaging to desktop apps (affects many password managers) |
| `debugger`, `tts`, `ttsEngine`, `tabCapture`, `desktopCapture`, `gcm`, `userScripts` | Not available |
| `printerProvider`, `printing`, `printingMetrics`, `certificateProvider`, `fileSystemProvider`, `documentScan`, `platformKeys`, `vpnProvider`, `wallpaper`, `enterprise.*` | Not available (most are ChromeOS or enterprise only) |
| `sidePanel` permission, `side_panel` key | Side panels can't be shown |
| `devtools_page` | DevTools panels aren't supported |
| `chrome_url_overrides` | Replacing the new tab, history or bookmarks page isn't supported |
| `chrome_settings_overrides` | Changing the search engine or home page isn't supported |
| `omnibox` | Address-bar keywords aren't supported |
| `file_browser_handlers`, `input_components`, `tts_engine`, `file_system_provider_capabilities` | ChromeOS-only |

### Unsupported outright

- **Themes** (`theme` in the manifest) and **Chrome Apps** (`app`).
- A missing or unknown `manifest_version`.
- Extensions with **nothing for WebView2 to run**: no content scripts, no background script and
  no blocking rules. These work only through UI that WebView2 can't show (for example an
  extension that is just a toolbar popup).

Unsupported extensions can still be installed and enabled; they will simply do nothing useful.

## Linux

The Linux build uses WebKitGTK, which cannot run Chrome extensions at all. The Extensions page
still works: you can install, enable, disable and remove extensions, and they are stored in the
profile. They will run if the same profile is used by Aster on Windows. The page says this and
never asks you to restart on Linux, because there is nothing to reload.

## Installing an extension

Open **Settings > Extensions** (or `aster://extensions`). There are three ways in:

1. **Load unpacked folder.** Pick a folder that contains `manifest.json`, for example an
   extension you are developing or one you unzipped. Aster copies the folder into its store; the
   original is not used afterwards. The extension id is derived from the manifest's `key` if it
   has one, otherwise from the folder path (the same way Chrome does).
2. **.crx file.** Pick a CRX2 or CRX3 file. Aster checks the header, unpacks the zip and, when
   the CRX carries the publisher's public key, writes that key into the manifest so the extension
   gets the same id as in Chrome. This keeps extension storage and messaging between
   extensions working as their authors expect.
3. **Chrome Web Store link or id.** Paste a URL from `chromewebstore.google.com/detail/...` or
   `chrome.google.com/webstore/detail/...`, or the bare 32-letter id. Aster downloads the CRX
   from Google's update service and installs it as above. This can be turned off with the
   "allow Web Store installs" switch (`allowWebstoreInstall`).

Limits and safety checks: an extension may take at most 200 MB unpacked, a .crx may hold at most
50,000 files, and a Web Store download may be at most 100 MB. Archive entries with absolute paths
or `..` are rejected, symbolic links are never followed, and the top-level `_metadata`,
`__MACOSX` and `.git` folders are skipped (Chrome refuses to load an unpacked extension that
contains `_metadata`).

New extensions are enabled straight away. Installing the same id again replaces the files (an
update) and keeps your enabled/disabled choice. Removing an extension deletes its files from the
store.

## Where the files live

Everything is under the profile folder's `extensions` subfolder:

| Platform | Profile folder |
|---|---|
| Windows | `%LOCALAPPDATA%\Aster` |
| Linux | `~/.local/share/Aster` (or `$XDG_DATA_HOME/Aster`) |

```
<profile>/extensions/
  extensions.json      config, change counter and one record per installed extension
  store/<id>/          the unpacked extension files (the source of truth)
  active/<id>/         copies of exactly the enabled extensions, handed to WebView2
  active-state.json    which revision of each extension active/ holds
  tmp/                 staging area for installs (deleted at every start)
```

If `active/` is locked by a running WebView2 when Aster rebuilds it, Aster builds a fresh
`active-<timestamp>/` folder instead and cleans those up on a later start.

WebView2's own copy of the loaded extensions lives in the web profile under
`<profile>/WebView2/`.

## extensions.json

You normally never edit this file; the Extensions page changes it. Its shape:

```json
{
  "config": {
    "enabled": true,
    "watchDirs": [],
    "allowWebstoreInstall": true
  },
  "generation": 7,
  "extensions": [
    {
      "id": "eimadpbcbfnmbkopoojfekhnkhdbieeh",
      "enabled": true,
      "source": "webstore",
      "installedAt": 1765900000,
      "sourcePath": null,
      "revision": 7
    }
  ],
  "dismissed": []
}
```

| Field | Meaning |
|---|---|
| `config.enabled` | Master switch. When off, no extensions are handed to the engine. |
| `config.watchDirs` | Folders scanned at every start for unpacked extensions. A watch folder may be an extension itself or contain extension subfolders. An extension found there is installed when it is new and reinstalled when its manifest `version` changes. Useful while developing an extension. |
| `config.allowWebstoreInstall` | Allows installing from Chrome Web Store links and ids. |
| `generation` | Change counter, bumped on every install, update, removal, enable/disable and master-switch change. Used to tell whether a restart is needed. |
| `extensions[].id` | Chrome extension id (32 letters a-p). |
| `extensions[].enabled` | Whether it is loaded. |
| `extensions[].source` | `"unpacked"`, `"crx"` or `"webstore"`. |
| `extensions[].installedAt` | Install time, Unix seconds. |
| `extensions[].sourcePath` | Original folder, for unpacked installs. |
| `extensions[].revision` | Generation at which its files were written; used to refresh `active/`. |
| `dismissed` | Ids from watch folders that you removed; they are not installed again automatically until you install them by hand. |

Everything else shown on the Extensions page (name, version, description, icon, permissions,
compatibility) is read from each extension's `manifest.json`, including `__MSG_...__` names
resolved from `_locales`.

## Applying changes: restart

WebView2 takes the extension folder only when the web profile is created, so installs, updates,
removals and enable/disable changes apply **after a restart**. The Extensions page shows a
**Restart** button when changes are pending (`needsRestart`). Restarting saves the session first
and the new instance restores your tabs.

## The path to full compatibility

The limits above come from WebView2, not from Aster's extension manager. Getting to full
Chrome extension compatibility means using a web engine that includes Chromium's own extension
system and lets the host supply the browser UI around it. The realistic option is a **CEF
(Chromium Embedded Framework) backend**:

- CEF exposes Chromium's extension system, so popups, the `chrome.tabs`/`chrome.windows` APIs and
  context menus could be wired to Aster's own tabs and toolbar.
- Aster's UI, tab model, storage and IPC protocol are independent of the engine, so a CEF backend
  would replace `src/content.rs` and the platform glue, not the browser.
- The costs are real: CEF makes the download well over 100 MB, needs its own build and update
  pipeline, and means Aster ships and patches its own copy of Chromium instead of using the
  WebView2 runtime that Windows keeps up to date.

This is on the [roadmap](../README.md#roadmap) as an optional backend; it is not implemented.
