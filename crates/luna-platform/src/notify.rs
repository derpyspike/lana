//! The desktop's notifications (org.freedesktop.Notifications on the
//! session bus): for what happens while Lana's window may be out of sight,
//! as a file that came by Taildrop. Where there is no such service, or
//! Lana is built without it, nothing is shown and `send` says so.

/// Shows `summary` and `body` (plain text) as Lana's. Waits for the
/// answer: call it from a thread that may wait.
pub fn send(summary: &str, body: &str) -> bool {
    imp::send(summary, body)
}

#[cfg(all(target_os = "linux", feature = "notify"))]
mod imp {
    use std::collections::HashMap;
    use zbus::zvariant::Value;

    /// Whether what shows them reads markup; taken for so when it does not say.
    fn markup(bus: &zbus::blocking::Connection) -> bool {
        const NAME: &str = "org.freedesktop.Notifications";
        bus.call_method(Some(NAME), "/org/freedesktop/Notifications", Some(NAME), "GetCapabilities", &())
            .ok()
            .and_then(|m| m.body().deserialize::<Vec<String>>().ok())
            .is_none_or(|all| all.iter().any(|c| c == "body-markup"))
    }

    pub fn send(summary: &str, body: &str) -> bool {
        let Ok(bus) = zbus::blocking::Connection::session() else { return false };
        // Where the body may have markup, a stranger's name could be a link.
        let body = if body.contains(['<', '>', '&']) && markup(&bus) {
            body.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
        } else {
            body.to_string()
        };
        let hints: HashMap<&str, Value> = HashMap::new();
        let actions: Vec<&str> = Vec::new();
        // app name, replaces id, icon, summary, body.as_str(), actions, hints,
        // expire timeout (-1: the server's own).
        let args = ("Lana", 0u32, "folder-download", summary, body, actions, hints, -1i32);
        bus.call_method(
            Some("org.freedesktop.Notifications"),
            "/org/freedesktop/Notifications",
            Some("org.freedesktop.Notifications"),
            "Notify",
            &args,
        )
        .is_ok()
    }
}

#[cfg(not(all(target_os = "linux", feature = "notify")))]
mod imp {
    pub fn send(_summary: &str, _body: &str) -> bool {
        false
    }
}

#[cfg(all(test, target_os = "linux", feature = "notify"))]
mod tests {
    /// Shows one on the real desktop: only with `LANA_NOTIFY_TEST=1`.
    #[test]
    #[ignore = "shows a notification on the desktop; LANA_NOTIFY_TEST=1 and --ignored"]
    fn notify_for_real() {
        if std::env::var_os("LANA_NOTIFY_TEST").is_none() {
            return;
        }
        assert!(super::send("Lana test", "«IMG_6426.jpeg» is in Downloads/Taildrop."));
    }
}
