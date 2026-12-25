#!/usr/bin/env bash
# Builds the pacman package from the last commit of this checkout and installs it.
# Uncommitted changes are not packaged: commit first.
set -euo pipefail

repo="$(cd "$(dirname "$0")/.." && pwd)"
build_dir="$repo/target/pkgbuild"

mkdir -p "$build_dir"
cp "$repo/packaging/arch/PKGBUILD" "$repo/packaging/arch/pv_scatto.install" "$build_dir/"
cd "$build_dir"
rm -rf src pv_scatto
PV_SCATTO_REPO="file://$repo" makepkg --force --cleanbuild --syncdeps
package="$(PV_SCATTO_REPO="file://$repo" makepkg --packagelist | head -n 1)"
sudo pacman -U --noconfirm "$package"
