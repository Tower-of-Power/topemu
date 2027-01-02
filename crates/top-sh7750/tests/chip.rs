// SPDX-License-Identifier: MPL-2.0
//! The address map of the whole chip, seen from programs, DMA units and
//! clocks. Expected values come from the SH7750 hardware manual (crate
//! reference 2), chapters 3 to 5.
use top_sh7750::bus::CacheOp;
use top_sh7750::chip::{BURST, External, Sh7750};
use top_sh7750::cpg::Reset;
use top_sh7750::cpu::Event;
use top_sh7750::exception::Exception;
use top_sh7750::peripherals::ccn::{CCR, EXPEVT, MMUCR, PTEH, PTEL, PVR, QACR0, QACR1, TEA, TRA};
use top_sh7750::peripherals::dmac::{CHCR0, DAR0, DMAOR, DMATCR0, SAR0};
use top_sh7750::peripherals::intc::{IPRA, IPRC};
use top_sh7750::peripherals::scif::{SCFTDR2, SCSCR2};
use top_sh7750::peripherals::tmu::{TCNT0, TCR0, TSTR};
use top_sh7750::peripherals::ubc::{BARA, BBRA};
use top_sh7750::play::{FastBusBridge, FastRamMap, SlowOnlyBus};
use top_sh7750::regs::sr;

const VERSION: u32 = 0x1234_5678;
const SIZE: usize = 0x1_0000;
/// The program runs uncached at this address.
const CODE: u32 = 0xAC00_0000;
const DATA: u32 = 0x0C00_8000;

/// 64 KB that repeat in all areas, and a record of what the pins saw.
struct Pins {
    ram: Vec<u8>,
    writes: Vec<(u32, usize)>,
    reads: Vec<(u32, usize)>,
    /// The reads that a cache covers; `reads` has them too.
    cached: Vec<(u32, usize)>,
    device: Vec<(usize, Vec<u8>)>,
    serial: Vec<u8>,
}

impl Pins {
    fn new() -> Self {
        Self {
            ram: vec![0; SIZE],
            writes: Vec::new(),
            reads: Vec::new(),
            cached: Vec::new(),
            device: Vec::new(),
            serial: Vec::new(),
        }
    }
    fn read<const N: usize>(&mut self, address: u32) -> [u8; N] {
        assert!(address < 0x1C00_0000, "{address:08X}");
        self.reads.push((address, N));
        self.peek(address)
    }
    fn read_cached<const N: usize>(&mut self, address: u32) -> [u8; N] {
        self.cached.push((address, N));
        self.read(address)
    }
    fn write(&mut self, address: u32, data: &[u8]) {
        assert!(address < 0x1C00_0000, "{address:08X}");
        self.writes.push((address, data.len()));
        self.poke(address, data);
    }
    fn peek<const N: usize>(&self, address: u32) -> [u8; N] {
        let at = address as usize % SIZE;
        self.ram[at..at + N].try_into().unwrap()
    }
    fn poke(&mut self, address: u32, data: &[u8]) {
        let at = address as usize % SIZE;
        self.ram[at..at + data.len()].copy_from_slice(data);
    }
    fn long(&self, address: u32) -> u32 {
        u32::from_le_bytes(self.peek(address))
    }
}

impl External for Pins {
    fn read8(&mut self, address: u32) -> u8 {
        self.read::<1>(address)[0]
    }
    fn read16(&mut self, address: u32) -> u16 {
        u16::from_le_bytes(self.read(address))
    }
    fn read32(&mut self, address: u32) -> u32 {
        u32::from_le_bytes(self.read(address))
    }
    fn read_cached8(&mut self, address: u32) -> u8 {
        self.read_cached::<1>(address)[0]
    }
    fn read_cached16(&mut self, address: u32) -> u16 {
        u16::from_le_bytes(self.read_cached(address))
    }
    fn read_cached32(&mut self, address: u32) -> u32 {
        u32::from_le_bytes(self.read_cached(address))
    }
    fn read_burst(&mut self, address: u32) -> [u8; BURST] {
        self.read(address)
    }
    fn write8(&mut self, address: u32, value: u8) {
        self.write(address, &[value]);
    }
    fn write16(&mut self, address: u32, value: u16) {
        self.write(address, &value.to_le_bytes());
    }
    fn write32(&mut self, address: u32, value: u32) {
        self.write(address, &value.to_le_bytes());
    }
    fn write_burst(&mut self, address: u32, data: &[u8; BURST]) {
        self.write(address, data);
    }
    fn device_write(&mut self, channel: usize, data: &[u8]) {
        self.device.push((channel, data.to_vec()));
    }
    fn scif_sent(&mut self, byte: u8) {
        self.serial.push(byte);
    }
}

/// The chip in privileged mode with exceptions open, at a one-word program.
struct Bench {
    chip: Sh7750,
    pins: Pins,
}

impl Bench {
    fn new() -> Self {
        let mut chip = Sh7750::power_on(0, VERSION);
        chip.cpu.regs.set_sr(sr::MD);
        chip.cpu.regs.vbr = 0xAC00_1000;
        let pins = Pins::new();
        Self { chip, pins }
    }

    /// Runs one instruction from [`CODE`].
    fn run(&mut self, word: u16) -> Event {
        self.pins.poke(CODE, &word.to_le_bytes());
        // P2 is closed to user mode.
        let privileged = self.chip.cpu.regs.privileged();
        self.chip.cpu.regs.pc = if privileged { CODE } else { CODE & 0x1FFF_FFFF };
        self.pins.reads.clear();
        self.pins.writes.clear();
        let event = self.chip.step(&mut self.pins);
        if self.pins.reads.first() == Some(&(CODE & 0x1FFF_FFFF, 2)) {
            self.pins.reads.remove(0);
        }
        event
    }

    /// MOV.L R0,@R1.
    fn store(&mut self, address: u32, value: u32) -> Event {
        self.chip.cpu.regs.r[0] = value;
        self.chip.cpu.regs.r[1] = address;
        self.run(0x2102)
    }

    /// MOV.L @R1,R2.
    fn load(&mut self, address: u32) -> u32 {
        self.chip.cpu.regs.r[1] = address;
        assert_eq!(self.run(0x6212), Event::Executed);
        self.chip.cpu.regs.r[2]
    }

    fn set(&mut self, address: u32, value: u32) {
        assert_eq!(self.store(address, value), Event::Executed);
    }

    /// PREF @R1.
    fn pref(&mut self, address: u32) -> Event {
        self.chip.cpu.regs.r[1] = address;
        self.run(0x0183)
    }

    fn user(&mut self) {
        self.chip.cpu.regs.set_sr(0);
    }

    fn map(&mut self, page: u32, ptel: u32) {
        self.set(PTEH, page);
        self.set(PTEL, ptel);
        // LDTLB. The entry is where URC points; move it on after.
        assert_eq!(self.run(0x0038), Event::Executed);
        let mmucr = self.load(MMUCR);
        self.set(MMUCR, mmucr + (1 << 10));
    }
}

/// V, D, user read and write, 4 KB.
const PAGE: u32 = 1 << 8 | 1 << 2 | 3 << 5 | 1 << 4;

#[test]
fn inspecting_code_and_data_preserves_both_tlbs_and_replacement_counters() {
    let mut bench = Bench::new();
    bench.set(MMUCR, 1);
    bench.map(0x0040_0000, DATA | PAGE);
    bench.pins.poke(DATA, &[9, 0, 0xCD, 0xAB]);
    let before = bench.chip;
    let mut bytes = [0xFF; 4];
    let read = |address| bench.pins.peek::<1>(address)[0];
    bench.chip.peek_data(0x0040_0000, &mut bytes, read);
    assert_eq!(bytes, [9, 0, 0xCD, 0xAB]);
    let word = bench.chip.peek_instruction(0x0040_0000, |address| {
        u16::from_le_bytes(bench.pins.peek(address))
    });
    assert_eq!(word, Some(9));
    bench.chip.peek_data(0x0050_0000, &mut bytes, read);
    assert_eq!(bytes, [0; 4]);
    assert_eq!(bench.chip.peek_instruction(0x0050_0000, |_| 1), None);
    assert_eq!(bench.chip, before);
}

#[test]
fn segments_reach_the_same_memory() {
    let mut bench = Bench::new();
    for (n, segment) in [0, 0x8000_0000, 0xA000_0000, 0xC000_0000]
        .into_iter()
        .enumerate()
    {
        let value = 0x1111 * (u32::try_from(n).unwrap() + 1);
        bench.set(segment | DATA, value);
        assert_eq!(bench.pins.writes, [(DATA, 4)]);
        assert_eq!(bench.load(segment | DATA), value);
        assert_eq!(bench.pins.reads, [(DATA, 4)]);
        // Area 7 is reserved.
        bench.set(segment | 0x1F00_0000, 1);
        assert_eq!(bench.load(segment | 0x1F00_0000), 0);
        assert!(bench.pins.reads.is_empty());
    }
}

#[test]
fn registers_answer_at_their_width() {
    let mut bench = Bench::new();
    assert_eq!(bench.load(PVR), VERSION);
    bench.set(TCNT0, 0x8765_4321);
    assert_eq!(bench.load(TCNT0), 0x8765_4321);
    // MOV.W R0,@R1 and MOV.W @R1,R2.
    bench.chip.cpu.regs.r[0] = 0x4320;
    bench.chip.cpu.regs.r[1] = IPRA;
    assert_eq!(bench.run(0x2101), Event::Executed);
    assert_eq!(bench.run(0x6211), Event::Executed);
    assert_eq!(bench.chip.cpu.regs.r[2], 0x4320);
    // MOV.B R0,@R1.
    bench.chip.cpu.regs.r[0] = 5;
    bench.chip.cpu.regs.r[1] = TSTR;
    assert_eq!(bench.run(0x2100), Event::Executed);
    assert_eq!(bench.chip.on_chip.tmu.read(TSTR), Some(5));
    // Registers that the core and the break controller hold.
    for (address, kept) in [
        (TEA, 0xFFFF_FFFF),
        (TRA, 0x3FC),
        (EXPEVT, 0xFFF),
        (BARA, 0xFFFF_FFFF),
        (QACR0, 0x1C),
    ] {
        bench.set(address, 0xFFFF_FFFF);
        assert_eq!(bench.load(address), kept, "{address:08X}");
    }
    assert_eq!(bench.load(0xFF7F_0000), 0);
    assert!(bench.pins.reads.is_empty());
}

#[test]
fn operand_cache_ram() {
    let mut bench = Bench::new();
    bench.set(CCR, 0x21);
    bench.set(0x7C00_1000, 0xAABB_CCDD);
    assert!(bench.pins.writes.is_empty());
    assert_eq!(bench.load(0x7C00_1000), 0xAABB_CCDD);
    // The data array shows it at line 128.
    assert_eq!(bench.load(0xF500_1000), 0xAABB_CCDD);
}

#[test]
fn reads_through_the_operand_cache_are_marked() {
    // MOV.B, MOV.W and MOV.L @R1,R2.
    const LOADS: [(u16, usize); 3] = [(0x6210, 1), (0x6211, 2), (0x6212, 4)];
    let mut bench = Bench::new();
    for (ccr, logical, marked) in [
        (0, 0x8C00_8000, false),
        (1, 0x8C00_8000, true),
        (1, 0x0C00_8000, true),
        (1, 0xAC00_8000, false),
    ] {
        bench.set(CCR, ccr);
        for (word, bytes) in LOADS {
            bench.pins.cached.clear();
            bench.chip.cpu.regs.r[1] = logical;
            assert_eq!(bench.run(word), Event::Executed);
            let access = [(DATA, bytes)];
            assert_eq!(bench.pins.reads, access, "{ccr} {logical:08X}");
            let expected: &[_] = if marked { &access } else { &[] };
            assert_eq!(bench.pins.cached, expected, "{ccr} {logical:08X}");
        }
    }
}

/// The adapters of the block engine keep the mark on a covered access.
#[test]
fn bus_adapters_keep_the_mark_of_a_cached_read() {
    fn read_all(bus: &mut impl External) {
        bus.read_cached8(DATA);
        bus.read_cached16(DATA);
        bus.read_cached32(DATA);
    }
    let mut pins = Pins::new();
    read_all(&mut SlowOnlyBus(&mut pins));
    read_all(&mut FastBusBridge::new(FastRamMap::new(), &mut pins));
    let each = [(DATA, 1), (DATA, 2), (DATA, 4)];
    assert_eq!(pins.cached, [each, each].concat());
}

#[test]
fn store_queues_without_the_mmu() {
    let mut bench = Bench::new();
    bench.set(QACR0, 3 << 2);
    bench.set(QACR1, 4 << 2);
    for n in 0..8 {
        bench.set(0xE000_0000 + 4 * n, n + 1);
        bench.set(0xE000_0020 + 4 * n, n + 0x11);
    }
    assert!(bench.pins.writes.is_empty());
    assert_eq!(bench.pref(0xE000_8000), Event::Executed);
    assert_eq!(bench.pins.writes, [(0x0C00_8000, 32)]);
    assert_eq!(bench.pref(0xE000_9024), Event::Executed);
    assert_eq!(bench.pins.writes, [(0x1000_9020, 32)]);
    assert_eq!(
        [0x8000, 0x801C, 0x9020, 0x903C].map(|at| bench.pins.long(at)),
        [1, 8, 0x11, 0x18]
    );
    // PREF elsewhere does nothing.
    assert_eq!(bench.pref(DATA), Event::Executed);
    assert!(bench.pins.writes.is_empty());
    // User mode, then with SQMD set.
    bench.user();
    assert_eq!(bench.pref(0xE000_8000), Event::Executed);
    bench.chip.cpu.regs.set_sr(sr::MD);
    bench.set(MMUCR, 1 << 9);
    bench.user();
    assert_eq!(
        bench.pref(0xE000_8000),
        Event::Exception(Exception::DataAddressErrorRead)
    );
    bench.user();
    assert_eq!(
        bench.store(0xE000_8000, 0),
        Event::Exception(Exception::DataAddressErrorWrite)
    );
}

#[test]
fn store_queues_with_the_mmu() {
    let mut bench = Bench::new();
    bench.set(QACR0, 3 << 2);
    bench.set(MMUCR, 1);
    assert_eq!(
        bench.pref(0xE000_8000),
        Event::Exception(Exception::DataTlbMissRead)
    );
    bench.chip.cpu.regs.set_sr(sr::MD);
    assert_eq!(
        bench.store(0xE000_8000, 1),
        Event::Exception(Exception::DataTlbMissWrite)
    );
    bench.chip.cpu.regs.set_sr(sr::MD);
    bench.map(0xE000_8000, 0x1000_4000 | PAGE);
    bench.set(0xE000_8FE0, 0x77);
    assert_eq!(bench.pref(0xE000_8FE0), Event::Executed);
    assert_eq!(bench.pins.writes, [(0x1000_4FE0, 32)]);
    assert_eq!(bench.pins.long(0x4FE0), 0x77);
}

#[test]
fn translation_and_its_faults() {
    let mut bench = Bench::new();
    bench.set(MMUCR, 1);
    bench.map(0x0040_0000 | 9, 0x0C00_8000 | PAGE);
    bench.map(0xC040_1000 | 9, 0x0C00_9000 | PAGE);
    bench.set(0x0040_0010, 0x55);
    assert_eq!(bench.pins.writes, [(0x0C00_8010, 4)]);
    bench.set(0xC040_1010, 0x66);
    assert_eq!(bench.pins.writes, [(0x0C00_9010, 4)]);

    let event = bench.store(0x0123_4564, 1);
    assert_eq!(event, Event::Exception(Exception::DataTlbMissWrite));
    let cpu = &bench.chip.cpu;
    assert_eq!((cpu.regs.pc, cpu.regs.spc), (0xAC00_1400, CODE));
    assert_eq!((cpu.expevt, cpu.tea), (0x60, 0x0123_4564));
    let mmu = &bench.chip.on_chip.mmu;
    assert_eq!(mmu.read(PTEH), Some(0x0123_4400 | 9));

    // A fetch through the TLB, from user mode.
    bench.pins.poke(0x8000, &0x0009_u16.to_le_bytes());
    bench.user();
    bench.chip.cpu.regs.pc = 0x0040_0000;
    assert_eq!(bench.chip.step(&mut bench.pins), Event::Executed);
    bench.chip.cpu.regs.pc = 0x0050_0000;
    let event = bench.chip.step(&mut bench.pins);
    assert_eq!(event, Event::Exception(Exception::InstructionTlbMiss));
    assert_eq!(bench.chip.cpu.tea, 0x0050_0000);
}

#[test]
fn user_mode_reaches_registers_through_a_page() {
    let mut bench = Bench::new();
    bench.set(TCNT0, 0xCAFE);
    bench.set(MMUCR, 1);
    bench.map(0x0040_0000, 0x1FD8_0000 | PAGE);
    // The program needs a page too: P2 is closed to user mode.
    bench.map(0x0050_0000, 0x0C00_0000 | PAGE);
    bench.pins.poke(0, &0x6212_u16.to_le_bytes());
    bench.user();
    bench.chip.cpu.regs.pc = 0x0050_0000;
    bench.chip.cpu.regs.r[1] = 0x0040_000C;
    assert_eq!(bench.chip.step(&mut bench.pins), Event::Executed);
    assert_eq!(bench.chip.cpu.regs.r[2], 0xCAFE);
}

#[test]
fn slot_of_rte_runs_in_the_mode_it_returns_to() {
    let mut bench = Bench::new();
    bench.set(MMUCR, 1);
    // Only privileged mode may use this page.
    bench.map(0x0040_0000, 0x0C00_8000 | (PAGE & !(2 << 5)));
    bench.pins.poke(CODE + 2, &0x6212_u16.to_le_bytes());
    for (ssr, faults) in [(sr::MD, false), (0, true)] {
        let regs = &mut bench.chip.cpu.regs;
        regs.set_sr(sr::MD);
        regs.ssr = ssr;
        regs.spc = 0xAC00_0100;
        regs.r[1] = 0x0040_0000;
        let event = bench.run(0x002B);
        if faults {
            let fault = Exception::DataTlbProtectionRead;
            assert_eq!(event, Event::Exception(fault));
        } else {
            assert_eq!(event, Event::ExecutedPair);
        }
    }
}

#[test]
fn cache_block_instructions_are_checked() {
    let mut bench = Bench::new();
    bench.set(MMUCR, 1);
    let words = [
        (CacheOp::Invalidate, 0x0193, Exception::DataTlbMissWrite),
        (CacheOp::Purge, 0x01A3, Exception::DataTlbMissRead),
        (CacheOp::WriteBack, 0x01B3, Exception::DataTlbMissRead),
    ];
    for (op, word, fault) in words {
        bench.chip.cpu.regs.set_sr(sr::MD);
        bench.chip.cpu.regs.r[1] = 0x0040_0000;
        assert_eq!(bench.run(word), Event::Exception(fault), "{op:?}");
        bench.chip.cpu.regs.set_sr(sr::MD);
        bench.chip.cpu.regs.r[1] = CODE;
        assert_eq!(bench.run(word), Event::Executed, "{op:?}");
    }
}

#[test]
fn multiple_hit_and_blocked_exception_reset_the_chip() {
    let mut bench = Bench::new();
    bench.set(TCNT0, 0x10);
    bench.set(MMUCR, 1);
    bench.map(0x0040_0000, PAGE);
    bench.map(0x0040_0000, PAGE);
    let event = bench.store(0x0040_0000, 0);
    assert_eq!(event, Event::Exception(Exception::DataTlbMultipleHit));
    let check = |bench: &Bench, code| {
        let cpu = &bench.chip.cpu;
        assert_eq!((cpu.regs.pc, cpu.expevt), (0xA000_0000, code));
        assert_eq!(cpu.regs.sr, 0x7000_00F0);
        assert_eq!(bench.chip.on_chip.tmu.read(TCNT0), Some(0xFFFF_FFFF));
        assert!(!bench.chip.on_chip.mmu.on());
    };
    check(&bench, 0x140);
    assert_eq!(bench.chip.cpu.tea, 0x0040_0000);

    let mut bench = Bench::new();
    bench.set(TCNT0, 0x10);
    bench.chip.cpu.regs.set_sr(sr::MD | sr::BL);
    let event = bench.store(0x0C00_0001, 0);
    assert_eq!(event, Event::Blocked(Exception::DataAddressErrorWrite));
    check(&bench, 0x020);
}

#[test]
fn break_registers_work_from_a_program() {
    let mut bench = Bench::new();
    bench.set(BARA, DATA);
    // MOV.W R0,@R1: data access, read, any size.
    bench.chip.cpu.regs.r[0] = 0x24;
    bench.chip.cpu.regs.r[1] = BBRA;
    assert_eq!(bench.run(0x2101), Event::Executed);
    bench.chip.cpu.regs.r[1] = DATA;
    assert_eq!(
        bench.run(0x6212),
        Event::Exception(Exception::UserBreakAfter)
    );
}

#[test]
fn parts_give_the_same_result() {
    let mut whole = Bench::new();
    whole.chip.cpu.regs.r[1] = DATA;
    // TAS.B @R1.
    whole.pins.poke(CODE, &0x411B_u16.to_le_bytes());
    whole.chip.cpu.regs.pc = CODE;
    let mut parts = Bench {
        chip: whole.chip,
        pins: Pins::new(),
    };
    parts.pins.ram.clone_from(&whole.pins.ram);
    let event = whole.chip.step(&mut whole.pins);
    let mut count = 1;
    let last = loop {
        if let Some(event) = parts.chip.part(&mut parts.pins) {
            break event;
        }
        count += 1;
    };
    assert_eq!((last, count), (event, 3));
    assert_eq!(parts.chip, whole.chip);
    assert_eq!(parts.pins.ram, whole.pins.ram);
}

#[test]
fn timer_interrupt() {
    let mut bench = Bench::new();
    bench.set(TCNT0, 1);
    bench.chip.on_chip.tmu.write(TCR0, 1 << 5);
    bench.chip.on_chip.tmu.write(TSTR, 1);
    bench.chip.on_chip.intc.write(IPRA, 0x7000);
    // Two counts of four clocks.
    assert_eq!(bench.chip.horizon().peripheral, Some(8));
    bench.chip.peripheral_clocks(7, &mut bench.pins);
    assert_eq!(bench.chip.interrupt(), None);
    bench.chip.peripheral_clocks(1, &mut bench.pins);
    assert_eq!(bench.chip.interrupt(), Some(0x400));
    assert_eq!(bench.chip.cpu.regs.pc, 0xAC00_1600);
    // A stopped module does not count.
    bench.chip.on_chip.cpg.write(0xFFC0_0004, 1 << 2);
    assert_eq!(bench.chip.horizon().peripheral, None);
}

#[test]
fn dma_between_memory_a_device_and_a_port() {
    let mut bench = Bench::new();
    for (n, byte) in bench.pins.ram[0x8000..0x8040].iter_mut().enumerate() {
        *byte = u8::try_from(n).unwrap();
    }
    bench.set(IPRC, 0);
    bench.set(DMAOR, 1);
    // Memory to memory, 32 bytes, both addresses up.
    bench.set(SAR0, DATA);
    bench.set(DAR0, 0x0C00_A000);
    bench.set(DMATCR0, 2);
    bench.set(CHCR0, 1 << 14 | 1 << 12 | 4 << 8 | 4 << 4 | 1);
    let units = (0..3).map(|_| bench.chip.dma_unit(&mut bench.pins)).count();
    assert_eq!(units, 3);
    assert_eq!(
        bench.pins.ram[0x8000..0x8040],
        bench.pins.ram[0xA000..0xA040]
    );
    assert_eq!(bench.load(CHCR0) & 2, 2);

    // Memory to the transmitter of the serial port, on its request.
    let base = CHCR0 + 0x10;
    bench.chip.on_chip.scif.write(SCSCR2, 1 << 7 | 1 << 5);
    bench.chip.on_chip.update_lines();
    bench.set(base - 0xC, DATA + 0x41 - 0x40);
    bench.set(base - 8, SCFTDR2);
    bench.set(base - 4, 1);
    bench.set(base, 1 << 12 | 10 << 8 | 1 << 4 | 1);
    let unit = bench.chip.dma_unit(&mut bench.pins).unwrap();
    assert_eq!((unit.channel, unit.bytes), (1, 1));
    let frame = bench.chip.on_chip.scif.frame_clocks().unwrap();
    bench.chip.peripheral_clocks(2 * frame, &mut bench.pins);
    assert_eq!(bench.pins.serial, [1]);
}

#[test]
fn dma_on_demand_of_a_device() {
    let mut bench = Bench::new();
    bench.pins.poke(DATA, &[0x5A; 32]);
    let base = CHCR0 + 0x20;
    bench.set(base - 0xC, DATA);
    bench.set(base - 4, 1);
    bench.set(base, 1 << 12 | 2 << 8 | 4 << 4 | 1);
    bench.set(DMAOR, 1 << 15 | 1);
    assert_eq!(bench.chip.dma_unit(&mut bench.pins), None);
    assert!(bench.chip.on_chip.dmac.demand(2));
    assert!(bench.chip.dma_unit(&mut bench.pins).is_some());
    assert_eq!(bench.pins.device, [(2, vec![0x5A; 32])]);
}

#[test]
fn resets() {
    let mut bench = Bench::new();
    bench.set(BARA, 0x1234);
    bench.set(TCNT0, 5);
    bench.chip.reset(Reset::Manual);
    assert_eq!(bench.chip.cpu.expevt, 0x020);
    assert_eq!(bench.chip.on_chip.tmu.read(TCNT0), Some(0xFFFF_FFFF));
    assert_eq!(bench.chip.ubc.read(BARA), Some(0x1234));
    bench.chip.reset(Reset::PowerOn);
    assert_eq!(bench.chip.cpu.expevt, 0);
    assert_eq!(bench.chip.ubc.read(BARA), Some(0));
}

#[test]
fn clocks_of_a_step() {
    const NOP: u16 = 0x0009;
    let mut bench = Bench::new();
    let mut clocks = |word: u16, slot: u16, t: u32| {
        bench.chip.cpu.regs.set_sr(sr::MD | t);
        bench.chip.cpu.regs.r[1] = DATA;
        bench.pins.poke(CODE + 2, &slot.to_le_bytes());
        bench.run(word);
        bench.chip.cpu.clocks()
    };
    assert_eq!(clocks(NOP, 0, 0), 1);
    // TAS.B, MUL.L, TRAPA.
    assert_eq!(clocks(0x411B, 0, 0), 5);
    assert_eq!(clocks(0x0017, 0, 0), 2);
    assert_eq!(clocks(0xC300, 0, 0), 7);
    // BT not taken, taken, and taken to PC + 4.
    assert_eq!(clocks(0x8901, 0, 0), 1);
    assert_eq!(clocks(0x8901, 0, sr::T), 2);
    assert_eq!(clocks(0x8900, 0, sr::T), 1);
    // BRA with NOP, JMP with MUL.L.
    assert_eq!(clocks(0xA000, NOP, 0), 2);
    assert_eq!(clocks(0x412B, 0x0017, 0), 4);
    // An undefined word only enters its exception.
    assert_eq!(clocks(0, 0, 0), 7);
}

#[test]
fn interrupt_entry_takes_time() {
    let mut bench = Bench::new();
    bench.chip.on_chip.intc.set_irl(0);
    assert_eq!(bench.chip.interrupt(), Some(0x200));
    assert_eq!(bench.chip.cpu.clocks(), 7);
}

#[test]
fn peek_instruction_address_resolves_without_filling_itlb() {
    let mut bench = Bench::new();
    // Map P0 page 0x0001_0000 -> physical 0x0C00_4000 (4 KiB, privileged & user read).
    bench.set(PTEH, 0x0001_0000);
    bench.set(PTEL, 0x0C00_4000 | (1 << 8) | (1 << 4) | (3 << 5));
    bench.set(MMUCR, 1);
    bench.chip.on_chip.mmu.load();
    let before = bench.chip.on_chip.mmu;

    assert_eq!(
        bench.chip.peek_instruction_address(0x0001_0024),
        Some(0x0C00_4024)
    );
    assert_eq!(bench.chip.peek_instruction_address(0x0001_0025), None);
    assert_eq!(
        bench.chip.peek_instruction_address(0xAC00_0000),
        Some(0x0C00_0000)
    );
    // User mode cannot fetch privileged addresses.
    bench.chip.cpu.regs.set_sr(0);
    assert_eq!(bench.chip.peek_instruction_address(0xAC00_0000), None);
    assert_eq!(
        bench.chip.peek_instruction_address(0x0001_0024),
        Some(0x0C00_4024)
    );
    assert_eq!(bench.chip.on_chip.mmu, before);
}
