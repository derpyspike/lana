//! English for the texts of `luna-ui/src/ui_share.rs` (see `i18n.rs`).

pub(crate) const EN: &[(&str, &str)] = &[
    ("Compartir esta carpeta…", "Share This Folder…"),
    ("Compartir «%1»", "Share “%1”"),
    ("Compartiendo «%1»", "Sharing “%1”"),
    ("Compartir", "Share"),
    ("… y %1 más", "… and %1 more"),
    ("es", "en"),
    ("Solo lectura · compartida con Lana", "Read-only · shared with Lana"),
    ("No se pudo compartir:", "It could not be shared:"),
    (
        "Quien tenga este enlace puede ver y descargar lo que hay en la carpeta.",
        "Anyone with this link can see and download what is in the folder.",
    ),
    ("Nadie ha descargado nada todavía.", "Nobody has downloaded anything yet."),
    ("Descargas: %1. La última, «%2», desde %3.", "Downloads: %1. The last one, “%2”, from %3."),
    (
        "Una página web de solo lectura, con un enlace secreto. No salen los archivos ocultos ni los enlaces simbólicos. Deja de compartirse al cerrar Lana.",
        "A read-only web page, with a secret link. Hidden files and symbolic links are left out. It stops being shared when Lana closes.",
    ),
    ("«%1» dejará de compartirse.", "“%1” will stop being shared."),
    ("No hay ninguna red.", "There is no network."),
    ("Red local", "Local network"),
    (
        "Cifrado por Tailscale; solo para los dispositivos de tu red.",
        "Encrypted by Tailscale; only for the devices of your tailnet.",
    ),
    (
        "Sin cifrar: en esa red, alguien podría leer el enlace y lo que se descargue.",
        "Not encrypted: on that network, someone could read the link and what is downloaded.",
    ),
    (
        "Si hay un cortafuegos, tiene que dejar pasar el puerto TCP %1.",
        "If there is a firewall, it has to let TCP port %1 through.",
    ),
    ("Copiar el enlace", "Copy the Link"),
    ("Copiado", "Copied"),
    ("Dejar de compartir", "Stop Sharing"),
    ("La carpeta ya no se comparte.", "The folder is no longer shared."),
];
