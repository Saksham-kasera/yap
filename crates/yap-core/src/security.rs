//! Phase 7 production-grade security, RBAC, feature-flag, health-check, and update models.
//!
//! Privacy invariants:
//! - Never holds API keys, tokens, transcripts, or user PII.
//! - Feature flags can NEVER force-enable opt-in privacy features (`uia_context_enabled`).
//! - RBAC roles match the Cloudflare Workers backend matrix 1:1.

use serde::{Deserialize, Serialize};

use crate::config::SemanticVersion;
use crate::identity::APP_NAME;

/// Role-based access control (RBAC) roles shared between Yap Desktop and the Cloudflare backend.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, Default,
)]
#[serde(rename_all = "snake_case")]
pub enum UserRole {
    /// Read-only diagnostics, flags, and profile status.
    Viewer,
    /// Default least-privilege user role: manages own API keys and runs standard dictation.
    #[default]
    Member,
    /// Extended dictation capabilities (high-accuracy models & Edit Mode).
    Pro,
    /// Full administrative access (flags, role assignment, metadata audit logs).
    Admin,
}

impl UserRole {
    /// Numeric rank used for `min_role` feature-flag gating.
    #[must_use]
    pub const fn rank(self) -> u8 {
        match self {
            Self::Viewer => 0,
            Self::Member => 1,
            Self::Pro => 2,
            Self::Admin => 3,
        }
    }

    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Viewer => "viewer",
            Self::Member => "member",
            Self::Pro => "pro",
            Self::Admin => "admin",
        }
    }

    #[must_use]
    pub fn has_permission(self, permission: Permission) -> bool {
        match permission {
            Permission::HealthRead | Permission::FlagsRead | Permission::ProfileRead => true,
            Permission::KeysManageOwn
            | Permission::DictateStt
            | Permission::DictateCleanup
            | Permission::ProfileDeleteOwn => self.rank() >= Self::Member.rank(),
            Permission::DictateHighAccuracy | Permission::DictateEditMode => {
                self.rank() >= Self::Pro.rank()
            }
            Permission::FlagsWrite
            | Permission::UsersList
            | Permission::UsersSetRole
            | Permission::AuditRead => self == Self::Admin,
        }
    }
}

/// Fine-grained backend/desktop permissions enforced by RBAC.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Permission {
    HealthRead,
    FlagsRead,
    ProfileRead,
    KeysManageOwn,
    DictateStt,
    DictateCleanup,
    ProfileDeleteOwn,
    DictateHighAccuracy,
    DictateEditMode,
    FlagsWrite,
    UsersList,
    UsersSetRole,
    AuditRead,
}

fn default_true() -> bool {
    true
}

/// Feature flags controlling staged rollouts and kill-switches.
///
/// Safety invariant: `uia_context_opt_in` defaults to `false` and remote flags
/// can NEVER force-enable a user's local `AppConfig::uia_context_enabled` setting.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct FeatureFlags {
    #[serde(default = "default_true")]
    pub cloud_proxy: bool,
    #[serde(default = "default_true")]
    pub edit_mode: bool,
    #[serde(default = "default_true")]
    pub voice_routing: bool,
    #[serde(default = "default_true")]
    pub offline_stt: bool,
    #[serde(default = "default_true")]
    pub hinglish_to_english: bool,
    /// Strictly `false` by default — gates only whether the opt-in UI toggle is permitted.
    #[serde(default)]
    pub uia_context_opt_in: bool,
    #[serde(default = "default_true")]
    pub auto_update_check: bool,
}

impl Default for FeatureFlags {
    fn default() -> Self {
        Self {
            cloud_proxy: true,
            edit_mode: true,
            voice_routing: true,
            offline_stt: true,
            hinglish_to_english: true,
            uia_context_opt_in: false,
            auto_update_check: true,
        }
    }
}

impl FeatureFlags {
    /// Applies remote kill-switches safely while preserving local privacy invariants.
    ///
    /// Remote flags may turn features off or allow opt-in availability, never silently
    /// enable privacy-sensitive local toggles (`AppConfig::uia_context_enabled`).
    pub fn merge_remote_safely(&mut self, remote: &Self) {
        self.cloud_proxy = remote.cloud_proxy;
        self.edit_mode = remote.edit_mode;
        self.voice_routing = remote.voice_routing;
        self.offline_stt = remote.offline_stt;
        self.hinglish_to_english = remote.hinglish_to_english;
        // Remote can only restrict `uia_context_opt_in` unless already explicitly allowed locally.
        self.uia_context_opt_in = self.uia_context_opt_in && remote.uia_context_opt_in;
        self.auto_update_check = remote.auto_update_check;
    }
}

/// Health state for an individual subsystem or overall daemon report.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ComponentStatus {
    Ok,
    Degraded,
    Unavailable,
}

/// Non-sensitive status entry for a single subsystem.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ComponentHealth {
    pub name: String,
    pub status: ComponentStatus,
    pub detail: String,
}

/// Structured, secret-free desktop health report (returned by `--health` and `get_health_status`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HealthReport {
    pub status: ComponentStatus,
    pub app_name: String,
    pub version: String,
    pub components: Vec<ComponentHealth>,
}

impl HealthReport {
    /// Builds a `HealthReport` and derives aggregate status (`Unavailable` > `Degraded` > `Ok`).
    #[must_use]
    pub fn from_components(version: impl Into<String>, components: Vec<ComponentHealth>) -> Self {
        let status = if components
            .iter()
            .any(|c| c.status == ComponentStatus::Unavailable)
        {
            ComponentStatus::Unavailable
        } else if components
            .iter()
            .any(|c| c.status == ComponentStatus::Degraded)
        {
            ComponentStatus::Degraded
        } else {
            ComponentStatus::Ok
        };

        Self {
            status,
            app_name: APP_NAME.to_owned(),
            version: version.into(),
            components,
        }
    }
}

/// Result of an on-demand SemVer release update check.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpdateCheckResult {
    pub current_version: String,
    pub latest_version: String,
    pub update_available: bool,
    pub release_url: Option<String>,
}

/// Compares `current` against `latest_tag` using strict SemVer precedence.
///
/// Returns `None` if either version string is invalid.
#[must_use]
pub fn compare_release_version(
    current: &str,
    latest_tag: &str,
    release_url: Option<String>,
) -> Option<UpdateCheckResult> {
    let cur = SemanticVersion::parse(current)?;
    let latest = SemanticVersion::parse(latest_tag)?;
    let clean_current = current.trim().trim_start_matches(['v', 'V']).to_owned();
    let clean_latest = latest_tag.trim().trim_start_matches(['v', 'V']).to_owned();

    Some(UpdateCheckResult {
        current_version: clean_current,
        latest_version: clean_latest,
        update_available: latest > cur,
        release_url,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rbac_permission_matrix_enforces_least_privilege() {
        assert!(UserRole::Viewer.has_permission(Permission::HealthRead));
        assert!(UserRole::Viewer.has_permission(Permission::FlagsRead));
        assert!(UserRole::Viewer.has_permission(Permission::ProfileRead));
        assert!(!UserRole::Viewer.has_permission(Permission::DictateStt));
        assert!(!UserRole::Viewer.has_permission(Permission::KeysManageOwn));
        assert!(!UserRole::Viewer.has_permission(Permission::FlagsWrite));

        assert!(UserRole::Member.has_permission(Permission::KeysManageOwn));
        assert!(UserRole::Member.has_permission(Permission::DictateStt));
        assert!(UserRole::Member.has_permission(Permission::DictateCleanup));
        assert!(UserRole::Member.has_permission(Permission::ProfileDeleteOwn));
        assert!(!UserRole::Member.has_permission(Permission::DictateHighAccuracy));
        assert!(!UserRole::Member.has_permission(Permission::DictateEditMode));
        assert!(!UserRole::Member.has_permission(Permission::UsersList));

        assert!(UserRole::Pro.has_permission(Permission::DictateHighAccuracy));
        assert!(UserRole::Pro.has_permission(Permission::DictateEditMode));
        assert!(!UserRole::Pro.has_permission(Permission::FlagsWrite));
        assert!(!UserRole::Pro.has_permission(Permission::AuditRead));

        for perm in [
            Permission::HealthRead,
            Permission::FlagsRead,
            Permission::ProfileRead,
            Permission::KeysManageOwn,
            Permission::DictateStt,
            Permission::DictateCleanup,
            Permission::ProfileDeleteOwn,
            Permission::DictateHighAccuracy,
            Permission::DictateEditMode,
            Permission::FlagsWrite,
            Permission::UsersList,
            Permission::UsersSetRole,
            Permission::AuditRead,
        ] {
            assert!(
                UserRole::Admin.has_permission(perm),
                "admin must have {perm:?}"
            );
        }
    }

    #[test]
    fn feature_flags_default_safely_and_never_force_enable_uia() {
        let mut flags = FeatureFlags::default();
        assert!(flags.cloud_proxy);
        assert!(flags.edit_mode);
        assert!(flags.voice_routing);
        assert!(flags.offline_stt);
        assert!(flags.hinglish_to_english);
        assert!(!flags.uia_context_opt_in);
        assert!(flags.auto_update_check);

        let remote = FeatureFlags {
            cloud_proxy: false,
            uia_context_opt_in: true,
            ..FeatureFlags::default()
        };
        flags.merge_remote_safely(&remote);
        assert!(!flags.cloud_proxy);
        assert!(
            !flags.uia_context_opt_in,
            "remote flags must never force-enable uia_context_opt_in"
        );

        let legacy: FeatureFlags = serde_json::from_str("{}").unwrap();
        assert!(!legacy.uia_context_opt_in);
        assert!(legacy.auto_update_check);
    }

    #[test]
    fn health_report_aggregates_worst_component_status() {
        let ok_report = HealthReport::from_components(
            "0.1.0",
            vec![
                ComponentHealth {
                    name: "mic".into(),
                    status: ComponentStatus::Ok,
                    detail: "1 device".into(),
                },
                ComponentHealth {
                    name: "db".into(),
                    status: ComponentStatus::Ok,
                    detail: "ready".into(),
                },
            ],
        );
        assert_eq!(ok_report.status, ComponentStatus::Ok);
        assert_eq!(ok_report.app_name, APP_NAME);

        let degraded = HealthReport::from_components(
            "0.1.0",
            vec![
                ComponentHealth {
                    name: "mic".into(),
                    status: ComponentStatus::Ok,
                    detail: "1 device".into(),
                },
                ComponentHealth {
                    name: "credential_manager".into(),
                    status: ComponentStatus::Degraded,
                    detail: "key not configured".into(),
                },
            ],
        );
        assert_eq!(degraded.status, ComponentStatus::Degraded);

        let unavailable = HealthReport::from_components(
            "0.1.0",
            vec![
                ComponentHealth {
                    name: "credential_manager".into(),
                    status: ComponentStatus::Degraded,
                    detail: "key not configured".into(),
                },
                ComponentHealth {
                    name: "mic".into(),
                    status: ComponentStatus::Unavailable,
                    detail: "no microphone".into(),
                },
            ],
        );
        assert_eq!(unavailable.status, ComponentStatus::Unavailable);
    }

    #[test]
    fn compare_release_version_uses_strict_semver() {
        let newer = compare_release_version(
            "0.1.0",
            "v0.2.0",
            Some("https://github.com/Saksham-kasera/yap/releases/tag/v0.2.0".into()),
        )
        .unwrap();
        assert!(newer.update_available);
        assert_eq!(newer.current_version, "0.1.0");
        assert_eq!(newer.latest_version, "0.2.0");

        let same = compare_release_version("0.1.0", "0.1.0", None).unwrap();
        assert!(!same.update_available);

        let prerelease = compare_release_version("1.0.0", "v1.0.0-rc.1", None).unwrap();
        assert!(!prerelease.update_available);

        assert_eq!(
            compare_release_version("0.1.0", "not-a-version", None),
            None
        );
    }
}
