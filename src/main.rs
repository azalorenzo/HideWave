use std::ffi::OsString;
use std::fs;
use std::io::{self, IsTerminal};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use hidewave::archive::{self, Cipher, Quality};
use hidewave::protected_wav;
use hidewave::wav;
use hidewave::{audio, keys};
use zeroize::Zeroizing;

const USAGE: &str = "Portadores: WAV, FLAC, APE y MP3. Salida protegida: WAV, FLAC o APE.\n\n  hidewave inspect <audio>\n  hidewave capacity <audio> \
    [--quality high|medium|low] [--cipher aes-gcm|chacha20-poly1305] [--keyed] [--] [archivos...]\n  \
    hidewave encode <portador> -o <audio-protegido> [--quality CALIDAD] [--cipher CIFRADO] \
    [--key-file LLAVE] [--password-stdin] [--] <archivos...>\n  \
    hidewave list <audio-protegido> [--key-file LLAVE] [--password-stdin]\n  \
    hidewave extract <audio-protegido> -o <carpeta> [--key-file LLAVE] [--password-stdin]\n  \
    hidewave keygen -o <llave> [-o <otra-llave>]";

fn bad_argument(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, message)
}

fn option_value(args: &mut impl Iterator<Item = OsString>) -> io::Result<String> {
    args.next()
        .and_then(|value| value.into_string().ok())
        .ok_or_else(|| bad_argument("Falta el valor de la opción."))
}

fn selection_info(path: &Path) -> io::Result<(usize, u64)> {
    let name = path
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or_else(|| bad_argument("Se requiere un nombre de archivo UTF-8 válido."))?;
    let metadata = fs::metadata(path)?;
    if !metadata.is_file() {
        return Err(bad_argument(
            "La selección debe contener archivos regulares.",
        ));
    }
    Ok((name.len(), metadata.len()))
}

fn inspect(carrier: &mut audio::Carrier) -> io::Result<()> {
    let layout = &carrier.layout;
    println!(
        "PCM: {} bytes, {} Hz, {} canal(es), {} bits",
        layout.size,
        layout.sample_rate,
        layout.channels,
        layout.sample_width.bits()
    );
    for quality in Quality::ALL {
        println!(
            "Capacidad bruta {quality}: {} bytes",
            archive::capacity_for(layout, quality)
        );
    }
    if carrier.is_mp3() {
        println!("MP3 decodificado a PCM. Guarda el audio protegido en WAV, FLAC o APE.");
        return Ok(());
    }
    let details = archive::inspect(&mut carrier.file, layout)?;
    if let Some(details) = details {
        println!(
            "Formato: {}\nCalidad: {}\nArchivos llave: {}",
            details.format, details.quality, details.key_count
        );
        println!(
            "Contraseña: {}",
            if details.encrypted {
                "requerida"
            } else {
                "ninguna"
            }
        );
        if let Some(cipher) = details.cipher {
            println!("Cifrado: {cipher}");
        }
    } else {
        println!("Formato: sin cabecera HideWave o DeepSound");
    }
    Ok(())
}

fn capacity(layout: &wav::Layout, mut args: impl Iterator<Item = OsString>) -> io::Result<()> {
    let mut quality = Quality::Medium;
    let mut cipher = Cipher::Aes;
    let mut keyed = false;
    let mut files = Vec::new();
    while let Some(arg) = args.next() {
        match arg.to_str() {
            Some("--quality") => quality = option_value(&mut args)?.parse()?,
            Some("--cipher") => cipher = option_value(&mut args)?.parse()?,
            Some("--keyed") => keyed = true,
            Some("--") => {
                files.extend(args.map(PathBuf::from));
                break;
            }
            Some(option) if option.starts_with('-') => {
                return Err(bad_argument("Opción no reconocida."));
            }
            _ => files.push(PathBuf::from(arg)),
        }
    }
    let gross = archive::capacity_for(layout, quality);
    println!("Calidad: {quality}\nCapacidad bruta: {gross} bytes");
    if !files.is_empty() {
        let selection = files
            .iter()
            .map(|path| selection_info(path))
            .collect::<io::Result<Vec<_>>>()?;
        let occupied = archive::occupied_bytes(&selection, quality, cipher, keyed)?;
        println!("Ocupado: {occupied} bytes");
        let remaining = gross.checked_sub(occupied).ok_or_else(|| {
            bad_argument(&format!(
                "La selección excede la capacidad por {} bytes.",
                occupied - gross
            ))
        })?;
        println!("Libre: {remaining} bytes");
    }
    Ok(())
}

fn path_value(args: &mut impl Iterator<Item = OsString>) -> io::Result<PathBuf> {
    args.next()
        .map(PathBuf::from)
        .ok_or_else(|| bad_argument("Falta la ruta de la opción."))
}

fn read_password(from_stdin: bool) -> io::Result<Zeroizing<String>> {
    if from_stdin {
        let mut password = Zeroizing::new(String::new());
        if io::stdin().is_terminal() || io::stdin().read_line(&mut password)? == 0 {
            return Err(bad_argument(
                "Proporciona la contraseña mediante una entrada redirigida.",
            ));
        }
        let length = password.trim_end_matches(['\r', '\n']).len();
        password.truncate(length);
        Ok(password)
    } else if io::stdin().is_terminal() {
        rpassword::prompt_password("Contraseña: ").map(Zeroizing::new)
    } else {
        Err(bad_argument(
            "Usa una terminal o --password-stdin para la contraseña.",
        ))
    }
}

fn protected_command(
    command: &str,
    source: &Path,
    mut args: impl Iterator<Item = OsString>,
) -> io::Result<()> {
    let encoding = command == "encode";
    let mut output = None;
    let mut keys = Vec::new();
    let mut payload = Vec::new();
    let mut quality = Quality::Medium;
    let mut cipher = Cipher::Aes;
    let mut from_stdin = false;
    while let Some(arg) = args.next() {
        match arg.to_str() {
            Some("-o" | "--output") if command != "list" && output.is_none() => {
                output = Some(path_value(&mut args)?)
            }
            Some("--key-file") => keys.push(path_value(&mut args)?),
            Some("--password-stdin") => from_stdin = true,
            Some("--quality") if encoding => quality = option_value(&mut args)?.parse()?,
            Some("--cipher") if encoding => cipher = option_value(&mut args)?.parse()?,
            Some("--") if encoding => {
                payload.extend(args.map(PathBuf::from));
                break;
            }
            Some(option) if option.starts_with('-') => return Err(bad_argument(USAGE)),
            _ if encoding => payload.push(PathBuf::from(arg)),
            _ => return Err(bad_argument(USAGE)),
        }
    }
    if command == "list" {
        for entry in protected_wav::list(source, &keys, || read_password(from_stdin))? {
            println!("{}\t{} bytes", entry.name, entry.size);
        }
        return Ok(());
    }
    let destination = output.ok_or_else(|| bad_argument("Indica el destino con -o."))?;
    if encoding {
        protected_wav::encode(
            source,
            &destination,
            &payload,
            &keys,
            quality,
            cipher,
            || read_password(from_stdin),
        )?;
        println!("Audio guardado: {}", destination.display());
    } else {
        let count =
            protected_wav::extract(source, &destination, &keys, || read_password(from_stdin))?;
        println!("Archivos extraídos: {count}");
    }
    Ok(())
}

fn run() -> io::Result<()> {
    let mut args = std::env::args_os().skip(1);
    let Some(command) = args.next() else {
        println!("{USAGE}");
        return Ok(());
    };
    let command = match command.to_str() {
        Some("-h" | "--help") => {
            println!("{USAGE}");
            return Ok(());
        }
        Some(command @ ("inspect" | "capacity" | "encode" | "extract" | "list" | "keygen")) => {
            command
        }
        _ => return Err(bad_argument(USAGE)),
    };
    if command == "keygen" {
        let mut paths = Vec::new();
        while let Some(arg) = args.next() {
            if !matches!(arg.to_str(), Some("-o" | "--output")) {
                return Err(bad_argument(USAGE));
            }
            paths.push(path_value(&mut args)?);
        }
        keys::generate(&paths, &[])?;
        println!("Llaves guardadas: {}", paths.len());
        return Ok(());
    }
    let path = args.next().ok_or_else(|| bad_argument(USAGE))?;
    if matches!(command, "encode" | "extract" | "list") {
        return protected_command(command, Path::new(&path), args);
    }
    let mut carrier = audio::open(Path::new(&path))?;
    if command == "capacity" {
        capacity(&carrier.layout, args)
    } else if args.next().is_some() {
        Err(bad_argument(USAGE))
    } else {
        inspect(&mut carrier)
    }
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("HideWave: {error}");
            ExitCode::FAILURE
        }
    }
}
