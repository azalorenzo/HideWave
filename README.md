# HideWave

**English** · [Español](README.es.md)

HideWave is an audio steganography tool that hides files inside audio and recovers them with a password and any key files you used. It includes a Windows desktop app and a command-line tool. HideWave creates a separate protected audio file and preserves the original carrier.

<a name="ejecutar-en-windows"></a>

## Run on Windows

Download the Windows x64 executable you want from **Assets** on [GitHub Releases](https://github.com/azalorenzo/HideWave/releases/latest).

- Double-click **`hidewave-desktop.exe`** to open the desktop app.
- Run **`hidewave.exe`** from PowerShell. Open a terminal in the download folder and run `.\hidewave.exe --help` to see the available commands.

Rust and Cargo are required only when building from source. To open and save WAV files, you can use either executable on its own. The other formats require the tools listed below, whether you download HideWave or build it yourself.

| Operation | Additional requirements |
| --- | --- |
| Open and save WAV | None |
| Open FLAC, APE, or MP3 | `ffmpeg` and `ffprobe` on `PATH` |
| Save FLAC | `ffmpeg` and `ffprobe` on `PATH` |
| Save APE | `ffmpeg`, `ffprobe`, and Monkey’s Audio’s `MAC.exe` |

### Install FFmpeg and FFprobe from PowerShell

The Windows FFmpeg package includes both **`ffmpeg.exe` and `ffprobe.exe`**. HideWave uses FFprobe to read the audio format, channel count, and bit depth, and FFmpeg to decode audio or save it as FLAC.

Check whether PowerShell can already find both tools.

```powershell
Get-Command ffmpeg.exe, ffprobe.exe -ErrorAction SilentlyContinue |
    Select-Object Name, Source
```

If both tools appear with their paths, you can use them now. If either is missing, install the package with WinGet. If PowerShell cannot find `winget`, install or update **App Installer** from the Microsoft Store, then reopen PowerShell. [Microsoft’s WinGet guide](https://learn.microsoft.com/en-us/windows/package-manager/winget/)

```powershell
winget install --id Gyan.FFmpeg --exact --source winget
```

Open a new PowerShell window to load the updated `PATH`. Check that both commands report a version. If HideWave was open, restart it.

```powershell
ffmpeg -version
ffprobe -version
```

To work without external audio tools, open a WAV carrier and select **WAV** under **Output format**. The desktop app defaults to **FLAC**.

### Install Monkey’s Audio from PowerShell

Exporting APE requires Monkey’s Audio in addition to FFmpeg. Opening an APE file only requires FFmpeg and FFprobe.

On Windows x64, run this block to download and open the official installer. Use the default installation folder so HideWave can locate `MAC.exe` automatically. If you are installing Monkey’s Audio on Windows ARM64, select the ARM64 installer from its official download page. [Monkey’s Audio downloads](https://monkeysaudio.com/download.html)

```powershell
& {
    $monkeysAudioSetup = Join-Path $env:TEMP 'monkeys-audio-x64-setup.exe'
    Invoke-WebRequest -Uri 'https://monkeysaudio.com/x64' -OutFile $monkeysAudioSetup -UseBasicParsing -ErrorAction Stop
    Start-Process -FilePath $monkeysAudioSetup -Wait
}
```

Check whether `MAC.exe` is in the default location. If this returns `True`, HideWave can find it even if it is outside `PATH`.

```powershell
Test-Path -LiteralPath (Join-Path $env:ProgramFiles "Monkey's Audio\MAC.exe") -PathType Leaf
```

If you installed Monkey’s Audio in a different folder, set the full path to `MAC.exe` and launch HideWave from the same PowerShell window.

```powershell
# Replace this example with the path to your MAC.exe.
$env:HIDEWAVE_MAC = 'D:\Applications\Monkey''s Audio\MAC.exe'

# Run from the folder where you downloaded HideWave.
.\hidewave-desktop.exe

# If you built HideWave, run this from the project root.
# .\target\release\hidewave-desktop.exe
```

## Build from source

1. Install [stable Rust with rustup](https://rust-lang.org/tools/install/). This includes Cargo, which builds the project and downloads its dependencies.
2. If you use the standard Windows MSVC toolchain, install the Visual Studio Build Tools. In the installer, select **Desktop development with C++** with the MSVC compiler and the Windows SDK. [Set up Rust with MSVC](https://rust-lang.github.io/rustup/installation/windows-msvc.html)
3. Download the source or clone it with Git. Build in release mode from the directory containing `Cargo.toml`.

```powershell
git clone https://github.com/azalorenzo/HideWave.git
cd HideWave
cargo build --release --locked --features desktop
```

Cargo places both executables in `target\release`.

```powershell
.\target\release\hidewave-desktop.exe
.\target\release\hidewave.exe --help
```

To build only the CLI, run `cargo build --release --locked --bin hidewave`. The tests verify that recovery returns the original file bytes and that protected audio from earlier versions remains readable.

```powershell
cargo test --locked --features desktop
```

## Hide and recover files

### Hide files

1. Open **Hide files** and select a carrier audio file or drop it onto the window.
2. Add the files you want to hide and check the available space under **Capacity**. The Windows file picker calculates how much space your selection needs and warns you if it exceeds the limit.
3. In **Security and export**, choose the cipher and output format and add any key files you want to use. The defaults are **Medium** quality, **AES-256-GCM**, and **FLAC** output. Choose **WAV** as the output format if you want to work with WAV only.
4. Click **Save protected audio…**, enter and confirm a password of at least eight characters, then choose where to save the result.

### Recover files

1. Open **Recover files** and select the protected audio you saved.
2. If you used key files, add an intact copy of each one.
3. Click **View files** to list what is inside or **Extract files…** to save the files to a folder. Enter the original password when prompted.

On Windows, select **View image** to open a supported PNG, JPEG, or WebP image from the file list. The private viewer supports up to 16 MiB and 12 megapixels per image and displays it without writing an image file to disk.

### Use the command line

Open PowerShell to run `hidewave.exe`. If you downloaded the executable, open PowerShell in the download folder and run `.\hidewave.exe --help` to see the available commands. If you built HideWave, run the following examples from the project root.

```powershell
$hidewave = '.\target\release\hidewave.exe'
& $hidewave --help

# Show the audio format and capacity for each quality setting.
& $hidewave inspect '.\carrier.wav'

# Check whether the file fits at the selected quality.
& $hidewave capacity '.\carrier.wav' --quality medium -- '.\document.pdf'

# Hide a file and save the resulting audio.
& $hidewave encode '.\carrier.wav' -o '.\protected.wav' -- '.\document.pdf'

# List or extract the files stored in the audio.
& $hidewave list '.\protected.wav'
& $hidewave extract '.\protected.wav' -o '.\recovered'
```

Replace the sample paths with your own. If you downloaded the executable, set `$hidewave = '.\hidewave.exe'`. The output filename extension selects the format for `encode`. Use `.wav`, `.flac`, or `.ape`. To hide multiple files, list them after `--`. The CLI prompts for a password when needed and hides what you type.

To use a key file, generate one and pass the same file when encoding, listing, and extracting.

```powershell
& $hidewave keygen -o '.\backup.key'
& $hidewave encode '.\carrier.wav' -o '.\protected-with-key.wav' --key-file '.\backup.key' -- '.\document.pdf'
& $hidewave list '.\protected-with-key.wav' --key-file '.\backup.key'
& $hidewave extract '.\protected-with-key.wav' -o '.\recovered-with-key' --key-file '.\backup.key'
```

Repeat `--key-file` for each key file. To include the overhead of key files when estimating capacity, pass `--keyed` to `capacity`.

## Formats, bit depth, and capacity

| Format | Carrier input | Protected output |
| --- | --- | --- |
| WAV | 16-bit or 24-bit integer PCM | Yes |
| FLAC | 16 or 24 bits per sample | Yes |
| APE | 16 or 24 bits per sample | Yes |
| MP3 | Decoded to 16-bit PCM before embedding | — |

HideWave preserves the bit depth of 16-bit and 24-bit carriers. For 24-bit WAV, use PCM with three bytes per sample. HideWave accepts MP3 as input by decoding it to PCM. Encoding the protected result as MP3 could alter the sample bits that hold the hidden data. When sharing protected audio, send it as saved and avoid converting, trimming, or normalizing it.

Capacity depends on the number of available samples. Longer audio, higher sample rates, and more channels can provide more space. At the same sample count and quality, 16-bit and 24-bit carriers offer the same capacity. Headers, file names, and authentication tags use some of that space.

| Quality | Bits used per sample | Gross capacity for 1 minute of 44.1 kHz stereo audio |
| --- | ---: | ---: |
| High | 2 | ≈ 1.32 MB |
| Medium | 4 | ≈ 2.65 MB |
| Low | 8 | ≈ 5.29 MB |

High quality makes smaller changes to the samples. Low quality offers more space and can introduce audible noise. All three modes recover hidden files byte for byte. Carrier samples must fit in the RIFF/WAV container smaller than 4 GiB that HideWave uses during processing.

## Encryption and key files

HideWave encrypts file names and contents with **AES-256-GCM** or **ChaCha20-Poly1305**. Both ciphers also check data integrity. HideWave uses **Argon2id** to derive an encryption key from the password, a random **cryptographic salt**, and the contents of any key files you use. With a fresh salt for each protected audio, the same password produces different encryption keys.

HideWave keeps the password and encryption key out of the audio. Removing the password prompt leaves the data encrypted. Choose a long, unique password to make it harder to guess.

Each generated key file contains 32 bytes. You can rename it or change its extension. Recovery requires every key file used to protect the audio, with exactly the same bytes. Keep a backup of the password and any key files you need to recover your data.

## What JAN1, JAN2, JAN3, and JAN4 mean

These four-character identifiers describe the layout of the hidden header. HideWave stores the header in the two least significant bits of the first audio samples. The header stores the salt Argon2id needs to derive the same key during recovery, along with the size of the encrypted content. Authenticated encryption also checks the header for tampering.

| Identifier | When it is used | What it stores |
| --- | --- | --- |
| `JAN1` | High quality, AES-256-GCM, password only | Uses the base header. |
| `JAN2` | High quality, AES-256-GCM, and key files | Adds the required key file count. |
| `JAN3` | High quality and ChaCha20-Poly1305 | Identifies ChaCha20-Poly1305 and records the required key file count. |
| `JAN4` | Medium or Low quality with either cipher | Records the cipher, key file count, and bits per sample used for the content. |

HideWave selects a format based on your settings when saving and detects it automatically during recovery. HideWave can also extract files from DeepSound audio with a `DSC2` header. [Format implementation](src/archive.rs)

## License

HideWave is distributed under the [MIT license](LICENSE).
