{
  description = "Lana, a file manager based on Luna (branch lana-rs)";

  # A GUI program loads the graphics drivers of the system it runs on, so its
  # nixpkgs should be close to the system's. On NixOS, if the window does not
  # open, run it with your own:  --override-input nixpkgs nixpkgs
  inputs.nixpkgs.url = "github:NixOS/nixpkgs/nixos-26.11";

  outputs = { self, nixpkgs }:
    let
      # Only Linux is built and tried so far.
      systems = [ "x86_64-linux" "aarch64-linux" ];
      forAll = f: nixpkgs.lib.genAttrs systems (system: f nixpkgs.legacyPackages.${system});

      # Loaded at run time by the window toolkit (winit, glow), not linked.
      windowLibs = pkgs: with pkgs; [
        libGL
        libxkbcommon
        wayland
        libx11
        libxcursor
        libxi
        libxrandr
      ];

      # CLP-01: the sound output of the clip of a song (cpal on ALSA), linked
      # by the default feature `sound`; and PipeWire's own (CLP-11), whose
      # crate makes its bindings with clang (bindgenHook).
      soundLibs = pkgs: with pkgs; [ alsa-lib pipewire ];

      # Programs Luna starts when it needs them (thumbnails of PDF and video,
      # archives, GnuPG, git, searching, devices, the terminal). They go at the
      # END of its PATH, so the user's own win. The same list as the package
      # of the C++ Luna, less what only Qt needs.
      helperPrograms = pkgs: with pkgs; [
        libarchive # bsdtar
        p7zip
        poppler-utils # pdftoppm
        ffmpegthumbnailer
        ffmpeg # ffprobe
        udisks2
        util-linux # findmnt, lsblk
        gnupg
        git
        zoxide
        ripgrep
        imagemagick
        xdg-terminal-exec
        xdg-utils
        glib # gio: servers through GVFS
        gvfs
        avahi # avahi-browse: servers on the network
      ];
    in {
      packages = forAll (pkgs: rec {
        lana-rs = pkgs.rustPlatform.buildRustPackage {
          pname = "lana-rs";
          version = "2.0.0-dev";
          src = pkgs.lib.cleanSourceWith {
            src = ./.;
            # The Rust workspace, the icons and the translations; not the C++ sources.
            filter = path: type:
              let rel = pkgs.lib.removePrefix (toString ./. + "/") (toString path);
              in builtins.any (p: rel == p || pkgs.lib.hasPrefix (p + "/") rel || pkgs.lib.hasPrefix (rel + "/") (p + "/"))
                [ "Cargo.toml" "Cargo.lock" "crates" "i18n/luna_en_US.ts" "data/icons" "data/lana.svg" "data/luna.desktop" "data/lana-rs.portal" ];
          };
          cargoLock.lockFile = ./Cargo.lock;
          nativeBuildInputs = [ pkgs.pkg-config pkgs.makeWrapper pkgs.rustPlatform.bindgenHook ];
          # aws-lc: the TLS of Paperless-ngx; the Rust hooks of nixpkgs ask for
          # the system's instead of building the copy in aws-lc-sys.
          buildInputs = windowLibs pkgs ++ soundLibs pkgs ++ [ pkgs.aws-lc ];
          # The tests of git make repositories of their own with it.
          nativeCheckInputs = [ pkgs.git ];
          preCheck = "export HOME=$TMPDIR";
          # The Yaru icons Luna ships: what the desktop's icon theme lacks is
          # taken from them (looked up at <bin>/../share/lana/icons).
          postInstall = ''
            mkdir -p $out/share/lana
            cp -r data/icons $out/share/lana/icons
            # CLI-04: its entry in the desktop's menu, from Luna's, with
            # lana-rs for every name so it can be installed beside Luna.
            install -Dm644 data/lana.svg $out/share/icons/hicolor/scalable/apps/lana-rs.svg
            sed -e 's/^Exec=luna/Exec=lana-rs/' -e 's/^Icon=luna$/Icon=lana-rs/' \
                -e 's/^StartupWMClass=luna$/StartupWMClass=lana-rs/' -e 's/^Name=Luna$/Name=Lana/' \
                data/luna.desktop > lana-rs.desktop
            install -Dm644 lana-rs.desktop $out/share/applications/lana-rs.desktop
            # The file chooser of the system (CHO): the portal finds Lana by
            # its .portal file, D-Bus starts it by the .service file. Named
            # lana-rs so they do not clash with Luna's.
            install -Dm644 data/lana-rs.portal $out/share/xdg-desktop-portal/portals/lana-rs.portal
            mkdir -p $out/share/dbus-1/services
            printf '[D-BUS Service]\nName=org.freedesktop.impl.portal.desktop.lana_rs\nExec=%s --chooser\n' \
              $out/bin/lana-rs > $out/share/dbus-1/services/org.freedesktop.impl.portal.desktop.lana_rs.service
          '';
          postFixup = ''
            patchelf --add-rpath ${pkgs.lib.makeLibraryPath (windowLibs pkgs ++ soundLibs pkgs)} $out/bin/lana-rs
            wrapProgram $out/bin/lana-rs --suffix PATH : ${pkgs.lib.makeBinPath (helperPrograms pkgs)}
          '';
          meta = {
            description = "Lana, a file manager based on Luna";
            license = pkgs.lib.licenses.gpl3Plus;
            mainProgram = "lana-rs";
            platforms = systems;
          };
        };
        default = lana-rs;
      });

      apps = forAll (pkgs: rec {
        lana-rs = {
          type = "app";
          program = "${self.packages.${pkgs.stdenv.hostPlatform.system}.lana-rs}/bin/lana-rs";
          meta.description = "Lana, a file manager based on Luna";
        };
        default = lana-rs;
      });

      # nix develop: cargo, rustfmt and clippy, and `cargo run` finds the
      # window libraries.
      devShells = forAll (pkgs: {
        default = pkgs.mkShell {
          packages = with pkgs; [ cargo rustc rustfmt clippy pkg-config git rustPlatform.bindgenHook ];
          buildInputs = windowLibs pkgs ++ soundLibs pkgs;
          LD_LIBRARY_PATH = pkgs.lib.makeLibraryPath (windowLibs pkgs ++ soundLibs pkgs);
        };
      });
    };
}
