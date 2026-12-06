use std::collections::HashSet;
use std::fs::{self, File, Metadata};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use tempfile::NamedTempFile;
use zeroize::{Zeroize, Zeroizing};

use crate::archive::{
    self, BLOCK_BYTES, Cipher, Details, HEADER_SAMPLES_PER_BYTE, Header, Quality, TAG_BYTES,
};
use crate::audio::{self, Carrier, Format};
use crate::crypto::{AeadCipher, load_keys};
use crate::wav::{self, invalid};

pub(crate) fn safe_name(name: &str) -> bool {
    if name.is_empty()
        || name.len() > 1024
        || name.ends_with(['.', ' '])
        || name
            .chars()
            .any(|ch| ch < ' ' || "<>:\"/\\|?*".contains(ch))
    {
        return false;
    }
    let stem = name
        .split('.')
        .next()
        .unwrap_or_default()
        .trim_end_matches(' ')
        .to_ascii_uppercase();
    let reserved_port = |prefix| {
        stem.strip_prefix(prefix).is_some_and(|suffix| {
            matches!(
                suffix,
                "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"
            )
        })
    };
    !matches!(
        stem.as_str(),
        "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
    ) && !reserved_port("COM")
        && !reserved_port("LPT")
}

pub(crate) fn check_name(name: &str, names: &mut HashSet<String>) -> io::Result<()> {
    if !safe_name(name) {
        return Err(invalid(
            format!("Nombre de archivo no válido: {name:?}."),
            format!("Invalid filename: {name:?}."),
        ));
    }
    if !names.insert(name.to_uppercase()) {
        return Err(invalid(
            format!("Nombre de archivo duplicado: {name:?}."),
            format!("Duplicate filename: {name:?}."),
        ));
    }
    Ok(())
}

pub(crate) fn check_target(path: &Path) -> io::Result<()> {
    match path.symlink_metadata() {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error),
        Ok(_) => Err(crate::messages::Message::new(
            format!("El destino ya existe: {}.", path.display()),
            format!("The destination already exists: {}.", path.display()),
        )
        .error(io::ErrorKind::AlreadyExists)),
    }
}

struct Input {
    path: PathBuf,
    name: String,
    size: u64,
    modified: SystemTime,
}

fn inputs(paths: &[PathBuf]) -> io::Result<Vec<Input>> {
    let mut names = HashSet::new();
    paths
        .iter()
        .map(|path| {
            let input = Input::open(path)?;
            check_name(&input.name, &mut names)?;
            Ok(input)
        })
        .collect()
}

pub fn measure(
    paths: &[PathBuf],
    quality: Quality,
    cipher: Cipher,
    keyed: bool,
) -> io::Result<u64> {
    if paths.is_empty() {
        return Ok(0);
    }
    let files: Vec<_> = inputs(paths)?
        .iter()
        .map(|input| (input.name.len(), input.size))
        .collect();
    archive::occupied_bytes(&files, quality, cipher, keyed)
}

pub fn space_for_file(
    paths: &[PathBuf],
    quality: Quality,
    cipher: Cipher,
    keyed: bool,
    available: u64,
) -> io::Result<bool> {
    if paths.len() >= u16::MAX as usize {
        return Ok(false);
    }
    let mut files: Vec<_> = inputs(paths)?
        .iter()
        .map(|input| (input.name.len(), input.size))
        .collect();
    files.push((1, 0));
    Ok(archive::occupied_bytes(&files, quality, cipher, keyed)? <= available)
}

impl Input {
    fn open(path: &Path) -> io::Result<Self> {
        let name = path
            .file_name()
            .and_then(|name| name.to_str())
            .ok_or_else(|| {
                invalid(
                    "Se requiere un nombre de archivo UTF-8 válido.",
                    "A valid UTF-8 filename is required.",
                )
            })?;
        let info = path.metadata()?;
        if !info.is_file() {
            return Err(invalid(
                "La selección debe contener archivos regulares.",
                "The selection must contain regular files.",
            ));
        }
        Ok(Self {
            path: path.into(),
            name: name.into(),
            size: info.len(),
            modified: info.modified()?,
        })
    }

    fn check(&self, info: Metadata) -> io::Result<()> {
        if !info.is_file() || info.len() != self.size || info.modified()? != self.modified {
            return Err(invalid(
                format!(
                    "El archivo cambió durante la codificación: {}.",
                    self.path.display()
                ),
                format!("The file changed during encoding: {}.", self.path.display()),
            ));
        }
        Ok(())
    }

    fn write(&self, output: &mut impl Write) -> io::Result<()> {
        let mut file = File::open(&self.path)?;
        self.check(file.metadata()?)?;
        output.write_all(&(self.name.len() as u16).to_be_bytes())?;
        output.write_all(&self.size.to_be_bytes())?;
        output.write_all(self.name.as_bytes())?;
        copy_exact(&mut file, output, self.size)?;
        self.check(file.metadata()?)
    }
}

fn copy_exact(source: &mut impl Read, dest: &mut impl Write, size: u64) -> io::Result<()> {
    if io::copy(&mut source.take(size), dest)? != size {
        return Err(invalid(
            "El archivo o bloque de HideWave está truncado.",
            "The HideWave archive or block is truncated.",
        ));
    }
    Ok(())
}

fn new_header(size: u64, quality: Quality, cipher: Cipher, key_count: u16) -> io::Result<Header> {
    let format = archive::format_for(quality, cipher, key_count != 0);
    let mut random = [0; 24];
    getrandom::fill(&mut random).map_err(|error| io::Error::other(error.to_string()))?;
    let mut bytes = Vec::with_capacity(40);
    bytes.extend(format.as_bytes());
    bytes.extend(random);
    bytes.extend(size.to_be_bytes());
    if format != "JAN1" {
        bytes.extend(key_count.to_be_bytes());
    }
    if format == "JAN4" {
        bytes.push(match cipher {
            Cipher::Aes => 1,
            Cipher::ChaCha => 2,
        });
        bytes.push((8 / quality.samples_per_byte()) as u8);
    }
    Ok(Header {
        details: Details {
            format,
            key_count,
            encrypted: true,
            cipher: Some(cipher),
            quality,
        },
        bytes,
    })
}

struct Encoder<'a> {
    wav: &'a mut File,
    layout: &'a wav::Layout,
    header: &'a Header,
    cipher: AeadCipher,
    offset: u64,
    index: u32,
    block: Zeroizing<Vec<u8>>,
}

impl Encoder<'_> {
    fn seal_block(&mut self) -> io::Result<()> {
        if self.block.is_empty() {
            return Ok(());
        }
        let sealed = self.cipher.seal(self.header, self.index, &self.block)?;
        self.offset = wav::write_packed(
            self.wav,
            self.layout,
            self.offset,
            self.header.details.quality.samples_per_byte(),
            &sealed,
        )?;
        self.block.as_mut_slice().zeroize();
        self.block.clear();
        self.index += 1; // The RIFF carrier limits the archive to far fewer than 2^32 blocks.
        Ok(())
    }
}

impl Write for Encoder<'_> {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        let count = data.len().min(BLOCK_BYTES as usize - self.block.len());
        self.block.extend_from_slice(&data[..count]);
        if self.block.len() == BLOCK_BYTES as usize {
            self.seal_block()?;
        }
        Ok(count)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.wav.flush()
    }
}

pub fn encode(
    source: &Path,
    destination: &Path,
    paths: &[PathBuf],
    key_paths: &[PathBuf],
    quality: Quality,
    cipher: Cipher,
    password: impl FnOnce() -> io::Result<Zeroizing<String>>,
) -> io::Result<()> {
    let format = Format::for_output(destination)?;
    check_target(destination)?;
    let mut carrier = audio::open_for_encoding(source)?;
    let layout = carrier.layout;
    let inputs = inputs(paths)?;
    let files: Vec<_> = inputs
        .iter()
        .map(|input| (input.name.len(), input.size))
        .collect();
    let needed = archive::occupied_bytes(&files, quality, cipher, !key_paths.is_empty())?;
    if needed > archive::capacity_for(&layout, quality) {
        return Err(invalid(
            "La selección excede la capacidad del audio.",
            "The selection exceeds the audio capacity.",
        ));
    }
    let keys = load_keys(key_paths)?;
    let password = password()?;
    if password.chars().count() < 8 {
        return Err(invalid(
            "Usa una contraseña de al menos 8 caracteres.",
            "Use a password with at least 8 characters.",
        ));
    }
    let header = new_header(
        archive::plaintext_bytes(&files)?,
        quality,
        cipher,
        keys.len() as u16,
    )?;
    let cipher = AeadCipher::derive(&password, &keys, &header)?;
    drop(password);
    drop(keys);

    let parent = destination
        .parent()
        .filter(|path| !path.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    fs::create_dir_all(parent)?;
    let mut draft = tempfile::Builder::new()
        .suffix(".wav")
        .tempfile_in(parent)?;
    carrier.file.seek(SeekFrom::Start(0))?;
    io::copy(&mut carrier.file, draft.as_file_mut())?;
    if wav::layout(draft.as_file_mut())? != layout {
        return Err(invalid(
            "El portador cambió mientras se copiaba.",
            "The carrier audio changed while it was being copied.",
        ));
    }
    let offset = wav::write_packed(
        draft.as_file_mut(),
        &layout,
        0,
        HEADER_SAMPLES_PER_BYTE,
        &header.bytes,
    )?;
    drop(carrier);
    let mut output = Encoder {
        wav: draft.as_file_mut(),
        layout: &layout,
        header: &header,
        cipher,
        offset,
        index: 0,
        block: Zeroizing::new(Vec::with_capacity(BLOCK_BYTES as usize)),
    };
    output.write_all(&(inputs.len() as u16).to_be_bytes())?;
    for input in inputs {
        input.write(&mut output)?;
    }
    output.seal_block()?;
    audio::publish(draft, destination, format, layout.sample_width)
}

pub const PREVIEW_SCRATCH_BYTES: usize = (BLOCK_BYTES + TAG_BYTES) as usize;

enum Block<'a> {
    Owned(Zeroizing<Vec<u8>>),
    Borrowed(&'a mut [u8]),
}

impl Block<'_> {
    fn bytes(&self) -> &[u8] {
        match self {
            Self::Owned(bytes) => bytes,
            Self::Borrowed(bytes) => bytes,
        }
    }

    fn bytes_mut(&mut self) -> &mut [u8] {
        match self {
            Self::Owned(bytes) => bytes,
            Self::Borrowed(bytes) => bytes,
        }
    }
}

impl Drop for Block<'_> {
    fn drop(&mut self) {
        self.bytes_mut().zeroize();
    }
}

struct Decoder<'a> {
    carrier: Carrier,
    header: Header,
    cipher: AeadCipher,
    size: u64,
    left: u64,
    index: u64,
    cursor: usize,
    block: Block<'a>,
    block_len: usize,
}

impl<'a> Decoder<'a> {
    fn open(
        carrier: Carrier,
        header: Header,
        key_paths: &[PathBuf],
        scratch: Option<&'a mut [u8]>,
        password: impl FnOnce() -> io::Result<Zeroizing<String>>,
    ) -> io::Result<Self> {
        if usize::from(header.details.key_count) != key_paths.len() {
            return Err(invalid(
                format!(
                    "Este audio requiere {} archivo(s) llave; se recibieron {}.",
                    header.details.key_count,
                    key_paths.len()
                ),
                format!(
                    "This audio requires {} key file(s). Received {}.",
                    header.details.key_count,
                    key_paths.len()
                ),
            ));
        }
        let size = u64::from_be_bytes(header.bytes[28..36].try_into().expect("cabecera validada"));
        let samples_per_byte = header.details.quality.samples_per_byte() as u64;
        let blocks = size.div_ceil(BLOCK_BYTES);
        let packed = size.checked_add(blocks * TAG_BYTES);
        let header_samples = (header.bytes.len() * HEADER_SAMPLES_PER_BYTE) as u64;
        let payload_samples = carrier.layout.sample_count().saturating_sub(header_samples);
        if size < 2
            || blocks > 1u64 << 32
            || packed.is_none_or(|length| length > payload_samples / samples_per_byte)
        {
            return Err(invalid(
                "El tamaño declarado del archivo HideWave no cabe en el audio.",
                "The declared HideWave archive size exceeds the audio capacity.",
            ));
        }
        let keys = load_keys(key_paths)?;
        let cipher = AeadCipher::derive(&password()?, &keys, &header)?;
        let block = match scratch {
            Some(buffer) if buffer.len() >= PREVIEW_SCRATCH_BYTES => {
                Block::Borrowed(&mut buffer[..PREVIEW_SCRATCH_BYTES])
            }
            Some(_) => {
                return Err(invalid(
                    "El búfer del visor es demasiado pequeño.",
                    "The viewer buffer is too small.",
                ));
            }
            None => Block::Owned(Zeroizing::new(vec![0; PREVIEW_SCRATCH_BYTES])),
        };
        Ok(Self {
            carrier,
            header,
            cipher,
            size,
            left: size,
            index: 0,
            cursor: 0,
            block,
            block_len: 0,
        })
    }

    fn remaining(&self) -> u64 {
        self.left + (self.block_len - self.cursor) as u64
    }

    fn rewind(&mut self) {
        self.left = self.size;
        self.index = 0;
        self.cursor = 0;
        self.block.bytes_mut().zeroize();
        self.block_len = 0;
    }

    fn refill(&mut self) -> io::Result<()> {
        if self.cursor != self.block_len || self.left == 0 {
            return Ok(());
        }
        let count = self.left.min(BLOCK_BYTES);
        let samples_per_byte = self.header.details.quality.samples_per_byte();
        let sample_offset = (self.header.bytes.len() * HEADER_SAMPLES_PER_BYTE) as u64
            + self.index * (BLOCK_BYTES + TAG_BYTES) * samples_per_byte as u64;
        let buffer = self.block.bytes_mut();
        buffer.zeroize();
        let packed = &mut buffer[..(count + TAG_BYTES) as usize];
        wav::read_packed(
            &mut self.carrier.file,
            &self.carrier.layout,
            sample_offset,
            samples_per_byte,
            packed,
        )?;
        self.cipher.open(&self.header, self.index as u32, packed)?;
        self.left -= count;
        self.index += 1;
        self.cursor = 0;
        self.block_len = count as usize;
        Ok(())
    }

    fn skip(&mut self, mut size: u64) -> io::Result<()> {
        if size > self.remaining() {
            return Err(invalid(
                "El archivo o bloque de HideWave está truncado.",
                "The HideWave archive or block is truncated.",
            ));
        }
        while size != 0 {
            self.refill()?;
            let count = size.min((self.block_len - self.cursor) as u64);
            self.cursor += count as usize;
            size -= count;
        }
        Ok(())
    }
}

impl Read for Decoder<'_> {
    fn read(&mut self, output: &mut [u8]) -> io::Result<usize> {
        if output.is_empty() || self.remaining() == 0 {
            return Ok(0);
        }
        self.refill()?;
        let count = output.len().min(self.block_len - self.cursor);
        output[..count].copy_from_slice(&self.block.bytes()[self.cursor..self.cursor + count]);
        self.cursor += count;
        Ok(count)
    }
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Entry {
    pub name: String,
    pub size: u64,
}

fn read_count(source: &mut impl Read) -> io::Result<u16> {
    let mut bytes = [0; 2];
    source.read_exact(&mut bytes)?;
    let count = u16::from_be_bytes(bytes);
    if count == 0 {
        return Err(invalid(
            "El archivo HideWave no contiene archivos.",
            "The HideWave archive contains no files.",
        ));
    }
    Ok(count)
}

fn read_entry(source: &mut Decoder<'_>) -> io::Result<Entry> {
    let mut record = [0; 10];
    source.read_exact(&mut record)?;
    let len = u16::from_be_bytes([record[0], record[1]]) as usize;
    if !(1..=1024).contains(&len) {
        return Err(invalid(
            "El nombre de un archivo HideWave tiene un tamaño no válido.",
            "A file in the HideWave archive has an invalid name length.",
        ));
    }
    let mut name = vec![0; len];
    source.read_exact(&mut name)?;
    let name = String::from_utf8(name).map_err(|_| {
        invalid(
            "El nombre de un archivo HideWave no está en UTF-8.",
            "A filename in the HideWave archive is not UTF-8.",
        )
    })?;
    let size = u64::from_be_bytes(record[2..].try_into().expect("registro validado"));
    if size > source.remaining() {
        return Err(invalid(
            "Un registro de HideWave excede el tamaño del archivo.",
            "A HideWave record exceeds the archive size.",
        ));
    }
    Ok(Entry { name, size })
}

fn authenticate(source: &mut Decoder<'_>) -> io::Result<Vec<Entry>> {
    let count = read_count(source)?;
    let mut entries = Vec::with_capacity(count as usize);
    let mut names = HashSet::new();
    for _ in 0..count {
        let entry = read_entry(source)?;
        check_name(&entry.name, &mut names)?;
        source.skip(entry.size)?;
        entries.push(entry);
    }
    if source.remaining() != 0 {
        return Err(invalid(
            "El contenido del archivo HideWave está incompleto.",
            "The HideWave archive contents are incomplete.",
        ));
    }
    Ok(entries)
}

pub fn extract(
    source: &Path,
    destination: &Path,
    key_paths: &[PathBuf],
    password: impl FnOnce() -> io::Result<Zeroizing<String>>,
) -> io::Result<usize> {
    let mut carrier = audio::open_for_recovery(source)?;
    let Some(header) = archive::read_hidewave_header(&mut carrier.file, &carrier.layout)? else {
        let mut legacy = crate::legacy::Legacy::open(carrier, key_paths, password)?;
        let entries = legacy.entries()?;
        return write_extracted(destination, &entries, |index, entry, target| {
            legacy.copy(index, entry, target)
        });
    };
    let mut decoder = Decoder::open(carrier, header, key_paths, None, password)?;
    let entries = authenticate(&mut decoder)?;
    decoder.rewind();
    if usize::from(read_count(&mut decoder)?) != entries.len() {
        return Err(invalid(
            "El archivo HideWave cambió durante la extracción.",
            "The HideWave archive changed during extraction.",
        ));
    }
    write_extracted(destination, &entries, |_, entry, target| {
        if read_entry(&mut decoder)? != *entry {
            return Err(invalid(
                "El archivo HideWave cambió durante la extracción.",
                "The HideWave archive changed during extraction.",
            ));
        }
        copy_exact(&mut decoder, target, entry.size)
    })
}

pub fn list(
    source: &Path,
    key_paths: &[PathBuf],
    password: impl FnOnce() -> io::Result<Zeroizing<String>>,
) -> io::Result<Vec<Entry>> {
    list_using(source, key_paths, None, password)
}

pub fn list_in_memory(
    source: &Path,
    key_paths: &[PathBuf],
    scratch: &mut [u8],
    password: impl FnOnce() -> io::Result<Zeroizing<String>>,
) -> io::Result<Vec<Entry>> {
    list_using(source, key_paths, Some(scratch), password)
}

fn list_using(
    source: &Path,
    key_paths: &[PathBuf],
    scratch: Option<&mut [u8]>,
    password: impl FnOnce() -> io::Result<Zeroizing<String>>,
) -> io::Result<Vec<Entry>> {
    let mut carrier = audio::open_for_recovery(source)?;
    match archive::read_hidewave_header(&mut carrier.file, &carrier.layout)? {
        Some(header) => authenticate(&mut Decoder::open(
            carrier, header, key_paths, scratch, password,
        )?),
        None => crate::legacy::Legacy::open(carrier, key_paths, password)?.entries(),
    }
}

/// Authenticate a HideWave archive and copy one entry into caller-managed memory.
pub fn read_preview(
    source: &Path,
    key_paths: &[PathBuf],
    entry: &Entry,
    output: &mut [u8],
    scratch: &mut [u8],
    password: impl FnOnce() -> io::Result<Zeroizing<String>>,
) -> io::Result<()> {
    if output.len() as u64 != entry.size || scratch.len() < PREVIEW_SCRATCH_BYTES {
        return Err(invalid(
            "El tamaño de los búferes del visor no coincide.",
            "The viewer buffer sizes do not match.",
        ));
    }
    let mut carrier = audio::open_for_recovery(source)?;
    let header =
        archive::read_hidewave_header(&mut carrier.file, &carrier.layout)?.ok_or_else(|| {
            invalid(
                "El visor privado requiere un archivo HideWave JAN1–JAN4.",
                "The private viewer requires a HideWave JAN1–JAN4 archive.",
            )
        })?;
    let mut decoder = Decoder::open(carrier, header, key_paths, Some(scratch), password)?;
    let entries = authenticate(&mut decoder)?;
    let index = entries
        .iter()
        .position(|candidate| candidate == entry)
        .ok_or_else(|| {
            invalid(
                "El archivo seleccionado ya no coincide con el contenido del audio.",
                "The selected file no longer matches the audio contents.",
            )
        })?;
    decoder.rewind();
    if usize::from(read_count(&mut decoder)?) != entries.len() {
        return Err(invalid(
            "El archivo HideWave cambió durante la vista previa.",
            "The HideWave archive changed during preview.",
        ));
    }
    for previous in &entries[..index] {
        if read_entry(&mut decoder)? != *previous {
            return Err(invalid(
                "El archivo HideWave cambió durante la vista previa.",
                "The HideWave archive changed during preview.",
            ));
        }
        decoder.skip(previous.size)?;
    }
    if read_entry(&mut decoder)? != *entry {
        return Err(invalid(
            "El archivo HideWave cambió durante la vista previa.",
            "The HideWave archive changed during preview.",
        ));
    }
    if let Err(error) = decoder.read_exact(output) {
        output.zeroize();
        return Err(error);
    }
    Ok(())
}

fn write_extracted(
    destination: &Path,
    entries: &[Entry],
    mut write: impl FnMut(usize, &Entry, &mut File) -> io::Result<()>,
) -> io::Result<usize> {
    let targets: Vec<_> = entries
        .iter()
        .map(|entry| destination.join(&entry.name))
        .collect();
    for target in &targets {
        check_target(target)?;
    }
    fs::create_dir_all(destination)?;

    let mut staged = Vec::with_capacity(entries.len());
    for (index, entry) in entries.iter().enumerate() {
        let mut scratch = NamedTempFile::new_in(destination)?;
        write(index, entry, scratch.as_file_mut())?;
        scratch.as_file().sync_all()?;
        staged.push(scratch.into_temp_path());
    }
    for (index, scratch) in staged.into_iter().enumerate() {
        if let Err(error) = scratch.persist_noclobber(&targets[index]) {
            for target in &targets[..index] {
                let _ = fs::remove_file(target);
            }
            return Err(error.error);
        }
    }
    Ok(entries.len())
}
