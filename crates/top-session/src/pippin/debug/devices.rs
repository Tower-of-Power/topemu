// SPDX-License-Identifier: MPL-2.0
//! # Pippin device panels (P-7)
//!
//! ## Overview and register map
//!
//! Inspect the board at the published cut. Offsets below are local to the
//! device. All values follow the existing model, including before the PCI
//! memory window opens. There is no access through the processor bus.
//!
//! ## Behaviour and quirks
//!
//! 1. Show events both before and after the mask. Read DMA progress from
//!    each channel, since the guest can overwrite a descriptor in RAM \[1].
//! 2. MESH reports its requests and the target reports its phase. Never
//!    touch the controller FIFO. Take the tray from the board \[2].
//! 3. Peek the VIA and show the last transaction already issued by Cuda.
//!    A new Talk could consume the very report being inspected \[3].
//! 4. The programmed Taos registers can change before a control write
//!    latches the new dimensions. Report the running raster separately \[4].
//! 5. AWACS reads are passive. Flash status reads toggle a bit, so borrow
//!    the underlying array, in chip order, without polling it \[5].
//!
//! ## Known unknowns
//!
//! U-5026, U-5024, U-5055, U-5040, U-5050 and U-5080 cover the respective
//! hardware models. No extra register behaviour is inferred here.
//!
//! ## References
//!
//! - \[1] `crates/top-pippin/src/interrupt.rs:2-25`, `crates/top-pippin/src/dma.rs:2-60`.
//! - \[2] `crates/top-mesh/src/lib.rs:322-371,425-437`, `crates/top-scsi/src/bus.rs:4-23`,
//!   `crates/top-scsi-cdrom/src/lib.rs:494-516`, `crates/top-machine-pippin/src/disc.rs:164-203`.
//! - \[3] `crates/top-via6522/src/access.rs:10-47`, `crates/top-machine-pippin/src/desktop.rs:117-142`.
//! - \[4] `crates/top-pippin/src/video.rs:10-55`, `crates/top-machine-pippin/src/beam.rs:82-109`.
//! - \[5] `crates/top-awacs/src/lib.rs:184-220`, `crates/top-am29f010/src/lib.rs:329-347`.

use top_core::pippin::{
    Board,
    observe::{
        AwacsRegister, DmaDirection, MeshDirection, Size, VideoTiming, dma_register, interrupt,
    },
};
use top_host_api::{
    PippinAdbPort, PippinAdbTransaction, PippinAwacs, PippinCuda, PippinDevices, PippinDma,
    PippinDmaDirection, PippinInterrupts, PippinRaster, PippinScsi, PippinTiming, PippinTransfer,
    PippinVideo, PortSet, Time,
};

use super::PippinSession;

pub(super) fn snapshot(session: &PippinSession) -> PippinDevices<'_> {
    let board = session.system().machine().board();
    let bridge = &board.memory().bridge;
    let irq = board.interrupts();
    let flash = board.flash().chip();
    PippinDevices {
        cut: session.cut(),
        io_base: bridge.io_base(),
        bank_sizes: bridge.bank_sizes(),
        interrupts: PippinInterrupts {
            latched: irq.latched(),
            events: irq.read(interrupt::EVENTS).expect("events register"),
            mask: irq.read(interrupt::MASK).expect("mask register"),
            levels: irq.read(interrupt::LEVELS).expect("levels register"),
            output: irq.output(),
        },
        dma: board.channels().each_ref().map(|channel| {
            let read = |offset| channel.read(offset).expect("DBDMA register");
            PippinDma {
                status: read(dma_register::STATUS),
                command_pointer: read(dma_register::COMMAND),
                interrupt_select: read(dma_register::INTERRUPT_SELECT),
                branch_select: read(dma_register::BRANCH_SELECT),
                wait_select: read(dma_register::WAIT_SELECT),
                transfer: channel
                    .transfer()
                    .map(|(direction, next_address, residual)| PippinTransfer {
                        direction: match direction {
                            DmaDirection::ToDevice => PippinDmaDirection::ToDevice,
                            DmaDirection::ToMemory => PippinDmaDirection::ToMemory,
                        },
                        next_address,
                        residual,
                    }),
            }
        }),
        scsi: scsi(board),
        cuda: cuda(session),
        video: video(board),
        awacs: awacs(board),
        flash: flash.array().bytes(),
        flash_next_change: flash.next().map(Time::pippin),
    }
}

fn scsi(board: &Board) -> PippinScsi {
    let disc = board.disc();
    let mesh = disc.controller();
    let drive = disc.drive().view();
    PippinScsi {
        // code() loses the distinction between bus free and Data Out.
        phase: drive.phase as u8,
        pending: mesh.pending(),
        interrupt: mesh.interrupt(),
        dma_request: mesh.dma_request().map(|request| match request {
            MeshDirection::ToController => PippinDmaDirection::ToDevice,
            MeshDirection::FromController => PippinDmaDirection::ToMemory,
        }),
        cdb: drive.cdb,
        cdb_len: drive.cdb_len,
        status: drive.status,
        sense: drive.sense,
        next_block: drive.next_block,
        blocks_left: drive.blocks_left,
        buffered_bytes: drive.buffered,
        tray_open: disc.tray().is_open(),
        locked: drive.locked,
        disc: disc.tray().disc(),
    }
}

fn cuda(session: &PippinSession) -> PippinCuda<'_> {
    let desktop = session.system().machine().board().desktop();
    let cuda = desktop.cuda();
    let (tip, byteack) = desktop.host_lines();
    PippinCuda {
        via: desktop.via_registers(),
        tip,
        byteack,
        treq: cuda.pins().treq,
        ports: [0_u32, 1].map(|index| {
            let (link, wants_service) = desktop.ports().link(index as usize)?;
            Some(PippinAdbPort {
                device: session.device(index)?,
                address: link.address,
                handler: link.handler,
                service_enabled: link.service_enabled,
                wants_service,
                collided: link.collided,
            })
        }),
        last_adb: desktop.last_adb().map(|event| PippinAdbTransaction {
            at: event.at,
            command: event.command,
            data: event.bytes(),
            service_request: event.service_request,
        }),
        seconds: cuda.seconds(),
        parameter_ram: cuda.parameters(),
    }
}

fn timing(value: VideoTiming) -> PippinTiming {
    PippinTiming {
        pixels: value.pixels,
        lines: value.lines,
        left: value.left,
        right: value.right,
        top: value.top,
        bottom: value.bottom,
    }
}

fn video(board: &Board) -> PippinVideo<'_> {
    let beam = board.beam();
    let video = board.video();
    let (first_pixel, row_bytes, depth) = video.layout();
    let read = |offset| {
        board
            .video_register(offset, Size::Word)
            .expect("Taos register")
    };
    PippinVideo {
        first_pixel,
        row_bytes,
        bytes_per_pixel: depth.bytes_per_pixel(),
        scan_mode: read(0x0c),
        control: read(0x20),
        pins: read(0x68),
        levels: read(0x78),
        enables: read(0x7c),
        interrupt: video.interrupt(),
        pixel_clock: board.pixel_clock(),
        fields: beam.fields(),
        programmed: timing(video.programmed_timing()),
        raster: beam.is_running().then(|| PippinRaster {
            timing: timing(*beam.timing()),
            line: beam.line(),
            vertical_blank: beam.in_vertical_blank(),
        }),
        colours: video.colours(),
    }
}

fn awacs(board: &Board) -> PippinAwacs {
    let codec = board.sound().codec();
    PippinAwacs {
        control: codec.read(AwacsRegister::Control),
        command: codec.read(AwacsRegister::Command),
        status: codec.read(AwacsRegister::Status),
        clip_count: codec.read(AwacsRegister::ClipCount),
        byte_swap: codec.read(AwacsRegister::ByteSwap) != 0,
        registers: [0, 1, 2, 3, 4, 5, 6, 7].map(|i| codec.codec_register(i)),
        clocks_per_sample: codec.sample_clocks(),
    }
}
