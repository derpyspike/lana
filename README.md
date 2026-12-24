# Lana

<img src="data/lana.svg" alt="Lana's logo: a white Maltese lying on a woolly moon" width="128">

Lana is a file manager written in Rust, based on
[Luna](https://github.com/julssvanderhaack/luna) by Julio Albisua. It aims to do
everything Luna 1.5.1 does, with no unsafe code of its own outside one small crate,
and to run on Linux, Windows and macOS. It is named after Lana, a white Maltese,
who is also its logo, lying on the moon as Luna the cat sits on hers.

Lana is in development: **don't rely on it for your daily work yet.**

> This branch (`lana-rs`) also still holds Luna 1.5.1's C++/Qt sources in `src/`,
> `tests/` and `CMakeLists.txt`, for reference. They are described in
> [docs/SPECIFICATION.md](docs/SPECIFICATION.md). Julio's own Rust version of Luna is a
> separate project, in his repository.

## Status

Nearly every feature of Luna 1.5.1 is in. Of the 83 items in
[docs/TODO.md](docs/TODO.md), 35 are done and 47 work but have a part that is
missing or was never tried against the real thing (a real server, a real
`pkexec`, another program's drag and drop…). Each line there says what is left. The
one item not started is continuous integration on all three systems.

**Where it has been tried:**

- **Linux** (NixOS, Wayland, niri): the main target, used and tested every day.
- **macOS** (Intel, Rust 1.100.1): builds with no changes, runs, and all tests
  but one pass (`mod_22`: macOS's folder watcher still reports the previous folder).
- **Windows**: not built or run yet.

## What it does

- **Views:** icons, compact, list, detailed list, tree and columns; tabs and a split
  view in the same window.
- **Path bar** in Nautilus' style, as buttons or as editable text.
- **Sidebar** with places, bookmarks (the same as GTK's and Nautilus'), removable
  devices (mount and eject), servers and tags.
- **Files:** open with (follows `mimeapps.list`), move to / copy to, copy and move
  with progress and conflict questions, the standard trash, compress and extract,
  links, undo and redo.
- **Batch rename** (F2 with several selected): search and replace (also with regular
  expressions), a template with numbers and dates, add text or change case, with a
  preview and conflicts in red before anything is touched. It can be undone.
- **Colour tags**, **grouping** the icon view by type or date, **finding duplicates**
  and **comparing the two panes** of the split view (copy or sync, never delete).
- **Custom actions** in the context menu: the executable scripts in
  `~/.config/lana/acciones`, filtered by type.
- **The system's file chooser** (Linux): the «Abrir» and «Guardar» (Open and Save)
  dialogs of other apps that use the desktop portal can be Lana's.
- **Trash with expiry:** empties by itself what has been there for over 7, 30, 60 or
  90 days.
- **Encryption** with GnuPG, like Kleopatra: with a password or for other people's
  public keys.
- **Preview** with the space bar: photos, PDF pages, text, formatted Markdown, office
  documents (through LibreOffice), a frame or the cover of videos and songs with their
  details, and 30 seconds from the middle of a song. Archives show as a tree, and a
  file inside opens without extracting the rest.
- **Go to a folder** (Ctrl+P) by typing parts of its path, with zoxide's frequent
  folders and your bookmarks.
- **Search** by name or inside files (ripgrep), filtered by date and size.
- **git:** names coloured by their state, the branch in the status bar, and a «Git»
  menu (diff, stage, restore, history, blame, commit, pull/push, branches, stash).
- **Images:** shrink and convert to JPG/PNG/WebP (ImageMagick).
- **Integrated terminal** (F4) that follows the folder.
- **Servers:** SFTP, FTP, FTPS, SMB and NFS through GVFS, with SFTP servers on the
  network listed by themselves (also a phone running
  [Luna Android](https://github.com/julssvanderhaack/luna-android)).
- **Folders as administrator** (Linux): open a folder you can't read through a small
  helper started by `pkexec`.
- **Thumbnails** of photos, videos, PDFs, EPUB books, comics and fonts, in the shared
  freedesktop cache.
- **Properties:** permissions, and audio, video and photo metadata (EXIF, GPS).
- **Drag and drop** with other programs on Wayland, both ways.
- **Looks:** 56 themes (Julio's Indra light and dark and CWP, the usual free ones such
  as Catppuccin, Nord, Tokyo Night, Gruvbox, Dracula and Solarized, and Omarchy's
  palettes), or following the system's, Omarchy's or Noctalia's theme live. Icons come
  from your desktop's icon theme, with the bundled Yaru icons for anything missing.
- **Gallery:** the photos and videos of a folder and its subfolders in rows, by the month they were taken; Enter shows one on the whole screen, with zoom, slideshow and what the camera wrote.
- **Share this folder:** a read-only web page of it, with a secret link and its QR code, over Tailscale or the local network.
- **LocalSend:** files and folders to and from the LocalSend apps of the same network, always encrypted. Receiving is off until you turn it on, and asks each time.
- **Paperless-ngx:** its inbox, tags, correspondents and types as folders, with its search and previews; copy a document out, or drop a file in to upload it.
- **Syncthing:** the folders it syncs are marked (up to date, syncing, conflict), and «Conflicts» shows both versions of each file so that you can keep one.
- **Taildrive:** the folders your other Tailscale devices share, in the sidebar, and sharing one of yours from its menu. A file is only counted as copied once the other side has all of it.
- **Taildrop:** send files to any device of your Tailscale network from their menu, searching the devices by name or address; what other devices send you lands in `~/Downloads/Taildrop` while Lana is open.
- **niri and Noctalia:** a «Noctalia» theme that follows Noctalia's colours as they
  change (Lana adds a small template to Noctalia's settings when you pick it),
  Noctalia's font as an interface font option, and «Abrir en el escritorio» (Open on
  workspace) on niri as on Hyprland: the file opens on another workspace and you
  stay where you are.
- **Languages:** Spanish and English.

## Building

You need a current Rust with Cargo ([rustup.rs](https://rustup.rs)).

```sh
cargo run                    # opens Lana in your home folder
cargo run -- ~/Downloads     # or in the folder you give it
cargo build --release -p luna   # the program is target/release/lana-rs
```

- **Linux:** the usual libraries for a winit/glow window (Wayland or X11,
  libxkbcommon, OpenGL), plus PipeWire or ALSA for the sound of the preview.
- **macOS:** Xcode's command line tools (`xcode-select --install`). The Dock shows
  Lana's icon while it runs; an icon before that would need a `Lana.app` bundle,
  which doesn't exist yet.
- **Windows:** not tried yet.

Thumbnails, previews and search use outside programs, all optional: `ffmpeg`,
`poppler` (pdftoppm, pdfinfo), `7z`, ImageMagick, ripgrep, LibreOffice, GnuPG, git,
zoxide. On macOS: `brew install ffmpeg poppler p7zip imagemagick ripgrep`.

## Tests

```sh
cargo test    # 888 tests
```

They cover the logic (listing, sorting, formats, settings, themes, icons, names,
jobs) and, without a screen, the window driven by clicks and keys (selecting,
renaming, copying and pasting, conflicts, menus, settings…). A few more, which use
the real trash and clipboard, run only with `cargo test -- --ignored`; one of them
moves windows on a real niri, and runs only inside a niri started for it, with
`LANA_NIRI_TEST=1`.

## Settings

Lana keeps its settings in `~/.config/lana/lana.conf` (the user's settings folder on
Windows and macOS), in the same format as Luna's. The first time it starts, it copies
an installed Luna's settings and custom actions; after that the two programs never
touch each other's files.

## Keyboard shortcuts

| Key | Action |
|---|---|
| Alt + ← / → / ↑, Backspace | Back / forward / parent folder |
| Ctrl + L | Type a path |
| Ctrl + P | Go to a folder (zoxide and bookmarks) |
| Ctrl + F, or start typing | Filter (Enter searches subfolders) |
| Ctrl + T / Ctrl + W, Ctrl + Tab | Tabs |
| F3 / F6 | Split view / switch pane |
| F9 | Sidebar |
| Ctrl + 1 … 7 | Icons, compact, list, detailed, tree, columns, gallery |
| Ctrl + wheel, Ctrl + + / − | Icon size |
| Ctrl + H | Show hidden files |
| F2 | Rename (in batch with several) |
| Delete / Shift + Delete | Trash / delete for good |
| Ctrl + C / X / V | Copy / cut / paste |
| Ctrl + Z / Ctrl + Shift + Z | Undo / redo |
| Ctrl + Shift + N | New folder |
| Alt + Enter | Properties |
| Space | Preview (← / → previous and next, Enter opens) |
| F4 / Shift + F4 | Integrated terminal / separate terminal |
| Ctrl + D | Add a bookmark |
| Ctrl + , | Settings |

## Project layout

| Folder | What it holds |
|---|---|
| `crates/luna-core` | Listing, sorting, filtering, formats, settings, themes, jobs. Knows nothing about windows or the system. |
| `crates/luna-platform` | What is asked of the system: user folders, volumes, the trash, opening files, servers, the administrator helper. |
| `crates/luna-dnd` | Dragging files to and from other programs (Wayland). The only crate with `unsafe`. |
| `crates/luna-media` | Thumbnails, image, audio and video metadata, the preview's data and the clip's sound. No window. |
| `crates/luna-ui` | The window (egui). |
| `crates/luna` | The `lana-rs` executable. |

The crates keep Luna's names, which makes the history easy to follow.

## Documentation

- [docs/TODO.md](docs/TODO.md): what is left to match Luna 1.5.1, item by item.
- [docs/RUST-PLAN.md](docs/RUST-PLAN.md): the plan, the state in detail and the
  choices made.
- [docs/DECISIONS.md](docs/DECISIONS.md): the decisions taken along the way, with dates.
- [docs/REQUIREMENTS.md](docs/REQUIREMENTS.md): the detailed requirements Lana follows,
  each with its ID.
- [docs/SPECIFICATION.md](docs/SPECIFICATION.md): how Luna 1.5.1 behaves.

## Translating

The texts are written in Spanish in the code. The English ones come first from Luna's
`i18n/luna_en_US.ts`, then from the tables in `crates/luna-core/src/i18n*.rs`; a text
with no English translation shows in Spanish.

## License

[GPL-3.0](LICENSE), like Luna.

- The Yaru icons in `data/icons` come from the [Yaru](https://github.com/ubuntu/yaru)
  project (the Yaru team and the Ubuntu community), under
  [CC BY-SA 4.0](https://creativecommons.org/licenses/by-sa/4.0/); see
  [data/icons/README.md](data/icons/README.md).
- Many drawings of the «Líneas, como Files de Omarchy» icon style (lines, like
  Omarchy's Files) come from [Folio](https://github.com/omacom/folio),
  © 2026 David Heinemeier Hansson, under the MIT license (full notice in
  `crates/luna-ui/src/lineicons.rs`).
- Some of the themes are generated from the base16 schemes of
  [tinted-theming](https://github.com/tinted-theming/schemes), under the MIT license.
- Luna's logo (`data/luna.svg`) is Julio's; Lana's (`data/lana.svg`) is drawn by
  `data/make-lana-logo.py`.
