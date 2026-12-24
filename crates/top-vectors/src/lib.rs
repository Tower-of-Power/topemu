// SPDX-License-Identifier: MPL-2.0
//! ADR-0004 §11 `SingleStepTests` corpus loaders and a single-master composition.
#![forbid(unsafe_code)]

mod corpus;
mod m68000;
mod rig;
mod test_bus;
mod toy;
pub mod z80;

pub use corpus::{
    Corpus, M68000Registers, Port, Registers, RowKind, Signals, Trace, TransactionRow, Tstate,
    Vector, VectorError, Z80Registers, load_file, load_pinned_file,
};
pub use m68000::differs_on_scc68070;
pub use rig::{Difference, Rig, RigInputs, SplitPlan, VectorMaster, Verdict, run_vector};
pub use test_bus::{CycleScript, INPUT_LINES, InputChange, RESET_LINE, TestBus};
pub use toy::Scripted;
