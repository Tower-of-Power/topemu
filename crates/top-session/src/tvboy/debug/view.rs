// SPDX-License-Identifier: MPL-2.0
//! Translate device state at a single cut. A peek of a counter or capture
//! low byte can return the guest's earlier latch, so use the live words.

use top_core::tvboy::{
    Board, DOT_TICKS, FIELD_TICKS, TICKS_PER_SECOND,
    cpu::{Execution, Phase, Target},
    video::{self, FetchSample, Mode},
};
use top_host_api::{
    BeamPosition, Probe, TvBoyCpu, TvBoyExecution, TvBoyInput, TvBoyMapping, TvBoyPorts,
    TvBoyProbeExt, TvBoySample, TvBoySci, TvBoySound, TvBoyTimer, TvBoyU4Timer, TvBoyVideo,
    TvBoyView,
};

use super::super::{TvBoySession, picture};

pub(super) fn beam(board: &Board) -> BeamPosition {
    let vdg = board.vdg();
    BeamPosition {
        frame: board.tick().next_multiple_of(DOT_TICKS) / FIELD_TICKS,
        line: vdg.line(),
        clock: vdg.clock(),
        held: false,
    }
}

fn sample(fetch: FetchSample) -> TvBoySample {
    TvBoySample {
        data: fetch.data,
        pins: fetch.pins.raw(),
    }
}

fn video(board: &Board) -> TvBoyVideo {
    let vdg = board.vdg();
    let mode = vdg.pins().mode();
    let signals = vdg.signals();
    let (fetch, address) = vdg.fetch_latch();
    let (shifter, element_dot) = vdg.shifter();
    TvBoyVideo {
        mode: match mode {
            Mode::AlphanumericInternal => "Internal text",
            Mode::AlphanumericExternal => "External text",
            Mode::Semigraphics4 => "SG4",
            Mode::Semigraphics6 => "SG6",
            Mode::Cg1 => "CG1",
            Mode::Rg1 => "RG1",
            Mode::Cg2 => "CG2",
            Mode::Rg2 => "RG2",
            Mode::Cg3 => "CG3",
            Mode::Rg3 => "RG3",
            Mode::Cg6 => "CG6",
            Mode::Rg6 => "RG6",
        },
        pins: vdg.pins().raw(),
        resolution: mode.logical_resolution(),
        dots_per_byte: mode.dots_per_byte(),
        lines_per_row: mode.lines_per_row(),
        beam: beam(board),
        dot: vdg.dot(),
        next_dot_tick: board.tick().next_multiple_of(DOT_TICKS),
        ticks_per_dot: DOT_TICKS,
        dots_per_line: video::DOTS_PER_LINE_U16,
        lines_per_field: video::LINES_PER_FIELD_U16,
        sync_low: [signals.hs_low, signals.fs_low, signals.rp_low],
        hblank: signals.hblank,
        vblank: signals.vblank,
        active: signals.active_display,
        row_base: vdg.row_base(),
        row_line: vdg.row_line(),
        address_counter: vdg.address_counter(),
        fetch: sample(fetch),
        fetch_offset: address.map(|at| at & 0x07ff),
        shifter: sample(shifter),
        element_dot,
        rgb: picture::RGB,
    }
}

fn timer(board: &Board) -> TvBoyTimer {
    let (capture, second) = board.mcu().captures();
    let compare = |at| u16::from_be_bytes([board.peek(at), board.peek(at + 1)]);
    TvBoyTimer {
        counter: board.mcu().counter(),
        tcsr: board.peek(8),
        compare: compare(0x0b),
        capture,
        u4: second.map(|capture2| TvBoyU4Timer {
            tcr1: board.peek(0x17),
            tcr2: board.peek(0x18),
            tsr: board.peek(0x19),
            compare2: compare(0x1a),
            compare3: compare(0x1c),
            capture2,
        }),
    }
}

impl TvBoyProbeExt for TvBoySession {
    fn tvboy_view(&self) -> TvBoyView {
        let board = self.board();
        let mcu = board.mcu();
        let regs = mcu.registers();
        let bus = mcu.signals();
        let p1 = board.peek(2);
        let p2 = board.peek(3);
        let (rmcr, transmit) = mcu.serial_latches();
        let ram_start = mcu.variant().ram_start();
        TvBoyView {
            at: self.cut(),
            ticks_per_second: TICKS_PER_SECOND,
            cpu: TvBoyCpu {
                part: self.cpus()[0].name,
                mode: p2 >> 5,
                pc: regs.pc,
                sp: regs.sp,
                x: regs.x,
                d: regs.d(),
                cc: regs.cc,
                execution: match mcu.execution() {
                    Execution::Fetch => TvBoyExecution::Fetch,
                    Execution::Instruction(op) => TvBoyExecution::Instruction(op),
                    Execution::Vector(at) => TvBoyExecution::Vector(at),
                    Execution::Waiting => TvBoyExecution::Waiting,
                    Execution::AddressTest => TvBoyExecution::AddressTest,
                    Execution::Unassigned(op) => TvBoyExecution::Unassigned(op),
                },
                phase: match bus.phase {
                    Phase::Address => "Address",
                    Phase::Turnaround => "Turnaround",
                    Phase::Data => "Data",
                    Phase::Sample => "Sample",
                },
                address: bus.address,
                write: bus.write,
                pending_address: board.pending_address(),
            },
            ports: TvBoyPorts {
                ddr: mcu.directions(),
                latches: mcu.port_latches(),
                data: [p1, p2],
                p2_drive_mask: bus.p2.mask,
                p3: bus.p3,
                p4: bus.p4.resolve(0xff),
            },
            timer: timer(board),
            sci: TvBoySci {
                rmcr,
                trcsr: board.peek(0x11),
                receive: board.peek(0x12),
                transmit,
            },
            mapping: TvBoyMapping {
                program: 0xf000..=0xffff,
                vram: 0x1000..=0x17ff,
                display_latch: 0x2000,
                ram_control: board.peek(0x14),
                ram: (mcu.target(ram_start) == Target::Ram).then_some(ram_start..=0xff),
            },
            input: TvBoyInput {
                contacts: board.inputs.contacts(),
                action_selected: p1 & 1 == 0,
                stick_selected: p1 & 2 == 0,
                returns: board.inputs.returns(p1),
            },
            video: video(board),
            sound: TvBoySound {
                gate: p1 & 0x20 != 0,
                wave: p1 & 0x40 != 0,
                gain_q24: board.sound().gain(),
                level_q24: board.sound().level(),
            },
            irq1_release: board.irq1_release(),
        }
    }
}
