// SPDX-License-Identifier: MPL-2.0
//! Bus decode: what the processor reaches at each address and port.

use alloc::boxed::Box;

use top_state::{MemBlock, MemClass};
use top_v30mz::{Bus, Fetched};
use top_wswan::{
    dma::{self, GeneralControl, Sound as SoundDma, SoundControl},
    eeprom::{self, Part},
    irq::{Controller, Source},
    keys::{self, Held},
    map::{self, PortOwner, Region, port},
    model::Model,
    serial, sound,
    system::{NmiControl, SystemControl, SystemControl2, SystemControl3, SystemTest},
    timer::{Control, Timer},
    timing,
    video::{Beam, LINE_DOTS, PALETTE_RAM, Registers, VideoMode, beam, line::RAM_BYTES, regs},
};

use crate::{
    boot,
    cartridge::{Cartridge, SerialEeprom, memory_id},
    output::Output,
};

/// Clocks of a step that pass in one piece.
const LONG_STEP: u32 = 0x4000;
const _: () = assert!((LONG_STEP / timing::SAMPLE_DIVIDER) as usize <= sound::unit::SAMPLES / 2);

/// Value of a memory read with nothing behind it: holes of the internal
/// address space, an empty cartridge window. `single-source (Mesen2)`
/// (U-4376).
pub const OPEN_MEMORY_VALUE: u8 = 0x90;

/// Number of system chip ports, `0x00-0xB7`.
pub const SOC_PORTS: usize = 0xB8;

/// Paths of the memories in a state (ADR-0051 §3).
pub(crate) const BOARD_PATH: [u8; 4] = [0, 0, 0, 0];
pub(crate) const VIDEO_PATH: [u8; 4] = [2, 0, 0, 0];
pub(crate) const EEPROM_PATH: [u8; 4] = [7, 0, 0, 0];

/// Everything on the bus except the processor.
pub struct Board {
    pub model: Model,
    /// Internal RAM. 64 KiB are always allocated; the decode limits what the
    /// model and mode can reach.
    pub ram: MemBlock,
    pub cartridge: Cartridge,
    pub boot_rom: Option<Box<[u8]>>,
    pub irq: Controller,
    pub hblank_timer: Timer,
    pub vblank_timer: Timer,
    pub timer_control: Control,
    pub system: SystemControl,
    pub system2: SystemControl2,
    /// Raw values of the system chip ports that no unit owns yet.
    pub ports: [u8; SOC_PORTS],
    pub held: Held,
    pub key_select: u8,
    /// Port `0xB5` as it read at the last key check.
    pub(crate) key_read: u8,
    pub serial: serial::Port,
    pub sound: sound::Unit,
    pub sound_dma: SoundDma,
    /// Clocks the sound unit is behind the start of the current processor
    /// step, and clocks it already ran into the step. One of them is zero.
    pub(crate) sound_behind: u32,
    pub(crate) sound_ahead: u32,
    /// Frames the sound button still shows its icons for.
    pub(crate) volume_icons: u8,
    /// Current line, port `0x02`.
    pub line: u8,
    /// Internal EEPROM, ports `0xBA-0xBE`.
    pub eeprom: SerialEeprom,
    /// Between the display registers and the panel (quirk 5 of the crate
    /// header).
    pub beam: Beam,
    /// The picture: 144 lines of 224 dots, top line first, as 12-bit `0x0RGB`
    /// words ([`beam::PICTURE_BYTES`]); mono shades are greys. Turning them
    /// into light is the presentation's work (plan decision D10).
    pub picture: MemBlock,
    /// Clock of the line at which the current step started; the `clock`
    /// argument of the bus counts from it.
    pub line_clock: u32,
    /// Clock at which the picture before the current one ended.
    pub(crate) field_start: u64,
    /// And the one before that.
    pub(crate) field_before: u64,
    /// The set-up time of the running general DMA is over.
    pub(crate) moving: bool,
    /// Wait-state clocks collected since the processor last asked.
    pub(crate) wait: u32,
    /// Where instructions last came from. It follows from the banks and the
    /// two system registers, so every port write forgets it.
    pub(crate) code: CodeWindow,
}

/// 64 KiB of plain ROM on the bus of the processor.
#[derive(Clone, Copy, Debug)]
pub(crate) struct CodeWindow {
    /// The upper bits of the address.
    bank: u32,
    /// Place of the first byte in the image.
    start: usize,
    wide: bool,
    wait: u32,
}

impl CodeWindow {
    pub(crate) const NONE: Self = Self {
        bank: u32::MAX,
        start: 0,
        wide: false,
        wait: 0,
    };
}

/// The internal RAM as the units read it.
fn array(ram: &MemBlock) -> &[u8; RAM_BYTES] {
    ram.bytes().first_chunk().expect("allocated with this size")
}

impl Board {
    /// A board at power-on with a cartridge. Without a boot ROM image it is in
    /// the state the boot ROM leaves ([`crate::boot`]).
    #[must_use]
    pub fn new(model: Model, cartridge: Cartridge, boot_rom: Option<Box<[u8]>>) -> Self {
        Self::with_eeprom(model, cartridge, boot_rom, None)
    }

    pub(crate) fn with_eeprom(
        model: Model,
        cartridge: Cartridge,
        boot_rom: Option<Box<[u8]>>,
        kept: Option<&[u8]>,
    ) -> Self {
        let mut ports = [0; SOC_PORTS];
        // 158, the default of every model (U-4364).
        ports[usize::from(port::LAST_LINE)] = timing::LINES_PER_FRAME as u8 - 1;
        if model != Model::Sphinx2 {
            ports[0x17] = 155;
        }
        let bytes = model.internal_eeprom_bytes() as usize;
        let mut owner = MemBlock::new(memory_id(EEPROM_PATH), MemClass::Durable, bytes);
        let stored = owner.update(0, bytes, |owner| match kept {
            Some(image) => owner.copy_from_slice(image),
            None => eeprom::default_owner(model, owner),
        });
        debug_assert!(stored);
        let mut picture = MemBlock::new(
            memory_id(VIDEO_PATH),
            MemClass::Volatile,
            beam::PICTURE_BYTES,
        );
        beam::whiten(&mut picture, 0);
        let mut board = Self {
            model,
            ram: MemBlock::new(memory_id(BOARD_PATH), MemClass::Volatile, RAM_BYTES),
            cartridge,
            boot_rom,
            irq: Controller::default(),
            hblank_timer: Timer::default(),
            vblank_timer: Timer::default(),
            timer_control: Control(0),
            system: SystemControl(model.power_on_system_control()),
            system2: SystemControl2(0),
            ports,
            held: Held::default(),
            key_select: 0,
            key_read: 0,
            serial: serial::Port::default(),
            sound: sound::Unit::new(model),
            sound_dma: SoundDma::default(),
            sound_behind: 0,
            sound_ahead: 0,
            volume_icons: 0,
            line: 0,
            eeprom: SerialEeprom::new(eeprom::Port::new(), true, owner),
            beam: Beam::default(),
            picture,
            line_clock: 0,
            field_start: 0,
            field_before: 0,
            moving: false,
            wait: 0,
            code: CodeWindow::NONE,
        };
        if board.boot_rom.is_none() {
            boot::leave_board(&mut board);
        }
        board
    }

    /// Whether the colour-only resources are switched on (port `0x60` bit 7).
    #[must_use]
    pub const fn colour_mode(&self) -> bool {
        self.model.is_colour() && self.system2.colour()
    }

    /// The command format of the internal EEPROM: 1 kbit on the mono chip and
    /// on a colour chip in mono mode, 16 kbit in colour mode.
    /// `single-source (Mesen2)`: `ref: Mesen2@b9fa69dd:Core/WS/WsEeprom.cpp:54-61`.
    #[must_use]
    pub const fn eeprom_part(&self) -> Part {
        if self.colour_mode() {
            Part::C86
        } else {
            Part::C46
        }
    }

    /// Video mode selected by port `0x60`; the mono chip has no such port.
    #[must_use]
    pub const fn video_mode(&self) -> VideoMode {
        if self.model.is_colour() {
            VideoMode::from_control(self.system2)
        } else {
            VideoMode::Mono
        }
    }

    /// The display register file, read out of the port values.
    #[must_use]
    pub fn video_registers(&self) -> Registers {
        let ports = &self.ports;
        let four = |at: usize| [ports[at], ports[at + 1], ports[at + 2], ports[at + 3]];
        let mut mono_palettes = [0; 16];
        for (index, word) in mono_palettes.iter_mut().enumerate() {
            *word = u16::from_le_bytes([ports[0x20 + 2 * index], ports[0x21 + 2 * index]]);
        }
        let mut panel_timing = [0; 8];
        panel_timing.copy_from_slice(&ports[0x70..0x78]);
        Registers {
            control: ports[0x00],
            back_colour: ports[0x01],
            line: self.line,
            line_compare: ports[0x03],
            sprite_base: ports[0x04],
            sprite_first: ports[0x05],
            sprite_count: ports[0x06],
            screen_base: ports[0x07],
            screen2_window: four(0x08),
            sprite_window: four(0x0C),
            scroll: four(0x10),
            lcd_control: ports[0x14],
            lcd_icons: ports[0x15],
            last_line: ports[0x16],
            back_porch: ports[0x17],
            icon_latch: ports[0x1A],
            shade_table: four(0x1C),
            mono_palettes,
            panel_timing,
        }
    }

    /// Level of the processor's maskable interrupt input.
    #[must_use]
    pub fn interrupt_line(&self) -> bool {
        self.irq.pending_vector().is_some()
    }

    fn region(&self, address: u32) -> Region {
        // Without a boot ROM image the overlay is treated as locked out.
        let locked = self.system.boot_locked() || self.boot_rom.is_none();
        map::region(self.model, self.colour_mode(), locked, address)
    }

    fn open_port(&self) -> u8 {
        self.model.open_bus_port_value(self.colour_mode())
    }

    /// Processor clocks from power-on to the start of the current step.
    #[must_use]
    pub const fn clock(&self) -> u64 {
        self.cartridge.now
    }

    /// Lets the clocks of a step pass, then applies the line events that it
    /// reached, in time order.
    pub(crate) fn pass(&mut self, mut clocks: u32, output: &mut impl Output) {
        // Only a stream of prefixes takes this long. Its samples would not
        // fit in the sound unit.
        while clocks > LONG_STEP {
            clocks -= LONG_STEP;
            self.pass_part(LONG_STEP, output);
            self.drain_sound(output);
        }
        self.pass_part(clocks, output);
    }

    fn pass_part(&mut self, clocks: u32, output: &mut impl Output) {
        output.serial(self, clocks);
        self.advance_units(clocks, output.linked());
        let before = self.line_clock;
        self.line_clock += clocks;
        if before < timing::HBLANK_CLOCK && self.line_clock >= timing::HBLANK_CLOCK {
            self.horizontal_blank();
        }
        while self.line_clock >= timing::CLOCKS_PER_LINE {
            self.line_clock -= timing::CLOCKS_PER_LINE;
            let (last, start) = (self.line, self.field_start);
            self.begin_line();
            if self.field_start != start {
                let lines = u64::from(last) + 1;
                let frame = self
                    .field_start
                    .saturating_sub(lines * u64::from(timing::CLOCKS_PER_LINE));
                output.field(frame, self.field_start, &self.picture);
            }
            if self.line_clock >= timing::HBLANK_CLOCK {
                self.horizontal_blank();
            }
        }
    }

    /// Lets `clocks` processor clocks pass for the units that do not run by
    /// lines, with the connector open.
    pub fn advance(&mut self, clocks: u32) {
        self.advance_serial(clocks);
        self.advance_units(clocks, false);
    }

    fn serial_test(&self) -> bool {
        SystemTest(self.ports[usize::from(port::SYSTEM_TEST)]).serial_test()
    }

    pub(crate) fn advance_serial(&mut self, clocks: u32) -> Option<u64> {
        let byte = self.serial.advance(clocks)?;
        self.serial_lines();
        self.serial.frame(byte, self.serial_test())
    }

    pub(crate) fn receive_serial(&mut self, value: u64) -> bool {
        if !self.serial.receive_frame(value, self.serial_test()) {
            return false;
        }
        self.serial_lines();
        true
    }

    fn catch_up_karnak(&mut self, clock: u32) {
        if self.cartridge.catch_up_karnak(clock) {
            self.irq.raise(Source::Cartridge);
        }
        if self.cartridge.mapper == top_wswan::cart::Mapper::Karnak {
            self.irq
                .set_level(Source::Cartridge, self.cartridge.interrupt());
        }
    }

    fn advance_units(&mut self, clocks: u32, linked: bool) {
        if self.cartridge.advance_with_pulse(clocks) {
            self.irq.raise(Source::Cartridge);
        }
        self.irq
            .set_level(Source::Cartridge, self.cartridge.interrupt());
        let due = self.sound_behind + clocks;
        self.sound_behind = due.saturating_sub(self.sound_ahead);
        self.sound_ahead = self.sound_ahead.saturating_sub(due);
        // A linked step can end at a bench checkpoint. Mix every window
        // due by that step while there is still a sink. Otherwise Sound,
        // a jack change or reset can finish a sample at the cut and leave
        // it in the output queue, which a speculative restore discards.
        let phase = if linked { self.sound.window_clock() } else { 0 };
        if self.sound_behind + phase >= dma::SOUND_WINDOW
            || SoundControl(self.sound_dma.control).enable()
        {
            self.run_sound(0);
        }
    }

    /// Brings the sound unit up to clock `until` of the current processor
    /// step, before something it reads changes or somebody reads it.
    fn run_sound(&mut self, until: u32) {
        let mut left = (self.sound_behind + until).saturating_sub(self.sound_ahead);
        if left == 0 {
            return;
        }
        self.sound_behind = 0;
        self.sound_ahead = until;
        while left != 0 {
            let (ran, dma) = self.sound.run(left, array(&self.ram));
            left -= ran;
            if dma && let Some(address) = self.sound_dma.turn() {
                // The read adds the wait state of a slow source.
                let value = self.read(address, 0);
                self.wait += SoundDma::cost(1);
                let target = SoundControl(self.sound_dma.control).target();
                let value = self.sound_dma.transfer(value);
                self.sound.dma_write(target, value);
            }
        }
    }

    /// Index of the first sample that was not handed out yet, on the 24 kHz
    /// grid that starts at power-on.
    pub(crate) fn next_sample(&self) -> u64 {
        let ahead = u64::from(self.sound_ahead);
        let behind = u64::from(self.sound_behind + self.sound.window_clock());
        let ended = (self.clock() + ahead).saturating_sub(behind);
        (ended / u64::from(timing::SAMPLE_DIVIDER))
            .saturating_sub(self.sound.samples().len() as u64)
    }

    /// Hands out the samples that wait, at a step boundary.
    pub(crate) fn drain_sound(&mut self, output: &mut impl Output) {
        if self.sound.samples().is_empty() {
            return;
        }
        for (index, &sample) in (self.next_sample()..).zip(self.sound.samples()) {
            output.sample(index, sample);
        }
        self.sound.clear_samples();
    }

    /// Ends the sound at a power cycle. A sample that was already due waits
    /// for the next run, so the output has no gap.
    pub(crate) fn settle_sound(&mut self) {
        self.run_sound(0);
    }

    /// The sound button of the console.
    pub fn volume_button(&mut self) {
        self.run_sound(0);
        self.sound.volume_button();
        self.volume_icons = 128;
    }

    /// Plugs the headphones in or out.
    pub fn set_headphones(&mut self, plugged: bool) {
        self.run_sound(0);
        self.sound.headphones = plugged;
    }

    /// Port `0x1A`: the panel block as written, the volume segments, and for
    /// 128 frames after the sound button the icon of the output in use.
    /// `single-source (Mesen2)`: `ref: Mesen2@b9fa69dd:Core/WS/WsPpu.cpp:440-477`.
    #[must_use]
    pub fn icon_status(&self) -> u8 {
        let output = match (self.volume_icons, self.sound.headphones) {
            (0, _) => 0,
            (_, true) => 0x02,
            (_, false) => 0x10,
        };
        self.ports[0x1A] | self.sound.volume_segments() << 2 | output
    }

    /// Internal RAM storage as a fixed-size 64 KiB array.
    #[must_use]
    pub fn ram_bytes(&self) -> &[u8; RAM_BYTES] {
        array(&self.ram)
    }

    /// Port `0xB5` as read at the last vertical-blank key check.
    #[must_use]
    pub const fn key_read(&self) -> u8 {
        self.key_read
    }

    /// Remaining frames that the console sound icon stays lit.
    #[must_use]
    pub const fn volume_icons(&self) -> u8 {
        self.volume_icons
    }

    /// General DMA registers (`0x40-0x48`) without side effects.
    #[must_use]
    pub const fn general_dma(&self) -> dma::General {
        dma::General {
            source: self.transfer_source(),
            destination: u16::from_le_bytes([self.ports[0x44], self.ports[0x45]]),
            length: self.transfer_length(),
            control: self.ports[port::GDMA_CONTROL as usize],
        }
    }

    /// Whether a running general DMA has passed its set-up phase.
    #[must_use]
    pub const fn general_dma_moving(&self) -> bool {
        self.moving
    }

    /// Reads one byte from the 20-bit physical address space without wait
    /// states, flash status toggles or other side effects.
    #[must_use]
    pub fn peek_memory(&self, address: u32) -> u8 {
        match self.region(address) {
            Region::InternalRam => self.ram.get((address & 0xFFFF) as usize),
            Region::InternalOpen => None,
            Region::Save => self.cartridge.peek_save(address),
            Region::Rom0 | Region::Rom1 | Region::RomLinear => self.cartridge.peek_rom(address),
            Region::BootRom => {
                let offset = (address & map::ADDRESS_MASK) - self.model.boot_rom_base();
                self.boot_rom
                    .as_deref()
                    .and_then(|image| image.get(offset as usize).copied())
            }
        }
        .unwrap_or(OPEN_MEMORY_VALUE)
    }

    /// Reads one I/O port without advancing units, clearing the serial receive
    /// flag, or adding wait states.
    #[must_use]
    pub fn peek_port(&self, number: u16) -> u8 {
        let index = number as u8;
        match map::port_owner(number) {
            PortOwner::Soc => self.soc_peek(index),
            PortOwner::InternalEeprom => match index {
                port::EEPROM_DATA..=port::EEPROM_CONTROL => {
                    self.eeprom.read(index - port::EEPROM_DATA)
                }
                _ => self.open_port(),
            },
            PortOwner::Cartridge => self
                .cartridge
                .peek_port(index)
                .unwrap_or_else(|| self.open_port()),
            PortOwner::Open => self.open_port(),
        }
    }

    fn soc_peek(&self, index: u8) -> u8 {
        if !map::soc_port_exists(self.model, index) || map::soc_port_write_only(index) {
            return self.open_port();
        }
        match index {
            0x40..=0x53 if !self.colour_mode() => 0,
            0x4A..=0x53 => self.sound_dma.read(index),
            0x6A | 0x6B | 0x80..=0x9E => self.sound.read(index),
            0x1A => self.icon_status(),
            port::SYSTEM_CONTROL_3 => {
                SystemControl3::written(self.model, self.ports[usize::from(index)]).0
            }
            port::IRQ_ACKNOWLEDGE => 0,
            port::LINE_CURRENT => self.line,
            0x00..=0x3F => regs::read(self.colour_mode(), index, self.ports[usize::from(index)]),
            port::SYSTEM_CONTROL_2 => self.system2.0,
            port::SYSTEM_CONTROL => self.system.0,
            port::TIMER_CONTROL => self.timer_control.0,
            0xA4 => self.hblank_timer.reload() as u8,
            0xA5 => (self.hblank_timer.reload() >> 8) as u8,
            0xA6 => self.vblank_timer.reload() as u8,
            0xA7 => (self.vblank_timer.reload() >> 8) as u8,
            0xA8 => self.hblank_timer.counter() as u8,
            0xA9 => (self.hblank_timer.counter() >> 8) as u8,
            0xAA => self.vblank_timer.counter() as u8,
            0xAB => (self.vblank_timer.counter() >> 8) as u8,
            port::IRQ_VECTOR => {
                self.catch_up_karnak(clock);
                self.irq.read_vector()
            }
            port::IRQ_ENABLE => self.irq.enable(),
            port::IRQ_STATUS => {
                self.catch_up_karnak(clock);
                self.irq.pending()
            }
            port::KEYS => keys::read(self.key_select, self.held),
            port::SERIAL_DATA => self.serial.receive_buffer(),
            port::SERIAL_CONTROL => self.serial.status().0,
            _ => self.ports[usize::from(index)],
        }
    }

    fn serial_lines(&mut self) {
        let (send, receive) = (self.serial.send_line(), self.serial.receive_line());
        self.irq.set_level(Source::SerialSend, send);
        self.irq.set_level(Source::SerialReceive, receive);
    }

    /// Brings the picture and the sprite table copy up to clock `until` of the
    /// line, before something they read changes.
    fn catch_up(&mut self, until: u32) {
        let regs = self.video_registers();
        let colour_mode = self.colour_mode();
        let ram = array(&self.ram);
        self.beam.show(&regs, ram, until, &mut self.picture);
        self.beam.copy_sprites(&regs, colour_mode, ram, until);
    }

    /// Event at clock 224 of a line (quirk 1 of the crate header).
    pub fn horizontal_blank(&mut self) {
        self.catch_up(LINE_DOTS as u32);
        let regs = self.video_registers();
        self.beam.compose(&regs, array(&self.ram));
        if self.hblank_timer.tick(
            self.timer_control.hblank_enable(),
            self.timer_control.hblank_repeat(),
        ) {
            self.irq.raise(Source::HblankTimer);
        }
    }

    /// Events at the start of a line (quirk 1 of the crate header).
    pub fn begin_line(&mut self) {
        self.catch_up(timing::CLOCKS_PER_LINE);
        let last = self.ports[usize::from(port::LAST_LINE)];
        let before = self.line;
        self.line = if before >= last { 0 } else { before + 1 };
        let regs = self.video_registers();
        if u32::from(before) == timing::VBLANK_LINE
            || (self.line == 0 && u32::from(before) < timing::VBLANK_LINE)
        {
            beam::finish(&regs, &mut self.picture);
            self.volume_icons = self.volume_icons.saturating_sub(1);
            self.field_before = self.field_start;
            self.field_start = self.clock() - u64::from(self.line_clock);
        }
        self.beam.begin_line(&regs, self.video_mode());
        if self.line == 0 {
            self.run_sound(0);
        }
        if self.line == self.ports[usize::from(port::LINE_COMPARE)] {
            self.irq.raise(Source::LineMatch);
        }
        if u32::from(self.line) == timing::VBLANK_LINE {
            let keys = keys::read(self.key_select, self.held);
            if keys::pressed(self.key_read, keys) {
                self.irq.raise(Source::Key);
            }
            self.key_read = keys;
            self.irq.raise(Source::Vblank);
            if self.vblank_timer.tick(
                self.timer_control.vblank_enable(),
                self.timer_control.vblank_repeat(),
            ) {
                self.irq.raise(Source::VblankTimer);
            }
        }
    }

    fn soc_read(&mut self, index: u8, clock: u32) -> u8 {
        if !map::soc_port_exists(self.model, index) || map::soc_port_write_only(index) {
            return self.open_port();
        }
        match index {
            // The DMA registers are out of reach in mono mode.
            0x40..=0x53 if !self.colour_mode() => 0,
            0x4A..=0x53 => {
                self.run_sound(clock);
                self.sound_dma.read(index)
            }
            0x6A | 0x6B | 0x80..=0x9E => {
                self.run_sound(clock);
                self.sound.read(index)
            }
            0x1A => self.icon_status(),
            port::SYSTEM_CONTROL_3 => {
                SystemControl3::written(self.model, self.ports[usize::from(index)]).0
            }
            port::IRQ_ACKNOWLEDGE => 0,
            port::LINE_CURRENT => self.line,
            0x00..=0x3F => regs::read(self.colour_mode(), index, self.ports[usize::from(index)]),
            port::SYSTEM_CONTROL_2 => self.system2.0,
            port::SYSTEM_CONTROL => self.system.0,
            port::TIMER_CONTROL => self.timer_control.0,
            0xA4 => self.hblank_timer.reload() as u8,
            0xA5 => (self.hblank_timer.reload() >> 8) as u8,
            0xA6 => self.vblank_timer.reload() as u8,
            0xA7 => (self.vblank_timer.reload() >> 8) as u8,
            0xA8 => self.hblank_timer.counter() as u8,
            0xA9 => (self.hblank_timer.counter() >> 8) as u8,
            0xAA => self.vblank_timer.counter() as u8,
            0xAB => (self.vblank_timer.counter() >> 8) as u8,
            port::IRQ_VECTOR => {
                self.catch_up_karnak(clock);
                self.irq.read_vector()
            }
            port::IRQ_ENABLE => self.irq.enable(),
            port::IRQ_STATUS => {
                self.catch_up_karnak(clock);
                self.irq.pending()
            }
            port::KEYS => keys::read(self.key_select, self.held),
            port::SERIAL_DATA => {
                let value = self.serial.read_data();
                self.serial_lines();
                value
            }
            port::SERIAL_CONTROL => self.serial.status().0,
            _ => self.ports[usize::from(index)],
        }
    }

    fn soc_write(&mut self, index: u8, value: u8, clock: u32) {
        if !map::soc_port_exists(self.model, index) {
            return;
        }
        if matches!(index, 0x00..=0x3F | port::SYSTEM_CONTROL_2) {
            self.catch_up(self.line_clock + clock);
        }
        match index {
            0x40..=0x53 if !self.colour_mode() => {}
            0x4A..=0x53 => {
                self.run_sound(clock);
                self.sound_dma.write(index, value);
            }
            0x64..=0x6B | 0x80..=0x9E => {
                self.run_sound(clock);
                self.sound.write(index, value);
            }
            // Read-only: the current line and the two timer counters.
            port::LINE_CURRENT | 0xA8..=0xAB | port::IRQ_STATUS => {}
            0x00..=0x3F => {
                self.ports[usize::from(index)] = regs::written(self.model, index, value);
            }
            // The panel timing is locked with the boot ROM.
            0x70..=0x77 if self.system.boot_locked() => {}
            port::SYSTEM_CONTROL_2 => self.system2 = SystemControl2::written(value),
            port::SYSTEM_TEST => {
                self.ports[usize::from(index)] = SystemTest::written(value).0;
            }
            port::NMI_CONTROL => {
                self.ports[usize::from(index)] = NmiControl::written(value).0;
            }
            port::SYSTEM_CONTROL => self.system = self.system.written(value),
            port::TIMER_CONTROL => self.timer_control = Control(value),
            0xA4 => self.hblank_timer.write_reload(false, value),
            0xA5 => self.hblank_timer.write_reload(true, value),
            0xA6 => self.vblank_timer.write_reload(false, value),
            0xA7 => self.vblank_timer.write_reload(true, value),
            port::IRQ_VECTOR => self.irq.write_base(value),
            port::IRQ_ENABLE => {
                if value & Source::Cartridge.mask() != 0 {
                    self.catch_up_karnak(clock);
                }
                self.irq.write_enable(value);
            }
            port::IRQ_ACKNOWLEDGE => {
                if value & Source::Cartridge.mask() != 0 {
                    self.catch_up_karnak(clock);
                }
                self.irq.acknowledge(value);
            }
            port::KEYS => self.key_select = value & 0x70,
            port::SERIAL_DATA => {
                self.serial.write_data(value, self.serial_test());
                self.serial_lines();
            }
            port::SERIAL_CONTROL => {
                self.serial.write_control(value);
                self.serial_lines();
            }
            port::GDMA_CONTROL => {
                self.ports[usize::from(index)] = dma::written(index, value);
                if GeneralControl(value).enable() {
                    self.start_transfer();
                }
            }
            0x40..=0x49 => self.ports[usize::from(index)] = dma::written(index, value),
            _ => self.ports[usize::from(index)] = value,
        }
    }

    /// Ports `0x40-0x42`, the running source of the general DMA.
    const fn transfer_source(&self) -> u32 {
        u32::from_le_bytes([self.ports[0x40], self.ports[0x41], self.ports[0x42], 0])
    }

    /// Ports `0x46` and `0x47`: the bytes left.
    const fn transfer_length(&self) -> u16 {
        u16::from_le_bytes([self.ports[0x46], self.ports[0x47]])
    }

    /// The general DMA holds the processor.
    #[must_use]
    pub const fn transferring(&self) -> bool {
        GeneralControl(self.ports[port::GDMA_CONTROL as usize]).enable()
    }

    /// Whether the general DMA has a word to move and can read it.
    fn can_transfer(&self) -> bool {
        self.transfer_length() != 0
            && match self.region(self.transfer_source()) {
                Region::InternalRam | Region::InternalOpen => true,
                Region::Rom0 | Region::Rom1 | Region::RomLinear => {
                    self.system.rom_bus_16() && !self.system.rom_wait()
                }
                Region::Save | Region::BootRom => false,
            }
    }

    /// Clears the start bit unless there is a word to move.
    fn start_transfer(&mut self) {
        self.moving = false;
        if !self.can_transfer() {
            self.ports[usize::from(port::GDMA_CONTROL)] &= 0x7F;
        }
    }

    /// A step of the general DMA (quirk 6 of the crate header): its set-up
    /// time, then a word at a time. Returns the clocks of the step.
    pub fn transfer_step(&mut self) -> u32 {
        if !self.moving {
            self.moving = true;
            return dma::SETUP_CLOCKS + self.take_wait();
        }
        let source = self.transfer_source();
        let destination = u16::from_le_bytes([self.ports[0x44], self.ports[0x45]]);
        let length = self.transfer_length();
        let word = self.read_word(source, 1);
        self.write_word(destination.into(), word, dma::WORD_CLOCKS);
        let down = GeneralControl(self.ports[usize::from(port::GDMA_CONTROL)]).decrement();
        let (source, destination) = if down {
            (source.wrapping_sub(2), destination.wrapping_sub(2))
        } else {
            (source + 2, destination.wrapping_add(2))
        };
        let source = (source & map::ADDRESS_MASK).to_le_bytes();
        self.ports[0x40..0x43].copy_from_slice(&source[..3]);
        self.ports[0x44..0x46].copy_from_slice(&destination.to_le_bytes());
        self.ports[0x46..0x48].copy_from_slice(&(length - 2).to_le_bytes());
        if !self.can_transfer() {
            self.moving = false;
            self.ports[usize::from(port::GDMA_CONTROL)] &= 0x7F;
        }
        dma::WORD_CLOCKS + self.take_wait()
    }
}

impl Board {
    /// Wait states of an access.
    fn wait_states(&self, region: Region) -> u32 {
        u32::from(match region {
            Region::Save => !self.model.is_colour() || self.system2.save_wait(),
            Region::Rom0 | Region::Rom1 | Region::RomLinear => self.system.rom_wait(),
            Region::InternalRam | Region::InternalOpen | Region::BootRom => false,
        })
    }

    /// Whether the memory answers with a word at an even address.
    const fn is_wide(&self, region: Region) -> bool {
        match region {
            Region::Save => false,
            Region::Rom0 | Region::Rom1 | Region::RomLinear => self.system.rom_bus_16(),
            Region::InternalRam | Region::InternalOpen | Region::BootRom => true,
        }
    }

    /// Clocks a word access takes more than a byte without a wait state.
    fn word_wait(&self, region: Region) -> u32 {
        let wait = self.wait_states(region);
        if self.is_wide(region) {
            wait
        } else {
            1 + 2 * wait
        }
    }

    /// The same for the ports. Those of the cartridge are on an 8-bit bus.
    fn port_wait(&self, port: u16) -> u32 {
        u32::from(map::port_owner(port) == PortOwner::Cartridge && self.system2.cartridge_io_wait())
    }

    /// Byte at an address, without its wait state.
    fn peek(&mut self, region: Region, address: u32, clock: u32) -> u8 {
        match region {
            Region::InternalRam => self.ram.get((address & 0xFFFF) as usize),
            Region::InternalOpen => None,
            Region::Save => self.cartridge.read_save(address, clock),
            Region::Rom0 | Region::Rom1 | Region::RomLinear => {
                self.cartridge.read_rom(address, clock)
            }
            Region::BootRom => {
                let offset = (address & map::ADDRESS_MASK) - self.model.boot_rom_base();
                self.boot_rom
                    .as_deref()
                    .and_then(|image| image.get(offset as usize).copied())
            }
        }
        .unwrap_or(OPEN_MEMORY_VALUE)
    }

    /// Word at an even address, low byte first, without its wait state.
    fn peek_word(&mut self, region: Region, address: u32, clock: u32) -> [u8; 2] {
        match region {
            Region::InternalRam => {
                let at = (address & 0xFFFE) as usize;
                let ram = array(&self.ram);
                [ram[at], ram[at + 1]]
            }
            Region::Rom0 | Region::Rom1 | Region::RomLinear => self
                .cartridge
                .read_rom_word(address, clock)
                .map(|byte| byte.unwrap_or(OPEN_MEMORY_VALUE)),
            Region::InternalOpen | Region::Save | Region::BootRom => [
                self.peek(region, address, clock),
                self.peek(region, address + 1, clock),
            ],
        }
    }

    fn fetch_slowly(&mut self, address: u32) -> Fetched {
        let region = self.region(address);
        self.find_code(region, address);
        let wait = self.wait_states(region);
        if address & 1 == 0 && self.is_wide(region) {
            let [low, high] = self.peek_word(region, address, 0);
            return Fetched {
                low,
                high: Some(high),
                wait,
            };
        }
        Fetched {
            low: self.peek(region, address, 0),
            high: None,
            wait,
        }
    }

    /// Finds the window of an address, if it shows plain ROM.
    fn find_code(&mut self, region: Region, address: u32) {
        let rom = matches!(region, Region::Rom0 | Region::Rom1 | Region::RomLinear);
        // The boot ROM covers a part of the last bank only.
        let covered = !self.system.boot_locked() && self.boot_rom.is_some();
        if rom
            && !covered
            && let Some(start) = self.cartridge.plain_rom(address)
        {
            self.code = CodeWindow {
                bank: address >> 16,
                start,
                wide: self.is_wide(region),
                wait: self.wait_states(region),
            };
        }
    }

    fn write_byte(&mut self, region: Region, address: u32, value: u8, clock: u32) {
        match region {
            Region::InternalRam => {
                // The palette RAM, and the sprite table while it is copied.
                if address & 0xFFFF >= u32::from(PALETTE_RAM)
                    || u32::from(self.line) == timing::VBLANK_LINE
                {
                    self.catch_up(self.line_clock + clock);
                }
                if (address & 0xFFFF) >> 6 == u32::from(self.sound.registers().wave_base) {
                    self.run_sound(clock);
                }
                let stored = self.ram.set((address & 0xFFFF) as usize, value);
                debug_assert!(stored);
            }
            Region::Save => self.cartridge.write_save(address, value, clock),
            // The system chip drops writes to the ROM windows, so a flash is
            // programmed through the save window.
            Region::InternalOpen
            | Region::Rom0
            | Region::Rom1
            | Region::RomLinear
            | Region::BootRom => {}
        }
    }
}

impl Bus for Board {
    #[inline]
    fn fetch(&mut self, address: u32) -> Fetched {
        let code = self.code;
        if address >> 16 == code.bank {
            let at = code.start + (address & 0xFFFF) as usize;
            let rom = self.cartridge.rom();
            return Fetched {
                low: rom[at],
                high: (code.wide && address & 1 == 0).then(|| rom[at + 1]),
                wait: code.wait,
            };
        }
        // RAM in every model and mode.
        if address < 0x4000 {
            let at = (address & 0x3FFF) as usize;
            let ram = array(&self.ram);
            return Fetched {
                low: ram[at],
                high: (address & 1 == 0).then(|| ram[at | 1]),
                wait: 0,
            };
        }
        self.fetch_slowly(address)
    }

    fn read_word(&mut self, address: u32, clock: u32) -> u16 {
        let region = self.region(address);
        self.wait += self.word_wait(region);
        u16::from_le_bytes(self.peek_word(region, address, clock))
    }

    fn write_word(&mut self, address: u32, value: u16, clock: u32) {
        let region = self.region(address);
        self.wait += self.word_wait(region);
        let [low, high] = value.to_le_bytes();
        self.write_byte(region, address, low, clock);
        self.write_byte(region, address + 1, high, clock);
    }

    fn read(&mut self, address: u32, clock: u32) -> u8 {
        let region = self.region(address);
        self.wait += self.wait_states(region);
        self.peek(region, address, clock)
    }

    fn write(&mut self, address: u32, value: u8, clock: u32) {
        let region = self.region(address);
        self.wait += self.wait_states(region);
        self.write_byte(region, address, value, clock);
    }

    fn port_in_word(&mut self, port: u16, clock: u32) -> u16 {
        self.wait += u32::from(map::port_owner(port) == PortOwner::Cartridge);
        u16::from_le_bytes([self.port_in(port, clock), self.port_in(port + 1, clock)])
    }

    fn port_out_word(&mut self, port: u16, value: u16, clock: u32) {
        self.wait += u32::from(map::port_owner(port) == PortOwner::Cartridge);
        let [low, high] = value.to_le_bytes();
        self.port_out(port, low, clock);
        self.port_out(port + 1, high, clock);
    }

    fn port_in(&mut self, number: u16, clock: u32) -> u8 {
        let index = number as u8;
        self.wait += self.port_wait(number);
        match map::port_owner(number) {
            PortOwner::Soc => self.soc_read(index, clock),
            PortOwner::InternalEeprom => match index {
                port::EEPROM_DATA..=port::EEPROM_CONTROL => {
                    self.eeprom.read(index - port::EEPROM_DATA)
                }
                _ => self.open_port(),
            },
            PortOwner::Cartridge => self
                .cartridge
                .read_port(index, clock)
                .unwrap_or_else(|| self.open_port()),
            PortOwner::Open => self.open_port(),
        }
    }

    fn port_out(&mut self, number: u16, value: u8, clock: u32) {
        let index = number as u8;
        self.wait += self.port_wait(number);
        self.code = CodeWindow::NONE;
        match map::port_owner(number) {
            PortOwner::Soc => self.soc_write(index, value, clock),
            PortOwner::Cartridge => {
                if index == port::CART_KARNAK_TIMER {
                    self.catch_up_karnak(clock);
                }
                self.cartridge.write_port(index, value, clock);
                if index == port::CART_KARNAK_TIMER {
                    self.irq
                        .set_level(Source::Cartridge, self.cartridge.interrupt());
                }
            }
            PortOwner::InternalEeprom => {
                if matches!(index, port::EEPROM_DATA..=port::EEPROM_CONTROL) {
                    let part = self.eeprom_part();
                    self.eeprom.write(index - port::EEPROM_DATA, value, part);
                }
            }
            PortOwner::Open => {}
        }
    }

    fn interrupt_acknowledge(&mut self) -> u8 {
        // Port 0xB0 reads the vector the processor will take.
        self.irq.read_vector()
    }

    fn take_wait(&mut self) -> u32 {
        core::mem::take(&mut self.wait)
    }
}
