# HideWave

[English](README.md) · **Español**

HideWave oculta archivos dentro de un audio y permite recuperarlos con una contraseña y, si se usaron, archivos llave. Incluye una aplicación de escritorio para Windows y una herramienta de consola. El audio portador original se conserva y el resultado protegido se guarda en otro archivo.

## Ejecutar en Windows

Descarga el ejecutable que quieras usar en Windows x64 desde **Assets** en [GitHub Releases](https://github.com/azalorenzo/HideWave/releases/latest).

- **`hidewave-desktop.exe`** abre la interfaz gráfica con doble clic.
- **`hidewave.exe`** se ejecuta desde PowerShell. Abre la terminal en la carpeta donde lo descargaste y ejecuta `.\hidewave.exe --help` para consultar los comandos.

Rust y Cargo solo se necesitan para compilar desde el código fuente.

HideWave busca las herramientas de audio en el equipo donde se ejecuta. Puedes abrir y guardar WAV usando el ejecutable por sí solo. Para los demás formatos, necesitas tener disponibles las herramientas de la tabla, tanto si descargaste el ejecutable como si lo compilaste desde el código.

| Operación | Requisitos adicionales |
| --- | --- |
| Abrir y guardar WAV | Ninguno para procesar el audio. |
| Abrir FLAC, APE o MP3 | `ffmpeg` y `ffprobe` en `PATH`. |
| Guardar FLAC | `ffmpeg` y `ffprobe` en `PATH`. |
| Guardar APE | `ffmpeg`, `ffprobe` y `MAC.exe` de Monkey’s Audio. |

### Instalar FFmpeg y FFprobe desde PowerShell

En Windows, **`ffmpeg.exe` y `ffprobe.exe` vienen juntos en el mismo paquete de FFmpeg**. HideWave usa `ffprobe` para consultar el formato, los canales y la profundidad de bits, y `ffmpeg` para decodificar el audio o guardar en FLAC.

Antes de instalar, abre PowerShell y comprueba si Windows ya encuentra los dos programas.

```powershell
Get-Command ffmpeg.exe, ffprobe.exe -ErrorAction SilentlyContinue |
    Select-Object Name, Source
```

Si aparecen los dos nombres con su ruta, ya están disponibles. Si falta alguno, instala el paquete con WinGet. Si PowerShell no reconoce `winget`, instala o actualiza **Instalador de aplicaciones** desde Microsoft Store y vuelve a abrir PowerShell. [Guía de WinGet de Microsoft](https://learn.microsoft.com/es-es/windows/package-manager/winget/)

```powershell
winget install --id Gyan.FFmpeg --exact --source winget
```

Cierra y vuelve a abrir PowerShell después de instalar para que cargue el `PATH` actualizado. Comprueba que ambos comandos muestran su versión y vuelve a abrir HideWave si estaba ejecutándose.

```powershell
ffmpeg -version
ffprobe -version
```

Si prefieres trabajar sin herramientas de audio adicionales, abre un portador WAV y selecciona **WAV** en **Formato de salida**. La aplicación viene configurada para guardar en **FLAC** de forma predeterminada.

### Instalar Monkey’s Audio desde PowerShell

Para **guardar** en APE, instala Monkey’s Audio además de FFmpeg. Para **abrir** un APE, basta con FFmpeg y FFprobe.

En Windows x64, ejecuta este bloque para descargar y abrir el instalador oficial. Completa el asistente y deja la carpeta de instalación predeterminada para que HideWave encuentre `MAC.exe` automáticamente. En Windows ARM64, elige el instalador ARM64 desde la página oficial. [Descargas de Monkey’s Audio](https://monkeysaudio.com/download.html)

```powershell
& {
    $monkeysAudioSetup = Join-Path $env:TEMP 'monkeys-audio-x64-setup.exe'
    Invoke-WebRequest -Uri 'https://monkeysaudio.com/x64' -OutFile $monkeysAudioSetup -UseBasicParsing -ErrorAction Stop
    Start-Process -FilePath $monkeysAudioSetup -Wait
}
```

Comprueba que el instalador dejó `MAC.exe` en la ubicación predeterminada. Si devuelve `True`, HideWave puede encontrarlo ahí aunque `MAC.exe` esté fuera de `PATH`.

```powershell
Test-Path -LiteralPath (Join-Path $env:ProgramFiles "Monkey's Audio\MAC.exe") -PathType Leaf
```

Si instalaste Monkey’s Audio en otra carpeta, indica la ruta completa a `MAC.exe` y abre HideWave desde esa misma terminal.

```powershell
# Sustituye esta ruta por la de tu MAC.exe.
$env:HIDEWAVE_MAC = 'D:\Aplicaciones\Monkey''s Audio\MAC.exe'

# Desde la carpeta del ejecutable descargado.
.\hidewave-desktop.exe

# Si compilaste HideWave, puedes abrirlo desde la raíz del proyecto.
# .\target\release\hidewave-desktop.exe
```

## Compilar desde el código fuente

1. Instala [Rust estable con rustup](https://rust-lang.org/tools/install/). Incluye Cargo, que compila el proyecto y descarga sus dependencias.
2. Si usas la cadena estándar MSVC en Windows, instala las herramientas de compilación de Visual Studio. En el instalador, selecciona **Desarrollo para el escritorio con C++**, con el compilador MSVC y el SDK de Windows. [Configuración de Rust con MSVC](https://rust-lang.github.io/rustup/installation/windows-msvc.html)
3. Descarga el código o clónalo con Git. Desde la raíz, donde está `Cargo.toml`, compila en modo de lanzamiento.

```powershell
git clone https://github.com/azalorenzo/HideWave.git
cd HideWave
cargo build --release --locked --features desktop
```

Cargo genera los dos ejecutables en `target\release`.

```powershell
.\target\release\hidewave-desktop.exe
.\target\release\hidewave.exe --help
```

Para compilar solo la consola, usa `cargo build --release --locked --bin hidewave`. Las pruebas comprueban, entre otras cosas, que la recuperación devuelve los bytes originales de los archivos y que los audios protegidos con versiones anteriores siguen siendo compatibles.

```powershell
cargo test --locked --features desktop
```

## Ocultar y recuperar archivos

### Ocultar

1. En **Ocultar archivos**, selecciona el audio portador o arrástralo a la ventana.
2. Agrega los archivos que quieres ocultar y revisa el espacio libre en **Capacidad**. El selector de Windows calcula cuánto ocupará la selección y te avisa si supera el límite.
3. En **Seguridad y exportación**, puedes elegir el cifrado, el formato de salida y añadir archivos llave. La configuración inicial usa calidad **Media**, cifrado **AES-256-GCM** y salida **FLAC**. Si vas a trabajar solo con WAV, selecciona **WAV** como salida.
4. Pulsa **Guardar audio protegido…**, establece y confirma una contraseña de al menos ocho caracteres y elige dónde guardar el resultado.

### Recuperar

1. En **Recuperar archivos**, abre el audio protegido que guardaste.
2. Si usaste archivos llave, agrega una copia intacta de cada uno.
3. Pulsa **Ver archivos** para consultar el contenido o **Extraer archivos…** para guardarlo en la carpeta que elijas. Introduce la contraseña original cuando se te pida.

El visor privado de Windows permite abrir imágenes PNG, JPEG y WebP compatibles desde la lista con **Ver imagen**. Admite hasta 16 MiB y 12 megapíxeles por imagen y funciona sin guardar un archivo de imagen en disco.

### Usar la consola

Abre PowerShell para ejecutar `hidewave.exe`. Si lo descargaste por separado, abre la terminal en la carpeta que lo contiene y usa `.\hidewave.exe --help` para ver los comandos. Si compilaste el proyecto, ejecuta los ejemplos siguientes desde su raíz.

```powershell
$hidewave = '.\target\release\hidewave.exe'
& $hidewave --help

# Ver el formato del audio y la capacidad de cada modo.
& $hidewave inspect '.\portador.wav'

# Comprobar si cabe un archivo con la calidad elegida.
& $hidewave capacity '.\portador.wav' --quality medium -- '.\documento.pdf'

# Ocultar un archivo y guardar el resultado.
& $hidewave encode '.\portador.wav' -o '.\protegido.wav' -- '.\documento.pdf'

# Consultar o extraer lo que se guardó.
& $hidewave list '.\protegido.wav'
& $hidewave extract '.\protegido.wav' -o '.\recuperados'
```

Cambia las rutas por las de tus archivos. Si partes del binario descargado, define `$hidewave = '.\hidewave.exe'`. La extensión del destino de `encode` elige el formato de salida entre `.wav`, `.flac` y `.ape`. Puedes añadir más archivos después de `--`. La consola pide la contraseña cuando la necesita y oculta lo que escribes.

Si quieres usar un archivo llave, genéralo y pasa la misma llave al proteger, listar o extraer.

```powershell
& $hidewave keygen -o '.\respaldo.key'
& $hidewave encode '.\portador.wav' -o '.\protegido-con-llave.wav' --key-file '.\respaldo.key' -- '.\documento.pdf'
& $hidewave list '.\protegido-con-llave.wav' --key-file '.\respaldo.key'
& $hidewave extract '.\protegido-con-llave.wav' -o '.\recuperados-con-llave' --key-file '.\respaldo.key'
```

Repite `--key-file` una vez por cada llave. Para estimar el espacio que ocupará una selección con archivos llave, añade `--keyed` al comando `capacity`.

## Formatos, profundidad de bits y capacidad

| Formato | Entrada para ocultar | Salida protegida |
| --- | --- | --- |
| WAV | PCM entero de 16 o 24 bits por muestra | Sí |
| FLAC | 16 o 24 bits por muestra | Sí |
| APE | 16 o 24 bits por muestra | Sí |
| MP3 | Se decodifica a PCM de 16 bits antes de ocultar | — |

La salida conserva la profundidad de un portador de 16 o 24 bits. Si usas WAV de 24 bits, elige PCM con muestras de tres bytes. MP3 se acepta como entrada porque HideWave puede trabajar sobre las muestras que obtiene al decodificarlo. Volver a comprimir la salida en MP3 podría cambiar los bits de las muestras donde están guardados los datos ocultos. Al compartir el audio, envía el archivo tal como se guardó y evita convertirlo, recortarlo o normalizarlo.

La capacidad depende del número de muestras disponibles. Un audio más largo, con mayor frecuencia de muestreo o con más canales puede alojar más datos. Con la misma cantidad de muestras y la misma calidad, los portadores de 16 y 24 bits ofrecen la misma capacidad. La cabecera, los nombres de archivo y las etiquetas de autenticación ocupan parte de ese espacio.

| Calidad | Bits usados por muestra | Capacidad bruta para 1 minuto a 44.1 kHz en estéreo |
| --- | ---: | ---: |
| Alta | 2 | ≈ 1.32 MB |
| Media | 4 | ≈ 2.65 MB |
| Baja | 8 | ≈ 5.29 MB |

Alta hace cambios más pequeños en las muestras. Baja ofrece más espacio y puede introducir ruido audible. En los tres modos, la recuperación conserva los bytes del archivo oculto. Para proteger audio, las muestras deben caber en el contenedor RIFF/WAV de menos de 4 GiB que usa HideWave durante el proceso.

## Cifrado y archivos llave

HideWave cifra los nombres y el contenido de los archivos con **AES-256-GCM** o **ChaCha20-Poly1305**. Ambos cifrados también verifican la integridad de los datos. Para obtener la clave de cifrado, HideWave usa **Argon2id** con la contraseña, un valor aleatorio llamado **sal criptográfica** y, cuando se usan llaves, el contenido de esos archivos. La sal hace que la misma contraseña produzca claves distintas al proteger distintos audios.

La contraseña y la clave de cifrado quedan fuera del audio. Eliminar el diálogo de contraseña de una copia de HideWave no proporciona la clave necesaria para recuperar un archivo ya protegido. Una contraseña fácil de adivinar sigue siendo un riesgo, así que conviene usar una larga y única.

Cada archivo llave generado contiene 32 bytes. Puedes renombrarlo o cambiar su extensión. Para recuperar el contenido deben coincidir sus bytes exactos y estar presentes todas las llaves que usaste al guardar. Si pierdes la contraseña o una llave, necesitarás una copia de esas credenciales para recuperar el contenido.

## Qué significan JAN1, JAN2, JAN3 y JAN4

Estos cuatro caracteres identifican cómo está organizada la cabecera oculta. HideWave escribe la cabecera usando los dos bits inferiores de las primeras muestras del audio. La cabecera guarda la sal criptográfica que Argon2id necesita para volver a derivar la clave, además del tamaño del contenido cifrado. El cifrado autenticado también protege la cabecera contra alteraciones.

| Identificador | Cuándo se usa | Qué distingue a esa variante |
| --- | --- | --- |
| `JAN1` | Calidad Alta, AES-256-GCM y contraseña sola | Usa la cabecera base. |
| `JAN2` | Calidad Alta, AES-256-GCM y archivos llave | Añade la cantidad de llaves requeridas. |
| `JAN3` | Calidad Alta y ChaCha20-Poly1305 | Indica ChaCha20-Poly1305 y guarda cuántas llaves hacen falta, si se usaron. |
| `JAN4` | Calidad Media o Baja, con cualquiera de los dos cifrados | Guarda el cifrado, la cantidad de llaves y los bits por muestra usados para el contenido. |

Los números representan variantes del formato y la aplicación elige una según los ajustes al guardar. Al recuperar, HideWave detecta la variante automáticamente. También puede leer y extraer archivos de audios DeepSound con cabecera `DSC2`. [Implementación del formato](src/archive.rs)

## Licencia

HideWave se distribuye bajo la [licencia MIT](LICENSE).
