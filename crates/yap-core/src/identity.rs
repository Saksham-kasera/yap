//! Single source of truth for Yap's product identity.
//!
//! Never scatter hardcoded brand strings across Rust crates or frontend UI files.

use serde::{Deserialize, Serialize};

pub const APP_NAME: &str = "Yap";
pub const APP_SLUG: &str = "yap";
pub const APP_ID: &str = "app.yap.dictation";
pub const CONFIG_DIR_NAME: &str = "Yap";
pub const CREDENTIAL_PREFIX: &str = "Yap";
pub const TRAY_TOOLTIP: &str = "Yap — Voice Dictation";

pub const GROQ_API_KEY_SECRET_NAME: &str = "groq_api_key";
pub const DEFAULT_GROQ_BASE_URL: &str = "https://api.groq.com/openai/v1";
pub const DEFAULT_STT_MODEL: &str = "whisper-large-v3-turbo";
pub const MAX_ACCURACY_STT_MODEL: &str = "whisper-large-v3";
pub const DEFAULT_LLM_MODEL: &str = "openai/gpt-oss-20b";

/// Serializable product identity payload exposed to the UI over Tauri IPC.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AppIdentity {
    pub name: String,
    pub slug: String,
    pub app_id: String,
    pub config_dir_name: String,
    pub credential_prefix: String,
    pub tray_tooltip: String,
}

impl AppIdentity {
    #[must_use]
    pub fn current() -> Self {
        Self {
            name: APP_NAME.to_owned(),
            slug: APP_SLUG.to_owned(),
            app_id: APP_ID.to_owned(),
            config_dir_name: CONFIG_DIR_NAME.to_owned(),
            credential_prefix: CREDENTIAL_PREFIX.to_owned(),
            tray_tooltip: TRAY_TOOLTIP.to_owned(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identity_constants_are_consistent() {
        let id = AppIdentity::current();
        assert_eq!(id.name, APP_NAME);
        assert_eq!(APP_NAME, "Yap");
        assert_eq!(id.slug, APP_SLUG);
        assert_eq!(id.credential_prefix, CREDENTIAL_PREFIX);
    }
}
