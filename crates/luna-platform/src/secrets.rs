//! Secrets in the system's keyring (org.freedesktop.secrets: GNOME Keyring,
//! KWallet, KeePassXC…). Each is Lana's own, told apart by `what` it is
//! for. Calls wait, even for the user to unlock the keyring: from a thread.
//!
//! Where there is no such service yet (Windows, macOS) every call fails
//! with [`NONE`], and nothing is ever written anywhere else instead.

pub const NONE: &str = "No hay un llavero del sistema donde guardarlo.";

pub fn get(what: &str) -> Result<Option<String>, String> {
    imp::get(what)
}

pub fn set(what: &str, label: &str, secret: &str) -> Result<(), String> {
    imp::set(what, label, secret)
}

pub fn remove(what: &str) -> Result<(), String> {
    imp::remove(what)
}

#[cfg(all(target_os = "linux", feature = "notify"))]
mod imp {
    use std::collections::HashMap;
    use zbus::blocking::{Connection, Proxy};
    use zbus::zvariant::{ObjectPath, OwnedObjectPath, OwnedValue, Value};

    const BUS: &str = "org.freedesktop.secrets";
    const SERVICE: &str = "org.freedesktop.Secret.Service";
    const ITEM: &str = "org.freedesktop.Secret.Item";
    const COLLECTION: &str = "org.freedesktop.Secret.Collection";

    /// session, parameters, value, content type.
    type Secret = (OwnedObjectPath, Vec<u8>, Vec<u8>, String);

    struct Keyring {
        bus: Connection,
        session: OwnedObjectPath,
    }

    fn told(e: zbus::Error) -> String {
        match e {
            zbus::Error::MethodError(name, _, _) if name.ends_with(".ServiceUnknown") => super::NONE.to_string(),
            e => e.to_string(),
        }
    }

    fn attributes(what: &str) -> HashMap<&str, &str> {
        HashMap::from([("application", "lana"), ("what", what)])
    }

    impl Keyring {
        fn open() -> Result<Keyring, String> {
            let bus = Connection::session().map_err(|_| super::NONE.to_string())?;
            // «plain»: it goes over the user's own bus, as notify's do.
            let (_, session): (OwnedValue, OwnedObjectPath) = call(&bus, "/org/freedesktop/secrets", SERVICE, "OpenSession", &("plain", Value::from("")))?;
            Ok(Keyring { bus, session })
        }

        fn service<R>(&self, method: &str, args: &(impl serde::Serialize + zbus::zvariant::DynamicType)) -> Result<R, String>
        where
            R: for<'d> zbus::zvariant::DynamicDeserialize<'d>,
        {
            call(&self.bus, "/org/freedesktop/secrets", SERVICE, method, args)
        }

        /// Waits for the question on screen; an error if it is dismissed.
        fn prompt(&self, prompt: &ObjectPath) -> Result<(), String> {
            if prompt.as_str() == "/" {
                return Ok(());
            }
            let proxy = Proxy::new(&self.bus, BUS, prompt.to_owned(), "org.freedesktop.Secret.Prompt").map_err(told)?;
            let mut signals = proxy.receive_signal("Completed").map_err(told)?;
            proxy.call_method("Prompt", &("",)).map_err(told)?;
            let done = signals.next().ok_or(super::NONE)?;
            let (dismissed, _): (bool, OwnedValue) = done.body().deserialize().map_err(told)?;
            if dismissed {
                return Err("El llavero sigue cerrado.".to_string());
            }
            Ok(())
        }

        fn unlock(&self, paths: &[OwnedObjectPath]) -> Result<(), String> {
            let (_, prompt): (Vec<OwnedObjectPath>, OwnedObjectPath) = self.service("Unlock", &(paths,))?;
            self.prompt(&prompt)
        }

        /// The items for `what`, unlocked.
        fn find(&self, what: &str) -> Result<Vec<OwnedObjectPath>, String> {
            let (mut open, locked): (Vec<OwnedObjectPath>, Vec<OwnedObjectPath>) = self.service("SearchItems", &(attributes(what),))?;
            if !locked.is_empty() {
                self.unlock(&locked)?;
                open.extend(locked);
            }
            Ok(open)
        }
    }

    fn call<R>(bus: &Connection, path: &str, interface: &str, method: &str, args: &(impl serde::Serialize + zbus::zvariant::DynamicType)) -> Result<R, String>
    where
        R: for<'d> zbus::zvariant::DynamicDeserialize<'d>,
    {
        let reply = bus.call_method(Some(BUS), path, Some(interface), method, args).map_err(told)?;
        reply.body().deserialize().map_err(told)
    }

    pub fn get(what: &str) -> Result<Option<String>, String> {
        let k = Keyring::open()?;
        let Some(item) = k.find(what)?.into_iter().next() else { return Ok(None) };
        let (secret,): (Secret,) = call(&k.bus, item.as_str(), ITEM, "GetSecret", &(&k.session,))?;
        Ok(String::from_utf8(secret.2).ok())
    }

    pub fn set(what: &str, label: &str, secret: &str) -> Result<(), String> {
        let k = Keyring::open()?;
        let collection: (OwnedObjectPath,) = k.service("ReadAlias", &("default",))?;
        if collection.0.as_str() == "/" {
            return Err(super::NONE.to_string());
        }
        k.unlock(std::slice::from_ref(&collection.0))?;
        let properties = HashMap::from([
            ("org.freedesktop.Secret.Item.Label", Value::from(label)),
            ("org.freedesktop.Secret.Item.Attributes", Value::from(attributes(what))),
        ]);
        let secret = (&k.session, Vec::<u8>::new(), secret.as_bytes(), "text/plain");
        let (_, prompt): (OwnedObjectPath, OwnedObjectPath) = call(&k.bus, collection.0.as_str(), COLLECTION, "CreateItem", &(properties, secret, true))?;
        k.prompt(&prompt)
    }

    pub fn remove(what: &str) -> Result<(), String> {
        let k = Keyring::open()?;
        for item in k.find(what)? {
            let (prompt,): (OwnedObjectPath,) = call(&k.bus, item.as_str(), ITEM, "Delete", &())?;
            k.prompt(&prompt)?;
        }
        Ok(())
    }
}

#[cfg(not(all(target_os = "linux", feature = "notify")))]
mod imp {
    pub fn get(_: &str) -> Result<Option<String>, String> {
        Err(super::NONE.to_string())
    }
    pub fn set(_: &str, _: &str, _: &str) -> Result<(), String> {
        Err(super::NONE.to_string())
    }
    pub fn remove(_: &str) -> Result<(), String> {
        Err(super::NONE.to_string())
    }
}

#[cfg(all(test, target_os = "linux", feature = "notify"))]
mod tests {
    /// Writes in the keyring of the bus it runs on: only with
    /// `LANA_SECRETS_TEST=1`, set where that bus is one of its own.
    #[test]
    #[ignore = "writes in the keyring; LANA_SECRETS_TEST=1 on a bus of its own"]
    fn secrets_for_real() {
        if std::env::var_os("LANA_SECRETS_TEST").is_none() {
            return;
        }
        let what = "prueba de lana";
        assert_eq!(super::get(what), Ok(None));
        super::set(what, "Prueba", "uno ñ").unwrap();
        super::set(what, "Prueba", "dos").unwrap(); // in its place, not beside it
        assert_eq!(super::get(what), Ok(Some("dos".to_string())));
        assert_eq!(super::get("otra cosa"), Ok(None));
        super::remove(what).unwrap();
        assert_eq!(super::get(what), Ok(None));
    }
}
