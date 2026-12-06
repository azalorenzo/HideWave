use std::io;
use std::path::{Path, PathBuf};

use hidewave::messages::Language;
use hidewave::protected_wav::Entry;
use zeroize::Zeroizing;

pub fn supports(name: &str) -> bool {
    cfg!(windows)
        && Path::new(name)
            .extension()
            .and_then(|extension| extension.to_str())
            .is_some_and(|extension| {
                ["png", "jpg", "jpeg", "webp"]
                    .iter()
                    .any(|kind| extension.eq_ignore_ascii_case(kind))
            })
}

#[cfg(windows)]
mod windows;

pub fn list(
    source: &Path,
    keys: &[PathBuf],
    protected_hidewave: bool,
    password: Zeroizing<String>,
) -> io::Result<Vec<Entry>> {
    #[cfg(windows)]
    if protected_hidewave {
        return windows::list(source, keys, password);
    }
    let _ = protected_hidewave;
    hidewave::protected_wav::list(source, keys, || Ok(password))
}

pub fn show(
    source: &Path,
    keys: &[PathBuf],
    entry: &Entry,
    password: Zeroizing<String>,
    lang: Language,
) -> io::Result<()> {
    #[cfg(windows)]
    {
        windows::show(source, keys, entry, password, lang)
    }
    #[cfg(not(windows))]
    {
        let _ = (source, keys, entry, password);
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            lang.text(
                "El visor privado está disponible en Windows.",
                "The private viewer is available on Windows.",
            ),
        ))
    }
}
