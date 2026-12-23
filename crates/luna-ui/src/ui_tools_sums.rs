//! The window of the checksums and signatures (SUM-01 to 09); what they are
//! and how they are read is in `luna_core::checksum`.

use super::*;
use luna_core::checksum::{self as sum, Algo, Report, Signed, Verdict};

/// What the window is about.
pub(super) enum About {
    /// SUM-01: the checksums of these files.
    Values {
        files: Vec<PathBuf>,
        algo: Algo,
        rows: Option<Vec<Result<String, String>>>,
        /// SUM-03: what they should be, as typed.
        expected: String,
        focus: bool,
        /// SUM-07: what came of saving them.
        saved: Option<Result<String, String>>,
    },
    /// SUM-05, SUM-06: a list and what came of it.
    List { list: PathBuf, report: Option<Result<Report, String>> },
    /// SUM-08.
    Signature {
        signature: PathBuf,
        file: PathBuf,
        said: Option<Result<Signed, String>>,
    },
}

pub(super) struct SumWin {
    pub(super) about: About,
    /// The thread at work, to know its answer and to stop it.
    job: Option<u64>,
}

/// What its threads send back.
pub(in super::super) enum SumDone {
    Values(Vec<Result<String, String>>),
    List(Result<Report, String>),
    Signature(Result<Signed, String>),
}

impl App {
    /// SUM-01, 04, 08: the rows of the menu.
    pub(super) fn sums_rows(&mut self, ui: &mut egui::Ui, picked: &[Entry]) {
        if picked.iter().any(|e| e.is_dir) || self.in_trash() {
            return;
        }
        if let [one] = picked {
            let name = one.display_name();
            if sum::is_list_name(&name) && self.menu_row(ui, "check", self.t("Comprobar las sumas"), "", true) {
                self.acts.push(super::super::Act::UiTools(Act::CheckList(one.path.clone(), None)));
            }
            if sum::is_signature_name(&name) && self.gpg_here() {
                if let Some(file) = sum::signed_by(&one.path) {
                    if self.menu_row(ui, "check", self.t("Comprobar la firma"), "", true) {
                        self.acts.push(super::super::Act::UiTools(Act::CheckSignature(one.path.clone(), file)));
                    }
                }
            }
        }
        if self.menu_row(ui, "file", self.t("Calcular SHA-256…"), "", true) {
            self.acts.push(super::super::Act::UiTools(Act::Sums));
        }
    }

    /// SUM-09: is what is being dragged a list or a signature, that a file
    /// can be checked with?
    pub(in super::super) fn sums_takes(&self, dragged: &[PathBuf], file: &Path) -> bool {
        let [one] = dragged else { return false };
        let name = name_of(one);
        one != file && !self.in_trash() && (sum::is_list_name(&name) || sum::is_signature_name(&name))
    }

    /// SUM-09: let go on a file. Nothing is ever moved or copied by this.
    pub(in super::super) fn sums_dropped(&mut self, ctx: &egui::Context, dragged: &[PathBuf], file: &Path) {
        if !self.sums_takes(dragged, file) {
            return;
        }
        let one = dragged[0].clone();
        if sum::is_list_name(&name_of(&one)) {
            self.sums_list(ctx, one, Some(file.to_path_buf()));
        } else if self.gpg_here() {
            self.sums_signature(ctx, one, file.to_path_buf());
        } else {
            self.note = Some(fill(self.t("Falta el programa «%1»."), &["gpg"]));
        }
    }

    pub(super) fn sums_open(&mut self, ctx: &egui::Context, files: Vec<PathBuf>) {
        if files.is_empty() {
            return;
        }
        self.sums_stop();
        self.ui_tools.sums = Some(SumWin {
            about: About::Values {
                files,
                algo: Algo::Sha256,
                rows: None,
                expected: String::new(),
                focus: true,
                saved: None,
            },
            job: None,
        });
        self.sums_start(ctx);
    }

    /// SUM-02: (again) with the algorithm chosen.
    fn sums_start(&mut self, ctx: &egui::Context) {
        self.sums_stop();
        let Some(SumWin {
            about: About::Values { files, algo, rows, saved, .. },
            ..
        }) = &mut self.ui_tools.sums
        else {
            return;
        };
        (*rows, *saved) = (None, None);
        let (files, algo) = (files.clone(), *algo);
        let job = self.tools_spawn(ctx, String::new(), false, move |_, control| {
            Done::Sums(SumDone::Values(sum::hash_all(&files, algo, control)))
        });
        if let Some(win) = &mut self.ui_tools.sums {
            win.job = Some(job);
        }
    }

    pub(super) fn sums_list(&mut self, ctx: &egui::Context, list: PathBuf, file: Option<PathBuf>) {
        self.sums_stop();
        let (path, lang) = (list.clone(), self.lang);
        let job = self.tools_spawn(ctx, String::new(), false, move |_, control| {
            Done::Sums(SumDone::List(match &file {
                Some(file) => sum::check_file(file, &path, lang, control),
                None => sum::check_list(&path, lang, control),
            }))
        });
        self.ui_tools.sums = Some(SumWin {
            about: About::List { list, report: None },
            job: Some(job),
        });
    }

    pub(super) fn sums_signature(&mut self, ctx: &egui::Context, signature: PathBuf, file: PathBuf) {
        self.sums_stop();
        let cmd = sum::verify_cmd(&signature, &file);
        let job = self.tools_spawn(ctx, String::new(), false, move |runner, control| {
            Done::Sums(SumDone::Signature(match runner.run(&cmd, None, None, Some(control)) {
                Ok(out) => Ok(sum::read_verify(&out.stderr_text())),
                Err(RunError::Missing(p) | RunError::Io(p)) => Err(p),
            }))
        });
        self.ui_tools.sums = Some(SumWin {
            about: About::Signature { signature, file, said: None },
            job: Some(job),
        });
    }

    /// The thread of the window, if one is at work, is told to stop.
    fn sums_stop(&mut self) {
        let job = self.ui_tools.sums.as_mut().and_then(|w| w.job.take());
        if let Some(control) = job.and_then(|id| self.tools_control(id)) {
            control.cancel();
        }
    }

    pub(super) fn sums_done(&mut self, id: u64, done: SumDone) {
        // An answer to what is no longer asked is dropped.
        let Some(win) = self.ui_tools.sums.as_mut().filter(|w| w.job == Some(id)) else {
            return;
        };
        win.job = None;
        match (&mut win.about, done) {
            (About::Values { rows, .. }, SumDone::Values(found)) => *rows = Some(found),
            (About::List { report, .. }, SumDone::List(found)) => *report = Some(found),
            (About::Signature { said, .. }, SumDone::Signature(found)) => *said = Some(found),
            _ => {}
        }
    }

    pub(super) fn sums_dialog(&mut self, ctx: &egui::Context) {
        let Some(mut win) = self.ui_tools.sums.take() else { return };
        let mut close = App::dialog_keys(ctx, false) == Some(false);
        let (mut again, mut save) = (false, false);
        let progress = win.job.and_then(|id| self.tools_control(id)).map(|c| c.progress());
        if progress.is_some() {
            ctx.request_repaint_after(Duration::from_millis(100));
        }
        egui::Modal::new(egui::Id::unique("sumas")).frame(self.dialog_frame()).show(ctx, |ui| {
            self.dialog_style(ui);
            ui.set_width(620.0);
            match &mut win.about {
                About::Values {
                    files,
                    algo,
                    rows,
                    expected,
                    focus,
                    saved,
                } => {
                    self.heading(ui, self.t("Sumas de comprobación"));
                    ui.horizontal(|ui| {
                        for a in Algo::ALL {
                            again |= ui.radio_value(algo, a, a.name()).changed();
                        }
                    });
                    if algo.weak() {
                        let why = self.t("%1 solo sirve contra errores: dos archivos distintos se pueden hacer a propósito con la misma suma.");
                        ui.label(RichText::new(fill(why, &[algo.name()])).color(c(self.theme.yellow)));
                    }
                    ui.add_space(6.0);
                    self.sums_values(ui, files, rows.as_deref());
                    ui.add_space(6.0);
                    ui.label(self.t("Pega aquí la suma que debería tener:"));
                    if App::field(ui, expected, "suma", false, focus).changed() {
                        // SUM-03: its length says which one it is.
                        if let Some((is, _)) = sum::typed(expected, *algo) {
                            again |= is != *algo;
                            *algo = is;
                        }
                    }
                    let (text, colour) = self.sums_expected(expected, *algo, files, rows.as_deref());
                    ui.label(RichText::new(text).color(colour).strong());
                    if let Some(saved) = saved {
                        let (text, colour) = match saved {
                            Ok(name) => (fill(self.t("Guardado en «%1»"), &[name]), self.theme.fg_dim),
                            Err(e) => (format!("{}: {e}", self.t("No se pudo guardar")), self.theme.red),
                        };
                        ui.label(RichText::new(text).color(c(colour)));
                    }
                }
                About::List { list, report } => {
                    self.heading(ui, &fill(self.t("Sumas de «%1»"), &[&name_of(list)]));
                    match report {
                        None => {}
                        Some(Err(e)) => drop(ui.label(RichText::new(e.as_str()).color(c(self.theme.red)))),
                        Some(Ok(report)) => self.sums_report(ui, report),
                    }
                }
                About::Signature { signature, file, said } => {
                    self.heading(ui, &fill(self.t("Firma de «%1»"), &[&name_of(file)]));
                    ui.label(RichText::new(name_of(signature)).color(c(self.theme.fg_dim)));
                    ui.add_space(4.0);
                    let (text, good) = match said {
                        None => (String::new(), None),
                        Some(Ok(said)) => said.text(self.lang),
                        Some(Err(e)) => (e.clone(), Some(false)),
                    };
                    let colour = match good {
                        Some(true) => self.theme.green,
                        Some(false) => self.theme.red,
                        None => self.theme.yellow,
                    };
                    ui.label(RichText::new(text).color(c(colour)).strong());
                }
            }
            if let Some(p) = &progress {
                ui.add_space(4.0);
                let part = if p.bytes_total == 0 {
                    0.0
                } else {
                    p.bytes_done as f32 / p.bytes_total as f32
                };
                let size = |n| luna_core::format::size(n, self.size_iec, self.lang);
                let text = if p.bytes_total == 0 {
                    self.t("Comprobando…").to_string()
                } else {
                    format!("{} / {}", size(p.bytes_done), size(p.bytes_total))
                };
                ui.add(egui::ProgressBar::new(part).text(text));
            }
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                if let About::Values { files, rows, .. } = &win.about {
                    let good = listed(files, rows.as_deref());
                    let ready = !good.is_empty();
                    if ui.add_enabled(ready, egui::Button::new(self.t("Copiar"))).clicked() {
                        // One: the value alone, to paste it where it is asked for.
                        ui.ctx().copy_text(match good.as_slice() {
                            [(_, hex)] => hex.clone(),
                            _ => sum::to_list(&good),
                        });
                    }
                    save = ui.add_enabled(ready, egui::Button::new(self.t("Guardar en un archivo"))).clicked();
                }
                close |= ui.button(self.t("Cerrar")).clicked();
            });
        });
        if save {
            if let About::Values { files, algo, rows, saved, .. } = &mut win.about {
                let folder = files[0].parent().unwrap_or(Path::new("/"));
                let result = sum::save(folder, &listed(files, rows.as_deref()), *algo, self.lang);
                *saved = Some(result.map(|p| name_of(&p)));
                self.reload(ctx);
                self.each_other(|app| app.refresh(ctx));
            }
        }
        self.ui_tools.sums = Some(win);
        if close {
            self.sums_stop();
            self.ui_tools.sums = None;
        } else if again {
            self.sums_start(ctx);
        }
    }

    /// The name of each file and, under it, its checksum.
    fn sums_values(&self, ui: &mut egui::Ui, files: &[PathBuf], rows: Option<&[Result<String, String>]>) {
        egui::ScrollArea::vertical().id_salt("valores").max_height(300.0).show(ui, |ui| {
            for (i, file) in files.iter().enumerate() {
                ui.label(name_of(file));
                let (text, colour) = match rows.and_then(|r| r.get(i)) {
                    None => ("…".to_string(), self.theme.fg_dim),
                    Some(Ok(hex)) => (hex.clone(), self.theme.fg),
                    Some(Err(e)) => (fill(self.t("No se pudo leer: %1"), &[sum::tr_or(self.lang, e)]), self.theme.red),
                };
                // It wraps anywhere: 128 digits do not fit in a line.
                ui.add(egui::Label::new(RichText::new(text).monospace().color(c(colour))).wrap());
                ui.add_space(4.0);
            }
        });
    }

    /// SUM-03: what to say of the value typed.
    fn sums_expected(&self, expected: &str, algo: Algo, files: &[PathBuf], rows: Option<&[Result<String, String>]>) -> (String, Color32) {
        let t = &self.theme;
        if expected.trim().is_empty() {
            return (String::new(), c(t.fg_dim));
        }
        let Some((is, hex)) = sum::typed(expected, algo) else {
            return (self.t("Eso no es una suma entera.").to_string(), c(t.yellow));
        };
        let Some(rows) = rows.filter(|_| is == algo) else {
            return (self.t("Comprobando…").to_string(), c(t.fg_dim));
        };
        match rows.iter().position(|r| r.as_ref() == Ok(&hex)) {
            Some(i) => (fill(self.t("Coincide: es la de «%1»."), &[&name_of(&files[i])]), c(t.green)),
            None => (self.t("NO coincide.").to_string(), c(t.red)),
        }
    }

    fn sums_report(&self, ui: &mut egui::Ui, report: &Report) {
        let t = &self.theme;
        if let Some(other) = &report.other_name {
            let text = fill(self.t("La lista llama a este archivo «%1»."), &[other]);
            ui.label(RichText::new(text).color(c(t.yellow)));
        }
        egui::ScrollArea::vertical().id_salt("lista").max_height(380.0).show(ui, |ui| {
            for row in &report.rows {
                let colour = match row.verdict {
                    Verdict::Good => t.green,
                    Verdict::Bad(_) => t.red,
                    _ => t.yellow,
                };
                ui.horizontal_wrapped(|ui| {
                    ui.label(&row.name);
                    ui.label(RichText::new(row.algo.name()).color(c(t.fg_dim)));
                    ui.label(RichText::new(row.verdict.text(self.lang)).color(c(colour)).strong());
                });
                if let Verdict::Bad(is) = &row.verdict {
                    for (what, hex) in [("Debería ser:", &row.said), ("Es:", is)] {
                        let text = RichText::new(format!("{} {hex}", self.t(what))).monospace().color(c(t.fg_dim));
                        ui.add(egui::Label::new(text).wrap());
                    }
                }
            }
        });
        ui.add_space(4.0);
        let (text, good) = report.summary(self.lang);
        ui.label(RichText::new(text).color(c(if good { t.green } else { t.red })).strong());
    }
}

/// The files that have a value, as a list has them.
fn listed(files: &[PathBuf], rows: Option<&[Result<String, String>]>) -> Vec<(String, String)> {
    let rows = rows.unwrap_or_default().iter();
    files.iter().zip(rows).filter_map(|(f, r)| Some((name_of(f), r.clone().ok()?))).collect()
}

#[cfg(test)]
#[path = "ui_tools_sums_tests.rs"]
mod tests;
