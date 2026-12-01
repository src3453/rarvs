#!/usr/bin/env sh
# Build the RARVS OpenFX plug-in and lay it out as an OFX bundle.
#
# Linux keeps the bundle in /usr/OFX/Plugins, macOS in /Library/OFX/Plugins.
# The Windows build via bundle.ps1 is the one that is currently verified.
set -eu
root=$(CDPATH= cd -- "$(dirname -- "$0")/../.." && pwd)
cd "$root"
cargo build -p rarvs-ofx --release

case "$(uname -s)" in
    Darwin)
        lib="target/release/librarvs_ofx.dylib"
        dest="target/ofx/RARVS.ofx.bundle/Contents/MacOS"
        ;;
    *)
        lib="target/release/librarvs_ofx.so"
        dest="target/ofx/RARVS.ofx.bundle/Contents/Linux-x86-64"
        ;;
esac

test -f "$lib" || { echo "missing $lib" >&2; exit 1; }
mkdir -p "$dest" "target/ofx/RARVS.ofx.bundle/Contents/Resources"
cp "$lib" "$dest/RARVS.ofx"
echo "OpenFX bundle: $root/target/ofx/RARVS.ofx.bundle"
