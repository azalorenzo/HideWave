use std::io::{self, Cursor};
use std::mem::{size_of, zeroed};
use std::path::{Path, PathBuf};
use std::ptr::{NonNull, null, null_mut};
use std::slice;

use hidewave::protected_wav::{self, Entry, PREVIEW_SCRATCH_BYTES};
use image::metadata::Orientation;
use image::{ColorType, ImageDecoder, ImageFormat, ImageReader, Limits};
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Memory::*;
use windows_sys::Win32::System::Threading::{
    GetCurrentProcess, GetProcessWorkingSetSize, SetProcessWorkingSetSize,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;
use zeroize::{Zeroize, Zeroizing};

const MAX_FILE: usize = 16 * 1024 * 1024;
use hidewave::messages::{Language, Message};

const MAX_PIXELS: u64 = 12_000_000;

fn issue(spanish: &'static str, english: &'static str) -> io::Error {
    Message::new(spanish, english).error(io::ErrorKind::Other)
}

fn win_error(spanish: &str, english: &str) -> io::Error {
    let error = io::Error::last_os_error();
    Message::new(format!("{spanish} {error}"), format!("{english} {error}"))
        .error(io::ErrorKind::Other)
}

pub(super) fn list(
    source: &Path,
    keys: &[PathBuf],
    password: Zeroizing<String>,
) -> io::Result<Vec<Entry>> {
    let mut quota = None;
    let mut scratch = match Locked::new(PREVIEW_SCRATCH_BYTES) {
        Ok(scratch) => scratch,
        Err(_) => {
            quota
                .insert(LockQuota::read()?)
                .ensure(PREVIEW_SCRATCH_BYTES)?;
            Locked::new(PREVIEW_SCRATCH_BYTES)?
        }
    };
    protected_wav::list_in_memory(source, keys, scratch.bytes_mut(), || Ok(password))
}

pub(super) fn show(
    source: &Path,
    keys: &[PathBuf],
    entry: &Entry,
    password: Zeroizing<String>,
    lang: Language,
) -> io::Result<()> {
    let bytes = usize::try_from(entry.size)
        .ok()
        .filter(|bytes| (1..=MAX_FILE).contains(bytes))
        .ok_or_else(|| {
            issue(
                "El visor admite imágenes de hasta 16 MiB.",
                "The viewer supports images up to 16 MiB.",
            )
        })?;
    let window = Window::protected(lang)?;
    let mut quota = LockQuota::read()?;
    quota.ensure(bytes + PREVIEW_SCRATCH_BYTES)?;
    let mut encoded = Locked::new(bytes)?;
    let mut scratch = Locked::new(PREVIEW_SCRATCH_BYTES)?;
    protected_wav::read_preview(
        source,
        keys,
        entry,
        encoded.bytes_mut(),
        scratch.bytes_mut(),
        || Ok(password),
    )?;
    drop(scratch);
    let mut view = Box::new(Bitmap::decode(encoded.bytes(), &mut quota)?);
    drop(encoded);
    window.display(&mut view)?;
    drop(window);
    drop(view);
    Ok(())
}

struct LockQuota {
    min: usize,
    max: usize,
    current_min: usize,
}

impl LockQuota {
    fn read() -> io::Result<Self> {
        let (mut min, mut max) = (0, 0);
        // The pseudo-handle refers to this process and both output pointers are valid.
        if unsafe { GetProcessWorkingSetSize(GetCurrentProcess(), &mut min, &mut max) } == 0 {
            return Err(win_error(
                "No se pudo consultar la memoria del visor.",
                "Could not query the viewer memory limits.",
            ));
        }
        Ok(Self {
            min,
            max,
            current_min: min,
        })
    }

    fn ensure(&mut self, bytes: usize) -> io::Result<()> {
        let min = bytes + 1024 * 1024;
        if min <= self.current_min {
            return Ok(());
        }
        // Only this process changes its working set, until the last viewer buffer is released.
        if unsafe {
            SetProcessWorkingSetSize(GetCurrentProcess(), min, self.max.max(min + 1024 * 1024))
        } == 0
        {
            return Err(win_error(
                "Windows no pudo reservar suficiente memoria para el visor privado.",
                "Windows could not reserve enough memory for the private viewer.",
            ));
        }
        self.current_min = min;
        Ok(())
    }
}

impl Drop for LockQuota {
    fn drop(&mut self) {
        if self.current_min != self.min {
            // Restore this process's settings after its locked viewer pages are released.
            unsafe { SetProcessWorkingSetSize(GetCurrentProcess(), self.min, self.max) };
        }
    }
}

struct Locked {
    pointer: NonNull<u8>,
    len: usize,
}

impl Locked {
    fn new(len: usize) -> io::Result<Self> {
        debug_assert!(len > 0);
        // The committed pages are private to this object and initially zero.
        let address =
            unsafe { VirtualAlloc(null(), len, MEM_COMMIT | MEM_RESERVE, PAGE_READWRITE) };
        let pointer = NonNull::new(address.cast()).ok_or_else(|| {
            win_error(
                "No se pudo asignar memoria para el visor.",
                "Could not allocate memory for the viewer.",
            )
        })?;
        // These pages contain no image data until VirtualLock succeeds.
        if unsafe { VirtualLock(address, len) } == 0 {
            let error = win_error(
                "Windows no pudo bloquear la memoria del visor privado.",
                "Windows could not lock the private viewer memory.",
            );
            unsafe { VirtualFree(address, 0, MEM_RELEASE) };
            return Err(error);
        }
        Ok(Self { pointer, len })
    }

    fn bytes(&self) -> &[u8] {
        // VirtualAlloc owns at least len bytes for as long as this object lives.
        unsafe { slice::from_raw_parts(self.pointer.as_ptr(), self.len) }
    }

    fn bytes_mut(&mut self) -> &mut [u8] {
        // No other view of this allocation is live during a mutable borrow.
        unsafe { slice::from_raw_parts_mut(self.pointer.as_ptr(), self.len) }
    }
}

impl Drop for Locked {
    fn drop(&mut self) {
        self.bytes_mut().zeroize();
        // Release only this allocation, after wiping its contents while the pages are locked.
        unsafe {
            VirtualUnlock(self.pointer.as_ptr().cast(), self.len);
            VirtualFree(self.pointer.as_ptr().cast(), 0, MEM_RELEASE);
        }
    }
}

struct Bitmap {
    pixels: Locked,
    width: i32,
    height: i32,
    zoom: Zoom,
    pan: [i32; 2],
}

enum Zoom {
    Fit(f64),
    Actual(f64),
}

impl Zoom {
    fn scale(&self, fit: f64) -> f64 {
        match self {
            Self::Fit(zoom) => fit * zoom,
            Self::Actual(zoom) => *zoom,
        }
    }

    fn scroll(&mut self, direction: i16) {
        let factor = 1.25_f64.powi(i32::from(direction));
        match self {
            Self::Fit(zoom) => *zoom = (*zoom * factor).clamp(1.0, 8.0),
            Self::Actual(zoom) => *zoom = (*zoom * factor).clamp(0.125, 8.0),
        }
    }
}

impl Bitmap {
    fn decode(data: &[u8], quota: &mut LockQuota) -> io::Result<Self> {
        let mut reader = ImageReader::new(Cursor::new(data)).with_guessed_format()?;
        if !matches!(
            reader.format(),
            Some(ImageFormat::Png | ImageFormat::Jpeg | ImageFormat::WebP)
        ) {
            return Err(issue(
                "El contenido debe ser una imagen PNG, JPEG o WebP.",
                "The content must be a PNG, JPEG or WebP image.",
            ));
        }
        let mut limits = Limits::default();
        limits.max_image_width = Some(8000);
        limits.max_image_height = Some(8000);
        limits.max_alloc = Some(128 * 1024 * 1024);
        reader.limits(limits);
        let mut decoder = reader.into_decoder().map_err(image_error)?;
        let (width, height) = decoder.dimensions();
        let count = u64::from(width) * u64::from(height);
        if count == 0 || count > MAX_PIXELS {
            return Err(issue(
                "El visor admite un máximo de 12 megapíxeles.",
                "The viewer supports up to 12 megapixels.",
            ));
        }
        let count = count as usize;
        let orientation = decoder.orientation().unwrap_or(Orientation::NoTransforms);
        let color = decoder.color_type();
        if !matches!(
            color,
            ColorType::L8
                | ColorType::La8
                | ColorType::Rgb8
                | ColorType::Rgba8
                | ColorType::L16
                | ColorType::La16
                | ColorType::Rgb16
                | ColorType::Rgba16
        ) {
            return Err(issue(
                "El visor no admite el formato de color de esta imagen.",
                "The viewer does not support this image's color format.",
            ));
        }
        let source_bytes = decoder.total_bytes() as usize;
        let length = source_bytes.max(count * 4);
        quota.ensure(data.len() + length + PREVIEW_SCRATCH_BYTES)?;
        let mut pixels = Locked::new(length)?;
        decoder
            .read_image(&mut pixels.bytes_mut()[..source_bytes])
            .map_err(image_error)?;
        let bpp = usize::from(color.bytes_per_pixel());
        let (pixels, width, height) = if orientation == Orientation::NoTransforms {
            let bytes = pixels.bytes_mut();
            if bpp < 4 {
                for i in (0..count).rev() {
                    convert(bytes, i, color, bpp);
                }
            } else {
                for i in 0..count {
                    convert(bytes, i, color, bpp);
                }
            }
            bytes[count * 4..].zeroize();
            (pixels, width, height)
        } else {
            quota.ensure(data.len() + length + count * 4)?;
            let mut oriented = Locked::new(count * 4)?;
            let (out_width, out_height) = oriented_dimensions(width, height, orientation);
            for (index, source) in pixels.bytes()[..source_bytes].chunks_exact(bpp).enumerate() {
                let x = index as u32 % width;
                let y = index as u32 / width;
                let (tx, ty) = orient_pixel(x, y, width, height, orientation);
                let target = ((ty * out_width + tx) * 4) as usize;
                oriented.bytes_mut()[target..target + 4]
                    .copy_from_slice(&display_pixel(source, color, bpp));
            }
            (oriented, out_width, out_height)
        };
        Ok(Self {
            pixels,
            width: width as i32,
            height: height as i32,
            zoom: Zoom::Fit(1.0),
            pan: [0, 0],
        })
    }

    fn paint(&self, hwnd: HWND) {
        // All GDI state is confined to this window's paint transaction.
        unsafe {
            let mut paint: PAINTSTRUCT = zeroed();
            let dc = BeginPaint(hwnd, &mut paint);
            let mut bounds: RECT = zeroed();
            GetClientRect(hwnd, &mut bounds);
            FillRect(dc, &bounds, GetStockObject(BLACK_BRUSH) as _);
            let (area_width, area_height) = (bounds.right.max(0), bounds.bottom.max(0));
            let fit = (f64::from(area_width) / f64::from(self.width))
                .min(f64::from(area_height) / f64::from(self.height));
            let scale = self.zoom.scale(fit).max(0.0);
            let width = (f64::from(self.width) * scale).round() as i32;
            let height = (f64::from(self.height) * scale).round() as i32;
            let mut info: BITMAPINFO = zeroed();
            info.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
            info.bmiHeader.biWidth = self.width;
            info.bmiHeader.biHeight = -self.height;
            info.bmiHeader.biPlanes = 1;
            info.bmiHeader.biBitCount = 32;
            info.bmiHeader.biCompression = BI_RGB;
            if (width, height) != (self.width, self.height) {
                SetStretchBltMode(dc, HALFTONE);
                SetBrushOrgEx(dc, 0, 0, null_mut());
            }
            StretchDIBits(
                dc,
                (area_width - width) / 2 + self.pan[0],
                (area_height - height) / 2 + self.pan[1],
                width,
                height,
                0,
                0,
                self.width,
                self.height,
                self.pixels.bytes().as_ptr().cast(),
                &info,
                DIB_RGB_COLORS,
                SRCCOPY,
            );
            EndPaint(hwnd, &paint);
        }
    }
}

fn image_error(error: image::ImageError) -> io::Error {
    Message::new(
        format!("No se pudo abrir la imagen. {error}"),
        format!("Could not open the image. {error}"),
    )
    .error(io::ErrorKind::Other)
}

fn convert(bytes: &mut [u8], i: usize, color: ColorType, bpp: usize) {
    let pixel = display_pixel(&bytes[i * bpp..(i + 1) * bpp], color, bpp);
    bytes[i * 4..i * 4 + 4].copy_from_slice(&pixel);
}

fn display_pixel(source: &[u8], color: ColorType, bpp: usize) -> [u8; 4] {
    let (step, grayscale) = match color {
        ColorType::L8 | ColorType::La8 => (1, true),
        ColorType::L16 | ColorType::La16 => (2, true),
        ColorType::Rgb16 | ColorType::Rgba16 => (2, false),
        _ => (1, false),
    };
    let channel = |index: usize| {
        if step == 1 {
            source[index]
        } else {
            (u16::from_ne_bytes([source[index * 2], source[index * 2 + 1]]) >> 8) as u8
        }
    };
    let alpha = u16::from(if color.has_alpha() {
        channel(bpp / step - 1)
    } else {
        255
    });
    let blend = |value: u8| ((u16::from(value) * alpha) / 255) as u8;
    let red = blend(channel(0));
    let green = if grayscale { red } else { blend(channel(1)) };
    let blue = if grayscale { red } else { blend(channel(2)) };
    [blue, green, red, 0]
}

fn oriented_dimensions(width: u32, height: u32, orientation: Orientation) -> (u32, u32) {
    match orientation {
        Orientation::Rotate90
        | Orientation::Rotate270
        | Orientation::Rotate90FlipH
        | Orientation::Rotate270FlipH => (height, width),
        _ => (width, height),
    }
}

fn orient_pixel(x: u32, y: u32, width: u32, height: u32, orientation: Orientation) -> (u32, u32) {
    match orientation {
        Orientation::NoTransforms => (x, y),
        Orientation::Rotate90 => (height - 1 - y, x),
        Orientation::Rotate180 => (width - 1 - x, height - 1 - y),
        Orientation::Rotate270 => (y, width - 1 - x),
        Orientation::FlipHorizontal => (width - 1 - x, y),
        Orientation::FlipVertical => (x, height - 1 - y),
        Orientation::Rotate90FlipH => (y, x),
        Orientation::Rotate270FlipH => (height - 1 - y, width - 1 - x),
    }
}

struct Window(HWND);

impl Window {
    fn protected(lang: Language) -> io::Result<Self> {
        let class: Vec<u16> = "HideWavePrivateViewer".encode_utf16().chain([0]).collect();
        let title: Vec<u16> = lang
            .text(
                "HideWave · Visor privado · 1: tamaño real · F: ajustar · Esc: cerrar",
                "HideWave · Private viewer · 1: actual size · F: fit · Esc: close",
            )
            .encode_utf16()
            .chain([0])
            .collect();
        // The class and title are null-terminated and live through these calls.
        unsafe {
            let instance = GetModuleHandleW(null());
            let wc = WNDCLASSW {
                lpfnWndProc: Some(window_proc),
                hInstance: instance,
                lpszClassName: class.as_ptr(),
                hCursor: LoadCursorW(null_mut(), IDC_ARROW),
                ..zeroed()
            };
            RegisterClassW(&wc); // This class may already be registered by an earlier preview.
            let handle = CreateWindowExW(
                0,
                class.as_ptr(),
                title.as_ptr(),
                WS_OVERLAPPEDWINDOW,
                CW_USEDEFAULT,
                CW_USEDEFAULT,
                920,
                670,
                null_mut(),
                null_mut(),
                instance,
                null(),
            );
            if handle.is_null() {
                return Err(win_error(
                    "No se pudo crear la ventana del visor.",
                    "Could not create the viewer window.",
                ));
            }
            let window = Self(handle);
            let mut actual = WDA_NONE;
            if SetWindowDisplayAffinity(handle, WDA_EXCLUDEFROMCAPTURE) == 0
                || GetWindowDisplayAffinity(handle, &mut actual) == 0
                || actual != WDA_EXCLUDEFROMCAPTURE
            {
                return Err(issue(
                    "Windows no confirmó la exclusión de capturas. La imagen se mantuvo cerrada.",
                    "Windows could not confirm screen capture exclusion. The image stayed closed.",
                ));
            }
            Ok(window)
        }
    }

    fn display(&self, bitmap: &mut Bitmap) -> io::Result<()> {
        // The window procedure accesses this bitmap only on this thread, until the pointer is cleared.
        unsafe {
            SetWindowLongPtrW(self.0, GWLP_USERDATA, std::ptr::from_mut(bitmap) as isize);
            ShowWindow(self.0, SW_SHOW);
            SetForegroundWindow(self.0);
            let mut message: MSG = zeroed();
            let outcome = loop {
                match GetMessageW(&mut message, null_mut(), 0, 0) {
                    -1 => {
                        break Err(win_error(
                            "Se interrumpió el visor privado.",
                            "The private viewer was interrupted.",
                        ));
                    }
                    0 => break Ok(()),
                    _ => {
                        TranslateMessage(&message);
                        DispatchMessageW(&message);
                    }
                }
            };
            if IsWindow(self.0) != 0 {
                ShowWindow(self.0, SW_HIDE);
                SetWindowLongPtrW(self.0, GWLP_USERDATA, 0);
            }
            outcome
        }
    }
}

impl Drop for Window {
    fn drop(&mut self) {
        // The owning thread destroys the window before the bitmap is wiped.
        unsafe {
            if IsWindow(self.0) != 0 {
                DestroyWindow(self.0);
            }
        }
    }
}

unsafe extern "system" fn window_proc(hwnd: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    // User data is installed only for the live bitmap on the window's own message thread.
    unsafe {
        let bitmap = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut Bitmap;
        match message {
            WM_DESTROY => {
                SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
                PostQuitMessage(0);
                return 0;
            }
            WM_KEYDOWN if w == usize::from(VK_ESCAPE) => {
                DestroyWindow(hwnd);
                return 0;
            }
            _ => {}
        }
        if let Some(bitmap) = bitmap.as_mut() {
            match message {
                WM_PAINT => {
                    bitmap.paint(hwnd);
                    return 0;
                }
                WM_SIZE => {
                    InvalidateRect(hwnd, null(), 0);
                }
                WM_MOUSEWHEEL => {
                    let direction = ((w >> 16) as i16).signum();
                    bitmap.zoom.scroll(direction);
                    if matches!(bitmap.zoom, Zoom::Fit(zoom) if zoom == 1.0) {
                        bitmap.pan = [0, 0];
                    }
                    InvalidateRect(hwnd, null(), 0);
                    return 0;
                }
                WM_KEYDOWN => {
                    let pan = &mut bitmap.pan;
                    match w as u16 {
                        VK_F => {
                            bitmap.zoom = Zoom::Fit(1.0);
                            *pan = [0, 0];
                        }
                        VK_1 => {
                            bitmap.zoom = Zoom::Actual(1.0);
                            *pan = [0, 0];
                        }
                        VK_LEFT => pan[0] = (pan[0] + 50).min(20000),
                        VK_RIGHT => pan[0] = (pan[0] - 50).max(-20000),
                        VK_UP => pan[1] = (pan[1] + 50).min(20000),
                        VK_DOWN => pan[1] = (pan[1] - 50).max(-20000),
                        _ => return DefWindowProcW(hwnd, message, w, l),
                    }
                    InvalidateRect(hwnd, null(), 0);
                    return 0;
                }
                _ => {}
            }
        }
        DefWindowProcW(hwnd, message, w, l)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{ExtendedColorType, ImageEncoder};

    #[test]
    fn decodes_into_locked_memory_and_preserves_rgb_values() {
        let mut encoded = Vec::new();
        image::codecs::png::PngEncoder::new(&mut encoded)
            .write_image(&[220, 30, 65, 10, 70, 150], 2, 1, ExtendedColorType::Rgb8)
            .unwrap();
        let mut quota = LockQuota::read().unwrap();
        let bitmap = Bitmap::decode(&encoded, &mut quota).unwrap();
        assert_eq!((bitmap.width, bitmap.height), (2, 1));
        assert_eq!(bitmap.pixels.bytes(), &[65, 30, 220, 0, 150, 70, 10, 0]);
    }

    #[test]
    fn preview_respects_exif_orientation_and_actual_size() {
        let mut encoded = Vec::new();
        let mut writer = image::codecs::webp::WebPEncoder::new_lossless(&mut encoded);
        writer
            .set_exif_metadata(
                b"II\x2a\0\x08\0\0\0\x01\0\x12\x01\x03\0\x01\0\0\0\x06\0\0\0\0\0\0\0".to_vec(),
            )
            .unwrap();
        writer
            .write_image(&[220, 30, 65, 10, 70, 150], 2, 1, ExtendedColorType::Rgb8)
            .unwrap();
        let mut quota = LockQuota::read().unwrap();
        let bitmap = Bitmap::decode(&encoded, &mut quota).unwrap();
        assert_eq!((bitmap.width, bitmap.height), (1, 2));
        assert_eq!(bitmap.pixels.bytes(), &[65, 30, 220, 0, 150, 70, 10, 0]);
        assert_eq!(Zoom::Actual(1.0).scale(0.42), 1.0);
    }

    #[test]
    #[ignore = "requires a Windows desktop with capture exclusion"]
    fn confirms_capture_exclusion_before_showing_window() {
        let window = Window::protected(Language::Spanish).unwrap();
        let mut actual = WDA_NONE;
        // This window belongs to the test and has not been shown.
        unsafe {
            assert_eq!(IsWindowVisible(window.0), 0);
            assert_ne!(GetWindowDisplayAffinity(window.0, &mut actual), 0);
        }
        assert_eq!(actual, WDA_EXCLUDEFROMCAPTURE);
    }
}
