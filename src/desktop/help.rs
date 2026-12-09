use eframe::egui::{self, Context, RichText, Ui};
use hidewave::tr;
use hidewave::{archive::Quality, messages::Language};

use super::{design::Colors, quality_name};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Section {
    Guide,
    Questions,
}

impl Section {
    pub fn show(&mut self, ctx: &Context, lang: Language) -> bool {
        let colors = Colors::new(ctx.style().visuals.dark_mode);
        let frame = egui::Frame::popup(&ctx.style())
            .fill(colors.card)
            .stroke(egui::Stroke::new(1.0_f32, colors.border))
            .inner_margin(20)
            .corner_radius(15);
        let available = ctx.content_rect();
        egui::Modal::new(egui::Id::new("help"))
            .frame(frame)
            .show(ctx, |ui| {
                ui.set_width((available.width() - 64.0).min(530.0));
                if let Some(body) = ui.style_mut().text_styles.get_mut(&egui::TextStyle::Body) {
                    body.size = 14.0;
                }
                ui.heading(RichText::new(tr!(lang, help.hidewave_help)).size(24.0));
                ui.horizontal(|ui| {
                    ui.selectable_value(self, Self::Guide, tr!(lang, help.user_guide));
                    ui.selectable_value(self, Self::Questions, tr!(lang, help.faq));
                });
                ui.separator();

                let section_id = match self {
                    Self::Guide => "guide",
                    Self::Questions => "questions",
                };
                egui::ScrollArea::vertical()
                    .id_salt(section_id)
                    .max_height((available.height() - 180.0).clamp(150.0, 435.0))
                    .auto_shrink([false, true])
                    .show(ui, |ui| match self {
                        Self::Guide => guide(ui, lang),
                        Self::Questions => questions(ui, lang),
                    });

                ui.separator();
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button(tr!(lang, common.close)).clicked() {
                        ui.close();
                    }
                });
            })
            .should_close()
    }
}

fn guide(ui: &mut Ui, lang: Language) {
    ui.heading(tr!(lang, common.hide_files));
    steps(
        ui,
        &[
            tr!(lang, help.select_carrier_step),
            tr!(lang, help.select_payload_step),
            tr!(lang, help.export_settings_step),
            tr!(lang, help.save_audio_step),
        ],
    );

    ui.add_space(8.0);
    ui.heading(tr!(lang, common.recover_files));
    steps(
        ui,
        &[
            tr!(lang, help.open_protected_step),
            tr!(lang, help.recover_keys_step),
            tr!(lang, help.extract_files_step),
        ],
    );
}

fn steps(ui: &mut Ui, steps: &[&str]) {
    let colors = Colors::for_ui(ui);
    for (index, text) in steps.iter().enumerate() {
        ui.horizontal_top(|ui| {
            ui.colored_label(
                colors.accent,
                RichText::new(format!("{}.", index + 1)).strong(),
            );
            ui.add(egui::Label::new(*text).wrap());
        });
    }
}

fn questions(ui: &mut Ui, lang: Language) {
    let items = [
        (
            "password",
            tr!(lang, help.password_bypass_question),
            tr!(lang, help.password_bypass_answer),
        ),
        (
            "lost-credentials",
            tr!(lang, help.forgotten_password_question),
            tr!(lang, help.forgotten_password_answer),
        ),
        (
            "capacity",
            tr!(lang, help.capacity_question),
            tr!(lang, help.capacity_answer),
        ),
    ];
    for (id, question, answer) in items {
        question_header(ui, id, question)
            .default_open(id == "password")
            .show(ui, |ui| {
                ui.label(answer);
            });
    }

    question_header(ui, "quality", tr!(lang, help.audio_quality_question)).show(ui, |ui| {
        ui.label(tr!(lang, help.audio_quality_answer));
        egui::Grid::new("help-audio-quality")
            .num_columns(3)
            .spacing([15.0, 6.0])
            .striped(true)
            .show(ui, |ui| {
                for title in [
                    tr!(lang, help.quality),
                    tr!(lang, help.bits_per_sample),
                    tr!(lang, help.gross_capacity),
                ] {
                    ui.strong(title);
                }
                ui.end_row();
                for quality in Quality::ALL {
                    let ratio = 100.0 / quality.stride() as f64;
                    let percent = format!("{ratio} %");
                    ui.label(quality_name(quality, lang));
                    ui.label((16 / quality.stride()).to_string());
                    ui.label(lang.text(percent.replace('.', ","), percent));
                    ui.end_row();
                }
            });
        ui.weak(tr!(lang, help.gross_capacity_hint));
    });

    for (id, question, answer) in [
        (
            "encryption",
            tr!(lang, help.encryption_question),
            tr!(lang, help.encryption_answer),
        ),
        (
            "formats",
            tr!(lang, help.mp3_output_question),
            tr!(lang, help.mp3_output_answer),
        ),
        (
            "key-files",
            tr!(lang, help.key_files_question),
            tr!(lang, help.key_files_answer),
        ),
    ] {
        question_header(ui, id, question).show(ui, |ui| {
            ui.label(answer);
        });
    }
}

fn question_header(ui: &Ui, id: &str, question: &str) -> egui::CollapsingHeader {
    egui::CollapsingHeader::new(RichText::new(question).strong()).id_salt(ui.id().with(id))
}
