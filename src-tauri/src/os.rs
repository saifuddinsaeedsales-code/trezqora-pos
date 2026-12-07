//! Opening the WhatsApp chat link and revealing the PO PDF (Blueprint 4 TP01) with the Windows shell, without a
//! new crate. Arguments go straight to `explorer.exe` (no command shell), and only a `https://wa.me/` link made of
//! URL-safe characters is ever opened.

pub fn open_whatsapp(url: &str) -> Result<(), String> {
    let safe = url.starts_with("https://wa.me/") && url.bytes().all(|b| b.is_ascii_alphanumeric() || b"-._~%/:?=&".contains(&b));
    if !safe {
        return Err("refusing to open an unexpected link".into());
    }
    launch(&[url])
}

pub fn reveal_file(path: &str) -> Result<(), String> {
    if !std::path::Path::new(path).is_file() {
        return Err("the PDF file is missing".into());
    }
    launch(&[&format!("/select,{path}")])
}

#[cfg(windows)]
fn launch(args: &[&str]) -> Result<(), String> {
    std::process::Command::new("explorer.exe")
        .args(args)
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("could not open: {e}"))
}

#[cfg(not(windows))]
fn launch(_args: &[&str]) -> Result<(), String> {
    Err("opening links is only supported on Windows".into())
}
