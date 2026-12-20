// SPDX-License-Identifier: MPL-2.0
use crate::{ENTRIES, M68000, Scalars};
use top_state::{
    Stateful,
    file::{Continuation, CpuFile, Error, FileMachine, Key, Schema, Visitor},
};

impl CpuFile for Scalars {
    fn has_continuation(&self) -> bool {
        self.has_selected_form()
    }
    fn indices(&self) -> (u16, u16) {
        (self.entry, self.upc)
    }
    fn set_indices(&mut self, (entry, pc): (u16, u16)) {
        self.restore_file_indices(entry, pc);
    }
    fn address(&self, key: Key) -> Result<Continuation, Error> {
        let entry = ENTRIES
            .get(usize::from(self.entry))
            .ok_or(Error::Malformed)?;
        let seg = self.seg;
        let step = entry
            .segments
            .get(usize::from(seg))
            .and_then(|span| span.step(self.upc))
            .ok_or(Error::Continuation(key, entry.id))?;

        Ok(Continuation {
            form: entry.id,
            digest: entry.continuation,
            behaviour_rev: crate::tables::BEHAVIOUR_REV,
            segment: seg,
            step,
            position: self.pos as u8,
        })
    }
    fn previous(&mut self, a: Continuation) -> Option<(u16, u16)> {
        crate::tables::resume_previous(self, a)
    }
    fn current(form: u16) -> Option<(u64, u32)> {
        Some((
            crate::form(form)?.continuation,
            crate::tables::BEHAVIOUR_REV,
        ))
    }
    fn exact(a: Continuation) -> Option<(u16, u16)> {
        let index = ENTRIES
            .binary_search_by_key(&a.form, |entry| entry.id)
            .ok()?;
        let entry = ENTRIES.get(index)?;
        let pc = entry.segments.get(usize::from(a.segment))?.pc(a.step)?;
        Some((u16::try_from(index).ok()?, pc))
    }
}
impl Scalars {
    /// Visit the CPU's stable File representation at its composition path.
    /// # Errors
    /// Rejects incompatible versions and invalid form-local addresses.
    pub fn visit_file<V: Visitor>(&mut self, path: [u8; 4], v: &mut V) -> Result<(), Error> {
        self.visit_cpu(
            path,
            &Schema {
                tag: M68000::CHUNK,
                version: M68000::VERSION,
                previous: None,
            },
            v,
        )
    }
}
impl FileMachine for M68000 {
    fn visit<V: Visitor>(s: &mut Self::Scalars, v: &mut V) -> Result<(), Error> {
        s.visit_file([0; 4], v)
    }
}

#[cfg(test)]
mod tests {
    use core::num::NonZeroU64;

    use top_state::{Stateful, file::CpuFile};
    use top_time::{ClockDef, DomainId, Ratio};

    use crate::state::{Position, RunState};
    use crate::{Cond, Config, DECODE, ENTRIES, M68000, Registers, Scalars};

    /// prior discussion O1 and O3. A 68000 between instructions saves no form in
    /// any run state, however stale its form latches are, and the image has
    /// one spelling. A selected form keeps its latches. A condition id no
    /// condition holds is refused.
    #[test]
    fn only_a_selected_form_is_saved() {
        let cfg = Config {
            master: 0,
            clock: ClockDef {
                domain: DomainId::Md,
                period: NonZeroU64::MIN,
                phase: 0,
                cost: Ratio::IDENTITY,
            },
        };
        let regs = Registers {
            d: [0; 8],
            a: [0; 7],
            usp: 0,
            ssp: 0x8000,
            sr: 0x2700,
            au: 0x1004,
            ird: 0x4e71,
            irc: 0x4e71,
        };
        let mut cpu = M68000::from_registers(cfg, regs, 0);
        let mut save = |s: &Scalars| {
            cpu.load_scalars(s);
            let mut out = *s;
            cpu.save_scalars(&mut out);
            out
        };
        let mut live = M68000::scalar_seed(regs, 0);
        let entry = DECODE[0x4e71];
        let (seg, span) = ENTRIES[usize::from(entry)]
            .segments
            .iter()
            .enumerate()
            .find(|(_, span)| span.pc(0).is_some())
            .unwrap();
        live.seg = u8::try_from(seg).unwrap();
        live.restore_file_indices(entry, span.pc(0).unwrap());
        live.pos = Position::Pre;
        live.cond = Cond::Taken.raw();
        assert!(M68000::validate(&live, &cfg).is_ok());
        let saved = save(&live);
        assert!(saved.has_continuation());
        assert_eq!(
            (saved.entry, saved.upc, saved.seg, saved.cond),
            (live.entry, live.upc, live.seg, live.cond)
        );
        let mut unknown = live;
        unknown.cond = 22;
        assert!(Cond::from_raw(unknown.cond).is_none());
        assert!(M68000::validate(&unknown, &cfg).is_err());

        for run_state in [
            RunState::Running,
            RunState::Stopped,
            RunState::Halted,
            RunState::InReset,
        ] {
            let mut stale = live;
            stale.pos = Position::Boundary;
            stale.run_state = run_state;
            let saved = save(&stale);
            assert!(!saved.has_continuation(), "{run_state:?}");
            assert_eq!(
                (saved.entry, saved.upc, saved.seg, saved.cond),
                (0, 0, 0, Cond::Next.raw()),
                "{run_state:?}"
            );
            assert!(M68000::validate(&saved, &cfg).is_ok(), "{run_state:?}");
            for dead in [
                |s: &mut Scalars| s.restore_file_indices(1, 0),
                |s: &mut Scalars| s.restore_file_indices(0, 1),
                |s: &mut Scalars| s.seg = 1,
                |s: &mut Scalars| s.cond = Cond::Taken.raw(),
            ] {
                let mut second = saved;
                dead(&mut second);
                assert!(M68000::validate(&second, &cfg).is_err(), "{run_state:?}");
            }
            if run_state != RunState::Running {
                // A form is live only while the CPU runs.
                let mut inside = live;
                inside.run_state = run_state;
                assert!(M68000::validate(&inside, &cfg).is_err(), "{run_state:?}");
            }
        }
    }
}
