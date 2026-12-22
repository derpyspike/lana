//! «Enviar con Taildrop»: the window that sends files to a device of the
//! tailnet. A tailnet may have many devices, so they are searched for: by
//! name or address, only those on line unless asked, ↑ ↓ to choose and
//! Intro to send, as in «Ir a una carpeta».

use super::*;
use luna_platform::tailscale::{self, Device};

/// The window on screen.
pub(in super::super) struct Taildrop {
    pub(super) files: Vec<PathBuf>,
    /// The devices, once `tailscale` answered.
    pub(super) devices: Option<Vec<Device>>,
    rx: Option<Receiver<Vec<Device>>>,
    pub(super) text: String,
    pub(super) online_only: bool,
    /// The row chosen, among those shown.
    current: usize,
    scroll: bool,
}

impl Taildrop {
    fn shown(&self) -> Vec<usize> {
        self.devices
            .as_deref()
            .map(|d| tailscale::matching(d, &self.text, self.online_only))
            .unwrap_or_default()
    }

    /// The device of the chosen row, if it can take files now.
    fn chosen(&self) -> Option<Device> {
        let i = *self.shown().get(self.current)?;
        self.devices.as_ref()?.get(i).filter(|d| d.online).cloned()
    }
}

/// «hace 5 h», «hace 3 días».
fn ago(app: &App, hours: u64) -> String {
    match hours {
        0 => app.t("hace un rato").to_string(),
        1..=47 => fill(app.t("hace %1 h"), &[&hours.to_string()]),
        _ => fill(app.t("hace %1 días"), &[&(hours / 24).to_string()]),
    }
}

impl App {
    /// Opens the window for `files` and asks `tailscale` for the devices
    /// on a thread (5 s at most); the tests hand the answer over.
    pub(super) fn ui_open_taildrop_open(&mut self, ctx: &egui::Context, files: Vec<PathBuf>) {
        let mut window = Taildrop {
            files,
            devices: None,
            rx: None,
            text: String::new(),
            online_only: true,
            current: 0,
            scroll: false,
        };
        if let Some(targets) = &self.ui_open.tailscale {
            window.devices = Some(tailscale::read_targets(targets));
        } else {
            let (tx, rx) = channel();
            window.rx = Some(rx);
            let ctx = ctx.clone();
            std::thread::spawn(move || {
                let cmd = luna_core::proc::Cmd::new("tailscale").args(["file", "cp", "--targets"]);
                let text = luna_core::proc::run(&cmd, None, Some(Duration::from_secs(5)), None)
                    .map(|out| out.stdout_text())
                    .unwrap_or_default();
                if tx.send(tailscale::read_targets(&text)).is_ok() {
                    ctx.request_repaint();
                }
            });
        }
        self.ui_open.taildrop = Some(window);
        // The menu it came from may leave a submenu («Abrir con») taken
        // for open; with a popup open the window would get no keys, and
        // its field no letters.
        egui::Popup::close_all(ctx);
    }

    pub(super) fn ui_open_taildrop_take(&mut self) {
        let Some(w) = self.ui_open.taildrop.as_mut() else { return };
        if let Some(found) = w.rx.as_ref().and_then(|rx| rx.try_recv().ok()) {
            w.devices = Some(found);
            w.rx = None;
            w.current = 0;
        }
    }

    /// The focus stays in the field; these keys are the list's.
    pub(super) fn ui_open_taildrop_keys(&mut self, ctx: &egui::Context) {
        let Some(w) = self.ui_open.taildrop.as_mut() else { return };
        let count = w.shown().len();
        let none = egui::Modifiers::NONE;
        let (esc, enter, by) = ctx.input_mut(|i| {
            let mut by = 0isize;
            for (key, step) in [(Key::ArrowDown, 1), (Key::ArrowUp, -1), (Key::PageDown, 10), (Key::PageUp, -10)] {
                if i.consume_key(none, key) {
                    by += step;
                }
            }
            (i.consume_key(none, Key::Escape), i.consume_key(none, Key::Enter), by)
        });
        if by != 0 {
            w.current = luna_core::jump::step(w.current, by, count);
            w.scroll = true;
        }
        if esc {
            self.ui_open.taildrop = None;
        } else if enter {
            self.ui_open_taildrop_go();
        }
    }

    /// Sends to the chosen device, if it can take files, and closes.
    fn ui_open_taildrop_go(&mut self) {
        let Some(device) = self.ui_open.taildrop.as_ref().and_then(Taildrop::chosen) else {
            return;
        };
        let Some(w) = self.ui_open.taildrop.take() else { return };
        self.ui_open_taildrop_send(w.files, device);
    }

    pub(super) fn ui_open_taildrop_window(&mut self, ctx: &egui::Context) {
        let Some(mut w) = self.ui_open.taildrop.take() else { return };
        let t = self.theme.clone();
        let mut send_row = None;
        let mut send = false;
        let mut close = false;
        let what = match w.files.as_slice() {
            [one] => file_name(one),
            many => fill(self.t("%1 archivos"), &[&many.len().to_string()]),
        };
        // As «Abrir con…»: Esc or «Cancelar» close it, not a click outside
        // (the click on the menu that opened it would count as one).
        egui::Modal::new(egui::Id::unique("enviar-con-taildrop"))
            .frame(self.dialog_frame())
            .show(ctx, |ui| {
                self.dialog_style(ui);
                ui.set_width(520.0);
                ui.label(RichText::new(self.t("Enviar con Taildrop")).size(self.scaled(15.0)).strong());
                ui.label(RichText::new(what).color(c(t.fg_dim)));
                ui.add_space(6.0);
                let field = ui.add(
                    egui::TextEdit::singleline(&mut w.text)
                        .id(egui::Id::unique("enviar-con-taildrop-campo"))
                        .desired_width(f32::INFINITY)
                        .hint_text(self.t("Busca por nombre o dirección")),
                );
                field.request_focus();
                if field.changed() {
                    w.current = 0;
                }
                if ui.checkbox(&mut w.online_only, self.t("Solo los conectados")).changed() {
                    w.current = 0;
                }
                ui.add_space(4.0);
                let shown = w.shown();
                // Ten rows or so; the window grows to fit it.
                let rows_h = 300.0;
                egui::ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .min_scrolled_height(rows_h)
                    .max_height(rows_h)
                    .show(ui, |ui| {
                        ui.spacing_mut().item_spacing.y = 0.0;
                        let Some(devices) = w.devices.as_ref() else {
                            ui.label(RichText::new(self.t("Buscando dispositivos…")).color(c(t.fg_dim)));
                            return;
                        };
                        if shown.is_empty() {
                            let none = if devices.is_empty() {
                                "Ningún dispositivo puede recibir archivos"
                            } else {
                                "Sin coincidencias"
                            };
                            ui.label(RichText::new(self.t(none)).color(c(t.fg_dim)));
                        }
                        for (row_no, &i) in shown.iter().enumerate() {
                            let d = &devices[i];
                            let (rect, row) = ui.allocate_exact_size(vec2(ui.available_width(), 28.0), Sense::click());
                            let p = ui.painter();
                            if row_no == w.current {
                                p.rect_filled(rect, look::radius_small(), look::selection(&t));
                            } else if row.hovered() {
                                p.rect_filled(rect, look::radius_small(), look::hover(&t));
                            }
                            let dot = rect.left_center() + vec2(12.0, 0.0);
                            p.circle_filled(dot, 4.0, c(if d.online { t.green } else { t.muted }));
                            let detail = match (d.online, d.seen_hours) {
                                (true, _) => d.address.clone(),
                                (false, Some(h)) => fill(self.t("%1 · desconectado, visto %2"), &[&d.address, &ago(self, h)]),
                                (false, None) => fill(self.t("%1 · desconectado"), &[&d.address]),
                            };
                            // Read aloud whole: the name and what is painted beside it.
                            let spoken = format!("{}  —  {detail}", d.name);
                            row.widget_info(|| egui::WidgetInfo::selected(egui::Role::ListBoxOption, d.online, row_no == w.current, &spoken));
                            let name_room = Rect::from_min_max(rect.left_top() + vec2(26.0, 0.0), rect.right_bottom());
                            let fg = if d.online { t.fg } else { t.fg_dim };
                            self.text_in(p, name_room, false, &d.name, self.ui_text(), c(fg), PLAIN);
                            p.text(
                                rect.right_center() - vec2(8.0, 0.0),
                                egui::Align2::RIGHT_CENTER,
                                detail,
                                egui::FontId::proportional(self.ui_text() - 1.0),
                                c(t.fg_dim),
                            );
                            if row_no == w.current && w.scroll {
                                row.scroll_to_me(None);
                            }
                            if row.clicked() {
                                w.current = row_no;
                            }
                            if row.double_clicked() {
                                send_row = Some(row_no);
                            }
                        }
                    });
                w.scroll = false;
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    let can = w.chosen().is_some();
                    if ui.add_enabled(can, egui::Button::new(self.t("Enviar"))).clicked() {
                        send = true;
                    }
                    if ui.button(self.t("Cancelar")).clicked() {
                        close = true;
                    }
                });
                ui.label(RichText::new(self.t("Las flechas eligen  ·  Intro envía  ·  Esc cierra")).color(c(t.fg_dim)));
            });
        if close {
            return;
        }
        if let Some(row) = send_row {
            w.current = row;
            send = true;
        }
        self.ui_open.taildrop = Some(w);
        if send {
            self.ui_open_taildrop_go();
        }
    }
}

/// What the receiving thread has to tell.
#[derive(Debug, PartialEq)]
pub(super) enum Heard {
    /// The names that came, into the inbox folder.
    Got(Vec<String>),
    /// Why Tailscale would not give them; it is tried again a minute later.
    Failed(String),
}

/// Taildrop's receiving, for as long as the window is open: one
/// `tailscale file get --wait` after another on a thread. Dropped, it
/// stops the one waiting and waits for the thread (a moment).
pub(super) struct Inbox {
    control: Arc<luna_core::jobs::Control>,
    thread: Option<std::thread::JoinHandle<()>>,
    pub(super) rx: Receiver<Heard>,
}

impl Inbox {
    /// `argv`: `tailscale::receive` of `folder` (the tests give a program
    /// of their own). With `notify` (the texts for one file and for
    /// several, `%1` in them), what came is also told by the desktop: the
    /// window is often out of sight, and its status bar easy to miss.
    pub(super) fn start(argv: Vec<std::ffi::OsString>, folder: PathBuf, ctx: egui::Context, notify: Option<(String, String)>) -> Inbox {
        let control = Arc::new(luna_core::jobs::Control::default());
        let (tx, rx) = channel();
        let stop = control.clone();
        let thread = std::thread::spawn(move || {
            let cmd = luna_core::proc::Cmd::new(&argv[0]).args(&argv[1..]);
            let mut last_failure = None;
            // A pause that ends as soon as the window goes.
            let pause = |secs: u64| {
                for _ in 0..secs * 10 {
                    if stop.cancelled() {
                        return;
                    }
                    std::thread::sleep(Duration::from_millis(100));
                }
            };
            while !stop.cancelled() {
                let _ = std::fs::create_dir_all(&folder);
                let before = tailscale::names_in(&folder);
                let heard = match luna_core::proc::run(&cmd, None, None, Some(&stop)) {
                    Ok(out) if out.cancelled => return,
                    Ok(out) if out.ok() => {
                        let came = tailscale::arrived(&before, &tailscale::names_in(&folder));
                        let names: Vec<String> = came.iter().map(|n| n.to_string_lossy().into_owned()).collect();
                        if names.is_empty() {
                            // Ended with nothing new: not at once again.
                            pause(2);
                            continue;
                        }
                        last_failure = None;
                        if let Some((one, many)) = &notify {
                            let body = match names.as_slice() {
                                [name] => fill(one, &[name]),
                                _ => fill(many, &[&names.len().to_string()]),
                            };
                            luna_platform::notify::send("Taildrop", &body);
                        }
                        Heard::Got(names)
                    }
                    Ok(out) => Heard::Failed(tailscale::reason(&out.stderr_text())),
                    // No Tailscale after all: nothing to wait for.
                    Err(luna_core::proc::RunError::Missing(_)) => return,
                    Err(luna_core::proc::RunError::Io(why)) => Heard::Failed(why),
                };
                if let Heard::Failed(why) = &heard {
                    // Told once, not every minute.
                    let again = last_failure.as_ref() == Some(why);
                    last_failure = Some(why.clone());
                    if !again && tx.send(heard).is_err() {
                        return;
                    }
                    ctx.request_repaint();
                    pause(60);
                    continue;
                }
                if tx.send(heard).is_err() {
                    return;
                }
                ctx.request_repaint();
            }
        });
        Inbox {
            control,
            thread: Some(thread),
            rx,
        }
    }
}

impl Drop for Inbox {
    fn drop(&mut self) {
        self.control.cancel();
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

impl App {
    /// Receiving on or off as `taildrop/receive` says, where Tailscale is;
    /// and what came, told in the status bar. Never in the tests' windows.
    pub(super) fn ui_open_inbox(&mut self, ctx: &egui::Context) {
        let wanted = luna_core::setkeys::flag(&self.settings, "taildrop/receive");
        if wanted != self.ui_open.inbox_on {
            self.ui_open.inbox_on = wanted;
            self.ui_open.inbox = None;
            if wanted && self.fake_bin.is_none() && self.ui_open_tailscale() {
                if let Some(folder) = tailscale::inbox() {
                    let argv = tailscale::receive(&folder);
                    let notify = (
                        self.t("«%1» está en Descargas/Taildrop.").to_string(),
                        self.t("%1 archivos están en Descargas/Taildrop.").to_string(),
                    );
                    self.ui_open.inbox = Some(Inbox::start(argv, folder, ctx.clone(), Some(notify)));
                }
            }
        }
        let Some(inbox) = &self.ui_open.inbox else { return };
        while let Ok(heard) = inbox.rx.try_recv() {
            self.note = Some(match heard {
                Heard::Got(names) if names.len() == 1 => fill(self.t("Recibido por Taildrop: %1"), &[&names[0]]),
                Heard::Got(names) => fill(self.t("Recibidos por Taildrop: %1 archivos"), &[&names.len().to_string()]),
                Heard::Failed(why) => fill(self.t("Taildrop no puede recibir: %1"), &[&why]),
            });
        }
    }
}

#[cfg(all(test, unix))]
mod inbox_tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt as _;

    /// A `tailscale` of the test's: the first time something comes (it
    /// writes it into the folder it is given, last on its line), after
    /// that it waits as the real one does when nothing comes.
    #[test]
    fn taildrop_receives_and_stops_with_the_window() {
        let dir = std::env::temp_dir().join(format!("lana-inbox-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let folder = dir.join("Downloads").join("Taildrop");
        std::fs::create_dir_all(&dir).unwrap();
        let program = dir.join("tailscale");
        let marker = dir.join("once");
        std::fs::write(
            &program,
            format!(
                "#!/bin/sh\nfor last; do :; done\nif [ -e '{m}' ]; then echo $$ > '{m}.pid'; exec sleep 30; fi\n: > '{m}'\necho hola > \"$last/foto.jpg\"\n",
                m = marker.display()
            ),
        )
        .unwrap();
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
        // Already there before: not «new».
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("viejo.txt"), "").unwrap();
        let mut argv = tailscale::receive(&folder);
        argv[0] = program.into_os_string();
        let inbox = Inbox::start(argv, folder.clone(), egui::Context::default(), None);
        let heard = inbox.rx.recv_timeout(Duration::from_secs(10)).unwrap();
        assert_eq!(heard, Heard::Got(vec!["foto.jpg".to_string()]));
        // The second one waits; the window going stops it, at once.
        let pid_file = dir.join("once.pid");
        for _ in 0..100 {
            if pid_file.exists() {
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        let pid = std::fs::read_to_string(&pid_file).unwrap().trim().to_string();
        let started = std::time::Instant::now();
        drop(inbox);
        assert!(started.elapsed() < Duration::from_secs(2), "{:?}", started.elapsed());
        // `sleep` was the waiting `tailscale` (exec): gone.
        std::thread::sleep(Duration::from_millis(100));
        assert!(!Path::new(&format!("/proc/{pid}")).exists(), "the waiting one is still running");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
