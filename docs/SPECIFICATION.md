# Luna 1.4 — Requirements and specification

This document describes **what Luna 1.4 does and by which rules**, so it can be
used as a template when rewriting Luna from scratch. It describes behaviour, not
implementation: a new version can change language, toolkit or
architecture and still meet everything in here.

How to read it:

- Each requirement has an identifier (`NAV-03`, `OPS-07`…) so that the new
  version can say «se mantiene» (kept), «cambia» (changed) or «se quita» (removed).
- **Must** = essential; **Should** = highly desirable; **May** = optional.
- §17 (lessons learned) and §18 (proposals for the new version) do not
  describe Luna 1.4: they are the material for deciding the next one.

Reference state: Luna 1.4.0 + later commits on `main` (scrolling
drop-down lists, lines between bands). About 14,300 lines of C++ in `src/`,
15 automated tests.

---

## 1. Vision

Luna is a file manager for Linux, a lightweight alternative to Nautilus,
designed for the **Omarchy** desktop (Hyprland) but usable on any
desktop. It carries the name and face of its author's Siamese cat.

Principles that must be preserved:

| ID | Principle |
|---|---|
| VIS-01 | **Fast and light.** 0 % CPU and no wake-ups when idle. No periodic polling: everything is event-driven (inotify, signals). |
| VIS-02 | **The interface never blocks.** Listing, searching, copying, thumbnails, git, mounting and metadata run off the UI thread. |
| VIS-03 | **Compatible with the freedesktop/GNOME ecosystem:** same trash, same bookmarks, same thumbnail cache, same associations (`mimeapps.list`) and same clipboard as Nautilus. |
| VIS-04 | **Part of the author's family of applications** (Cid, SkyTermX, Sonata…): same visual feel (§14) and same base language. |
| VIS-05 | **Spanish first, translatable.** Texts are written in Spanish in the code; English (US) is the first translation. |
| VIS-06 | **Graceful degradation:** missing optional dependencies hide their feature, they never break startup. |
| VIS-07 | **Secure by default:** passwords never on the command line or in the history; root only through polkit; copies that do not inherit dangerous permissions. |
| VIS-08 | **Highly configurable, with good defaults.** Each setting applies immediately, with no «Aceptar» (OK) button. |

## 2. Platform and dependencies

| ID | Requirement |
|---|---|
| PLA-01 | Linux x86-64. Main target: up-to-date Arch/Omarchy, Wayland session with Hyprland. Must work on X11 and on other desktops. |
| PLA-02 | Tiling windows: must work well at half screen (636 px wide on 1280) and at a quarter. The window's minimum size must never depend on its content (§15, PER-07). |
| PLA-03 | Author's laptop screen: 1280×800 at scale 1. Must look good without fractional scaling. |

Implementation of 1.4 (for guidance): C++17, Qt 6.12 Widgets + Svg, CMake ≥ 3.20.

**Required dependencies:** Qt6 Widgets/Svg, FFmpeg (libavformat, libavcodec, libavutil),
exiv2, poppler-qt6, libarchive, GIO (gio-2.0).

**Optional at build time:** libvterm (built-in terminal), libswresample + libpipewire
(listening to songs in the preview).

**Optional at run time** (they are detected; without them the feature does not appear):

| Program | For |
|---|---|
| gvfs, gvfs-smb (`gio`, gvfsd-fuse) | Remote servers, `admin://` |
| ffmpegthumbnailer | Video thumbnails and cover art |
| 7zip | Compressing/extracting .7z and .rar |
| ripgrep (`rg`) | Searching inside files |
| imagemagick (`magick`) | Rotating, shrinking, converting images |
| avahi (`avahi-browse`) | SFTP servers on the network |
| zoxide | Frequent folders in «Ir a una carpeta» (Go to a folder) |
| libreoffice (`soffice`) | Cover page of Office documents |
| gnupg (`gpg`) | Encrypting and decrypting |
| git | Git status and menu |
| uwsm-app / gtk-launch | Launching applications the Omarchy way |
| xdg-terminal-exec | Separate terminal |
| hyprctl | «Abrir en el escritorio…» (Open on workspace…) |
| Sonata, julss.disk | Integrations with the author's apps |

---

## 3. Main window

Structure from top to bottom, edge to edge, with a 1 px line between bands (§14):

1. **Header:** the «Luna ▾» logo button, navigation, path bar and search, in a configurable order.
2. **Tab row:** only if there are two or more.
3. **Central area:** sidebar and content (one or two panes); below it, optionally, the terminal.
4. **List of running jobs:** copies and long operations with a progress bar and a cancel button.
5. **Status bar:**
   - on the left, always the sidebar, split view, view mode and terminal buttons;
   - on the right, the status message: items, free space, git branch, date of the selection…

| ID | Requirement |
|---|---|
| WIN-01 | **Configurable header** (Settings → Top bar). Elements: `menu` (logo), `back`, `forward`, `up`, `path`, `search`. `"|"` separates groups; `-x` hides an element without losing its place; `path` and `menu` always visible. Default order: `menu | back forward up | path | search`. Right-clicking the header opens its customization menu. |
| WIN-02 | Header style: icons only / icons and text / icons grouped in a pill. Icon size: small, medium, large. |
| WIN-03 | The sidebar, split view, view mode and terminal buttons **always** live at the bottom left, never in the header (author's decision). |
| WIN-04 | Chip-shaped **tabs**; the current one in the accent colour, with the × only on it. They can be moved. Ctrl+T/Ctrl+W, Ctrl+Tab and Ctrl+Shift+Tab, Ctrl+PgUp/PgDn. Middle click on a folder → new tab (configurable). |
| WIN-05 | **Split view** (F3): two panes as bordered cards; the active one with an accent border. F6 switches panes. Each pane has its own thin title (name and path). Dragging between panes copies or moves (OPS-10). |
| WIN-06 | **Narrow windows:** below 560 px, Forward and Split are hidden and the logo remains as an icon only. Below 720 px the sidebar hides only if the «Ocultarla cuando la ventana es estrecha» (Hide it when the window is narrow) setting is on (default **off**); F9 shows it anyway while the window stays narrow. |
| WIN-07 | **Multiple windows** (Ctrl+N; «Ventana nueva» (New window) action in the .desktop). Ctrl+Q closes all of them. |
| WIN-08 | **Session:** on close, the open tabs are remembered («Recordar las pestañas al cerrar» (Remember tabs on close), default yes); `startSplit` opens in split view. |
| WIN-09 | Closing a window must never crash even if child processes are running (git, lsblk, mounts): they are cut off before anything is destroyed. |

## 4. Navigation

| ID | Requirement |
|---|---|
| NAV-01 | Back, forward and up (Alt+←/→/↑, Backspace); Alt+Home goes to the home folder; F5 or Ctrl+R refresh. History per pane. |
| NAV-02 | **Gestures:** two-finger horizontal swipe = back/forward, like the browser. Side mouse buttons (Back/Forward) too. |
| NAV-03 | **Path bar** in the header; follows the active pane. Two modes: breadcrumbs (buttons) or editable text (setting). Ctrl+L switches to text. The text completes paths and accepts `sftp://`, `smb://`, `ftp://`, `admin:///…`. |
| NAV-04 | If the path does not fit, **the beginning is hidden**: «… / b / c»; the current folder is always visible. Last resort: elide the name from the left. The breadcrumbs never decide the width of the bar. |
| NAV-05 | Right-click on a breadcrumb → menu for that folder. Button for connecting to a server in the path bar. |
| NAV-06 | **Go to a folder** (Ctrl+P): path fragments in any order; sources: zoxide (`query --list --score`), GTK bookmarks, subfolders of the home folder and of the bookmarks. The exact folder name wins. Each visit is reported to zoxide (`zoxide add`, in the background and at low priority). |
| NAV-07 | **Command line:** `luna [ruta|uri]…`. Each path opens a tab; `sftp://…`, `smb://…` connect when the window opens; `admin:///etc` opens as administrator. The .desktop uses `Exec=luna %U` and `MimeType=inode/directory`. |

## 5. Views

| ID | Requirement |
|---|---|
| VIE-01 | Six modes (Ctrl+1…6): **icons, compact, list, detailed list, tree, columns**. They share the selection when switching modes. |
| VIE-02 | Zoom with Ctrl+wheel and Ctrl+/−: 6 icon sizes and 4 list sizes, separately. |
| VIE-03 | **Detailed list:** name, size, type, modification date, permissions and owner. If the name drops below 200 px, owner, permissions, type, date and size are hidden, in that order. |
| VIE-04 | Sort by any column, ascending or descending; folders first (setting). Natural number order (`archivo2` before `archivo10`) according to the locale. |
| VIE-05 | Folder size = number of items (setting). Decimal (kB) or binary (KiB) units. Relative («hoy, ayer» (today, yesterday)), locale or ISO dates. |
| VIE-06 | Hidden files with Ctrl+H (global setting). |
| VIE-07 | **Tree:** double-clicking a folder expands it (Enter goes into it). Its own thin arrows, no guide lines, like Nautilus. |
| VIE-08 | **Emblems:** symbolic link; folder without read permission with a red X (like Nautilus). |
| VIE-09 | **Git colours** on names: modified, new, conflicted, ignored (§11). |
| VIE-10 | Smooth scrolling: 180 ms animation per wheel step; touchpad 1:1 with the finger multiplied by the speed. Wheel and touchpad speeds from 25 % to 500 % (default 100 % and 250 %). |
| VIE-11 | Select all (Ctrl+A), invert selection (Ctrl+Shift+I), copy path (Ctrl+Shift+C). |
| VIE-12 | Single click or double click to open (setting). |

## 6. Sidebar

| ID | Requirement |
|---|---|
| SID-01 | Sections (each one can be hidden): **Places** (home folder, Documents, Downloads, Music, Pictures, Videos, Recent, Starred, Trash), **Bookmarks** (`~/.config/gtk-3.0/bookmarks`, shared with Nautilus), **Devices** (file system with a usage bar, removable disks: mount and eject) and **Network** (connected servers, discovered ones and «Conectar a un servidor…» (Connect to a server…)). |
| SID-02 | On the right by default (author's preference); also on the left. F9 shows or hides it. |
| SID-03 | Symbolic theme icons tinted with the text colour, with fallback glyphs. Icon size, text size and spacing (compact/normal/wide) configurable. |
| SID-04 | Devices are read with `lsblk` in the background. Mount with `udisksctl mount`; the eject button unmounts and powers off the disk (`udisksctl power-off`); remote servers are disconnected with GVFS. |
| SID-05 | Dragging files onto a place copies or moves them there; dragging a folder onto Bookmarks adds it; bookmarks are reordered by dragging them. Ctrl+D adds the current folder. |

## 7. File operations

| ID | Requirement |
|---|---|
| OPS-01 | **Copy/move** in a thread, with progress (files and bytes), cancellable, in the jobs list. The total is counted before starting. |
| OPS-02 | **Conflicts:** Replace / Skip / Keep both, with «aplicar a todos» (apply to all). |
| OPS-03 | Copying **does not follow symbolic links** (it copies them as links), strips setuid/setgid and opens the destination with `O_EXCL|O_NOFOLLOW`. Preserves timestamps. |
| OPS-04 | **Trash** per the freedesktop specification (`~/.local/share/Trash` and each disk's `.Trash-UID`): move, restore, empty, delete permanently. Del = trash; Shift+Del = delete, always with confirmation (configurable). |
| OPS-05 | **Undo/redo** (Ctrl+Z, Ctrl+Shift+Z, Ctrl+Y): copy, move, rename, trash, create. |
| OPS-06 | **Rename** with F2; several selected → **batch rename** with a pattern where `#` is the number («Archivo #»); the extension is kept and failures are reported. |
| OPS-07 | New folder (Ctrl+Shift+N), new empty file, create link. |
| OPS-08 | Nautilus-compatible **clipboard**: `x-special/gnome-copied-files` + `text/uri-list`; cut/copy/paste between applications. |
| OPS-09 | Move to… / Copy to… (folder picker). |
| OPS-10 | **Drag and drop:** on the same disk it moves and between disks it copies; Shift forces move, Ctrl forces copy and Ctrl+Shift creates a link. Works in all six views and between panes. In the icon view, dropping onto itself does not reposition anything. |
| OPS-11 | **Star** (favourites) and the «Destacados» (Starred) section. |
| OPS-12 | Properties (Alt+Enter), see §10. |

## 8. Opening and launching

| ID | Requirement |
|---|---|
| OPN-01 | Open with the default application according to `mimeapps.list`. Launch the Omarchy way: `uwsm-app -- id.desktop archivos`, or `gtk-launch` if there is no uwsm. |
| OPN-02 | «Abrir con…» (Open with…): list of applications for the type and choosing another one. |
| OPN-03 | **Executables and scripts:** ask / open as text / run (setting). |
| OPN-04 | **«Abrir en el escritorio…»** (Open on workspace…) (Hyprland): submenu with the existing workspaces and a new one; launches the application there without switching workspace. |
| OPN-05 | Open in new tab, in the other pane, open the containing folder, open terminal here (Shift+F4, `xdg-terminal-exec` by default, configurable). |
| OPN-06 | Integrations: «Reproducir en Sonata» (Play in Sonata) (`--play`) on folders and audio; «Ver qué ocupa espacio» (See what takes up space) opens julss.disk. Only if they are installed. |

## 9. Search, filter and preview

| ID | Requirement |
|---|---|
| SRC-01 | **Typing filters** the folder (or jumps to the name, depending on the setting). Ctrl+F opens the filter bar; Enter searches in subfolders. |
| SRC-02 | Own **recursive search** (breadth-first traversal with `getdents64`), in a thread at minimum priority (nice 19, idle I/O), comparing bytes and ignoring accents. It is about 6 times lighter than `find`. |
| SRC-03 | **Search inside files** with ripgrep, in the same thread. |
| SRC-04 | Filters by modification date and by size. |
| PRV-01 | **Preview with Space:** floating window; ←/→ walk through the folder; Enter opens; Esc closes. Loads in a thread pool with a request identifier (stale responses are discarded). |
| PRV-02 | Types: images; PDF (page); text; formatted Markdown; Office/LibreOffice (embedded thumbnail and, failing that, a cover page converted with `soffice --headless` with its own profile, serially, cached in `~/.cache/luna/office`, 300 MB); video (frame and data); audio (cover art and data). |
| PRV-03 | **Songs:** 30 s from the middle play with a smooth fade in and out; P pauses. FFmpeg decoder → ring buffer → PipeWire. Must use around 1 % CPU and never block on close (slow files over SFTP). |
| PRV-04 | **Archives** as a full tree without extracting (libarchive; 7z as fallback). Double-clicking a file inside extracts **only that file** to a private folder (`~/.cache/luna/members/XXXXXX`, 0700, cleaned up after a day) and opens it. |
| THU-01 | **Thumbnails** in the shared freedesktop cache (`~/.cache/thumbnails`, the same as Nautilus), validated by `Thumb::MTime` (reading the PNG directly). First the embedded EXIF thumbnail, instantly. |
| THU-02 | Generators: Qt for images, poppler for PDF, ffmpegthumbnailer for video and cover art. Office ones only from the embedded thumbnail or the already cached PDF (they never launch soffice). |
| THU-03 | Three threads at nice 10. Those not painted for more than 2.5 s are skipped. They are delivered before being written to disk. 96 MB in-memory cache. Configurable maximum image size (50 MB). After a batch, memory is returned to the system. |
| THU-04 | Second visit to a folder with thumbnails: nothing is decoded again (automated test). |

## 10. Properties

| ID | Requirement |
|---|---|
| PRO-01 | **General:** name, type, size, location, link target, original location (if in the trash), creation and modification dates. |
| PRO-02 | **Permissions:** read/write/execute checkboxes, editable octal value, special bits (setuid, setgid, sticky), owner and group, apply recursively. |
| PRO-03 | Audio and video **metadata** read with FFmpeg: tags (title, artist, album, track «3 de 12» (3 of 12), year, genre, composer); video (codec and profile, resolution, aspect, fps, depth, HDR10/HLG/Dolby Vision); audio per track (channels, sample rate, bitrate, depth, language); subtitles. Cover art does not count as video. |
| PRO-04 | **Photos:** format, dimensions, frames if animated; EXIF (camera, lens, date, exposure, aperture, focal length and its 35 mm equivalent, flash, white balance, orientation) and GPS (exiv2). |

## 11. Advanced features

### Compress and encrypt

| ID | Requirement |
|---|---|
| ARC-01 | **Compress…** to `.zip`, `.tar.gz`, `.tar.xz`, `.tar.zst` or `.7z`. **Extract here** recognises `.tar.*`, `.tgz`, `.zip`, `.7z`, `.rar` and `.tar`. |
| GPG-01 | **Compress and encrypt…** like Kleopatra: with a password (AES-256) or for other people's public keys, signing with yours. Output `archivo.gpg`, `carpeta.tar.gpg`. |
| GPG-02 | The password travels through a descriptor (`--passphrase-fd`), **never** through arguments. Private keys ask for the password with the graphical pinentry. |
| GPG-03 | **Decrypt here** or double-click a `.gpg`. If it contains a folder with the same name, it is un-nested. Clear messages: wrong password, you do not have the key, signed with an unknown key. |
| GPG-04 | Create your key pair and import public keys from the dialog. |

### Git

| ID | Requirement |
|---|---|
| GIT-01 | In a repository: `git status --porcelain=v1 -z -b` (with `LC_ALL=C` and `GIT_OPTIONAL_LOCKS=0`), refreshed when `.git/index` or `HEAD` change. Colours on names and branch + summary in the status bar. |
| GIT-02 | **Git** submenu according to the state of the selection: view changes, add to or remove from the index, restore, history (and go back to a version), blame, ignore, commit, pull/push/fetch (only with remotes), branches and stash. Outside a repository: «Crear repositorio git aquí» (Create git repository here). |

### Images

| ID | Requirement |
|---|---|
| IMG-01 | Rotate (in place), shrink and convert to JPG/PNG/WebP (as copies), with ImageMagick, in a sequential queue. |

### Remote servers

| ID | Requirement |
|---|---|
| REM-01 | **Connect to a server:** SFTP/SSH, FTP, FTPS, SMB and NFS through GVFS (`gio mount`); browsing goes through the FUSE path (`/run/user/UID/gvfs`). Dialog with protocol, server, user and password. List of recent servers. |
| REM-02 | Answers to `gio`'s questions are read in English (`LC_ALL=C`); the daemon's messages may arrive in Spanish. |
| REM-03 | The password written in `sftp://u:p@h` answers the question once and is **never** saved in the recents or in arguments. Old entries with a password are cleaned up. |
| REM-04 | If `gvfsd-fuse` is not running (it dies silently), Luna starts it as a user unit. |
| REM-05 | **Discovery:** SFTP servers on the local network via mDNS (persistent `avahi-browse`) in «Red» (Network). The phone with Luna Android shows up with its icon (TXT `luna=1`). |

### Root folders

| ID | Requirement |
|---|---|
| ADM-01 | In a folder without permission: **«Abrir como administrador»** (Open as administrator). Uses GVFS `admin://` **only from the process itself** (GIO), because polkit authorizes the calling PID. FUSE is not used: it would open root to all of the user's processes. |
| ADM-02 | Inside, you can copy in and out, rename, create and delete (always with confirmation, without trash or undo). Files are opened as a read-only copy (0400). Terminal, git, compress, encrypt, links, properties and bookmarks are not available. |
| ADM-03 | `luna admin:///etc` and the path bar accept it. «Salir del modo administrador» (Leave administrator mode). |

### Built-in terminal

| ID | Requirement |
|---|---|
| TER-01 | At the bottom, with F4. Own widget on top of libvterm + forkpty. Created the first time it is requested and uses no timers. Height remembered. |
| TER-02 | **Follows the active folder** (`cd`), but only if the shell is waiting for commands (`tcgetpgrp`). |
| TER-03 | A click on a file types its name (setting); dragging files types their quoted paths. |
| TER-04 | Captures all keys except F4. ANSI palette from the Omarchy theme. `exit` closes the panel. |

### Added after 1.4

| ID | Requirement |
|---|---|
| REN-01 | **Batch rename** (F2 with several items): find and replace (text or regular expression, with `\1`), template (`{nombre}`, `{n}`, `{fecha}`; start and digits; number by name or by date), add text before or after, or change case. «No tocar la extensión» (Do not touch the extension) respects double ones (`.tar.gz`). |
| REN-02 | Preview of all names; invalid ones (empty, with `/`, repeated within the batch or taken by a file outside it) appear in red and block the button. Renaming goes through temporary names, so swaps (a↔b) work; it can be undone. |
| TAG-01 | **Colour tags:** red, orange, yellow, green, blue, purple and grey (theme colours), stored by path in Luna's settings. A dot in tiles, icons and lists. Moving or renaming inside Luna keeps the tag. |
| TAG-02 | **Tags** section in the sidebar with the colours in use; each one is a virtual place (`tag:///n`). Dropping files onto a tag applies it. |
| GRP-01 | **Group the icon view** by type (folders, images, videos, music, documents…) or by date (Today, Yesterday, This week, This month, This year, and one group per year). Header with the number of items; groups keep their order in either sort direction. |
| DUP-01 | **Find duplicates** in a folder, in the background: by size, then BLAKE2b of the first 64 KB and then of the whole file. Optional minimum size and hidden files. Groups sorted by wasted space. |
| DUP-02 | Marks all copies except the oldest; never lets you send all the copies of a group to the trash. Goes to the trash, with undo. |
| CMP-01 | **Compare with the other pane** (split view): recursive traversal; only on one side, newer on one (2 s tolerance), different (same date and another size) or equal. A folder that only exists on one side counts as one item. |
| CMP-02 | Copy what is marked to one side, to the other, or sync both: the older one is replaced and nothing is ever deleted. When finished, it compares again. |
| ACT-01 | **Custom actions:** executable programs from `~/.config/luna/acciones` in the «Acciones» (Actions) submenu. Optional header: `# Nombre:`, `# Tipos:` (MIME globs or `carpeta`) and `# Terminal: sí`. They receive the selected paths and run in their folder; if they fail, their error appears in the status bar. |
| CHO-01 | **System file chooser:** `luna --chooser` implements `org.freedesktop.impl.portal.FileChooser` (OpenFile, SaveFile, SaveFiles; filters, current folder and name, multiple, folders) and `Request.Close`. It is activated via D-Bus and exits after 2 minutes with no open dialogs. |
| CHO-02 | Settings → Behaviour enables it: installs `luna.portal` in `/usr/share/xdg-desktop-portal/portals` with pkexec if missing, writes the user D-Bus service, puts `luna` first on the `FileChooser` line of `~/.config/xdg-desktop-portal/<escritorio>-portals.conf` (without touching the others) and restarts the portal. When removed, `luna` is removed from that line. |
| TRS-01 | **Trash with expiry:** «Vaciar la papelera sola» (Empty the trash automatically) (never, 7, 30, 60 or 90 days) deletes whatever has been there longer according to `DeletionDate`, 20 s after startup and every 6 hours. |
| STA-01 | **Bottom bar:** resolution and duration of videos, bitrate and duration of songs; with several photos selected, «todas del X» (all from X) or «del X al Y» (from X to Y) (EXIF, otherwise the file date). |
| THU-01 | **Thumbnails** for EPUB (cover named by the OPF), CBZ/CBR/CB7 comics (first page in natural order) and fonts (shows «Aa»), with their own checkbox in Settings → Thumbnails. |

## 12. Desktop integration

| ID | Requirement |
|---|---|
| OMA-01 | **Live Omarchy theme:** colours from the current theme's `colors.toml`. Changes on the fly when the theme changes, but not when only the wallpaper rotates. |
| OMA-02 | Outside Omarchy: colours from the system palette. Optional custom accent colour. |
| OMA-03 | **Does not load Qt's GTK theme** (saves ~20 MB and 5 threads): the font, cursor blinking and icon theme are read once from `gsettings`. Child processes receive the original environment. |
| OMA-04 | **Icons:** the system GTK theme, or Nerd Font glyphs tinted with the theme colours. Includes **Yaru** with its 20 colour variants (CC BY-SA 4.0), selectable even if the system does not have them, and only for Luna. |
| OMA-05 | Shortcuts on the author's desktop: Super+Shift+E and the Mac's F4 key open Luna (Hyprland configuration, outside the repository). |

## 13. Settings

Window with tabs at the top and a footer «Se guarda al momento · Esc: cerrar» (Saved instantly · Esc: close). Everything
applies instantly and is written to disk a moment later, in
`~/.config/luna/luna.conf` (QSettings INI).

| Page | Setting | Default |
|---|---|---|
| View | Default view | Icons |
| | Icon size / in lists | 2 of 0–5 / 1 of 0–3 |
| | Sort by, descending, folders first | Name, no, yes |
| | Show hidden | no |
| | Dates (relative / date and time / ISO) | relative |
| | Units (kB / KiB) | kB |
| | Show how many items each folder has | yes |
| Appearance | Language (system / es / en_US; applied on restart, «Reiniciar ahora» (Restart now) button) | system |
| | Icon style (GTK theme / Omarchy glyphs) | GTK theme |
| | Icon theme (system, or an installed or bundled one) | follow the system |
| | Omarchy colours and accent colour | yes, the theme's |
| | Corner roundness (0–16 px) | 6 |
| | Spacing between modules: joined with a thin line, or separated into cards as in Sonata | Joined |
| | Text size of the views | the system's |
| Top bar | Style, icon size, order and groups (editor with Up, Down, Separate, Reset) | icons only, medium |
| Sidebar | Position, show (F9), hide if narrow | right, yes, no |
| | Text and icon size, spacing | automatic, 16 px, normal |
| | Visible sections: Places, Bookmarks, Devices | all |
| Behaviour | Single click | no |
| | Middle click opens in new tab | yes |
| | Smooth scrolling, wheel and touchpad speed | yes, 100 %, 250 % |
| | Typing filters (or jumps to the name) | filters |
| | Search in subfolders by default | no |
| | Confirm trash / delete | no / yes |
| | Remember tabs | yes |
| | Listen to 30 s of songs | yes |
| | Programs and scripts (ask / text / run) | ask |
| Thumbnails | Show; for videos; for PDF; maximum size | yes, yes, yes, 50 MB |
| Terminal | Separate terminal command | `xdg-terminal-exec` |
| | Click types the name in the built-in terminal | yes |

Requirement: **SET-01** every new setting must have a sensible default and
apply without restarting (except the language). **SET-02** migrations of old
settings are done only once, with a marker.

## 14. Appearance (Cid / SkyTermX family)

| ID | Requirement |
|---|---|
| LOOK-01 | Edge-to-edge bands separated by **1 px lines** in the theme's border colour (`muted`): below the header and the tabs, between the sidebar and the content, between content and terminal, and above the status bar. The sidebar and terminal separators can be dragged (5 px grip). |
| LOOK-02 | Control areas (header, sidebar, status bar) on the theme's dark background (`bgDark`); content on the normal background (`bg`). |
| LOOK-03 | Tabs as filled chips; split view in cards with a 2 px border (accent for the active one); «Luna ▾» logo button. |
| LOOK-04 | Global corner radius (`%R%`) and a small one for list items (`min(R,4)`). |
| LOOK-05 | Thin scroll bars (6 px), without arrows. Menus and drop-downs with a `muted` border. Long drop-downs use a scrolling list (10 rows), never Fusion's overlay list. |
| LOOK-06 | Dialogs with buttons in GNOME order (Cancel on the left, OK on the right) and without icons on them. |

Palette (tokens): `bg`, `bgDark`, `bgLight`, `fg`, `fgDim`, `accent`, `accentText`, `selection`, `muted`, `hover`, `alt`, `ansi[16]`.

## 15. Non-functional requirements

| ID | Requirement | Measured in 1.4 |
|---|---|---|
| PER-01 | When idle, 0 % CPU and 0 wake-ups | Yes: all timers are single-shot |
| PER-02 | Listing in separate threads (readdir + fstatat, 2 threads); tree and column children load on expand; inotify merges changes | — |
| PER-03 | «Warm» visit to a photo folder | 0.33 s of CPU (previously 1.7 s) |
| PER-04 | Startup without Qt's gtk3 plugin | −20 MB, −5 threads |
| PER-05 | The path bar completer only exists while it has focus | — |
| PER-06 | Song snippet | ~1 % CPU, 0 % when stopped |
| PER-07 | The window's minimum size does not grow with content (long texts ignore their size and are elided by hand) | — |
| SEC-01 | Passwords never in argv, in the recents or in the logs | Automated test |
| SEC-02 | 0700 private folders for extractions and read-only copies | — |
| SEC-03 | Root only through polkit from the process itself | — |
| ROB-01 | No child process (`QProcess`) can notify a half-destroyed object | Test with ASan/UBSan |
| ROB-02 | Thread pools are drained and waited for before exiting | — |
| ROB-03 | No widget is left loose: everything belongs to its window | Automated test |
| A11Y | *(Not covered in 1.4: see §18)* | — |

## 16. Quality, packaging and release

| ID | Requirement |
|---|---|
| QA-01 | Automated tests with their own empty `HOME`/XDG/`GNUPGHOME` for each one; no display (`offscreen`) and no desktop theme. They never touch the real configuration, trash or keys. |
| QA-02 | Coverage in 1.4 (15 tests): `fileops`, `archives`, `remote`, `admin`, `pane`, `fsmodel`, `thumbs`, `crypto`, `media`, `icons`, `combo`, `sidebar`, `pathbar`, `i18n` (complete translation and consistent `%1` placeholders) and `terminal`. |
| QA-03 | CI on Arch (`archlinux:latest` container) on every push: Release build and a build with ASan+UBSan and leak detection. |
| QA-04 | **Development hooks** (`LUNA_SHOTS`, `LUNA_TOUR`, `LUNA_DNDTEST`, `LUNA_GITTEST`, `LUNA_GPGTEST`, `LUNA_SEARCHTEST`, `LUNA_SCROLLTEST`…) only in builds with `-DLUNA_TEST_HOOKS=ON`. The normal executable does not contain them and CI checks this. |
| QA-05 | README screenshots generated with a sample home folder inside a user namespace (never with real data or keys). |
| I18N-01 | Spanish texts marked `i18n("…")`. Qt Linguist files `i18n/luna_<código>.ts` embedded and read by an own translator (qt6-tools not needed). `i18n/update.py` synchronises. If the system language is not available, English is used. gio's questions, git's output and .desktop keys are **not translated**. |
| PKG-01 | Version in `CMakeLists.txt`. Release: tag `vX.Y.Z` + GitHub release with notes in Spanish that cover everything new, and `luna-X.Y.Z-linux-x86_64.zip` + `.sha256`. |
| PKG-02 | The zip contains the executable built with `-DLUNA_NATIVE=OFF` in Release and without symbols (`strip`), `luna.desktop`, `luna.svg`, `LICENSE`, `README.md`, `install.sh` and `icons/` (Yaru with its licence, with the symbolic links preserved). |
| PKG-03 | `install.sh` installs into `~/.local` (or `--system` into `/usr/local`), warns about missing libraries before copying and has `--uninstall`. It does not set itself as the default file manager on its own. |
| PKG-04 | GPL-3.0 licence; Yaru CC BY-SA 4.0 credited. |

---

## 17. Lessons learned (that the new version must not repeat)

- **Child processes:** destroying a running `QProcess` waits for the child and emits
  `finished()` towards a half-destroyed object. The children must be disconnected and
  killed in the owner's destructor.
- **Parentless widgets:** if a part of the interface is only put into the window
  when something is «rebuilt», on a clean install it stays loose (a leak, and it is not
  visible). Everything is created with a parent from the start.
- **Selection in icon views:** a cell is selected, not a row.
  It has to be deduplicated to column 0; `selectedRows()` fails.
- **Rebuilding the path bar inside `resizeEvent`** deleted a breadcrumb
  while it was being painted and crashed on real Wayland (not in `offscreen`). The
  rebuilds are deferred.
- **Minimum sizes:** a rich-text `QLabel` asks for its whole text
  as its minimum width and pushes the window out of its tile in Hyprland.
- **Qt style sheets:** styling `QTreeView::branch` makes the arrows
  disappear; Fusion's overlay list in drop-downs does not
  scroll on Wayland; `QListView` in static mode disables dropping.
- **Qt 6.12:** `QImageReader::text()` splits keys at `:`, so
  `Thumb::MTime` was not read and the thumbnail cache never hit.
  `nativeLanguageName` returns «American English».
- **Disappearing dependencies:** an Omarchy update removed
  libmediainfo (orphaned) and Luna would not start. The fewer required
  libraries, the better; the ones there are should be ones the system already uses (FFmpeg).
- **GVFS:** `gvfsd-fuse` can die silently; `admin://` only works
  from the process that mounts it; the messages come out half in English and half in
  Spanish.
- **Tests:** event handlers run during construction
  (pointers set to `nullptr` and checked); thread pools are drained before
  exiting; tests with a real `HOME` are dangerous.
- **Real mouse:** `offscreen` does not reproduce many Wayland bugs. The
  screenshots place the cursor at (0,0) and show hover on the first button.

## 18. Proposals for the new version

Ideas to decide on, not requirements (mark them when starting v2):

1. **Toolkit:** Qt Quick/QML (like the official Omarchy apps) instead of
   Widgets + style sheets. Animations, theming and tiling are
   easier. It must be measured that listing 10,000 files and idle stay at 0 %.
2. **Core separated from the interface:** a library without interface (file
   model, operations, search, thumbnails, remotes) with its own API and its own
   tests, and the interface on top. It would allow sharing logic with Luna Android.
3. **A single job engine:** copy, compress, encrypt, git, ImageMagick
   and mounting share a queue, progress, cancellation, undo and log.
   Today each feature launches its processes its own way.
4. A common **child process manager** (owner, timeout, cancellation on
   close) instead of loose `QProcess` instances.
5. **Configurable shortcuts** and a **command palette** (Ctrl+Shift+P), as
   in Cid.
6. **Accessibility:** accessible names, full keyboard navigation,
   checked contrast and a global text size.
7. **Versioned settings** with a schema and declared migrations, instead of
   loose markers.
8. **Extensions:** context menu actions defined in files (like
   Nautilus scripts) so the code does not have to be touched for each integration.
   *Partly done:* ACT-01.
9. **Packaging:** PKGBUILD (or omarchy-pkgs) in addition to the zip; an AppImage or
   Flatpak for other distributions.
10. **Interface tests** in a real Wayland session (headless Hyprland)
    to catch what `offscreen` does not see.
11. **Parity with Luna Android** documented feature by feature.
12. Pending from the 1.4 redesign: own themes (CWP/Roadster), bundled fonts
    (Ubuntu/JetBrains Mono) and a side icon bar like Cid's.

---

*Template for the next version: copy this file as
`SPECIFICATION-v2.md` and, in each table, add a «v2» column with
**mantener / cambiar / quitar / nuevo** (keep / change / remove / new).*
