// SPDX-License-Identifier: MPL-2.0
//! Hardcore / Softcore eligibility allowlist (ADR-0005 §10, ADR-0006 §1.6 &
//! Q19, ADR-0022 §5).
//!
//! Native approved builds require an active-entry list with neither
//! [`EnhancementClass::MachineAltering`] nor
//! [`EnhancementClass::InformedPresentation`]. Hosted third-party libretro
//! cores start with an **empty** allowlist (ADR-0006 Q19); `rc_libretro`
//! denylist checks are layered in addition, never instead, because
//! `rc_libretro_is_system_allowed` returns allowed for empty or unknown names.

use top_host_api::achievements::AchievementConsole;
use top_host_api::{
    EnhancementClass, IntegrityClaim, refused_class,
    wire::{Entry, EntryKind},
};
use top_rcheevos::libretro;

use crate::media::ContentIdentity;

/// Explicit allowlist entry for a hosted third-party libretro core
/// (ADR-0006 Q19).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct HostedCoreAllowlistEntry {
    /// Core `library_name` reported by libretro system info.
    pub library_name: String,
    /// Verified build identifier for the core binary.
    pub build_id: String,
    /// Target `RetroAchievements` console.
    pub console: AchievementConsole,
}

/// Metadata describing a hosted third-party libretro core session.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct HostedCoreInfo {
    /// Core `library_name` reported by libretro system info.
    pub library_name: String,
    /// Build identifier for the loaded core binary.
    pub build_id: String,
    /// Active core option `(key, value)` pairs checked against `rc_libretro`.
    pub settings: Vec<(String, String)>,
}

/// Inputs evaluated by [`EligibilityPolicy::evaluate`].
#[derive(Clone, Debug)]
pub struct EligibilityRequest<'a> {
    /// Build identifier for the active native core (or frontend bundle).
    pub build_id: &'a str,
    /// `RetroAchievements` console ID, or `None` for unsupported systems such
    /// as Mega LD / `LaserActive`.
    pub console: Option<AchievementConsole>,
    /// Resolved content identity metadata (ADR-0005 §10.5).
    pub content: &'a ContentIdentity,
    /// Active-entry list of the session that will run, as the runtime's
    /// `inspect` hands it out.
    pub entries: &'a [Entry],
    /// Why the host refuses Hardcore for this launch (cheats, rewind, an open
    /// debugger), or `None`. The session does not know these.
    pub hardcore_blocker: Option<&'a str>,
    /// Present when running a hosted third-party libretro core.
    pub hosted_core: Option<&'a HostedCoreInfo>,
}

/// Outcome of an eligibility evaluation.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum EligibilityDecision {
    /// Both Hardcore and Softcore modes are permitted.
    HardcoreAllowed,
    /// Hardcore is refused with a human-readable reason; Softcore remains
    /// permitted.
    SoftcoreOnly {
        /// Human-readable reason Hardcore was refused.
        reason: String,
    },
    /// Neither Hardcore nor Softcore achievement sets may be loaded.
    Disabled {
        /// Human-readable reason achievements are disabled.
        reason: String,
    },
}

impl EligibilityDecision {
    /// Returns `true` if Hardcore mode is permitted.
    #[must_use]
    pub const fn hardcore_allowed(&self) -> bool {
        matches!(self, Self::HardcoreAllowed)
    }

    /// Returns `true` if Softcore mode is permitted.
    #[must_use]
    pub const fn softcore_allowed(&self) -> bool {
        matches!(self, Self::HardcoreAllowed | Self::SoftcoreOnly { .. })
    }

    /// Returns the refusal reason when Hardcore is not allowed.
    #[must_use]
    pub fn reason(&self) -> Option<&str> {
        match self {
            Self::HardcoreAllowed => None,
            Self::SoftcoreOnly { reason } | Self::Disabled { reason } => Some(reason.as_str()),
        }
    }
}

/// Allowlist policy deciding whether a session qualifies for Hardcore,
/// Softcore-only, or disabled achievements.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct EligibilityPolicy {
    /// Approved native `TopEmu` core build identifiers.
    pub approved_native_builds: Vec<String>,
    /// Approved third-party hosted libretro cores (starts empty per ADR-0006
    /// Q19).
    pub approved_hosted_cores: Vec<HostedCoreAllowlistEntry>,
    /// Whether Hardcore mode may run on builds pending `RAdmin` approval
    /// (ADR-0022 §5; defaults to `false`).
    pub allow_hardcore_in_unapproved_release: bool,
}

impl EligibilityPolicy {
    /// Creates a policy with an empty hosted-core allowlist (ADR-0006 Q19) and
    /// Hardcore gated off pending `RAdmin` approval (ADR-0022 §5).
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds a native build identifier to the allowlist.
    #[must_use]
    pub fn with_native_build(mut self, build_id: impl Into<String>) -> Self {
        self.approved_native_builds.push(build_id.into());
        self
    }

    /// Adds an explicit hosted-core entry to the ADR-0006 Q19 allowlist.
    #[must_use]
    pub fn with_hosted_core(mut self, entry: HostedCoreAllowlistEntry) -> Self {
        self.approved_hosted_cores.push(entry);
        self
    }

    /// Enables or disables the pre-approval Hardcore release gate.
    #[must_use]
    pub fn with_release_approval(mut self, approved: bool) -> Self {
        self.allow_hardcore_in_unapproved_release = approved;
        self
    }

    /// Evaluates eligibility for `request`.
    ///
    /// Hacks at their registry default are classified as
    /// [`EnhancementClass::Configuration`] and remain admissible; hacks
    /// switched away from default are [`EnhancementClass::MachineAltering`]
    /// rows of `request.entries`, and [`refused_class`] refuses them for Hardcore per ADR-0005 §§8.1–8.2, §10.3.
    #[must_use]
    pub fn evaluate(&self, request: &EligibilityRequest<'_>) -> EligibilityDecision {
        let Some(console) = request.console else {
            return EligibilityDecision::Disabled {
                reason: "system has no supported RetroAchievements console ID".to_owned(),
            };
        };

        if request.content.is_virtual_or_patched && !request.content.has_resolved_bytes {
            return EligibilityDecision::Disabled {
                reason: "virtual or patched content has no resolved bytes to hash".to_owned(),
            };
        }

        if let Some(reason) = request.hardcore_blocker {
            return EligibilityDecision::SoftcoreOnly {
                reason: reason.to_owned(),
            };
        }

        if let Some(class) = refused_class(IntegrityClaim::Hardcore, request.entries) {
            return EligibilityDecision::SoftcoreOnly {
                reason: if class == EnhancementClass::InformedPresentation {
                    "informed presentation enhancement is active (ADR-0005 §10.3)"
                } else {
                    "machine-altering enhancement is active (ADR-0005 §10.3)"
                }
                .to_owned(),
            };
        }

        if let Some(hosted) = request.hosted_core {
            return self.evaluate_hosted(hosted, console, request.entries);
        }

        if request.build_id.is_empty()
            || !self
                .approved_native_builds
                .iter()
                .any(|id| id == request.build_id)
        {
            return EligibilityDecision::SoftcoreOnly {
                reason: format!(
                    "native core build '{}' is not on the Hardcore allowlist",
                    request.build_id
                ),
            };
        }

        if !self.allow_hardcore_in_unapproved_release {
            return EligibilityDecision::SoftcoreOnly {
                reason:
                    "Hardcore mode is disabled pending RetroAchievements approval (ADR-0022 §5)"
                        .to_owned(),
            };
        }

        EligibilityDecision::HardcoreAllowed
    }

    fn evaluate_hosted(
        &self,
        hosted: &HostedCoreInfo,
        console: AchievementConsole,
        entries: &[Entry],
    ) -> EligibilityDecision {
        // ADR-0006 Q19: absence from rc_libretro's denylist is never approval.
        // Require an explicit allowlist entry first.
        let listed = self.approved_hosted_cores.iter().any(|entry| {
            entry.library_name == hosted.library_name
                && entry.build_id == hosted.build_id
                && entry.console == console
        });
        if !listed {
            return EligibilityDecision::SoftcoreOnly {
                reason: format!(
                    "hosted core '{}' build '{}' is not on the ADR-0006 Q19 Hardcore allowlist",
                    hosted.library_name, hosted.build_id
                ),
            };
        }

        // Layer rcheevos's built-in denylist checks on top of the allowlist.
        match libretro::is_system_allowed(&hosted.library_name, console.console_id()) {
            Ok(true) => {}
            Ok(false) => {
                return EligibilityDecision::SoftcoreOnly {
                    reason: format!(
                        "hosted core '{}' is disallowed for console {} by rcheevos",
                        hosted.library_name,
                        console.console_id()
                    ),
                };
            }
            Err(_) => {
                return EligibilityDecision::SoftcoreOnly {
                    reason: "hosted core library name contains an interior NUL byte".to_owned(),
                };
            }
        }

        let listed = entries
            .iter()
            .filter(|entry| entry.kind == EntryKind::Option)
            .map(|entry| (&entry.id, &entry.value));
        let settings = hosted.settings.iter().map(|(key, value)| (key, value));
        for (setting, value) in settings.chain(listed) {
            match libretro::is_setting_allowed(
                &hosted.library_name,
                console.console_id(),
                setting,
                value,
            ) {
                Ok(true) => {}
                Ok(false) => {
                    return EligibilityDecision::SoftcoreOnly {
                        reason: format!(
                            "hosted core setting '{setting}={value}' is disallowed in Hardcore mode"
                        ),
                    };
                }
                Err(_) => {
                    return EligibilityDecision::SoftcoreOnly {
                        reason: format!(
                            "hosted core setting '{setting}' contains an invalid NUL byte"
                        ),
                    };
                }
            }
        }

        if !self.allow_hardcore_in_unapproved_release {
            return EligibilityDecision::SoftcoreOnly {
                reason:
                    "Hardcore mode is disabled pending RetroAchievements approval (ADR-0022 §5)"
                        .to_owned(),
            };
        }

        EligibilityDecision::HardcoreAllowed
    }
}
