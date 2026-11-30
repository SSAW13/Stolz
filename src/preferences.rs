use std::{env, fs, io, path::PathBuf};

use eframe::egui::{self, Color32, Context, Id, Stroke};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{
    board::Status,
    i18n::{Language, Text},
};

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Theme {
    #[default]
    Light,
    Dark,
    Dracula,
}

impl Theme {
    pub const ALL: [Self; 3] = [Self::Light, Self::Dark, Self::Dracula];

    pub fn name(self, language: Language) -> &'static str {
        match self {
            Self::Light => Text::Light,
            Self::Dark => Text::Dark,
            Self::Dracula => Text::Dracula,
        }
        .get(language)
    }

    pub fn palette(self) -> Palette {
        match self {
            Self::Light => Palette {
                background: rgb(0xf3f5f9),
                surface: Color32::WHITE,
                ink: rgb(0x202638),
                muted: rgb(0x596477),
                border: rgb(0xd9dfeb),
                accent: rgb(0x4e42b7),
                on_accent: Color32::WHITE,
                danger: rgb(0x9f2b38),
                success: rgb(0x1e6d50),
                input: rgb(0xecf0f7),
                selection: rgb(0xe5e1fc),
                today: rgb(0xffe8e9),
                statuses: [
                    (rgb(0xe7e7f2), rgb(0x4c456f)),
                    (rgb(0xe1ebfd), rgb(0x264c96)),
                    (rgb(0xffefd6), rgb(0x764314)),
                    (rgb(0xefe4fe), rgb(0x64379c)),
                    (rgb(0xdef4e7), rgb(0x1d6c44)),
                ],
            },
            Self::Dark => Palette {
                background: rgb(0x171b23),
                surface: rgb(0x212631),
                ink: rgb(0xf1f4fa),
                muted: rgb(0xafb9cb),
                border: rgb(0x394455),
                accent: rgb(0xaab9ff),
                on_accent: rgb(0x181e32),
                danger: rgb(0xff9ca6),
                success: rgb(0x83d8ae),
                input: rgb(0x1a1e28),
                selection: rgb(0x3c4970),
                today: rgb(0x4c2f38),
                statuses: [
                    (rgb(0x353b4b), rgb(0xd5dff5)),
                    (rgb(0x263954), rgb(0xaccfff)),
                    (rgb(0x483620), rgb(0xffcd8f)),
                    (rgb(0x423453), rgb(0xdfb9f8)),
                    (rgb(0x233e34), rgb(0x9cdbb9)),
                ],
            },
            Self::Dracula => Palette {
                background: rgb(0x282a36),
                surface: rgb(0x303342),
                ink: rgb(0xf8f8f2),
                muted: rgb(0xc2c9e5),
                border: rgb(0x565d77),
                accent: rgb(0xbd93f9),
                on_accent: rgb(0x282a36),
                danger: rgb(0xff777f),
                success: rgb(0x50fa7b),
                input: rgb(0x232531),
                selection: rgb(0x44475a),
                today: rgb(0x553747),
                statuses: [
                    (rgb(0x44475a), rgb(0xf8f8f2)),
                    (rgb(0x2d4551), rgb(0x8be9fd)),
                    (rgb(0x4d3d33), rgb(0xffb86c)),
                    (rgb(0x473854), rgb(0xff79c6)),
                    (rgb(0x344b42), rgb(0x50fa7b)),
                ],
            },
        }
    }
}

#[derive(Clone, Copy)]
pub struct Palette {
    pub background: Color32,
    pub surface: Color32,
    pub ink: Color32,
    pub muted: Color32,
    pub border: Color32,
    pub accent: Color32,
    pub on_accent: Color32,
    pub danger: Color32,
    pub success: Color32,
    pub input: Color32,
    pub selection: Color32,
    pub today: Color32,
    statuses: [(Color32, Color32); 5],
}

impl Palette {
    pub fn status(self, status: Status) -> (Color32, Color32) {
        self.statuses[status as usize]
    }
}

const fn rgb(value: u32) -> Color32 {
    Color32::from_rgb((value >> 16) as u8, (value >> 8) as u8, value as u8)
}

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq, Serialize)]
#[serde(default)]
pub struct Preferences {
    pub theme: Theme,
    pub language: Language,
}

impl Preferences {
    pub fn load() -> Self {
        let Some(path) = config_file() else {
            return Self::default();
        };
        Self::read(&path)
    }

    pub fn save(self) -> io::Result<()> {
        let path =
            config_file().ok_or_else(|| io::Error::other("No user configuration directory"))?;
        self.write(&path)
    }

    pub fn install(self, ctx: &Context) {
        ctx.data_mut(|data| data.insert_temp(Id::new("preferences"), self));
        let palette = self.theme.palette();
        let (theme, mut visuals) = match self.theme {
            Theme::Light => (egui::Theme::Light, egui::Visuals::light()),
            Theme::Dark | Theme::Dracula => (egui::Theme::Dark, egui::Visuals::dark()),
        };
        visuals.override_text_color = Some(palette.ink);
        visuals.weak_text_color = Some(palette.muted);
        visuals.panel_fill = palette.background;
        visuals.window_fill = palette.surface;
        visuals.window_stroke = Stroke::new(1.0_f32, palette.border);
        visuals.extreme_bg_color = palette.input;
        visuals.faint_bg_color = palette.input;
        visuals.hyperlink_color = palette.accent;
        visuals.error_fg_color = palette.danger;
        visuals.selection.bg_fill = palette.selection;
        visuals.selection.stroke = Stroke::new(1.0_f32, palette.accent);
        visuals.menu_corner_radius = egui::CornerRadius::same(9);
        for widget in [
            &mut visuals.widgets.inactive,
            &mut visuals.widgets.hovered,
            &mut visuals.widgets.active,
            &mut visuals.widgets.open,
        ] {
            widget.corner_radius = egui::CornerRadius::same(7);
        }
        if self.theme != Theme::Light {
            visuals.widgets.inactive.weak_bg_fill = palette.selection;
            visuals.widgets.inactive.bg_fill = palette.input;
            visuals.widgets.hovered.weak_bg_fill = palette.border;
            visuals.widgets.hovered.bg_fill = palette.border;
            visuals.widgets.active.weak_bg_fill = palette.border;
            visuals.widgets.active.bg_fill = palette.selection;
            visuals.widgets.noninteractive.bg_stroke.color = palette.border;
        }
        let mut style = egui::Style {
            visuals,
            ..Default::default()
        };
        style.spacing.button_padding = egui::vec2(10.0, 6.0);
        style.spacing.item_spacing = egui::vec2(8.0, 7.0);
        style.spacing.interact_size.y = 27.0;
        style.spacing.scroll = egui::style::ScrollStyle::thin();
        ctx.set_style_of(theme, style);
        ctx.set_theme(theme);
    }

    pub fn current(ctx: &Context) -> Self {
        ctx.data(|data| data.get_temp(Id::new("preferences")))
            .unwrap_or_default()
    }

    fn read(path: &std::path::Path) -> Self {
        fs::read(path)
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default()
    }

    fn write(self, path: &std::path::Path) -> io::Result<()> {
        let directory = path
            .parent()
            .ok_or_else(|| io::Error::other("No settings parent directory"))?;
        fs::create_dir_all(directory)?;
        let temp = directory.join(format!(".settings-{}.tmp", Uuid::new_v4()));
        let result =
            fs::write(&temp, serde_json::to_vec(&self)?).and_then(|()| fs::rename(&temp, path));
        if result.is_err() {
            let _ = fs::remove_file(temp);
        }
        result
    }
}

fn config_file() -> Option<PathBuf> {
    let home = || env::var_os("HOME").map(PathBuf::from);
    let directory = if cfg!(windows) {
        env::var_os("APPDATA").map(PathBuf::from)
    } else if cfg!(target_os = "macos") {
        home().map(|directory| directory.join("Library/Application Support"))
    } else {
        env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .filter(|directory| directory.is_absolute())
            .or_else(|| home().map(|directory| directory.join(".config")))
    };
    directory.map(|directory| directory.join("kanban-board/settings.json"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_are_replaced_and_survive_a_reload() {
        let root = env::temp_dir().join(format!("kanban-settings-test-{}", Uuid::new_v4()));
        let path = root.join("settings.json");
        assert_eq!(Preferences::read(&path), Preferences::default());
        for (theme, language) in [
            (Theme::Dark, Language::Spanish),
            (Theme::Dracula, Language::German),
        ] {
            let settings = Preferences { theme, language };
            settings.write(&path).unwrap();
            assert_eq!(Preferences::read(&path), settings);
        }
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn switching_themes_updates_the_active_egui_style() {
        let ctx = Context::default();
        for theme in [Theme::Dark, Theme::Dracula, Theme::Light] {
            let settings = Preferences {
                theme,
                language: Language::English,
            };
            settings.install(&ctx);
            let style = ctx.style();
            assert_eq!(style.visuals.dark_mode, theme != Theme::Light);
            assert_eq!(style.visuals.panel_fill, theme.palette().background);
            assert_eq!(style.visuals.hyperlink_color, theme.palette().accent);
            assert_eq!(Preferences::current(&ctx), settings);
        }
    }
}
