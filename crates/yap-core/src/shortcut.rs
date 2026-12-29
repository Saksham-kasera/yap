//! Windows-native shortcut matcher, session controller, and per-shortcut cleanup preference.
//!
//! Ported from `reference/Sources/ShortcutCore/` with Windows virtual-key codes
//! (default hold: `VK_RCONTROL`), side-specific modifiers, double-tap to lock (300 ms),
//! and `Esc` cancel support.

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

use crate::traits::YapError;

// Windows Virtual-Key codes (WinUser.h).
pub const VK_PAUSE: u16 = 0x13;
pub const VK_CAPITAL: u16 = 0x14; // Caps Lock
pub const VK_ESCAPE: u16 = 0x1B;
pub const VK_SPACE: u16 = 0x20;
pub const VK_INSERT: u16 = 0x2D;
pub const VK_LWIN: u16 = 0x5B;
pub const VK_RWIN: u16 = 0x5C;
pub const VK_F1: u16 = 0x70;
pub const VK_F2: u16 = 0x71;
pub const VK_F3: u16 = 0x72;
pub const VK_F4: u16 = 0x73;
pub const VK_F5: u16 = 0x74;
pub const VK_F6: u16 = 0x75;
pub const VK_F7: u16 = 0x76;
pub const VK_F8: u16 = 0x77;
pub const VK_F9: u16 = 0x78;
pub const VK_F10: u16 = 0x79;
pub const VK_F11: u16 = 0x7A;
pub const VK_F12: u16 = 0x7B;
pub const VK_F13: u16 = 0x7C;
pub const VK_F23: u16 = 0x86;
pub const VK_F24: u16 = 0x87;
pub const VK_SCROLL: u16 = 0x91; // Scroll Lock
pub const VK_LSHIFT: u16 = 0xA0;
pub const VK_RSHIFT: u16 = 0xA1;
pub const VK_LCONTROL: u16 = 0xA2;
pub const VK_RCONTROL: u16 = 0xA3;
pub const VK_LMENU: u16 = 0xA4; // Left Alt
pub const VK_RMENU: u16 = 0xA5; // Right Alt
pub const VK_OEM_3: u16 = 0xC0; // ` ~ key

/// Logical modifier bitmask for Windows shortcuts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub struct ShortcutModifiers(pub u8);

impl ShortcutModifiers {
    pub const EMPTY: Self = Self(0);
    pub const WIN: Self = Self(1 << 0);
    pub const CTRL: Self = Self(1 << 1);
    pub const ALT: Self = Self(1 << 2);
    pub const SHIFT: Self = Self(1 << 3);

    #[must_use]
    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }

    #[must_use]
    pub const fn contains(self, other: Self) -> bool {
        (self.0 & other.0) == other.0
    }

    #[must_use]
    pub const fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    #[must_use]
    pub const fn is_disjoint(self, other: Self) -> bool {
        (self.0 & other.0) == 0
    }

    #[must_use]
    pub fn ordered_display_names(self) -> Vec<&'static str> {
        let mut names = Vec::new();
        if self.contains(Self::WIN) {
            names.push(if cfg!(target_os = "macos") {
                "Cmd"
            } else {
                "Win"
            });
        }
        if self.contains(Self::CTRL) {
            names.push("Ctrl");
        }
        if self.contains(Self::ALT) {
            names.push(if cfg!(target_os = "macos") {
                "Option"
            } else {
                "Alt"
            });
        }
        if self.contains(Self::SHIFT) {
            names.push("Shift");
        }
        names
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ShortcutBindingKind {
    Disabled,
    Key,
    ModifierKey,
}

impl ShortcutBindingKind {
    const fn as_str(self) -> &'static str {
        match self {
            Self::Disabled => "disabled",
            Self::Key => "key",
            Self::ModifierKey => "modifier_key",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RecordingTriggerMode {
    Hold,
    Toggle,
}

impl RecordingTriggerMode {
    #[must_use]
    pub const fn badge_title(self) -> &'static str {
        match self {
            Self::Hold => "Hold",
            Self::Toggle => "Tap",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ShortcutRole {
    Hold,
    Toggle,
    CopyAgain,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ShortcutEvent {
    HoldActivated,
    HoldDeactivated,
    ToggleActivated,
    ToggleDeactivated,
    CopyAgainTriggered,
    CancelRequested,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ShortcutPreset {
    RightCtrl,
    RightAlt,
    RightShift,
    F5,
    CtrlSpace,
}

impl ShortcutPreset {
    pub const LAPTOP_PRESETS: [Self; 5] = [
        Self::RightCtrl,
        Self::RightAlt,
        Self::RightShift,
        Self::F5,
        Self::CtrlSpace,
    ];

    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::RightCtrl => "right_ctrl",
            Self::RightAlt => "right_alt",
            Self::RightShift => "right_shift",
            Self::F5 => "f5",
            Self::CtrlSpace => "ctrl_space",
        }
    }

    #[must_use]
    pub const fn title(self) -> &'static str {
        #[cfg(target_os = "macos")]
        {
            match self {
                Self::RightCtrl => "Right Control",
                Self::RightAlt => "Right Option",
                Self::RightShift => "Right Shift",
                Self::F5 => "F5",
                Self::CtrlSpace => "Ctrl+Space",
            }
        }
        #[cfg(not(target_os = "macos"))]
        {
            match self {
                Self::RightCtrl => "Right Ctrl",
                Self::RightAlt => "Right Alt",
                Self::RightShift => "Right Shift",
                Self::F5 => "F5",
                Self::CtrlSpace => "Ctrl+Space",
            }
        }
    }

    #[must_use]
    pub fn binding(self) -> ShortcutBinding {
        match self {
            Self::RightCtrl => ShortcutBinding::new(
                VK_RCONTROL,
                Self::RightCtrl.title(),
                ShortcutModifiers::EMPTY,
                ShortcutBindingKind::ModifierKey,
                Some(self),
                None,
            ),
            Self::RightAlt => ShortcutBinding::new(
                VK_RMENU,
                Self::RightAlt.title(),
                ShortcutModifiers::EMPTY,
                ShortcutBindingKind::ModifierKey,
                Some(self),
                None,
            ),
            Self::RightShift => ShortcutBinding::new(
                VK_RSHIFT,
                Self::RightShift.title(),
                ShortcutModifiers::EMPTY,
                ShortcutBindingKind::ModifierKey,
                Some(self),
                None,
            ),
            Self::F5 => ShortcutBinding::new(
                VK_F5,
                "F5",
                ShortcutModifiers::EMPTY,
                ShortcutBindingKind::Key,
                Some(self),
                None,
            ),
            Self::CtrlSpace => ShortcutBinding::new(
                VK_SPACE,
                "Space",
                ShortcutModifiers::CTRL,
                ShortcutBindingKind::Key,
                Some(self),
                None,
            ),
        }
    }

    #[must_use]
    pub fn laptop_presets() -> &'static [Self] {
        &Self::LAPTOP_PRESETS
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ShortcutBinding {
    pub key_code: u16,
    pub key_display: String,
    pub modifiers: ShortcutModifiers,
    pub kind: ShortcutBindingKind,
    pub preset: Option<ShortcutPreset>,
    pub exact_modifier_key_codes: Option<BTreeSet<u16>>,
}

const MODIFIER_DISPLAY_ORDER: [u16; 8] = [
    VK_LWIN,
    VK_RWIN,
    VK_LCONTROL,
    VK_RCONTROL,
    VK_LMENU,
    VK_RMENU,
    VK_LSHIFT,
    VK_RSHIFT,
];

const MODIFIER_GROUPS: [(ShortcutModifiers, [u16; 2]); 4] = [
    (ShortcutModifiers::WIN, [VK_LWIN, VK_RWIN]),
    (ShortcutModifiers::CTRL, [VK_LCONTROL, VK_RCONTROL]),
    (ShortcutModifiers::ALT, [VK_LMENU, VK_RMENU]),
    (ShortcutModifiers::SHIFT, [VK_LSHIFT, VK_RSHIFT]),
];

struct ModifierDisplaySpec {
    logical: ShortcutModifiers,
    generic_name: &'static str,
    exact_pairs: [(u16, &'static str); 2],
}

#[cfg(target_os = "macos")]
const MODIFIER_DISPLAY_SPECS: [ModifierDisplaySpec; 4] = [
    ModifierDisplaySpec {
        logical: ShortcutModifiers::WIN,
        generic_name: "Cmd",
        exact_pairs: [(VK_LWIN, "Cmd"), (VK_RWIN, "Right Cmd")],
    },
    ModifierDisplaySpec {
        logical: ShortcutModifiers::CTRL,
        generic_name: "Ctrl",
        exact_pairs: [(VK_LCONTROL, "Ctrl"), (VK_RCONTROL, "Right Control")],
    },
    ModifierDisplaySpec {
        logical: ShortcutModifiers::ALT,
        generic_name: "Option",
        exact_pairs: [(VK_LMENU, "Option"), (VK_RMENU, "Right Option")],
    },
    ModifierDisplaySpec {
        logical: ShortcutModifiers::SHIFT,
        generic_name: "Shift",
        exact_pairs: [(VK_LSHIFT, "Shift"), (VK_RSHIFT, "Right Shift")],
    },
];

#[cfg(not(target_os = "macos"))]
const MODIFIER_DISPLAY_SPECS: [ModifierDisplaySpec; 4] = [
    ModifierDisplaySpec {
        logical: ShortcutModifiers::WIN,
        generic_name: "Win",
        exact_pairs: [(VK_LWIN, "Win"), (VK_RWIN, "Right Win")],
    },
    ModifierDisplaySpec {
        logical: ShortcutModifiers::CTRL,
        generic_name: "Ctrl",
        exact_pairs: [(VK_LCONTROL, "Ctrl"), (VK_RCONTROL, "Right Ctrl")],
    },
    ModifierDisplaySpec {
        logical: ShortcutModifiers::ALT,
        generic_name: "Alt",
        exact_pairs: [(VK_LMENU, "Alt"), (VK_RMENU, "Right Alt")],
    },
    ModifierDisplaySpec {
        logical: ShortcutModifiers::SHIFT,
        generic_name: "Shift",
        exact_pairs: [(VK_LSHIFT, "Shift"), (VK_RSHIFT, "Right Shift")],
    },
];

impl ShortcutBinding {
    pub const MODIFIER_KEY_CODES: [u16; 8] = MODIFIER_DISPLAY_ORDER;

    #[must_use]
    pub fn new(
        key_code: u16,
        key_display: impl Into<String>,
        modifiers: ShortcutModifiers,
        kind: ShortcutBindingKind,
        preset: Option<ShortcutPreset>,
        exact_modifier_key_codes: Option<BTreeSet<u16>>,
    ) -> Self {
        Self {
            key_code,
            key_display: key_display.into(),
            modifiers,
            kind,
            preset,
            exact_modifier_key_codes,
        }
    }

    #[must_use]
    pub fn disabled() -> Self {
        Self::new(
            0,
            "Disabled",
            ShortcutModifiers::EMPTY,
            ShortcutBindingKind::Disabled,
            None,
            None,
        )
    }

    #[must_use]
    pub fn default_hold() -> Self {
        #[cfg(target_os = "macos")]
        {
            ShortcutPreset::RightAlt.binding()
        }
        #[cfg(not(target_os = "macos"))]
        {
            ShortcutPreset::RightCtrl.binding()
        }
    }

    #[must_use]
    pub fn default_toggle() -> Self {
        #[cfg(target_os = "macos")]
        {
            ShortcutPreset::RightAlt
                .binding()
                .with_added_modifiers(ShortcutModifiers::WIN)
        }
        #[cfg(not(target_os = "macos"))]
        {
            ShortcutPreset::RightCtrl
                .binding()
                .with_added_modifiers(ShortcutModifiers::WIN)
        }
    }

    /// Parses a human-entered hotkey specification (e.g. `"right-alt"`, `"ralt"`, `"f5"`,
    /// `"ctrl+space"`, `"rctrl+space"`, `"vk:0x74"`).
    pub fn parse_manual_hotkey(spec: &str) -> Result<Self, YapError> {
        let trimmed = spec.trim();
        if trimmed.is_empty() {
            return Err(YapError::ConfigError(
                "Hotkey specification cannot be empty".into(),
            ));
        }

        let parts: Vec<&str> = trimmed.split('+').map(str::trim).collect();
        if parts.iter().any(|p| p.is_empty()) {
            return Err(YapError::ConfigError(format!(
                "Invalid hotkey syntax: `{trimmed}`"
            )));
        }

        if parts.len() == 1 {
            let token = normalize_hotkey_token(parts[0]);
            if let Some(vk) = parse_side_specific_modifier_vk(&token) {
                return Ok(Self::from_recorded_key(vk, ShortcutModifiers::EMPTY, None));
            }
            if parse_generic_modifier(&token).is_some() {
                return Err(YapError::ConfigError(format!(
                    "Bare `{}` is ambiguous; use a side-specific key (e.g. right-alt, right-shift, right-ctrl) or a combo (e.g. ctrl+space)",
                    parts[0]
                )));
            }
            let vk = parse_primary_key_vk(&token)?;
            return Ok(Self::from_recorded_key(vk, ShortcutModifiers::EMPTY, None));
        }

        let mut modifiers = ShortcutModifiers::EMPTY;
        let mut side_specific_vks = BTreeSet::new();
        let mut generic_modifiers = ShortcutModifiers::EMPTY;

        for raw_mod in &parts[..parts.len() - 1] {
            let token = normalize_hotkey_token(raw_mod);
            if let Some(vk) = parse_side_specific_modifier_vk(&token) {
                if let Some(logical) = Self::logical_modifier(vk) {
                    modifiers = modifiers.union(logical);
                }
                side_specific_vks.insert(vk);
            } else if let Some(logical) = parse_generic_modifier(&token) {
                modifiers = modifiers.union(logical);
                generic_modifiers = generic_modifiers.union(logical);
            } else {
                return Err(YapError::ConfigError(format!(
                    "Unknown modifier `{raw_mod}` in hotkey `{trimmed}`"
                )));
            }
        }

        let exact_modifiers = if side_specific_vks.is_empty() {
            None
        } else {
            let mut exact = side_specific_vks;
            exact.extend(Self::exact_modifier_key_codes_preserving_sides(
                generic_modifiers,
            ));
            Some(exact)
        };

        let last_raw = parts[parts.len() - 1];
        let last_token = normalize_hotkey_token(last_raw);
        let primary_vk = if let Some(vk) = parse_side_specific_modifier_vk(&last_token) {
            vk
        } else {
            parse_primary_key_vk(&last_token)?
        };

        Ok(Self::from_recorded_key(
            primary_vk,
            modifiers,
            exact_modifiers,
        ))
    }

    /// Builds a `ShortcutBinding` from an interactively recorded Windows virtual key and modifiers.
    #[must_use]
    pub fn from_recorded_key(
        key_code: u16,
        modifiers: ShortcutModifiers,
        exact_modifiers: Option<BTreeSet<u16>>,
    ) -> Self {
        let key_display = Self::key_display_name(key_code);
        if Self::is_modifier_key_code(key_code) {
            let cleaned_exact = exact_modifiers.and_then(|set| {
                let filtered: BTreeSet<u16> = set
                    .into_iter()
                    .filter(|&c| Self::is_modifier_key_code(c) && c != key_code)
                    .collect();
                if filtered.is_empty() {
                    None
                } else {
                    Some(filtered)
                }
            });

            // Remove the primary modifier key's own logical bit unless another side of the
            // same modifier group was explicitly recorded alongside it.
            let mut cleaned_modifiers = modifiers;
            if let Some(own_logical) = Self::logical_modifier(key_code) {
                let other_side_present = cleaned_exact.as_ref().is_some_and(|set| {
                    set.iter()
                        .any(|&c| Self::logical_modifier(c) == Some(own_logical))
                });
                if !other_side_present {
                    cleaned_modifiers = ShortcutModifiers(cleaned_modifiers.0 & !own_logical.0);
                }
            }
            if let Some(exact) = &cleaned_exact {
                cleaned_modifiers = cleaned_modifiers.union(Self::modifiers_for(exact));
            }

            let preset = if cleaned_modifiers.is_empty() && cleaned_exact.is_none() {
                match key_code {
                    VK_RCONTROL => Some(ShortcutPreset::RightCtrl),
                    VK_RMENU => Some(ShortcutPreset::RightAlt),
                    VK_RSHIFT => Some(ShortcutPreset::RightShift),
                    _ => None,
                }
            } else {
                None
            };

            return Self::new(
                key_code,
                key_display,
                cleaned_modifiers,
                ShortcutBindingKind::ModifierKey,
                preset,
                cleaned_exact,
            );
        }

        let cleaned_exact = Self::normalized_exact_modifier_key_codes(exact_modifiers.as_ref());
        let cleaned_modifiers = match &cleaned_exact {
            Some(exact) => modifiers.union(Self::modifiers_for(exact)),
            None => modifiers,
        };

        let preset = if cleaned_exact.is_none() {
            match (key_code, cleaned_modifiers) {
                (VK_F5, ShortcutModifiers::EMPTY) => Some(ShortcutPreset::F5),
                (VK_SPACE, ShortcutModifiers::CTRL) => Some(ShortcutPreset::CtrlSpace),
                _ => None,
            }
        } else {
            None
        };

        Self::new(
            key_code,
            key_display,
            cleaned_modifiers,
            ShortcutBindingKind::Key,
            preset,
            cleaned_exact,
        )
    }

    /// Human-readable display label for a Windows virtual-key code.
    #[must_use]
    pub fn key_display_name(key_code: u16) -> String {
        if let Some(mod_label) = Self::exact_modifier_display_label(key_code) {
            return mod_label.to_owned();
        }
        match key_code {
            VK_PAUSE => "Pause".to_owned(),
            VK_CAPITAL => "Caps Lock".to_owned(),
            VK_ESCAPE => "Esc".to_owned(),
            VK_SPACE => "Space".to_owned(),
            VK_INSERT => "Insert".to_owned(),
            VK_SCROLL => "Scroll Lock".to_owned(),
            VK_OEM_3 => "Grave".to_owned(),
            VK_F1..=VK_F24 => format!("F{}", key_code - VK_F1 + 1),
            0x30..=0x39 | 0x41..=0x5A => ((key_code as u8) as char).to_string(),
            other => format!("VK 0x{other:02X}"),
        }
    }

    #[must_use]
    pub fn is_disabled(&self) -> bool {
        self.kind == ShortcutBindingKind::Disabled
    }

    #[must_use]
    pub fn id(&self) -> String {
        let exact_ids = self
            .exact_modifier_key_codes
            .as_ref()
            .map(|codes| {
                MODIFIER_DISPLAY_ORDER
                    .iter()
                    .filter(|code| codes.contains(code))
                    .map(u16::to_string)
                    .collect::<Vec<_>>()
                    .join(",")
            })
            .unwrap_or_default();
        let preset_name = self.preset.map_or("custom", ShortcutPreset::as_str);
        format!(
            "{}:{}:{}:{}:{}",
            self.kind.as_str(),
            self.key_code,
            self.modifiers.0,
            preset_name,
            exact_ids
        )
    }

    #[must_use]
    pub fn display_name(&self) -> String {
        if self.is_disabled() {
            return "Disabled".to_owned();
        }
        let mut parts = self.modifier_display_names();
        let primary = if self.kind == ShortcutBindingKind::ModifierKey {
            Self::exact_modifier_display_label(self.key_code)
                .map(ToOwned::to_owned)
                .unwrap_or_else(|| self.key_display.clone())
        } else {
            self.key_display.clone()
        };
        parts.push(primary);
        parts.join(" + ")
    }

    #[must_use]
    pub fn modifier_display_names(&self) -> Vec<String> {
        let displayed_exact = self.displayed_exact_modifier_key_codes();
        let normalized_exact = displayed_exact.unwrap_or_default();
        let mut names = Vec::new();

        for spec in MODIFIER_DISPLAY_SPECS {
            let matched: Vec<&str> = spec
                .exact_pairs
                .iter()
                .filter(|(code, _)| normalized_exact.contains(code))
                .map(|(_, label)| *label)
                .collect();
            if matched.len() == spec.exact_pairs.len() {
                names.push(spec.generic_name.to_owned());
            } else if !matched.is_empty() {
                names.extend(matched.into_iter().map(ToOwned::to_owned));
            } else if self.modifiers.contains(spec.logical) {
                names.push(spec.generic_name.to_owned());
            }
        }
        names
    }

    fn displayed_exact_modifier_key_codes(&self) -> Option<BTreeSet<u16>> {
        let codes = self.exact_modifier_key_codes.as_ref()?;
        let filtered: BTreeSet<u16> = if self.kind == ShortcutBindingKind::ModifierKey {
            codes
                .iter()
                .copied()
                .filter(|&c| c != self.key_code)
                .collect()
        } else {
            codes.clone()
        };
        Self::normalized_exact_modifier_key_codes(Some(&filtered))
    }

    #[must_use]
    pub fn specificity_score(&self) -> usize {
        self.modifier_display_names().len()
    }

    #[must_use]
    pub fn with_added_modifiers(&self, extra: ShortcutModifiers) -> Self {
        if self.is_disabled() {
            return self.clone();
        }
        let updated_modifiers = self.modifiers.union(extra);
        let updated_exact = match &self.exact_modifier_key_codes {
            Some(existing) if !existing.is_empty() => {
                let mut merged = existing.clone();
                merged.extend(Self::exact_modifier_key_codes_preserving_sides(extra));
                Self::normalized_exact_modifier_key_codes(Some(&merged))
            }
            other => other.clone(),
        };
        Self::new(
            self.key_code,
            self.key_display.clone(),
            updated_modifiers,
            self.kind,
            self.preset,
            updated_exact,
        )
    }

    #[must_use]
    pub fn normalized_for_storage_migration(&self) -> Self {
        let normalized_exact =
            Self::normalized_exact_modifier_key_codes(self.exact_modifier_key_codes.as_ref());
        let extra_codes: BTreeSet<u16> = match (&normalized_exact, self.kind) {
            (Some(codes), ShortcutBindingKind::ModifierKey) => codes
                .iter()
                .copied()
                .filter(|&c| c != self.key_code)
                .collect(),
            (Some(codes), _) => codes.clone(),
            (None, _) => BTreeSet::new(),
        };
        let normalized_modifiers = self.modifiers.union(Self::modifiers_for(&extra_codes));

        Self::new(
            self.key_code,
            self.key_display.clone(),
            normalized_modifiers,
            self.kind,
            self.preset,
            normalized_exact,
        )
    }

    #[must_use]
    pub fn conflicts_with(&self, other: &Self) -> bool {
        if self.is_disabled() || other.is_disabled() {
            return false;
        }
        if self.kind != other.kind || self.key_code != other.key_code {
            return false;
        }

        let combinations = 1usize << Self::MODIFIER_KEY_CODES.len();
        for mask in 0..combinations {
            let mut pressed = BTreeSet::new();
            for (idx, &code) in Self::MODIFIER_KEY_CODES.iter().enumerate() {
                if (mask & (1 << idx)) != 0 {
                    pressed.insert(code);
                }
            }
            if self.is_active_for_modifiers(&pressed)
                && other.is_active_for_modifiers(&pressed)
                && self.specificity_score() == other.specificity_score()
            {
                return true;
            }
        }
        false
    }

    fn is_active_for_modifiers(&self, pressed: &BTreeSet<u16>) -> bool {
        let current = Self::modifiers_for(pressed);
        if !current.contains(self.modifiers) {
            return false;
        }
        if let Some(exact) = &self.exact_modifier_key_codes {
            if !Self::exact_modifier_key_codes_match(pressed, exact, ShortcutModifiers::EMPTY) {
                return false;
            }
        }
        match self.kind {
            ShortcutBindingKind::Disabled => false,
            ShortcutBindingKind::Key => true,
            ShortcutBindingKind::ModifierKey => pressed.contains(&self.key_code),
        }
    }

    #[must_use]
    pub fn is_modifier_key_code(key_code: u16) -> bool {
        Self::MODIFIER_KEY_CODES.contains(&key_code)
    }

    #[must_use]
    pub fn logical_modifier(key_code: u16) -> Option<ShortcutModifiers> {
        match key_code {
            VK_LWIN | VK_RWIN => Some(ShortcutModifiers::WIN),
            VK_LCONTROL | VK_RCONTROL => Some(ShortcutModifiers::CTRL),
            VK_LMENU | VK_RMENU => Some(ShortcutModifiers::ALT),
            VK_LSHIFT | VK_RSHIFT => Some(ShortcutModifiers::SHIFT),
            _ => None,
        }
    }

    #[must_use]
    pub fn exact_modifier_display_label(key_code: u16) -> Option<&'static str> {
        #[cfg(target_os = "macos")]
        {
            match key_code {
                VK_LWIN => Some("Cmd"),
                VK_RWIN => Some("Right Cmd"),
                VK_LCONTROL => Some("Ctrl"),
                VK_RCONTROL => Some("Right Control"),
                VK_LMENU => Some("Option"),
                VK_RMENU => Some("Right Option"),
                VK_LSHIFT => Some("Shift"),
                VK_RSHIFT => Some("Right Shift"),
                _ => None,
            }
        }
        #[cfg(not(target_os = "macos"))]
        {
            match key_code {
                VK_LWIN => Some("Win"),
                VK_RWIN => Some("Right Win"),
                VK_LCONTROL => Some("Ctrl"),
                VK_RCONTROL => Some("Right Ctrl"),
                VK_LMENU => Some("Alt"),
                VK_RMENU => Some("Right Alt"),
                VK_LSHIFT => Some("Shift"),
                VK_RSHIFT => Some("Right Shift"),
                _ => None,
            }
        }
    }

    #[must_use]
    pub fn modifiers_for(pressed: &BTreeSet<u16>) -> ShortcutModifiers {
        let mut mods = ShortcutModifiers::EMPTY;
        for &code in pressed {
            if let Some(logical) = Self::logical_modifier(code) {
                mods = mods.union(logical);
            }
        }
        mods
    }

    #[must_use]
    pub fn exact_modifier_key_codes_preserving_sides(
        modifiers: ShortcutModifiers,
    ) -> BTreeSet<u16> {
        let mut codes = BTreeSet::new();
        for (logical, pair) in MODIFIER_GROUPS {
            if modifiers.contains(logical) {
                codes.extend(pair);
            }
        }
        codes
    }

    #[must_use]
    pub fn normalized_exact_modifier_key_codes(
        exact: Option<&BTreeSet<u16>>,
    ) -> Option<BTreeSet<u16>> {
        let codes = exact?;
        let filtered: BTreeSet<u16> = codes
            .iter()
            .copied()
            .filter(|&c| Self::is_modifier_key_code(c))
            .collect();
        if filtered.is_empty() {
            None
        } else {
            Some(filtered)
        }
    }

    #[must_use]
    pub fn exact_modifier_key_codes_match(
        pressed: &BTreeSet<u16>,
        exact: &BTreeSet<u16>,
        permitted_additional: ShortcutModifiers,
    ) -> bool {
        let normalized = Self::normalized_exact_modifier_key_codes(Some(exact)).unwrap_or_default();

        for (logical, group_codes) in MODIFIER_GROUPS {
            let exact_in_group: BTreeSet<u16> = group_codes
                .iter()
                .copied()
                .filter(|c| normalized.contains(c))
                .collect();
            let pressed_in_group: BTreeSet<u16> = group_codes
                .iter()
                .copied()
                .filter(|c| pressed.contains(c))
                .collect();

            if exact_in_group.is_empty() {
                if !pressed_in_group.is_empty() && !permitted_additional.contains(logical) {
                    return false;
                }
                continue;
            }

            if exact_in_group.len() == group_codes.len() {
                if pressed_in_group.is_empty() || !pressed_in_group.is_subset(&exact_in_group) {
                    return false;
                }
            } else if pressed_in_group != exact_in_group {
                return false;
            }
        }
        true
    }

    fn modifiers_are_active(
        &self,
        pressed_modifier_key_codes: &BTreeSet<u16>,
        current_modifiers: ShortcutModifiers,
        permitted_additional: ShortcutModifiers,
    ) -> bool {
        if !current_modifiers.contains(self.modifiers) {
            return false;
        }
        match &self.exact_modifier_key_codes {
            Some(exact) => Self::exact_modifier_key_codes_match(
                pressed_modifier_key_codes,
                exact,
                permitted_additional,
            ),
            None => true,
        }
    }

    fn references_pressed_modifiers(
        &self,
        pressed_modifier_key_codes: &BTreeSet<u16>,
        current_modifiers: ShortcutModifiers,
        permitted_additional: ShortcutModifiers,
    ) -> bool {
        if let Some(exact) = &self.exact_modifier_key_codes {
            if !exact.is_disjoint(pressed_modifier_key_codes) {
                return true;
            }
            if !permitted_additional.is_empty() {
                let allowed = Self::exact_modifier_key_codes_preserving_sides(permitted_additional);
                if !allowed.is_disjoint(pressed_modifier_key_codes) {
                    return true;
                }
            }
        } else if !self.modifiers.is_disjoint(current_modifiers) {
            return true;
        }
        self.kind == ShortcutBindingKind::ModifierKey
            && pressed_modifier_key_codes.contains(&self.key_code)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShortcutConfiguration {
    pub hold: ShortcutBinding,
    pub toggle: ShortcutBinding,
    pub copy_again: ShortcutBinding,
    pub permitted_additional_exact_match_modifiers: ShortcutModifiers,
}

impl Default for ShortcutConfiguration {
    fn default() -> Self {
        Self {
            hold: ShortcutBinding::default_hold(),
            toggle: ShortcutBinding::default_toggle(),
            copy_again: ShortcutBinding::disabled(),
            permitted_additional_exact_match_modifiers: ShortcutModifiers::EMPTY,
        }
    }
}

impl ShortcutConfiguration {
    #[must_use]
    pub fn disabled() -> Self {
        Self {
            hold: ShortcutBinding::disabled(),
            toggle: ShortcutBinding::disabled(),
            copy_again: ShortcutBinding::disabled(),
            permitted_additional_exact_match_modifiers: ShortcutModifiers::EMPTY,
        }
    }

    fn all_bindings(&self) -> [&ShortcutBinding; 3] {
        [&self.hold, &self.toggle, &self.copy_again]
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ShortcutInputEvent {
    ModifierChanged {
        key_code: u16,
        is_down: bool,
    },
    ModifierSnapshot(BTreeSet<u16>),
    KeyChanged {
        key_code: u16,
        is_down: bool,
        is_repeat: bool,
    },
    BackendReset,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShortcutConsumeDecision {
    Consume,
    Passthrough,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ShortcutInputState {
    pub pressed_key_codes: BTreeSet<u16>,
    pub pressed_modifier_key_codes: BTreeSet<u16>,
    pub hold_is_active: bool,
    pub toggle_is_active: bool,
    pub copy_again_is_active: bool,
}

impl ShortcutInputState {
    #[must_use]
    pub fn current_modifiers(&self) -> ShortcutModifiers {
        ShortcutBinding::modifiers_for(&self.pressed_modifier_key_codes)
    }

    #[must_use]
    pub fn has_pressed_shortcut_inputs(&self, configuration: &ShortcutConfiguration) -> bool {
        let current_modifiers = self.current_modifiers();
        for binding in configuration.all_bindings() {
            if binding.kind == ShortcutBindingKind::Key
                && self.pressed_key_codes.contains(&binding.key_code)
            {
                return true;
            }
            if binding.references_pressed_modifiers(
                &self.pressed_modifier_key_codes,
                current_modifiers,
                configuration.permitted_additional_exact_match_modifiers,
            ) {
                return true;
            }
        }
        false
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShortcutMatchResult {
    pub state: ShortcutInputState,
    pub emitted_events: Vec<ShortcutEvent>,
    pub consume_decision: ShortcutConsumeDecision,
}

pub struct ShortcutMatcher;

impl ShortcutMatcher {
    #[must_use]
    pub fn reduce(
        state: ShortcutInputState,
        event: ShortcutInputEvent,
        configuration: &ShortcutConfiguration,
    ) -> ShortcutMatchResult {
        match event {
            ShortcutInputEvent::BackendReset => {
                let mut next = state;
                next.pressed_key_codes.clear();
                next.pressed_modifier_key_codes.clear();
                let emitted_events = Self::update_active_bindings(&mut next, configuration);
                ShortcutMatchResult {
                    state: next,
                    emitted_events,
                    consume_decision: ShortcutConsumeDecision::Passthrough,
                }
            }
            ShortcutInputEvent::ModifierSnapshot(pressed_modifier_key_codes) => {
                let mut next = state;
                next.pressed_modifier_key_codes = pressed_modifier_key_codes;
                let emitted_events = Self::update_active_bindings(&mut next, configuration);
                let consume_decision = if emitted_events.is_empty() {
                    ShortcutConsumeDecision::Passthrough
                } else {
                    ShortcutConsumeDecision::Consume
                };
                ShortcutMatchResult {
                    state: next,
                    emitted_events,
                    consume_decision,
                }
            }
            ShortcutInputEvent::ModifierChanged { key_code, is_down } => {
                let consume_before =
                    Self::should_consume_modifier_event(key_code, &state, configuration);
                let mut next = state;
                if is_down {
                    next.pressed_modifier_key_codes.insert(key_code);
                } else {
                    next.pressed_modifier_key_codes.remove(&key_code);
                }
                let consume_after =
                    Self::should_consume_modifier_event(key_code, &next, configuration);
                let emitted_events = Self::update_active_bindings(&mut next, configuration);
                ShortcutMatchResult {
                    state: next,
                    emitted_events,
                    consume_decision: if consume_before || consume_after {
                        ShortcutConsumeDecision::Consume
                    } else {
                        ShortcutConsumeDecision::Passthrough
                    },
                }
            }
            ShortcutInputEvent::KeyChanged {
                key_code,
                is_down,
                is_repeat,
            } => {
                let consume_before =
                    Self::should_consume_key_event(key_code, &state, configuration);
                if is_repeat {
                    return ShortcutMatchResult {
                        state,
                        emitted_events: Vec::new(),
                        consume_decision: if consume_before {
                            ShortcutConsumeDecision::Consume
                        } else {
                            ShortcutConsumeDecision::Passthrough
                        },
                    };
                }

                let mut next = state;
                if is_down {
                    next.pressed_key_codes.insert(key_code);
                } else {
                    next.pressed_key_codes.remove(&key_code);
                }

                let consume_after = Self::should_consume_key_event(key_code, &next, configuration);
                let mut emitted_events = Self::update_active_bindings(&mut next, configuration);
                if key_code == VK_ESCAPE && is_down {
                    emitted_events.push(ShortcutEvent::CancelRequested);
                }
                ShortcutMatchResult {
                    state: next,
                    emitted_events,
                    consume_decision: if consume_before || consume_after {
                        ShortcutConsumeDecision::Consume
                    } else {
                        ShortcutConsumeDecision::Passthrough
                    },
                }
            }
        }
    }

    fn update_active_bindings(
        state: &mut ShortcutInputState,
        configuration: &ShortcutConfiguration,
    ) -> Vec<ShortcutEvent> {
        let prev_hold = state.hold_is_active;
        let prev_toggle = state.toggle_is_active;
        let prev_copy_again = state.copy_again_is_active;

        state.hold_is_active = Self::binding_is_active(&configuration.hold, state, configuration);
        state.toggle_is_active =
            Self::binding_is_active(&configuration.toggle, state, configuration);
        state.copy_again_is_active =
            Self::binding_is_active(&configuration.copy_again, state, configuration);

        let mut activations: Vec<(ShortcutEvent, usize)> = Vec::new();
        let mut deactivations: Vec<(ShortcutEvent, usize)> = Vec::new();

        if !prev_hold && state.hold_is_active {
            activations.push((
                ShortcutEvent::HoldActivated,
                configuration.hold.specificity_score(),
            ));
        }
        if !prev_toggle && state.toggle_is_active {
            activations.push((
                ShortcutEvent::ToggleActivated,
                configuration.toggle.specificity_score(),
            ));
        }
        if !prev_copy_again && state.copy_again_is_active {
            activations.push((
                ShortcutEvent::CopyAgainTriggered,
                configuration.copy_again.specificity_score(),
            ));
        }
        if prev_hold && !state.hold_is_active {
            deactivations.push((
                ShortcutEvent::HoldDeactivated,
                configuration.hold.specificity_score(),
            ));
        }
        if prev_toggle && !state.toggle_is_active {
            deactivations.push((
                ShortcutEvent::ToggleDeactivated,
                configuration.toggle.specificity_score(),
            ));
        }

        activations.sort_by_key(|a| std::cmp::Reverse(a.1));
        deactivations.sort_by_key(|a| a.1);

        activations
            .into_iter()
            .map(|(ev, _)| ev)
            .chain(deactivations.into_iter().map(|(ev, _)| ev))
            .collect()
    }

    fn binding_is_active(
        binding: &ShortcutBinding,
        state: &ShortcutInputState,
        configuration: &ShortcutConfiguration,
    ) -> bool {
        if binding.is_disabled() {
            return false;
        }
        let active_modifiers = state.current_modifiers();
        if !binding.modifiers_are_active(
            &state.pressed_modifier_key_codes,
            active_modifiers,
            configuration.permitted_additional_exact_match_modifiers,
        ) {
            return false;
        }
        match binding.kind {
            ShortcutBindingKind::Disabled => false,
            ShortcutBindingKind::Key => state.pressed_key_codes.contains(&binding.key_code),
            ShortcutBindingKind::ModifierKey => {
                state.pressed_modifier_key_codes.contains(&binding.key_code)
            }
        }
    }

    fn should_consume_key_event(
        key_code: u16,
        state: &ShortcutInputState,
        configuration: &ShortcutConfiguration,
    ) -> bool {
        configuration.all_bindings().into_iter().any(|binding| {
            binding.kind == ShortcutBindingKind::Key
                && binding.key_code == key_code
                && Self::binding_is_active(binding, state, configuration)
        })
    }

    fn should_consume_modifier_event(
        key_code: u16,
        state: &ShortcutInputState,
        configuration: &ShortcutConfiguration,
    ) -> bool {
        configuration.all_bindings().into_iter().any(|binding| {
            !binding.is_disabled()
                && Self::modifier_event_affects(key_code, binding)
                && Self::binding_is_active(binding, state, configuration)
        })
    }

    fn modifier_event_affects(key_code: u16, binding: &ShortcutBinding) -> bool {
        if binding.key_code == key_code {
            return true;
        }
        if binding.exact_modifier_key_codes.is_some() {
            return ShortcutBinding::is_modifier_key_code(key_code);
        }
        ShortcutBinding::is_modifier_key_code(key_code)
            && ShortcutBinding::logical_modifier(key_code)
                .is_some_and(|logical| binding.modifiers.contains(logical))
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum DictationShortcutAction {
    Start(RecordingTriggerMode),
    Stop,
    SwitchedToToggle,
    /// A short hold-shortcut press ended; wait this many seconds for a latching second tap.
    AwaitDoubleTap(f64),
    /// User pressed Esc to abort any active recording or transcription.
    Cancel,
}

#[derive(Debug, Default)]
pub struct DictationShortcutSessionController {
    active_mode: Option<RecordingTriggerMode>,
    toggle_stop_armed: bool,
    hold_started_at: Option<f64>,
    awaiting_double_tap: bool,
    latched_by_double_tap: bool,
    hold_stop_armed: bool,
}

impl DictationShortcutSessionController {
    pub const DOUBLE_TAP_MAX_PRESS_DURATION_SECS: f64 = 0.3;
    pub const DOUBLE_TAP_WINDOW_SECS: f64 = 0.3;

    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    #[must_use]
    pub fn active_mode(&self) -> Option<RecordingTriggerMode> {
        self.active_mode
    }

    #[must_use]
    pub fn toggle_stop_armed(&self) -> bool {
        self.toggle_stop_armed
    }

    pub fn handle(
        &mut self,
        event: ShortcutEvent,
        is_transcribing: bool,
        double_tap_to_toggle_enabled: bool,
        now_secs: f64,
    ) -> Option<DictationShortcutAction> {
        if event == ShortcutEvent::CopyAgainTriggered {
            return None;
        }
        if event == ShortcutEvent::CancelRequested {
            if self.active_mode.is_some() || is_transcribing {
                self.reset();
                return Some(DictationShortcutAction::Cancel);
            }
            return None;
        }

        let Some(mode) = self.active_mode else {
            if is_transcribing {
                return None;
            }
            return match event {
                ShortcutEvent::ToggleActivated => {
                    self.active_mode = Some(RecordingTriggerMode::Toggle);
                    self.toggle_stop_armed = false;
                    Some(DictationShortcutAction::Start(RecordingTriggerMode::Toggle))
                }
                ShortcutEvent::HoldActivated => {
                    self.active_mode = Some(RecordingTriggerMode::Hold);
                    self.toggle_stop_armed = false;
                    self.hold_started_at = Some(now_secs);
                    Some(DictationShortcutAction::Start(RecordingTriggerMode::Hold))
                }
                ShortcutEvent::HoldDeactivated
                | ShortcutEvent::ToggleDeactivated
                | ShortcutEvent::CopyAgainTriggered
                | ShortcutEvent::CancelRequested => None,
            };
        };

        match mode {
            RecordingTriggerMode::Hold => match event {
                ShortcutEvent::ToggleActivated => {
                    self.force_toggle_mode();
                    Some(DictationShortcutAction::SwitchedToToggle)
                }
                ShortcutEvent::HoldDeactivated => {
                    if double_tap_to_toggle_enabled {
                        if let Some(started_at) = self.hold_started_at {
                            if now_secs - started_at <= Self::DOUBLE_TAP_MAX_PRESS_DURATION_SECS {
                                self.awaiting_double_tap = true;
                                return Some(DictationShortcutAction::AwaitDoubleTap(
                                    Self::DOUBLE_TAP_WINDOW_SECS,
                                ));
                            }
                        }
                    }
                    self.reset();
                    Some(DictationShortcutAction::Stop)
                }
                ShortcutEvent::HoldActivated => {
                    if !self.awaiting_double_tap {
                        return None;
                    }
                    self.force_toggle_mode();
                    self.latched_by_double_tap = true;
                    self.toggle_stop_armed = true;
                    Some(DictationShortcutAction::SwitchedToToggle)
                }
                ShortcutEvent::ToggleDeactivated
                | ShortcutEvent::CopyAgainTriggered
                | ShortcutEvent::CancelRequested => None,
            },
            RecordingTriggerMode::Toggle => match event {
                ShortcutEvent::ToggleDeactivated => {
                    self.toggle_stop_armed = true;
                    None
                }
                ShortcutEvent::ToggleActivated => {
                    if !self.toggle_stop_armed {
                        return None;
                    }
                    self.reset();
                    Some(DictationShortcutAction::Stop)
                }
                ShortcutEvent::HoldDeactivated => {
                    self.hold_stop_armed = self.latched_by_double_tap;
                    None
                }
                ShortcutEvent::HoldActivated => {
                    if !self.hold_stop_armed {
                        return None;
                    }
                    self.reset();
                    Some(DictationShortcutAction::Stop)
                }
                ShortcutEvent::CopyAgainTriggered | ShortcutEvent::CancelRequested => None,
            },
        }
    }

    pub fn handle_double_tap_timeout(&mut self) -> Option<DictationShortcutAction> {
        if !self.awaiting_double_tap {
            return None;
        }
        self.reset();
        Some(DictationShortcutAction::Stop)
    }

    pub fn begin_manual(&mut self, mode: RecordingTriggerMode) {
        self.reset();
        self.active_mode = Some(mode);
        self.toggle_stop_armed = mode == RecordingTriggerMode::Toggle;
    }

    pub fn force_toggle_mode(&mut self) {
        self.reset();
        self.active_mode = Some(RecordingTriggerMode::Toggle);
    }

    pub fn reset(&mut self) {
        self.active_mode = None;
        self.toggle_stop_armed = false;
        self.hold_started_at = None;
        self.awaiting_double_tap = false;
        self.latched_by_double_tap = false;
        self.hold_stop_armed = false;
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ShortcutCleanupPreference {
    #[default]
    Inherit,
    PreserveExactWording,
    Cleanup,
}

impl ShortcutCleanupPreference {
    #[must_use]
    pub fn parse(raw: Option<&str>) -> Self {
        match raw.map(str::trim) {
            Some("preserve_exact_wording" | "preserveExactWording") => Self::PreserveExactWording,
            Some("cleanup") => Self::Cleanup,
            _ => Self::Inherit,
        }
    }

    #[must_use]
    pub const fn resolve(self, global_preserve_exact_wording: bool) -> bool {
        match self {
            Self::Inherit => global_preserve_exact_wording,
            Self::PreserveExactWording => true,
            Self::Cleanup => false,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShortcutCleanupSessionOrigin {
    Menu,
    Shortcut(RecordingTriggerMode),
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct ShortcutCleanupSession {
    preserve_exact_wording: Option<bool>,
}

impl ShortcutCleanupSession {
    #[must_use]
    pub fn preserve_exact_wording(&self) -> Option<bool> {
        self.preserve_exact_wording
    }

    pub fn start(
        &mut self,
        origin: ShortcutCleanupSessionOrigin,
        global_preserve_exact_wording: bool,
        hold_preference: ShortcutCleanupPreference,
        toggle_preference: ShortcutCleanupPreference,
    ) -> bool {
        let effective = match origin {
            ShortcutCleanupSessionOrigin::Menu => global_preserve_exact_wording,
            ShortcutCleanupSessionOrigin::Shortcut(RecordingTriggerMode::Hold) => {
                hold_preference.resolve(global_preserve_exact_wording)
            }
            ShortcutCleanupSessionOrigin::Shortcut(RecordingTriggerMode::Toggle) => {
                toggle_preference.resolve(global_preserve_exact_wording)
            }
        };
        self.preserve_exact_wording = Some(effective);
        effective
    }

    pub fn reset(&mut self) {
        self.preserve_exact_wording = None;
    }
}

fn normalize_hotkey_token(raw: &str) -> String {
    raw.trim()
        .to_ascii_lowercase()
        .replace('_', "-")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join("-")
}

fn parse_side_specific_modifier_vk(token: &str) -> Option<u16> {
    match token {
        "right-ctrl" | "rctrl" | "rightctrl" | "right-control" => Some(VK_RCONTROL),
        "left-ctrl" | "lctrl" | "leftctrl" | "left-control" => Some(VK_LCONTROL),
        "right-alt" | "ralt" | "rightalt" | "right-menu" | "right-option" | "rightoption"
        | "ropt" | "rightopt" | "right-opt" => Some(VK_RMENU),
        "left-alt" | "lalt" | "leftalt" | "left-menu" | "left-option" | "leftoption" | "lopt"
        | "leftopt" | "left-opt" => Some(VK_LMENU),
        "right-shift" | "rshift" | "rightshift" => Some(VK_RSHIFT),
        "left-shift" | "lshift" | "leftshift" => Some(VK_LSHIFT),
        "right-win" | "rwin" | "rightwin" | "right-super" | "right-cmd" | "rightcmd" | "rcmd"
        | "right-command" | "rightcommand" => Some(VK_RWIN),
        "left-win" | "lwin" | "leftwin" | "left-super" | "left-cmd" | "leftcmd" | "lcmd"
        | "left-command" | "leftcommand" => Some(VK_LWIN),
        _ => None,
    }
}

fn parse_generic_modifier(token: &str) -> Option<ShortcutModifiers> {
    match token {
        "ctrl" | "control" => Some(ShortcutModifiers::CTRL),
        "alt" | "menu" | "option" | "opt" => Some(ShortcutModifiers::ALT),
        "shift" => Some(ShortcutModifiers::SHIFT),
        "win" | "super" | "meta" | "cmd" | "command" => Some(ShortcutModifiers::WIN),
        _ => None,
    }
}

fn parse_primary_key_vk(token: &str) -> Result<u16, YapError> {
    if let Some(hex_str) = token.strip_prefix("vk:") {
        let cleaned = hex_str
            .strip_prefix("0x")
            .or_else(|| hex_str.strip_prefix("0X"))
            .unwrap_or(hex_str);
        if cleaned.is_empty() {
            return Err(YapError::ConfigError(
                "Missing hex value after `vk:`".into(),
            ));
        }
        let vk = u16::from_str_radix(cleaned, 16).map_err(|_| {
            YapError::ConfigError(format!("Invalid hex virtual key code `{token}`"))
        })?;
        if vk == 0 || vk > 0xFE {
            return Err(YapError::ConfigError(format!(
                "Virtual key code `{token}` is out of valid Win32 range (0x01..=0xFE)"
            )));
        }
        if vk == VK_ESCAPE {
            return Err(YapError::ConfigError(
                "Esc (0x1B) is reserved for cancelling dictation".into(),
            ));
        }
        return Ok(vk);
    }

    if token == "esc" || token == "escape" {
        return Err(YapError::ConfigError(
            "Esc is reserved for cancelling dictation".into(),
        ));
    }

    if let Some(num_str) = token.strip_prefix('f') {
        if let Ok(num) = num_str.parse::<u16>() {
            if (1..=24).contains(&num) {
                return Ok(VK_F1 + (num - 1));
            }
        }
    }

    match token {
        "space" => return Ok(VK_SPACE),
        "capslock" | "caps-lock" | "caps" => return Ok(VK_CAPITAL),
        "pause" | "pause-break" => return Ok(VK_PAUSE),
        "scrolllock" | "scroll-lock" => return Ok(VK_SCROLL),
        "insert" | "ins" => return Ok(VK_INSERT),
        "grave" | "backtick" | "`" => return Ok(VK_OEM_3),
        _ => {}
    }

    if token.len() == 1 {
        let b = token.as_bytes()[0];
        if b.is_ascii_lowercase() {
            return Ok(u16::from(b.to_ascii_uppercase()));
        }
        if b.is_ascii_digit() {
            return Ok(u16::from(b));
        }
    }

    Err(YapError::ConfigError(format!(
        "Unrecognized hotkey key `{token}`. Examples: right-alt, right-shift, f5, ctrl+space, vk:0x74"
    )))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn set(codes: &[u16]) -> BTreeSet<u16> {
        codes.iter().copied().collect()
    }

    #[test]
    fn bare_right_ctrl_hold_lifecycle() {
        let config = ShortcutConfiguration {
            hold: ShortcutPreset::RightCtrl.binding(),
            toggle: ShortcutBinding::disabled(),
            ..ShortcutConfiguration::disabled()
        };
        let down = ShortcutMatcher::reduce(
            ShortcutInputState::default(),
            ShortcutInputEvent::ModifierChanged {
                key_code: VK_RCONTROL,
                is_down: true,
            },
            &config,
        );
        let up = ShortcutMatcher::reduce(
            down.state,
            ShortcutInputEvent::ModifierChanged {
                key_code: VK_RCONTROL,
                is_down: false,
            },
            &config,
        );
        assert_eq!(down.emitted_events, vec![ShortcutEvent::HoldActivated]);
        assert_eq!(down.consume_decision, ShortcutConsumeDecision::Consume);
        assert_eq!(up.emitted_events, vec![ShortcutEvent::HoldDeactivated]);
        assert_eq!(up.consume_decision, ShortcutConsumeDecision::Consume);
    }

    #[test]
    fn left_ctrl_does_not_trigger_right_ctrl_hold() {
        let config = ShortcutConfiguration {
            hold: ShortcutPreset::RightCtrl.binding(),
            toggle: ShortcutBinding::disabled(),
            ..ShortcutConfiguration::disabled()
        };
        let left = ShortcutMatcher::reduce(
            ShortcutInputState::default(),
            ShortcutInputEvent::ModifierChanged {
                key_code: VK_LCONTROL,
                is_down: true,
            },
            &config,
        );
        let right = ShortcutMatcher::reduce(
            ShortcutInputState::default(),
            ShortcutInputEvent::ModifierChanged {
                key_code: VK_RCONTROL,
                is_down: true,
            },
            &config,
        );
        assert!(left.emitted_events.is_empty());
        assert_eq!(right.emitted_events, vec![ShortcutEvent::HoldActivated]);
    }

    #[test]
    fn default_shortcut_specificity_ordering() {
        let config = ShortcutConfiguration::default();
        let hold_vk = config.hold.key_code;
        let win_down = ShortcutMatcher::reduce(
            ShortcutInputState::default(),
            ShortcutInputEvent::ModifierChanged {
                key_code: VK_LWIN,
                is_down: true,
            },
            &config,
        );
        let hold_down = ShortcutMatcher::reduce(
            win_down.state,
            ShortcutInputEvent::ModifierChanged {
                key_code: hold_vk,
                is_down: true,
            },
            &config,
        );
        let hold_up = ShortcutMatcher::reduce(
            hold_down.state,
            ShortcutInputEvent::ModifierChanged {
                key_code: hold_vk,
                is_down: false,
            },
            &config,
        );
        assert_eq!(
            hold_down.emitted_events,
            vec![ShortcutEvent::ToggleActivated, ShortcutEvent::HoldActivated]
        );
        assert_eq!(
            hold_up.emitted_events,
            vec![
                ShortcutEvent::HoldDeactivated,
                ShortcutEvent::ToggleDeactivated
            ]
        );
    }

    #[test]
    fn exact_modifier_matching_and_permitted_additional() {
        assert!(ShortcutBinding::exact_modifier_key_codes_match(
            &set(&[VK_RWIN]),
            &set(&[VK_LWIN, VK_RWIN]),
            ShortcutModifiers::EMPTY,
        ));
        assert!(ShortcutBinding::exact_modifier_key_codes_match(
            &set(&[VK_LWIN]),
            &set(&[VK_LWIN, VK_RWIN]),
            ShortcutModifiers::EMPTY,
        ));
        assert!(!ShortcutBinding::exact_modifier_key_codes_match(
            &set(&[VK_LWIN, VK_LSHIFT]),
            &set(&[VK_LWIN]),
            ShortcutModifiers::EMPTY,
        ));
        assert!(ShortcutBinding::exact_modifier_key_codes_match(
            &set(&[VK_LWIN, VK_LSHIFT]),
            &set(&[VK_LWIN]),
            ShortcutModifiers::SHIFT,
        ));
    }

    #[test]
    fn reducer_honors_exact_modifier_matching() {
        let binding = ShortcutBinding::new(
            VK_F5,
            "F5",
            ShortcutModifiers::WIN,
            ShortcutBindingKind::Key,
            None,
            Some(set(&[VK_LWIN])),
        );
        let cfg = ShortcutConfiguration {
            hold: binding.clone(),
            ..ShortcutConfiguration::disabled()
        };

        let rwin = ShortcutMatcher::reduce(
            ShortcutInputState::default(),
            ShortcutInputEvent::ModifierChanged {
                key_code: VK_RWIN,
                is_down: true,
            },
            &cfg,
        )
        .state;
        let rwin_key = ShortcutMatcher::reduce(
            rwin,
            ShortcutInputEvent::KeyChanged {
                key_code: VK_F5,
                is_down: true,
                is_repeat: false,
            },
            &cfg,
        );
        assert!(rwin_key.emitted_events.is_empty());

        let lwin = ShortcutMatcher::reduce(
            ShortcutInputState::default(),
            ShortcutInputEvent::ModifierChanged {
                key_code: VK_LWIN,
                is_down: true,
            },
            &cfg,
        )
        .state;
        let lwin_key = ShortcutMatcher::reduce(
            lwin.clone(),
            ShortcutInputEvent::KeyChanged {
                key_code: VK_F5,
                is_down: true,
                is_repeat: false,
            },
            &cfg,
        );
        assert_eq!(lwin_key.emitted_events, vec![ShortcutEvent::HoldActivated]);

        let shifted = ShortcutMatcher::reduce(
            lwin,
            ShortcutInputEvent::ModifierChanged {
                key_code: VK_LSHIFT,
                is_down: true,
            },
            &cfg,
        )
        .state;
        let shifted_key = ShortcutMatcher::reduce(
            shifted.clone(),
            ShortcutInputEvent::KeyChanged {
                key_code: VK_F5,
                is_down: true,
                is_repeat: false,
            },
            &cfg,
        );
        assert!(shifted_key.emitted_events.is_empty());

        let permitted_cfg = ShortcutConfiguration {
            hold: binding,
            permitted_additional_exact_match_modifiers: ShortcutModifiers::SHIFT,
            ..ShortcutConfiguration::disabled()
        };
        let permitted_key = ShortcutMatcher::reduce(
            shifted,
            ShortcutInputEvent::KeyChanged {
                key_code: VK_F5,
                is_down: true,
                is_repeat: false,
            },
            &permitted_cfg,
        );
        assert_eq!(
            permitted_key.emitted_events,
            vec![ShortcutEvent::HoldActivated]
        );
    }

    #[test]
    fn repeated_key_down_does_not_reactivate_and_paste_again_fires_leading_edge() {
        let f5 = ShortcutPreset::F5.binding();
        let hold_cfg = ShortcutConfiguration {
            hold: f5.clone(),
            ..ShortcutConfiguration::disabled()
        };
        let first = ShortcutMatcher::reduce(
            ShortcutInputState::default(),
            ShortcutInputEvent::KeyChanged {
                key_code: VK_F5,
                is_down: true,
                is_repeat: false,
            },
            &hold_cfg,
        );
        let repeat = ShortcutMatcher::reduce(
            first.state.clone(),
            ShortcutInputEvent::KeyChanged {
                key_code: VK_F5,
                is_down: true,
                is_repeat: true,
            },
            &hold_cfg,
        );
        assert_eq!(first.emitted_events, vec![ShortcutEvent::HoldActivated]);
        assert!(repeat.emitted_events.is_empty());
        assert_eq!(repeat.state, first.state);
        assert_eq!(repeat.consume_decision, ShortcutConsumeDecision::Consume);

        let copy_cfg = ShortcutConfiguration {
            copy_again: f5,
            ..ShortcutConfiguration::disabled()
        };
        let d1 = ShortcutMatcher::reduce(
            ShortcutInputState::default(),
            ShortcutInputEvent::KeyChanged {
                key_code: VK_F5,
                is_down: true,
                is_repeat: false,
            },
            &copy_cfg,
        );
        let rep = ShortcutMatcher::reduce(
            d1.state,
            ShortcutInputEvent::KeyChanged {
                key_code: VK_F5,
                is_down: true,
                is_repeat: true,
            },
            &copy_cfg,
        );
        let up = ShortcutMatcher::reduce(
            rep.state,
            ShortcutInputEvent::KeyChanged {
                key_code: VK_F5,
                is_down: false,
                is_repeat: false,
            },
            &copy_cfg,
        );
        let d2 = ShortcutMatcher::reduce(
            up.state,
            ShortcutInputEvent::KeyChanged {
                key_code: VK_F5,
                is_down: true,
                is_repeat: false,
            },
            &copy_cfg,
        );
        assert_eq!(d1.emitted_events, vec![ShortcutEvent::CopyAgainTriggered]);
        assert!(rep.emitted_events.is_empty());
        assert!(up.emitted_events.is_empty());
        assert_eq!(d2.emitted_events, vec![ShortcutEvent::CopyAgainTriggered]);
    }

    #[test]
    fn backend_reset_and_escape_key() {
        let config = ShortcutConfiguration::default();
        let win = ShortcutMatcher::reduce(
            ShortcutInputState::default(),
            ShortcutInputEvent::ModifierChanged {
                key_code: VK_LWIN,
                is_down: true,
            },
            &config,
        );
        let rctrl = ShortcutMatcher::reduce(
            win.state,
            ShortcutInputEvent::ModifierChanged {
                key_code: VK_RCONTROL,
                is_down: true,
            },
            &config,
        );
        let reset = ShortcutMatcher::reduce(rctrl.state, ShortcutInputEvent::BackendReset, &config);
        assert_eq!(
            reset.emitted_events,
            vec![
                ShortcutEvent::HoldDeactivated,
                ShortcutEvent::ToggleDeactivated
            ]
        );
        assert_eq!(reset.consume_decision, ShortcutConsumeDecision::Passthrough);
        assert!(reset.state.pressed_key_codes.is_empty());
        assert!(reset.state.pressed_modifier_key_codes.is_empty());

        let esc = ShortcutMatcher::reduce(
            ShortcutInputState::default(),
            ShortcutInputEvent::KeyChanged {
                key_code: VK_ESCAPE,
                is_down: true,
                is_repeat: false,
            },
            &config,
        );
        assert_eq!(esc.emitted_events, vec![ShortcutEvent::CancelRequested]);
        assert_eq!(esc.consume_decision, ShortcutConsumeDecision::Passthrough);
    }

    #[test]
    fn binding_migration_identity_and_conflict_detection() {
        let stored = ShortcutBinding::new(
            VK_F5,
            "F5",
            ShortcutModifiers::EMPTY,
            ShortcutBindingKind::Key,
            None,
            Some(set(&[999, VK_RMENU])),
        );
        let normalized = stored.normalized_for_storage_migration();
        assert_eq!(normalized.exact_modifier_key_codes, Some(set(&[VK_RMENU])));
        assert_eq!(normalized.modifiers, ShortcutModifiers::ALT);

        let a = ShortcutBinding::new(
            VK_F5,
            "F5",
            ShortcutModifiers::WIN.union(ShortcutModifiers::ALT),
            ShortcutBindingKind::Key,
            None,
            Some(set(&[VK_LWIN, VK_LMENU])),
        );
        let b = ShortcutBinding::new(
            VK_F5,
            "F5",
            ShortcutModifiers::ALT.union(ShortcutModifiers::WIN),
            ShortcutBindingKind::Key,
            None,
            Some(set(&[VK_LMENU, VK_LWIN])),
        );
        assert_eq!(a.id(), b.id());
        assert!(a.conflicts_with(&b));
        assert!(b.conflicts_with(&a));

        let different = ShortcutBinding::new(
            VK_F6,
            "F6",
            ShortcutModifiers::WIN.union(ShortcutModifiers::ALT),
            ShortcutBindingKind::Key,
            None,
            None,
        );
        assert!(!a.conflicts_with(&different));
        assert!(!a.conflicts_with(&ShortcutBinding::disabled()));
    }

    #[test]
    fn session_controller_hold_toggle_double_tap_and_escape_cancel() {
        let mut c = DictationShortcutSessionController::new();
        assert_eq!(
            c.handle(ShortcutEvent::HoldActivated, true, false, 0.0),
            None
        );
        assert_eq!(
            c.handle(ShortcutEvent::HoldActivated, false, false, 0.0),
            Some(DictationShortcutAction::Start(RecordingTriggerMode::Hold))
        );
        assert_eq!(
            c.handle(ShortcutEvent::HoldDeactivated, false, false, 0.1),
            Some(DictationShortcutAction::Stop)
        );
        assert_eq!(c.active_mode(), None);

        // Toggle lifecycle
        assert_eq!(
            c.handle(ShortcutEvent::ToggleActivated, false, false, 1.0),
            Some(DictationShortcutAction::Start(RecordingTriggerMode::Toggle))
        );
        assert_eq!(
            c.handle(ShortcutEvent::ToggleActivated, false, false, 1.1),
            None
        );
        assert_eq!(
            c.handle(ShortcutEvent::ToggleDeactivated, false, false, 1.2),
            None
        );
        assert!(c.toggle_stop_armed());
        assert_eq!(
            c.handle(ShortcutEvent::ToggleActivated, false, false, 1.3),
            Some(DictationShortcutAction::Stop)
        );

        // Manual toggle stops on first toggle press, ignores hold
        c.begin_manual(RecordingTriggerMode::Toggle);
        assert_eq!(
            c.handle(ShortcutEvent::HoldActivated, false, false, 2.0),
            None
        );
        assert_eq!(
            c.handle(ShortcutEvent::ToggleActivated, false, false, 2.1),
            Some(DictationShortcutAction::Stop)
        );

        // Double-tap latch within 300ms
        assert_eq!(
            c.handle(ShortcutEvent::HoldActivated, false, true, 10.0),
            Some(DictationShortcutAction::Start(RecordingTriggerMode::Hold))
        );
        assert_eq!(
            c.handle(ShortcutEvent::HoldDeactivated, false, true, 10.1),
            Some(DictationShortcutAction::AwaitDoubleTap(
                DictationShortcutSessionController::DOUBLE_TAP_WINDOW_SECS
            ))
        );
        assert_eq!(
            c.handle(ShortcutEvent::HoldActivated, false, true, 10.2),
            Some(DictationShortcutAction::SwitchedToToggle)
        );
        assert_eq!(c.active_mode(), Some(RecordingTriggerMode::Toggle));
        assert_eq!(c.handle_double_tap_timeout(), None);
        assert_eq!(
            c.handle(ShortcutEvent::HoldDeactivated, false, true, 10.3),
            None
        );
        assert_eq!(
            c.handle(ShortcutEvent::HoldActivated, false, true, 15.0),
            Some(DictationShortcutAction::Stop)
        );

        // Single tap expires
        assert_eq!(
            c.handle(ShortcutEvent::HoldActivated, false, true, 20.0),
            Some(DictationShortcutAction::Start(RecordingTriggerMode::Hold))
        );
        assert_eq!(
            c.handle(ShortcutEvent::HoldDeactivated, false, true, 20.1),
            Some(DictationShortcutAction::AwaitDoubleTap(0.3))
        );
        assert_eq!(
            c.handle_double_tap_timeout(),
            Some(DictationShortcutAction::Stop)
        );
        assert_eq!(c.handle_double_tap_timeout(), None);

        // Long hold stops immediately even when double-tap enabled
        assert_eq!(
            c.handle(ShortcutEvent::HoldActivated, false, true, 30.0),
            Some(DictationShortcutAction::Start(RecordingTriggerMode::Hold))
        );
        assert_eq!(
            c.handle(ShortcutEvent::HoldDeactivated, false, true, 31.0),
            Some(DictationShortcutAction::Stop)
        );

        // Esc cancels active recording AND cancels active transcription
        assert_eq!(
            c.handle(ShortcutEvent::HoldActivated, false, true, 40.0),
            Some(DictationShortcutAction::Start(RecordingTriggerMode::Hold))
        );
        assert_eq!(
            c.handle(ShortcutEvent::CancelRequested, false, true, 40.5),
            Some(DictationShortcutAction::Cancel)
        );
        assert_eq!(c.active_mode(), None);
        assert_eq!(
            c.handle(ShortcutEvent::CancelRequested, true, true, 41.0),
            Some(DictationShortcutAction::Cancel)
        );
        assert_eq!(
            c.handle(ShortcutEvent::CancelRequested, false, true, 41.5),
            None
        );
    }

    #[test]
    fn double_tap_modifier_chord_through_matcher() {
        let cfg = ShortcutConfiguration {
            hold: ShortcutBinding::new(
                VK_OEM_3,
                "`",
                ShortcutModifiers::ALT,
                ShortcutBindingKind::Key,
                None,
                None,
            ),
            ..ShortcutConfiguration::disabled()
        };
        let mut controller = DictationShortcutSessionController::new();
        let mut state = ShortcutInputState::default();
        let mut actions = Vec::new();
        let mut now = 0.0;

        let inputs = [
            ShortcutInputEvent::ModifierChanged {
                key_code: VK_LMENU,
                is_down: true,
            },
            ShortcutInputEvent::KeyChanged {
                key_code: VK_OEM_3,
                is_down: true,
                is_repeat: false,
            },
            ShortcutInputEvent::KeyChanged {
                key_code: VK_OEM_3,
                is_down: false,
                is_repeat: false,
            },
            ShortcutInputEvent::KeyChanged {
                key_code: VK_OEM_3,
                is_down: true,
                is_repeat: false,
            },
            ShortcutInputEvent::KeyChanged {
                key_code: VK_OEM_3,
                is_down: false,
                is_repeat: false,
            },
            ShortcutInputEvent::ModifierChanged {
                key_code: VK_LMENU,
                is_down: false,
            },
        ];

        for input in inputs {
            let res = ShortcutMatcher::reduce(state, input, &cfg);
            state = res.state;
            for ev in res.emitted_events {
                if let Some(action) = controller.handle(ev, false, true, now) {
                    actions.push(action);
                }
            }
            now += 0.1;
        }

        assert_eq!(
            actions,
            vec![
                DictationShortcutAction::Start(RecordingTriggerMode::Hold),
                DictationShortcutAction::AwaitDoubleTap(
                    DictationShortcutSessionController::DOUBLE_TAP_WINDOW_SECS
                ),
                DictationShortcutAction::SwitchedToToggle,
            ]
        );
        assert_eq!(controller.active_mode(), Some(RecordingTriggerMode::Toggle));
    }

    #[test]
    fn shortcut_cleanup_preference_and_session() {
        assert_eq!(
            ShortcutCleanupPreference::parse(None),
            ShortcutCleanupPreference::Inherit
        );
        assert_eq!(
            ShortcutCleanupPreference::parse(Some("invalid")),
            ShortcutCleanupPreference::Inherit
        );
        assert_eq!(
            ShortcutCleanupPreference::parse(Some("preserve_exact_wording")),
            ShortcutCleanupPreference::PreserveExactWording
        );
        assert_eq!(
            ShortcutCleanupPreference::parse(Some("cleanup")),
            ShortcutCleanupPreference::Cleanup
        );

        let mut session = ShortcutCleanupSession::default();
        assert!(session.start(
            ShortcutCleanupSessionOrigin::Shortcut(RecordingTriggerMode::Hold),
            false,
            ShortcutCleanupPreference::PreserveExactWording,
            ShortcutCleanupPreference::Cleanup,
        ));
        assert_eq!(session.preserve_exact_wording(), Some(true));

        assert!(!session.start(
            ShortcutCleanupSessionOrigin::Menu,
            false,
            ShortcutCleanupPreference::PreserveExactWording,
            ShortcutCleanupPreference::PreserveExactWording,
        ));
        session.reset();
        assert_eq!(session.preserve_exact_wording(), None);
    }

    #[test]
    fn parse_manual_hotkey_supports_modifiers_special_keys_combos_and_hex_vk() {
        let ralt = ShortcutBinding::parse_manual_hotkey("Right-Alt").unwrap();
        assert_eq!(ralt, ShortcutPreset::RightAlt.binding());
        let expected_ralt = if cfg!(target_os = "macos") {
            "Right Option"
        } else {
            "Right Alt"
        };
        assert_eq!(ralt.display_name(), expected_ralt);
        assert_eq!(ShortcutBinding::parse_manual_hotkey("ralt").unwrap(), ralt);

        let rshift = ShortcutBinding::parse_manual_hotkey("rshift").unwrap();
        assert_eq!(rshift, ShortcutPreset::RightShift.binding());

        let lctrl = ShortcutBinding::parse_manual_hotkey("left-ctrl").unwrap();
        assert_eq!(lctrl.key_code, VK_LCONTROL);
        assert_eq!(lctrl.kind, ShortcutBindingKind::ModifierKey);

        let f5 = ShortcutBinding::parse_manual_hotkey("f5").unwrap();
        assert_eq!(f5, ShortcutPreset::F5.binding());
        assert_eq!(
            ShortcutBinding::parse_manual_hotkey("F12")
                .unwrap()
                .key_code,
            VK_F12
        );
        assert_eq!(
            ShortcutBinding::parse_manual_hotkey("capslock")
                .unwrap()
                .key_code,
            VK_CAPITAL
        );
        assert_eq!(
            ShortcutBinding::parse_manual_hotkey("caps-lock")
                .unwrap()
                .key_code,
            VK_CAPITAL
        );
        assert_eq!(
            ShortcutBinding::parse_manual_hotkey("pause")
                .unwrap()
                .key_code,
            VK_PAUSE
        );
        assert_eq!(
            ShortcutBinding::parse_manual_hotkey("scroll-lock")
                .unwrap()
                .key_code,
            VK_SCROLL
        );
        assert_eq!(
            ShortcutBinding::parse_manual_hotkey("insert")
                .unwrap()
                .key_code,
            VK_INSERT
        );
        assert_eq!(
            ShortcutBinding::parse_manual_hotkey("backtick")
                .unwrap()
                .key_code,
            VK_OEM_3
        );
        assert_eq!(
            ShortcutBinding::parse_manual_hotkey("grave")
                .unwrap()
                .key_code,
            VK_OEM_3
        );
        assert_eq!(
            ShortcutBinding::parse_manual_hotkey("vk:0x74")
                .unwrap()
                .key_code,
            VK_F5
        );

        // Combos
        let ctrl_space = ShortcutBinding::parse_manual_hotkey("ctrl+space").unwrap();
        assert_eq!(ctrl_space, ShortcutPreset::CtrlSpace.binding());
        assert_eq!(ctrl_space.display_name(), "Ctrl + Space");

        let ctrl_shift_space =
            ShortcutBinding::parse_manual_hotkey("ctrl + shift + space").unwrap();
        assert_eq!(ctrl_shift_space.key_code, VK_SPACE);
        assert_eq!(
            ctrl_shift_space.modifiers,
            ShortcutModifiers::CTRL.union(ShortcutModifiers::SHIFT)
        );
        assert_eq!(ctrl_shift_space.exact_modifier_key_codes, None);

        let ctrl_alt_v = ShortcutBinding::parse_manual_hotkey("ctrl+alt+v").unwrap();
        assert_eq!(ctrl_alt_v.key_code, b'V' as u16);
        assert_eq!(
            ctrl_alt_v.modifiers,
            ShortcutModifiers::CTRL.union(ShortcutModifiers::ALT)
        );

        let rctrl_space = ShortcutBinding::parse_manual_hotkey("rctrl+space").unwrap();
        assert_eq!(rctrl_space.key_code, VK_SPACE);
        assert_eq!(rctrl_space.modifiers, ShortcutModifiers::CTRL);
        assert_eq!(
            rctrl_space.exact_modifier_key_codes,
            Some(set(&[VK_RCONTROL]))
        );

        // Side-specific combo matches only Right Ctrl + Space in matcher
        let cfg = ShortcutConfiguration {
            hold: rctrl_space,
            ..ShortcutConfiguration::disabled()
        };
        let lctrl_down = ShortcutMatcher::reduce(
            ShortcutInputState::default(),
            ShortcutInputEvent::ModifierChanged {
                key_code: VK_LCONTROL,
                is_down: true,
            },
            &cfg,
        )
        .state;
        let lctrl_sp = ShortcutMatcher::reduce(
            lctrl_down,
            ShortcutInputEvent::KeyChanged {
                key_code: VK_SPACE,
                is_down: true,
                is_repeat: false,
            },
            &cfg,
        );
        assert!(lctrl_sp.emitted_events.is_empty());

        let rctrl_down = ShortcutMatcher::reduce(
            ShortcutInputState::default(),
            ShortcutInputEvent::ModifierChanged {
                key_code: VK_RCONTROL,
                is_down: true,
            },
            &cfg,
        )
        .state;
        let rctrl_sp = ShortcutMatcher::reduce(
            rctrl_down,
            ShortcutInputEvent::KeyChanged {
                key_code: VK_SPACE,
                is_down: true,
                is_repeat: false,
            },
            &cfg,
        );
        assert_eq!(rctrl_sp.emitted_events, vec![ShortcutEvent::HoldActivated]);

        // Invalid specs rejected cleanly
        for bad in [
            "",
            "   ",
            "ctrl+",
            "+space",
            "ctrl",
            "esc",
            "vk:0x1b",
            "unknownkey",
            "vk:zzzz",
        ] {
            assert!(
                ShortcutBinding::parse_manual_hotkey(bad).is_err(),
                "expected error for invalid hotkey spec `{bad}`"
            );
        }
    }

    #[test]
    fn from_recorded_key_builds_readable_bindings() {
        let ralt = ShortcutBinding::from_recorded_key(VK_RMENU, ShortcutModifiers::EMPTY, None);
        assert_eq!(ralt, ShortcutPreset::RightAlt.binding());
        let expected_ralt = if cfg!(target_os = "macos") {
            "Right Option"
        } else {
            "Right Alt"
        };
        assert_eq!(ralt.display_name(), expected_ralt);

        // Even if caller included Right Alt's own modifier mask during key recording
        let ralt_with_self = ShortcutBinding::from_recorded_key(
            VK_RMENU,
            ShortcutModifiers::ALT,
            Some(set(&[VK_RMENU])),
        );
        assert_eq!(ralt_with_self.kind, ShortcutBindingKind::ModifierKey);
        assert_eq!(ralt_with_self.modifiers, ShortcutModifiers::EMPTY);
        assert_eq!(ralt_with_self.display_name(), expected_ralt);

        let f23 = ShortcutBinding::from_recorded_key(
            VK_F23,
            ShortcutModifiers::WIN.union(ShortcutModifiers::SHIFT),
            None,
        );
        assert_eq!(f23.key_display, "F23");
        let expected_f23 = if cfg!(target_os = "macos") {
            "Cmd + Shift + F23"
        } else {
            "Win + Shift + F23"
        };
        assert_eq!(f23.display_name(), expected_f23);

        let custom_vk = ShortcutBinding::from_recorded_key(0xE9, ShortcutModifiers::EMPTY, None);
        assert_eq!(custom_vk.key_display, "VK 0xE9");
        assert_eq!(ShortcutPreset::laptop_presets().len(), 5);
    }

    #[test]
    fn parses_macos_option_and_cmd_hotkey_aliases() {
        let ropt = ShortcutBinding::parse_manual_hotkey("right-option").unwrap();
        assert_eq!(ropt.key_code, VK_RMENU);
        assert_eq!(ropt.preset, Some(ShortcutPreset::RightAlt));

        let ropt_short = ShortcutBinding::parse_manual_hotkey("ropt").unwrap();
        assert_eq!(ropt_short.key_code, VK_RMENU);

        let cmd_space = ShortcutBinding::parse_manual_hotkey("cmd+space").unwrap();
        assert_eq!(cmd_space.key_code, VK_SPACE);
        assert_eq!(cmd_space.modifiers, ShortcutModifiers::WIN);
        assert_eq!(cmd_space.kind, ShortcutBindingKind::Key);

        let rcmd_f5 = ShortcutBinding::parse_manual_hotkey("right-cmd+f5").unwrap();
        assert_eq!(rcmd_f5.key_code, VK_F5);
        assert!(rcmd_f5.modifiers.contains(ShortcutModifiers::WIN));
        assert_eq!(
            rcmd_f5.exact_modifier_key_codes.as_ref().unwrap(),
            &set(&[VK_RWIN])
        );
    }
}
