use std::collections::HashSet;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use hmac::{Hmac, Mac};
use sha2::Sha256;
use zeroize::Zeroizing;

use crate::crypto::load_keys;
use crate::protected_wav::{check_target, safe_name};
use crate::wav::invalid;

pub fn validate(paths: &[PathBuf]) -> io::Result<()> {
    load_keys(paths).map(drop)
}

pub fn validate_destination(path: &Path) -> io::Result<()> {
    check_name(path)?;
    check_target(path)
}

pub fn generate(paths: &[PathBuf], extra_entropy: &[u8]) -> io::Result<()> {
    if paths.is_empty() || paths.len() > u16::MAX as usize {
        return Err(invalid(
            "Selecciona entre 1 y 65535 archivos llave.",
            "Select between 1 and 65,535 key files.",
        ));
    }
    let mut targets = HashSet::new();
    for path in paths {
        validate_destination(path)?;
        if !targets.insert(path) {
            return Err(invalid(
                "La lista contiene destinos duplicados.",
                "The list contains duplicate destinations.",
            ));
        }
    }
    let mut staged = Vec::with_capacity(paths.len());
    for path in paths {
        let folder = path
            .parent()
            .filter(|path| !path.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        let mut file = tempfile::NamedTempFile::new_in(folder)?;
        let mut secret = Zeroizing::new([0; 32]);
        getrandom::fill(&mut *secret).map_err(|error| io::Error::other(error.to_string()))?;
        if !extra_entropy.is_empty() {
            let mut hmac = Hmac::<Sha256>::new_from_slice(&*secret).expect("clave HMAC válida");
            hmac.update(b"HideWave key file v1\0");
            hmac.update(extra_entropy);
            secret.copy_from_slice(&hmac.finalize().into_bytes());
        }
        file.write_all(&*secret)?;
        file.as_file().sync_all()?;
        staged.push(file.into_temp_path());
    }
    for (index, file) in staged.into_iter().enumerate() {
        if let Err(error) = file.persist_noclobber(&paths[index]) {
            for path in &paths[..index] {
                let _ = fs::remove_file(path);
            }
            return Err(error.error);
        }
    }
    Ok(())
}

fn check_name(path: &Path) -> io::Result<()> {
    let name = path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or_default();
    let lower = name.to_lowercase();
    let ext = lower.rsplit_once('.').map_or("", |(_, ext)| ext);
    let blocked_name = matches!(
        lower.as_str(),
        "boot.ini"
            | "bootmgr"
            | "desktop.ini"
            | "ntuser.dat"
            | "ntldr"
            | "passwd"
            | "shadow"
            | "gshadow"
            | "sudoers"
            | "fstab"
            | "ld.so.preload"
            | "authorized_keys"
            | "known_hosts"
    );
    let blocked_ext = matches!(
        ext,
        "dll"
            | "ddl"
            | "sys"
            | "drv"
            | "ocx"
            | "cpl"
            | "efi"
            | "exe"
            | "com"
            | "scr"
            | "msi"
            | "bat"
            | "cmd"
            | "ps1"
            | "so"
            | "ko"
            | "dylib"
            | "kext"
            | "sh"
            | "run"
            | "appimage"
    );
    let mut parts = lower.rsplit('.').peekable();
    while parts
        .peek()
        .is_some_and(|part| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit()))
    {
        parts.next();
    }
    let library = parts.next() == Some("so")
        || [".ko.gz", ".ko.xz", ".ko.zst"]
            .iter()
            .any(|ext| lower.ends_with(ext));
    if !safe_name(name) || blocked_name || blocked_ext || library {
        return Err(invalid(
            format!("El nombre o la extensión están reservados: {name:?}."),
            format!("The name or extension is reserved: {name:?}."),
        ));
    }
    Ok(())
}
