// SPDX-License-Identifier: MPL-2.0
//! The board: memory, the bus of the processor, and the passing of time in
//! the devices (crate notes 1 to 7 and 10).

use alloc::{boxed::Box, vec::Vec};

use top_disc::{CdMedia, DiscSet, Frame, Lid, LidAction, LidError, MediaFault};
use top_mdec::Mdec;
use top_psx::{
    Access, ConsoleProfile, ConsoleRegion, ControllerPort, Device, DigitalPad, Dma, Expansion2,
    FrontSockets, GpuGeneration, InterruptController, MemoryCard, MemoryControl, MemoryProfile,
    ParallelPort, Region, SerialPort, SerialTransceiver, Source, Timers, VideoStandard,
    card::CardMemory,
    clock::{Board as Model, SAMPLE_DIVIDER},
    map::{PHYSICAL_LIMIT, SCRATCHPAD_LEN, Segment, segment},
    timers::{ClockSource, Hits, Which},
    translate,
};
use top_psx_cdc::{Area, Cdc, Controller, Identity, Loaded, SectorMemory};
use top_psx_gpu::{Generation, Gpu, VideoMemory};
use top_psx_spu::{SoundMemory, Spu};
use top_r3000::{Bus, BusFault, Width};
use top_state::{MemBlock, MemClass, MemId};
use top_time::{PsxTimebase, PsxTimingProfile};

use crate::{
    beam::Beam,
    debug::CdEvent,
    output::{Picture, Sound},
    transfer::GpuTransfer,
};

/// Clocks of one part of a stopped processor (crate note 12). Shorter than
/// the shown part of a line.
pub(crate) const PART: u32 = 512;

/// Clocks before the drive reads a frame from which on the host fetches it
/// (crate note 18). No part of a step and no stretch is this long.
pub(crate) const FETCH_AHEAD: u32 = 0x1_0000;

/// The RAM and the firmware of every console.
const MEMORIES: MemoryProfile = MemoryProfile::RETAIL;

/// Extra clocks of a load (crate note 2).
const RAM_LOAD: u32 = 5;
const INTERNAL_LOAD: u32 = 3;
/// Extra clocks of the first word an instruction fetches, and of the next.
const RAM_FETCH: u32 = 4;
const RAM_FETCH_NEXT: u32 = 1;

/// Names of the memories in the saved state (ADR-0053 §3).
const RAM_ID: MemId = MemId {
    path: [0, 0, 0, 0],
    key: 1,
};
const SCRATCHPAD_ID: MemId = MemId {
    path: [0, 0, 0, 0],
    key: 2,
};
const VIDEO_ID: MemId = MemId {
    path: [2, 0, 0, 0],
    key: 1,
};
const SOUND_ID: MemId = MemId {
    path: [3, 0, 0, 0],
    key: 1,
};
const SECTOR_ID: MemId = MemId {
    path: [4, 0, 0, 0],
    key: 1,
};
const CARD_IDS: [MemId; 2] = [
    MemId {
        path: [5, 1, 2, 0],
        key: 1,
    },
    MemId {
        path: [5, 2, 2, 0],
        key: 1,
    },
];
const _: () = assert!(MemId::ordered(&[
    RAM_ID,
    SCRATCHPAD_ID,
    VIDEO_ID,
    SOUND_ID,
    SECTOR_ID,
    CARD_IDS[0],
    CARD_IDS[1],
]));

/// The disc frame the host read last. It is not part of the state.
struct Near {
    disc: u8,
    number: u32,
    frame: Box<Frame>,
}

/// Everything outside the processor core.
pub struct Board {
    pub(crate) ram: MemBlock,
    pub(crate) scratchpad: MemBlock,
    firmware: Box<[u8]>,
    pub(crate) video_memory: VideoMemory,
    pub(crate) sound_memory: SoundMemory,
    /// The contents of the two cards, zeros in an empty slot.
    pub(crate) card_memory: [CardMemory; 2],
    /// Which card is in each slot (crate note 17). Zeros in an empty one.
    pub(crate) card_units: [[u8; 32]; 2],
    pub(crate) memory: MemoryControl,
    /// First physical address after RAM. It follows from `memory` and is not
    /// part of the state.
    ram_end: u32,
    pub(crate) interrupts: InterruptController,
    pub(crate) timers: Timers,
    pub(crate) dma: Dma,
    pub(crate) gpu: Gpu,
    pub(crate) spu: Spu,
    pub(crate) mdec: Mdec,
    pub(crate) cdc: Cdc,
    /// Transient output, drained after each part of an observed step.
    pub(crate) cd_events: Option<Vec<CdEvent>>,
    pub(crate) drive: Controller,
    /// The sector memory of the CD controller.
    pub(crate) sectors: SectorMemory,
    /// The discs of this launch, and the one under the lid.
    pub(crate) discs: DiscSet,
    pub(crate) lid: Lid,
    near: Option<Near>,
    /// The frame that the drive may read in the present part of a step.
    offered: Option<u32>,
    pub(crate) controller: ControllerPort,
    pub(crate) front: FrontSockets,
    /// The reset button is down.
    pub(crate) reset_held: bool,
    pub(crate) serial: SerialPort,
    /// Full SIO1 transceiver attached only when running under [`crate::LinkedPsx`].
    pub(crate) serial_link: Option<SerialTransceiver>,
    pub(crate) expansion2: Expansion2,
    pub(crate) beam: Beam,
    time: PsxTimebase,
    /// System clocks since power on, up to which the devices have run.
    pub(crate) clock: u64,
    /// Clocks charged to the present stretch of instructions (crate note 22),
    /// and how many of them the devices have run.
    charged: u32,
    passed: u32,
    /// The stretch ends with the instruction that brings `charged` here.
    reach: u32,
    /// Whether the present instruction has fetched a word.
    fetched: bool,
    /// DMA channels inside a chopped burst, one bit each.
    pub(crate) open: u8,
    /// Clocks left of the processor window of a chopped burst.
    pub(crate) window: u32,
    /// Clocks left of a transfer that stops the processor, and the processor
    /// window that opens after it.
    pub(crate) stopped: u32,
    pub(crate) next_window: u32,
    /// GP0 writes that have not yet reached the queue (note 9).
    pub(crate) gpu_transfer: Option<GpuTransfer>,
    pub(crate) gpu_store: Option<u32>,
    pub(crate) sound: Sound,
    /// Output not handed out yet. Not part of the state: the kernel run
    /// empties it after each part of a step.
    pub(crate) frames: Vec<[i16; 2]>,
    pub(crate) picture: Picture,
}

/// The part of a 32-bit register that a narrow load sees.
const fn lane(word: u32, offset: u32) -> u32 {
    word >> ((offset & 3) * 8)
}

const fn bytes(width: Width) -> u32 {
    match width {
        Width::Byte => 1,
        Width::Half => 2,
        Width::Word => 4,
    }
}

/// Reads `width` from a little-endian memory.
#[inline]
fn peek(memory: &[u8], offset: u32, width: Width) -> u32 {
    let at = offset as usize;
    match width {
        Width::Byte => u32::from(memory[at]),
        Width::Half => u32::from(u16::from_le_bytes(array(memory, at))),
        Width::Word => u32::from_le_bytes(array(memory, at)),
    }
}

#[inline]
fn array<const N: usize>(memory: &[u8], at: usize) -> [u8; N] {
    memory[at..at + N].try_into().expect("a slice of N bytes")
}

/// Writes `width` to a little-endian memory. The processor has refused an
/// address that is not a multiple of the width.
#[inline]
fn poke(memory: &mut MemBlock, offset: u32, width: Width, value: u32) {
    let at = offset as usize;
    // The masks tell the compiler that one page holds all the bytes.
    let written = match width {
        Width::Byte => memory.update(at, 1, |to| to[0] = value as u8),
        Width::Half => memory.update(at & !1, 2, |to| {
            to.copy_from_slice(&(value as u16).to_le_bytes());
        }),
        Width::Word => memory.update(at & !3, 4, |to| to.copy_from_slice(&value.to_le_bytes())),
    };
    assert!(written);
}

fn poke_masked(memory: &mut MemBlock, offset: u32, value: u32, mask: u32) {
    let old = peek(memory.bytes(), offset, Width::Word);
    poke(memory, offset, Width::Word, old & !mask | value & mask);
}

/// First physical address after RAM on a console.
const fn ram_end(memory: &MemoryControl) -> u32 {
    MEMORIES.ram_end(memory.ram_banks())
}

/// Where in the RAM of `memories` a processor address is. `end` is the first
/// physical address after RAM, which follows from `control`. This is the
/// answer of the full decode for RAM in one step; `None` leaves everything
/// else, and every error, to it.
#[inline]
const fn ram_offset(
    memories: &MemoryProfile,
    control: &MemoryControl,
    end: u32,
    address: u32,
) -> Option<u32> {
    let physical = match segment(address) {
        Segment::Kuseg => address,
        Segment::Kseg0 | Segment::Kseg1 => address & (PHYSICAL_LIMIT - 1),
        Segment::Kseg2 => return None,
    };
    if physical < end {
        Some(memories.ram_fold(physical, control.ram_banks()))
    } else {
        None
    }
}

/// The CD controller of a console (crate note 11).
pub(crate) const fn identity(profile: &ConsoleProfile) -> Identity {
    let japanese = matches!(profile.region, ConsoleRegion::Japan | ConsoleRegion::Asia);
    let version = match profile.board {
        Model::Pu7 | Model::Pu8Early => [0x94, 0x09, 0x19, 0xc0],
        Model::Pu8Late => [0x95, 0x07, 0x24, 0xc1],
        Model::Pu18 if japanese => [0x96, 0x09, 0x12, 0xc2],
        Model::Pu18 => [0x97, 0x01, 0x10, 0xc2],
        Model::Pu20 => [0x97, 0x08, 0x14, 0xc2],
        Model::Pu22 => [0x98, 0x06, 0x10, 0xc3],
        Model::Pu23 | Model::Pm41 => [0x99, 0x02, 0x01, 0xc3],
    };
    let area = match (profile.board, profile.region) {
        (Model::Pu7 | Model::Pu8Early, _) => Area::Unnamed,
        (_, ConsoleRegion::Japan | ConsoleRegion::Asia) => Area::Japan,
        (_, ConsoleRegion::NorthAmerica) => Area::NorthAmerica,
        (_, ConsoleRegion::Europe) => Area::Europe,
    };
    Identity { version, area }
}

/// The time grid of a console.
pub(crate) const fn timebase(profile: &ConsoleProfile) -> PsxTimebase {
    PsxTimebase::new(match (profile.video, profile.board) {
        (VideoStandard::Ntsc, _) => PsxTimingProfile::Ntsc,
        (VideoStandard::Pal, Model::Pm41) => PsxTimingProfile::PsonePal,
        (VideoStandard::Pal, _) => PsxTimingProfile::Pal,
    })
}

/// The graphics chip of a console.
pub(crate) const fn generation(profile: &ConsoleProfile) -> Generation {
    match profile.gpu {
        GpuGeneration::Early => Generation::Early,
        GpuGeneration::Later => Generation::Later,
    }
}

impl Board {
    pub(crate) fn new(profile: ConsoleProfile, firmware: Box<[u8]>, discs: DiscSet) -> Self {
        let time = timebase(&profile);
        let gpu = Gpu::new(generation(&profile));
        let beam = Beam::new(time, gpu.display());
        let first = discs.disc(0).map(|_| 0);
        let lid = Lid::from_parts(&discs, false, first).unwrap_or_default();
        let memory = MemoryControl::new();
        Self {
            ram: MemBlock::new(RAM_ID, MemClass::Volatile, MEMORIES.ram_len() as usize),
            scratchpad: MemBlock::new(SCRATCHPAD_ID, MemClass::Volatile, SCRATCHPAD_LEN as usize),
            firmware,
            video_memory: VideoMemory::new(VIDEO_ID),
            sound_memory: SoundMemory::new(SOUND_ID),
            card_memory: CARD_IDS.map(CardMemory::new),
            card_units: [[0; 32]; 2],
            memory,
            ram_end: ram_end(&memory),
            interrupts: InterruptController::new(),
            timers: Timers::new(),
            dma: Dma::new(),
            gpu,
            spu: Spu::new(),
            mdec: Mdec::new(),
            cdc: Cdc::new(),
            cd_events: None,
            drive: Controller::new(identity(&profile), first.is_some()),
            sectors: SectorMemory::new(SECTOR_ID),
            discs,
            lid,
            near: None,
            offered: None,
            controller: ControllerPort::new(),
            front: FrontSockets::new(),
            reset_held: false,
            serial: SerialPort::new(),
            serial_link: None,
            expansion2: Expansion2::new(false),
            beam,
            time,
            clock: 0,
            charged: 0,
            passed: 0,
            reach: 0,
            fetched: false,
            open: 0,
            window: 0,
            stopped: 0,
            next_window: 0,
            gpu_transfer: None,
            gpu_store: None,
            sound: Sound::new(),
            frames: Vec::new(),
            picture: Picture::default(),
        }
    }

    /// The time grid of this console.
    #[must_use]
    pub const fn timebase(&self) -> PsxTimebase {
        self.time
    }

    /// System clocks since power on.
    #[must_use]
    pub const fn clock(&self) -> u64 {
        self.clock
    }

    /// The same as ticks of the time grid.
    #[must_use]
    pub const fn edge(&self) -> u64 {
        self.clock * self.time.system_clock()
    }

    #[must_use]
    pub fn ram(&self) -> &[u8] {
        self.ram.bytes()
    }

    /// The processor's scratchpad in ascending byte order at this cut.
    #[must_use]
    pub fn scratchpad(&self) -> &[u8] {
        self.scratchpad.bytes()
    }

    pub(crate) fn firmware(&self) -> &[u8] {
        &self.firmware
    }

    #[must_use]
    pub const fn interrupts(&self) -> &InterruptController {
        &self.interrupts
    }

    #[must_use]
    pub const fn video_memory(&self) -> &VideoMemory {
        &self.video_memory
    }

    #[must_use]
    pub const fn gpu(&self) -> &Gpu {
        &self.gpu
    }

    /// Channel 2, including the current position in a drawing list.
    #[must_use]
    pub const fn gpu_dma(&self) -> &top_psx::Channel {
        self.dma.channel(Device::Gpu)
    }

    #[must_use]
    pub const fn beam(&self) -> &Beam {
        &self.beam
    }

    /// Attached SIO1 transceiver when running on the serial link bench.
    #[must_use]
    pub const fn serial_link(&self) -> Option<&SerialTransceiver> {
        self.serial_link.as_ref()
    }

    /// The interrupt input of the processor.
    pub(crate) const fn cpu_line(&self) -> bool {
        self.interrupts.cpu_line()
    }

    /// The disc in the drive.
    fn disc(&self) -> Option<(u8, &CdMedia)> {
        let position = self.lid.disc()?;
        Some((position, self.discs.disc(position)?))
    }

    /// One thing the user does to the drive.
    pub(crate) fn move_lid(&mut self, action: LidAction) -> Result<(), LidError> {
        self.lid.apply(&self.discs, action)?;
        self.drive
            .set_lid(self.lid.is_open(), self.lid.disc().is_some());
        self.step_drive(0);
        self.sync_interrupts();
        Ok(())
    }

    /// Reads the frame that the drive comes to in the next part of a step, if
    /// there is one. On an error nothing in the machine has changed.
    pub(crate) fn fetch(&mut self) -> Result<(), MediaFault> {
        let Some((disc, media)) = self.disc() else {
            return Ok(());
        };
        let due = self.drive.due(media);
        let Some((number, _)) = due.filter(|&(_, clocks)| clocks < FETCH_AHEAD) else {
            return Ok(());
        };
        let near = self.near.as_ref();
        if near.is_none_or(|near| (near.disc, near.number) != (disc, number)) {
            let mut frame = Box::new(Frame::default());
            media.read_normalized(number, &mut frame)?;
            self.near = Some(Near {
                disc,
                number,
                frame,
            });
        }
        self.offered = Some(number);
        Ok(())
    }

    /// Ends a part of a step. What the drive may read depends on the state
    /// alone, not on what the host has read before.
    pub(crate) const fn end_part(&mut self) {
        self.offered = None;
    }

    /// Lets time pass in the CD controller.
    fn step_drive(&mut self, clocks: u32) {
        let near = self.near.as_ref();
        let disc = self
            .lid
            .disc()
            .and_then(|position| self.discs.disc(position));
        let disc = disc.map(|media| Loaded {
            media,
            frame: near
                .filter(|near| self.offered == Some(near.number))
                .map(|near| (near.number, &*near.frame)),
        });
        // Only the sub-CPU can consume a command during step(). A pending
        // response blocks both acceptance and delivery until a host write.
        let observe = self.cd_events.is_some() && !self.cdc.pending();
        let waiting = if observe {
            self.cdc.waiting_command()
        } else {
            None
        };
        self.drive
            .step(clocks, &mut self.cdc, &mut self.sectors, disc);
        if observe {
            if let Some(request) = waiting
                && self.cdc.waiting_command().is_none()
            {
                let event = CdEvent::Command(top_time::Time::psx(self.edge()), request);
                if let Some(events) = &mut self.cd_events {
                    events.push(event);
                }
            }
            if let Some(event) = self.cd_response()
                && let Some(events) = &mut self.cd_events
            {
                events.push(event);
            }
        }
    }

    /// Another console with the same firmware and discs, just switched on.
    /// What is plugged in stays plugged in, the lid stays as it is, and the
    /// player's fingers stay on the buttons.
    pub(crate) fn switched_on(&self, profile: ConsoleProfile) -> Self {
        let mut board = Self::new(profile, self.firmware.clone(), self.discs.clone());
        for (port, pad) in self.front.pads().into_iter().enumerate() {
            let fresh = pad.map(|held| {
                let mut pad = DigitalPad::new();
                pad.set_buttons(held.buttons());
                pad
            });
            board.front.set_pad(port, fresh);
        }
        for (slot, card) in self.front.cards().into_iter().enumerate() {
            let contents = self.card_memory[slot].bytes().first_chunk();
            if let (Some(_), Some(contents)) = (card, contents) {
                board.front.set_card(slot, Some(MemoryCard::new()));
                board.card_memory[slot].replace(contents);
                board.card_units[slot] = self.card_units[slot];
            }
        }
        board.reset_held = self.reset_held;
        board.lid = self.lid;
        board.close_up(&profile);
        if board.lid.is_open() {
            board.step_drive(0);
            board.sync_interrupts();
        }
        board
    }

    /// Gives the drive a controller that finds the lid and the disc as they
    /// are.
    fn close_up(&mut self, profile: &ConsoleProfile) {
        let turning = !self.lid.is_open() && self.lid.disc().is_some();
        self.drive = Controller::new(identity(profile), turning);
        if self.lid.is_open() {
            self.drive.set_lid(true, false);
        }
    }

    /// The reset button (crate note 16).
    pub(crate) fn reset(&mut self, profile: &ConsoleProfile) {
        self.set_memory(MemoryControl::new());
        self.interrupts = InterruptController::new();
        self.timers = Timers::new();
        self.dma = Dma::new();
        self.gpu = Gpu::new(generation(profile));
        self.spu = Spu::new();
        self.mdec = Mdec::new();
        self.cdc = Cdc::new();
        self.close_up(profile);
        self.controller = ControllerPort::new();
        self.front.set_lines(FrontSockets::new().lines());
        self.serial = SerialPort::new();
        if let Some(link) = &mut self.serial_link {
            link.reset();
        }
        self.expansion2 = Expansion2::new(false);
        self.beam = self
            .beam
            .restarted(self.edge(), self.time, self.gpu.display());
        self.open = 0;
        self.window = 0;
        self.stopped = 0;
        self.next_window = 0;
        self.gpu_transfer = None;
        self.gpu_store = None;
        self.step_drive(0);
        self.sync_interrupts();
    }

    /// Begins a stretch of instructions that ends where a device or `target`,
    /// a tick of the time grid, needs the board (crate note 22).
    pub(crate) fn begin_stretch(&mut self, target: u64) {
        self.reach = self.quiet(target);
    }

    /// Clocks for which the processor can run on without the devices. Too few
    /// are never wrong: the stretch then ends early and another one begins.
    fn quiet(&self, target: u64) -> u32 {
        let started = self.busy_channels();
        if self.gpu_store.is_some()
            || started != 0 && self.window == 0 && self.dma.winner(self.requests(started)).is_some()
        {
            return 0;
        }
        let tick = self.time.system_clock();
        let clocks = target
            .saturating_sub(self.edge())
            .min(self.beam.left())
            .div_ceil(tick)
            .min(u64::from(self.to_sample())) as u32;
        let decoding = [Device::MdecIn, Device::MdecOut]
            .iter()
            .any(|device| started & 1 << device.index() != 0);
        [
            (self.window > 0).then_some(self.window),
            self.device_wait(true),
            self.timer_wait(),
            self.read_ahead(),
            self.mdec.wait().filter(|_| decoding),
        ]
        .into_iter()
        .flatten()
        .fold(clocks, u32::min)
    }

    /// Clocks until a device next does something that the others can see. The
    /// display, the timers and the sound have their own. Without `drawing` the
    /// graphics chip does not count.
    fn device_wait(&self, drawing: bool) -> Option<u32> {
        [
            self.drive.wait(&self.cdc),
            self.controller.wait(),
            self.front.wait(),
            self.gpu.wait().filter(|_| drawing),
        ]
        .into_iter()
        .flatten()
        .min()
    }

    /// Clocks until a timer next raises its interrupt, or fewer. One that
    /// counts lines does it at a display edge.
    fn timer_wait(&self) -> Option<u32> {
        let clocks = |which| {
            let ticks = self.timers.timer(which).ticks_to_interrupt()?;
            match self.timers.clock_source(which) {
                ClockSource::System => Some(ticks),
                ClockSource::SystemDiv8 => Some(ticks * 8 - (self.clock % 8) as u32),
                ClockSource::Dot => {
                    let left = self.beam.dots_left(ticks, self.time, self.gpu.display());
                    u32::try_from(left.div_ceil(self.time.system_clock())).ok()
                }
                ClockSource::HBlank => None,
            }
        };
        Which::ALL.into_iter().filter_map(clocks).min()
    }

    /// Clocks until [`Board::fetch`] has to look at the disc again.
    fn read_ahead(&self) -> Option<u32> {
        let (_, media) = self.disc()?;
        match self.drive.due(media)?.1 {
            0 => Some(0),
            near if near < FETCH_AHEAD => None,
            far => Some(far - FETCH_AHEAD + 1),
        }
    }

    /// Clocks until the sound chip makes its next sample.
    fn to_sample(&self) -> u32 {
        SAMPLE_DIVIDER - (self.clock % u64::from(SAMPLE_DIVIDER)) as u32
    }

    /// Ends a stretch: charges the core's own clocks, if they are not charged
    /// yet, and runs the devices to its end.
    pub(crate) fn finish(&mut self, cycles: u32) {
        self.charged += cycles;
        self.catch_up();
        self.charged = 0;
        self.passed = 0;
        self.reach = 0;
        self.fetched = false;
    }

    /// Runs the devices to the present position of the instruction, before it
    /// reaches one of them. The stretch ends with this instruction.
    fn settle(&mut self) {
        self.catch_up();
        self.reach = 0;
    }

    /// As [`Board::settle`], for a load. Registers that cannot change before
    /// the end of the stretch answer where the devices are, and the stretch
    /// goes on.
    fn settle_load(&mut self, region: Region) {
        if self.charged >= self.reach {
            return self.settle();
        }
        match region {
            Region::Interrupt(_) | Region::Dma(_) => {}
            // The status register.
            Region::Gpu(offset) if offset & 4 != 0 => {}
            // A read of the mode clears flags in it. The counter moves, and
            // has no interrupt before the end of the stretch.
            Region::Timers(offset) if offset & 0xc != 4 => self.catch_up(),
            _ => self.settle(),
        }
    }

    /// Runs the devices to the last clock charged.
    fn catch_up(&mut self) {
        let clocks = self.charged - self.passed;
        self.passed = self.charged;
        self.run(clocks);
    }

    /// Makes the sound up to the present tick.
    pub(crate) fn finish_sound(&mut self) {
        self.sound.advance(self.edge(), self.time, &mut self.frames);
    }

    /// Stops the processor for the clocks of a transfer, after which a
    /// processor window of `window` clocks opens.
    pub(crate) fn stop(&mut self, clocks: u32, window: u32) {
        self.stopped = clocks;
        self.next_window = window;
        if clocks == 0 {
            self.window = window;
        }
    }

    /// Lets one part of a stop pass.
    pub(crate) fn pass_stop(&mut self) {
        let part = self.stopped.min(PART);
        self.run(part);
        self.finish_sound();
        self.stopped -= part;
        if self.stopped == 0 {
            self.window = self.next_window;
            if self.gpu_transfer.is_some() {
                self.transfer_gpu_word();
                self.sync_interrupts();
            } else if self.gpu_store.is_some() {
                self.retry_gpu_store();
            }
        }
    }

    /// Lets one part of a stop pass, or all the words of a write to the
    /// graphics chip that can go before the others: up to the first that
    /// reaches `target`, a tick of the time grid (crate note 23). Returns the
    /// number of parts.
    pub(crate) fn pass_words(&mut self, target: u64) -> u32 {
        let (mut clocks, mut parts) = (0, 0);
        if self.gpu_transfer.is_some() {
            let tick = self.time.system_clock();
            // A part begins before the first and ends before the second.
            let begin = [self.device_wait(false), self.read_ahead()]
                .into_iter()
                .flatten()
                .map(u64::from)
                .fold(target.saturating_sub(self.edge()).div_ceil(tick), u64::min);
            let end = self.beam.left().div_ceil(tick);
            while self.gpu_transfer.is_some()
                && clocks < begin
                && clocks + u64::from(self.stopped) < end
            {
                let part = self.stopped;
                self.gpu.advance(part, &mut self.video_memory);
                self.stopped = 0;
                self.window = self.next_window;
                self.transfer_gpu_word();
                clocks += u64::from(part);
                parts += 1;
            }
        }
        if parts == 0 {
            self.pass_stop();
            return 1;
        }
        // A window that the last word has opened begins after this time.
        let window = core::mem::take(&mut self.window);
        self.pass(clocks as u32, false);
        self.window = window;
        self.finish_sound();
        parts
    }

    /// Lets time pass in every device.
    pub(crate) fn run(&mut self, clocks: u32) {
        self.pass(clocks, true);
    }

    /// Lets time pass in every device, or in all but the graphics chip if it
    /// has had this time already. Each round ends where a device next does
    /// something the others can see.
    fn pass(&mut self, clocks: u32, drawing: bool) {
        let mut left = clocks;
        while left > 0 {
            let tick = self.time.system_clock();
            // The clock with a display edge is a round of its own, so that
            // the edge comes before the timer counts in it.
            let to_edge = self.beam.left().div_ceil(tick);
            let round = left
                .min((to_edge - 1).max(1) as u32)
                .min(self.to_sample())
                .min(self.device_wait(drawing).unwrap_or(u32::MAX).max(1));
            self.round(round, drawing);
            left -= round;
        }
    }

    /// One round, in the order of ADR-0053 §4 item 5. That order lives here
    /// and nowhere else. DMA requests are levels, read when a channel is
    /// chosen, and the processor sees the interrupt line at its next
    /// instruction.
    fn round(&mut self, clocks: u32, drawing: bool) {
        let before = self.clock;
        self.clock += u64::from(clocks);

        let ticks = u64::from(clocks) * self.time.system_clock();
        let (dots, edges) = self
            .beam
            .advance(ticks, self.edge(), self.time, self.gpu.display());
        if let Some(level) = edges.vertical {
            self.interrupts.set_line(Source::VBlank, level);
        }
        match edges.horizontal {
            Some(false) => self.show_position(),
            Some(true) => {
                let now = self.edge();
                self.picture
                    .read(&self.beam, &self.video_memory, now, self.time);
            }
            None => {}
        }

        if let Some(level) = edges.horizontal {
            self.timers
                .timer_mut(Which::Timer0)
                .blank(Which::Timer0, level);
        }
        if let Some(level) = edges.vertical {
            self.timers
                .timer_mut(Which::Timer1)
                .blank(Which::Timer1, level);
        }
        let eighths = (self.clock / 8 - before / 8) as u32;
        let lines = u32::from(edges.horizontal == Some(true));
        for (which, source) in [
            (Which::Timer0, Source::Timer0),
            (Which::Timer1, Source::Timer1),
            (Which::Timer2, Source::Timer2),
        ] {
            let count = match self.timers.clock_source(which) {
                ClockSource::System => clocks,
                ClockSource::SystemDiv8 => eighths,
                ClockSource::Dot => dots,
                ClockSource::HBlank => lines,
            };
            let Hits { irq_edges, .. } = self.timers.timer_mut(which).step(count);
            if irq_edges > 0 {
                self.interrupts.pulse(source);
            }
        }

        if self.clock % u64::from(SAMPLE_DIVIDER) == 0 {
            let disc = self.drive.sample(&mut self.cdc, &self.sectors);
            let sample = self.spu.step(&mut self.sound_memory, disc, [0; 2]);
            self.finish_sound();
            self.sound.push(sample);
        }

        self.step_drive(clocks);

        if let Some(level) = self.front.step(clocks) {
            self.controller.set_acknowledge(level);
        }
        if self.controller.step(clocks) {
            let sent = self.controller.sending();
            let received = self.front.exchange(sent, &mut self.card_memory);
            self.controller.finish(received);
            self.controller.start();
        }

        self.mdec.step(clocks);
        if drawing {
            self.gpu.advance(clocks, &mut self.video_memory);
        }
        self.window = self.window.saturating_sub(clocks);
        self.sync_interrupts();
    }

    /// Tells the graphics chip where the display is, using the registers
    /// latched at the start of the line.
    fn show_position(&mut self) {
        let shown = self.beam.shown();
        let odd_line = if self.beam.in_vblank() {
            false
        } else if shown.shows_half_the_lines() {
            self.beam.odd_field()
        } else {
            self.beam.row() & 1 != 0
        };
        self.gpu
            .set_position(self.beam.status_field_odd(), odd_line);
    }

    /// Copies the request levels of the devices to the interrupt controller.
    pub(crate) fn sync_interrupts(&mut self) {
        let serial = self
            .serial_link
            .as_ref()
            .map_or_else(|| self.serial.interrupt(), SerialTransceiver::interrupt);
        for (source, level) in [
            (Source::Gpu, self.gpu.interrupt()),
            (Source::Cdrom, self.cdc.interrupt()),
            (Source::Dma, self.dma.master_flag()),
            (Source::Controller, self.controller.interrupt()),
            (Source::Serial, serial),
            (Source::Spu, self.spu.interrupt()),
        ] {
            self.interrupts.set_line(source, level);
        }
    }

    /// A refused write can be retried only if drawing will make space.
    pub(crate) fn write_gpu(&mut self, word: u32) -> Option<u32> {
        if self.gpu.write_port0(word) {
            self.gpu.advance(0, &mut self.video_memory);
        } else if self.gpu.generation() == Generation::Later {
            return self.gpu.wait();
        }
        None
    }

    /// An instruction can finish while its GP0 store still waits (note 9).
    pub(crate) fn retry_gpu_store(&mut self) {
        if let Some(word) = self.gpu_store {
            if let Some(wait) = self.write_gpu(word) {
                let window = self.window;
                self.window = 0;
                self.stop(wait.min(PART), window);
            } else {
                self.gpu_store = None;
            }
            self.sync_interrupts();
        }
    }

    /// Replaces the memory control registers.
    pub(crate) const fn set_memory(&mut self, memory: MemoryControl) {
        self.memory = memory;
        self.ram_end = ram_end(&self.memory);
    }

    /// The short way to RAM, in front of `locate`. The one bank of a console
    /// is a constant here, so the bank registers are not read.
    #[inline]
    fn ram_offset(&self, address: u32) -> Option<u32> {
        debug_assert_eq!(self.ram_end, ram_end(&self.memory));
        ram_offset(&MEMORIES, &self.memory, self.ram_end, address)
    }

    /// Finds the region of an address and checks its window.
    fn locate(&mut self, address: u32) -> Result<Region, BusFault> {
        let Access::Bus { physical, .. } = translate(address) else {
            return Err(BusFault);
        };
        MEMORIES.select(&mut self.memory, physical).ok_or(BusFault)
    }

    /// Clocks a load from a region adds (crate note 2).
    fn load_clocks(&self, region: Region, width: Width) -> u32 {
        match region {
            Region::Ram(_) => RAM_LOAD,
            Region::Scratchpad(_) => 0,
            _ => self
                .memory
                .access_clocks(region, bytes(width), false)
                .unwrap_or(INTERNAL_LOAD),
        }
    }

    /// The CD controller's register for byte `index` of an access.
    fn disc_port(&self, offset: u32, index: u32) -> u8 {
        let steps = self
            .memory
            .delay_size(top_psx::Register::CdromDelay)
            .is_some_and(top_psx::DelaySize::auto_increment);
        ((offset + if steps { index } else { 0 }) & 3) as u8
    }

    /// Reads a device register.
    fn read_device(&mut self, region: Region, width: Width) -> u32 {
        match region {
            Region::MemoryControl(offset) => lane(self.memory.read(offset).unwrap_or(0), offset),
            Region::RamSize => self.memory.ram_size(),
            Region::Interrupt(offset) => {
                let word = if offset & 4 == 0 {
                    self.interrupts.read_stat()
                } else {
                    self.interrupts.read_mask()
                };
                lane(word, offset)
            }
            Region::Dma(offset) => lane(self.dma.read(offset).unwrap_or(0), offset),
            Region::Timers(offset) => lane(self.timers.read(offset).unwrap_or(0), offset),
            Region::Gpu(offset) => {
                let word = if offset & 4 == 0 {
                    let word = self.gpu.read_port0(&self.video_memory);
                    // The end of a copy lets waiting commands go on.
                    self.gpu.advance(0, &mut self.video_memory);
                    word
                } else {
                    self.gpu.read_status()
                };
                lane(word, offset)
            }
            Region::Mdec(offset) => {
                let word = if offset & 4 == 0 {
                    self.mdec.read_data()
                } else {
                    self.mdec.read_status()
                };
                lane(word, offset)
            }
            Region::Spu(offset) => {
                let low = u32::from(self.spu.read(offset & !1));
                match width {
                    Width::Word => low | u32::from(self.spu.read(offset | 2)) << 16,
                    Width::Half => low,
                    Width::Byte => low >> ((offset & 1) * 8),
                }
            }
            Region::Cdrom(offset) => (0..bytes(width)).fold(0, |word, index| {
                let port = self.disc_port(offset, index);
                word | u32::from(self.cdc.read(port, &self.sectors)) << (index * 8)
            }),
            Region::ControllerPort(offset) => self.read_controller(offset, width),
            Region::SerialPort(offset) => self.read_serial(offset),
            Region::Expansion1(offset) => (0..bytes(width)).fold(0, |word, index| {
                word | u32::from(ParallelPort::Empty.read(offset + index)) << (index * 8)
            }),
            Region::Expansion2(offset) => (0..bytes(width)).fold(0, |word, index| {
                word | u32::from(self.expansion2.read(offset + index)) << (index * 8)
            }),
            Region::Expansion3(_) => u32::MAX,
            _ => 0,
        }
    }

    fn read_controller(&mut self, offset: u32, width: Width) -> u32 {
        match (offset & 0xe, width) {
            (0x0, Width::Byte) => u32::from(self.controller.read_data()),
            (0x0, Width::Half) => u32::from(self.controller.read_data_half()),
            (0x0, Width::Word) => self.controller.read_data_word(),
            (0x4 | 0x6, _) => lane(self.controller.read_status(), offset),
            (0x8, Width::Word) => {
                u32::from(self.controller.read_mode())
                    | u32::from(self.controller.read_control()) << 16
            }
            (0x8, _) => lane(u32::from(self.controller.read_mode()), offset & 1),
            (0xa, _) => lane(u32::from(self.controller.read_control()), offset & 1),
            (0xe, _) => lane(u32::from(self.controller.read_baud()), offset & 1),
            _ => 0,
        }
    }

    fn read_serial(&mut self, offset: u32) -> u32 {
        let word = if let Some(link) = &mut self.serial_link {
            match offset & 0xe {
                0x0 | 0x2 => link.read_data(),
                0x4 | 0x6 => link.read_status(),
                0x8 => u32::from(link.read_mode()),
                0xa => u32::from(link.read_control()),
                0xe => u32::from(link.read_baud()),
                _ => 0,
            }
        } else {
            match offset & 0xe {
                0x0 | 0x2 => self.serial.read_data(),
                0x4 | 0x6 => self.serial.read_status(),
                0x8 => u32::from(self.serial.read_mode()),
                0xa => u32::from(self.serial.read_control()),
                0xe => u32::from(self.serial.read_baud()),
                _ => 0,
            }
        };
        lane(word, if offset & 8 == 0 { offset } else { offset & 1 })
    }

    fn write_serial(&mut self, offset: u32, width: Width, value: u32) {
        if let Some(link) = &mut self.serial_link {
            match offset & 0xe {
                0x0 => link.write_data(value as u8),
                0x8 => {
                    link.write_mode(value as u16);
                    if width == Width::Word {
                        link.write_control((value >> 16) as u16);
                    }
                }
                0xa => link.write_control(value as u16),
                0xe => link.write_baud(value as u16),
                _ => {}
            }
        } else {
            match offset & 0xe {
                0x0 => self.serial.write_data(value as u8),
                0x8 => {
                    self.serial.write_mode(value as u16);
                    if width == Width::Word {
                        self.serial.write_control((value >> 16) as u16);
                    }
                }
                0xa => self.serial.write_control(value as u16),
                0xe => self.serial.write_baud(value as u16),
                _ => {}
            }
        }
    }

    /// Writes a device register. `value` is the whole register of the
    /// processor (crate note 3).
    fn write_device(&mut self, region: Region, width: Width, value: u32) {
        let shifted = |offset: u32| value << ((offset & 3) * 8);
        match region {
            Region::MemoryControl(offset) => {
                self.memory.write(offset, shifted(offset));
            }
            Region::RamSize => {
                self.memory.write_ram_size(value);
                self.ram_end = ram_end(&self.memory);
            }
            Region::Interrupt(offset) if offset & 4 == 0 => {
                self.interrupts.write_stat(shifted(offset));
            }
            Region::Interrupt(offset) => self.interrupts.write_mask(shifted(offset)),
            Region::Dma(offset) => {
                // The board sees the rise as a level (`sync_interrupts`).
                self.dma.write(offset, shifted(offset));
                self.open &= self.busy_channels();
            }
            Region::Timers(offset) => {
                let (horizontal, vertical) = (self.beam.in_hblank(), self.beam.in_vblank());
                self.timers
                    .write(offset, shifted(offset), horizontal, vertical);
            }
            Region::Gpu(offset) => {
                if offset & 4 == 0 {
                    let word = shifted(offset);
                    if self.write_gpu(word).is_some() {
                        self.gpu_store = Some(word);
                    }
                } else {
                    let word = shifted(offset);
                    self.gpu.write_port1(word);
                    if word & 0x3f00_0000 == 0 {
                        self.beam.reset_field_flag();
                    }
                }
            }
            Region::Mdec(offset) => {
                if offset & 4 == 0 {
                    self.mdec.write_data(shifted(offset));
                } else {
                    self.mdec.write_control(shifted(offset));
                }
            }
            Region::Spu(offset) => match width {
                Width::Word => {
                    self.spu.write(offset, value as u16);
                    self.spu.write(offset | 2, (value >> 16) as u16);
                }
                Width::Half => self.spu.write(offset, value as u16),
                // The chip has no byte lanes: an odd address is not
                // written (`choice`).
                Width::Byte if offset & 1 == 0 => self.spu.write(offset, value as u16),
                Width::Byte => {}
            },
            Region::Cdrom(offset) => {
                for index in 0..bytes(width) {
                    let port = self.disc_port(offset, index);
                    self.cdc.write(port, (value >> (index * 8)) as u8);
                }
                // The controller may take a command or go on with a response.
                self.step_drive(0);
            }
            Region::ControllerPort(offset) => {
                match offset & 0xe {
                    0x0 => self.controller.write_data(value as u8),
                    0x8 => {
                        self.controller.write_mode(value as u16);
                        if width == Width::Word {
                            self.controller.write_control((value >> 16) as u16);
                        }
                    }
                    0xa => self.controller.write_control(value as u16),
                    0xe => self.controller.write_baud(value as u16),
                    _ => {}
                }
                // The select lines follow the control register.
                if self.front.select(self.controller.selected()) {
                    self.controller.set_acknowledge(false);
                }
                self.controller.start();
            }
            Region::SerialPort(offset) => self.write_serial(offset, width, value),
            Region::Expansion2(offset) => {
                for index in 0..bytes(width) {
                    // Retail consoles have no debug serial chip to send to.
                    let _ = self
                        .expansion2
                        .write(offset + index, (value >> (index * 8)) as u8);
                }
            }
            _ => {}
        }
        self.sync_interrupts();
    }

    /// One bit for each DMA channel that is started.
    pub(crate) fn busy_channels(&self) -> u8 {
        Device::ALL
            .into_iter()
            .filter(|&device| self.dma.channel(device).busy())
            .fold(0, |bits, device| bits | 1 << device.index())
    }
}

/// The accesses that do not reach RAM.
impl Board {
    #[inline(never)]
    fn fetch_outside_ram(&mut self, address: u32) -> Result<u32, BusFault> {
        let region = self.locate(address)?;
        let (word, clocks) = match region {
            Region::Ram(_) => unreachable!("`ram_offset` answers for RAM"),
            Region::Firmware(offset) => (
                peek(&self.firmware, offset, Width::Word),
                self.load_clocks(region, Width::Word),
            ),
            Region::Expansion1(_) => (
                self.read_device(region, Width::Word),
                self.load_clocks(region, Width::Word),
            ),
            // Nothing else can hold code (`top_psx::map`, quirk 7; for the
            // device registers a `choice`).
            _ => return Err(BusFault),
        };
        self.fetched = true;
        self.charged += clocks;
        Ok(word)
    }

    #[inline(never)]
    fn load_outside_ram(&mut self, address: u32, width: Width) -> Result<u32, BusFault> {
        let region = self.locate(address)?;
        let value = match region {
            Region::Ram(_) => unreachable!("`ram_offset` answers for RAM"),
            Region::Scratchpad(offset) => peek(self.scratchpad.bytes(), offset, width),
            Region::Firmware(offset) => peek(&self.firmware, offset, width),
            _ => {
                self.settle_load(region);
                let value = self.read_device(region, width);
                self.sync_interrupts();
                value
            }
        };
        self.charged += self.load_clocks(region, width);
        Ok(value & width.mask())
    }

    #[inline(never)]
    fn store_outside_ram(
        &mut self,
        address: u32,
        width: Width,
        value: u32,
    ) -> Result<(), BusFault> {
        match self.locate(address)? {
            Region::Ram(_) => unreachable!("`ram_offset` answers for RAM"),
            Region::Scratchpad(offset) => poke(&mut self.scratchpad, offset, width, value),
            Region::Firmware(_) => {}
            region => {
                self.settle();
                self.write_device(region, width, value);
            }
        }
        Ok(())
    }

    #[inline(never)]
    fn store_partial_outside_ram(
        &mut self,
        address: u32,
        value: u32,
        mask: u32,
    ) -> Result<(), BusFault> {
        match self.locate(address)? {
            Region::Ram(_) => unreachable!("`ram_offset` answers for RAM"),
            Region::Scratchpad(offset) => poke_masked(&mut self.scratchpad, offset, value, mask),
            Region::Firmware(_) => {}
            // A device register takes the word with the other bytes zero
            // (`choice`).
            region => {
                self.settle();
                self.write_device(region, Width::Word, value & mask);
            }
        }
        Ok(())
    }
}

impl Bus for Board {
    #[inline]
    fn fetch(&mut self, address: u32) -> Result<u32, BusFault> {
        let Some(offset) = self.ram_offset(address) else {
            return self.fetch_outside_ram(address);
        };
        self.charged += if self.fetched {
            RAM_FETCH_NEXT
        } else {
            RAM_FETCH
        };
        self.fetched = true;
        Ok(peek(self.ram.bytes(), offset, Width::Word))
    }

    #[inline]
    fn load(&mut self, address: u32, width: Width) -> Result<u32, BusFault> {
        let Some(offset) = self.ram_offset(address) else {
            return self.load_outside_ram(address, width);
        };
        self.charged += RAM_LOAD;
        Ok(peek(self.ram.bytes(), offset, width))
    }

    #[inline]
    fn store(&mut self, address: u32, width: Width, value: u32) -> Result<(), BusFault> {
        let Some(offset) = self.ram_offset(address) else {
            return self.store_outside_ram(address, width, value);
        };
        poke(&mut self.ram, offset, width, value);
        Ok(())
    }

    #[inline]
    fn store_partial(&mut self, address: u32, value: u32, mask: u32) -> Result<(), BusFault> {
        let Some(offset) = self.ram_offset(address) else {
            return self.store_partial_outside_ram(address, value, mask);
        };
        poke_masked(&mut self.ram, offset, value, mask);
        Ok(())
    }

    #[inline]
    fn spend(&mut self, cycles: u32) -> bool {
        self.charged += cycles;
        self.fetched = false;
        self.charged < self.reach
    }
}

#[cfg(test)]
mod tests {
    use alloc::{boxed::Box, vec};

    use top_disc::DiscSet;
    use top_psx::{
        Access, Board as Model, ConsoleProfile, ConsoleRegion, MemoryControl, MemoryProfile,
        Region, map::FIRMWARE_LEN, translate,
    };
    use top_r3000::{Bus, Width};

    use super::{Board, ram_offset};

    fn board() -> Board {
        let profile = ConsoleProfile::new(Model::Pu18, ConsoleRegion::NorthAmerica);
        let firmware: Box<[u8]> = vec![0; FIRMWARE_LEN as usize].into();
        Board::new(profile, firmware, DiscSet::default())
    }

    #[test]
    fn the_short_way_to_ram_agrees_with_the_decoder() {
        // One bank of 1, 2 and 8 MiB, then two banks of 1, 2 and 8.
        let sizes = [
            (0x0088, 0x0010_0000),
            (0x0888, 0x0020_0000),
            (0x0b88, 0x0080_0000),
            (0x0488, 0x0020_0000),
            (0x0c88, 0x0040_0000),
            (0x0f88, 0x0100_0000),
        ];
        let mut board = board();
        for (value, end) in sizes {
            board.store(0x1f80_1060, Width::Word, value).unwrap();
            assert_eq!(board.memory.ram_banks().end(), end);
            let edges = [
                0,
                4,
                0x001f_fffc,
                0x0020_0000,
                end - 4,
                end,
                0x007f_fffc,
                0x0080_0000,
                0x1f80_0000,
                0x1fff_fffc,
            ];
            for segment in (0..8).map(|top| top << 29) {
                for address in edges.map(|edge| segment | edge) {
                    let expected = match board.locate(address) {
                        Ok(Region::Ram(offset)) => Some(offset),
                        _ => None,
                    };
                    let short = board.ram_offset(address);
                    assert_eq!(short, expected, "{value:#x} {address:#x}");
                    let reached = address & 0x1fff_ffff < end.min(0x0080_0000)
                        && matches!(segment, 0 | 0x8000_0000 | 0xa000_0000);
                    assert_eq!(short.is_some(), reached, "{value:#x} {address:#x}");
                }
            }
        }
    }

    #[test]
    fn the_short_way_to_two_banks_agrees_with_the_decoder() {
        const MIB: u32 = 1 << 20;
        let memories = MemoryProfile::board([2 * MIB, 2 * MIB], 4 * MIB).unwrap();
        // The first bank alone, then two windows of 2, 4 and 8 MiB. Each
        // has the address where the second bank starts.
        for (value, second) in [
            (0x0888, None),
            (0x0c88, Some(2 * MIB)),
            (0x0788, Some(4 * MIB)),
            (0x0f88, Some(8 * MIB)),
        ] {
            let mut control = MemoryControl::new();
            control.write_ram_size(value);
            let end = memories.ram_end(control.ram_banks());
            assert_eq!(end, second.map_or(2 * MIB, |second| 2 * second));
            let short = |address| ram_offset(&memories, &control, end, address);
            if let Some(second) = second {
                assert_eq!(short(second - 4), Some(2 * MIB - 4), "{value:#x}");
                assert_eq!(short(second), Some(2 * MIB), "{value:#x}");
            }
            for top in 0..8_u32 {
                for edge in (0..=16).flat_map(|at| [at * MIB, at * MIB + MIB - 4]) {
                    let address = top << 29 | edge;
                    let mut registers = control;
                    let found = match translate(address) {
                        Access::Bus { physical, .. } => memories.select(&mut registers, physical),
                        _ => None,
                    };
                    let expected = match found {
                        Some(Region::Ram(offset)) => Some(offset),
                        _ => None,
                    };
                    assert_eq!(short(address), expected, "{value:#x} {address:#x}");
                }
            }
        }
    }

    #[test]
    fn ram_takes_each_width() {
        let mut board = board();
        board.store(0x1f80_1060, Width::Word, 0x0b88).unwrap();
        let fill = |board: &mut Board| board.store(0x8000_0ffc, Width::Word, 0x1122_3344);
        for (address, width, left, read) in [
            (0x0000_0fff, Width::Byte, 0xdd22_3344, 0xdd),
            (0x8000_0ffc, Width::Byte, 0x1122_33dd, 0xdd),
            (0xa000_0ffe, Width::Half, 0xccdd_3344, 0xccdd),
            (0x8060_0ffc, Width::Word, 0xaabb_ccdd, 0xaabb_ccdd),
        ] {
            fill(&mut board).unwrap();
            board.store(address, width, 0xaabb_ccdd).unwrap();
            assert_eq!(board.load(0x0ffc, Width::Word), Ok(left));
            assert_eq!(board.load(address, width), Ok(read));
            assert_eq!(Bus::fetch(&mut board, 0x0ffc), Ok(left));
        }
        fill(&mut board).unwrap();
        board
            .store_partial(0x0ffc, 0xaabb_ccdd, 0x00ff_ff00)
            .unwrap();
        assert_eq!(board.load(0x0ffc, Width::Word), Ok(0x11bb_cc44));
    }
}
