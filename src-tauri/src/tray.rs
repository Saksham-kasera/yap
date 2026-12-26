//! System tray menu & programmatic icon builder (zero WebView, zero external image crates).

use tauri::image::Image;
use tauri::menu::{CheckMenuItem, Menu, MenuItem, PredefinedMenuItem, Submenu};
use tauri::{AppHandle, Wry};
use yap_core::config::{AppConfig, LanguageMode, OverlayStyle, VibePreset};
use yap_core::identity::{APP_NAME, DEFAULT_STT_MODEL, MAX_ACCURACY_STT_MODEL};
use yap_core::shortcut::{ShortcutBinding, ShortcutPreset};

pub const ID_STATUS: &str = "status";
pub const ID_PAUSE_RESUME: &str = "pause_resume";
pub const ID_PASTE_AGAIN: &str = "paste_again";
pub const ID_ADD_CLIPBOARD_WORD: &str = "add_clipboard_word";
pub const ID_HISTORY: &str = "history";
pub const ID_SETTINGS: &str = "settings";
pub const ID_PREVIEW_NOTCH: &str = "preview_notch";
pub const ID_QUIT: &str = "quit";

pub const ID_MODEL_TURBO: &str = "model_whisper_turbo";
pub const ID_MODEL_V3: &str = "model_whisper_v3";

pub const ID_OVERLAY_DYNAMIC_NOTCH: &str = "overlay_dynamic_notch";
pub const ID_OVERLAY_BOTTOM_PILL: &str = "overlay_bottom_pill";

pub const ID_HOTKEY_RIGHT_CTRL: &str = "hotkey_right_ctrl";
pub const ID_HOTKEY_RIGHT_ALT: &str = "hotkey_right_alt";
pub const ID_HOTKEY_RIGHT_SHIFT: &str = "hotkey_right_shift";
pub const ID_HOTKEY_F5: &str = "hotkey_f5";
pub const ID_HOTKEY_CTRL_SPACE: &str = "hotkey_ctrl_space";

pub const ID_VIBE_RAW: &str = "vibe_raw";
pub const ID_VIBE_CLEAN: &str = "vibe_clean";
pub const ID_VIBE_CASUAL: &str = "vibe_casual";
pub const ID_VIBE_FORMAL: &str = "vibe_formal";

pub const ID_LANG_AUTO: &str = "lang_auto";
pub const ID_LANG_ENGLISH: &str = "lang_english";
pub const ID_LANG_HINDI: &str = "lang_hindi_devanagari";
pub const ID_LANG_HINGLISH: &str = "lang_hinglish_roman";
pub const ID_LANG_HINGLISH_EN: &str = "lang_hinglish_to_english";

/// Handles to dynamic tray menu items so runtime updates never rebuild the entire menu.
pub struct TrayMenuHandles {
    pub status_item: MenuItem<Wry>,
    pub pause_item: MenuItem<Wry>,
    pub model_turbo: CheckMenuItem<Wry>,
    pub model_v3: CheckMenuItem<Wry>,
    pub overlay_dynamic_notch: CheckMenuItem<Wry>,
    pub overlay_bottom_pill: CheckMenuItem<Wry>,
    pub hotkey_right_ctrl: CheckMenuItem<Wry>,
    pub hotkey_right_alt: CheckMenuItem<Wry>,
    pub hotkey_right_shift: CheckMenuItem<Wry>,
    pub hotkey_f5: CheckMenuItem<Wry>,
    pub hotkey_ctrl_space: CheckMenuItem<Wry>,
    pub vibe_raw: CheckMenuItem<Wry>,
    pub vibe_clean: CheckMenuItem<Wry>,
    pub vibe_casual: CheckMenuItem<Wry>,
    pub vibe_formal: CheckMenuItem<Wry>,
    pub lang_auto: CheckMenuItem<Wry>,
    pub lang_english: CheckMenuItem<Wry>,
    pub lang_hindi: CheckMenuItem<Wry>,
    pub lang_hinglish: CheckMenuItem<Wry>,
    pub lang_hinglish_en: CheckMenuItem<Wry>,
}

impl TrayMenuHandles {
    /// Updates the status label shown at the top of the tray menu.
    pub fn set_status(&self, status_label: &str) {
        let _ = self.status_item.set_text(format!("Status: {status_label}"));
    }

    /// Updates the Pause / Resume toggle label.
    pub fn set_paused(&self, paused: bool) {
        let label = if paused {
            "Resume Dictation"
        } else {
            "Pause Dictation"
        };
        let _ = self.pause_item.set_text(label);
        if paused {
            self.set_status("Paused");
        } else {
            self.set_status("Ready");
        }
    }

    /// Synchronizes Model submenu radio checkmarks against the active STT model ID.
    pub fn sync_stt_model(&self, model_id: &str) {
        let normalized = model_id.trim();
        let _ = self
            .model_turbo
            .set_checked(normalized.eq_ignore_ascii_case(DEFAULT_STT_MODEL));
        let _ = self
            .model_v3
            .set_checked(normalized.eq_ignore_ascii_case(MAX_ACCURACY_STT_MODEL));
    }

    /// Synchronizes Overlay submenu radio checkmarks.
    pub fn sync_overlay_style(&self, style: OverlayStyle) {
        let _ = self
            .overlay_dynamic_notch
            .set_checked(style == OverlayStyle::DynamicNotch);
        let _ = self
            .overlay_bottom_pill
            .set_checked(style == OverlayStyle::BottomPill);
    }

    /// Synchronizes Hotkey submenu radio checkmarks against the active hold binding.
    pub fn sync_hotkey(&self, active: &ShortcutBinding) {
        let active_preset = active.preset;
        let _ = self
            .hotkey_right_ctrl
            .set_checked(active_preset == Some(ShortcutPreset::RightCtrl));
        let _ = self
            .hotkey_right_alt
            .set_checked(active_preset == Some(ShortcutPreset::RightAlt));
        let _ = self
            .hotkey_right_shift
            .set_checked(active_preset == Some(ShortcutPreset::RightShift));
        let _ = self
            .hotkey_f5
            .set_checked(active_preset == Some(ShortcutPreset::F5));
        let _ = self
            .hotkey_ctrl_space
            .set_checked(active_preset == Some(ShortcutPreset::CtrlSpace));
    }

    /// Synchronizes Vibe submenu radio checkmarks.
    pub fn sync_vibe(&self, active: VibePreset) {
        let _ = self.vibe_raw.set_checked(active == VibePreset::Raw);
        let _ = self.vibe_clean.set_checked(active == VibePreset::Clean);
        let _ = self.vibe_casual.set_checked(active == VibePreset::Casual);
        let _ = self.vibe_formal.set_checked(active == VibePreset::Formal);
    }

    /// Synchronizes Language submenu radio checkmarks.
    pub fn sync_language(&self, active: LanguageMode) {
        let _ = self.lang_auto.set_checked(active == LanguageMode::Auto);
        let _ = self
            .lang_english
            .set_checked(active == LanguageMode::English);
        let _ = self
            .lang_hindi
            .set_checked(active == LanguageMode::HindiDevanagari);
        let _ = self
            .lang_hinglish
            .set_checked(active == LanguageMode::HinglishRoman);
        let _ = self
            .lang_hinglish_en
            .set_checked(active == LanguageMode::HinglishToEnglish);
    }
}

/// Builds the tray context menu:
/// Status, Pause/Resume, Paste Again, Add Clipboard Word to Dictionary,
/// Hotkey, Overlay, Preview Dynamic Notch, Model, Vibe, Language, Quit.
pub fn build_tray_menu(
    app: &AppHandle<Wry>,
    config: &AppConfig,
    paused: bool,
) -> tauri::Result<(Menu<Wry>, TrayMenuHandles)> {
    let status_text = if paused {
        "Status: Paused"
    } else {
        "Status: Ready"
    };
    let status_item = MenuItem::with_id(app, ID_STATUS, status_text, false, None::<&str>)?;

    let pause_label = if paused {
        "Resume Dictation"
    } else {
        "Pause Dictation"
    };
    let pause_item = MenuItem::with_id(app, ID_PAUSE_RESUME, pause_label, true, None::<&str>)?;
    let paste_again_item =
        MenuItem::with_id(app, ID_PASTE_AGAIN, "Paste Again", true, None::<&str>)?;
    let add_clipboard_word_item = MenuItem::with_id(
        app,
        ID_ADD_CLIPBOARD_WORD,
        "Add Clipboard Word to Dictionary",
        true,
        None::<&str>,
    )?;
    let history_item = MenuItem::with_id(app, ID_HISTORY, "History", true, None::<&str>)?;
    let settings_item = MenuItem::with_id(app, ID_SETTINGS, "Settings...", true, None::<&str>)?;

    let model_turbo = CheckMenuItem::with_id(
        app,
        ID_MODEL_TURBO,
        "Whisper Turbo (Fast)",
        true,
        config
            .stt_model
            .trim()
            .eq_ignore_ascii_case(DEFAULT_STT_MODEL),
        None::<&str>,
    )?;
    let model_v3 = CheckMenuItem::with_id(
        app,
        ID_MODEL_V3,
        "Whisper v3 (Max Accuracy)",
        true,
        config
            .stt_model
            .trim()
            .eq_ignore_ascii_case(MAX_ACCURACY_STT_MODEL),
        None::<&str>,
    )?;
    let model_submenu = Submenu::with_items(app, "Model", true, &[&model_turbo, &model_v3])?;

    let overlay_dynamic_notch = CheckMenuItem::with_id(
        app,
        ID_OVERLAY_DYNAMIC_NOTCH,
        "Dynamic Notch (Top)",
        true,
        config.overlay_style == OverlayStyle::DynamicNotch,
        None::<&str>,
    )?;
    let overlay_bottom_pill = CheckMenuItem::with_id(
        app,
        ID_OVERLAY_BOTTOM_PILL,
        "Bottom Pill",
        true,
        config.overlay_style == OverlayStyle::BottomPill,
        None::<&str>,
    )?;
    let overlay_submenu = Submenu::with_items(
        app,
        "Overlay",
        true,
        &[&overlay_dynamic_notch, &overlay_bottom_pill],
    )?;

    let preview_notch_item = MenuItem::with_id(
        app,
        ID_PREVIEW_NOTCH,
        "Preview Dynamic Notch",
        true,
        None::<&str>,
    )?;

    let active_preset = config.hold_shortcut.preset;
    let hotkey_right_ctrl = CheckMenuItem::with_id(
        app,
        ID_HOTKEY_RIGHT_CTRL,
        ShortcutPreset::RightCtrl.title(),
        true,
        active_preset == Some(ShortcutPreset::RightCtrl),
        None::<&str>,
    )?;
    let hotkey_right_alt = CheckMenuItem::with_id(
        app,
        ID_HOTKEY_RIGHT_ALT,
        ShortcutPreset::RightAlt.title(),
        true,
        active_preset == Some(ShortcutPreset::RightAlt),
        None::<&str>,
    )?;
    let hotkey_right_shift = CheckMenuItem::with_id(
        app,
        ID_HOTKEY_RIGHT_SHIFT,
        ShortcutPreset::RightShift.title(),
        true,
        active_preset == Some(ShortcutPreset::RightShift),
        None::<&str>,
    )?;
    let hotkey_f5 = CheckMenuItem::with_id(
        app,
        ID_HOTKEY_F5,
        ShortcutPreset::F5.title(),
        true,
        active_preset == Some(ShortcutPreset::F5),
        None::<&str>,
    )?;
    let hotkey_ctrl_space = CheckMenuItem::with_id(
        app,
        ID_HOTKEY_CTRL_SPACE,
        ShortcutPreset::CtrlSpace.title(),
        true,
        active_preset == Some(ShortcutPreset::CtrlSpace),
        None::<&str>,
    )?;

    let hotkey_submenu = Submenu::with_items(
        app,
        "Hotkey",
        true,
        &[
            &hotkey_right_ctrl,
            &hotkey_right_alt,
            &hotkey_right_shift,
            &hotkey_f5,
            &hotkey_ctrl_space,
        ],
    )?;

    let vibe_raw = CheckMenuItem::with_id(
        app,
        ID_VIBE_RAW,
        VibePreset::Raw.display_name(),
        true,
        config.vibe == VibePreset::Raw,
        None::<&str>,
    )?;
    let vibe_clean = CheckMenuItem::with_id(
        app,
        ID_VIBE_CLEAN,
        VibePreset::Clean.display_name(),
        true,
        config.vibe == VibePreset::Clean,
        None::<&str>,
    )?;
    let vibe_casual = CheckMenuItem::with_id(
        app,
        ID_VIBE_CASUAL,
        VibePreset::Casual.display_name(),
        true,
        config.vibe == VibePreset::Casual,
        None::<&str>,
    )?;
    let vibe_formal = CheckMenuItem::with_id(
        app,
        ID_VIBE_FORMAL,
        VibePreset::Formal.display_name(),
        true,
        config.vibe == VibePreset::Formal,
        None::<&str>,
    )?;

    let vibe_submenu = Submenu::with_items(
        app,
        "Vibe",
        true,
        &[&vibe_raw, &vibe_clean, &vibe_casual, &vibe_formal],
    )?;

    let lang_auto = CheckMenuItem::with_id(
        app,
        ID_LANG_AUTO,
        LanguageMode::Auto.display_name(),
        true,
        config.language == LanguageMode::Auto,
        None::<&str>,
    )?;
    let lang_english = CheckMenuItem::with_id(
        app,
        ID_LANG_ENGLISH,
        LanguageMode::English.display_name(),
        true,
        config.language == LanguageMode::English,
        None::<&str>,
    )?;
    let lang_hindi = CheckMenuItem::with_id(
        app,
        ID_LANG_HINDI,
        LanguageMode::HindiDevanagari.display_name(),
        true,
        config.language == LanguageMode::HindiDevanagari,
        None::<&str>,
    )?;
    let lang_hinglish = CheckMenuItem::with_id(
        app,
        ID_LANG_HINGLISH,
        LanguageMode::HinglishRoman.display_name(),
        true,
        config.language == LanguageMode::HinglishRoman,
        None::<&str>,
    )?;
    let lang_hinglish_en = CheckMenuItem::with_id(
        app,
        ID_LANG_HINGLISH_EN,
        LanguageMode::HinglishToEnglish.display_name(),
        true,
        config.language == LanguageMode::HinglishToEnglish,
        None::<&str>,
    )?;

    let lang_submenu = Submenu::with_items(
        app,
        "Language",
        true,
        &[
            &lang_auto,
            &lang_english,
            &lang_hindi,
            &lang_hinglish,
            &lang_hinglish_en,
        ],
    )?;

    let sep1 = PredefinedMenuItem::separator(app)?;
    let sep2 = PredefinedMenuItem::separator(app)?;
    let sep3 = PredefinedMenuItem::separator(app)?;
    let sep4 = PredefinedMenuItem::separator(app)?;
    let quit_label = format!("Quit {APP_NAME}");
    let quit_item = MenuItem::with_id(app, ID_QUIT, quit_label, true, None::<&str>)?;

    let menu = Menu::with_items(
        app,
        &[
            &status_item,
            &sep1,
            &pause_item,
            &paste_again_item,
            &add_clipboard_word_item,
            &sep2,
            &hotkey_submenu,
            &overlay_submenu,
            &preview_notch_item,
            &model_submenu,
            &vibe_submenu,
            &lang_submenu,
            &sep3,
            &history_item,
            &settings_item,
            &sep4,
            &quit_item,
        ],
    )?;

    let handles = TrayMenuHandles {
        status_item,
        pause_item,
        model_turbo,
        model_v3,
        overlay_dynamic_notch,
        overlay_bottom_pill,
        hotkey_right_ctrl,
        hotkey_right_alt,
        hotkey_right_shift,
        hotkey_f5,
        hotkey_ctrl_space,
        vibe_raw,
        vibe_clean,
        vibe_casual,
        vibe_formal,
        lang_auto,
        lang_english,
        lang_hindi,
        lang_hinglish,
        lang_hinglish_en,
    };

    Ok((menu, handles))
}

/// Maps a tray menu ID string to a preset Whisper STT model ID if applicable.
#[must_use]
pub fn stt_model_from_menu_id(id: &str) -> Option<&'static str> {
    match id {
        ID_MODEL_TURBO => Some(DEFAULT_STT_MODEL),
        ID_MODEL_V3 => Some(MAX_ACCURACY_STT_MODEL),
        _ => None,
    }
}

/// Maps a tray menu ID string to an `OverlayStyle` if applicable.
#[must_use]
pub fn overlay_style_from_menu_id(id: &str) -> Option<OverlayStyle> {
    match id {
        ID_OVERLAY_DYNAMIC_NOTCH => Some(OverlayStyle::DynamicNotch),
        ID_OVERLAY_BOTTOM_PILL => Some(OverlayStyle::BottomPill),
        _ => None,
    }
}

/// Maps a tray menu ID string to a `ShortcutPreset` if applicable.
#[must_use]
pub fn hotkey_preset_from_menu_id(id: &str) -> Option<ShortcutPreset> {
    match id {
        ID_HOTKEY_RIGHT_CTRL => Some(ShortcutPreset::RightCtrl),
        ID_HOTKEY_RIGHT_ALT => Some(ShortcutPreset::RightAlt),
        ID_HOTKEY_RIGHT_SHIFT => Some(ShortcutPreset::RightShift),
        ID_HOTKEY_F5 => Some(ShortcutPreset::F5),
        ID_HOTKEY_CTRL_SPACE => Some(ShortcutPreset::CtrlSpace),
        _ => None,
    }
}

/// Maps a tray menu ID string to a `VibePreset` if applicable.
#[must_use]
pub fn vibe_from_menu_id(id: &str) -> Option<VibePreset> {
    match id {
        ID_VIBE_RAW => Some(VibePreset::Raw),
        ID_VIBE_CLEAN => Some(VibePreset::Clean),
        ID_VIBE_CASUAL => Some(VibePreset::Casual),
        ID_VIBE_FORMAL => Some(VibePreset::Formal),
        _ => None,
    }
}

/// Maps a tray menu ID string to a `LanguageMode` if applicable.
#[must_use]
pub fn language_from_menu_id(id: &str) -> Option<LanguageMode> {
    match id {
        ID_LANG_AUTO => Some(LanguageMode::Auto),
        ID_LANG_ENGLISH => Some(LanguageMode::English),
        ID_LANG_HINDI => Some(LanguageMode::HindiDevanagari),
        ID_LANG_HINGLISH => Some(LanguageMode::HinglishRoman),
        ID_LANG_HINGLISH_EN => Some(LanguageMode::HinglishToEnglish),
        _ => None,
    }
}

/// Generates Yap's original 32x32 RGBA tray icon programmatically:
/// dark `#1A1530` circular badge with 3 waveform bars in `#8B7BFF`, `#5CE1E6`, `#FF8AD8`.
#[must_use]
pub fn build_tray_icon() -> Image<'static> {
    const SIZE: usize = 32;
    let mut rgba = vec![0u8; SIZE * SIZE * 4];
    let center = 15.5f32;
    let radius_sq = 14.5f32 * 14.5f32;

    for y in 0..SIZE {
        for x in 0..SIZE {
            let dx = x as f32 - center;
            let dy = y as f32 - center;
            let dist_sq = dx * dx + dy * dy;
            if dist_sq <= radius_sq {
                let idx = (y * SIZE + x) * 4;
                // Default dark surface #1A1530
                let mut color = [0x1A, 0x15, 0x30, 0xFF];

                // Left waveform bar (#8B7BFF)
                if (8..12).contains(&x) && (12..20).contains(&y) {
                    color = [0x8B, 0x7B, 0xFF, 0xFF];
                }
                // Center waveform bar (#5CE1E6)
                else if (14..18).contains(&x) && (7..25).contains(&y) {
                    color = [0x5C, 0xE1, 0xE6, 0xFF];
                }
                // Right waveform bar (#FF8AD8)
                else if (20..24).contains(&x) && (11..21).contains(&y) {
                    color = [0xFF, 0x8A, 0xD8, 0xFF];
                }

                rgba[idx..idx + 4].copy_from_slice(&color);
            }
        }
    }

    Image::new_owned(rgba, SIZE as u32, SIZE as u32)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn menu_id_mappings_cover_all_models_overlays_hotkeys_vibes_and_languages() {
        assert_eq!(
            stt_model_from_menu_id(ID_MODEL_TURBO),
            Some(DEFAULT_STT_MODEL)
        );
        assert_eq!(
            stt_model_from_menu_id(ID_MODEL_V3),
            Some(MAX_ACCURACY_STT_MODEL)
        );
        assert_eq!(stt_model_from_menu_id("other"), None);

        assert_eq!(
            overlay_style_from_menu_id(ID_OVERLAY_DYNAMIC_NOTCH),
            Some(OverlayStyle::DynamicNotch)
        );
        assert_eq!(
            overlay_style_from_menu_id(ID_OVERLAY_BOTTOM_PILL),
            Some(OverlayStyle::BottomPill)
        );
        assert_eq!(overlay_style_from_menu_id("other"), None);

        assert_eq!(
            hotkey_preset_from_menu_id(ID_HOTKEY_RIGHT_CTRL),
            Some(ShortcutPreset::RightCtrl)
        );
        assert_eq!(
            hotkey_preset_from_menu_id(ID_HOTKEY_RIGHT_ALT),
            Some(ShortcutPreset::RightAlt)
        );
        assert_eq!(
            hotkey_preset_from_menu_id(ID_HOTKEY_RIGHT_SHIFT),
            Some(ShortcutPreset::RightShift)
        );
        assert_eq!(
            hotkey_preset_from_menu_id(ID_HOTKEY_F5),
            Some(ShortcutPreset::F5)
        );
        assert_eq!(
            hotkey_preset_from_menu_id(ID_HOTKEY_CTRL_SPACE),
            Some(ShortcutPreset::CtrlSpace)
        );
        assert_eq!(hotkey_preset_from_menu_id("other"), None);

        assert_eq!(vibe_from_menu_id(ID_VIBE_RAW), Some(VibePreset::Raw));
        assert_eq!(vibe_from_menu_id(ID_VIBE_CLEAN), Some(VibePreset::Clean));
        assert_eq!(vibe_from_menu_id(ID_VIBE_CASUAL), Some(VibePreset::Casual));
        assert_eq!(vibe_from_menu_id(ID_VIBE_FORMAL), Some(VibePreset::Formal));
        assert_eq!(vibe_from_menu_id("other"), None);

        assert_eq!(
            language_from_menu_id(ID_LANG_AUTO),
            Some(LanguageMode::Auto)
        );
        assert_eq!(
            language_from_menu_id(ID_LANG_ENGLISH),
            Some(LanguageMode::English)
        );
        assert_eq!(
            language_from_menu_id(ID_LANG_HINDI),
            Some(LanguageMode::HindiDevanagari)
        );
        assert_eq!(
            language_from_menu_id(ID_LANG_HINGLISH),
            Some(LanguageMode::HinglishRoman)
        );
        assert_eq!(
            language_from_menu_id(ID_LANG_HINGLISH_EN),
            Some(LanguageMode::HinglishToEnglish)
        );
        assert_eq!(language_from_menu_id("other"), None);
    }

    #[test]
    fn tray_icon_has_expected_dimensions_and_non_empty_pixels() {
        let icon = build_tray_icon();
        assert_eq!(icon.width(), 32);
        assert_eq!(icon.height(), 32);
        assert_eq!(icon.rgba().len(), 32 * 32 * 4);
        assert!(icon.rgba().iter().any(|&b| b != 0));
    }
}
