// SPDX-License-Identifier: MPL-2.0
//! Execution evidence and admission (ADR-0076 §§3–4).
//!
//! A family still checks its firmware, media, boot, epoch and state schema.
//! The existing Jaguar, 3DO, 32X and 32X CD codecs bind their schedules
//! in the native machine fingerprint. Keep those published bytes intact.
//! For a new schedule, bind [`schedule_digest`] in that fingerprint before
//! allowing the first cut. Never hash the selected label.

use alloc::vec;
use sha2::{Digest, Sha256};
use top_host_api::{
    CoreSession, DebugError, EnhancementClass, ExecutionIdentity, ExecutionReport, IntegrityClaim,
    StateError, entry_list, refused_class,
    wire::{Entry, EntryKind},
};

pub const EXACT_REQUIRED: &str = "This claim requires a live session running Exact.";
pub const SETTINGS_REFUSED: &str = "An active setting is incompatible with this claim.";

/// Keep the reason typed across driver and family error boundaries.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ClaimRefusal {
    ExactRequired,
    Settings,
}

impl ClaimRefusal {
    #[must_use]
    pub const fn reason(self) -> &'static str {
        match self {
            Self::ExactRequired => EXACT_REQUIRED,
            Self::Settings => SETTINGS_REFUSED,
        }
    }
}

impl From<ClaimRefusal> for DebugError {
    fn from(refusal: ClaimRefusal) -> Self {
        Self::IntegrityOption(refusal.reason())
    }
}

/// Canonical schedule evidence. Absence preserves the existing Exact law.
/// Length prefixes separate variable-sized parameters and table names.
#[must_use]
pub fn schedule_digest(identity: &ExecutionIdentity) -> Option<[u8; 32]> {
    let ExecutionIdentity::Scheduled {
        tag,
        version,
        parameters,
        data,
    } = identity
    else {
        return None;
    };
    let mut hash = Sha256::new();
    hash.update(b"topemu/execution/v1");
    hash.update((tag.len() as u64).to_be_bytes());
    hash.update(tag.as_bytes());
    hash.update(version.to_be_bytes());
    hash.update((parameters.len() as u64).to_be_bytes());
    hash.update(parameters);
    hash.update((data.len() as u64).to_be_bytes());
    for row in data {
        hash.update((row.key.len() as u64).to_be_bytes());
        hash.update(row.key.as_bytes());
        hash.update(row.version.to_be_bytes());
        hash.update(row.sha256);
    }
    Some(hash.finalize().into())
}

/// Binding configuration for the movie and the host's active-entry list.
/// A Proved-only switch adds no entry in either position.
#[must_use]
pub fn schedule_entry(identity: &ExecutionIdentity) -> Option<Entry> {
    Some(Entry {
        id: "execution.schedule".into(),
        kind: EntryKind::Option,
        class: EnhancementClass::Configuration,
        value: identity.tag().into(),
        default: false,
        digests: vec![schedule_digest(identity)?],
    })
}

/// Check at entry and again when dispatching a claim. This check grants no
/// authority of its own. The service and family can still refuse.
///
/// # Errors
/// Missing evidence, a non-Exact seat or a disallowed active entry.
pub fn admit_claim(
    report: Option<&ExecutionReport>,
    claim: IntegrityClaim,
    entries: &[Entry],
) -> Result<(), ClaimRefusal> {
    if report != Some(&ExecutionReport::EXACT) {
        return Err(ClaimRefusal::ExactRequired);
    }
    if refused_class(claim, entries).is_some() {
        return Err(ClaimRefusal::Settings);
    }
    Ok(())
}

/// Native claim entry, before losing any debugger or rewind state. The runtime
/// additionally checks the full list including the host's rows.
pub(crate) fn check_session(
    session: &mut dyn CoreSession,
    claim: IntegrityClaim,
) -> Result<(), ClaimRefusal> {
    let report = session.execution();
    let mut integrity = session.integrity();
    let options = session.options();
    for def in options.schema() {
        if !integrity.options.iter().any(|(key, _)| *key == def.key)
            && let Some(value) = options.value(&def.key)
        {
            integrity.options.push((def.key.clone(), value.into()));
        }
    }
    let entries = entry_list(options.schema(), &integrity);
    admit_claim(report.as_ref(), claim, &entries)
}

/// Some families turn off prediction on entry. Stage only the depth so the
/// option list and the family's integrity report both describe that state.
/// On refusal restore it. The caller drops prediction and rewind buffers
/// only after all checks have succeeded.
pub(crate) fn admit_without_run_ahead<S: CoreSession>(
    session: &mut S,
    claim: IntegrityClaim,
    depth: fn(&mut S) -> &mut Option<core::num::NonZeroU8>,
) -> Result<(), ClaimRefusal> {
    let previous = depth(session).take();
    check_session(session, claim).inspect_err(|_| *depth(session) = previous)
}

/// The execution part of a restore or checked replay. The ordinary codec
/// still validates all other evidence before committing the load.
///
/// # Errors
/// The schedule or a frozen input differs, or one side supplied no evidence.
pub fn check_identity(
    live: Option<&ExecutionReport>,
    required: Option<&ExecutionIdentity>,
) -> Result<(), StateError> {
    let (Some(live), Some(required)) = (live.filter(|r| r.valid()), required) else {
        return Err(StateError::IncompatibleOption(
            "Missing execution identity. Use the original build.",
        ));
    };
    if live.identity != *required {
        return Err(StateError::IncompatibleOption(required.tag()));
    }
    Ok(())
}

/// Evidence exchanged before the first peer input or rollback. The family
/// supplies its complete cold identity, including media, firmware and options.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PeerEvidence<I> {
    pub machine: I,
    pub execution: ExecutionReport,
    pub initial_durable: [u8; 32],
    pub initial_state: top_state::StateHash,
}

impl<I: Eq> PeerEvidence<I> {
    /// Compare one remote peer with the admitted local machine. A ranked peer
    /// must itself select Exact, even when both machines have the same law.
    ///
    /// # Errors
    /// Missing peer, different evidence or a non-Exact ranked participant.
    pub fn check(&self, peer: Option<&Self>, ranked: bool) -> Result<(), StateError> {
        let peer = peer.ok_or(StateError::IncompatibleOption(
            "Missing opening evidence. Use the same build on all peers.",
        ))?;
        check_identity(Some(&self.execution), Some(&peer.execution.identity))?;
        if !peer.execution.valid()
            || self.machine != peer.machine
            || self.initial_durable != peer.initial_durable
            || self.initial_state != peer.initial_state
        {
            return Err(StateError::Incompatible);
        }
        if ranked
            && [self, peer]
                .iter()
                .any(|side| side.execution != ExecutionReport::EXACT)
        {
            return Err(StateError::Refused);
        }
        Ok(())
    }
}

/// The published "*-play" tags still bind the same schedules. Their known
/// timing approximations qualify them only for the Fast selection.
pub(crate) fn fast_report(tag: &'static str, version: u32, parameters: &[u8]) -> ExecutionReport {
    ExecutionReport {
        selected: top_host_api::ExecutionProfile::Fast,
        identity: ExecutionIdentity::Scheduled {
            tag,
            version,
            parameters: parameters.to_vec(),
            data: alloc::vec::Vec::new(),
        },
    }
}

pub(crate) fn fast_alternative(
    report: ExecutionReport,
    differences: &'static [&'static str],
) -> top_host_api::ExecutionAlternative {
    top_host_api::ExecutionAlternative {
        report,
        saving: "execution-fast-saving",
        differences,
    }
}

#[cfg(test)]
mod tests {
    use top_host_api::{
        ExecutionData, ExecutionProfile,
        IntegrityClaim::{Hardcore, Ranked, Verify},
    };

    use super::*;

    fn scheduled(selected: ExecutionProfile, digest: u8) -> ExecutionReport {
        ExecutionReport {
            selected,
            identity: ExecutionIdentity::Scheduled {
                tag: "fixture-schedule",
                version: 3,
                parameters: vec![64, 1],
                data: vec![ExecutionData {
                    key: "timings",
                    version: 5,
                    sha256: [digest; 32],
                }],
            },
        }
    }

    fn opening(execution: ExecutionReport) -> PeerEvidence<u32> {
        PeerEvidence {
            machine: 3,
            execution,
            initial_durable: [7; 32],
            initial_state: 12,
        }
    }

    #[test]
    fn execution_admission_distinguishes_selection_from_identity() {
        let exact = ExecutionReport::EXACT;
        let proved = ExecutionReport {
            selected: ExecutionProfile::Play,
            identity: ExecutionIdentity::Exact,
        };
        let play = scheduled(ExecutionProfile::Play, 1);
        let fast = scheduled(ExecutionProfile::Fast, 2);
        let reports = [&exact, &proved, &play, &fast];
        for &report in &reports {
            let local = opening(report.clone());
            assert!(report.valid());
            assert!(local.check(None, false).is_err());
            assert!(check_identity(Some(report), None).is_err());
            assert!(check_identity(None, Some(&report.identity)).is_err());
            for claim in [Hardcore, Ranked, Verify] {
                assert_eq!(
                    admit_claim(Some(report), claim, &[]).is_ok(),
                    report == &exact
                );
                assert_eq!(
                    admit_claim(None, claim, &[]),
                    Err(ClaimRefusal::ExactRequired)
                );
                let cheat = top_host_api::cheat_entry(0, "test".into());
                let expected = if report == &exact {
                    ClaimRefusal::Settings
                } else {
                    ClaimRefusal::ExactRequired
                };
                assert_eq!(admit_claim(Some(report), claim, &[cheat]), Err(expected));
            }
            for &other in &reports {
                let peer = opening(other.clone());
                let same = report.identity == other.identity;
                assert_eq!(
                    check_identity(Some(report), Some(&other.identity)).is_ok(),
                    same
                );
                assert_eq!(local.check(Some(&peer), false).is_ok(), same);
                assert_eq!(
                    local.check(Some(&peer), true).is_ok(),
                    report == &exact && other == &exact
                );
            }
        }
        assert_eq!(schedule_entry(&proved.identity), None);
    }

    #[test]
    fn a_changed_table_under_the_same_label_refuses_before_input() {
        let local = opening(scheduled(ExecutionProfile::Play, 8));
        let changed = opening(scheduled(ExecutionProfile::Play, 9));
        let identity = &local.execution.identity;
        assert_ne!(
            schedule_digest(identity),
            schedule_digest(&changed.execution.identity)
        );
        assert!(check_identity(Some(&changed.execution), Some(identity)).is_err());
        for peer in [
            changed,
            PeerEvidence {
                machine: 4,
                ..local.clone()
            },
            PeerEvidence {
                initial_durable: [8; 32],
                ..local.clone()
            },
            PeerEvidence {
                initial_state: 13,
                ..local.clone()
            },
        ] {
            assert!(local.check(Some(&peer), false).is_err());
        }
        for change in 0..5 {
            let mut other = identity.clone();
            let ExecutionIdentity::Scheduled {
                version,
                parameters,
                data,
                ..
            } = &mut other
            else {
                unreachable!()
            };
            match change {
                0 => *version += 1,
                1 => parameters.push(0),
                2 => data[0].version += 1,
                3 => data[0].key = "different",
                _ => data.clear(),
            }
            assert_ne!(schedule_digest(identity), schedule_digest(&other));
        }
    }

    #[test]
    fn malformed_execution_reports_cannot_claim_or_restore() {
        let mut duplicate = scheduled(ExecutionProfile::Play, 0);
        if let ExecutionIdentity::Scheduled { data, .. } = &mut duplicate.identity {
            data.push(data[0].clone());
        }
        for report in [
            duplicate,
            scheduled(ExecutionProfile::Exact, 0),
            fast_report("exact", 1, &[]),
            fast_report("", 1, &[]),
            ExecutionReport {
                selected: ExecutionProfile::Fast,
                identity: ExecutionIdentity::Exact,
            },
        ] {
            assert!(!report.valid());
            assert!(check_identity(Some(&report), Some(&report.identity)).is_err());
            assert!(admit_claim(Some(&report), Verify, &[]).is_err());
        }
    }
}
