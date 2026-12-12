// SPDX-License-Identifier: MPL-2.0
use crate::{ENTRIES, Z80, Z80State};
use top_state::{
    Stateful,
    file::{Continuation, CpuFile, Error, FileMachine, Key, Schema, Visitor},
};

fn segment(raw: u8) -> Option<crate::Segment> {
    match raw {
        0 => Some(crate::Segment::Normal),
        1 => Some(crate::Segment::Im0),
        _ => None,
    }
}

impl CpuFile for Z80State {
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
        let seg = self.segment as u8;
        let step = entry
            .code(self.segment)
            .and_then(|span| {
                self.upc
                    .checked_sub(span.start)
                    .filter(|step| *step < span.len)
            })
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
        let span = entry.code(segment(a.segment)?)?;
        if a.step >= span.len {
            return None;
        }
        let pc = span.start.checked_add(a.step)?;
        Some((u16::try_from(index).ok()?, pc))
    }
}
impl Z80State {
    /// Visit the CPU's stable File representation at its composition path.
    /// # Errors
    /// Rejects incompatible versions and invalid form-local addresses.
    pub fn visit_file<V: Visitor>(&mut self, path: [u8; 4], v: &mut V) -> Result<(), Error> {
        self.visit_cpu(
            path,
            &Schema {
                tag: Z80::CHUNK,
                version: Z80::VERSION,
                previous: Some(|prior, current| {
                    let mut old = top_state::file::CpuImage {
                        latches: crate::state::StateV3::from(current.latches),
                        address: current.address,
                    };
                    prior.decode(
                        &Schema {
                            tag: Z80::CHUNK,
                            version: 3,
                            previous: None,
                        },
                        &mut old,
                    )?;
                    current.latches = old.latches.into();
                    current.address = old.address;
                    Ok(())
                }),
            },
            v,
        )
    }
}
impl FileMachine for Z80 {
    fn visit<V: Visitor>(s: &mut Self::Scalars, v: &mut V) -> Result<(), Error> {
        s.visit_file([0; 4], v)
    }
}

#[cfg(test)]
mod tests {
    use core::num::NonZeroU32;

    use top_bus::SampleState;
    use top_state::{Stateful, file::CpuFile};
    use top_time::DomainId;

    use crate::state::{Decode, Pos};
    use crate::{Cond, DECODE, ENTRIES, Registers, Segment, Silicon, Z80, Z80Config, Z80State};

    /// prior discussion O1 and O3. A Z80 between instructions, or waiting for a
    /// data-timed byte to select its form, saves no form however stale its
    /// form latches are, and the image has one spelling. A selected form
    /// keeps its latches. A condition id no condition holds is refused.
    #[test]
    fn only_a_selected_form_is_saved() {
        let cfg = Z80Config {
            master: 0,
            domain: DomainId::Md,
            period: NonZeroU32::MIN,
            silicon: Silicon::Nmos,
            private_ram_halt: false,
        };
        let mut cpu = Z80::new(cfg, Registers::power_on(), 0);
        let mut live = *cpu.state();
        // RET NZ: a form whose first step is not at table index zero.
        let entry = DECODE[0][0xc0];
        live.restore_file_indices(entry, ENTRIES[usize::from(entry)].start);
        live.cond = Cond::Taken.raw();
        live.pos = Pos::Pre;
        assert_ne!(live.upc, 0);
        assert!(Z80::validate(&live, &cfg).is_ok());
        let mut save = |s: &Z80State| {
            cpu.load_scalars(s);
            let mut out = *s;
            cpu.save_scalars(&mut out);
            out
        };
        let saved = save(&live);
        assert!(saved.has_continuation());
        assert_eq!(
            (saved.entry, saved.upc, saved.cond),
            (live.entry, live.upc, live.cond)
        );
        let mut unknown = live;
        unknown.cond = 5;
        assert!(Cond::from_raw(unknown.cond).is_none());
        assert!(Z80::validate(&unknown, &cfg).is_err());

        for (pos, decode) in [
            (Pos::Boundary, Decode::None),
            (Pos::EndBoundary, Decode::None),
            (Pos::Reset, Decode::None),
            (Pos::HaltSample, Decode::None),
            (Pos::Pre, Decode::M1),
            (Pos::Pre, Decode::Im0),
        ] {
            let mut stale = live;
            (stale.pos, stale.decode) = (pos, decode);
            stale.segment = Segment::Im0;
            if pos == Pos::EndBoundary {
                stale.sample.state = SampleState::Taken;
            }
            // Only a halted CPU samples between HALT dummy cycles.
            stale.halt = pos == Pos::HaltSample;
            let saved = save(&stale);
            assert!(!saved.has_continuation(), "{pos:?} {decode:?}");
            assert_eq!(
                (saved.entry, saved.upc, saved.segment as u8, saved.cond),
                (0, 0, 0, Cond::Next.raw()),
                "{pos:?} {decode:?}"
            );
            assert!(Z80::validate(&saved, &cfg).is_ok(), "{pos:?} {decode:?}");
            for dead in [
                |s: &mut Z80State| s.restore_file_indices(1, 0),
                |s: &mut Z80State| s.restore_file_indices(0, 1),
                |s: &mut Z80State| s.cond = Cond::Taken.raw(),
            ] {
                let mut second = saved;
                dead(&mut second);
                assert!(Z80::validate(&second, &cfg).is_err(), "{pos:?} {decode:?}");
            }
        }
    }
}
