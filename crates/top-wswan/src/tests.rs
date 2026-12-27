// SPDX-License-Identifier: MPL-2.0
//! Unit tests. Expected values are those of the documentation cited in the
//! crate header; the numbers in brackets are its references.

// EEPROM command words are grouped as start bit, opcode and address.
#![allow(clippy::unusual_byte_groupings)]

extern crate std;

use std::{boxed::Box, string::String, vec, vec::Vec};

use top_state::{MemBlock, MemId};

use crate::{
    Model,
    cart::{Banks, Footer, Mapper, RtcCommand, SaveType, checksum, karnak_timer_period},
    dma::{General, Sound, SoundControl, SoundTarget},
    eeprom::{self, Command, Part, decode},
    flash::{self, Flash},
    irq::{Controller, Kind, Source},
    karnak::{INITIAL_ACCUMULATOR, Karnak, MAX_TIMER_COUNTER},
    keys::{self, Button, Held, PCV2_PIN_STRAP_BIT, Pcv2Button, Pcv2Held},
    map::{PortOwner, Region, port_owner, region, soc_port_exists},
    rtc::{Interface, new_clock},
    serial::{Baud, Control as SerialControl, Port as SerialPort, Status},
    sound::{
        HyperVoiceControl, NOISE_SEQUENCE_LENGTHS, OutputControl, Unit, noise_step, speaker_sample,
        sweep_step, wave_address, wave_period, wave_sample,
    },
    system::{NmiControl, SystemControl, SystemControl2, SystemControl3, SystemTest},
    timer::Timer,
    video::{
        LINE_DOTS, Registers, ScreenCell, SpriteEntry, VideoMode, cell_address,
        colour_palette_address, compose_layers, decode_tile, dot_colour, grey, is_transparent,
        line::RAM_BYTES,
        mono_palette_entry, mono_palette_write_mask, packed4_row, planar2_row, planar4_row,
        select_line, shade,
        tile::{TileFormat, flip_row},
    },
};

const MODELS: [Model; 3] = [Model::Aswan, Model::Sphinx, Model::Sphinx2];

// --- Memory and ports ----------------------------------------------------

/// First and last address of every region of the memory map \[3].
#[test]
fn memory_map_boundaries() {
    for model in MODELS {
        for colour_mode in [false, true] {
            let at = |address| region(model, colour_mode, true, address);
            assert_eq!(at(0x0_0000), Region::InternalRam);
            assert_eq!(at(0x0_3FFF), Region::InternalRam);
            let upper = if model.is_colour() && colour_mode {
                Region::InternalRam
            } else {
                Region::InternalOpen
            };
            assert_eq!(at(0x0_4000), upper);
            assert_eq!(at(0x0_FFFF), upper);
            for (first, last, expected) in [
                (0x1_0000, 0x1_FFFF, Region::Save),
                (0x2_0000, 0x2_FFFF, Region::Rom0),
                (0x3_0000, 0x3_FFFF, Region::Rom1),
                (0x4_0000, 0xF_FFFF, Region::RomLinear),
            ] {
                assert_eq!(at(first), expected);
                assert_eq!(at(last), expected);
            }
            // Only 20 address bits exist.
            assert_eq!(at(0x10_0000), Region::InternalRam);
        }
    }
}

/// The boot ROM covers the last 4 KiB on ASWAN and the last 8 KiB on the
/// colour chips until it is locked out \[8].
#[test]
fn boot_rom_overlay() {
    for (model, base) in [
        (Model::Aswan, 0xF_F000),
        (Model::Sphinx, 0xF_E000),
        (Model::Sphinx2, 0xF_E000),
    ] {
        assert_eq!(region(model, false, false, base - 1), Region::RomLinear);
        assert_eq!(region(model, false, false, base), Region::BootRom);
        assert_eq!(region(model, false, false, 0xF_FFFF), Region::BootRom);
        assert_eq!(region(model, false, true, base), Region::RomLinear);
    }
}

/// Port ownership \[4].
#[test]
fn port_owners() {
    assert_eq!(port_owner(0x0000), PortOwner::Soc);
    assert_eq!(port_owner(0x00B7), PortOwner::Soc);
    assert_eq!(port_owner(0x00B8), PortOwner::InternalEeprom);
    assert_eq!(port_owner(0x00BF), PortOwner::InternalEeprom);
    assert_eq!(port_owner(0x00C0), PortOwner::Cartridge);
    assert_eq!(port_owner(0x00FF), PortOwner::Cartridge);
    assert_eq!(port_owner(0x0100), PortOwner::Open);
    // Bit 8 set never selects the chip; the bits above it are ignored.
    assert_eq!(port_owner(0x01B7), PortOwner::Open);
    assert_eq!(port_owner(0x0200), PortOwner::Soc);
}

/// Every 4 KiB page of the address space for each model, mode and state of
/// the boot ROM lock, against the map written out as page numbers.
#[test]
fn every_page() {
    for model in MODELS {
        for colour_mode in [false, true] {
            for locked in [false, true] {
                let boot_pages = if model.is_colour() { 2 } else { 1 };
                for page in 0..0x100u32 {
                    let expected = match page {
                        _ if !locked && page >= 0x100 - boot_pages => Region::BootRom,
                        0x00..=0x03 => Region::InternalRam,
                        0x04..=0x0F if model.is_colour() && colour_mode => Region::InternalRam,
                        0x04..=0x0F => Region::InternalOpen,
                        0x10..=0x1F => Region::Save,
                        0x20..=0x2F => Region::Rom0,
                        0x30..=0x3F => Region::Rom1,
                        _ => Region::RomLinear,
                    };
                    for offset in [0, 0xFFF] {
                        let address = page << 12 | offset;
                        assert_eq!(region(model, colour_mode, locked, address), expected);
                    }
                }
            }
        }
    }
}

/// All 65536 port numbers have the owner of the page's rule, and the system
/// chip ports of each model are these.
#[test]
fn every_port() {
    for number in 0..=0xFFFFu16 {
        let low = number & 0xFF;
        let expected = if number & 0x100 != 0 {
            PortOwner::Open
        } else if low < 0xB8 {
            PortOwner::Soc
        } else if number > 0xFF {
            PortOwner::Open
        } else if low < 0xC0 {
            PortOwner::InternalEeprom
        } else {
            PortOwner::Cartridge
        };
        assert_eq!(port_owner(number), expected, "{number:#06x}");
    }
    let common = |index: u8| {
        matches!(index, 0x00..=0x17 | 0x1A..=0x3F | 0x80..=0x9B | 0xA0)
            || matches!(index, 0xA2..=0xAB | 0xB0..=0xB7)
    };
    let colour =
        |index: u8| matches!(index, 0x40..=0x53 | 0x60 | 0x62 | 0x64..=0x67 | 0x69..=0x6B | 0x9E);
    for index in 0..=0xFFu8 {
        let mono = common(index);
        assert_eq!(soc_port_exists(Model::Aswan, index), mono, "{index:#04x}");
        let sphinx = mono || colour(index);
        assert_eq!(
            soc_port_exists(Model::Sphinx, index),
            sphinx,
            "{index:#04x}"
        );
        let sphinx2 = sphinx || matches!(index, 0x70..=0x77);
        assert_eq!(
            soc_port_exists(Model::Sphinx2, index),
            sphinx2,
            "{index:#04x}"
        );
    }
}

/// What each chip has.
#[test]
fn model_capabilities() {
    for model in MODELS {
        let colour = model != Model::Aswan;
        assert_eq!(model.is_colour(), colour);
        assert_eq!(model.has_dma(), colour);
        assert_eq!(model.has_hyper_voice(), colour);
        let sizes = (
            model.ram_bytes(),
            model.internal_eeprom_bytes(),
            model.boot_rom_bytes(),
        );
        let expected = if colour {
            (0x1_0000, 2048, 0x2000)
        } else {
            (0x4000, 128, 0x1000)
        };
        assert_eq!(sizes, expected);
        assert_eq!(model.boot_rom_base() + model.boot_rom_bytes(), 0x10_0000);
        assert_eq!(model.open_bus_port_value(false), 0x90);
        let in_colour = if colour { 0x00 } else { 0x90 };
        assert_eq!(model.open_bus_port_value(true), in_colour);
    }
}

/// Each bit of the system registers alone.
#[test]
fn system_register_bits() {
    for bit in 0..8 {
        let value = 1u8 << bit;
        let one = SystemControl(value);
        let seen = [
            one.boot_locked(),
            one.colour_model(),
            one.rom_bus_16(),
            one.rom_wait(),
            one.cartridge_ok(),
        ];
        assert_eq!(seen, [0, 1, 2, 3, 7].map(|n| n == bit));
        let two = SystemControl2(value);
        let seen = [
            two.cartridge_clock_fast(),
            two.save_wait(),
            two.cartridge_io_wait(),
            two.colour(),
        ];
        assert_eq!(seen, [0, 1, 3, 7].map(|n| n == bit));
        assert_eq!(SystemControl2::written(value).0 == 0, bit == 4);
        let test = SystemTest::written(value);
        let seen = [
            test.hblank_timer_test(),
            test.vblank_timer_test(),
            test.serial_test(),
        ];
        assert_eq!(seen, [0, 1, 3].map(|n| n == bit));
        assert_eq!(NmiControl::written(value).low_battery(), bit == 4);
        for model in MODELS {
            let three = SystemControl3::written(model, value);
            assert_eq!(three.power_off(), bit == 0);
            assert_eq!(three.crystal(), model == Model::Sphinx2);
        }
    }
}

/// Port `0xA0`: the lock-out bit can only be set, and the two status bits
/// (colour model, cartridge check) do not change with a write.
#[test]
fn system_control_write() {
    let start = SystemControl(0x86);
    let locked = start.written(0x05);
    assert_eq!(locked.0, 0x87);
    assert_eq!(locked.written(0x00).0, 0x83);
    assert!(locked.written(0x00).boot_locked());
    assert!(SystemControl(0x04).written(0x0E).rom_wait());
    // A mono chip does not become a colour one.
    assert!(!SystemControl(0x04).written(0xFF).colour_model());
    assert!(!SystemControl(0x04).written(0xFF).cartridge_ok());
}

/// Port `0x60`: 4-bit tiles need the colour bit, packed tiles need both.
#[test]
fn video_mode_selection() {
    let mode = |value| VideoMode::from_control(SystemControl2(value));
    assert_eq!(mode(0x00), VideoMode::Mono);
    assert_eq!(mode(0x60), VideoMode::Mono);
    assert_eq!(mode(0x80), VideoMode::Colour2);
    assert_eq!(mode(0xA0), VideoMode::Colour2);
    assert_eq!(mode(0xC0), VideoMode::Colour4Planar);
    assert_eq!(mode(0xE0), VideoMode::Colour4Packed);
}

// --- Interrupts and timers -----------------------------------------------

/// A disabled source does not latch, a latched one survives being disabled,
/// and the vector is the base plus the highest pending source \[5]\[17].
#[test]
fn interrupt_latch_and_vector() {
    let mut irq = Controller::default();
    irq.write_base(0x47);
    irq.raise(Source::Vblank);
    assert_eq!(irq.pending_vector(), None);
    irq.write_enable(0xFF);
    assert_eq!(irq.pending(), 0);
    irq.raise(Source::Key);
    irq.raise(Source::Vblank);
    assert_eq!(irq.pending(), 0x42);
    assert_eq!(irq.pending_vector(), Some(0x46));
    irq.write_enable(0x00);
    assert_eq!(irq.pending(), 0x42);
    irq.acknowledge(0x40);
    assert_eq!(irq.pending_vector(), Some(0x41));
    irq.acknowledge(0x02);
    assert_eq!(irq.pending_vector(), None);
    assert_eq!(irq.read_vector(), 0x40);
}

/// Every source is one bit of the ports and one step of the vector.
#[test]
fn interrupt_source_numbers() {
    let sources = [
        Source::SerialSend,
        Source::Key,
        Source::Cartridge,
        Source::SerialReceive,
        Source::LineMatch,
        Source::VblankTimer,
        Source::Vblank,
        Source::HblankTimer,
    ];
    for (number, source) in (0u8..).zip(sources) {
        let mut irq = Controller::default();
        irq.write_base(0x80);
        irq.write_enable(source.mask());
        irq.raise(source);
        assert_eq!(irq.pending(), 1 << number);
        assert_eq!(irq.pending_vector(), Some(0x80 + number));
    }
}

/// The highest pending source gives the vector, for every set of pending
/// sources, and acknowledging one bit leaves the others.
#[test]
fn interrupt_priority() {
    let edges = [
        Source::Key,
        Source::LineMatch,
        Source::VblankTimer,
        Source::Vblank,
        Source::HblankTimer,
    ];
    let levels = [Source::SerialSend, Source::Cartridge, Source::SerialReceive];
    for set in 1..=0xFFu8 {
        let mut irq = Controller::default();
        irq.write_base(0xF8);
        irq.write_enable(0xFF);
        for source in edges {
            assert_eq!(source.kind(), Kind::Edge);
            if set & source.mask() != 0 {
                irq.raise(source);
            }
        }
        for source in levels {
            assert_eq!(source.kind(), Kind::Level);
            irq.set_level(source, set & source.mask() != 0);
            irq.set_level(source, false);
        }
        let mut left = set;
        while left != 0 {
            let highest = (0..8u8).rev().find(|bit| left >> bit & 1 != 0).unwrap();
            assert_eq!(irq.pending(), left);
            assert_eq!(irq.pending_vector(), Some(0xF8 + highest));
            irq.acknowledge(1 << highest);
            left &= !(1 << highest);
        }
        assert_eq!(irq.pending_vector(), None);
    }
}

/// A level source latches again after an acknowledge while its line holds,
/// and when it is enabled with the line already up \[5].
#[test]
fn level_interrupts() {
    let mut irq = Controller::default();
    irq.set_level(Source::Cartridge, true);
    assert_eq!(irq.pending(), 0);
    irq.write_enable(0x04);
    assert_eq!(irq.pending(), 0x04);
    irq.acknowledge(0x04);
    assert_eq!(irq.pending(), 0x04);
    irq.set_level(Source::Cartridge, false);
    assert_eq!(irq.pending(), 0x04);
    irq.acknowledge(0x04);
    assert_eq!(irq.pending(), 0);
}

fn timer(reload: u16) -> Timer {
    let mut timer = Timer::default();
    timer.write_reload(false, reload as u8);
    timer.write_reload(true, (reload >> 8) as u8);
    timer
}

/// Reload, one-shot and repeat \[6].
#[test]
fn timer_expiry() {
    let mut once = timer(3);
    assert_eq!(once.counter(), 3);
    let ticks: Vec<bool> = (0..5).map(|_| once.tick(true, false)).collect();
    assert_eq!(ticks, [false, false, true, false, false]);
    assert_eq!(once.counter(), 0);
    let mut repeat = timer(2);
    let mut seen = Vec::new();
    for _ in 0..6 {
        let expired = repeat.tick(true, true);
        seen.push((expired, repeat.counter()));
    }
    assert_eq!(
        seen,
        [
            (false, 1),
            (true, 2),
            (false, 1),
            (true, 2),
            (false, 1),
            (true, 2)
        ]
    );
    // A reload value of zero never fires.
    let mut zero = timer(0);
    assert!((0..4).all(|_| !zero.tick(true, true)));
    // A reload write restarts the count at once.
    let mut restarted = timer(0x0102);
    restarted.tick(true, false);
    restarted.write_reload(false, 0x05);
    assert_eq!(restarted.counter(), 0x0105);
}

/// A reload changed while the counter runs takes effect at once, and is the
/// value of the next repeat. The one-shot stays at zero until it is written.
#[test]
fn timer_reload_while_counting() {
    let mut running = timer(5);
    running.tick(true, true);
    running.write_reload(false, 2);
    assert_eq!((running.reload(), running.counter()), (2, 2));
    assert!(!running.tick(true, true));
    assert!(running.tick(true, true));
    assert_eq!(running.counter(), 2);
    // A reload of zero while counting stops it.
    running.write_reload(false, 0);
    assert!((0..4).all(|_| !running.tick(true, true)));
    let mut once = timer(1);
    assert!(once.tick(true, false));
    assert!((0..4).all(|_| !once.tick(true, false)));
    once.write_reload(false, 1);
    assert!(once.tick(true, false));
    // A repeat of one fires on every tick.
    let mut every = timer(1);
    assert!((0..4).all(|_| every.tick(true, true)));
    // The full range is counted.
    let mut long = timer(0xFFFF);
    assert_eq!(
        (1..=0xFFFFu32).find(|_| long.tick(true, false)),
        Some(0xFFFF)
    );
}

/// A stopped timer compares on every tick, regardless of repeat \[20]\[21].
#[test]
fn stopped_timer() {
    for repeat in [false, true] {
        let mut stopped = timer(2);
        assert!(!stopped.tick(false, repeat));
        assert_eq!(stopped.counter(), 2);
        assert!(!stopped.tick(true, repeat));
        for _ in 0..3 {
            assert!(stopped.tick(false, repeat));
            assert_eq!(stopped.counter(), 1);
            assert!(stopped.stalled());
        }
        assert!(stopped.tick(true, repeat));
        assert_eq!(stopped.counter(), if repeat { 2 } else { 0 });
        assert!(!stopped.stalled());
        assert!(!stopped.tick(false, repeat));
    }
}

// --- Keys and serial -----------------------------------------------------

/// Selected groups are combined and the select bits read back \[16].
#[test]
fn key_matrix() {
    let mut held = Held::default();
    held.set(Button::Y1, true);
    held.set(Button::X4, true);
    held.set(Button::A, true);
    assert_eq!(keys::read(0x00, held), 0x00);
    assert_eq!(keys::read(0x10, held), 0x11);
    assert_eq!(keys::read(0x20, held), 0x28);
    assert_eq!(keys::read(0x40, held), 0x44);
    assert_eq!(keys::read(0x70, held), 0x7D);
    held.set(Button::X4, false);
    assert_eq!(keys::read(0x20, held), 0x20);
}

#[test]
fn serial_port() {
    let control = SerialControl(0xE0);
    assert!(control.enable() && control.clear_overrun());
    assert_eq!(control.baud(), Baud::B38400);
    assert_eq!(SerialControl(0x80).baud(), Baud::B9600);
    // Ten bits per byte: 3 072 000 / 9 600 * 10 and 3 072 000 / 38 400 * 10.
    assert_eq!(Baud::B9600.byte_clocks(), 3200);
    assert_eq!(Baud::B38400.byte_clocks(), 800);
    assert_eq!(Status::new(control, true, false, true).0, 0xC5);
    assert_eq!(Status::new(SerialControl(0x80), false, true, false).0, 0x82);
}

/// The send buffer is full for ten bits, at each speed.
#[test]
fn serial_send() {
    for (control, test_speed, clocks) in
        [(0x80, false, 3200), (0xC0, false, 800), (0x80, true, 160)]
    {
        let mut port = SerialPort::default();
        assert!(!port.send_line());
        assert_eq!(port.status().0, 0);
        port.write_control(control);
        assert!(port.send_line());
        assert_eq!(port.status().0, control | 4);
        port.write_data(0x5A, test_speed);
        assert_eq!(port.status().0, control);
        assert_eq!(port.advance(clocks - 1), None);
        assert!(!port.send_line());
        assert_eq!(port.advance(1), Some(0x5A));
        assert!(port.send_line());
        assert_eq!(port.advance(1), None);
    }
}

/// A byte that finds the receive buffer full is lost.
#[test]
fn serial_receive() {
    let mut port = SerialPort::default();
    port.receive(1);
    port.write_control(0x80);
    assert!(!port.receive_line());
    port.receive(2);
    assert!(port.receive_line());
    assert_eq!(port.status().0, 0x85);
    port.receive(3);
    assert_eq!(port.status().0, 0x87);
    assert_eq!(port.read_data(), 2);
    assert!(!port.receive_line());
    assert_eq!(port.status().0, 0x86);
    port.write_control(0xA0);
    assert_eq!(port.status().0, 0x84);
}

// --- Sound ---------------------------------------------------------------

/// Each tap gives the documented sequence length \[13]\[17], starting from the
/// reset value of the shift register.
#[test]
fn noise_sequence_lengths() {
    for (mode, expected) in (0u8..).zip(NOISE_SEQUENCE_LENGTHS) {
        // Skip any lead-in, then count until the value returns.
        let start = (0..0x8000).fold(0, |register, _| noise_step(register, mode));
        let mut register = noise_step(start, mode);
        let mut length = 1u32;
        while register != start {
            register = noise_step(register, mode);
            length += 1;
        }
        assert_eq!(length, u32::from(expected), "tap mode {mode}");
    }
}

#[test]
fn wave_channel_steps() {
    assert_eq!(wave_period(0x0000), 2048);
    assert_eq!(wave_period(0x07FF), 1);
    assert_eq!(wave_address(0x00, 3), 0x0030);
    assert_eq!(wave_address(0xFF, 1), 0x3FD0);
    let mut wave = [0; 16];
    wave[0] = 0x21;
    wave[15] = 0xF0;
    assert_eq!(wave_sample(wave, 0), 1);
    assert_eq!(wave_sample(wave, 1), 2);
    assert_eq!(wave_sample(wave, 31), 15);
    // The sweep wraps at 11 bits in both directions.
    assert_eq!(sweep_step(0x07FF, 1), 0x0000);
    assert_eq!(sweep_step(0x0000, -1), 0x07FF);
    // The speaker keeps the low eight bits of the shifted sum.
    assert_eq!(speaker_sample(0x07FF, OutputControl(0x06)), 0xFF);
    assert_eq!(speaker_sample(0x0123, OutputControl(0x00)), 0x23);
}

/// The four extensions of an 8-bit Hyper Voice sample \[14].
#[test]
fn hyper_voice_extension() {
    let extend = |control: u16, sample| HyperVoiceControl(control).extend(sample);
    assert_eq!(extend(0x0000, 0x40), 0x4000);
    assert_eq!(extend(0x0001, 0x80), 0x4000);
    assert_eq!(extend(0x0005, 0x80), -0x4000);
    assert_eq!(extend(0x0009, 0x80), -0x4000);
    assert_eq!(extend(0x0009, 0x40), 0x2000);
    assert_eq!(extend(0x000F, 0x40), 0x4000);
    assert_eq!(HyperVoiceControl(0x0070).divisor(), 12);
}

// --- DMA -----------------------------------------------------------------

#[test]
fn dma_registers() {
    assert_eq!(General::cost(0), 0);
    assert_eq!(General::cost(16), 37);
    let mut sound = Sound::default();
    for (byte, value) in (0u8..).zip([0x34, 0x12, 0xFF]) {
        sound.write_source(byte, value);
        sound.write_length(byte, value);
    }
    assert_eq!(sound.source, 0xF_1234);
    assert_eq!(sound.source_shadow, 0xF_1234);
    assert_eq!(sound.length_shadow, 0xF_1234);
    let control = SoundControl(0x9B);
    assert!(control.enable() && control.repeat() && !control.hold());
    assert_eq!(control.target(), SoundTarget::HyperVoice);
    assert_eq!(control.divisor(), 1);
}

// --- EEPROM --------------------------------------------------------------

/// Command words of the smallest and largest part \[15].
#[test]
fn eeprom_commands() {
    assert_eq!(decode(Part::C46, 0b1_10_000101), Some(Command::Read(5)));
    assert_eq!(decode(Part::C46, 0b1_01_111111), Some(Command::Write(63)));
    assert_eq!(decode(Part::C46, 0b1_11_000001), Some(Command::Erase(1)));
    assert_eq!(decode(Part::C46, 0b1_00_110000), Some(Command::WriteEnable));
    assert_eq!(
        decode(Part::C46, 0b1_00_000000),
        Some(Command::WriteDisable)
    );
    assert_eq!(decode(Part::C46, 0b1_00_010000), Some(Command::WriteAll));
    assert_eq!(decode(Part::C46, 0b1_00_100000), Some(Command::EraseAll));
    assert_eq!(
        decode(Part::C86, 0x1000 | (2 << 10) | 0x3FF),
        Some(Command::Read(0x3FF))
    );
    // Without the start bit in place nothing is decoded.
    assert_eq!(decode(Part::C46, 0b0_10_000101), None);
    assert_eq!(decode(Part::C86, 0b1_10_000101), None);
}

fn eeprom_send(port: &mut eeprom::Port, memory: &mut [u8], command: u16, control: u8) {
    port.write_command(command);
    port.write_control(control, true, Part::C46, memory);
}

/// Write enable, write, read back, and the protection that cannot be undone
/// \[15].
#[test]
fn eeprom_write_and_protect() {
    let mut memory = vec![0xFF; 128];
    let mut port = eeprom::Port::new();
    port.write_data(0x1234);
    // Without write enable nothing is stored.
    eeprom_send(&mut port, &mut memory, 0b1_01_000010, 0x20);
    assert_eq!(memory[4..6], [0xFF, 0xFF]);
    eeprom_send(&mut port, &mut memory, 0b1_00_110000, 0x40);
    eeprom_send(&mut port, &mut memory, 0b1_01_000010, 0x20);
    assert_eq!(memory[4..6], [0x34, 0x12]);
    eeprom_send(&mut port, &mut memory, 0b1_10_000010, 0x10);
    assert_eq!(port.read_data(), 0x1234);
    assert_eq!(port.status(true), 0x03);
    // Protection covers words from 0x30 up and stays on.
    port.write_control(0x80, true, Part::C46, &mut memory);
    port.write_control(0x00, true, Part::C46, &mut memory);
    assert!(port.protected());
    eeprom_send(&mut port, &mut memory, 0x140 | 0x30, 0x20);
    assert_eq!(memory[0x60..0x62], [0xFF, 0xFF]);
    eeprom_send(&mut port, &mut memory, 0x140 | 0x2F, 0x20);
    assert_eq!(memory[0x5E..0x60], [0x34, 0x12]);
    // Two operation bits at once start nothing.
    port.write_data(0x5678);
    eeprom_send(&mut port, &mut memory, 0b1_01_000010, 0x30);
    assert_eq!(memory[4..6], [0x34, 0x12]);
}

/// The default owner: a name in the console's characters, the loudest volume.
#[test]
fn eeprom_default_owner() {
    for (model, name, volume) in [
        (Model::Aswan, "WONDERSWAN", None),
        (Model::Sphinx, "WONDERSWANCOLOR", Some(3)),
        (Model::Sphinx2, "SWANCRYSTAL", Some(3)),
    ] {
        let mut memory = vec![0xFF; model.internal_eeprom_bytes() as usize];
        eeprom::default_owner(model, &mut memory);
        let found: String = memory[0x60..0x70]
            .iter()
            .take_while(|&&code| code != 0)
            .map(|&code| char::from(b'A' + code - 11))
            .collect();
        assert_eq!(found, name);
        assert_eq!(memory.get(0x83).copied(), volume);
        assert!(memory[..0x60].iter().all(|&byte| byte == 0));
    }
}

// --- Cartridge -----------------------------------------------------------

/// The footer fields \[18].
#[test]
fn footer_fields() {
    let mut rom = vec![0u8; 0x100];
    rom[0xF0..].copy_from_slice(&[
        0xEA, 0x00, 0x01, 0x00, 0x20, 0x00, 0x07, 0x01, 0x12, 0x83, 0x02, 0x10, 0x05, 0x01, 0x34,
        0x12,
    ]);
    let footer = Footer::from_rom(&rom).unwrap();
    assert!(footer.has_entry_jump() && footer.passes_boot_check());
    assert_eq!(footer.entry(), (0x2000, 0x0100));
    assert_eq!((footer.publisher(), footer.game_number()), (0x07, 0x12));
    assert_eq!(footer.version(), 3);
    assert!(footer.leaves_eeprom_unprotected());
    assert!(footer.colour() && footer.vertical() && footer.rom_bus_16());
    assert!(!footer.rom_wait());
    assert_eq!(footer.rom_bytes(), Some(0x8_0000));
    assert_eq!(footer.save_type(), SaveType::Eeprom(Part::C46));
    assert_eq!(footer.mapper(), Some(Mapper::Bandai2003));
    assert_eq!(footer.checksum(), 0x1234);
    let sum: u16 = rom[..0xFE].iter().map(|&byte| u16::from(byte)).sum();
    assert_eq!(checksum(&rom), sum);
    assert!(Footer::from_rom(&rom[..15]).is_none());
    rom[0xF5] = 0x01;
    assert!(!Footer::from_rom(&rom).unwrap().passes_boot_check());
}

/// Banks count from the end of the image, so the reset vector is in the last
/// 16 bytes for any size.
#[test]
fn rom_banking() {
    let mut banks = Banks::default();
    for len in [0x2_0000, 0x10_0000, 0x80_0000] {
        assert_eq!(banks.rom_offset(len, 0xF_FFF0), Some(len - 16));
        assert_eq!(banks.rom_offset(len, 0x2_0000), Some(len - 0x1_0000));
    }
    // An image of 3 MiB sits at the end of a 4 MiB space.
    assert_eq!(banks.rom_offset(0x30_0000, 0xF_FFFF), Some(0x2F_FFFF));
    banks.write_low(0xC2, 0x00);
    assert_eq!(banks.rom_offset(0x30_0000, 0x2_0000), None);
    assert_eq!(banks.rom_offset(0x20_0000, 0x2_1234), Some(0x1234));
    banks.write_low(0xC3, 0x05);
    assert_eq!(banks.rom_offset(0x20_0000, 0x3_0001), Some(0x5_0001));
    // The linear window: bank in bits 25..20, address bits 19..0 below it.
    banks.write_low(0xC0, 0x01);
    assert_eq!(banks.rom_offset(0x40_0000, 0x4_0000), Some(0x14_0000));
    // Two more bits through the 16-bit registers of the 2003.
    banks.write_high(0xD3, 0xFF);
    assert_eq!(banks.rom0, 0x0300);
    assert_eq!(banks.ram_offset(0x8000, 0x1_9000), Some(0x1000));
    assert_eq!(banks.ram_offset(0, 0x1_0000), None);
}

#[test]
fn clock_commands_and_karnak_timer() {
    assert_eq!(RtcCommand::from_port(0x05), None);
    assert_eq!(RtcCommand::from_port(0x15), Some(RtcCommand::ReadDateTime));
    assert_eq!(RtcCommand::ReadDateTime.payload_bytes(), 7);
    assert!(RtcCommand::ReadDateTime.is_read());
    assert_eq!(RtcCommand::from_port(0x1C), None);
    assert_eq!(karnak_timer_period(0x7F), None);
    assert_eq!(karnak_timer_period(0x80), Some(2));
    assert_eq!(karnak_timer_period(0xFF), Some(256));
}

// --- Video ---------------------------------------------------------------

#[test]
fn tile_decoding() {
    assert_eq!(planar2_row([0x81, 0xC0]), [3, 2, 0, 0, 0, 0, 0, 1]);
    assert_eq!(
        planar4_row([0x80, 0x40, 0x20, 0x90]),
        [9, 2, 4, 8, 0, 0, 0, 0]
    );
    assert_eq!(
        packed4_row([0x12, 0x34, 0x56, 0x78]),
        [1, 2, 3, 4, 5, 6, 7, 8]
    );
    assert_eq!(flip_row([1, 2, 3, 4, 5, 6, 7, 8]), [8, 7, 6, 5, 4, 3, 2, 1]);
    assert_eq!(TileFormat::Planar2.tile_address(0), 0x2000);
    assert_eq!(TileFormat::Planar2.tile_address(512), 0x4000);
    assert_eq!(TileFormat::Packed4.tile_address(1), 0x4020);
    assert_eq!(TileFormat::Planar2.row_address(1, 0, true), 0x201E);
}

#[test]
fn cells_and_palettes() {
    let cell = ScreenCell(0b1110_1010_0000_0011);
    assert_eq!(cell.tile(false), 0x003);
    assert_eq!(cell.tile(true), 0x203);
    assert_eq!(cell.palette(), 5);
    assert!(cell.horizontal_flip() && cell.vertical_flip());
    assert_eq!(cell_address(0x1800, 31, 31), 0x1FFE);
    assert_eq!(mono_palette_entry(0x7531, 2), 5);
    assert_eq!(mono_palette_write_mask(3), 0x7777);
    assert_eq!(mono_palette_write_mask(12), 0x7770);
    assert_eq!(shade([0x10, 0x32, 0x54, 0x76], 5), 5);
    assert_eq!(colour_palette_address(0, 0), 0xFE00);
    assert_eq!(colour_palette_address(15, 15), 0xFFFE);
    for palette in 0..16 {
        let opaque = palette & 4 == 0;
        assert_eq!(is_transparent(VideoMode::Colour2, palette, 0), !opaque);
        assert!(is_transparent(VideoMode::Colour4Planar, palette, 0));
        assert!(!is_transparent(VideoMode::Colour4Planar, palette, 1));
    }
}

/// At most 32 sprites per line, the first ones of the table \[12].
#[test]
fn sprite_selection() {
    let mut table = [0u8; 512];
    for entry in table.chunks_exact_mut(4) {
        entry[2] = 10;
    }
    let chosen = select_line(&table, 128, 17);
    assert_eq!(chosen.len, 32);
    assert_eq!(chosen.indexes[31], 31);
    assert_eq!(select_line(&table, 128, 18).len, 0);
    assert_eq!(select_line(&table, 5, 10).len, 5);
    assert_eq!(select_line(&table, 0, 10).len, 0);
    // Y wraps: a sprite at 252 shows its last four rows on lines 0..3.
    let entry = SpriteEntry::from_bytes([0, 0, 252, 0]);
    assert_eq!(entry.row_on(0), Some(4));
    assert_eq!(entry.row_on(4), None);
}

struct Scene {
    ram: Box<[u8; RAM_BYTES]>,
    table: [u8; 512],
    regs: Registers,
    mode: VideoMode,
}

impl Scene {
    /// Mono mode with an identity shade table. Tile 1 is solid colour 1,
    /// tile 2 solid colour 2; every palette maps colour n to shade n. Screen
    /// 1 has its map at 0x0800, screen 2 at 0x1000.
    fn new() -> Self {
        let mut ram: Box<[u8; RAM_BYTES]> = vec![0; RAM_BYTES].try_into().unwrap();
        for row in 0..8 {
            ram[0x2010 + row * 2] = 0xFF;
            ram[0x2021 + row * 2] = 0xFF;
        }
        Self {
            ram,
            table: [0; 512],
            regs: Registers {
                screen_base: 0x21,
                shade_table: [0x10, 0x32, 0x54, 0x76],
                mono_palettes: [0x3210; 16],
                back_colour: 7,
                ..Registers::default()
            },
            mode: VideoMode::Mono,
        }
    }

    fn cell(&mut self, map: u16, x: u8, y: u8, value: u16) {
        let at = usize::from(cell_address(map, x, y));
        self.ram[at..at + 2].copy_from_slice(&value.to_le_bytes());
    }

    /// Panel shades in mono mode, colour words otherwise.
    fn line(&self, line: u8) -> [u16; LINE_DOTS] {
        let mut out = [None; LINE_DOTS];
        compose_layers(
            &self.regs,
            self.mode,
            &self.ram,
            &self.table,
            line,
            &mut out,
        );
        out.map(|dot| {
            let colour = dot_colour(&self.regs, self.mode, &self.ram, dot);
            if self.mode.is_colour() {
                colour
            } else {
                assert_eq!(colour % 0x111, 0);
                15 - colour / 0x111
            }
        })
    }
}

/// Background, screen 1 and screen 2, back to front, with scroll \[7]\[12].
#[test]
fn screens_and_background() {
    let mut scene = Scene::new();
    // Everything off: the background shade.
    assert_eq!(scene.line(0), [7; LINE_DOTS]);
    // Transparent palettes (4) everywhere, one solid cell on each screen.
    for y in 0..32 {
        for x in 0..32 {
            scene.cell(0x0800, x, y, 4 << 9);
            scene.cell(0x1000, x, y, 4 << 9);
        }
    }
    scene.cell(0x0800, 0, 0, (4 << 9) | 1);
    scene.cell(0x0800, 1, 0, (4 << 9) | 1);
    scene.cell(0x1000, 1, 0, (4 << 9) | 2);
    scene.regs.control = 0x03;
    let line = scene.line(0);
    assert_eq!(line[..8], [1; 8]);
    assert_eq!(line[8..16], [2; 8]);
    assert_eq!(line[16..24], [7; 8]);
    assert_eq!(scene.line(8), [7; LINE_DOTS]);
    // Scroll moves the picture left and wraps at 256 dots.
    scene.regs.scroll = [3, 0, 0, 0];
    assert_eq!(
        scene.line(0)[..14],
        [1, 1, 1, 1, 1, 1, 1, 1, 2, 2, 2, 2, 2, 2]
    );
    assert_eq!(scene.line(0)[16], 7);
    // Colour 0 of an opaque palette hides the background.
    scene.regs.control = 0x01;
    scene.regs.scroll = [0; 4];
    scene.cell(0x0800, 2, 0, 0);
    assert_eq!(scene.line(0)[16], 0);
}

/// A sprite is behind screen 2 unless its priority bit is set, always in
/// front of screen 1, and the earlier table entry is on top \[12].
#[test]
fn sprite_layers() {
    let mut scene = Scene::new();
    for y in 0..32 {
        for x in 0..32 {
            scene.cell(0x0800, x, y, 1);
            scene.cell(0x1000, x, y, 4 << 9);
        }
    }
    scene.cell(0x1000, 1, 0, 1);
    scene.regs.control = 0x07;
    scene.regs.sprite_count = 2;
    // Entry 0: tile 2 at x = 4. Entry 1: tile 1 at x = 0, palette 8 changed.
    scene.regs.mono_palettes[9] = 0x6540;
    scene.table[..8].copy_from_slice(&[0x02, 0x00, 0, 4, 0x01, 0x02, 0, 0]);
    let line = scene.line(0);
    assert_eq!(line[..4], [4; 4]);
    assert_eq!(line[4..8], [2; 4]);
    assert_eq!(line[8..12], [1; 4]);
    // With the priority bit the sprite covers screen 2.
    scene.table[1] = 0x20;
    assert_eq!(scene.line(0)[8..12], [2; 4]);
    assert_eq!(scene.line(0)[12], 1);
}

/// The two windows: screen 2 inside or outside, sprites by their own bit
/// \[19]. The edges are inclusive.
#[test]
fn windows() {
    let mut scene = Scene::new();
    for x in 0..32 {
        scene.cell(0x1000, x, 0, 1);
    }
    scene.regs.screen2_window = [2, 0, 5, 7];
    scene.regs.control = 0x02 | 0x20;
    let inside = scene.line(0);
    assert_eq!(inside[..8], [7, 7, 1, 1, 1, 1, 7, 7]);
    scene.regs.control |= 0x10;
    let outside = scene.line(0);
    assert_eq!(outside[..8], [1, 1, 7, 7, 7, 7, 1, 1]);
    scene.regs.control = 0x04 | 0x08;
    scene.regs.sprite_window = [2, 0, 5, 7];
    scene.regs.sprite_count = 1;
    scene.table[..4].copy_from_slice(&[0x02, 0x00, 0, 0]);
    assert_eq!(scene.line(0)[..8], [7, 7, 2, 2, 2, 2, 7, 7]);
    scene.table[1] = 0x10;
    assert_eq!(scene.line(0)[..8], [2, 2, 7, 7, 7, 7, 2, 2]);
}

/// Colour modes read 12-bit words from the palette RAM \[11].
#[test]
fn colour_line() {
    let mut scene = Scene::new();
    scene.mode = VideoMode::Colour4Packed;
    scene.regs.back_colour = 0x21;
    let mut set = |palette, index, colour: u16| {
        let at = usize::from(colour_palette_address(palette, index));
        scene.ram[at..at + 2].copy_from_slice(&colour.to_le_bytes());
    };
    set(2, 1, 0xF123);
    set(3, 0xA, 0x0ABC);
    // Tile 1, row 0: dots A and 0 alternate.
    scene.ram[0x4020..0x4024].copy_from_slice(&[0xA0; 4]);
    scene.cell(0x0800, 0, 0, (3 << 9) | 1);
    scene.regs.control = 0x01;
    let line = scene.line(0);
    assert_eq!(line[..4], [0x0ABC, 0x0123, 0x0ABC, 0x0123]);
}

// --- Running sound unit --------------------------------------------------

/// Runs whole windows, without a DMA unit.
fn run_sound(unit: &mut Unit, clocks: u32, ram: &[u8; RAM_BYTES]) {
    let mut left = clocks;
    while left != 0 {
        left -= unit.run(left, ram).0;
    }
}

fn sound_unit(model: Model, writes: &[(u8, u8)]) -> Unit {
    let mut unit = Unit::new(model);
    for &(port, value) in writes {
        unit.write(port, value);
    }
    unit
}

/// Wave table at 0x0040: channel n has samples that rise from n, or all 15.
fn wave_ram(flat: bool) -> Box<[u8; RAM_BYTES]> {
    let mut ram: Box<[u8; RAM_BYTES]> = vec![0; RAM_BYTES].try_into().unwrap();
    for at in 0..64 {
        let channel = at / 16;
        let low = (channel + 2 * at) & 15;
        ram[0x40 + at] = if flat {
            0xFF
        } else {
            (low | ((low + 1) & 15) << 4) as u8
        };
    }
    ram
}

/// A channel steps through its wave once per `2048 - n` clocks, and its two
/// volumes multiply the sample.
#[test]
fn wave_channel_output() {
    let ram = wave_ram(false);
    for channel in 0..4u8 {
        let mut unit = sound_unit(
            Model::Aswan,
            &[
                (0x8F, 1),
                (0x80 + 2 * channel, 0x80), // 1920: 128 clocks per step
                (0x81 + 2 * channel, 0x07),
                (0x88 + channel, 0x31),
                (0x90, 1 << channel),
            ],
        );
        for window in 1..80u16 {
            run_sound(&mut unit, 128, &ram);
            // The first clock moves the wave to its second sample.
            let sample = (u16::from(channel) + window) & 15;
            let read =
                |unit: &Unit, port| u16::from_le_bytes([unit.read(port), unit.read(port + 1)]);
            assert_eq!(
                read(&unit, 0x98),
                3 * sample,
                "channel {channel} window {window}"
            );
            assert_eq!(read(&unit, 0x96), sample);
            assert_eq!(read(&unit, 0x9A), 4 * sample);
        }
        // Off: silent, and the wave stays where it is.
        unit.write(0x90, 0);
        run_sound(&mut unit, 1280, &ram);
        assert_eq!(unit.read(0x98), 0);
    }
}

/// The two outputs, from sums worked out by hand.
#[test]
fn sound_outputs() {
    let ram = wave_ram(true);
    let last = |model, headphones, writes: &[(u8, u8)]| {
        // Channel 1 at 15 * 15 = 225 left and 15 * 3 = 45 right.
        let mut unit = sound_unit(model, &[(0x8F, 1), (0x88, 0xF3), (0x90, 0x01)]);
        unit.headphones = headphones;
        for &(port, value) in writes {
            unit.write(port, value);
        }
        run_sound(&mut unit, 256, &ram);
        assert_eq!(unit.samples().len(), 2);
        unit.samples()[1]
    };
    for model in MODELS {
        assert_eq!(last(model, true, &[(0x91, 0x01)]), [0, 0]);
        assert_eq!(last(model, true, &[(0x91, 0x08)]), [225 * 32, 45 * 32]);
        assert_eq!(last(model, false, &[(0x91, 0x08)]), [0, 0]);
        // 270 >> 1 = 135; without the shift 270 loses its ninth bit.
        assert_eq!(last(model, false, &[(0x91, 0x03)]), [135 * 128; 2]);
        assert_eq!(last(model, false, &[(0x91, 0x01)]), [14 * 128; 2]);
    }
    // Speaker levels of the colour models.
    for (level, expected) in [(0, 0), (1, 5760), (2, 11520), (3, 17280)] {
        let sample = last(Model::Sphinx, false, &[(0x91, 0x03), (0x9E, level)]);
        assert_eq!(sample, [expected; 2]);
    }
    // Hyper Voice adds to the headphones and is clamped there.
    let voice = [
        (0x91, 0x08),
        (0x64, 0x00),
        (0x65, 0x10),
        (0x67, 0x80),
        (0x69, 0x10),
        (0x69, 0x80),
    ];
    let on = [&voice[..], &[(0x6A, 0x88)]].concat();
    assert_eq!(
        last(Model::Sphinx, true, &on),
        [7200 + 0x1000, 1440 + i16::MIN]
    );
    assert_eq!(last(Model::Sphinx, true, &voice), [7200, 1440]);
    let loud = [(0x91, 0x08), (0x69, 0x7F), (0x69, 0x7F), (0x6A, 0x88)];
    assert_eq!(last(Model::Sphinx, true, &loud), [i16::MAX; 2]);
}

/// The sound button goes down from the loudest level and starts over.
#[test]
fn sound_button() {
    for (model, segments) in [
        (Model::Aswan, &[3, 2, 0, 3][..]),
        (Model::Sphinx, &[3, 1, 2, 0, 3]),
    ] {
        let mut unit = Unit::new(model);
        for &expected in segments {
            assert_eq!(unit.volume_segments(), expected, "{model:?}");
            unit.volume_button();
        }
        assert_eq!(unit.read(0x9E), if model.is_colour() { 3 } else { 2 });
        unit.headphones = true;
        let before = unit.volume_segments();
        unit.volume_button();
        assert_eq!(unit.volume_segments(), before);
    }
}

/// Channel 2 as a sample, with its own levels, also while the channel is off.
#[test]
fn channel_2_voice() {
    let ram = wave_ram(true);
    for (levels, left, right) in [
        (0x00, 0, 0),
        (0x04, 201, 0),
        (0x08, 100, 0),
        (0x03, 0, 201),
        (0x0A, 100, 100),
    ] {
        let mut unit = sound_unit(Model::Aswan, &[(0x89, 201), (0x90, 0x20), (0x94, levels)]);
        run_sound(&mut unit, 128, &ram);
        assert_eq!(
            (unit.read(0x98), unit.read(0x96)),
            (left, right),
            "{levels:#x}"
        );
    }
}

/// A period write starts a new interval. The frequency wraps at 11 bits.
#[test]
fn channel_3_sweep() {
    let ram = wave_ram(true);
    let mut unit = sound_unit(
        Model::Aswan,
        &[
            (0x84, 0xFE),
            (0x85, 0x07),
            (0x8C, 0x03),
            (0x8D, 1),
            (0x90, 0x44),
        ],
    );
    run_sound(&mut unit, 2 * 8192 - 1, &ram);
    assert_eq!(unit.registers().frequency[2], 0x7FE);
    run_sound(&mut unit, 1, &ram);
    assert_eq!(unit.registers().frequency[2], 0x001);
    run_sound(&mut unit, 2 * 8192 - 1, &ram);
    assert_eq!(unit.registers().frequency[2], 0x001);
    run_sound(&mut unit, 1, &ram);
    assert_eq!(unit.registers().frequency[2], 0x004);
    // Without the channel, or without the sweep bit, nothing moves.
    for control in [0x40, 0x04] {
        unit.write(0x90, control);
        run_sound(&mut unit, 10 * 8192, &ram);
        assert_eq!(unit.registers().frequency[2], 0x004);
    }
}

/// Restart both parts of the counter, even on a write with only high bits
/// changed. In test mode each processor clock is a whole sweep tick.
#[test]
fn sweep_period_write_during_countdown() {
    let ram = wave_ram(true);
    for tick in [8192, 1] {
        let mut unit = sound_unit(Model::Sphinx2, &[(0x8C, 1), (0x8D, 2), (0x90, 0x44)]);
        if tick == 1 {
            unit.write(0x95, 2);
        }
        run_sound(&mut unit, 3 * tick - 1, &ram);
        unit.write(0x8D, 0xE2);
        assert_eq!(unit.read(0x8D), 2);
        run_sound(&mut unit, 3 * tick - 1, &ram);
        assert_eq!(unit.read(0x84), 0);
        run_sound(&mut unit, 1, &ram);
        assert_eq!(unit.read(0x84), 1);
        unit.write(0x8D, 0);
        run_sound(&mut unit, tick, &ram);
        assert_eq!(unit.read(0x84), 2);
    }
}

/// The noise register repeats with the measured lengths \[17], moves only
/// when it is on, and gives 0 or 15.
#[test]
fn channel_4_noise() {
    let ram = wave_ram(true);
    for (tap, length) in (0u8..).zip(NOISE_SEQUENCE_LENGTHS) {
        // One step per clock.
        let mut unit = sound_unit(
            Model::Aswan,
            &[
                (0x86, 0xFF),
                (0x87, 0x07),
                (0x8E, 0x18 | tap),
                (0x8B, 0x10),
                (0x90, 0x88),
            ],
        );
        assert_eq!(unit.read(0x8E), 0x10 | tap);
        // Past any lead-in, then one whole period.
        run_sound(&mut unit, 32_768, &ram);
        let start = unit.registers().noise;
        run_sound(&mut unit, u32::from(length), &ram);
        assert_eq!(unit.registers().noise, start, "tap {tap}");
        assert!(matches!(unit.read(0x98), 0 | 15));
        unit.write(0x8E, tap);
        let held = unit.registers().noise;
        run_sound(&mut unit, 1000, &ram);
        assert_eq!(unit.registers().noise, held);
        unit.write(0x8E, 0x08);
        assert_eq!(unit.registers().noise, 0);
    }
}

/// Hyper Voice takes a sample every `divisor` windows, and the four layouts
/// place the bytes of the DMA unit.
#[test]
fn hyper_voice_rate_and_layout() {
    let ram = wave_ram(true);
    let outputs = |unit: &Unit| {
        let regs = unit.registers();
        (regs.hyper_voice_left, regs.hyper_voice_right)
    };
    for (bits, divisor) in (0u8..).zip([1, 2, 3, 4, 5, 6, 8, 12]) {
        let mut unit = sound_unit(Model::Sphinx, &[(0x6A, 0x88 | bits << 4)]);
        run_sound(&mut unit, 128, &ram);
        unit.write(0x69, 0x12);
        run_sound(&mut unit, 128 * (divisor - 1), &ram);
        assert_eq!(outputs(&unit), (0, 0), "divisor {divisor}");
        run_sound(&mut unit, 128, &ram);
        assert_eq!(outputs(&unit), (0x1200, 0), "divisor {divisor}");
    }
    for (layout, expected) in [
        (0x00, (0x1100, 0x2200)),
        (0x20, (0x2200, 0)),
        (0x40, (0, 0x2200)),
        (0x60, (0x2200, 0x2200)),
    ] {
        let mut unit = sound_unit(Model::Sphinx, &[(0x6A, 0x88), (0x6B, 0x10 | layout)]);
        unit.dma_write(SoundTarget::HyperVoice, 0x11);
        unit.dma_write(SoundTarget::HyperVoice, 0x22);
        run_sound(&mut unit, 128, &ram);
        assert_eq!(outputs(&unit), expected, "layout {layout:#x}");
        assert_eq!(unit.read(0x6B), layout);
    }
}

/// Clock by clock and in blocks of any size the unit ends in the same state.
#[test]
fn sound_blocks_are_exact() {
    let ram = wave_ram(false);
    for test in [0x00, 0x02] {
        let unit = sound_unit(
            Model::Sphinx,
            &[
                (0x8F, 1),
                (0x80, 0xF1),
                (0x81, 7),
                (0x82, 0x10),
                (0x83, 5),
                (0x84, 0xF0),
                (0x85, 7),
                (0x86, 0xFD),
                (0x87, 7),
                (0x88, 0x5A),
                (0x89, 0xC3),
                (0x8A, 0x71),
                (0x8B, 0x2F),
                (0x8C, 0xFB),
                (0x8D, 0),
                (0x8E, 0x15),
                (0x90, 0xCF),
                (0x91, 0x0B),
                (0x95, test),
                (0x6A, 0xA9),
                (0x69, 0x44),
                (0x69, 0x99),
            ],
        );
        let mut single = unit.clone();
        let mut blocks = unit;
        for size in (1..400).step_by(7) {
            run_sound(&mut blocks, size, &ram);
            for _ in 0..size {
                run_sound(&mut single, 1, &ram);
            }
            assert!(single == blocks, "after a block of {size}, test {test:#x}");
        }
    }
}

// --- Cartridge clock -----------------------------------------------------

const SECOND: u64 = 3_072_000;

/// Runs `command` from `time` on and returns the time it is over. `bytes` go
/// out, or are filled with what comes in.
fn transact(rtc: &mut Interface, command: u8, bytes: &mut [u8], time: u64) -> u64 {
    let read = RtcCommand::from_port(command).unwrap().is_read();
    if !read && let Some(&first) = bytes.first() {
        rtc.write_data(first, time);
    }
    rtc.write_command(command, time);
    let mut time = time + 64;
    assert_eq!(rtc.read_status(time - 1), command);
    for at in 0..bytes.len() {
        assert_eq!(rtc.read_status(time + 63), command, "byte {at}");
        time += 64;
        let busy = if at + 1 == bytes.len() { 0 } else { 0x10 };
        assert_eq!(rtc.read_status(time), 0x80 | busy | command & 0x0F);
        if read {
            bytes[at] = rtc.read_data(time);
        } else if let Some(&next) = bytes.get(at + 1) {
            rtc.write_data(next, time);
        }
    }
    if bytes.is_empty() {
        assert_eq!(rtc.read_status(time), 0x80 | command & 0x0F);
    }
    time
}

fn fitted() -> Interface {
    Interface::new(Some(new_clock()))
}

fn date_at(rtc: &mut Interface, time: u64) -> [u8; 7] {
    let mut bytes = [0; 7];
    transact(rtc, 0x15, &mut bytes, time);
    bytes
}

/// Power-on values, the power flag, and a board without the chip.
#[test]
fn clock_transactions() {
    let mut rtc = fitted();
    assert_eq!(date_at(&mut rtc, 0), [0, 1, 1, 0, 0, 0, 0]);
    let mut configuration = [0];
    transact(&mut rtc, 0x13, &mut configuration, 2_000);
    assert_eq!(configuration, [0x82]);
    // Datasheet Fig. 13: reading status arms voltage sampling; POWER stays
    // latched until the next mid-second sample (1/2 + 1/64 s = 1_584_000
    // clocks). See U-4384 for the WSdev contradiction.
    transact(&mut rtc, 0x13, &mut configuration, 4_000);
    assert_eq!(configuration, [0x82]);
    let latch = (33 * SECOND).div_ceil(64);
    transact(&mut rtc, 0x13, &mut configuration, latch - 65);
    assert_eq!(configuration, [0x82]);
    transact(&mut rtc, 0x13, &mut configuration, latch + 1_000);
    assert_eq!(configuration, [0x02]);
    // Only the bits that exist are kept.
    transact(&mut rtc, 0x12, &mut [0xFF], SECOND);
    transact(&mut rtc, 0x13, &mut configuration, SECOND + 2_000);
    assert_eq!(configuration, [0x6A]);
    // The program may wait as long as it likes between two bytes.
    rtc.write_command(0x17, SECOND + 10_000);
    assert_eq!(rtc.read_status(SECOND + 20_000), 0x97);
    let _ = rtc.read_data(SECOND + 20_000);
    assert_eq!(rtc.read_status(SECOND + 20_063), 0x17);
    assert_eq!(rtc.read_status(SECOND + 20_064), 0x97);
    // An invalid command ends the transaction.
    rtc.write_command(0x1C, SECOND + 20_100);
    assert_eq!(rtc.read_status(SECOND + 30_000), 0x1C);
    rtc.write_command(0x05, SECOND + 30_000);
    assert_eq!(rtc.read_status(SECOND + 40_000), 0x05);

    let mut empty = Interface::new(None);
    assert_eq!(date_at(&mut empty, 0), [0xFF; 7]);
    assert!(!empty.interrupt(1_000));
}

/// Rollovers, hour modes and values that do not exist.
#[test]
fn clock_calendar() {
    // Bytes written in the 24-hour mode, seconds that pass, bytes read.
    let cases: [([u8; 7], u64, [u8; 7]); 8] = [
        // The last second of a day in a leap February.
        (
            [0x24, 0x02, 0x28, 3, 0x23, 0x59, 0x59],
            1,
            [0x24, 0x02, 0x29, 4, 0x00, 0x00, 0x00],
        ),
        (
            [0x23, 0x02, 0x28, 6, 0x23, 0x59, 0x59],
            1,
            [0x23, 0x03, 0x01, 0, 0x00, 0x00, 0x00],
        ),
        (
            [0x99, 0x12, 0x31, 4, 0x23, 0x59, 0x58],
            2,
            [0x00, 0x01, 0x01, 5, 0x00, 0x00, 0x00],
        ),
        // Noon sets bit 7.
        (
            [0x05, 0x06, 0x07, 1, 0x11, 0x59, 0x59],
            1,
            [0x05, 0x06, 0x07, 1, 0x92, 0x00, 0x00],
        ),
        // Values out of range.
        (
            [0x1A, 0x13, 0x32, 7, 0x24, 0x60, 0x00],
            0,
            [0x00, 0x01, 0x01, 0, 0x00, 0x00, 0x00],
        ),
        // A day the month does not have.
        (
            [0x21, 0x04, 0x31, 2, 0x89, 0x00, 0x00],
            0,
            [0x21, 0x05, 0x01, 2, 0x09, 0x00, 0x00],
        ),
        // An impossible second stays for its second.
        (
            [0x21, 0x04, 0x30, 2, 0x00, 0x09, 0x7B],
            0,
            [0x21, 0x04, 0x30, 2, 0x00, 0x09, 0x7B],
        ),
        (
            [0x21, 0x04, 0x30, 2, 0x00, 0x09, 0x7B],
            1,
            [0x21, 0x04, 0x30, 2, 0x00, 0x10, 0x00],
        ),
    ];
    for (mut written, seconds, expected) in cases {
        let mut rtc = fitted();
        transact(&mut rtc, 0x12, &mut [0x40], 0);
        transact(&mut rtc, 0x14, &mut written, 1_000);
        let read = date_at(&mut rtc, 10_000 + seconds * SECOND);
        assert_eq!(read, expected, "{written:02X?} + {seconds}");
    }
    // The 12-hour mode.
    let mut rtc = fitted();
    transact(&mut rtc, 0x12, &mut [0x00], 0);
    transact(&mut rtc, 0x16, &mut [0x81, 0x05, 0x09], 1_000);
    let mut time = [0; 3];
    transact(&mut rtc, 0x17, &mut time, 2_000);
    assert_eq!(time, [0x81, 0x05, 0x09]);
    transact(&mut rtc, 0x12, &mut [0x40], 3_000);
    transact(&mut rtc, 0x17, &mut time, 4_000);
    assert_eq!(time, [0x93, 0x05, 0x09]);
    // A reset clears the configuration too.
    transact(&mut rtc, 0x10, &mut [], 5_000);
    assert_eq!(rtc.clock.unwrap().status(), 0);
    assert_eq!(date_at(&mut rtc, 6_000), [0, 1, 1, 0, 0, 0, 0]);
}

/// The interrupt modes of the clock.
#[test]
fn clock_interrupts() {
    let level = |rtc: &mut Interface, time| {
        rtc.run(time);
        rtc.interrupt(time)
    };
    // Power-on: 1 Hz, active while the divider bit is low.
    let mut rtc = fitted();
    for (time, active) in [
        (0, true),
        (SECOND / 2 - 1, true),
        (SECOND / 2, false),
        (SECOND - 1, false),
        (SECOND, true),
    ] {
        assert_eq!(level(&mut rtc, time), active, "{time}");
    }
    // 256 Hz is bit 7 of the first byte: half a period is 6000 clocks.
    transact(&mut rtc, 0x18, &mut [0x80, 0x00], SECOND);
    assert!(level(&mut rtc, SECOND + 5_999));
    assert!(!level(&mut rtc, SECOND + 6_000));
    assert!(level(&mut rtc, SECOND + 12_000));

    // Alarm at 13:01, latched until the mode is turned off. The hour needs
    // its afternoon bit in the 24-hour mode too.
    for (hour, rings) in [(0x93, true), (0x13, false)] {
        let mut rtc = fitted();
        // The power-on alarm would ring at 00:00.
        transact(&mut rtc, 0x18, &mut [hour, 0x01], 0);
        transact(&mut rtc, 0x12, &mut [0x60], 1_000);
        transact(&mut rtc, 0x16, &mut [0x13, 0x00, 0x58], 2_000);
        assert!(!level(&mut rtc, 2 * SECOND - 1));
        assert_eq!(level(&mut rtc, 2 * SECOND), rings);
        assert_eq!(level(&mut rtc, 100 * SECOND), rings);
        transact(&mut rtc, 0x12, &mut [0x40], 100 * SECOND);
        assert!(!rtc.interrupt(100 * SECOND + 200));
    }

    // Every minute; the steady mode lets go at second 30.
    for (mode, held) in [(0x48, true), (0x4A, false)] {
        let mut rtc = fitted();
        transact(&mut rtc, 0x16, &mut [0x00, 0x00, 0x59], 0);
        transact(&mut rtc, 0x12, &mut [mode], 1_000);
        assert!(!level(&mut rtc, SECOND - 1));
        assert!(level(&mut rtc, SECOND));
        assert!(level(&mut rtc, 31 * SECOND - 1));
        assert_eq!(level(&mut rtc, 31 * SECOND), held);
        assert!(level(&mut rtc, 61 * SECOND));
    }
    // Command 9 fills the alarm register.
    let mut rtc = fitted();
    let mut bytes = [0; 2];
    transact(&mut rtc, 0x19, &mut bytes, 0);
    assert_eq!(bytes, [0xFF; 2]);
    assert_eq!(rtc.clock.unwrap().int_register(), 0xFFFF);
}

// --- Cartridge flash -----------------------------------------------------

const UNLOCK: [(u32, u8); 2] = [(0xAAA, 0xAA), (0x555, 0x55)];

struct FlashBench {
    flash: Flash,
    memory: MemBlock,
    time: u64,
}

impl FlashBench {
    fn new(protected: u16) -> Self {
        let id = MemId {
            path: [0; 4],
            key: 1,
        };
        let content = vec![0x5A; flash::BYTES].into_boxed_slice();
        Self {
            flash: Flash::new(protected),
            memory: MemBlock::media_backed(id, content),
            time: 0,
        }
    }
    fn write(&mut self, writes: &[(u32, u8)]) {
        for &(offset, value) in writes {
            self.flash.write(offset, value, self.time, &mut self.memory);
        }
    }
    fn command(&mut self, writes: &[(u32, u8)]) {
        self.write(&UNLOCK);
        self.write(writes);
    }
    fn erase(&mut self, last: (u32, u8)) {
        self.command(&[(0xAAA, 0x80)]);
        self.command(&[last]);
    }
    fn read(&mut self, offset: u32) -> u8 {
        self.flash.read(offset, self.time, &mut self.memory)
    }
}

/// Programming: status of the busy bank, the other bank, protection, the
/// fast mode and the codes.
#[test]
fn flash_program() {
    let mut bench = FlashBench::new(flash::DEVELOPMENT_PROTECTION);
    // Address bits above 11 do not count in the unlock.
    bench.write(&[(0x3_0AAA, 0xAA), (0x3_0555, 0x55), (0x3_0AAA, 0xA0)]);
    bench.write(&[(0x1_2345, 0x8F)]);
    assert_eq!([bench.read(0), bench.read(0x1_2345)], [0x44, 0x04]);
    assert_eq!(bench.read(0x6_0000), 0x5A);
    bench.time += 25;
    assert_eq!(bench.read(0x1_2345), 0x0A);
    assert!(bench.flash.is_quiet());
    // The last 64 KiB are protected.
    bench.command(&[(0xAAA, 0xA0), (0x7_0000, 0x00)]);
    assert_eq!(bench.read(0x7_0000) & 0x80, 0x80);
    bench.time += 6;
    assert_eq!(bench.read(0x7_0000), 0x5A);
    // The fast mode.
    bench.command(&[(0xAAA, 0x20)]);
    for offset in [0x100, 0x101] {
        bench.write(&[(0, 0xA0), (offset, 0x00)]);
        bench.time += 25;
        assert_eq!(bench.read(offset), 0x00);
    }
    bench.write(&[(0, 0x90), (0, 0xF0), (0, 0xA0), (0x102, 0x00)]);
    bench.time += 25;
    assert_eq!(bench.read(0x102), 0x5A);
    // Codes of the bank addressed.
    bench.command(&[(0x7_0AAA, 0x90)]);
    let codes = [0x6_0000, 0x6_0002, 0x6_0004, 0x7_0004].map(|at| bench.read(at));
    assert_eq!(codes, [0x04, 0x0C, 0x00, 0x01]);
    assert_eq!(bench.read(0), 0x5A);
    bench.write(&[(0, 0xF0)]);
    assert_eq!(bench.read(0x6_0000), 0x5A);
    // A wrong second unlock byte.
    bench.write(&[(0xAAA, 0xAA), (0x554, 0x55), (0xAAA, 0xA0), (0, 0)]);
    bench.time += 25;
    assert_eq!(bench.read(0), 0x5A);
}

/// Erasing: the window for more sectors, suspend and resume, a whole chip.
#[test]
fn flash_erase() {
    let mut bench = FlashBench::new(flash::DEVELOPMENT_PROTECTION);
    bench.erase((0x6_C123, 0x30));
    assert_eq!(bench.read(0x6_C000) & 0x88, 0x00);
    bench.time += 100;
    bench.write(&[(0x6_E000, 0x30)]);
    bench.time += 153;
    assert_eq!(bench.read(0x6_C000) & 0x08, 0x00);
    bench.time += 1;
    // Bits 6 and 2 toggle in a sector being erased, bit 6 alone elsewhere.
    let first = bench.read(0x6_C000);
    assert_eq!(first & 0x88, 0x08);
    assert_eq!(first ^ bench.read(0x6_C000), 0x44);
    let first = bench.read(0x6_0000);
    assert_eq!(first ^ bench.read(0x6_0000), 0x40);
    assert_eq!(bench.read(0x0_0000), 0x5A);
    // Suspended: the other sectors can be read and programmed.
    bench.write(&[(0x6_0000, 0xB0)]);
    assert_eq!(bench.read(0x6_0000), 0x5A);
    let first = bench.read(0x6_E000);
    assert_eq!(first & 0xF8, 0xC0);
    assert_eq!(first ^ bench.read(0x6_E000), 0x04);
    bench.command(&[(0xAAA, 0xA0), (0x6_0000, 0x00)]);
    bench.time += 10 * SECOND;
    assert_eq!(bench.read(0x6_0000), 0x00);
    bench.write(&[(0x6_0000, 0x30)]);
    let both = 2 * (SECOND + 0x2000 * 25);
    bench.time += both - 1;
    assert_eq!(bench.read(0x6_C000) & 0x80, 0x00);
    bench.time += 1;
    assert_eq!(bench.read(0x6_C000), 0xFF);
    assert!(
        bench.memory.bytes()[0x6_C000..0x7_0000]
            .iter()
            .all(|&byte| byte == 0xFF)
    );
    let edges = [0x6_BFFF, 0x7_0000].map(|at| bench.memory.bytes()[at]);
    assert_eq!(edges, [0x5A; 2]);
    // Another command in the window drops the erase.
    bench.erase((0x0_0000, 0x30));
    bench.write(&[(0, 0xF0)]);
    assert_eq!(bench.read(0), 0x5A);
    // The whole chip leaves the protected sectors.
    bench.erase((0xAAA, 0x10));
    assert_eq!(bench.read(0) & 0x88, 0x08);
    bench.time += 30 * SECOND;
    assert_eq!([bench.read(0), bench.read(0x7_0000)], [0xFF, 0x5A]);
    // A protected sector alone: status for 100 us.
    bench.erase((0x7_0000, 0x30));
    bench.time += 154 + 306;
    assert_eq!(bench.read(0x7_0000) & 0x88, 0x08);
    bench.time += 1;
    assert_eq!(bench.read(0x7_0000), 0x5A);
}

#[test]
fn decode_tile_all_formats_and_grey_shade_conversion() {
    let mut ram: Box<[u8; RAM_BYTES]> = vec![0; RAM_BYTES].try_into().unwrap();
    // Tile 1 in 2bpp planar at 0x2010: row 0 has plane0 = 0xAA, plane1 = 0xCC.
    ram[0x2010] = 0xAA;
    ram[0x2011] = 0xCC;
    let planar2 = decode_tile(&ram, TileFormat::Planar2, 1);
    assert_eq!(&planar2[..8], &[3, 2, 1, 0, 3, 2, 1, 0]);
    assert!(planar2[8..].iter().all(|&p| p == 0));

    // Tile 2 in 4bpp planar at 0x4040: row 7 at 0x4040 + 7 * 4 = 0x405C.
    ram[0x405C] = 0x80;
    ram[0x405D] = 0x40;
    ram[0x405E] = 0x20;
    ram[0x405F] = 0x10;
    let planar4 = decode_tile(&ram, TileFormat::Planar4, 2);
    assert_eq!(&planar4[56..64], &[1, 2, 4, 8, 0, 0, 0, 0]);

    // Tile 3 in 4bpp packed at 0x4060: row 0 = [0x12, 0x34, 0x56, 0x78].
    ram[0x4060..0x4064].copy_from_slice(&[0x12, 0x34, 0x56, 0x78]);
    let packed4 = decode_tile(&ram, TileFormat::Packed4, 3);
    assert_eq!(&packed4[..8], &[1, 2, 3, 4, 5, 6, 7, 8]);

    // Grey shade conversion: 0 is white (0x0FFF), 15 is black (0x0000).
    assert_eq!(grey(0), 0x0FFF);
    assert_eq!(grey(15), 0x0000);
    assert_eq!(grey(5), 0x0AAA);
}

#[test]
fn pure_inspection_getters_do_not_mutate_units() {
    let mut controller = Controller::default();
    controller.write_base(0x28);
    controller.write_enable(Source::SerialReceive.mask());
    controller.set_level(Source::SerialReceive, true);
    let irq_before = controller;
    assert_eq!(controller.base(), 0x28);
    assert_eq!(controller.levels(), Source::SerialReceive.mask());
    assert_eq!(controller, irq_before);

    let mut port = SerialPort::default();
    port.write_control(0xC0);
    port.receive(0xA5);
    let serial_before = port;
    assert_eq!(port.control(), 0xC0);
    assert_eq!(port.receive_buffer(), 0xA5);
    assert!(port.status().receive_ready());
    assert_eq!(port, serial_before);

    let mut clock = Interface::new(Some(new_clock()));
    clock.write_command(0x15, 0);
    let rtc_before = clock;
    assert!(clock.busy());
    assert_eq!(clock.peek_status(), 0x15);
    assert_eq!(clock.peek_data(), 0);
    assert_eq!(clock, rtc_before);
}

#[test]
fn karnak_adpcm_nibble_order_saturation_and_reset() {
    let mut k = Karnak::POWER_ON;
    assert!(k.valid());
    assert_eq!(k.control(), 0x00);
    assert_eq!(k.input_latch(), 0x00);
    assert_eq!(k.accumulator(), INITIAL_ACCUMULATOR);
    assert_eq!(k.sample_output(), 0x80);
    assert!(!k.interrupt());

    // Writes to 0xD8 while disabled latch the byte without advancing ADPCM.
    k.write_input(0x7F);
    assert_eq!(k.input_latch(), 0x7F);
    assert_eq!(k.accumulator(), INITIAL_ACCUMULATOR);
    assert_eq!(k.sample_output(), 0x80);
    assert!(!k.low_nibble());

    // Enabling preserves reset ADPCM state; rewriting while enabled keeps state.
    k.write_control(0x83);
    assert_eq!(k.control(), 0x83);
    assert_eq!(k.sample_output(), 0x80);
    assert!(!k.interrupt());

    // Alternating high then low nibbles crossing 0x1FF -> 0x200 saturation.
    let positive_expected = [
        (0x77, 0x10A, 3, 0x85),
        (0x77, 0x11D, 6, 0x8E),
        (0x77, 0x13E, 9, 0x9F),
        (0x77, 0x17E, 12, 0xBF),
        (0x71, 0x1F3, 15, 0xF9),
        (0x71, 0x207, 14, 0xFF),
    ];
    for (step, (byte, acc, idx, out)) in positive_expected.into_iter().enumerate() {
        k.write_input(byte);
        assert_eq!(k.input_latch(), byte);
        assert_eq!(k.accumulator(), acc, "positive step {step}");
        assert_eq!(k.step_index(), idx, "positive step {step}");
        assert_eq!(k.sample_output(), out, "positive step {step}");
        assert_eq!(k.low_nibble(), step % 2 == 0, "positive step {step}");
        assert!(k.valid());
    }

    // Rewriting 0xD6 with bit 7 still set updates period without resetting ADPCM.
    k.write_control(0x95);
    assert_eq!(k.control(), 0x95);
    assert_eq!(k.accumulator(), 0x207);
    assert_eq!(k.step_index(), 14);
    assert_eq!(k.sample_output(), 0xFF);

    // Disabling resets ADPCM state but preserves input_latch readback.
    k.write_control(0x15);
    assert_eq!(k.control(), 0x15);
    assert_eq!(k.accumulator(), INITIAL_ACCUMULATOR);
    assert_eq!(k.step_index(), 0);
    assert!(!k.low_nibble());
    assert_eq!(k.sample_output(), 0x80);
    assert_eq!(k.input_latch(), 0x71);
    assert!(k.valid());

    // Negative sequence wrapping 0x000 -> 0x337 (saturated 0x00) and recovering.
    k.write_control(0x80);
    let negative_expected = [
        (0xFF, 0x0F6, 3, 0x7B),
        (0xFF, 0x0E3, 6, 0x71),
        (0xFF, 0x0C2, 9, 0x61),
        (0xFF, 0x082, 12, 0x41),
        (0xFF, 0x00D, 15, 0x06),
        (0xFF, 0x337, 15, 0x00),
        (0x70, 0x00D, 15, 0x06),
    ];
    for (step, (byte, acc, idx, out)) in negative_expected.into_iter().enumerate() {
        k.write_input(byte);
        assert_eq!(k.accumulator(), acc, "negative step {step}");
        assert_eq!(k.step_index(), idx, "negative step {step}");
        assert_eq!(k.sample_output(), out, "negative step {step}");
    }
}

#[test]
fn karnak_timer_periods_and_multitick_equivalence() {
    for period in [0u8, 1, 7, 127] {
        let reload = (u64::from(period) + 1) * 2;
        assert!(reload <= u64::from(MAX_TIMER_COUNTER));

        let mut single = Karnak::POWER_ON;
        single.write_control(0x80 | period);
        assert!(!single.interrupt());
        for tick in 1..=(reload * 3) {
            let pulsed = single.advance_cart_clocks(1);
            let expected = tick % reload == 0;
            assert_eq!(pulsed, expected, "period {period} tick {tick}");
            assert_eq!(single.interrupt(), expected, "period {period} tick {tick}");
        }

        // Multi-tick jump matches single-tick stepping across boundaries.
        for jump in [1u64, 2, 3, reload - 1, reload, reload + 1, reload * 3 + 5] {
            let mut stepped = Karnak::POWER_ON;
            let mut bulk = Karnak::POWER_ON;
            stepped.write_control(0x80 | period);
            bulk.write_control(0x80 | period);
            let mut any_pulse = false;
            for _ in 0..jump {
                any_pulse |= stepped.advance_cart_clocks(1);
            }
            let bulk_pulse = bulk.advance_cart_clocks(jump);
            assert_eq!(bulk_pulse, any_pulse, "period {period} jump {jump}");
            assert_eq!(bulk, stepped, "period {period} jump {jump}");
        }
    }

    // Disabling clears timer counter and drops interrupt immediately.
    let mut k = Karnak::POWER_ON;
    k.write_control(0x80);
    assert!(k.advance_cart_clocks(2));
    assert!(k.interrupt());
    k.write_control(0x00);
    assert!(!k.interrupt());
    assert_eq!(k.timer_counter(), 0);
    assert!(!k.advance_cart_clocks(100));
}

#[test]
fn pcv2_keypad_matrix_and_pin_strap() {
    let mut held = Pcv2Held::POWER_ON;
    assert!(held.valid());
    // Pin-strapped bit 1 always reads high even when no row is selected.
    assert_eq!(keys::read_pcv2(0x00, held), PCV2_PIN_STRAP_BIT);
    assert_eq!(keys::read_pcv2(0x70, held), 0x70 | PCV2_PIN_STRAP_BIT);

    for (button, select, bit) in [
        (Pcv2Button::Clear, 0x10, 0x01),
        (Pcv2Button::Circle, 0x10, 0x04),
        (Pcv2Button::Pass, 0x10, 0x08),
        (Pcv2Button::View, 0x20, 0x01),
        (Pcv2Button::Escape, 0x20, 0x04),
        (Pcv2Button::Right, 0x20, 0x08),
        (Pcv2Button::Left, 0x40, 0x01),
        (Pcv2Button::Down, 0x40, 0x04),
        (Pcv2Button::Up, 0x40, 0x08),
    ] {
        let mut one = Pcv2Held::POWER_ON;
        one.set(button, true);
        assert!(one.valid());
        assert_eq!(
            keys::read_pcv2(select, one),
            select | PCV2_PIN_STRAP_BIT | bit,
            "{button:?}"
        );
        // Unselected groups still return only the pin-strap bit.
        let other = 0x70 ^ select;
        assert_eq!(
            keys::read_pcv2(other, one),
            other | PCV2_PIN_STRAP_BIT,
            "{button:?}"
        );
        held.set(button, true);
    }
    assert_eq!(keys::read_pcv2(0x70, held), 0x7F);
}
