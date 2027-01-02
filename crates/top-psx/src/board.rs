// SPDX-License-Identifier: MPL-2.0
//! The common board: memory, the bus of the processor, and the passing of
//! time in the devices that every PlayStation design has.
//!
//! # Overview
//!
//! What only one design has is its [`Endpoint`]. The board asks it for the
//! next event, lets time pass in it, and sends it the accesses to its windows.
//!
//! The processor runs without the devices up to the next event (note 22),
//! and `CommonBoard::quiet` is the one list of these events. A device
//! that changes an interrupt, a request line or a state the program can see by
//! the passing of time alone has to be in that list. Those of an arcade board
//! get there through [`Endpoint::wait`].
//!
//! The processor, its coprocessors and the saved state belong to the machine
//! that owns the board. The registers and counters are public for it: it saves
//! them, and puts them back after it has checked them.
//!
//! # Register / port map
//!
//! See [`crate::map`] for the regions.
//!
//! # Behaviour and quirks
//!
//! The numbers are those that the console's machine uses. It has the ones that
//! are missing here (`top-machine-psx`).
//!
//! ## Bus, display and transfers
//!
//! 1. **Position of an access.** Devices run up to the clocks charged so far
//!    in the instruction, then the access takes effect. RAM, the scratchpad
//!    and the firmware hold nothing a device changes inside an instruction,
//!    so an access to them does not run the devices.
//! 2. **Waits** (`single-source (Mednafen)` \[1], U-4501). A load from RAM
//!    takes five clocks more, one from a device inside the processor package
//!    three, and one from the scratchpad none. The first word an instruction
//!    fetches from RAM takes four and each further word of a cache refill
//!    one. Regions outside the package use the delay registers. A store
//!    takes none: the write queue is not modelled.
//! 3. **Narrow accesses.** A device register is 32 bits wide, or 16 in the
//!    sound chip and 8 in the CD controller. A narrow store shifts the whole
//!    register of the processor to its byte lane (`single-source (Mednafen)`
//!    \[2]). An access wider than the CD controller's bus repeats one address,
//!    or steps through them if its delay register says so.
//! 4. **Line** (`single-source (Mednafen)` \[3]). The last 200 video clocks
//!    of a line are the horizontal blank that the timers see. The next line
//!    begins when it ends. The dot counter restarts with each line and counts
//!    whole dots.
//! 5. **Vertical blank** (`single-source (Mednafen)` \[3], `doc (psx-spx)` \[4]).
//!    It begins at the line the display range ends at (`Y2`) and ends at the
//!    line the range starts at (`Y1`). Both are tested at the start of a line
//!    only. Outside the display range, `GPUSTAT.31` holds `Y & 1`; inside it,
//!    `GPUSTAT.31` holds the LSB of the VRAM row being scanned out
//!    (`(Y + row) & 1` in 240-line mode, `(Y + short_frame) & 1` in 480i),
//!    which also selects the rows skipped when `GP0(E1h).10 = 0`.
//! 6. **Lines per field** (`doc (psx-spx)` \[4]). 263 or 314; interlaced, 263
//!    and 262 or 313 and 312 in turn. The mode is read at line zero. The field
//!    flag (`1` = long 263/313-line frame, `0` = short 262/312-line frame) is
//!    retained while interlace is off, reset to long by `GP1(00h)`, and
//!    toggles on the last scanline of each interlaced frame (before line zero)
//!    in `GPUSTAT.13` on GPU-2 (always `0` on GPU-0).
//! 7. **Edges between two system clocks** take effect at the later one
//!    (`choice`).
//! 8. **DMA.** One uninterrupted part is served after each instruction: a
//!    burst, a window of a chopped burst, a block, or a list node. While the
//!    processor window of a chopped burst is open no channel runs
//!    (`choice`).
//! 9. **Drawing.** Each GP0 word of a DMA write arrives after its bus
//!    clocks, including the header for the first word of a list node.
//!    Within the node the FIFO takes words while the chip draws. Between
//!    nodes the CPU runs and selection waits for a new request. Thus a list
//!    can finish before its last draw, but a mode 2 transfer cannot fetch
//!    the next header during that draw (GPU notes 9, 26–28, DMA note 9).
//!    On the later chip a CPU or DMA write refused by a full queue waits
//!    for drawing to make room. Without a running command (a readback
//!    blocking the queue) the word is lost (`choice`, U-4521).
//! 10. **Unused addresses** of the I/O page read zero and ignore stores
//!     (`single-source (Mednafen)` \[2], U-4582).
//!
//! ## Picture
//!
//! 13. **Picture.** The graphics chip's registers count from the start of a
//!     line (`single-source (Mednafen)` \[3]) and its video memory is read when
//!     the horizontal blank begins (`choice`: the real chip reads during the
//!     line). Rows are counted from the end of the vertical blank.
//!
//! ## Sound
//!
//! 15. **Sound.** The chip's 44.1 kHz samples pass the resampler of
//!     `top_audio` to the 48 kHz grid of the host. Frame n belongs to tick n
//!     of that grid, and one on a cut belongs to the next run.
//!
//! ## Running ahead of the devices
//!
//! 22. **Stretches.** What devices do between two events of theirs depends
//!     on the clocks that pass and not on how they are divided. With no
//!     debugger attached, the processor therefore runs a stretch of
//!     instructions, and the devices catch up at its end. A stretch ends with
//!     the first instruction that reaches a device register, the target of the
//!     run, or the clock of the next event: a display edge, a sound sample, an
//!     interrupt of a timer, the end of a processor window, whatever the other
//!     devices wait for, and the clock from which the host has to read a frame
//!     of the disc. While a channel can run, it is one instruction. A load
//!     from the interrupt controller, the DMA controller, the status of the
//!     graphics chip, or the counter or target of a timer does not end it:
//!     only such an event changes the first three, and the devices catch up
//!     before a timer answers. Memory, picture, sound and the saved state are
//!     those of a machine that stops after each instruction.
//! 23. **Words for the graphics chip.** While a DMA write to GP0 stops the
//!     processor, the other devices and the graphics chip meet only at a
//!     display edge: there the video memory is read and the chip learns the
//!     line. Between two edges the chip therefore takes its words one after
//!     the other, each at its own clock (note 9), and the other devices then
//!     pass the same time at once. This ends with the write, the target of
//!     the run, the last word before the edge, and the clock at which another
//!     device does something or the host has to read a frame of the disc.
//!     Interrupt requests are levels that only the processor takes back, so
//!     they reach the interrupt controller together.
//!
//! # Known unknowns
//!
//! - U-4501: access times. U-4521: drawing time. U-4582: unused addresses.
//!
//! # References
//!
//! 1. Mednafen `psx`:
//!    `ref: beetle-psx-libretro@afb665d0b73fe47baac70106baf85802ac0f57a2:mednafen/psx/cpu.c:1220-1255,1395-1500`.
//! 2. The same, `libretro.c:1960-2420`.
//! 3. The same, `mednafen/psx/gpu.c:1227-1350`.
//! 4. `psx-spx`, hardware-measured GPU status and draw-to-display pages:
//!    <https://psx-spx.consoledev.net/dev/ps1/gpu/status-register/> and
//!    <https://psx-spx.consoledev.net/dev/ps1/gpu/misc/>. Community
//!    specification, measured on v0 and v2 consoles.
//!
//! The first three were read for behaviour.

use alloc::{boxed::Box, vec::Vec};

use top_mdec::Mdec;
use top_psx_gpu::{Generation, Gpu, VideoMemory};
use top_psx_spu::{SoundMemory, Spu};
use top_r3000::{Bus, BusFault, Width};
use top_state::{MemBlock, MemClass, MemId};
use top_time::PsxTimebase;

use crate::{
    Access, ControllerPort, Device, Dma, InterruptController, MemoryControl, MemoryProfile, Region,
    Source, Timers,
    beam::Beam,
    clock::SAMPLE_DIVIDER,
    endpoint::{Endpoint, Place, Window, bytes, lane},
    map::{PHYSICAL_LIMIT, SCRATCHPAD_LEN, Segment, segment},
    output::{Picture, Sound},
    timers::{ClockSource, Hits, Which},
    transfer::GpuTransfer,
    translate,
};

/// Clocks of one part of a stopped processor, after which the machine gives
/// control back. Shorter than the shown part of a line.
pub const PART: u32 = 512;

/// Extra clocks of a load (note 2).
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
/// The last memory of the common board. Those of an endpoint follow it.
pub const SOUND_ID: MemId = MemId {
    path: [3, 0, 0, 0],
    key: 1,
};
const _: () = assert!(MemId::ordered(&[RAM_ID, SCRATCHPAD_ID, VIDEO_ID, SOUND_ID]));

/// Everything outside the processor core.
pub struct CommonBoard<E> {
    pub ram: MemBlock,
    pub scratchpad: MemBlock,
    /// The program ROM at the reset address.
    firmware: Box<[u8]>,
    pub video_memory: VideoMemory,
    pub sound_memory: SoundMemory,
    pub(crate) memory: MemoryControl,
    /// First physical address after RAM. It follows from `memory` and is not
    /// part of the state.
    ram_end: u32,
    pub interrupts: InterruptController,
    pub timers: Timers,
    pub dma: Dma,
    pub gpu: Gpu,
    pub spu: Spu,
    pub mdec: Mdec,
    pub controller: ControllerPort,
    /// The devices that only this design has.
    pub endpoint: E,
    pub beam: Beam,
    time: PsxTimebase,
    /// System clocks since power on, up to which the devices have run.
    pub clock: u64,
    /// Clocks charged to the present stretch of instructions (note 22),
    /// and how many of them the devices have run.
    charged: u32,
    passed: u32,
    /// The stretch ends with the instruction that brings `charged` here.
    reach: u32,
    /// Whether the present instruction has fetched a word.
    fetched: bool,
    /// DMA channels inside a chopped burst, one bit each.
    pub open: u8,
    /// Clocks left of the processor window of a chopped burst.
    pub window: u32,
    /// Clocks left of a transfer that stops the processor, and the processor
    /// window that opens after it.
    pub stopped: u32,
    pub next_window: u32,
    /// GP0 writes that have not yet reached the queue (note 9).
    pub gpu_transfer: Option<GpuTransfer>,
    pub gpu_store: Option<u32>,
    pub sound: Sound,
    /// Output not handed out yet. Not part of the state: the kernel run
    /// empties it after each part of a step.
    pub frames: Vec<[i16; 2]>,
    pub picture: Picture,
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

#[inline]
fn poke_masked(memory: &mut MemBlock, offset: u32, value: u32, mask: u32) {
    let old = peek(memory.bytes(), offset, Width::Word);
    poke(memory, offset, Width::Word, old & !mask | value & mask);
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

impl<E: Endpoint> CommonBoard<E> {
    /// A board that is just switched on. `firmware` has the length that the
    /// memories of the endpoint name.
    #[must_use]
    pub fn new(
        time: PsxTimebase,
        generation: Generation,
        firmware: Box<[u8]>,
        endpoint: E,
    ) -> Self {
        let gpu = Gpu::new(generation);
        let beam = Beam::new(time, gpu.display());
        let memory = MemoryControl::new();
        Self {
            ram: MemBlock::new(RAM_ID, MemClass::Volatile, E::MEMORIES.ram_len() as usize),
            scratchpad: MemBlock::new(SCRATCHPAD_ID, MemClass::Volatile, SCRATCHPAD_LEN as usize),
            firmware,
            video_memory: VideoMemory::new(VIDEO_ID),
            sound_memory: SoundMemory::new(SOUND_ID),
            memory,
            ram_end: Self::end_of_ram(&memory),
            interrupts: InterruptController::new(),
            timers: Timers::new(),
            dma: Dma::new(),
            gpu,
            spu: Spu::new(),
            mdec: Mdec::new(),
            controller: ControllerPort::new(),
            endpoint,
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
            sound: Sound::starting_at(0, time),
            frames: Vec::new(),
            picture: Picture::default(),
        }
    }

    /// The time grid of this board.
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

    /// The memory control registers.
    #[must_use]
    pub const fn memory_control(&self) -> &MemoryControl {
        &self.memory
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

    #[must_use]
    pub fn firmware(&self) -> &[u8] {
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
    pub const fn gpu_dma(&self) -> &crate::Channel {
        self.dma.channel(Device::Gpu)
    }

    #[must_use]
    pub const fn beam(&self) -> &Beam {
        &self.beam
    }

    /// The interrupt input of the processor.
    #[must_use]
    pub const fn cpu_line(&self) -> bool {
        self.interrupts.cpu_line()
    }

    /// The reset line. The memories and the time stay as they are.
    pub fn reset(&mut self) {
        self.set_memory(MemoryControl::new());
        self.interrupts = InterruptController::new();
        self.timers = Timers::new();
        self.dma = Dma::new();
        self.gpu = Gpu::new(self.gpu.generation());
        self.spu = Spu::new();
        self.mdec = Mdec::new();
        self.controller = ControllerPort::new();
        self.beam = self
            .beam
            .restarted(self.edge(), self.time, self.gpu.display());
        self.open = 0;
        self.window = 0;
        self.stopped = 0;
        self.next_window = 0;
        self.gpu_transfer = None;
        self.gpu_store = None;
        self.endpoint.reset(self.edge());
        self.sync_interrupts();
    }

    /// Begins a stretch of instructions that ends where a device or `target`,
    /// a tick of the time grid, needs the board (note 22).
    pub fn begin_stretch(&mut self, target: u64) {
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
            self.endpoint.media_wait(),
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
            self.endpoint.wait(),
            self.controller.wait(),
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

    /// Clocks until the sound chip makes its next sample.
    fn to_sample(&self) -> u32 {
        SAMPLE_DIVIDER - (self.clock % u64::from(SAMPLE_DIVIDER)) as u32
    }

    /// Ends a stretch: charges the core's own clocks, if they are not charged
    /// yet, and runs the devices to its end.
    pub fn finish(&mut self, cycles: u32) {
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

    /// As [`CommonBoard::settle`], for a load. Registers that cannot change before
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
    pub fn finish_sound(&mut self) {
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
    pub fn pass_stop(&mut self) {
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
    /// reaches `target`, a tick of the time grid (note 23). Returns the
    /// number of parts.
    pub fn pass_words(&mut self, target: u64) -> u32 {
        let (mut clocks, mut parts) = (0, 0);
        if self.gpu_transfer.is_some() {
            let tick = self.time.system_clock();
            // A part begins before the first and ends before the second.
            let begin = [self.device_wait(false), self.endpoint.media_wait()]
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
    pub fn run(&mut self, clocks: u32) {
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
            let disc = self.endpoint.disc_sample();
            let sample = self.spu.step(&mut self.sound_memory, disc, [0; 2]);
            self.finish_sound();
            self.sound.push(sample);
        }

        if let Some(level) = self.endpoint.step(clocks, self.edge()) {
            self.controller.set_acknowledge(level);
        }
        if self.controller.step(clocks) {
            let received = self.endpoint.byte_ends(self.controller.sending());
            self.controller.finish(received);
            self.start_byte();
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
    pub fn sync_interrupts(&mut self) {
        let lines = self.endpoint.lines();
        for (source, level) in [
            (Source::Gpu, self.gpu.interrupt()),
            (Source::Cdrom, lines.disc),
            (Source::Dma, self.dma.master_flag()),
            (Source::Controller, self.controller.interrupt()),
            (Source::Serial, lines.serial),
            (Source::Spu, self.spu.interrupt()),
            (Source::EXPANSION, lines.expansion),
        ] {
            self.interrupts.set_line(source, level);
        }
    }

    /// Begins the next byte on the controller port, if one waits.
    fn start_byte(&mut self) {
        if let Some(sent) = self.controller.start() {
            let bit = self.controller.clocks_per_bit();
            self.endpoint.byte_begins(sent, bit);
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
    pub const fn set_memory(&mut self, memory: MemoryControl) {
        self.memory = memory;
        self.ram_end = Self::end_of_ram(&self.memory);
    }

    /// First physical address after RAM.
    const fn end_of_ram(memory: &MemoryControl) -> u32 {
        E::MEMORIES.ram_end(memory.ram_banks())
    }

    /// The short way to RAM, in front of `locate`. The memories are a constant
    /// here. With one bank, as in a console, the bank registers are not read.
    #[inline]
    fn ram_offset(&self, address: u32) -> Option<u32> {
        debug_assert_eq!(self.ram_end, Self::end_of_ram(&self.memory));
        ram_offset(&E::MEMORIES, &self.memory, self.ram_end, address)
    }

    /// Finds the region of an address and checks its window.
    fn locate(&mut self, address: u32) -> Result<Region, BusFault> {
        let Access::Bus { physical, .. } = translate(address) else {
            return Err(BusFault);
        };
        E::MEMORIES
            .select(&mut self.memory, physical)
            .ok_or(BusFault)
    }

    /// Clocks a load from a region adds (note 2).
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

    /// The access as the endpoint sees it. `None` if the region is not one of
    /// its windows.
    fn place(&self, region: Region, width: Width) -> Option<Place> {
        let (window, offset) = Window::of(region)?;
        let steps = MemoryControl::governing(region)
            .and_then(|register| self.memory.delay_size(register))
            .is_some_and(crate::DelaySize::auto_increment);
        Some(Place {
            window,
            offset,
            width,
            steps,
        })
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
            Region::ControllerPort(offset) => self.read_controller(offset, width),
            _ => self
                .place(region, width)
                .map_or(0, |at| self.endpoint.read(at)),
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

    /// Writes a device register. `value` is the whole register of the
    /// processor (note 3).
    fn write_device(&mut self, region: Region, width: Width, value: u32) {
        let shifted = |offset: u32| value << ((offset & 3) * 8);
        match region {
            Region::MemoryControl(offset) => {
                self.memory.write(offset, shifted(offset));
            }
            Region::RamSize => {
                self.memory.write_ram_size(value);
                self.ram_end = Self::end_of_ram(&self.memory);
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
                if let Some(level) = self.endpoint.select(self.controller.selected()) {
                    self.controller.set_acknowledge(level);
                }
                self.start_byte();
            }
            _ => {
                if let Some(at) = self.place(region, width) {
                    let now = self.edge();
                    self.endpoint.write(at, value, now);
                }
            }
        }
        self.sync_interrupts();
    }

    /// One bit for each DMA channel that is started.
    #[must_use]
    pub fn busy_channels(&self) -> u8 {
        Device::ALL
            .into_iter()
            .filter(|&device| self.dma.channel(device).busy())
            .fold(0, |bits, device| bits | 1 << device.index())
    }
}

/// The accesses that do not reach RAM.
impl<E: Endpoint> CommonBoard<E> {
    #[inline(never)]
    fn fetch_outside_ram(&mut self, address: u32) -> Result<u32, BusFault> {
        let region = self.locate(address)?;
        let (word, clocks) = match region {
            Region::Ram(_) => unreachable!("`ram_offset` answers for RAM"),
            Region::Firmware(offset) => (
                peek(&self.firmware, offset, Width::Word),
                self.load_clocks(region, Width::Word),
            ),
            Region::Expansion1(_) | Region::Expansion3(_) => {
                // The devices are not run up to this clock first, as a load
                // does: the memories that hold code do not change with time.
                // Code in an EEPROM could see the end of a write late.
                let word = self.read_device(region, Width::Word);
                // The read can change a request line, as in a load.
                self.sync_interrupts();
                (word, self.load_clocks(region, Width::Word))
            }
            // Nothing else can hold code ([`crate::map`], quirk 7; for the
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

impl<E: Endpoint> Bus for CommonBoard<E> {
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

    use top_psx_gpu::Generation;
    use top_r3000::{Bus, Width};
    use top_time::{PsxTimebase, PsxTimingProfile};

    use super::ram_offset;
    use crate::{
        Access, CommonBoard, Device, Endpoint, MemoryControl, MemoryProfile, Region,
        endpoint::{Lines, Place},
        map::FIRMWARE_LEN,
        translate,
    };

    /// The memories of a console with no device behind them.
    struct Bare;

    impl Endpoint for Bare {
        const MEMORIES: MemoryProfile = MemoryProfile::RETAIL;

        fn wait(&self) -> Option<u32> {
            None
        }

        fn step(&mut self, _: u32, _: u64) -> Option<bool> {
            None
        }

        fn reset(&mut self, _: u64) {}

        fn lines(&self) -> Lines {
            Lines::default()
        }

        fn dma_request(&self, _: Device) -> bool {
            false
        }

        fn dma_take(&mut self, _: Device) -> u32 {
            0
        }

        fn read(&mut self, _: Place) -> u32 {
            0
        }

        fn write(&mut self, _: Place, _: u32, _: u64) {}

        fn select(&mut self, _: Option<u8>) -> Option<bool> {
            None
        }

        fn byte_ends(&mut self, _: u8) -> u8 {
            0xff
        }
    }

    type Board = CommonBoard<Bare>;

    fn board() -> Board {
        let firmware: Box<[u8]> = vec![0; FIRMWARE_LEN as usize].into();
        let time = PsxTimebase::new(PsxTimingProfile::Ntsc);
        CommonBoard::new(time, Generation::Later, firmware, Bare)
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
