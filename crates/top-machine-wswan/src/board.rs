// SPDX-License-Identifier: MPL-2.0
//! Bus decode: what the processor reaches at each address and port.

use alloc::boxed::Box;

use top_v30mz::Bus;
use top_wswan::{
    cart::Banks,
    dma::{self, General, GeneralControl, Sound as SoundDma, SoundControl},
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

/// Value of a memory read with nothing behind it: holes of the internal
/// address space, an empty cartridge window. `single-source (Mesen2)`
/// (U-4376).
pub const OPEN_MEMORY_VALUE: u8 = 0x90;

/// Number of system chip ports, `0x00-0xB7`.
pub const SOC_PORTS: usize = 0xB8;

/// Everything on the bus except the processor.
pub struct Board {
    pub model: Model,
    /// Internal RAM. 64 KiB are always allocated; the decode limits what the
    /// model and mode can reach.
    pub ram: Box<[u8; RAM_BYTES]>,
    pub rom: Box<[u8]>,
    pub save: Box<[u8]>,
    pub boot_rom: Option<Box<[u8]>>,
    pub banks: Banks,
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
    key_read: u8,
    pub serial: serial::Port,
    pub sound: sound::Unit,
    pub sound_dma: SoundDma,
    /// Clocks the sound unit is behind the start of the current processor
    /// step, and clocks it already ran into the step. One of them is zero.
    sound_behind: u32,
    sound_ahead: u32,
    /// Frames the sound button still shows its icons for.
    volume_icons: u8,
    /// Current line, port `0x02`.
    pub line: u8,
    /// Port side of the internal EEPROM, ports `0xBA-0xBE`.
    pub eeprom: eeprom::Port,
    /// Content of the internal EEPROM, two bytes per word.
    pub eeprom_memory: Box<[u8]>,
    /// Data word as last written through ports `0xBA-0xBB`.
    eeprom_data: u16,
    /// Between the display registers and the panel (quirk 5 of the crate
    /// header).
    pub beam: Beam,
    /// The picture: 144 lines of 224 dots, top line first, as 12-bit `0x0RGB`
    /// words; mono shades are greys. Turning them into light is the
    /// presentation's work (plan decision D10).
    pub picture: Box<[u16]>,
    /// Clock of the line at which the current processor step started; the
    /// `clock` argument of the bus counts from it.
    pub step_clock: u32,
    /// Wait-state clocks collected since the processor last asked.
    wait: u32,
}

fn cleared_ram() -> Box<[u8; RAM_BYTES]> {
    alloc::vec![0; RAM_BYTES]
        .into_boxed_slice()
        .try_into()
        .expect("the length of the array")
}

impl Board {
    /// A board at power-on with a cartridge ROM and `save_bytes` of save RAM.
    #[must_use]
    pub fn new(
        model: Model,
        rom: Box<[u8]>,
        save_bytes: usize,
        boot_rom: Option<Box<[u8]>>,
    ) -> Self {
        let mut ports = [0; SOC_PORTS];
        // 158, the default of every model (U-4364).
        ports[usize::from(port::LAST_LINE)] = timing::LINES_PER_FRAME as u8 - 1;
        if model != Model::Sphinx2 {
            ports[0x17] = 155;
        }
        // The boot ROM turns the panel on; without one it starts on.
        ports[0x14] = u8::from(boot_rom.is_none());
        Self {
            model,
            ram: cleared_ram(),
            rom,
            save: alloc::vec![0; save_bytes].into_boxed_slice(),
            boot_rom,
            banks: Banks::default(),
            irq: Controller::default(),
            hblank_timer: Timer::default(),
            vblank_timer: Timer::default(),
            timer_control: Control(0),
            system: SystemControl(model.power_on_system_control()),
            system2: SystemControl2(0),
            ports,
            held: Held(0),
            key_select: 0,
            key_read: 0,
            serial: serial::Port::default(),
            sound: sound::Unit::new(model),
            sound_dma: SoundDma::default(),
            sound_behind: 0,
            sound_ahead: 0,
            volume_icons: 0,
            line: 0,
            eeprom: eeprom::Port::new(),
            // An erased part reads all ones; the factory content is not
            // reproduced (quirk 7 of the crate header).
            eeprom_memory: alloc::vec![0xFF; model.internal_eeprom_bytes() as usize]
                .into_boxed_slice(),
            eeprom_data: 0,
            beam: Beam::default(),
            picture: alloc::vec![beam::WHITE; beam::PICTURE_DOTS].into_boxed_slice(),
            step_clock: 0,
            wait: 0,
        }
    }

    /// Whether the colour-only resources are switched on (port `0x60` bit 7).
    #[must_use]
    pub const fn colour_mode(&self) -> bool {
        self.model.is_colour() && self.system2.colour()
    }

    /// The internal EEPROM part of the model: 1 kbit on the mono chip,
    /// 16 kbit on the colour chips.
    #[must_use]
    pub const fn eeprom_part(&self) -> Part {
        if self.model.is_colour() {
            Part::C86
        } else {
            Part::C46
        }
    }

    fn eeprom_read(&self, index: u8) -> u8 {
        match index {
            0xBA => self.eeprom.read_data() as u8,
            0xBB => (self.eeprom.read_data() >> 8) as u8,
            0xBC => self.eeprom.command() as u8,
            0xBD => (self.eeprom.command() >> 8) as u8,
            port::EEPROM_CONTROL => self.eeprom.status(true),
            _ => self.open_port(),
        }
    }

    fn eeprom_write(&mut self, index: u8, value: u8) {
        let low = u16::from(value);
        let high = low << 8;
        match index {
            0xBA => {
                self.eeprom_data = (self.eeprom_data & 0xFF00) | low;
                self.eeprom.write_data(self.eeprom_data);
            }
            0xBB => {
                self.eeprom_data = (self.eeprom_data & 0x00FF) | high;
                self.eeprom.write_data(self.eeprom_data);
            }
            0xBC => {
                let command = (self.eeprom.command() & 0xFF00) | low;
                self.eeprom.write_command(command);
            }
            0xBD => {
                let command = (self.eeprom.command() & 0x00FF) | high;
                self.eeprom.write_command(command);
            }
            port::EEPROM_CONTROL => {
                let part = self.eeprom_part();
                self.eeprom
                    .write_control(value, true, part, &mut self.eeprom_memory);
            }
            _ => {}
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

    /// Lets `clocks` processor clocks pass for the units that do not run by
    /// lines. Nothing is on the other end of the serial cable, so the bytes
    /// sent are lost (plan ticket LINK1).
    pub fn advance(&mut self, clocks: u32) {
        if self.serial.advance(clocks).is_some() {
            self.serial_lines();
        }
        let due = self.sound_behind + clocks;
        self.sound_behind = due.saturating_sub(self.sound_ahead);
        self.sound_ahead = self.sound_ahead.saturating_sub(due);
        // Only the sound DMA, which takes clocks from the processor, needs
        // the unit to follow every step.
        if self.sound_behind >= dma::SOUND_WINDOW || SoundControl(self.sound_dma.control).enable() {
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
            let (ran, dma) = self.sound.run(left, &self.ram);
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

    /// The sound button of the console.
    pub fn volume_button(&mut self) {
        self.run_sound(0);
        self.sound.volume_button();
        self.volume_icons = 128;
    }

    /// Port `0x1A`: the panel block as written, the volume segments, and for
    /// 128 frames after the sound button the icon of the output in use.
    /// `single-source (Mesen2)`: `ref: Mesen2@b9fa69dd:Core/WS/WsPpu.cpp:440-477`.
    fn icon_status(&self) -> u8 {
        let output = match (self.volume_icons, self.sound.headphones) {
            (0, _) => 0,
            (_, true) => 0x02,
            (_, false) => 0x10,
        };
        self.ports[0x1A] | self.sound.volume_segments() << 2 | output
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
        self.beam.show(&regs, &self.ram, until, &mut self.picture);
        self.beam.copy_sprites(&regs, colour_mode, &self.ram, until);
    }

    /// Event at clock 224 of a line (quirk 1 of the crate header).
    pub fn horizontal_blank(&mut self) {
        self.catch_up(LINE_DOTS as u32);
        let regs = self.video_registers();
        self.beam.compose(&regs, &self.ram);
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
            port::IRQ_VECTOR => self.irq.read_vector(),
            port::IRQ_ENABLE => self.irq.enable(),
            port::IRQ_STATUS => self.irq.pending(),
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
            self.catch_up(self.step_clock + clock);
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
            port::IRQ_ENABLE => self.irq.write_enable(value),
            port::IRQ_ACKNOWLEDGE => self.irq.acknowledge(value),
            port::KEYS => self.key_select = value & 0x70,
            port::SERIAL_DATA => {
                let test = SystemTest(self.ports[usize::from(port::SYSTEM_TEST)]);
                self.serial.write_data(value, test.serial_test());
                self.serial_lines();
            }
            port::SERIAL_CONTROL => {
                self.serial.write_control(value);
                self.serial_lines();
            }
            port::GDMA_CONTROL => {
                self.ports[usize::from(index)] = dma::written(index, value);
                if GeneralControl(value).enable() {
                    self.general_dma(clock);
                }
            }
            0x40..=0x49 => self.ports[usize::from(index)] = dma::written(index, value),
            _ => self.ports[usize::from(index)] = value,
        }
    }

    /// General DMA (quirk 6 of the crate header): the whole transfer runs at
    /// the write that sets the start bit, and its clocks are charged to the
    /// processor as wait states.
    fn general_dma(&mut self, clock: u32) {
        let mut source =
            u32::from_le_bytes([self.ports[0x40], self.ports[0x41], self.ports[0x42], 0])
                & 0xF_FFFE;
        let mut destination = u16::from_le_bytes([self.ports[0x44], self.ports[0x45]]) & !1;
        let mut length = u16::from_le_bytes([self.ports[0x46], self.ports[0x47]]) & !1;
        let down = GeneralControl(self.ports[0x48]).decrement();
        let mut copied: u16 = 0;
        while length != 0 {
            let fast = match self.region(source) {
                Region::InternalRam | Region::InternalOpen => true,
                Region::Rom0 | Region::Rom1 | Region::RomLinear => {
                    self.system.rom_bus_16() && !self.system.rom_wait()
                }
                Region::Save | Region::BootRom => false,
            };
            if !fast {
                break;
            }
            for half in 0..2 {
                let value = self.read(source + half, 0);
                let to = destination.wrapping_add(half as u16);
                self.write(u32::from(to), value, clock + General::cost(copied + 1));
            }
            if down {
                source = source.wrapping_sub(2) & 0xF_FFFF;
                destination = destination.wrapping_sub(2);
            } else {
                source = (source + 2) & 0xF_FFFF;
                destination = destination.wrapping_add(2);
            }
            length -= 2;
            copied += 1;
        }
        self.wait += General::cost(copied);
        let source = source.to_le_bytes();
        self.ports[0x40..0x43].copy_from_slice(&source[..3]);
        self.ports[0x44..0x46].copy_from_slice(&destination.to_le_bytes());
        self.ports[0x46..0x48].copy_from_slice(&length.to_le_bytes());
        self.ports[0x48] &= 0x7F;
    }
}

impl Bus for Board {
    fn read(&mut self, address: u32, _clock: u32) -> u8 {
        match self.region(address) {
            Region::InternalRam => self.ram[(address & 0xFFFF) as usize],
            Region::InternalOpen => OPEN_MEMORY_VALUE,
            Region::Save => {
                self.wait += u32::from(!self.model.is_colour() || self.system2.save_wait());
                self.banks
                    .ram_offset(self.save.len(), address)
                    .map_or(OPEN_MEMORY_VALUE, |offset| self.save[offset])
            }
            Region::Rom0 | Region::Rom1 | Region::RomLinear => {
                self.wait += u32::from(self.system.rom_wait());
                self.banks
                    .rom_offset(self.rom.len(), address)
                    .map_or(OPEN_MEMORY_VALUE, |offset| self.rom[offset])
            }
            Region::BootRom => {
                let offset = (address & map::ADDRESS_MASK) - self.model.boot_rom_base();
                self.boot_rom
                    .as_deref()
                    .and_then(|image| image.get(offset as usize).copied())
                    .unwrap_or(OPEN_MEMORY_VALUE)
            }
        }
    }

    fn write(&mut self, address: u32, value: u8, clock: u32) {
        match self.region(address) {
            Region::InternalRam => {
                // The palette RAM, and the sprite table while it is copied.
                if address & 0xFFFF >= u32::from(PALETTE_RAM)
                    || u32::from(self.line) == timing::VBLANK_LINE
                {
                    self.catch_up(self.step_clock + clock);
                }
                if (address & 0xFFFF) >> 6 == u32::from(self.sound.registers().wave_base) {
                    self.run_sound(clock);
                }
                self.ram[(address & 0xFFFF) as usize] = value;
            }
            Region::Save => {
                self.wait += u32::from(!self.model.is_colour() || self.system2.save_wait());
                if let Some(offset) = self.banks.ram_offset(self.save.len(), address) {
                    self.save[offset] = value;
                }
            }
            // ROM, the boot ROM and the holes ignore writes. Flash
            // programming through the save window is plan ticket CART5.
            Region::InternalOpen
            | Region::Rom0
            | Region::Rom1
            | Region::RomLinear
            | Region::BootRom => {}
        }
    }

    fn port_in(&mut self, number: u16, clock: u32) -> u8 {
        let index = number as u8;
        match map::port_owner(number) {
            PortOwner::Soc => self.soc_read(index, clock),
            PortOwner::InternalEeprom => self.eeprom_read(index),
            PortOwner::Cartridge => match index {
                port::CART_BANK_LINEAR | port::CART_BANK_LINEAR_MIRROR => self.banks.linear,
                port::CART_BANK_RAM | port::CART_BANK_RAM_WIDE => self.banks.ram as u8,
                port::CART_BANK_ROM0 | port::CART_BANK_ROM0_WIDE => self.banks.rom0 as u8,
                port::CART_BANK_ROM1 | port::CART_BANK_ROM1_WIDE => self.banks.rom1 as u8,
                0xD1 => (self.banks.ram >> 8) as u8,
                0xD3 => (self.banks.rom0 >> 8) as u8,
                0xD5 => (self.banks.rom1 >> 8) as u8,
                // EEPROM, clock, output pins, flash and KARNAK ports are not
                // connected yet (plan tickets CART2 to CART6).
                _ => self.open_port(),
            },
            PortOwner::Open => self.open_port(),
        }
    }

    fn port_out(&mut self, number: u16, value: u8, clock: u32) {
        let index = number as u8;
        match map::port_owner(number) {
            PortOwner::Soc => self.soc_write(index, value, clock),
            PortOwner::Cartridge => match index {
                0xC0..=0xC3 | 0xCF => self.banks.write_low(index, value),
                // The 16-bit registers of the 2003: low bytes alias 0xC1-0xC3.
                0xD0 => self.banks.write_low(0xC1, value),
                0xD2 => self.banks.write_low(0xC2, value),
                0xD4 => self.banks.write_low(0xC3, value),
                0xD1 | 0xD3 | 0xD5 => self.banks.write_high(index, value),
                _ => {}
            },
            PortOwner::InternalEeprom => self.eeprom_write(index, value),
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
