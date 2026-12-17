#!/usr/bin/env bash
# Builds aster.exe for 64-bit Windows from Linux and packages it as a zip.
#
#   scripts/package-windows.sh
#   CARGO_TARGET_DIR=/some/dir scripts/package-windows.sh
#
# Needs: rustup target add x86_64-pc-windows-gnu, and the MinGW-w64 toolchain
# (Debian/Ubuntu: sudo apt install mingw-w64). zip or python3 for the archive.
#
# Output:
#   dist/Aster-<version>-windows-x64/       aster.exe, WebView2Loader.dll, README-WINDOWS.txt, LICENSE-NOTES.txt
#   dist/Aster-<version>-windows-x64.zip
#   dist/Aster-<version>-windows-x64.zip.sha256
#
# Safe to run again: the folder and the zip are rebuilt from scratch every time.
set -euo pipefail

TARGET=x86_64-pc-windows-gnu
SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT="$(cd "$SCRIPT_DIR/.." && pwd)"
MANIFEST="$ROOT/Cargo.toml"

die() { echo "error: $*" >&2; exit 1; }
info() { echo "==> $*"; }

# ---- version (from [package] in Cargo.toml) -------------------------------------------------
VERSION="$(awk '
  /^\[/ { in_pkg = ($0 == "[package]") }
  in_pkg && /^version[[:space:]]*=/ { gsub(/.*=[[:space:]]*"|".*/, ""); print; exit }
' "$MANIFEST")"
[ -n "$VERSION" ] || die "could not read the package version from $MANIFEST"

# ---- target dir: CARGO_TARGET_DIR if set (made absolute), else <repo>/target ---------------
if [ -n "${CARGO_TARGET_DIR:-}" ]; then
  case "$CARGO_TARGET_DIR" in
    /*) TARGET_DIR="$CARGO_TARGET_DIR" ;;
    *)  TARGET_DIR="$PWD/$CARGO_TARGET_DIR" ;;
  esac
else
  TARGET_DIR="$ROOT/target"
fi
export CARGO_TARGET_DIR="$TARGET_DIR"

# ---- preflight -------------------------------------------------------------------------------
command -v cargo >/dev/null || die "cargo not found (install Rust from https://rustup.rs)"
if command -v rustup >/dev/null; then
  if ! rustup target list --installed | grep -qx "$TARGET"; then
    die "Rust target $TARGET is not installed. Run: rustup target add $TARGET"
  fi
fi
command -v x86_64-w64-mingw32-gcc >/dev/null \
  || die "x86_64-w64-mingw32-gcc not found. Install MinGW-w64 (Debian/Ubuntu: sudo apt install mingw-w64)"
command -v x86_64-w64-mingw32-windres >/dev/null \
  || echo "warning: x86_64-w64-mingw32-windres not found; aster.exe will have no icon or version info" >&2

# ---- build -----------------------------------------------------------------------------------
info "Building Aster $VERSION for $TARGET (target dir: $TARGET_DIR)"
cargo build --release --target "$TARGET" --manifest-path "$MANIFEST"

RELEASE_DIR="$TARGET_DIR/$TARGET/release"
EXE="$RELEASE_DIR/aster.exe"
[ -f "$EXE" ] || die "build finished but $EXE is missing"

# WebView2Loader.dll: aster.exe imports it. webview2-com-sys copies the SDK's loaders into its
# build output; there can be several build folders over time, so take the newest x64 one.
LOADER="$(find "$RELEASE_DIR/build" -path '*/webview2-com-sys-*/out/x64/WebView2Loader.dll' \
            -type f -printf '%T@ %p\n' 2>/dev/null | sort -nr | head -n 1 | cut -d' ' -f2- || true)"
[ -n "$LOADER" ] || die "WebView2Loader.dll not found under $RELEASE_DIR/build/webview2-com-sys-*/out/x64/"

# ---- assemble --------------------------------------------------------------------------------
NAME="Aster-$VERSION-windows-x64"
DIST="$ROOT/dist"
OUT="$DIST/$NAME"
ZIP="$DIST/$NAME.zip"

info "Assembling $OUT"
mkdir -p "$DIST"
rm -rf "$OUT" "$ZIP" "$ZIP.sha256"
mkdir -p "$OUT"
cp "$EXE" "$OUT/aster.exe"
cp "$LOADER" "$OUT/WebView2Loader.dll"

# MinGW runtime DLLs: normally linked statically. If the exe imports any, ship them too.
if command -v x86_64-w64-mingw32-objdump >/dev/null; then
  for dll in $(x86_64-w64-mingw32-objdump -p "$EXE" | awk '/DLL Name:/ { print $3 }' \
                | grep -iE '^(libgcc_s_seh-1|libwinpthread-1|libstdc\+\+-6)\.dll$' || true); do
    src="$(x86_64-w64-mingw32-gcc -print-file-name="$dll")"
    if [ -f "$src" ]; then
      info "Adding MinGW runtime $dll"
      cp "$src" "$OUT/$dll"
    else
      echo "warning: aster.exe imports $dll but it was not found; the zip will not run without it" >&2
    fi
  done
fi

# Windows text files: CRLF line endings so every editor shows them properly.
to_crlf() { sed 's/\r$//; s/$/\r/'; }

to_crlf > "$OUT/README-WINDOWS.txt" <<TXT
Aster $VERSION for Windows (64-bit)
===================================

Requirements
------------
- Windows 10 or Windows 11, 64-bit (x64).
- Microsoft Edge WebView2 Runtime. Windows 11 has it built in, and most
  up-to-date Windows 10 PCs already have it. If Aster does not start, install
  the "Evergreen Standalone Installer" (x64) from:
  https://developer.microsoft.com/microsoft-edge/webview2/

Running
-------
1. Extract the whole zip to a folder, for example C:\\Apps\\Aster.
   Keep WebView2Loader.dll next to aster.exe: Aster will not start without it.
2. Double-click aster.exe. There is no installer.
3. Windows SmartScreen may say "Windows protected your PC" because the
   program is not code-signed. Click "More info", then "Run anyway".

You can pass web addresses on the command line:
    aster.exe https://example.com

Your data
---------
Settings, history, bookmarks, the saved session, downloads list, website data
and extensions are stored in your profile folder:

    %LOCALAPPDATA%\\Aster
    (usually C:\\Users\\<you>\\AppData\\Local\\Aster)

Downloads go to your Downloads folder unless you pick another one in Settings.

Uninstalling
------------
Delete the folder you extracted. To remove your data as well, delete
%LOCALAPPDATA%\\Aster.

Chrome extensions
-----------------
Settings > Extensions can load unpacked extensions, .crx files and Chrome Web
Store links. They run inside WebView2, which supports content scripts,
background workers, storage, messaging and declarativeNetRequest, but has no
extension toolbar, popups or context menus. Changes apply after a restart.
TXT

{
  cat <<TXT
Aster $VERSION - license notes
==============================

Aster
-----
Copyright (c) the Aster authors. All rights reserved.
No open-source license has been chosen for Aster yet.

WebView2Loader.dll
------------------
Part of the Microsoft Edge WebView2 SDK, Copyright (c) Microsoft Corporation.
It is redistributed with this application as permitted by the WebView2 SDK
license (see the license of the Microsoft.Web.WebView2 NuGet package). The
WebView2 Runtime itself is not included; it is installed separately by Windows
or by Microsoft's installer.

Rust libraries
--------------
aster.exe is statically linked with the open-source Rust crates listed below,
each under the license shown (as declared in its Cargo metadata).
TXT
  echo
  if command -v python3 >/dev/null; then
    cargo metadata --format-version 1 --filter-platform "$TARGET" --manifest-path "$MANIFEST" 2>/dev/null \
      | python3 -I -c '
import json, sys
meta = json.load(sys.stdin)
ws = set(meta.get("workspace_members", []))
# Only the crates that are actually built for this target (normal dependencies).
nodes = {n["id"]: n for n in meta["resolve"]["nodes"]}
pkgs = {p["id"]: p for p in meta["packages"]}
seen, stack = set(), list(ws)
while stack:
    i = stack.pop()
    if i in seen:
        continue
    seen.add(i)
    for d in nodes.get(i, {}).get("deps", []):
        if any(k.get("kind") in (None, "normal") for k in d.get("dep_kinds", [])):
            stack.append(d["pkg"])
rows = sorted((pkgs[i]["name"], pkgs[i]["version"], pkgs[i].get("license") or "see crate")
              for i in seen if i not in ws)
for name, ver, lic in rows:
    print(f"  {name} {ver}: {lic}")
' || echo "  (crate list unavailable: cargo metadata failed)"
  else
    echo "  (crate list unavailable: python3 not found; run 'cargo metadata' to list them)"
  fi
} | to_crlf > "$OUT/LICENSE-NOTES.txt"

# ---- zip -------------------------------------------------------------------------------------
info "Creating $ZIP"
if command -v zip >/dev/null; then
  (cd "$DIST" && zip -q -r -X -9 "$NAME.zip" "$NAME")
elif command -v python3 >/dev/null; then
  python3 -I - "$DIST" "$NAME" <<'PY'
import os, sys, zipfile
dist, name = sys.argv[1], sys.argv[2]
root = os.path.join(dist, name)
with zipfile.ZipFile(os.path.join(dist, name + ".zip"), "w", zipfile.ZIP_DEFLATED, compresslevel=9) as z:
    for base, dirs, files in os.walk(root):
        dirs.sort()
        for f in sorted(files):
            path = os.path.join(base, f)
            z.write(path, os.path.relpath(path, dist))
PY
else
  die "neither zip nor python3 is available to create the archive"
fi

if command -v sha256sum >/dev/null; then
  (cd "$DIST" && sha256sum "$NAME.zip" > "$NAME.zip.sha256")
fi

# ---- summary ---------------------------------------------------------------------------------
info "Done"
echo
echo "Folder: $OUT"
ls -l "$OUT" | awk 'NR > 1 { printf "  %12s  %s\n", $5, $9 }'
echo
echo "Zip:    $ZIP ($(stat -c %s "$ZIP") bytes)"
if command -v unzip >/dev/null; then
  unzip -l "$ZIP"
fi
[ -f "$ZIP.sha256" ] && echo "SHA-256: $(cut -d' ' -f1 "$ZIP.sha256")"
exit 0
