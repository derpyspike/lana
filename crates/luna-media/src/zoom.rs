//! PRV-62 to 66: looking closer at a picture in the preview. Zoom, the
//! place it is moved to and the quarter turns of the view; nothing here
//! changes the file.
//!
//! All sizes are in pixels of the screen. A scale is how many of them one
//! pixel of the picture takes: 1 is «100 %».

use crate::i18n::tr;
use luna_core::i18n::Lang;

/// PRV-63: the keys of a picture, over the line of help.
pub fn hint(lang: Lang) -> &'static str {
    tr(lang, "Rueda o +/− zoom  ·  doble clic 100 %  ·  0 ajustar  ·  R girar")
}

/// PRV-63: the largest scale, 1600 %.
pub const MAX_SCALE: f32 = 16.0;
/// PRV-63: one step of the keys or of a notch of the wheel.
pub const STEP: f32 = 1.25;

/// PRV-62: how the picture is looked at.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct View {
    /// `None`: fitted to the room, following it as the window changes.
    pub scale: Option<f32>,
    /// Where the middle of the picture is, from the middle of the room.
    pub pan: (f32, f32),
    /// PRV-65: quarter turns to the right, 0 to 3.
    pub turns: u8,
}

/// The size of the picture as it is seen: on its side for an EXIF
/// orientation of 5 to 8, and again for each odd quarter turn.
pub fn turned(size: (u32, u32), turns: u8) -> (f32, f32) {
    let (w, h) = (size.0 as f32, size.1 as f32);
    if turns % 2 == 1 {
        (h, w)
    } else {
        (w, h)
    }
}

/// PRV-10: the scale that fits the picture in the room, never above 1.
pub fn fit_scale(size: (f32, f32), room: (f32, f32)) -> f32 {
    if size.0 <= 0.0 || size.1 <= 0.0 {
        return 1.0;
    }
    (room.0 / size.0).min(room.1 / size.1).clamp(f32::MIN_POSITIVE, 1.0)
}

impl View {
    /// The scale in force.
    pub fn scale(&self, fit: f32) -> f32 {
        self.scale.unwrap_or(fit)
    }

    /// PRV-63: to `to`, keeping the point at `at` (from the middle of the
    /// room) where it is. At or below the fit the view is fitted again.
    pub fn zoom_to(&mut self, to: f32, at: (f32, f32), fit: f32) {
        let from = self.scale(fit);
        let to = to.clamp(fit.min(1.0), MAX_SCALE.max(fit));
        if to <= fit * 1.0001 {
            *self = View {
                turns: self.turns,
                ..View::default()
            };
            return;
        }
        let k = to / from;
        self.pan = (at.0 - (at.0 - self.pan.0) * k, at.1 - (at.1 - self.pan.1) * k);
        self.scale = Some(to);
    }

    /// PRV-63: `factor` times larger (below 1, smaller).
    pub fn zoom_by(&mut self, factor: f32, at: (f32, f32), fit: f32) {
        let to = self.scale(fit) * factor;
        self.zoom_to(to, at, fit);
    }

    /// PRV-64: never more of the room empty than needed: a side smaller
    /// than the room stays in the middle; a larger one never shows a gap.
    pub fn clamp(&mut self, size: (f32, f32), room: (f32, f32), fit: f32) {
        let s = self.scale(fit);
        let axis = |pan: f32, drawn: f32, room: f32| {
            let slack = ((drawn - room) / 2.0).max(0.0);
            pan.clamp(-slack, slack)
        };
        self.pan = (axis(self.pan.0, size.0 * s, room.0), axis(self.pan.1, size.1 * s, room.1));
    }

    /// PRV-65: a quarter turn of the view, to the right or the left. The
    /// place it was moved to is forgotten; the scale is kept.
    pub fn turn(&mut self, right: bool) {
        self.turns = (self.turns + if right { 1 } else { 3 }) % 4;
        self.pan = (0.0, 0.0);
    }

    /// PRV-63: a double click: from the fit to 100 % at the pointer, and
    /// back again.
    pub fn toggle(&mut self, at: (f32, f32), fit: f32) {
        if self.scale.is_some() || fit >= 1.0 {
            *self = View {
                turns: self.turns,
                ..View::default()
            };
        } else {
            self.zoom_to(1.0, at, fit);
        }
    }

    /// PRV-66: «150 %», or nothing while fitted.
    pub fn badge(&self) -> Option<String> {
        self.scale.map(|s| format!("{:.0} %", s * 100.0))
    }
}

/// PRV-66: whether the picture decoded is too small for the scale: the
/// whole file is then decoded, up to `cap` a side.
pub fn needs_full(texture: (u32, u32), size: (u32, u32), scale: f32, cap: u32) -> bool {
    // By the longer sides: the decoded picture is already turned as its
    // EXIF says, the size of the file is not.
    let (have, whole) = (texture.0.max(texture.1), size.0.max(size.1));
    let wanted = (whole as f32 * scale).min(cap as f32);
    have < whole && have < cap && wanted > have as f32 * 1.05
}

#[cfg(test)]
mod tests {
    use super::*;

    fn near(a: (f32, f32), b: (f32, f32)) -> bool {
        (a.0 - b.0).abs() < 0.01 && (a.1 - b.1).abs() < 0.01
    }

    #[test]
    fn prv_62_the_fit_never_enlarges() {
        assert_eq!(fit_scale((4000.0, 3000.0), (1000.0, 1000.0)), 0.25);
        assert_eq!(fit_scale((100.0, 50.0), (1000.0, 1000.0)), 1.0);
        assert_eq!(turned((4000, 3000), 1), (3000.0, 4000.0));
        assert_eq!(turned((4000, 3000), 2), (4000.0, 3000.0));
    }

    #[test]
    fn prv_63_zoom_keeps_the_point_under_the_pointer() {
        let mut v = View::default();
        // Fitted at 0.25; to 100 % at a point 100 px right of the middle.
        v.zoom_to(1.0, (100.0, 0.0), 0.25);
        assert_eq!(v.scale, Some(1.0));
        // The picture's point under the pointer was 400 px of the file
        // right of its middle; at 100 % it is 400 px right, so the middle
        // moves 300 px left.
        assert!(near(v.pan, (-300.0, 0.0)), "{:?}", v.pan);
        // Back down to the fit: fitted again, in the middle.
        v.zoom_by(0.1, (0.0, 0.0), 0.25);
        assert_eq!(v, View::default());
        // Never past 1600 %.
        v.zoom_to(99.0, (0.0, 0.0), 0.25);
        assert_eq!(v.scale, Some(MAX_SCALE));
        assert_eq!(v.badge().as_deref(), Some("1600 %"));
    }

    #[test]
    fn prv_63_double_click_goes_to_100_and_back() {
        let mut v = View { turns: 1, ..View::default() };
        v.toggle((0.0, 0.0), 0.5);
        assert_eq!(v.scale, Some(1.0));
        v.toggle((0.0, 0.0), 0.5);
        assert_eq!(v, View { turns: 1, ..View::default() });
        // A picture already at 100 % when fitted has nothing to toggle.
        v.toggle((0.0, 0.0), 1.0);
        assert_eq!(v.scale, None);
    }

    #[test]
    fn prv_64_moving_stops_at_the_edges() {
        let mut v = View {
            scale: Some(1.0),
            pan: (5000.0, 5000.0),
            turns: 0,
        };
        // 2000 × 500 at 100 % in a room of 1000 × 800: 500 px of slack
        // sideways, none up and down.
        v.clamp((2000.0, 500.0), (1000.0, 800.0), 0.5);
        assert_eq!(v.pan, (500.0, 0.0));
        v.pan = (-5000.0, 0.0);
        v.clamp((2000.0, 500.0), (1000.0, 800.0), 0.5);
        assert_eq!(v.pan, (-500.0, 0.0));
    }

    #[test]
    fn prv_63_the_help_in_both_languages() {
        assert!(hint(Lang::Es).starts_with("Rueda"));
        assert!(hint(Lang::En).starts_with("Wheel"));
    }

    #[test]
    fn prv_65_turns_go_round() {
        let mut v = View {
            scale: Some(2.0),
            pan: (10.0, 10.0),
            turns: 0,
        };
        v.turn(true);
        assert_eq!((v.turns, v.pan, v.scale), (1, (0.0, 0.0), Some(2.0)));
        v.turn(false);
        v.turn(false);
        assert_eq!(v.turns, 3);
    }

    #[test]
    fn prv_66_the_whole_file_only_when_it_is_needed() {
        // A 6000 px photo decoded at 1500 px: fitted, enough; at 50 % no.
        assert!(!needs_full((1500, 1000), (6000, 4000), 0.25, 8192));
        assert!(needs_full((1500, 1000), (6000, 4000), 0.5, 8192));
        // Already whole, or as large as a texture can be: never again.
        assert!(!needs_full((6000, 4000), (6000, 4000), 4.0, 8192));
        assert!(!needs_full((8192, 5461), (12000, 8000), 4.0, 8192));
    }
}
