#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

mod design;
mod dialogs;
mod help;
mod payload_dialog;
mod preferences;
mod viewer;

use std::fs;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver};
use std::time::Duration;

use design::{Colors, Icon};
use eframe::egui::{self, Context, Pos2, Rect, RichText, Stroke, Ui};
use hidewave::archive::{self, Cipher, Details, Quality};
use hidewave::messages::{Language, Message};
use hidewave::{audio, keys, protected_wav};
use preferences::Preferences;
use zeroize::Zeroizing;

use dialogs::{KeyDialog, SecretAction, SecretDialog};

const MIN_WINDOW: [f32; 2] = [620.0, 500.0];
const TWO_COLUMN_WIDTH: f32 = 650.0;
const SIDEBAR_BREAKPOINT: f32 = 850.0;

fn main() -> eframe::Result {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_app_id("HideWave")
            .with_icon(design::app_icon())
            .with_inner_size([1050.0, 680.0])
            .with_min_inner_size(MIN_WINDOW)
            .with_drag_and_drop(true),
        ..Default::default()
    };
    eframe::run_native(
        "HideWave",
        options,
        Box::new(|creation| {
            let system_language = preferences::system_language();
            let (preferences, warning) = match Preferences::load() {
                Ok(prefs) => (prefs, None),
                Err(error) => (Preferences::default(), Some(error)),
            };
            preferences.apply_theme(&creation.egui_ctx);
            let mut app = App {
                preferences,
                system_language,
                ..App::default()
            };
            if let Some(error) = warning {
                app.notice(
                    Message::new(
                        format!("No se pudieron leer los ajustes. {error}"),
                        format!("Could not read settings. {error}"),
                    ),
                    true,
                );
            }
            Ok(Box::new(app))
        }),
    )
}

#[derive(Clone, Copy, PartialEq, Default)]
enum Page {
    #[default]
    Hide,
    Recover,
}

#[derive(Default)]
struct Zones {
    audio: Option<Rect>,
    files: Option<Rect>,
    keys: Option<Rect>,
}

struct Preview {
    path: PathBuf,
    layout: hidewave::wav::Layout,
    peaks: Vec<f32>,
    protection: Option<Details>,
    converted_mp3: bool,
}

impl Preview {
    fn open(path: PathBuf, page: Page) -> io::Result<Self> {
        let mut source = if page == Page::Recover {
            audio::open_for_recovery(&path)?
        } else {
            audio::open(&path)?
        };
        let converted_mp3 = source.is_mp3();
        let protection = if page == Page::Recover {
            archive::inspect(&mut source.file, &source.layout)?
        } else {
            None
        };
        let layout = source.layout;
        let samples = layout.sample_count();
        let sample_width = layout.sample_width.bytes();
        let mut peaks = Vec::new();
        let mut chunk = [0; 512];
        for index in 0..192 {
            let start = samples * index / 192;
            let end = samples * (index + 1) / 192;
            let count =
                (end - start).min((chunk.len() / sample_width) as u64) as usize * sample_width;
            source
                .file
                .seek(SeekFrom::Start(layout.start + start * sample_width as u64))?;
            source.file.read_exact(&mut chunk[..count])?;
            peaks.push(layout.sample_width.peak(&chunk[..count]));
        }
        Ok(Self {
            path,
            layout,
            peaks,
            protection,
            converted_mp3,
        })
    }
}

#[derive(Clone)]
enum Operation {
    Save,
    List,
    Extract(PathBuf),
    Preview(protected_wav::Entry),
}

enum Outcome {
    Audio(Page, Preview),
    Saved,
    Listed(Vec<protected_wav::Entry>),
    Extracted(PathBuf, usize),
    Generated(Vec<PathBuf>),
    PreviewClosed,
}

struct App {
    page: Page,
    source: Option<Preview>,
    recovery: Option<Preview>,
    files: Vec<PathBuf>,
    hide_keys: Vec<PathBuf>,
    recovery_keys: Vec<PathBuf>,
    recovered: Vec<protected_wav::Entry>,
    quality: Quality,
    cipher: Cipher,
    output_format: &'static str,
    occupied: Result<u64, Message>,
    can_add: bool,
    status: Message,
    preferences: Preferences,
    system_language: Language,
    settings_open: bool,
    help: Option<help::Section>,
    settings_error: Option<io::Error>,
    failed: bool,
    last_folder: Option<PathBuf>,
    save_confirmation: bool,
    secret: Option<SecretDialog>,
    key_dialog: Option<KeyDialog>,
    job: Option<Receiver<io::Result<Outcome>>>,
    zones: Zones,
}

impl Default for App {
    fn default() -> Self {
        Self {
            page: Page::Hide,
            source: None,
            recovery: None,
            files: Vec::new(),
            hide_keys: Vec::new(),
            recovery_keys: Vec::new(),
            recovered: Vec::new(),
            quality: Quality::Medium,
            cipher: Cipher::Aes,
            output_format: "flac",
            occupied: Ok(0),
            can_add: false,
            status: Message::new(
                "Elige un audio para empezar.",
                "Choose an audio file to get started.",
            ),
            preferences: Preferences::default(),
            system_language: Language::Spanish,
            settings_open: false,
            help: None,
            settings_error: None,
            failed: false,
            last_folder: None,
            save_confirmation: false,
            secret: None,
            key_dialog: None,
            job: None,
            zones: Zones::default(),
        }
    }
}

fn quality_name(quality: Quality, lang: Language) -> &'static str {
    match quality {
        Quality::High => lang.text("Alta", "High"),
        Quality::Medium => lang.text("Media", "Medium"),
        Quality::Low => lang.text("Baja", "Low"),
    }
}

fn cipher_name(cipher: Cipher) -> &'static str {
    match cipher {
        Cipher::Aes => "AES-256-GCM",
        Cipher::ChaCha => "ChaCha20-Poly1305",
    }
}

fn size(bytes: u64) -> String {
    if bytes < 1024 {
        format!("{bytes} B")
    } else if bytes < 1024 * 1024 {
        format!("{:.1} KiB", bytes as f64 / 1024.0)
    } else {
        format!("{:.2} MiB", bytes as f64 / (1024.0 * 1024.0))
    }
}

fn filename(path: &Path) -> String {
    path.file_name()
        .unwrap_or(path.as_os_str())
        .to_string_lossy()
        .into_owned()
}

fn audio_dialog(page: Page, lang: Language) -> rfd::FileDialog {
    if page == Page::Hide {
        rfd::FileDialog::new().add_filter(
            lang.text("Portadores de audio", "Carrier audio"),
            &["wav", "flac", "ape", "mp3"],
        )
    } else {
        rfd::FileDialog::new().add_filter(
            lang.text("Audio protegido", "Protected audio"),
            &["wav", "flac", "ape"],
        )
    }
}

fn workspace_layout(ui: &mut Ui, mut section: impl FnMut(usize, &mut Ui)) {
    if ui.available_width() >= TWO_COLUMN_WIDTH {
        ui.columns(2, |columns| {
            section(0, &mut columns[0]);
            section(1, &mut columns[1]);
        });
    } else {
        section(0, ui);
        ui.add_space(4.0);
        section(1, ui);
    }
}

struct PayloadSelection {
    existing: Vec<PathBuf>,
    quality: Quality,
    cipher: Cipher,
    keyed: bool,
    capacity: u64,
}

impl PayloadSelection {
    fn add(&self, paths: &[PathBuf]) -> Result<(Vec<PathBuf>, u64), Message> {
        let mut files = self.existing.clone();
        for path in paths {
            if !files.contains(path) {
                files.push(path.clone());
            }
        }
        let occupied = protected_wav::measure(&files, self.quality, self.cipher, self.keyed)
            .map_err(Message::from_error)?;
        if occupied > self.capacity {
            return Err(Message::new(
                format!(
                    "La selección no cabe. Faltan {}.",
                    size(occupied - self.capacity)
                ),
                format!(
                    "The selection does not fit. {} more needed.",
                    size(occupied - self.capacity)
                ),
            ));
        }
        Ok((files, occupied))
    }

    fn describe(&self, paths: &[PathBuf], lang: Language) -> Result<String, String> {
        let (_, occupied) = self
            .add(paths)
            .map_err(|error| error.text(lang).to_owned())?;
        let (used, capacity, free) = (
            size(occupied),
            size(self.capacity),
            size(self.capacity - occupied),
        );
        Ok(lang.text(
            format!("Ocupación total: {used} de {capacity}. Quedan {free}."),
            format!("Total used: {used} of {capacity}. {free} remaining."),
        ))
    }
}

fn payload_row(ui: &mut Ui, path: &Path, lang: Language) -> bool {
    let (_, remove) = egui::Sides::new().shrink_left().truncate().show(
        ui,
        |ui| {
            ui.add(egui::Label::new(filename(path)).truncate())
                .on_hover_text(path.display().to_string())
        },
        |ui| {
            let remove = ui.small_button(lang.text("Quitar", "Remove")).clicked();
            if let Ok(info) = fs::metadata(path) {
                ui.weak(size(info.len()));
            }
            remove
        },
    );
    remove
}

impl App {
    fn language(&self) -> Language {
        self.preferences.language(self.system_language)
    }

    fn switch_page(&mut self, page: Page) -> bool {
        if self.page == page || self.job.is_some() {
            return false;
        }
        *self = Self {
            page,
            status: match page {
                Page::Hide => Message::new(
                    "Elige un audio para empezar.",
                    "Choose an audio file to get started.",
                ),
                Page::Recover => Message::new(
                    "Abre un audio protegido para recuperar archivos.",
                    "Open protected audio to recover files.",
                ),
            },
            preferences: self.preferences,
            system_language: self.system_language,
            settings_error: self.settings_error.take(),
            ..Self::default()
        };
        true
    }

    fn notice(&mut self, text: Message, failed: bool) {
        self.status = text;
        self.failed = failed;
    }

    fn start(
        &mut self,
        ctx: &Context,
        message: Message,
        work: impl FnOnce() -> io::Result<Outcome> + Send + 'static,
    ) {
        let (send, receive) = mpsc::channel();
        self.job = Some(receive);
        self.last_folder = None;
        self.notice(message, false);
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let _ = send.send(work());
            ctx.request_repaint();
        });
    }

    fn collect(&mut self, ctx: &Context) {
        let Some(job) = &self.job else {
            return;
        };
        let result = match job.try_recv() {
            Ok(result) => result,
            Err(mpsc::TryRecvError::Empty) => {
                ctx.request_repaint_after(Duration::from_millis(100));
                return;
            }
            Err(mpsc::TryRecvError::Disconnected) => Err(Message::new(
                "La operación se interrumpió.",
                "The operation was interrupted.",
            )
            .error(io::ErrorKind::Other)),
        };
        self.job = None;
        let mut password_dialog = self.secret.take();
        match result {
            Ok(Outcome::Audio(Page::Hide, audio)) => {
                let message = if audio.converted_mp3 {
                    Message::new(
                        "MP3 convertido a PCM. Guarda el resultado en WAV, FLAC o APE.",
                        "MP3 converted to PCM. Save the result as WAV, FLAC or APE.",
                    )
                } else {
                    Message::new("Audio portador listo.", "Carrier audio ready.")
                };
                self.source = Some(audio);
                self.refresh();
                self.notice(message, false);
            }
            Ok(Outcome::Audio(Page::Recover, audio)) => {
                let message = if audio.protection.is_some() {
                    Message::new("Audio listo para consultar.", "Audio ready to inspect.")
                } else {
                    Message::new(
                        "No se encontró una cabecera de HideWave o DeepSound.",
                        "No HideWave or DeepSound header was found.",
                    )
                };
                self.recovery = Some(audio);
                self.recovery_keys.clear();
                self.recovered.clear();
                self.notice(message, false);
            }
            Ok(Outcome::Saved) => {
                *self = Self {
                    save_confirmation: true,
                    preferences: self.preferences,
                    system_language: self.system_language,
                    settings_error: self.settings_error.take(),
                    ..Self::default()
                };
            }
            Ok(Outcome::Listed(entries)) => {
                self.notice(
                    Message::new(
                        format!("Archivos encontrados: {}", entries.len()),
                        format!("Files found: {}", entries.len()),
                    ),
                    false,
                );
                self.recovered = entries;
            }
            Ok(Outcome::Extracted(path, count)) => {
                self.notice(
                    Message::new(
                        format!("{count} archivo(s) extraídos en {}", path.display()),
                        format!("{count} file(s) extracted to {}", path.display()),
                    ),
                    false,
                );
                self.last_folder = Some(path);
            }
            Ok(Outcome::Generated(paths)) => self.add_keys(paths),
            Ok(Outcome::PreviewClosed) => self.notice(
                Message::new("Visor privado cerrado.", "Private viewer closed."),
                false,
            ),
            Err(error) => {
                let message = Message::from_error(error);
                if message.is_authentication_failure()
                    && let Some(mut dialog) = password_dialog.take()
                {
                    dialog.retry(message);
                    self.secret = Some(dialog);
                    self.notice(
                        Message::new("Audio listo para consultar.", "Audio ready to inspect."),
                        false,
                    );
                } else {
                    self.notice(message, true);
                }
            }
        }
    }

    fn capacity(&self) -> u64 {
        self.source.as_ref().map_or(0, |source| {
            archive::capacity_for(&source.layout, self.quality)
        })
    }

    fn refresh(&mut self) {
        self.occupied = protected_wav::measure(
            &self.files,
            self.quality,
            self.cipher,
            !self.hide_keys.is_empty(),
        )
        .map_err(Message::from_error);
        self.can_add = self.source.is_some()
            && protected_wav::space_for_file(
                &self.files,
                self.quality,
                self.cipher,
                !self.hide_keys.is_empty(),
                self.capacity(),
            )
            .unwrap_or(false);
    }

    fn payload_selection(&self) -> PayloadSelection {
        PayloadSelection {
            existing: self.files.clone(),
            quality: self.quality,
            cipher: self.cipher,
            keyed: !self.hide_keys.is_empty(),
            capacity: self.capacity(),
        }
    }

    fn add_files(&mut self, paths: &[PathBuf]) {
        if self.source.is_none() {
            self.notice(
                Message::new(
                    "Elige primero un audio portador.",
                    "Choose a carrier audio file first.",
                ),
                true,
            );
            return;
        }
        match self.payload_selection().add(paths) {
            Ok((paths, _)) => {
                self.files = paths;
                self.refresh();
                self.notice(
                    Message::new("Selección actualizada.", "Selection updated."),
                    false,
                );
            }
            Err(error) => self.notice(error, true),
        }
    }

    fn required_keys(&self) -> usize {
        self.recovery
            .as_ref()
            .and_then(|audio| audio.protection.as_ref())
            .map_or(0, |details| usize::from(details.key_count))
    }

    fn add_keys(&mut self, paths: Vec<PathBuf>) {
        let required = self.required_keys();
        let selected = if self.page == Page::Hide {
            &mut self.hide_keys
        } else {
            &mut self.recovery_keys
        };
        let mut combined = selected.clone();
        for path in paths {
            if !combined.contains(&path) {
                combined.push(path);
            }
        }
        if self.page == Page::Recover && combined.len() > required {
            self.notice(
                Message::new(
                    format!("Este audio requiere {required} archivo(s) llave."),
                    format!("This audio requires {required} key file(s)."),
                ),
                true,
            );
            return;
        }
        match keys::validate(&combined) {
            Ok(()) => {
                *selected = combined;
                self.recovered.clear();
                self.refresh();
                self.notice(
                    Message::new("Llaves seleccionadas.", "Key files selected."),
                    false,
                );
            }
            Err(error) => self.notice(Message::from_error(error), true),
        }
    }

    fn open_audio(&mut self, ctx: &Context, path: PathBuf) {
        let page = self.page;
        self.start(
            ctx,
            Message::new("Analizando audio…", "Analyzing audio…"),
            move || Preview::open(path, page).map(|audio| Outcome::Audio(page, audio)),
        );
    }

    fn request(&mut self, ctx: &Context, operation: Operation) {
        if matches!(operation, Operation::Save)
            || self
                .recovery
                .as_ref()
                .and_then(|audio| audio.protection.as_ref())
                .is_some_and(|details| details.encrypted)
        {
            self.secret = Some(SecretDialog::new(operation));
        } else {
            self.execute(ctx, operation, Zeroizing::new(String::new()));
        }
    }

    fn submit_unlock(&mut self, ctx: &Context, dialog: SecretDialog, password: Zeroizing<String>) {
        self.execute(ctx, dialog.operation.clone(), password);
        if self.job.is_some() {
            self.secret = Some(dialog);
        }
    }

    fn finish_password(
        &mut self,
        ctx: &Context,
        password: Zeroizing<String>,
        choose_destination: impl FnOnce(&Path, &str) -> Option<PathBuf>,
    ) {
        let Some(source) = &self.source else {
            return;
        };
        let Some(mut output) = choose_destination(&source.path, self.output_format) else {
            return;
        };
        if output.extension().is_none() {
            output.set_extension(self.output_format);
        }
        let source = source.path.clone();
        let (files, keys, quality, cipher) = (
            self.files.clone(),
            self.hide_keys.clone(),
            self.quality,
            self.cipher,
        );
        self.start(
            ctx,
            Message::new(
                "Guardando y verificando el audio…",
                "Saving and verifying audio…",
            ),
            move || {
                protected_wav::encode(&source, &output, &files, &keys, quality, cipher, || {
                    Ok(password)
                })?;
                Ok(Outcome::Saved)
            },
        );
    }

    fn execute(&mut self, ctx: &Context, operation: Operation, password: Zeroizing<String>) {
        let Some(source) = &self.recovery else {
            return;
        };
        let protected_hidewave = source
            .protection
            .as_ref()
            .is_some_and(|details| details.cipher.is_some());
        let source = source.path.clone();
        let keys = self.recovery_keys.clone();
        let lang = self.language();
        let status = if matches!(operation, Operation::Preview(_)) {
            Message::new(
                "Visor privado · cierra la ventana de la imagen para continuar.",
                "Private viewer · close the image window to continue.",
            )
        } else {
            Message::new("Leyendo archivos protegidos…", "Reading protected files…")
        };
        self.start(ctx, status, move || match operation {
            Operation::List => {
                viewer::list(&source, &keys, protected_hidewave, password).map(Outcome::Listed)
            }
            Operation::Extract(output) => {
                let count = protected_wav::extract(&source, &output, &keys, || Ok(password))?;
                Ok(Outcome::Extracted(output, count))
            }
            Operation::Preview(entry) => {
                viewer::show(&source, &keys, &entry, password, lang)?;
                Ok(Outcome::PreviewClosed)
            }
            Operation::Save => {
                unreachable!("El guardado pide el destino tras validar la contraseña")
            }
        });
    }
}

impl eframe::App for App {
    fn update(&mut self, ctx: &Context, frame: &mut eframe::Frame) {
        self.collect(ctx);
        let lang = self.language();
        let blocked = self.job.is_some()
            || self.secret.is_some()
            || self.key_dialog.is_some()
            || self.save_confirmation
            || self.settings_open
            || self.help.is_some();
        if self.job.is_some() && ctx.input(|input| input.viewport().close_requested()) {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
        }
        self.zones = Zones::default();
        let wide = ctx.content_rect().width() >= SIDEBAR_BREAKPOINT;
        let mut page_changed = false;
        let nav_frame = design::sidebar_frame(ctx.style().visuals.dark_mode);
        if wide {
            egui::SidePanel::left("sidebar")
                .exact_width(181.0)
                .resizable(false)
                .show_separator_line(false)
                .frame(nav_frame)
                .show(ctx, |ui| page_changed = self.navigation(ui, blocked, true));
        } else {
            egui::TopBottomPanel::top("compact-navigation")
                .frame(nav_frame)
                .show(ctx, |ui| page_changed = self.navigation(ui, blocked, false));
        }
        egui::TopBottomPanel::bottom("status").show(ctx, |ui| {
            ui.horizontal(|ui| {
                if self.job.is_some() {
                    ui.spinner();
                }
                if !blocked
                    && let Some(folder) = &self.last_folder
                    && ui
                        .small_button(lang.text("Abrir carpeta", "Open folder"))
                        .clicked()
                    && let Err(error) = open_folder(folder)
                {
                    self.notice(Message::from_error(error), true);
                }
                ui.add(
                    egui::Label::new(RichText::new(self.status.text(lang)).color(if self.failed {
                        ui.visuals().error_fg_color
                    } else {
                        ui.visuals().text_color()
                    }))
                    .wrap(),
                );
            });
        });
        let colors = Colors::new(ctx.style().visuals.dark_mode);
        egui::TopBottomPanel::bottom("main-action")
            .frame(
                egui::Frame::new()
                    .fill(colors.background)
                    .inner_margin(egui::Margin::symmetric(21, 9)),
            )
            .show(ctx, |ui| {
                ui.add_enabled_ui(
                    !blocked && !self.settings_open && self.help.is_none(),
                    |ui| self.main_action(ctx, frame, ui),
                );
            });
        egui::CentralPanel::default()
            .frame(
                egui::Frame::new()
                    .fill(colors.background)
                    .inner_margin(egui::Margin::symmetric(21, 12)),
            )
            .show(ctx, |ui| {
                let mut scroll = egui::ScrollArea::vertical()
                    .id_salt("workspace")
                    .auto_shrink([false, false]);
                if page_changed || self.save_confirmation {
                    scroll = scroll.vertical_scroll_offset(0.0);
                }
                scroll.show(ui, |ui| {
                    ui.add_enabled_ui(
                        !blocked && !self.settings_open && self.help.is_none(),
                        |ui| self.workspace(ctx, frame, ui),
                    );
                });
            });
        if self.settings_open {
            self.settings_open =
                !self
                    .preferences
                    .show(ctx, self.system_language, &mut self.settings_error);
        }
        if let Some(section) = &mut self.help
            && section.show(ctx, lang)
        {
            self.help = None;
        }
        if !blocked
            && !self.settings_open
            && self.help.is_none()
            && self.secret.is_none()
            && self.job.is_none()
        {
            self.drop_paths(ctx, frame);
        }
        if let Some(mut dialog) = self.secret.take() {
            match dialog.show(ctx, lang, self.job.is_some()) {
                SecretAction::Wait => self.secret = Some(dialog),
                SecretAction::Cancel => {}
                SecretAction::Submit => {
                    let password = dialog.take_password(ctx);
                    if matches!(dialog.operation, Operation::Save) {
                        self.finish_password(ctx, password, |source, format| {
                            let name = source.file_stem().unwrap_or_default().to_string_lossy();
                            rfd::FileDialog::new()
                                .set_parent(frame)
                                .add_filter(format.to_ascii_uppercase(), &[format])
                                .set_file_name(format!("{name}-hidewave.{format}"))
                                .save_file()
                        });
                    } else {
                        self.submit_unlock(ctx, dialog, password);
                    }
                }
            }
        }
        if self.save_confirmation {
            self.save_confirmation = !dialogs::save_confirmed(ctx, lang);
        }
        if let Some(mut dialog) = self.key_dialog.take() {
            if let Some((paths, entropy)) = dialog.show(ctx, frame, lang) {
                self.start(
                    ctx,
                    Message::new("Generando archivos llave…", "Generating key files…"),
                    move || {
                        keys::generate(&paths, &entropy)?;
                        Ok(Outcome::Generated(paths))
                    },
                );
            } else if !dialog.closed {
                self.key_dialog = Some(dialog);
            }
        }
    }
}

fn open_folder(path: &Path) -> io::Result<()> {
    let opener = if cfg!(windows) {
        "explorer.exe"
    } else if cfg!(target_os = "macos") {
        "open"
    } else {
        "xdg-open"
    };
    std::process::Command::new(opener)
        .arg(path)
        .spawn()
        .map(drop)
}

impl App {
    fn navigation(&mut self, ui: &mut Ui, blocked: bool, wide: bool) -> bool {
        let lang = self.language();
        let mut page_changed = false;
        let brand = |ui: &mut Ui| {
            ui.horizontal(|ui| {
                design::icon(ui, Icon::Wave, 27.0);
                ui.label(RichText::new("HideWave").size(22.0).strong());
            });
        };
        let mut sections = |ui: &mut Ui| {
            ui.add_enabled_ui(!blocked, |ui| {
                for (page, title) in [
                    (Page::Hide, lang.text("Ocultar archivos", "Hide files")),
                    (
                        Page::Recover,
                        lang.text("Recuperar archivos", "Recover files"),
                    ),
                ] {
                    if design::navigation_button(ui, title, self.page == page, wide) {
                        page_changed = self.switch_page(page);
                    }
                }
                if wide {
                    ui.separator();
                }
                if design::navigation_button(
                    ui,
                    lang.text("⚙  Configuración", "⚙  Settings"),
                    false,
                    wide,
                ) {
                    self.settings_open = true;
                }
                if design::navigation_button(ui, lang.text("?  Ayuda", "?  Help"), false, wide) {
                    self.help = Some(help::Section::Guide);
                }
            });
        };
        if wide {
            ui.set_min_width(151.0);
            design::sidebar_wave(ui, ui.max_rect().expand(14.0));
            brand(ui);
            ui.add_space(12.0);
            sections(ui);
        } else {
            ui.horizontal_wrapped(|ui| {
                brand(ui);
                ui.separator();
                sections(ui);
            });
        }
        page_changed
    }

    fn workspace(&mut self, ctx: &Context, frame: &eframe::Frame, ui: &mut Ui) {
        let lang = self.language();
        match self.page {
            Page::Hide => {
                design::hero(
                    ui,
                    Icon::Hide,
                    lang.text("Protege tus archivos", "Protect your files"),
                    lang.text(
                        "Oculta y protege archivos dentro de un audio",
                        "Hide and protect files inside audio",
                    ),
                );
                self.audio_panel(ctx, frame, ui);
                workspace_layout(ui, |index, column| {
                    if index == 0 {
                        self.payload_panel(frame, column);
                    } else {
                        self.capacity_panel(column);
                    }
                });
                design::card(ui, |ui| {
                    design::title(
                        ui,
                        Icon::Shield,
                        lang.text("Seguridad y exportación", "Security and export"),
                    );
                    workspace_layout(ui, |index, column| {
                        if index == 0 {
                            self.export_options(column);
                        } else {
                            self.keys_panel(frame, column);
                        }
                    });
                });
            }
            Page::Recover => {
                design::hero(
                    ui,
                    Icon::Recover,
                    lang.text("Recupera tus archivos", "Recover your files"),
                    lang.text(
                        "Extrae el contenido oculto de un audio protegido",
                        "Extract hidden files from protected audio",
                    ),
                );
                self.audio_panel(ctx, frame, ui);
                workspace_layout(ui, |index, column| {
                    if index == 0 {
                        self.protection_panel(column);
                    } else {
                        design::card(column, |ui| {
                            ui.set_min_height(111.0);
                            self.keys_panel(frame, ui);
                        });
                    }
                });
                self.recovered_panel(ctx, ui);
            }
        }
    }

    fn main_action(&mut self, ctx: &Context, frame: &eframe::Frame, ui: &mut Ui) {
        let lang = self.language();
        if self.page == Page::Hide {
            let can_save = !self.files.is_empty()
                && self.source.is_some()
                && self
                    .occupied
                    .as_ref()
                    .is_ok_and(|occupied| *occupied <= self.capacity());
            if design::primary(
                ui,
                lang.text("Guardar audio protegido…", "Save protected audio…"),
                can_save,
                true,
            )
            .clicked()
            {
                self.request(ctx, Operation::Save);
            }
        } else if design::primary(
            ui,
            lang.text("Extraer archivos…", "Extract files…"),
            self.can_recover(),
            true,
        )
        .clicked()
            && let Some(path) = rfd::FileDialog::new().set_parent(frame).pick_folder()
        {
            self.request(ctx, Operation::Extract(path));
        }
    }

    fn can_recover(&self) -> bool {
        self.recovery
            .as_ref()
            .is_some_and(|audio| audio.protection.is_some())
            && self.recovery_keys.len() == self.required_keys()
    }

    fn audio_panel(&mut self, ctx: &Context, frame: &eframe::Frame, ui: &mut Ui) {
        let lang = self.language();
        let hiding = self.page == Page::Hide;
        let preview = if hiding { &self.source } else { &self.recovery };
        let mut choose = false;
        let area = design::card(ui, |ui| {
            let colors = Colors::for_ui(ui);
            egui::Sides::new().shrink_left().truncate().show(
                ui,
                |ui| {
                    design::title(
                        ui,
                        Icon::Audio,
                        lang.text("Audio portador", "Carrier audio"),
                    )
                },
                |ui| {
                    if preview.is_some() {
                        choose = ui
                            .button(lang.text("Cambiar audio…", "Change audio…"))
                            .clicked();
                    }
                },
            );
            if let Some(audio) = preview {
                ui.add(egui::Label::new(RichText::new(filename(&audio.path)).strong()).truncate())
                    .on_hover_text(audio.path.display().to_string());
                let (rate, channels) = (audio.layout.sample_rate, audio.layout.channels);
                let prefix = if audio.converted_mp3 {
                    lang.text("MP3 convertido · ", "Converted MP3 · ")
                } else {
                    ""
                };
                ui.weak(lang.text(
                    format!("{prefix}{rate} Hz · PCM · {channels} canal(es)"),
                    format!("{prefix}{rate} Hz · PCM · {channels} channel(s)"),
                ));
                let (rect, _) = ui.allocate_exact_size(
                    egui::vec2(ui.available_width(), 72.0),
                    egui::Sense::hover(),
                );
                let painter = ui.painter_at(rect);
                painter.rect_filled(rect, 8, colors.tint);
                painter.hline(
                    rect.x_range(),
                    rect.center().y,
                    Stroke::new(1.0_f32, colors.border),
                );
                for (index, peak) in audio.peaks.iter().enumerate() {
                    let x = rect.left()
                        + (index as f32 + 0.5) / audio.peaks.len() as f32 * rect.width();
                    let height = peak * rect.height() * 0.43;
                    painter.line_segment(
                        [
                            Pos2::new(x, rect.center().y - height),
                            Pos2::new(x, rect.center().y + height),
                        ],
                        Stroke::new(1.2_f32, colors.accent),
                    );
                }
            } else {
                let (rect, response) = ui.allocate_exact_size(
                    egui::vec2(ui.available_width(), 119.0),
                    egui::Sense::click(),
                );
                let dragging = ctx.input(|input| !input.raw.hovered_files.is_empty());
                let hovering = response.hovered()
                    || (dragging
                        && pointer_position(ctx, frame).is_some_and(|point| rect.contains(point)));
                design::drop_outline(ui, rect, hovering);
                choose = response
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                    .clicked();
                ui.scope_builder(
                    egui::UiBuilder::new()
                        .max_rect(rect.shrink(8.0))
                        .layout(egui::Layout::top_down(egui::Align::Center)),
                    |ui| {
                        ui.spacing_mut().item_spacing.y = 4.0;
                        design::icon(ui, Icon::Upload, 29.0);
                        ui.label(
                            RichText::new(if hiding {
                                lang.text(
                                    "Arrastra tu audio aquí o haz clic para elegir",
                                    "Drop your audio here or click to choose",
                                )
                            } else {
                                lang.text(
                                    "Arrastra aquí el audio protegido o haz clic para elegir",
                                    "Drop protected audio here or click to choose",
                                )
                            })
                            .strong(),
                        );
                        ui.weak(if hiding {
                            lang.text(
                                "Formatos: WAV, FLAC, APE o MP3",
                                "Formats: WAV, FLAC, APE or MP3",
                            )
                        } else {
                            lang.text("Formatos: WAV, FLAC o APE", "Formats: WAV, FLAC or APE")
                        });
                        choose |= design::primary(
                            ui,
                            lang.text("Seleccionar audio…", "Select audio…"),
                            true,
                            false,
                        )
                        .clicked();
                    },
                );
            }
        });
        self.zones.audio = Some(area.response.rect.intersect(ui.clip_rect()));
        if choose && let Some(path) = audio_dialog(self.page, lang).set_parent(frame).pick_file() {
            self.open_audio(ctx, path);
        }
    }

    fn payload_panel(&mut self, frame: &eframe::Frame, ui: &mut Ui) {
        let lang = self.language();
        let mut add = false;
        let mut remove = None;
        let area = design::card(ui, |ui| {
            ui.set_min_height(141.0);
            design::title(
                ui,
                Icon::File,
                lang.text("Archivos para ocultar", "Files to hide"),
            );
            let hint = if self.source.is_none() {
                lang.text("Selecciona primero un audio.", "Choose audio first.")
            } else if !self.can_add {
                lang.text(
                    "La selección no deja espacio para otro archivo.",
                    "The selection leaves no room for another file.",
                )
            } else {
                lang.text(
                    "También puedes soltar archivos aquí.",
                    "You can also drop files here.",
                )
            };
            if self.files.is_empty() {
                ui.vertical_centered(|ui| {
                    design::icon(ui, Icon::Folder, 26.0);
                    ui.label(
                        RichText::new(lang.text("Aún no hay archivos", "No files to hide yet"))
                            .strong(),
                    );
                    ui.weak(hint);
                    add = ui
                        .add_enabled(
                            self.can_add,
                            egui::Button::new(lang.text("+  Agregar archivos…", "+  Add files…")),
                        )
                        .clicked();
                });
            } else {
                egui::Sides::new().show(
                    ui,
                    |ui| {
                        ui.weak(lang.text(
                            format!("{} seleccionados", self.files.len()),
                            format!("{} selected", self.files.len()),
                        ));
                    },
                    |ui| {
                        add = ui
                            .add_enabled(
                                self.can_add,
                                egui::Button::new(lang.text("+  Agregar…", "+  Add…")),
                            )
                            .clicked();
                    },
                );
                egui::ScrollArea::vertical()
                    .id_salt("payload")
                    .max_height(155.0)
                    .show(ui, |ui| {
                        for (index, path) in self.files.iter().enumerate() {
                            if payload_row(ui, path, lang) {
                                remove = Some(index);
                            }
                        }
                    });
                ui.weak(hint);
            }
        });
        self.zones.files = Some(area.response.rect.intersect(ui.clip_rect()));
        if let Some(index) = remove {
            self.files.remove(index);
            self.refresh();
        }
        if add {
            let directory = self
                .source
                .as_ref()
                .and_then(|audio| audio.path.parent())
                .map(Path::to_owned)
                .unwrap_or_else(|| std::env::current_dir().unwrap_or_default());
            let selection = self.payload_selection();
            match payload_dialog::pick(frame, &directory, lang, move |paths| {
                selection.describe(paths, lang)
            }) {
                Ok(Some(paths)) => {
                    self.add_files(&paths);
                    ui.ctx().request_repaint();
                }
                Ok(None) => {}
                Err(error) => self.notice(error, true),
            }
        }
    }

    fn recovered_panel(&mut self, ctx: &Context, ui: &mut Ui) {
        let lang = self.language();
        let can_preview = self
            .recovery
            .as_ref()
            .and_then(|audio| audio.protection.as_ref())
            .is_some_and(|details| details.cipher.is_some());
        let mut selected = None;
        design::card(ui, |ui| {
            design::title(
                ui,
                Icon::Folder,
                lang.text("Archivos encontrados", "Files found"),
            );
            if self.recovered.is_empty() {
                ui.vertical_centered(|ui| {
                    design::icon(ui, Icon::Folder, 29.0);
                    ui.label(
                        RichText::new(lang.text("Todavía no hay archivos", "No files yet"))
                            .strong(),
                    );
                    ui.weak(if self.recovery.is_none() {
                        lang.text(
                            "Abre un audio protegido para consultar su contenido.",
                            "Open protected audio to inspect its contents.",
                        )
                    } else {
                        lang.text(
                            "Selecciona Ver archivos para consultar el contenido.",
                            "Select View files to inspect the contents.",
                        )
                    });
                });
            } else {
                egui::ScrollArea::vertical()
                    .id_salt("recovered")
                    .max_height(185.0)
                    .show(ui, |ui| {
                        for entry in &self.recovered {
                            egui::Sides::new().shrink_left().truncate().show(
                                ui,
                                |ui| {
                                    ui.add(egui::Label::new(&entry.name).truncate())
                                        .on_hover_text(&entry.name)
                                },
                                |ui| {
                                    ui.weak(size(entry.size));
                                    if can_preview
                                        && viewer::supports(&entry.name)
                                        && ui
                                            .small_button(lang.text("Ver imagen", "View image"))
                                            .on_hover_text(lang.text(
                                                "Abrir en el visor privado",
                                                "Open in the private viewer",
                                            ))
                                            .clicked()
                                    {
                                        selected = Some(entry.clone());
                                    }
                                },
                            );
                        }
                    });
            }
            ui.vertical_centered(|ui| {
                if ui
                    .add_enabled(
                        self.can_recover(),
                        egui::Button::new(lang.text("Ver archivos", "View files")),
                    )
                    .clicked()
                {
                    self.request(ctx, Operation::List);
                }
            });
        });
        if let Some(entry) = selected {
            self.request(ctx, Operation::Preview(entry));
        }
    }

    fn capacity_panel(&mut self, ui: &mut Ui) {
        let lang = self.language();
        let old_quality = self.quality;
        design::card(ui, |ui| {
            ui.set_min_height(141.0);
            design::title(ui, Icon::Capacity, lang.text("Capacidad", "Capacity"));
            match &self.occupied {
                Ok(occupied) => {
                    let gross = self.capacity();
                    let (used, total) = (size(*occupied), size(gross));
                    ui.label(
                        RichText::new(
                            lang.text(format!("{used} de {total}"), format!("{used} of {total}")),
                        )
                        .size(21.0)
                        .strong(),
                    );
                    let colors = Colors::for_ui(ui);
                    ui.add(
                        egui::ProgressBar::new((*occupied as f32 / gross.max(1) as f32).min(1.0))
                            .desired_height(8.0)
                            .fill(colors.action),
                    );
                    if *occupied > gross {
                        let shortfall = size(*occupied - gross);
                        ui.colored_label(
                            ui.visuals().error_fg_color,
                            lang.text(
                                format!("Faltan {shortfall}."),
                                format!("{shortfall} more needed."),
                            ),
                        );
                    } else if self.source.is_some() {
                        let free = size(gross - *occupied);
                        ui.weak(lang.text(format!("{free} libres"), format!("{free} free")));
                    }
                }
                Err(error) => {
                    ui.colored_label(ui.visuals().error_fg_color, error.text(lang));
                }
            }
            egui::Sides::new().show(
                ui,
                |ui| {
                    ui.label(lang.text("Calidad del audio", "Audio quality"));
                },
                |ui| {
                    egui::ComboBox::from_id_salt("quality")
                        .width(93.0)
                        .selected_text(quality_name(self.quality, lang))
                        .show_ui(ui, |ui| {
                            for quality in Quality::ALL {
                                ui.selectable_value(
                                    &mut self.quality,
                                    quality,
                                    quality_name(quality, lang),
                                );
                            }
                        });
                },
            );
        });
        if old_quality != self.quality {
            self.refresh();
        }
    }

    fn protection_panel(&self, ui: &mut Ui) {
        let lang = self.language();
        design::card(ui, |ui| {
            ui.set_min_height(111.0);
            design::title(ui, Icon::Shield, lang.text("Protección", "Protection"));
            if let Some(details) = self
                .recovery
                .as_ref()
                .and_then(|audio| audio.protection.as_ref())
            {
                let format = details.format;
                let quality = quality_name(details.quality, lang);
                ui.label(
                    RichText::new(lang.text(
                        format!("{format} · Calidad {quality}"),
                        format!("{format} · {quality} quality"),
                    ))
                    .strong(),
                );
                ui.weak(if details.encrypted {
                    lang.text("Requiere contraseña", "Password required")
                } else {
                    lang.text("Sin contraseña", "No password")
                });
            } else if self.recovery.is_some() {
                ui.weak(lang.text(
                    "No se detectó protección compatible.",
                    "No supported protection found.",
                ));
            } else {
                ui.weak(lang.text(
                    "Selecciona un audio para detectar su protección.",
                    "Select audio to detect its protection.",
                ));
            }
        });
    }

    fn export_options(&mut self, ui: &mut Ui) {
        let lang = self.language();
        let old_cipher = self.cipher;
        ui.horizontal_wrapped(|ui| {
            ui.vertical(|ui| {
                ui.label(lang.text("Algoritmo de cifrado", "Encryption algorithm"));
                egui::ComboBox::from_id_salt("cipher")
                    .width(146.0)
                    .selected_text(cipher_name(self.cipher))
                    .show_ui(ui, |ui| {
                        for cipher in [Cipher::Aes, Cipher::ChaCha] {
                            ui.selectable_value(&mut self.cipher, cipher, cipher_name(cipher));
                        }
                    });
            });
            ui.vertical(|ui| {
                ui.label(lang.text("Formato de salida", "Output format"));
                egui::ComboBox::from_id_salt("output-format")
                    .width(90.0)
                    .selected_text(self.output_format.to_ascii_uppercase())
                    .show_ui(ui, |ui| {
                        for format in ["wav", "flac", "ape"] {
                            ui.selectable_value(
                                &mut self.output_format,
                                format,
                                format.to_ascii_uppercase(),
                            );
                        }
                    });
            });
        });
        if old_cipher != self.cipher {
            self.refresh();
        }
    }

    fn keys_panel(&mut self, frame: &eframe::Frame, ui: &mut Ui) {
        let lang = self.language();
        let is_hide = self.page == Page::Hide;
        let required = self.required_keys();
        let selected = if is_hide {
            &mut self.hide_keys
        } else {
            &mut self.recovery_keys
        };
        let mut remove = None;
        let mut choose = false;
        let mut generate = false;
        let area = ui.scope(|ui| {
            ui.set_min_width(ui.available_width());
            design::title(ui, Icon::Key, lang.text("Archivos llave", "Key files"));
            ui.weak(if is_hide {
                lang.text(
                    format!("{} seleccionados · Opcionales", selected.len()),
                    format!("{} selected · Optional", selected.len()),
                )
            } else {
                lang.text(
                    format!("{} de {} requeridos", selected.len(), required),
                    format!("{} of {} required", selected.len(), required),
                )
            });
            egui::ScrollArea::vertical()
                .id_salt("keys")
                .max_height(117.0)
                .show(ui, |ui| {
                    for (index, key) in selected.iter().enumerate() {
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.small_button(lang.text("Quitar", "Remove")).clicked() {
                                remove = Some(index);
                            }
                            ui.with_layout(
                                egui::Layout::left_to_right(egui::Align::Center),
                                |ui| {
                                    ui.add(egui::Label::new(filename(key)).truncate())
                                        .on_hover_text(key.display().to_string());
                                },
                            );
                        });
                    }
                });
            ui.horizontal_wrapped(|ui| {
                choose = ui
                    .add_enabled(
                        is_hide || selected.len() < required,
                        egui::Button::new(lang.text("Elegir llaves…", "Choose key files…")),
                    )
                    .clicked();
                if is_hide {
                    generate = ui
                        .button(lang.text("Generar llaves…", "Generate key files…"))
                        .clicked();
                }
            });
        });
        self.zones.keys = Some(area.response.rect.intersect(ui.clip_rect()));
        if let Some(index) = remove {
            selected.remove(index);
            self.recovered.clear();
            self.refresh();
        }
        if choose && let Some(paths) = rfd::FileDialog::new().set_parent(frame).pick_files() {
            self.add_keys(paths);
        }
        if generate {
            self.key_dialog = Some(KeyDialog::new(lang));
        }
    }

    fn drop_paths(&mut self, ctx: &Context, frame: &eframe::Frame) {
        let paths: Vec<_> = ctx.input(|input| {
            input
                .raw
                .dropped_files
                .iter()
                .filter_map(|file| file.path.clone())
                .collect()
        });
        if paths.is_empty() {
            return;
        }
        let point = pointer_position(ctx, frame);
        let over = |zone: Option<Rect>| {
            zone.zip(point)
                .is_some_and(|(zone, point)| zone.contains(point))
        };
        let audio_like = paths.len() == 1
            && paths[0]
                .extension()
                .and_then(|ext| ext.to_str())
                .is_some_and(|ext| {
                    ["wav", "flac", "ape", "mp3"]
                        .iter()
                        .any(|known| ext.eq_ignore_ascii_case(known))
                });
        if over(self.zones.keys) {
            self.add_keys(paths);
        } else if over(self.zones.files) {
            self.add_files(&paths);
        } else if over(self.zones.audio) || audio_like || self.page == Page::Recover {
            if paths.len() == 1 {
                self.open_audio(ctx, paths.into_iter().next().expect("un archivo"));
            } else {
                self.notice(
                    Message::new(
                        "Suelta un solo audio portador.",
                        "Drop one carrier audio file at a time.",
                    ),
                    true,
                );
            }
        } else {
            self.add_files(&paths);
        }
    }
}

#[cfg(windows)]
fn pointer_position(ctx: &Context, frame: &eframe::Frame) -> Option<Pos2> {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use windows_sys::Win32::{
        Foundation::POINT, Graphics::Gdi::ScreenToClient, UI::WindowsAndMessaging::GetCursorPos,
    };
    if let RawWindowHandle::Win32(window) = frame.window_handle().ok()?.as_raw() {
        let mut point = POINT { x: 0, y: 0 };
        // The live frame owns the window handle. Both calls write into the local point.
        if unsafe {
            GetCursorPos(&mut point) != 0 && ScreenToClient(window.hwnd.get() as _, &mut point) != 0
        } {
            return Some(Pos2::new(point.x as f32, point.y as f32) / ctx.pixels_per_point());
        }
    }
    ctx.input(|input| input.pointer.hover_pos())
}

#[cfg(not(windows))]
fn pointer_position(ctx: &Context, _: &eframe::Frame) -> Option<Pos2> {
    ctx.input(|input| input.pointer.hover_pos())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    fn finish(app: &mut App, ctx: &Context) {
        let deadline = Instant::now() + Duration::from_secs(10);
        while app.job.is_some() && Instant::now() < deadline {
            app.collect(ctx);
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(app.job.is_none());
        assert!(!app.failed, "{}", app.status);
    }

    fn write_wav(path: &Path, sample_width: hidewave::wav::SampleWidth) {
        let alignment = sample_width.bytes() as u16;
        let pcm_len = 2000 * u32::from(alignment);
        let mut wav = b"RIFF".to_vec();
        wav.extend((36 + pcm_len).to_le_bytes());
        wav.extend(b"WAVEfmt \x10\0\0\0\x01\0\x01\0");
        wav.extend(44_100u32.to_le_bytes());
        wav.extend((44_100 * u32::from(alignment)).to_le_bytes());
        wav.extend(alignment.to_le_bytes());
        wav.extend((sample_width.bits() as u16).to_le_bytes());
        wav.extend(b"data");
        wav.extend(pcm_len.to_le_bytes());
        wav.resize(44 + pcm_len as usize, 0);
        wav[44 + alignment as usize - 1] = 64;
        fs::write(path, wav).unwrap();
    }

    #[test]
    fn window_workflow_rejects_overflow_and_recovers_exact_capacity() {
        let dir = tempfile::tempdir().unwrap();
        let carrier = dir.path().join("carrier.wav");
        let payload = dir.path().join("foo.bin");
        let oversized = dir.path().join("large.bin");
        let key = dir.path().join("key.txt");
        write_wav(&carrier, hidewave::wav::SampleWidth::Bits16);
        fs::write(&payload, vec![17; 885]).unwrap();
        fs::write(&oversized, vec![0; 3000]).unwrap();
        keys::generate(std::slice::from_ref(&key), b"prueba de entrada adicional").unwrap();
        let ctx = Context::default();
        let mut app = App::default();
        assert!(!app.can_add);
        app.open_audio(&ctx, carrier);
        finish(&mut app, &ctx);
        assert!(app.can_add);
        app.add_files(&[payload.clone(), oversized]);
        assert!(app.failed && app.files.is_empty());
        app.add_keys(vec![key.clone()]);
        app.add_files(std::slice::from_ref(&payload));
        assert!(!app.can_add && app.occupied == Ok(app.capacity()));
        app.output_format = "wav";
        let output = dir.path().join("protected.wav");
        app.request(&ctx, Operation::Save);
        assert!(app.job.is_none() && !output.exists());
        let dialog = app.secret.take().unwrap();
        assert!(matches!(dialog.operation, Operation::Save));
        app.finish_password(&ctx, Zeroizing::new("prueba segura".into()), |_, _| None);
        assert!(app.job.is_none() && !output.exists() && app.files.len() == 1);
        let existing = dir.path().join("existing.wav");
        fs::write(&existing, b"conservar").unwrap();
        app.finish_password(&ctx, Zeroizing::new("prueba segura".into()), |_, _| {
            Some(existing.clone())
        });
        let failed = app
            .job
            .as_ref()
            .unwrap()
            .recv_timeout(Duration::from_secs(10))
            .unwrap();
        assert!(failed.is_err());
        app.job = None;
        assert!(app.source.is_some() && app.hide_keys.len() == 1 && !app.save_confirmation);
        assert_eq!(fs::read(existing).unwrap(), b"conservar");
        app.finish_password(&ctx, Zeroizing::new("prueba segura".into()), |_, format| {
            assert_eq!(format, "wav");
            Some(output.clone())
        });
        finish(&mut app, &ctx);
        assert!(app.save_confirmation && output.is_file());
        assert!(app.source.is_none() && app.files.is_empty() && app.hide_keys.is_empty());
        assert!(!app.can_add && app.occupied == Ok(0) && app.last_folder.is_none());
        assert_eq!(app.status, App::default().status);
        app.save_confirmation = false;
        assert!(app.switch_page(Page::Recover));
        app.open_audio(&ctx, output);
        finish(&mut app, &ctx);
        app.add_keys(vec![key]);
        app.request(&ctx, Operation::List);
        let dialog = app.secret.take().unwrap();
        app.submit_unlock(&ctx, dialog, Zeroizing::new("contraseña equivocada".into()));
        finish(&mut app, &ctx);
        assert!(app.recovered.is_empty());
        let retry = app
            .secret
            .take()
            .expect("Se puede volver a introducir la contraseña");
        assert!(matches!(retry.operation, Operation::List));
        app.submit_unlock(&ctx, retry, Zeroizing::new("prueba segura".into()));
        finish(&mut app, &ctx);
        assert!(app.secret.is_none());
        assert_eq!(app.recovered[0].name, "foo.bin");
        let extracted = dir.path().join("recovered");
        app.execute(
            &ctx,
            Operation::Extract(extracted.clone()),
            Zeroizing::new("prueba segura".into()),
        );
        finish(&mut app, &ctx);
        assert_eq!(
            fs::read(extracted.join("foo.bin")).unwrap(),
            fs::read(payload).unwrap()
        );
        assert!(app.switch_page(Page::Hide));
        assert!(app.recovery.is_none() && app.recovery_keys.is_empty() && app.recovered.is_empty());
        assert!(!app.failed && app.last_folder.is_none());
        assert!(extracted.join("foo.bin").exists());
    }

    #[test]
    fn desktop_saves_flac_by_default_when_destination_has_no_extension() {
        let ctx = Context::default();
        let mut app = App::default();
        assert_eq!(app.output_format, "flac");
        app.output_format = "wav";
        assert!(app.switch_page(Page::Recover));
        assert!(app.switch_page(Page::Hide));
        assert_eq!(app.output_format, "flac");

        if !["ffmpeg", "ffprobe"].iter().all(|program| {
            std::process::Command::new(program)
                .arg("-version")
                .output()
                .is_ok_and(|output| output.status.success())
        }) {
            return;
        }

        let folder = tempfile::tempdir().unwrap();
        let carrier = folder.path().join("carrier.wav");
        let payload = folder.path().join("note.txt");
        let output = folder.path().join("protected");
        write_wav(&carrier, hidewave::wav::SampleWidth::Bits24);
        fs::write(&payload, b"HideWave").unwrap();
        app.open_audio(&ctx, carrier);
        finish(&mut app, &ctx);
        assert!(
            app.source
                .as_ref()
                .unwrap()
                .peaks
                .iter()
                .any(|&peak| peak > 0.0)
        );
        app.add_files(&[payload]);
        app.request(&ctx, Operation::Save);
        let dialog = app.secret.take().unwrap();
        assert!(matches!(dialog.operation, Operation::Save));
        app.finish_password(&ctx, Zeroizing::new("test password".into()), |_, format| {
            assert_eq!(format, "flac");
            Some(output.clone())
        });
        finish(&mut app, &ctx);
        assert!(!output.exists());
        let output = output.with_extension("flac");
        assert_eq!(&fs::read(&output).unwrap()[..4], b"fLaC");
        assert_eq!(audio::open(&output).unwrap().layout.sample_width.bits(), 24);
        assert_eq!(app.output_format, "flac");

        app.save_confirmation = false;
        assert!(app.switch_page(Page::Recover));
        app.open_audio(&ctx, output);
        finish(&mut app, &ctx);
        app.execute(
            &ctx,
            Operation::List,
            Zeroizing::new("test password".into()),
        );
        finish(&mut app, &ctx);
        assert_eq!(app.recovered[0].name, "note.txt");
    }

    #[test]
    fn workspace_uses_rows_at_minimum_width_and_columns_when_roomy() {
        for (width, side_by_side) in [(MIN_WINDOW[0], false), (1000.0, true)] {
            let ctx = Context::default();
            let input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(
                    Pos2::ZERO,
                    egui::vec2(width, MIN_WINDOW[1]),
                )),
                ..Default::default()
            };
            let mut positions = [Pos2::ZERO; 2];
            let _ = ctx.run(input, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    workspace_layout(ui, |index, column| {
                        positions[index] = column.label(format!("Panel {index}")).rect.min;
                    });
                });
            });
            assert_eq!(positions[1].x > positions[0].x, side_by_side);
            assert_eq!(positions[1].y > positions[0].y, !side_by_side);
        }
    }

    #[test]
    fn payload_rows_show_each_selected_filename_and_capacity_counts_existing_files() {
        let folder = tempfile::tempdir().unwrap();
        let first = folder.path().join("foto de viaje.png");
        let second = folder.path().join("notas.txt");
        let large = folder.path().join("demasiado grande.bin");
        fs::write(&first, [0; 120]).unwrap();
        fs::write(&second, [0; 40]).unwrap();
        fs::write(&large, [0; 3_000]).unwrap();
        let selection = PayloadSelection {
            existing: vec![first.clone()],
            quality: Quality::Medium,
            cipher: Cipher::Aes,
            keyed: false,
            capacity: 1000,
        };
        let (paths, occupied) = selection.add(&[second.clone(), first.clone()]).unwrap();
        assert_eq!(paths, vec![first, second]);
        assert!(
            selection
                .describe(&paths, Language::Spanish)
                .unwrap()
                .contains(&size(occupied))
        );
        assert!(
            selection
                .describe(&[large], Language::Spanish)
                .unwrap_err()
                .contains("Faltan")
        );
        let ctx = Context::default();
        let output = ctx.run(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(400.0, 220.0))),
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    for path in &paths {
                        assert!(!payload_row(ui, path, Language::Spanish));
                    }
                });
            },
        );
        fn contains_text(shape: &egui::Shape, expected: &str) -> bool {
            match shape {
                egui::Shape::Text(text) => text.galley.job.text == expected,
                egui::Shape::Vec(shapes) => {
                    shapes.iter().any(|shape| contains_text(shape, expected))
                }
                _ => false,
            }
        }
        for path in &paths {
            assert!(
                output
                    .shapes
                    .iter()
                    .any(|shape| contains_text(&shape.shape, &filename(path)))
            );
        }
    }
}
