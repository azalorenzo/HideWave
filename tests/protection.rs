use std::fs;
use std::path::Path;
use std::process::Command;

use hidewave::archive::{Cipher, Quality};
use hidewave::{keys, protected_wav};
use zeroize::Zeroizing;

fn password() -> std::io::Result<Zeroizing<String>> {
    Ok(Zeroizing::new("clave de referencia".into()))
}

fn wav(path: &Path, pcm: &[u8]) {
    pcm_wav(path, pcm, hidewave::wav::SampleWidth::Bits16);
}

fn pcm_wav(path: &Path, pcm: &[u8], sample_width: hidewave::wav::SampleWidth) {
    let alignment = sample_width.bytes() as u16;
    let mut bytes = b"RIFF".to_vec();
    bytes.extend((36 + pcm.len() as u32).to_le_bytes());
    bytes.extend(b"WAVEfmt \x10\0\0\0\x01\0\x01\0");
    bytes.extend(44_100u32.to_le_bytes());
    bytes.extend((44_100 * u32::from(alignment)).to_le_bytes());
    bytes.extend(alignment.to_le_bytes());
    bytes.extend((sample_width.bits() as u16).to_le_bytes());
    bytes.extend(b"data");
    bytes.extend((pcm.len() as u32).to_le_bytes());
    bytes.extend(pcm);
    fs::write(path, bytes).unwrap();
}

fn hex_bytes(hex: &str) -> Vec<u8> {
    hex.as_bytes()
        .chunks_exact(2)
        .map(|pair| u8::from_str_radix(std::str::from_utf8(pair).unwrap(), 16).unwrap())
        .collect()
}

fn pack_reference(pcm: &mut Vec<u8>, bytes: &[u8], bits: usize) {
    for &byte in bytes {
        for group in (0..8).step_by(bits).rev() {
            let mask = ((1u16 << bits) - 1) as u8;
            pcm.extend([(byte >> group) & mask, 0]);
        }
    }
}

#[test]
fn reads_reference_archives_for_all_hidewave_formats() {
    // Known ciphertext produced independently before the migration, with a fixed salt and nonce.
    let cases = [
        (
            "JAN1",
            "",
            2,
            "4ce971f9a042ac6643e634f9daf3b646a68d316ef3a980dbfb8d24b203ec5f5c670f7982866418da924312ca363c0065012095dfa0",
        ),
        (
            "JAN2",
            "0001",
            2,
            "e291de89698cfe7714b01fab3aa6e00228efc0febd227f47cd05de5ab81d30b0d7a52d5b8f0bf0bd17f2ff74c451e8154ef2862304",
        ),
        (
            "JAN3",
            "0001",
            2,
            "2ef9422db1e3a29f96622cb2ed6cecedffc82b6b8f41d5a2466067d53caf10dafe9a6cc8eb12e8729ce3d322ac6221b297fa43d4db",
        ),
        (
            "JAN4",
            "00010204",
            4,
            "dc80f1ac934e3c80ff069e2a1618c81c7d55e313eb16a392da37e62ed64fa213b028477811fd982027c3f2eb110997f0abc499987f",
        ),
    ];
    let folder = tempfile::tempdir().unwrap();
    let key = folder.path().join("reference.key");
    fs::write(&key, (0..32).collect::<Vec<u8>>()).unwrap();
    for (format, extension, bits, ciphertext) in cases {
        let mut header = format.as_bytes().to_vec();
        header.extend(0..24);
        header.extend(37u64.to_be_bytes());
        header.extend(hex_bytes(extension));
        let mut pcm = Vec::new();
        pack_reference(&mut pcm, &header, 2);
        pack_reference(&mut pcm, &hex_bytes(ciphertext), bits);
        let source = folder.path().join(format!("{format}.wav"));
        let target = folder.path().join(format);
        wav(&source, &pcm);
        let keys = if extension.is_empty() {
            &[]
        } else {
            std::slice::from_ref(&key)
        };
        assert_eq!(
            protected_wav::extract(&source, &target, keys, password).unwrap(),
            1
        );
        assert_eq!(
            fs::read(target.join("example.txt")).unwrap(),
            b"known archive!"
        );
    }
}

#[test]
fn native_24_bit_wav_preserves_depth_and_round_trips_in_all_qualities() {
    use hidewave::{archive, audio, wav::SampleWidth};

    let folder = tempfile::tempdir().unwrap();
    let source = folder.path().join("carrier24.wav");
    let payload = folder.path().join("payload.bin");
    let original_pcm: Vec<_> = (0..360_000u32)
        .flat_map(|index| {
            let [a, b, c, _] = index.wrapping_mul(0x004f_61a3).to_le_bytes();
            [a, b, c]
        })
        .collect();
    let original_payload = vec![0x53; 70_000];
    pcm_wav(&source, &original_pcm, SampleWidth::Bits24);
    fs::write(&payload, &original_payload).unwrap();
    let carrier = audio::open(&source).unwrap();
    assert_eq!(carrier.layout.sample_width, SampleWidth::Bits24);

    for quality in Quality::ALL {
        let protected = folder.path().join(format!("{quality}.wav"));
        let recovered = folder.path().join(format!("{quality}-out"));
        assert_eq!(
            archive::capacity_for(&carrier.layout, quality),
            360_000 / quality.samples_per_byte() as u64
        );
        protected_wav::encode(
            &source,
            &protected,
            std::slice::from_ref(&payload),
            &[],
            quality,
            Cipher::Aes,
            password,
        )
        .unwrap();

        let output = audio::open_for_recovery(&protected).unwrap();
        assert_eq!(output.layout, carrier.layout);
        let actual = fs::read(&protected).unwrap();
        let samples = &actual[output.layout.start as usize..][..output.layout.size as usize];
        let changed_bits = ((1u16 << (8 / quality.samples_per_byte())) - 1) as u8;
        assert_ne!(samples, original_pcm);
        for (after, before) in samples.chunks_exact(3).zip(original_pcm.chunks_exact(3)) {
            assert_eq!(&after[1..], &before[1..]);
            assert_eq!(after[0] & !changed_bits, before[0] & !changed_bits);
        }
        assert_eq!(
            protected_wav::extract(&protected, &recovered, &[], password).unwrap(),
            1
        );
        assert_eq!(
            fs::read(recovered.join("payload.bin")).unwrap(),
            original_payload
        );
    }

    assert_eq!(
        &fs::read(&source).unwrap()[carrier.layout.start as usize..],
        original_pcm
    );
}

#[test]
fn rejects_tampering_wrong_credentials_and_existing_targets() {
    let folder = tempfile::tempdir().unwrap();
    let source = folder.path().join("carrier.wav");
    let payload = folder.path().join("example.txt");
    let output = folder.path().join("protected.wav");
    let key = folder.path().join("data.key");
    let key_paths = std::slice::from_ref(&key);
    keys::generate(key_paths, b"test events").unwrap();
    wav(&source, &vec![0; 700_000]);
    fs::write(&payload, vec![17; 140_000]).unwrap();
    let encode = || {
        protected_wav::encode(
            &source,
            &output,
            std::slice::from_ref(&payload),
            key_paths,
            Quality::Medium,
            Cipher::ChaCha,
            password,
        )
    };
    encode().unwrap();
    let mut bytes = fs::read(&output).unwrap();
    let listed = protected_wav::list(&output, key_paths, password).unwrap();
    let mut preview = vec![0; listed[0].size as usize];
    let mut scratch = vec![0xff; protected_wav::PREVIEW_SCRATCH_BYTES];
    protected_wav::read_preview(
        &output,
        key_paths,
        &listed[0],
        &mut preview,
        &mut scratch,
        password,
    )
    .unwrap();
    assert_eq!(preview, fs::read(&payload).unwrap());
    assert!(scratch.iter().all(|&byte| byte == 0));
    assert!(encode().is_err());
    assert_eq!(fs::read(&output).unwrap(), bytes);
    let rejected = folder.path().join("rejected");
    assert!(
        protected_wav::extract(&output, &rejected, key_paths, || Ok(Zeroizing::new(
            "incorrecta".into()
        )))
        .is_err()
    );
    let other_key = folder.path().join("different.key");
    keys::generate(std::slice::from_ref(&other_key), b"").unwrap();
    assert!(protected_wav::extract(&output, &rejected, &[other_key], password).is_err());
    assert!(!rejected.exists());
    fs::create_dir(&rejected).unwrap();
    let existing = rejected.join("example.txt");
    fs::write(&existing, b"conservar").unwrap();
    assert!(protected_wav::extract(&output, &rejected, key_paths, password).is_err());
    assert_eq!(fs::read(&existing).unwrap(), b"conservar");
    let corrupt = folder.path().join("altered.wav");
    bytes[44 + 40 * 8 + (65_536 + 16) * 4] ^= 1;
    fs::write(&corrupt, bytes).unwrap();
    let target = folder.path().join("corrupt-output");
    assert!(protected_wav::extract(&corrupt, &target, key_paths, password).is_err());
    assert!(!target.exists());
    preview.fill(0);
    assert!(
        protected_wav::read_preview(
            &corrupt,
            key_paths,
            &listed[0],
            &mut preview,
            &mut scratch,
            password
        )
        .is_err()
    );
    assert!(preview.iter().all(|&byte| byte == 0) && scratch.iter().all(|&byte| byte == 0));
}

#[test]
fn key_generation_keeps_existing_and_reserved_files_untouched() {
    let folder = tempfile::tempdir().unwrap();
    let allowed = folder.path().join("clave.xyz");
    for name in ["library.ddl", "shared.so.2", "mod.ko.xz", "passwd"] {
        let blocked = folder.path().join(name);
        assert!(keys::generate(&[allowed.clone(), blocked.clone()], b"").is_err());
        assert!(!allowed.exists() && !blocked.exists());
    }
    keys::generate(std::slice::from_ref(&allowed), b"").unwrap();
    let original = fs::read(&allowed).unwrap();
    assert_eq!(original.len(), 32);
    assert!(keys::generate(std::slice::from_ref(&allowed), b"").is_err());
    assert_eq!(fs::read(&allowed).unwrap(), original);
}

#[cfg(all(windows, feature = "desktop"))]
#[test]
fn image_files_and_metadata_round_trip_unchanged_in_all_qualities() {
    use image::{ExtendedColorType, ImageEncoder};

    let folder = tempfile::tempdir().unwrap();
    let carrier = folder.path().join("carrier.wav");
    wav(&carrier, &vec![0; 100_000]);
    let key = folder.path().join("work.key");
    let keys = std::slice::from_ref(&key);
    hidewave::keys::generate(keys, b"").unwrap();
    let rgba = [
        19, 115, 206, 119, 230, 60, 11, 255, 20, 40, 60, 0, 123, 10, 42, 255,
    ];
    let mut png = Vec::new();
    let mut jpg = Vec::new();
    let mut webp = Vec::new();
    image::codecs::png::PngEncoder::new(&mut png)
        .write_image(&rgba, 2, 2, ExtendedColorType::Rgba8)
        .unwrap();
    let exif = b"II\x2a\0\x08\0\0\0\x01\0\x12\x01\x03\0\x01\0\0\0\x06\0\0\0\0\0\0\0";
    let mut jpeg = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpg, 95);
    jpeg.set_exif_metadata(exif.to_vec()).unwrap();
    jpeg.write_image(
        &[19, 115, 206, 230, 60, 11, 20, 40, 60, 123, 10, 42],
        2,
        2,
        ExtendedColorType::Rgb8,
    )
    .unwrap();
    image::codecs::webp::WebPEncoder::new_lossless(&mut webp)
        .write_image(&rgba, 2, 2, ExtendedColorType::Rgba8)
        .unwrap();
    let cases = [
        ("picture.png", png),
        ("picture.jpg", jpg),
        ("picture.webp", webp),
    ];
    let paths: Vec<_> = cases
        .iter()
        .map(|(name, bytes)| {
            let path = folder.path().join(name);
            fs::write(&path, bytes).unwrap();
            path
        })
        .collect();

    for quality in Quality::ALL {
        let output = folder.path().join(format!("{quality}.wav"));
        let extracted = folder.path().join(quality.to_string());
        protected_wav::encode(
            &carrier,
            &output,
            &paths,
            keys,
            quality,
            Cipher::Aes,
            password,
        )
        .unwrap();
        assert_eq!(
            protected_wav::extract(&output, &extracted, keys, password).unwrap(),
            3
        );
        let entries = protected_wav::list(&output, keys, password).unwrap();
        for ((name, original), entry) in cases.iter().zip(&entries) {
            assert_eq!(fs::read(folder.path().join(name)).unwrap(), *original);
            assert_eq!(fs::read(extracted.join(name)).unwrap(), *original);
            let mut raw = vec![0; entry.size as usize];
            let mut scratch = vec![0; protected_wav::PREVIEW_SCRATCH_BYTES];
            protected_wav::read_preview(&output, keys, entry, &mut raw, &mut scratch, password)
                .unwrap();
            assert_eq!(&raw, original);
        }
    }
}

#[test]
fn mp3_carrier_is_converted_and_preserved() {
    let available = Command::new("ffprobe")
        .arg("-version")
        .output()
        .is_ok_and(|out| out.status.success());
    let encoder = Command::new("ffmpeg")
        .args(["-hide_banner", "-encoders"])
        .output()
        .is_ok_and(|out| {
            out.status.success() && String::from_utf8_lossy(&out.stdout).contains("libmp3lame")
        });
    if !available || !encoder {
        eprintln!(
            "Prueba MP3 omitida: faltan las herramientas para generar el portador de prueba."
        );
        return;
    }
    let folder = tempfile::tempdir().unwrap();
    let source = folder.path().join("carrier.wav");
    let portador = folder.path().join("portador Á.mp3");
    let payload = folder.path().join("documento.txt");
    let output = folder.path().join("protegido.flac");
    let target = folder.path().join("recuperado");
    wav(&source, &vec![0; 100_000]);
    let conversion = Command::new("ffmpeg")
        .args(["-nostdin", "-v", "error", "-i"])
        .arg(&source)
        .args(["-c:a", "libmp3lame"])
        .arg(&portador)
        .output()
        .unwrap();
    assert!(
        conversion.status.success(),
        "{}",
        String::from_utf8_lossy(&conversion.stderr)
    );
    let original = fs::read(&portador).unwrap();
    let carrier = hidewave::audio::open(&portador).unwrap();
    assert!(carrier.is_mp3());
    assert_eq!(carrier.layout.size, 100_000);
    assert_eq!(carrier.layout.sample_rate, 44100);
    assert_eq!(carrier.layout.channels, 1);
    fs::write(&payload, b"contenido exacto de prueba").unwrap();
    let write = |destination: &Path| {
        protected_wav::encode(
            &portador,
            destination,
            std::slice::from_ref(&payload),
            &[],
            Quality::Medium,
            Cipher::Aes,
            password,
        )
    };
    let forbidden = folder.path().join("protegido.mp3");
    assert!(
        write(&forbidden)
            .unwrap_err()
            .to_string()
            .contains("solo se admite como portador")
    );
    assert!(!forbidden.exists());
    assert!(
        protected_wav::list(&portador, &[], password)
            .unwrap_err()
            .to_string()
            .contains("Para recuperar archivos")
    );
    write(&output).unwrap();
    assert_eq!(
        protected_wav::extract(&output, &target, &[], password).unwrap(),
        1
    );
    assert_eq!(
        fs::read(target.join("documento.txt")).unwrap(),
        fs::read(&payload).unwrap()
    );
    assert_eq!(fs::read(&portador).unwrap(), original);
}
