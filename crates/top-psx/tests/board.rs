// SPDX-License-Identifier: MPL-2.0
//! The board units against the documents their module headers cite.

use top_psx::clock::{self, Board, ConsoleProfile, ConsoleRegion, GpuGeneration};
use top_psx::dma::{self, Device, Dma, Plan};
use top_psx::expansion::{self, Expansion2, ParallelPort};
use top_psx::firmware::{self, FIRMWARE, FirmwareError};
use top_psx::link::{self, SerialPins};
use top_psx::memctl::{AccessTime, CommonDelay, DelaySize};
use top_psx::sio0::{self, ControllerPort};
use top_psx::sio1::{SerialPort, SerialTransceiver};
use top_psx::timers::{self, Timer, Timers, Which};
use top_psx::{Access, InterruptController, MemoryControl, RamBanks, Region, Register, Source};
use top_state::{Pod, Put};

struct Bytes(Vec<u8>);

impl Put for Bytes {
    fn put(&mut self, bytes: &[u8]) {
        self.0.extend_from_slice(bytes);
    }
}

/// Encodes a value and decodes it over `target`.
fn round_trip<T: Pod>(value: &T, target: &mut T) {
    let mut bytes = Bytes(Vec::new());
    value.put(&mut bytes);
    let mut reader = bytes.0.as_slice();
    target.get(&mut reader).expect("same layout");
    assert!(reader.is_empty());
}

// Memory map.

#[test]
fn segments_show_the_same_memory() {
    for (address, cacheable) in [
        (0x1f80_1070, true),
        (0x9f80_1070, true),
        (0xbf80_1070, false),
    ] {
        let physical = 0x1f80_1070;
        assert_eq!(
            top_psx::translate(address),
            Access::Bus {
                physical,
                cacheable
            }
        );
    }
    assert_eq!(top_psx::translate(0x2000_0000), Access::Fault);
    assert_eq!(top_psx::translate(0xfffe_0130), Access::CacheControl);
    assert_eq!(top_psx::translate(0xfffe_0000), Access::Fault);
    // The scratchpad is not in the uncached segment.
    assert_eq!(top_psx::translate(0xbf80_0000), Access::Fault);
    assert_ne!(top_psx::translate(0x9f80_0000), Access::Fault);
}

#[test]
fn physical_regions() {
    for (address, region) in [
        (0x0000_0000, Region::Ram(0)),
        (0x0020_0004, Region::Ram(4)),
        (0x007f_ffff, Region::Ram(0x001f_ffff)),
        (0x0080_0000, Region::Unmapped),
        (0x1f00_0084, Region::Expansion1(0x84)),
        (0x1f80_03ff, Region::Scratchpad(0x3ff)),
        (0x1f80_0400, Region::Unmapped),
        (0x1f80_1020, Region::MemoryControl(0x20)),
        (0x1f80_1040, Region::ControllerPort(0)),
        (0x1f80_105a, Region::SerialPort(0xa)),
        (0x1f80_1060, Region::RamSize),
        (0x1f80_1074, Region::Interrupt(4)),
        (0x1f80_10f4, Region::Dma(0x74)),
        (0x1f80_1128, Region::Timers(0x28)),
        (0x1f80_1803, Region::Cdrom(3)),
        (0x1f80_1814, Region::Gpu(4)),
        (0x1f80_1824, Region::Mdec(4)),
        (0x1f80_1daa, Region::Spu(0x1aa)),
        (0x1f80_1130, Region::IoUnused(0x130)),
        (0x1f80_2041, Region::Expansion2(0x41)),
        (0x1fa0_0000, Region::Expansion3(0)),
        (0x1fc0_0000, Region::Firmware(0)),
        (0x1fc7_ffff, Region::Firmware(0x7_ffff)),
        (0x1fc8_0000, Region::Unmapped),
    ] {
        assert_eq!(top_psx::decode(address), region, "{address:#x}");
    }
}

// Memory control.

#[test]
fn ram_banks() {
    const MIB: u32 = 1 << 20;
    // Bits 11..8 and the sizes the document lists for them.
    for (field, first, second) in [
        (0b0000, 1, 0),
        (0b0011, 4, 0),
        (0b0100, 1, 1),
        (0b0111, 4, 4),
        (0b1000, 2, 0),
        (0b1011, 8, 0),
        (0b1100, 2, 2),
        (0b1111, 8, 8),
    ] {
        let banks = RamBanks::from_ram_size(field << 8);
        let expected = RamBanks {
            first: first * MIB,
            second: second * MIB,
        };
        assert_eq!(banks, expected, "{field:#b}");
    }
    let firmware = MemoryControl::after_firmware().ram_banks();
    assert_eq!(firmware.end(), 8 * MIB);
}

#[test]
fn memory_control_bits() {
    let mut control = MemoryControl::new();
    let slow = control
        .delay_size(Register::FirmwareDelay)
        .expect("a delay");
    assert_eq!((slow.write_delay(), slow.read_delay()), (16, 16));
    assert!(control.delay_size(Register::CommonDelay).is_none());

    for offset in (0..0x24).step_by(4) {
        assert!(control.write(offset, 0xffff_ffff));
    }
    assert!(!control.write(0x24, 0));
    assert_eq!(control.read(0x00), Some(0x1fff_ffff));
    // Bits 23..21 do not exist; bit 28 cannot be set by a write.
    assert_eq!(control.read(0x10), Some(0xef1f_ffff));
    assert_eq!(control.read(0x20), Some(0x0000_ffff));
    assert_eq!(control.read(0x24), None);

    control.flag_address_error(Register::FirmwareDelay);
    control.write(0x10, 0);
    assert_eq!(control.read(0x10), Some(1 << 28));
    control.write(0x10, 1 << 28);
    assert_eq!(control.read(0x10), Some(0));
}

#[test]
fn firmware_delays() {
    let control = MemoryControl::after_firmware();
    let rom = control
        .delay_size(Register::FirmwareDelay)
        .expect("a delay");
    assert_eq!((rom.write_delay(), rom.read_delay()), (16, 4));
    assert_eq!(rom.window_bytes(), 512 * 1024);
    assert!(!rom.wide() && rom.auto_increment());
    let sound = control.delay_size(Register::SpuDelay).expect("a delay");
    assert!(sound.wide() && sound.dma_timing_selected());
    assert_eq!(sound.dma_timing(), 0);
    let common = control.common_delay();
    assert_eq!(common.0, 0x1125);
    assert_eq!((common.recovery(), common.hold()), (5, 2));
    assert_eq!((common.floating(), common.pre_strobe()), (1, 1));
    let mut copy = MemoryControl::new();
    round_trip(&control, &mut copy);
    assert_eq!(copy, control);
}

// Interrupt controller.

#[test]
fn requests_latch_on_the_edge() {
    let mut irq = InterruptController::new();
    for (bit, source) in Source::ALL.into_iter().enumerate() {
        assert_eq!(source.bit(), 1 << bit);
    }
    irq.set_line(Source::Cdrom, true);
    assert_eq!((irq.read_stat(), irq.cpu_line()), (4, false));
    irq.write_mask(0xffff_ffff);
    assert_eq!((irq.read_mask(), irq.cpu_line()), (0x7ff, true));
    // A one bit leaves the request, a zero bit clears it.
    irq.write_stat(0xffff_ffff);
    assert!(irq.cpu_line());
    irq.write_stat(!4);
    assert!(!irq.cpu_line());
    // The line is still high: no new edge.
    irq.set_line(Source::Cdrom, true);
    assert_eq!(irq.read_stat(), 0);
    irq.set_line(Source::Cdrom, false);
    irq.set_line(Source::Cdrom, true);
    assert_eq!(irq.read_stat(), 4);
    let mut copy = InterruptController::new();
    round_trip(&irq, &mut copy);
    assert_eq!(copy, irq);
}

// DMA.

const GPU: u32 = 0x20;
const OTC: u32 = 0x60;
const DPCR: u32 = 0x70;
const DICR: u32 = 0x74;

/// A controller with every channel and every interrupt enabled.
fn dma_enabled() -> Dma {
    let mut dma = Dma::new();
    assert_eq!(dma.read(DPCR), Some(0x0765_4321));
    dma.write(DPCR, 0x0fed_cba9);
    dma.write(DICR, 0x00ff_0000);
    dma
}

#[test]
fn dma_register_bits() {
    let mut dma = Dma::new();
    dma.write(GPU, 0xffff_ffff);
    dma.write(GPU + 4, 0xffff_ffff);
    dma.write(GPU + 8, 0xffff_ffff);
    dma.write(OTC + 8, 0xffff_ffff);
    assert_eq!(dma.read(GPU), Some(0x00ff_ffff));
    assert_eq!(dma.read(GPU + 4), Some(0xffff_ffff));
    assert_eq!(dma.read(GPU + 8), Some(0x7177_0703));
    // Channel 6 keeps bits 24, 28 and 30; bit 1 is always set.
    assert_eq!(dma.read(OTC + 8), Some(0x5100_0002));
    dma.write(OTC + 8, 0);
    assert_eq!(dma.read(OTC + 8), Some(2));
    // The control register has a mirror.
    dma.write(GPU + 0xc, 0x0100_0401);
    assert_eq!(dma.read(GPU + 8), Some(0x0100_0401));
    assert_eq!(dma.read(GPU + 0xc), Some(0x0100_0401));
    assert_eq!((dma.read(0x78), dma.read(0x7c)), (None, None));
}

#[test]
fn dma_plans() {
    let mut dma = dma_enabled();
    dma.write(GPU + 4, 0x0003_0010);
    let mut plan = |control: u32| {
        dma.write(GPU + 8, control);
        dma.begin(Device::Gpu)
    };
    assert_eq!(
        plan(0x0100_0201),
        Plan::Blocks {
            words_per_block: 16,
            blocks: 3
        }
    );
    assert_eq!(plan(0x0100_0401), Plan::LinkedList);
    assert_eq!(plan(0x0100_0600), Plan::Hang);
    assert_eq!(plan(0x0100_0301), Plan::Hang);
    assert_eq!(
        plan(0x1100_0000),
        Plan::Burst {
            words: 16,
            chop: None
        }
    );
    // The chopped CD-ROM transfer the document lists.
    let Plan::Burst {
        chop: Some(chop), ..
    } = plan(0x1140_0100)
    else {
        panic!("a chopped burst");
    };
    assert_eq!((chop.dma_words, chop.cpu_clocks), (1, 16));
    // Zero means 0x10000 everywhere.
    dma.write(OTC + 4, 0);
    assert_eq!(
        dma.begin(Device::OrderingTable),
        Plan::OrderingTable { words: 0x1_0000 }
    );
}

#[test]
fn dma_start_conditions() {
    let mut dma = dma_enabled();
    let mut check = |control: u32, idle: bool, asked: bool| {
        dma.write(GPU + 8, control);
        assert_eq!(dma.runnable(Device::Gpu, false), idle, "{control:#x}");
        assert_eq!(dma.runnable(Device::Gpu, true), asked, "{control:#x}");
    };
    check(0x0000_0201, false, false);
    check(0x0100_0201, false, true);
    check(0x1100_0201, true, true);
    check(0x0100_0000, false, true);
    check(0x1100_0000, true, true);
    // The pause bit holds back a forced burst only.
    check(0x3100_0000, false, true);
    check(0x3100_0201, true, true);
    dma.write(DPCR, 0);
    assert!(!dma.runnable(Device::Gpu, true));
}

#[test]
fn dma_trigger_clears_at_the_start() {
    let mut dma = dma_enabled();
    for (control, after) in [
        (0x1100_0000, 0x0100_0000),
        (0x3100_0000, 0x2100_0000),
        (0x1100_0201, 0x0100_0201),
        (0x3100_0201, 0x3100_0201),
    ] {
        dma.write(GPU + 8, control);
        dma.begin(Device::Gpu);
        assert_eq!(dma.read(GPU + 8), Some(after), "{control:#x}");
    }
    dma.complete(Device::Gpu);
    assert_eq!(dma.read(GPU + 8), Some(0x3000_0201));
}

#[test]
fn dma_address_updates() {
    let mut dma = dma_enabled();
    dma.write(GPU, 0x1003);
    dma.write(GPU + 4, 0x0002_0010);
    dma.write(GPU + 8, 0x0100_0201);
    assert_eq!(dma.finish_block(Device::Gpu), 1);
    assert_eq!(dma.read(GPU), Some(0x1040));
    assert_eq!(dma.finish_block(Device::Gpu), 0);
    assert_eq!(dma.read(GPU + 4), Some(0x10));
    // A chopped burst that counts down.
    dma.write(GPU, 0x1000);
    dma.write(GPU + 4, 0);
    dma.write(GPU + 8, 0x0103_0102);
    assert_eq!(dma.finish_window(Device::Gpu, 8), 0xfff8);
    assert_eq!(dma.read(GPU), Some(0x0fe0));
    assert_eq!(dma.read(GPU + 4), Some(0xfff8));
}

#[test]
fn dma_lists() {
    assert_eq!(dma::list_header(0x0312_3456), (0x12_3456, 3));
    assert!(dma::list_ends(0x00ff_ffff));
    assert!(!dma::list_ends(0x0080_0000));
    assert_eq!(dma::ordering_table_word(0x1000, false), 0x0ffc);
    assert_eq!(dma::ordering_table_word(0, false), 0x00ff_fffc);
    assert_eq!(dma::ordering_table_word(0x1000, true), 0x00ff_ffff);
}

#[test]
fn dma_ordering_table() {
    // Four entries that end at word 1.
    let mut memory = [0u32; 6];
    let mut dma = dma_enabled();
    let base = 0x60;
    assert_eq!(Device::OrderingTable.index(), 6);
    dma.write(base, 4 * 4);
    dma.write(base + 4, 4);
    dma.write(base + 8, 0x1100_0002);
    assert!(dma.runnable(Device::OrderingTable, false));
    let Plan::OrderingTable { words } = dma.begin(Device::OrderingTable) else {
        panic!("channel 6 clears a table");
    };
    let mut address = dma.channel(Device::OrderingTable).madr();
    for left in (0..words).rev() {
        memory[address as usize / 4] = dma::ordering_table_word(address, left == 0);
        address = address.wrapping_sub(4);
    }
    dma.complete(Device::OrderingTable);
    assert_eq!(memory, [0, dma::LIST_END, 4, 8, 12, 0]);
    assert!(!dma.channel(Device::OrderingTable).busy());
}

/// The document gives clocks per 0x100 words.
#[test]
fn dma_word_times() {
    let clocks = |device| dma::transfer_clocks(device, 0x100, dma::CD_WORD_CLOCKS_FIRMWARE);
    let expected = [0x110, 0x110, 0x110, 0x1800, 0x420, 0x1400, 0x110];
    assert_eq!(Device::ALL.map(clocks), expected);
    let usual = dma::transfer_clocks(Device::Cdrom, 0x100, dma::CD_WORD_CLOCKS_USUAL);
    assert_eq!(usual, 0x2800);
    assert!(dma::list_header_clocks(0) < dma::list_header_clocks(1));
}

#[test]
fn dma_priority() {
    let every = [true; dma::CHANNELS];
    let mut dma = dma_enabled();
    for channel in 0..7 {
        dma.write(channel * 0x10 + 8, 0x1100_0000);
    }
    // The reset order gives channel 0 field 1, the smallest.
    assert_eq!(dma.winner(every), Some(Device::MdecIn));
    // Equal fields go to the higher channel.
    dma.write(DPCR, 0x0888_8888);
    assert_eq!(dma.winner(every), Some(Device::OrderingTable));
    dma.write(DPCR, 0);
    assert_eq!(dma.winner(every), None);
}

#[test]
fn dma_interrupts() {
    let mut dma = dma_enabled();
    assert!(dma.complete(Device::Gpu));
    assert_eq!(dma.read(DICR), Some(0x84ff_0000));
    assert!(!dma.complete(Device::Spu), "the master flag is already set");
    // Disabling a channel keeps its flag and the master flag.
    dma.write(DICR, 0x0080_0000);
    assert_eq!(dma.read(DICR), Some(0x9480_0000));
    dma.write(DICR, 0x1480_0000);
    assert_eq!(dma.read(DICR), Some(0x0080_0000));
    // A flag needs its enable bit and the master enable.
    assert!(!dma.complete(Device::Gpu));
    dma.write(DICR, 0x007f_0000);
    assert!(!dma.complete(Device::Gpu));
    assert_eq!(dma.read(DICR), Some(0x007f_0000));
    // Bit 15 forces the master flag.
    assert!(dma.write(DICR, 0x0000_8000));
    assert_eq!(dma.read(DICR), Some(0x8000_8000));
    dma.write(DICR, 0);
    assert!(dma.bus_error(Device::Gpu));
    assert_eq!(dma.read(DICR), Some(0x8000_8000));
    let mut copy = Dma::new();
    round_trip(&dma, &mut copy);
    assert_eq!(copy, dma);
}

// Timers.

/// Counter values on consecutive ticks, starting at the current one.
fn sequence(timer: &mut Timer, count: usize) -> Vec<u16> {
    (0..count)
        .map(|_| {
            let value = timer.counter();
            timer.step(1);
            value
        })
        .collect()
}

#[test]
fn timer_target_sequence() {
    let mut timer = Timer::new();
    timer.write_target(1);
    timer.write_mode(Which::Timer2, 0x0008, false);
    assert_eq!(sequence(&mut timer, 7), [0, 0, 1, 0, 0, 1, 0]);
}

#[test]
fn timer_wrap_sequence() {
    let mut timer = Timer::new();
    timer.write_target(5);
    timer.write_mode(Which::Timer2, 0x0008, false);
    // Written above the target: runs to the end and wraps once.
    timer.write_counter(0xfffe);
    assert_eq!(
        sequence(&mut timer, 7),
        [0xfffe, 0xfffe, 0xffff, 0, 1, 2, 3]
    );
    // Both reached bits so far: only the overflow; reading clears it.
    assert_eq!(timer.read_mode() & 0x1800, 0x1000);
    timer.step(1);
    assert_eq!(timer.read_mode() & 0x1800, 0x0800);
    assert_eq!(timer.read_mode() & 0x1800, 0);
}

#[test]
fn timer_steps_add_up() {
    for mode in [0x0000, 0x0078, 0x00f8, 0x0070] {
        for target in [0, 1, 7, 0xfffe, 0xffff] {
            let mut whole = Timer::new();
            whole.write_target(target);
            whole.write_mode(Which::Timer0, mode, false);
            let mut parts = whole;
            let total = whole.step(0x3_0000);
            let mut sum = timers::Hits::default();
            for ticks in [1, 1, 5, 0xfffe, 0x1_0003, 0xfff8, 0] {
                let hits = parts.step(ticks);
                sum.target += hits.target;
                sum.overflow += hits.overflow;
                sum.irq_edges += hits.irq_edges;
            }
            assert_eq!((parts, sum), (whole, total), "{mode:#x} {target:#x}");
        }
    }
}

#[test]
fn timer_interrupt_distance() {
    let modes = [
        0x00, 0x08, 0x10, 0x20, 0x30, 0x18, 0x28, 0x38, 0x50, 0x58, 0x68, 0x78, 0xb8, 0xd0, 0xf8,
        0x158, 0x170,
    ];
    for mode in modes {
        for target in [0, 1, 7, 0xfffe, 0xffff] {
            for counter in [None, Some(0), Some(7), Some(8), Some(0xffff)] {
                let mut timer = Timer::new();
                timer.write_target(target);
                timer.write_mode(Which::Timer0, mode, false);
                if let Some(counter) = counter {
                    timer.write_counter(counter);
                }
                for _ in 0..4 {
                    let distance = timer.ticks_to_interrupt();
                    let quiet = distance.map_or(0x3_0000, |ticks| ticks - 1);
                    let name = format!("{mode:#x} {target:#x} {counter:?} {quiet:#x}");
                    assert_eq!(timer.step(quiet).irq_edges, 0, "{name}");
                    if distance.is_none() {
                        break;
                    }
                    // A toggled bit, and a target below an overflow that is
                    // waited for, can make it later.
                    let exact = mode & 0x80 == 0 && mode & 0x38 != 0x28;
                    assert!(timer.step(1).irq_edges == 1 || !exact, "{name}");
                }
            }
        }
    }
    let mut timer = Timer::new();
    timer.write_mode(Which::Timer0, 0x0051, true);
    assert!(timer.paused());
    assert_eq!(timer.ticks_to_interrupt(), None);
}

#[test]
fn timer_interrupt_modes() {
    let edges = |mode: u16| {
        let mut timer = Timer::new();
        timer.write_target(8);
        timer.write_mode(Which::Timer2, mode, false);
        // Ten ticks per period; four matches in forty ticks.
        (timer.step(40).irq_edges, timer.mode() & 0x400 != 0)
    };
    assert_eq!(edges(0x0008), (0, true));
    assert_eq!(edges(0x0018), (1, true));
    assert_eq!(edges(0x0058), (4, true));
    // Toggled: one edge per two matches; a single shot stays at zero.
    assert_eq!(edges(0x00d8), (2, true));
    assert_eq!(edges(0x0098), (1, false));
}

#[test]
fn timer_clock_sources() {
    use timers::ClockSource::{Dot, HBlank, System, SystemDiv8};
    let sources = |which| [0, 1, 2, 3].map(|field: u16| timers::clock_source(which, field << 8));
    assert_eq!(sources(Which::Timer0), [System, Dot, System, Dot]);
    assert_eq!(sources(Which::Timer1), [System, HBlank, System, HBlank]);
    assert_eq!(
        sources(Which::Timer2),
        [System, System, SystemDiv8, SystemDiv8]
    );
}

#[test]
fn timer_gates() {
    // Ticks counted outside, inside and again outside blanking.
    let run = |sync: u16| {
        let mut timer = Timer::new();
        timer.write_mode(Which::Timer1, 1 | (sync << 1) | 0x100, false);
        timer.step(10);
        let before = timer.counter();
        timer.blank(Which::Timer1, true);
        timer.step(10);
        let inside = timer.counter();
        timer.blank(Which::Timer1, false);
        timer.step(10);
        [before, inside, timer.counter()]
    };
    assert_eq!(run(0), [10, 10, 20]);
    assert_eq!(run(1), [10, 10, 20]);
    assert_eq!(run(2), [0, 10, 10]);
    assert_eq!(run(3), [0, 10, 20]);
    for (sync, runs) in [(0, false), (1, true), (2, true), (3, false)] {
        let mut timer = Timer::new();
        timer.write_mode(Which::Timer2, 1 | (sync << 1), false);
        timer.step(10);
        assert_eq!(timer.counter() != 0, runs, "{sync}");
    }
}

#[test]
fn timer_registers() {
    let mut timers = Timers::new();
    assert!(timers.write(0x18, 0xabcd_1234, false, false));
    assert!(timers.write(0x14, 0xffff_ffff, false, false));
    assert_eq!(timers.read(0x18), Some(0x1234));
    // Bits 12..10 are not writable; bit 10 is set by the write.
    assert_eq!(timers.read(0x14), Some(0x07ff));
    assert!(!timers.write(0x1c, 0, false, false));
    assert_eq!((timers.read(0x1c), timers.read(0x30)), (None, None));
    let mut copy = Timers::new();
    round_trip(&timers, &mut copy);
    assert_eq!(copy, timers);
}

// Controller port.

fn exchange(port: &mut ControllerPort, sent: u8, received: u8) {
    port.write_data(sent);
    assert_eq!(port.start(), Some(sent));
    port.finish(received);
}

#[test]
fn port_transfer_flags() {
    let mut port = ControllerPort::new();
    port.write_data(0x01);
    assert_eq!(port.read_status() & 5, 0);
    assert_eq!(port.start(), None, "transmission is off");
    port.write_control(sio0::control::TRANSMIT | sio0::control::SELECT);
    assert_eq!(port.selected(), Some(0));
    assert_eq!(port.start(), Some(0x01));
    assert_eq!(port.read_status() & 5, 1);
    port.write_data(0x42);
    assert_eq!(port.start(), None, "still shifting");
    port.finish(0xff);
    assert_eq!(port.read_status() & 7, 2);
    assert_eq!(port.start(), Some(0x42));
    port.finish(0x41);
    assert_eq!(port.read_status() & 7, 7);
    assert_eq!((port.read_data(), port.read_data()), (0xff, 0x41));
    assert_eq!(port.read_status() & 7, 5);
}

#[test]
fn port_enable_is_latched_by_the_write() {
    let mut port = ControllerPort::new();
    port.write_control(sio0::control::TRANSMIT);
    port.write_data(0x55);
    port.write_control(0);
    assert_eq!(port.start(), Some(0x55));
    // Not selected: the received byte is lost.
    port.finish(0x12);
    assert_eq!(port.read_status() & 2, 0);
    port.write_control(sio0::control::TRANSMIT | sio0::control::RECEIVE_ONCE);
    exchange(&mut port, 0, 0x34);
    exchange(&mut port, 0, 0x56);
    assert_eq!((port.read_data(), port.read_status() & 2), (0x34, 0));
}

#[test]
fn port_receive_queue() {
    let filled = |count: u8| {
        let mut port = ControllerPort::new();
        port.write_control(sio0::control::TRANSMIT | sio0::control::SELECT);
        for value in 1..=count {
            exchange(&mut port, 0, value);
        }
        port
    };
    // Six bytes: the last one fills the free entries.
    let mut port = filled(6);
    let bytes: Vec<u8> = (0..9).map(|_| port.read_data()).collect();
    assert_eq!(bytes, [1, 2, 3, 4, 5, 6, 6, 6, 0]);
    // The ninth byte replaces the newest.
    let mut port = filled(9);
    assert_eq!(port.read_data_word(), 0x0403_0201);
    assert_eq!(port.read_data_half(), 0x0605);
    assert_eq!(port.read_data_half(), 0x0706);
    assert_eq!((port.read_data(), port.read_data()), (7, 9));
}

#[test]
fn port_interrupts() {
    use sio0::control;
    let mut port = ControllerPort::new();
    port.write_control(control::ACKNOWLEDGE_INTERRUPT);
    port.set_acknowledge(true);
    assert_eq!(port.read_status() & 0x280, 0x280);
    // The condition still holds, so the bit comes back at once.
    port.write_control(control::ACKNOWLEDGE_INTERRUPT | control::ACKNOWLEDGE);
    assert!(port.interrupt());
    port.set_acknowledge(false);
    assert!(port.interrupt(), "sticky");
    port.write_control(control::ACKNOWLEDGE_INTERRUPT | control::ACKNOWLEDGE);
    assert!(!port.interrupt());
    // Queue level: field 1 asks at two bytes.
    port.write_control(control::TRANSMIT | control::SELECT | control::RECEIVE_INTERRUPT | 0x100);
    exchange(&mut port, 0, 1);
    assert!(!port.interrupt());
    exchange(&mut port, 0, 2);
    assert!(port.interrupt());
}

#[test]
fn port_registers_and_bit_rate() {
    let mut port = ControllerPort::new();
    port.write_mode(0xffff);
    port.write_control(0xffbf);
    assert_eq!((port.read_mode(), port.read_control()), (0x013f, 0x3f07));
    assert_eq!(port.selected(), Some(1));
    port.write_control(sio0::control::RESET);
    assert_eq!((port.read_mode(), port.read_control()), (0, 0));
    for (mode, baud, clocks) in [
        (0, 0x88, 136),
        (1, 0x89, 136),
        (2, 3, 48),
        (3, 1, 64),
        (1, 0, 1),
    ] {
        port.write_mode(mode);
        port.write_baud(baud);
        assert_eq!(port.clocks_per_bit(), clocks);
    }
    let mut copy = ControllerPort::new();
    round_trip(&port, &mut copy);
    assert_eq!(copy, port);
}

#[test]
fn port_bit_timer() {
    let timer = |port: &ControllerPort| port.read_status() >> 11;
    let mut port = ControllerPort::new();
    port.write_baud(sio0::USUAL_BAUD);
    assert_eq!(timer(&port), 0x44);
    assert!(!port.step(0x43));
    assert_eq!(timer(&port), 1);
    assert!(!port.step(1));
    assert_eq!(timer(&port), 0x44);
    // Many periods at once give the same as single clocks.
    let mut single = port;
    assert!(!port.step(1000));
    for _ in 0..1000 {
        assert!(!single.step(1));
    }
    assert_eq!(port, single);
    // The highest value fills 21 bits.
    port.write_mode(3);
    port.write_baud(0xffff);
    assert_eq!(timer(&port), 0x1f_ffe0);
}

#[test]
fn port_byte_time() {
    let mut port = ControllerPort::new();
    port.write_baud(sio0::USUAL_BAUD);
    port.write_control(sio0::control::TRANSMIT | sio0::control::SELECT);
    assert_eq!(port.wait(), None);
    port.write_data(1);
    assert_eq!(port.start(), Some(1));
    assert_eq!(port.wait(), Some(8 * 136));
    assert!(!port.step(8 * 136 - 1));
    assert!(port.step(1));
    port.finish(0x41);
    assert_eq!(port.wait(), None);
    assert_eq!(port.read_data(), 0x41);
}

// Expansion regions and firmware.

#[test]
fn parallel_port() {
    let empty = ParallelPort::default();
    assert_eq!((empty.read(0), empty.read(0x7f_ffff)), (0xff, 0xff));
    let mut rom = vec![0u8; 0x80_0000];
    rom[0] = 1;
    rom[0x7f_ffff] = 2;
    let port = ParallelPort::with_rom(&rom).expect("the largest size");
    assert_eq!((port.read(0), port.read(0x7f_ffff)), (1, 2));
    // A small ROM repeats.
    let port = ParallelPort::with_rom(&[5, 6]).expect("a power of two");
    assert_eq!((port.read(0x7f_fffe), port.read(0x7f_ffff)), (5, 6));
    assert_eq!(ParallelPort::with_rom(&[]), None);
    assert_eq!(ParallelPort::with_rom(&[0; 3]), None);
    assert_eq!(ParallelPort::with_rom(&vec![0; 0x100_0000]), None);
}

#[test]
fn boot_status_and_debug_serial_chip() {
    let mut bare = Expansion2::new(false);
    assert_eq!(bare.write(expansion::BOOT_STATUS, 7), None);
    assert_eq!(bare.boot_status(), 7);
    assert_eq!(bare.write(expansion::SERIAL_DATA, b'a'), None);
    assert_eq!(bare.read(expansion::SERIAL_STATUS), 0);
    let mut chip = Expansion2::new(true);
    assert_eq!(chip.read(expansion::SERIAL_STATUS), 0x0c);
    assert_eq!(chip.write(expansion::SERIAL_DATA, b'a'), Some(b'a'));
}

#[test]
fn firmware_images() {
    const LEN: usize = 0x8_0000;
    for (index, firmware) in FIRMWARE.iter().enumerate() {
        assert_eq!(firmware::identify(LEN, firmware.sha1), Ok(firmware));
        assert!(
            FIRMWARE[..index]
                .iter()
                .all(|other| other.sha1 != firmware.sha1)
        );
        // Every model has a profile, and the region agrees except for the
        // models of Asia, which carry the North American image.
        for &model in firmware.models {
            let region = ConsoleProfile::for_model(model).expect("a console").region;
            let asia =
                region == ConsoleRegion::Asia && firmware.region == ConsoleRegion::NorthAmerica;
            assert!(asia || region == firmware.region, "{model}");
        }
    }
    let mut unknown = FIRMWARE[0].sha1;
    unknown[19] ^= 1;
    let error = firmware::identify(LEN, unknown).unwrap_err();
    assert_eq!(error, FirmwareError::Unknown(unknown));
    let text = error.to_string();
    assert!(
        text.ends_with(" 343883a7b555646da8cee54aadd2795b6e7dd071"),
        "{text}"
    );
    let error = firmware::identify(LEN * 2, FIRMWARE[0].sha1).unwrap_err();
    assert_eq!(error, FirmwareError::Size(LEN * 2));
}

// Clocks and console models.

#[test]
fn model_numbers() {
    let of = |number| ConsoleProfile::for_model(number).expect("a console");
    assert_eq!(
        of(1000),
        ConsoleProfile::new(Board::Pu7, ConsoleRegion::Japan)
    );
    assert_eq!(
        of(5501),
        ConsoleProfile::new(Board::Pu18, ConsoleRegion::NorthAmerica)
    );
    assert_eq!(
        of(5552),
        ConsoleProfile::new(Board::Pu18, ConsoleRegion::Europe)
    );
    assert_eq!(
        of(7503),
        ConsoleProfile::new(Board::Pu22, ConsoleRegion::Asia)
    );
    assert_eq!(
        of(102),
        ConsoleProfile::new(Board::Pm41, ConsoleRegion::Europe)
    );
    // The Video CD model and a number nobody sold.
    assert_eq!(ConsoleProfile::for_model(5903), None);
    assert_eq!(ConsoleProfile::for_model(0), None);
}

#[test]
fn clock_ratios_are_in_lowest_terms() {
    fn divisor(a: u32, b: u32) -> u32 {
        if b == 0 { a } else { divisor(b, a % b) }
    }
    for ratio in [clock::VIDEO_NTSC, clock::VIDEO_PAL, clock::VIDEO_PSONE_PAL] {
        assert_eq!(divisor(ratio.num, ratio.den), 1);
        // One period of the ratio is exact.
        assert_eq!(ratio.scale(u64::from(ratio.den)), u64::from(ratio.num));
    }
    // 15 times 315/88 MHz over 33.8688 MHz, cross-multiplied.
    assert_eq!(
        15 * 315_000_000 * u64::from(clock::VIDEO_NTSC.den),
        88 * u64::from(clock::SYSTEM_CLOCK_HZ) * u64::from(clock::VIDEO_NTSC.num)
    );
}

#[test]
fn console_profiles() {
    let first = ConsoleProfile::new(Board::Pu7, ConsoleRegion::Japan);
    assert_eq!(first.gpu, GpuGeneration::Early);
    assert_eq!(first.video_ratio, clock::VIDEO_NTSC);
    assert!(first.parallel_port && first.serial_port);
    let late = ConsoleProfile::new(Board::Pu23, ConsoleRegion::Europe);
    assert_eq!(late.video_ratio, clock::VIDEO_PAL);
    assert!(!late.parallel_port && late.serial_port);
    let small = ConsoleProfile::new(Board::Pm41, ConsoleRegion::Europe);
    assert_eq!(small.video_ratio, clock::VIDEO_PSONE_PAL);
    assert!(!small.parallel_port && !small.serial_port);
}

#[test]
fn frame_rates() {
    let millihertz = |ratio: clock::Ratio, half_clocks: u32, lines: u16| {
        let video = ratio.scale(u64::from(clock::SYSTEM_CLOCK_HZ));
        video * 2000 / (u64::from(half_clocks) * u64::from(lines))
    };
    let ntsc = clock::VideoStandard::Ntsc;
    let pal = clock::VideoStandard::Pal;
    let of = |ratio, video: clock::VideoStandard| {
        millihertz(ratio, video.line_half_clocks(), video.lines_progressive())
    };
    assert_eq!(of(clock::VIDEO_NTSC, ntsc), 59_826);
    assert_eq!(of(clock::VIDEO_PAL, pal), 49_761);
}

/// First address, last address and the region at an offset.
type RegionRow = (u32, u32, fn(u32) -> Region);

#[test]
fn region_edges_in_every_segment() {
    // First and last address of each region, from the memory map tables.
    let regions: [RegionRow; 17] = [
        (0x0000_0000, 0x001f_ffff, Region::Ram),
        (0x1f00_0000, 0x1f7f_ffff, Region::Expansion1),
        (0x1f80_0000, 0x1f80_03ff, Region::Scratchpad),
        (0x1f80_1000, 0x1f80_1023, Region::MemoryControl),
        (0x1f80_1040, 0x1f80_104f, Region::ControllerPort),
        (0x1f80_1050, 0x1f80_105f, Region::SerialPort),
        (0x1f80_1060, 0x1f80_1063, |_| Region::RamSize),
        (0x1f80_1070, 0x1f80_1077, Region::Interrupt),
        (0x1f80_1080, 0x1f80_10ff, Region::Dma),
        (0x1f80_1100, 0x1f80_112f, Region::Timers),
        (0x1f80_1800, 0x1f80_1803, Region::Cdrom),
        (0x1f80_1810, 0x1f80_1817, Region::Gpu),
        (0x1f80_1820, 0x1f80_1827, Region::Mdec),
        (0x1f80_1c00, 0x1f80_1fff, Region::Spu),
        (0x1f80_2000, 0x1f80_3fff, Region::Expansion2),
        (0x1fa0_0000, 0x1fbf_ffff, Region::Expansion3),
        (0x1fc0_0000, 0x1fc7_ffff, Region::Firmware),
    ];
    for (first, last, region) in regions {
        for segment in [0, 0x8000_0000, 0xa000_0000] {
            for physical in [first, last] {
                let access = top_psx::translate(segment | physical);
                if segment == 0xa000_0000 && first == 0x1f80_0000 {
                    assert_eq!(access, Access::Fault);
                    continue;
                }
                let Access::Bus {
                    physical: reached, ..
                } = access
                else {
                    panic!("{physical:08x} is mapped");
                };
                assert_eq!(top_psx::decode(reached), region(physical - first));
            }
        }
        // The neighbours belong to something else.
        if first != 0 {
            assert_ne!(top_psx::decode(first - 1), region(0));
            assert_ne!(top_psx::decode(last + 1), region(last + 1 - first));
        }
    }
}

// Access times. The expected values are the published formula by hand.

#[test]
fn access_times_after_the_firmware() {
    let control = MemoryControl::after_firmware();
    let clocks = |region, bytes| control.access_clocks(region, bytes, false);
    // Read delay 3, floating 1: first 1 + 1 + 3 + 2, following 1 + 3 + 2.
    assert_eq!(clocks(Region::Firmware(0), 1), Some(7));
    assert_eq!(clocks(Region::Firmware(0), 2), Some(13));
    assert_eq!(clocks(Region::Firmware(0), 4), Some(25));
    // Read delay 14, recovery 5 - 1, 16-bit bus.
    assert_eq!(clocks(Region::Spu(0), 2), Some(21));
    assert_eq!(clocks(Region::Spu(0), 4), Some(41));
    // Read delay 4, pre-strobe minimum 1.
    assert_eq!(clocks(Region::Cdrom(0), 1), Some(7));
    // Write delay 3.
    assert_eq!(control.access_clocks(Region::Cdrom(0), 1, true), Some(7));
    // Write delay 15.
    assert_eq!(
        control.access_clocks(Region::Firmware(0), 1, true),
        Some(19)
    );
    assert_eq!(clocks(Region::Ram(0), 4), None);
    assert_eq!(clocks(Region::Gpu(0), 4), None);
}

#[test]
fn access_time_limits() {
    let time = |delay, common| AccessTime::new(DelaySize(delay), CommonDelay(common), false);
    // Nothing selected: only the minimum of the first cycle acts.
    assert_eq!(
        time(0, 0xffff),
        AccessTime {
            first: 6,
            following: 2
        }
    );
    // Pre-strobe 15 raises both minimums.
    assert_eq!(
        time(0x0800, 0xf000),
        AccessTime {
            first: 21,
            following: 17
        }
    );
    // From a sum of six on, the first cycle gets no extra clock.
    assert_eq!(
        time(0x0400, 0x0600),
        AccessTime {
            first: 8,
            following: 8
        }
    );
    // Recovery zero adds nothing.
    assert_eq!(time(0x0100, 0), time(0, 0));
}

#[test]
fn windows_after_the_firmware() {
    let control = MemoryControl::after_firmware();
    for (inside, outside) in [
        (Region::Expansion1(0x7_ffff), Region::Expansion1(0x8_0000)),
        (Region::Expansion2(0x7f), Region::Expansion2(0x80)),
        (Region::Expansion3(0), Region::Expansion3(1)),
    ] {
        assert!(control.in_window(inside));
        assert!(!control.in_window(outside));
    }
    assert!(control.in_window(Region::Firmware(0x7_ffff)));
    assert!(control.in_window(Region::Spu(0x3ff)));
}

// Serial port.

#[test]
fn serial_port_registers() {
    let mut port = SerialPort::new();
    port.write_mode(0xffff);
    assert_eq!(port.read_mode(), 0x00ff);
    port.write_control(0xffbf);
    assert_eq!(port.read_control(), 0x1faf);
    port.write_mode(0);
    assert_eq!(port.read_control(), 0x1f2f);
    assert_eq!(port.clocks_per_bit(), None);
    port.write_baud(3);
    for (mode, clocks) in [(1, 2), (2, 48), (3, 192)] {
        port.write_mode(mode);
        assert_eq!(port.clocks_per_bit(), Some(clocks));
    }
    port.write_baud(0);
    assert_eq!(port.clocks_per_bit(), Some(64));

    let mut copy = SerialPort::new();
    round_trip(&port, &mut copy);
    assert_eq!(copy, port);
}

#[test]
fn serial_port_with_nothing_attached() {
    let mut port = SerialPort::new();
    assert_eq!(port.read_status(), 0x0005);
    // The transmit interrupt repeats while the port is ready.
    port.write_control(0x0401);
    assert!(port.interrupt());
    port.write_control(0x0411);
    assert_eq!(port.read_status(), 0x0205);
    // A written byte waits for ever.
    port.write_data(0x12);
    port.write_data(0x34);
    assert_eq!(port.waiting(), Some(0x34));
    port.write_control(0x0411);
    assert_eq!(port.read_status(), 0);
    assert!(!port.interrupt());
    assert_eq!(port.read_data(), 0);
    port.write_control(0x0040);
    assert_eq!(port, SerialPort::new());
}

#[test]
fn serial_link_pins_and_crossing() {
    assert_eq!(SerialPins::IDLE.encode(), 0b001);
    for raw in 0..=7 {
        let decoded = SerialPins::decode(raw).unwrap();
        assert_eq!(decoded.encode(), raw);
    }
    assert_eq!(SerialPins::decode(8), None);
    assert_eq!(SerialPins::decode(u64::MAX), None);

    let crossed: Vec<_> = link::cross(&[(0, 0b101), (1, 0b010)]).collect();
    assert_eq!(crossed, [(0, 0b010), (1, 0b101)]);
    let single: Vec<_> = link::cross(&[(0, 0b111)]).collect();
    assert_eq!(single, [(1, 0b111)]);
}

#[test]
fn serial_transceiver_step_chunking_matches_single_clock() {
    let setup = || {
        let mut tx = SerialTransceiver::new();
        tx.write_mode(0x00de); // MUL16, 8-bit, even parity, 2 stop bits
        tx.write_baud(2); // 32 clocks/bit
        tx.write_control(0x0c27); // TXEN, DTR, RXEN, RTS, TX_IRQ, RX_IRQ
        tx.set_inputs(SerialPins {
            data: true,
            flow: true,
            ready: true,
        });
        tx.write_data(0x5a);
        tx
    };

    // Run bulk chunks vs 1 clock at a time through TX + RX + baud wrap.
    let mut bulk = setup();
    let mut single = setup();
    let mut bulk_events = Vec::new();
    let mut single_events = Vec::new();
    // Feed a second byte mid-frame after 100 clocks, and drive RX low to start reception.
    bulk.step_clocks(100, |off, pins| bulk_events.push((off, pins)));
    for c in 1..=100 {
        single.step_clocks(1, |_, pins| single_events.push((c, pins)));
    }
    assert_eq!(bulk, single);
    assert_eq!(bulk_events, single_events);
    assert!(bulk.is_valid());

    bulk.write_data(0xa5);
    single.write_data(0xa5);
    let rx_low = SerialPins {
        data: false,
        flow: true,
        ready: true,
    };
    bulk.set_inputs(rx_low);
    single.set_inputs(rx_low);
    bulk.step_clocks(48, |off, pins| bulk_events.push((100 + off, pins)));
    for c in 101..=148 {
        single.step_clocks(1, |_, pins| single_events.push((c, pins)));
    }
    assert_eq!(bulk, single);
    assert_eq!(bulk_events, single_events);
    assert!(bulk.is_valid());

    let rx_high = SerialPins {
        data: true,
        flow: true,
        ready: true,
    };
    bulk.set_inputs(rx_high);
    single.set_inputs(rx_high);
    bulk.step_clocks(900, |off, pins| bulk_events.push((148 + off, pins)));
    for c in 149..=1048 {
        single.step_clocks(1, |_, pins| single_events.push((c, pins)));
    }
    assert_eq!(bulk, single);
    assert_eq!(bulk_events, single_events);
    assert!(bulk.is_valid());

    let mut copy = SerialTransceiver::new();
    round_trip(&bulk, &mut copy);
    assert_eq!(copy, bulk);
    assert!(copy.is_valid());
}

#[test]
fn serial_transceiver_back_to_back_framing_overrun_and_flags() {
    // Wire helper: step two transceivers lockstep with 1-clock propagation.
    let step_pair = |a: &mut SerialTransceiver, b: &mut SerialTransceiver, clocks: u64| {
        for _ in 0..clocks {
            let a_out = a.output_pins();
            let b_out = b.output_pins();
            a.step_clocks(1, |_, _| {});
            b.step_clocks(1, |_, _| {});
            a.set_inputs(b_out);
            b.set_inputs(a_out);
        }
    };

    // Exercise 5N1, 6O1.5, 7E2, and 8N1 formats across MUL1/MUL16.
    for (mode, baud, sent, mask) in [
        (0x0041_u16, 4_u16, 0x15_u8, 0x1f_u8), // MUL1, 5N1
        (0x00b5_u16, 8_u16, 0x2b_u8, 0x3f_u8), // MUL1, 6O1.5
        (0x00da_u16, 1_u16, 0x6d_u8, 0x7f_u8), // MUL16, 7E2
        (0x004e_u16, 1_u16, 0xc3_u8, 0xff_u8), // MUL16, 8N1
    ] {
        let mut a = SerialTransceiver::new();
        let mut b = SerialTransceiver::new();
        for port in [&mut a, &mut b] {
            port.write_mode(mode);
            port.write_baud(baud);
            port.write_control(0x0027); // TXEN, DTR, RXEN, RTS
        }
        step_pair(&mut a, &mut b, 2);
        a.write_data(sent);
        step_pair(&mut a, &mut b, 400);
        assert_eq!(b.rx_count(), 1, "mode {mode:#06x}");
        assert_eq!(b.read_status() & 0x38, 0, "mode {mode:#06x}");
        assert_eq!(b.read_data() & 0xff, u32::from(sent & mask));
        assert_eq!(b.rx_count(), 0);
    }

    // 8-byte FIFO, 4-byte preview, RX IRQ threshold = 4, and 9th-byte overrun.
    let mut tx = SerialTransceiver::new();
    let mut rx = SerialTransceiver::new();
    for port in [&mut tx, &mut rx] {
        port.write_mode(0x004d); // MUL1, 8N1
        port.write_baud(4); // 4 clocks/bit
    }
    tx.write_control(0x0021); // TXEN, RTS
    rx.write_control(0x0a26); // DTR, RXEN, RTS, RX_IRQ_MODE=2 (4 bytes), RX_IRQ_EN
    step_pair(&mut tx, &mut rx, 2);
    for (idx, byte) in (0x11_u8..=0x99).step_by(0x11).enumerate() {
        tx.write_data(byte);
        step_pair(&mut tx, &mut rx, 60);
        if idx < 3 {
            assert!(!rx.interrupt(), "threshold 4 not reached at byte {idx}");
        } else {
            assert!(rx.interrupt(), "threshold 4 reached at byte {idx}");
        }
    }
    assert_eq!(rx.rx_count(), 8);
    assert_ne!(rx.read_status() & (1 << 4), 0, "overrun flag set");
    // 4-byte preview shows oldest four unread bytes while popping one.
    assert_eq!(rx.read_data(), 0x4433_2211);
    let mut rest = Vec::new();
    while rx.rx_count() > 0 {
        rest.push(rx.read_data().to_le_bytes()[0]);
    }
    assert_eq!(rest, [0x22, 0x33, 0x44, 0x55, 0x66, 0x77, 0x99]);
    // ACK clears overrun and IRQ once FIFO is below threshold.
    rx.write_control(0x0a36);
    assert_eq!(rx.read_status() & (1 << 4 | 1 << 9), 0);

    // TX invert (CTRL bit 3) drives stop bit low -> BAD_STOP + RX_INPUT_LEVEL.
    tx.write_control(0x0029); // TXEN | TX_INVERT | RTS
    tx.write_data(0x55);
    step_pair(&mut tx, &mut rx, 60);
    let status = rx.read_status();
    assert_ne!(status & (1 << 5), 0, "bad stop bit");
    assert_ne!(status & (1 << 6), 0, "rx input level inverted");

    // Disabling RXEN clears RX FIFO; RESET preserves incoming pins.
    rx.write_control(0x0022); // RXEN=0
    assert_eq!(rx.rx_count(), 0);
    let inputs_before = rx.input_pins();
    rx.write_control(0x0040); // RESET
    assert_eq!(rx.input_pins(), inputs_before);
    assert_eq!(rx.output_pins(), SerialPins::IDLE);
}

#[test]
fn serial_transceiver_layout_and_is_valid_reject_malformed_phases() {
    use top_state::Pod as _;

    // Pin SerialTransceiver wire length so checkpoint layout changes are explicit.
    assert_eq!(SerialTransceiver::WIRE_LEN, 51);

    let encode = |port: &SerialTransceiver| {
        struct Buf(Vec<u8>);
        impl top_state::Put for Buf {
            fn put(&mut self, bytes: &[u8]) {
                self.0.extend_from_slice(bytes);
            }
        }
        let mut buf = Buf(Vec::new());
        port.put(&mut buf);
        buf.0
    };

    // Valid active TX in PHASE_START (tx_phase offset = 12, tx_bits_left offset = 13).
    let mut tx = SerialTransceiver::new();
    tx.write_mode(0x004d);
    tx.write_baud(16);
    tx.write_control(0x0025);
    tx.set_inputs(SerialPins {
        data: true,
        flow: true,
        ready: false,
    });
    tx.write_data(0x55);
    assert!(tx.is_valid());
    let mut raw = encode(&tx);
    assert_eq!(raw[12], 1); // PHASE_START
    raw[13] = 0; // tx_bits_left = 0 would underflow on PHASE_START -> PHASE_DATA
    let mut decoded = SerialTransceiver::new();
    decoded.get(&mut raw.as_slice()).unwrap();
    assert!(!decoded.is_valid());

    // Valid active RX in PHASE_DATA (rx_phase offset = 35, rx_bits_done offset = 37, rx_data_bits = 38).
    let mut rx = SerialTransceiver::new();
    rx.write_mode(0x004d);
    rx.write_baud(16);
    rx.write_control(0x0024);
    rx.set_inputs(SerialPins {
        data: false,
        flow: false,
        ready: false,
    });
    rx.step_clocks(10, |_, _| {}); // past start verify into PHASE_DATA
    assert!(rx.is_valid());
    let mut raw_rx = encode(&rx);
    assert_eq!(raw_rx[35], 2); // PHASE_DATA
    assert_eq!(raw_rx[38], 8); // rx_data_bits
    raw_rx[37] = 8; // rx_bits_done == rx_data_bits would shift-overflow 1u8 << 8
    let mut decoded_rx = SerialTransceiver::new();
    decoded_rx.get(&mut raw_rx.as_slice()).unwrap();
    assert!(!decoded_rx.is_valid());
}

/// Quirk 1 of the memory control: the firmware runs before it sets its own
/// window.
#[test]
fn the_firmware_is_reachable_at_power_on() {
    let control = MemoryControl::new();
    assert!(control.in_window(Region::Firmware(0)));
    assert!(control.in_window(Region::Firmware(0x7_fffc)));
    assert!(!control.in_window(Region::Firmware(0x8_0000)));
}
