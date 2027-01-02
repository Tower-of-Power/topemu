// SPDX-License-Identifier: MPL-2.0
//! The two ports, the command queue, the registers and the status word
//! (crate header, register map and notes 1 to 4, 9 to 11).

use crate::cache::Cache;
use crate::framing::{Framing, Role};
use crate::pixel::Canvas;
use crate::raster;
use crate::setup::{Primitive, REACH};
use crate::vram::{self, HEIGHT, MaskRule, TALL_HEIGHT, Transfer, VideoMemory};
use crate::{PACKET_WORDS, QUEUE_WORDS};
use top_state::{StateError, pod_enum, pod_struct};

/// Retail revisions. The saved tag identifies the silicon. GPU-0 leaves
/// the read latch unchanged on a version query (note 10).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum Generation {
    /// GPU-0, the 160-pin chip with dual-port video memory.
    Early = 0,
    /// GPU-2, the 208-pin retail chip.
    Later = 2,
}

pod_enum!(Generation: u8 { Early = 0, Later = 2 });

impl Generation {
    const fn draw_mask(self) -> u32 {
        match self {
            Self::Early => 0x07ff,
            Self::Later => 0x3fff,
        }
    }

    const fn corner_mask(self) -> u32 {
        match self {
            Self::Early => 0x0007_ffff,
            Self::Later => 0x000f_ffff,
        }
    }
}

/// The registers of commands `e1` to `e6`, without the command byte.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Environment {
    /// `e1`, with the texture page of the last textured polygon.
    pub draw_mode: u32,
    /// `e2`.
    pub texture_window: u32,
    /// `e3`.
    pub area_first: u32,
    /// `e4`.
    pub area_last: u32,
    /// `e5`.
    pub offset: u32,
    /// `e6`.
    pub mask: u32,
}

pod_struct!(Environment {
    1 => draw_mode: u32, 2 => texture_window: u32, 3 => area_first: u32,
    4 => area_last: u32, 5 => offset: u32, 6 => mask: u32,
});

/// The signed 11-bit value in the low bits.
pub(crate) const fn signed11(value: u32) -> i32 {
    ((value & 0x7ff) ^ 0x400) as i32 - 0x400
}

impl Environment {
    const RESET: Self = Self {
        draw_mode: 0,
        texture_window: 0,
        area_first: 0,
        area_last: 0,
        offset: 0,
        mask: 0,
    };

    /// The first corner of the drawing area, x and y.
    #[must_use]
    pub const fn first_corner(&self) -> (u32, u32) {
        (self.area_first & 0x3ff, self.area_first >> 10)
    }

    /// The last corner of the drawing area, x and y; it is drawn.
    #[must_use]
    pub const fn last_corner(&self) -> (u32, u32) {
        (self.area_last & 0x3ff, self.area_last >> 10)
    }

    /// The drawing offset, x and y.
    #[must_use]
    pub const fn drawing_offset(&self) -> (i32, i32) {
        (signed11(self.offset), signed11(self.offset >> 11))
    }

    /// Applies the texture window to a texture coordinate pair.
    #[must_use]
    pub const fn window(&self, u: u8, v: u8) -> (u8, u8) {
        const fn apply(value: u8, mask: u32, offset: u32) -> u8 {
            let mask = (mask & 0x1f) as u8;
            let offset = (offset & 0x1f) as u8;
            (value & !(mask * 8)) | ((offset & mask) * 8)
        }
        let window = self.texture_window;
        (
            apply(u, window, window >> 10),
            apply(v, window >> 5, window >> 15),
        )
    }

    pub(crate) const fn mask_rule(&self) -> MaskRule {
        MaskRule {
            set: self.mask & 1 != 0,
            check: self.mask & 2 != 0,
        }
    }

    /// Texture page address and cache geometry (note 28).
    fn page(&self) -> (u32, bool) {
        (self.draw_mode & 0x81f, self.draw_mode & 0x180 == 0)
    }
}

/// The registers of the port 1 commands, without the command byte.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Display {
    /// `03`: the display is off.
    pub off: bool,
    /// `04`: DMA request selection, 0 to 3.
    pub dma: u8,
    /// `05`: start address.
    pub start: u32,
    /// `06`: horizontal range.
    pub horizontal: u32,
    /// `07`: vertical range.
    pub vertical: u32,
    /// `08`: display mode.
    pub mode: u8,
    /// `09`: 2 MiB addressing.
    pub large_memory: bool,
}

pod_struct!(Display {
    1 => off: bool, 2 => dma: u8 => 0 .. 4, 3 => start: u32, 4 => horizontal: u32,
    5 => vertical: u32, 6 => mode: u8, 7 => large_memory: bool,
});

impl Display {
    /// The values command `00` sets.
    const RESET: Self = Self {
        off: true,
        dma: 0,
        start: 0,
        horizontal: 0x200 | ((0x200 + 256 * 10) << 12),
        vertical: 0x010 | ((0x010 + 240) << 10),
        mode: 0,
        large_memory: false,
    };
}

impl Default for Display {
    fn default() -> Self {
        Self::RESET
    }
}

/// The words of one drawing command. Each segment of a polyline is a packet
/// of its own in the format of a single line.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Packet {
    words: [u32; PACKET_WORDS],
    length: u8,
}

pod_struct!(Packet {
    1 => words: [u32; PACKET_WORDS], 2 => length: u8 => 0 .. 13,
});

impl Packet {
    const EMPTY: Self = Self {
        words: [0; PACKET_WORDS],
        length: 0,
    };

    /// The words, the command word first.
    #[must_use]
    pub fn words(&self) -> &[u32] {
        &self.words[..usize::from(self.length)]
    }

    fn push(&mut self, word: u32) {
        if let Some(slot) = self.words.get_mut(usize::from(self.length)) {
            *slot = word;
            self.length += 1;
        }
    }

    /// Half clocks before the raster walk, even for an oversized shape.
    fn setup(&self) -> u32 {
        let command = self.words[0] >> 24;
        if command >> 5 != 1 {
            return 16;
        }
        let extra = match command & 0x14 {
            0x04 => 180,
            0x10 => 288,
            0x14 => 450,
            _ => 0,
        };
        let second = if command & 8 == 0 { 0 } else { 46 + extra };
        82 + extra + second
    }

    /// Turns a finished segment of a polyline into the start of the next
    /// one: the last vertex and its colour come first.
    fn continue_line(&mut self, shaded: bool) {
        if shaded {
            let command = self.words[0] & 0xff00_0000;
            self.words[0] = command | (self.words[2] & 0x00ff_ffff);
            self.words[1] = self.words[3];
        } else {
            self.words[1] = self.words[2];
        }
        self.length = 2;
    }
}

/// What one call of [`Gpu::step`] did.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Step {
    /// Nothing: the queue is empty, or a command or a copy to the CPU
    /// holds the chip.
    Waiting,
    /// One word was taken.
    Taken,
    /// One word was taken and completed a drawing command, which the owner
    /// has to draw before the next step ([`Gpu::draw`]).
    Draw(Packet),
}

/// The stored registers and the revision they belong to. The layout also
/// tells the lines of video memory: one size has another schema than the
/// other.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct State<const ROWS: usize = HEIGHT> {
    environment: Environment,
    display: Display,
    queue: [u32; QUEUE_WORDS],
    queue_head: u8,
    queue_count: u8,
    /// Framing at the writing end of the queue.
    intake: Framing,
    /// Framing at the reading end of the queue.
    execution: Framing,
    packet: Packet,
    upload: Transfer<ROWS>,
    download: Transfer<ROWS>,
    latch: u32,
    request: bool,
    odd_field: bool,
    odd_line: bool,
    /// Half system clocks still owed by the command in execution.
    work: u32,
    cache: Cache,
    generation: Generation,
}

// Two triangles of the largest size (`REACH`), six units per pixel even
// if every fetch misses, plus setup, palette and vertically clipped rows.
const WORK_LIMIT: u32 = 2 * (REACH.0 * REACH.1) as u32 * 6 + 4096;

pod_struct!([const ROWS: usize] State<ROWS> {
    1 => environment: Environment, 2 => display: Display, 3 => queue: [u32; QUEUE_WORDS],
    4 => queue_head: u8 => 0 .. 16, 5 => queue_count: u8 => 0 .. 17,
    6 => intake: Framing, 7 => execution: Framing, 8 => packet: Packet,
    9 => upload: Transfer<ROWS>, 10 => download: Transfer<ROWS>, 11 => latch: u32,
    12 => request: bool, 14 => odd_field: bool, 15 => odd_line: bool,
    16 => work: u32 => 0 .. WORK_LIMIT, 17 => cache: Cache,
    18 => generation: Generation,
});

impl<const ROWS: usize> State<ROWS> {
    const RESET: Self = Self {
        environment: Environment::RESET,
        display: Display::RESET,
        queue: [0; QUEUE_WORDS],
        queue_head: 0,
        queue_count: 0,
        intake: Framing::IDLE,
        execution: Framing::IDLE,
        packet: Packet::EMPTY,
        upload: Transfer::NONE,
        download: Transfer::NONE,
        latch: 0,
        request: false,
        odd_field: false,
        odd_line: false,
        work: 0,
        cache: Cache::COLD,
        generation: Generation::Later,
    };
}

impl<const ROWS: usize> Default for State<ROWS> {
    fn default() -> Self {
        Self::RESET
    }
}

/// The graphics chip, with a video memory of `ROWS` lines.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Gpu<const ROWS: usize = HEIGHT> {
    s: State<ROWS>,
}

impl Gpu {
    /// The chip of a console after a reset.
    #[must_use]
    pub const fn new(generation: Generation) -> Self {
        Self::reset(generation)
    }
}

impl Gpu<TALL_HEIGHT> {
    /// The chip of a board with 2 MiB after a reset. Only the later
    /// generation can address them (note 29).
    #[must_use]
    pub const fn tall() -> Self {
        Self::reset(Generation::Later)
    }
}

impl<const ROWS: usize> Gpu<ROWS> {
    const fn reset(generation: Generation) -> Self {
        Self {
            s: State {
                generation,
                ..State::RESET
            },
        }
    }

    /// The stored registers tagged with the configured revision.
    #[must_use]
    pub const fn state(&self) -> &State<ROWS> {
        &self.s
    }

    /// Replaces the stored registers.
    ///
    /// # Errors
    /// Returns `InvalidScalar` for another revision, unsupported register
    /// bits or invalid counters and cache tags. The live chip is untouched.
    pub fn restore(&mut self, state: &State<ROWS>) -> Result<(), StateError> {
        let generation = self.generation();
        let env = &state.environment;
        if state.generation != generation
            || env.draw_mode & !generation.draw_mask() != 0
            || (env.area_first | env.area_last) & !generation.corner_mask() != 0
            || (state.display.large_memory && generation == Generation::Early)
            || usize::from(state.queue_head) >= QUEUE_WORDS
            || usize::from(state.queue_count) > QUEUE_WORDS
            || usize::from(state.packet.length) > PACKET_WORDS
            || state.display.dma > 3
            || state.work >= WORK_LIMIT
            || !state.cache.valid::<ROWS>()
        {
            return Err(StateError::InvalidScalar);
        }
        self.s = *state;
        Ok(())
    }

    /// The generation of the chip.
    #[must_use]
    pub const fn generation(&self) -> Generation {
        self.s.generation
    }

    /// The drawing environment.
    #[must_use]
    pub const fn environment(&self) -> &Environment {
        &self.s.environment
    }

    /// The display registers.
    #[must_use]
    pub const fn display(&self) -> &Display {
        &self.s.display
    }

    /// The level of the interrupt request (command `1f`).
    #[must_use]
    pub const fn interrupt(&self) -> bool {
        self.s.request
    }

    /// Words waiting in the queue.
    #[must_use]
    pub const fn queued(&self) -> u8 {
        self.s.queue_count
    }

    /// Whole system clocks until the running command releases the chip.
    #[must_use]
    pub const fn wait(&self) -> Option<u32> {
        if self.s.work == 0 {
            None
        } else {
            Some(self.s.work.div_ceil(2))
        }
    }

    /// Advance the command processor, issuing queued commands as soon as
    /// the previous one finishes. Zero clocks services a port access now.
    pub fn advance(&mut self, clocks: u32, memory: &mut VideoMemory<ROWS>) {
        let mut available = u64::from(clocks) * 2;
        loop {
            if available < u64::from(self.s.work) {
                self.s.work -= available as u32;
                break;
            }
            available -= u64::from(self.s.work);
            self.s.work = 0;
            match self.step(memory) {
                Step::Waiting => break,
                Step::Taken => {}
                Step::Draw(packet) => self.draw(&packet, memory),
            }
        }
    }

    /// Sets the display position bits supplied by the beam: whether the
    /// held/active interlace field is the short frame (`false` = long
    /// 263/313-line frame, `true` = short 262/312-line frame), and the
    /// relative odd-row parity from `GP1(05h)` Y (`false` in VBlank and on
    /// active 480i long frames, `true` on active 480i short frames, or
    /// `row & 1` on active 240-line modes).
    pub const fn set_position(&mut self, odd_field: bool, odd_line: bool) {
        self.s.odd_field = odd_field;
        self.s.odd_line = odd_line;
    }

    /// A write to port 0. Returns false if the queue refused the word (note 2).
    pub fn write_port0(&mut self, word: u32) -> bool {
        let command = (word >> 24) as u8;
        if self.s.intake.is_idle() {
            // Note 1.
            match command {
                0x00 | 0x04..=0x1e | 0xe0 | 0xe7..=0xff => return true,
                0x03 if self.s.generation == Generation::Early => return true,
                0xe3..=0xe5 => {
                    self.set_environment(word);
                    return true;
                }
                _ => {}
            }
        }
        let count = usize::from(self.s.queue_count);
        if count == QUEUE_WORDS {
            return false;
        }
        self.s.intake.accept::<ROWS>(word);
        self.s.queue[(usize::from(self.s.queue_head) + count) % QUEUE_WORDS] = word;
        self.s.queue_count += 1;
        true
    }

    /// Takes one word from the queue and acts on it.
    pub fn step(&mut self, memory: &mut VideoMemory<ROWS>) -> Step {
        if self.s.work != 0 || self.s.download.is_active() || self.s.queue_count == 0 {
            return Step::Waiting;
        }
        let word = self.s.queue[usize::from(self.s.queue_head) % QUEUE_WORDS];
        self.s.queue_head = (self.s.queue_head + 1) % QUEUE_WORDS as u8;
        self.s.queue_count -= 1;

        if self.s.upload.is_active() {
            self.s.execution.accept::<ROWS>(word);
            let rule = self.s.environment.mask_rule();
            self.s.upload.store(memory, word, rule);
            return Step::Taken;
        }
        match self.s.execution.accept::<ROWS>(word) {
            Role::End => return Step::Taken,
            Role::Command => self.s.packet = Packet::EMPTY,
            Role::Parameter => {}
        }
        self.s.packet.push(word);
        let command = self.s.execution.command();
        if command >> 5 == 5 {
            if self.s.execution.taken() == 2 {
                self.s.cache.flush_lines();
                self.s.work = 2;
                self.s.upload = Transfer::new(self.s.packet.words[1], word);
            }
            return Step::Taken;
        }
        if !self.s.execution.unit_complete() {
            return Step::Taken;
        }
        // A polyline's later segments have no command word of their own.
        if u32::from(self.s.execution.taken()) == Framing::parameters(command) {
            self.s.work = 2;
        }
        self.execute(command, memory)
    }

    /// Decodes a drawing command with the current video memory addressing
    /// (note 18). The page register itself retains its high bit on GPU-2.
    #[must_use]
    pub fn primitive(&self, packet: &Packet) -> Primitive {
        let mut primitive = Primitive::new(packet, &self.s.environment);
        if let Some(texture) = &mut primitive.paint.texture {
            let rows = if self.s.display.large_memory {
                0x3ff
            } else {
                0x1ff
            };
            texture.page.1 &= rows;
            texture.palette.1 &= rows;
        }
        primitive
    }

    /// Status bit 31: LSB of the VRAM row being scanned out (`Y & 1` outside
    /// the display range, `(Y + row_offset) & 1` inside it; note 22).
    const fn status_odd_line(&self) -> bool {
        ((self.s.display.start >> 10) & 1 != 0) ^ self.s.odd_line
    }

    /// Parity of the rows reserved for display (note 22).
    ///
    /// In 480-line interlaced mode with `GP0(E1h).10 = 0`, any row whose Y
    /// parity equals `GPUSTAT.31` at draw time is skipped (`doc (psx-spx)`).
    fn skipped_parity(&self) -> Option<u32> {
        (self.s.display.shows_half_the_lines() && self.s.environment.draw_mode & 0x400 == 0)
            .then(|| u32::from(self.status_odd_line()))
    }

    /// Draws one packet returned by [`Gpu::step`] and charges its time.
    pub fn draw(&mut self, packet: &Packet, memory: &mut VideoMemory<ROWS>) {
        let primitive = self.primitive(packet);
        let mut canvas = Canvas::new(
            memory,
            &self.s.environment,
            self.s.generation,
            primitive.paint,
            self.skipped_parity(),
            &mut self.s.cache,
        );
        for shape in primitive.shapes() {
            raster::draw(&mut canvas, shape, packet.words[0] & (1 << 28) != 0);
        }
        self.s.work += packet.setup() + canvas.work;
    }

    /// Runs a command whose words are all in the packet.
    fn execute(&mut self, command: u8, memory: &mut VideoMemory<ROWS>) -> Step {
        let [first, second, third, fourth, ..] = self.s.packet.words;
        match command >> 5 {
            1 => {
                if command & 4 != 0 {
                    self.set_texture_page(command);
                }
                Step::Draw(self.s.packet)
            }
            2 => {
                let segment = self.s.packet;
                if command & 8 != 0 {
                    self.s.packet.continue_line(command & 0x10 != 0);
                }
                Step::Draw(segment)
            }
            3 => Step::Draw(self.s.packet),
            4 => {
                self.s.cache.flush_lines();
                let rule = self.s.environment.mask_rule();
                self.s.work += vram::copy(memory, second, third, fourth, rule);
                Step::Taken
            }
            6 => {
                self.s.cache.flush_lines();
                self.s.download = Transfer::new(second, third);
                Step::Taken
            }
            _ => {
                match command {
                    0x01 => self.s.cache = Cache::COLD,
                    0x02 => {
                        self.s.work += vram::fill(
                            memory,
                            first,
                            second,
                            third,
                            self.skipped_parity(),
                            self.s.generation,
                        );
                    }
                    0x1f => self.s.request = true,
                    _ => self.set_environment(first),
                }
                Step::Taken
            }
        }
    }

    /// Commands `e1` to `e6`; every other command is ignored.
    fn set_environment(&mut self, word: u32) {
        let corner = self.s.generation.corner_mask();
        let environment = &mut self.s.environment;
        match word >> 24 {
            0xe1 => self.set_mode(word & self.s.generation.draw_mask()),
            0xe2 => environment.texture_window = word & 0x000f_ffff,
            0xe3 => environment.area_first = word & corner,
            0xe4 => environment.area_last = word & corner,
            0xe5 => environment.offset = word & 0x003f_ffff,
            0xe6 => environment.mask = word & 3,
            _ => {}
        }
    }

    fn set_mode(&mut self, mode: u32) {
        let previous = self.s.environment.page();
        self.s.environment.draw_mode = mode;
        if previous != self.s.environment.page() {
            self.s.cache.flush_lines();
        }
    }

    /// Takes the texture page of a textured polygon (note 4).
    fn set_texture_page(&mut self, command: u8) {
        let shaded = (command >> 4 & 1) as usize;
        let page = self.s.packet.words[4 + shaded] >> 16;
        let bits = 0x09ff & self.s.generation.draw_mask();
        self.set_mode((self.s.environment.draw_mode & !bits) | (page & bits));
    }

    /// A read of port 0: copy data while a copy to the CPU runs, otherwise
    /// the latched value. That the last data word stays latched is a
    /// `choice`.
    pub fn read_port0(&mut self, memory: &VideoMemory<ROWS>) -> u32 {
        if self.s.download.is_active() {
            self.s.latch = self.s.download.load(memory);
        }
        self.s.latch
    }

    /// A write to port 1.
    pub fn write_port1(&mut self, word: u32) {
        let display = &mut self.s.display;
        match word >> 24 & 0x3f {
            0x00 => {
                let large_memory = display.large_memory;
                *display = Display {
                    large_memory,
                    ..Display::RESET
                };
                self.s.environment = Environment::RESET;
                self.s.cache = Cache::COLD;
                self.s.request = false;
                self.s.odd_field = false;
                self.s.odd_line = false;
                self.clear_queue();
            }
            0x01 => self.clear_queue(),
            0x02 => self.s.request = false,
            0x03 => display.off = word & 1 != 0,
            0x04 => display.dma = (word & 3) as u8,
            0x05 => display.start = word & (ROWS as u32 * 0x400 - 1),
            0x06 => display.horizontal = word & 0x00ff_ffff,
            0x07 => display.vertical = word & 0x000f_ffff,
            0x08 => display.mode = word as u8,
            0x09 if self.s.generation == Generation::Later => display.large_memory = word & 1 != 0,
            0x10..=0x1f => self.latch_register(word),
            _ => {}
        }
    }

    /// Empties the queue and drops the open command and both CPU copies.
    /// That the copies stop too is a `choice`.
    const fn clear_queue(&mut self) {
        self.s.queue_head = 0;
        self.s.queue_count = 0;
        self.s.intake = Framing::IDLE;
        self.s.execution = Framing::IDLE;
        self.s.packet = Packet::EMPTY;
        self.s.upload = Transfer::NONE;
        self.s.download = Transfer::NONE;
        self.s.work = 0;
    }

    /// Latches a register for port 0 reads (note 10).
    const fn latch_register(&mut self, word: u32) {
        let index = match self.s.generation {
            Generation::Early => word & 7,
            Generation::Later => word & 0xf,
        };
        let environment = &self.s.environment;
        self.s.latch = match (index, self.s.generation) {
            (2, _) => environment.texture_window,
            (3, _) => environment.area_first,
            (4, _) => environment.area_last,
            (5, _) => environment.offset,
            (7, Generation::Later) => 2,
            (8, _) => 0,
            _ => return,
        };
    }

    /// Whether the chip can take a command word (status bit 26).
    const fn ready_for_command(&self) -> bool {
        self.s.work == 0
            && self.s.queue_count == 0
            && self.s.execution.is_idle()
            && !self.s.download.is_active()
    }

    /// Status bit 28 (note 9).
    const fn ready_for_block(&self) -> bool {
        let drawing =
            !self.s.execution.is_idle() && matches!(self.s.execution.command() >> 5, 1 | 2);
        self.s.work == 0 && self.s.queue_count == 0 && !drawing && !self.s.download.is_active()
    }

    /// Whether the chip asks for a DMA transfer (status bit 25).
    #[must_use]
    pub const fn dma_request(&self) -> bool {
        match self.s.display.dma {
            0 => false,
            1 => (self.s.queue_count as usize) < QUEUE_WORDS,
            2 => self.ready_for_block(),
            _ => self.s.download.is_active(),
        }
    }

    /// A read of port 1: the status (crate header).
    ///
    /// Display mode bits: 1..0 width 256, 320, 512 or 640; 2 double height;
    /// 3 PAL; 4 24-bit pixels; 5 interlace; 6 width 368; 7 mirror.
    #[must_use]
    pub fn read_status(&self) -> u32 {
        let later = self.s.generation == Generation::Later;
        let environment = &self.s.environment;
        let mode = u32::from(self.s.display.mode);
        let field = later && !self.s.odd_field;
        let flag = |value: bool, bit: u32| u32::from(value) << bit;
        (environment.draw_mode & 0x7ff)
            | (environment.mask << 11)
            | flag(field, 13)
            | flag(later && mode & 0x80 != 0, 14)
            | flag(environment.draw_mode & 0x800 != 0, 15)
            | ((mode >> 6 & 1) << 16)
            | ((mode & 0x3f) << 17)
            | flag(self.s.display.off, 23)
            | flag(self.s.request, 24)
            | flag(self.dma_request(), 25)
            | flag(self.ready_for_command(), 26)
            | flag(self.s.download.is_active(), 27)
            | flag(self.ready_for_block(), 28)
            | (u32::from(self.s.display.dma) << 29)
            | flag(self.status_odd_line(), 31)
    }
}
