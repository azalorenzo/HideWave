use eframe::egui::{
    self, Color32, Context, CornerRadius, Pos2, Rect, RichText, Shape, Stroke, StrokeKind, Ui,
    pos2, vec2,
};

const WAVE_BARS: [(i32, i32); 5] = [(4, 10), (10, 18), (16, 28), (22, 18), (28, 10)];

pub fn app_icon() -> egui::IconData {
    let mut rgba = Vec::with_capacity(32 * 32 * 4);
    for y in 0_i32..32 {
        for x in 0..32 {
            let filled = WAVE_BARS.iter().any(|&(center, height)| {
                let dx = (x - center).abs();
                let dy = (y - 16).abs() - (height / 2 - 2);
                dx <= 2 && (dy <= 0 || dx * dx + dy * dy <= 4)
            });
            rgba.extend(if filled { [129, 81, 240, 255] } else { [0; 4] });
        }
    }
    egui::IconData {
        rgba,
        width: 32,
        height: 32,
    }
}

pub struct Colors {
    pub background: Color32,
    pub sidebar: Color32,
    pub card: Color32,
    pub border: Color32,
    pub text: Color32,
    pub muted: Color32,
    pub accent: Color32,
    pub action: Color32,
    pub hover: Color32,
    pub tint: Color32,
    pub track: Color32,
}

impl Colors {
    pub fn new(dark: bool) -> Self {
        use Color32 as C;
        if dark {
            Self {
                background: C::from_rgb(19, 24, 44),
                sidebar: C::from_rgb(25, 30, 53),
                card: C::from_rgb(30, 37, 62),
                border: C::from_rgb(62, 72, 105),
                text: C::from_rgb(244, 244, 255),
                muted: C::from_rgb(170, 179, 210),
                accent: C::from_rgb(195, 161, 255),
                action: C::from_rgb(111, 69, 207),
                hover: C::from_rgb(128, 85, 228),
                tint: C::from_rgb(40, 38, 74),
                track: C::from_rgb(51, 59, 89),
            }
        } else {
            Self {
                background: C::from_rgb(244, 245, 253),
                sidebar: C::from_rgb(237, 237, 250),
                card: C::from_rgb(252, 252, 255),
                border: C::from_rgb(215, 218, 237),
                text: C::from_rgb(27, 30, 57),
                muted: C::from_rgb(76, 83, 120),
                accent: C::from_rgb(91, 45, 192),
                action: C::from_rgb(99, 54, 219),
                hover: C::from_rgb(115, 73, 232),
                tint: C::from_rgb(240, 234, 255),
                track: C::from_rgb(226, 228, 245),
            }
        }
    }

    pub fn for_ui(ui: &Ui) -> Self {
        Self::new(ui.visuals().dark_mode)
    }

    pub fn visuals(&self, dark: bool) -> egui::Visuals {
        let mut visuals = if dark {
            egui::Visuals::dark()
        } else {
            egui::Visuals::light()
        };
        visuals.panel_fill = self.background;
        visuals.window_fill = self.card;
        visuals.window_stroke = Stroke::new(1.0_f32, self.border);
        visuals.extreme_bg_color = self.tint;
        visuals.faint_bg_color = self.track;
        visuals.override_text_color = Some(self.text);
        visuals.weak_text_color = Some(self.muted);
        visuals.selection.bg_fill = self.action;
        visuals.selection.stroke = Stroke::new(1.0_f32, Color32::WHITE);
        visuals.hyperlink_color = self.accent;
        visuals.error_fg_color = if dark {
            Color32::LIGHT_RED
        } else {
            Color32::from_rgb(159, 38, 62)
        };

        let widgets = &mut visuals.widgets;
        widgets.noninteractive.bg_fill = self.card;
        widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, self.border);
        widgets.noninteractive.fg_stroke.color = self.muted;
        widgets.inactive.weak_bg_fill = self.card;
        widgets.inactive.bg_fill = self.card;
        widgets.inactive.bg_stroke = Stroke::new(1.0_f32, self.border);
        widgets.inactive.fg_stroke.color = self.text;
        widgets.hovered.weak_bg_fill = self.tint;
        widgets.hovered.bg_fill = self.tint;
        widgets.hovered.bg_stroke = Stroke::new(1.0_f32, self.accent);
        widgets.hovered.fg_stroke.color = self.text;
        widgets.active.weak_bg_fill = self.track;
        widgets.active.bg_fill = self.track;
        widgets.active.bg_stroke = Stroke::new(1.0_f32, self.accent);
        widgets.active.fg_stroke.color = self.text;
        widgets.open = widgets.inactive;
        visuals
    }
}

pub fn card<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> egui::InnerResponse<R> {
    let colors = Colors::for_ui(ui);
    egui::Frame::new()
        .fill(colors.card)
        .stroke(Stroke::new(1.0_f32, colors.border))
        .corner_radius(11)
        .inner_margin(13)
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            add(ui)
        })
}

pub fn primary(ui: &mut Ui, label: &str, enabled: bool, full_width: bool) -> egui::Response {
    ui.vertical_centered(|ui| {
        let width = if full_width {
            ui.available_width()
        } else {
            0.0
        };
        let height = if full_width { 36.0 } else { 28.0 };
        primary_sized(ui, label, enabled, vec2(width, height))
    })
    .inner
}

pub fn primary_sized(ui: &mut Ui, label: &str, enabled: bool, size: egui::Vec2) -> egui::Response {
    let colors = Colors::for_ui(ui);
    ui.scope(|ui| {
        let enabled = enabled && ui.is_enabled();
        let foreground = if enabled { Color32::WHITE } else { colors.text };
        let palette = &mut ui.style_mut().visuals;
        palette.override_text_color = None;
        for widget in [
            &mut palette.widgets.inactive,
            &mut palette.widgets.hovered,
            &mut palette.widgets.active,
        ] {
            widget.fg_stroke.color = foreground;
        }
        palette.widgets.inactive.weak_bg_fill = if enabled { colors.action } else { colors.track };
        palette.widgets.hovered.weak_bg_fill = colors.hover;
        palette.widgets.active.weak_bg_fill = colors.action;
        ui.add_enabled(
            enabled,
            egui::Button::new(RichText::new(label).strong())
                .min_size(size)
                .corner_radius(7),
        )
    })
    .inner
}

pub fn title(ui: &mut Ui, glyph: Icon, text: &str) {
    ui.horizontal(|ui| {
        icon(ui, glyph, 18.0);
        ui.label(RichText::new(text).size(15.0).strong());
    });
}

pub fn icon(ui: &mut Ui, glyph: Icon, size: f32) {
    let (rect, _) = ui.allocate_exact_size(vec2(size, size), egui::Sense::hover());
    glyph.paint(ui.painter(), rect, Colors::for_ui(ui).accent);
}

#[derive(Clone, Copy)]
pub enum Icon {
    Wave,
    Hide,
    Recover,
    Audio,
    Upload,
    File,
    Folder,
    Capacity,
    Key,
    Shield,
}

impl Icon {
    pub fn paint(self, painter: &egui::Painter, rect: Rect, color: Color32) {
        let at = |x, y| {
            pos2(
                rect.left() + x * rect.width(),
                rect.top() + y * rect.height(),
            )
        };
        let outline = Stroke::new((rect.width() * 0.087).max(1.3), color);
        let path = |points: &[(f32, f32)]| {
            painter.add(Shape::line(
                points.iter().map(|&(x, y)| at(x, y)).collect(),
                outline,
            ));
        };
        let box_outline = |min: Pos2, max, radius| {
            painter.rect_stroke(
                Rect::from_min_max(min, max),
                radius,
                outline,
                StrokeKind::Middle,
            );
        };
        let arc = |cx: f32, cy: f32, rx: f32, ry: f32, start: f32, end: f32| {
            painter.add(Shape::line(
                (0..=16)
                    .map(|step| {
                        let angle = start + (end - start) * step as f32 / 16.0;
                        at(cx + angle.cos() * rx, cy + angle.sin() * ry)
                    })
                    .collect(),
                outline,
            ));
        };
        use std::f32::consts::{PI, TAU};
        match self {
            Self::Wave => {
                for (center, height) in WAVE_BARS {
                    let x = center as f32 / 32.0;
                    let height = height as f32 / 32.0;
                    let bar = Rect::from_min_max(
                        at(x - 0.052, 0.5 - height / 2.0),
                        at(x + 0.052, 0.5 + height / 2.0),
                    );
                    painter.rect_filled(bar, CornerRadius::same(3), color);
                }
            }
            Self::Hide => {
                box_outline(at(0.18, 0.47), at(0.82, 0.92), 3);
                arc(0.50, 0.45, 0.22, 0.32, PI, TAU);
                path(&[(0.50, 0.66), (0.50, 0.76)]);
            }
            Self::Recover => {
                arc(0.51, 0.52, 0.36, 0.36, PI * 1.16, TAU + PI * 0.87);
                path(&[(0.15, 0.12), (0.15, 0.39), (0.41, 0.39)]);
            }
            Self::Audio => {
                path(&[(0.37, 0.73), (0.37, 0.24), (0.84, 0.12), (0.84, 0.62)]);
                path(&[(0.37, 0.43), (0.84, 0.30)]);
                painter.circle_filled(at(0.25, 0.74), rect.width() * 0.13, color);
                painter.circle_filled(at(0.72, 0.63), rect.width() * 0.13, color);
            }
            Self::Upload => {
                arc(0.50, 0.37, 0.24, 0.24, PI, TAU);
                arc(0.25, 0.56, 0.17, 0.20, PI * 0.52, PI * 1.5);
                arc(0.75, 0.56, 0.17, 0.20, PI * 1.5, TAU + PI * 0.48);
                path(&[(0.50, 0.87), (0.50, 0.48)]);
                path(&[(0.34, 0.64), (0.50, 0.48), (0.66, 0.64)]);
            }
            Self::File => {
                path(&[
                    (0.22, 0.87),
                    (0.22, 0.13),
                    (0.55, 0.13),
                    (0.79, 0.36),
                    (0.79, 0.87),
                    (0.22, 0.87),
                ]);
                path(&[(0.55, 0.13), (0.55, 0.36), (0.79, 0.36)]);
                path(&[(0.35, 0.64), (0.65, 0.64)]);
            }
            Self::Folder => {
                path(&[
                    (0.10, 0.78),
                    (0.10, 0.24),
                    (0.40, 0.24),
                    (0.51, 0.37),
                    (0.90, 0.37),
                    (0.90, 0.78),
                    (0.10, 0.78),
                ]);
            }
            Self::Capacity => {
                arc(0.50, 0.27, 0.35, 0.13, 0.0, TAU);
                arc(0.50, 0.53, 0.35, 0.13, 0.0, PI);
                arc(0.50, 0.75, 0.35, 0.13, 0.0, PI);
                path(&[(0.15, 0.27), (0.15, 0.75)]);
                path(&[(0.85, 0.27), (0.85, 0.75)]);
            }
            Self::Key => {
                painter.circle_stroke(at(0.72, 0.31), rect.width() * 0.19, outline);
                path(&[(0.56, 0.47), (0.15, 0.87), (0.15, 0.65)]);
                path(&[(0.33, 0.70), (0.33, 0.55)]);
            }
            Self::Shield => {
                path(&[
                    (0.50, 0.10),
                    (0.83, 0.23),
                    (0.81, 0.54),
                    (0.71, 0.73),
                    (0.50, 0.90),
                    (0.29, 0.73),
                    (0.19, 0.54),
                    (0.17, 0.23),
                    (0.50, 0.10),
                ]);
                path(&[(0.35, 0.49), (0.46, 0.60), (0.66, 0.39)]);
            }
        }
    }
}

pub fn drop_outline(ui: &Ui, rect: Rect, hovered: bool) {
    let colors = Colors::for_ui(ui);
    let rect = rect.shrink(0.75);
    let border = if hovered {
        colors.action
    } else {
        colors.accent
    };
    ui.painter()
        .rect_filled(rect, 8, if hovered { colors.track } else { colors.tint });
    let edges = [
        (
            rect.left_top() + vec2(8.0, 0.0),
            rect.right_top() - vec2(8.0, 0.0),
        ),
        (
            rect.right_top() + vec2(0.0, 8.0),
            rect.right_bottom() - vec2(0.0, 8.0),
        ),
        (
            rect.left_bottom() + vec2(8.0, 0.0),
            rect.right_bottom() - vec2(8.0, 0.0),
        ),
        (
            rect.left_top() + vec2(0.0, 8.0),
            rect.left_bottom() - vec2(0.0, 8.0),
        ),
    ];
    for (start, end) in edges {
        ui.painter().extend(Shape::dashed_line(
            &[start, end],
            Stroke::new(1.0_f32, border),
            4.0,
            3.0,
        ));
    }
    for (corner, first) in [
        (rect.right_bottom() - vec2(8.0, 8.0), 0),
        (rect.left_bottom() + vec2(8.0, -8.0), 1),
        (rect.left_top() + vec2(8.0, 8.0), 2),
        (rect.right_top() + vec2(-8.0, 8.0), 3),
    ] {
        let points = (0..=5)
            .map(|step| {
                let angle = (first as f32 + step as f32 / 5.0) * std::f32::consts::FRAC_PI_2;
                corner + vec2(angle.cos(), angle.sin()) * 8.0
            })
            .collect();
        ui.painter()
            .add(Shape::line(points, Stroke::new(1.0_f32, border)));
    }
}

pub fn sidebar_wave(ui: &Ui, rect: Rect) {
    let colors = Colors::for_ui(ui);
    for (phase, height, color) in [(0.3, 74.0, colors.track), (1.1, 51.0, colors.tint)] {
        let mut mesh = egui::Mesh::default();
        for step in 0..=36 {
            let t = step as f32 / 36.0;
            let x = rect.left() + t * rect.width();
            let y = rect.bottom() - height - (t * 5.2 + phase).sin() * 18.0;
            mesh.colored_vertex(pos2(x, y), color);
            mesh.colored_vertex(pos2(x, rect.bottom()), color);
            if step != 0 {
                let last = (step - 1) * 2;
                mesh.add_triangle(last, last + 1, last + 2);
                mesh.add_triangle(last + 1, last + 2, last + 3);
            }
        }
        ui.painter().add(Shape::mesh(mesh));
    }
}

pub fn hero(ui: &mut Ui, glyph: Icon, title: &str, description: &str) {
    let colors = Colors::for_ui(ui);
    ui.horizontal(|ui| {
        let (rect, _) = ui.allocate_exact_size(vec2(48.0, 48.0), egui::Sense::hover());
        ui.painter().rect_filled(rect, 12, colors.tint);
        glyph.paint(ui.painter(), rect.shrink(12.0), colors.accent);
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 3.0;
            ui.label(RichText::new(title).size(26.0).strong());
            ui.weak(description);
        });
    });
}

pub fn configure(ctx: &Context, theme: egui::Theme) {
    let dark = theme == egui::Theme::Dark;
    ctx.set_visuals_of(theme, Colors::new(dark).visuals(dark));
    ctx.style_mut_of(theme, |style| {
        style.spacing.item_spacing = vec2(9.0, 8.0);
        style.spacing.button_padding = vec2(11.0, 5.0);
        style.spacing.interact_size.y = 27.0;
    });
}

pub fn sidebar_frame(dark: bool) -> egui::Frame {
    let colors = Colors::new(dark);
    egui::Frame::new()
        .fill(colors.sidebar)
        .stroke(Stroke::new(1.0_f32, colors.border))
        .inner_margin(14)
}

pub fn navigation_button(ui: &mut Ui, title: &str, selected: bool, wide: bool) -> bool {
    let colors = Colors::for_ui(ui);
    let label = RichText::new(title).color(if selected { colors.accent } else { colors.text });
    let mut button = egui::Button::new(label).corner_radius(7);
    if wide {
        button = button.min_size(vec2(ui.available_width(), 33.0));
    }
    if selected {
        button = button
            .fill(colors.tint)
            .stroke(Stroke::new(1.0_f32, colors.accent));
    } else {
        button = button.frame_when_inactive(!wide);
    }
    ui.add(button).clicked()
}
