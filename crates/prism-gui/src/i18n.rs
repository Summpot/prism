use serde::{Deserialize, Serialize};

use crate::links::Invalid;

include!(concat!(env!("OUT_DIR"), "/strings.rs"));

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Language {
    #[serde(rename = "en", alias = "en-US")]
    English,
    #[serde(rename = "zh-CN", alias = "zh", alias = "zh-cn")]
    Chinese,
}

impl Default for Language {
    fn default() -> Self {
        Self::from_languages(&cpui::preferred_languages())
    }
}

impl Language {
    fn from_languages(languages: &[String]) -> Self {
        for lang in languages {
            match lang
                .split(['-', '_', '.'])
                .next()
                .unwrap_or_default()
                .to_ascii_lowercase()
                .as_str()
            {
                "zh" => return Self::Chinese,
                "en" => return Self::English,
                _ => (),
            }
        }
        Self::English
    }

    pub fn strings(self) -> &'static Strings {
        match self {
            Self::English => &EN,
            Self::Chinese => &ZH,
        }
    }

    pub fn locale(self) -> cpui::Locale {
        match self {
            Self::English => cpui::Locale::en(),
            Self::Chinese => cpui::Locale::zh_cn(),
        }
    }
}

impl Strings {
    pub fn invalid(&self, reason: Invalid) -> &'static str {
        match reason {
            Invalid::Address => self.client_address_invalid,
            Invalid::Listen => self.client_listen_invalid,
            Invalid::Token => self.client_token_invalid,
            Invalid::File => self.client_import_invalid,
            Invalid::State => self.client_oauth_state_mismatch,
            Invalid::Callback => self.client_invalid_github_callback,
            Invalid::Denied => self.client_authorization_failed,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn language_selection_uses_first_supported_locale() {
        assert_eq!(
            Language::from_languages(&["zz".into(), "zh_Hans_CN".into(), "en".into()]),
            Language::Chinese
        );
        assert_eq!(
            Language::from_languages(&["en-GB".into(), "zh-CN".into()]),
            Language::English
        );
        assert_eq!(Language::from_languages(&[]), Language::English);
        assert_eq!(Language::Chinese.strings().nav_settings, "设置");
        assert_ne!(ZH.client_update_install_btn, EN.client_update_install_btn);
        for strings in [&EN, &ZH] {
            // This title is also the accessible label on the compact edit button.
            assert!(!strings.client_edit_profile.contains('{'));
        }
    }
}
