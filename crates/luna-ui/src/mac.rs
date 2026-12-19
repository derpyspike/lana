//! macOS: the window's three buttons in the middle of Luna's header.
//!
//! The window has no title bar of its own (see `run`), and the system puts
//! its buttons where a 28 px title bar would have them, above the middle of
//! the header. An empty unified toolbar makes that bar 52 px tall, with the
//! buttons in its middle, as Finder has them; the header is as tall there
//! (`MAC_TITLE_BAR` in `app`), so the two middles meet.

use objc2::MainThreadMarker;
use objc2_app_kit::{NSApplication, NSTitlebarSeparatorStyle, NSToolbar, NSWindowToolbarStyle};

/// Gives every window of the program that has none the empty toolbar.
/// Only from the main thread (where eframe makes the app); elsewhere it
/// does nothing.
pub fn center_window_buttons() {
    let Some(mtm) = MainThreadMarker::new() else { return };
    for window in NSApplication::sharedApplication(mtm).windows() {
        if window.toolbar().is_none() {
            window.setToolbar(Some(&NSToolbar::new(mtm)));
        }
        window.setToolbarStyle(NSWindowToolbarStyle::Unified);
        window.setTitlebarSeparatorStyle(NSTitlebarSeparatorStyle::None);
    }
}
