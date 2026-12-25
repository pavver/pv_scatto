#!/usr/bin/env bash
# Renders the tray's fallback pixmaps assets/pv_scatto-<size>.png from assets/pv_scatto.svg.
# Run it after changing the SVG; it needs rsvg-convert (librsvg) and magick (ImageMagick).
set -euo pipefail

assets="$(cd "$(dirname "$0")/../assets" && pwd)"
for size in 16 22 32 48; do
  rsvg-convert -w "$size" -h "$size" "$assets/pv_scatto.svg" |
    magick png:- -strip "PNG32:$assets/pv_scatto-$size.png"
done
