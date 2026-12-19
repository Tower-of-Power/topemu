// SPDX-License-Identifier: MPL-2.0
//! ADR-0006 §1.6 / Q19 Hardcore eligibility allowlist for hosted third-party cores.
//!
//! Hosted libretro cores start with an **empty** Hardcore allowlist. An exact
//! `(core_name, core_version, console_id)` entry is required to approve Hardcore
//! mode; absence from any denylist (including `rcheevos`'s `rc_libretro` table)
//! never establishes approval. Frontends layer `rc_libretro` denylist and
//! disallowed-option checks **in addition**, never instead.

use std::borrow::Cow;

/// One explicitly approved `(core_name, core_version, console_id)` tuple for
/// Hardcore `RetroAchievements` on a hosted third-party libretro core.
#[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd, Hash)]
pub struct HostedCoreAllowlistEntry {
    pub core_name: Cow<'static, str>,
    pub core_version: Cow<'static, str>,
    pub console_id: u32,
}

impl HostedCoreAllowlistEntry {
    /// Construct an entry from owned or static strings.
    #[must_use]
    pub fn new(
        core_name: impl Into<Cow<'static, str>>,
        core_version: impl Into<Cow<'static, str>>,
        console_id: u32,
    ) -> Self {
        Self {
            core_name: core_name.into(),
            core_version: core_version.into(),
            console_id,
        }
    }

    /// Construct a compile-time allowlist entry from static string slices.
    #[must_use]
    pub const fn borrowed(
        core_name: &'static str,
        core_version: &'static str,
        console_id: u32,
    ) -> Self {
        Self {
            core_name: Cow::Borrowed(core_name),
            core_version: Cow::Borrowed(core_version),
            console_id,
        }
    }
}

/// Empty-by-default Hardcore allowlist for hosted third-party libretro cores
/// (ADR-0006 §1.6, Q19).
///
/// This type stays 100% pure Rust with no dependency on `top-rcheevos` or
/// `top-achievements`.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct HostedCoreEligibility {
    allowlist: Vec<HostedCoreAllowlistEntry>,
}

impl HostedCoreEligibility {
    /// Q19: the default Hardcore allowlist for hosted third-party cores is empty.
    pub const DEFAULT_ALLOWLIST: &'static [HostedCoreAllowlistEntry] = &[];

    /// Create a policy initialized from [`Self::DEFAULT_ALLOWLIST`] (empty).
    #[must_use]
    pub fn new() -> Self {
        Self {
            allowlist: Self::DEFAULT_ALLOWLIST.to_vec(),
        }
    }

    /// Create a policy containing the provided explicit allowlist entries.
    #[must_use]
    pub fn from_entries(entries: impl IntoIterator<Item = HostedCoreAllowlistEntry>) -> Self {
        let mut policy = Self::new();
        for entry in entries {
            policy.allow(entry);
        }
        policy
    }

    /// Add an explicit allowlist entry (duplicates are ignored).
    pub fn allow(&mut self, entry: HostedCoreAllowlistEntry) {
        if !self.allowlist.contains(&entry) {
            self.allowlist.push(entry);
        }
    }

    /// Read-only view of all explicitly allowed entries.
    #[must_use]
    pub fn entries(&self) -> &[HostedCoreAllowlistEntry] {
        &self.allowlist
    }

    /// Returns `true` if no hosted cores are allowlisted.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.allowlist.is_empty()
    }

    /// Returns `true` only when `(core_name, core_version, console_id)` matches
    /// an explicit entry in this allowlist.
    ///
    /// Empty core names, empty versions, and unknown console ID (`0`) are
    /// always refused.
    #[must_use]
    pub fn is_hardcore_eligible(
        &self,
        core_name: &str,
        core_version: &str,
        console_id: u32,
    ) -> bool {
        if core_name.is_empty() || core_version.is_empty() || console_id == 0 {
            return false;
        }
        self.allowlist.iter().any(|entry| {
            entry.console_id == console_id
                && entry.core_name == core_name
                && entry.core_version == core_version
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_allowlist_is_empty_and_refuses_all() {
        assert!(HostedCoreEligibility::DEFAULT_ALLOWLIST.is_empty());
        let policy = HostedCoreEligibility::new();
        assert!(policy.is_empty());
        assert!(!policy.is_hardcore_eligible("TopEmu", "0.1.0", 1));
        assert!(!policy.is_hardcore_eligible("Genesis Plus GX", "1.7.4", 1));
        assert!(!policy.is_hardcore_eligible("", "", 0));
        assert_eq!(policy, HostedCoreEligibility::default());
    }

    #[test]
    fn explicit_entry_matches_exact_tuple_only() {
        let mut policy = HostedCoreEligibility::new();
        let entry = HostedCoreAllowlistEntry::borrowed("Example Core", "1.2.3", 1);
        policy.allow(entry);

        assert!(!policy.is_empty());
        assert!(policy.is_hardcore_eligible("Example Core", "1.2.3", 1));
        // Mismatched name, version, or console ID must be refused.
        assert!(!policy.is_hardcore_eligible("Other Core", "1.2.3", 1));
        assert!(!policy.is_hardcore_eligible("Example Core", "1.2.4", 1));
        assert!(!policy.is_hardcore_eligible("Example Core", "1.2.3", 9));
        // Empty identifiers and console ID 0 are always refused.
        assert!(!policy.is_hardcore_eligible("", "1.2.3", 1));
        assert!(!policy.is_hardcore_eligible("Example Core", "", 1));
        assert!(!policy.is_hardcore_eligible("Example Core", "1.2.3", 0));
    }

    #[test]
    fn allow_deduplicates_and_from_entries_populates() {
        let a = HostedCoreAllowlistEntry::new("Core A", "1.0.0", 11);
        let b = HostedCoreAllowlistEntry::new(String::from("Core B"), String::from("2.0.0"), 15);
        let policy = HostedCoreEligibility::from_entries([a.clone(), a, b]);
        assert_eq!(policy.entries().len(), 2);
        assert!(policy.is_hardcore_eligible("Core A", "1.0.0", 11));
        assert!(policy.is_hardcore_eligible("Core B", "2.0.0", 15));
        assert!(!policy.is_hardcore_eligible("Core A", "1.0.0", 15));
    }
}
