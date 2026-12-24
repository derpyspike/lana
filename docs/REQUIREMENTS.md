# Luna — Requirements for the Rust rewrite

This document describes everything Luna does, taken from its code, so that an agent or a
person can program it again **in Rust without reading the C++**, and later bring it to **Windows**.

- **Version described:** Luna 1.5.0 plus the later work that is not published yet (batch
  rename with preview, tags, grouping, duplicates, pane comparison, custom actions,
  system file chooser, trash with expiry). Read on 17 December 2026.
- **Relation to `SPECIFICATION.md`:** that one is the summary; this one is the detail. If they
  contradict each other, this one wins. The identifiers do not match between the two.

## How to use this document

**For whoever programs it:**

1. First read parts A (general rules), B (architecture), H (bugs that must not be
   copied) and I (phased plan).
2. Work phase by phase. Each phase says which requirements it covers and how it is considered finished.
3. Each requirement has an identifier (`OPS-07`). Use it in commits and in test names,
   so you can tell what is missing.
4. The «Doubts and possible bugs» sections **are not requirements**: they are things in the current code that
   look like errors. Do not copy them; apply the proposed fix or ask the author.
5. If something is not here, do not invent it: ask or leave a note.

**Portability**, marked on each requirement:

| Tag | Meaning |
|---|---|
| `[C]` | Common: the same on all systems |
| `[L]` | Specific to Linux or freedesktop; replaced on Windows |
| `[O]` | Specific to Omarchy/Hyprland or to the author's applications; does not exist on Windows |

**What is a decision and what is a proposal.** Parts C to G describe Luna as it is. Parts B,
I and J are a **proposal** for the architecture, the order of work and the Windows version: the
author can change them without Luna stopping being Luna.

## Contents

- [A. Rules that everything else follows](#a-rules-that-everything-else-follows)
- [B. Proposed architecture](#b-proposed-architecture)
- [C. File model, search and thumbnails](#c-file-model-search-and-thumbnails)
  - [Model, search, thumbnails, virtual places and tags](#model-search-thumbnails-virtual-places-and-tags)
  - [Search](#search)
  - [Thumbnails](#thumbnails)
  - [Virtual places](#virtual-places)
  - [Colour tags](#colour-tags)
  - [Grouping the icon view](#grouping-the-icon-view)
  - [Cards («Files» icon style)](#cards-files-icon-style)
  - [Go to a folder (Ctrl+P)](#go-to-a-folder-ctrlp)
- [D. Operations](#d-operations)
  - [File operations](#file-operations)
- [E. Window, views, menus and shortcuts](#e-window-views-menus-and-shortcuts)
  - [Main window, pane and views](#main-window-pane-and-views)
  - [Pane and views](#pane-and-views)
  - [Shortcuts](#shortcuts)
  - [Menus](#menus)
  - [Drag and drop](#drag-and-drop)
  - [Path bar](#path-bar)
  - [Scrolling](#scrolling)
  - [Status bar](#status-bar)
  - [Command line and startup](#command-line-and-startup)
- [F. Preview, properties and integrations](#f-preview-properties-and-integrations)
  - [Preview (PRV)](#preview-prv)
  - [Properties (PRO)](#properties-pro)
  - [Git (GIT)](#git-git)
  - [Remote servers (REM)](#remote-servers-rem)
  - [Network discovery (DSC)](#network-discovery-dsc)
  - [Administrator folders (ADM)](#administrator-folders-adm)
  - [Built-in terminal (TER)](#built-in-terminal-ter)
  - [System file chooser (CHO)](#system-file-chooser-cho)
  - [Development hooks (HOOK)](#development-hooks-hook)
- [G. Appearance, sidebar, settings and languages](#g-appearance-sidebar-settings-and-languages)
  - [Appearance, icons, sidebar, settings and languages](#appearance-icons-sidebar-settings-and-languages)
- [H. Bugs in the current version that must not be copied](#h-bugs-in-the-current-version-that-must-not-be-copied)
  - [Data loss](#data-loss)
  - [Security](#security)
  - [Behaviour](#behaviour)
- [I. Phased plan](#i-phased-plan)
- [J. Luna for Windows](#j-luna-for-windows)
- [K. Decisions the author must make](#k-decisions-the-author-must-make)

# A. Rules that everything else follows

| ID | Rule |
|---|---|
| GEN-01 | **0 % CPU when idle.** No polling: everything is event-driven. Timers are single-shot. The only exception is the check of the trash with expiry (every 6 hours). |
| GEN-02 | **The interface never waits.** Listing, searching, copying, reading metadata, making thumbnails, mounting, git and any external program run off the UI thread. |
| GEN-03 | **Stale responses are discarded.** Each background request carries a generation number; if the user is already in another folder or on another file, the result is thrown away. |
| GEN-04 | **Nothing crashes on close.** Before a window is destroyed, its jobs are cancelled, its child processes are killed (maximum wait of 1 s) and its thread pools are drained. |
| GEN-05 | **Optional dependencies do not break anything.** If a program is missing, its feature does not appear. Luna always starts. |
| GEN-06 | **Passwords** never in arguments, logs, history or settings: they go through a descriptor, a pipe or the system credential store. |
| GEN-07 | **Privileges** only through the system (polkit on Linux, UAC on Windows). Luna never runs entirely as administrator. |
| GEN-08 | **File names are not text.** On Linux they are bytes and may not be UTF-8; on Windows, UTF-16 that may be malformed. They are stored as `OsString`/`PathBuf` and converted to text only to display them. The current C++ uses Qt UTF-16 strings and can lose names that are not UTF-8; the Rust version must not inherit this. |
| GEN-09 | **Nothing is ever deleted or replaced unless the user asked for it.** Destructive operations without trash ask for confirmation. |
| GEN-10 | **Settings apply immediately**, with no «Aceptar» (OK) button (only the language asks for a restart). |
| GEN-11 | **Spanish first.** The source texts are in Spanish; US English is the first translation. |
| GEN-12 | **Data compatibility on Linux.** The Rust version reads the same settings, bookmarks, thumbnails, trash, recents and tags as the current one, so you can switch from one to the other without losing anything. |

# B. Proposed architecture

### B.1 Structure

A Cargo workspace with the logic separated from the interface. This is the condition for the
Windows port not to be another rewrite.

| Package | Contains | Depends on |
|---|---|---|
| `luna-core` | Listing, sorting, filtering, search, operations, undo, jobs, renaming, duplicates, comparison, archives, tags, settings, texts | Only Rust and `luna-platform`. **No interface at all.** |
| `luna-platform` | The *traits* of B.2 and one implementation per system (`linux/`, `windows/`) | `rustix`/`zbus`/`gio` or `windows` |
| `luna-media` | Thumbnails, metadata, preview, audio snippet | `luna-platform` |
| `luna-ui` | Window, views and dialogs | `luna-core`, `luna-media` |
| `luna` | The executable: arguments, startup and file chooser | All |

Rules:

- **ARQ-01** `luna-core` compiles and passes its tests on Linux **and on Windows from the first phase**,
  checked in continuous integration, even though the Windows interface does not exist yet.
- **ARQ-02** `#[cfg(target_os)]` is only used inside `luna-platform` and in the startup of `luna`.
- **ARQ-03** The interface talks to the core with messages: commands inwards, events outwards.
  The core knows nothing about colours, widgets or formatted text.
- **ARQ-04** A core error is a value with data (operation, path, cause). The sentence the
  user sees is composed in the interface and translated there.

### B.2 What changes between systems

Each row is a *trait* of `luna-platform`.

| Trait | Linux | Windows |
|---|---|---|
| `Lister` | `getdents64` + `fstatat` | `FindFirstFileExW` with `FIND_FIRST_EX_LARGE_FETCH` |
| `Watcher` | inotify | `ReadDirectoryChangesW` |
| `Trash` | freedesktop trash specification | Recycle Bin with `IFileOperation` |
| `FileOps` | `copy_file_range`, `renameat2`, xattr | `CopyFile2`, `MoveFileExW`, alternate data streams |
| `Opener` | `mimeapps.list`, `.desktop`, `uwsm-app`/`gtk-launch` | `ShellExecuteExW`, `IAssocHandler` |
| `FileTypes` | MIME by extension and content (shared-mime-info) | Extension and `AssocQueryStringW` |
| `Volumes` | `lsblk`, `udisksctl` | `GetLogicalDrives`, `WM_DEVICECHANGE`, eject with `CM_Request_Device_Eject` |
| `Remote` | GVFS (`gio mount`) | UNC paths and network drives; SFTP with its own library |
| `Elevation` | GVFS `admin://` (polkit) | Helper process with UAC |
| `Clipboard` | `text/uri-list` + `x-special/gnome-copied-files` | `CF_HDROP` + `Preferred DropEffect` |
| `ThumbnailCache` | `~/.cache/thumbnails` | `IShellItemImageFactory` (the system cache) |
| `SystemLook` | Omarchy theme, `gsettings` | System light/dark, accent colour and high contrast |
| `Pty` | `forkpty` | ConPTY |
| `SystemPicker` | `FileChooser` portal | Not applicable |

### B.3 Interface: which toolkit to use

Luna needs things that many Rust toolkits do not have yet. These are the **criteria that
rule out** a candidate:

| ID | Must be able to |
|---|---|
| UI-01 | **Drag files to and from other applications**, on Wayland and on Windows, choosing copy, move or link. |
| UI-02 | Show 10,000 items in list, grid and tree without stutter, creating only what is visible. |
| UI-03 | Put several formats on the clipboard at once (B.2, `Clipboard`). |
| UI-04 | Change colours, radii and font live, without restarting. |
| UI-05 | Type with accents and input methods (IME). |
| UI-06 | Work with screen readers. |
| UI-07 | Stay at 0 % CPU without activity: no redrawing without a reason. |
| UI-08 | Have a licence compatible with GPL-3.0. |

Situation checked in December 2026:

| Candidate | For | Against |
|---|---|---|
| **Qt Quick with CXX-Qt** (KDAB) | Qt already solves UI-01 to UI-08. Tested in CI on Linux and Windows. Allows inheriting from `QAbstractListModel`. Omarchy's applications are also Qt Quick. | Qt and a C++ compiler are still needed. Its API changes often. |
| **Qt Bridge for Rust** (Qt Group) | Designed for programs with all the logic in Rust. Models with the `QListModel` trait. | Preview release (0.4): the API may change. |
| **Slint 1.17** | Pure Rust, has a GPLv3 option. | **Does not meet UI-01**: only drags within the application; dragging out and in is «en desarrollo» (in development). |
| **iced / libcosmic** | Pure Rust. COSMIC Files shows it works for a file manager on Linux. | Not confirmed that COSMIC Files works on Windows. |
| **GPUI** (Zed) | Very fast, on Windows and Linux, Apache-2.0 licence. | Dragging to other applications not confirmed; few ready-made components. |

Sources: [Slint 1.17](https://slint.dev/blog/slint-1.17-released),
[Slint licences](https://github.com/slint-ui/slint/blob/master/LICENSE.md),
[CXX-Qt vs Qt Bridge](https://www.qt.io/blog/rust-bindings-cxx-qt-vs-qt-bridge),
[CXX-Qt](https://github.com/KDAB/cxx-qt), [GPUI](https://docs.rs/gpui/),
[COSMIC Files](https://github.com/pop-os/cosmic-files).

**Recommendation:** the whole core in Rust and the interface in Qt Quick, with CXX-Qt. It is the only option
that meets the criteria on both systems today. If the author wants pure Rust, dragging must first be
tested with a prototype (phase 0). In no case may Qt enter `luna-core`: that way the
interface can be changed later.

### B.4 Libraries

Proposed equivalents. **Check the version and maintenance status of each one before adding it.**

| Today (C++) | In Rust | Notes |
|---|---|---|
| Qt Core (threads, processes) | `std::thread` and channels; `std::process` | No async runtime is needed in the core: these are disk tasks. |
| libarchive | `libarchive` via FFI, or `zip` + `tar` + `flate2`/`xz2`/`zstd` | `.rar` and `.7z` still go through the `7z` program. |
| FFmpeg | `ffmpeg-next`, or a minimal own FFI | Only metadata and the audio snippet. |
| exiv2 | `kamadak-exif` | Check coverage of the photo part. |
| poppler-qt6 | `pdfium-render` | PDFium is also on Windows; poppler is awkward there. |
| libvterm | `alacritty_terminal` + `portable-pty` | Works on both systems. |
| GIO/GVFS | `gio` (gtk-rs), Linux only | `admin://` has to be mounted from the process itself. |
| Name ordering (`QCollator`, ICU) | `icu_collator` | Must produce the order of MOD-40. |
| MIME type database (`QMimeDatabase`) | `xdg-mime` on Linux and an own table on Windows | Colours, groups and thumbnails depend on these types. |
| D-Bus (Qt DBus) | `zbus` | Linux only. |
| inotify | `inotify`/`rustix`, or `notify` for both systems | |
| BLAKE2b (duplicates) | `blake2` or `blake3` | The algorithm is not stored on disk: it can be changed. |
| PipeWire | `cpal` | Works on both systems. |
| QSettings (INI) | Own reader compatible with its format | See part G: keys and format must be read the same way. |
| Qt Linguist `.ts` | `fluent` or `gettext` | The current catalogue has to be converted. |
| Windows API | `windows` (Microsoft) | |

### B.5 Threads

| ID | Requirement |
|---|---|
| HIL-01 | The UI thread does no disk I/O and does not launch and wait for processes. |
| HIL-02 | Each thread pool has a fixed size and a priority (the exact numbers are in parts C and F). Background tasks lower their CPU and disk priority. |
| HIL-03 | Every long job receives a cancellation signal and checks it at least once per file, and in copies, once per block. |
| HIL-04 | External programs are launched from a single manager: owner, timeout, error capture and kill on close. Today each feature does this on its own. |

# C. File model, search and thumbnails

## Model, search, thumbnails, virtual places and tags

Conventions: texts between «» are the Spanish key (they are translated with the catalogue; the English used when programming the original is given when the format changes). `home` = home folder; `cache` = `$XDG_CACHE_HOME` or `~/.cache`; `data` = `$XDG_DATA_HOME` or `~/.local/share`. Settings live in `~/.config/luna/luna.conf` (INI).

### File entry

- **MOD-01** [C] Each item stores: name; size (bytes; for folders, number of items, `-1` = unknown); modification date in whole seconds; mode, uid and gid; and the flags is-folder, is-link, broken, hidden, unreadable; MIME type; link target.
- **MOD-02** [L] Data via `fstatat(AT_SYMLINK_NOFOLLOW)`. If it is a link: its target is read (max. 4095 bytes) and the `stat` is repeated following it; size, date, mode, uid, gid and «es carpeta» (is folder) are **those of the target**. If the target does not exist: `roto`, the link's own data are kept and the type is `inode/symlink`. A link to a folder behaves like a folder.
- **MOD-03** [C] If the `stat` fails completely, the entry is listed anyway with `roto` and the rest set to zero.
- **MOD-04** [C] Hidden = the name starts with `.`. `.` and `..` are never listed. Names with line breaks, quotes, spaces or Unicode are listed as they are.
- **MOD-05** [L] `ilegible` is decided by the permission bits, without trying to open (ACLs do not count): root reads everything; if `uid == euid` **only** the owner bits count; otherwise, if the gid is the effective one or one of the supplementary groups, only the group bits; otherwise, the other bits. Files need `r`; folders `r` **and** `x`. A broken link is never unreadable.
- **MOD-06** [C] Tests for MOD-05: 0644 mine → yes; 0244 mine → no (even though others can); 0604 someone else's → yes; 0640 someone else's from another group → no; folder 0750 of my group → yes; 0740 of my group → no; 0700 someone else's → no.

**Windows:** hidden = HIDDEN attribute (decide whether the leading dot as well); `lstat` → `FindFirstFileEx`/`GetFileInformationByHandle`; links = reparse points (symlink and junction); unreadable = `AccessCheck` or do not mark it until it fails; mode/uid/gid do not exist (see columns).

### Background listing

- **MOD-07** [C] All listing happens off the UI thread, in its own pool of **2 threads**. Each change of root folder, search or virtual list increments a generation number; every response from an earlier generation is discarded.
- **MOD-08** [C] A listing delivers in three steps, in this order: (1) all entries at once; (2) MIME types of files without an extension, by looking at the content; (3) number of items in each subfolder. (2) and (3) arrive with the folder already on screen.
- **MOD-09** [C] Steps (2) and (3) each have a budget of **3000 ms**, checked after each item; whatever there is no time for is left without data (network or huge trees). Whatever was obtained is delivered.
- **MOD-10** [C] Step (3) is skipped if «Mostrar cuántos elementos tiene cada carpeta» (Show how many items each folder has) is off (`view/showItemCounts`, default yes), if there are no subfolders, if the path is remote or if it is an administrator path. It counts the direct entries, excluding those starting with `.` if hidden files are not shown. If it cannot be opened: `-1`.
- **MOD-11** [C] The changes from step (2) and (3) are notified with **a single signal** per folder, from the first to the last changed item: with one per item, a view sorted by size was re-sorted and laid out entirely each time.
- **MOD-12** [C] Errors on opening: no permission → «No tienes permiso para ver esta carpeta.»; other → «No se puede abrir la carpeta: %1» (system text). The message goes to the status bar and to the centre of the pane; the folder is left as loaded and empty. Only the error of the root folder is reported, not of expanded subfolders.
- **MOD-13** [L] `admin://…` paths are listed with GIO (same fields and `stat` of the target for links), without looking at contents (MIME by name only), without counts and without marking `ilegible`.
- **MOD-14** [C] When the program exits, the listing queue is drained and running listings are waited for.
- **MOD-15** [C] The root is normalised (`//`, `.`, `..`, trailing slash) keeping the `admin://` prefix.

**Windows:** remote path prefix (here `/run/user/<uid>/gvfs/`) → UNC paths and `DRIVE_REMOTE` drives; `admin://` does not apply (UAC elevation in a separate process).

### MIME type

- **MOD-16** [L] Folder → `inode/directory`. File: by name, with the shared-mime-info database (globs from `mime/globs2` of all data directories, case-insensitive except those marked `cs`). Only if the name **contains no dot at all** and the globs do not recognise it (type `application/octet-stream`) is the content examined (step 2 of MOD-08). A file with an unknown extension stays `application/octet-stream`: it is never opened.
- **MOD-17** [C] Content is only examined for regular files, in the background; the result is only applied if it is not `application/octet-stream`. FIFOs, sockets and devices without a dot get `inode/fifo`, etc. The type of a link is decided by the name **of the link**.
- **MOD-18** [C] Examples: `README` → `text/x-readme`; `Makefile` → `text/x-makefile`; `X.JPG` → `image/jpeg`; `a.tar.gz` → `application/x-compressed-tar`; `x.old` and `x~` → `application/x-trash`; `.old` and `.bashrc` → `application/octet-stream`; empty file without extension → `application/x-zerosize`.
- **MOD-19** [C] Performance: the type lookup by name is stored in a per-thread cache (cleared when it exceeds 4096 entries) whose key is the name from its first dot, unless a glob that looks at the whole name applies (literals and globs that are not `*.ext`). Names starting with `.` only share cache with themselves. Why: asking the database cost ~12 µs per name, most of the listing.
- **MOD-20** [C] Type description: «Carpeta» (Folder) for folders; otherwise, the translated comment from the MIME database; if empty, the MIME type itself. Cached.

**Windows:** there is no shared-mime-info: include an own extension→MIME table (groups, thumbnails and colours depend on these MIME types) and signature detection for files without an extension; description with `SHGetFileInfo(SHGFI_TYPENAME)`.

### Lazy loading, watching and merging

- **MOD-21** [C] The model is a tree; subfolders are loaded when expanded (tree and column views). An unloaded folder is considered «con hijos» (having children) until it is loaded and turns out empty. In searches and virtual places the list is flat: nothing expands.
- **MOD-22** [C] Each loaded folder (root and expanded ones) is watched after its first listing; when it is unloaded or the root changes, it stops being watched. Searches and virtual places watch nothing.
- **MOD-23** [C] A change notification marks the folder and starts a single-shot timer of **180 ms** that is **not** restarted by further notifications; when it fires, the marked folders that are loaded and not currently loading are listed again in full.
- **MOD-24** [L] The directory is watched, not the files: creating, deleting, moving and changing permissions are noticed, but not an existing file growing (checked: writing to a file does not generate a notification). F5 refreshes it.
- **MOD-25** [C] Refresh (F5) lists all loaded folders again at once, without losing selection, expansion or scroll position. In search mode it does nothing.
- **MOD-26** [C] Merging of the new listing with what is there, by name: (1) remove the missing ones, from the end and in contiguous ranges; (2) for those that remain, if date, size, mode, «es carpeta» (is folder) or «ilegible» (unreadable) change, replace the data and notify all columns; (3) add the new ones at the end in a single range. Renaming from outside = remove + add.
- **MOD-27** [C] During the merge: a folder keeps its already known number of items (the column does not flicker); a file without extension keeps its already determined type; a folder that becomes a file loses its children and stops being watched.
- **MOD-28** [C] Model paths are looked up through a path→node index (selection after pasting, thumbnail ready, etc.), not by traversal.

**Windows:** `ReadDirectoryChangesW` per loaded folder (with `FILE_NOTIFY_CHANGE_SIZE|LAST_WRITE` MOD-24 is improved); on network drives it may not notify: offer F5.

### Columns, texts and formats

- **MOD-29** [C] Six columns, index = value stored in `view/sortColumn`: 0 «Nombre» (Name), 1 «Tamaño» (Size), 2 «Tipo» (Type) («Ubicación» (Location) in searches and virtual places), 3 «Modificado» (Modified), 4 «Permisos» (Permissions), 5 «Propietario» (Owner).
- **MOD-30** [C] Folder size: empty if unknown, «1 elemento» or «%1 elementos» (including «0 elementos»). Right-aligned column.
- **MOD-31** [C] File size: negative → empty; divide by 1000 (or 1024 with `view/sizeIEC`, default no) while the value ≥ base, at most up to PB/PiB. Units `B kB MB GB TB PB` / `B KiB MiB GiB TiB PiB`. Bytes: integer without separators. Otherwise: 1 decimal if the unrounded value is < 10, else 0 decimals, with the locale's decimal comma and no thousands separator for 4 digits: 9,96 → «10,0»; 999,6 → «1000». Format `número espacio unidad` (number, space, unit).
- **MOD-32** [C] Date according to `view/dateFormat`: **0 relative** (default), **1** `d MMM yyyy, HH:mm`, **2** `yyyy-MM-dd HH:mm`. ≤ 0 → empty. Relative: today «hoy, HH:mm»; yesterday «ayer, HH:mm»; 2–6 days ago `dddd, HH:mm` («viernes, 09:05»); same year `d MMM` («4 sept»); otherwise `d MMM yyyy`. A future date falls into the last two. Month and day names in the application's language. In English: `h:mm AP`, `MMM d`, `MMM d, yyyy`.
- **MOD-33** [C] Date texts are cached per row and invalidated when any setting changes and at 00:00:01 each day (single-shot timer re-armed, max. 24 h); they are regenerated on repaint.
- **MOD-34** [L] Permissions like `ls`: `l`/`d`/`-` + `rwxrwxrwx`, with `s`/`S` (setuid, setgid) and `t`/`T` (sticky; lowercase if there is also `x`). `0100644` → `-rw-r--r--`; `040755` folder → `drwxr-xr-x`. Theme monospace font.
- **MOD-35** [L] Owner = user name (or the number if it does not exist), cached.
- **MOD-36** [C] Type column in searches and virtual places: folder containing the item; if the path starts with the search root, that part is replaced by `.` («./sub/carpeta», «.» for the root itself); in virtual places, absolute path.
- **MOD-37** [C] Tooltip: full path; if it is a link, a line «→ destino» (→ target); if unreadable, a line «No tienes permiso para ver esta carpeta.» or «No tienes permiso para leer este archivo.».
- **MOD-38** [C] Text colour: theme red if broken; grey (`fgDim`) if hidden or if the column is not Name; otherwise normal. Link name in italics. Git can change the name colour (MOD-60).
- **MOD-39** [C] Icon of the Name column, in all views: the thumbnail if it already exists (THB-03); otherwise, the type or folder icon, with a red X emblem if unreadable.

**Windows:** Permissions and Owner → attributes (`RHSA`) and owner from the security descriptor, or hide them.

### Sorting

- **MOD-40** [C] Name comparison: Unicode collation (ICU/CLDR) of the **application's language** (not the system's), numeric, secondary strength (ignores case, distinguishes accents), punctuation not ignored. Result checked in `es`: `_x | -x | .x | (1) | #a | ~a | 1 | 9 | 10 | a (1).txt | a b | a_b | a-b | a.txt | a1.txt | a2 = a02 = A2 | a10 | ab | arbol = Arbol | árbol | arce | b = B | nz | ñu | oa | z`.
- **MOD-41** [C] Each name's sort key is computed once and reused (comparing keys is comparing bytes); it is recomputed on rename. The sort is stable: with equal keys the listing order remains.
- **MOD-42** [C] Comparison priority: (1) group, if the view groups; (2) folders before files if `view/foldersFirst` (default yes); (3) the column; (4) the name, if the column ties. In descending order, (1) and (2) are **not** reversed: groups keep their order and folders stay on top; (3) and (4) are.
- **MOD-43** [C] Column: Size numeric (for folders, number of items; unknown = −1); Modified numeric; Permissions by `modo & 07777`; Type by the collation of the **description** (in searches, of the location); Owner by the collation of the user name.
- **MOD-44** [C] The sort order is global for all panes and views (`view/sortColumn`, `view/sortDescending`; default name ascending), including searches and virtual places. It only re-sorts when the column, direction, folders first or hidden change (zoom does not trigger it). New or changed items reposition themselves.

**Windows:** the system `icu.dll` or `icu_collator`; do not use `StrCmpLogicalW` (different order from MOD-40).

### Listing filters

- **MOD-45** [C] Hidden: if `view/showHidden` is false (default) they are not shown, at any level or in any view, including virtual ones.
- **MOD-46** [C] Quick filter: substring of the name, case-insensitive (it **does** distinguish accents), text not trimmed. It only filters the first level, not the content of expanded folders.
- **MOD-47** [C] Date limit: 0 any; 1 since 00:00 today; 2 since 7 × 24 h ago; 3 since 30 days ago at this time; 4 since 1 January. It also applies to folders (by their own date).
- **MOD-48** [C] Size limit (1 MB = 1,048,576 bytes always): 1 `< 1 MB`; 2 `> 1 MB`; 3 `> 100 MB`; 4 `> 1 GB` (strict comparisons). With any of them active, **all folders** are hidden.
- **MOD-49** [C] The limits add to the quick filter and the search, and only affect the first level.
- **MOD-50** [C] File chooser filter: a file passes if it matches some name glob (case-insensitive, on the whole name) or some MIME pattern (`image/*`); folders always pass; the «solo carpetas» (folders only) option hides all files; empty lists = everything passes. It applies to all levels. Test: `*.png` accepts `foto.png` and `FOTO2.PNG`, and leaves out `nota.txt`.

### In-place rename and dragging

- **MOD-51** [C] Only the name is edited. Spaces at the ends are trimmed; empty or unchanged → does nothing. With `/` → «El nombre no puede contener «/».». If the destination exists → «Ya existe «%1».». System failure → «No se pudo renombrar: %1». The messages appear in the status bar.
- **MOD-52** [C] If it succeeds it is recorded in undo (and tags and stars follow the file), name, hidden, sort key, path and MIME by extension are updated, and the row stays selected.
- **MOD-53** [L] On `admin://` paths renaming is done in the background with GIO (never overwrites) and then refreshed; it does not go into undo.
- **MOD-54** [C] When dragging, the paths are offered without duplicates as `text/uri-list`. Dropping onto a folder targets it; onto a file, the folder containing it; onto empty space, the root. In virtual places you cannot drop onto empty space. The model only emits the request: copying or moving is asynchronous and never removes rows on its own.

**Windows:** in addition to `/`, reject `\ : * ? " < > |`, reserved names (`CON`, `NUL`…) and a trailing dot or space; allow changing only the case (same file); dragging with `CF_HDROP`/`IDataObject`.

### Git in the listing

- **MOD-55** [C] It is enabled if `git` is on the PATH (checked once), the path is local (starts with `/`, not with `/run/user/`), and it is not a virtual place. Root = first ancestor, starting with the folder itself, that contains `.git` (folder or file, because of *worktrees*).
- **MOD-56** [C] Exact command: `nice -n 10 git -C <carpeta> status --porcelain=v1 -z -b --untracked-files=normal -- .` with `LC_ALL=C` (the branch line is parsed) and `GIT_OPTIONAL_LOCKS=0` (does not get in the way of the user's git). Exit code ≠ 0: silently ignored, no marks.
- **MOD-57** [C] It is launched on entering the folder and 700 ms after the last change: rows added or removed (not during a search) or a change of `.git/index` or `.git/HEAD` (only if `.git` is a folder). One at a time: a change during execution requests only one more. A result from a folder that is no longer the current one is discarded and relaunched.
- **MOD-58** [C] Parsing: NUL-separated fields; `## ` = branch; those shorter than 4 characters are skipped; `XY ruta`; if X is `R` or `C`, the next field is the old name and is skipped. Paths relative to the repository root; everything counts towards the total, but only the item of this folder that contains the path is marked (a folder shows the status of what is inside it).
- **MOD-59** [C] Status: `c` conflict if XY contains `U` or is `AA`/`DD`; `n` new if it is `??` or X is `A`; otherwise `m` modified. If an item gathers several, c > m > n wins. Files ignored by git are neither requested nor coloured.
- **MOD-60** [C] Name colour at the first level: `n` green, `m` yellow, `c` red from the theme; it takes priority over hidden and broken.
- **MOD-61** [C] Summary for the status bar: `rama ↑N ↓M  ·  cambios`; ↑ from `ahead N`, ↓ from `behind M`, only if they appear. Branch = up to `...` and up to the first space; `No commits yet on X` → `X`; `HEAD (no branch)` → «sin rama». Changes: «sin cambios», «1 cambio», «%1 cambios» (those from this folder downwards).
- **MOD-62** [C] When changing folder the marks and summary are cleared at once. When the pane is closed, the running git is cut off before anything is destroyed.

**Windows:** `git.exe` with `CREATE_NO_WINDOW|BELOW_NORMAL_PRIORITY_CLASS` instead of `nice`; git paths use `/`.

### Doubts and possible bugs

- Lost change: if a notification fires while the folder is still being listed, the mark is cleared without listing again (`fsmodel.cpp:467-471`); and watching starts after the first listing (`fsmodel.cpp:623`), so whatever is created in between is not seen. In Rust: watch before listing and list again if there was a notification.
- The error is not cleared on a successful refresh (`m_error` is only cleared when the root changes, `fsmodel.cpp:602-605`): after fixing permissions, F5 shows the files with the error message on top.
- Starting a search while the folder is still loading leaves «Cargando…» (Loading…) forever: the delivery is discarded and nobody clears the flag (`fsmodel.cpp:990-1015`).
- The merge does not compare uid, gid or link target (`fsmodel.cpp:700`): a `chown` or a redirected link with the same date is not reflected.
- Turning off item counting does not remove the numbers already shown (the merge keeps them, `fsmodel.cpp:699`) until leaving the folder; changing «mostrar ocultos» (show hidden) does not recount either.
- Watching `.git/index`: git replaces it with a *rename* and the watcher loses it after the first change (checked with Qt 6.12: 3 replacements, 1 notification); it is not set again until leaving the repository (`pane.cpp:942-951`). In Rust: watch the `.git` folder.
- Git marks are also looked up by name in the results of a search (`fsmodel.cpp:1355`): it colours files with the same name in other folders.
- Renaming an expanded folder in the tree leaves its children without index or watching (`fsmodel.cpp:1200-1210`).
- Renaming onto the name of a broken link overwrites it (`exists` follows links, `fsmodel.cpp:1191`). In Rust: `renameat2(RENAME_NOREPLACE)`.
- Names that are not valid UTF-8 are decoded lossily: they are shown, but then cannot be opened or renamed. In Rust, `OsString` should be kept.
- The quick filter distinguishes accents («musica» does not find «Música»), the search does not (`fsmodel.cpp:1318`). Looks like an oversight.
- With «carpetas primero» (folders first) off, sorting by size mixes item counts with bytes.
- `docs/SPECIFICATION.md` VIE-09 says files ignored by git are coloured: the code does not do it.

## Search

### When searching happens

- **SRCH-01** [C] Filter bar: field, «Subcarpetas» (Subfolders) and «Contenido» (Content) toggles, «Filtros» (Filters) menu and close. Field placeholder text: «Filtrar por nombre (Intro busca en subcarpetas)»; with Content: «Texto que contienen los archivos (aquí y en subcarpetas)». «Subcarpetas» starts according to `searchRecursiveDefault` (no) and is hidden in virtual and administrator places.
- **SRCH-02** [C] Without «Subcarpetas», typing applies the quick filter (MOD-46) on each key. With «Subcarpetas», it searches 350 ms after the last key, if the trimmed text has ≥ 2 characters (≥ 3 with «Contenido»).
- **SRCH-03** [C] Enter turns on «Subcarpetas» and searches immediately with any length > 0. Turning on «Subcarpetas» with text typed searches immediately. Turning on «Contenido» turns on «Subcarpetas»; turning off «Subcarpetas» turns off «Contenido» and goes back to the listing with the text as a quick filter. In virtual places Enter does nothing: it only filters.
- **SRCH-04** [C] Closing the bar: clears text and limits, removes «Contenido», leaves «Subcarpetas» at its default value and, if a search was running, lists the folder again.
- **SRCH-05** [C] «Filtros» menu, sections and single-choice entries: «Modificado»: En cualquier fecha, Hoy, Últimos 7 días, Últimos 30 días, Este año; «Tamaño»: Cualquier tamaño, Menos de 1 MB, Más de 1 MB, Más de 100 MB, Más de 1 GB. The button shows what is active: «Filtros: hoy · > 1 MB».

### Search by name

- **SRCH-06** [C] Starting a search cancels the previous one, empties the list and replaces the model with a flat list under the same root. Results keep arriving; their full path is stored with each one.
- **SRCH-07** [C] It runs in its own disposable thread, never from a reusable pool (lowering priority is irreversible for a normal user). [L] nice 19 and *idle* I/O class (`ioprio_set`, class 3), only for that thread.
- **SRCH-08** [C] **Breadth-first** traversal (what is close comes out first). It does not enter links to folders (avoids loops), but the link itself can be a result. Folders that cannot be opened: skipped silently. Hidden ones (files and entire folders) only if hidden files are shown at that moment.
- **SRCH-09** [L] It does not enter `/proc`, `/sys`, `/dev`, `/run/user`, `/var/lib/docker` or `/snap` (nor below them), unless the search starts inside one of them.
- **SRCH-10** [C] If the pattern contains `*`, `?` or `[`: glob on the **full name**, case-insensitive but accent-sensitive. Otherwise: substring, case-insensitive **and accent-insensitive**.
- **SRCH-11** [C] Folding for comparison: decompose into NFD, remove non-spacing marks (category Mn), convert to lowercase. «musica» finds «Música»; «nino», «niño». Both pattern and name are folded. If both are ASCII, the comparison is done directly on bytes; the name is only decoded when needed.
- **SRCH-12** [C] The item's data (`stat`, MIME) are only read for those that match. Unlike the listing, a result without extension is opened in that same thread to determine its type.
- **SRCH-13** [C] Delivery in batches: when an item matches, if the batch has ≥ 300 or > 150 ms have passed since the last delivery. Status: «Buscando… %1 resultados» and at the end «%1 resultados»; with none, «Sin resultados» in the centre.
- **SRCH-14** [C] Limit of **20,000** results. For names it is checked between folders (it may go slightly over); it stops and is considered finished.
- **SRCH-15** [C] Cancelling (another search, closing the filter, changing folder, closing the pane) is an atomic flag checked in each folder and in each block read; a cancelled search does not emit «terminado» (finished).
- **SRCH-16** [L] Read directories with `getdents64` and a 64 KiB buffer, using the entry type and `stat` only if the file system does not provide it. About 6 times lighter than `find`.
- **SRCH-17** [C] Results are not watched and do not change with F5. They are sorted, filtered by limits and selected like a folder; the Type column becomes «Ubicación» (Location).

### Content search

- **SRCH-18** [C] `rg --files-with-matches --null --ignore-case --fixed-strings --no-messages --max-filesize 50M [--hidden] -- <texto> <carpeta>`; `--hidden` only if hidden files are shown. Launched from the minimum-priority thread, which it inherits. Skips binaries and whatever `.gitignore` hides.
- **SRCH-19** [C] Output: NUL-separated paths; same batches as SRCH-13; the output is awaited in 200 ms slices while checking for cancellation. On cancel or on reaching 20,000: it is killed and waited for at most 1 s. The text is literal, not an expression, and is accent-sensitive.

**Windows:** `THREAD_MODE_BACKGROUND_BEGIN` lowers the thread's CPU and I/O; traverse with `FindFirstFileExW(FindExInfoBasic, LARGE_FETCH)`, without entering reparse points; exclude `$Recycle.Bin` and `System Volume Information`; `rg.exe` without a window and with IDLE priority; paths with `\`.

### Doubts and possible bugs

- A small batch is only delivered when another result is found or at the end (`fsmodel.cpp:862, 913`): a single early result does not appear until the traversal finishes. A time-based flush would be advisable.
- Without `rg` installed, «Contenido» says «0 resultados» without explaining anything (`fsmodel.cpp:839-877`); the button is not hidden either.
- On reaching 20,000 there is no warning that there are more.
- Searching from `/`, the location comes out as «.etc» instead of «./etc» (`fsmodel.cpp:1093`).
- Files deleted or sent to the trash from the results stay in the list (refresh does nothing in search mode, `fsmodel.cpp:564`).

## Thumbnails

### What gets a thumbnail

- **THB-01** [C] Depending on type and settings (all enabled by default):

| Type | Setting | Size limit |
|---|---|---|
| `image/*` except `image/x-xcf` | `thumbs/enabled` | `thumbs/maxMB` × 1,048,576 bytes (default 50) |
| `application/pdf` | `thumbs/pdf` | the same |
| Office (THB-25) | `thumbs/pdf` | the same |
| EPUB, comics and fonts | `thumbs/books` | none (fonts: 64 MiB when generating) |
| `video/*` | `thumbs/videos` | none |
| Audio: `audio/mpeg`, `audio/flac`, `audio/mp4`, `audio/x-m4a` | `thumbs/videos` | none |

- **THB-02** [C] Comics: `application/vnd.comicbook+zip`, `application/vnd.comicbook-rar`, `application/x-cbz`, `-cbr`, `-cb7`, `-cbt`. Fonts: `font/ttf`, `font/otf`, `font/collection`, `font/woff`, `font/woff2`, `application/x-font-ttf`, `application/x-font-otf`. EPUB: `application/epub+zip`.
- **THB-03** [C] In the listing they are never requested for folders, remote or administrator paths, or unreadable files (an old thumbnail would cover the red X).

### Request and priority

- **THB-04** [C] It is requested on paint: returns the image if it is in memory or, otherwise, nothing (or the EXIF preview) and queues the job; when ready it notifies with the path and only that item is repainted. Key: `ruta|fecha de modificación en segundos`.
- **THB-05** [C] Threads: max(2, logical cores − 1), at nice 10. The last request is served first (increasing priority), so that what is in view comes out first.
- **THB-06** [C] When a job starts, if nobody has painted that item for ≥ 2500 ms, it is abandoned without marking it as failed; the next paint requests it again.
- **THB-07** [C] Memory: 96 MB LRU image cache (cost = width × height × 4, in KB, minimum 1). 2 s after the queue empties, the freed memory is returned to the system (`malloc_trim` in glibc).
- **THB-08** [C] On exit the queue is drained and waited for at most 5 s.

### Disk cache

- **THB-09** [L] freedesktop cache, shared with Nautilus: `cache/thumbnails/<tamaño>/<md5>.png`, with the md5 in lowercase hexadecimal of the file's `file://` URI.
- **THB-10** [L] URI encoding (must match byte for byte): UTF-8 with uppercase `%XX` for space, `" # % ; < > ? [ \ ] ^ { | }`, backtick, control and non-ASCII characters; not escaped: `! $ & ' ( ) * + , - . / : = @ _ ~`, letters and digits. The path is the item's own, without resolving links.
- **THB-11** [L] It looks in `large`, `x-large` and `normal`, in that order; the first one whose `Thumb::MTime` is **equal** to the date in seconds is valid. It does not matter which program made it. It is not rescaled.
- **THB-12** [L] Reading `Thumb::MTime`: first 64 KiB of the PNG; check the signature; walk the chunks from byte 8 up to `IDAT`/`IEND` or one that does not fit; accept `tEXt` (`clave\0valor`) and uncompressed `iTXt` (`clave\0` flag=0, method, `idioma\0`, `clave traducida\0`, value); integer value. It is read by hand because Qt's reader splits the text at the first `:` and the key never matched: all thumbnails were regenerated on every visit.
- **THB-13** [L] It is saved in `large` (256 px): PNG with light compression, texts `Thumb::URI`, `Thumb::MTime`, `Software=Luna`; it is written to `<destino>.luna-tmp`, permissions 0600, and renamed over the target. The image is delivered to the interface **before** writing it.
- **THB-14** [L] If it could not be generated: a 1×1 PNG with the same texts in `cache/thumbnails/fail/luna-1.0/<md5>.png`; if it exists, it is not tried again. The failure is also remembered in memory by key.
- **THB-15** [C] Order of a job: is it still needed? → disk cache → failure mark → EXIF preview → generate → deliver → write.
- **THB-16** [C] Tests: 800×600 image → thumbnail 256 px wide in `large`; second visit with empty memory reuses the same file (same inode); changing the original's date regenerates it.

### Generators (maximum 256×256, aspect ratio kept, never enlarged)

- **THB-17** [C] EXIF preview: only `image/jpeg`, `image/tiff` and `image/x-*`; embedded thumbnail if its longer side ≥ 96 px; rotated according to the orientation 3 → 180°, 6 → 90°, 8 → 270° (the others, not rotated). It is shown while the real one arrives and is not saved.
- **THB-18** [C] Image: decoded already reduced to 256 if larger, applying the EXIF orientation. Any format the image library can read is valid (including SVG; AVIF, JXL or HEIF if there is a plugin).
- **THB-19** [C] PDF: page 1, antialiased, at `72 × 256 / lado mayor en puntos` dpi. Password-locked or without pages: failure.
- **THB-20** [C] Video and audio (cover art): `ffmpegthumbnailer -i <archivo> -o <tmp>/luna-thumb-XXXXXX.png -s 256 -c png -t 15%`; 15 s timeout; exit ≠ 0: failure.
- **THB-21** [C] Comic: lists the archive (max. 5000 entries); pages = unencrypted entries with extension `.jpg .jpeg .png .webp .gif .bmp .avif .jxl` (case-insensitive) whose path does not contain `__MACOSX`; the first in natural order; reads up to 40 MiB.
- **THB-22** [C] That natural order does not depend on the locale: walk both strings; if both have a digit, compare the whole numbers without leading zeros (first by length, then by text); otherwise, character by character case-insensitively; if one ends, the one with less remaining wins. `page2` before `page10`.
- **THB-23** [C] EPUB: `META-INF/container.xml` (max. 1 MiB) → first `rootfile/@full-path`; in that OPF (max. 4 MiB), the `item` with `cover-image` among its `properties`; otherwise, `<meta name="cover" content="id">` and the `item` with that id. The `href` is decoded (`%XX`) and resolved relative to the OPF's folder. If missing or not an image by extension: the first image in the archive whose name contains «cover»; otherwise, the first image. Reads up to 40 MiB.
- **THB-24** [C] Font: 256×256 card, background `#f6f5f1`; «Aa» in that font at 117 px, colour `#222222`, centred in the top 184 px; below, the family name at 23 px, `#555555`, centred in 224×51 from (16, 184), up to two lines and elided at 448 px.
- **THB-25** [C] Office = `application/vnd.openxmlformats-officedocument.*`, `application/vnd.oasis.opendocument.*`, `application/msword`, `application/vnd.ms-word*`, `application/vnd.ms-excel*`, `application/vnd.ms-powerpoint*`, `application/rtf`, `text/rtf`. The thumbnail is the embedded image: first valid one of `docProps/thumbnail.jpeg`, `docProps/thumbnail.jpg`, `docProps/thumbnail.png`, `Thumbnails/thumbnail.png` (max. 8 MiB); otherwise, page 1 of the PDF the preview may already have made. LibreOffice is **never** launched for a thumbnail: a folder of documents would take minutes.

### PDF of Office documents (for the preview)

- **THB-26** [C] Cache `cache/luna/office/<sha1>.pdf`, hexadecimal sha1 of `ruta absoluta|tamaño|fecha en milisegundos`. If it exists, it is valid.
- **THB-27** [C] Conversion: `soffice -env:UserInstallation=file://<cache>/luna/office/profile --headless --norestore --nolockcheck --convert-to pdf --outdir <cache>/luna/office/convert-XXXXXX <archivo>`. Own profile so as not to clash with an open LibreOffice; **one at a time** in the whole program (it locks its profile).
- **THB-28** [C] After waiting its turn, the cache is checked again and it asks whether the preview is still on that file; if not, it is abandoned. Timeout 120 s; then it is killed and gives «LibreOffice tardó demasiado.». If `<nombre sin la última extensión>.pdf` does not appear, the error is soffice's error output.
- **THB-29** [C] After each conversion, if the PDFs add up to more than 300 MiB, the oldest by date are deleted until it goes below. The temporary folder is always deleted.

### First lines of text

- **THB-30** [C] These have a «asomo» (peek; first lines on the card): `text/*` and `application/` + `json`, `xml`, `x-yaml`, `yaml`, `toml`, `javascript`, `x-shellscript`, `x-desktop`, `sql`, `x-php`, `x-perl`, `x-ruby`, `x-mswinurl`, `x-zerosize`, `x-subrip`, `x-pem-key`, `pgp-keys`. Requires `thumbs/enabled`, size > 0, readable, not remote or administrator.
- **THB-31** [C] 2048 bytes are read in the background (same thread pool as thumbnails). If there is a 0 byte: it is not text. UTF-8; tab → 4 spaces; strip trailing spaces; skip leading empty lines and remove trailing ones; cut at 64 characters; max. 16 lines. `"\n\nuno\n\tdos  \n\n"` → `["uno", "    dos"]`.
- **THB-32** [C] In-memory cache of 4000 files with the key from THB-04, including empty responses; it only notifies if there are lines.

**Windows:** there is no freedesktop cache: either `IShellItemImageFactory`/`IThumbnailCache` (reuses Explorer's and its codecs) or an own cache in `%LOCALAPPDATA%\luna\thumbnails` with the same format; `THREAD_MODE_BACKGROUND_BEGIN` instead of nice; `soffice.com`/`.exe` also looked up in the registry; UTF-16 texts with a BOM are common: do not treat them as binary.

### Doubts and possible bugs

- The failure mark does not compare the date (`thumbs.cpp:458`): a half-downloaded image that fails once stays without a thumbnail forever even when it is complete later; same if `ffmpegthumbnailer` was missing. In Rust: also validate its `Thumb::MTime` and do not mark failure if the program is missing.
- For the same reason, an Office document without an embedded image is marked as failed before the preview makes its PDF, and the second path of THB-25 never gets used if the document was already listed.
- The cache folders are created with normal permissions; the freedesktop standard asks for 0700.
- `docs/SPECIFICATION.md` THU-03 says «tres hilos» (three threads): it is cores − 1 (minimum 2).
- The cut at 2048 bytes can split a UTF-8 character and leave `�` on the last line.

## Virtual places

### Common

- **VIRT-01** [C] They are `recent:///`, `starred:///` and `tag:///N` (N from 0 to 6; anything else is not a place). You navigate to them like folders (history, tabs, session) and they can be typed in the path bar.
- **VIRT-02** [C] Names: «Recientes», «Destacados», the colour's name, «Papelera» (`data/Trash/files`), «Carpeta personal» (`home`), «/ (administrador)» for `admin:///`, `/` for the root; otherwise, the last segment of the path. They are used in tabs, window title and breadcrumbs.
- **VIRT-03** [C] They are shown as a flat list: each path is checked in the background; those that do not exist are **left out of the list but not forgotten** (they reappear if they come back); a broken link is shown. The Type column is «Ubicación» (Location) with the absolute path.
- **VIRT-04** [C] The displayed order is the pane's (by name by default), not by age. Hidden items follow the general rule.
- **VIRT-05** [C] Empty: «No has abierto archivos últimamente»; «Nada destacado todavía: clic derecho → Destacar»; «Nada lleva esta etiqueta: clic derecho → Etiqueta».
- **VIRT-06** [C] Going up from a virtual place or the trash goes to the home folder. F5 and the end of any job (copy, move, delete…) rebuild the list keeping the selection.
- **VIRT-07** [C] Not available for the place itself: search in subfolders and content, git, free space, paste, new folder or file, terminal, duplicates, compare, extract, compress, encrypt, create link, bookmark and folder properties. With **one** item selected the menu adds, after «Copiar ruta», «Abrir la carpeta que lo contiene» (goes into it and leaves the item selected). Commands on the items (open, terminal on a selected folder, cut, copy, trash…) remain available except those listed.

### Recent

- **VIRT-08** [C] A file is recorded when it is opened from Luna: with the default application, «Abrir con» or «Otra aplicación…». Folders, executed programs, administrator copies and what is chosen in the file chooser are not recorded.
- **VIRT-09** [C] Stored in `[recent] files`, list of `milisegundos|ruta`, newest first, without repeated paths, max. 200.
- **VIRT-10** [L] It is merged with GTK's `data/recently-used.xbel`, **read-only**: each `bookmark` with a local `href`, with the latest date of `added`, `modified` and `visited` (first 19 characters, in UTC; missing = 0).
- **VIRT-11** [C] Result: everything sorted by date descending (stable, Luna's entries first on a tie), without repeats, only files that exist and are not folders, up to 200.
- **VIRT-12** [C] Nothing can be dropped onto Recent. There is no command to clear the list.

**Windows:** known folder `FOLDERID_Recent` (`.lnk` shortcuts) as a read-only source instead of the xbel; optional `SHAddToRecentDocs`.

### Starred

- **VIRT-13** [C] `[starred] paths`, list of paths, most recently starred first. Files and folders.
- **VIRT-14** [C] Menu: «Quitar de destacados» (Unstar) if **all** the selection is starred; otherwise, «Destacar» (Star) (adds the missing ones). Dropping files onto Starred in the sidebar stars them, it does not move them; administrator ones are rejected.
- **VIRT-15** [C] Moving or renaming inside Luna (also in batch, undo and redo) updates the path: its own, or the prefix if it is inside a moved folder; duplicates are removed. Copying does not copy the mark. Changes made outside are not tracked.
- **VIRT-16** [C] A change refreshes the panes showing Starred.

### Trash

- **VIRT-17** [L] It is the real folder `data/Trash/files`, listed and watched like any other, with the names they have inside (`foto.2.jpg`). Only the personal trash: it does not show other disks' `.Trash-UID`.
- **VIRT-18** [C] Above the list: «Papelera: los elementos se pueden restaurar a su ubicación original.» and the «Vaciar papelera» (Empty trash) button, which asks «¿Eliminar definitivamente todo lo que hay en la papelera?» (Yes/No). Empty: «La papelera está vacía».
- **VIRT-19** [C] Menu on items, in order: «Restaurar» (Restore), «Eliminar definitivamente» (Delete permanently), separator, «Propiedades» (Properties) (Alt+Enter). On empty space, only «Vaciar papelera». Opening a file shows its properties; opening a folder goes into it.
- **VIRT-20** [L] Original location: the `Path=` line (decoded `%XX`) of `data/Trash/info/<nombre>.trashinfo`.

**Windows:** Recycle Bin through the Shell (`FOLDERID_RecycleBinFolder`, `IShellItem`, `System.Recycle.DeletedFrom`); restore with the `undelete` verb, empty with `SHEmptyRecycleBin`; covers all disks.

### Format of the lists in `luna.conf`

- **VIRT-21** [C] To keep the current data, Qt's INI must be read: values separated by `, `; in double quotes if they contain `,`, `;` or `=`; `\\` and `\"` escaped; UTF-8; empty list = `@Invalid()`; a single element is written as plain text. E.g.: `paths=/a b, "/c,d", "/ñ;x", /q\"w`.

### Doubts and possible bugs

- Recent entries are checked one by one on the UI thread (`places.cpp:121-154`): with paths on a server that is down, Luna freezes.
- Recent is shown sorted by name, not by opening date; hard to believe that is intended.
- Sending to the trash from a virtual place does not remove the item from the list until F5 is pressed: trashing is not a job and the model ignores refresh in flat lists (`pane.cpp:1641`, `fsmodel.cpp:564`).
- «Vaciar papelera» from the context menu **does not ask for confirmation** (`pane.cpp:2243`); the button does.

## Colour tags

- **TAG-01** [C] Seven, by index: 0 «Rojo», 1 «Naranja», 2 «Amarillo», 3 «Verde», 4 «Azul», 5 «Morado», 6 «Gris» (English: Red, Orange, Yellow, Green, Blue, Purple, Grey). Theme colours: red, orange, yellow, green, blue, magenta, fgDim. At most one per path, on files and folders.
- **TAG-02** [C] `[tags] paths`, list of `índice|ruta`, most recently tagged first. On reading, invalid indexes, empty and repeated paths are discarded (the first one wins). Saved immediately.
- **TAG-03** [C] Setting another colour replaces the previous one and moves the path to the front; setting the same one changes nothing. Remove = negative index.
- **TAG-04** [C] Follows moves and renames just like VIRT-15. Copying does not copy the tag. Deleting does not forget it.
- **TAG-05** [C] «Etiqueta» (Tag) submenu (after «Destacar», for any selection; not in the trash or as administrator): the 7 colours with their dot, the one shared by **all** the selection checked; separator; «Quitar etiqueta» (Remove tag), enabled if some item has one. Submenu icon: the common colour or, if there is none, blue.
- **TAG-06** [C] Sidebar: «Etiquetas» (Tags) section, only with colours in use and only if «Lugares» (Places) is shown, in index order; rebuilt when a colour appears or disappears. Click → lists what carries it. Dropping files onto it applies the tag (does not move); administrator ones are rejected.
- **TAG-07** [C] Dot: circle of the colour with a border in the theme background colour of thickness max(1.5; 16 % of the diameter), always opaque even if the item is dimmed. In normal icons, in the top right corner of the image (2 px inwards), diameter 18 % of the icon between 8 and 16 px. In cards, TIL-11. In compact, lists, tree and columns, 6 px after the name, 42 % of the text height between 6 and 10 px, without going outside the cell.
- **TAG-08** [C] Menu and sidebar icon: circle of 60 % of the side, centred.
- **TAG-09** [C] On change: panes in a `tag:///` place are rebuilt; the others only repaint.

**Windows:** the same; compare paths case-insensitively.

### Doubts and possible bugs

- Swapping two names in batch (a↔b) with both tagged loses one tag: processing the first overwrites the second in the map (`tags.cpp:123-142`), and on disk it ends up as «Rojo». In Rust: compute all destinations and apply them at once.
- After permanently deleting the last item of a colour, the sidebar section keeps showing that colour with an empty list.

## Grouping the icon view

- **GRP-01** [C] `view/groupBy`: 0 no grouping (default), 1 by type, 2 by modification date. Only in the icon view; the others ignore it. Changed in Settings and in the background submenu «Agrupar por» (Group by) (Sin agrupar, Tipo, Fecha de modificación), which only appears in icons.
- **GRP-02** [C] By type, in this order: Carpetas, Imágenes, Vídeos, Música, Documentos, Hojas de cálculo, Presentaciones, Código, Comprimidos, Imágenes de disco, Paquetes, Programas, Tipos de letra, Bases de datos, Otros (Folders, Images, Videos, Music, Documents, Spreadsheets, Presentations, Code, Archives, Disk images, Packages, Programs, Fonts, Databases, Other). The class comes from the MIME type:
  - `inode/directory` folder; `image/` images; `video/` videos; `audio/` music; `font/` or containing `font`, fonts.
  - **Documents:** `application/pdf`, `msword`, `vnd.ms-word`, `rtf`, `epub+zip`, `vnd.apple.pages`, `x-abiword`, `x-fictionbook+xml`, `vnd.oasis.opendocument.text`, `vnd.openxmlformats-officedocument.wordprocessingml.document`; `text/rtf`, `markdown`, `x-log`, `x-readme`, `x-rst`, `x-authors`, `x-changelog`, `x-copying`.
  - **Spreadsheets:** `text/csv`, `text/tab-separated-values`, `application/vnd.ms-excel`, `vnd.apple.numbers`, `x-gnumeric`, `vnd.oasis.opendocument.spreadsheet`, `vnd.openxmlformats-officedocument.spreadsheetml.sheet`.
  - **Presentations:** `application/vnd.ms-powerpoint`, `vnd.apple.keynote`, `vnd.oasis.opendocument.presentation`, `vnd.openxmlformats-officedocument.presentationml.presentation`.
  - **Databases:** `application/vnd.sqlite3`, `x-sqlite3`, `x-sqlite2`, `vnd.ms-access`, `x-msaccess`, `x-dbf`, `x-lmdb`.
  - **Packages:** `application/x-rpm`, `vnd.debian.binary-package`, `x-alpm-package`, `vnd.appimage`, `vnd.flatpak`, `vnd.flatpak.ref`, `vnd.flatpak.repo`, `x-msi`, `vnd.snap`.
  - **Disks:** `application/x-iso9660-image`, `x-cd-image`, `vnd.efi.img`, `vnd.efi.iso`, `x-apple-diskimage`, `x-qemu-disk`, `x-vmdk-disk`, `x-vhdx-disk`, `x-vhd-disk`, `x-nrg`, `x-cue`, `x-raw-disk-image`.
  - **Archives:** `application/zip`, `x-tar`, `gzip`, `x-xz`, `x-bzip2`, `zstd`, `x-lz4`, `x-lzip`, `x-lzma`, `x-7z-compressed`, `vnd.rar`, `x-rar`, `x-cpio`, `x-compressed-tar`, `x-xz-compressed-tar`, `x-zstd-compressed-tar`, `x-bzip2-compressed-tar`, `x-bzip-compressed-tar`, `java-archive`.
  - **Programs:** `application/x-executable`, `x-pie-executable`, `x-sharedlib`, `x-msdownload`, `x-dosexec`, `x-mach-binary`, `x-object`, `x-shellscript`, `x-desktop`.
  - **Code:** `application/json`, `javascript`, `xml`, `x-yaml`, `toml`, `x-php`, `sql`; `text/html`, `css`, `javascript`.
  - If it is not in the lists: starts with `text/x-` or `text/rust`, or contains `script` or `source` → code; any other `text/` → documents; everything else → other.
- **GRP-03** [C] By date, with local midnight: «Hoy» (Today) (and future dates); «Ayer» (Yesterday); «Esta semana» (This week) (since 6 days ago at 00:00); «Este mes» (This month) (since day 1); «Este año» (This year); then one group per year, with its number, down to 1970; «Sin fecha» (No date) for anything earlier. Folders are also grouped by their date. Only groups with items appear.
- **GRP-04** [C] The order of the groups is fixed even when sorting descending; within each one MOD-42 applies.
- **GRP-05** [C] Layout: same cell as without grouping; columns = max(1, (width − 2·margin) / cell width), margin 4 px, grid centred. Each group starts with a header of height 2 × line height + 8 and on a new row. Items are centred horizontally and aligned to the top of their cell.
- **GRP-06** [C] Header: name in bold, 10 px after it the number of items in grey, and below a 1 px line (`muted`); 6 px margin on the sides.
- **GRP-07** [C] Keyboard: ←/→ previous and next; ↑/↓ to the adjacent row (skips headers), to the item in the nearest column; Home and End; PgUp/PgDn one window height. With no current item, to the first one.
- **GRP-08** [C] When scrolling to an item in the first row of a group, its header is also visible. Scroll bar step: 1/4 of a cell. There is never horizontal scrolling.
- **GRP-09** [C] Dragging from empty space draws the selection rectangle (accent border, accent fill with alpha 40/255) and selects what it touches, also across headers. Pressing on a header counts as empty space.
- **GRP-10** [C] Test: folder, PNG and `.txt` from today and a `.txt` from 2001 → by type, 3 groups; by date, 2: «Hoy» and «2001».

### Doubts and possible bugs

- Day boundaries are recalculated when applying settings or changing mode, not at midnight: a window left open keeps calling yesterday's items «Hoy».
- «Ayer» and «Esta semana» subtract 86,400 s per day: with a DST change they are off by 1 h (`fsmodel.cpp:1423-1424`).

## Cards («Files» icon style)

- **TIL-01** [C] Used in the icon view with `iconStyle` = 2. Drawing box for an icon of side `s` (32, 48, 64, 96, 128, 192): width round(4s/3), height `s`. 96 → 128×96.
- **TIL-02** [C] Cell: width max(round(1.4 × box width) + 8, 152); height 10 + box + 9 + 2 name lines + 2 + detail line + 26. (Without cards: max(s + 60, 128) × (s + 3 lines + 22)).
- **TIL-03** [C] Below, the name in at most 2 centred lines, elided on the right (in normal icons, 3 lines and elided in the middle); accent colour if selected. Then, in grey and at 88 % of the font size (min. 6 pt): folder «Vacía» (Empty) or «N elementos» (N items) (nothing until counted); file `tamaño · dd/MM/yy`.
- **TIL-04** [C] Folder: width `w` = min(box width, height / 0.74), height 0.74 w, 1 px inwards. Tab at the top left: height 7.5 %, width 34 %, diagonal drop of 1.1 × its height; the body takes the full width. Radius: 0 if «Redondez» (Roundness) is 0; otherwise, min(roundness + 2; 6 % of w), limited to the tab height and to 1/6 of the width. Fill `folderFill`; on hover, mixed with 6 % of the text colour; selected, with 30 % accent and a 1.5 px accent border.
- **TIL-05** [C] File with thumbnail: whole and centred, scaled to the box; a **video** fills the box (3 % less at top and bottom) cropping what does not fit. Rounded corners min(roundness + 2; 12 % of the shorter side), 0 if roundness is 0. Border: 1 px of the text colour at 35 % on hover; 2.5 px accent if selected.
- **TIL-06** [C] Video: in the centre, a square plate of the background colour at 72 %, side max(14; 33 % of the height), with a play triangle at 56 % (min. 8 px).
- **TIL-07** [C] Text file with peek (THB-30): box of side min(94 % of the height, width) centred with the lines in monospace of max(4; width / 13.5) px, text at 82 %, margin 8 % (4.8 % on the right), clipped; only lines that fit entirely.
- **TIL-08** [C] Rest: the same box with its class's line drawing (GRP-02) at 40 % of the width (min. 10 px), tinted; if the box is ≥ 44 px, moved up 3 % and with the extension in a label at the bottom left: bold of max(7; 10.5 % of the width) px, background in the class colour, text in the background colour, radius 2 (0 if there is no roundness). A `text/*` with the owner's execute bit is drawn as a program.
- **TIL-09** [C] Box: fill of the text colour at 6 % and border at 9 %; on hover 11 % and 16 %; selected, accent at 30 % with a 2 px border.
- **TIL-10** [C] Class colours: yellow packages and disks; orange archives, presentations and databases; green spreadsheets; blue documents; cyan code; magenta images and music; red videos and programs; grey the rest.
- **TIL-11** [C] On top: if unreadable, a red disc with an X in the background colour at the bottom right, diameter 30 % of the height between 10 and 30 px, sticking out by 20 %; if it has a tag, a dot at the top right, 16 % of the height between 9 and 16 px. Hidden ones are drawn at 55 % opacity.
- **TIL-12** [C] Label extension: whatever follows the last dot, in uppercase and up to 4 characters. Nothing if the dot is the first or last character, if the extension exceeds 10 characters or if it has anything other than a letter, digit, `+`, `-` or `_`. `copia.tar.gz` → `GZ`; `x.AppImage` → `APPI`; `.bashrc`, `Makefile`, `raro.` and `1. Introducción al tema` → nothing.
- **TIL-13** [C] The item size reserves room for the detail even if it is not known yet, and never exceeds the cell; the gaps between items count as background (menu and rectangle selection).
- **TIL-14** [C] Already-tinted line drawings are cached by name, colour, size, screen scale and roundness.

## Go to a folder (Ctrl+P)

- **JMP-01** [C] Modal dialog «Ir a una carpeta» (Go to a folder), width max(560, half the window), height 420. Field with placeholder «Escribe partes de la ruta, p. ej. «luna src»», list and footer: «Carpetas frecuentes de zoxide y tus marcadores  ·  Intro abre  ·  Esc cierra», or without zoxide «Tus marcadores (instala zoxide para recordar las carpetas que visitas)».
- **JMP-02** [C] Sources, in this order and without repeating paths: (1) `zoxide query --list --score` (waits max. 1500 ms), lines `puntuación ruta`; (2) local bookmarks from `home/.config/gtk-3.0/bookmarks`, score 1.0; (3) direct non-hidden subfolders of `home` and of each bookmark, 0.5. Only folders that exist. Stable sort by score descending.
- **JMP-03** [C] Search: text and paths folded as in SRCH-11 and split by spaces; **all** words must appear in the path, in any order. Rank 0: the folder is named exactly like one of the words; 1: its name contains one; 2: the rest. Within each rank, by score. Without text, all of them are shown.
- **JMP-04** [C] At most 60 are shown, with a folder icon and `~` instead of `home`; the first one selected. Nothing: «Sin coincidencias» (No matches), not selectable.
- **JMP-05** [C] Focus does not leave the field: ↑/↓ move 1, PgUp/PgDn 10 (without wrapping around), Enter opens the current one, Esc closes; double click too. Opens in the active pane and gives it focus.
- **JMP-06** [C] Visits: 1500 ms after stopping in a folder (restarts with each change) and if it is not the same as the last one recorded: `nice -n 19 zoxide add -- <ruta>` without waiting. Only paths starting with `/`, not under `/run/user/`, and if zoxide is present. That way walking through ten folders does not launch ten processes, and the shell's `z` learns from Luna.

**Windows:** zoxide exists and uses the same command (without a window, IDLE priority); instead of the GTK bookmarks, Luna's bookmarks file and Quick Access.

### Doubts and possible bugs

- zoxide and folder reads run on the UI thread when the dialog opens: up to 1.5 s frozen, or more with a bookmark on a network that is down.
- The trash folder is also recorded in zoxide.

# D. Operations

## File operations

Conventions: «ruta» (path) is absolute. `N MiB` = N·1048576. Texts between «» are given in Spanish (base language, translatable). «Trabajo» (Job) = operation in its own thread with progress.

### Copy, move, link and delete (OPS)

#### Job model

- **OPS-01** [C] Types: copy to folder, move to folder, link in folder, delete permanently, empty trash, restore, **copy to exact path** and **move to exact path** (one full destination per source; used by undo/redo and folder comparison).
- **OPS-02** [C] Each job runs in its own thread, with no queue or limit: two jobs launched one after the other progress at the same time. The interface does not block.
- **OPS-03** [C] Each job accumulates: list of errors (texts), list of `origen → destino real` pairs only for **top-level** items finished with complete success, total and done bytes and files. The pairs feed undo and the selection after pasting.
- **OPS-04** [C] Title in the jobs list: «Copiando %1», «Moviendo %1», «Enlazando %1», «Eliminando %1», «Vaciando la papelera», «Restaurando %1». `%1` = «nombre» in angle quotes if there is one item, or «N elementos».
- **OPS-05** [C] Prior count (copy, move, delete, empty): walks each source without following links. Adds 1 for each file, link or special file (folders do not count) and the bytes of regular files (a link adds 0). Includes hidden ones. *(Lana: a move on one disk is not walked: each source counts 1.)* Link and restore: total = number of items, bytes 0. Each `admin://` item counts 1 file and 0 bytes, without walking it.
- **OPS-06** [C] Progress: initial notification `0/total`; when copying, one each time more than 4 MiB accumulate and another at the end of each file; when deleting, one every 50 files; in a direct rename, one per item.
- **OPS-07** [C] Row of each job (in order): title (minimum width 220 px), 6 px bar without text (0–1000), dimmed detail, ✕ button with tooltip «Cancelar». Bar = bytes done/total if there are bytes; otherwise, files done/total. Detail: «%1 de %2» (files) and, if there are bytes and more than 0.5 s have passed, `  ·  VELOCIDAD/s` (average since start). The row disappears when finished and the whole area when none remain.
- **OPS-08** [C] When finishing with errors, non-modal notice «Hubo problemas» (There were problems) with the first 12 lines and, if there are more, «… y %1 más». If the only error is «Cancelado.», nothing is shown. Afterwards the sidebar and all panes are reloaded.
- **OPS-09** [C] An error on one item does not stop the others. Only cancelling stops it (button or «Cancelar» answer to a conflict), which adds «Cancelado.» to the errors.

#### Per-item rules (copy and move)

- **OPS-10** [C] Copy/move to folder algorithm, for each source:
  1. `destino = carpeta/nombre`.
  2. If the source's folder is the destination folder: move → does nothing; copy → `destino = carpeta/nombre_único(nombre)` (duplicate without asking).
  3. If `carpeta + "/"` starts with `origen + "/"` → error «No se puede copiar «%1» dentro de sí misma.» (same text when moving) and continues with the next one.
  4. Resolve conflict (OPS-20).
  5. Move: try a direct system rename. If it succeeds, done. If it fails for a reason other than «otro dispositivo» (another device), «carpeta no vacía» (folder not empty) or «ya existe» (already exists) → error «No se pudo mover «%1»: %2» (`%2` = system error).
  6. In all other cases, recursive copy (when moving, deleting each source after copying it).
- **OPS-11** [C] Exact-path variant: if the destination is empty or equal to the source, it is skipped; «dentro de sí misma» (inside itself) is checked; missing parent folders are created; then, the same from step 4.
- **OPS-12** [C] Folder: it is created (if it already exists, it is merged); its children are walked, hidden ones included, resolving each one's conflict; at the end permissions are set and **then** access and modification times *(Lana: only of a folder it made; one that was there keeps its own)*. If it cannot be created: «No se pudo crear «%1»: %2» and it is not entered.
- **OPS-13** [C] When moving by copying, a source is only deleted if its copy was complete; a folder with some skipped or failed child **stays at the source** with what was not moved, and does not enter the pairs (it cannot be undone). *(Lana: undo does take back what went into a **new** folder: a copy, whole, to the trash; a move, each thing that did move, back. What went into a folder that was there is left out, as ever.)*
- **OPS-14** [C] Symbolic links are copied as links, with the literal target text (relative or broken included), and are never followed when copying or deleting. Error: «No se pudo copiar el enlace «%1»: %2». Source vanished: ««%1» ya no existe.» (full path).
- **OPS-15** [C] The destination file is created in «must not exist and do not follow links» mode (`O_EXCL|O_NOFOLLOW|O_CLOEXEC`). Why: never write through a link that appears between the check and the copy.
- **OPS-16** [L] Permissions of the copy: file `modo & 0777` (plus the umask); folder `modo & 01777` set explicitly (no umask). setuid and setgid are lost; the folder keeps the sticky bit. E.g.: file 06755 → 0755, folder 03775 → 01775. During the copy the folder has `rwx` for the owner even if the original does not. Keeps modification and access time (ns) of files and folders; not of links. Does not copy owner, ACLs, extended attributes or hard links.
- **OPS-17** [L] Data copy: `copy_file_range` in 8 MiB blocks (instant with reflink where possible); if it gives `EXDEV`, `ENOSYS`, `EINVAL` or `EOPNOTSUPP` it falls back to read/write with a 1 MiB buffer. Cancellation is checked on each block.
- **OPS-18** [C] If a file fails or is cancelled halfway, the partial destination is deleted. Files already copied remain (cancelling does not undo). Errors: «No se pudo leer «%1»: %2», «No se pudo escribir «%1»: %2» (paths), «Error copiando «%1»: %2» (name).
- **OPS-19** [L] *(Lana)* A file written to a folder on a server (FUSE, as GVFS's and sshfs; NFS; SMB) counts as copied only once the server has it at its full size: it is synced, closed and asked for again without the system's cache, for 10 s plus 1 s for each 500 kB, 5 minutes at most. If not: «Error copiando «%1»: el servidor no confirma que haya llegado entero.», the partial destination is deleted (OPS-18) and, when moving, the original stays. Cancelling ends the wait.
- **Windows:** OPS-16 → `CopyFileEx`/`CopyFile2` keeps dates, attributes and alternate data streams; permissions are inherited from the destination folder, as in Explorer. OPS-17 → `CopyFile2` with a progress routine (cancellation and cloned blocks on ReFS); move = `MoveFileEx` and copy if it is another volume. Creating symbolic links requires a privilege or developer mode. Compare paths case-insensitively; use long paths.

#### Name conflicts

- **OPS-20** [C] There is a conflict if something exists at the destination (checked without following links: a broken link also takes the name). **Folder onto a real folder: merged without asking**, at any depth; it only asks about the items inside that clash.
- **OPS-21** [C] Answers: *Reemplazar* (Replace; permanently deletes what was there, the whole tree if it is a folder, and writes), *Omitir* (Skip), *Mantener ambos* (Keep both; unique name, OPS-25), *Cancelar* (Cancel; stops the whole job). «Hacer lo mismo con los demás conflictos» (Do the same for the other conflicts) fixes the answer for the rest of that job.
- **OPS-22** [C] Replace onto a link replaces the link; the file it pointed to stays intact.
- **OPS-23** [C] Modal dialog (the job waits): title «Ya existe «%1»»; text «En el destino ya hay un elemento llamado «%1».»; detail «Nuevo: TAMAÑO, FECHA⏎Existente: TAMAÑO, FECHA» with date `d MMM yyyy HH:mm` in Luna's language. Buttons, in creation order: «Reemplazar» (destructive), «Omitir», «Mantener ambos» (default), «Cancelar». Checkbox «Hacer lo mismo con los demás conflictos».
- **OPS-24** [C] The job can start in «reemplazar siempre» (always replace) mode, without asking (folder comparison uses it).
- **OPS-25** [C] **Unique name** (`nombre_único(carpeta, nombre)`), used throughout the program:
  ```
  ocupado(n) = existe carpeta/n, o es un enlace (aunque esté roto)
  si no ocupado(nombre): devolver nombre
  ext = ""
  si nombre no empieza por "." y tiene algo tras el último punto:
      ext = "." + todo lo que sigue al PRIMER punto
      si longitud(ext) > 10: ext = "." + lo que sigue al ÚLTIMO punto
  base = nombre sin ext
  quitar de base un final que cumpla  / \(copia(?: \d+)?\)$/   (con el espacio de delante)
  i = 1,2,3…:  base + (i==1 ? " (copia)" : " (copia i)") + ext   → primero libre
  ```
  E.g.: `a.txt`→`a (copia).txt`→`a (copia 2).txt`; `foto.tar.gz`→`foto (copia).tar.gz`; `.bashrc`→`.bashrc (copia)`. It applies the same way to folders. In English the suffix is ` (copy)`/` (copy N)`.

#### Delete, link, create

- **OPS-30** [C] Delete permanently: recursive without following links; whatever no longer exists is not an error. Per-item error: «No se pudo eliminar «%1»: %2» (path), and it continues. Cannot be undone.
- **OPS-31** [C] Confirmation if the setting «Preguntar antes de eliminar definitivamente» (Ask before deleting permanently) (`behavior/confirmDelete`, default yes) is on, and **always** in administrator folders. Title «Eliminar definitivamente»; text «¿Eliminar definitivamente «%1»? No se puede deshacer.» or «¿Eliminar definitivamente %1 elementos? No se puede deshacer.»; Yes/No, default No.
- **OPS-32** [L] «Crear enlace» (Create link): symbolic link with the **absolute** path of the source, in the current folder, with a unique name (next to the original it gives `nombre (copia).ext`). Error «No se pudo crear el enlace a «%1»: %2». Not available in virtual places or as administrator.
- **OPS-33** [C] «Nueva carpeta» (New folder) (Ctrl+Shift+N) creates a unique name from «Nueva carpeta»; «Nuevo archivo vacío» (New empty file), from «Archivo nuevo.txt». They are selected and enter name editing. They do not act in the trash or during a search. Errors in the status bar: «No se pudo crear la carpeta (¿sin permisos?).», «No se pudo crear el archivo (¿sin permisos?).»
- **OPS-34** [C] Rename one (F2, in place): trims spaces; empty or unchanged → nothing; with «/» → «El nombre no puede contener «/».»; existing → «Ya existe «%1».»; other failure → «No se pudo renombrar: %1». With several selected it opens REN. Does not work in the trash.
- **Windows:** OPS-32 → `.lnk` shortcut (`IShellLink`), or a symbolic link if there is the privilege. OPS-33/34 → also validate `\ : * ? " < > |`, reserved names (`CON`, `NUL`…) and trailing dot or space; allow changing only the case.

#### Trash

- **OPS-40** [L] Folders: `$XDG_DATA_HOME/Trash/files` and `…/Trash/info` (default `~/.local/share`). Each item `files/X` has `info/X.trashinfo`:
  ```
  [Trash Info]
  Path=<ruta original con %XX>
  DeletionDate=AAAA-MM-DDTHH:MM:SS   (hora local)
  ```
- **OPS-41** [L] Move to trash: one by one, following the freedesktop specification (the C++ delegates it to the library; on other disks it uses the disk's own trash, `.Trash/UID` or `.Trash-UID`). Beforehand `$XDG_DATA_HOME` is created if missing: on a freshly created account it failed. Returns the pair `original → ruta en la papelera` (needed for undo). Error: «No se pudo mover a la papelera «%1»: %2».
- **OPS-42** [C] Del: if «Preguntar antes de mover a la papelera» (Ask before moving to the trash) (`behavior/confirmTrash`, default no) is on, it asks «¿Mover %1 elemento(s) a la papelera?». Success: status «%1 elemento(s) movidos a la papelera». With errors it asks errors + «¿Eliminarlos definitivamente?» and, if yes, continues via OPS-31. Inside the trash or as administrator, Del deletes permanently.
- **OPS-43** [L] Restore: reads `Path=` (decoding %XX); creates missing parent folders; if the place is taken it uses a unique name; renames or, between disks, copies and deletes; then deletes the `.trashinfo`. Errors: «No se sabe de dónde vino «%1».», «No se pudo restaurar «%1»: %2».
- **OPS-44** [L] Empty: deletes all of `Trash/files` (hidden ones included) and each one's `.trashinfo`. From the trash bar it asks «¿Eliminar definitivamente todo lo que hay en la papelera?» (Yes/No); from the trash context menu and the sidebar one it **does not ask**.
- **OPS-45** [L] Permanently deleting items from the trash also deletes their `.trashinfo`.
- **OPS-46** [C] Expiry «Vaciar la papelera sola:» (Empty the trash automatically:) (`behavior/trashDays`, 0–3650, default 0): options «Nunca» (Never), «Lo que lleve más de %1 días» (Whatever is older than %1 days) with 7, 30, 60, 90 (and the value written by hand in the configuration, if it is another). Runs in the background 20 s after startup, every 6 h and when the setting changes; once per application, not per window.
- **OPS-47** [L] Expiry algorithm: for each `info/*.trashinfo` (hidden ones included), `límite = ahora − días`; if `DeletionDate` is missing, invalid or later than the limit, it is left; otherwise, `files/<nombre sin .trashinfo>` is deleted (tree, or the link without following it) and, only if it succeeded or no longer existed, the `.trashinfo`. Whatever has no `.trashinfo` never expires. It neither asks nor notifies.
- **Windows:** Recycle Bin: `IFileOperation` with `FOFX_RECYCLEONDELETE` (a *progress sink* gives the created item, for undo); list and restore with `FOLDERID_RecycleBinFolder`; empty with `SHEmptyRecycleBin`. Expiry with `PKEY_Recycle_DateDeleted`.

#### Clipboard and dragging

- **OPS-50** [L] Copy/cut publishes at the same time: `text/uri-list`; `x-special/gnome-copied-files` = `copy` or `cut` and, on the following lines, the encoded URIs (no trailing newline); `application/x-kde-cutselection` = `1` **only when cutting**; and plain text with the paths, one per line. `admin://` paths go as `admin:///…` URIs.
- **OPS-51** [L] Reading: «cortar» (cut) if the first line of the GNOME format is `cut`; if that format is not present, if the KDE one is `1`. Paths = the local or `admin://` URIs in the list. If there are none, the plain text is used: each trimmed line that is `file://…` or starts with `/`, **and that exists**.
- **OPS-52** [C] Paste: cut → move, otherwise → copy; into the current folder. When finished it selects what was created. If it was a cut, it clears the clipboard when launching the job. It does not act in the trash or in virtual places. «Pegar dentro» (Paste into) (a single folder selected) does the same inside it, but does not clear the clipboard.
- **OPS-53** [C] Status messages: «%1 elemento(s) copiados al portapapeles», «%1 elemento(s) cortados». Cut does not act in the trash. «Copiar ruta» (Copy path) (Ctrl+Shift+C) puts the paths, one per line, or the folder's if there is no selection; status «Ruta copiada». *(Lana)* Every text copied goes to the system's clipboard, and Ctrl+C, X and V work in the text boxes of dialogs and of the preview too.
- **OPS-54** [C] Dropping on a pane: Ctrl+Shift = link; Ctrl = copy; Shift = move; no keys = move if the **first** source is on the same device as the destination (`st_dev`), otherwise copy. Dropping onto a file is equivalent to its folder. In the trash: to the trash. In virtual places: nothing. If `admin://` is involved: copy, or move with Shift; never link or trash.
- **OPS-55** [C] Dropping on the sidebar: Recent → nothing; Starred → star; a colour → tag; Trash → trash; another place → copy with Ctrl or if it is another device, otherwise move. With `admin://` items, Starred, colours and Trash are not accepted.
- **Windows:** `CF_HDROP` + «Preferred DropEffect» (copy=5, move=2) and text; interoperable with Explorer. Same device = same volume. Equivalent keys (Ctrl+Shift = link).

#### Move to / Copy to

- **OPS-60** [C] «Mover a» (Move to) and «Copiar a» (Copy to) submenus, in order: «Otro panel: %1» (if there is another pane on another folder) and separator; up to 5 recent destinations and separator; «Carpeta personal», «Documentos», «Descargas», «Música», «Imágenes», «Vídeos», «Escritorio» (XDG folders different from home); separator and local bookmarks from `~/.config/gtk-3.0/bookmarks`; separator; «Elegir carpeta…» (Choose folder…). Duplicates, the current folder, folders that do not exist, and the selected ones or anything inside them do not appear.
- **OPS-61** [C] «Elegir carpeta…»: folder-only picker, title «Mover %1 elemento(s) a…»/«Copiar %1 elemento(s) a…», button «Mover aquí»/«Copiar aquí». Putting a folder inside itself warns «No se puede meter «%1» dentro de sí misma.». The last 8 destinations are saved, most recent first, in the key `transfer/recent`. Status: «Moviendo/Copiando %1 elemento(s) a CARPETA».

#### Administrator folders

- **OPS-70** [L] `admin:///ruta` paths: copy, move and delete use the GIO/GVFS engine with **the same rules** (conflicts, merge without asking, «mantener ambos» (keep both), not inside itself, permissions and dates, links as links). Other jobs give ««%1»: eso no se puede hacer en una carpeta de administrador.». If *Reemplazar* cannot delete the previous item, it logs the error and skips.
- **OPS-71** [L] No job that touches `admin://` can be undone. When any job finishes, panes showing an administrator folder are reloaded (there are no change notifications through GVFS).
- **Windows:** elevated helper process (UAC, `runas`) or `IFileOperation` with per-operation elevation.

#### Context menu on items

Complete order of the menu; «—» is a separator. Only what belongs to this area is detailed here.

- **OPS-80** [C] In the trash: «Restaurar», «Eliminar definitivamente», —, «Propiedades» (Alt+Enter). Trash background: only «Vaciar papelera».
- **OPS-81** [C] Outside the trash:

| # | Entry | Condition |
|---|---|---|
| 1 | Abrir · Abrir en pestaña nueva (Open · Open in new tab) | all are folders |
| 2 | Abrir en el otro panel (Open in the other pane) | a single folder |
| 3 | Abrir en el escritorio ▸ (Open on workspace) | folders, with Hyprland (`HYPRLAND_INSTANCE_SIGNATURE`) |
| 4 | Abrir terminal aquí (Open terminal here) | folders |
| 5 | Reproducir en Sonata (Play in Sonata) | folders, with `sonata` installed |
| 6 | Ver qué ocupa espacio (See what takes up space) | one folder, julss.disk installed, non-virtual place |
| 7 | Buscar duplicados… (Find duplicates…) | one non-remote folder |
| 8 | Abrir como administrador (Open as administrator) | one non-remote folder |
| 1′ | Abrir con APP (Open with APP; app icon; «Abrir» if there is no default) | no folders |
| 2′ | Abrir con ▸ (Open with) | no folders |
| 3′ | Abrir en el escritorio ▸ | no folders, Hyprland |
| 4′ | image submenu | all images (not SVG), with `magick`, not virtual |
| 9 | Acciones ▸ (Actions) | always (also with a mix of folders and files) |
| — | | |
| 10 | Cortar · Copiar (Cut · Copy) | always |
| 11 | Pegar dentro (Paste into) | a single folder; disabled with no files on the clipboard |
| 12 | Copiar ruta (Copy path) | always |
| 13 | Abrir la carpeta que lo contiene (Open containing folder) | one item in a virtual place |
| 14 | Destacar / Quitar de destacados (Star / Unstar) | depending on whether **all** are starred |
| 15 | Etiqueta ▸ (Tag) | always |
| — | | |
| 16 | Mover a ▸ · Copiar a ▸ (Move to · Copy to) | always |
| — | | |
| 17 | Renombrar… / Renombrar en lote… (Rename… / Batch rename…) (F2) | one / several |
| 18 | Mover a la papelera (Move to trash) (Del) · Eliminar definitivamente (Delete permanently) (Shift+Del) | always |
| — | | |
| 19 | Extraer aquí (Extract here) | not virtual, some archive (ARC-22) |
| 20 | Comprimir… (Compress…) | not virtual |
| 21 | Descifrar aquí (Decrypt here) | not virtual, `gpg` present, some encrypted (GPG-02) |
| 22 | Comprimir y cifrar… (Compress and encrypt…) | not virtual, `gpg` present |
| 23 | Crear enlace (Create link) | not virtual |
| 24 | Añadir a marcadores (Add to bookmarks) | a single folder |
| — | Git ▸ | not virtual, inside a repository |
| — | Propiedades (Properties) (Alt+Enter) | always |

- **OPS-82** [L] In an administrator folder: folders → «Abrir», «Abrir en pestaña nueva», «Abrir en el otro panel» (one); files → «Abrir una copia de solo lectura» (Open a read-only copy), «Vista previa» (Preview) (one, Space); —; «Cortar», «Copiar», «Pegar dentro» (one folder), «Copiar ruta»; —; «Copiar a ▸»; —; «Renombrar…» (one), «Eliminar definitivamente».
- **OPS-83** [C] Folder background, from this area: «Deshacer …» (Undo …) and «Rehacer …» (Redo …) (always, disabled when not applicable), —, «Nueva carpeta», «Nuevo archivo vacío», «Pegar» (Paste) (disabled with no files), —, «Abrir terminal aquí» (Shift+F4), «Copiar ruta de la carpeta», «Reproducir la carpeta en Sonata», «Ver qué ocupa espacio», «Buscar duplicados…» (not remote), «Comparar con el otro panel…» (CMP-01), «Abrir como administrador», Git, «Seleccionar todo» (Select all)…
- **OPS-84** [C] Shortcuts: Ctrl+C/X/V, Del, Shift+Del, F2, Ctrl+Z, Ctrl+Shift+Z and Ctrl+Y, Ctrl+Shift+N, Ctrl+Shift+C.
- **Windows:** equivalent own menu; the Hyprland, Sonata, julss.disk and `admin://` entries do not apply (or are replaced by opening elevated).

### Undo and redo (UND)

- **UND-01** [C] Two stacks per process, shared by all windows, in memory (they do not survive closing). Maximum 100 steps; the oldest is discarded.
- **UND-02** [C] Recorded: copy, move, link, trash, restore, rename (one or a whole batch as a single step) and create (folder or file). A record without items does not count. Recording clears the redo stack. **Not** recorded: delete, empty trash, compare/sync, compress, extract, encrypt or `admin://`.
- **UND-03** [C] Each step stores exact `antes → después` (before → after) pairs (create: `"" → ruta`, and whether it is a folder). What undo itself does is not recorded.
- **UND-04** [C] **Undo never deletes data permanently**: copies and created items go to the trash.

| Operation | Undo | Redo |
|---|---|---|
| Copy | copies → trash | copy to the exact paths |
| Move | move to the exact previous paths | move to the later ones |
| Link | remove each link, only if it is still a link | create it again |
| Trash | restore | to the trash again |
| Restore | to the trash | restore |
| Rename | one by one, to the previous name; if taken, error and continue | one by one, to the new one |
| Create | to the trash | create empty (if it already exists, error) |

- **UND-05** [C] Redo uses the paths that actually resulted from undo (in the trash the name may change). If only part of a job succeeded, the opposite step contains only that part; if nothing succeeded, the step is lost.
- **UND-06** [C] A conflict when undoing/redoing a move or copy asks just like OPS-23. Missing folders are created.
- **UND-07** [C] While one is running, undo and redo are disabled.
- **UND-08** [C] Move and rename update stars and tags, also those of what is **inside** a moved folder (prefix change `viejo/` → `nuevo/`); on undo, the other way round.
- **UND-09** [C] Menu texts: «Deshacer »/«Rehacer » + «copiar X», «mover X», «crear enlace a X», «mover a la papelera X», «restaurar X», «renombrar X», «crear X»; X = ««nombre»» or «N elementos». Name: the previous one (copy, move, trash, rename) or the later one (link, restore, create). With no steps: «Deshacer»/«Rehacer».
- **UND-10** [C] When finished, in the status bar: «Deshecho: »/«Rehecho: » + description and, with errors, « (con errores: PRIMER_ERROR)». Own errors: «Ya existe «%1».», «No se pudo renombrar «%1»: %2», «No se pudo quitar el enlace «%1»: %2», «No se pudo crear el enlace «%1»: %2», «No se pudo crear «%1».».

### Song snippet in the preview (CLP)

It is not the clipboard (that is OPS-50…55): it is the player for a piece of audio in the Space window.

- **CLP-01** [C] Optional feature at build time; without it there is no player or its setting. Only for `audio/*` types and with the setting «En la vista previa de una canción, escuchar 30 segundos de la mitad» (In a song's preview, listen to 30 seconds from the middle) (`behavior/previewAudio`, default yes). Starts on its own when the preview opens.
- **CLP-02** [C] Snippet of `S = 30` s: if the duration `D > S + 2`, `inicio = D/2 − S/2`; otherwise 0. `longitud = min(S, D − inicio)`, or S if D is unknown.
- **CLP-03** [C] The best audio track is used; the other tracks and the cover art are discarded without reading them. Seeking is exact: it goes to the previous packet and throws away the surplus samples. Output in stereo, 32-bit floating point, at the file's sample rate.
- **CLP-04** [C] Linear fade-in of 0.25 s and fade-out of `min(2 s, longitud/4)`.
- **CLP-05** [C] A thread decodes into a lock-free ring buffer of 2¹⁸ samples (~2.7 s at 48 kHz stereo). With less than 1/4 free it sleeps `clamp(500·capacidad/(2·frecuencia), 20, 1500)` ms (≈1.4 s): it wakes up about once per second so as to use almost no CPU. When finished, no thread or audio connection remains.
- **CLP-06** [C] The interface polls the state every 100 ms until it opens and every 250 ms afterwards; nothing more. It is considered finished when everything has been decoded and the buffer is empty.
- **CLP-07** [C] Closing or moving to another file **never waits**: it lowers the volume to 0 in the last block (~20 ms, no click) and closes in a separate thread (up to 12 waits of 8 ms). Why: on a slow network share the song may still be opening.
- **CLP-08** [C] Pause stops the output stream without closing it; it does nothing before opening or after finishing. Position = samples delivered/sample rate, capped at the length.
- **CLP-09** [C] Interface, hidden until it starts playing: 32×32 button (26 icon, no focus), 4 px bar (0–1000) and text «%1 · fragmento %2–%3» (position in the song, start and end, `m:ss`). Button tooltip: «Pausa (P)», «Seguir (P)», «Escuchar otra vez (P)»; player tooltip: «Fragmento de %1 a %2». Bottom hint: «P pausa  ·  ←/→ anterior y siguiente  ·  Intro abrir  ·  Espacio o Esc cerrar». P after finishing starts again. Enter cuts the sound and opens the application.
- **CLP-10** [C] If it fails (errors «No tiene audio», «Formato de audio desconocido» or FFmpeg's), the player hides without a message.
- **CLP-11** [L] Output via PipeWire: node `luna-preview`, description and application `Luna`, id and icon `luna`, category Playback, role Music, latency `1024/frecuencia`, automatic connection.
- **Windows:** WASAPI in shared mode (automatic resampling); decode with FFmpeg or Media Foundation.

### Archives (ARC)

#### Reading without extracting

- **ARC-01** [C] libarchive library with all formats and filters (zip, tar.*, 7z, rar, iso, cab, deb…), 64 KiB blocks. Everything is called off the UI thread.
- **ARC-02** [C] Listing returns per entry: path, size (−1 if not recorded), date (0 if not recorded), whether it is a folder, whether it is encrypted; and in total: entries, truncated, encrypted, error. Normalised path: UTF-8; remove leading `./` and `/` and trailing `/`, repeatedly; ignore empty ones and `.`. `..` are **not** removed: never use the internal path to write to disk.
- **ARC-03** [C] Entry cap: 100,000 by default, 50,000 in the preview, 5,000 for thumbnails; on reaching it, truncated is set.
- **ARC-04** [C] An error halfway keeps what was read without a message; there is only an error if no entry was read. If there are encrypted entries, encrypted is set.
- **ARC-05** [C] Extracting a member: looks for the **first** entry whose normalised path matches and writes it to the given path. Errors: «Está cifrado: hace falta la contraseña.», «No está en el comprimido.», or the library's; if reading fails it deletes the partial file.
- **ARC-06** [C] Reading a member into memory up to a maximum (8 MiB by default; it may go over by one 64 KiB block). Empty if it fails or is not there. Used by thumbnails and documents.
- **ARC-07** [L] Private folder: `~/.cache/luna/members/XXXXXX` (random, 0700). `~/.cache/luna` and `members` are also forced to 0700, because the cache may be shared with other tools. When creating it, sibling folders (not links) older than 1 day are deleted. It is not deleted at the end: the opened application is reading it.
- **ARC-08** [C] Name of the extracted file = last part of the internal path; if it is empty, `.` or `..`, «archivo».
- **Windows:** ARC-07 → `%LOCALAPPDATA%\luna\members\…` with a user-only ACL. In ARC-08 also sanitise `\`, `:` and reserved names.

#### Tree in the preview

- **ARC-10** [C] Name/size/date tree; folders that the archive does not list are created from the paths. Folder size = sum of what it contains. Encrypted ones with `  🔒` after the name. Sorted by name ascending; if there is a single root item, it is expanded.
- **ARC-11** [C] Footer: «1 archivo»/«%1 archivos», «1 carpeta»/«%1 carpetas», «%1 sin comprimir», «solo los primeros %1» (truncated), «🔒 con contraseña», joined with `  ·  `; below, «Doble clic abre un archivo sin extraer el resto». Without entries: «Comprimido cifrado: hace falta la contraseña para ver su contenido» or «No se puede leer el contenido.» plus the error.
- **ARC-12** [C] Double click on a file: «Extrayendo «%1»…» → extracts it to a private folder and opens it with its application: «Abierto «%1» (copia temporal)». Errors: «No se pudo extraer: %1» (without folder: «no hay sitio para la copia temporal»).

#### Compress and extract

- **ARC-20** [C] «Comprimir…» (Compress…): asks «Formato de «%1»:» among `.zip` (default), `.tar.gz`, `.tar.xz`, `.tar.zst`, `.7z`. Base name: with one item, its name without the last extension; with several, the current folder's; if it ends up empty, «archivo». Output with a unique name in the current folder.
- **ARC-21** [C] Commands, with the current folder as the working directory and only names (not paths): `.7z` → `7z a SALIDA -- nombres…`; the rest → `bsdtar -a -cf SALIDA -- nombres…`. Status «Comprimiendo…» → «Creado «%1»» (and it is selected) or «Error al comprimir».
- **ARC-22** [C] «Extraer aquí» (Extract here) appears if the type by extension of some selected item contains `zip`, `tar`, `compressed`, `7z` or `rar`. Each one goes to its **own folder** with a unique name: the file's name without the first match of `.tar.gz .tar.xz .tar.zst .tar.bz2 .tgz .zip .7z .rar .tar` (case-insensitive); it is never scattered into the current folder.
- **ARC-23** [C] Commands: `.7z` and `.rar` → `7z x -oCARPETA ARCHIVO`; rest → `bsdtar -xf ARCHIVO -C CARPETA`. Status «Extrayendo…» → «Extraído en «%1»» or «Error al extraer»; the folder is left selected in both cases. It does not ask for passwords, shows no progress, cannot be cancelled and is not undone. Closing the pane cuts the process (PROC-01).
- **Windows:** use linked libarchive instead of external programs (or the system `tar.exe`, which is bsdtar) and 7-Zip if present. Block absolute internal paths, paths with `..` or with a drive.

### Encryption with GnuPG (GPG)

- **GPG-01** [C] Requires the `gpg` program; without it there are no menu entries. All calls carry `LC_ALL=C` (its messages are parsed) and inherit the rest of the environment (`GNUPGHOME`).
- **GPG-02** [C] «Cifrado» (Encrypted) = regular file with extension `.gpg`, `.pgp` or `.asc` (case-insensitive).
- **GPG-03** [C] **The password never goes in arguments, files or logs**: an anonymous pipe that the child receives as descriptor 3 (`--passphrase-fd 3`), written in UTF-8 with a trailing newline right after starting. The test checks that it does not appear in `/proc/*/cmdline`.

#### Encrypt

- **GPG-10** [C] A single file → `nombre.ext.gpg`. A folder or several items → `.tar.gpg`: `tar` through a direct pipe to `gpg`, **without writing anything in plaintext to disk**.
  - Base: `gpg --batch --yes --output SALIDA`
  - Password: `--pinentry-mode loopback --passphrase-fd 3 --symmetric --cipher-algo AES256`
  - Keys: `--trust-model always --encrypt --recipient HUELLA…` and, if signing, `--sign --local-user HUELLA`. It always trusts because the dialog already flags unverified keys.
  - One file: `-- RUTA`. Several: in the first one's folder, `tar -cf - -- nombres…` → input of `gpg`.
- **GPG-11** [C] Success = `gpg` with code 0 and, if present, `tar` too (it is waited for 5 s). If it fails, the output is deleted. Messages: «Cifrado en «%1»», «No se pudo cifrar: %1».
- **GPG-12** [C] «Comprimir y cifrar» (Compress and encrypt) dialog (560×520): «Cifrar «%1»» or «Cifrar %1 elementos»; «Guardar como:» with the proposed name (several items: `archivo.tar.gpg`); option «Con una contraseña» (With a password) (default): «Contraseña:», «Repítela:», «Mostrar», note «Cifrado AES-256. Quien tenga la contraseña podrá abrirlo (también con Kleopatra o gpg).»; option «Para estas personas (con sus claves públicas)» (For these people (with their public keys)): list with checkboxes, «Firmar con mi clave:» + drop-down, «Importar clave…», «Crear mi par de claves…». Button «Cifrar». The part of the option not chosen is disabled.
- **GPG-13** [C] Key list: `UID  (8 últimos del ID)` + «  · tú» (own) or «  · sin verificar». Valid own keys appear checked. Invalid ones, disabled. On reload the checked ones are kept. Empty: «Aún no hay claves: crea la tuya o importa la de quien vaya a abrirlo.». They load when that option is chosen for the first time. Without private keys, signing is disabled.
- **GPG-14** [C] Validation: name empty or with «/» → does not proceed; passwords empty or different → «Las contraseñas no coinciden o están vacías.»; no person → «Marca al menos una persona.». The output uses a unique name: it never overwrites.

#### Decrypt

- **GPG-20** [C] Does it need a password? `gpg --batch --pinentry-mode cancel --list-packets -- ARCHIVO` (max. 10 s): yes, if the output contains `symkey enc packet` and not `pubkey enc packet`. Then «Contraseña de «%1»:» is asked; cancel or empty → nothing. With a key, the agent's pinentry asks for it.
- **GPG-21** [C] `gpg --batch --yes [--pinentry-mode loopback --passphrase-fd 3]` +
  - name without the encryption extension ending in `.tar .tar.gz .tgz .tar.xz .txz .tar.zst .tar.bz2 .tbz2`: new folder with a unique name (without that extension) and `--decrypt -- ARCHIVO` → pipe → `bsdtar -xf - -C CARPETA`;
  - rest: `--output SALIDA --decrypt -- ARCHIVO`, SALIDA = unique name from the name without extension.
- **GPG-22** [C] **Un-nest**: if the created folder contains only one real folder with its same name, it is moved up a level (not `fotos/fotos`), like Kleopatra, going through `NOMBRE.luna-PID`.
- **GPG-23** [C] If it fails, what was created (file or folder) is deleted and «No se pudo descifrar: %1». `bsdtar` is waited for up to 30 s. If `gpg` went well and `bsdtar` failed, its last lines are shown.
- **GPG-24** [C] Success: «Descifrado en «%1»» plus, if there is a signature, `  ·  ` and «Firma válida de %1», «⚠ ¡La firma NO es válida: el archivo se ha modificado!» or «Firmado con una clave que no tienes» (see doubts: the last two are never actually seen today).
- **GPG-25** [C] Translation of `gpg` errors, in this order: `Bad session key`, `Bad passphrase` or `bad passphrase` → «La contraseña no es correcta.»; `No secret key` → «No tienes la clave privada con la que se cifró.»; `Operation cancelled` or `cancelled by user` → «Cancelado.»; `no valid OpenPGP data` → «No es un archivo cifrado con GPG.»; otherwise, the last 3 non-empty lines without `gpg: `.
- **GPG-26** [C] It is reached via «Descifrar aquí» (Decrypt here) (each selected encrypted item, one after another) or by opening an encrypted file **that has no default application**. The result goes to the same folder and is left selected; failure in a «Descifrar» notice and in the status bar.

#### Keys

- **GPG-30** [C] List: `gpg --batch --with-colons --list-secret-keys` and `--list-keys` (10 s max. each). Own = first `fpr` (field 10) after each `sec`. From each `pub`: validity field 2, ID field 5, capabilities field 12; first `fpr` and first `uid` (field 10, `\x3a` → `:`). Valid = the validity does not start with `r i d e o` and the capabilities have an uppercase `E`. Verified = validity `f` or `u`.
- **GPG-31** [C] Create: `gpg --batch --pinentry-mode loopback --passphrase-fd 3 --quick-generate-key "Nombre <correo>" default default 3y` (without email, only the name). Dialog «Crear mi par de claves» (Create my key pair): Name (default `$USER`), Email, Password, Repeat it; button «Crear»; name required, passwords equal and non-empty. Messages «Creado el par de claves de %1», «No se pudo crear la clave: %1».
- **GPG-32** [C] Import: picker «Importar clave pública» (Import public key), filter `*.asc *.gpg *.pgp *.key` or everything; `gpg --batch --import -- ARCHIVO`; «Claves importadas: %1» (number after `imported: `), «No se pudo importar: %1».
- **Windows:** Gpg4win ships `gpg.exe` and Kleopatra. There is no descriptor 3: pass the password through standard input (`--passphrase-fd 0`) and the data as a file, or use an inherited pipe with `--passphrase-fd HANDLE`; with `.tar.gpg` the input is taken, so the second is needed. The system `tar.exe` to (un)pack.

### Gallery (GAL)

All of it *(Lana)*.

- **GAL-01** A seventh view, «Galería» (Gallery; `view/mode` 6, Ctrl+7), of the photos and videos of the folder, for each panel like the others. Filter, selection, menus, dragging and renaming work as in any view.
- **GAL-02** Only images and videos. A bar over them says how many there are and how many files of other kinds are not shown.
- **GAL-03** «Incluir subcarpetas» (Include subfolders; `gallery/subfolders`, on): also those of the folders below, found on a thread. Links to folders are not followed, hidden folders only when hidden files are shown, `/proc` and the like never; 50 000 at most, and it says so. Not in virtual places, root's folders or a server. Folders that could not be read are counted in the bar. The nearest 500 folders are watched for changes.
- **GAL-04** By month, the newest first, by the date the photo says (`DateTimeOriginal`, else `DateTime`; of a video, the container's `creation_time`, by ffprobe). One that says none goes by the date of the file and has a «?» in its corner, which the tooltip explains. The photos wait up to 1.5 s for their dates, so as not to jump about.
- **GAL-05** Rows as wide as the view and of one height each, with nothing cropped; the last row of a month is not stretched. The shape comes from the header, or from the thumbnail where that is not enough (HEIC, a phone's video on its side).
- **GAL-06** Ctrl++ and Ctrl+- change the height of the rows: 110, 160, 220, 300, 420 (`gallery/rowHeight`, 2). Where the usual thumbnail of 256 pixels would be blurred, one of 512, kept in the shared cache's `x-large`.
- **GAL-07** ← → walk the photos; ↑ ↓ go to the one of the next row nearest across, also from month to month; RePág and AvPág, a window's height.
- **GAL-08** A video has a ▶ in its corner. What has no thumbnail shows an icon and its name.
- **GAL-10** Intro or a double click on a photo shows it on the whole screen, in Lana's own window; on a video, it opens with its application. «Abrir» in the menu opens the photo with its application.
- **GAL-11** There: ← → the previous and the next, Space the slideshow, I the details, Intro the application of the photo, Esc or F11 back; zoom, moving and turning as in PRV-62 to 66. No key reaches the folder under it.
- **GAL-12** Over the photo, while the mouse moves and 2.5 s after: its place («3 / 120»), its name and the buttons. Then only the photo, with no pointer.
- **GAL-13** Slideshow: `gallery/slideSeconds` (4) for each, counted once it is on screen; after the last, the first.
- **GAL-14** Details (`gallery/details` remembers it): PRO-20 to 24. «Abrir en el mapa» opens openstreetmap.org in the browser; until it is pressed nothing goes to the network. Nothing in the gallery changes a photo.

### Disk usage (USE)

All of it *(Lana)*.

- **USE-01** «Qué ocupa espacio…» (Disk Usage…) in the menu of one folder and of the folder shown, not in the trash: a window that measures on a thread, with files and bytes so far; closing it stops the walk. Hidden files count, links are not followed, a file with several names counts once. It stays on the disk it started on, as `du -x` (another btrfs subvolume is another disk): such folders, and the ones that cannot be read, are counted and said in yellow.
- **USE-02** What is taken on the disk (`st_blocks`, as `du`), or with a switch what the files say they have. Of each folder the 100 biggest files keep their name; the rest are «N archivos más pequeños».
- **USE-03** A squarified treemap: the area is the size; folders are drawn inside folders while there is room (at most 8 deep); what would be under 90 square points goes together.
- **USE-04** Three colours, the same in every theme because they can be told apart in any pair by colour-blind eyes: photos, video and music; archives and disk images; documents. The rest is neutral. A legend says so, and a list beside the map has the same items with names and sizes.
- **USE-05** A click chooses; a double click enters a folder, or measures the other disk; the path above goes back. Pointing says path, size, share of the folder shown and number of files.
- **USE-06** «Mostrar en el panel» goes to the chosen item; «Mover a la papelera» trashes a file or folder in one step that can be undone, and takes it off the sums. It says that the space is freed when the trash is emptied. After an undo it has to be measured again.

### Checksums and signatures (SUM)

All of it *(Lana)*; Luna 1.5.1 has none.

- **SUM-01** «Calcular SHA-256…» (Calculate SHA-256…) in the menu of one or more files (no folders, not in the trash): a window «Sumas de comprobación» with the checksum of each, read on a thread 1 MiB at a time, with a bar of bytes; closing it stops the reading. Only regular files are read (links are followed).
- **SUM-02** SHA-256 (at first), SHA-512, SHA-1, MD5 and BLAKE2b-512, by a radio button. With SHA-1 and MD5 a yellow line says that they only guard against accidents.
- **SUM-03** A field for the checksum it should have: alone, `sha256:…`, or a line of a list, in either case. Its length chooses the algorithm (128 digits are BLAKE2b only if that is chosen). «Coincide: es la de «X».» in green, «NO coincide.» in red, «Eso no es una suma entera.» in yellow.
- **SUM-04** A list of checksums is known by its name: `x.sha256`, `x.sha256sum`, `SHA256SUMS`, `sha256sum.txt` and the same for the others, `CHECKSUMS`. Its lines: `hex  name`, `hex *name`, `SHA256 (name) = hex`, `\\` escapes, or the checksum alone; empty ones and `#` are passed over; a PGP clear signature around it is left out (and not checked). Lines not understood are counted and said. At most 16 MB.
- **SUM-05** «Comprobar las sumas» on a list: each file with «Coincide», «NO coincide» (with both values), «No está», «No se pudo leer», and a summary, green only if every line is right. Names are looked for inside the list's folder; an absolute one or one with `..` is not read, and it says so. A checksum alone is that of the file the list is named after.
- **SUM-06** One file against a list: the line with its name, wherever the two are. If the list speaks of only one file, by another name, it is checked and the other name is said; if of several, none of them this one, it says so.
- **SUM-07** «Copiar» (one: the value; several: the list) and «Guardar en un archivo»: beside the files, `x.sha256` or `SHA256SUMS`, as `sha256sum` writes it, never over another file.
- **SUM-08** «Comprobar la firma» on a `.sig`, `.asc` or `.sign` whose file is beside it, with a gpg: `gpg --batch --no-auto-key-retrieve --status-fd 2 --verify -- SIGNATURE FILE`. Green only if the signature is good **and** the key's validity is full or ultimate; if the user has not verified the key, yellow, with its fingerprint; expired, yellow; revoked, false or no signature, red; a key not in the keyring, yellow. Of several signatures the worst one counts.
- **SUM-09** A list or a signature dragged alone from a Lana window onto a file of the same window checks that file; nothing is moved or copied. On a folder it is moved, as any other file (DND-05). Dragged from another program it goes into the folder: what is dragged is not known until it is let go.

### Syncthing *(Lana)*

- **SYN-01** Its address, key and folders are read from its own `config.xml` (`$STHOMEDIR`, `$STCONFDIR`, `~/.local/state/syncthing`, `~/.config/syncthing`; `Syncthing` in the local data folder on macOS and Windows). Lana never writes there.
- **SYN-02** Only the Syncthing of this computer is spoken to: a loopback address, or the loopback one when it listens on all; never another host, a proxy or a redirection. The key is in no message. With HTTPS on, only the one whose certificate is the `https-cert.pem` beside its settings is told the key.
- **SYN-03** A folder is: in sync, syncing, waiting (something is missing and nothing brings it), paused or with errors. Lana only reads: it never pauses, scans or changes anything.
- **SYN-04** `NAME.sync-conflict-DATE-TIME-DEVICE.EXT` is a conflict copy of `NAME.EXT`. They are looked for in each folder, without following links nor going into `.stversions`, after Syncthing says something changed: at most every 10 s, and at most a twentieth of the time.
- **SYN-06** On a thread of its own, held by Syncthing's events; with none answering, looked for again every 15 s, with no state but with the conflicts. `syncthing/marks` (on by default) turns all of it off.
- **SYN-10** A mark at the lower left of the icon of each synced folder; conflicts go before the state. The conflict copies have it too.
- **SYN-11** Inside a synced folder the status bar says «Syncthing: al día, 1 conflicto».
- **SYN-12** «Conflictos (N)» in the sidebar while there are any (`conflicts:///`): each copy and the current version of the file.
- **SYN-13** On a copy, «Quedarse con esta versión» (the current one goes to the trash and the copy takes its name: two steps of undo) and, on one or more, «Quedarse con la actual» (the copies go to the trash; off when there is no current one).

### Paperless-ngx *(Lana)*

- **PLX-01** «Paperless-ngx…» in «Conectar con un servidor» (or going to `paperless:///`): address and API token. With no scheme, `https://`; no user nor question in it. Over plain `http://` to another computer a yellow line says that the token can be read. The token is tried first; then the address goes to `paperless/address` and the token to the system's keyring (org.freedesktop.secrets), never to a file. With no keyring it lasts until Lana closes, and Lana says so.
- **PLX-02** Places: `paperless:///`, `/inbox`, `/all`, `/tags`, `/correspondents`, `/document_types`, each of these `/N`, and `/search/TEXT`. «Up» follows them; from the top, the home folder. «Paperless» under «Red» once connected.
- **PLX-03** Listed on a thread, 250 at a time and 5000 at most, by the server's own numbers of page. The Type column has the document's type, and the date is the document's.
- **PLX-04** Icons are the pictures the server has, asked for as they come in sight, one at a time.
- **PLX-05** A document is brought when it is needed, to `~/.cache/lana/paperless` (only its owner may enter): the archived PDF where there is one, named by its title made safe as a file name. It is read-only, brought again when it changes in the server, and taken away after a week without use.
- **PLX-06** Opening, copying, sending with Taildrop and its properties wait for the documents; up to 5 selected are brought ahead, so that they can be dragged to other programs. To a folder they are always copied, never moved, and the copy can be written.
- **PLX-07** Files let go or pasted there are sent, after asking; on a tag, with that tag. Lana waits until Paperless has read them and tells what it did not accept.
- **PLX-08** Certificates are always checked, against the system's list. No redirection is followed: the token goes to no other address, and is in no message.
- **PLX-09** Nothing is deleted, renamed or changed in the server: its menus have only what can be done.
- **PLX-10** A field over the view searches with Paperless's own search.

### Share this folder *(Lana)*

- **SHR-01** «Compartir esta carpeta…» in the menu of one folder and in that of the empty part of the view; not in the trash, in virtual places, nor as administrator. One folder at a time: sharing another ends the first, and the window says so.
- **SHR-02** The networks of this computer to choose from (IPv4), without its own, containers' nor virtual machines'. Only Tailscale's is chosen beforehand; with none, nothing is. On any other, a yellow line says that it is not encrypted, and which port a firewall has to let through.
- **SHR-03** The server listens on that one address, never on all; port 53318, or a free one if it is taken. On Tailscale's, only clients of 100.64.0.0/10 are answered.
- **SHR-04** The link has a secret of 128 random bits, new each time and never written anywhere. Without it, or for what is not there, the same empty 404.
- **SHR-05** Only GET and HEAD. Each name of the path is opened from the folder before it, never through a link, from the shared folder kept open: nothing outside it can be reached. Only folders and regular files.
- **SHR-06** Hidden files and links are not listed nor given.
- **SHR-07** Pictures, sound, video and plain text are shown by the browser; the rest, also web pages, are only saved. Parts of a file (`Range`) can be asked for, with an `ETag` so that a download only goes on with the same file. No page runs anything (CSP). At most 5000 rows in a page, which says how many more there are; one folder read at a time. At most 32 connections, 12 from one address, 16 KB of headers and some 10 s to send them; when they are full, those that have not shown the link give way.
- **SHR-08** The window has the QR code of the link, always dark on white, and what has been taken: how many, the last and by which address. Closed, the folder goes on being shared and a button in the status bar opens it again. «Dejar de compartir» or closing Lana cuts also what is under way.

### Taildrive (TDV) *(Lana)*

- **TDV-01** Its places are `taildrive:///device/share/…`, reached by asking Tailscale's own WebDAV server on this computer (`100.100.100.100:8080`), never through GVFS nor a proxy. What this device may do is read from `tailscale status` (`drive:access`, `drive:share`) when Lana starts and each minute.
- **TDV-02** «Taildrive» under «Red» in the sidebar, only with `drive:access`, and not in the file chooser. The address can also be typed or given to the program. With nobody sharing, the empty list says so.
- **TDV-03** The devices that share something, then their shares, then folders. Listings are asked on a thread; a name in them that is not one name (`..`, one with `/`) is left out. A failure is told in words, with «Volver a intentarlo».
- **TDV-04** Devices and shares are only looked at and copied: nothing is made beside them, and they are not renamed, moved or deleted.
- **TDV-05** A file goes up under a name of its own (`.lana-….part`), its size is asked of the server, and only then it gets its name, never another's place. A move takes the original away after that. Links and what is not a regular file do not go, and it is said.
- **TDV-06** A file comes down the same way: whole or not at all, with its date. Dates and permissions are not kept going up: WebDAV has none to give.
- **TDV-07** Cancelling stops in the middle of a file; one that sends nothing for 60 s is given up.
- **TDV-08** Files open and are previewed (Space) as read-only copies, as an administrator's; over 200 MB Space does not bring it. No trash: deleting always asks. No undo. Between Taildrive and an administrator's folder nothing is copied directly. The search is by name.
- **TDV-10** «Compartir con Taildrive…» in the menu of a folder of the disk, with `drive:share`: says who will be able to do what and for how long, and proposes a name Tailscale takes (lower-case letters without accents, digits, `_`, spaces, parentheses) that no other share has. Read back from `tailscale drive list`.
- **TDV-11** Never the home folder, what contains it, or where keys and passwords are (`.ssh`, `.gnupg`, `.config`, `.mozilla`, keyrings, `.password-store`), also when a link leads there.
- **TDV-12** The same row of a folder already shared opens the window that stops it; Intro does not.
- **TDV-13** A shared folder has a mark at the lower right of its icon.

### LocalSend (LSD) *(Lana)*

- **LSD-01** «Enviar con LocalSend…» in the menu of files and folders, several at once; not in the trash nor as administrator. Of a folder, all its files with their paths; links inside it are left out, and so are empty folders. At most 10,000 files, and when receiving 1000 folders.
- **LSD-02** Its window looks for devices while it is open: the 253 addresses beside this computer's on cable and Wi-Fi are asked (`/info`; never beside a public address), and what others announce by multicast is listened to. No TCP port is opened for sending, and nothing is announced unless receiving is on. A device is one row, known by its certificate.
- **LSD-03** Searched for by name, model or address; ↑ ↓ choose, Intro sends, Esc closes. The device chosen stays chosen when others come to the list; if it goes, none is.
- **LSD-04** «Buscar esta dirección» calls a name or address that was typed (Tailscale's too), with its port if it is another. What is found is chosen, not sent to. If not: no such name, nobody answers, or not an encrypted LocalSend.
- **LSD-05** Always encrypted. The certificate of who answers is compared with the one found before anything is told; if it is another, nothing is sent.
- **LSD-06** The other side is told names, sizes and dates, and only what it accepts is sent. A file that has changed size since is left out and named.
- **LSD-07** If it asks for a PIN, so does the window.
- **LSD-08** With the window closed it goes on, and a button of the status bar opens it. «Detener» stops it and tells the other side.
- **LSD-10** Receiving is off until it is turned on in the settings; then on port 53317, TCP and UDP, for as long as a window of Lana's is open. Only addresses of private networks and Tailscale's are answered.
- **LSD-11** Each time it is asked, in a corner of the window: who (name, model, address), which files, how much, and whether it fits. It takes no keys and its buttons wait 0.7 s, so that nobody says yes by accident. After 5 minutes it is a no. Also a notification of the desktop.
- **LSD-12** All goes into Downloads/LocalSend. No name leaves that folder; characters that turn writing around are taken out. Nothing is written over: a file or a folder already there gives the new one another name.
- **LSD-13** One transfer at a time. An address that was told no, or that asks and leaves more than once, waits before it can ask again: 10 s, 30, 90… up to an hour.
- **LSD-14** A file is written under another name until it is whole: not a byte more nor less than was said, and with its SHA-256 if it was told. What is cut leaves nothing half done; what came whole stays.
- **LSD-15** While it receives, Lana is announced on cable and Wi-Fi (three times, when it starts and when the window for sending opens) and answers to those that announce themselves. Nobody is listed or called without showing the certificate they claim.
- **LSD-16** The certificate is made once and kept in `~/.local/share/lana/localsend.identity`, only for its owner. The name others see is the computer's, or the one in the settings.

### Batch rename (REN)

- **REN-01** [C] F2 with several selected. Dialog 720×560, title «Renombrar %1 elementos». At the top «Cambiar:» with four modes: «Buscar y reemplazar» (Find and replace), «Plantilla y numeración» (Template and numbering), «Añadir texto» (Add text), «Mayúsculas y minúsculas» (Upper and lower case). Checkbox «No tocar la extensión» (Do not touch the extension) (checked). Preview «Nombre actual» / «Nombre nuevo». Buttons «Renombrar» (default) and Cancel. Initial focus on «Buscar:».
- **REN-02** [C] Splitting the extension (if the checkbox is checked): double endings `.tar.gz .tar.xz .tar.bz2 .tar.zst .tar.lz4` (case-insensitive) whole; otherwise, from the last dot; with no dot, or only a leading dot → no extension. The rule is applied to the base and the extension is glued back intact. Without the checkbox it applies to the whole name.
- **REN-03** [C] *Find and replace*: fields «Buscar:» and «Reemplazar por:», checkboxes «Expresión regular (\1… en el reemplazo)» and «Distinguir mayúsculas» (unchecked). Replaces all occurrences. Empty search or invalid expression → no changes; an invalid one makes the field border red, with the error in the tooltip.
- **REN-04** [C] *Template*: default «Foto {n}». `{nombre}` (current base), `{n}` (zero-padded number) and `{fecha}` (modification, `AAAA-MM-DD`) are substituted in order. «Empezar en:» 0–999999 (1); «Cifras:» 0–9, 0 = «Los necesarios» (As many as needed) = digits of the last number. «Numerar por:» «Nombre» (natural order: numbers by their value, case-insensitive, according to the locale) or «Fecha de modificación» (oldest first); this order also governs the preview list in all modes. The number follows that order. E.g.: `x.tar.gz`, start 9, 3 digits, «Viaje {n}» → `Viaje 009.tar.gz`.
- **REN-05** [C] *Add text*: «Al principio:» + base + «Al final:».
- **REN-06** [C] *Case*: «todo en minúsculas», «TODO EN MAYÚSCULAS», «Cada Palabra Con Mayúscula» (lowercase, and uppercase for the first letter after anything that is not a letter, number or `'`), «Como una frase» (only the first letter).
- **REN-07** [C] Problems, in this order: «El nombre queda vacío.», «El nombre no puede contener «/».», «Ese nombre no se puede usar.» (`.` and `..`), «Dos elementos acabarían con el mismo nombre.», «Ya existe «%1».» (taken by something that is not in the batch).
- **REN-08** [C] Live preview: changes without a problem → accent colour and bold; with a problem → red with the reason in the tooltip; unchanged → dimmed. «Renombrar» is only enabled with some change and no problem; if there are problems, tooltip «Hay nombres que no se pueden usar (en rojo)».
- **REN-09** [C] Execution in two phases, so that swaps (a→b, b→a) work: 1) each item that changes → `.luna-renombrando-HEX-i` in its folder; 2) each temporary → final name; if it is taken or fails, it goes back to the original. Unchanged ones are skipped.
- **REN-10** [C] When finished: a single undo step with what was renamed; they are left selected; failures in «No se pudieron renombrar:» + names, one per line.
- **Windows:** in addition to REN-07, disallowed characters and names; compare names case-insensitively but allow changing only the case (the temporary phase solves it).

### Find duplicates (DUP)

- **DUP-01** [C] Walks the folder and subfolders: readable regular files, without symbolic links. Without «incluir ocultos» (include hidden) hidden files and everything under a hidden folder are skipped. Never 0-byte files: minimum `max(1, mínimo)`.
- **DUP-02** [C] Algorithm: group by size → in each group of 2 or more, hash of the first 64 KiB → if the file is larger than 64 KiB, full hash of those that still match. BLAKE2b-256, 1 MiB reads. Only this way are the real candidates read in full.
- **DUP-03** [C] Within the group: oldest first (modification date, then path). Groups: first the one that frees the most space, `tamaño·(copias−1)`.
- **DUP-04** [C] Non-modal dialog 820×600, title «Duplicados en «%1»»; starts on its own. Options: «Incluir archivos ocultos» (no), «a partir de N KB» (0–1048576, default 1, ×1024 bytes), «Buscar de nuevo» (changing options does not relaunch). Status: «Buscando…», «Buscando… %1 archivos vistos» (every 500 candidates), «No hay archivos repetidos.» or «%1 grupos de archivos iguales; quitando las copias se liberarían %2.».
- **DUP-05** [C] Expanded tree with columns «Archivo» (relative path; full one in the tooltip) and «Modificado»; group header in bold «%1 copias · %2 cada una», without a checkbox. When finished, all **except the oldest** are checked. Double click: go to its folder with it selected.
- **DUP-06** [C] Buttons: «Marcar todos menos el más antiguo», «No marcar ninguno», «Mover %1 a la papelera (%2)» (without marks: «Mover a la papelera», disabled), «Cerrar». **It is disabled if some group has all its copies checked**, with tooltip «Deja al menos una copia de cada grupo sin marcar».
- **DUP-07** [C] Goes to the trash in a single undoable step, without confirmation. Afterwards those that left and groups with fewer than 2 are removed from the list; status «%1 archivo(s) movidos a la papelera» or the errors.
- **DUP-08** [C] Closing or relaunching cancels the previous search and discards its results.

### Compare two folders (CMP)

- **CMP-01** [C] «Comparar con el otro panel…» (Compare with the other pane…): in split view, different folders, none virtual, administrator or trash. A = current pane, B = the other. Non-modal dialog 900×620, «Comparar «%1» con «%2»»; if they have the same name, B is shown with its full path.
- **CMP-02** [C] Walks both at once, in natural name order (names must match exactly). Folder on both sides (neither a link) → it is entered and generates no item; folder on only one side → **a single item**, without its content.
- **CMP-03** [C] State of each item, with a **2 s tolerance** because FAT and some copies round the date:
  1. only on one → *only in A/B*; 2. folder vs file → *different*; 3. same size and |Δ| ≤ 2 s → *equal*; 4. `fechaA > fechaB + 2` → *newer in A*; 5. the reverse → *newer in B*; 6. rest (same date, different size) → *different*. Content is not compared.
- **CMP-04** [C] Table «Archivo» (folders with a trailing `/`), A, B (`FECHA · TAMAÑO`, or «—»), «Diferencia»: «Solo en «%1»» (green), «Más nuevo en «%1»» (yellow), «Distintos, misma fecha» (red, without checkbox, tooltip «Tienen la misma fecha y distinto tamaño: decide tú cuál vale.»), «Iguales» (dimmed, without checkbox). Copyable items appear checked.
- **CMP-05** [C] Options: «Incluir archivos ocultos» (no; relaunches), «Mostrar también los iguales» (no; only repaints), «Comparar de nuevo». Status: «Comparando…», «Las dos carpetas están vacías.», «Las dos carpetas tienen lo mismo (%1 archivos).» or «Faltan en «B»: n · faltan en «A»: n · más nuevos en «A»: n · en «B»: n · distintos: n».
- **CMP-06** [C] Buttons: «← Copiar a «A»», «Copiar a «B» →», «Sincronizar los dos» (main), «Cerrar»; enabled only if something is checked in that direction and nothing is being copied. Note: «Se copia lo marcado que falta en un lado o es más nuevo en el otro; lo más viejo se reemplaza. Nada se borra.»
- **CMP-07** [C] Copies to exact paths, replacing without asking, creating missing folders; one job per direction. It never copies *different* or *equal*. Cannot be undone. When all finish it compares again. When the dialog closes, both panes are refreshed.

### Custom actions (ACT)

- **ACT-01** [C] **Executable** programs from `$XDG_CONFIG_HOME/luna/acciones` (not subfolders), sorted by visible name according to the locale; re-read each time the menu opens. There is no cache.
- **ACT-02** [C] If the folder does not exist it is created with `ejemplo.sh`, **not executable** (it does not appear in the menu):
  ```
  #!/bin/sh
  # Nombre: Convertir a MP3
  # Tipos: audio/*; video/*
  # Terminal: sí
  #
  # Las acciones de Luna son programas de esta carpeta. Reciben los archivos
  # seleccionados como argumentos y se ejecutan en la carpeta que los contiene.
  # Haz este archivo ejecutable (chmod +x) para que salga en el menú.
  for f in "$@"; do
    ffmpeg -n -i "$f" -q:a 2 "${f%.*}.mp3"
  done
  ```
- **ACT-03** [C] Header: the first 30 lines of the first 4096 bytes that match `^#\s*(\w+)\s*:\s*(.*?)\s*$`; case-insensitive keys: `Nombre`/`Name`; `Tipos`/`Types` (separated by `;`, `,` or spaces); `Terminal` (`sí si yes true 1` = yes). Without a name: the file's name without its last extension.
- **ACT-04** [C] It is shown if **all** the selected items match some type. Without types: any file, but not folders. `carpeta`, `carpetas`, `folder` or `inode/directory` = folders; `*` = everything, folders included; the rest, wildcards on the full MIME type (`*` does not cross `/`), files only.
- **ACT-05** [C] «Acciones» (Actions) submenu: the matching ones (or «Ninguna para esto» (None for this), disabled), separator, «Abrir la carpeta de acciones» (Open the actions folder).
- **ACT-06** [C] Execution: the program directly, with the paths as arguments and the current folder as the working directory (in virtual places, the first selected item's). It keeps running even if the pane closes.
- **ACT-07** [C] With terminal: `ORDEN_DE_TERMINAL SCRIPT rutas…` (setting `terminal/command`, default `xdg-terminal-exec`, split with quotes like a shell). Error: «No se pudo abrir el terminal para «%1»».
- **ACT-08** [C] It only reports if it fails, in the status bar: ««%1» falló: %2» with the last line of the error output or «código N»; if it does not start, «No se pudo ejecutar «%1»».
- **Windows:** `%APPDATA%\luna\acciones` with `.ps1 .bat .cmd .exe .py`; there is no execute bit: use the extension and exclude the example by its name (e.g. `.ejemplo`). `REM`/`::` comments in addition to `#`. Terminal: `wt.exe`.

### Applications: open with and launch (APP)

#### .desktop entries and associations

- **APP-01** [L] Folders, by priority: `$XDG_DATA_HOME`, each one of `$XDG_DATA_DIRS` (undefined: `/usr/local/share:/usr/share`), `~/.local/share/flatpak/exports/share`, `/var/lib/flatpak/exports/share`; without repeats. `applications/**/*.desktop` are read; id = relative path with `/` → `-`. The first valid id wins. Loaded once per process.
- **APP-02** [L] From the `[Desktop Entry]` group: `Name`, `Comment` (with `[idioma_PAÍS]` > `[idioma]` > no language, according to Luna's language), `Exec`, `Icon`, `Type`, `Terminal`, `NoDisplay`, `Hidden`, `MimeType`. Discarded if `Type` is not `Application` or `Exec` is missing. Hidden = `Hidden=true`, or `NoDisplay=true` without MIME types: it does not appear in the lists, but can be used by id.
- **APP-03** [L] `mimeapps.list`, by priority: `$XDG_CONFIG_HOME`, each `$XDG_CONFIG_DIRS` (`/etc/xdg`), and `applications/mimeapps.list` of the folders from APP-01. Sections `Default Applications`, `Added Associations`, `Removed Associations`; the lists accumulate without repeats, in that order.
- **APP-04** [L] Chain of a type: the type itself, its aliases and all its ancestors (e.g. `text/x-python` → `text/plain` → `application/octet-stream`).
- **APP-05** [L] Recommended for a type: defaults of the whole chain, then added ones, then those that declare the type; without repeats, without the removed ones and only if they exist. Default = first one in the chain with an installed `Default Applications` entry; if there is none, the first recommended one.
- **APP-06** [L] Changing the default: `xdg-mime default ID.desktop TIPO` and re-read the `mimeapps.list` files.

#### Opening

- **APP-10** [C] Opening several: the type of each one is determined (content and extension), they are grouped by default application and each group is launched. Those without one are offered together in «Abrir con…» (Open with…) (after trying to decrypt them, GPG-26). They are recorded in Recent.
- **APP-11** [L] Launching: `uwsm-app -- ID.desktop archivos…`; if it is not present, `gtk-launch ID.desktop archivos…`. Detached, with the home folder as the directory. If `Exec` contains neither `%F` nor `%U`, one execution **per file**.
- **APP-12** [C] Executables: if the file has execute permission and is `application/x-executable`, `x-pie-executable`, `x-sharedlib`, `x-shellscript` or `text/x-python(3)`, according to the setting «Programas y scripts:» («Preguntar qué hacer» (Ask what to do), default / «Abrirlos como texto» (Open them as text) / «Ejecutarlos» (Run them)). Question «Archivo ejecutable»: ««%1» es un programa. ¿Qué quieres hacer?» with «Ejecutar», «Ejecutar en terminal», «Abrir», «Cancelar». It runs in its folder, without arguments.
- **APP-13** [C] Separate terminal (Shift+F4, «Abrir terminal aquí»): the configured command (empty: `xdg-terminal-exec`), in the selected folder if there is only one, or in the current one (in virtual places, the first selected item's or home); with `uwsm-app -- …` in front if it exists.
- **APP-14** [L] Administrator files: copied to a private folder (ARC-07) with permissions 0400 and the copy is opened; status «Abierto como copia de solo lectura: lo que cambies no llega a la carpeta de administrador.».

#### «Abrir con» dialog and menu

- **APP-20** [C] «Abrir con…» dialog (440×520): «Elige la aplicación para abrir «%1»» or «…%1 archivos»; search «Buscar aplicación…» (name or id, case-insensitive); list with 28 px icons: «Recomendadas» (Recommended) (if any) and «Todas las aplicaciones» (All applications) (the rest, alphabetical), non-selectable bold headers; the default with «  (predeterminada)»; comment in the tooltip; first application already selected. Checkbox «Usar siempre para «DESCRIPCIÓN DEL TIPO»» (no). «Abrir» / «Cancelar»; double click opens.
- **APP-21** [C] The type is that of the **first** file; the chosen one opens all of them and, with the checkbox, becomes the default for that type.
- **APP-22** [C] «Abrir con» submenu: recommended ones (icon, name, «  (predeterminada)»), separator, «Otra aplicación…» (Other application…).
- **APP-23** [C] Properties → applications tab: «Aplicación predeterminada para «%1» (%2):», recommended ones with «  ✓ predeterminada», buttons «Otra aplicación…» (the chosen one always becomes the default) and «Establecer como predeterminada» (Set as default).

#### Desktop and the author's apps

- **APP-30** [O] «Abrir en el escritorio» (Open on workspace): when expanded it reads `hyprctl -j activeworkspace` and `hyprctl -j workspaces` (1 s max.). Lists those with id > 0 except the current one, by number: «Escritorio %1  ·  1 ventana»/«%2 ventanas»; separator; «Escritorio nuevo (N)», N = lowest free number. Opens there without switching workspace.
- **APP-31** [O] Command: each argument in single quotes (`'` → `'\''`). First `hyprctl dispatch 'hl.dsp.exec_cmd("ORDEN", { workspace = "N silent" })'` (Hyprland 0.56+ with Lua; escape `\`, `"` and newline; 2 s max.); if the response is not `ok`, `hyprctl dispatch exec "[workspace N silent] ORDEN"`. Substitute command and number in a single pass: a file called `%2` must stay intact.
- **APP-32** [O] Sonata: `[uwsm-app --] sonata --play rutas…`. julss.disk (if `~/.config/omarchy/plugins/julss.disk` and `omarchy-shell` exist): `omarchy-shell shell summon julss.disk '{"path":"RUTA","view":"treemap"}'`.
- **Windows:** APP-01…06 → `SHAssocEnumHandlers` (recommended), `AssocQueryString` (default); the default cannot be changed programmatically: open `ms-settings:defaultapps` or `SHOpenWithDialog`. APP-11 → `ShellExecuteEx`/`IAssocHandler::Invoke`. APP-12 → `.exe .bat .cmd .ps1`. APP-13 → `wt.exe -d CARPETA`. APP-30…32 do not apply.

### Child processes (PROC)

- **PROC-01** [C] When a window, a pane or the sidebar is closed, its direct child processes are disconnected **before** anything is destroyed, killed and waited for at most 1 s each. Why: the end notification of a `git status` or `lsblk` reached a half-destroyed window and Luna crashed.
- **PROC-02** [C] Compress, extract and encrypt/decrypt depend on the pane: closing it cuts them off (a partial output may remain). Custom actions without a terminal depend on the application. Launched applications, terminals and programs are detached and outlive Luna. Copies do not depend on the pane or the window.

### Doubts and possible bugs

**Can lose data (do not reproduce):**

1. **Replace deletes the old item before copying** (`src/fileops.cpp:205`): if the copy fails or is cancelled, both are lost. Better: write to a temporary file and swap it at the end, or send the old one to the trash.
2. **Same file via another path** (`fileops.cpp:130,133`): «misma carpeta» (same folder) and «dentro de sí misma» (inside itself) compare text, without resolving links. Copying or moving to the same folder through a link sees it as a conflict with itself, and Replace deletes the only original. Copying a folder into itself through a link recurses. Compare device+inode.
3. **Replacing a folder that contains the source** (`fileops.cpp:205`): moving the file `/x/d/d` to `/x` offers to replace the folder `/x/d`, which is deleted with the source inside.
4. **Undoing a merged copy or move** (`undo.cpp:125-135`, `fileops.cpp:202`): the pair is the whole destination folder, so undo sends to the trash (or takes back to the source) also what was already there. Record only what was created.
5. **Duplicates with read errors** (`dupes.cpp:31`): files without permission are discarded during the walk, but one that fails to open gives an empty hash, and two of the same size come out as equal. Partial read errors and hard links are not detected either (deleting them frees nothing).

**Encryption:**

6. **Signed by a key you do not have → the decryption is thrown away** (`crypto.cpp:260`): checked with gpg, it decrypts fine but exits with code 2; Luna treats it as failure and deletes the result. «Firmado con una clave que no tienes» and, by the same path, «La firma NO es válida» are never shown as a note. Use `--status-fd` (`DECRYPTION_OKAY`, `ERRSIG`, `BADSIG`).
7. `pane.cpp:1799`: «Cifrando…» (Encrypting…) is written after closing the dialog even if it was cancelled, and it stays.
8. An empty validity in `gpg --with-colons` is taken as invalid (`crypto.cpp:161`). `needsPassphrase` and the key listing block the interface (up to 10 s per call).

**Trash:**

9. **Other disks**: the original path is only looked up in the personal trash (`fileops.cpp:533`). Undoing a deletion on a USB stick gives «No se sabe de dónde vino», or reads the `.trashinfo` of another item with the same name. That trash is also not shown, emptied or expired (the SPECIFICATION says it is covered).
10. The `.trashinfo` is deleted even if the item could not be deleted or is cancelled (`fileops.cpp:164`, `pane.cpp:1656`, the latter before the job finishes): the item is left without origin or expiry.
11. «Vaciar papelera» does not ask in the context menu or in the sidebar (`pane.cpp:2243`, `sidebar.cpp:487`), but does in its bar. Moving to the trash runs on the UI thread. Inside a subfolder of the trash the menu is the normal one.

**Jobs and interface:**

12. **Several windows** (`mainwindow.cpp:413`): each window follows all the jobs, so the conflict and the error notice appear once per window, and the last answer wins.
13. Copying a named pipe (FIFO) blocks when opening it, without being able to cancel (`fileops.cpp:223`). Errors when closing the destination are ignored.
14. Cut and paste clears the clipboard before knowing whether the move succeeded (`pane.cpp:1620`); «Pegar dentro» never clears it.
15. In English « (copy)» is not recognised as a previous suffix (`fileops.cpp:573`): you get `a (copy) (copy).txt`.
16. Undoing or redoing a batch with swapped names fails with «Ya existe» (`undo.cpp:160-168`): it does not use the temporaries of REN-09.
17. Compressing and encrypting search results from several subfolders uses only the names with a single directory (`pane.cpp:1743`, `crypto.cpp:198`): it does not find them. If `7z`/`bsdtar` is missing there is no error and «Comprimiendo…» stays; if it fails, the partial output remains.
18. Compare: copy errors are overwritten when comparing again (`compare.cpp:258-259`); folder vs file shows «Distintos, misma fecha», which is not true.

**Applications and others:**

19. The order of the recommended ones that are not defaults is random (hash table, `apps.cpp:124-126`): the application used can change if there is no default. Fix an order. An app installed while Luna is open does not appear until restart; the `ESCRITORIO-mimeapps.list` files are not read; a `Hidden=true` entry without `Exec` does not mask the system one; launching never reports failures.
20. Without PipeWire running, the snippet stays «sonando» (playing) at 0:00 (`clip.cpp:314`).
21. The SPECIFICATION is out of date: it describes batch renaming with `#` (OPS-06) and «7z como respaldo» (7z as fallback) when listing archives (PRV-04); the code does neither.

# E. Window, views, menus and shortcuts

## Main window, pane and views

Conventions: «panel» (pane) = a folder browser with its history, filter and selection; «panel activo» (active pane) = the one that receives shortcuts and the header. Keys in backticks = keys of `~/.config/luna/luna.conf`. «Lugar virtual» (virtual place) = `recent:///`, `starred:///` and `tag:///n`. «Carpeta admin» (admin folder) = internal path `admin:///…`. All texts are given in Spanish (the code's language; they are translated). The data separator is always `  ·  ` (two spaces, middle dot, two spaces).

### Window structure and geometry

- **WIN-01** [C] Initial size of each window: 1100×700. Size and position are not remembered.
- **WIN-02** [C] From top to bottom, without margins: header; tab row (only with 2 or more); central area; jobs list (only if there is one); status bar.
- **WIN-03** [C] Central area: horizontal splitter between content and sidebar. Inside the content, vertical splitter: pages on top and built-in terminal below. No part can be collapsed to 0 by dragging.
- **WIN-04** [C] Both splitters measure 5 px of grip on the dark background, with a 1 px line in the `muted` colour. The line is centred, except next to the sidebar, where it is painted against the content (so the grip looks like part of the sidebar).
- **WIN-05** [C] `look/moduleGap` = 1 («separados» (separated), cards): window margins 6 px left, top and right and 2 px bottom; 6 px between bands; 6 px splitters without a line; sidebar inner margin 4/4/4/4; terminal with inner margin 3. With 0 («juntos» (joined), default): everything 0, 5 px splitters, sidebar inner margin 6 left, 2 top, 4 right, 0 bottom.
- **WIN-06** [C] Window title: `<nombre del lugar> — Luna`. Place name: «Recientes», «Destacados», tag name, «Papelera», «Carpeta personal», «/ (administrador)» for the admin root, `/` for the root, or the folder name.
- **WIN-07** [C] The window's minimum width cannot depend on texts: pane title, status message and breadcrumbs shrink and elide. *Why:* a title with a long path asked for ~500 px per pane, widened the window beyond its tile and cut off the menu button.
- **WIN-08** [C] When the width changes, the layout is only recalculated when crossing a class boundary: 0 = less than 560 px, 1 = from 560 to 719, 2 = 720 or more. The class is **per window** (*why:* a global variable confused the second window).
- **WIN-09** [C] Changing any setting applies immediately to all windows; it is saved to disk 500 ms later (a single write per burst) and, if still pending, on exit.
- **WIN-10** [C] When applying settings only what is needed is rebuilt: panes reload if icons, theme or «mostrar cuántos elementos» (show how many items) change; the sidebar is rebuilt if icons, theme, font or visible sections change. *Why:* rebuilding it queries all mounts.
- **WIN-11** [C] When closing a window or pane with child processes running (git, compression, mounts), first their notifications are disconnected, then they are killed and waited for up to 1000 ms each. *Why:* closing during `git status` caused a crash.

### Header

- **WIN-20** [C] Possible elements: `back`, `forward`, `up`, `path`, `search`, `menu`. They are laid out according to the `toolbar/layout` list: `|` opens a new group, `-x` hides `x` keeping its place. Default: `menu | back forward up | path | search`.
- **WIN-21** [C] Normalisation of the list: unknown names, duplicates and leading, trailing or consecutive `|` are discarded; `path` and `menu` are never hidden; whatever is missing is added at the end, hidden (`path` and `menu`, visible).
- **WIN-22** [C] The path bar takes all the remaining width wherever it is, and cuts the current group. Spacing: 8 px between groups, 4 px before the path, 6 px after. Header margins: 6 px on the sides, 4 top and bottom.
- **WIN-23** [C] Icons according to `toolbar/iconSize` 0/1/2 = 16/20/24 px. Button height h = icon + 16. Width: h+2; grouped style: width h, height h−2.
- **WIN-24** [C] `toolbar/style`: 0 icons only; 1 icon and text («Atrás», «Adelante», «Subir», «Buscar»), which becomes icons only if the window is less than 720 px; 2 icons together, each group in a bordered pill with 0 spacing (in the others, 2 px between buttons).
- **WIN-25** [C] Logo button: Luna icon (icon + 2 px) and text «Luna ▾» in bold. Below 560 px, only the icon (width h+2). A click opens the window menu (MNU-60).
- **WIN-26** [C] «Adelante» (Forward) is hidden below 560 px even if it is in the list.
- **WIN-27** [C] State: Back and Forward enabled if there is history; Up, if the path (without the admin prefix) is not `/`.
- **WIN-28** [C] Tooltips: «Atrás (Alt+←)», «Adelante (Alt+→)», «Carpeta superior (Alt+↑)», «Buscar (Ctrl+F)», «Menú de Luna».
- **WIN-29** [C] The Search button toggles: if the filter bar is visible it closes it, otherwise it opens it.
- **WIN-30** [C] Header and status bar buttons never take keyboard focus.
- **WIN-31** [C] Right click on a header button or group (not on the path): menu MNU-70.

### Tabs

- **WIN-40** [C] Each tab contains one or two panes. Text = place name; tooltip = full path. They are reordered by dragging; long text is elided in the middle; they do not stretch to fill the row.
- **WIN-41** [C] The tab row is only visible with 2 or more. The «×» (18×18) only appears on the current tab; tooltip «Cerrar pestaña (Ctrl+W)».
- **WIN-42** [C] A new tab always goes at the end. With Ctrl+T or the menu: opens the active pane's folder and is activated. From middle click, «Abrir en pestaña nueva» or Ctrl+Enter in a pane: it opens **in the background**. From the sidebar: it is activated.
- **WIN-43** [C] Middle click on a tab closes it. Closing the only tab closes the window.
- **WIN-44** [C] When switching tabs, header, path, title, view mode, split view button and the place highlighted in the sidebar are updated.

### Split view

- **WIN-50** [C] Enabling (F3 or button): a second pane is created on the right with the same folder and the same view mode, split equally, empty history, and becomes the active one with focus.
- **WIN-51** [C] Disabling: the **active** pane is kept (whichever it is) and the other is removed. It takes the whole tab.
- **WIN-52** [C] Each pane then shows a thin title: `<b>Nombre</b>  ruta` (path in dimmed colour; empty in virtual places). Margins 8/3/8/3. Elision: first the path in the middle; if there is no room for more than «/…/» the path disappears; then the name on the right. Tooltip = path.
- **WIN-53** [C] Each pane is a card with a 2 px `muted` border and the global radius; the active one, accent border and title in accent. Inner margin 4 px. With a single pane: margin 0, or 3 if `look/moduleGap` = 1.
- **WIN-54** [C] Spacing between panes 8 px and 6 px around; with cards, 6 px between them and 0 around.
- **WIN-55** [C] A pane becomes active when it receives focus, when any mouse button is pressed in its view, or when its title is pressed (which also gives it focus). Right click on the title: activates it and opens its folder menu (MNU-40).
- **WIN-56** [C] «Abrir en el otro panel» (Open in the other pane) (pane or sidebar): if there was no split, it is created and the folder opens in the original pane (left); the new one, with the starting folder, stays active. If there already was one, it opens in the inactive pane.

### Sidebar inside the window

- **WIN-60** [C] Position: right by default (`sidebar/right`). Width between 120 and 300 px: just enough for its widest line, recalculated when font or icons change **until the user moves the splitter**; from then on it is respected. The width is not saved.
- **WIN-61** [C] If the window is less than 720 px, its initial width does not exceed half the window.
- **WIN-62** [C] With `sidebar/autoHide` on (default off) and a window less than 720 px, it hides; F9 or its button show or hide it only for that situation, without changing the setting. When going back to 720 px or more, that decision is forgotten. In all other cases F9 and the button change `sidebar/visible`.
- **WIN-63** [C] Opening a place navigates the active pane and gives focus back to it.

### Built-in terminal inside the window

- **WIN-70** [C] Created the first time it is shown (F4), in the active pane's folder. Height = `terminal/height` (200 by default) bounded to [80, max(80, alto_central − 120)]. Dragging the splitter saves the height.
- **WIN-71** [C] When shown it takes focus and moves to the active folder; when hidden, focus goes back to the pane and the shell stays alive. If the shell ends (`exit`), the panel closes and next time a new one opens.
- **WIN-72** [C] While visible it follows the active pane's folder when navigating or switching pane or tab.
- **WIN-73** [C] With it visible and `terminal/clickInserts` (default yes), a single click on an item types its name quoted for the shell plus a space: just the name if the shell is in that folder, otherwise the full path. Only if it is waiting for commands. The click is passed on after the system double-click interval elapses (to tell them apart); not with Ctrl or Shift, nor in «un solo clic» (single click) mode, nor in virtual places.
- **WIN-74** [C] Build without terminal: the button and F4 do not exist.

### Windows and session

- **WIN-80** [C] Ctrl+N opens another window of the same process in the home folder. Each execution of `luna` is an independent process (there is no single instance).
- **WIN-81** [C] When a window closes, `session/tabs` (path of the **first** pane of each tab, in order) and `session/split` (whether the current tab was split) are saved. Admin paths are saved as the normal folder, so as not to ask for the password at startup.
- **WIN-82** [C] When starting without paths and with `behavior/restoreSession` (default yes), those tabs are opened; if there are none, the home folder. The first tab is activated and, if `session/split`, only that one is split, with both panes on the same folder. The active tab, the second pane's folder and the history are not remembered.
- **WIN-83** [C] With paths on the command line nothing is restored, but when closing, those tabs become the saved session. With several windows, the last one to close wins.
- **WIN-84** [C] Closing asks nothing, not even with copies in progress.
- **WIN-85** [C] Trash expiry (`behavior/trashDays` > 0): once per process 20 s after opening the first window, then every 6 h, and immediately if the number of days changes; in the background.

### Jobs list and conflicts

- **WIN-90** [C] Each job (copy, move, delete, restore, empty) adds a row: title (minimum 220 px), 6 px bar without text, detail `D de T` files and, after 0.5 s and if there are bytes, `  ·  V/s` (average since the start), and a «×» button («Cancelar»). Progress goes by bytes if known, otherwise by files.
- **WIN-91** [C] Conflict: modal dialog that stops the job. Title «Ya existe «X»»; text «En el destino ya hay un elemento llamado «X».»; below «Nuevo: tamaño, fecha» and «Existente: tamaño, fecha» (`d MMM yyyy HH:mm`). Buttons: Replace, Skip, **Keep both** (default), Cancel. Checkbox «Hacer lo mismo con los demás conflictos».
- **WIN-92** [C] When finished: the row is removed (and the band if it was the last), the sidebar and all panes are reloaded. If there were errors, non-modal notice «Hubo problemas» with the first 12 and «… y N más». If the only error is «Cancelado.», there is no notice.

### Auxiliary windows

- **WIN-95** [C] «Atajos de teclado» (Keyboard shortcuts): box with a two-column table. Rows in order: Alt+←/→/↑; Backspace; Ctrl+L; Ctrl+P; Ctrl+F or typing; Ctrl+T/Ctrl+W; Ctrl+Tab; F3/F6; F9; Ctrl+1…6; Ctrl+wheel, Ctrl+/−; Ctrl+H; F2; Del/Shift+Del; Ctrl+C/X/V; Ctrl+Shift+N; Alt+Enter; F4; Shift+F4; Ctrl+Z/Ctrl+Shift+Z; Ctrl+D; Ctrl+,; dragging with Ctrl/Shift/both.
- **WIN-96** [C] «Acerca de Luna» (About Luna): icon at 96 px, «Luna», «Explorador de archivos para Omarchy. Llamado así por Luna, la gata siamesa. 🐾» and a line with the technologies used.
- **WIN-97** [C] Connect to a server: without an address it opens the dialog; with one it shows in the status «Conectando con <servidor>…», mounts and navigates the active pane. If it fails or is cancelled, it clears the status. `admin:…` does not mount: it navigates directly.
- **WIN-98** [C] Dialogs put Cancel on the left and OK on the right, without icons on the buttons. **Windows:** native order (OK, Cancel).
- **WIN-99** [C] Long drop-downs show a short list with a scroll bar, never all the items at once (test: 25 items do not fit and the scroll bar is visible). *Why:* on Wayland the overlay list was taller than the screen and could not be scrolled.

## Pane and views

### Navigation

- **PAN-01** [C] Going to a path: it is normalised (`.`/`..`/repeated slashes). If it is an existing file, its folder is opened and the file selected. The filter is closed and the selection cleared. A non-existent path opens anyway and shows the error in the centre.
- **PAN-02** [C] History per pane, in memory and unlimited. Going to another path pushes the current one onto «atrás» (back) and clears «adelante» (forward); going to the same path only reloads.
- **PAN-03** [C] Back selects the folder you came from, if it is in the list. Forward selects nothing.
- **PAN-04** [C] Up selects the folder being left. At `/` (or `admin:///`) it does nothing. From the Trash or a virtual place it goes to the home folder. It counts as a new navigation (you can go back).
- **PAN-05** [C] Requested items that are not yet in the list (just created, copied, renamed) are selected when they appear; the view scrolls to the first one and, if it is «nuevo» (new), its name editing starts.
- **PAN-06** [C] Free space is queried in another thread on each navigation (*why:* a dead network mount blocks the query) and discarded if you are already in another folder. It is not queried in virtual or admin places.
- **PAN-07** [C] Refresh reloads keeping selection and scroll position. In a virtual place it re-reads the list. During a search it does nothing.
- **PAN-08** [C] Open Starred and Tags views update themselves when they change.
- **PAN-09** [L] Each local folder visited (path starting with `/` and not with `/run/user/`) in which the user stays for 1500 ms is recorded in zoxide if installed: `nice -n 19 zoxide add -- <ruta>`; the last recorded one is not repeated.

**Windows:** PAN-09: `zoxide add -- <ruta>` with IDLE process priority; exclude UNC paths.

### Selection, opening and mouse

- **PAN-15** [C] Extended selection: click, Ctrl+click (toggle), Shift+click (range) and rectangle in empty space. The selection is **the same for all six modes** and is kept when switching; the view scrolls to the current item.
- **PAN-16** [C] In icons, an item's area is only what is drawn (icon and text): the gaps are background, both for the menu and for the rectangle.
- **PAN-17** [C] Open with double click or, with `behavior/singleClick`, with a single click without Ctrl or Shift.
- **PAN-18** [C] Opening a folder navigates to it in the same pane. Exceptions: in **tree** it expands or collapses in place (Enter does go into it); in **columns** it does not navigate, it is browsed in the columns (Enter does go into it).
- **PAN-19** [C] Opening with the mouse a file that is part of the selection opens all the selected files (not the folders).
- **PAN-20** [C] Enter or «Abrir» (Open): a single folder → goes into it; several things → each folder in a new background tab and the files are opened. Ctrl+Enter: folders always in a new tab.
- **PAN-21** [C] In the Trash, opening a file with the mouse shows its Properties.
- **PAN-22** [C] Middle click on a folder (with `behavior/middleClickNewTab`, default yes) opens it in a new tab. Side mouse buttons: back and forward.
- **PAN-23** [C] Programs and scripts: file with execute permission and type `application/x-executable`, `x-pie-executable`, `x-shellscript`, `x-sharedlib`, `text/x-python` or `text/x-python3`. According to `behavior/executableText`: 1 open, 2 run, 0 ask: «Archivo ejecutable», ««X» es un programa. ¿Qué quieres hacer?», buttons Run, Run in terminal, Open, Cancel (skips that file). It runs in the file's folder; in a terminal: `<terminal/command> <archivo>` (default `xdg-terminal-exec`).
- **PAN-24** [C] The rest is recorded in Recent and opened with the default application, grouping the files of the same application. Those without one: if they are `.gpg/.pgp/.asc` (gpg present and not a virtual place) decrypting is offered; otherwise, the «Abrir con…» dialog with the option to make it the default.
- **PAN-25** [C] Admin folder: opening makes a read-only copy (0400) in a private folder and opens the copy. Status: «Copiando «X» para abrirlo…» / «Copiando N archivos para abrirlos…» and then «Abierto como copia de solo lectura: lo que cambies no llega a la carpeta de administrador.» Without a private folder: «No hay sitio para la copia temporal.»
- **PAN-26** [C] In file chooser mode (`--chooser`), opening files returns them to the caller instead of opening them.
- **PAN-27** [C] Space opens the preview of the current item if it is selected; otherwise, of the first selected; with no selection, nothing. It does not open another if there already is one. The preview's arrows move the pane's selection to the previous or next item in the visible order (in tree, the visible row). In admin: files only, a copy, no browsing.

**Windows:** PAN-23: `PATHEXT` extensions and `.ps1`/`.py` instead of the execute permission; run with `ShellExecuteEx` and terminal `wt.exe`. PAN-25: replace with opening elevated (UAC); there are no separate admin folders.

### The six views

- **PAN-30** [C] Order and value of `view/mode`: 0 Icons, 1 Compact, 2 List, 3 Detailed list, 4 Tree, 5 Columns, 6 Gallery *(Lana, GAL-01)*. The mode belongs to each pane; choosing it also saves it as the default for new panes, without changing the other open ones.
- **PAN-31** [C] **Global** zoom for all panes: icons 0–5 = 32, 48, 64, 96, 128, 192 px (default 2); the other five views 0–3 = 16, 22, 32, 48 px (default 1).
- **PAN-32** [C] The font size of the views is `look/viewFontPt`; 0 = the system's.
- **PAN-33** [C] **Icons**: centred grid, readjusted to the width. Cell: width max(icon+60, 128), height icon + 3 lines + 22. Icon sitting at the bottom of its box; name centred up to 3 lines, broken at a word or at any character, and the last one elided in the **middle**. Item width: min(max(icon, text)+14, cell−6); height icon+14+lines.
- **PAN-34** [C] Rounded (3 px) accent background: opacity 75/255 selected, 28/255 on hover. Colour tag: dot in the top right corner of the icon, with diameter icon×0.18 bounded to [8, 16].
- **PAN-35** [C] **Icons in «como Files» (like Files) style** (`look/iconStyle` = 2): tiles. Drawing box: icon×4/3 wide by icon high. Cell: width max(round(box×1.4)+8, 152); height 10 + box + 9 + 2 lines + 2 + detail line + 26. Name up to 2 lines, elided at the end; in accent if selected. Below, dimmed detail at 0.88 of the size (minimum 6 pt): folder «N elementos» or «Vacía» (nothing until counted); file `tamaño · dd/MM/yy`. The detail slot is reserved from the start because the count arrives later.
- **PAN-36** [C] The line breaking of names is kept in memory by name (cleared when width, font or style change, or with more than 50,000). *Why:* measuring text is the expensive part when laying out big folders.
- **PAN-37** [C] **Grouping** (`view/groupBy` 0/1/2, Icons only): header with name in bold, dimmed number of items and a 1 px line; below, the same grid. The ↑↓ arrows cross headers looking for the nearest column; when scrolling to the first row of a group its header is also visible.
- **PAN-38** [C] **Compact**: columns from top to bottom with horizontal scrolling; cell of 260 px by icon+8; icon on the left and name elided in the middle.
- **PAN-39** [C] **List**: Name, Size, Modified. **Detailed list**: Name, Size, Type, Modified, Permissions, Owner. **Tree**: like List, with folder expansion. Name takes the remaining space; initial widths: Size 130, Type 150, Modified 140, Permissions 110, Owner 100. Movable and resizable columns; not saved. Size right-aligned; permissions in monospace font; links in italics.
- **PAN-40** [C] Narrow pane: when the width changes, all columns are shown and then hidden, in this order, until the name has ≥ 200 px left: detailed → Owner, Permissions, Type, Modified, Size; list and tree → Modified, Size.
- **PAN-41** [C] Clicking a header sorts by that column; again, reverses. The sort order (`view/sortColumn` 0–5 in the order of the detailed view, `view/sortDescending`, `view/foldersFirst`) is global. With «carpetas primero» (folders first), they go on top in both directions. Ties: by name.
- **PAN-42** [C] **Tree**: thin arrow (1.5 px stroke, round ends, 60 % opacity and 100 % on hover); no guide lines.
- **PAN-43** [C] **Columns**: each chosen folder opens its content on the right; columns with a handle. The pane's folder (path, paste, new folder) is still that of the first column.
- **PAN-44** [C] In the five list views, the tag is a dot 6 px after the name, with diameter 0.42 × height bounded to [6, 10], without going outside the cell.
- **PAN-45** [C] Name colour: red if it is a broken link; dimmed if hidden; git: new green, modified yellow, conflict red. The other columns, dimmed. Tooltip: full path; «→ destino» if it is a link; «No tienes permiso para ver esta carpeta.» / «…para leer este archivo.».
- **PAN-46** [C] It only re-sorts when column, direction, folders first or hidden change (*why:* zoom also applies settings and re-sorting a big folder is expensive).

### Central messages

- **PAN-50** [C] Centred dimmed text (15 px), not intercepting the mouse, by this priority: the folder's error; and if it has finished loading and nothing is visible: «Sin resultados» (search) → «Nada coincide con «X»» (filter) → «Nada coincide con los filtros» (date/size) → «No has abierto archivos últimamente» → «Nada destacado todavía: clic derecho → Destacar» → «Nada lleva esta etiqueta: clic derecho → Etiqueta» → «La papelera está vacía» → «Carpeta vacía».
- **PAN-51** [L] Local folder that fails for lack of permission (read and enter denied, not remote or trash): button «Abrir como administrador» centred, 24 px below the middle. If an admin folder fails (e.g. password cancelled): «Volver a intentarlo» (Try again), which asks for it again. A readable folder has no button.
- **PAN-52** [C] In the Trash, top bar: «Papelera: los elementos se pueden restaurar a su ubicación original.» and button «Vaciar papelera», which asks «¿Eliminar definitivamente todo lo que hay en la papelera?» (Yes/No).

**Windows:** PAN-51: «Continuar como administrador» (Continue as administrator) with an elevated relaunch (UAC).

### Filter and search

- **PAN-60** [C] Bar below the list, from left to right: magnifier; field; «Subcarpetas» (toggle); «Contenido» (toggle); «Filtros» (menu); close. Placeholder text: «Filtrar por nombre (Intro busca en subcarpetas)», or with Content «Texto que contienen los archivos (aquí y en subcarpetas)».
- **PAN-61** [C] Typing in the view a printable character that is not a space (without modifiers or with Shift) opens the bar and adds it, if `behavior/typeToSearch` (default yes). Otherwise, it jumps to the item whose name starts like that.
- **PAN-62** [C] Without Subfolders: instantly filters the open folder; the name contains the text, case-insensitive (accent-sensitive). It does not filter inside expanded folders.
- **PAN-63** [C] With Subfolders: searches 350 ms after the last key, with at least 2 characters (3 if Content), trimming spaces.
- **PAN-64** [C] Enter: turns on Subfolders and searches right away, with no minimum. Turning on Content turns on Subfolders; turning off Subfolders turns off Content, goes back to the folder and leaves the text as a filter.
- **PAN-65** [C] In virtual places there is no search: Subfolders is hidden and Enter does nothing. *(Lana)* In admin folders names are searched (ADM-32); Content is hidden.
- **PAN-66** [C] On opening, Subfolders starts from `behavior/searchRecursive` (default no).
- **PAN-67** [C] Filters menu, «Modificado» section: En cualquier fecha, Hoy (since midnight), Últimos 7 días, Últimos 30 días (from now minus those days), Este año. «Tamaño» section: Cualquier tamaño, Menos de 1 MB, Más de 1 MB, Más de 100 MB, Más de 1 GB (1 MB = 1,048,576 bytes; with a size limit, folders are not shown). One option checked per section. They add to the filter or search. The button says «Filtros: 7 días · > 1 MB» and is never cut off.
- **PAN-68** [C] Esc (in the field or in the view) or «×» closes: clears text, Content and limits, goes back to the folder if there was a search and gives focus back to the view. Navigating also closes it.
- **PAN-69** [C] ↓ in the field moves to the view and, if there is no selection, selects the first item.
- **PAN-70** [C] In results, the Type column is called «Ubicación» (Location) and shows the relative folder (`./sub`). New folder and new file do nothing.

### Pane git status

- **PAN-75** [C] `.git` (folder or file) is searched for going up from the open folder. Not in virtual places, admin or under `/run/user/`, nor if `git` is not installed.
- **PAN-76** [C] Command: `nice -n 10 git -C <carpeta> status --porcelain=v1 -z -b --untracked-files=normal -- .` with `LC_ALL=C` and `GIT_OPTIONAL_LOCKS=0` (so as not to compete with a git of the user's). Never two at once: a change during its execution requests another when it finishes. Exit code other than 0: ignored.
- **PAN-77** [C] It is repeated on navigation and 700 ms after `.git/index`, `.git/HEAD` or the item list change (not in search).
- **PAN-78** [C] Parsing: NUL-separated entries; `## ` is the branch; if X is `R` or `C`, the next entry is the old name and is skipped. Status: conflict if it contains `U` or is `AA`/`DD`; new if `??` or X=`A`; otherwise, modified. Each path marks the item of this folder that contains it; priority conflict > modified > new.
- **PAN-79** [C] Summary: `rama ↑a ↓b  ·  cambios`, with «sin cambios», «1 cambio» or «N cambios»; ↑ and ↓ only if present. Without commits, the name after «No commits yet on »; detached HEAD: «sin rama».

**Windows:** `git.exe` with BELOW_NORMAL priority instead of `nice`.

### Pane actions

- **PAN-80** [C] **Rename**: one → editing in the view itself with the whole name selected (extension included). Enter or losing focus accepts, Esc cancels. Spaces are trimmed; empty or unchanged does nothing; with `/`: «El nombre no puede contener «/».»; taken: «Ya existe «X».»; other failure: «No se pudo renombrar: …». Several → batch rename dialog (not in admin); they stay selected with their new names. In the Trash it does nothing.
- **PAN-81** [C] **New folder** «Nueva carpeta» and **empty file** «Archivo nuevo.txt»: free name, it is selected and edited. Not in Trash or search. Failure: «No se pudo crear la carpeta (¿sin permisos?).» / «…el archivo (¿sin permisos?).».
- **PAN-82** [C] **Free name**: if it is taken (or is a broken link), remove « (copia)» or « (copia N)» from the base name and try « (copia)», « (copia 2)», « (copia 3)»… before the extension. Extension = the full one (`.tar.gz`) unless it is longer than 10 characters including the dot; then the last one. Names starting with a dot have no extension.
- **PAN-83** [C] **Copy / Cut**: status «N elemento(s) copiados al portapapeles» / «N elemento(s) cortados». Cut does not act in the Trash.
- **PAN-84** [C] **Paste** into the pane's folder (not in Trash or virtual): copies, or moves if it was cut, and then clears the clipboard when starting. When finished it selects what was pasted.
- **PAN-85** [C] **Trash** (Del): asks only with `behavior/confirmTrash` (default no): «¿Mover N elemento(s) a la papelera?». If something fails, it shows the errors and «¿Eliminarlos definitivamente?». In the Trash and in admin it is equivalent to delete.
- **PAN-86** [C] **Delete permanently**: with `behavior/confirmDelete` (default yes), and always in admin: «¿Eliminar definitivamente «X»? No se puede deshacer.» or «…N elementos?…», with «No» as default. In the Trash it also deletes its `.trashinfo`.
- **PAN-87** [C] **Copy path**: selected paths, or the pane's, one per line, without the admin prefix. Status «Ruta copiada».
- **PAN-88** [C] **Compress…**: asks «Formato de «X»:» among `.zip` (initial), `.tar.gz`, `.tar.xz`, `.tar.zst`, `.7z`. X = name without the last extension if there is one item; if several, the folder's («archivo» if empty). With a free name, in the pane's folder: `bsdtar -a -cf <salida> -- <nombres>` or `7z a <salida> -- <nombres>`, run in that folder. Status: «Comprimiendo…», «Creado «X»» or «Error al comprimir».
- **PAN-89** [C] **Extract here**: for each selected item, a new folder with a free name without the extension (`.tar.gz`, `.tar.xz`, `.tar.zst`, `.tar.bz2`, `.tgz`, `.zip`, `.7z`, `.rar`, `.tar`): `bsdtar -xf <archivo> -C <carpeta>`, or for 7z and rar `7z x -o<carpeta> <archivo>`. Status: «Extrayendo…», «Extraído en «X»» or «Error al extraer».
- **PAN-90** [C] **Move to / Copy to** (menu MNU-31): chosen destination or folder dialog «Mover N elemento(s) a…» with buttons «Mover aquí»/«Copiar aquí» and Cancel. If the destination is the item itself or inside it: «No se puede meter «X» dentro de sí misma.» The destination moves to the front of `transfer/recent` (maximum 8, without repeats). Status: «Moviendo N elemento(s) a X» / «Copiando…».
- **PAN-91** [C] **Create link**: symbolic link to each selected item in the pane's folder, with a free name.
- **PAN-92** [C] **Open terminal** (separate): in the selected folder if there is exactly one; otherwise, in the pane's; in virtual places, in the first selected item's folder or home. Command `uwsm-app -- <terminal>` if it exists, or `<terminal>`, with that working folder.
- **PAN-93** [C] **Images** (ImageMagick): one command at a time, `nice -n 10 magick …`. Rotate, in the file itself: `mogrify -auto-orient -rotate 90|-90 <archivo>`. Shrink, as a copy: `<archivo> -auto-orient -resize <geom> <base><sufijo>.<ext>`, with geom/suffix `3840x3840>`/« (3840 px)», `1920x1920>`/« (1920 px)», `1280x1280>`/« (1280 px)», `50%`/« (50 %)». Convert, as a copy: `<archivo> -auto-orient [-quality 92 si JPG] <base>.<ext>`, skipping those already in that format. Name taken: adds « (2)», « (3)»…; never overwrites.
- **PAN-94** [C] Status when finished: «Imagen girada» / «N imágenes giradas», «Copia reducida creada» / «N copias reducidas creadas», «Imagen convertida a JPG» / «N imágenes convertidas a JPG»; with failures it adds « (N con errores)».
- **PAN-95** [C] **Invert selection** and **Select all** act on what is visible (filtered) at the top level.
- **PAN-96** [L] In admin folders, terminal, compress, extract, encrypt, links, open with and batch rename answer «Eso no está disponible en una carpeta de administrador.» It is re-read after any job finishes because it cannot be watched.
- **PAN-97** [C] **Compare with the other pane** and **Find duplicates** open non-modal windows; when they close, the panes involved are reloaded.

**Windows:** `tar.exe` (bsdtar included in Windows 10+) and `7z.exe`; links: symbolic if developer mode, otherwise a `.lnk` shortcut; terminal `wt.exe -d <carpeta>`; trash with `IFileOperation`; forbidden characters in names: `\ / : * ? " < > |`, reserved names and trailing dot or space.

## Shortcuts

Shortcuts work in the whole window and act on the active pane. A text field with focus keeps its own (Ctrl+C/X/V/Z/A, Del, cursor keys). With focus in the built-in terminal, all keys belong to it except F4 and Shift+F4. Shortcuts drawn in menus are only labels (*why:* two live assignments of the same key cancelled each other out).

| ID | Keys | Action | Port. |
|---|---|---|---|
| KEY-01 | Alt+← / Alt+→ | Back / forward | [C] |
| KEY-02 | Alt+↑ | Parent folder | [C] |
| KEY-03 | Alt+Home | Home folder | [C] |
| KEY-04 | Ctrl+T | New tab in the same folder | [C] |
| KEY-05 | Ctrl+W | Close tab (the last one closes the window) | [C] |
| KEY-06 | Ctrl+Tab, Ctrl+PgDn | Next tab, circular | [C] |
| KEY-07 | Ctrl+Shift+Tab, Ctrl+PgUp | Previous tab, circular | [C] |
| KEY-08 | Ctrl+N | New window in the home folder | [C] |
| KEY-09 | F5, Ctrl+R | Refresh | [C] |
| KEY-10 | Ctrl+L | Type the path | [C] |
| KEY-11 | Ctrl+P | Go to a folder | [C] |
| KEY-12 | Ctrl+F | Open the filter and give it focus (does not close it) | [C] |
| KEY-13 | Ctrl+H | Show or hide hidden files | [C] |
| KEY-14 | Ctrl+1 … Ctrl+7 | Icons, Compact, List, Detailed list, Tree, Columns, Gallery *(Lana)* | [C] |
| KEY-15 | Ctrl++ , Ctrl+= | Bigger icons | [C] |
| KEY-16 | Ctrl+− | Smaller icons | [C] |
| KEY-17 | F2 | Rename (batch if there are several) | [C] |
| KEY-18 | Del | Move to trash | [C] |
| KEY-19 | Shift+Del | Delete permanently | [C] |
| KEY-20 | Ctrl+C / Ctrl+X / Ctrl+V | Copy / cut / paste | [C] |
| KEY-21 | Ctrl+A | Select all | [C] |
| KEY-22 | Ctrl+Shift+I | Invert selection | [C] |
| KEY-23 | Ctrl+Z | Undo | [C] |
| KEY-24 | Ctrl+Shift+Z, Ctrl+Y | Redo | [C] |
| KEY-25 | Ctrl+Shift+N | New folder | [C] |
| KEY-26 | Ctrl+Shift+C | Copy path | [C] |
| KEY-27 | Alt+Enter | Properties of the selection or, without one, of the folder (not in admin) | [C] |
| KEY-28 | F3 | Split view on/off | [C] |
| KEY-29 | F6 | Switch to the other pane | [C] |
| KEY-30 | F4 | Built-in terminal on/off | [C] |
| KEY-31 | Shift+F4 | Separate terminal | [C] |
| KEY-32 | F9 | Sidebar on/off (WIN-62) | [C] |
| KEY-33 | Ctrl+D | Add the folder to bookmarks (not in virtual or admin) | [C] |
| KEY-34 | Ctrl+, | Settings | [C] |
| KEY-35 | Ctrl+Q | Close all windows | [C] |

With focus on a view:

| ID | Keys | Action | Port. |
|---|---|---|---|
| KEY-40 | Enter (main or numeric keypad) | Open the selection | [C] |
| KEY-41 | Ctrl+Enter | Open; folders in a new tab | [C] |
| KEY-42 | Backspace, without modifiers | Parent folder | [C] |
| KEY-43 | Space, without modifiers or auto-repeat | Preview | [C] |
| KEY-44 | Esc | Close the filter if it is open | [C] |
| KEY-45 | Printable character | Filter (PAN-61) | [C] |
| KEY-46 | Arrows, Home, End, PgUp, PgDn; with Shift they extend, with Ctrl they move without selecting | Move the current item | [C] |
| KEY-47 | ← / → in Tree | Collapse / expand | [C] |

In fields:

| ID | Where and key | Action | Port. |
|---|---|---|---|
| KEY-50 | Filter: Esc / Enter / ↓ | Close / search in subfolders / move to the view | [C] |
| KEY-51 | Path: Enter / Esc | Go / discard what was typed and go back to the breadcrumbs | [C] |
| KEY-52 | Rename: Enter / Esc | Accept / cancel | [C] |

Mouse and touchpad:

| ID | Gesture | Action | Port. |
|---|---|---|---|
| KEY-60 | Double click (or click, depending on the setting) | Open (PAN-17…19) | [C] |
| KEY-61 | Middle click on folder / on tab | New tab / close tab | [C] |
| KEY-62 | Back / Forward buttons in a view | History | [C] |
| KEY-63 | Ctrl+wheel in a view | Zoom, one level per event | [C] |
| KEY-64 | Shift+wheel | Horizontal scrolling | [C] |
| KEY-65 | Two-finger sideways swipe | Back / forward (SCR-10) | [C] |
| KEY-66 | Left click on the empty part of the path bar | Type the path | [C] |
| KEY-67 | Right click: item; background, path or pane title; header | MNU-01; MNU-40; MNU-70 | [C] |

## Menus

Each table is in order; «—» is a separator. Leading, trailing or consecutive separators are not shown.

### Rules

- **MNU-00** [C] Right click on an unselected item makes it the only selection; on a selected one it keeps the whole selection; on empty space it clears it.

### Item menu (normal folder or virtual place)

T = all folders; F = all files; if there is a mix, no open entry appears. 1 = exactly one. V = virtual place.

| ID | Entry | Condition | Port. |
|---|---|---|---|
| MNU-01 | Abrir (Open) | T | [C] |
| MNU-02 | Abrir en pestaña nueva (Open in new tab) | T | [C] |
| MNU-03 | Abrir en el otro panel (Open in the other pane) | T, 1 | [C] |
| MNU-04 | Abrir en el escritorio ▸ (Open on workspace) (MNU-33) | T, and `HYPRLAND_INSTANCE_SIGNATURE` exists | [O] |
| MNU-05 | Abrir terminal aquí (Open terminal here) | T | [C] |
| MNU-06 | Reproducir en Sonata (Play in Sonata) | T, `sonata` installed. `uwsm-app -- sonata --play <rutas>` or without uwsm | [O] |
| MNU-07 | Ver qué ocupa espacio (See what takes up space) | T, 1, not V, `~/.config/omarchy/plugins/julss.disk` and `omarchy-shell` exist. `omarchy-shell shell summon julss.disk {"path":…,"view":"treemap"}` | [O] |
| MNU-08 | Buscar duplicados… (Find duplicates…) | T, 1, not remote | [C] |
| MNU-09 | Abrir como administrador (Open as administrator) | T, 1, not remote | [L] |
| MNU-10 | Abrir con <aplicación> (Open with <application>), or Abrir if there is no default | F; according to the first one's type, with the application's icon | [C] |
| MNU-11 | Abrir con ▸ (Open with) (MNU-30) | F | [C] |
| MNU-12 | Abrir en el escritorio ▸ | F, Hyprland | [O] |
| MNU-13 | Imagen ▸ (Image) (MNU-32) | F, all `image/*` except SVG, not V, `magick` installed | [C] |
| MNU-14 | Acciones ▸ (Actions) (MNU-34) | always | [C] |
| | — | | |
| MNU-15 | Cortar (Cut) (Ctrl+X) · Copiar (Copy) (Ctrl+C) | always | [C] |
| MNU-16 | Pegar dentro (Paste into) | T, 1; disabled with no files on the clipboard | [C] |
| MNU-17 | Copiar ruta (Copy path) | always | [C] |
| MNU-18 | Abrir la carpeta que lo contiene (Open containing folder; and selects it) | V, 1 | [C] |
| MNU-19 | Quitar de destacados (Unstar) if all are starred; otherwise, Destacar (Star) | always | [C] |
| MNU-20 | Etiqueta ▸ (Tag) (MNU-35) | always | [C] |
| | — | | |
| MNU-21 | Mover a ▸ · Copiar a ▸ (Move to · Copy to) (MNU-31) | always | [C] |
| | — | | |
| MNU-22 | Renombrar… (Rename…) (1) / Renombrar en lote… (Batch rename…) (F2) · Mover a la papelera (Move to trash) (Del) · Eliminar definitivamente (Delete permanently) (Shift+Del) | always | [C] |
| | — | | |
| MNU-23 | Extraer aquí (Extract here) | not V; the type by extension of some item contains `zip`, `tar`, `compressed`, `7z` or `rar` | [C] |
| MNU-24 | Comprimir… (Compress…) | not V | [C] |
| MNU-25 | Descifrar aquí (Decrypt here) | not V, gpg installed, some `.gpg/.pgp/.asc` file | [C] |
| MNU-26 | Comprimir y cifrar… (Compress and encrypt…) | not V, gpg installed | [C] |
| MNU-27 | Crear enlace (Create link) | not V | [C] |
| MNU-28 | Añadir a marcadores (Add to bookmarks) | T, 1 | [C] |
| | — and Git ▸ (MNU-36) | not V and inside a repository | [C] |
| | — | | |
| MNU-29 | Propiedades (Properties) (Alt+Enter) | always | [C] |

**Windows:** MNU-04, 06, 07 and 12: do not apply (virtual desktops: `IVirtualDesktopManager` does not allow launching on another one). MNU-09: «Ejecutar como administrador» (Run as administrator) on programs, with the `runas` verb.

### Submenus

- **MNU-30** [C] **Open with**: applications for the first file's type, with icon; the default carries «  (predeterminada)»; — ; «Otra aplicación…». Choosing one records it in Recent.
- **MNU-31** [C] **Move to / Copy to**: «Otro panel: <carpeta>» if there is another pane with a different path, — ; up to 5 of the recent destinations, — ; Carpeta personal, Documentos, Descargas, Música, Imágenes, Vídeos, Escritorio (Home, Documents, Downloads, Music, Pictures, Videos, Desktop); — and local bookmarks with their label; — ; «Elegir carpeta…». Omitted: folders that do not exist, the pane's, duplicates and those that are a selected item or are inside one. Tooltip = path.
- **MNU-32** [C] **Image**: Girar a la derecha, Girar a la izquierda (Rotate right, Rotate left; with « (N)» if there are several); — ; Reducir tamaño (copia) (Shrink (copy)) ▸ Máximo 3840 px (4K), Máximo 1920 px, Máximo 1280 px, La mitad (50 %) (Half); Convertir a (copia) (Convert to (copy)) ▸ JPG, PNG, WEBP.
- **MNU-33** [O] **Open on workspace**: filled when opened with `hyprctl -j activeworkspace` and `hyprctl -j workspaces` (1000 ms maximum wait each). For each workspace with id > 0 other than the current one, in order: «Escritorio N  ·  1 ventana» / «K ventanas»; — ; «Escritorio nuevo (N)» with the lowest free number. Opens there with the default application without switching workspace. **Windows:** does not apply.
- **MNU-34** [C] **Actions**: programs from the actions folder valid for all the selected items, by name; if none, «Ninguna para esto» disabled; — ; «Abrir la carpeta de acciones». They run in the pane's folder (in V, the first selected item's).
- **MNU-35** [C] **Tag**: the 7 colours, the one **all** have checked; — ; «Quitar etiqueta», enabled if some item has one.
- **MNU-36** [C] **Git** (only with git), first according to the selection and then — and the repository:

| Entry | Condition |
|---|---|
| Ver cambios (View changes) | changes on disk or in the index |
| Añadir al índice (git add) (Add to index) | untracked, changes on disk or conflict |
| Quitar del índice (Remove from index) | something in the index |
| Descartar cambios (restaurar)… (Discard changes (restore)…) | changes and no conflict |
| Resolver con mi versión · Resolver con la versión de ellos (Resolve with my version · Resolve with their version) | conflict |
| Historial… (History…) | tracked and not ignored |
| Quién cambió cada línea (blame) (Who changed each line) | the same, and a single file |
| Ignorar (añadir a .gitignore) (Ignore (add to .gitignore)) | untracked |
| Dejar de seguir (sin borrarlo) (Stop tracking (without deleting it)) | tracked and without changes |
| — | |
| Confirmar cambios (commit)… (Commit changes…) | always |
| Traer cambios (pull) · Enviar cambios (push) · Actualizar remotos (fetch) | there is some remote |
| Rama: <actual> (Branch: <current>) ▸ local branches (current checked), —, Nueva rama… (New branch…) | always |
| Guardar cambios aparte (stash) (Stash changes) | always |
| Recuperar lo guardado (stash pop) (Restore stashed) | there is something stashed |
| — · Historial del repositorio… (Repository history…) | always |
| Abrir lazygit (Open lazygit) | installed |

### Trash and admin folders, with items

- **MNU-37** [C] Trash: Restaurar; Eliminar definitivamente; — ; Propiedades (Restore; Delete permanently; — ; Properties).
- **MNU-38** [L] Admin: if T: Abrir, Abrir en pestaña nueva, Abrir en el otro panel (1). If F: Abrir una copia de solo lectura, Vista previa (1). — ; Cortar; Copiar; Pegar dentro (T, 1); Copiar ruta; — ; Copiar a ▸; — ; Renombrar… (1); Eliminar definitivamente. **Windows:** does not apply.

### Folder menu (view background, path bar or pane title)

In the Trash it only has «Vaciar papelera» (without confirmation). Elsewhere:

| ID | Entry | Condition | Port. |
|---|---|---|---|
| MNU-40 | Deshacer <operación> (Undo <operation>) (Ctrl+Z) · Rehacer <operación> (Redo <operation>) (Ctrl+Shift+Z) | disabled if there is nothing. E.g.: «Deshacer mover «foto.jpg»», «Deshacer copiar 3 elementos» | [C] |
| | — | | |
| MNU-41 | Nueva carpeta (New folder) (Ctrl+Shift+N) · Nuevo archivo vacío (New empty file) · Pegar (Paste) (Ctrl+V; disabled with no files) | not V | [C] |
| | — | not V | |
| MNU-42 | Abrir terminal aquí (Open terminal here) (Shift+F4) | not V, not admin | [C] |
| MNU-43 | Copiar ruta de la carpeta (Copy folder path) | not V | [C] |
| MNU-44 | Actualizar (Refresh) (F5) · Salir del modo administrador (Leave administrator mode) | admin only | [L] |
| MNU-45 | Reproducir la carpeta en Sonata (Play the folder in Sonata) | not V, not admin, installed | [O] |
| MNU-46 | Ver qué ocupa espacio (See what takes up space) | not V, not admin, julss.disk | [O] |
| MNU-47 | Buscar duplicados… (Find duplicates…) | not V, not admin, not remote | [C] |
| MNU-48 | Comparar con el otro panel… (Compare with the other pane…) | there is another pane with another path, and neither is V, admin or Trash | [C] |
| MNU-49 | Abrir como administrador (Open as administrator) | not V, not admin, not remote | [L] |
| MNU-50 | Git ▸ (repository part); outside one, «Crear repositorio git aquí» (Create git repository here) (`git init`) | not V, not admin, git installed | [C] |
| MNU-51 | Seleccionar todo (Select all) (Ctrl+A) | always | [C] |
| | — | | |
| MNU-52 | Vista (View) ▸ the six modes, current one checked | always | [C] |
| MNU-53 | Ordenar por (Sort by) ▸ Nombre, Tamaño, Tipo, Fecha de modificación, Permisos, Propietario; — ; Descendente; Carpetas primero | always | [C] |
| MNU-54 | Agrupar por (Group by) ▸ Sin agrupar, Tipo, Fecha de modificación | icon view | [C] |
| MNU-55 | Mostrar archivos ocultos (Show hidden files) (Ctrl+H), with check mark | always | [C] |
| | — | not V, not admin | |
| MNU-56 | Añadir carpeta a marcadores (Add folder to bookmarks) (Ctrl+D) · Propiedades de la carpeta (Folder properties) | not V, not admin | [C] |

- **MNU-90** *(Lana)* The menus of items and of the folder scroll when they are longer than the window; the arrows bring the row they reach into sight.

**Windows:** MNU-44, 45, 46 and 49: do not apply. Permissions and Owner are replaced by Attributes and Owner (`GetNamedSecurityInfo`).

### Window menu (Luna ▾ button)

- **MNU-60** [C] In order: Ventana nueva (New window) (Ctrl+N); Pestaña nueva (New tab) (Ctrl+T); Nueva carpeta (New folder) (Ctrl+Shift+N); — ; Deshacer … (Undo …) (Ctrl+Z); Rehacer … (Redo …) (Ctrl+Shift+Z), with text and state recalculated on opening; — ; Mostrar archivos ocultos (Show hidden files) (Ctrl+H, with check mark); Ir a la papelera (Go to trash); Recientes (Recent); Destacados (Starred); Ir a una carpeta… (Go to a folder…) (Ctrl+P); Conectar a un servidor… (Connect to a server…); — ; Barra superior… (Top bar…; opens MNU-70 at the cursor); Ajustes (Settings) (Ctrl+,); Atajos de teclado (Keyboard shortcuts); Acerca de Luna (About Luna).

### Other menus

- **MNU-70** [C] **Header**: section «Estilo de la barra» (Bar style): Solo iconos, Iconos y texto, Iconos juntos (Icons only, Icons and text, Icons together); section «Tamaño de los iconos» (Icon size): Pequeños, Medianos, Grandes (Small, Medium, Large); section «Botones» (Buttons) (visible ones checked): Atrás, Adelante, Carpeta superior, Buscar (Back, Forward, Parent folder, Search); — ; «Ordenar y agrupar botones…» (Order and group buttons…; Settings on the «Barra superior» page). Hiding a button keeps its place.
- **MNU-71** [C] **View mode** (status bar): the six modes with Ctrl+1…6, exclusive; — ; Iconos más grandes (Bigger icons) (Ctrl++); Iconos más pequeños (Smaller icons) (Ctrl+−); Mostrar archivos ocultos (Ctrl+H, with check mark).

## Drag and drop

- **DND-01** [C] The selection is dragged from any of the six views; it is offered as a URI list without duplicates (`file://`; `admin://` in admin folders) with copy, move and link, move by default. The view never removes rows on its own: the real change on disk does.
- **DND-02** [C] Target: folder under the cursor → inside; file → its folder; empty space → the pane's folder.
- **DND-03** [C] Within the **same view** only an unselected folder is a target; everything else is rejected. *Why:* the files are already there and the icon view repositioned them.
- **DND-04** [C] Between panes, between windows and from other applications it is accepted in all six views. *Why:* the icon view rejected what came from the other pane.
- **DND-05** [C] Modifiers read **on drop**: Ctrl+Shift → link; Ctrl → copy; Shift → move; none → move if the first item and the target are on the same disk, otherwise copy.
- **DND-06** [C] Dropping on the Trash (or inside it) sends to the trash without asking, with any modifier.
- **DND-07** [L] If source or target is admin: copy, or move with Shift; to the Trash, nothing.
- **DND-08** [C] Nothing can be dropped on a virtual place open in the pane.
- **DND-09** [C] Dropping on the sidebar: Recent → nothing; Starred → star; a tag → apply it; Trash → to the trash; another folder → copy with Ctrl or if it is another disk, otherwise move. Shift has no effect. Admin items: only to folders.
- **DND-10** [C] Only local URIs and `admin:` count; the rest is ignored.
- **DND-11** [C] Tabs and the path bar are not targets. Hovering over a folder does not open it.

**Windows:** `CF_HDROP` with `IDropSource`/`IDropTarget`; the same rule (same volume moves, another copies); Ctrl+Shift creates a shortcut. DND-07 does not apply.

## Path bar

- **PATH-01** [C] Height 36 px, with border and global radius. Content: breadcrumbs or text field; button «Conectar a un servidor (SSH, FTP, SMB…)», hidden if the bar is less than 300 px; button that toggles breadcrumbs and text («Escribir la ruta (Ctrl+L)» / «Mostrar la ruta como botones»). 18 px icons.
- **PATH-02** [C] The mode is remembered in `view/pathbarText` (default breadcrumbs). When switching to text, the field takes focus.
- **PATH-03** [C] Ctrl+L or left click on the empty part: field with the full path selected; empty in Trash and virtual places. In breadcrumb mode, it goes back to them when focus is lost or with Esc.
- **PATH-04** [C] Placeholder text: «Ruta o dirección (sftp://usuario@servidor, smb://, ftp://)».
- **PATH-05** [C] On accept, after trimming spaces and in this order: empty → nothing; `file://` → local path; `admin:` → admin folder; `recent:///`, `starred:///`, `tag:///n` → virtual place; anything else with `://` → connect; leading `~` → home folder; rest → normalised path. A file opens its folder and selects it. Focus moves to the pane.
- **PATH-06** [C] Folder completion (hidden ones included, case-insensitive). It only exists while the field has focus (*why:* it keeps a thread and folder watching). The field does not close while its list is expanded.
- **PATH-07** [C] If the field has focus, navigating does not erase what was typed.
- **PATH-08** [C] First breadcrumb and icon: virtual place → just its name; admin → «Administrador» with a padlock (leads to `admin:///`); Trash → «Papelera»; server → its description (`usuario@host (SSH)`), which leads to the mount root; home folder → «Carpeta personal»; rest → only the disk icon (leads to `/`). After that, one breadcrumb per folder, separated by a dimmed «/».
- **PATH-09** [C] The current breadcrumb is in bold and accent. Clicking one navigates to it (the current one reloads).
- **PATH-10** [C] If it does not fit (available = max(60, width − buttons − 14)):

```
ocultas = ninguna
mientras total > disponible y quede alguna antes de la última:
    ocultar la primera visible; mostrar «…» al principio
si total > disponible: quitar «…»
si total > disponible: elidir la última por la izquierda,
    texto >= 40 px, y poner su nombre completo como ayuda
«…» navega a la carpeta oculta más profunda (la madre de la primera visible); ayuda = su ruta
```

  They are always hidden from the beginning, never the current one. Measured with the applied style (the last one in bold is wider). *Test:* at 1600 px all are visible; at 420 px, «…» followed by the deepest ones in order.
- **PATH-11** [C] The breadcrumbs do not impose a width and are rebuilt in the next cycle, once per burst and only if the width or path changes. *Why:* rebuilding inside the resize deleted a breadcrumb while it was being painted and crashed.
- **PATH-12** [C] Right click anywhere on the bar, also on a breadcrumb, opens the menu of the **current folder** (MNU-40); with the field being edited, the normal text menu.

**Windows:** root = «Este equipo» (This PC) and first breadcrumb the drive (`C:`) or `\\servidor\recurso`; accept `\` and `/`, `%VAR%` and `shell:`.

## Scrolling

- **SCR-01** [C] Applies to every scrollable area of the application. With modifiers other than Shift it does not intervene. Everything moves by pixels, not by rows.
- **SCR-02** [C] Wheel with `behavior/smoothScroll` (default yes): 180 ms animation with cubic ease-out to the target. If off, normal system jump.
- **SCR-03** [C] Pixels = delta/120 × system lines per step (3 normally) × line × `behavior/wheelSpeed`/100. `línea` = scroll bar step bounded to [1, 2] text heights. *Why:* in icons and compact the step is a whole row or column and it jumped 400 px.
- **SCR-04** [C] Another step during the animation adds to the previous **target** and restarts it from the current position. The target is bounded to the scroll bar; if the change is less than 0.5 px, nothing.
- **SCR-05** [C] When starting, the final value must not be emitted for an instant (*why:* the scroll bar flickered at the destination).
- **SCR-06** [C] Touchpad (event with pixels): follows the finger × `behavior/touchSpeed`/100 (default 250), without animation, and cuts off any running one. The fractional remainder is accumulated per scroll bar so slow gestures are not lost.
- **SCR-07** [C] Speeds bounded from 25 to 500.
- **SCR-08** [C] Scroll bar choice: vertical movement → the vertical one if there is range, otherwise the horizontal one (compact view); horizontal movement → the horizontal one. Shift swaps the axes.
- **SCR-09** [C] Animations are created on the first use of each scroll bar and only consume while running.
- **SCR-10** [C] **Swipe for back/forward**: in a pane view that has nothing to scroll horizontally. The gesture's X and Y are accumulated; it fires once when |X| ≥ 100 px and |X| ≥ 2·|Y|: positive X → back, negative → forward. The rest of the gesture, inertia included, is discarded. New gesture: begin phase, or more than 300 ms since the last event.

**Windows:** wheel with `WM_MOUSEWHEEL` and `SPI_GETWHEELSCROLLLINES`; precision touchpad with `WM_POINTER`/DirectManipulation, which gives pixels and inertia.

## Status bar

- **STA-01** [C] On the left, always and in this order: sidebar, split view, view mode, terminal. 24×22 buttons with 16 px icons; toggle buttons appear checked. Tooltips: «Barra lateral (F9)», «Vista dividida (F3)», «Modo de vista: <nombre>», «Terminal (F4)». The mode button shows the current mode's icon and opens MNU-71.
- **STA-02** [C] On the right, right-aligned and without a size grip, the active pane's message. Other panes' messages are not shown.
- **STA-03** [C] Composition: base + [git] + [space]:
  - loading: «Cargando…»
  - no selection: «1 elemento» / «N elementos» (visible ones)
  - one: ««X» seleccionado»; several: «N de M seleccionados»
  - with a selection, « (tamaño)» adding only files, if greater than 0
  - one item: media data (STA-04) or «  ·  modificado » + date
  - several photos: STA-05
  - repository: «  ·  » + summary (PAN-79)
  - «  ·  X libres», as soon as it is known
- **STA-04** [C] A local image file: «4000 × 3000» (reading only the header and with the orientation applied); video: resolution · duration; audio: bitrate · duration. It is read in another thread; meanwhile, neither that nor the date is shown; if it cannot be read, the date. It is read again if the file's date changes. Not on remote, admin or unreadable items.
- **STA-05** [C] From 2 to 2000 selected, all images and in a local folder: «  ·  fotos todas del D» or «fotos del D1 al D2» (`d MMM yyyy`). Date: EXIF `DateTimeOriginal`, otherwise `DateTime`, otherwise the file's. In the background, discarding responses for another selection.
- **STA-06** [C] Date, always with time: «hoy, HH:mm», «ayer, HH:mm» or `d MMM yyyy, HH:mm` in Luna's language.
- **STA-07** [C] Action messages replace the text until the next change of selection or content; they do not expire by time. Search: «Buscando… N resultados» and «N resultados».
- **STA-08** [C] Undo and redo: «Deshecho: mover «X»» / «Rehecho: …», with « (con errores: <primero>)». Bookmarks: «Añadido a marcadores: X».

## Command line and startup

- **CLI-01** [C] `luna [ruta|uri]…`. Each path is a tab, in order; relative ones, relative to the current folder. A file opens its folder and selects it. `file://` is converted to a path.
- **CLI-02** [C] Anything else with `://` (`sftp://`, `smb://`, `admin:///etc`…) is opened when the window is shown, navigating the active pane. If there are only addresses of this kind, the session is restored first.
- **CLI-03** [C] Arguments starting with `-` are ignored, except `--chooser`: the desktop's file chooser service, without its own window. There is no `--help` or `--version`.
- **CLI-04** [L] `.desktop` file: `Exec=luna %U`, `Icon=luna`, `StartupWMClass=luna`, `StartupNotify=true`, `MimeType=inode/directory;`, categories `System;Utility;Core;FileManager;FileTools;`, action «Ventana nueva» (New window) (`Exec=luna`). Application identifier on Wayland: `luna`.
- **CLI-05** [C] Startup order: settings → language → theme → icons → window. The language must be set before building any text.
- **CLI-06** [L] The environment used to launch other applications is the original one, without variables Luna changes for itself (`QT_QPA_PLATFORMTHEME`). A non-empty `LUNA_GTK3` keeps Qt's GTK theme (specific to the Qt version). `LUNA_DEBUG` writes each context menu's data to standard error.
- **CLI-07** [O] Live theme: `~/.local/state/omarchy/current`, its `theme.name`, `~/.config/fontconfig/fonts.conf` and `~/.config/omarchy/shell.toml` are watched; 600 ms after the last change, the content of `theme.name` and the dates of `theme/colors.toml`, `fonts.conf` and `shell.toml` are compared; only if they differ is everything reloaded. *Why:* that folder also changes when the wallpaper rotates, and the theme is copied file by file.
- **CLI-08** [C] On exit, listings and thumbnails are stopped, the task queue is drained and it waits up to 3000 ms.
- **CLI-09** [C] In-memory cache of scaled images: 64 MB (*why:* with 10 MB, scrolling through photos rescaled them).

**Windows:** CLI-04: registry `HKCU\Software\Classes\Directory\shell` and `AppUserModelID`, with New window in the Jump List. CLI-06: does not apply. CLI-07: `WM_SETTINGCHANGE` (`ImmersiveColorSet`) and accent colour from `UISettings`. `--chooser` does not apply (there is no portal).

### Doubts and possible bugs

Windows and session:
- **Repeated conflicts with several windows**: each window listens to all jobs, so it shows its row, its conflict dialog (one after another; the last answer wins) and its error notice. `src/mainwindow.cpp:413`, `927-946`. In the new version: only the window that started the job.
- Windows from Ctrl+N are not destroyed when closed (only the first one is): they stay in memory and keep responding to jobs. `mainwindow.cpp:255`, `978`; `main.cpp:187`.
- The conflict dialog has two reject buttons, so Esc probably does nothing. `mainwindow.cpp:936-939`.
- F6, switching tabs or closing the split do not update the status message, nor the tab text when the active pane changes: the previous one remains until the next navigation or selection. `mainwindow.cpp:74`, `517-522`, `539`.
- Several remote URIs on the command line all navigate the same pane: the last one to connect wins. `main.cpp:189`.
- `luna recent:///` or `starred:///` are treated as a server, although the path bar does accept them. `main.cpp:175`.

Pane:
- «Vaciar papelera» from the context menu does not ask for confirmation; the bar button does. `pane.cpp:2243` versus `317`.
- Compress uses only the names and the pane's folder: it fails with items from subfolders (tree, columns, search results). `pane.cpp:1743-1756`.
- If the external program does not start (`7z`, `bsdtar` not installed) no notice arrives: «Comprimiendo…» stays. The same happens with the image queue. `pane.cpp:1755`, `1781`, `1309`.
- Compressing a folder with a dot («v1.2») proposes «v1». `pane.cpp:1735`.
- Deleting inside the Trash deletes the `.trashinfo` without waiting for the deletion to succeed. `pane.cpp:1656`.
- «Papelera» is only the root of the personal trash: in its subfolders the normal menus appear. `pane.cpp:659`.
- In admin «Subcarpetas» is hidden, but Enter and «Contenido» still launch a local search that cannot find anything. `pane.cpp:487-501`.
- With «Subcarpetas» on, clearing the text leaves the previous results. `pane.cpp:472-480`.
- In List and Tree, search results do not show their location (the Type column is hidden). `pane.cpp:391-392`.
- Horizontal Ctrl+wheel (without a vertical component) zooms out, and with a touchpad it changes one level per event. `pane.cpp:2427`.
- Dropping on the sidebar ignores Shift and Ctrl+Shift, unlike the pane. `mainwindow.cpp:410`.
- Archive types are detected by searching for text fragments: an `.epub`, or a folder called «x.zip», offer «Extraer aquí». `pane.cpp:2159`.
- Alt+Enter without a selection in a virtual place opens Properties of a path that does not exist. `mainwindow.cpp:1011-1015`.
- The Git submenu runs several git commands synchronously (up to 3 s each) before opening: it contradicts «la interfaz nunca se bloquea» (the interface never blocks). `gitmenu.cpp:42-54`.

Path bar:
- `~usuario` is interpreted as home folder + «usuario». `pathbar.cpp:135`.
- A typed relative path stays relative to the process's working folder, not to the open folder. `pathbar.cpp:137`.

Differences with `docs/SPECIFICATION.md` (the code wins here): below 560 px only Forward is hidden, not Split (WIN-06 there); right click on a breadcrumb opens the current folder's menu, not the breadcrumb's (NAV-05); batch rename no longer uses only the `#` pattern (OPS-06); «Reproducir en Sonata» only appears on folders, not on audio (OPN-06).

# F. Preview, properties and integrations

## Preview (PRV)

### Window and keyboard

- **PRV-01 [C]** Opened with Space on the view and with the «Vista previa» (Preview) entry (key shown: Space) in the administrator menu. There can only be **one** open in the whole process: if there already is one, the command does nothing. It is not modal.
- **PRV-02 [C]** Initial item: the current one if it is selected; otherwise, the first of the selection; with no selection nothing opens.
- **PRV-03 [C]** Window title: «Vista previa». Initial size: 70 % of the width and 80 % of the height of the owner window, with a minimum of 520 × 400 (without an owner it starts from 1000 × 700). Margins 14/12/14/10, spacing 4.
- **PRV-04 [C]** From top to bottom: name (bold, 15 px, selectable with the mouse, full path in the tooltip), dimmed line, content (takes all the remaining space), player (hidden except for audio), data (centred, dimmed, with line wrapping), hint (11 px, dimmed, centred).
- **PRV-05 [C]** The name and the dimmed line do not impose a minimum width. *Why:* long names widened the window.
- **PRV-06 [C]** Dimmed line, joined with «  ·  » (two spaces on each side): description of the MIME type; size (files only); «modificado » + date in the application's format (if there is a valid date). If the name is empty (root) the title is the path.
- **PRV-07 [C]** Normal hint: «←/→ anterior y siguiente  ·  Intro abrir  ·  Espacio o Esc cerrar». With a snippet playing, «P pausa  ·  » is prepended.
- **PRV-08 [C]** Keys:
  - Space, Esc: close.
  - ← or ↑: previous; → or ↓: next. The selection of the view underneath **moves with them** (only the new item remains selected, and the view scrolls to it). In tree/list views the visible order is followed (including expanded children); in the others, row ±1. At the ends nothing happens and the current item stays. There is no wrap-around.
  - PgUp/PgDn: with a document of more than 1 page, page ±1 without going past the ends; otherwise, scrolls the plain text or an archive's tree by one page.
  - P: play/pause, only if the player is visible.
  - Enter (both): stops the sound, opens the shown file with its default application and closes.
- **PRV-09 [C]** Text, Markdown, tree and play button **do not take focus**: keys always walk through the folder; wheel and mouse act on the content.
- **PRV-10 [C]** On resize, the already decoded image is readjusted (the PDF is not read or rendered again). It is never enlarged beyond its decoded size.
- **PRV-11 [C]** In administrator folders the preview is of a read-only copy, files only and without ←/→ (see ADM-30).

### Loading

- **PRV-12 [C]** Everything that decodes runs off the UI thread. Each load increments a request number; a result is only applied if the window is still alive and its number is the current one. Turning the page and loading another file also increment it.
- **PRV-13 [C]** When the file changes, everything is cleared immediately: image, data, text, page = 0, pages = 0; the sound is cut and the player hidden; the normal hint comes back.
- **PRV-14 [C]** Target box for decoding: (max(64, width−28), max(64, height−120)) × screen scale.
- **PRV-15 [C]** Decision order (the first that matches wins):
  1. Folder.
  2. `image/*` that the image reader can read.
  3. `application/pdf`.
  4. `video/*` or `audio/*`.
  5. Office document (PRV-24). It goes before archives because docx/odt are zip.
  6. Archive (PRV-31).
  7. Markdown (`text/markdown` or derived) of ≤ 512 KiB.
  8. Text (PRV-40).
  9. Type icon at 160 × 160.
- **PRV-16 [C]** The type is obtained by name and content, and «derivado» (derived) means inheritance in the MIME database (e.g. EPUB, CBZ, JAR inherit from zip and show up as archives).

### By type

- **PRV-17 [C]** **Folder:** 160 × 160 icon and, in the background, direct count including hidden ones: «1 elemento» / «N elementos».
- **PRV-18 [C]** **Image:** applies the EXIF orientation; if it exceeds the box, it is decoded already reduced keeping the aspect ratio. Data: «ANCHO × ALTO» (WIDTH × HEIGHT) of the original file (before rotating).
- **PRV-19 [C]** **PDF:** the current page is rendered with graphics and text antialiasing, at dpi = 72 × min(boxWidth/pageWidth, boxHeight/pageHeight) (it does enlarge small pages). Data, only if there is more than one: «Página N de M  ·  RePág/AvPág para pasar».
- **PRV-20 [C]** Unreadable PDF, password-locked, without pages or without an image: type icon and «No se puede mostrar (¿protegido?)».
- **PRV-21 [C]** **Video/audio:** icon instantly; then frame or cover art and, separately, the data. If there is no image, the icon stays.
- **PRV-22 [L]** Frame: `ffmpegthumbnailer -i <ruta> -o <tmp>/luna-preview-XXXXXX.png -s <mín(lado mayor de la caja, 1600)> -c png -t 15%`, 15 s cap; if it expires or exits with code ≠ 0 it is killed and there is no image. The temporary file is always deleted.
- **PRV-23 [C]** Data on one line «etiqueta: **valor**» (label: value) joined with «  ·  » and escaped. Only these labels, in the order they come out of PRO-30 and the first occurrence of each: Título, Artista, Álbum, Duración, Resolución, Códec, Fotogramas por segundo, Canales, Frecuencia de muestreo, Tasa de bits (Title, Artist, Album, Duration, Resolution, Codec, Frames per second, Channels, Sample rate, Bitrate) (in a video, the codec is the video's).

### Office documents

- **PRV-24 [C]** They are: MIME starting with `application/vnd.openxmlformats-officedocument.`, `application/vnd.oasis.opendocument.`, `application/vnd.ms-word`, `application/vnd.ms-excel` or `application/vnd.ms-powerpoint`; and exactly `application/msword`, `application/rtf`, `text/rtf`.
- **PRV-25 [C]** Steps: icon → if there is a cached PDF it is used and done → otherwise, the embedded thumbnail is shown (first that exists and decodes of `docProps/thumbnail.jpeg`, `docProps/thumbnail.jpg`, `docProps/thumbnail.png`, `Thumbnails/thumbnail.png`; read cap 8 MiB) → it is converted to PDF and then behaves like a PDF with pages. The thumbnail does not replace a PDF that arrived earlier.
- **PRV-26 [C]** Texts: «Preparando las páginas con LibreOffice…»; without `soffice`: «Instala LibreOffice para ver las páginas»; failure: the first 200 characters of its stderr, or «LibreOffice no pudo abrirlo»; more than 120 s: it is killed, «LibreOffice tardó demasiado.».
- **PRV-27 [C]** Command: `soffice -env:UserInstallation=file://<caché>/luna/office/profile --headless --norestore --nolockcheck --convert-to pdf --outdir <caché>/luna/office/convert-XXXXXX <ruta absoluta>`. *Why* an own profile: not to clash with an open LibreOffice.
- **PRV-28 [C]** Conversions **one at a time** (LibreOffice locks its profile). When its turn comes, if the user is already on another file, it is skipped; a conversion already started finishes and stays cached.
- **PRV-29 [C]** Cache: `<caché de usuario>/luna/office/<sha1 hex de "rutaAbsoluta|tamaño|mtime en ms">.pdf`. The PDF is renamed from the temporary file. After saving, if the total exceeds 300 MiB, the oldest by mtime are deleted.
- **PRV-30 [C]** View thumbnails never launch LibreOffice: they use the embedded image or an already cached PDF.

### Archives

- **PRV-31 [C]** Types (or derived): `application/zip`, `x-tar`, `x-compressed-tar`, `x-xz-compressed-tar`, `x-zstd-compressed-tar`, `x-bzip2-compressed-tar`, `x-bzip-compressed-tar`, `x-7z-compressed`, `vnd.rar`, `x-rar`, `x-cd-image`, `java-archive`, `vnd.debian.binary-package`, `x-rpm`.
- **PRV-32 [C]** «Leyendo el contenido…» with the icon; it is listed without extracting up to **50,000** entries. Normalised paths: without repeated leading `./` or `/`, without trailing `/`; «» and «.» are omitted.
- **PRV-33 [C]** Tree with columns Name (stretching), Size (right-aligned), Modified; sortable by clicking the header; initially by Name ascending. Order: folders before files; by name case-insensitively; by size in bytes (tie: name); by date numerically. (When sorting descending, «carpetas primero» (folders first) is also reversed.)
- **PRV-34 [C]** Intermediate folders are created even if the archive does not list them. A folder's size is the recursive sum of its files. Each file's icon according to its extension. Encrypted entry: name + «  🔒». If there is only one root item, it is shown expanded.
- **PRV-35 [C]** Data: «1 archivo»/«N archivos»  ·  «1 carpeta»/«N carpetas»  ·  «X sin comprimir»  [·  «solo los primeros N» if truncated]  [·  «🔒 con contraseña»], and on another line «Doble clic abre un archivo sin extraer el resto».
- **PRV-36 [C]** Without entries: if encrypted, «Comprimido cifrado: hace falta la contraseña para ver su contenido»; otherwise, «No se puede leer el contenido.» + line break + the library's message. An empty archive gives this same message.
- **PRV-37 [C]** Double click on a file: «Extrayendo «X»…», only that file is extracted to a private folder (see PRV-38) and opened with its default application; it then shows «Abierto «X» (copia temporal)». The preview does not close. Failure: «No se pudo extraer: <motivo>» (own reasons: «no hay sitio para la copia temporal», «Está cifrado: hace falta la contraseña.», «No está en el comprimido.»); the half-made copy is deleted. If the user has moved to another file in the meantime, the copy is made but not opened. Double click on a folder: only expands.
- **PRV-38 [C]** Private folder: `<caché>/luna/members/XXXXXX` (6 random characters, 0700); `<caché>/luna` and `members` are also set to 0700. Before creating, those older than 1 day are deleted (without following links). File name: last segment of the internal path; if it is «», «.» or «..», «archivo». *Why:* prevent escaping from the folder.

### Text

- **PRV-39 [C]** Formatted **Markdown**; links open in the browser.
- **PRV-40 [C]** **Text:** derived from `text/plain`, `application/json`, `xml`, `javascript`, `x-shellscript`, `toml`, `x-yaml`, `x-desktop`, `sql` (all `application/`). Theme monospace font, no line wrapping, read-only, UTF-8.
- **PRV-41 [C]** At most 524,288 bytes are read; if the file is larger, «\n\n… (solo los primeros 512 KB)» is appended. If what was read contains a 0 byte it is not text and the icon is shown. Markdown larger than 512 KiB is shown as plain text.

### Song snippet

- **PRV-42 [C]** With the setting `behavior/previewAudio` (default yes) and `audio/*`, it plays on its own on opening and when moving to another song. With the setting off there is no player and no P.
- **PRV-43 [C]** 30 s snippet: if the duration > 32 s, start = duration/2 − 15; otherwise, start = 0. Length = min(30, duration − start); if the duration is unknown, 30.
- **PRV-44 [C]** Linear fade-in of 0.25 s and linear fade-out of min(2 s, length/4).
- **PRV-45 [C]** Decoding to stereo float 32 at the file's sample rate. Only the best audio stream is decoded; after seeking, samples are discarded up to the exact instant.
- **PRV-46 [C]** Decoder thread → lock-free ring buffer of 262,144 samples (~2.7 s at 48 kHz stereo) → real-time audio callback. The thread sleeps between refills (nap = 500 ms × capacity/(2 × sample rate), between 20 and 1500 ms): it wakes up about once per second. When finished, no thread or stream remains.
- **PRV-47 [C]** Closing or switching file **never waits**: the last block is faded (~20 ms, maximum wait 12 × 8 ms) and teardown happens in another thread. *Why:* a song on slow SFTP may still be opening, and cutting abruptly makes a click.
- **PRV-48 [L]** PipeWire output: node `luna-preview`, application «Luna», id and icon `luna`, role Music, category Playback, latency `1024/<frecuencia>`, automatic connection.
- **PRV-49 [C]** Player: 32 × 32 button (26 icon), 4 px bar (0–1000, no text) and time «pos · fragmento ini–fin» with `m:ss` relative to the song («1:47 · fragmento 1:32–2:02»). Refreshed every 250 ms only while playing. It appears when playback starts, not before.
- **PRV-50 [C]** Tooltips: for the button «Pausa (P)», «Seguir (P)», «Escuchar otra vez (P)» (when finished; repeats the snippet from the start); for the bar «Fragmento de m:ss a m:ss». If it fails, the player hides without a message.
- **PRV-51 [C]** Audio is optional at build time: without it, the preview works the same without the player and the setting does not appear.
- **PRV-60 [C]** *(Lana)* Code in colour: the preview of a code file (found by its extension, its whole name such as `Makefile`, or its first line such as `#!/bin/sh`) and a Markdown code block (by the word after its fence) are coloured by the grammars `bat` knows (syntect with two-face, ~200 languages, pure-Rust regular expressions). Only what each piece is comes from the grammar (comment, string, escape, number, constant, keyword, operator, function, type, tag, attribute, invalid); the colours are the theme's (`fg_dim` italic for comments, green, cyan, orange, magenta, blue, yellow, red), so code follows the theme and Noctalia. The text shows at once and its colours follow; a plain text file stays plain. Coloured up to 5,000 lines, 256 KB, or the first line longer than 4,000 characters; plain after that.
- **PRV-61 [C]** *(Lana)* Markdown in the theme's colours: headings by level (accent, blue, cyan, green, yellow, magenta), the first two underlined; `code` in orange on a tint; links in the accent; code blocks framed, with their language in the corner; quotes tinted with an accent bar; list bullets and numbers in the accent; task lists as boxes (ticked ones filled in the accent); table headers in the accent, each cell wrapping at its share of the width (never under 120 px); rules as a thin line. What is still wider than the room (a long code line, a table of many columns) scrolls sideways: it never widens what holds it.
- **PRV-62 [C]** *(Lana)* A picture in the Space window can be looked at closer (in the pane with the mouse only, PRV-75). It opens fitted (PRV-10), and every file starts fitted again; the fit follows the window. The view only: the file is never touched.
- **PRV-63 [C]** *(Lana)* Zoom: the wheel or a pinch over the picture zooms at the pointer, keeping the point under it in place (a notch ≈ 1.25×); **+** (or **=**) and **−** a step of 1.25 at the middle; **0** fits; **1** is 100 % (one pixel of the file per pixel of the screen); a double click goes from the fit to 100 % at the pointer and back. From the fit (never smaller) to 1600 %. A line of help over PRV-08's: «Rueda o +/− zoom · doble clic 100 % · 0 ajustar · R girar».
- **PRV-64 [C]** *(Lana)* Moving: when larger than the room, the picture is dragged with the mouse (the hand as pointer); it stops at its edges and never leaves a gap on a side larger than the room; a side smaller than the room stays in the middle.
- **PRV-65 [C]** *(Lana)* **R** turns the view a quarter to the right, **Shift+R** to the left; the zoom is kept and the place moved to is forgotten. On top of the EXIF orientation, which is applied already (PRV-18).
- **PRV-66 [C]** *(Lana)* While zoomed, a badge in the top right corner says how large («150 %»). When the scale asks for more than the picture decoded for the window, the whole file is decoded once on a thread (as large as a texture may be, at most 16,384 a side, and within the decoder's memory limit) and takes its place; if the preview moved on meanwhile, it is for nobody (PRV-12).
- **PRV-80 [C]** *(Lana)* A PDF in the Space window (and an office document once LibreOffice made its PDF, PRV-25) is shown whole: after the first page (PRV-19), `pdfinfo` gives the size of every page (up to 5,000), and the pages are laid one under another at the width of the window, 12 points apart, on white paper with a soft shadow; the wheel scrolls through them.
- **PRV-81 [C]** *(Lana)* The page in the middle of the view is the page shown: «Página N de M» under it (PRV-19's text) follows it. **RePág**/**AvPág** go to the top of the page before or after. With more than one page, a strip of small pages (72 points wide, their number in the corner) is on the left; a click on one goes to it; the page shown is framed in the accent and kept in sight in the strip. Each small page is a button named «Página N» for screen readers.
- **PRV-82 [C]** *(Lana)* Only the pages in sight, and one on each side, are drawn (`pdftoppm` at the width they are shown, at most 24 million pixels a page and as large as a texture may be), the nearest first and at most three at a time, small pages after the large ones; a page is drawn again when the width changes by more than a sixth. Pages more than four away (one, when they are wider than 2,000 pixels; small ones more than forty) are let go. Until a page arrives its number stands in its place; one that cannot be drawn is not asked for again.
- **PRV-83 [C]** *(Lana)* **Ctrl+F** opens a bar over the pages: a box «Buscar en el documento», ▲ ▼, and «N de M», «Sin resultados», «Leyendo el texto…» or «Este documento no tiene texto». The words and their boxes come from `pdftotext -bbox-layout` once per document (up to 64 MB of it); the search ignores case, may run over several words, and keeps up to 5,000 hits. The first hit from the page shown on is gone to, a third of the way down the view; **Intro** goes to the next, **Mayús+Intro** to the one before, round at the ends. Every hit is marked in highlighter yellow, the one in force in orange with a frame (the paper is white whatever the theme). **Esc** closes the bar, not the preview; while typing, the keys are the box's.
- **PRV-85 [C]** *(Lana)* A PDF is looked at closer or farther, from 25 % to 500 % of the width of the window: **Ctrl+wheel** or a pinch at the pointer, **+** and **−** about the middle (steps of 1.25), **0** back to the width. What was there stays there, also when the window is made wider. While it is not 100 %, a badge in the top right corner says how much, and a page wider than the window scrolls sideways too.
- **PRV-86 [C]** *(Lana)* Text is selected by whole words, whose boxes are the only ones poppler gives: a drag from one place to another, over several pages if need be and scrolling by itself past an edge; a double click takes the word, a triple click its line, **Shift**+click goes on up to there, **Ctrl+A** all of it, a click none. Each line selected is marked in blue, whatever the theme. A finger scrolls instead.
- **PRV-87 [C]** *(Lana)* **Ctrl+C**, or «Copiar» in the menu of the right button (with «Seleccionar todo»), copies the text selected with its lines as they are in the document.
- **PRV-84 [C]** *(Lana)* The pane (PRV-70) keeps showing the first page only. Without poppler's programs nothing of this appears (PRV-20).
- **PRV-70 [C]** *(Lana)* Preview pane: on the right of the view (inside the sidebar when that is on the right too), shown and hidden with **F11** and a button with the «info» icon after the terminal's in the status bar (tooltip «Panel de vista previa (F11)»); `view/previewPane` (default no). Resizable from 240 to 600 px, default 340; the width is kept in `view/previewPaneWidth` when the mouse is let go.
- **PRV-71 [C]** *(Lana)* It follows the selection once it has stayed on one item for 150 ms, so walking with the arrows does not read every file on the way; the same item changed on disk (date or size) is read again. Its loads are requests of their own (PRV-12), apart from the Space window's: both can be open, each on its own item.
- **PRV-72 [C]** *(Lana)* What it shows: the item of PRV-02 (the current one if selected, else the first). With nothing selected, «Elige un archivo para verlo aquí»; with several, «N elementos seleccionados» and the size of their files. Nothing in an administrator's folder (PRV-11).
- **PRV-73 [C]** *(Lana)* Its content: the name (bold, wrapped, path as tooltip), the dimmed line of PRV-06, then what the Space window shows (PRV-15 to 41, 60, 61) and the data of PRV-04 at the bottom; no player and no hint.
- **PRV-75 [C]** *(Lana)* A picture zooms and moves in the pane with the mouse as in the Space window (PRV-63, 64, 66): wheel or pinch at the pointer, double click for 100 % and back, drag. It does not turn, which is a key's.
- **PRV-76 [C]** *(Lana)* The tree of an archive in the pane is sorted by its titles and opens a member with a double click, as in the Space window (PRV-33, 37). Under 400 px wide the dates are left out, so that the names can be read.
- **PRV-74 [C]** *(Lana)* It never takes the keyboard and never plays a song (CLP is the Space window's).

**Windows:** shared WASAPI instead of PipeWire; FFmpeg also for the frame (instead of `ffmpegthumbnailer`); `soffice.exe` located via the registry or «Archivos de programa» (Program Files); cache in `%LOCALAPPDATA%\luna`; private folders with a user-only ACL. Types by extension and signature (own MIME table: there is no shared-mime-info).

## Properties (PRO)

### Window

- **PRO-01 [C]** Alt+Enter (selection, or the current folder if there is none) and «Propiedades» (Properties) in the menus. It does not open if there are administrator paths (Alt+Enter does nothing in that folder). Non-modal; there can be several. 500 × 600.
- **PRO-02 [C]** Title: «Propiedades de «X»» or «Propiedades de N elementos». «Cerrar» (Close) button at the bottom right. Changes apply immediately: there is no OK/Cancel and no undo.
- **PRO-03 [C]** Tabs in order: General; Permissions; Metadata (only one `image/*`, `video/*` or `audio/*` file); Open with (only one file that is not a folder).
- **PRO-04 [C]** All values can be selected with the mouse and wrap.

### General

- **PRO-05 [C]** Header: thumbnail up to 96 × 96 (if the type supports it and it is already available) or a 64 × 64 icon. With one item, a field with the name (font ×1.15) and below «descripción  ·  mime». With several, «**N elementos**».
- **PRO-06 [C]** Renaming from the field when pressing Enter or losing focus: spaces are trimmed; if it ends up empty, unchanged or contains `/`, nothing is done; if the destination exists or the rename fails, the previous name comes back without a message; if it succeeds, the title changes. It never overwrites.
- **PRO-07 [C]** Rows, in order (labels right-aligned):
  1. «Tamaño:» always. «calculando…» and then PRO-08.
  2. Only with one item: «Ubicación:» (link that opens the containing folder); «Enlace a:» if it is a symbolic link; «Ubicación original:» if it is in the trash; «Creado:»; «Modificado:»; «Último acceso:»; «Dimensiones:» «W × H píxeles» if it is a readable image.
  3. «Espacio libre:» «X de Y en <volumen>», of the volume containing the first item.
- **PRO-08 [C]** Recursive size in the background, abandoned on close: «3,4 MB  (3.412.345 bytes)» (the locale's thousands grouping). If there are folders, a second line «F archivos, D carpetas»; with a single item, D does not count the folder itself. Includes hidden ones. Symbolic links count as a 0-byte file and are not followed.
- **PRO-09 [C]** Dates: `dddd, d 'de' MMMM 'de' yyyy, HH:mm:ss` in the interface language; if unknown, «desconocida».

### Permissions

- **PRO-10 [L]** «Propietario:» text; «Grupo:» drop-down with the user's groups (max. 128) plus the file's current one at the start if it is not there. Changing it does `chown(-1, grupo)` immediately on all selected items (not recursive).
- **PRO-11 [L]** Grid Owner/Group/Others × Read/Write/Execute (the last column is called «Acceso» (Access) for **one** folder). Bit for row r, column c: `0400 >> (3r + c)`. Each checkbox applies only its bit.
- **PRO-12 [L]** Except with a single folder: checkbox «Permitir ejecutar el archivo como un programa» (Allow executing the file as a program), checked if 0100 is set. On check: x wherever the **first** item has r, plus always 0100 (`((modo & 0444) >> 2) | 0100`). On uncheck: removes 0111.
- **PRO-13 [L]** «Especiales» (Special) section: «Establecer UID (setuid)», «Establecer GID (setgid)», «Bit pegajoso (sticky): solo el dueño puede borrar».
- **PRO-14 [L]** «Valor octal:» 3 or 4 digits `[0-7]`, monospace, 80 px; always shows 4 digits. Applied when pressing Enter or losing focus: sets those bits and clears the rest of 07777.
- **PRO-15 [L]** A single folder: checkbox «Aplicar también a todo lo que contiene / (a los archivos no se les añade ejecución)» (Also apply to everything it contains / (execute is not added to files)). It affects the changes made **after** checking it, not the act of checking it.
- **PRO-16 [L]** Apply: `nuevo = ((actual & 07777) | poner) & ~quitar`. In the recursion, for anything that is not a folder `poner &= ~0111` (x is not added, but any x they had is kept unless removed). Symbolic links are always skipped. Includes hidden ones.
- **PRO-17 [L]** After applying, the first item's permissions are re-read and everything is refreshed: if it failed, the checkboxes revert on their own; there is no message.
- **PRO-18 [L]** With several items, the first one's permissions are shown. If the user is neither its owner nor root, everything is disabled and «Solo el propietario puede cambiar los permisos.».

**Windows:** Read/write/execute, octal, setuid and sticky do not apply. Equivalent: Read-only, Hidden, System attributes and owner/ACL (with a button to the system security sheet, `SHObjectProperties`). «Espacio libre» with `GetDiskFreeSpaceEx`.

### Metadata

- **PRO-19 [C]** «Leyendo metadatos…» and reading in the background; if there is nothing, «Este archivo no tiene metadatos legibles.». Sections with a title and «etiqueta: valor» rows are shown. **A row with an empty value or a section without rows is never shown.**
- **PRO-20 [C]** Image → section «Imagen» (Image) (Format in uppercase; Dimensions «W × H píxeles»; Frames if it is animated and has more than 1) and then the EXIF ones. Audio/video → PRO-30.
- **PRO-21 [C]** EXIF «Cámara» (Camera): Camera (make + model; if the model already starts with the make, case-insensitive, only the model; without a model, the make), Lens (`Photo.LensModel`), Software (`Image.Software`).
- **PRO-22 [C]** EXIF «Toma» (Shot): Photo date (`DateTimeOriginal`, format `yyyy:MM:dd HH:mm:ss` → `d 'de' MMMM 'de' yyyy, HH:mm:ss`; if not understood, as is), Exposure (`ExposureTime`), Aperture (`FNumber`), ISO (`ISOSpeedRatings`), Focal length (`FocalLength`), 35 mm equivalent focal length (`FocalLengthIn35mmFilm`), Flash, White balance, Orientation. The values are exiv2's «impresos» (printed) values; «» and «(0)» are omitted.
- **PRO-23 [C]** Orientation (EXIF 1–8): normal; flipped horizontally; rotated 180°; flipped vertically; transposed; rotated 90° (vertical); transverse; rotated 270° (vertical).
- **PRO-24 [C]** EXIF «Ubicación» (Location), if there are latitude and longitude: Coordinates «lat, lon» with 6 decimals, link to `https://www.openstreetmap.org/?mlat=LAT&mlon=LON#map=16/LAT/LON`; Altitude. Degrees = d + m/60 + s/3600, negative with reference S or W.
- **PRO-25 [C]** A failure of the EXIF library is ignored (no section).

### Audio and video

- **PRO-30 [C]** Bounded reading: probe max. 2 MiB and analysis max. 2 s. *Why:* files on slow SFTP. If it cannot be opened or analysed: no section (a text file called `.mp4` gives nothing).
- **PRO-31 [C]** Embedded cover art (stream marked as attached picture) **is not video**.
- **PRO-32 [C]** Tags case-insensitive, from the container and, if missing, from the first audio stream. *Why:* Ogg (Vorbis, Opus, FLAC) stores them in the stream.
- **PRO-33 [C]** «General» section, in order: Title, Artist, Album, Album artist (`album_artist`), Track, Genre, Year (`date`, otherwise `year`; **only without video**), Composer, Container, Duration, Total bitrate, Encoding date (only with video, `creation_time`, local time, if the year > 1970), Application (`encoder`, otherwise `encoded_by`), Comment.
- **PRO-34 [C]** Track: `3/12` → «3 de 12»; if there is no slash, total from `tracktotal` or `totaltracks`; empty total or «0» → just the number.
- **PRO-35 [C]** Container: mov family → «QuickTime» if the extension is `mov`, «3GP» if `3gp`, otherwise «MPEG-4»; matroska → «WebM» if `webm`, otherwise «Matroska»; mp3 MP3, flac FLAC, ogg Ogg, wav WAV, asf «ASF (Windows Media)», avi AVI, mpegts MPEG-TS, mpeg MPEG-PS, aac «ADTS (AAC)», flv «Flash Video», aiff AIFF, ape «Monkey's Audio», wv WavPack, amr AMR, dsf «DSD (DSF)»; other: FFmpeg's long name.
- **PRO-36 [C]** Duration: rounded to the second, `m:ss` or `h:mm:ss`. Bitrate: ≥ 1e6 bit/s → «N.N Mb/s»; less → «N kb/s» (integer).
- **PRO-37 [C]** «Vídeo» section (or «Vídeo 1», «Vídeo 2»… if there are several): Codec; Resolution «W × H»; Aspect ratio; Frames per second (5 significant digits: «25», «23.976»); Bitrate (from the stream or Matroska's `BPS` tag); Colour depth «N bits»; HDR; Duration.
- **PRO-38 [C]** Aspect: width × height corrected by the pixel aspect ratio and simplified; «16:9» if the denominator ≤ 16, otherwise «2.39:1» (2 decimals). *Why:* 1920 × 804 gave «160:67».
- **PRO-39 [C]** HDR: PQ → «HDR10 (PQ)»; HLG → «HLG»; with Dolby Vision → «Dolby Vision» or «Dolby Vision, <lo anterior>».
- **PRO-40 [C]** «Audio» section (numbered if there are several): Codec; Channels («1 (mono)», «2 (estéreo)», number); Sample rate in kHz with 4 significant digits («44.1 kHz», «96 kHz»); Bitrate (if the stream does not give it and it is the only audio without video, the file's); Depth «N bits» (only if known or the codec is lossless); Language.
- **PRO-41 [C]** «Subtítulos» (Subtitles) section, row «Pistas» (Tracks): languages separated by «, »; without language, the codec name.
- **PRO-42 [C]** Codec name: H.264 (AVC), H.265 (HEVC), H.266 (VVC), AV1, VP8, VP9, MPEG-4 Visual, MPEG-2, MPEG-1, ProRes, Theora, Motion JPEG, AAC, MP3, MP2, FLAC, Opus, Vorbis, ALAC, AC-3, E-AC-3, Dolby TrueHD, DTS, WMA (v1 y v2), WMA Pro, WMA Lossless, WavPack, Monkey's Audio, AMR, SubRip, ASS, PGS, MP4 Timed Text, VobSub, WebVTT; `pcm_*` → PCM; other → short name in uppercase. « · <perfil>» is appended if known (not for PCM).
- **PRO-43 [C]** Language: ISO code → name in its own language («français», «English»); Spanish always «español»; empty or `und` → nothing; unknown → the code. *Why:* the library gave «American English» and «español de España».

### Summary in the status bar

- **PRO-44 [C]** One selected local file of > 0 bytes: image «W × H» (swapped if EXIF rotates it 90°), video «W × H · duración», audio «tasa · duración»; if one piece of data is missing, only the other. It replaces the modification date. While reading, neither one nor the other is shown (avoids a flicker); if it cannot be read, the date appears. Cache key: path + mtime. Not on remote or administrator paths.
- **PRO-45 [C]** Between 2 and 2000 items, all images: «fotos » + «todas del 3 mar 2024» or «del 3 mar 2024 al 9 ene 2025» (`d MMM yyyy`). Date of each: EXIF `Photo.DateTimeOriginal`, otherwise `Image.DateTime`, otherwise mtime. Not on remote or administrator paths.

### Open with

- **PRO-46 [C]** «Aplicación predeterminada para «<descripción>» (<mime>):», list of applications for the type with 26 px icons; the default carries «  ✓ predeterminada» and appears selected.
- **PRO-47 [C]** «Establecer como predeterminada» (Set as default) (main button) acts on the selected one and updates the marks; with no selection it does nothing. «Otra aplicación…» opens the application chooser; the chosen one **becomes the default directly** and is added to the list if it was not there.

**Windows:** the default cannot be set by a program (protected UserChoice): list with `SHAssocEnumHandlers` and, to change it, open the «Abrir con» (Open with) dialog (`SHOpenWithDialog`) or `ms-settings:defaultapps`.

## Git (GIT)

### Detection, marks and summary

- **GIT-01 [C]** Repository = first ancestor folder containing `.git` (folder or file). It is not looked for in virtual views, paths that are not `/…` or under `/run/user/` (remotes). Without `git` on the PATH (checked once) there is nothing git-related in the interface.
- **GIT-02 [C]** Status: `nice -n 10 git -C <carpeta> status --porcelain=v1 -z -b --untracked-files=normal -- .`, with `LC_ALL=C` and `GIT_OPTIONAL_LOCKS=0`. One at a time; a change during its execution requests another when it finishes; if the folder has changed it is discarded and repeated.
- **GIT-03 [C]** It is relaunched on entering the folder and, grouped over 700 ms, when `.git/index` or `.git/HEAD` change (only if `.git` is a folder) or when items appear/disappear (not during a search).
- **GIT-04 [C]** Mark per item of the folder (changes inside a subfolder mark the subfolder): `c` conflict (contains `U`, or `AA`, `DD`), `n` new (`??` or index `A`), `m` modified (the rest). Priority c > m > n. For `R`/`C` the next `-z` field is the old name and is skipped.
- **GIT-05 [C]** Summary in the status bar: «rama ↑A ↓B  ·  sin cambios | 1 cambio | N cambios». `No commits yet on X` → X; `HEAD (no branch)` → «sin rama». ↑/↓ only if ahead/behind. N counts the `status` lines from the current folder downwards, not of the whole repository. If git fails: no marks or summary.

### Running commands

- **GIT-06 [C]** All menu commands: `git -C <raíz> …`, with `LC_ALL=C`, `GIT_TERMINAL_PROMPT=0` (fail instead of waiting for a terminal that does not exist) and `GIT_EDITOR=true`. Paths relative to the root and always after `--`.
- **GIT-07 [C]** Queries to build the menu: synchronous, 3 s cap; on expiry it is killed and the output is taken as empty. Actions: in the background, no cap.
- **GIT-08 [C]** On launch: status «git <subcomando>…». Success: each action's text in the status bar. Failure: «git <subcomando> falló» and a «Git» notice with the **last** 12 lines of stderr (or of stdout if stderr is empty); 6 in the preliminary steps of commit and conflicts.

### «Git» submenu (item and folder menu)

It appears inside a repository, not in virtual views, trash or administrator. «X» is «nombre» in angle quotes with one item, or «N elementos». State of the selection with `status --porcelain=v1 -z --untracked-files=all -- <rutas>`; ignored = `check-ignore -q -- <rutas>` exits with 0. Flags: untracked (`??`), conflict, index (X ≠ space), worktree (Y ≠ space); tracked = neither untracked nor ignored.

- **GIT-09 [C]** Selection block, in this order (it does not appear in the folder menu):

| # | Entry | Condition | Action | Success text |
|---|---|---|---|---|
| 1 | Ver cambios (View changes) | worktree or index | window «Cambios en X» with `diff HEAD -- rutas` | – |
| 2 | Añadir al índice (git add) | untracked, worktree or conflict | `add -A -- rutas` | Añadido al índice: X |
| 3 | Quitar del índice (Remove from index) | index | `restore --staged -- rutas` | Quitado del índice: X |
| 4 | Descartar cambios (restaurar)… (Discard changes) | (worktree or index) and no conflict | confirm and `restore --source=HEAD --staged --worktree -- rutas` | Restaurado: X |
| 5 | Resolver con mi versión (Resolve with my version) | conflict | `checkout --ours -- rutas`, then `add -- rutas` | Conflicto resuelto con tu versión |
| 6 | Resolver con la versión de ellos (Resolve with their version) | conflict | `checkout --theirs -- rutas`, then `add -- rutas` | Conflicto resuelto con su versión |
| 7 | Historial… (History…) | tracked | GIT-14 | – |
| 8 | Quién cambió cada línea (blame) | tracked and a single file | window «Autoría de «ruta»» with `blame --date=short -- ruta` | – |
| 9 | Ignorar (añadir a .gitignore) (Ignore) | untracked | GIT-12 | Añadido a .gitignore: X |
| 10 | Dejar de seguir (sin borrarlo) (Stop tracking) | tracked, no changes in worktree or index | `rm -r --cached --quiet -- rutas` | Ya no se sigue: X |
| – | separator | always after the block | | |

- **GIT-10 [C]** Repository block, in this order:

| # | Entry | Condition | Action | Success text |
|---|---|---|---|---|
| 1 | Confirmar cambios (commit)… | always | GIT-16 | Cambios confirmados |
| 2 | Traer cambios (pull) | there are remotes (`git remote` not empty) | `pull --ff-only` | Traídos los cambios |
| 3 | Enviar cambios (push) | there are remotes | GIT-13 | Cambios enviados |
| 4 | Actualizar remotos (fetch) | there are remotes | `fetch --all --prune` | Remotos actualizados |
| 5 | Rama: <actual> ▸ («Rama» if there is none) | always | GIT-11 | |
| 6 | Guardar cambios aparte (stash) | always | `stash push --include-untracked -m Luna` | Cambios guardados aparte |
| 7 | Recuperar lo guardado (stash pop) | `stash list -n 1` not empty | `stash pop` | Cambios recuperados |
| – | separator | | | |
| 8 | Historial del repositorio… (Repository history…) | always | GIT-14 without path | – |
| 9 | Abrir lazygit (Open lazygit) | `lazygit` on the PATH | `<orden de terminal de Ajustes, o xdg-terminal-exec> lazygit` in the current folder | – |

- **GIT-11 [C]** Branches: the local ones (`branch --format=%(refname:short)`), the current one checked (`branch --show-current`); choosing one: `switch <rama>` → «Ahora en la rama «X»». Separator and «Nueva rama…» (New branch…): asks «Nombre de la rama:», trims, and `switch -c <nombre>` → «Creada la rama «X»»; empty or cancel does nothing.
- **GIT-12 [C]** `.gitignore` of the **root**, at the end: one line `/ruta/relativa` per item, with a trailing `/` for folders; if the file did not end with a newline, one is added first. It is created if it does not exist; if it cannot be opened, nothing happens.
- **GIT-13 [C]** Push: `push`. If it fails, stderr contains «has no upstream branch» and there is a current branch: `push -u origin <rama>` → «Rama «X» enviada».
- **GIT-14 [C]** History: window 980 × 700 «Historial del repositorio» / «Historial de <rutas, separadas por coma>». List with Version, Date, Author, Description from `log --date=short --format=%h%x09%ad%x09%an%x09%s -n 500 [--follow si es un fichero] [-- rutas]`; below, `show --stat --patch "--format=commit %H%nAuthor: %an <%ae>%nDate:   %ad%n%n    %s%n" <versión> [-- rutas]`. Proportion 250/450. The first one is selected.
- **GIT-15 [C]** With a single file, button «Restaurar esta versión…» (Restore this version…): asks «¿Volver «ruta» a como estaba en <hash> («<descripción>»)? Los cambios sin confirmar del archivo se pierden.» and does `restore --source=<hash> --worktree -- ruta` → «ruta» restaurado a <hash>. The index is not touched.
- **GIT-16 [C]** Commit: modal dialog 720 × 600 «Confirmar cambios» (Commit changes). List with checkboxes from `status --porcelain=v1 -z --untracked-files=all` of the **whole** repository: «ruta   (nuevo|borrado|renombrado|modificado)», in that decision order (`??`, contains `D`, contains `R`, rest). Checked: if there is something in the index, only that; otherwise, everything. Label «Archivos que entran en la confirmación:» or «No hay nada que confirmar.». Multi-line message (120 px, with focus). Checkbox «Corregir la última confirmación (amend)»: checking it with an empty message fills it with `log -1 --format=%B`. Button «Confirmar».
- **GIT-17 [C]** Empty message: notice «Escribe un mensaje que explique los cambios.» and the dialog stays open. No files checked and no amend: it closes without doing anything. Otherwise: `add -A -- ficheros` and, if it succeeds, `commit -m <mensaje> [--amend] [-- ficheros]` (only what is checked, whether or not it was in the index). Amend without checked files: does not run `add` and commits the index as is.
- **GIT-18 [C]** Discard confirmation: title «Descartar cambios», «¿Volver X a la última versión confirmada? Los cambios sin confirmar se pierden.».
- **GIT-19 [C]** Text window (changes, blame): 900 × 640, monospace, non-modal, «No hay cambios.» if empty. Colours with the theme's ANSI palette: lines `+++`, `---`, `diff `, `commit ` in bold colour 3 (#fbc02d); `+` colour 2 (#4caf50); `-` colour 1 (#e53935); `@@` colour 6 (#26a69a). In parentheses, the fallback. The text is escaped.
- **GIT-20 [C]** Outside a repository, in the folder menu: «Crear repositorio git aquí» → `init` → «Repositorio git creado» and detection runs again.
- **GIT-21** *(Lana)* «Abrir en GitHub» (Open on GitHub; or GitLab, Bitbucket, Codeberg, or the host's name), after the repository's history, when a remote has a web page: the page of the item, or of the folder shown in the folder menu, in the browser. For an item: only one, tracked, not just added, and not `.git`. With several remotes it is a submenu «Abrir en la web», one row each, «name (site)». The branch is the current one if that remote has it (`refs/remotes/<remote>/<branch>`, as last fetched or sent), else the remote's own (`HEAD`), else the front page. Layouts: GitHub `/blob|tree/`, GitLab (also a host with a part `gitlab`) `/-/blob|tree/`, Bitbucket `/src/`, any other as Forgejo and Gitea, `/src/branch/`. It asks for no trust: only `remote -v` and `for-each-ref` are run, on the menu's thread. Only `http` and `https` addresses are made, from a checked host and an escaped path; a user or password in the remote's address is left out. Folders, `file://`, `rns://` and other schemes offer nothing.
- **GIT-22** *(Lana)* A remote of an unknown site that only says its ssh address does not say where its web is: «Dirección web» asks once, starting from `https://<host>`, and keeps the answer in `git/webHosts` by host and ssh port. Only `http://` or `https://`, a host, a port and a folder are taken; anything else is said in red and asked again. The submenu then has «Dirección web de <host>…» to change it.

**Windows:** the same with Git for Windows; without `nice`, create the process with low priority (`BELOW_NORMAL_PRIORITY_CLASS`) and without a window (`CREATE_NO_WINDOW`); convert `\` to `/` in relative paths; watch with `ReadDirectoryChangesW`; exclude UNC paths instead of `/run/user/`; lazygit in Windows Terminal (`wt -d <carpeta> lazygit`).

## Remote servers (REM)

### Model

- **REM-01 [L]** Remotes are mounted with GVFS and browsed as local folders under `/run/user/<UID>/gvfs/`. Remote path = one starting with that prefix with a trailing `/`.
- **REM-02 [L]** Bridge active if `/proc/self/mounts` contains ` <raíz gvfs> fuse.gvfsd-fuse `. *Why:* gvfsd only starts `gvfsd-fuse` at login; if it dies, `gio mount` works but the folder stays empty.
- **REM-03 [L]** If it is not active: first executable of `/usr/lib/gvfsd-fuse`, `/usr/libexec/gvfsd-fuse`, `/usr/lib/gvfs/gvfsd-fuse`, `/usr/libexec/gvfs/gvfsd-fuse`; the folder is created and `systemd-run --user --collect --quiet --unit=luna-gvfsd-fuse <bin> -f <raíz>` is launched (own unit so that it outlives Luna); if that fails, `<bin> <raíz>` on its own. It waits up to 3 s checking every 50 ms, and at 600 ms the mount list is read again (at first the root shows up empty). It is tried once per process when listing mounts and always when connecting.
- **REM-04 [L]** Mounts = subfolders of the gvfs root, also those made by other applications. Name `tipo:clave=valor,clave=valor` with percent-encoded values. Label: `[usuario@]host[/recurso] (PROTOCOLO)`; host = `host` or, if missing, `server`; `/recurso` (`share`) only in `smb-share`. Protocol: sftp → SSH, ftp → FTP, ftps and ftpis → FTPS, smb and smb-share → SMB, nfs → NFS, other → type in uppercase. E.g.: `sftp:host=example.org,user=julio,port=2222` → «julio@example.org (SSH)».
- **REM-05 [L]** Mount URI: `esquema://[usuario@]host[:puerto][/recurso]/` (`smb-share` → `smb`).
- **REM-06 [C]** Sidebar, «Red» (Network) section: mounts (tooltip = URI, eject button), then the discovered ones (DSC) and always at the end «Conectar a un servidor». A mount's menu: «Desconectar» (Disconnect) and «Añadir a marcadores» (saves the URI). Pressing eject disconnects and goes to the home folder.

### Connect

- **REM-07 [C]** Entry points: main menu «Conectar a un servidor…», sidebar, path bar or command-line argument with `://`, bookmarks with a URI.
- **REM-08 [C]** Spaces are trimmed; without `://`, `sftp://` is prepended. Invalid or without host: notice «La dirección «X» no es válida.» (without password). Status: «Conectando con <host>…».
- **REM-09 [C]** The password written in the address is separated before anything else: it is kept only in memory, answers the **first** password question and is forgotten (if it was wrong, it is asked for). It never goes on the command line (`ps` shows it), in the recents or in messages.
- **REM-10 [L]** Without the FUSE bridge: «No se pudo poner en marcha gvfsd-fuse, el puente de GVFS que Luna usa para abrir carpetas remotas en <raíz>.».
- **REM-11 [L]** Local path of a URI: `gio info <uri>` with `LC_ALL=C`, line `local path:`, 8 s cap. If it already exists: it is added to recents and opened without mounting.
- **REM-12 [L]** Otherwise: `gio mount <uri>` with `LC_ALL=C`, stdout and stderr merged, no time cap. The output is accumulated and, if (trimmed) it ends in:
  - `User:` → «Usuario para <host>:», proposed `$USER`.
  - `Domain:` → «Dominio (grupo de trabajo):», proposed `WORKGROUP`.
  - `Password:` → password in memory or hidden «Contraseña de [usuario@]host:».
  - `Choice:` → question with buttons: `[n] texto` lines are answers; the rest, the question text (or «El servidor hace una pregunta:»). «Log In Anyway» → «Conectar de todos modos», «Cancel Login»/«Cancel» → «Cancelar». The number is answered; closing without pressing answers the **last** one (cancel). This is the case of the SSH key of a new host.
  After each answer the accumulated output is cleared. Cancelling any question kills the process.
- **REM-13 [L]** Exit code ≠ 0 is accepted as success if the output contains `already mounted` or `ya está montad` (case-insensitive). *Why:* the daemon answers in the user's language even when `LC_ALL=C` is requested.
- **REM-14 [C]** Failure: «No se pudo conectar con <host>:\n<motivo>», reason = last line, whatever follows the last `": "`; empty → «No se pudo conectar.». Connected but without a folder: «Se ha conectado con <host>, pero su carpeta no aparece en <raíz>.».
- **REM-15 [C]** Success: added to recents, the sidebar is updated, the active pane goes into the folder and takes focus.
- **REM-16 [L]** Disconnect: `gio mount -u <uri>`; failure: «No se pudo desconectar:\n<stderr>». The bar is updated in both cases.
- **REM-17 [C]** Recents: list in `~/.config/luna/luna.conf`, key `remote/recent`; newest first, without duplicates, max. **12**, without password. On reading, old entries with a password are cleaned up, the resulting duplicates removed and the file rewritten.
- **REM-18 [C]** Removing the password: `sftp://ana:secreto@host/x` → `sftp://ana@host/x`; `ftp://ana:s3cr%40to@host:2121/` → `ftp://ana@host:2121/`; without a password, identical byte for byte.
- **REM-19 [C]** On remotes there are no: thumbnails, item counts, git marks, media summary, duplicates or «Abrir como administrador».

### Dialog

- **REM-20 [C]** «Conectar con un servidor» (Connect to a server), 480 × 480. Fields in order: Type («SSH / SFTP», «FTP», «FTPS (FTP con TLS)», «Carpeta compartida de Windows (SMB)», «NFS»); Server (example «servidor.ejemplo.com o 192.168.1.10»); Port 0–65535, 0 = «predeterminado»; Share («nombre del recurso compartido», SMB/NFS only); User (example `$USER`, not for NFS); «Acceso anónimo» (Anonymous access) (FTP, FTPS, SMB); Folder («/ (opcional)»). Note: «La contraseña se pide al conectar. También puedes escribir la dirección directamente en la barra de ruta: sftp://usuario@servidor/carpeta». «Recientes» list. Buttons «Conectar» and «Cancelar».
- **REM-21 [C]** «Conectar» without a server does nothing. A click on a recent entry fills the fields; double click connects.
- **REM-22 [C]** Resulting URI: port only if > 0; user only if not anonymous, not empty and not NFS; anonymous in FTP/FTPS → user `anonymous`; in SMB/NFS the path is `/recurso[/carpeta]`; it always starts with `/`. When filling from a recent SMB/NFS entry, the first segment goes to Share and the rest to Folder.

**Windows:** native SMB via UNC (`\\servidor\recurso`) with `WNetAddConnection2`/`WNetCancelConnection2`. SFTP, FTP, FTPS and NFS have no system mount: own client (e.g. SSH in Rust) behind a file system abstraction, with its own `known_hosts` or the one in `%USERPROFILE%\.ssh`; passwords optionally in Credential Manager. The common design should no longer depend on a remote being a local path.

## Network discovery (DSC)

- **DSC-01 [L]** A single process for Luna's whole lifetime: `avahi-browse -p -r -k _sftp-ssh._tcp` (without `-t`: it keeps notifying; no polling). Without the program, there is no discovery and no message.
- **DSC-02 [L]** Lines separated by `;`, minimum 6 fields; only `IPv4`. `=` resolved (minimum 9): 3 name, 6 host, 7 address, 8 port, 9… TXT (joined again with `;`). `-` disappears (by name). `+` and others are ignored.
- **DSC-03 [L]** Name: decimal `\DDD` → byte, `\x` → x, and the result is UTF-8 (`Luna\032en\032Pixel` → «Luna en Pixel»).
- **DSC-04 [C]** The machine itself is omitted (host equal to `<nombre de máquina>.local`, case-insensitive).
- **DSC-05 [C]** TXT: `"user=…"` gives the user; `"luna=1"` indicates Luna Android.
- **DSC-06 [C]** Identity = name. It only notifies if address, port or user change.
- **DSC-07 [C]** URI: `sftp://[usuario@]dirección[:puerto si ≠ 22]/`.
- **DSC-08 [C]** In «Red», before «Conectar a un servidor»: phone icon and tooltip «Luna Android en <uri> (SFTP)» if it is Luna; network icon and the URI otherwise. It does not appear if there is already a mount whose URI contains its address. A click connects like any URI.

**Windows:** `DnsServiceBrowse`/`DnsServiceResolve` from dnsapi, or a Rust mDNS library valid for both systems (avoids depending on `avahi-browse`).

## Administrator folders (ADM)

### Paths

- **ADM-01 [L]** Inside Luna: `admin://` + unescaped local path (`admin:///etc`). `admin://` alone is equivalent to `/`.
- **ADM-02 [L]** Conversions: `/etc/ssl/` → `admin:///etc/ssl`; `admin:///etc//ssl/../x/` → `admin:///etc/x`; parent of `admin:///etc` → `admin:///`; a local path passes unchanged through the same functions.
- **ADM-03 [L]** URL (clipboard, drag): `admin` scheme with percent-encoding (`admin:///root/mis%20cosas/`). From URL to path: `file://` → local path; `admin:` **without host** → admin path; anything else → nothing.

### Access

- **ADM-04 [L]** GVFS's `admin` backend is used through GIO **from the process itself**. *Why:* gvfsd-admin only serves the process that mounted it, and exposing it via FUSE would give root access to all of the user's programs.
- **ADM-05 [L]** Each operation is attempted; if it fails with «no montado» (not mounted), `admin:///` is mounted (polkit asks for the password) and it is retried **once**. This covers first use and expiry. Mounts are mutually exclusive: a single password dialog. «Ya montado» (already mounted) counts as success.
- **ADM-06 [L]** Everything is blocking and runs off the UI thread (the first call waits for the password to be typed).
- **ADM-07 [L]** Errors: permission denied → «Sin la contraseña de administrador no se puede entrar.»; cancelled or already handled → «Cancelado.»; other → GIO's message.

### Operations

- **ADM-08 [L]** List: the same data as the normal listing (name, type, size, mtime, mode, uid, gid, link and target); hidden = starts with a dot; links with the target's data and marked broken if it does not exist; MIME type **by extension only** (the content is not read).
- **ADM-09 [L]** Exists: a broken link exists. Any error counts as not existing.
- **ADM-10 [L]** Delete: whole trees; links are deleted, never followed; it stops at the first error.
- **ADM-11 [L]** Rename: «», `.`, `..` or with `/` → «Ese nombre no vale.» without touching anything.
- **ADM-12 [L]** Create folder or empty file: fails if it already exists, never overwrites.
- **ADM-13 [L]** Copy: links as links; source permissions & 0777 (folders & 01777): setuid/setgid are lost, and for files the sticky bit; mtime is kept; the owner is whoever creates it (root inside). The file is created with default permissions and then adjusted. *Why:* so that it never exists, not even for an instant, with setuid.
- **ADM-14 [L]** Move: first a rename without copy fallback; if GIO says «no admitido» (not supported), «habría que recorrer» (would need to recurse), «habría que fusionar» (would need to merge) or «existe» (exists), it copies and deletes the source. A source folder is only deleted if everything inside it was moved.
- **ADM-15 [L]** Folder onto folder: they are merged and it asks about each conflicting item. Skipping one makes the overall result «no completo» (not complete), but the rest is copied.
- **ADM-16 [L]** Errors accumulate as «nombre»: message; a failure on one item does not stop its siblings. Cancelling stops at the current point, without adding an error.
- **ADM-17 [L]** Progress in bytes, grouped every 4 MiB.
- **ADM-18 [L]** Symbolic links, trash and the like: ««X»: eso no se puede hacer en una carpeta de administrador.». Copying into itself: «No se puede copiar «X» dentro de sí misma.».

### Interface

- **ADM-19 [L]** Centred button «Abrir como administrador» when a local folder gives an error and `access(R|X)` fails with EACCES; inside administrator mode with an error, «Volver a intentarlo». Also in the menu of a folder and of the background (not in trash or remotes).
- **ADM-20 [L]** It can also be entered by typing `admin:///ruta` in the path bar or as an argument to `luna`. The path bar shows «Administrador» with a padlock as the root.
- **ADM-21 [L]** Menu on items, in order. All folders: «Abrir», «Abrir en pestaña nueva», «Abrir en el otro panel» (one). All files: «Abrir una copia de solo lectura», «Vista previa» (one). Mixed: none of those. Separator; «Cortar»; «Copiar»; «Pegar dentro» (one folder; disabled with nothing to paste); «Copiar ruta» (without `admin://`); separator; «Copiar a» ▸; separator; «Renombrar…» (one, F2); «Eliminar definitivamente» (Shift+Del).
- **ADM-22 [L]** Background menu: undo, redo; separator; «Nueva carpeta», «Nuevo archivo vacío», «Pegar»; separator; «Copiar ruta de la carpeta», «Actualizar», «Salir del modo administrador», «Seleccionar todo»… (and the common view entries).
- **ADM-23 [L]** Anything that needs a local path (terminal, git, compress, encrypt, links, trash, image editing) via shortcut: status «Eso no está disponible en una carpeta de administrador.». Properties does not open.
- **ADM-24 [L]** Deleting always asks, even if the setting is off; default button No. There is no trash.
- **ADM-30 [L]** Open: copy to a private folder (PRV-38) with permissions **0400** and the copy is opened. Statuses: «Copiando «X» para abrirlo…»/«Copiando N archivos para abrirlos…» → «Abierto como copia de solo lectura: lo que cambies no llega a la carpeta de administrador.». No room: «No hay sitio para la copia temporal.».
- **ADM-31 [L]** Create: in the background; when finished it is selected and enters name editing. Failure in the status bar: «No se pudo crear la carpeta: %1» / «No se pudo crear el archivo: %1».
- **ADM-32 [C]** *(Lana)* Names are searched below an administrator's folder: Lana asks the helper for the listing of each folder, which it could already give (nothing more is done as root), and looks through them itself. Links are never entered; what cannot be listed is passed by; if the first folder cannot, its reason is said. After something is deleted or renamed, or on F5, the search is done again.

**Windows:** elevated helper process (UAC, `runas` verb) that runs list/copy/move/delete/create through a named pipe accessible only to the user and the PID that launched it, or `IFileOperation` with an elevation moniker (`Elevation:Administrator!new:`) for individual operations. Never elevate the whole of Luna. Keep the read-only copy, no trash and confirmation always.

## Built-in terminal (TER)

### Panel

- **TER-01 [C]** F4 or the header button «Terminal (F4)» (checked while visible) show/hide the panel below the file panes. Optional at build time: without it, neither button nor F4. Created the first time; hiding it does **not** kill the shell.
- **TER-02 [C]** When shown: saved height (`terminal/height`, 200 px by default) limited to [80, available height − 120], follows the folder and takes focus. When hidden, focus goes back to the files. The height is saved when dragging the splitter.
- **TER-03 [C]** If the shell ends (`exit`): the panel is destroyed, the button is unchecked and focus goes back to the files; next time there is a new shell.
- **TER-04 [C]** No timers and no blinking cursor: when idle it consumes nothing; only changed cells are repainted.

### Process

- **TER-05 [L]** Shell: `$SHELL` if executable; otherwise, `/bin/bash`; without arguments (not a login shell). Initial folder: the pane's if it exists; otherwise, home; if it cannot be entered, `/`. Inherited environment with `TERM=xterm-256color`, `COLORTERM=truecolor`, `TERM_PROGRAM=luna`. Pseudo-terminal of 24 × 80 until the first resize. Empty signal mask in the child.
- **TER-06 [L]** Everything the child needs is prepared before `fork` (process with threads: only safe calls). If it cannot be created, it behaves as if the shell had ended.
- **TER-07 [L]** When closing Luna or the panel: SIGHUP, the pty is closed and the child is reaped without blocking (up to 20 attempts every 250 ms).
- **TER-08 [L]** Complete writes even if the pty buffer fills up (100 ms wait per attempt).

### Following the folder

- **TER-09 [C]** When changing folder or pane with the terminal visible, only for `/…` paths different from the last one, and **only if the shell is waiting for commands** (the terminal's foreground group = the shell's PID): `Ctrl+U`, space, `cd -- '<ruta>'`, return are sent. `'` is written `'\''`. Ctrl+U deletes anything half-typed; the leading space keeps it out of the history (HISTCONTROL=ignorespace).

### Typing names

- **TER-10 [C]** Quoting: as is if it matches `^[A-Za-z0-9_./+,:=@%-]+$`; otherwise, `'…'` with `'` → `'\''`. It must survive `sh` byte for byte: spaces, `it's`, `$(…)`, backticks, line breaks, wildcards, `-rf`, unicode.
- **TER-11 [C]** With the setting `terminal/clickInserts` (yes by default) and the panel visible, a single click without modifiers on an item types its quoted name + space: just the name if its folder is the one the terminal follows, otherwise the full path. Only if the shell is waiting for commands. Emitted after the double-click interval (a double click does not type). Not in virtual views nor with «abrir con un clic» (open with one click).
- **TER-12 [C]** Dropping files types the full quoted paths separated by spaces + a trailing space, even if a program is running; non-local URLs, as is; text, as is + space. It is always a copy (never moves) and gives focus to the terminal.
- **TER-13 [C]** The text is sent as keystrokes; if it contains control characters (< 0x20) it goes as a bracketed paste. *Why:* a name with a line break must not execute on its own, and as a normal paste readline would draw it highlighted.

### Keyboard and mouse

- **TER-14 [C]** With focus in the terminal all keys belong to it, including Tab, Del, Backspace and Ctrl+H; **except F4 and Shift+F4**, which reach the window.
- **TER-15 [C]** Ctrl+Shift+C copies the selection (without a selection, nothing). Ctrl+Shift+V pastes as a bracketed paste with `\r\n` and `\n` → `\r`, and scrolls to the bottom. Shift+PgUp/PgDn scrolls (rows − 1). Any other key scrolls to the bottom before being sent.
- **TER-16 [C]** Special keys with xterm modifiers: Enter, Tab, Shift+Tab, Backspace, Esc, arrows, Insert, Del, Home, End, PgUp, PgDn, F1–F35. Text: whatever the keyboard produces; Alt is kept as a prefix; Ctrl+A…Z and Ctrl+Space also when the system gives no text.
- **TER-17 [C]** Wheel: 3 lines per notch; on the alternate screen (less, vim) it sends up/down arrows.
- **TER-18 [C]** Dragging with the left button selects by text rows (not rectangular); it is copied without trailing spaces per line and with `\n` between rows. Changing the selection does not touch the normal clipboard.
- **TER-19 [L]** On release, the selection goes to the primary selection; the middle button pastes the primary.

### Emulation and drawing

- **TER-20 [C]** xterm emulation in UTF-8 with alternate screen, 256 colours and true colour. History of **5000** lines. If the user has scrolled up in the history, the view does not move when new text arrives; the selection stays with its text. On resize the program is notified (minimum 2 columns × 1 row).
- **TER-21 [C]** Cell = width of «M» × line height of the theme's monospace font, at the interface size, without ligatures or kerning (each cell, one glyph). Margin 6 px horizontal, 4 px vertical. Minimum height 48 px.
- **TER-22 [C]** Colours: background, text and the theme's 16 ANSI colours, updated live when the theme changes. Attributes: bold, italic, underline, strikethrough, inverse, double-width characters.
- **TER-23 [C]** Cursor: filled block with focus; dimmed outline without focus; hidden if the program asks for it or if the user has scrolled up in the history.

### Separate terminal

- **TER-24 [L]** Shift+F4 and «Abrir terminal aquí»: command `terminal/command` (default `xdg-terminal-exec`, also if empty) in the selected folder (if there is only one), or the current one; in virtual views, the first selected item's or home. If `uwsm-app` exists: `uwsm-app -- <orden>` **[O]**.

**Windows:** ConPTY (`CreatePseudoConsole`) with configurable `pwsh`/`powershell`/`cmd` and an emulator in Rust (e.g. `alacritty_terminal` or `vt100`), also valid on Linux. `tcgetpgrp` does not exist: detect the prompt with shell integration (OSC 133/OSC 9;9) or by checking whether the shell has child processes. `cd` and quoting specific to each shell (`Set-Location -LiteralPath '…'` with `''`; `cd /d "…"`). No primary selection: the right button pastes. Separate terminal: `wt -d <carpeta>`.

## System file chooser (CHO)

### Service

- **CHO-01 [L]** `luna --chooser`: no main window. Session bus, name `org.freedesktop.impl.portal.desktop.luna`, object `/org/freedesktop/portal/desktop`, interface `org.freedesktop.impl.portal.FileChooser`. If it cannot register the object or name: warning on stderr and exit code 1.
- **CHO-02 [L]** Exits on its own after **2 minutes** with no open dialogs (also if nobody asks after startup). Supports several dialogs at once.
- **CHO-03 [L]** Methods `OpenFile`, `SaveFile`, `SaveFiles` (`o` handle, `s` app_id, `s` parent window, `s` title, `a{sv}` options) → `(u respuesta, a{sv} resultados)`, answered when the dialog closes. Response 0 accepted, 1 cancelled. app_id and parent window are ignored.
- **CHO-04 [L]** Results on accept: `uris` (`as`, fully escaped `file://`) and, if there are filters, `current_filter` (`(sa(us))`).
- **CHO-05 [L]** At the handle's path, `org.freedesktop.impl.portal.Request` is published with `Close()`: it closes the dialog and responds 1.
- **CHO-06 [L]** Options read: `multiple` (b), `directory` (b) (both only in OpenFile), `filters` (`a(sa(us))`; type 0 = glob, 1 = MIME; not in SaveFiles), `current_filter`, `current_name` (s, SaveFile only), `current_folder` and `current_file` (`ay` NUL-terminated, the NUL is removed), `accept_label` (s; `_` characters are removed), `files` (`aay`, SaveFiles; only each one's name is used).

### Dialog

- **CHO-07 [L]** 980 × 640, title as requested or «Abrir»/«Guardar». At the top: back, forward, up (tooltips «Atrás (Alt+←)», «Adelante (Alt+→)», «Carpeta superior (Alt+↑)») and path bar. Centre: the same sidebar and file pane as the main window. Bottom: «Nombre:» (SaveFile only), filter drop-down (if any), accept button (`accept_label`, or «Elegir» for folders, «Abrir», «Guardar») and Cancel. Accept is the default button.
- **CHO-08 [L]** Initial folder: that of `current_file` (which is left selected and gives the name if `current_name` is empty), otherwise `current_folder`, if it does not exist, home. SaveFile: focus on the name with the part before the last dot selected (all of it if there is no dot or it is the first character). Otherwise, focus on the files.
- **CHO-09 [L]** «Abrir en pestaña nueva» or «otro panel» navigate within the same dialog.
- **CHO-10 [L]** Filter: a file passes if it matches **any** of its globs (against the full name, case-insensitive: `*.png` accepts `FOTO2.PNG`) or MIME types (`text/*`). Folders always pass. With `directory`, files are not shown. Initial filter: the one whose name equals `current_filter`, or the first.
- **CHO-11 [L]** Accept enabled if: SaveFile, the folder is real and there is a name; folders and SaveFiles, the folder is real or there is a selection; OpenFile, there is a selection.
- **CHO-12 [L]** Opening a file in the pane (double click, Enter) is equivalent to choosing it and accepting; it does not launch any application. In SaveFile, selecting a file puts its name in the field.
- **CHO-13 [L]** Accept in OpenFile: if files are wanted and the only selected item is a folder, it goes into it. Otherwise, the selected items of the requested kind (folders or files) are returned; asking for folders with none selected, the current one. Empty → nothing happens. Without `multiple`, only the first.
- **CHO-14 [L]** Accept in SaveFile: if the name is an existing folder, it goes into it and the field is cleared; if the file exists, «Reemplazar»: «Ya existe «X». ¿Reemplazarlo?»; with No it stays in the dialog. An absolute path typed in the name is accepted. Nothing is created or deleted: the application does the writing.
- **CHO-15 [L]** SaveFiles: folder = the only selected one or the current one; if there are taken names, a single question «Ya existen en esa carpeta: a, b. ¿Reemplazarlos?»; returns one URI per name, in order.

### Activation (Settings → Behaviour)

- **CHO-16 [L]** Checkbox «Usar Luna para abrir y guardar archivos en las demás apps» (Use Luna to open and save files in other apps). Error: notice «Selector de archivos» and the checkbox goes back to the real state.
- **CHO-17 [L]** Preferences file: desktop = first segment (by `:`) of `$XDG_CURRENT_DESKTOP` in lowercase, or `hyprland` if empty. `~/.config/xdg-desktop-portal/<escritorio>-portals.conf` is used, unless it does not exist and `portals.conf` next to it does.
- **CHO-18 [L]** Enabled = in `[preferred]`, the key `org.freedesktop.impl.portal.FileChooser` has `luna` in first place (list separated by `;`).
- **CHO-19 [L]** Installed = `luna.portal` exists in `$XDG_DESKTOP_PORTAL_DIR` or `/usr/share/xdg-desktop-portal/portals`. Exact content:
  ```
  [portal]
  DBusName=org.freedesktop.impl.portal.desktop.luna
  Interfaces=org.freedesktop.impl.portal.FileChooser;
  ```
- **CHO-20 [L]** Enable, in order:
  1. If not installed: `pkexec install -Dm644 <temporal> /usr/share/xdg-desktop-portal/portals/luna.portal` (5 min cap). *Why:* the portal only reads that location. Failure: «No se instaló el archivo del portal (hace falta la contraseña de administrador).».
  2. Write (atomically) `~/.local/share/dbus-1/services/org.freedesktop.impl.portal.desktop.luna.service` with `[D-BUS Service]`, `Name=…`, `Exec=<ejecutable actual> --chooser`.
  3. Put `luna` first on the line, keeping the other alternatives and **all the other lines**. If the user file does not exist, it starts from `/usr/share/xdg-desktop-portal/<mismo nombre>`, which it overrides. Without the key, it is added at the end of `[preferred]` (before its blank lines); without the section, it is created at the end. Atomic write.
  4. `systemctl --user restart xdg-desktop-portal.service`, without waiting.
  Write failure: «No se pudo escribir <ruta>.».
- **CHO-21 [L]** Disable: removes `luna` from the list (if it ends up empty, removes the line) and restarts the portal; it does not delete the `.portal` or the service. Verified example: `FileChooser=folio;gtk` ↔ `FileChooser=luna;folio;gtk`.

**Windows:** does not apply. There is no supported mechanism to replace other applications' common dialog.

## Development hooks (HOOK)

- **HOOK-01 [C]** Enabled with `LUNA_*` variables and only exist in development builds (`-DLUNA_TEST_HOOKS=ON`); never in the released version, because some act on real files or keys. All of them, except where indicated, close the application when finished.

| ID | Variable | Purpose |
|---|---|---|
| HOOK-02 | `LUNA_DEBUG_META` | Logs deferred-call events to stderr (does not close) |
| HOOK-03 | `LUNA_THUMBTEST` | Measures when thumbnails 1, 10 and 30 arrive; total at 15 s |
| HOOK-04 | `LUNA_SEARCHTEST=<patrón>` | Time and CPU of a search |
| HOOK-05 | `LUNA_LISTTEST` | Times for startup, listing, painting, sorting, filtering, selecting and switching view |
| HOOK-06 | `LUNA_MOVETEST` | Moves `a.txt` and `b.txt` to `destino/` |
| HOOK-07 | `LUNA_MENUTEST=<dir>` | Screenshots of the context menus |
| HOOK-08 | `LUNA_DNDTEST=<dirB>` | Drag and drop between panes in each view |
| HOOK-09 | `LUNA_SCROLLTEST` | Curve of the animated wheel and the touchpad |
| HOOK-10 | `LUNA_GPGTEST=<dir>` | Create key, encrypt and decrypt both ways |
| HOOK-11 | `LUNA_GITTEST=<repo>` + `LUNA_GITFILES`, `LUNA_GITDO=<fichero>\|<texto>`, `LUNA_GITSHOT` | Dumps the Git submenu of each file, runs an action and captures the dialogs |
| HOOK-12 | `LUNA_PREVIEWTEST=<dir>` + `LUNA_PREVIEWWAIT` (4000 ms) | Captures the preview of each file |
| HOOK-13 | `LUNA_DIALOGSHOTS=<dir>` | Screenshots of rename, duplicates, compare and chooser |
| HOOK-14 | `LUNA_SHOTS=<dir>` + `LUNA_SHOT_SIZE=WxH`, `LUNA_SHOT_SELECT` | Screenshots of the views, properties (second argument: a photo), settings and connect |
| HOOK-15 | `LUNA_TOUR=<dir>` + `LUNA_TOUR_DOC`, `_ZIP`, `_GIT`, `_CRYPT`, `_TERM` | README screenshots with `geom.txt` (name x y width height) |
| HOOK-16 | `LUNA_AUDIO_TARGET` | Sends the audio snippet to a specific target (does not close) |

- **HOOK-17 [C]** Also available in the normal build: `LUNA_DEBUG` (context menu messages on stderr) and `LUNA_GTK3` (keeps the platform's GTK3 plugin; does not apply in Rust).

**Windows:** the same, except HOOK-16 (PipeWire).

### Doubts and possible bugs

Deduced by reading the code, without running it. The first ones in each block are the ones that should not be copied.

**Git**
- `gitmenu.cpp:252` Commit always passes `-- ficheros`: during a merge git rejects it («cannot do a partial commit during a merge»), so after resolving conflicts you cannot commit from Luna.
- `pane.cpp:949` git replaces `.git/index` by renaming, and Qt's file watcher stops following a replaced file; nobody adds it again. The marks might refresh only the first time. In worktrees and submodules (`.git` file) nothing is watched.
- `gitmenu.cpp:325` «Descartar cambios» (Discard changes) on a new file already added to the index **deletes** it from disk (it is not in HEAD), even though the question talks about «volver a la última versión confirmada» (going back to the last committed version).
- `gitmenu.cpp:199` In a rename the old name is discarded: the commit includes the new file but not the deletion of the old one.
- `gitmenu.cpp:286` Paths are passed as a *pathspec*: a name with `*`, `?`, `[` or starting with `:` can affect others. Use `GIT_LITERAL_PATHSPECS=1`. Same in `.gitignore` (`:355`), where they are not escaped.
- `gitmenu.cpp:47` Up to about 7 synchronous 3 s queries on the UI thread when opening the menu; if they expire, history and blame come out empty («No hay cambios.») without reporting the error.
- `gitmenu.cpp:131,169` With `--follow`, versions before a rename are requested with the current name: neither changes nor restore work.
- `gitmenu.cpp:379` `origin` hard-coded even if the remote has another name. `gitmenu.cpp:267` lazygit is launched without `-e`: it fails with terminals that require it.

**Properties**
- `properties.cpp:666` The octal value is applied on losing focus even if it was not changed: with several files, passing through the field sets all of them to the first one's permissions.
- `properties.cpp:45` and `preview.cpp:276` Metadata values and the file name are shown in labels that interpret HTML: a title or name with tags is rendered, with active links. They must be shown as literal text (except the coordinates).
- `properties.cpp:607,712` `chown`/`chmod` errors ignored; the group does not go back to its value if it fails. `chown` follows symbolic links, `chmod` does not.
- `properties.cpp:717` The recursion runs on the UI thread, and changes the folder before its contents: when removing r/x it can no longer enter it.
- `properties.cpp:507` Renaming from Properties is not recorded in Undo.

**Remotes and discovery**
- `remote.cpp:218,235,268` Cancelling the user or password kills `gio` and then «No se pudo conectar con X: Password:» appears. Cancelling should be silent.
- `remote.cpp:162` and `:74` Waits of up to 8 s and 3 s on the UI thread. `remote.cpp:286` Without `gio` installed the callback is never called and «Conectando con…» stays.
- `remote.cpp:394` «Acceso anónimo» (Anonymous access) in SMB only removes the user: `gio` will ask for it again (`gio mount -a` is missing).
- `remote.cpp:103` The URI of an NFS mount does not include the exported share; disconnecting might fail.
- `sidebar.cpp:325` Compares addresses by substring: with 192.168.1.50 mounted, 192.168.1.5 is not shown.
- `discovery.cpp:69` A service seen through two interfaces disappears when one is lost. If `avahi-browse` dies it is not restarted.

**Terminal**
- `terminal.cpp:162` If the folder changes while a program is running it is considered followed: when the program ends the shell does not change folder, and going back to it does not send `cd` either. Also `mainwindow.cpp:534` compares with the followed folder, not with the shell's real one: after a manual `cd`, a click types only the name and the path is wrong.
- `terminal.cpp:165,499` Neither the `cd` nor pasted text filter control characters: a path with Ctrl+C, or a text with `ESC[201~`, escapes the quotes or the bracketed paste. Filter them.
- `terminal.cpp:550` Touchpad scrolls smaller than 40 units are lost (not accumulated). `terminal.cpp:446` Does not combine bold and italic. There are no mouse reports to programs and no input method (IME) input.

**Chooser**
- `chooser.cpp:226` If there is neither a user nor a system configuration, one is created without `default=`, which could leave the other portals without an implementation; check.
- `chooser.cpp:357` In save mode, opening a file from a virtual view (Recent, Starred) accepts even though the button is disabled, and builds the path with a folder that does not exist.
- `choices` are not supported, and the dialog is not attached to the window that requests it (it may end up behind it).

**Preview**
- `preview.cpp:585` PgUp/PgDn do not scroll Markdown. `preview.cpp:558` When the window is enlarged, PDF and images stay at the initial resolution.

**Existing specification:** ADM-02 and PRV-04 match the code; REM-01 says the dialog asks for the password, but it is asked for when connecting; PRO-01 omits «Último acceso», «Dimensiones» and «Espacio libre»; PRV-04 talks about 7z as a fallback, which is not used in this preview path.

# G. Appearance, sidebar, settings and languages

## Appearance, icons, sidebar, settings and languages

Portability: `[C]` common · `[L]` Linux/freedesktop · `[O]` Omarchy/Hyprland or the author's apps.
`~` = home folder; `$CFG` = `$XDG_CONFIG_HOME` or `~/.config`; `$DATA` = XDG data folders.

### Theme: source of the colours

- **THM-01** `[O]` Colours are read from `~/.local/state/omarchy/current/theme/colors.toml`; if it cannot be opened, from `~/.config/omarchy/current/theme/colors.toml`. **Only the first one that opens** is used (even if it is empty or incomplete; they are not mixed).
- **THM-02** `[O]` Read line by line with the expression `^\s*([A-Za-z_]+)\s*=\s*"([^"]*)"`: only keys made of letters and `_` with a value in double quotes. Sections, comments and unquoted values are ignored. If a key repeats, the last one wins.
- **THM-03** `[C]` A value that is not a valid colour counts as missing and the fallback is used. A missing theme is never an error: it is painted with the fallback.
- **THM-04** `[C]` Tokens, source key and fallback. «aclarar/oscurecer» (lighten/darken) is defined in THM-05; the hex values in parentheses are the result when there is no theme (±1 from rounding).

| Token | Key in colors.toml | Fallback if missing |
|---|---|---|
| `bg` | `background` | `#1a1b26` |
| `bgDark` | `dark_background` | `bg` darkened 125 (≈ `#15161e`) |
| `bgLight` | `lighter_background` | `bg` lightened 140 (≈ `#242635`) |
| `fg` | `foreground` | `#c0caf5` |
| `fgDim` | `dark_foreground` | `#7a7f9a` |
| `accent` | `accent` | `#7aa2f7` (the `look/accent` setting, if it is a valid colour, always wins) |
| `selection` | `selection` | `bgLight` |
| `muted` (borders and lines) | `muted` | `bgLight` lightened 130 (≈ `#2f3145`) |
| `red` | `red` | `#f7768e` |
| `yellow` | `yellow` | `#e0af68` |
| `green` | `green` | `#9ece6a` |
| `cyan` | `cyan` | `#7dcfff` |
| `blue` | `blue` | `#7aa2f7` |
| `magenta` | `magenta` | `#bb9af7` |
| `orange` | `orange` | `#ff9e64` |
| `folderFill` | computed, THM-07 | ≈ `#333542` |
| `dark` | computed: HSL lightness of `bg` (= (max+min)/2, 0–255) < 128 | true |

- **THM-05** `[C]` *Lighten F* (F>100): convert to HSV, V ← V·F/100; if V exceeds 1, subtract the excess from S (minimum 0) and leave V = 1. *Darken F*: V ← V·100/F. Lightening with F<100 is equivalent to darkening with 10000/F.
- **THM-06** `[C]` Derived colours for the style sheet:

| Token | Calculation |
|---|---|
| `hover` | `bgLight` lightened 125 if the theme is dark; «aclarado 95» (lightened 95, i.e. slightly darker) if it is light |
| `accentText` (text on accent) | `bg` if the HSL lightness of `accent` > 140; otherwise, `fg` |
| `selA` (selected row) | `accent` with alpha 70/255 |
| `selI` (selected in an unfocused window or view) | `accent` with alpha 40/255 |
| `hovA` (row under the mouse) | `fg` with alpha 18/255 |
| `alt` (alternating rows) | `bgLight` with alpha 60/255 |

- **THM-07** `[C]` `folderFill` (fill of the folders in the line style). WCAG luminance and contrast: linear component = v/12.92 if v ≤ 0.04045, otherwise ((v+0.055)/1.055)^2.4; L = 0.2126R+0.7152G+0.0722B; contrast = (Lmax+0.05)/(Lmin+0.05). Steps:
  1. base = `lighter_background` **if the theme provides it** and |L(base) − L(bg)| > 0.004; otherwise, linear mix (in sRGB) of `bg` with 8 % of `fg`.
  2. If contrast(base, bg) ≥ 1.4, it is used as is.
  3. Otherwise, towards black if L(bg) > 0.179, or towards white otherwise: 18-step binary search for the **minimum** mix that reaches 1.4.
  4. Round to 8 bits and, if it fell short, advance 1/255 at a time (max. 255 steps).
- **THM-08** `[C]` Terminal palette, 16 colours. 0–7: `bgDark`, `red`, `green`, `yellow`, `blue`, `magenta`, `cyan`, `fg`. 8: `muted`; 9–14: keys `bright_red`, `bright_green`, `bright_yellow`, `bright_blue`, `bright_magenta`, `bright_cyan` (fallback: its normal colour); 15: `bright_foreground` (fallback `fg`).
- **THM-09** `[O]` Then, if `ghostty.conf` opens (same two folders and same order as THM-01), its lines `^\s*palette\s*=\s*(\d+)\s*=\s*(#[0-9A-Fa-f]{6})` with index < 16 replace those colours. Why: themes carry the full palette there; `colors.toml` has no white or black.
- **THM-10** `[C]` Colours by function outside the style sheet: git names new = `green`, modified = `yellow`, conflict = `red`; broken link = `red`; hidden file and columns other than the name = `fgDim`; disk usage bar = `accent`, or `red` above 90 %.
- **THM-11** `[C]` Each load increments a generation counter. Already created icons and windows compare it to repaint themselves with the new colours without being rebuilt.

**Windows:** system colours (accent and light/dark mode from Personalisation, `UISettings`) on the same table of tokens and fallbacks; `colors.toml` does not exist. The live change arrives with `WM_SETTINGCHANGE` / `ColorValuesChanged`.

### Theme: live change

- **THM-12** `[O]` The folder `~/.local/state/omarchy/current`, its file `theme.name`, `$CFG/fontconfig/fonts.conf` and `$CFG/omarchy/shell.toml` are watched (event-driven, no polling), whichever exist.
- **THM-13** `[O]` After the last notification it waits **600 ms** (each new notification restarts the wait), because the theme is copied file by file. Then the replaced ones are added back to the watch.
- **THM-14** `[O]` It only reloads if the fingerprint changed: content of `theme.name` + modification time in ms of `theme/colors.toml`, `fonts.conf` and `shell.toml`. Why: Omarchy touches the same folder when rotating the wallpaper, and that must not reload anything.
- **THM-15** `[O]` On reload: colours → font, palette and style sheet → icons → settings notification to all windows (sidebar, panes and terminal repaint).
- **THM-16** `[C]` Startup order: settings → language → theme → icons → style. The theme needs `look/accent` and no text may be created before the language.

**Windows:** THM-12 to THM-14 do not apply; reacting to the system notification and reloading is enough.

### Typography

- **THM-17** `[L]` `look/uiFont` = 0 (system): `font-name` from `gsettings` is used (format «Familia Tamaño» (Family Size): split at the **last** space, size in points with decimals). If missing or the size is not a number > 0, the toolkit's default font.
- **THM-18** `[L]` Desktop settings: **a single** call `gsettings list-recursively org.gnome.desktop.interface` per theme load, with a maximum wait of 1500 ms. Each line is `esquema clave valor…`; the outer single quotes are removed. Without `gsettings`, empty values. The cache is cleared when the theme changes.
- **THM-19** `[L]` Text cursor blinking: `cursor-blink` = `false` → does not blink; otherwise, `cursor-blink-time` in ms if > 0.
- **THM-20** `[L]` THM-17 (gsettings font) and THM-19 only apply when Luna has done without the toolkit's GTK integration, which is the normal case: variable `QT_QPA_PLATFORMTHEME` empty or `gtk3` and `LUNA_GTK3` undefined. Why: loading GTK cost ~20 MB and 5 threads just to find out a font. Child processes receive the variable's original value.
- **THM-21** `[O]` `look/uiFont` = 1 (Omarchy's, like Files). Family: in `$CFG/fontconfig/fonts.conf`, the first `<string>monospace</string>` followed (on any later line) by `<edit … name="family" …><string>FAMILIA</string>`; if it does not appear, the family that «monospace» resolves to. Size: `base-size` **inside the `[font]` section** of `$CFG/omarchy/shell.toml`, in points; if missing, the system's is kept. A `base-size` from another section is ignored (test).
- **THM-22** `[C]` The chosen font reaches **all** controls (views, menus, labels, buttons, headers, notices…) and, when going back to 0, each one recovers its own. Why: the views stayed in Adwaita Sans while everything else changed, and the desktop portal re-imposed its font after startup.
- **THM-23** `[C]` Monospace font (permissions octal, text preview, terminal): the system's fixed font.
- **THM-24** `[O]` Glyph font: among the installed families in alphabetical order whose name contains «Nerd Font» and not «Propo», the first that also contains «Mono»; if none contains it, the last one found.

**Windows:** system font (Segoe UI Variable, `SystemParametersInfo`), blinking with `GetCaretBlinkTime`, monospace Cascadia Mono or Consolas. THM-21 does not apply. If the glyphs are kept, bundle the font with the program instead of looking for it.

### Base palette

- **THM-25** `[C]` Window `bgDark`/text `fg`; fields and lists `bg`/`fg`; alternating rows, buttons and tooltips `bgLight`/`fg`; selection `accent` with text `bg`; field placeholder text `fgDim`; links `accent`; disabled texts `fgDim`.

### Control sizes and style

- **THM-26** `[C]` **R** = `look/cornerRadius` limited to 0–16 (default 6). **RS** = min(R, 4) for small things (buttons, rows, menu options), so they do not end up looking like pills.
- **THM-27** `[C]` Style table (border «1 X» = 1 px solid in colour X; padding = vertical horizontal in px):

| Element | Background / text | Border | Radius | Padding and sizes |
|---|---|---|---|---|
| Any control | `bgDark` / `fg` | — | — | — |
| Tooltip | `bgLight` / `fg` | 1 `muted` | 0 | 4 |
| Text field, editor, number, drop-down | `bg` / `fg`; selection `selection`/`fg` | 1 `muted`; with focus `accent` (not the multi-line editor) | R | 4 7 |
| Drop-down arrow | — | no border | — | 18 wide |
| Drop-down list | `bgLight`, selection `selection` | 1 `muted` | 0 | — |
| Button | `bgLight`; hover `hover`; pressed `selection` | 1 transparent | RS | 4 8 |
| Tool button | transparent; hover `hover`; pressed or checked `selection` | 1 transparent | RS | 4 8; no menu indicator |
| Primary or default button | `accent` / `accentText`, bold | 1 transparent | RS | 4 8 |
| Logo button | transparent, bold; hover or pressed `hover` | 1 transparent | RS | 2 8 2 4 (top, right, bottom, left) |
| Path breadcrumb | the current one: transparent / `accent`, bold | 1 transparent | RS | 3 5 |
| File view | `bg`; alternating `alt` | none, no focus frame | — | — |
| Row or item | hover `hovA`; selected `selA`/`fg`; inactive window `selI` | — | RS | 1 |
| Column header | `bg` / `fgDim` | 1 `muted` bottom only | 0 | 4 6 |
| Tab | `bgLight` / `fgDim`; hover (not current) `hover`/`fg`; current `accent`/`accentText` in bold | — | R | 5 12; margin 4 2 (the first one 6 on the left); minimum width 70 |
| Tab × | transparent / `accentText` bold; hover colour `bgDark` | — | — | 0 |
| Scroll bar | transparent; handle `muted` | — | 1 | 6 thick, margin 1, handle min. 28, no arrows |
| Menu | `bgLight` | 1 `muted` | 0 | 4 |
| Menu option | selected `selection` | — | RS | 5 22 5 10; icon with 6 on the left |
| Menu separator | `muted` | — | — | 1 high, margin 4 6 |
| Secondary text / section title | `fgDim` / `fgDim` bold | — | — | — |
| Pane in split view | `bg` | 2 `muted`; active 2 `accent` | R | — |
| Pane title | `bg`; on the active one, text `accent` | — | — | — |
| Path bar | `bg` | 1 `muted` | R | inner field without border, 2 4 |
| Button group («Iconos juntos») | `bg`; buttons without border or radius | 1 `muted` | R | — |
| Header and tab row | `bgDark` | 1 `muted` bottom only | — | — |
| Running jobs and status bar | `bgDark`; status with text `fgDim` | 1 `muted` top only | — | — |
| Checkbox | `bg`; checked `accent` with border `accent` | 1 `muted` | 2 | 14×14 |
| Progress bar | `bg`; progress `accent` | — | 1 | 6 high |
| Page tab (Settings) | `bgLight`; hover `hover`; open `accent`/`accentText` bold | 1 transparent | R | 7 14 |
| «Cerrar» button (outline) | transparent / `accent` bold; hover `selA` | 1 `accent` | R | 7 28 |
| Horizontal rule | `muted` | — | — | 1 high |

- **THM-28** `[C]` Drop-downs with many options open as a list of a few rows (10) with a scroll bar, never as a surface taller than the screen (the 20+ icon themes could not be scrolled through on Wayland; there is a test with 25 rows).
- **THM-29** `[C]` `look/moduleGap` = 0 (joined): edge-to-edge bands without spacing; 1 px `muted` line between them; 5 px draggable splitter between sidebar/content and content/terminal, with the line painted against the content. Split view: 6 px around both panes and 8 between them.
- **THM-30** `[C]` `look/moduleGap` = 1 (cards): header, tab row, jobs, terminal, sidebar and pane switch to background `bg`, border 1 `muted`, radius R; path bar and button groups to background `bgDark`; status bar without top line. Window margins 6, 6, 6 and 2 at the bottom; spacing 6; 6 px splitters without a line; split panes keep their 2 px. Inner margins: sidebar 4 per side (with «juntos» (joined): 6, 2, 4, 0 for left, top, right, bottom), terminal 3 (joined: 0).
- **THM-31** `[C]` Changes to accent, roundness, spacing, font and icons are visible immediately in all windows, also while dragging the slider. The style is only reapplied if the resulting text changed.
- **THM-32** `[C]` Dialog buttons carry no icons and follow GNOME order: Cancel on the left, action on the right.
- **THM-33** `[C]` Tree arrows: an angle with a 1.5 px stroke, round tips, 3.5 px half-side, text colour at 60 % (100 % on hover); pointing right if closed and down if open. No guide lines; nothing on items without children.

**Windows:** everything applies, except THM-32: there the action goes first and Cancel on the right.

### Icons: styles and lookup

- **ICO-01** `[C]` `look/iconStyle`: 0 system icon theme; 1 Nerd Font glyphs coloured with the palette; 2 lines, like Files (Folio). With 2, the icon view is drawn as tiles.
- **ICO-02** `[L]` Active theme: `look/iconTheme`; if empty, `icon-theme` from gsettings; otherwise, `Settings/gtk-icon-theme-name` from `~/.config/gtk-3.0/settings.ini`; otherwise, `Adwaita`. Fallback theme: `hicolor`. If there is no other fallback path, also `/usr/share/pixmaps`.
- **ICO-03** `[L]` Theme folders, in this order: `~/.icons` (if it exists), the `icons` folders of `$DATA`, the ones bundled with Luna (ICO-05) and the internal resources. A theme installed on the system wins over the bundled one with the same name.
- **ICO-04** `[L]` Selectable themes: subfolders with an `index.theme` that has a line starting with `Directories=` (this discards cursor-only themes; Yaru ships cursors and was previously taken for one). `default` and `hicolor` are excluded; no duplicates; alphabetical order, case-insensitive.
- **ICO-05** `[L]` Own folders: `<carpeta del ejecutable>/../share/luna/icons` and `luna/icons` of each `$DATA`; in development builds, if there are none, the source tree's `data/icons`.
- **ICO-06** `[C]` Bundled icons: Yaru 27.04.0, 20 themes (`Yaru`, `-dark` and the variants `blue`, `magenta`, `olive`, `prussiangreen`, `purple`, `red`, `sage`, `wartybrown`, `yellow`, each light and `-dark`), ~26 MB, CC BY-SA 4.0. A theme is marked «%1 (incluido en Luna)» only if it is not also on the system. Only Luna uses them; they do not change the desktop theme.
- **ICO-07** `[L]` Inheritance is respected (`Inherits=`): whatever a variant does not draw is supplied by the base theme.
- **ICO-08** `[C]` Drawn icons are stored by (size, screen scale, state); they are cleared when colour, roundness 0↔>0 or style change. Already created buttons change style without being rebuilt (test).
- **ICO-09** `[C]` Disabled icon: the same with alpha 110/255.
- **ICO-10** `[C]` «sin permiso de lectura» (no read permission) emblem on any icon: `red` disc of diameter max(7, 42 % of the height), in the bottom right corner, `bg` border of max(1, 9 %) of the diameter and a `bg` X with stroke max(1.2, 14 %), at 31 % from the edge, round tips. Applies to folders and files that cannot be read.
- **ICO-11** `[C]` In styles 1 and 2, a `text/*` file with the owner's execute permission uses the `application/x-shellscript` icon. In style 0, it does not.
- **ICO-12** `[L]` Icon of an application: absolute path → that file; name → the theme's; empty or not found → `application-x-executable`.
- **ICO-13** `[C]` Luna's icon (window, logo button and «Acerca de») is `luna` from the theme and, if missing, the internal `luna.svg`.

**Windows:** style 0 → Explorer icons (`SHGetFileInfo`/`IShellItemImageFactory`) or, by default, the bundled Yaru. Themes are only looked up in Luna's folder; gsettings and GTK do not apply. ICO-11 is decided by extension (`.exe`, `.bat`, `.cmd`, `.ps1`).

### Line icons (style 2)

- **ICO-14** `[C]` The strokes **are reused from `src/lineicons.cpp`** (SVG stroke data in a 24×24 box, no fill). Many come from Folio (MIT, © 2026 David Heinemeier Hansson): the full licence notice must be kept.
- **ICO-15** `[C]` Names with a stroke, with their aliases: `documents`, `downloads`, `pictures`=`image`, `music`, `videos`, `archive`, `disc`, `code`=`projects`, `spreadsheet`, `presentation`, `font`, `database`, `package`, `executable`, `recent`, `trash`, `drive`=`disk`=`root`, `eject`, `mount`, `desktop`=`peer`, `network`, `folder`=`bookmark-folder`, `back`, `forward`, `filter`, `icons`=`grid`, `list`=`menu`, `columns`, `sort`, `play`, `pause`, `open`, `audio`, `check`, `close`, `up`, `chevron`, `search`, `zoomin`, `zoomout`, `compact`, `details`, `tree`, `split`, `sidebar`, `refresh`, `newfolder`, `plus`=`newtab`=`add`=`bookmark-add`, `terminal`, `settings`, `edit`, `copy`, `cut`, `paste`, `info`, `lock`, `unlock`, `star`=`starred`, `restore`, `history`, `crumbs`, `hidden`, `cancel`, `phone`, `git`=`branch`, `home`, `trash-full`, `usb`, `bookmark`, `cloud`, `dropbox`, `games`, `books`, `work`, `templates`, `public`, `file`.
- **ICO-16** `[C]` Unknown name: it has no stroke (empty string) and when drawn shows the blank page (`file`). No icon requested by the interface may fall into that (test).
- **ICO-17** `[C]` Stroke width at `px` pixels: clamp(px·0.068; 1.4; 3.2) px, i.e. ·24/px in box units.
- **ICO-18** `[C]` If R > 0, boxes have 2-unit corners (1 for small ones), round caps and joins; if R = 0, square corners, square cap and miter join.
- **ICO-19** `[C]` Colours: folders and places in `accent`; files in `fgDim`; sidebar, top bar and menus in `fg`; `bookmark-add` in `fgDim`. In tiles, colour by type: package and disc `yellow`; archive, presentation and database `orange`; spreadsheet `green`; document `blue`; code `cyan`; image and music `magenta`; video and executable `red`; rest `fgDim`.

### Icons: MIME type → drawing

- **ICO-20** `[C]` **Kind («kind») of each MIME type** (style 2, tiles and grouping by type). Evaluated in this order:

| Order | Rule | Kind |
|---|---|---|
| 1 | `inode/directory` | `folder` |
| 2 | starts with `image/` | `pictures` |
| 3 | starts with `video/` | `videos` |
| 4 | starts with `audio/` | `music` |
| 5 | starts with `font/` or contains `font` | `font` |
| 6 | exact list (below) | its own |
| 7 | starts with `text/x-` or `text/rust`, or contains `script` or `source` | `code` |
| 8 | starts with `text/` | `documents` |
| 9 | everything else | `file` |

  Exact lists (no prefix = `application/`):
  - `documents`: `pdf`, `msword`, `vnd.ms-word`, `rtf`, `text/rtf`, `epub+zip`, `vnd.apple.pages`, `x-abiword`, `x-fictionbook+xml`, `vnd.oasis.opendocument.text`, `vnd.openxmlformats-officedocument.wordprocessingml.document`, `text/markdown`, `text/x-log`, `text/x-readme`, `text/x-rst`, `text/x-authors`, `text/x-changelog`, `text/x-copying`.
  - `spreadsheet`: `text/csv`, `text/tab-separated-values`, `vnd.ms-excel`, `vnd.apple.numbers`, `x-gnumeric`, `vnd.oasis.opendocument.spreadsheet`, `vnd.openxmlformats-officedocument.spreadsheetml.sheet`.
  - `presentation`: `vnd.ms-powerpoint`, `vnd.apple.keynote`, `vnd.oasis.opendocument.presentation`, `vnd.openxmlformats-officedocument.presentationml.presentation`.
  - `database`: `vnd.sqlite3`, `x-sqlite3`, `x-sqlite2`, `vnd.ms-access`, `x-msaccess`, `x-dbf`, `x-lmdb`.
  - `package`: `x-rpm`, `vnd.debian.binary-package`, `x-alpm-package`, `vnd.appimage`, `vnd.flatpak`, `vnd.flatpak.ref`, `vnd.flatpak.repo`, `x-msi`, `vnd.snap`.
  - `disc`: `x-iso9660-image`, `x-cd-image`, `vnd.efi.img`, `vnd.efi.iso`, `x-apple-diskimage`, `x-qemu-disk`, `x-vmdk-disk`, `x-vhdx-disk`, `x-vhd-disk`, `x-nrg`, `x-cue`, `x-raw-disk-image`.
  - `archive`: `zip`, `x-tar`, `gzip`, `x-xz`, `x-bzip2`, `zstd`, `x-lz4`, `x-lzip`, `x-lzma`, `x-7z-compressed`, `vnd.rar`, `x-rar`, `x-cpio`, `x-compressed-tar`, `x-xz-compressed-tar`, `x-zstd-compressed-tar`, `x-bzip2-compressed-tar`, `x-bzip-compressed-tar`, `java-archive`.
  - `executable`: `x-executable`, `x-pie-executable`, `x-sharedlib`, `x-msdownload`, `x-dosexec`, `x-mach-binary`, `x-object`, `x-shellscript`, `x-desktop`.
  - `code`: `json`, `javascript`, `xml`, `x-yaml`, `toml`, `text/html`, `text/css`, `text/javascript`, `x-php`, `sql`.

- **ICO-21** `[O]` **Style 1**, glyph (Unicode code point) and palette colour. First exact match:

| MIME | Glyph | Colour |
|---|---|---|
| `inode/directory` | F07B | accent |
| `application/pdf` | F1C1 | red |
| `zip`, `x-tar`, `x-7z-compressed`, `x-rar`, `vnd.rar`, `gzip`, `x-compressed-tar`, `x-xz-compressed-tar`, `x-zstd-compressed-tar`, `x-bzip2` | F1C6 | yellow |
| `x-shellscript` | F120 | green |
| `x-executable`, `vnd.appimage` | F013 | green |
| `x-sharedlib` | F013 | fgDim |
| `x-iso9660-image`, `x-cd-image` | F0A0 | yellow |
| `json` | E60B | yellow |
| `application/javascript`, `text/javascript` | E74E | yellow |
| `text/x-python`, `text/x-python3` | E606 | blue |
| `text/x-csrc` / `text/x-chdr` | E61E | blue / magenta |
| `text/x-c++src` / `text/x-c++hdr` | E61D | blue / magenta |
| `text/rust`, `text/x-rust` | E7A8 | orange |
| `text/html` | E736 | orange |
| `text/css` | E749 | blue |
| `text/markdown` | E73E | fg |
| `text/x-lua` | E620 | blue |
| `text/x-go` | E626 | cyan |
| `text/x-java` | E738 | red |
| `x-desktop` | F135 | accent |
| `text/x-makefile` | F085 | fgDim |
| ODT, DOCX, `msword` | F1C2 | blue |
| ODS, XLSX, `vnd.ms-excel`, `text/csv` | F1C3 | green |
| ODP, PPTX, `vnd.ms-powerpoint` | F1C4 | orange |
| `inode/symlink` | F0C1 | red |
| `x-bittorrent` | F019 | cyan |
| `vnd.flatpak.ref` | F187 | accent |

  Otherwise, in this order: `image/*` F1C5 magenta; `video/*` F1C8 orange; `audio/*` F1C7 cyan; `font/*` or contains `font` F031 fg; `text/*` or contains `xml`, `yaml` or `toml` F0F6 fg; rest F016 fgDim. The glyph takes 82 % of the height (min. 6 px), centred.
- **ICO-22** `[L]` **Style 0**: first icon that exists of: the MIME type with `/` changed to `-`; the icon and then the generic icon given by the shared-mime-info database; `text-x-generic`; `unknown`. Folders: `folder`.

**Windows:** derive the MIME type from the extension with an own table (shared-mime-info does not exist) so that ICO-20 stays the same; it is advisable to add `x-ms-dos-executable`/`.exe`/`.msi` to its types.

### Icons for places, sidebar and buttons

- **ICO-23** `[C]` Special folders have their own icon in the views, only by **exact path**: home, Desktop, Documents, Downloads, Music, Pictures and Videos (according to XDG; those pointing to the home folder are ignored), `~/Projects`, `~/Dropbox` and `~/.local/share/Trash/files`. All others, the normal folder icon.
- **ICO-24** `[L]` Place icons (views, path bar and menus). Style 0: first name that exists, or the last one in the list. Style 1: glyph in `accent`. Style 2: stroke with the same name or `folder`.

| Class | Theme names (style 0) | Glyph (style 1) |
|---|---|---|
| home | user-home, folder-home, go-home | F015 |
| desktop | user-desktop, folder-desktop | F108 |
| documents | folder-documents | F15C |
| downloads | folder-download, folder-downloads | F019 |
| music | folder-music | F001 |
| pictures | folder-pictures, folder-images | F03E |
| videos | folder-videos, folder-video | F03D |
| trash / trash-full | user-trash, trash-empty / user-trash-full, user-trash | F1F8 |
| drive / root | drive-harddisk, drive-harddisk-system / the other way round | F0A0 |
| usb | drive-removable-media-usb, drive-removable-media, media-removable | F287 |
| bookmark | folder | F07B |
| projects | folder-development, folder-code, folder-projects, folder | F121 |
| dropbox | folder-dropbox, dropbox, folder | F16B |
| network | network-workgroup, folder-remote | F0E8 |
| recent | document-open-recent, folder-recent | F017 |
| starred | starred, emblem-favorite, folder | F005 (yellow) |
| bookmark-add | always a glyph, also in style 0 | F067 (fgDim) |
| other | folder | F07B |

- **ICO-25** `[L]` Sidebar icons (styles 0 and 1): the first `-symbolic` icon that exists, **tinted entirely with `fg`**; if none exists, the Material glyph in `fg`. With style 2, the stroke in `fg`.

| Class | `-symbolic` names | Glyph |
|---|---|---|
| home | user-home | F02DC |
| downloads | folder-download | F01DA |
| documents | folder-documents | F0219 |
| music | folder-music | F075A |
| pictures | folder-pictures | F02E9 |
| videos | folder-videos | F0567 |
| desktop | user-desktop | F01C4 |
| templates | folder-templates | F0224 |
| public | folder-publicshare | F0496 |
| dropbox | folder-dropbox, dropbox | F01E3 |
| cloud | folder-cloud, folder-remote | F015F |
| code | folder-code, applications-development | F0169 |
| games | folder-games, applications-games | F02B4 |
| books | folder-books, accessories-dictionary | F00BA |
| work | folder-work | F00D6 |
| folder and unknown ones | folder | F024B |
| trash | user-trash | F0A7A |
| trash-full | user-trash-full, user-trash | F0A7A |
| drive | drive-harddisk | F02CA |
| usb | drive-removable-media, media-removable | F0553 |
| phone | phone, phone-apple-iphone | F011C |
| network | network-server, folder-remote | F048D |
| add | list-add | F0415 |
| recent | document-open-recent, history | F02DA |
| starred | starred, non-starred | F04CE |

- **ICO-26** `[C]` Class of a bookmark: home folder → `home`; `/` → `drive`; XDG folders by exact path; otherwise, by the **folder name in lowercase**: `dropbox`→dropbox; `nextcloud`, `onedrive`, `google drive`, `mega`, `drive`→cloud; `proyectos`, `projects`, `code`, `src`, `dev`, `git`, `repos`→code; `juegos`, `games`, `roms`→games; `libros`, `books`→books; `trabajo`, `work`→work; `descargas`, `downloads`→downloads; `documentos`, `documents`→documents; `música`, `musica`, `music`→music; `imágenes`, `imagenes`, `pictures`, `fotos`, `photos`→pictures; `vídeos`, `videos`→videos; `escritorio`, `desktop`→desktop; `plantillas`, `templates`→templates; `público`, `publico`, `public`→public; rest `folder`.
- **ICO-27** `[C]` Buttons and menus: with styles 0 and 1, Nerd Font glyph in `fg`; with 2, the stroke with the same name. Glyphs: back F053, forward F054, up F077, search F002, menu F0C9, icons F00A, compact F0CA, list F03A, details F0CE, tree F1BB, columns F0DB, split F2D2, sidebar F2D0, sort F0DC, refresh F021, close F00D, eject F052, newfolder F07B, newtab F067, terminal F120, settings F013, edit F040, copy F0C5, cut F0C4, paste F0EA, trash F1F8, info F05A, open F07C, lock F023, star F005, restore F0E2, network F0E8, crumbs F0C1, chevron F078, hidden F070, zoomin F00E, zoomout F010, cancel F05E, play F04B, disk F0A0, image F03E, phone F10B, git F1D3, archive F187, history F1DA, plus F067, check F00C, unlock F09C, branch F126, pause F04C; unknown F128.

**Windows:** for ICO-25 and ICO-27 always use the strokes from ICO-15 (they do not depend on themes or fonts). Special folders with `SHGetKnownFolderPath`.

### Sidebar: content

- **SID-01** `[C]` Sections in this order: **Places**, **Bookmarks**, **Tags**, **Devices**, **Network**. Headers are painted in uppercase, bold, 85 % size and `fgDim`; they neither collapse nor can be selected.
- **SID-02** `[C]` Places (if `sidebar/places`): Home folder; Desktop, Documents, Downloads, Music, Pictures, Videos (only if the XDG folder exists and is not home); Recent (`recent:///`); Starred (`starred:///`); Trash (`~/.local/share/Trash/files`), with the full icon if it has any item, hidden ones included. The trash state is read when the bar is rebuilt.
- **SID-03** `[L]` Bookmarks (if `sidebar/bookmarks`): file `~/.config/gtk-3.0/bookmarks`, shared with Nautilus. One line per bookmark: `URI[ etiqueta]` (the first space separates). Lines without `://` are ignored. `file://` is decoded to a path; other schemes are stored as URIs.
- **SID-04** `[C]` Displayed name: the label or, if there is none, the folder name; for remotes, server + path. Bookmarks whose path is already in Places are omitted (they stay in the file). If the folder does not exist, the name is in `fgDim`.
- **SID-05** `[L]` On writing, the whole file is regenerated: encoded URI and, if there is a label, space + label. The folder is created if missing. If it cannot be opened, nothing happens and there is no warning.
- **SID-06** `[C]` Add (Ctrl+D, menu or drop): at the end; if the path is already there, nothing. Ctrl+D does nothing in virtual places or as administrator.
- **SID-07** `[C]` Tags: only if Places is enabled and something is tagged. One item per colour **in use**, in the order Red, Orange, Yellow, Green, Blue, Purple, Grey; path `tag:///0`…`tag:///6`; icon: dot of its colour at 60 % of the size. The bar is rebuilt only when a colour appears or disappears.
- **SID-08** `[L]` Devices (if `sidebar/devices`). First «Sistema de archivos» (File system) (`/`), with a usage bar and no eject. Then the volumes mounted under `/run/media/`, `/media/` or `/mnt/` that are ready: volume label or folder name, usage bar and eject button. Tooltip: «%1 libres de %2» and, on the second line, the device; sizes in decimal GB (÷10⁹) with one decimal and a dot.
- **SID-09** `[L]` Connected unmounted partitions: `lsblk -J -b -o PATH,LABEL,SIZE,MOUNTPOINT,FSTYPE,HOTPLUG,RM,TYPE` **in the background** (so as not to slow down startup), cut off at 3 s. Children are walked before the parent and whatever has `hotplug` or `rm`, a non-empty `fstype`, a null `mountpoint`, `type` `part` or `disk` and is not already listed as mounted is shown. Name: label or «Volumen de %1 GB»; tooltip «%1 · sin montar (clic para montar)». If the bar was rebuilt in the meantime, the result is thrown away.
- **SID-10** `[C]` Usage = 1 − available to the user / total. Bar 3 px high with radius 1.5, background `muted`, fill `accent` (`red` if > 0.9), aligned with the text (icon + 16 px) and up to 36 px from the right edge; the row grows 6 px.
- **SID-11** `[C]` Network (**always visible**, no checkbox): connected servers (with eject; tooltip = URI), discovered servers not already connected and, always at the end, «Conectar a un servidor».
- **SID-12** `[L]` Discovered: phone icon and tooltip «Luna Android en %1 (SFTP)» if they announce themselves with `luna=1`; otherwise, network icon and the URI. They are compared with the connected ones by looking for their address inside the mounted URI. When the list changes only that segment is rebuilt.

**Windows:** bookmarks in Luna's own file (or «Acceso rápido» (Quick Access) through the Shell); devices with `GetLogicalDrives`, `GetVolumeInformation` and `GetDiskFreeSpaceEx`, connection notifications with `WM_DEVICECHANGE`; volumes mount themselves, so SID-09 does not apply. Trash: Shell virtual folder (`SHQueryRecycleBin`).

### Sidebar: appearance and size

- **SID-13** `[C]` Background `bgDark`, no frame, no indentation, no keyboard focus. Minimum width 120 px, maximum 300.
- **SID-14** `[C]` Row height = max(text height, icon + {4 compact, 10 normal, 16 wide}); header = its height + 4 + 3 × spacing (0, 1, 2).
- **SID-15** `[C]` Text: `sidebar/fontPt` if > 0; otherwise, the system's minus 1 pt, minimum 7.
- **SID-16** `[C]` Automatic width = widest line (headers: text + 10; with eject: + min(18, icon+2) + 14) + 8, between 120 and 300; in windows less than 720 px, at most half the window. It is recalculated when font or icons change **until the user drags the splitter**. The width is not saved between sessions.
- **SID-17** `[C]` Position according to `sidebar/right`; changes live.
- **SID-18** `[C]` Narrow window = width < 720 px. By default the bar is shown anyway. With `sidebar/autoHide` it is hidden, and F9 or the bottom button show it **only for the moment**, without touching `sidebar/visible`; when going back to ≥ 720 it is forgotten. Turning the option off while narrow brings it back instantly (test). The full content must fit in 636 px of width.
- **SID-19** `[C]` Outside that case, F9 and the button change `sidebar/visible`.
- **SID-20** `[C]` The first item whose path exactly matches the active pane's folder is highlighted; if none, there is no highlight.

### Sidebar: actions

- **SID-21** `[C]` Click: opens in the active pane and gives it focus. On a remote item without a local path, connects with its URI; on «Conectar a un servidor», opens the dialog.
- **SID-22** `[L]` Click on an unmounted volume: `udisksctl mount -b DISP --no-user-interaction`; when finished, `findmnt -n -o TARGET --source DISP` (max. 2 s, first line), the bar is rebuilt and the mount point is opened. If it fails, nothing is opened and there is no warning.
- **SID-23** `[C]` Middle click: opens any item with a path in a new tab (does not depend on `behavior/middleClickNewTab`).
- **SID-24** `[L]` Eject button (last 34 px of the row): `udisksctl unmount -b DISP --no-user-interaction`; if it exits with 0, `udisksctl power-off -b DISP --no-user-interaction` unattended and the pane goes to the home folder. The bar is always rebuilt. On a server: it disconnects and goes to the home folder.
- **SID-25** `[C]` Context menu. On an item (not a header), in order:

| Entry | Condition |
|---|---|
| Abrir · Abrir en pestaña nueva · Abrir en el otro panel (Open · Open in new tab · Open in the other pane) | has a local or virtual path |
| — separator — Renombrar marcador… · Quitar marcador (Rename bookmark… · Remove bookmark) | is a bookmark |
| — separator — Desconectar · Añadir a marcadores (Disconnect · Add to bookmarks) | connected server |
| — separator — Expulsar (Eject) | mounted removable volume |
| — separator — Vaciar papelera (Empty trash) | is the Trash |
| — separator — Mostrar lugares ☑ · Mostrar marcadores ☑ · Mostrar dispositivos ☑ (Show places · Show bookmarks · Show devices) | **always**, also on headers and on empty space |

- **SID-26** `[C]` «Renombrar marcador» (Rename bookmark): asks «Nombre:» with the current one. Spaces are trimmed; if it ends up empty or equal to the folder name, the label is removed. Cancel changes nothing. «Quitar marcador» (Remove bookmark) does not ask for confirmation and cannot be undone.
- **SID-27** `[C]` «Abrir en el otro panel» enables split view if it was not on.
- **SID-28** `[C]` «Expulsar» (Eject) from the menu does the same as the button, but does not change folder. «Añadir a marcadores» saves the URI.
- **SID-29** `[C]` **Dropping files:** on the Bookmarks header, the Network header or empty space → adds each local **folder** as a bookmark (files are ignored). On an item with a path → SID-30. On the other headers, unmounted volumes or remote bookmarks → nothing.
- **SID-30** `[C]` Depending on the target: Recent → nothing; Starred → stars them; tag → applies that colour; Trash → to the trash; folder → **copies** if Ctrl is pressed or if the first file is on another disk, otherwise **moves**. Files opened as administrator: only to folders; never to Starred, tags or Trash.
- **SID-31** `[C]` **Reordering bookmarks** by dragging them: the moved one ends up just **before** the bookmark it is dropped on; anywhere else, last. Only local bookmarks can be dragged with effect.
- **SID-32** `[L]` The bar is rebuilt 400 ms after the last change in `/run/media/$USER`, `/media`, `/dev/disk/by-uuid` (those that exist at startup) or the bookmarks file (it is watched again when another program replaces it). Also after each file operation, when mounting or disconnecting servers, when changing theme, font or icons and when changing the section checkboxes; not with other settings, because it looks at all mounts and launches lsblk.
- **SID-33** `[C]` When the window closes, the bar's child processes are disconnected and killed before destroying it (max. wait 1 s each). Why: closing during an lsblk crashed the program.

**Windows:** SID-22 does not apply. SID-24 → safe removal with `CM_Request_Device_Eject` (or `IOCTL_STORAGE_EJECT_MEDIA`); show the reason if it is in use. SID-32 → `WM_DEVICECHANGE` and watching of the own file.

### Settings: file and rules

- **SET-01** `[L]` File `$CFG/luna/luna.conf`, INI in UTF-8: `[grupo]` and `clave=valor`. Booleans `true`/`false`; list = items separated by `, `, in double quotes if they contain `;`, `,`, `=` or quotes; single-item list = plain text; empty list = `@Invalid()`; `\` and `"` are escaped with `\`. The new version must read the existing file.
- **SET-02** `[C]` Every change applies immediately in all windows. It is written **500 ms** after the first pending change (the wait is not restarted), and also on exit if something was left. Why: zooming with the wheel changes settings many times per second.
- **SET-03** `[C]` On save, **all** managed keys are written, also those at their default, without touching unknown ones. Closing a window always saves, with that window's tabs and split.
- **SET-04** `[C]` Missing key → default value. The table's limits are applied on reading.

### Settings: full table of keys

| Group/key | Type | Default | Values | Effect |
|---|---|---|---|---|
| `view/mode` | integer | 0 | 0 icons, 1 compact, 2 list, 3 detailed, 4 tree, 5 columns, 6 gallery *(Lana)* | View of new panes; changes with Ctrl+1…7 |
| `view/iconZoom` | integer | 2 | 0–5 → 32, 48, 64, 96, 128, 192 px (clamped when used) | Size in the icon view |
| `view/listZoom` | integer | 1 | 0–3 → 16, 22, 32, 48 px (clamped when used) | Size in the other views |
| `view/showHidden` | boolean | false | | Show hidden (Ctrl+H) |
| `view/foldersFirst` | boolean | true | | Folders before files |
| `view/sortColumn` | integer | 0 | 0 name, 1 size, 2 type, 3 modification, 4 permissions, 5 owner | Sort order |
| `view/sortDescending` | boolean | false | | Reverse order |
| `view/dateFormat` | integer | 0 | 0 relative, 1 local date and time, 2 ISO | Date format |
| `view/sizeIEC` | boolean | false | | true = KiB/MiB (1024), false = kB/MB (1000) |
| `view/showItemCounts` | boolean | true | | No. of items in the size column of folders |
| `view/groupBy` | integer | 0 | 0–2, clamped: no grouping, type, date | Icon view only |
| `view/pathbarText` | boolean | false | | false breadcrumbs, true editable text |
| `look/iconStyle` | integer | 0 | 0 theme, 1 glyphs, 2 lines | ICO-01 |
| `look/iconTheme` | text | empty | theme name; empty = system | ICO-02 |
| `look/uiFont` | integer | 0 | 0 system, 1 Omarchy | THM-17, THM-21 |
| `look/omarchyColors` | boolean | true | | **No effect** (read and written, nothing uses it) |
| `look/accent` | text | empty | `#rrggbb`; empty or invalid = the theme's | Accent colour |
| `look/cornerRadius` | integer | 6 | 0–16, clamped | R of THM-26 |
| `look/moduleGap` | integer | 0 | 0–1, clamped | THM-29, THM-30 |
| `look/viewFontPt` | decimal | 0 | 0 = system; points | Text of the views |
| `look/language` | text | empty | available code (`es`, `en_US`); empty or unknown = system | Applied on restart |
| `sidebar/right` | boolean | true | | Side of the bar |
| `sidebar/visible` | boolean | true | | Show it (F9) |
| `sidebar/autoHide` | boolean | false | | SID-18 |
| `sidebar/places` | boolean | true | | Places section (and Tags) |
| `sidebar/bookmarks` | boolean | true | | Bookmarks section |
| `sidebar/devices` | boolean | true | | Devices section |
| `sidebar/iconSize` | integer | 16 | px; the interface offers 12, 14, 16, 18, 20, 24, 32 | SID-14 |
| `sidebar/fontPt` | decimal | 0 | 0 = automatic | SID-15 |
| `sidebar/spacing` | integer | 1 | 0 compact, 1 normal, 2 wide | SID-14 |
| `behavior/singleClick` | boolean | false | | Open with a single click |
| `behavior/confirmTrash` | boolean | false | | Ask before trash |
| `behavior/confirmDelete` | boolean | true | | Ask before deleting (as administrator it always asks) |
| `behavior/middleClickNewTab` | boolean | true | | Middle click on folders in the views |
| `behavior/smoothScroll` | boolean | true | | Animate the mouse wheel |
| `behavior/wheelSpeed` | integer | 100 | 25–500 %, clamped | Wheel speed |
| `behavior/touchSpeed` | integer | 250 | 25–500 %, clamped | Touchpad speed |
| `behavior/restoreSession` | boolean | true | | Reopen `session/*` if started without paths |
| `behavior/typeToSearch` | boolean | true | | true filters, false jumps to the name |
| `behavior/searchRecursive` | boolean | false | | «Subcarpetas» checked when searching |
| `behavior/executableText` | integer | 0 | 0 ask, 1 open as text, 2 run | Programs and scripts |
| `behavior/trashDays` | integer | 0 | 0–3650, clamped; 0 = never | Deletes the oldest items from the trash: 20 s after startup, every 6 h and when the value changes |
| `behavior/previewAudio` | boolean | true | | Play 30 s in the preview |
| `thumbs/enabled` | boolean | true | | Thumbnails |
| `thumbs/maxMB` | integer | 50 | the interface, 1–2000 (MiB) | Cap for images, PDF and Office |
| `thumbs/videos` | boolean | true | | Videos and music cover art |
| `thumbs/pdf` | boolean | true | | PDF **and Office documents** |
| `thumbs/books` | boolean | true | | EPUB, comics and fonts |
| `toolbar/style` | integer | 0 | 0 icons only, 1 icons and text, 2 together | Header; the text is hidden at < 720 px |
| `toolbar/iconSize` | integer | 1 | 0–2 → 16, 20, 24 px | Buttons with height icon + 16 |
| `toolbar/layout` | list | `menu, \|, back, forward, up, \|, path, \|, search` | SET-06 | Order of the header |
| `toolbar/logoFirst` | boolean | — | always written as `true` | Migration marker, SET-09 |
| `toolbar/forward`, `toolbar/up`, `toolbar/search` | boolean | true | | Only for migration, SET-08; still written |
| `git/webHosts` | list | empty | `host[:ssh port]=address` | *(Lana)* GIT-22: where the web of a site known only by its ssh is |
| `terminal/command` | text | `xdg-terminal-exec` | command | Separate terminal (Shift+F4) |
| `terminal/height` | integer | 200 | px; when used ≥ 80 and ≤ height − 120 | Built-in terminal |
| `terminal/clickInserts` | boolean | true | | A click on a file types its name |
| `session/tabs` | list | empty | paths | Folder of the first pane of each tab; administrator ones are saved as a normal path, so as not to ask for the password at startup |
| `session/split` | boolean | false | | Split view on restore |

- **SET-05** `[C]` Keys written **directly** by other parts, immediately:

| Key | Format | Limit |
|---|---|---|
| `starred/paths` | list of paths, most recently starred first | — |
| `tags/paths` | list `color\|ruta` (colour 0–6), most recent first; invalid or repeated entries are ignored | — |
| `recent/files` | list `ms_desde_1970\|ruta`, most recent first | 200 |
| `remote/recent` | list of URIs **without password**; on reading, old ones that had one are cleaned up | 12 |
| `transfer/recent` | last destinations of Move to/Copy to (the menu shows 5) | 8 |

- **SET-06** `[C]` Normalisation of `toolbar/layout`. Valid elements: `back`, `forward`, `up`, `path`, `search`, `menu`; `|` separates groups; `-x` hides keeping the place. Steps: discard unknown and repeated names (the first wins); discard leading and consecutive `|`; remove the `-` from `path` and `menu`; add the missing ones at the end, hidden except `path` and `menu`; remove trailing `|`.
- **SET-07** `[C]` On save, leftovers are deleted: `behavior/scrollSpeed`, `toolbar/view`, `toolbar/split`, `toolbar/sidebar`.
- **SET-08** `[C]` Migration 1: if `toolbar/layout` is empty and `toolbar/forward` exists, the layout is `menu | back [-]forward [-]up | path | [-]search`, hiding those that were `false`.
- **SET-09** `[C]` Migration 2, once (if `toolbar/logoFirst` is not `true`): if the normalised layout is the old default (`back forward up | path | search menu`), it switches to the new one. A custom layout is not touched.

**Windows:** `%APPDATA%\Luna\luna.conf` with the same keys. `terminal/command` defaults to `wt.exe -d .`; `look/iconTheme` and `look/uiFont=1` do not apply. In the recents, `|` cannot appear in Windows paths, so the format works.

### Settings window

- **SET-10** `[C]` Title «Ajustes de Luna» (Luna settings), 900×640 px, modal. Opened with Ctrl+, or from the menu. Margins 22, 18, 22, 16 (left, top, right, bottom), spacing 12. From top to bottom: «Ajustes» (13 pt, bold), page buttons (spacing 8, width reserved for bold), 1 px rule, page and footer with «Se guarda al momento · Esc: cerrar» and the «Cerrar» button. There is no OK or Cancel.
- **SET-11** `[C]` Pages in order: **View, Appearance, Top bar, Sidebar, Behaviour, Thumbnails, Terminal**. It opens on View, unless another is requested («Ordenar y agrupar botones…» opens Top bar). Forms with right-aligned labels and 10 px between rows.
- **SET-12** `[C]` **View:** «Vista predeterminada:» (Iconos, Compacta, Lista, Lista detallada, Árbol, Columnas) · «Tamaño de los iconos:» (32 px, 48 px, 64 px, 96 px, 128 px, 192 px) · «Tamaño en listas:» (Muy pequeño, Pequeño, Mediano, Grande) · «Ordenar por:» (Nombre, Tamaño, Tipo, Fecha de modificación, Permisos, Propietario) · ☐ «Orden descendente» · ☐ «Carpetas antes que archivos» · ☐ «Mostrar archivos ocultos» · «Fechas:» (Relativas (hoy, ayer…), Fecha y hora, ISO (2026-10-19 15:30)) · «Unidades de tamaño:» (Decimales (kB, MB, GB), Binarias (KiB, MiB, GiB)) · ☐ «Mostrar cuántos elementos tiene cada carpeta» · «Agrupar la vista de iconos:» (Sin agrupar, Por tipo, Por fecha de modificación).
- **SET-13** `[C]` **Appearance**, in order:
  1. «Idioma:» (Language) — «Del sistema (%1)» and each language with its own name. If the chosen language is not the one in use, «El idioma cambia al reiniciar Luna.» appears below with the «Reiniciar ahora» (Restart now) button; if it matches, the row is hidden.
  2. «Estilo de iconos:» (Icon style) — Iconos del tema GTK · Glifos de Omarchy (Nerd Font, colores del tema) · Líneas, como Files de Omarchy.
  3. «Tipografía:» (Typography) — Del sistema (*fuente* or «la de Qt») · La de Omarchy, como Files (*familia tamaño*).
  4. «Tema de iconos GTK:» (GTK icon theme) — «Seguir al sistema (%1)» and the installed ones («%1 (incluido en Luna)»).
  5. «Color de acento:» (Accent colour) — button with a 16×16 swatch and text «Del tema (#rrggbb)» or «#rrggbb», which opens the «Color de acento» picker; next to it «Usar el del tema» (Use the theme's), enabled only if there is a custom colour. Cancelling the picker changes nothing.
  6. «Texto de las vistas:» (Text of the views) — 0–24 pt; 0 = «Como el sistema»; from 1 to 5, 0 is saved (it would be unreadable).
  7. «Redondez de las esquinas:» (Corner roundness) — slider 0–16 with «%1 px» or «cuadradas» (square) at 0.
  8. «Separación entre módulos:» (Spacing between modules) — Juntos, con una línea fina · Separados, como en Sonata.
  9. Note: `«Seguir al sistema» usa el tema que pone Omarchy al cambiar de tema (gsettings). Los demás colores de la ventana salen del tema activo de Omarchy.`
- **SET-14** `[C]` **Top bar:** «Estilo:» (Solo iconos, Iconos y texto, Iconos juntos (agrupados)) · «Tamaño de los iconos:» (Pequeños, Medianos, Grandes) · editor (SET-15) · note: «De arriba abajo = de izquierda a derecha. Arrastra para mover, marca para mostrar y usa las separaciones para formar grupos (con el estilo «Iconos juntos» cada grupo va unido). Clic derecho sobre la barra para cambios rápidos.»
- **SET-15** `[C]` Editor: list (min. height 300) with Atrás, Adelante, Carpeta superior, Barra de ruta, Buscar and Luna (menú), and separators «────  nuevo grupo  ────» (tooltip «Lo que hay debajo va en otro grupo»). Checkbox = visible, except Barra de ruta and Luna (menú) (tooltip «Siempre visible; se puede mover»). Reordered by dragging. Buttons: Subir (Up), Bajar (Down), Separar grupo (Separate group; inserts after the current row or at the end), Quitar separación (Remove separation; only if the row is a separator), Restablecer (Reset). Each change is normalised (SET-06); if normalisation alters it, the list is rebuilt keeping the row. Moving a row is saved only once, at the end: the intermediate states are not valid.
- **SET-16** `[C]` **Sidebar:** «Posición:» (Izquierda, Derecha) · ☐ «Mostrar la barra lateral (F9)» · ☐ «Ocultarla cuando la ventana es estrecha (menos de 720 px, como media pantalla)» · note «Aunque se oculte, F9 o el botón de abajo a la izquierda la muestran mientras la ventana siga estrecha.» · «Tamaño del texto:» (0–24 pt; 0 = «Automático (algo menor)»; 1–5 → 0) · «Tamaño de los iconos:» (12, 14, 16, 18, 20, 24, 32 px) · «Espaciado:» (Compacto, Normal, Amplio) · ☐ «Lugares» · ☐ «Marcadores» · ☐ «Dispositivos» · note «Los marcadores son los de GTK (~/.config/gtk-3.0/bookmarks): los mismos que ve Nautilus y la barra. Arrastra carpetas a la barra para añadirlas y arrástralos para reordenarlos.»
- **SET-17** `[C]` **Behaviour**, in order: ☐ «Abrir con un solo clic» · ☐ «Clic central abre carpetas en pestaña nueva» · ☐ «Desplazamiento suave con la rueda del ratón» · «Velocidad de la rueda:» and «Velocidad del touchpad:» (sliders from 25 % to 500 % in steps of 25, page step 50, with «%1 %») · ☐ «Escribir filtra la carpeta (si no, salta al nombre)» · ☐ «Al buscar, incluir subcarpetas por defecto» · ☐ «Preguntar antes de mover a la papelera» · ☐ «Preguntar antes de eliminar definitivamente» · «Vaciar la papelera sola:» (Nunca; «Lo que lleve más de %1 días» with 7, 30, 60, 90 and, if the file has another number, that one at the end) · ☐ «Recordar las pestañas al cerrar» · ☐ «En la vista previa de una canción, escuchar 30 segundos de la mitad» (only if audio is available) · «Programas y scripts:» (Preguntar qué hacer, Abrirlos como texto, Ejecutarlos) · custom actions note · ☐ file chooser · its note.
- **SET-18** `[C]` Actions note: «Acciones propias: los programas ejecutables de ~/.config/luna/acciones salen en el menú contextual (Acciones) y reciben los archivos seleccionados. El ejemplo de esa carpeta explica cómo limitarlas a ciertos tipos.»
- **SET-19** `[L]` ☐ «Usar Luna para abrir y guardar archivos en las demás apps»: reflects the real state of the system, not a key. When changed, wait cursor; if it fails, notice «Selector de archivos» with the error and the checkbox goes back to the real state. Note: «Los diálogos «Abrir» y «Guardar» de las apps que usan el portal del escritorio (Firefox, Chromium, las de GTK y Qt…) pasan a ser Luna. La primera vez pide la contraseña para copiar un archivo en /usr/share/xdg-desktop-portal; cambia la línea del selector en %1 y reinicia el portal. Al quitarlo vuelve el selector de antes.»
- **SET-20** `[C]` **Thumbnails:** ☐ «Mostrar miniaturas» · ☐ «De vídeos y carátulas de música (ffmpegthumbnailer)» · ☐ «De documentos PDF» · ☐ «De libros (EPUB), cómics (CBZ, CBR) y tipos de letra» · «Tamaño máximo de imagen:» (1–2000 MB) · note «Las miniaturas se guardan en ~/.cache/thumbnails (compartidas con Nautilus) y se generan con dos hilos como máximo para no cargar la CPU.»
- **SET-21** `[C]` **Terminal:** «Orden:» (Command; text; saved without outer spaces when pressing Enter or leaving the field) · note «Terminal aparte, en la carpeta actual (Mayús+F4). Por defecto xdg-terminal-exec, la terminal de Omarchy.» · ☐ «Con el terminal integrado abierto (F4), un clic en un archivo escribe su nombre» · note «Solo mientras el terminal espera órdenes. Arrastrar archivos al terminal escribe sus rutas completas.»
- **SET-22** `[C]` «Reiniciar ahora» (Restart now): closes the dialog, closes all windows (each one saves its session), saves the settings, starts a new Luna and exits only if that one started. If «Recordar las pestañas» is off, it passes the paths of the current window's tabs as arguments.

**Windows:** remove or rename the texts about Omarchy, GTK, Nautilus and `xdg-terminal-exec`. SET-19 does not apply: Windows does not allow replacing its open and save dialog.

### Languages

- **I18N-01** `[C]` Spanish is the source language: the texts in the code are the Spanish ones and the text itself is the key. Available languages: `es` (internal) and one for each `luna_<código>.ts` file **embedded in the executable**; today only `en_US` (863 active messages). The new version must reuse `i18n/luna_en_US.ts` as is.
- **I18N-02** `[C]` Format: Qt Linguist XML, one context «Luna», no plurals: `<message><source>…</source><translation>…</translation></message>`. Translations with `type` `unfinished`, `obsolete` or `vanished` and empty ones are ignored. Text without translation → shown in Spanish. Placeholders `%1`…`%9`, which may change order.
- **I18N-03** `[C]` Choice: the setting if it is available; otherwise, the system's list of languages by preference (`LANGUAGE`, `LC_ALL`, `LC_MESSAGES`, `LANG`), and for each one: exact code → language only (`es_MX` → `es`) → any variant of the same language (`en_GB` → `en_US`). If nothing matches, `en_US`.
- **I18N-04** `[C]` The language is set before creating any window and does not change live. It also sets the date and number format and the alphabetical order.
- **I18N-05** `[C]` Names in the drop-down: `es` → «Español», `en_US` → «English (US)»; the others, their own name with an initial capital and the country in parentheses if the code has one and the name does not distinguish it.
- **I18N-06** `[L]` The texts of the toolkit's standard dialogs come from its own translation for the same language.
- **I18N-07** `[C]` `i18n/update.py [idioma…]`: collects the marked texts from `src/`, writes all the `.ts` files, keeps what is translated, marks new ones as `unfinished` and those that disappeared as `vanished` (only if they had a translation; if the text comes back, it is recovered). With a code, it starts that language. Shows «N textos en el código» and «luna_X.ts: N traducidas, N pendientes». An equivalent that recognises the Rust marker is needed.
- **I18N-08** `[C]` Mandatory test: more than 500 messages, none untranslated and with the same `%n` placeholders as the original. Example: «Elige la aplicación para abrir «%1»» → «Choose the application to open “%1”».

**Windows:** languages with `GetUserPreferredUILanguages` (codes `es-ES` → `es_ES`) and the same rule I18N-03.

### Packaging, installation and CI

- **PKG-01** `[L]` `luna.desktop`: name `Luna`; `GenericName` «File Manager»/«Explorador de archivos»; `Comment` «Browse and manage your files»/«Explora y gestiona tus archivos»; `Exec=luna %U`; `Icon=luna`; `StartupNotify=true`; `StartupWMClass=luna`; `Categories=System;Utility;Core;FileManager;FileTools;`; `MimeType=inode/directory;`; keywords in English and Spanish; action `new-window` («New Window»/«Ventana nueva») with `Exec=luna`. Application identifier of the windows: `luna`.
- **PKG-02** `[L]` Files installed under the prefix: `bin/luna`, `share/applications/luna.desktop`, `share/icons/hicolor/scalable/apps/luna.svg`, `share/luna/icons/` (optional), `share/xdg-desktop-portal/portals/luna.portal` and `share/dbus-1/services/org.freedesktop.impl.portal.desktop.luna.service` (with `Exec=<prefijo>/bin/luna --chooser`, written at install time).
- **PKG-03** `[L]` `luna.portal`: `[portal]`, `DBusName=org.freedesktop.impl.portal.desktop.luna`, `Interfaces=org.freedesktop.impl.portal.FileChooser;`.
- **PKG-04** `[L]` `install.sh` (inside the zip): prefix `~/.local`, or `/usr/local` with `--system`; `--uninstall` removes; any other option → «Opción desconocida: X» and code 2.
- **PKG-05** `[L]` Before copying anything it checks the libraries with `ldd`; if any is missing, it lists them, suggests `sudo pacman -S --needed qt6-base qt6-svg exiv2 poppler-qt6 libarchive libvterm ffmpeg libpipewire` and exits with 1.
- **PKG-06** `[L]` Installs the executable (755), icon (644), Yaru icons (replacing the folder and **keeping the symbolic links**) and the `.desktop` with the executable's **full path** in the `Exec=luna` lines (works even if `~/.local/bin` is not in the PATH). Then it updates the caches with `update-desktop-database` and `gtk-update-icon-cache`, if they exist.
- **PKG-07** `[L]` Uninstalling deletes those files and never `~/.config/luna`. Installing does **not** make Luna the default file manager; that is done with `xdg-mime default luna.desktop inode/directory`.
- **PKG-08** `[C]` Current version 1.5.0, defined in a single place (`CMakeLists.txt`). Release: `luna-X.Y.Z-linux-x86_64.zip`.
- **PKG-09** `[C]` Local build optimised for the machine; the released one, for any x86-64-v2 (SSE4.2, POPCNT). Options: built-in terminal and preview audio (they turn themselves off with a warning if libvterm or libswresample/libpipewire are missing), bundle icons (yes), tests, development hooks and sanitizers (no).
- **PKG-10** `[C]` The `LUNA_*` development hooks never go into the normal executable, because some of them act on real files or keys. CI searches the binary for `LUNA_(SHOTS|TOUR|DNDTEST|GITTEST|GPGTEST)` and fails if they appear.
- **PKG-11** `[C]` CI on every push and pull request, or manually, on `archlinux:latest`: one Release build and one Debug build with AddressSanitizer + UBSan that fails on any error, leak or undefined behaviour. Both run the tests, and the failure of one does not stop the other. There is no automatic release.
- **PKG-12** `[C]` Each test runs with its own `HOME`, `XDG_CONFIG_HOME`, `XDG_CACHE_HOME`, `XDG_DATA_HOME` and `GNUPGHOME`, emptied beforehand, without a display or theme, `LANG=LC_ALL=C.UTF-8` and a 120 s maximum. The sidebar one, in addition, without a session bus.
- **PKG-13** `[L]` `packaging/update-yaru.sh <paquete o carpeta> [versión]`: renews the bundled Yaru by removing cursors and `256x256@2x` folders (also from the `index.theme` lists), broken links and empty folders, and records the version in `YARU_VERSION`.
- **PKG-14** `[C]` Licences: Luna GPL-3.0; Yaru CC BY-SA 4.0; Folio drawings MIT. All three notices must accompany the program.

**Windows:** MSI/MSIX installer or portable zip with the libraries included; Start menu entry with `AppUserModelID`; Yaru's symbolic links must be turned into copies or an alias table. `.desktop`, portal and D-Bus do not apply. CI with a `windows-latest` job.

### Doubts and possible bugs

1. **Eject without checking the mouse button** (`src/sidebar.cpp:411`): any button released in the last 34 px ejects, also the middle one; the right one might too, depending on how the system distributes the menu events. It should require the left one.
2. **Internal disks in `/mnt` treated as removable** (`src/sidebar.cpp:360`): they get a USB icon and eject, which runs `udisksctl power-off` on an internal disk. It should look at `hotplug`/`rm`.
3. **Silent failures when mounting or ejecting** (`src/sidebar.cpp`): no error is shown (disk in use, LUKS encryption, password needed). `crypto_LUKS` partitions are offered for mounting and always fail.
4. **«Expulsar» from the menu blocks the interface** (`src/sidebar.cpp:480`) until it finishes unmounting, and `findmnt` for up to 2 s.
5. **Text on accent in light themes** (`src/theme.cpp:266`): the rule picks `bg` or `fg` assuming a dark theme; in a light theme you get dark on dark accent or light on light. Better to pick the one with the highest WCAG contrast.
6. **`look/omarchyColors` does nothing** (`src/settings.h:33`). Also, the specification (OMA-02) says that outside Omarchy the system palette is used; the code always uses the fixed fallbacks of THM-04.
7. **«Seguir al sistema (%1)» shows the chosen theme**, not the system's, when there is a custom one (`src/settingsdialog.cpp:328`, `src/icons.cpp:311`).
8. **The Thumbnails note says «dos hilos como máximo»** (`src/settingsdialog.cpp:502`), but it is max(2, cores − 1) (`src/thumbs.cpp:38`). The specification (THU-03) says three.
9. **Discovered servers hidden by mistake** (`src/sidebar.cpp:325`): it compares by substring, so `192.168.1.5` is hidden if `192.168.1.50` is mounted.
10. **Incomplete watching** (`src/sidebar.cpp`, constructor): if `/run/media/$USER` or the bookmarks file do not exist at startup, they are not watched afterwards.
11. **Remote bookmarks**: they can be dragged, but are not reordered (they are compared by local path, which is empty for them). And dropping folders on the «Red» header creates bookmarks.
12. **The bookmarks file is truncated and rewritten** (`src/sidebar.cpp:182`) without an atomic step: an interruption halfway loses it; it is better to write separately and rename. Lines that Luna does not understand disappear.
13. **Values not clamped on reading**: `look/iconStyle`, `view/mode`, `view/dateFormat`, `toolbar/style`, `behavior/executableText`, `sidebar/spacing` (this one is clamped only in the row height). It is better to clamp them all.
14. `sidebar/iconSize` with a value outside the list is respected, but Settings shows «12 px».
15. **With cards, the sidebar**: the general stylesheet asks for background `bg`, but the bar itself sets `bgDark`; by priority `bgDark` should be shown. Confirm with a screenshot.
16. Strokes unused in the interface: `mount`, `peer`, `filter`, `audio`, `grid`, `bookmark-folder`.
17. `install.sh` does not install `luna.portal` or the D-Bus service (the CMake install does); they are created when the chooser is enabled in Settings.

# H. Bugs in the current version that must not be copied

The ones that matter most, with what the Rust version must do. **Each one needs a test.**

> **Status in the C++ version:** 1.5.1 fixes all of them except three, which are only half done:
> FALLO-21 (there are still dialog boxes with names that still accept HTML), FALLO-34 (it still needs
> to distinguish that what is missing is the program) and FALLO-37 (the git menu and other queries
> still block). The «Today» column describes 1.5.0. The Rust version must meet the
> «Must» column all the same.
The rest are in «Doubts and possible bugs», at the end of each area. Unless stated otherwise, they
were found by reading the code, without reproducing them.

## Data loss

| ID | Today | Must |
|---|---|---|
| FALLO-01 | «Reemplazar» (Replace) deletes the destination file **before** copying. If the copy fails, the disk fills up or it is cancelled, the old one is lost. | Copy to a temporary name in the destination folder and replace at the end with an atomic rename. If something fails, the old one stays intact. |
| FALLO-02 | «Misma carpeta» (same folder) and «dentro de sí misma» (inside itself) compare text. If the same folder is reached through a symbolic link, «Reemplazar» deletes the only original. | Compare the real identity: device and inode on Linux; volume and file identifier on Windows. |
| FALLO-03 | Moving `/x/d/d` to `/x` offers to replace the folder `/x/d`, which contains the source itself. | Reject the replacement if the destination contains the source. |
| FALLO-04 | Undoing a copy or move that was merged into an existing folder also takes away what was already in it. | Record each created item, not the whole folder, and undo only those. |
| FALLO-05 | In «Duplicados» (Duplicates), read errors are not detected: if two files of the same size fail to open or read (server down, damaged disk), they can come out as equal. Those without read permission are discarded beforehand. | A file that is not read in full is never a duplicate of another. Hard links to the same file are flagged: deleting them does not free space. |
| FALLO-06 | Decrypting a `.gpg` signed with a key you do not have works, but gpg exits with code 2 and Luna deletes the result (exit code checked with gpg). | Read `--status-fd` and distinguish «could not decrypt» from «could not verify the signature». |
| FALLO-07 | git's «Descartar cambios» (Discard changes) deletes from disk a new file already added to the index, even though the question talks about going back to the last version. | Warn that the file will be deleted, or only remove it from the index. |
| FALLO-08 | In Properties, the octal value is applied on losing focus: with several files selected, passing through the field gives all of them the permissions of the first. | Apply it only if the user changed it. |
| FALLO-09 | Bookmarks, which are shared with Nautilus, are truncated and rewritten. An interruption halfway loses them, and the lines that Luna does not understand disappear. | Write separately and rename. Keep the unknown lines. |
| FALLO-10 | Swapping the names of two tagged files in batch rename loses a tag. | Compute all destinations and apply the changes at once. |
| FALLO-11 | Renaming to the name of a broken link overwrites the link. | Use a rename that fails if the destination exists (`renameat2` with `RENAME_NOREPLACE`). |
| FALLO-12 | «Vaciar papelera» (Empty trash) asks in the trash bar, but not in the context menus. | Always ask. |

## Security

| ID | Today | Must |
|---|---|---|
| FALLO-20 | Whatever is mounted in `/mnt` is treated as removable: «Expulsar» can power off an internal disk with `udisksctl power-off`. Also, any mouse button works. | Check whether the disk is removable (`hotplug`, `rm`). Left button only. |
| FALLO-21 | File names and metadata are shown in labels that interpret HTML. | Always show them as literal text. |
| FALLO-22 | What is pasted or typed into the built-in terminal does not filter control characters: a crafted path or text can break out of the quotes and be executed. | Filter control characters and `ESC[201~`. |
| FALLO-23 | Paths are passed to git as patterns: a name with `*` or `[` can affect other files. | `GIT_LITERAL_PATHSPECS=1`. |

## Behaviour

| ID | Today | Must |
|---|---|---|
| FALLO-30 | With several windows, each one shows the conflict dialog and the errors of all jobs, and the last answer wins. | Only the window that launched the job asks. |
| FALLO-31 | A change that happens while the folder is being listed can be lost. | Start watching before listing, and list again if there were notifications. |
| FALLO-32 | Watching of `.git/index` is lost after the first change (checked with Qt). | Watch the `.git` folder. |
| FALLO-33 | During a git merge you cannot commit from Luna, because the files are always passed. | In a merge, commit the whole index. |
| FALLO-34 | A thumbnail that fails once is not retried even if the file changes. | Store the file's date in the failure marker. Do not mark a failure if what is missing is the program. |
| FALLO-35 | What is sent to the trash of another disk cannot be restored or undone. | Handle all trash folders, each with its own `info`. |
| FALLO-36 | If `7z` or `bsdtar` is missing, «Comprimiendo…» stays forever. Compressing items from several subfolders fails. | Report the missing program. Pass paths relative to the common folder. |
| FALLO-37 | Several waits block the interface: git menu (up to 3 s per query), key lists, `findmnt`, recents on a server that is down, recursive permissions. | Meet GEN-02 without exceptions. |
| FALLO-38 | Mounting or ejecting a disk that fails says nothing. | Show the reason. |
| FALLO-39 | The colour of text on the accent assumes a dark theme and may be unreadable in a light one. | Pick the colour with the highest WCAG contrast. |
| FALLO-40 | The quick filter distinguishes accents («musica» does not find «Música») and the subfolder search does not. | Neither of the two should distinguish them. |
| FALLO-41 | `look/omarchyColors` is read and saved, but does nothing. | Remove it, or make it work. |

# I. Phased plan

Proposed order. Each phase leaves something that can be used and tested.

| Phase | What is done | Considered finished when |
|---|---|---|
| **0. Interface prototype** | A window with a grid of 10 000 items that drags files to other applications and receives them, on Wayland and on Windows. | It meets UI-01 to UI-07 measured, and the author has chosen the toolkit. **The interface is not started without this.** |
| **1. Core** | Listing, sorting, filter, change watching, settings, texts. No interface; with a console test executable. | Tests green on Linux and Windows. Listing 10 000 files is not slower than the C++ version. |
| **2. Operations** | Copy, move, trash, conflicts, undo, batch rename, jobs with progress and cancellation. | The tests of part D pass, including cancelling halfway and disk full. |
| **3. Basic window** | The six views, path, tabs, split view, sidebar, clipboard, drag, menus, shortcuts, settings and theme. | The author can use it daily on Omarchy with their usual `luna.conf`. |
| **4. Content** | Thumbnails, preview, properties, search, archives, cards. | The second visit to a folder with thumbnails decodes nothing again. |
| **5. Linux integrations** | Git, servers, administrator, terminal, encryption, tags, duplicates, compare, actions, system file chooser. | Parity with the C++ version: the list of `[C]`, `[L]` and `[O]` requirements is complete. |
| **6. Windows** | `luna-platform/windows` and part J. | It meets part J on a clean Windows 11, without installing anything else. |

Plan rules:

- **PLAN-01** The C++ version remains the official one until phase 5 is finished.
- **PLAN-02** A requirement is done when it has a test with its identifier, or a note that
  says how it was checked by hand.
- **PLAN-03** Tests always use a temporary home folder. They never touch the real settings,
  trash or keys.
- **PLAN-04** Before considering each phase finished, idle CPU, memory and startup time are
  measured, and compared with the C++ version on the same machine.

# J. Luna for Windows

This part is **new design**: it does not come from the current code. The idea is that Luna on Windows looks like
a Windows application with Luna's personality, and not a Linux application moved over.

### J.1 File system

| ID | Requirement |
|---|---|
| WIN32-01 | Windows 11 x64 as the target; ARM64 later. Windows 10 is not a target. |
| WIN32-02 | The root is **«Este equipo»** (This PC): drives with their label, letter, used space and type (disk, USB, network, DVD). Going up from `C:\` leads there. |
| WIN32-03 | `C:\ruta`, `C:/ruta`, `\\servidor\recurso`, `%USERPROFILE%`, `~` and the `shell:` names (`shell:startup`) are accepted. |
| WIN32-04 | **Long paths** (more than 260 characters) in all operations: `longPathAware` manifest and `\\?\` prefix where needed. |
| WIN32-05 | Names are case-insensitive, but case-preserving. Renaming `foto` to `Foto` must work. |
| WIN32-06 | On create or rename, these are rejected, explaining why: `< > : " / \ \| ? *`, control characters, a trailing dot or space and reserved names (`CON`, `PRN`, `AUX`, `NUL`, `COM1`–`COM9`, `LPT1`–`LPT9`, also with an extension). |
| WIN32-07 | «Oculto» (Hidden) is the file attribute, not the leading dot. Those that are also system files are shown only with a separate setting. |
| WIN32-08 | On copy, dates, attributes, alternate streams and the **downloaded-from-the-Internet mark** (`Zone.Identifier`) are kept. It is never removed silently. |
| WIN32-09 | **File in use:** the error says which program has it open (Restart Manager) and offers Retry, Skip and Cancel. |
| WIN32-10 | Symbolic links and junctions (*junctions*) are treated as links: deleting or copying does not go into them. Creating a symbolic link may require permissions; as an alternative a `.lnk` shortcut is offered. |
| WIN32-11 | **OneDrive and other clouds:** the status is shown (online only, available, always available). Making thumbnails, searching inside, comparing or reading metadata **never downloads** a file that is online only. |

### J.2 Integration

| ID | Requirement |
|---|---|
| WIN32-20 | **Recycle Bin** with `IFileOperation`: send, view, restore and empty. A warning is shown if the drive has no recycle bin or the file does not fit. The files also appear in Explorer's recycle bin. |
| WIN32-21 | **Clipboard and drag** with Explorer in both directions: `CF_HDROP`, `Preferred DropEffect` and virtual files (`CFSTR_FILEDESCRIPTOR`, for example Outlook attachments). Dragging with the right button asks what to do. |
| WIN32-22 | **Own context menu** as on Linux, plus an entry **«Más opciones de Windows»** (More Windows options) with the system's classic menu, so as not to lose 7-Zip, antivirus or TortoiseGit. Those extensions are loaded in a separate process: if they fail, Luna keeps going. |
| WIN32-23 | **Open with** uses the registered applications and the system dialog. «Ejecutar como administrador» (Run as administrator) appears on programs. |
| WIN32-24 | **Thumbnails and icons** from the system (`IShellItemImageFactory`), which cover whatever is installed. In the line style, Luna's drawings. |
| WIN32-25 | **Protected folders:** if an operation needs permissions, UAC is requested for **that operation**, with a small, signed helper process. The button carries the system shield. |
| WIN32-26 | **Drives:** they appear and disappear live. Safe removal, and say what prevents it if it fails. |
| WIN32-27 | **Network:** UNC paths, mapped drives and credentials in Credential Manager. Own SFTP, because Windows does not bring it in Explorer. |
| WIN32-28 | **Built-in terminal** with ConPTY: PowerShell 7, Windows PowerShell, `cmd` or WSL, to choose from. «Abrir terminal aquí» (Open terminal here) uses Windows Terminal. |
| WIN32-29 | **WSL:** the distributions appear in the sidebar (`\\wsl.localhost\…`). |
| WIN32-30 | **Taskbar:** copy progress on the icon, and a jump list with frequent folders and «Ventana nueva» (New window). |
| WIN32-31 | Option, off by default, for Luna to open folders instead of Explorer; it must be possible to undo it from Settings and on uninstall. `Win+E` is not touched. |
| WIN32-32 | Properties: in addition to Luna's, a button that opens the Windows ones (security, previous versions). Octal permissions do not appear. |

### J.3 Appearance

| ID | Requirement |
|---|---|
| WIN32-40 | Follows the system's light or dark mode, accent colour and high contrast live. |
| WIN32-41 | Tabs go in the title bar. The window buttons are the system's and show the snap layouts when hovering over Maximise. |
| WIN32-42 | Mica background in the header and the sidebar, with a flat colour if the system has transparency turned off. |
| WIN32-43 | Segoe UI Variable font. Corners, spacing and menus with Windows 11 measurements. |
| WIN32-44 | Sharp at 100, 125, 150 and 200 %, also when moving the window between screens with different scales. |
| WIN32-45 | Sidebar on the **left** by default: Quick access, This PC, Cloud, Network and WSL. |
| WIN32-46 | Dialogs with OK on the left and Cancel on the right. |
| WIN32-47 | Omarchy themes, Nerd Font glyphs and Yaru icons are not included. The logo, line icons, cards and split view are: they are Luna's personality. |

### J.4 Shortcuts that change

The rest are the same as on Linux.

| Shortcut | On Windows |
|---|---|
| `Alt+D`, `F4` | Go to the path bar (on Linux, `F4` opens the terminal) |
| `` Ctrl+` `` | Open or close the built-in terminal |
| `Mayús+F10`, Menu key | Context menu |
| `Ctrl+Mayús+1…6` | Change view (in addition to `Ctrl+1…6`) |

### J.5 Distribution

| ID | Requirement |
|---|---|
| WIN32-50 | Per-user installer, without administrator permissions, and a portable zip version. Published on `winget`. |
| WIN32-51 | Executable and installer **signed**: without a signature, SmartScreen warns the user. |
| WIN32-52 | Everything mandatory is bundled. Git, 7-Zip, FFmpeg, ImageMagick, ripgrep and GnuPG are detected if present and, if not, their feature does not appear. |
| WIN32-53 | Settings in `%APPDATA%\Luna`; caches in `%LOCALAPPDATA%\Luna`. Uninstalling asks whether to delete them. |
| WIN32-54 | Continuous integration on `windows-latest`: build, core tests and installer test. |

### J.6 What happens to each Linux feature

| Feature | On Windows |
|---|---|
| Live Omarchy theme, Omarchy font, glyphs | Does not apply; replaced by J.3 |
| Open on another desktop (Hyprland) | Does not apply |
| Sonata, julss.disk | Does not apply |
| Trash, bookmarks, freedesktop thumbnails | System equivalents (J.2) |
| `admin://` | UAC per operation (WIN32-25) |
| GVFS | WIN32-27 |
| System file chooser (portal) | Does not apply |
| Starred, tags, grouping, duplicates, compare, batch rename, split view, preview | Same as on Linux |
| Custom actions | Same, with `.ps1`, `.cmd`, `.exe` and `.py` from `%APPDATA%\Luna\acciones` |
| Encrypt | Same, if Gpg4win is present |
| POSIX permissions, setuid and the like | Windows attributes and WIN32-32 |

# K. Decisions the author must make

Before starting, because they change the work:

1. **Interface:** Qt Quick with CXX-Qt (recommended), or pure Rust knowing that drag may not
   be solved.
2. **Interface on Windows:** the same as on Linux with another theme (recommended: a single codebase) or
   a separate native one (more integrated, but twice the work for each feature).
3. **Name and settings:** whether the Rust version is Luna 2.0 and reuses `~/.config/luna`, or coexists
   with the current one using another folder while it is being developed.
4. **What is left out:** review the `[O]` requirements and the little-used features before
   porting them.
5. **Servers on Linux:** stay with GVFS (recommended) or an own SFTP and SMB client that
   works for both systems.
