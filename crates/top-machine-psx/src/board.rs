// SPDX-License-Identifier: MPL-2.0
//! The board: memory, the bus of the processor, and the passing of time in
//! the devices (crate notes 1 to 7 and 10).

use alloc::{boxed::Box, vec, vec::Vec};

use top_mdec::Mdec;
use top_psx::{
    Access, ConsoleProfile, ControllerPort, Dma, Expansion2, GpuGeneration, InterruptController,
    MemoryControl, ParallelPort, Region, SerialPort, Source, Timers, VideoStandard,
    clock::{Board as Model, SAMPLE_DIVIDER},
    decode,
    map::{RAM_LEN, SCRATCHPAD_LEN},
    timers::{ClockSource, Hits, Which},
    translate,
};
use top_psx_cdc::Cdc;
use top_psx_gpu::{Generation, Gpu, PIXELS, Step, VideoMemory};
use top_psx_spu::{MEMORY, SoundMemory, Spu};
use top_r3000::{Bus, BusFault, Width};
use top_time::{PsxTimebase, PsxTimingProfile};

use crate::beam::Beam;

/// Extra clocks of a load (crate note 2).
const RAM_LOAD: u32 = 5;
const INTERNAL_LOAD: u32 = 3;
/// Extra clocks of the first word an instruction fetches, and of the next.
const RAM_FETCH: u32 = 4;
const RAM_FETCH_NEXT: u32 = 1;

/// Everything outside the processor core.
pub struct Board {
    pub(crate) ram: Box<[u8; RAM_LEN as usize]>,
    scratchpad: [u8; SCRATCHPAD_LEN as usize],
    firmware: Box<[u8]>,
    pub(crate) video_memory: Box<VideoMemory>,
    pub(crate) sound_memory: Box<SoundMemory>,
    pub(crate) memory: MemoryControl,
    pub(crate) interrupts: InterruptController,
    timers: Timers,
    pub(crate) dma: Dma,
    pub(crate) gpu: Gpu,
    pub(crate) spu: Spu,
    pub(crate) mdec: Mdec,
    cdc: Cdc,
    controller: ControllerPort,
    serial: SerialPort,
    expansion2: Expansion2,
    beam: Beam,
    time: PsxTimebase,
    /// System clocks since power on, up to which the devices have run.
    pub(crate) clock: u64,
    /// Clocks charged to the present instruction, and how many of them the
    /// devices have run.
    charged: u32,
    passed: u32,
    /// Whether the present instruction has fetched a word.
    fetched: bool,
    /// DMA channels inside a chopped burst, one bit each.
    pub(crate) open: u8,
    /// Clocks left of the processor window of a chopped burst.
    pub(crate) window: u32,
    audio: Vec<[i16; 2]>,
}

/// A zeroed array on the heap, built without a copy on the stack.
fn zeroed<T: Copy + Default, const N: usize>() -> Box<[T; N]> {
    match vec![T::default(); N].into_boxed_slice().try_into() {
        Ok(array) => array,
        Err(_) => unreachable!("the vector has N elements"),
    }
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
fn peek(memory: &[u8], offset: u32, width: Width) -> u32 {
    let at = offset as usize;
    memory[at..at + bytes(width) as usize]
        .iter()
        .rev()
        .fold(0, |value, &byte| value << 8 | u32::from(byte))
}

fn poke(memory: &mut [u8], offset: u32, width: Width, value: u32) {
    let at = offset as usize;
    let count = bytes(width) as usize;
    memory[at..at + count].copy_from_slice(&value.to_le_bytes()[..count]);
}

fn poke_masked(memory: &mut [u8], offset: u32, value: u32, mask: u32) {
    let old = peek(memory, offset, Width::Word);
    poke(memory, offset, Width::Word, old & !mask | value & mask);
}

impl Board {
    pub(crate) fn new(profile: ConsoleProfile, firmware: Box<[u8]>) -> Self {
        let time = PsxTimebase::new(match (profile.video, profile.board) {
            (VideoStandard::Ntsc, _) => PsxTimingProfile::Ntsc,
            (VideoStandard::Pal, Model::Pm41) => PsxTimingProfile::PsonePal,
            (VideoStandard::Pal, _) => PsxTimingProfile::Pal,
        });
        let gpu = Gpu::new(match profile.gpu {
            GpuGeneration::Early => Generation::Early,
            GpuGeneration::Later => Generation::Later,
        });
        let beam = Beam::new(time, gpu.display());
        Self {
            ram: zeroed(),
            scratchpad: [0; SCRATCHPAD_LEN as usize],
            firmware,
            video_memory: zeroed::<u16, PIXELS>(),
            sound_memory: zeroed::<u16, MEMORY>(),
            memory: MemoryControl::new(),
            interrupts: InterruptController::new(),
            timers: Timers::new(),
            dma: Dma::new(),
            gpu,
            spu: Spu::new(),
            mdec: Mdec::new(),
            cdc: Cdc::new(),
            controller: ControllerPort::new(),
            serial: SerialPort::new(),
            expansion2: Expansion2::new(false),
            beam,
            time,
            clock: 0,
            charged: 0,
            passed: 0,
            fetched: false,
            open: 0,
            window: 0,
            audio: Vec::new(),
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
    pub const fn ram(&self) -> &[u8; RAM_LEN as usize] {
        &self.ram
    }

    #[must_use]
    pub const fn video_memory(&self) -> &VideoMemory {
        &self.video_memory
    }

    #[must_use]
    pub const fn gpu(&self) -> &Gpu {
        &self.gpu
    }

    #[must_use]
    pub const fn beam(&self) -> &Beam {
        &self.beam
    }

    /// The interrupt input of the processor.
    pub(crate) const fn cpu_line(&self) -> bool {
        self.interrupts.cpu_line()
    }

    pub(crate) fn take_audio(&mut self) -> Vec<[i16; 2]> {
        core::mem::take(&mut self.audio)
    }

    /// Ends an instruction: charges the core's own clocks and runs the
    /// devices to its end.
    pub(crate) fn finish(&mut self, cycles: u32) {
        self.charged += cycles;
        self.catch_up();
        self.charged = 0;
        self.passed = 0;
        self.fetched = false;
    }

    /// Runs the devices to the present position of the instruction.
    fn catch_up(&mut self) {
        let clocks = self.charged - self.passed;
        self.passed = self.charged;
        self.run(clocks);
    }

    /// Lets time pass in every device. Each round ends where a device next
    /// does something the others can see.
    pub(crate) fn run(&mut self, clocks: u32) {
        let mut left = clocks;
        while left > 0 {
            let tick = self.time.system_clock();
            // The clock with a display edge is a round of its own, so that
            // the edge comes before the timer counts in it.
            let to_edge = self.beam.left().div_ceil(tick);
            let to_sample = u64::from(SAMPLE_DIVIDER) - self.clock % u64::from(SAMPLE_DIVIDER);
            let round = left
                .min((to_edge - 1).max(1) as u32)
                .min(to_sample as u32)
                .min(self.controller.wait().unwrap_or(u32::MAX).max(1));
            self.round(round);
            left -= round;
        }
    }

    /// One round, in the order of ADR-0053 §4 item 5. That order lives here
    /// and nowhere else. DMA requests are levels, read when a channel is
    /// chosen, and the processor sees the interrupt line at its next
    /// instruction.
    fn round(&mut self, clocks: u32) {
        let before = self.clock;
        self.clock += u64::from(clocks);

        let ticks = u64::from(clocks) * self.time.system_clock();
        let (dots, edges) = self.beam.advance(ticks, self.time, self.gpu.display());
        if let Some(level) = edges.vertical {
            self.interrupts.set_line(Source::VBlank, level);
        }
        if edges.horizontal == Some(false) {
            self.show_position();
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
            let sample = self.spu.step(&mut self.sound_memory, [0; 2], [0; 2]);
            self.audio.push(sample);
        }

        if self.controller.step(clocks) {
            // Nothing is plugged in.
            self.controller.finish(0xff);
            self.controller.start();
        }

        self.mdec.step(clocks);
        self.window = self.window.saturating_sub(clocks);
        self.sync_interrupts();
    }

    /// Tells the graphics chip where the display is.
    fn show_position(&mut self) {
        const BOTH_FIELDS: u8 = 0x24;
        let odd_line = if self.gpu.display().mode & BOTH_FIELDS == BOTH_FIELDS {
            self.beam.odd_field()
        } else {
            self.beam.line() & 1 != 0
        };
        self.gpu
            .set_position(self.beam.odd_field(), odd_line && !self.beam.in_vblank());
    }

    /// Copies the request levels of the devices to the interrupt controller.
    pub(crate) fn sync_interrupts(&mut self) {
        for (source, level) in [
            (Source::Gpu, self.gpu.interrupt()),
            (Source::Cdrom, self.cdc.interrupt()),
            (Source::Dma, self.dma.master_flag()),
            (Source::Controller, self.controller.interrupt()),
            (Source::Serial, self.serial.interrupt()),
            (Source::Spu, self.spu.interrupt()),
        ] {
            self.interrupts.set_line(source, level);
        }
    }

    /// Lets the graphics chip work until it waits (crate note 9).
    pub(crate) fn run_gpu(&mut self) {
        loop {
            match self.gpu.step(&mut self.video_memory) {
                Step::Waiting => break,
                Step::Taken => {}
                Step::Draw(packet) => self.gpu.draw(&packet, &mut self.video_memory),
            }
        }
    }

    /// Finds the region of an address and checks its window.
    fn locate(&mut self, address: u32) -> Result<Region, BusFault> {
        let Access::Bus { physical, .. } = translate(address) else {
            return Err(BusFault);
        };
        let region = decode(physical);
        let present = match region {
            Region::Ram(_) => physical < self.memory.ram_banks().end(),
            Region::Unmapped => false,
            _ => self.memory.in_window(region),
        };
        if present {
            return Ok(region);
        }
        if let Some(register) = MemoryControl::governing(region) {
            self.memory.flag_address_error(register);
        }
        Err(BusFault)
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
                    self.run_gpu();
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
                word | u32::from(self.cdc.read(port)) << (index * 8)
            }),
            Region::ControllerPort(offset) => self.read_controller(offset, width),
            Region::SerialPort(offset) => {
                let word = match offset & 0xe {
                    0x0 | 0x2 => self.serial.read_data(),
                    0x4 | 0x6 => self.serial.read_status(),
                    0x8 => u32::from(self.serial.read_mode()),
                    0xa => u32::from(self.serial.read_control()),
                    0xe => u32::from(self.serial.read_baud()),
                    _ => 0,
                };
                lane(word, if offset & 8 == 0 { offset } else { offset & 1 })
            }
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

    /// Writes a device register. `value` is the whole register of the
    /// processor (crate note 3).
    fn write_device(&mut self, region: Region, width: Width, value: u32) {
        let shifted = |offset: u32| value << ((offset & 3) * 8);
        match region {
            Region::MemoryControl(offset) => {
                self.memory.write(offset, shifted(offset));
            }
            Region::RamSize => self.memory.write_ram_size(value),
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
                    self.gpu.write_port0(shifted(offset));
                } else {
                    self.gpu.write_port1(shifted(offset));
                }
                self.run_gpu();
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
                self.controller.start();
            }
            Region::SerialPort(offset) => match offset & 0xe {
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
            },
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
    fn busy_channels(&self) -> u8 {
        top_psx::Device::ALL
            .into_iter()
            .filter(|&device| self.dma.channel(device).busy())
            .fold(0, |bits, device| bits | 1 << device.index())
    }
}

impl Bus for Board {
    fn fetch(&mut self, address: u32) -> Result<u32, BusFault> {
        let region = self.locate(address)?;
        let (word, clocks) = match region {
            Region::Ram(offset) => (
                peek(&self.ram[..], offset, Width::Word),
                if self.fetched {
                    RAM_FETCH_NEXT
                } else {
                    RAM_FETCH
                },
            ),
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

    fn load(&mut self, address: u32, width: Width) -> Result<u32, BusFault> {
        let region = self.locate(address)?;
        let value = match region {
            Region::Ram(offset) => peek(&self.ram[..], offset, width),
            Region::Scratchpad(offset) => peek(&self.scratchpad, offset, width),
            Region::Firmware(offset) => peek(&self.firmware, offset, width),
            _ => {
                self.catch_up();
                let value = self.read_device(region, width);
                self.sync_interrupts();
                value
            }
        };
        self.charged += self.load_clocks(region, width);
        Ok(value & width.mask())
    }

    fn store(&mut self, address: u32, width: Width, value: u32) -> Result<(), BusFault> {
        match self.locate(address)? {
            Region::Ram(offset) => poke(&mut self.ram[..], offset, width, value),
            Region::Scratchpad(offset) => poke(&mut self.scratchpad, offset, width, value),
            Region::Firmware(_) => {}
            region => {
                self.catch_up();
                self.write_device(region, width, value);
            }
        }
        Ok(())
    }

    fn store_partial(&mut self, address: u32, value: u32, mask: u32) -> Result<(), BusFault> {
        match self.locate(address)? {
            Region::Ram(offset) => poke_masked(&mut self.ram[..], offset, value, mask),
            Region::Scratchpad(offset) => poke_masked(&mut self.scratchpad, offset, value, mask),
            Region::Firmware(_) => {}
            // A device register takes the word with the other bytes zero
            // (`choice`).
            region => {
                self.catch_up();
                self.write_device(region, Width::Word, value & mask);
            }
        }
        Ok(())
    }
}
