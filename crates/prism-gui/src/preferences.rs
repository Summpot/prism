//! Window preferences are kept outside the relay database for fast startup.
//! The first two keys are shared with the original desktop_ui.json.
use std::{fs, path::Path};

use cpui::{Appearance, BaseColor, Color, Theme};
use serde::{Deserialize, Serialize};

use crate::i18n::Language;

pub const MIN_WIDTH: u32 = 880;
pub const MIN_HEIGHT: u32 = 600;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Mode {
    #[default]
    #[serde(rename = "Default", alias = "System", alias = "system")]
    System,
    #[serde(alias = "light")]
    Light,
    #[serde(alias = "dark")]
    Dark,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Accent {
    #[default]
    Indigo,
    Teal,
    Amber,
    Rose,
}

impl Accent {
    pub const fn rgb(self, dark: bool) -> u32 {
        let (day, night) = match self {
            Self::Indigo => (0x5046de, 0xa59aff),
            Self::Teal => (0x047d74, 0x41d9bc),
            Self::Amber => (0xad520b, 0xffbb63),
            Self::Rose => (0xbe2758, 0xff87a8),
        };
        if dark { night } else { day }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Preferences {
    pub theme: Mode,
    pub locale: Language,
    pub accent: Accent,
    pub compact: bool,
    pub close_to_tray: bool,
    pub collapsed: bool,
    pub width: u32,
    pub height: u32,
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            theme: Mode::System,
            locale: Language::default(),
            accent: Accent::Indigo,
            compact: false,
            close_to_tray: true,
            collapsed: false,
            width: 1136,
            height: 764,
        }
    }
}

impl Preferences {
    pub fn load(path: &Path) -> Self {
        let mut prefs: Self = fs::read(path)
            .ok()
            .and_then(|v| serde_json::from_slice(&v).ok())
            .unwrap_or_default();
        prefs.width = prefs.width.clamp(MIN_WIDTH, 6000);
        prefs.height = prefs.height.clamp(MIN_HEIGHT, 4000);
        prefs
    }

    pub fn save(&self, path: &Path) -> anyhow::Result<()> {
        if let Some(dir) = path.parent() {
            fs::create_dir_all(dir)?;
        }
        let tmp = path.with_extension("tmp");
        fs::write(&tmp, serde_json::to_vec_pretty(self)?)?;
        fs::rename(tmp, path)?;
        Ok(())
    }

    pub fn appearance(&self) -> Appearance {
        match self.theme {
            Mode::System => Appearance::System,
            Mode::Light => Appearance::Light,
            Mode::Dark => Appearance::Dark,
        }
    }

    pub fn themes(&self) -> (Theme, Theme) {
        let tune = |theme: Theme, dark| {
            let theme = theme
                .with_base_color(BaseColor::Slate)
                .with_accent(Color::hex(self.accent.rgb(dark)))
                .with_radius(9.0);
            if self.compact { theme.compact() } else { theme }
        };
        (tune(Theme::light(), false), tune(Theme::dark(), true))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legacy_prefs_load_and_roundtrip() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("desktop_ui.json");
        fs::write(&path, r#"{"theme":"Default","locale":"zh-CN","height":0}"#).unwrap();
        let mut p = Preferences::load(&path);
        assert_eq!(p.locale, Language::Chinese);
        assert_eq!(p.theme, Mode::System);
        assert!(p.close_to_tray);
        assert_eq!(p.height, MIN_HEIGHT);
        p.collapsed = true;
        p.accent = Accent::Teal;
        p.theme = Mode::Dark;
        p.save(&path).unwrap();
        assert_eq!(Preferences::load(&path), p);
    }
}
