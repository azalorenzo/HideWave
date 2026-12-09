use crate::messages::Message;
use crate::{localized, tr};
use std::env;
use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::{self, Path, PathBuf};
use std::process::{Command, Stdio};

use tempfile::{NamedTempFile, TempDir, TempPath};

use crate::wav::{self, Layout, SampleWidth, invalid};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Format {
    Wav,
    Flac,
    Ape,
    Mp3,
}

impl Format {
    fn from_extension(path: &Path) -> Option<Self> {
        match path.extension()?.to_str()?.to_ascii_lowercase().as_str() {
            "wav" => Some(Self::Wav),
            "flac" => Some(Self::Flac),
            "ape" => Some(Self::Ape),
            "mp3" => Some(Self::Mp3),
            _ => None,
        }
    }

    fn from_signature(file: &mut File) -> io::Result<Option<Self>> {
        let mut signature = [0; 4];
        match file.read_exact(&mut signature) {
            Ok(()) => Ok(match &signature {
                b"RIFF" | b"RF64" => Some(Self::Wav),
                b"fLaC" => Some(Self::Flac),
                b"MAC " => Some(Self::Ape),
                _ => None,
            }),
            Err(error) if error.kind() == io::ErrorKind::UnexpectedEof => Ok(None),
            Err(error) => Err(error),
        }
    }

    pub(crate) fn for_output(path: &Path) -> io::Result<Self> {
        match Self::from_extension(path) {
            Some(Self::Mp3) => Err(invalid(localized!(audio.mp3_input_only))),
            Some(format) => Ok(format),
            None => Err(invalid(localized!(audio.unsupported_output_extension))),
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::Wav => "wav",
            Self::Flac => "flac",
            Self::Ape => "ape",
            Self::Mp3 => "mp3",
        }
    }
}

pub struct Carrier {
    pub file: File,
    pub layout: Layout,
    format: Format,
    _scratch: Option<TempDir>,
}

impl Carrier {
    pub fn is_mp3(&self) -> bool {
        self.format == Format::Mp3
    }
}

#[derive(PartialEq, Eq)]
enum OpenMode {
    Preview,
    Encode,
    Recover,
}

pub fn open(path: &Path) -> io::Result<Carrier> {
    open_carrier(path, OpenMode::Preview)
}

pub(crate) fn open_for_encoding(path: &Path) -> io::Result<Carrier> {
    open_carrier(path, OpenMode::Encode)
}

pub fn open_for_recovery(path: &Path) -> io::Result<Carrier> {
    open_carrier(path, OpenMode::Recover)
}

fn open_carrier(source: &Path, mode: OpenMode) -> io::Result<Carrier> {
    let mut file = File::open(source)?;
    let format = Format::from_signature(&mut file)?
        .or_else(|| Format::from_extension(source))
        .ok_or_else(|| invalid(localized!(audio.unsupported_input_format)))?;
    if mode == OpenMode::Recover && format == Format::Mp3 {
        return Err(invalid(localized!(audio.protected_input_required)));
    }
    if format == Format::Wav {
        let layout = wav::layout(&mut file)?;
        return Ok(Carrier {
            file,
            layout,
            format,
            _scratch: None,
        });
    }
    drop(file);

    let input = path::absolute(source)?;
    let (channels, sample_rate, sample_width) = probe(&input, format)?;
    let scratch = tempfile::tempdir()?;
    let wav_source = mode == OpenMode::Encode;
    let target = scratch.path().join(if wav_source {
        "carrier.wav"
    } else {
        "carrier.pcm"
    });
    let (codec, raw_format) = match sample_width {
        SampleWidth::Bits16 => ("pcm_s16le", "s16le"),
        SampleWidth::Bits24 => ("pcm_s24le", "s24le"),
    };
    let mut ffmpeg = ffmpeg();
    ffmpeg
        .args(["-protocol_whitelist", "file", "-f", format.name(), "-i"])
        .arg(input)
        .args(["-map", "0:a:0", "-c:a", codec]);
    if wav_source {
        ffmpeg.args(["-f", "wav", "-rf64", "auto"]);
    } else {
        ffmpeg.args(["-f", raw_format]);
    }
    run(ffmpeg.arg(&target), localized!(audio.decode_audio))?;
    let mut file = File::open(target)?;
    let layout = if wav_source {
        wav::layout(&mut file)?
    } else {
        let size = file.metadata()?.len();
        if size % (u64::from(channels) * sample_width.bytes() as u64) != 0 {
            return Err(invalid(localized!(audio.incomplete_audio_frame)));
        }
        Layout {
            start: 0,
            size,
            sample_rate,
            channels,
            sample_width,
        }
    };
    if layout.channels != channels
        || layout.sample_rate != sample_rate
        || layout.sample_width != sample_width
    {
        return Err(invalid(localized!(audio.decoded_layout_changed)));
    }
    Ok(Carrier {
        file,
        layout,
        format,
        _scratch: Some(scratch),
    })
}

fn probe(input: &Path, format: Format) -> io::Result<(u16, u32, SampleWidth)> {
    let result = run(
        Command::new("ffprobe")
            .args([
                "-v",
                "error",
                "-protocol_whitelist",
                "file",
                "-f",
                format.name(),
                "-i",
            ])
            .arg(input)
            .args([
                "-select_streams",
                "a:0",
                "-show_entries",
                "stream=codec_name,bits_per_raw_sample,bits_per_sample,sample_rate,channels",
                "-of",
                "default=noprint_wrappers=1",
            ]),
        localized!(audio.read_sample_format),
    )?;
    let value = |key| {
        result
            .lines()
            .filter_map(|line| line.split_once('='))
            .find(|(name, _)| *name == key)
            .map(|(_, value)| value.trim())
    };
    if value("codec_name") != Some(format.name()) {
        return Err(invalid(localized!(audio.audio_track_missing)));
    }
    let bits = value("bits_per_raw_sample")
        .and_then(|bits| bits.parse::<u16>().ok())
        .filter(|bits| *bits > 0)
        .or_else(|| value("bits_per_sample").and_then(|bits| bits.parse().ok()));
    let sample_width = if format == Format::Mp3 {
        SampleWidth::Bits16
    } else {
        bits.and_then(SampleWidth::from_bits)
            .ok_or_else(|| invalid(localized!(audio.unsupported_bit_depth)))?
    };
    let channels = value("channels")
        .and_then(|count| count.parse::<u16>().ok())
        .filter(|n| *n != 0);
    let rate = value("sample_rate")
        .and_then(|rate| rate.parse::<u32>().ok())
        .filter(|n| *n != 0);
    channels
        .zip(rate)
        .map(|(channels, rate)| (channels, rate, sample_width))
        .ok_or_else(|| invalid(localized!(audio.unknown_sample_layout)))
}

fn ffmpeg() -> Command {
    let mut command = Command::new("ffmpeg");
    command.args(["-nostdin", "-v", "error", "-xerror", "-n"]);
    command
}

fn run(command: &mut Command, action: Message) -> io::Result<String> {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x08000000); // CREATE_NO_WINDOW
    }
    let name = command.get_program().to_string_lossy().into_owned();
    let result = command.stdin(Stdio::null()).output().map_err(|error| {
        if error.kind() == io::ErrorKind::NotFound {
            action
                .map_text(|lang, action| {
                    tr!(lang, audio.tool_missing, name = name, action = action)
                })
                .error(error.kind())
        } else {
            error
        }
    })?;
    if !result.status.success() {
        let bytes = if result.stderr.is_empty() {
            &result.stdout
        } else {
            &result.stderr
        };
        let report = if bytes.first_chunk::<2>() == Some(&[0xff, 0xfe]) || bytes.get(1) == Some(&0)
        {
            let words: Vec<_> = bytes
                .chunks_exact(2)
                .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
                .collect();
            String::from_utf16_lossy(&words)
        } else {
            String::from_utf8_lossy(bytes).into_owned()
        };
        let report = report.trim_matches(|ch: char| ch.is_whitespace() || ch == '\u{feff}');
        let start = report
            .char_indices()
            .rev()
            .nth(699)
            .map_or(0, |(index, _)| index);
        let detail = &report[start..];
        return Err(action
            .map_text(|lang, action| {
                tr!(
                    lang,
                    audio.tool_failed,
                    name = name,
                    action = action,
                    detail = detail
                )
                .trim_end()
                .to_owned()
            })
            .error(io::ErrorKind::Other));
    }
    Ok(String::from_utf8_lossy(&result.stdout).into_owned())
}

fn ape_encoder() -> io::Result<PathBuf> {
    if let Some(path) = env::var_os("HIDEWAVE_MAC").filter(|path| !path.is_empty()) {
        return Ok(path.into());
    }
    let binary = if cfg!(windows) { "MAC.exe" } else { "mac" };
    let executable = env::current_exe()?;
    let beside_exe = executable.parent().map(|dir| dir.join(binary));
    let development = executable
        .ancestors()
        .find(|dir| dir.join("Cargo.toml").is_file())
        .map(|dir| dir.join(".tools/monkeys-audio").join(binary));
    let installed = ["ProgramFiles", "ProgramFiles(x86)"]
        .into_iter()
        .filter_map(|var| {
            env::var_os(var).map(|folder| PathBuf::from(folder).join("Monkey's Audio").join(binary))
        });
    let on_path = env::var_os("PATH")
        .into_iter()
        .flat_map(|paths| env::split_paths(&paths).collect::<Vec<_>>())
        .filter(|dir| dir.is_absolute())
        .map(|dir| dir.join(binary));
    beside_exe
        .into_iter()
        .chain(development)
        .chain(on_path)
        .chain(installed)
        .find(|path| path.is_file())
        .ok_or_else(|| invalid(localized!(audio.ape_encoder_missing)))
}

pub(crate) fn publish(
    mut draft: NamedTempFile,
    destination: &Path,
    format: Format,
    sample_width: SampleWidth,
) -> io::Result<()> {
    if format == Format::Wav {
        draft.as_file().sync_all()?;
        return draft
            .persist_noclobber(destination)
            .map(|_| ())
            .map_err(|error| error.error);
    }
    let parent = draft
        .path()
        .parent()
        .ok_or_else(|| invalid(localized!(audio.temporary_folder_missing)))?;
    let scratch = tempfile::tempdir_in(parent)?;
    let output = scratch.path().join(format!("protected.{}", format.name()));
    match format {
        Format::Flac => {
            let mut command = ffmpeg();
            command
                .args(["-protocol_whitelist", "file", "-i"])
                .arg(draft.path())
                .args(["-map", "0:a:0", "-c:a", "flac", "-f", "flac"]);
            if sample_width == SampleWidth::Bits24 {
                command.args(["-sample_fmt", "s32", "-bits_per_raw_sample", "24"]);
            }
            run(command.arg(&output), localized!(audio.save_flac))?
        }
        Format::Ape => run(
            Command::new(ape_encoder()?)
                .arg(draft.path())
                .arg(&output)
                .arg("-c2000"),
            localized!(audio.save_ape),
        )?,
        _ => unreachable!("Solo se comprimen salidas FLAC y APE"),
    };
    if Format::from_signature(&mut File::open(&output)?)? != Some(format) {
        return Err(invalid(localized!(audio.unexpected_encoder_output)));
    }
    verify_samples(draft.as_file_mut(), open(&output)?)?;
    File::options().write(true).open(&output)?.sync_all()?;
    TempPath::try_from_path(output)?
        .persist_noclobber(destination)
        .map_err(|error| error.error)
}

fn verify_samples(expected: &mut File, mut actual: Carrier) -> io::Result<()> {
    let layout = wav::layout(expected)?;
    if (
        layout.size,
        layout.channels,
        layout.sample_rate,
        layout.sample_width,
    ) != (
        actual.layout.size,
        actual.layout.channels,
        actual.layout.sample_rate,
        actual.layout.sample_width,
    ) {
        return Err(invalid(localized!(audio.compressed_layout_changed)));
    }
    expected.seek(SeekFrom::Start(layout.start))?;
    actual.file.seek(SeekFrom::Start(actual.layout.start))?;
    let mut left = layout.size;
    let mut a = vec![0; 1024 * 1024];
    let mut b = vec![0; a.len()];
    while left != 0 {
        let count = left.min(a.len() as u64) as usize;
        expected.read_exact(&mut a[..count])?;
        actual.file.read_exact(&mut b[..count])?;
        if a[..count] != b[..count] {
            return Err(invalid(localized!(audio.compressed_samples_changed)));
        }
        left -= count as u64;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn verification_rejects_changed_samples_of_the_same_size() {
        let mut expected = tempfile::tempfile().unwrap();
        expected.write_all(b"RIFF\x28\0\0\0WAVEfmt \x10\0\0\0\x01\0\x01\0\x44\xac\0\0\x88\x58\x01\0\x02\0\x10\0data\x04\0\0\0\x01\0\x02\0").unwrap();
        let raw = |samples: &[u8]| {
            let mut file = tempfile::tempfile().unwrap();
            file.write_all(samples).unwrap();
            Carrier {
                file,
                layout: Layout {
                    start: 0,
                    size: 4,
                    channels: 1,
                    sample_rate: 44100,
                    sample_width: SampleWidth::Bits16,
                },
                format: Format::Wav,
                _scratch: None,
            }
        };
        verify_samples(&mut expected, raw(&[1, 0, 2, 0])).unwrap();
        let error = verify_samples(&mut expected, raw(&[1, 0, 3, 0])).unwrap_err();
        assert!(error.to_string().contains("alteró las muestras"));
        assert!(
            Message::from_error(error)
                .text(crate::messages::Language::English)
                .contains("changed the protected WAV samples")
        );
    }
}
