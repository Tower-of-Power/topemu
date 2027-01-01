// SPDX-License-Identifier: MPL-2.0
//! The one list for launch, Settings and slowdown suggestions (ADR-0076 §1).

use top_families::{DeclaredProfile, System};
use top_host_api::ExecutionProfile;

/// The declared constructors are available unless this machine has a
/// narrower hardware constraint. There is no separate desktop allow-list.
#[must_use]
pub const fn launch_limit(system: System) -> ExecutionProfile {
    match system.info().execution_profiles.last() {
        Some(DeclaredProfile::Fast) => ExecutionProfile::Fast,
        Some(DeclaredProfile::Play) => ExecutionProfile::Play,
        Some(DeclaredProfile::Exact) | None => ExecutionProfile::Exact,
    }
}

/// The limit of one game, or of the settings that all games of a system share.
/// Boards of one system can have fewer choices than the system declares.
#[must_use]
pub fn game_limit(system: System, game: Option<&str>) -> ExecutionProfile {
    system
        .family()
        .and_then(crate::family::runtime)
        .and_then(|runtime| runtime.profile_limit(game))
        .unwrap_or_else(|| launch_limit(system))
}

/// Map every declared variant explicitly. A board may only remove a suffix.
#[must_use]
pub fn profiles(system: System, ceiling: ExecutionProfile) -> Vec<ExecutionProfile> {
    map_profiles(system.info().execution_profiles, ceiling)
}

fn map_profiles(declared: &[DeclaredProfile], ceiling: ExecutionProfile) -> Vec<ExecutionProfile> {
    declared
        .iter()
        .map(|profile| match profile {
            DeclaredProfile::Exact => ExecutionProfile::Exact,
            DeclaredProfile::Play => ExecutionProfile::Play,
            DeclaredProfile::Fast => ExecutionProfile::Fast,
        })
        .take_while(|profile| match ceiling {
            ExecutionProfile::Exact => *profile == ExecutionProfile::Exact,
            ExecutionProfile::Play => *profile != ExecutionProfile::Fast,
            ExecutionProfile::Fast => true,
        })
        .collect()
}

/// Shared by the system and content layers of the config file.
#[must_use]
pub fn profile_key(system: System) -> String {
    format!("execution_profile.{}", system.info().key)
}

/// An explicit launch request must be available on this hardware. In
/// particular it must never silently launch a different profile.
#[must_use]
pub fn requested(system: System, ceiling: ExecutionProfile, key: &str) -> Option<ExecutionProfile> {
    profiles(system, ceiling)
        .into_iter()
        .find(|profile| profile.key() == key)
}

#[cfg(test)]
mod tests {
    use super::*;
    use ExecutionProfile::{Exact, Fast, Play};

    #[test]
    fn hardware_limits_only_remove_a_suffix() {
        let full = [
            DeclaredProfile::Exact,
            DeclaredProfile::Play,
            DeclaredProfile::Fast,
        ];
        assert_eq!(map_profiles(&full, Exact), [Exact]);
        assert_eq!(map_profiles(&full, Play), [Exact, Play]);
        assert_eq!(map_profiles(&full, Fast), [Exact, Play, Fast]);
        assert_eq!(map_profiles(&full[..2], Fast), [Exact, Play]);
        assert_eq!(map_profiles(&full[..1], Play), [Exact]);
    }

    #[test]
    fn every_system_and_listed_board_can_narrow_its_choices() {
        for &system in System::ROWS {
            let all = profiles(system, Fast);
            assert_eq!(all.len(), system.info().execution_profiles.len());
            assert_eq!(profiles(system, launch_limit(system)), all);
            let limited = all.strip_suffix(&[Fast]).unwrap_or(&all);
            assert_eq!(profiles(system, Play), limited);
            assert_eq!(profiles(system, Exact), [Exact]);
        }
    }
}
