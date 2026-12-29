// SPDX-License-Identifier: MPL-2.0
use super::{FamilyCommand, TestDoubleCommand, TestDoubleProbeExt};
use crate::{
    AddressSpace, DebugError, LastWriter, Probe, Register, Rule, RuleId, SourceId, StepUnit, Time,
    WorkspaceCommand,
};
use alloc::vec::Vec;

/// The methods [`Probe`] requires, all refused: these tests only use extensions.
macro_rules! refuse_required_methods {
    () => {
        fn set_rule(&mut self, _rule: Rule) -> Result<RuleId, DebugError> {
            Err(DebugError::Unsupported)
        }

        fn clear_rule(&mut self, _id: RuleId) -> Result<(), DebugError> {
            Err(DebugError::Unsupported)
        }

        fn step(&mut self, _unit: StepUnit) -> Result<RuleId, DebugError> {
            Err(DebugError::Unsupported)
        }

        fn pause(&mut self) -> Result<Time, DebugError> {
            Err(DebugError::Unsupported)
        }

        fn peek(
            &self,
            _space: AddressSpace,
            _address: u64,
            _out: &mut [u8],
        ) -> Result<(), DebugError> {
            Err(DebugError::Unsupported)
        }

        fn registers(&self, _master: SourceId) -> Result<Vec<Register>, DebugError> {
            Err(DebugError::Unsupported)
        }

        fn last_writer(
            &self,
            _storage: AddressSpace,
            _offset: u64,
        ) -> Result<LastWriter, DebugError> {
            Err(DebugError::Unsupported)
        }

        fn write(
            &mut self,
            _space: AddressSpace,
            _address: u64,
            _lanes: u8,
            _value: u64,
            _at: Time,
        ) -> Result<(), DebugError> {
            Err(DebugError::Unsupported)
        }
    };
}

struct Bare;

impl Probe for Bare {
    refuse_required_methods!();
}

#[derive(Default)]
struct Session {
    level: u8,
}

impl Probe for Session {
    refuse_required_methods!();

    fn test_double_ext(&self) -> Option<&dyn TestDoubleProbeExt> {
        Some(self)
    }

    fn test_double_ext_mut(&mut self) -> Option<&mut dyn TestDoubleProbeExt> {
        Some(self)
    }
}

impl TestDoubleProbeExt for Session {
    fn level(&self) -> u8 {
        self.level
    }

    fn set_level(&mut self, level: u8) -> Result<(), DebugError> {
        if level > 9 {
            return Err(DebugError::Refused);
        }
        self.level = level;
        Ok(())
    }
}

const fn set(level: u8) -> FamilyCommand {
    FamilyCommand::TestDouble(TestDoubleCommand::SetLevel(level))
}

const fn edit(level: u8) -> FamilyCommand {
    FamilyCommand::TestDouble(TestDoubleCommand::EditLevel(level))
}

#[test]
fn legacy_probe_has_no_physical_evidence() {
    let mut bare = Bare;
    let probe: &dyn Probe = &bare;
    assert!(probe.physical_evidence().is_none());
    assert!(probe.transfer_provenance().is_none());
    let probe_mut: &mut dyn Probe = &mut bare;
    assert!(probe_mut.transfer_provenance_mut().is_none());
}

#[test]
fn a_probe_without_the_extension_is_unsupported() {
    let probe: &mut dyn Probe = &mut Bare;
    assert!(probe.gamecom_ext().is_none());
    assert!(probe.gamecom_ext_mut().is_none());
    assert!(probe.jag_ext().is_none());
    assert!(probe.jag_ext_mut().is_none());
    assert!(probe.marty_ext().is_none());
    assert!(probe.marty_ext_mut().is_none());
    assert!(probe.saturn_ext().is_none());
    assert!(probe.saturn_ext_mut().is_none());
    assert!(probe.wswan_ext().is_none());
    assert!(probe.wswan_ext_mut().is_none());
    assert!(probe.test_double_ext().is_none());
    assert_eq!(set(1).apply(probe), Err(DebugError::Unsupported));
    assert_eq!(
        WorkspaceCommand::Family(set(1)).apply(probe),
        Err(DebugError::Unsupported)
    );
}

#[test]
fn an_implemented_extension_is_reached_through_dyn_probe() {
    let mut session = Session::default();
    let probe: &mut dyn Probe = &mut session;
    assert_eq!(set(3).apply(probe), Ok(()));
    assert_eq!(WorkspaceCommand::Family(edit(4)).apply(probe), Ok(()));
    assert_eq!(set(10).apply(probe), Err(DebugError::Refused));

    let probe: &dyn Probe = &session;
    let extension = probe.test_double_ext().expect("the session implements it");
    assert_eq!(extension.level(), 4);
    // The supertrait keeps shared capabilities reachable from family code.
    assert_eq!(extension.profiler_enabled(), None);
    assert!(probe.gamecom_ext().is_none());
    assert!(probe.jag_ext().is_none());
    assert!(probe.saturn_ext().is_none());
}

#[test]
fn requires_pause_delegates_to_the_family_command() {
    for (command, expected) in [(set(1), false), (edit(1), true)] {
        assert_eq!(command.requires_pause(), expected);
        assert_eq!(WorkspaceCommand::Family(command).requires_pause(), expected);
    }
}
