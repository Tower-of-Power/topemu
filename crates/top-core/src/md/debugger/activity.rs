// SPDX-License-Identifier: MPL-2.0
use super::{Md, MdMachine};
use crate::md::MdPass;
use crate::{
    AddressRegister, Composition, Exec, Execution, IssuedAccess, MasterActivity, Play,
    RegisterChange, System, TableKind,
};
use core::num::NonZeroU32;
use top_bus::{Apply, Event, Flow, InputKind, Observer, ProbeEvent, RecordPhase};
use top_state::Slot;
use top_time::Time;

#[derive(Default)]
struct Edge([MasterActivity; 2]);

// The ordinary policies inherit the empty hook. Their compiled CPU loops
// do not snapshot registers or allocate an activity journal.
impl Exec for Edge {
    fn calendar_policy_id(&self) -> Option<core::any::TypeId> {
        Some(core::any::TypeId::of::<Self>())
    }
    type Obs = Self;
    const STEPPED: bool = true;

    fn observer(&mut self) -> Option<&mut Self> {
        Some(self)
    }
    fn table_kind(&self) -> TableKind {
        TableKind::Exact
    }
    fn steps(&self) -> NonZeroU32 {
        NonZeroU32::MIN
    }
    fn stopping(&self) -> bool {
        false
    }
    fn resumed(&self, _: &ProbeEvent) -> bool {
        false
    }
    fn activity(&mut self, master: u8) -> Option<&mut MasterActivity> {
        self.0.get_mut(usize::from(master))
    }
}

impl Observer for Edge {
    type Reason = ();
    const ENABLED: bool = true;

    fn apply(&mut self, _: u16, _: &Apply) {}

    fn event(&mut self, master: u8, event: &Event) {
        if let Event::Cycle {
            addr,
            kind,
            request,
            effect,
            ..
        } = *event
            && request == effect
            && let Some(activity) = self.0.get_mut(usize::from(master))
        {
            activity.access = Some(IssuedAccess {
                address: addr,
                kind,
                pending: false,
            });
        }
    }

    fn probe(&mut self, event: &ProbeEvent, _: bool) -> Flow<()> {
        if Self::ENABLED {
            let ProbeEvent::Accept {
                master,
                kind: InputKind::Interrupt,
                ..
            } = *event
            else {
                return Flow::Continue;
            };
            self.0[usize::from(master)].interrupt_accepted = true;
        }
        Flow::Continue
    }
}

impl System<Md> {
    /// Only on a hit: inspect the two adjacent canonical cuts. Keep the
    /// accepted pass, including its output and observer state, intact.
    pub(super) fn edge_activity(
        &mut self,
        from: u64,
        cut: Time,
        entry: &mut Slot<MdMachine>,
        saved: &mut Slot<MdMachine>,
    ) -> Result<[MasterActivity; 2], top_state::StateError> {
        self.save(saved)?;
        let output = self
            .access(&crate::md::OWNER_KEY)
            .with_auxiliary(|m| m.replace_output(None));
        self.access(&crate::md::OWNER_KEY).restore_recovery(entry)?;
        let edge = cut.edge - 1;
        if from < edge {
            Md::run(
                self.access(&crate::md::OWNER_KEY)
                    .begin_pass()
                    .machine_mut(),
                &mut Execution::new(&mut Play, edge, Md::table(TableKind::Fast)),
                from,
            );
        }
        let mut trace = Edge::default();
        Md::run(
            self.access(&crate::md::OWNER_KEY)
                .begin_pass()
                .machine_mut(),
            &mut Execution::new(&mut trace, cut.edge, Md::table(TableKind::Exact)),
            edge,
        );
        let mut activity = trace.0;
        self.access(&crate::md::OWNER_KEY).restore_recovery(saved)?;
        self.access(&crate::md::OWNER_KEY)
            .with_auxiliary(|m| m.replace_output(output));
        for (tx, activity) in self
            .machine()
            .island
            .board
            .state
            .transactions
            .iter()
            .zip(&mut activity)
        {
            let req = tx.req();
            if tx.phase() != RecordPhase::Idle && req.request.edge == edge {
                activity.access = Some(IssuedAccess {
                    address: req.addr,
                    kind: req.kind,
                    pending: tx.phase() != RecordPhase::Effected,
                });
            }
        }
        Ok(activity)
    }
}

fn change(activity: &mut MasterActivity, register: AddressRegister, before: u32, after: u32) {
    if before != after {
        activity.address_registers.push(RegisterChange {
            register,
            before,
            after,
        });
    }
}

pub(crate) struct M68kPhaseRegisters(top_m68000::Registers, Option<u8>);

impl M68kPhaseRegisters {
    pub(crate) fn sample(cpu: &top_m68000::M68000) -> Self {
        Self(cpu.registers(), cpu.exception_vector())
    }

    pub(crate) fn record(self, cpu: &top_m68000::M68000, activity: &mut MasterActivity) {
        let Self(before, exception) = self;
        let after = cpu.registers();
        if let Some(vector) = cpu.exception_vector()
            && Some(vector) != exception
        {
            activity.exception_vector = Some(vector);
        }
        for (reg, (old, new)) in (0u8..).zip(before.a.into_iter().zip(after.a)) {
            change(activity, AddressRegister::Main(reg), old, new);
        }
        change(activity, AddressRegister::UserSp, before.usp, after.usp);
        change(
            activity,
            AddressRegister::SupervisorSp,
            before.ssp,
            after.ssp,
        );
    }
}

/// Two adjacent Exact phases can change the same register in opposite directions.
/// Preserve each writeback, including the first phase of the following instruction.
pub(in crate::md) enum PhaseRegisters {
    Main(M68kPhaseRegisters),
    Sound(top_z80::Registers),
}

impl PhaseRegisters {
    pub(in crate::md) fn sample(
        i: usize,
        main: &top_m68000::M68000,
        sound: &top_z80::Z80,
    ) -> Option<Self> {
        match i {
            0 => Some(Self::Main(M68kPhaseRegisters::sample(main))),
            1 => Some(Self::Sound(sound.state().regs)),
            _ => None,
        }
    }

    pub(in crate::md) fn record(
        self,
        main: &top_m68000::M68000,
        sound: &top_z80::Z80,
        activity: &mut MasterActivity,
    ) {
        match self {
            Self::Main(before) => before.record(main, activity),
            Self::Sound(before) => {
                let after = sound.state().regs;
                for (reg, old, new) in [
                    (AddressRegister::SoundSp, before.sp, after.sp),
                    (AddressRegister::Bc, before.bc, after.bc),
                    (AddressRegister::De, before.de, after.de),
                    (AddressRegister::Hl, before.hl, after.hl),
                    (AddressRegister::Ix, before.ix, after.ix),
                    (AddressRegister::Iy, before.iy, after.iy),
                ] {
                    change(activity, reg, u32::from(old), u32::from(new));
                }
            }
        }
    }
}
