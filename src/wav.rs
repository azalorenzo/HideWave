use std::io::{self, Read, Seek, SeekFrom, Write};

use crate::{embed_pcm, extract_pcm};

const PCM_SUBFORMAT: [u8; 16] = [1, 0, 0, 0, 0, 0, 16, 0, 128, 0, 0, 170, 0, 56, 155, 113];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SampleWidth {
    Bits16,
    Bits24,
}

impl SampleWidth {
    pub fn from_bits(bits: u16) -> Option<Self> {
        match bits {
            16 => Some(Self::Bits16),
            24 => Some(Self::Bits24),
            _ => None,
        }
    }

    pub fn bytes(self) -> usize {
        match self {
            Self::Bits16 => 2,
            Self::Bits24 => 3,
        }
    }

    pub fn bits(self) -> usize {
        self.bytes() * 8
    }

    pub fn peak(self, pcm: &[u8]) -> f32 {
        match self {
            Self::Bits16 => {
                pcm.chunks_exact(2)
                    .map(|sample| i16::from_le_bytes([sample[0], sample[1]]).unsigned_abs())
                    .max()
                    .unwrap_or(0) as f32
                    / 32768.0
            }
            Self::Bits24 => {
                pcm.chunks_exact(3)
                    .map(|sample| {
                        i32::from_le_bytes([0, sample[0], sample[1], sample[2]]).unsigned_abs()
                    })
                    .max()
                    .unwrap_or(0) as f32
                    / 2147483648.0
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Layout {
    pub start: u64,
    pub size: u64,
    pub channels: u16,
    pub sample_rate: u32,
    pub sample_width: SampleWidth,
}

impl Layout {
    pub fn sample_count(&self) -> u64 {
        self.size / self.sample_width.bytes() as u64
    }
}

pub(crate) fn invalid(
    spanish: impl Into<std::borrow::Cow<'static, str>>,
    english: impl Into<std::borrow::Cow<'static, str>>,
) -> io::Error {
    crate::messages::Message::new(spanish, english).error(io::ErrorKind::InvalidData)
}

fn le_u16(bytes: &[u8], offset: usize) -> u16 {
    u16::from_le_bytes(
        bytes[offset..offset + 2]
            .try_into()
            .expect("campo validado"),
    )
}

fn le_u32(bytes: &[u8], offset: usize) -> u32 {
    u32::from_le_bytes(
        bytes[offset..offset + 4]
            .try_into()
            .expect("campo validado"),
    )
}

fn read_format(wav: &mut impl Read, size: u64) -> io::Result<(u16, u32, u16, SampleWidth)> {
    if size < 16 {
        return Err(invalid(
            "El bloque de formato WAV está incompleto.",
            "The WAV format chunk is incomplete.",
        ));
    }
    let mut format = [0; 40];
    wav.read_exact(&mut format[..size.min(40) as usize])?;
    let encoding = le_u16(&format, 0);
    let channels = le_u16(&format, 2);
    let sample_rate = le_u32(&format, 4);
    let alignment = le_u16(&format, 12);
    let bits = le_u16(&format, 14);
    let Some(sample_width) = SampleWidth::from_bits(bits) else {
        return Err(invalid(
            "Se requiere audio WAV PCM de 16 o 24 bits.",
            "16-bit or 24-bit PCM WAV audio is required.",
        ));
    };
    let pcm = encoding == 1
        || (encoding == 0xfffe
            && size >= 40
            && (22..=size - 18).contains(&u64::from(le_u16(&format, 16)))
            && le_u16(&format, 18) == bits
            && format[24..40] == PCM_SUBFORMAT);
    if !pcm
        || channels == 0
        || sample_rate == 0
        || channels.checked_mul(sample_width.bytes() as u16) != Some(alignment)
    {
        return Err(invalid(
            "Se requiere audio WAV PCM de 16 o 24 bits.",
            "16-bit or 24-bit PCM WAV audio is required.",
        ));
    }
    Ok((channels, sample_rate, alignment, sample_width))
}

pub fn layout(wav: &mut (impl Read + Seek)) -> io::Result<Layout> {
    wav.seek(SeekFrom::Start(0))?;
    let mut header = [0; 12];
    wav.read_exact(&mut header).map_err(|error| {
        if error.kind() == io::ErrorKind::UnexpectedEof {
            invalid(
                "Se esperaba un archivo RIFF/WAVE.",
                "Expected a RIFF/WAVE file.",
            )
        } else {
            error
        }
    })?;
    if &header[..4] == b"RF64" {
        return Err(invalid(
            "Se requiere RIFF/WAV con un tamaño inferior a 4 GiB.",
            "RIFF/WAV audio smaller than 4 GiB is required.",
        ));
    }
    if &header[..4] != b"RIFF" || &header[8..] != b"WAVE" {
        return Err(invalid(
            "Se esperaba un archivo RIFF/WAVE.",
            "Expected a RIFF/WAVE file.",
        ));
    }
    let end = 8 + u64::from(le_u32(&header, 4));
    if end < 12 || end > wav.seek(SeekFrom::End(0))? {
        return Err(invalid(
            "El archivo WAV está truncado.",
            "The WAV file is truncated.",
        ));
    }

    let mut offset = 12;
    let mut format = None;
    let mut data = None;
    while offset + 8 <= end {
        let mut chunk = [0; 8];
        wav.seek(SeekFrom::Start(offset))?;
        wav.read_exact(&mut chunk)?;
        let start = offset + 8;
        let size = u64::from(le_u32(&chunk, 4));
        offset = start + size + size % 2;
        if offset > end {
            return Err(invalid(
                "Un bloque WAV excede el tamaño declarado.",
                "A WAV chunk exceeds the declared size.",
            ));
        }
        match &chunk[..4] {
            b"fmt " if format.is_none() => format = Some(read_format(wav, size)?),
            b"data" if data.is_none() => data = Some((start, size)),
            _ => {}
        }
        if let (Some((channels, sample_rate, alignment, sample_width)), Some((start, size))) =
            (format, data)
        {
            if size % u64::from(alignment) != 0 {
                return Err(invalid(
                    "El bloque de muestras termina en mitad de un cuadro de audio.",
                    "The sample data ends in the middle of an audio frame.",
                ));
            }
            return Ok(Layout {
                start,
                size,
                channels,
                sample_rate,
                sample_width,
            });
        }
    }
    Err(invalid(
        "Falta el bloque de formato o el de muestras.",
        "The format or sample data chunk is missing.",
    ))
}

fn packed_range(
    layout: &Layout,
    sample_offset: u64,
    samples_per_byte: usize,
    data_len: usize,
) -> io::Result<(u64, usize)> {
    let outside = || {
        invalid(
            "Los datos ocultos exceden la capacidad del audio.",
            "The hidden data exceeds the audio capacity.",
        )
    };
    let sample_len = data_len.checked_mul(samples_per_byte).ok_or_else(outside)?;
    if sample_offset > layout.sample_count()
        || sample_len as u64 > layout.sample_count() - sample_offset
    {
        return Err(outside());
    }
    let width = layout.sample_width.bytes();
    let position = layout.start + sample_offset * width as u64;
    let pcm_len = sample_len.checked_mul(width).ok_or_else(outside)?;
    Ok((position, pcm_len))
}

pub(crate) fn read_hidden<const COUNT: usize>(
    wav: &mut (impl Read + Seek),
    layout: &Layout,
    sample_offset: u64,
    samples_per_byte: usize,
) -> io::Result<[u8; COUNT]> {
    let mut decoded = [0; COUNT];
    read_packed(wav, layout, sample_offset, samples_per_byte, &mut decoded)?;
    Ok(decoded)
}

pub(crate) fn read_packed(
    wav: &mut (impl Read + Seek),
    layout: &Layout,
    sample_offset: u64,
    samples_per_byte: usize,
    decoded: &mut [u8],
) -> io::Result<()> {
    let (position, pcm_len) = packed_range(layout, sample_offset, samples_per_byte, decoded.len())?;
    let mut samples = vec![0; pcm_len];
    wav.seek(SeekFrom::Start(position))?;
    wav.read_exact(&mut samples)?;
    if !extract_pcm(
        &samples,
        decoded,
        samples_per_byte,
        layout.sample_width.bytes(),
    ) {
        return Err(invalid(
            "La calidad de audio no está soportada.",
            "The audio quality setting is unsupported.",
        ));
    }
    Ok(())
}

pub(crate) fn write_packed(
    wav: &mut (impl Read + Write + Seek),
    layout: &Layout,
    sample_offset: u64,
    samples_per_byte: usize,
    data: &[u8],
) -> io::Result<u64> {
    let (position, pcm_len) = packed_range(layout, sample_offset, samples_per_byte, data.len())?;
    let mut samples = vec![0; pcm_len];
    wav.seek(SeekFrom::Start(position))?;
    wav.read_exact(&mut samples)?;
    if !embed_pcm(
        &mut samples,
        data,
        samples_per_byte,
        layout.sample_width.bytes(),
    ) {
        return Err(invalid(
            "La calidad de audio no está soportada.",
            "The audio quality setting is unsupported.",
        ));
    }
    wav.seek(SeekFrom::Start(position))?;
    wav.write_all(&samples)?;
    Ok(sample_offset + (data.len() * samples_per_byte) as u64)
}
