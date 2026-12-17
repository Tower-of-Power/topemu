// SPDX-License-Identifier: MPL-2.0
use std::collections::BTreeMap;
use top_state::{
    Stateful,
    file::{CpuImage, layout},
};
use top_tlcs900::{
    Bus, Cpu, Data, Descriptor, Grant, Kind, Offer, Registers, Request, Scalars, Stop, decode,
    disassemble,
};

#[path = "../../../testroms/ngp/emit.rs"]
mod emit;

#[allow(clippy::struct_excessive_bools)]
struct Memory {
    ram: BTreeMap<u32, u8>,
    requests: Vec<Request>,
    samples: Vec<u64>,
    offer: Offer,
    narrow: bool,
    vector_narrow: Option<bool>,
    waits: u8,
    delayed: bool,
    retry: u8,
    inline: bool,
    clear: bool,
    /// The element boundaries of block repeats that continued: edge, instruction address
    /// and the count register.
    iterations: Vec<(u64, u32, u16)>,
}
impl Memory {
    fn new(code: &[u8]) -> Self {
        let mut bus = Self {
            ram: BTreeMap::new(),
            requests: vec![],
            samples: vec![],
            offer: Offer::NONE,
            narrow: false,
            vector_narrow: None,
            waits: 0,
            delayed: false,
            retry: 0,
            inline: false,
            clear: false,
            iterations: vec![],
        };
        bus.load(0, code);
        bus
    }
    fn load(&mut self, base: u32, data: &[u8]) {
        for (k, b) in data.iter().enumerate() {
            self.ram.insert(base + u32::try_from(k).unwrap(), *b);
        }
    }
    fn effect(&mut self, r: Request) -> Data {
        self.requests.push(r);
        let mut value = 0;
        for n in 0..r.bytes {
            let a = (r.address + u32::from(n)) & 0xff_ffff;
            if r.write {
                self.ram.insert(a, r.value.to_le_bytes()[usize::from(n)]);
            } else {
                value |= u16::from(if self.clear && r.kind == Kind::Data {
                    self.ram.remove(&a).unwrap_or_default()
                } else {
                    *self.ram.get(&a).unwrap_or(&0)
                }) << (8 * n);
            }
        }
        Data {
            value,
            unspecified: 0,
        }
    }
}
impl Bus for Memory {
    const TRACE_ITERATIONS: bool = true;
    fn iteration(&mut self, at: u64, pc: u32, registers: &Registers) {
        #[allow(clippy::cast_possible_truncation)]
        self.iterations.push((at, pc, registers.banks[0][1] as u16));
    }
    fn descriptor(&self, address: u32) -> Descriptor {
        Descriptor {
            wide: !(if address >= 0xff_ff00 {
                self.vector_narrow.unwrap_or(self.narrow)
            } else {
                self.narrow
            }),
            waits: self.waits,
            external: self.delayed,
        }
    }
    fn start(&mut self, r: Request, limit: u64) -> Grant {
        assert!(r.start < limit);
        if self.delayed && self.retry < 2 {
            self.retry += 1;
            return if self.retry == 1 {
                Grant::Posted
            } else {
                Grant::Open
            };
        }
        let end = r.end() + u64::from(self.delayed) * top_tlcs900::period(r.gear);
        if self.inline && end < limit {
            Grant::Done {
                end,
                data: self.effect(r),
            }
        } else {
            Grant::Granted { end }
        }
    }
    fn finish(&mut self, r: Request, end: u64, limit: u64) -> Option<Data> {
        assert!(end < limit);
        if self.delayed && self.retry < 4 {
            self.retry += 1;
            return None;
        }
        self.retry = 0;
        Some(self.effect(r))
    }
    fn int0_wake(&self, _: u64) -> bool {
        self.offer.vector == 0x28
    }
    fn sample(&mut self, edge: u64) -> Offer {
        self.samples.push(edge);
        self.offer
    }
}
fn step(cpu: &mut Cpu, bus: &mut Memory) -> Stop {
    for _ in 0..512 {
        let result = cpu.advance(bus, 2048);
        let key = cpu.continuation();
        let mut saved = Scalars::COLD;
        cpu.save_scalars(&mut saved);
        let mut fresh = Cpu::default();
        fresh
            .restore(saved, key)
            .unwrap_or_else(|e| panic!("{e:?} {saved:?}"));
        *cpu = fresh;
        if !matches!(result, Stop::Pending | Stop::Progress) {
            return result;
        }
    }
    panic!("no progress")
}
#[test]
fn layout_and_continuation() {
    let row = format!("54394820 3 {:016x}", layout::<CpuImage<Scalars>>());
    assert!(
        include_str!("../../../schema.lock")
            .lines()
            .any(|r| r == row),
        "{row}"
    );
    let mut cpu = Cpu::default();
    cpu.set_gear(0);
    let mut bus = Memory::new(&[0xf3, 0x13, 0, 0, 0x30]);
    for _ in 0..12 {
        cpu.advance(&mut bus, 50);
    }
    let mut key = cpu.continuation();
    key.digest ^= 1;
    let mut s = Scalars::COLD;
    cpu.save_scalars(&mut s);
    assert!(cpu.restore(s, key).is_err());
}
#[test]
fn assembler_coverage() {
    for line in include_str!("../../../testroms/ngp/coverage.asm").lines() {
        let Some((source, hex)) = line.split_once("; bytes:") else {
            continue;
        };
        let code: Vec<_> = hex
            .split_whitespace()
            .map(|b| u8::from_str_radix(b, 16).unwrap())
            .collect();
        for n in 0..code.len() {
            assert!(decode(&code[..n]).is_none());
            assert_eq!(disassemble(0, &code[..n], &mut String::new()).unwrap(), 0);
        }
        let (out, len) = decode(&code).unwrap();
        let mut text = String::new();
        assert_eq!(disassemble(0, &code, &mut text).unwrap(), len);
        assert!(text.starts_with(out));
        assert_eq!(len, code.len(), "{line}");
        let name = source.split_whitespace().next().unwrap().to_uppercase();
        assert!(out.starts_with(name.trim_end_matches('W')), "{line}: {out}");
        let mut bus = Memory::new(&code);
        let mut cpu = Cpu::default();
        cpu.set_gear(0);
        assert!(
            matches!(step(&mut cpu, &mut bus), Stop::Retired | Stop::Element),
            "{line}"
        );
    }
}
#[test]
fn previous_bank_and_address_aliases() {
    let mut regs = Registers::COLD;
    regs.banks[3][0] = 0xabcd_9876;
    regs.banks[0][0] = 0x1234;
    let mut cpu = Cpu::new(regs);
    cpu.set_gear(0);
    let mut bus = Memory::new(&emit::ld_wa_previous(true));
    assert_eq!(step(&mut cpu, &mut bus), Stop::Retired);
    assert_eq!(cpu.registers().banks[3][0], 0xabcd_1234);
}
#[test]
fn split_read_clear_retries_and_gear() {
    let mut regs = Registers::COLD;
    regs.index[0] = 0x101;
    let mut cpu = Cpu::new(regs);
    cpu.set_gear(0);
    let mut bus = Memory::new(&[0xe5, 0xf2, 0x20]);
    bus.load(0x101, &[1, 2, 3, 4]);
    bus.delayed = true;
    bus.clear = true;
    while cpu.run(&mut bus, 1024) == Stop::Pending {
        if bus.requests.iter().any(|r| r.kind == Kind::Data) {
            bus.narrow = true;
            cpu.set_gear(3);
        }
    }
    assert_eq!(cpu.registers().index[0], 0x105);
    assert_eq!(cpu.registers().banks[0][0], 0x0403_0201);
    let beats: Vec<_> = bus
        .requests
        .iter()
        .filter(|r| r.kind == Kind::Data)
        .map(|r| (r.offset, r.bytes, r.lanes, r.gear))
        .collect();
    assert_eq!(beats, [(0, 1, 2, 0), (1, 2, 3, 0), (3, 1, 1, 3)]);
    assert_eq!(cpu.poll().0 + top_tlcs900::period(cpu.gear()), cpu.time());
}
#[test]
fn interrupted_repeat_and_return() {
    let mut regs = Registers::COLD;
    regs.banks[0] = [0, 2, 0x200, 0x300];
    let mut cpu = Cpu::new(regs);
    cpu.set_gear(0);
    let mut bus = Memory::new(&[0x83, 0x11]);
    bus.load(0x300, &[42, 43]);
    bus.load(0xff_ff20, &[0x10, 0, 0, 0]);
    bus.load(16, &[7]);
    bus.offer = Offer {
        level: 7,
        vector: 0x20,
        id: 9,
        dma: false,
    };
    assert_eq!(step(&mut cpu, &mut bus), Stop::Element);
    assert_eq!(cpu.registers().pc, 0);
    assert_eq!(bus.ram[&0x200], 42);
    let entry = bus.requests.len();
    assert_eq!(step(&mut cpu, &mut bus), Stop::Entry);
    assert_eq!(bus.requests[entry].kind, Kind::Refill);
    assert_eq!(bus.requests[entry].address, 0);
    assert_eq!(cpu.registers().pc, 16);
    bus.offer = Offer::NONE;
    assert_eq!(step(&mut cpu, &mut bus), Stop::Retired);
    assert_eq!(cpu.registers().pc, 0);
    assert_eq!(step(&mut cpu, &mut bus), Stop::Retired);
    assert_eq!(bus.ram[&0x201], 43);
    assert_eq!(cpu.registers().intnest, 0);
}
#[test]
fn a_continuing_repeat_reports_each_element_boundary_and_the_final_one_does_not() {
    let mut regs = Registers::COLD;
    regs.banks[0] = [0, 3, 0x200, 0x300];
    let mut cpu = Cpu::new(regs);
    cpu.set_gear(0);
    let mut bus = Memory::new(&[0x83, 0x11]);
    bus.load(0x300, &[1, 2, 3]);
    assert_eq!(step(&mut cpu, &mut bus), Stop::Element);
    assert_eq!(step(&mut cpu, &mut bus), Stop::Element);
    assert_eq!(step(&mut cpu, &mut bus), Stop::Retired);
    assert_eq!(bus.ram[&0x202], 3);
    // Two continuations of three elements, each with the count already stepped, at the
    // edge the element ended on. The final element is the instruction's retirement.
    assert_eq!(bus.iterations.len(), 2);
    assert_eq!(bus.iterations[0].1, 0);
    assert_eq!(
        bus.iterations.iter().map(|i| i.2).collect::<Vec<_>>(),
        [2, 1]
    );
    assert!(bus.iterations[0].0 < bus.iterations[1].0);
    assert!(bus.iterations[1].0 < cpu.time());
}

#[test]
fn an_interrupted_repeat_reports_no_boundary() {
    let mut regs = Registers::COLD;
    regs.banks[0] = [0, 2, 0x200, 0x300];
    let mut cpu = Cpu::new(regs);
    cpu.set_gear(0);
    let mut bus = Memory::new(&[0x83, 0x11]);
    bus.load(0x300, &[42, 43]);
    bus.load(0xff_ff20, &[0x10, 0, 0, 0]);
    bus.offer = Offer {
        level: 7,
        vector: 0x20,
        id: 9,
        dma: false,
    };
    // The interrupt takes the boundary, so the repeat does not continue.
    assert_eq!(step(&mut cpu, &mut bus), Stop::Element);
    assert!(bus.iterations.is_empty());
}

#[test]
fn reset_halt_and_inline_poll() {
    let mut cpu = Cpu::default();
    cpu.set_gear(0);
    let mut bus = Memory::new(&[]);
    bus.inline = true;
    bus.load(0xff_ff00, &[32, 0, 0]);
    bus.load(32, &[5, 0]);
    cpu.reset();
    assert_eq!(step(&mut cpu, &mut bus), Stop::Entry);
    assert_eq!(
        bus.requests.iter().map(|r| r.bytes).collect::<Vec<_>>(),
        [2, 1]
    );
    assert_eq!(step(&mut cpu, &mut bus), Stop::Retired);
    assert!(cpu.halted());
    let count = bus.requests.len();
    assert_eq!(step(&mut cpu, &mut bus), Stop::Standby);
    assert_eq!(count, bus.requests.len());
    assert_eq!(bus.samples.len(), 2);
    assert!(cpu.gate());
    assert!(cpu.restart_after(cpu.time()));
    assert_eq!(step(&mut cpu, &mut bus), Stop::Boundary);
    assert_eq!(step(&mut cpu, &mut bus), Stop::Retired);
    assert_eq!(cpu.registers().pc, 34);
}
#[test]
fn register_and_flag_examples() {
    for (code, initial, expected, flags) in [
        (&[0xc9, 0x10][..], 0x6c, 0x72, 0x14),
        (&[0xc9, 0x0a, 1], 0x100, 0, 4),
        (&[0xd8, 0x3c, 7, 0], 0x1230, 0x1237, 0),
        (&[0xc9, 0x34, 2], 0, 4, 0x50),
        (&[0xc9, 0xe8, 0], 0x81, 0x81, 0x85),
        (&[0xd8, 0x0b, 255, 255], 0x8000_0000, 0, 4),
    ] {
        let mut regs = Registers::COLD;
        regs.banks[0][0] = initial;
        let mut cpu = Cpu::new(regs);
        cpu.set_gear(0);
        let mut bus = Memory::new(code);
        assert_eq!(step(&mut cpu, &mut bus), Stop::Retired);
        assert_eq!(cpu.registers().banks[0][0], expected, "{code:x?}");
        assert_eq!(cpu.registers().sr & 255, flags, "{code:x?}");
    }
}

#[test]
fn all_leads_and_second_bytes_make_progress() {
    let mut seed = 0xa51e_d03du32;
    let mut next = || {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        seed
    };
    for pair in 0..=u16::MAX {
        let mut code = next().to_le_bytes().repeat(3);
        code[..2].copy_from_slice(&pair.to_le_bytes());
        let mut regs = Registers::COLD;
        regs.banks[0] = [next(), next(), next(), next()];
        regs.index = [next(), next(), next(), next()];
        let mut cpu = Cpu::new(regs);
        cpu.set_gear(0);
        let mut bus = Memory::new(&code);
        bus.narrow = pair & 1 != 0;
        let (out, len) = decode(&code).unwrap();
        let mut text = String::new();
        assert_eq!(disassemble(0, &code, &mut text).unwrap(), len);
        assert!(text.starts_with(out));
        assert!((1..=8).contains(&len));
        let result = cpu.run(&mut bus, 1025);
        assert!(
            matches!(result, Stop::Element | Stop::Entry | Stop::Retired),
            "{code:x?} {out} {result:?}"
        );
        if out == "INTUNDEF" {
            assert_eq!(result, Stop::Entry);
            let frame = cpu.registers().index[3].wrapping_add(2) & 0xff_ffff;
            assert_eq!(usize::from(bus.ram[&frame]), len);
        }
    }
}

#[test]
fn conditional_compare_poll_and_no_repeat_refetch() {
    let mut regs = Registers::COLD;
    regs.banks[0] = [42, 3, 0, 0x100];
    let mut bus = Memory::new(&[0x83, 0x15]);
    bus.load(0x100, &[1, 42]);
    let mut cpu = Cpu::new(regs);
    cpu.set_gear(0);
    assert_eq!(step(&mut cpu, &mut bus), Stop::Element);
    assert_eq!(cpu.poll().0 + top_tlcs900::period(cpu.gear()), cpu.time());
    let first = cpu.time();
    assert_eq!(step(&mut cpu, &mut bus), Stop::Retired);
    assert_eq!(cpu.time() - first, 7 * 4);
    assert_eq!(cpu.poll().0 + top_tlcs900::period(cpu.gear()), cpu.time());
    assert_eq!(cpu.registers().pc, 2);
    assert_eq!(cpu.registers().banks[0][1], 1);
    assert_eq!(
        bus.requests
            .iter()
            .filter(|r| r.kind == Kind::Demand)
            .count(),
        1
    );
}

#[test]
fn interrupt_uses_retiring_mask_and_narrow_entry_budget() {
    let mut bus = Memory::new(&[6, 3]);
    bus.narrow = true;
    bus.offer = Offer {
        level: 3,
        vector: 0x24,
        id: 2,
        dma: false,
    };
    let mut cpu = Cpu::default();
    cpu.set_gear(0);
    assert_eq!(step(&mut cpu, &mut bus), Stop::Retired);
    let start = cpu.time();
    assert_eq!(cpu.accepted(), bus.offer);
    assert_eq!(step(&mut cpu, &mut bus), Stop::Entry);
    assert_eq!(cpu.time() - start, 23 * 4);
    assert_eq!(cpu.registers().sr, 0xc800);
    assert_eq!(bus.ram[&0xfc], 2);
}

#[test]
fn io_sync_and_exclusive_bounds() {
    assert_eq!(Descriptor::io(false), Descriptor::NARROW);
    assert_eq!(Descriptor::io(true).waits, 1);
    let mut bus = Memory::new(&[0]);
    let mut cpu = Cpu::default();
    cpu.set_gear(0);
    assert_eq!(cpu.run(&mut bus, 0), Stop::Bound);
    assert!(bus.requests.is_empty());
    assert_eq!(cpu.run(&mut bus, 12), Stop::Bound);
    assert!(bus.samples.is_empty());
    assert_eq!(cpu.run(&mut bus, 13), Stop::Bound);
    assert_eq!(bus.samples, [12]);
    assert_eq!(cpu.run(&mut bus, 17), Stop::Retired);
    assert_eq!(bus.samples, [12]);
}

#[test]
fn disassembly_resolves_prefixes_and_relative_bases() {
    for (code, expected) in [
        (&emit::ld_wa_previous(false)[..], "LD WA,WA'"),
        (&[0xf3, 0x13, 0xfc, 0xff, 0x30], "LDAR XWA,100h"),
        (&[0xf3, 3, 0xf0, 0xe4, 0x41], "LD (XIX+C),A"),
        (&[0x95, 0x11], "LDIR.W (XIX+),(XIY+)"),
        (&[0x68, 0xfe], "JR T,100h"),
        (&[0xc9, 9, 5], "MULS WA,5h"),
        (&[0xf7, 1, 2, 3, 4, 5], "LDX (02h),4h"),
        (&[6, 7], "DI"),
    ] {
        let mut text = String::new();
        assert_eq!(disassemble(0x100, code, &mut text).unwrap(), code.len());
        assert_eq!(text, expected);
    }
}

#[test]
fn fallthrough_demand_polls_once_after_redirect() {
    for branch in [&[0x60, 1][..], &[0x70, 1, 0]] {
        for dma in [true, false] {
            // JR to an odd address. The target refill only brings the opcode.
            let mut bus = Memory::new(&[0x68, 1]);
            bus.narrow = true;
            bus.load(3, branch);
            let next = 3 + u32::try_from(branch.len()).unwrap();
            bus.load(next, branch);
            bus.load(0xff_ff20, &next.to_le_bytes());
            let mut regs = Registers::COLD;
            regs.sr = 0x8800;
            let mut cpu = Cpu::new(regs);
            cpu.set_gear(0);
            assert_eq!(step(&mut cpu, &mut bus), Stop::Retired);
            assert_eq!(cpu.registers().pc, 3);

            bus.samples.clear();
            bus.offer = Offer {
                level: if dma { 6 } else { 7 },
                vector: 0x20,
                id: 9,
                dma,
            };
            assert_eq!(step(&mut cpu, &mut bus), Stop::Retired);
            assert_eq!(cpu.registers().pc, next);
            assert_eq!(bus.samples, [cpu.time() - 4]);
            assert_eq!(cpu.accepted(), bus.offer);
            assert_eq!(cpu.poll(), (cpu.time() - 4, Offer::NONE));

            bus.offer = Offer::NONE;
            if dma {
                assert!(cpu.dma_complete(cpu.time() + 20));
                assert_eq!(step(&mut cpu, &mut bus), Stop::Boundary);
            } else {
                assert_eq!(step(&mut cpu, &mut bus), Stop::Entry);
                assert_eq!(cpu.registers().pc, next);
            }
            assert_eq!(step(&mut cpu, &mut bus), Stop::Retired);
            assert_eq!(cpu.accepted(), Offer::NONE);
            assert_eq!(cpu.poll().0, cpu.time() - 4);
        }
    }
}

#[test]
fn ccf_complements_only_carry_and_clears_h_and_n() {
    for flags in [0xc4, 0xc5, 0xd6, 0xd7] {
        let mut regs = Registers::COLD;
        regs.sr |= flags;
        let mut cpu = Cpu::new(regs);
        cpu.set_gear(0);
        assert_eq!(step(&mut cpu, &mut Memory::new(&[0x12])), Stop::Retired);
        assert_eq!(cpu.registers().sr, 0xf8c4 | (!flags & 1));
    }
}

// Single-source aliases and operand overlap (U-1305).
#[test]
fn push_xsp_captures_before_reservation() {
    let mut regs = Registers::COLD;
    regs.index[3] = 0x1234_5678;
    let mut cpu = Cpu::new(regs);
    cpu.set_gear(0);
    let mut bus = Memory::new(&[0x3f]);
    assert_eq!(step(&mut cpu, &mut bus), Stop::Retired);
    assert_eq!(cpu.registers().index[3], 0x1234_5674);
    assert_eq!(
        [0, 1, 2, 3].map(|n| bus.ram[&(0x34_5674 + n)]),
        0x1234_5678u32.to_le_bytes()
    );
}

#[test]
fn byte_operand_aliases() {
    for (code, initial, expected) in [
        (&[0xc8, 0x08, 3][..], 0xfe01, 0x02fa), // MUL W,3
        (&[0xcb, 0x48], 0xfe01, 0xfffa),        // MULS W,C
        (&[0xc9, 0x31, 0xf9], 0, 2),            // SET 9,A
        (&[0xd8, 0x31, 0xf9], 0, 0x200),        // SET 9,WA
        (&[0xc8, 0x2c], 0xff09, 0xff09),        // STCF A,W suppresses high A indices
    ] {
        let mut regs = Registers::COLD;
        regs.banks[0][0] = initial;
        regs.banks[0][1] = 3;
        let mut cpu = Cpu::new(regs);
        cpu.set_gear(0);
        assert_eq!(step(&mut cpu, &mut Memory::new(code)), Stop::Retired);
        assert_eq!(cpu.registers().banks[0][0], expected, "{code:x?}");
    }
}

#[test]
fn nominal_windows_and_demand() {
    // ADR-0019 short scripts. Totals include data traffic and any demand
    // paid from an internal window. U-1300 placement is provisional.
    for (code, ea, states) in [
        (&[0x40, 1, 2, 3, 4][..], 0, 5),
        (&[0xf7, 1, 2, 3, 4, 5], 0, 8),
        (&[0x68, 0], 0, 5),
        (&[0x60, 0], 0, 2),
        (&[0x94, 0x61], 0x100, 6),
        (&[0x94, 0x61], 0x101, 10),
        (&[7], 0, 12),
    ] {
        let mut regs = Registers::COLD;
        regs.index[0] = ea;
        let mut bus = Memory::new(code);
        let mut fifo = [0; 4];
        let n = code.len().min(4);
        fifo[..n].copy_from_slice(&code[..n]);
        let mut cpu = Cpu::queued(regs, &fifo).unwrap();
        cpu.set_gear(0);
        assert_eq!(step(&mut cpu, &mut bus), Stop::Retired);
        assert_eq!(cpu.time(), states * 4, "{code:x?}");
        assert_eq!(cpu.poll().0, cpu.time() - 4);
        if code.len() > 4 {
            assert_eq!(bus.requests[0].kind, Kind::Demand);
            assert_eq!(bus.requests[0].address, 4);
            assert_eq!(bus.requests[0].bytes, 2);
        }
        if code[0] == 0x68 {
            assert_eq!(bus.requests.last().unwrap().address, 2);
        }
    }
}

#[test]
fn odd_ldar_demand_carries_suffix_and_poll() {
    // U-1300/1301. Two late four-state quotes exhaust i7. The second
    // word supplies both d3's last byte and the suffix.
    let mut bus = Memory::new(&[0, 0xf3, 0x13, 0, 0, 0x30]);
    bus.waits = 2;
    bus.offer = Offer {
        level: 7,
        vector: 0x20,
        id: 4,
        dma: false,
    };
    let mut cpu = Cpu::new(Registers {
        pc: 1,
        ..Registers::COLD
    });
    cpu.set_gear(0);
    assert_eq!(step(&mut cpu, &mut bus), Stop::Retired);
    assert_eq!(cpu.time(), 48);
    assert_eq!(bus.samples, [44]);
    assert_eq!(cpu.accepted(), bus.offer);
    assert_eq!(
        bus.requests.iter().map(|r| r.address).collect::<Vec<_>>(),
        [1, 2, 4]
    );
}

#[test]
fn irq_width_matrix_and_first_handler_poll() {
    for (narrow, vector, states) in [
        (false, false, 18),
        (false, true, 22),
        (true, false, 24),
        (true, true, 23),
    ] {
        let mut bus = Memory::new(&[0]);
        bus.narrow = narrow;
        bus.vector_narrow = Some(vector);
        bus.offer = Offer {
            level: 7,
            vector: 0x20,
            id: 1,
            dma: false,
        };
        let mut cpu = Cpu::default();
        cpu.set_gear(0);
        assert_eq!(step(&mut cpu, &mut bus), Stop::Retired);
        let start = cpu.time();
        bus.offer.id = 2;
        assert_eq!(step(&mut cpu, &mut bus), Stop::Entry);
        assert_eq!(cpu.time() - start, states * 4);
        assert_eq!(bus.samples.len(), 1);
        assert_eq!(cpu.accepted(), Offer::NONE);
        assert_eq!(step(&mut cpu, &mut bus), Stop::Retired);
        assert_eq!(cpu.accepted(), bus.offer);
    }
}

#[test]
fn run_dma_and_gated_restart_edges() {
    let mut cpu = Cpu::queued(
        Registers {
            sr: 0x8800,
            ..Registers::COLD
        },
        &[5, 0, 0, 0],
    )
    .unwrap();
    cpu.set_gear(0);
    let mut bus = Memory::new(&[]);
    assert_eq!(step(&mut cpu, &mut bus), Stop::Retired);
    assert_eq!(cpu.time(), 24);
    let mut gated = cpu;
    assert!(gated.gate());
    assert_eq!(gated.run(&mut bus, 1000), Stop::Pending);
    assert!(gated.restart_after(40));
    assert_eq!(gated.run(&mut bus, 44), Stop::Bound);
    assert_eq!(step(&mut gated, &mut bus), Stop::Boundary);
    assert_eq!(gated.time(), 44);
    assert!(!gated.halted());
    assert_eq!(gated.registers().pc, 1);

    bus.offer = Offer {
        level: 6,
        vector: 0x40,
        id: 1,
        dma: true,
    };
    assert_eq!(step(&mut cpu, &mut bus), Stop::Standby);
    assert_eq!(cpu.accepted(), bus.offer);
    assert!(cpu.halted());
    assert_eq!(cpu.run(&mut bus, 1000), Stop::Pending);
    assert!(cpu.dma_complete(52));
    bus.offer = Offer {
        level: 1,
        vector: 0x74,
        id: 2,
        dma: false,
    };
    assert_eq!(cpu.run(&mut bus, 56), Stop::Bound);
    assert_eq!(step(&mut cpu, &mut bus), Stop::Boundary);
    assert_eq!(cpu.accepted(), bus.offer);
    assert!(!cpu.halted());
    assert_eq!(bus.samples, [20, 44, 32, 56]);
    assert!(bus.requests.is_empty());
}

#[test]
fn masked_int0_releases_halt_but_di_blocks_dma() {
    let mut bus = Memory::new(&[]);
    let mut cpu = Cpu::queued(Registers::COLD, &[5, 0, 0, 0]).unwrap();
    cpu.set_gear(0);
    bus.offer = Offer {
        level: 6,
        vector: 0x48,
        id: 1,
        dma: true,
    };
    assert_eq!(step(&mut cpu, &mut bus), Stop::Retired);
    assert_eq!(cpu.accepted(), Offer::NONE);
    assert!(cpu.halted());
    bus.offer = Offer {
        level: 3,
        vector: 0x28,
        id: 2,
        dma: false,
    };
    assert_eq!(step(&mut cpu, &mut bus), Stop::Standby);
    assert!(!cpu.halted());
    assert_eq!(cpu.accepted(), Offer::NONE);
    assert_eq!(cpu.registers().pc, 1);
}

#[test]
fn gear_codes_and_descriptor_waits() {
    for (code, waits, external) in [(0, 2, false), (1, 1, false), (2, 1, true), (3, 0, false)] {
        let d = Descriptor::external(true, code);
        assert_eq!((d.waits, d.external), (waits, external));
    }
    for gear in 0..=7 {
        let mut cpu = Cpu::default();
        assert_eq!(cpu.gear(), 4);
        cpu.set_gear(gear);
        let mut bus = Memory::new(&[0]);
        assert_eq!(cpu.run(&mut bus, 4097), Stop::Retired);
        assert_eq!(cpu.time(), 16 << gear);
        assert_eq!(bus.samples, [12 << gear]);
    }
}

#[test]
fn queued_instruction_survives_write_to_its_address() {
    // §8.1 U-1300. Write NOP over an already queued HALT.
    let mut cpu = Cpu::queued(Registers::COLD, &[8, 3, 0, 5]).unwrap();
    cpu.set_gear(0);
    let mut bus = Memory::new(&[8, 3, 0, 5]);
    assert_eq!(step(&mut cpu, &mut bus), Stop::Retired);
    assert_eq!(bus.ram[&3], 0);
    assert_eq!(step(&mut cpu, &mut bus), Stop::Retired);
    assert!(cpu.halted());
}

#[test]
fn final_compare_discards_earlier_irq_candidate() {
    let mut regs = Registers::COLD;
    regs.banks[0] = [42, 3, 0, 0x100];
    let mut cpu = Cpu::new(regs);
    cpu.set_gear(0);
    let mut bus = Memory::new(&[0x83, 0x15]);
    bus.load(0x100, &[42]);
    bus.offer = Offer {
        level: 7,
        vector: 0x20,
        id: 1,
        dma: false,
    };
    assert_eq!(cpu.run(&mut bus, 32), Stop::Bound);
    assert_eq!(bus.samples, [28]);
    bus.offer = Offer::NONE;
    assert_eq!(step(&mut cpu, &mut bus), Stop::Retired);
    assert_eq!(bus.samples, [28, 32]);
    assert_eq!(cpu.accepted(), Offer::NONE);
}

#[test]
fn halt_run_first_rise_after_odd_retirement() {
    let mut cpu = Cpu::queued(Registers::COLD, &[6, 0, 5, 0]).unwrap();
    cpu.set_gear(0);
    let mut bus = Memory::new(&[]);
    assert_eq!(step(&mut cpu, &mut bus), Stop::Retired);
    assert_eq!(step(&mut cpu, &mut bus), Stop::Retired);
    assert_eq!(cpu.time(), 36);
    assert_eq!(cpu.run(&mut bus, 40), Stop::Bound);
    assert_eq!(bus.samples, [8, 32]);
    assert_eq!(step(&mut cpu, &mut bus), Stop::Standby);
    assert_eq!(cpu.poll().0, 40);
    assert_eq!(step(&mut cpu, &mut bus), Stop::Standby);
    assert_eq!(cpu.poll().0, 48);
}
