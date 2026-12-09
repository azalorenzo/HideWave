use eframe::egui::{self, Context};
use hidewave::tr;

use super::design;
use hidewave::messages::Language;
use std::{
    env, fs, io,
    io::Write,
    path::{Path, PathBuf},
};

#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
enum LanguagePreference {
    #[default]
    System,
    Spanish,
    English,
}

#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
enum Theme {
    #[default]
    Dark,
    Light,
}

#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub struct Preferences {
    language: LanguagePreference,
    theme: Theme,
}

impl Preferences {
    fn location() -> io::Result<PathBuf> {
        let home = if cfg!(windows) {
            env::var_os("APPDATA").map(PathBuf::from)
        } else if cfg!(target_os = "macos") {
            env::var_os("HOME").map(|home| PathBuf::from(home).join("Library/Application Support"))
        } else {
            env::var_os("XDG_CONFIG_HOME")
                .map(PathBuf::from)
                .filter(|path| path.is_absolute())
                .or_else(|| env::var_os("HOME").map(|home| PathBuf::from(home).join(".config")))
        };
        home.map(|home| home.join("HideWave").join("preferences.ini"))
            .ok_or_else(|| io::Error::from(io::ErrorKind::NotFound))
    }

    pub fn load() -> io::Result<Self> {
        Self::load_from(&Self::location()?)
    }

    fn load_from(path: &Path) -> io::Result<Self> {
        match fs::read_to_string(path) {
            Ok(contents) => Ok(Self::parse(&contents)),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Self::default()),
            Err(error) => Err(error),
        }
    }

    fn parse(contents: &str) -> Self {
        let mut settings = Self::default();
        for line in contents.lines() {
            match line {
                "language=system" => settings.language = LanguagePreference::System,
                "language=es" => settings.language = LanguagePreference::Spanish,
                "language=en" => settings.language = LanguagePreference::English,
                "theme=dark" => settings.theme = Theme::Dark,
                "theme=light" => settings.theme = Theme::Light,
                _ => {}
            }
        }
        settings
    }

    fn save_to(self, path: &Path) -> io::Result<()> {
        let folder = path.parent().ok_or(io::ErrorKind::InvalidInput)?;
        fs::create_dir_all(folder)?;
        let mut temp = tempfile::NamedTempFile::new_in(folder)?;
        let language = match self.language {
            LanguagePreference::System => "system",
            LanguagePreference::Spanish => "es",
            LanguagePreference::English => "en",
        };
        let theme = match self.theme {
            Theme::Dark => "dark",
            Theme::Light => "light",
        };
        writeln!(temp, "language={language}\ntheme={theme}")?;
        temp.as_file().sync_all()?;
        temp.persist(path)?;
        Ok(())
    }

    pub fn language(self, system: Language) -> Language {
        match self.language {
            LanguagePreference::System => system,
            LanguagePreference::Spanish => Language::Spanish,
            LanguagePreference::English => Language::English,
        }
    }

    pub fn apply_theme(self, ctx: &Context) {
        let dark = self.theme == Theme::Dark;
        let theme = if dark {
            egui::Theme::Dark
        } else {
            egui::Theme::Light
        };
        design::configure(ctx, theme);
        ctx.set_theme(theme);
        ctx.send_viewport_cmd(egui::ViewportCommand::SetTheme(if dark {
            egui::SystemTheme::Dark
        } else {
            egui::SystemTheme::Light
        }));
    }

    pub fn show(&mut self, ctx: &Context, system: Language, error: &mut Option<io::Error>) -> bool {
        let before = *self;
        let lang = self.language(system);
        let modal = egui::Modal::new(egui::Id::new("preferences")).show(ctx, |ui| {
            ui.set_width(300.0);
            ui.heading(tr!(lang, settings.settings));
            ui.separator();
            ui.label(tr!(lang, settings.language));
            ui.radio_value(
                &mut self.language,
                LanguagePreference::System,
                tr!(lang, settings.system_default),
            );
            ui.radio_value(&mut self.language, LanguagePreference::Spanish, "Español");
            ui.radio_value(&mut self.language, LanguagePreference::English, "English");

            ui.add_space(6.0);
            ui.label(tr!(lang, settings.theme));
            ui.horizontal(|ui| {
                ui.radio_value(&mut self.theme, Theme::Dark, tr!(lang, settings.dark));
                ui.radio_value(&mut self.theme, Theme::Light, tr!(lang, settings.light));
            });
            if let Some(error) = error {
                ui.colored_label(
                    ui.visuals().error_fg_color,
                    tr!(lang, settings.save_error, error = error),
                );
            }
            ui.separator();
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.button(tr!(lang, common.close)).clicked() {
                    ui.close();
                }
            });
        });
        if *self != before {
            self.apply_theme(ctx);
            *error = Self::location().and_then(|path| self.save_to(&path)).err();
            ctx.request_repaint();
        }
        modal.should_close()
    }
}

pub fn system_language() -> Language {
    #[cfg(windows)]
    {
        let language = unsafe { windows_sys::Win32::Globalization::GetUserDefaultUILanguage() };
        windows_ui_language(language)
    }
    #[cfg(not(windows))]
    {
        #[cfg(target_os = "macos")]
        if let Ok(output) = std::process::Command::new("defaults")
            .args(["read", "-g", "AppleLanguages"])
            .output()
            && output.status.success()
            && let Some(locale) = String::from_utf8_lossy(&output.stdout).lines().nth(1)
        {
            return locale_language(locale.trim().trim_matches([',', '"']));
        }
        let locale = ["LC_ALL", "LC_MESSAGES", "LANG"]
            .into_iter()
            .filter_map(|name| env::var(name).ok())
            .find(|value| !value.is_empty())
            .unwrap_or_default();
        locale_language(&locale)
    }
}

#[cfg(windows)]
fn windows_ui_language(language: u16) -> Language {
    // The low ten bits identify the language regardless of the region.
    if language & 0x03ff == 0x000a {
        Language::Spanish
    } else {
        Language::English
    }
}

#[cfg(any(not(windows), test))]
fn locale_language(locale: &str) -> Language {
    if locale
        .split(['-', '_', '.', '@'])
        .next()
        .is_some_and(|l| l.eq_ignore_ascii_case("es"))
    {
        Language::Spanish
    } else {
        Language::English
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(windows)]
    #[test]
    fn system_language_supports_spanish_and_defaults_to_english() {
        assert_eq!(windows_ui_language(0x080a), Language::Spanish); // es-MX
        assert_eq!(windows_ui_language(0x0c0a), Language::Spanish); // es-ES
        assert_eq!(windows_ui_language(0x0809), Language::English); // en-GB
        assert_eq!(windows_ui_language(0x040c), Language::English); // fr-FR
        assert_eq!(windows_ui_language(0), Language::English);
    }

    #[test]
    fn preferences_persist_and_replace_existing_settings() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("HideWave/preferences.ini");
        let mut prefs = Preferences::default();
        assert_eq!(Preferences::load_from(&path).unwrap(), prefs);
        assert_eq!(prefs.language(locale_language("es-MX")), Language::Spanish);
        assert_eq!(
            prefs.language(locale_language("en_US.UTF-8")),
            Language::English
        );
        assert_eq!(prefs.language(locale_language("fr-FR")), Language::English);
        prefs.save_to(&path).unwrap();
        prefs.language = LanguagePreference::English;
        prefs.theme = Theme::Light;
        prefs.save_to(&path).unwrap();
        assert_eq!(Preferences::load_from(&path).unwrap(), prefs);
        assert_eq!(prefs.language(Language::Spanish), Language::English);
        let ctx = Context::default();
        prefs.apply_theme(&ctx);
        assert!(!ctx.style().visuals.dark_mode);
        Preferences::default().apply_theme(&ctx);
        assert!(ctx.style().visuals.dark_mode);
        assert_eq!(
            Preferences::parse("language=unknown\ntheme=light").theme,
            Theme::Light
        );
    }
}
