// SPDX-License-Identifier: MPL-2.0
//! Jaguar debugger projections. The scheduler owns exclusive cuts and keeps
//! observations outside the machine image.

use alloc::vec::Vec;
use top_bus::{CycleKind, CycleStatus, ProbeEvent};
use top_time::Time;

pub use top_bus::{InputKind, av::jag::JagSample};
pub use top_jrisc::Cpu as RiscCpu;
pub use top_jrisc::{Decoded, Disassembly, Op, Variant, decode, disassemble};
pub use top_tom::{
    colour,
    op::Stage as OpStage,
    raster::{Bank, Raster},
};

pub use super::machine::{BLITTER, CPU, DSP, GPU, OP};
use super::{Jag, JagMachine, board::DRAM_MASK, bus::Target};
use crate::{System, exec::Execution};

/// A completed logical operand or one applied physical DRAM beat.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DebugAccess {
    pub master: u8,
    pub address: u32,
    pub width: u8,
    pub lanes: u8,
    pub kind: CycleKind,
    pub data: u64,
    pub status: CycleStatus,
    pub sequence: Option<u32>,
    pub pc: Option<u32>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DebugEvent {
    Cpu(ProbeEvent),
    CpuBoundary {
        at: u64,
        commit: u64,
        handler: Option<u32>,
    },
    Reset,
    RiscStart {
        variant: Variant,
        pc: u32,
        word: u16,
    },
    RiscRetire {
        variant: Variant,
        pc: u32,
        branch: bool,
    },
    RiscIrq {
        variant: Variant,
        source: u8,
    },
    RiscHandler {
        variant: Variant,
        pc: u32,
    },
    RiscOperand {
        variant: Variant,
        pc: u32,
        logical: u32,
        address: u32,
        kind: CycleKind,
        width: u8,
    },
    CpuWriteIssue {
        sequence: u32,
        pc: Option<u32>,
    },
    AccessStart(DebugAccess),
    Access(DebugAccess),
    /// A GPU operand with its bus address. The session joins its logical
    /// address from the corresponding operand issue.
    RiscAccess(DebugAccess),
    DramWrite {
        access: DebugAccess,
        lanes: u8,
    },
    /// The OP latched a display start. A previous pass has already ended.
    OpPass {
        vc: u16,
        hc: u16,
        olp: u32,
        vmode: u16,
    },
    /// One phrase the OP read or wrote back. `next` is the header address
    /// the list continues at when this phrase finished an object. `taken`
    /// marks a type-3 header whose condition held.
    OpPhrase {
        stage: OpStage,
        address: u32,
        data: u64,
        next: Option<u32>,
        taken: bool,
    },
    /// One native word the OP stored in the line buffer.
    OpWrite {
        word: u16,
        value: u16,
    },
    /// `cut_off` is set when the next display start stopped an unfinished list.
    OpPassEnd {
        cut_off: bool,
    },
    /// Tom interrupt sources raised at this tick, as INT1 bits.
    TomIrq {
        sources: u8,
        hc: u16,
        vc: u16,
    },
}

/// A phase can be inspected at the current cut before it is retained.
/// A returned stop edge may be this phase's edge or a later boundary.
pub trait Debugger {
    fn check(&mut self, at: u64, events: &[DebugEvent]) -> Option<u64>;
    fn retain(&mut self, at: u64, events: &[DebugEvent]);
}

pub(super) trait Capture {
    const ENABLED: bool;
    fn push(&mut self, event: DebugEvent);
}

impl Capture for () {
    const ENABLED: bool = false;

    fn push(&mut self, _: DebugEvent) {}
}

impl Capture for Vec<DebugEvent> {
    const ENABLED: bool = true;

    fn push(&mut self, event: DebugEvent) {
        Vec::push(self, event);
    }
}

impl JagMachine {
    pub(super) fn discover(
        &mut self,
        run: &mut Execution<'_, crate::Play>,
        from: u64,
        debugger: &mut impl Debugger,
    ) -> (u64, bool) {
        self.av.begin_pass();
        let mut cursor = from;
        let mut events = Vec::new();
        let mut cut = debugger
            .check(from, &[])
            .map_or(run.target, |stop| run.target.min(stop));
        let mut replay = false;
        while let Some(at) = self.next(cursor, cut + 1) {
            events.clear();
            self.step(at, run, &mut events);
            if let Some(stop) = debugger.check(at, &events) {
                cut = cut.min(stop.max(at));
            }
            if at >= cut {
                // Equality is speculative. Resume observes these events again
                // when this phase actually becomes part of the retained prefix.
                replay = true;
                break;
            }
            debugger.retain(at, &events);
            cursor = at + 1;
        }
        self.board.jerry.audio.advance(cut);
        (cut, replay)
    }
}

impl System<Jag> {
    #[must_use]
    pub fn jag_debug_m68k(&self) -> (top_m68000::Registers, Option<u32>) {
        let cpu = &self.machine.sys.cpu;
        (
            cpu.registers(),
            cpu.debug_location(false).map(|pc| pc & 0xff_ffff),
        )
    }

    #[must_use]
    pub fn jag_debug_m68k_in_irq(&self) -> bool {
        self.machine.sys.cpu.debug_interrupt_pending()
    }

    #[must_use]
    pub fn jag_debug_raster(&self) -> &Raster {
        &self.machine.sys.board.tom.raster
    }

    /// INT1 pending and enabled source bits.
    #[must_use]
    pub fn jag_debug_int1(&self) -> (u8, u8) {
        self.machine.sys.board.tom.int1()
    }

    /// The programmed object list start and the OBF flag.
    #[must_use]
    pub fn jag_debug_op(&self) -> (u32, bool) {
        let engine = &self.machine.sys.board.op.engine;
        (engine.olp(), engine.object_flag())
    }

    #[must_use]
    pub fn jag_debug_gpu(&self) -> &top_jrisc::Cpu {
        &self.machine.sys.board.gpu
    }

    #[must_use]
    pub fn jag_debug_byte(&self, gpu: bool, address: u32) -> Option<u8> {
        let m = &self.machine.sys;
        m.board.debug_byte(address, gpu, m.bus.state.memcon1)
    }

    #[must_use]
    pub fn jag_debug_dram_offset(&self, gpu: bool, address: u32) -> Option<u32> {
        if gpu && matches!(address, 0xf0_2100..=0xf0_211f | 0xf0_3000..=0xf0_3fff) {
            return None;
        }
        let m = &self.machine.sys;
        let owner = if gpu { GPU } else { CPU };
        let target = m
            .board
            .decode(address, owner, CycleKind::Read, 0, m.bus.state.memcon1);
        matches!(target, Target::Dram0 | Target::Dram1).then_some(address & DRAM_MASK)
    }

    /// # Errors
    /// The target is outside the live grid or the recovery slot is incompatible.
    pub fn jag_run_debug_until_av(
        &mut self,
        target: Time,
        recovery: &mut top_state::Slot<JagMachine>,
        debugger: &mut impl Debugger,
        video: &mut impl top_bus::av::FrameSink,
        audio: &mut impl top_bus::av::AudioSink,
    ) -> Result<Time, top_state::StateError> {
        let from = self.cut();
        if self.jag_timebase().reference_bounds(from, target).is_none() {
            return Err(top_state::StateError::InvalidScalar);
        }
        if from == target {
            return Ok(from);
        }
        self.save(recovery)?;
        self.machine.begin_provisional();
        let mut play = crate::Play;
        let table = <Jag as crate::Composition>::table(crate::TableKind::Fast);
        let mut run = Execution::new_reference(&mut play, target, table);
        self.machine.sys.av.enable(video.wants_pixels());
        let (edge, replay) = self.machine.sys.discover(&mut run, from.edge, debugger);
        let cut = Time::jag(edge);
        if replay {
            top_state::load(&mut self.machine, recovery)?;
            self.machine.begin_provisional();
            run.target = edge;
            <Jag as crate::Composition>::run(&mut self.machine.sys, &mut run, from.edge);
        }
        self.machine.set_cut(cut);
        self.machine.sys.av.publish(video, audio);
        Ok(cut)
    }
}
