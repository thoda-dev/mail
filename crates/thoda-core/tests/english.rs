//! Fichier à part : la langue est globale au processus, et les autres tests attendent le français.

use thoda_core::{Lang, ProviderError, set_lang};

#[test]
fn provider_errors_are_shown_in_english() {
    set_lang(Lang::En);
    let shown = [
        ProviderError::Auth.to_string(),
        ProviderError::Network("timeout".into()).to_string(),
        ProviderError::FolderGone("Projects".into()).to_string(),
        ProviderError::Other("as is".into()).to_string(),
    ];
    set_lang(Lang::Fr);
    assert_eq!(
        shown,
        [
            "authentication failed",
            "network: timeout",
            "the folder “Projects” no longer exists",
            "as is"
        ]
    );
    assert_eq!(ProviderError::Auth.to_string(), "authentification refusée");
}
