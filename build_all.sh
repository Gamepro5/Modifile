#!/usr/bin/env bash
# Build the Linux release archive into dist/: the CLI, and the desktop app as
# an AppImage named modifile-gui.
#
# This is the same thing .github/workflows/release.yml does on a runner, kept
# runnable by hand so you can produce an artifact without pushing a tag. On
# Windows, build_all.ps1 calls this script inside WSL.
#
#   ./build_all.sh                 # build and package into dist/
#   ./build_all.sh --bootstrap     # install the toolchain and headers first
#   ./build_all.sh --cli-only      # skip the desktop app and all its deps
#
# Why an AppImage: the Tauri app links WebKitGTK 4.1, which many systems
# (SteamOS among them) do not have, and a missing shared library stops a
# program before it can show any message. The AppImage carries WebKitGTK and
# GTK inside one executable file, and one file is the only shape older
# self-updaters can install (they take `modifile` and `modifile-gui` from the
# archive and nothing else). Building it needs Node.js 18+ and the WebKitGTK
# headers (--bootstrap installs the headers); running it needs neither.
#
# A binary built here needs a glibc at least as new as the one on this machine.
# Build on the oldest distro you intend to support, or let the CI workflow do
# it: that one runs on Ubuntu 22.04, so its output covers Debian 12 and up.

set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
out="$root/dist"
target_dir="${CARGO_TARGET_DIR:-}"
bootstrap=0
cli_only=0

while [ $# -gt 0 ]; do
	case "$1" in
		--out) out="$2"; shift 2 ;;
		--target-dir) target_dir="$2"; shift 2 ;;
		--bootstrap) bootstrap=1; shift ;;
		--cli-only) cli_only=1; shift ;;
		-h|--help) sed -n '2,23p' "${BASH_SOURCE[0]}" | sed 's/^# \?//'; exit 0 ;;
		*) echo "build_all.sh: unknown option '$1'" >&2; exit 2 ;;
	esac
done

say() { printf '\n\033[1;36m==> %s\033[0m\n' "$*"; }

if [ "$bootstrap" = 1 ]; then
	say "Installing build dependencies (sudo)"
	if ! command -v apt-get >/dev/null 2>&1; then
		echo "--bootstrap only knows apt. On Fedora, install these and re-run without it:" >&2
		echo "  sudo dnf install gcc gcc-c++ cmake pkgconf-pkg-config file webkit2gtk4.1-devel \\" >&2
		echo "    gtk3-devel libsoup3-devel javascriptcoregtk4.1-devel librsvg2-devel libxdo-devel openssl-devel" >&2
		exit 1
	fi
	sudo apt-get update
	pkgs="build-essential cmake pkg-config"
	if [ "$cli_only" = 0 ]; then
		# Tauri's Linux requirements: the WebKitGTK webview, GTK, and `file`
		# for the AppImage bundler.
		pkgs="$pkgs file libwebkit2gtk-4.1-dev libgtk-3-dev libsoup-3.0-dev"
		pkgs="$pkgs libjavascriptcoregtk-4.1-dev librsvg2-dev libxdo-dev libssl-dev"
	fi
	# shellcheck disable=SC2086
	sudo apt-get install -y --no-install-recommends $pkgs

	if ! command -v cargo >/dev/null 2>&1; then
		say "Installing Rust"
		curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs \
			| sh -s -- -y --profile minimal
		# shellcheck disable=SC1091
		. "$HOME/.cargo/env"
	fi
fi

if ! command -v cargo >/dev/null 2>&1; then
	# Non-login shells miss this, which is the usual reason a WSL build fails.
	[ -f "$HOME/.cargo/env" ] && . "$HOME/.cargo/env" || true
fi
command -v cargo >/dev/null 2>&1 || {
	echo "cargo not found. Run: ./build_all.sh --bootstrap" >&2
	exit 1
}

if [ "$cli_only" = 0 ]; then
	# Node from the distro is often too old for the front end's tooling, so
	# it is checked rather than installed: nvm or nodejs.org are the reliable
	# ways to get a current one.
	node_major="$(node --version 2>/dev/null | sed 's/^v\([0-9]*\).*/\1/')"
	if [ -z "$node_major" ] || [ "$node_major" -lt 18 ]; then
		echo "The desktop app needs Node.js 18 or newer to build (found: ${node_major:-none})." >&2
		echo "Install one with nvm (https://github.com/nvm-sh/nvm), or use --cli-only." >&2
		exit 1
	fi
	if ! pkg-config --exists webkit2gtk-4.1 2>/dev/null; then
		echo "The desktop app needs the WebKitGTK 4.1 headers. Run: ./build_all.sh --bootstrap" >&2
		exit 1
	fi
fi

version="$(sed -n 's/^version *= *"\(.*\)"/\1/p' "$root/Cargo.toml" | head -1)"
[ -n "$version" ] || { echo "could not read version from Cargo.toml" >&2; exit 1; }
name="modifile-v${version}-x86_64-linux"

export CARGO_TARGET_DIR="${target_dir:-$root/target}"

say "Building modifile v$version (target dir: $CARGO_TARGET_DIR)"
cargo build --release --locked -p modifile-cli

if [ "$cli_only" = 0 ]; then
	say "Building the desktop app's front end"
	( cd "$root/crates/modifile-app/ui" && npm ci && npm run build )
	say "Building the desktop app as an AppImage"
	# tauri.linux.conf.json turns the AppImage bundle on.
	( cd "$root/crates/modifile-app" && ./ui/node_modules/.bin/tauri build --ci --bundles appimage -- --locked )
	appimage="$(ls "$CARGO_TARGET_DIR"/release/bundle/appimage/*.AppImage | head -1)"
fi

say "Packaging $name.tar.gz"
rm -rf "${out:?}/$name"
mkdir -p "$out/$name"
cp "$CARGO_TARGET_DIR/release/modifile" "$out/$name/"
if [ "$cli_only" = 0 ]; then
	cp "$appimage" "$out/$name/modifile-gui"
	chmod +x "$out/$name/modifile-gui"
	cp "$appimage" "$out/modifile-v${version}-x86_64-linux.AppImage"
fi
cp "$root/README.md" "$out/$name/"
[ -f "$root/LICENSE" ] && cp "$root/LICENSE" "$out/$name/" || true

tar -czf "$out/$name.tar.gz" -C "$out" "$name"
rm -rf "${out:?}/$name"

( cd "$out" && sha256sum "$name.tar.gz" )
say "Done: $out/$name.tar.gz"
