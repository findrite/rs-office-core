#!/bin/sh
# Bundle the Editor tab's island (React + the BetterOffice React editors)
# into static/editor/. Run it once, and again after pulling BetterOffice.
#
# The island's source is here, but it is bundled from inside BetterOffice's
# node_modules (which git ignores) so that its imports resolve against that
# workspace. Nothing tracked in BetterOffice is touched.
set -eu
here="$(cd "$(dirname "$0")" && pwd)"
bo="${BETTEROFFICE_DIR:-$here/../../betteroffice}"
for p in docx-react xlsx-react pptx-react; do
  if [ ! -d "$bo/packages/$p/dist" ]; then
    echo "BetterOffice package $p is not built. In $bo run:" >&2
    echo "  bun run --filter '@betteroffice/*-i18n' build && bun run --filter '@betteroffice/*-react' build" >&2
    exit 1
  fi
done
work="$bo/node_modules/.office-oxide-island"
rm -rf "$work" && mkdir -p "$work"
cp "$here/editor-island/island.jsx" "$work/island.jsx"
rm -rf "$here/static/editor" && mkdir -p "$here/static/editor"
cd "$work"
bun build ./island.jsx --outdir "$here/static/editor" --target browser --format esm --minify \
  --define process.env.NODE_ENV='"production"' \
  --external '@betteroffice/docx' --external '@betteroffice/docx/*' \
  --external '@betteroffice/xlsx' --external '@betteroffice/xlsx/*' \
  --external '@betteroffice/pptx' --external '@betteroffice/pptx/*' \
  --external '@betteroffice/fonts' --external '@betteroffice/fonts/*' \
  --external '@betteroffice/fonts-latin' --external '@betteroffice/fonts-intl' --external '@betteroffice/fonts-cjk'
rm -rf "$work"
ls -la "$here/static/editor"
