// SPDX-License-Identifier: MPL-2.0
//! The saved state of a `Cpu<Scc68070>`, chunk `SC70`.
//!
//! The engine keeps one in-memory state for every processor. The saved struct
//! is the profile's own, because its form and step are positions in the
//! SCC68070's tables and a decode checks them against those.

use top_bus::{Received, Sampled};
use top_state::{
    MemBlock, StateError, Stateful,
    file::{Continuation, CpuFile, Error, FileMachine, Key, Schema, Visitor},
    pod_struct,
};

use super::Scc68070;
use super::tables::{BEHAVIOUR_REV, ENTRIES, MICRO_OPS, resume_previous};
use crate::state::{Completed, Position, RunState, Store, Writeback};
use crate::{Config, Cpu, Scalars};

/// Declares the saved struct with the fields of [`Scalars`], its codec and the
/// two conversions. A field missing here does not compile.
macro_rules! saved {
    ($($id:literal => $field:ident : $ty:ty $(=> $lo:tt .. $hi:tt)? $(; index($table:path))?),+ $(,)?) => {
        /// All mutable state of a [`Cpu<Scc68070>`](crate::Cpu), as it is saved.
        #[derive(Clone, Copy, PartialEq, Eq)]
        #[allow(clippy::struct_excessive_bools)]
        pub struct Scc68070Scalars {
            $($field: $ty),+
        }

        pod_struct!(Scc68070Scalars {
            $($id => $field: $ty $(=> $lo .. $hi)? $(; index($table))?),+
        });

        impl From<Scalars> for Scc68070Scalars {
            fn from(live: Scalars) -> Self {
                let Scalars { $($field),+ } = live;
                Self { $($field),+ }
            }
        }

        impl From<Scc68070Scalars> for Scalars {
            fn from(saved: Scc68070Scalars) -> Self {
                let Scc68070Scalars { $($field),+ } = saved;
                Self { $($field),+ }
            }
        }
    };
}

saved! {
    1 => d: [u32; 8], 2 => a: [u32; 8], 3 => inactive_sp: u32,
    4 => sr: u16, 5 => au: u32, 6 => irc: u16, 7 => ir: u16, 8 => ird: u16,
    9 => now: u64, 11 => entry: u16; index(ENTRIES),
    12 => seg: u8 => 0..3, 13 => upc: u16; index(MICRO_OPS),
    14 => pos: Position, 15 => cond: u8, 16 => seq: u32,
    17 => run_state: RunState, 18 => group0: bool, 19 => exception: bool, 20 => trace: bool,
    21 => pending: u8 => 0..8, 22 => inl: u8 => 0..8, 23 => accepted: u64,
    24 => acknowledged: u64, 25 => mask_raised: u64, 26 => pre: Sampled<Received>,
    27 => inside: Sampled<Received>, 28 => sample_edge_known: bool, 29 => finish_at: Option<u64>,
    30 => completed: Option<Completed>, 31 => announced: bool, 32 => reset_pulse: bool,
    33 => reset_seen: u64, 34 => retiring: bool, 35 => instr_pc: u32,
    36 => addr: u32, 37 => out: u32, 38 => data: u32, 39 => ea: u32, 40 => operand: u32,
    41 => temp: u32, 42 => target: u32, 43 => count: u8 => 0..77, 44 => mask: u16,
    45 => store: u8 => 0..(Store::MovemHigh.raw() + 1), 46 => commit_reg: Option<Writeback>, 47 => commit_flags: Option<u16>,
    48 => result_reg: Option<Writeback>, 49 => result_flags: Option<u16>, 50 => vector: u8,
    51 => frame_pc: u32, 52 => frame_sr: u16, 53 => fault_addr: u32, 54 => fault_ir: u16,
    55 => fault_ssw: u16, 56 => stop_pending: bool, 57 => polled_ipl: Received, 58 => grant_at: u64,
    59 => accesses: u8,
}

impl Stateful for Cpu<Scc68070> {
    type Scalars = Scc68070Scalars;
    type Config = Config;

    const CHUNK: [u8; 4] = *b"SC70";
    const VERSION: u16 = 1;

    fn config(&self) -> &Config {
        &self.cfg
    }
    fn save_scalars(&self, out: &mut Scc68070Scalars) {
        let mut state = self.st;
        if !state.has_selected_form() {
            state.clear_inactive_form();
        }
        *out = state.into();
    }
    fn load_scalars(&mut self, src: &Scc68070Scalars) {
        self.st = (*src).into();
    }

    fn validate(s: &Scc68070Scalars, cfg: &Config) -> Result<(), StateError> {
        Self::validate_scalars(&(*s).into(), cfg)
    }

    fn blocks<F: FnMut(&MemBlock)>(&self, _f: F) {}
    fn blocks_mut<F: FnMut(&mut MemBlock)>(&mut self, _f: F) {}
}

impl CpuFile for Scc68070Scalars {
    fn has_continuation(&self) -> bool {
        Scalars::from(*self).has_selected_form()
    }
    fn indices(&self) -> (u16, u16) {
        (self.entry, self.upc)
    }
    fn set_indices(&mut self, (entry, pc): (u16, u16)) {
        let mut state = Scalars::from(*self);
        state.restore_file_indices(entry, pc);
        *self = state.into();
    }
    fn address(&self, key: Key) -> Result<Continuation, Error> {
        let entry = ENTRIES
            .get(usize::from(self.entry))
            .ok_or(Error::Malformed)?;
        let step = entry
            .segments
            .get(usize::from(self.seg))
            .and_then(|span| span.step(self.upc))
            .ok_or(Error::Continuation(key, entry.id))?;
        Ok(Continuation {
            form: entry.id,
            digest: entry.continuation,
            behaviour_rev: BEHAVIOUR_REV,
            segment: self.seg,
            step,
            position: self.pos as u8,
        })
    }
    fn previous(&mut self, a: Continuation) -> Option<(u16, u16)> {
        resume_previous(self, a)
    }
    fn current(form: u16) -> Option<(u64, u32)> {
        let index = ENTRIES.binary_search_by_key(&form, |entry| entry.id).ok()?;
        Some((ENTRIES.get(index)?.continuation, BEHAVIOUR_REV))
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

impl Scc68070Scalars {
    /// Visit the CPU's stable File representation at its composition path.
    /// # Errors
    /// Rejects incompatible versions and invalid form-local addresses.
    pub fn visit_file<V: Visitor>(&mut self, path: [u8; 4], v: &mut V) -> Result<(), Error> {
        self.visit_cpu(
            path,
            &Schema {
                tag: Cpu::<Scc68070>::CHUNK,
                version: Cpu::<Scc68070>::VERSION,
                previous: None,
            },
            v,
        )
    }
}

impl FileMachine for Cpu<Scc68070> {
    fn visit<V: Visitor>(s: &mut Self::Scalars, v: &mut V) -> Result<(), Error> {
        s.visit_file([0; 4], v)
    }
}
