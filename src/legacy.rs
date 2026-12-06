use std::collections::HashSet;
use std::fs::File;
use std::io::{self, Write};
use std::path::PathBuf;

use aes::Aes256;
use aes::cipher::{BlockDecrypt, BlockEncrypt, KeyInit};
use sha1::Sha1;
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;
use zeroize::{Zeroize, Zeroizing};

use crate::archive;
use crate::audio::Carrier;
use crate::protected_wav::{Entry, check_name};
use crate::{
    messages::Message,
    wav::{invalid, read_hidden, read_packed},
};

const HEADER_SAMPLES_PER_BYTE: usize = 2;
const BLOCK: usize = 16;

pub(crate) struct Legacy {
    audio: Carrier,
    cipher: Option<Aes256>,
    samples_per_byte: usize,
    start: u64,
    payloads: Vec<u64>,
}

impl Legacy {
    pub fn open(
        mut audio: Carrier,
        keys: &[PathBuf],
        password: impl FnOnce() -> io::Result<Zeroizing<String>>,
    ) -> io::Result<Self> {
        let details = archive::inspect(&mut audio.file, &audio.layout)?
            .filter(|details| details.format == "DSC2")
            .ok_or_else(|| {
                invalid(
                    "No se encontró un archivo HideWave o DeepSound DSC2.",
                    "No HideWave or DeepSound DSC2 archive was found.",
                )
            })?;
        if !keys.is_empty() {
            return Err(invalid(
                "Los archivos llave se usan con audios HideWave.",
                "Key files are used with HideWave audio.",
            ));
        }
        let mut start = 6 * HEADER_SAMPLES_PER_BYTE as u64;
        let cipher = if details.encrypted {
            let expected = read_hidden::<20>(
                &mut audio.file,
                &audio.layout,
                start,
                HEADER_SAMPLES_PER_BYTE,
            )?;
            start += 20 * HEADER_SAMPLES_PER_BYTE as u64;
            Some(legacy_cipher(&password()?, &expected)?)
        } else {
            None
        };
        Ok(Self {
            audio,
            cipher,
            samples_per_byte: details.quality.samples_per_byte(),
            start,
            payloads: Vec::new(),
        })
    }

    fn read(&mut self, offset: u64, count: usize) -> io::Result<Zeroizing<Vec<u8>>> {
        let length = if self.cipher.is_some() {
            count.next_multiple_of(BLOCK)
        } else {
            count
        };
        let mut data = Zeroizing::new(vec![0; length]);
        read_packed(
            &mut self.audio.file,
            &self.audio.layout,
            offset,
            self.samples_per_byte,
            &mut data,
        )?;
        if let Some(cipher) = &self.cipher {
            for block in data.chunks_exact_mut(BLOCK) {
                cipher.decrypt_block(block.into());
            }
        }
        Ok(data)
    }

    pub fn entries(&mut self) -> io::Result<Vec<Entry>> {
        let samples_per_byte = self.samples_per_byte as u64;
        let mut offset = self.start;
        let mut entries = Vec::new();
        let mut names = HashSet::new();
        self.payloads.clear();
        loop {
            let line = self.read(offset, 32)?;
            if !line.starts_with(b"DSSF") {
                return Err(invalid(
                    "Falta la cabecera de un archivo oculto.",
                    "A hidden file header is missing.",
                ));
            }
            let name = line[4..24]
                .iter()
                .take_while(|&&byte| byte != 0)
                .map(|&byte| {
                    if byte == b'?' {
                        'X'
                    } else if byte.is_ascii() {
                        char::from(byte)
                    } else {
                        '\u{fffd}'
                    }
                })
                .collect::<String>();
            check_name(&name, &mut names)?;
            let size =
                u32::from_be_bytes(line[24..28].try_into().expect("cabecera validada")) as u64;
            let payload = offset + 32 * samples_per_byte;
            let padding = BLOCK as u64 - (size + 4) % BLOCK as u64;
            let end = payload
                .checked_add((size + padding + 4) * samples_per_byte)
                .filter(|end| *end <= self.audio.layout.sample_count())
                .ok_or_else(|| invalid("Registro DSC2 truncado.", "A DSC2 record is truncated."))?;
            if !self
                .read(end - BLOCK as u64 * samples_per_byte, BLOCK)?
                .ends_with(b"DSSF")
            {
                return Err(invalid(
                    "Falta el cierre de un registro DSC2.",
                    "A DSC2 record is missing its end marker.",
                ));
            }
            entries.push(Entry { name, size });
            self.payloads.push(payload);
            offset = end;
            let marker_len = if self.cipher.is_some() {
                BLOCK as u64
            } else {
                4
            };
            if self.audio.layout.sample_count() - offset < marker_len * samples_per_byte
                || !self.read(offset, 4)?.starts_with(b"DSSF")
            {
                break;
            }
        }
        Ok(entries)
    }

    pub fn copy(&mut self, index: usize, entry: &Entry, dest: &mut File) -> io::Result<()> {
        let mut offset = self.payloads[index];
        let mut remaining = entry.size;
        while remaining != 0 {
            let count = remaining.min(64 * 1024) as usize;
            let data = self.read(offset, count)?;
            dest.write_all(&data[..count])?;
            offset += count as u64 * self.samples_per_byte as u64;
            remaining -= count as u64;
        }
        Ok(())
    }
}

fn legacy_cipher(password: &str, expected: &[u8; 20]) -> io::Result<Aes256> {
    let mut hash = Sha256::new();
    for unit in password.encode_utf16() {
        hash.update(unit.to_le_bytes());
    }
    let mut key = hash.finalize();
    let cipher = Aes256::new(&key);
    // DeepSound checks the SHA-1 of its key encrypted in CBC with the first 16 key bytes as IV.
    let mut previous = Zeroizing::new([0; BLOCK]);
    previous.copy_from_slice(&key[..BLOCK]);
    let mut encrypted = Sha1::new();
    for block in [&key[..BLOCK], &key[BLOCK..], &[BLOCK as u8; BLOCK]] {
        for (value, plain) in previous.iter_mut().zip(block) {
            *value ^= plain;
        }
        cipher.encrypt_block((&mut *previous).into());
        encrypted.update(&*previous);
    }
    key.as_mut_slice().zeroize();
    if !bool::from(encrypted.finalize().as_slice().ct_eq(expected)) {
        return Err(Message::authentication_error(
            "Contraseña incorrecta.",
            "Incorrect password.",
        ));
    }
    Ok(cipher)
}
