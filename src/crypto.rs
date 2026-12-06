use std::fs::File;
use std::io::{self, Read};
use std::path::PathBuf;

use aes_gcm::Aes256Gcm;
use aes_gcm::aead::{Aead, AeadInPlace, KeyInit, Payload};
use argon2::{Algorithm, Argon2, AssociatedData, ParamsBuilder, Version};
use chacha20poly1305::ChaCha20Poly1305;
use sha2::{Digest, Sha256};
use zeroize::Zeroizing;

use crate::archive::{Cipher, Header};
use crate::{messages::Message, wav::invalid};

const KEY_BYTES: usize = 32;

pub(crate) fn load_keys(paths: &[PathBuf]) -> io::Result<Zeroizing<Vec<[u8; KEY_BYTES]>>> {
    if paths.len() > u16::MAX as usize {
        return Err(invalid(
            "Se admiten hasta 65535 archivos llave.",
            "Up to 65,535 key files are supported.",
        ));
    }
    let mut keys = Zeroizing::new(Vec::with_capacity(paths.len()));
    for path in paths {
        let mut source = File::open(path)?;
        let info = source.metadata()?;
        if !info.is_file() || info.len() != KEY_BYTES as u64 {
            return Err(invalid(
                format!(
                    "El archivo llave debe contener {KEY_BYTES} bytes: {}.",
                    path.display()
                ),
                format!(
                    "The key file must contain {KEY_BYTES} bytes: {}.",
                    path.display()
                ),
            ));
        }
        let mut key = Zeroizing::new([0; KEY_BYTES]);
        source.read_exact(&mut *key)?;
        if source.read(&mut [0])? != 0 {
            return Err(invalid(
                "Un archivo llave cambió durante la lectura.",
                "A key file changed while it was being read.",
            ));
        }
        keys.push(*key);
    }
    keys.sort_unstable();
    if keys.windows(2).any(|pair| pair[0] == pair[1]) {
        return Err(invalid(
            "Se proporcionó la misma llave más de una vez.",
            "The same key file was supplied more than once.",
        ));
    }
    Ok(keys)
}

pub(crate) enum AeadCipher {
    Aes(Box<Aes256Gcm>),
    ChaCha(ChaCha20Poly1305),
}

// Fixed domain prefix for the JAN archive formats. Its bytes are part of the
// key derivation and must match those used by previously encrypted archives.
const ARCHIVE_KDF_PREFIX: &[u8] = &[0x4a, 0x61, 0x6e, 0x69, 0x20];

impl AeadCipher {
    pub fn derive(password: &str, keys: &[[u8; KEY_BYTES]], header: &Header) -> io::Result<Self> {
        let cipher = header.details.cipher.ok_or_else(|| {
            invalid(
                "Falta el cifrado de HideWave.",
                "The HideWave cipher is missing.",
            )
        })?;
        let associated_data: &[u8] = match (header.details.format, cipher) {
            ("JAN3", _) => b"JAN3 ChaCha20-Poly1305\0",
            ("JAN4", Cipher::Aes) => b"JAN4 aes-gcm\0",
            ("JAN4", Cipher::ChaCha) => b"JAN4 chacha20-poly1305\0",
            _ => b"",
        };
        let mut builder = ParamsBuilder::new();
        builder.m_cost(65536).t_cost(3).p_cost(4).output_len(32);
        let derivation_error = |_| {
            invalid(
                "No se pudo derivar la clave Argon2id.",
                "Could not derive the Argon2id key.",
            )
        };
        let mut domain = Vec::new();
        if !associated_data.is_empty() {
            domain.extend_from_slice(ARCHIVE_KDF_PREFIX);
            domain.extend_from_slice(associated_data);
        }
        let data = AssociatedData::new(&domain).map_err(derivation_error)?;
        let params = builder.data(data).build().map_err(derivation_error)?;
        let mut secret = Zeroizing::new([0; 32]);
        let derive = if keys.is_empty() {
            Argon2::new(Algorithm::Argon2id, Version::V0x13, params)
        } else {
            let mut digest = Sha256::new();
            digest.update(ARCHIVE_KDF_PREFIX);
            digest.update(b"JAN2 key files\0");
            for key in keys {
                digest.update(key);
            }
            secret.copy_from_slice(&digest.finalize());
            Argon2::new_with_secret(&*secret, Algorithm::Argon2id, Version::V0x13, params)
                .map_err(derivation_error)?
        };
        let mut key = Zeroizing::new([0; 32]);
        derive
            .hash_password_into(password.as_bytes(), &header.bytes[4..20], &mut *key)
            .map_err(derivation_error)?;
        Ok(match cipher {
            Cipher::Aes => Self::Aes(Box::new(Aes256Gcm::new((&*key).into()))),
            Cipher::ChaCha => Self::ChaCha(ChaCha20Poly1305::new((&*key).into())),
        })
    }

    pub fn seal(&self, header: &Header, index: u32, data: &[u8]) -> io::Result<Vec<u8>> {
        let nonce = nonce(header, index);
        let payload = Payload {
            msg: data,
            aad: &header.bytes,
        };
        match self {
            Self::Aes(cipher) => cipher.encrypt((&nonce).into(), payload),
            Self::ChaCha(cipher) => cipher.encrypt((&nonce).into(), payload),
        }
        .map_err(|_| {
            invalid(
                "No se pudo cifrar un bloque de HideWave.",
                "Could not encrypt a HideWave block.",
            )
        })
    }

    pub fn open(&self, header: &Header, index: u32, data: &mut [u8]) -> io::Result<()> {
        let nonce = nonce(header, index);
        let (plain, tag) = data.split_at_mut(data.len() - 16);
        let tag: &[u8; 16] = (&*tag).try_into().expect("etiqueta de 16 bytes");
        match self {
            Self::Aes(cipher) => {
                cipher.decrypt_in_place_detached((&nonce).into(), &header.bytes, plain, tag.into())
            }
            Self::ChaCha(cipher) => {
                cipher.decrypt_in_place_detached((&nonce).into(), &header.bytes, plain, tag.into())
            }
        }
        .map_err(|_| {
            if header.details.key_count > 0 {
                Message::authentication_error(
                    "Contraseña o archivos llave incorrectos o datos de HideWave alterados.",
                    "Incorrect password or key files, or altered HideWave data.",
                )
            } else {
                Message::authentication_error(
                    "Contraseña incorrecta o datos de HideWave alterados.",
                    "Incorrect password or altered HideWave data.",
                )
            }
        })
    }
}

fn nonce(header: &Header, index: u32) -> [u8; 12] {
    let mut nonce = [0; 12];
    nonce[..8].copy_from_slice(&header.bytes[20..28]);
    nonce[8..].copy_from_slice(&index.to_be_bytes());
    nonce
}
