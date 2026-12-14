//! Langue des messages produits côté Rust (erreurs de synchro, de compte, d'envoi). L'interface a ses propres traductions ; celle-ci suit le même choix, fixé au démarrage puis à chaque changement de préférence.

use std::sync::atomic::{AtomicU8, Ordering};

use serde::{Deserialize, Serialize};
use specta::Type;

/// Langue de l'appli.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, Type)]
#[serde(rename_all = "lowercase")]
pub enum Lang {
    Fr,
    #[default]
    En,
}

impl Lang {
    /// Première langue prise en charge d'une liste de préférences (`fr-FR`, `en`…), l'anglais sinon.
    pub fn from_preferred<'a>(locales: impl IntoIterator<Item = &'a str>) -> Lang {
        locales
            .into_iter()
            .find_map(
                |tag| match tag.split(['-', '_']).next()?.to_ascii_lowercase().as_str() {
                    "fr" => Some(Lang::Fr),
                    "en" => Some(Lang::En),
                    _ => None,
                },
            )
            .unwrap_or_default()
    }
}

static CURRENT: AtomicU8 = AtomicU8::new(0);

/// Fixe la langue des messages.
pub fn set_lang(lang: Lang) {
    CURRENT.store(lang as u8, Ordering::Relaxed);
}

/// Langue des messages en cours.
pub fn lang() -> Lang {
    match CURRENT.load(Ordering::Relaxed) {
        0 => Lang::Fr,
        _ => Lang::En,
    }
}

/// Message en français ou en anglais selon [`lang`], formaté comme par `format!` (arguments nommés ou capturés).
///
/// ```
/// use thoda_core::tr;
/// let name = "Projets";
/// let message = tr!("le dossier « {name} » n'existe plus", "the folder “{name}” no longer exists");
/// ```
#[macro_export]
macro_rules! tr {
    ($fr:literal, $en:literal $(, $($args:tt)*)?) => {
        match $crate::i18n::lang() {
            $crate::i18n::Lang::Fr => format!($fr $(, $($args)*)?),
            $crate::i18n::Lang::En => format!($en $(, $($args)*)?),
        }
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_first_supported_language_wins() {
        assert_eq!(Lang::from_preferred(["de-DE", "fr-CA", "en-US"]), Lang::Fr);
        assert_eq!(Lang::from_preferred(["en_GB"]), Lang::En);
        assert_eq!(Lang::from_preferred(["ja"]), Lang::En, "l'anglais à défaut");
        assert_eq!(Lang::from_preferred([]), Lang::En);
    }

    #[test]
    fn messages_follow_the_language() {
        let folder = "Projets";
        set_lang(Lang::En);
        assert_eq!(
            tr!("le dossier {folder}", "the {folder} folder"),
            "the Projets folder"
        );
        set_lang(Lang::Fr);
        assert_eq!(
            tr!("le dossier {folder}", "the {folder} folder"),
            "le dossier Projets"
        );
    }
}
