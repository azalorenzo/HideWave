use std::path::PathBuf;
use std::time::Instant;

use eframe::egui::{self, Align2, Context, FontId, Pos2, RichText, Sense, Vec2};
use sha2::{Digest, Sha256};
use zeroize::{Zeroize, Zeroizing};

use super::{
    Operation,
    design::{self, Colors},
};
use hidewave::messages::{Language, Message};

pub enum SecretAction {
    Wait,
    Cancel,
    Submit,
}

const PASSWORD_ID: &str = "secret-password";
const REPEAT_ID: &str = "secret-repeat";

pub struct SecretDialog {
    pub operation: Operation,
    password: Zeroizing<String>,
    repeat: Zeroizing<String>,
    show_password: bool,
    show_repeat: bool,
    focus_password: bool,
    checked_password: bool,
    checked_repeat: bool,
    error: Option<Message>,
}

impl SecretDialog {
    pub fn new(operation: Operation) -> Self {
        Self {
            operation,
            password: Zeroizing::new(String::new()),
            repeat: Zeroizing::new(String::new()),
            show_password: false,
            show_repeat: false,
            focus_password: true,
            checked_password: false,
            checked_repeat: false,
            error: None,
        }
    }

    pub fn retry(&mut self, error: Message) {
        self.error = Some(error);
        self.focus_password = true;
    }

    pub fn clear_editors(ctx: &Context) {
        for name in [PASSWORD_ID, REPEAT_ID] {
            let id = egui::Id::new(name);
            egui::text_edit::TextEditState::default().store(ctx, id);
            ctx.memory_mut(|memory| memory.surrender_focus(id));
        }
    }

    pub fn take_password(&mut self, ctx: &Context) -> Zeroizing<String> {
        Self::clear_editors(ctx);
        self.repeat.zeroize();
        self.show_password = false;
        self.show_repeat = false;
        self.error = None;
        std::mem::take(&mut self.password)
    }

    pub fn show(&mut self, ctx: &Context, lang: Language, busy: bool) -> SecretAction {
        let saving = matches!(self.operation, Operation::Save);
        let (title, explanation, submit_label) = if saving {
            (
                lang.text("Establece una contraseña", "Set a password"),
                lang.text(
                    "La necesitarás para recuperar tus archivos.",
                    "You will need it to recover your files.",
                ),
                lang.text("Elegir destino", "Choose destination"),
            )
        } else {
            (
                lang.text("Introduce la contraseña", "Enter the password"),
                lang.text(
                    "Usa la contraseña con la que protegiste el audio.",
                    "Use the password you chose to protect the audio.",
                ),
                lang.text("Desbloquear", "Unlock"),
            )
        };
        let colors = Colors::new(ctx.style().visuals.dark_mode);
        let frame = egui::Frame::popup(&ctx.style())
            .fill(colors.card)
            .stroke(egui::Stroke::new(1.0_f32, colors.border))
            .inner_margin(22)
            .corner_radius(15);
        let enter_from_field = ctx.input(|input| input.key_pressed(egui::Key::Enter))
            && ctx.memory(|memory| {
                memory.has_focus(egui::Id::new(PASSWORD_ID))
                    || memory.has_focus(egui::Id::new(REPEAT_ID))
            });

        let mut submit = false;
        let mut cancel = false;
        let modal = egui::Modal::new(egui::Id::new("password-modal"))
            .frame(frame)
            .show(ctx, |ui| {
                ui.set_width(401.0);
                design::hero(ui, design::Icon::Hide, title, explanation);
                ui.add_space(12.0);
                if busy {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label(if matches!(self.operation, Operation::Preview(_)) {
                            lang.text("Abriendo el visor privado…", "Opening the private viewer…")
                        } else {
                            lang.text("Desbloqueando el audio…", "Unlocking audio…")
                        });
                    });
                    return;
                }

                let password = password_field(
                    ui,
                    PASSWORD_ID,
                    if saving {
                        lang.text("Nueva contraseña", "New password")
                    } else {
                        lang.text("Contraseña", "Password")
                    },
                    &mut self.password,
                    &mut self.show_password,
                    lang,
                );
                if self.focus_password {
                    password.input.request_focus();
                    self.focus_password = false;
                }
                if password.input.changed() {
                    self.error = None;
                }
                self.checked_password |= password.input.lost_focus() && !password.toggled;

                let mut confirmation = None;
                if saving {
                    let long_enough = self.password.chars().count() >= 8;
                    let guidance =
                        lang.text("Usa al menos 8 caracteres.", "Use at least 8 characters.");
                    if self.checked_password && !long_enough {
                        ui.colored_label(ui.visuals().error_fg_color, guidance);
                    } else {
                        ui.weak(guidance);
                    }
                    ui.add_space(3.0);
                    let repeat = password_field(
                        ui,
                        REPEAT_ID,
                        lang.text("Confirma la contraseña", "Confirm password"),
                        &mut self.repeat,
                        &mut self.show_repeat,
                        lang,
                    );
                    self.checked_repeat |= repeat.input.lost_focus() && !repeat.toggled;
                    if self.checked_repeat && *self.password != *self.repeat {
                        ui.colored_label(
                            ui.visuals().error_fg_color,
                            lang.text(
                                "Las contraseñas deben coincidir.",
                                "The passwords must match.",
                            ),
                        );
                    }
                    confirmation = Some(repeat.input);
                } else if let Some(error) = &self.error {
                    ui.colored_label(ui.visuals().error_fg_color, error.text(lang));
                }

                ui.add_space(11.0);
                ui.separator();
                let button_size = egui::vec2(148.0, 34.0);
                let gap = 12.0;
                let group_size = egui::vec2(button_size.x * 2.0 + gap, button_size.y);
                let (row, _) = ui.allocate_exact_size(
                    egui::vec2(ui.available_width(), button_size.y),
                    egui::Sense::hover(),
                );
                ui.scope_builder(
                    egui::UiBuilder::new()
                        .max_rect(egui::Rect::from_center_size(row.center(), group_size))
                        .layout(egui::Layout::left_to_right(egui::Align::Center)),
                    |ui| {
                        ui.spacing_mut().item_spacing.x = gap;
                        cancel = ui
                            .add(
                                egui::Button::new(lang.text("Cancelar", "Cancel"))
                                    .min_size(button_size)
                                    .corner_radius(7),
                            )
                            .clicked();
                        submit =
                            design::primary_sized(ui, submit_label, true, button_size).clicked();
                    },
                );
                submit |= enter_from_field;
                if submit && saving {
                    if self.password.chars().count() < 8 {
                        self.checked_password = true;
                        password.input.request_focus();
                        submit = false;
                    } else if *self.password != *self.repeat {
                        self.checked_repeat = true;
                        if let Some(field) = confirmation {
                            field.request_focus();
                        }
                        submit = false;
                    }
                    if !submit {
                        ctx.request_repaint();
                    }
                }
            });

        // A click outside the dialog shouldn't erase a password someone is typing.
        let escape = !busy
            && modal.is_top_modal
            && ctx.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
        if cancel || escape {
            Self::clear_editors(ctx);
            SecretAction::Cancel
        } else if submit {
            SecretAction::Submit
        } else {
            SecretAction::Wait
        }
    }
}

struct PasswordField {
    input: egui::Response,
    toggled: bool,
}

fn password_field(
    ui: &mut egui::Ui,
    id: &str,
    title: &str,
    value: &mut String,
    visible: &mut bool,
    lang: Language,
) -> PasswordField {
    let label = ui.label(RichText::new(title).strong());
    let colors = Colors::for_ui(ui);
    ui.horizontal(|ui| {
        let toggle_label = if *visible {
            lang.text("Ocultar", "Hide")
        } else {
            lang.text("Mostrar", "Show")
        };
        let field_width = ui.available_width() - 80.0 - ui.spacing().item_spacing.x;
        let input = ui
            .add_sized(
                [field_width, 36.0],
                egui::TextEdit::singleline(value)
                    .id(egui::Id::new(id))
                    .password(!*visible)
                    .margin(egui::Margin::symmetric(10, 8))
                    .background_color(colors.tint)
                    .vertical_align(egui::Align::Center),
            )
            .labelled_by(label.id);
        let toggle = ui.add(
            egui::Button::new(toggle_label)
                .min_size(egui::vec2(80.0, 36.0))
                .corner_radius(7),
        );
        let toggled = toggle.clicked();
        if toggled {
            *visible = !*visible;
            input.request_focus();
            ui.ctx().request_repaint();
        }
        PasswordField { input, toggled }
    })
    .inner
}

#[cfg(test)]
mod password_tests {
    use super::*;

    fn render(dialog: &mut SecretDialog, ctx: &Context, key: Option<egui::Key>) -> SecretAction {
        let events = key
            .map(|key| egui::Event::Key {
                key,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            })
            .into_iter()
            .collect();
        let mut action = SecretAction::Wait;
        let _ = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    Pos2::ZERO,
                    egui::vec2(620.0, 500.0),
                )),
                events,
                ..Default::default()
            },
            |ctx| action = dialog.show(ctx, Language::Spanish, false),
        );
        action
    }

    #[test]
    fn password_actions_are_centered_at_the_minimum_window_size() {
        fn text_position(shape: &egui::Shape, expected: &str) -> Option<Pos2> {
            match shape {
                egui::Shape::Text(text) if text.galley.job.text == expected => {
                    Some(text.pos + text.galley.size() / 2.0)
                }
                egui::Shape::Vec(shapes) => shapes
                    .iter()
                    .find_map(|shape| text_position(shape, expected)),
                _ => None,
            }
        }

        for (lang, dark, saving) in [
            (Language::Spanish, false, true),
            (Language::English, true, true),
            (Language::Spanish, true, false),
            (Language::English, false, false),
        ] {
            let ctx = Context::default();
            ctx.set_theme(if dark {
                egui::Theme::Dark
            } else {
                egui::Theme::Light
            });
            let operation = if saving {
                Operation::Save
            } else {
                Operation::List
            };
            let mut dialog = SecretDialog::new(operation);
            let mut shapes = Vec::new();
            for _ in 0..3 {
                let output = ctx.run(
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(
                            Pos2::ZERO,
                            egui::vec2(620.0, 500.0),
                        )),
                        ..Default::default()
                    },
                    |ctx| {
                        dialog.show(ctx, lang, false);
                    },
                );
                shapes = output.shapes;
            }
            let position = |label| {
                shapes
                    .iter()
                    .find_map(|shape| text_position(&shape.shape, label))
                    .unwrap()
            };
            let cancel = position(lang.text("Cancelar", "Cancel"));
            let submit = position(if saving {
                lang.text("Elegir destino", "Choose destination")
            } else {
                lang.text("Desbloquear", "Unlock")
            });
            assert!(
                (submit.x - cancel.x - 160.0).abs() < 2.0,
                "{cancel:?} vs {submit:?}"
            );
            assert!(
                ((submit.x + cancel.x) / 2.0 - 310.0).abs() < 2.0,
                "{cancel:?} vs {submit:?}"
            );
            assert!(
                (cancel.y - submit.y).abs() < 2.0,
                "{cancel:?} vs {submit:?}"
            );
        }
    }

    #[test]
    fn enter_focuses_the_field_that_needs_correction_and_submits_a_match() {
        let ctx = Context::default();
        let mut dialog = SecretDialog::new(Operation::Save);
        render(&mut dialog, &ctx, None);
        assert!(ctx.memory(|memory| memory.has_focus(egui::Id::new(PASSWORD_ID))));
        assert!(!dialog.checked_password);
        assert!(matches!(
            render(&mut dialog, &ctx, Some(egui::Key::Enter)),
            SecretAction::Wait
        ));
        assert!(dialog.checked_password);
        assert!(ctx.memory(|memory| memory.has_focus(egui::Id::new(PASSWORD_ID))));

        dialog.password.push_str("contraseña");
        assert!(matches!(
            render(&mut dialog, &ctx, Some(egui::Key::Enter)),
            SecretAction::Wait
        ));
        assert!(dialog.checked_repeat);
        assert!(ctx.memory(|memory| memory.has_focus(egui::Id::new(REPEAT_ID))));

        dialog.repeat.push_str("contraseña");
        assert!(matches!(
            render(&mut dialog, &ctx, Some(egui::Key::Enter)),
            SecretAction::Submit
        ));
        assert_eq!(&*dialog.take_password(&ctx), "contraseña");
        assert!(dialog.repeat.is_empty());
        assert!(!ctx.memory(|memory| memory.has_focus(egui::Id::new(REPEAT_ID))));
    }
}

pub fn save_confirmed(ctx: &Context, lang: Language) -> bool {
    egui::Modal::new(egui::Id::new("save-complete"))
        .show(ctx, |ui| {
            ui.heading(lang.text("Audio guardado", "Audio saved"));
            ui.label(lang.text(
                "El audio se guardó correctamente.",
                "The audio was saved successfully.",
            ));
            if ui.button(lang.text("Aceptar", "OK")).clicked() {
                ui.close();
            }
        })
        .should_close()
}

const MOVES: usize = 96;
const COLS: usize = 16;
const ROWS: usize = 8;

pub struct KeyDialog {
    started: Instant,
    last: Option<Pos2>,
    moves: usize,
    cells: [u8; COLS * ROWS],
    entropy: Sha256,
    stem: String,
    extension: String,
    count: u16,
    error: Option<Message>,
    pub closed: bool,
}

impl KeyDialog {
    pub fn new(lang: Language) -> Self {
        let mut cells = [0; COLS * ROWS];
        let _ = getrandom::fill(&mut cells);
        Self {
            started: Instant::now(),
            last: None,
            moves: 0,
            cells,
            entropy: Sha256::new(),
            stem: lang.text("hidewave-llave", "hidewave-key").into(),
            extension: "key".into(),
            count: 1,
            error: None,
            closed: false,
        }
    }

    pub fn show(
        &mut self,
        ctx: &Context,
        frame: &eframe::Frame,
        lang: Language,
    ) -> Option<(Vec<PathBuf>, [u8; 32])> {
        let mut open = true;
        let mut save = false;
        let grid_width = (ctx.content_rect().width() - 48.0).min(560.0);
        egui::Window::new(lang.text("Generar archivos llave", "Generate key files"))
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
            .show(ctx, |ui| {
                ui.label(lang.text(
                    "Mueve el puntero por la cuadrícula en distintas direcciones.",
                    "Move the pointer around the grid in different directions.",
                ));
                let (grid, response) =
                    ui.allocate_exact_size(Vec2::new(grid_width, 192.0), Sense::hover());
                if let Some(point) = response.hover_pos()
                    && self
                        .last
                        .is_none_or(|previous| previous.distance(point) >= 2.0)
                {
                    let coordinates = point - grid.min;
                    self.entropy.update(coordinates.x.to_le_bytes());
                    self.entropy.update(coordinates.y.to_le_bytes());
                    self.entropy
                        .update(self.started.elapsed().as_nanos().to_le_bytes());
                    let digest = self.entropy.clone().finalize();
                    let column =
                        ((coordinates.x / grid.width() * COLS as f32) as usize).min(COLS - 1);
                    let row =
                        ((coordinates.y / grid.height() * ROWS as f32) as usize).min(ROWS - 1);
                    for (index, &byte) in digest.iter().take(12).enumerate() {
                        self.cells[(row * COLS + column + index * 7) % self.cells.len()] = byte;
                    }
                    self.moves = self.moves.saturating_add(1);
                    self.last = Some(point);
                }
                let painter = ui.painter();
                let visuals = ui.visuals();
                let accent = Colors::new(visuals.dark_mode).accent;
                painter.rect_filled(grid, 4.0, visuals.extreme_bg_color);
                for (index, byte) in self.cells.iter().enumerate() {
                    let point = grid.min
                        + egui::vec2((index % COLS) as f32 + 0.5, 0.0)
                            * (grid.width() / COLS as f32)
                        + egui::vec2(0.0, (index / COLS) as f32 + 0.5)
                            * (grid.height() / ROWS as f32);
                    let color = if self.last.is_some_and(|last| last.distance(point) < 33.0) {
                        accent
                    } else {
                        visuals.weak_text_color()
                    };
                    painter.text(
                        point,
                        Align2::CENTER_CENTER,
                        format!("{byte:02X}"),
                        FontId::monospace(15.0),
                        color,
                    );
                }
                ui.add(
                    egui::ProgressBar::new((self.moves as f32 / MOVES as f32).min(1.0))
                        .fill(visuals.selection.bg_fill)
                        .text(lang.text(
                            format!("{} de {MOVES} movimientos", self.moves.min(MOVES)),
                            format!("{} of {MOVES} movements", self.moves.min(MOVES)),
                        )),
                );
                ui.label(
                    RichText::new(lang.text(
                        "Llave de 256 bits · Aleatoriedad del sistema y del puntero",
                        "256-bit key · System and pointer randomness",
                    ))
                    .color(accent),
                );
                ui.horizontal_wrapped(|ui| {
                    ui.label(lang.text("Nombre", "Name"));
                    ui.add(egui::TextEdit::singleline(&mut self.stem).desired_width(160.0));
                    ui.label(lang.text("Extensión", "Extension"));
                    ui.add(egui::TextEdit::singleline(&mut self.extension).desired_width(64.0));
                    ui.label(lang.text("Cantidad", "Quantity"));
                    ui.add(egui::DragValue::new(&mut self.count).range(1..=u16::MAX));
                });
                let valid = !self.stem.is_empty()
                    && !self.stem.contains(['/', '\\', ':'])
                    && !self.extension.contains(['/', '\\', ':']);
                if let Some(error) = &self.error {
                    ui.colored_label(ui.visuals().error_fg_color, error.text(lang));
                }
                ui.horizontal(|ui| {
                    if ui.button(lang.text("Cancelar", "Cancel")).clicked() {
                        self.closed = true;
                    }
                    save = ui
                        .add_enabled(
                            self.moves >= MOVES && valid,
                            egui::Button::new(lang.text("Guardar…", "Save…")),
                        )
                        .clicked();
                });
            });
        self.closed |= !open || ctx.input(|input| input.key_pressed(egui::Key::Escape));
        if !save || self.closed {
            return None;
        }
        let extension = self.extension.trim_start_matches('.');
        let name = |base: String| {
            if extension.is_empty() {
                base
            } else {
                format!("{base}.{extension}")
            }
        };
        let paths = if self.count == 1 {
            vec![
                rfd::FileDialog::new()
                    .set_parent(frame)
                    .set_file_name(name(self.stem.clone()))
                    .save_file()?,
            ]
        } else {
            let folder = rfd::FileDialog::new().set_parent(frame).pick_folder()?;
            let width = self.count.to_string().len().max(2);
            (1..=self.count)
                .map(|index| folder.join(name(format!("{}-{index:0width$}", self.stem))))
                .collect()
        };
        if let Err(error) = paths
            .iter()
            .try_for_each(|path| hidewave::keys::validate_destination(path))
        {
            self.error = Some(Message::from_error(error));
            return None;
        }
        Some((paths, self.entropy.clone().finalize().into()))
    }
}
