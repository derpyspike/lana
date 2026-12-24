# luna-rs: decisions

What was decided, by whom, why, and how to undo it. Newest at the end.
Decisions Ditto (the assistant) took alone are marked **(Ditto)**, to be
looked over and corrected.

## 2026-12-18

- **Marshtomp only, no GitHub yet** (Jenny). The branch `luna-rs` is pushed to
  Marshtomp. `.github/workflows/rust.yml` stays out of the commits and nothing
  goes to GitHub, so Windows and macOS builds remain unverified.
- **Own settings file for now, same format as Luna** (Jenny; replaced on
  2026-12-19, see «Luna 1.5.1's settings file» below). luna-rs read and
  writes `luna-rs/luna.conf` in the config folder, never Luna 1.5.1's
  `luna/luna.conf`. The format (keys, Qt lists, tags/starred/recent) must stay
  exactly Luna's, because later the folder will be switched to Luna's own.
  Undo: `luna_platform::config_file()`.
- **flake.nix may grow** (Jenny) when a feature needs a system library or a
  test needs a tool; each addition is listed here.
  - `git` in `nativeCheckInputs` and in the dev shell: the tests of `git.rs`
    and `gitmenu.rs` make repositories of their own.
- **Commits made while Jenny sleeps are unsigned** (Jenny allowed it for the
  night of 2026-12-18). Each says `Unsigned: made overnight` in its message.
- **Helpers**: Opus 5.5, one at a time (first two, lowered the same night), each one's work reviewed before
  the next starts (Jenny). After a usage-limit stop, nothing restarts until
  the morning (Jenny).
- **Types: the system's database first, the built-in table elsewhere** (Ditto).
  Where `shared-mime-info` is installed, the Type column, icons, sorting and
  grouping use it; on Windows, macOS and in the tests the short table of
  `kind.rs` is used. A broken link stays «enlace simbólico» (`inode/symlink`),
  not the type its name suggests. Undo: `kind::use_database` in
  `luna-ui/src/lib.rs`.
- **`toolbar/layout` normalisation follows SET-06 step by step** (Ditto): a
  `|` left at the end of what the file had stays when missing items are added
  after it (`back | path menu | -forward -up -search`).
- **One zip library version** (Ditto): `luna-media` was moved from zip 2 to
  zip 9.10, the one `luna-core` uses.

## 2026-12-18, night (Ditto alone)

- **Bookmarks are GTK's own file** (`gtk-3.0/bookmarks` in the config folder),
  as in Luna 1.5.1, and luna-rs now writes it (add, rename, remove, reorder).
  It is written whole to a temporary file and renamed over the old one, and
  lines that are not local folders are kept. This is the one file luna-rs
  shares with other programs today. Undo: `ui_places_ready` in `ui_places.rs`.
- **No star drawn on starred items** (helper's choice, kept): Luna 1.5.1 draws
  none.
- **The tag dot sits on the icon's corner in every view** (helper's choice,
  kept for now); TAG-07 places it elsewhere in the lists.
- **Deleting inside the trash is always for good**, and «Vaciar papelera»
  always asks, whatever `behavior/confirmDelete` says.
- **The language changes at once** from Settings, with no restart (I18N-04
  says it is fixed at start; SET-13's «Reiniciar ahora» is therefore not
  there). «Del sistema» is not offered: the file always names a language.
- **A «Tema:» row in Settings → Apariencia and a «Tema» submenu in the Luna
  menu**: Luna 1.5.1 takes its colours from Omarchy; luna-rs lets one choose.
- **Characters the bundled font lacks** (arrows, box lines) are written out
  («Alt+Izquierda») where they would be drawn in a window of luna-rs's own;
  the toolkit refuses to draw a character it has no shape for.
- **Programs are started by luna-rs itself** from the application's `Exec`
  line (or through `uwsm-app` where there is one), not through `gtk-launch`
  as APP-11 says.
- **A type with no default of its own takes the default of the type it comes
  from** before the applications that merely list it (Markdown opens with the
  default for plain text).
- **Recientes is kept in one place** (`ui_places_opened`); programs that are
  run are not recorded, files that are opened are.
- **Going to another folder closes the filter bar** (helper's choice, kept;
  PAN-01, 68). Before, it only emptied it.
- **«Ir a una carpeta…» in the Luna menu is Ctrl+P** (the palette); Ctrl+L
  stays the path field.
- **Typing with `typeToSearch` off resets after 400 ms** (Qt's default, which
  Luna 1.5.1 inherits).
- **The preview is a window of its own** (a second viewport), as PRV says.
- **Sound in the preview** (done later the same night): the clip of a song
  is decoded by the `ffmpeg` program and played with the `cpal` crate on
  ALSA. **flake.nix**: `alsa-lib` added to the build inputs, to the
  binary's library path and to the dev shell (`soundLibs`). It is the cargo
  feature `sound`, on by default; without it there is no player and no
  setting. **It has never sounded**: nothing was played overnight. First
  thing to try with Jenny. The PipeWire node name (CLP-11) is not done:
  cpal's PipeWire side needs libpipewire and libclang at build time.
- **Thumbnails go to the system's shared cache** (`$XDG_CACHE_HOME/thumbnails`),
  as Luna 1.5.1 and other file managers do; failures that are not the file's
  fault (missing program, cancelled) leave no «failed» mark there.
- **Trusting a git repository**: the answer «yes» is kept in `git-confiados`
  beside the settings file; «no» is not kept, so it is asked again.
- **Copies from «Comparar» behave like any copy** (they ask on conflicts and
  can be undone), though CMP-07 says replace without asking and no undo.
- **Any change inside `.git` refreshes the git state** of the folder shown.
- **English comes from Luna's own file** (`i18n/luna_en_US.ts`), read at
  build time, and it wins over the tables written for luna-rs where both
  have a text (so «New Folder», «Not grouped», as Luna says them).
  flake.nix: that one file was added to the package's source.
- **Wheel and touchpad speed**: `behavior/wheelSpeed` scales the wheel from
  100 and `behavior/touchSpeed` scales the touchpad from 250 (its starting
  value in Luna), so with Luna's starting values scrolling is the toolkit's
  own. SCR-03's exact pixel formula is not copied.
- **Columns of the lists** (PAN-39): the edge at the left of a column resizes
  that column and the name gives or takes the room, so the edge follows the
  mouse; a title dragged past the middle of its neighbour changes places with
  it. «Nombre» always stays first (in Luna 1.5.1 it can be moved too).
- **The integrated terminal uses the crate `alacritty_terminal`** (pure Rust:
  the pty and the emulation). Giving the shell its own session needs `unsafe`,
  which stays inside that crate; ours still have none outside luna-dnd.
- **flake.nix: helper programs at the end of the package's PATH** (bsdtar,
  7z, pdftoppm, ffmpegthumbnailer, ffprobe, udisks, findmnt, gpg, git, zoxide,
  rg, ImageMagick, xdg-terminal-exec, xdg-utils), the same list the package of
  the C++ Luna has; `makeWrapper` added for it. LibreOffice is left out.
- **Test rig**: `raton` (luna-dnd's example) learnt the right button; keys
  are pressed with `wtype`, only inside the private headless sway.

## 2026-12-19

- **The desktop's font size is taken, for every text** (`look/uiFont`,
  THM-17, 21, 22; Jenny chose this on 2026-12-19). The first version took it
  only for the views and the sidebar, and the rest stayed at 12 px, so it
  was turned off overnight. Now each window has one size (12 px, or the
  desktop's rounded to whole pixels), and every text is a fixed share of it:
  the sidebar's, dialog titles, the toolkit's own texts, and the default
  widths of the list's columns (a width the user drags stays as it is). The
  size settings of the views and the sidebar still win.
- **`behavior/smoothScroll` off**: a wheel notch is passed to the toolkit as
  the start of a touch, which it applies at once. With it on, the toolkit's
  own smoothing is used (about 90 % in 100 ms, not Luna's 180 ms cubic).
- **Remote servers were not tried for real overnight**: no `gio mount`, no
  `avahi-browse`, no server. The pictures of the dialog were taken with the
  program's PATH empty, so nothing looked at the network. To be tried with
  Jenny there.
- **`gio mount` gets a limit of 120 s without a question on screen** (the
  requirement gives it none): then «El servidor no contestó a tiempo.».
- **flake.nix**: `glib` (gio), `gvfs` and `avahi` added to the helper
  programs at the end of the package's PATH, as the C++ Luna's package has.
- **Administrator folders use a helper of Luna's own**, not GVFS's
  `admin://`: `pkexec <luna-rs> --admin-helper`, started once, asked over
  its standard input for a fixed list of operations (list, stat, remove,
  rename, make folder/file, link, copy a regular file, set mode and date,
  give to the user). No password passes through Luna. **It was never run
  as root**: the tests use a stand-in, and overnight nobody may raise a
  polkit prompt. Jenny should read `luna-platform/src/admin.rs` and try it
  before it is relied on.
- **The file chooser portal uses zbus** (Jenny chose it on 2026-12-19):
  pure Rust, 26 crates more in Cargo.lock, none moved; tokio as its runtime
  (it was in the lock already; async-io would bring 32). Behind the feature
  `chooser`, Linux only. One process per dialog (`--chooser-dialog`, request
  on stdin, answer on stdout), because winit allows one event loop per
  process and a windowless service cannot host windows. The settings tick
  only edits the preferences file and is shown only when the portal and
  service files exist: it never installs them with pkexec nor restarts the
  user's portal, so its note says it counts from the next session.
- **The clipboard's cut mark through `wl-clipboard-rs`** (OPS-50, 51):
  arboard cannot offer formats of its own, so on Wayland Luna writes the
  clipboard with the crate arboard already uses there (same version, no
  new crate), served from its thread. Where the compositor has no
  data-control protocol (GNOME's Mutter) it falls back to arboard, and a
  cut goes out as a copy. Unlike Luna 1.5.1 (FALLO 14), the clipboard is
  emptied only once everything cut has moved.
- **The portal's name is `luna-rs` for now** (bus name
  `org.freedesktop.impl.portal.desktop.luna_rs`, file `luna-rs.portal`),
  not Luna 1.5.1's `luna`: with both packages in one system profile the
  same file names would clash, and the portal could not tell them apart.
  Like the settings file, it goes back to `luna` when luna-rs takes Luna's
  place. Turning ours on leaves a `luna` already in the line where it was.
  The Nix package installs both files; on NixOS it is listed in
  `xdg.portal.extraPortals` for D-Bus and the portal to see them.

- **The «no read» emblem is not dimmed** (ICO-09, ICO-10). Luna 1.5.1
  draws it at 110/255 only in Qt's disabled icon mode (`icons.cpp:195`).
  Its file items are always enabled (`fsmodel.cpp:1234`), so that only
  happens when a whole view is disabled, which Luna never does. Luna-rs
  never draws an item's icon disabled either, so there is nothing to dim.
  Disabled menu icons are dimmed. Who may read an item is decided as
  Luna's `FsModel::mayRead` does: the owner's bits, else the group's when
  the user is in that group, else the others'.
- **`--help` and `--version` stay; other options are ignored** (CLI-03):
  Luna has neither and ignores every argument starting with `-`. Luna-rs
  ignores the others too, but keeps these two: they answer and exit, and
  nothing in Luna's command line could mean something else by them.
- **A menu entry of its own, `luna-rs.desktop`** (CLI-04, flake change):
  the flake now installs `share/applications/luna-rs.desktop` and
  `share/icons/hicolor/scalable/apps/luna-rs.svg`, made from Luna's
  `data/luna.desktop` and `data/luna.svg`, with `Exec=luna-rs`,
  `Icon=luna-rs`, `StartupWMClass=luna-rs` (the window's app id) and the
  name «Luna (Rust)». Every name differs from Luna 1.5.1's, so both can be
  in one system profile without a clash, and both can be told apart in
  the menu.
- **Ctrl+N starts another process** (WIN-80, Jenny's choice): Luna opens
  the new window inside the same process; luna-rs starts `luna-rs <home>`.
  What differs: each window has its own list of jobs, and a cut goes from
  one to the other through the system clipboard (as between two Lunas).
  Several egui windows in one event loop would share Ids (scroll places,
  panel sizes) and need the drag and drop hooked to each; not worth the
  risk now. It can be looked at again.
- **The clip goes to PipeWire itself** (CLP-11, flake change): cpal's
  own PipeWire output names its node `cpal-playback-<pid>` and cannot be
  given properties, so on Linux luna-media has a small output of its own
  over the `pipewire` crate (0.10, the one cpal uses; its API is safe, the
  crate's `unsafe` stays inside it). It is tried first; cpal stays for
  systems with no PipeWire and for Windows and macOS. The flake adds
  `pipewire` to the libraries and `rustPlatform.bindgenHook` (clang, for
  the crate's bindings) to the build and the dev shell. As in Luna's test
  builds, a debug build sends the clip to `LUNA_AUDIO_TARGET` when set.
- **Luna 1.5.1's settings file** (Jenny; replaced on 2026-12-21 by Lana's
  own file, see below): luna-rs now reads and writes
  `~/.config/luna/luna.conf`, the file of `QSettings("luna", "luna")`. To
  share it safely: a text is written as Qt writes one (quoted when it has a
  comma, escaped), so Luna does not read it as a list; a save re-reads the
  file and writes only the keys this program changed, as Qt's `sync()`;
  and the theme and the language are written only where they are chosen,
  so an empty language («Del sistema», which the language list now offers
  as Luna's does) is not turned into the one it resolved to. Tried on a
  copy of a real file left by Luna: after a change, the only other
  differences were what Luna 1.5.1 itself writes on its next save (its
  keys at their defaults, `omarchyColors` removed, the header moved to the
  logo first). `look/theme` is luna-rs's own key, which Luna leaves alone.
  On Windows and macOS Qt keeps these settings in the registry and in a
  property list, which luna-rs does not read: there it is an INI of the
  same name in the user's settings folder, not shared. The program is
  still `luna-rs` (not taking Luna's binary name yet).
- **On macOS the window's buttons sit on Luna's header** (from Jenny's Mac
  session): no title bar of its own (full size content view, title bar and
  title hidden), but an empty unified toolbar, so the system draws the
  three buttons in the middle of a 52 px bar as Finder does; the header is
  as tall there and keeps 82 px for them except in full screen, its empty
  space moves the window and a double click zooms it. The AppKit calls come
  from `objc2-app-kit` (macOS only, already in the tree through winit, safe
  calls: `unsafe_code` stays forbidden). Luna's logo is the window's icon on every system, drawn smaller on
  macOS as the system's own icons are; before the program runs the Dock
  has no icon for it, which needs a `Luna.app` bundle.
- **Icon names that differ only in case are gone**: Yaru came with
  `org.gnome.Clocks`, `Gedit` and `Tweaks` beside their lowercase names,
  111 pairs of identical files. macOS and Windows keep one name per pair,
  so a checkout there overwrote one and git showed it as changed for
  good. The lowercase names stay: they are what those programs' desktop
  files ask for today. Luna 1.5.1's own tree has the same pairs.

## 2026-12-21

- **The fork is Lana** (Jenny): Julio's `main` became a Rust Luna of his
  own (v0.9.0, Windows first), so ours goes on under its own name on the
  branch `lana-rs`; `luna-rs` stays as it was, with what Julio merged. The
  program and its names change: binary `lana-rs`, app id, desktop entry,
  icon name, the portal (`lana-rs.portal`, `…desktop.lana_rs`), the
  PipeWire node (`lana-preview`), `TERM_PROGRAM=lana`, the window's title
  and header, «Acerca de Lana», which credits Luna and Julio. The crates
  keep their names (`luna-core`…), and so do the requirement IDs, the
  Luna logo and Julio's themes. Internal names (temporary files, threads,
  fonts, the `luna=1` mark Luna Android looks for on the network) stay.
- **Lana has its own settings** (Jenny): `lana/lana.conf` in the user's
  settings folder, in Luna's format, replacing the shared file of
  2026-12-19. On the first start (no `lana.conf` yet) Luna's `luna.conf`
  and its `acciones` are copied; Luna's files are only read. Its caches
  move to `lana/` too (`members`, `office`, the thumbnails on Windows and
  macOS); the freedesktop thumbnail cache stays shared, as it is meant to.
- **Lana's logo** (Jenny): Lana, a white Maltese, lying on a woolly moon,
  drawn after a photo of her (`data/lana.svg`, made by
  `data/make-lana-logo.py`). It is the pair of Luna's: the same tile, sky
  and stars, the crescent tilted the other way. It is the header's
  button, the About window's picture, the window's icon and the installed
  `lana-rs` icon; `data/luna.svg` stays as Julio's.
- **The documents are in English** (Jenny): the README is rewritten as
  Lana's, in English, without Nix instructions; Luna's specification and
  the Rust requirements are translated and renamed `docs/SPECIFICATION.md`
  and `docs/REQUIREMENTS.md`, with every requirement ID, path and code
  span unchanged. The program's own texts quoted in «» stay in Spanish,
  as the code writes them, sometimes with an English gloss after them;
  the program itself still speaks Spanish and English. The packaging
  scripts' messages are in English too, and `update-yaru.sh` now drops
  the icon names that differ only in case.
- **niri and Noctalia** (Jenny: «yeah», with every theme kept): Noctalia
  keeps no palette on disk, so its colours come through a template, as
  for any program it themes. The template writes an Omarchy
  `colors.toml`, so the same reader serves both. Lana writes into
  Noctalia's settings (`~/.config/noctalia/lana.toml`, a file of its own
  named for it, never `config.toml`) only when the «Noctalia» theme is
  chosen in the real window, and only if that folder is already there;
  until Noctalia writes, the theme shows Tokyo Night's colours. The
  output path is `$XDG_STATE_HOME/lana/noctalia/colors.toml`: written
  state, not settings. On niri, which cannot start a program on another
  workspace, Lana starts it and moves its first window; when the window
  belongs to another process (a program that hands the file to one of
  its own already running), the first new window is moved after 1.5 s,
  and that window could, rarely, be another program's that opened at the
  same moment. If niri did not answer before the start, nothing is moved.
- **Beyond Luna** (Jenny): Lana grows past Luna 1.5.1, in this order:
  Tailscale (Taildrop and Taildrive), a gallery view, Paperless-ngx as a
  place, LocalSend and sharing a folder over HTTP, an Android app; and
  Syncthing marks, «Abrir en Forgejo/GitHub», checksums and a disk-usage
  view, all listed in TODO part 8. The rules they share: Lana keeps
  asking other programs for the system's work (`tailscale`, `gio`); any
  server Lana itself opens (LocalSend, the folder over HTTP) is off
  until turned on, asks before taking files, and is reviewed for safety;
  tokens go to the system's keyring, never to `lana.conf`. Android is
  option A: a native Kotlin/Compose app over `luna-core` built for
  Android, not the egui window on a phone.
- **Folders let go on «Marcadores» (fix)**: Jenny found that dragging a
  folder onto the Marcadores header did nothing. A drag inside Lana's own
  window goes through the system's drag, and the system tells «ended»
  together with «dropped»; «ended» had already emptied `dragging`, so the
  header saw no folder being dragged in the frame of the drop. It now
  takes, like any folder row (`takes_drop`), what the system drags when
  nothing of ours is; files among it are still left out. Folders dragged
  in from other programs become bookmarks the same way. Test
  `sid_29_a_folder_let_go_on_the_bookmarks_header`; seen in a headless
  window with a real drag.
- **Taildrop receiving**: on by default (`taildrop/receive`, in
  Comportamiento), as on Tailscale's other systems: Taildrop only carries
  files between the same user's devices. Into `~/Downloads/Taildrop`, a
  number added to a name already there. `tailscale file get --wait`
  without `--loop`, one after another: Tailscale does not say what it
  wrote, so the folder is listed before and after each; and one left
  running by a Lana that crashed takes one lot and ends, instead of
  emptying the inbox for ever. A failure (no operator, Tailscale down) is
  told once in the status bar and tried again each minute; no Tailscale,
  no receiving.
- **Desktop notifications**: what comes by Taildrop is also told by the
  desktop (org.freedesktop.Notifications), since Lana's window is often on
  another workspace and the status bar's note is cleared by going into a
  folder (Jenny missed it the first time). Over the zbus the file chooser
  already brings, behind a `notify` feature on by default; elsewhere than
  Linux, or with no notification service, only the status bar tells.
- **Previews like macOS Preview**: Jenny asked for both a pane beside the
  view and a fuller viewer, and Markdown in colour. Both use the one
  preview loader. Order: colours first (small), then the pane, photo zoom,
  the PDF viewer. No editing for now.
- **Code in colour: syntect with two-face** (Jenny chose A over a small
  highlighter of our own): ~200 languages, including TOML, Nix and
  TypeScript, which syntect alone lacks. The pure-Rust `regex-fancy`
  engine, so no Oniguruma (C). Only the grammar's scopes are used; the
  colours come from the theme, so code follows it and Noctalia. Limits
  (5,000 lines, 256 KB, a line over 4,000 characters) keep big or
  minified files quick; the rest stays plain.
- **The preview pane** is a second preview of the same loader, with its
  own request numbers, so the Space window and the pane never cancel each
  other. F11 (Dolphin's key for its information panel; free in Lana) and
  a status-bar button; off by default, as Luna has no pane. It waits
  150 ms for the selection to settle and plays no songs: walking a folder
  of photos or music with the arrows must stay quick and quiet.
- **Wide Markdown in the pane (fix)**: Jenny's 61 KB code review showed
  in the Space window but not in the pane. Its tables' cells were laid out
  with no width limit, so one long cell made the content thousands of
  points wide; in the main window that pushed the pane off the screen
  (x = 6,020 in a 1,280-wide window) and its width to the 600 maximum.
  Cells now wrap at their share of the width, and Markdown scrolls both
  ways. Test `prv_73_a_wide_markdown_table_stays_inside_the_pane`.
- **Photo zoom in the Space window only (PRV-62 to 66)** The pane is narrow
  and only glances at whatever is selected; looking closer belongs in the
  big window. The plain wheel zooms (no Ctrl needed), as in macOS Preview and
  most image viewers, because nothing scrolls over a picture. Units are
  screen pixels per file pixel, so «100 %» is sharp on any display scale.
  The picture is decoded for the window first and again whole only when
  the zoom passes what was decoded (`zoom::needs_full`), capped by the
  GPU's largest texture: a 50 MP photo costs nothing until one zooms in.
  The math (`luna_media::zoom`) is pure and tested on its own; the rig's
  mouse (`raton`) learned `rueda N` for the wheel.
- **PDFs whole, with poppler's programs (PRV-80 to 84)** Still no poppler
  library linked in: `pdfinfo` once for all the page sizes, `pdftoppm` for
  each page as it comes into sight, and `pdftotext -bbox` once for the
  words when Ctrl+F is first pressed. On Jenny's 118-page datasheet the
  sizes and all the words (3 MB of XHTML) take under a second (measured:
  `pdftotext -bbox` 0.88 s). Pages are drawn at the width they are shown,
  three at a time, the nearest first, and let go when far, so a long
  document costs a few pages of memory. Hits are painted over the page
  from the word boxes, in a highlighter's yellow and orange rather than
  the theme's: the page is always white paper. The strip's small pages
  carry accessible names («Página N»): the window test clicks them through
  that, because in the tests the preview is drawn inside the main window,
  under its places.
- **The web of a site is asked for, not guessed** (GIT-22). An ssh address
  says neither the port nor whether the web is http or https: Marshtomp's
  ssh is on 2222 and its Forgejo on http, port 3000. Trying ports would be
  knocking on a server because a repository named it. GitHub, GitLab.com,
  Codeberg and Bitbucket are known; the others are asked for once.
- **The branch of the page is one the remote has** (GIT-21): a branch never
  sent would give a page that does not exist, so then it is the remote's own.
- **Every menu has one width rule** (`App::menu_size`: 250 to 340 px, wider
  for a longer row). At the toolkit's 600 px a submenu had no room beside its
  menu and opened over its other rows: in the headless window a click meant
  for «Abrir en la web» made «Nueva rama…» ask for trust.
- **A good signature by a key nobody checked is yellow, not green**
  (SUM-08). gpg says «Good signature» of any key in the keyring, and anyone
  can make a key with any name. It shows the fingerprint to compare.
- **A list of checksums only reaches its own folder** (SUM-05): it comes from
  elsewhere, and one that names `/home/…` would have Lana read that and say
  whether it is what it guessed.
- **The disk usage map has three colours and not the theme's** (USE-04): in
  a treemap any two can touch, and no four of the palette tried stay apart
  for colour-blind eyes.
- **The gallery looks into the subfolders by default** (GAL-03; Jenny,
  2026-12-23), with a switch over the photos.
- **A photo on the whole screen is drawn in Lana's own window** (GAL-10). A
  second window that came up full screen was drawn once, off its middle, and
  never again (seen in a headless sway); the tests, with no real window, passed.
- **With a photo on the whole screen no key reaches the folder** (GAL-11):
  the I of the details was also typed into the filter, and Supr would have
  trashed a photo in a view nobody sees.
- **`ureq` and `serde_json`** for Syncthing's REST API: `ureq` without TLS for
  now (it is spoken to on the loopback address); no async runtime of its own.
- **A merged folder keeps its own permissions, and a half copy can be undone**
  (OPS-12, OPS-13): Luna gives the folder that was there the permissions of
  the source, and records nothing of a folder that did not go in full.
- **TLS with rustls and `aws-lc-rs`** for Paperless-ngx: `ring` is deprecated
  in rustls 0.23.48. It brings a C library (AWS-LC), built with Lana. The
  certificates are the system's own, so that a private authority works.
- **The keyring by D-Bus, with the zbus already there** (`secrets.rs`): no
  crate more. The secret goes in the clear over the user's own session bus.
- **Documents of Paperless are files in a cache, read-only** (PLX-05): other
  programs need a file, and what is written in it would never reach the server.
- **A server of our own for shared folders** (`http.rs`, `share.rs`), on the
  standard library and `httparse` (already there): one request for each
  connection and nothing but reading. A web framework would bring far more
  code to trust. `qrcodegen` for the code: no dependencies, no `unsafe`.
- **Plain http for shared folders:** browsers warn against a certificate made
  at home, and people learn to click through. Tailscale encrypts, so it is the
  one chosen beforehand; elsewhere the window says that it is not encrypted.
- **LocalSend's protocol written here** (`localsend*.rs`), on rustls and the
  small HTTP of the shared folders: the official core is Rust too, but brings
  tokio, hyper and reqwest. `rcgen` makes the certificate, with the AWS-LC
  already there; `socket2` shares the multicast port with the LocalSend app.
- **Sending announces nothing** (LSD-02): the app announces itself and waits
  to be called, which needs a port open and would list Lana as a device that
  then takes nothing. Asking the addresses one by one works behind a firewall.
- **No unencrypted LocalSend** (LSD-05): with it off, anybody on the network
  could read the files or answer in another's name.
- **The question of what comes is not a dialog** (LSD-11): one that took the
  keys could be answered by whoever was typing a name.
- **The toolkit's clipboard stays out** (2026-12-24): egui is built without its `clipboard` feature, so until now a text copied (a path, a link, a checksum) stayed inside Lana, and nobody had noticed. What it wants copied is given to our own clipboard at the end of each frame (`copied_out`) instead of adding a second library with a connection of its own.
- **Text of a PDF is selected by whole words** (2026-12-24): `pdftotext -bbox-layout` gives a box for each word and none for its letters; guessing them would mark other letters than the ones copied.
- **Syncthing's HTTPS is trusted by its certificate file** (2026-12-24): its certificate is its own and for the computer's name, so no authority can vouch for it. It is compared with the `https-cert.pem` beside the settings the key comes from; who can change that file could read the key anyway.
- **Taildrive has a client of its own, not GVFS** (2026-12-24): GVFS was the plan. Tried with gvfs 1.62 and a server that refuses an upload as a full disk does (HTTP 507), `cp`, `fsync` and `close` on its FUSE folder all said it was written, so moving a file there would have deleted the only copy. Lana asks Tailscale's server itself, with the HTTP and XML crates it already had, behind the same operations as root's folders (`luna_core::admin::Ops`): one copying engine, and nothing tied to Linux.
- **A server has to confirm a file before the original goes** (2026-12-24): moving to a WebDAV server through gvfs 1.62 that was full, or refused the file, lost it: GVFS sends it after it is closed and tells nobody. Now the size is asked for until it is right (`confirmed`, OPS-19). The first question waits until GVFS is done, but its answer is from before, so it is not taken; a fixed pause instead of that lost empty files with a slow server. Asked of every server, though SFTP and SMB did report their errors: it costs two questions a file.
