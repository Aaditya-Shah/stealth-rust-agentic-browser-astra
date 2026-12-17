# Android port: plan

**Status: not implemented.** Aster does not build for Android today. This document is the plan
for getting there with the same stack (wry + tao), what has to change, and in what order.

The good news: the Rust core, the storage and extension crates, the IPC protocol and most of the
interface are platform-neutral, and the code already knows about Android in a few places
(`platform::PLATFORM = "android"`, `State.platform`, the `http://asterui.localhost/` UI URL that
wry uses on Android). The hard part is that Aster's desktop design, a chrome webview with page
webviews positioned on top of it, relies on webview features that wry's Android backend does not
have yet.

## What wry and tao give us on Android

- **tao** runs the event loop inside an Android activity. There is one window (the activity),
  with no decorations, no resizing, and lifecycle events (suspend/resume) instead of close.
- **wry** creates `android.webkit.WebView`s (Android System WebView, which is Chromium) through
  Kotlin classes it ships (`WryActivity`, `RustWebView`, `RustWebViewClient`, ...) and talks to
  them over JNI. Custom protocols (our `asterui` scheme), IPC (`window.ipc.postMessage`),
  `evaluate_script`, navigation handlers, `load_url`, back/forward and clearing browsing data
  are supported.
- **cargo-mobile2** generates and drives the Android Studio/Gradle project that wraps the Rust
  library, and builds, installs and runs it (`cargo android run`, `cargo android apk build`).

Limits of wry 0.58's Android backend that matter for Aster (checked in its source,
`src/android/mod.rs`):

| wry API | Android behaviour | Aster uses it for |
|---|---|---|
| `build_as_child` | same as `build`: each new webview becomes the activity's whole content view | one webview per awake tab inside the window |
| `set_bounds` / `bounds` | no-op | placing the page in the content rect |
| `set_visible` | no-op | showing only the active tab, hiding pages under overlays |
| `zoom` | no-op | per-tab zoom |
| `focus` / `focus_parent` | no-op | moving focus between UI and page |
| download handlers | not available | downloads |
| initialization scripts | injected with `addDocumentStartJavaScript` when the device's WebView supports it; otherwise only into pages served by our own custom protocol | shortcuts, page metadata, find, mute on web pages |

So the desktop layering can't be reproduced with stock wry on Android. The port needs a small
native host, described below.

## Target design

```
+---------------------------------+
| content area (FrameLayout)      |
|  one WebView per awake tab;     |
|  only the active one VISIBLE    |
|                                 |
|                                 |
+---------------------------------+
| chrome webview (bottom bar):    |
| address bar, tab count, menu    |
+---------------------------------+
  tab switcher, palette, menus and internal pages expand the
  chrome webview to full height and hide the content area
```

- **One window, two regions.** A Kotlin activity (extending or replacing wry's `WryActivity`)
  owns a layout with a content `FrameLayout` and a region for the chrome webview. The chrome
  webview is a bar (bottom by default, where thumbs reach) that expands to full screen for the
  tab switcher, command palette, menus and internal pages, exactly like `setContentVisible` hides
  pages under overlays on desktop.
- **Native hosting of page webviews.** Page webviews are added to the `FrameLayout` instead of
  replacing the activity's content view, and shown/hidden with `View.setVisibility`. This
  implements what `set_bounds`/`set_visible` do on desktop. Two ways to get there:
  1. **Preferred:** add child-webview support (container, bounds, visibility, zoom) to wry's
     Android backend and contribute it upstream. Aster then keeps using the same wry calls on
     every platform.
  2. **Fallback:** keep a fork of wry's Kotlin files in the generated project and add a few JNI
     calls from Aster's `platform.rs` (using `ndk-context` for the JavaVM and activity).
- **The Rust core stays the same.** `App`, `TabModel`, storage, the protocol and sleeping tabs
  are unchanged. Platform differences stay in `platform.rs` and in the interface's
  `platform === "android"` branch.

## What has to change

### Build and packaging

- Add a library target to the root crate (`crate-type = ["staticlib", "cdylib", "rlib"]`), move
  `main()`'s body into a `run()` the binary and the Android entry point both call, and add the
  `android_binding!` macros from tao and wry with the package name chosen for the app (see wry's
  Android documentation for the exact arguments of the versions in use).
- `cargo install cargo-mobile2`, then `cargo mobile init` to generate `gen/android/`. Commit the
  generated Gradle project (with our activity and manifest edits) or regenerate it in CI.
- Toolchain: Android SDK, NDK, JDK 17, and the Rust targets `aarch64-linux-android`,
  `armv7-linux-androideabi`, `x86_64-linux-android` (emulator) and `i686-linux-android`.
- Dependencies that don't apply on Android: `rfd` (native file dialogs), `embed-resource`
  (Windows only), `gtk`/`webkit2gtk` (already Linux-only). `opener` needs to become an Android
  `Intent` (open a downloaded file, share a link).
- App icon: generate Android adaptive icons from `assets/brand/logo-mark.svg`.
- Release: signed APK/AAB, `minSdk` set to what wry's Android support requires.

### Platform glue (`platform.rs`)

- **Profile folder.** `dirs::data_local_dir()` returns nothing on Android, so today the profile
  would fall back to `./aster-data`, which is not writable. Use the app's internal files folder
  (`Context.getFilesDir()`, via JNI). Android System WebView keeps its own data per app.
- **Child webviews** as described in the target design.
- **Relaunch** (`restartBrowser`) is not needed (no extensions) and should be hidden.
- **Theme.** Pass Aster's light/dark setting to the WebView (`WebSettingsCompat` /
  `setAlgorithmicDarkeningAllowed`) and the system bars.

### Interface (`assets/ui/`)

The interface already receives `state.platform`. For `"android"` it needs a separate layout, not
a squeezed desktop one:

- **No window buttons**, no title bar, no drag or resize zones: `windowDrag`, `windowResize`,
  `windowMinimize`, `windowToggleMaximize` and `windowClose` are never sent.
- **No sidebar.** Vertical tabs become a full-screen **tab switcher** (grid or list) with groups
  as sections; pinned tabs at the top.
- **Bottom toolbar** with the address bar, back, tab count and menu; it hides while scrolling
  down (needs a scroll signal from the content script).
- **Touch:** targets at least 48 dp, no hover-only controls, long-press instead of right-click
  for tab and link menus, swipe on the toolbar to switch tabs, swipe a tab away to close it.
- **Keyboard:** the address bar must stay above the on-screen keyboard (`visualViewport`), and
  safe-area insets for notches and gesture bars. Shortcuts keep working with a hardware keyboard.
- **System Back** goes to Aster's own logic: close the open overlay, else go back in the tab
  (including back to an internal page), else close a tab that was opened by a link.
- Settings: drop "sidebar side" and "compact"; keep theme, accent, search engine, blocking,
  sleeping tabs, HTTPS-only, downloads.
- **Extensions page hidden.** Android System WebView cannot load Chrome extensions, and
  `platform::ENGINE_SUPPORTS_EXTENSIONS` is already false outside Windows.

### Features that need Android-specific work

- **Downloads.** wry has no download handler on Android: add a `DownloadListener` in the Kotlin
  host that hands the URL to Android's `DownloadManager` (or to Aster, to keep the downloads
  list) and reports progress to the core.
- **Tracker blocking.** Navigation blocking works through wry's navigation handler. Real
  subresource blocking, as on Windows, is possible: wry's `RustWebViewClient` already overrides
  `shouldInterceptRequest` for custom protocols, and the same hook can ask the Rust blocker
  (`aster_storage::blocker`) about every request and answer blocked ones with an empty response.
- **Init script.** Shortcuts, page metadata, find and mute depend on the content script running
  on every page. On devices whose WebView lacks `DOCUMENT_START_SCRIPT`, fall back to
  `evaluate_script` when a page starts loading (some early events will be missed).
- **Zoom.** wry's `zoom` does nothing on Android. Use `WebSettings.setTextZoom` for "text size"
  and leave pinch-zoom to the WebView.
- **Find in page** can use the content script as today, or the WebView's native `findAllAsync`.
- **Popups and `target=_blank`** must still open as new tabs (`setSupportMultipleWindows` and
  `onCreateWindow` in the Kotlin host, if wry's new-window handler doesn't cover it).
- **File uploads** (`<input type=file>`) need `onShowFileChooser` in the WebChromeClient.
- **Permissions** (camera, microphone, location) need runtime permission prompts; wry ships a
  `PermissionHelper` to build on.

### Memory and lifecycle

Phones have far less memory than desktops, and Android kills background apps without warning.

- Sleep background tabs sooner (default a few minutes rather than 20) and keep a hard cap on
  awake tabs.
- On `onTrimMemory`, put every background tab to sleep at once.
- Save the session when the activity is paused, not only on exit; Android may kill the process
  without an exit event. Storage already writes atomically, so a kill mid-write is safe.
- Lazy session restore already fits: only the active tab is loaded at startup.

### Security

- Keep the UI origin check and the content IPC whitelist unchanged.
- The chrome webview and the page webviews share one WebView data store on Android unless the
  AndroidX WebKit multi-profile API is available; the IPC checks, not storage separation, are
  what protects the interface.
- Don't enable `setAllowFileAccess` or JavaScript interfaces beyond wry's IPC bridge.

## Milestones

1. **Builds and starts.** Library target, cargo-mobile2 project, Android entry point, profile
   folder; the interface loads and the desktop layout appears on a phone. One page webview
   replaces the interface (stock wry behaviour), which proves the core, storage and IPC run.
2. **Native host.** Content container with several page webviews, visibility switching, the
   chrome webview as a bar that can expand; tabs, sleeping tabs and session restore working.
3. **Mobile interface.** Tab switcher, bottom toolbar, touch menus, Back handling, keyboard and
   insets.
4. **Feature parity.** Downloads, subresource blocking, init script fallback, text zoom, file
   uploads, permissions, popups as tabs.
5. **Release.** Icons, signing, Play Store/F-Droid metadata, CI that builds the APK.

## Out of scope for the Android port

- Chrome extensions (not supported by Android System WebView).
- Multiple windows.
- DevTools inside the app (use Chrome's remote debugging at `chrome://inspect` with WebView
  debugging enabled in debug builds).
