#!/bin/sh
# Refresh the Yaru icon themes that ship inside Luna (data/icons/).
#
#   packaging/update-yaru.sh /var/cache/pacman/pkg/yaru-icon-theme-X-any.pkg.tar.zst
#   packaging/update-yaru.sh /usr/share/icons          (a folder holding Yaru, Yaru-blue…)
#   packaging/update-yaru.sh … 27.04.0                  (optional: version to record)
#
# Kept: every colour variant (Yaru, Yaru-dark, Yaru-blue, Yaru-blue-dark…).
# Dropped, to keep the repository small: the cursors (Luna has no use for
# them) and the 256x256@2x folders (512 px pictures; Luna draws at most
# 192 px and scales down from 256x256).
set -eu
src=${1:?"usage: $0 <yaru-icon-theme package | folder with Yaru*> [version]"}
version=${2:-}
root=$(cd "$(dirname "$0")/.." && pwd)
dest="$root/data/icons"
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT

if [ -f "$src" ]; then
  tar -C "$tmp" -xf "$src" usr/share/icons
  from="$tmp/usr/share/icons"
  [ -n "$version" ] || version=$(basename "$src" | sed -nE 's/^yaru-icon-theme-([0-9][^-]*)-.*/\1/p')
else
  from=$src
fi
[ -f "$from/Yaru/index.theme" ] || { echo "There is no Yaru theme in $from" >&2; exit 1; }

mkdir -p "$dest"
rm -rf "$dest"/Yaru*
for t in "$from"/Yaru*; do
  [ -f "$t/index.theme" ] || continue
  name=$(basename "$t")
  cp -a "$t" "$dest/$name"
  rm -rf "$dest/$name/cursors" "$dest/$name/cursor.theme" "$dest/$name"/256x256@2x
  # forget the dropped folders in the theme's directory lists
  sed -i -E '/^(Scaled)?Directories=/ { s#256x256@2x/[^,]*(,|$)##g; s#,$## }' "$dest/$name/index.theme"
done
# links into what was dropped
find "$dest" -xtype l -delete
find "$dest" -type d -empty -delete
# names that differ only in case (org.gnome.Gedit beside org.gnome.gedit):
# macOS and Windows can't keep both, so only the lowercase one stays
find "$dest" \( -type f -o -type l \) -name '*[A-Z]*' | while IFS= read -r f; do
  low="$(dirname "$f")/$(basename "$f" | tr '[:upper:]' '[:lower:]')"
  if [ "$f" != "$low" ] && { [ -e "$low" ] || [ -L "$low" ]; }; then rm -f "$f"; fi
done
echo "${version:-unknown}" > "$dest/YARU_VERSION"

printf 'Yaru %s in %s: %s themes, %s\n' "$(cat "$dest/YARU_VERSION")" "$dest" \
  "$(find "$dest" -mindepth 1 -maxdepth 1 -name 'Yaru*' | wc -l)" "$(du -sh --apparent-size "$dest" | cut -f1)"
