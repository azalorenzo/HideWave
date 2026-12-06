use std::fmt;
use std::io::{self, Read, Seek};
use std::str::FromStr;

use crate::wav::{Layout, SampleWidth, invalid, read_hidden};

pub(crate) const HEADER_BYTES: usize = 36;
pub(crate) const HEADER_SAMPLES_PER_BYTE: usize = 4;
pub(crate) const BLOCK_BYTES: u64 = 64 * 1024;
pub(crate) const TAG_BYTES: u64 = 16;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Quality {
    High,
    Medium,
    Low,
}

impl Quality {
    pub const ALL: [Self; 3] = [Self::High, Self::Medium, Self::Low];

    pub fn stride(self) -> u64 {
        self.samples_per_byte() as u64 * 2
    }

    pub fn samples_per_byte(self) -> usize {
        match self {
            Self::High => 4,
            Self::Medium => 2,
            Self::Low => 1,
        }
    }

    fn from_stride(stride: u8) -> io::Result<Self> {
        match stride {
            8 => Ok(Self::High),
            4 => Ok(Self::Medium),
            2 => Ok(Self::Low),
            _ => Err(invalid(
                "La cabecera contiene una calidad no soportada.",
                "The header contains an unsupported quality setting.",
            )),
        }
    }
}

impl fmt::Display for Quality {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::High => "high",
            Self::Medium => "medium",
            Self::Low => "low",
        })
    }
}

impl FromStr for Quality {
    type Err = io::Error;

    fn from_str(value: &str) -> io::Result<Self> {
        match value {
            "high" => Ok(Self::High),
            "medium" => Ok(Self::Medium),
            "low" => Ok(Self::Low),
            _ => Err(invalid(
                "La calidad debe ser high, medium o low.",
                "Quality must be high, medium or low.",
            )),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cipher {
    Aes,
    ChaCha,
}

impl fmt::Display for Cipher {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Aes => "aes-gcm",
            Self::ChaCha => "chacha20-poly1305",
        })
    }
}

impl FromStr for Cipher {
    type Err = io::Error;

    fn from_str(value: &str) -> io::Result<Self> {
        match value {
            "aes-gcm" => Ok(Self::Aes),
            "chacha20-poly1305" => Ok(Self::ChaCha),
            _ => Err(invalid(
                "Cifrado no soportado. Usa aes-gcm o chacha20-poly1305.",
                "Unsupported cipher. Use aes-gcm or chacha20-poly1305.",
            )),
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub struct Details {
    pub format: &'static str,
    pub key_count: u16,
    pub encrypted: bool,
    pub cipher: Option<Cipher>,
    pub quality: Quality,
}

pub(crate) struct Header {
    pub details: Details,
    pub bytes: Vec<u8>,
}

pub(crate) fn read_hidewave_header(
    wav: &mut (impl Read + Seek),
    layout: &Layout,
) -> io::Result<Option<Header>> {
    if layout.sample_count() >= (4 * HEADER_SAMPLES_PER_BYTE) as u64 {
        let magic = read_hidden::<4>(wav, layout, 0, HEADER_SAMPLES_PER_BYTE)?;
        if matches!(&magic, b"JAN1" | b"JAN2" | b"JAN3" | b"JAN4") {
            let mut bytes =
                read_hidden::<HEADER_BYTES>(wav, layout, 0, HEADER_SAMPLES_PER_BYTE)?.to_vec();
            let extension_start = (HEADER_BYTES * HEADER_SAMPLES_PER_BYTE) as u64;
            let mut details = Details {
                format: "JAN1",
                key_count: 0,
                encrypted: true,
                cipher: Some(Cipher::Aes),
                quality: Quality::High,
            };
            match &magic {
                b"JAN2" | b"JAN3" => {
                    let extension =
                        read_hidden(wav, layout, extension_start, HEADER_SAMPLES_PER_BYTE)?;
                    details.key_count = u16::from_be_bytes(extension);
                    bytes.extend(extension);
                    if &magic == b"JAN2" {
                        if details.key_count == 0 {
                            return Err(invalid(
                                "La cabecera JAN2 no declara archivos llave válidos.",
                                "The JAN2 header does not declare valid key files.",
                            ));
                        }
                        details.format = "JAN2";
                    } else {
                        details.format = "JAN3";
                        details.cipher = Some(Cipher::ChaCha);
                    }
                }
                b"JAN4" => {
                    let extension =
                        read_hidden(wav, layout, extension_start, HEADER_SAMPLES_PER_BYTE)?;
                    let [high, low, cipher, bits] = extension;
                    bytes.extend(extension);
                    details.format = "JAN4";
                    details.key_count = u16::from_be_bytes([high, low]);
                    details.cipher = Some(match cipher {
                        1 => Cipher::Aes,
                        2 => Cipher::ChaCha,
                        _ => {
                            return Err(invalid(
                                "La cabecera JAN4 contiene un cifrado no soportado.",
                                "The JAN4 header contains an unsupported cipher.",
                            ));
                        }
                    });
                    details.quality = match bits {
                        2 => Quality::High,
                        4 => Quality::Medium,
                        8 => Quality::Low,
                        _ => {
                            return Err(invalid(
                                "La cabecera JAN4 contiene una calidad no soportada.",
                                "The JAN4 header contains an unsupported quality setting.",
                            ));
                        }
                    };
                }
                _ => {}
            }
            return Ok(Some(Header { details, bytes }));
        }
    }
    Ok(None)
}

pub fn inspect(wav: &mut (impl Read + Seek), layout: &Layout) -> io::Result<Option<Details>> {
    if let Some(header) = read_hidewave_header(wav, layout)? {
        return Ok(Some(header.details));
    }
    if layout.sample_width == SampleWidth::Bits16 && layout.sample_count() >= 8 {
        match &read_hidden::<4>(wav, layout, 0, 2)? {
            b"DSCF" | b"DSSF" => {
                return Err(invalid(
                    "Esta variante de DeepSound no está soportada.",
                    "This DeepSound variant is unsupported.",
                ));
            }
            b"DSC2" => {
                let [stride, encrypted] = read_hidden(wav, layout, 8, 2)?;
                if encrypted > 1 {
                    return Err(invalid(
                        "La cabecera DSC2 contiene un modo no reconocido.",
                        "The DSC2 header contains an unrecognized mode.",
                    ));
                }
                return Ok(Some(Details {
                    format: "DSC2",
                    key_count: 0,
                    encrypted: encrypted == 1,
                    cipher: None,
                    quality: Quality::from_stride(stride)?,
                }));
            }
            _ => {}
        }
    }
    Ok(None)
}

/// Gross capacity for a 16-bit PCM byte count.
pub fn capacity(pcm_bytes: u64, quality: Quality) -> u64 {
    pcm_bytes / quality.stride()
}

pub fn capacity_for(layout: &Layout, quality: Quality) -> u64 {
    layout.sample_count() / quality.samples_per_byte() as u64
}

pub fn occupied_bytes(
    files: &[(usize, u64)],
    quality: Quality,
    cipher: Cipher,
    keyed: bool,
) -> io::Result<u64> {
    let plain = plaintext_bytes(files)?;
    let extension = header_extension(format_for(quality, cipher, keyed));
    let header = (((HEADER_BYTES + extension) * HEADER_SAMPLES_PER_BYTE)
        / quality.samples_per_byte()) as u64;
    let tags = plain.div_ceil(BLOCK_BYTES) * TAG_BYTES;
    plain
        .checked_add(tags)
        .and_then(|n| n.checked_add(header))
        .ok_or_else(|| {
            invalid(
                "El tamaño total supera el límite admitido.",
                "The total size exceeds the supported limit.",
            )
        })
}

pub(crate) fn plaintext_bytes(files: &[(usize, u64)]) -> io::Result<u64> {
    if files.is_empty() || files.len() > u16::MAX as usize {
        return Err(invalid(
            "Selecciona entre 1 y 65535 archivos.",
            "Select between 1 and 65,535 files.",
        ));
    }
    let overflow = || {
        invalid(
            "El tamaño total supera el límite admitido.",
            "The total size exceeds the supported limit.",
        )
    };
    let mut plain = 2u64;
    for &(name_bytes, file_bytes) in files {
        if !(1..=1024).contains(&name_bytes) {
            return Err(invalid(
                "El nombre debe ocupar entre 1 y 1024 bytes UTF-8.",
                "The name must be between 1 and 1,024 UTF-8 bytes.",
            ));
        }
        plain = plain
            .checked_add(10 + name_bytes as u64)
            .and_then(|n| n.checked_add(file_bytes))
            .ok_or_else(overflow)?;
    }
    Ok(plain)
}

pub(crate) fn format_for(quality: Quality, cipher: Cipher, keyed: bool) -> &'static str {
    match (quality, cipher, keyed) {
        (Quality::High, Cipher::Aes, false) => "JAN1",
        (Quality::High, Cipher::Aes, true) => "JAN2",
        (Quality::High, Cipher::ChaCha, _) => "JAN3",
        _ => "JAN4",
    }
}

fn header_extension(format: &str) -> usize {
    match format {
        "JAN4" => 4,
        "JAN2" | "JAN3" => 2,
        _ => 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accounts_for_header_and_tag_when_plaintext_crosses_a_block() {
        let occupied =
            |bytes| occupied_bytes(&[(1, bytes)], Quality::Medium, Cipher::Aes, false).unwrap();
        let last_byte_in_block = BLOCK_BYTES - 13;
        assert_eq!(occupied(last_byte_in_block), BLOCK_BYTES + 80 + 16);
        assert_eq!(occupied(last_byte_in_block + 1), BLOCK_BYTES + 1 + 80 + 32);
    }

    #[test]
    fn rejects_sizes_that_overflow() {
        assert!(occupied_bytes(&[(1, u64::MAX)], Quality::Low, Cipher::Aes, false).is_err());
    }
}
