// SPDX-License-Identifier: MPL-2.0
//! # FM Towns Marty drive and board inspection (DBG5)
//!
//! Observe both ends of a request at the same board tick, including when a
//! port watchpoint leaves the processor inside an instruction.
//!
//! # Register map
//!
//! | Ports | Contents |
//! |---|---|
//! | `0000h/0002h`, `0010h/0012h`, `0028h` | Master and slave PICs, NMI mask |
//! | `0026h–0027h`, `0040h–0056h`, `0060h` | Free counter, two 8253s, timer control |
//! | `0068h`, `006Ah–006Bh` | Second interval status and period |
//! | `00A0h–00AFh` | DMA registers, including the board extension at `00A7h` |
//! | `0200h–020Eh` | Floppy controller, drive control, select and exchange |
//! | `04C0h–04CDh` | CD status, commands, parameters, answers, transfer and subcode |
//!
//! # Behaviour and quirks
//!
//! 1. CD parameters can precede the command. Keep the pending window separate
//!    from the accepted command (consensus). Show unread packet bytes and
//!    only the sector available for transfer. Read-ahead uses pickup timing
//!    (single-source, Geartowns). No inspection reads the disc \[1]\[2].
//! 2. A step can leave the floppy track register unchanged (official). Data
//!    and status reads can acknowledge different pins. The board can mask
//!    IRQ 6 while the chip still asserts INTRQ (single-source, FMT) \[1]\[3].
//! 3. Distinguish the running count from a latched read (official), and the
//!    running interval from the next period (single-source, FMT). Reading
//!    interval status would clear the request and overrun \[1]\[4].
//! 4. DMA grants and register selection are independent. Retain the raw
//!    addresses alongside the aligned, translated bus address. Status reads
//!    clear terminal counts (official). High byte mapping is consensus \[1]\[5].
//! 5. Show pin levels, requests, masks and service separately, regardless
//!    of the status selector. Poll and the two acknowledge pulses can each
//!    freeze a selection (official). A poll read would take it into service
//!    and can change the master cascade input \[1]\[6].
//!
//! # Known unknowns
//!
//! U-4703 covers floppy side selection, U-4708 and U-4709 CD timing and
//! commands, U-4750 subcode, and U-4710 and U-4762 DMA mapping and bus sharing.
//!
//! # References
//!
//! 1. Board wiring, `crates/top-marty/src/lib.rs:111–135,143–172,237–262,378–445,457–487`.
//! 2. CD transfer and pickup, `crates/top-marty/src/cd.rs:1028–1101`.
//! 3. Floppy registers and requests, `crates/top-mb8877/src/lib.rs:16–78`.
//! 4. Counter modes and latches, `crates/top-i8253/src/lib.rs:14–85`.
//! 5. DMA channels and arbitration, `crates/top-upd71071/src/lib.rs:13–78`.
//! 6. Interrupt service and polling, `crates/top-i8259/src/lib.rs:33–81`.

use top_core::marty::{
    Machine,
    debug::{IoPeek, Medium, dma_address},
};
use top_host_api::{
    MartyCdAudioView, MartyCdSectorView, MartyCdView, MartyCounterView, MartyDmaChannelView,
    MartyDmaView, MartyFloppyDriveView, MartyFloppyMedium, MartyFloppyView, MartyIoView,
    MartyPicView, MartyTimersView,
};

pub(super) fn snapshot(machine: &Machine) -> MartyIoView {
    let io = machine.peek_io();
    let [master, slave] = io.interrupts.controllers().map(|pic| MartyPicView {
        initialized: pic.initialized,
        vector_base: pic.vector_base,
        levels: pic.levels,
        irr: pic.irr,
        imr: pic.imr,
        isr: pic.isr,
        lowest_priority: pic.lowest_priority,
        request: pic.request,
        poll: pic.poll,
        acknowledge: pic.acknowledge,
        spurious: pic.spurious,
    });
    MartyIoView {
        board_tick: io.now,
        cd: cd(&io),
        floppy: floppy(&io),
        timers: MartyTimersView {
            free_run: u16::from_le_bytes([machine.peek_port(0x26), machine.peek_port(0x27)]),
            channels: io.channels.counters().map(|c| MartyCounterView {
                control: c.control,
                count: c.count,
                reload: c.reload,
                active_reload: c.active_reload,
                output: c.output,
                latch: c.latch,
                low_byte: c.low_byte,
                read_high: c.read_high,
                next_byte: c.next_byte,
            }),
            control: io.channels.peek(0x60),
            buzzer_switch: io.channels.buzzer_switch(),
            interval_status: io.interval.peek(0x68),
            period: u16::from_le_bytes([io.interval.peek(0x6a), io.interval.peek(0x6b)]),
            interval: io.interval.interval(),
        },
        dma: dma(&io),
        master,
        slave,
        nmi_masked: machine.peek_port(0x28) & 1 != 0,
    }
}

fn cd(io: &IoPeek<'_>) -> MartyCdView {
    let cd = io.cd;
    let state = cd.inspect();
    MartyCdView {
        status: cd.peek(0x04c0),
        enables: state.enables,
        irq: cd.interrupt(),
        pending_command: state.pending_command,
        parameters: state.parameters.to_vec(),
        active_command: state.active_command,
        active_parameters: state.active_parameters,
        answer_at: state.answer_at,
        answers: state.answers.concat(),
        drive_command: state.drive_command,
        frame: state.frame,
        last_frame: state.last_frame,
        sector: state.sector.map(|sector| MartyCdSectorView {
            offset: sector.offset,
            bytes: sector.bytes.to_vec(),
        }),
        pickup: state.pickup,
        pickup_at: state.pickup_at,
        place: state.place,
        seek_arrival: state.seek_arrival,
        audio: state.audio.map(|audio| MartyCdAudioView {
            first: audio.first,
            end: audio.end,
            frame: audio.frame,
            loaded: audio.loaded,
            paused: audio.paused,
            repeat: audio.repeat,
        }),
        subcode: [cd.peek(0x04cc), cd.peek(0x04cd)],
        next_event: cd.next_event(),
    }
}

fn floppy(io: &IoPeek<'_>) -> MartyFloppyView {
    let floppy = io.floppy;
    let drive = floppy.drive();
    MartyFloppyView {
        command: drive.chip.command(),
        status: floppy.peek(0x0200),
        track: floppy.peek(0x0202),
        sector: floppy.peek(0x0204),
        data: floppy.peek(0x0206),
        intrq: drive.chip.intrq(),
        irq: floppy.interrupt(),
        drq: floppy.dma_request(),
        drive: MartyFloppyDriveView {
            medium: match floppy.medium() {
                Medium::None => MartyFloppyMedium::Empty,
                Medium::DoubleDensity => MartyFloppyMedium::DoubleDensity,
                Medium::HighDensity => MartyFloppyMedium::HighDensity,
            },
            protected: drive.protected,
            control: drive.control,
            select: drive.select,
            exchange: floppy.peek(0x020e),
            selected: drive.selected,
            status: floppy.peek(0x0208),
            rpm: drive.rpm,
            cylinder: floppy.cylinder(),
            side: floppy.side(),
            head_at: drive.head_at,
        },
        next_event: floppy.next_event(),
    }
}

fn dma(io: &IoPeek<'_>) -> MartyDmaView {
    let (chip, high) = io.dma.controller();
    let channels = chip.channels();
    MartyDmaView {
        word_bus: chip.word_bus(),
        selection: chip.peek(1),
        control: u16::from_le_bytes([chip.peek(8), chip.peek(9)]),
        status: chip.peek(11),
        temporary: u16::from_le_bytes([chip.peek(12), chip.peek(13)]),
        software_requests: chip.peek(14),
        mask: chip.peek(15),
        next_channel: chip.next_channel(),
        next_unit: io.next_dma_unit,
        channels: core::array::from_fn(|i| {
            let c = channels[i];
            MartyDmaChannelView {
                mode: c.mode,
                base_address: c.base_address,
                current_address: c.current_address,
                high: high[i],
                bus_address: dma_address(high[i], c.bus_address),
                base_count: c.base_count,
                current_count: c.current_count,
            }
        }),
    }
}
