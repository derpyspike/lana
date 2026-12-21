#!/bin/sh
# Installs Luna (the C++ version, 1.5.1) from a release zip.
#   ./install.sh                 into ~/.local (just for you, no sudo)
#   sudo ./install.sh --system   into /usr/local (for everyone)
#   add --uninstall to remove it
set -e
here=$(cd "$(dirname "$0")" && pwd)
prefix="$HOME/.local"
uninstall=0
for a in "$@"; do
  case "$a" in
    --system) prefix=/usr/local ;;
    --uninstall) uninstall=1 ;;
    *) echo "Unknown option: $a" >&2; exit 2 ;;
  esac
done

bin="$prefix/bin/luna"
desktop="$prefix/share/applications/luna.desktop"
icon="$prefix/share/icons/hicolor/scalable/apps/luna.svg"
themes="$prefix/share/luna/icons"   # Yaru, only for Luna
portal="$prefix/share/dbus-1/services/org.freedesktop.impl.portal.desktop.luna.service"   # made by Settings → file chooser

refresh() {
  command -v update-desktop-database >/dev/null && update-desktop-database -q "$prefix/share/applications" 2>/dev/null || true
  command -v gtk-update-icon-cache >/dev/null && gtk-update-icon-cache -q -t "$prefix/share/icons/hicolor" 2>/dev/null || true
}

if [ "$uninstall" = 1 ]; then
  rm -f "$bin" "$desktop" "$icon" "$portal"
  rm -rf "$themes"
  rmdir "$prefix/share/luna" 2>/dev/null || true
  refresh
  echo "Luna uninstalled from $prefix (your settings stay in ~/.config/luna)."
  exit 0
fi

# tell about missing libraries before copying anything
missing=$(ldd "$here/luna" 2>/dev/null | awk '/not found/ {print $1}')
if [ -n "$missing" ]; then
  echo "Missing system libraries:" >&2
  echo "$missing" | sed 's/^/  /' >&2
  echo "On Arch: sudo pacman -S --needed qt6-base qt6-svg exiv2 poppler-qt6 libarchive libvterm ffmpeg libpipewire" >&2
  echo "If you have them, your system is older than the one it was built on: build it from source (see Luna's README)." >&2
  exit 1
fi

install -Dm755 "$here/luna" "$bin"
install -Dm644 "$here/luna.svg" "$icon"
if [ -d "$here/icons" ]; then
  rm -rf "$themes"
  mkdir -p "$themes"
  cp -R "$here/icons/." "$themes/"   # -R keeps Yaru's links as links
fi
# full path in Exec: works even when ~/.local/bin is not in PATH
mkdir -p "$(dirname "$desktop")"
sed -E "s#^Exec=luna( |\$)#Exec=$bin\1#" "$here/luna.desktop" > "$desktop"
chmod 644 "$desktop"
refresh
echo "Luna installed in $bin"
echo "Find it in your app launcher, or run: $bin"
