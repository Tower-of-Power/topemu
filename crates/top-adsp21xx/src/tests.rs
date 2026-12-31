// SPDX-License-Identifier: MPL-2.0
use super::*;
use top_state::file;
#[test]
fn schema() {
    file::assert_locked_layout(Adsp21xx::CHUNK, Adsp21xx::VERSION, file::layout::<State>());
}

extern crate alloc;
use alloc::vec::Vec;
use core::num::NonZeroU64;
use top_state::{MachineIdentity, Put, Slot, Synced, load, save};

const ID: MemId = MemId {
    path: *b"AD21",
    key: 1,
};
struct Fixture {
    boot: [u8; 4096],
    tx: Vec<(u8, u16)>,
    bits: Vec<(u8, bool, bool)>,
    input: Option<u16>,
    pm: u32,
    dm: u16,
    period: u32,
}
impl Fixture {
    fn new(words: &[u32]) -> Self {
        let mut boot = [0; 4096];
        for (slot, word) in boot.chunks_exact_mut(4).zip(words) {
            slot[..3].copy_from_slice(&word.to_be_bytes()[1..]);
        }
        boot[3] = u8::try_from(words.len().max(1).div_ceil(8) - 1).unwrap();
        Self {
            boot,
            tx: Vec::new(),
            bits: Vec::new(),
            input: None,
            pm: 0,
            dm: 0,
            period: 0,
        }
    }
}
impl Adsp21xxBus for Fixture {
    fn read_pm(&mut self, _: u16) -> u32 {
        self.pm
    }
    fn write_pm(&mut self, _: u16, value: u32) {
        self.pm = value;
    }
    fn read_dm(&mut self, _: u16) -> u16 {
        self.dm
    }
    fn write_dm(&mut self, _: u16, value: u16) {
        self.dm = value;
    }
    fn boot_rom_read(&mut self, offset: u16) -> u8 {
        self.boot[usize::from(offset)]
    }
    fn sport_tx_bit(&mut self, port: u8, data: bool, last: bool) {
        self.bits.push((port, data, last));
    }
    fn sport_tx(&mut self, port: u8, word: u16) {
        self.tx.push((port, word));
    }
    fn sport_rx(&mut self, _: u8) -> Option<u16> {
        self.input.take()
    }
    fn external_period(&self, _: u8) -> u32 {
        self.period
    }
}
fn start(words: &[u32]) -> (Adsp21xx, Fixture) {
    let mut cpu = Adsp21xx::new(Model::Adsp2105, ID);
    let mut bus = Fixture::new(words);
    for _ in 0..(usize::from(bus.boot[3]) + 1) * 32 {
        assert_eq!(cpu.step(&mut bus), Cycle::Boot);
    }
    (cpu, bus)
}

#[test]
fn boot_capacity_reboot_and_hold() {
    let mut program = [0; 1024];
    program[1023] = 0x12_3456;
    let (mut cpu, mut bus) = start(&program);
    assert_eq!(cpu.read_pm(&mut bus, 1023), 0x12_3456);
    cpu.reset_line(true);
    assert_eq!(cpu.step(&mut bus), Cycle::Reset);
    cpu.reset_line(false);
    bus.boot[3] = 128;
    for _ in 0..3 {
        assert_eq!(cpu.step(&mut bus), Cycle::Boot);
    }
    assert_eq!(cpu.step(&mut bus), Cycle::InvalidBoot);
    cpu.write_dm(&mut bus, 0x3fff, 0x200);
    bus = Fixture::new(&[0x4a_bcde]);
    for _ in 0..32 {
        cpu.step(&mut bus);
    }
    assert_eq!(cpu.step(&mut bus), Cycle::Instruction(0));
    assert_eq!(cpu.read_reg(0, 14), 0xabcd);
}

#[test]
fn arithmetic_flags_saturation_feedback_and_banks() {
    let (mut cpu, mut bus) = start(&[
        0x47_fff0, 0x40_0014, 0x0c_0c00, 0x22_600f, // AX0 + AY0, SAT
        0x26_e00f, 0x0c_0030, 0x40_0090, 0x0c_0020,
    ]);
    for _ in 0..4 {
        cpu.step(&mut bus);
    }
    assert_eq!(cpu.read_reg(0, 10), 0x7fff);
    assert_eq!(cpu.read_reg(3, 0) & 15, 6);
    cpu.step(&mut bus);
    assert_eq!(cpu.s.bank().af, 0x7ffe);
    cpu.step(&mut bus);
    assert_eq!(cpu.read_reg(0, 0), 0);
    cpu.step(&mut bus);
    assert_eq!(cpu.read_reg(0, 0), 9);
    cpu.step(&mut bus);
    assert_eq!(cpu.read_reg(0, 0), 0x7fff);
}
#[test]
fn alu_functions_and_divide_steps() {
    let mut s = State::power_on();
    s.write_reg(0, 0, 5);
    s.write_reg(0, 4, 3);
    for (f, want) in [
        3, 4, 9, 8, !3, 0xfffd, 2, 2, 2, 0xfffe, 0xfffe, !5, 1, 7, 6, 5,
    ]
    .into_iter()
    .enumerate()
    {
        s.astat = 8;
        s.compute(0x22_000f | (u32::try_from(f).unwrap() << 13), false);
        assert_eq!(s.bank().r[10], want, "function {f}");
    }
    s.write_reg(0, 5, 1);
    s.divide(0x800, true);
    assert_eq!(s.bank().af, 2);
    assert_eq!(s.bank().r[4], 6);
    s.divide(0, false);
    assert_eq!(s.bank().af, 0xfffa);
    assert_eq!(s.astat & 32, 32);
    assert_eq!(s.bank().r[4], 12);
}
#[test]
fn multiply_modes_guard_bits_rounding_and_saturation() {
    let (mut cpu, mut bus) = start(&[
        0x20_800f, 0x05_0000, 0x0c_3000, 0x20_800f, 0x21_000f, 0x21_800f,
    ]);
    cpu.write_reg(0, 2, 0x8000);
    cpu.write_reg(0, 6, 0x8000);
    cpu.step(&mut bus);
    assert_eq!(cpu.s.bank().mr(), 1 << 31);
    assert_eq!(cpu.s.astat & 64, 64);
    cpu.step(&mut bus);
    assert_eq!(cpu.s.bank().mr(), 0x7fff_ffff);
    for _ in 0..2 {
        cpu.step(&mut bus);
    }
    assert_eq!(cpu.s.bank().mr(), 1 << 30);
    cpu.step(&mut bus);
    assert_eq!(cpu.s.bank().mr(), 1 << 31);
    cpu.step(&mut bus);
    assert_eq!(cpu.s.bank().mr(), 1 << 30);
    cpu.write_reg(0, 2, 0xffff);
    cpu.write_reg(0, 6, 0xffff);
    for (op, want) in [
        (0x20_a00f, -65535),
        (0x20_c00f, -65535),
        (0x20_e00f, 65535_i64 * 65535),
    ] {
        cpu.s.compute(op, false);
        assert_eq!(cpu.s.bank().mr(), want);
    }
    cpu.write_reg(0, 13, 0x80);
    cpu.write_reg(0, 12, 0x8001);
    assert_eq!(cpu.s.bank().r[13], 0xffff);
    cpu.write_reg(0, 6, 0x8000);
    for (x, want) in [(1, 0), (3, 0xfffe), (5, 0xfffe)] {
        cpu.write_reg(0, 2, x);
        cpu.s.compute(0x20_200f, false);
        assert_eq!(cpu.s.bank().r[12], want);
    }
}
#[test]
fn shift_exponent_normalize_and_merge() {
    let (mut cpu, mut bus) = start(&[0x0f_30ff, 0x0f_10ff, 0x0e_600f, 0x0e_400f, 0x0f_1800]);
    cpu.write_reg(0, 8, 0x8002);
    cpu.step(&mut bus);
    assert_eq!(cpu.s.bank().sr(), 0xffff_c001);
    cpu.step(&mut bus);
    assert_eq!(cpu.s.bank().sr(), 0x4001);
    cpu.write_reg(0, 8, 0x1000);
    cpu.step(&mut bus);
    assert_eq!(cpu.read_reg(0, 9), 0xfffe);
    cpu.step(&mut bus);
    assert_eq!(cpu.s.bank().sr(), 0x4000_0000);
    cpu.step(&mut bus);
    assert_eq!(cpu.s.bank().sr(), 0x4000_1000);
}
#[test]
fn both_dags_non_power_of_two_and_reverse() {
    let mut s = State::power_on();
    for g in 1..=2 {
        s.write_reg(g, 0, 0x105);
        s.write_reg(g, 4, 1);
        s.write_reg(g, 8, 6);
        assert_eq!(s.indexed(g == 2, 0), 0x105);
        assert_eq!(s.read_reg(g, 0), 0x100);
        s.write_reg(g, 4, 0x3fff);
        assert_eq!(s.indexed(g == 2, 0), 0x100);
        assert_eq!(s.read_reg(g, 0), 0x105);
    }
    s.mstat = REVERSE;
    s.index = [1; 8];
    assert_eq!(s.indexed(false, 0), 0x2000);
    assert_eq!(s.indexed(true, 0), 1);
}
#[test]
fn nested_counted_loops_call_and_return() {
    let (mut cpu, mut bus) = start(&[
        0x3c_0025, 0x14_005e, 0x3c_0035, 0x14_004e, 0x09_0000, 0x09_0010, 0x1c_008f, 0x02_8000,
        0x0a_000f,
    ]);
    cpu.write_reg(1, 4, 1);
    cpu.write_reg(2, 4, 1);
    for expected in [0, 1, 2, 3, 4, 4, 4, 5, 2, 3, 4, 4, 4, 5, 6, 8, 7] {
        assert_eq!(cpu.step(&mut bus), Cycle::Instruction(expected));
    }
    assert_eq!(cpu.read_reg(1, 0), 6);
    assert_eq!(cpu.read_reg(2, 0), 2);
    assert_eq!(cpu.read_reg(3, 2), 0x55);
    assert_eq!(cpu.step(&mut bus), Cycle::Idle);
}
#[test]
fn parallel_operands_px_and_waits() {
    let (mut cpu, mut bus) = start(&[0xc2_6000, 0x6a_60a0, 0x58_00a0]);
    cpu.write_reg(0, 0, 2);
    cpu.write_reg(0, 4, 3);
    cpu.write_reg(2, 0, 0x800);
    cpu.write_dm(&mut bus, 0x3ffe, 1);
    cpu.write_dm(&mut bus, 0x3fff, 0x400);
    bus.dm = 9;
    bus.pm = 0x00_0b73;
    cpu.step(&mut bus);
    assert_eq!(cpu.read_reg(0, 10), 5);
    assert_eq!(cpu.read_reg(0, 0), 9);
    assert_eq!(cpu.read_reg(0, 4), 11);
    assert_eq!(cpu.read_reg(3, 7), 0x73);
    assert_eq!(cpu.step(&mut bus), Cycle::Wait);
    cpu.step(&mut bus);
    assert_eq!(bus.dm, 5);
    assert_eq!(cpu.read_reg(0, 10), 20);
    cpu.step(&mut bus);
    cpu.step(&mut bus);
    assert_eq!(bus.pm, 0x00_1473);
}
/// Jump to external PM and count the waits of the fetch at 0x800.
fn external_fetch_waits(cpu: &mut Adsp21xx, bus: &mut Fixture) -> usize {
    assert_eq!(cpu.step(bus), Cycle::Instruction(0));
    assert_eq!(cpu.step(bus), Cycle::Instruction(0x800));
    let mut waits = 0;
    loop {
        match cpu.step(bus) {
            Cycle::Wait => waits += 1,
            cycle => {
                assert_eq!(cycle, Cycle::Instruction(0x801));
                return waits;
            }
        }
    }
}
#[test]
fn external_pm_waits_come_from_system_control() {
    // The DM wait fields do not reach PM, not even against the reset value.
    for dm_waits in [0, 0x7fff] {
        let (mut cpu, mut bus) = start(&[0x18_800f]);
        cpu.write_dm(&mut bus, 0x3ffe, dm_waits);
        assert_eq!(external_fetch_waits(&mut cpu, &mut bus), 7);
        for waits in 0..8 {
            let (mut cpu, mut bus) = start(&[0x18_800f]);
            cpu.write_dm(&mut bus, 0x3ffe, dm_waits);
            // BWAIT holds the complement and must not leak in.
            cpu.write_dm(&mut bus, 0x3fff, 0x400 | ((7 - waits) << 3) | waits);
            assert_eq!(external_fetch_waits(&mut cpu, &mut bus), usize::from(waits));
        }
    }
}
#[test]
fn pm_data_accesses_wait_outside_internal_memory() {
    let (mut cpu, mut bus) = start(&[0]);
    cpu.write_dm(&mut bus, 0x3ffe, 0x7000);
    cpu.write_dm(&mut bus, 0x3fff, 0x403);
    cpu.write_pm(&mut bus, 1023, 1);
    assert_eq!(cpu.read_pm(&mut bus, 1023), 1);
    assert_eq!(cpu.s.wait, 0);
    cpu.write_pm(&mut bus, 1024, 2);
    assert_eq!(cpu.s.wait, 3);
    assert_eq!(cpu.read_pm(&mut bus, 1024), 2);
    assert_eq!(cpu.s.wait, 6);
}
#[test]
fn pm_waits_survive_a_reboot_and_return_to_seven_on_reset() {
    let (mut cpu, mut bus) = start(&[0x18_800f]);
    cpu.write_dm(&mut bus, 0x3fff, 0x602);
    for _ in 0..32 {
        assert_eq!(cpu.step(&mut bus), Cycle::Boot);
    }
    assert_eq!(external_fetch_waits(&mut cpu, &mut bus), 2);
    cpu.reset_line(true);
    assert_eq!(cpu.step(&mut bus), Cycle::Reset);
    cpu.reset_line(false);
    for _ in 0..32 {
        assert_eq!(cpu.step(&mut bus), Cycle::Boot);
    }
    assert_eq!(external_fetch_waits(&mut cpu, &mut bus), 7);
}
#[test]
fn timer_idle_priority_nested_irq2_and_rti() {
    let (mut cpu, mut bus) = start(&[0x02_8000]);
    cpu.write_pm(&mut bus, 4, 0x0a_001f);
    cpu.write_pm(&mut bus, 25, 0x0a_001f);
    cpu.write_dm(&mut bus, 0x3ffb, 1);
    cpu.write_dm(&mut bus, 0x3ffc, 1);
    cpu.write_dm(&mut bus, 0x3ffd, 10);
    cpu.write_reg(3, 1, TIMER);
    cpu.write_reg(3, 3, 33);
    cpu.write_reg(3, 4, 0x14);
    cpu.step(&mut bus);
    for _ in 0..2 {
        assert_eq!(cpu.step(&mut bus), Cycle::Idle);
    }
    assert_eq!(cpu.step(&mut bus), Cycle::Instruction(24));
    assert_eq!(cpu.read_reg(3, 3), 32);
    cpu.set_irq2(true);
    cpu.set_irq2(false);
    assert_eq!(cpu.step(&mut bus), Cycle::Instruction(4));
    assert_eq!(cpu.step(&mut bus), Cycle::Instruction(25));
    assert_eq!(cpu.pc(), 1);
    assert_eq!(cpu.read_reg(3, 3), 33);
}
fn serial(cpu: &mut Adsp21xx, bus: &mut Fixture) {
    cpu.write_reg(2, 0, 0x3800);
    cpu.write_reg(2, 4, 1);
    cpu.write_reg(2, 8, 2);
    cpu.write_reg(1, 0, 0x3900);
    cpu.write_reg(1, 4, 1);
    cpu.write_dm(bus, 0x3800, 0xabcd);
    cpu.write_dm(bus, 0x3801, 0x1234);
    cpu.write_dm(bus, 0x3fef, 0x803);
    cpu.write_dm(bus, 0x3ff1, 9);
    cpu.write_dm(bus, 0x3ff2, 0x400f);
    cpu.write_dm(bus, 0x3fff, 0xc00);
    cpu.write_reg(3, 11, 0x5555);
    cpu.write_reg(3, 3, 4);
}
#[test]
fn sport_tx_rx_and_wrap_irq() {
    let (mut cpu, mut bus) = start(&[0x02_8000]);
    serial(&mut cpu, &mut bus);
    bus.input = Some(0x5678);
    for clock in 1..=640 {
        let cycle = cpu.step(&mut bus);
        match clock {
            // Both transfers steal one clock. The second fetch wraps.
            30 | 320 | 350 => assert_eq!(cycle, Cycle::Wait, "{clock}"),
            351 => assert_eq!(cycle, Cycle::Instruction(16)),
            2..=349 => assert_eq!(cycle, Cycle::Idle, "{clock}"),
            _ => {}
        }
        assert_eq!(bus.tx.len(), clock / 320, "{clock}");
        let received = cpu.read_dm(&mut bus, 0x3900);
        assert_eq!(received, if clock < 320 { 0 } else { 0x5678 });
    }
    assert_eq!(cpu.read_reg(2, 0), 0x3800);
    assert_eq!(bus.tx, [(1, 0x5555), (1, 0xabcd)]);
    cpu.write_dm(&mut bus, 0x3fff, 0);
    for _ in 0..320 {
        cpu.step(&mut bus);
    }
    assert_eq!(bus.tx.len(), 2);
}

#[test]
fn restore_mid_word_replays_dma_and_internal_memory() {
    let (mut cpu, mut bus) = start(&[0x02_8000]);
    serial(&mut cpu, &mut bus);
    let mut m = Synced::new(
        cpu,
        NonZeroU64::MIN,
        &MachineIdentity {
            fingerprint: [0; 16],
            behaviour_epoch: 1,
            tables: 0,
            continuations: &[],
            host_event_capacity: 0,
        },
    )
    .unwrap();
    for _ in 0..139 {
        m.sys.step(&mut bus);
    }
    let mut slot = Slot::new(&m, m.sys.s);
    save(&mut m, &mut slot).unwrap();
    for _ in 0..900 {
        m.sys.step(&mut bus);
    }
    let expected = (m.sys.s, bus.tx.clone());
    m.sys.write_dm(&mut bus, 0x3800, 0);
    m.sys.write_pm(&mut bus, 16, 0x02_8000);
    m.sys.reset_line(true);
    bus.tx.clear();
    load(&mut m, &mut slot).unwrap();
    for _ in 0..900 {
        m.sys.step(&mut bus);
    }
    assert_eq!(expected, (m.sys.s, bus.tx));
}

#[test]
fn sport0_only_on_dual_port_part() {
    for model in [Model::Adsp2105, Model::Adsp2115] {
        let mut cpu = Adsp21xx::new(model, ID);
        let mut bus = Fixture::new(&[0x02_8000]);
        for _ in 0..32 {
            cpu.step(&mut bus);
        }
        cpu.write_dm(&mut bus, 0x3ff5, 1);
        cpu.write_dm(&mut bus, 0x3ff6, 0x400f);
        cpu.write_dm(&mut bus, 0x3fff, 0x1000);
        cpu.write_reg(3, 9, 0xc001);
        cpu.write_reg(3, 3, 16);
        for _ in 0..5 {
            cpu.step(&mut bus);
        }
        let next = cpu.step(&mut bus);
        for _ in 6..63 {
            cpu.step(&mut bus);
        }
        assert!(bus.tx.is_empty());
        cpu.step(&mut bus);
        if model == Model::Adsp2115 {
            assert_eq!(next, Cycle::Instruction(8));
            assert_eq!(bus.tx, [(0, 0xc001)]);
        } else {
            assert_eq!(next, Cycle::Idle);
            assert!(bus.tx.is_empty());
        }
    }
}

#[test]
fn status_stack_overflow_pop_mask_and_trap() {
    let (mut cpu, mut bus) = start(&[0x04_0002, 0x0c_0030, 0x04_0003, 0x08_0000]);
    cpu.step(&mut bus);
    cpu.step(&mut bus);
    assert_eq!(cpu.read_reg(3, 1), BANK);
    cpu.step(&mut bus);
    assert_eq!(cpu.read_reg(3, 1), 0);
    assert_eq!(cpu.step(&mut bus), Cycle::Trap(3, 0x08_0000));
    for n in 0..17 {
        cpu.write_reg(3, 15, n);
    }
    assert_eq!(cpu.read_reg(3, 2) & 3, 2);
    for n in (0..16).rev() {
        assert_eq!(cpu.read_reg(3, 15), n);
    }
    assert_eq!(cpu.read_reg(3, 2) & 3, 3);
}

#[test]
fn boot_cut_and_scalar_validation() {
    let mut cpu = Adsp21xx::new(Model::Adsp2105, ID);
    let mut bus = Fixture::new(&[0x41_2340, 0x45_6781]);
    let mut snapshot = State::power_on();
    for _ in 0..5 {
        cpu.step(&mut bus);
    }
    cpu.save_scalars(&mut snapshot);
    assert_eq!(snapshot.boot, Some(5));
    assert_eq!(Adsp21xx::validate(&snapshot, cpu.config()), Ok(()));
    for _ in 5..32 {
        cpu.step(&mut bus);
    }
    cpu.load_scalars(&snapshot);
    for _ in 5..32 {
        assert_eq!(cpu.step(&mut bus), Cycle::Boot);
    }
    assert_eq!(cpu.read_pm(&mut bus, 1), 0x45_6781);
    snapshot.depth[0] = 17;
    assert_eq!(
        Adsp21xx::validate(&snapshot, cpu.config()),
        Err(StateError::InvalidScalar)
    );
}

#[test]
fn indirect_call_flags_and_conditional_execution() {
    let (mut cpu, mut bus) = start(&[
        0x38_0050, // I4 = 5
        0x0b_001f, // CALL (I4)
        0x22_0000, // IF EQ AR = PASS AY0
        0x22_2001, // IF NE AR = AY0 + 1
        0x02_8000, 0x02_003f, // SET FLAG_OUT
        0x0a_000f,
    ]);
    cpu.write_reg(0, 4, 0);
    for expected in [0, 1, 5, 6, 2, 3, 4] {
        assert_eq!(cpu.step(&mut bus), Cycle::Instruction(expected));
    }
    assert_eq!(cpu.flags(), 1);
    assert_eq!(cpu.read_reg(0, 10), 1);
}

#[test]
fn sport_write_mid_word_preserves_both_words_across_restore() {
    let (mut cpu, mut bus) = start(&[0x02_8000]);
    cpu.write_dm(&mut bus, 0x3ff2, 0x400f);
    cpu.write_dm(&mut bus, 0x3fff, 0xc00);
    cpu.write_reg(3, 11, 0xffff);
    for _ in 0..16 {
        cpu.step(&mut bus);
    }
    cpu.write_reg(3, 11, 0);
    assert_eq!(bus.bits, [(1, true, false); 8]);
    let mut cut = State::power_on();
    cpu.save_scalars(&mut cut);
    for restore in [false, true] {
        if restore {
            cpu.reset_line(true);
            cpu.load_scalars(&cut);
            bus.bits.truncate(8);
            bus.tx.clear();
        }
        for _ in 0..16 {
            cpu.step(&mut bus);
        }
        assert_eq!(bus.tx, [(1, 0xffff)]);
        for _ in 0..32 {
            cpu.step(&mut bus);
        }
        assert_eq!(bus.tx, [(1, 0xffff), (1, 0)]);
        assert_eq!(bus.bits.len(), 32);
        for (i, &edge) in bus.bits.iter().enumerate() {
            assert_eq!(edge, (1, i < 16, i % 16 == 15));
        }
    }
}

#[test]
fn do_requires_space_on_both_stacks() {
    let mut state = State::power_on();
    state.start_loop(0x10f);
    for pc in 1..16 {
        state.push_pc(pc);
    }
    let before = state;
    state.start_loop(0x20e);
    assert_eq!(state.depth, before.depth);
    assert_eq!(state.loops, before.loops);
    assert_eq!(state.pc_stack, before.pc_stack);
    assert_eq!(state.read_reg(3, 2) & 0xaa, 2);

    let mut state = State::power_on();
    for end in 1..=4 {
        state.start_loop(end << 4);
    }
    let before = state;
    state.start_loop(0x50e);
    assert_eq!(state.depth, before.depth);
    assert_eq!(state.loops, before.loops);
    assert_eq!(state.pc_stack, before.pc_stack);
    assert_eq!(state.read_reg(3, 2) & 0xaa, 0x80);
}

#[test]
fn sport_rx_reboot_suppresses_stale_instruction_issue() {
    // The old PM starts with AX0 = 0x1234. The replacement sets AX0 = 0x5678.
    let (mut cpu, mut bus) = start(&[0x41_2340, 0x02_8000]);
    bus.boot = Fixture::new(&[0x45_6780]).boot;
    cpu.write_reg(1, 0, 0x3fff); // I0 points at system control
    cpu.write_dm(&mut bus, 0x3fef, 1);
    cpu.write_dm(&mut bus, 0x3ff2, 0x400f);
    cpu.write_dm(&mut bus, 0x3fff, 0xc00);
    bus.input = Some(0x200);
    for _ in 0..31 {
        cpu.step(&mut bus);
    }
    assert_eq!(cpu.read_reg(0, 0), 0x1234);
    assert_eq!(cpu.step(&mut bus), Cycle::Boot);
    assert_eq!(cpu.pc(), 0);
    assert_eq!(cpu.read_reg(0, 0), 0x1234); // survives a software reboot
    assert_eq!(cpu.s.boot, Some(0));
    for _ in 0..32 {
        assert_eq!(cpu.step(&mut bus), Cycle::Boot);
    }
    assert_eq!(cpu.step(&mut bus), Cycle::Instruction(0));
    assert_eq!(cpu.read_reg(0, 0), 0x5678);
}

#[test]
fn sport_tx_word_matches_serial_bits_at_each_width() {
    for width in 3..=16 {
        let (mut cpu, mut bus) = start(&[0x02_8000]);
        cpu.write_dm(&mut bus, 0x3ff2, 0x4000 | (width - 1));
        cpu.write_dm(&mut bus, 0x3fff, 0xc00);
        cpu.write_reg(3, 11, 0xabcd);
        for _ in 0..2 * width {
            cpu.step(&mut bus);
        }
        let serial = bus
            .bits
            .iter()
            .fold(0_u16, |word, &(_, data, _)| (word << 1) | u16::from(data));
        assert_eq!(bus.bits.len(), usize::from(width));
        assert_eq!(bus.tx, [(1, serial)], "width {width}");
        match width {
            8 => assert_eq!(serial, 0x00cd),
            16 => assert_eq!(serial, 0xabcd),
            _ => {}
        }
    }
}

#[test]
fn smaller_boot_and_external_boundary() {
    let mut cpu = Adsp21xx::new(Model::Adsp2104, ID);
    let mut bus = Fixture::new(&[0; 513]);
    for _ in 0..3 {
        assert_eq!(cpu.step(&mut bus), Cycle::Boot);
    }
    assert_eq!(cpu.step(&mut bus), Cycle::InvalidBoot);
    cpu.reset_line(true);
    cpu.reset_line(false);
    bus.boot[3] = 63;
    for _ in 0..2048 {
        assert_eq!(cpu.step(&mut bus), Cycle::Boot);
    }
    cpu.write_pm(&mut bus, 511, 1);
    cpu.write_pm(&mut bus, 512, 2);
    assert_eq!(bus.pm, 2);
    assert_eq!(cpu.read_pm(&mut bus, 511), 1);
    assert_eq!(cpu.read_pm(&mut bus, 512), 2);
}

#[test]
fn internal_data_ram_boundary_by_model() {
    let mut bus = Fixture::new(&[]);
    bus.dm = 0xa55a;
    for model in [Model::Adsp2104, Model::Adsp2105, Model::Adsp2115] {
        let mut cpu = Adsp21xx::new(model, ID);
        for address in 0x3800..=0x38ff {
            cpu.write_dm(&mut bus, address, address);
        }
        let before = cpu.ram.bytes().to_vec();
        for address in 0x3900..=0x39ff {
            cpu.write_dm(&mut bus, address, !address);
            let expected = if model == Model::Adsp2104 {
                0
            } else {
                !address
            };
            assert_eq!(cpu.read_dm(&mut bus, address), expected);
        }
        if model == Model::Adsp2104 {
            assert_eq!(cpu.ram.bytes(), before.as_slice());
        }
        for address in 0x3800..=0x38ff {
            assert_eq!(cpu.read_dm(&mut bus, address), address);
        }
        assert_eq!(bus.dm, 0xa55a);
        assert_eq!(cpu.s.wait, 0);
    }
}

/// SPORT1 on a sleeping 2105 with zeroed internal memory.
fn sport1(ctrl: u16, sclkdiv: u16, rfsdiv: u16, auto: u16) -> (Adsp21xx, Fixture) {
    let (mut cpu, mut bus) = start(&[0x02_8000]);
    cpu.write_reg(2, 0, 0x3800);
    cpu.write_reg(2, 4, 1);
    for (address, value) in [
        (0x3fef, auto),
        (0x3ff0, rfsdiv),
        (0x3ff1, sclkdiv),
        (0x3ff2, ctrl),
        (0x3fff, 0xc00),
    ] {
        cpu.write_dm(&mut bus, address, value);
    }
    (cpu, bus)
}

/// Control, SCLKDIV, external word period, request clock, word clocks.
const TX_CLOCKS: [(u16, u16, u32, usize, usize); 7] = [
    (0x400f, 9, 0, 30, 320),   // internal clock, unframed
    (0x4a9f, 9, 0, 30, 320),   // internal clock and frame, as the DCS sets it
    (0x4c0f, 1, 0, 6, 64),     // internal clock, external frame
    (0x4007, 0, 0, 3, 16),     // eight bits at the fastest clock
    (0x000f, 0, 320, 30, 320), // external clock, unframed
    (0x0a0f, 0, 256, 24, 256), // external clock, internal frame
    (0x000f, 0, 250, 24, 250), // the half bit rounds up to a core clock
];

#[test]
fn tx_interrupt_is_due_inside_the_second_bit() {
    for (ctrl, div, period, request, word) in TX_CLOCKS {
        // A long receive frame has no effect on the transmitter.
        let (mut cpu, mut bus) = sport1(ctrl, div, 255, 0);
        bus.period = period;
        cpu.write_reg(3, 11, 0x1234);
        cpu.write_reg(3, 3, 4);
        for clock in 1..=2 * word {
            let cycle = cpu.step(&mut bus);
            if clock == request {
                assert_eq!(cycle, Cycle::Instruction(16), "{ctrl:x} {period}");
                assert_eq!(bus.bits.len(), 1);
                // The successor queued here follows without a gap.
                cpu.write_reg(3, 11, 0x5678);
                cpu.write_reg(3, 3, 0);
            }
            let due = clock >= word + request;
            assert_eq!(cpu.s.pending & 4 != 0, due, "{ctrl:x} {clock}");
            if clock > 1 && clock < request {
                assert_eq!(cycle, Cycle::Idle, "{ctrl:x} {clock}");
            }
            assert_eq!(bus.tx.len(), clock / word, "{ctrl:x} {clock}");
        }
        for _ in 0..word {
            cpu.step(&mut bus);
        }
        assert_eq!(bus.tx.len(), 2, "an empty transmitter stops");
    }
}

#[test]
fn tx_autobuffer_fetches_inside_the_second_bit_and_steals_a_clock() {
    for (ctrl, div, period, request, word) in TX_CLOCKS {
        let (mut cpu, mut bus) = sport1(ctrl, div, 255, 0x802);
        bus.period = period;
        cpu.write_reg(2, 8, 3);
        for i in 0..3 {
            cpu.write_dm(&mut bus, 0x3800 + i, 0x11 * (i + 1));
        }
        cpu.write_reg(3, 11, 0x7f);
        for clock in 1..=4 * word {
            let cycle = cpu.step(&mut bus);
            let fetches = (clock + word - request) / word;
            if clock % word == request {
                assert_eq!(cycle, Cycle::Wait, "{ctrl:x} {clock}");
            } else if clock > 1 {
                assert_eq!(cycle, Cycle::Idle, "{ctrl:x} {clock}");
            }
            assert_eq!(usize::from(cpu.s.index[4] - 0x3800), fetches % 3);
            // The third fetch wraps, a word before its data has gone out.
            assert_eq!(cpu.s.pending, if fetches >= 3 { 4 } else { 0 });
        }
        assert_eq!(bus.tx, [(1, 0x7f), (1, 0x11), (1, 0x22), (1, 0x33)]);
    }
}

/// First and last address of each external DM wait zone.
const DM_ZONES: [(u16, u16); 5] = [
    (0x0000, 0x03ff),
    (0x0400, 0x07ff),
    (0x0800, 0x2fff),
    (0x3000, 0x33ff),
    (0x3400, 0x37ff),
];
/// `waits` in one field of 3ffe and the complement in the other four.
fn zone_waits(zone: usize, waits: u16) -> u16 {
    (0..5).fold(0, |value, n| {
        let field = if n == zone { waits } else { 7 - waits };
        value | (field << (3 * n))
    })
}

#[test]
fn external_dm_waits_follow_the_five_zones() {
    for model in [Model::Adsp2104, Model::Adsp2105, Model::Adsp2115] {
        let mut bus = Fixture::new(&[]);
        let mut cpu = Adsp21xx::new(model, ID);
        let mut check = |cpu: &mut Adsp21xx, address, waits| {
            cpu.s.wait = 0;
            cpu.read_dm(&mut bus, address);
            assert_eq!(cpu.s.wait, waits, "read {address:x}");
            cpu.write_dm(&mut bus, address, 0);
            assert_eq!(cpu.s.wait, 2 * waits, "write {address:x}");
        };
        for (first, last) in DM_ZONES {
            check(&mut cpu, first, 7);
            check(&mut cpu, last, 7);
        }
        for (zone, (first, last)) in DM_ZONES.into_iter().enumerate() {
            for waits in 0..8 {
                cpu.s.control[30] = zone_waits(zone, waits);
                check(&mut cpu, first, waits);
                check(&mut cpu, last, waits);
            }
        }
        cpu.reset_line(true);
        cpu.reset_line(false);
        for (first, last) in DM_ZONES {
            check(&mut cpu, first, 7);
            check(&mut cpu, last, 7);
        }
        // Internal RAM, reserved space and the control registers.
        for address in [
            0x3800, 0x38ff, 0x3900, 0x39ff, 0x3a00, 0x3bff, 0x3c00, 0x3fdf, 0x3fe0, 0x3ffd, 0x3ffe,
            0x3fff,
        ] {
            cpu.s.control[30] = 0x7fff;
            check(&mut cpu, address, 0);
        }
    }
}

#[test]
fn autobuffer_adds_its_memory_waits_and_delays_the_program() {
    let external = DM_ZONES
        .into_iter()
        .enumerate()
        .flat_map(|(zone, (first, last))| [(first, zone, 2), (last, zone, 2)]);
    // No field reaches internal memory.
    for (address, zone, waits) in external.chain([(0x3800, 5, 0), (0x39ff, 5, 0)]) {
        for (auto, due) in [(0x802, 3), (1, 32)] {
            let (mut cpu, mut bus) = start(&[0]);
            cpu.write_reg(1, 0, address);
            cpu.write_reg(2, 0, address);
            for (register, value) in [
                (0x3ffe, zone_waits(zone, 2)),
                (0x3fef, auto),
                (0x3ff2, 0x400f),
                (0x3fff, 0xc00),
            ] {
                cpu.write_dm(&mut bus, register, value);
            }
            if auto == 1 {
                bus.input = Some(0x5678);
            } else {
                cpu.write_reg(3, 11, 1);
            }
            for pc in 0..due - 1 {
                assert_eq!(cpu.step(&mut bus), Cycle::Instruction(pc));
            }
            // One clock for the transfer, then the waits of its zone.
            for _ in 0..=waits {
                assert_eq!(cpu.step(&mut bus), Cycle::Wait, "{address:x} {auto:x}");
            }
            assert_eq!(cpu.step(&mut bus), Cycle::Instruction(due - 1));
            if auto == 1 {
                assert_eq!(cpu.read_dm(&mut bus, address), 0x5678);
            }
        }
    }
}

#[test]
fn rx_request_stays_at_the_end_of_the_word() {
    for (ctrl, period, due) in [
        (0x400f, 0, 32),    // internal clock, unframed
        (0x610f, 0, 80),    // internal receive frame of RFSDIV + 1 = 40
        (0x420f, 0, 32),    // ITFS leaves the receiver alone
        (0x000f, 320, 320), // external clock
        (0x210f, 320, 320),
    ] {
        for auto in [0, 1] {
            let (mut cpu, mut bus) = sport1(ctrl, 0, 39, auto);
            cpu.write_reg(1, 0, 0x3900);
            bus.period = period;
            for frame in 1..=2 {
                bus.input = Some(0x5678 + frame);
                for clock in 1..=due {
                    // A transmit write cannot move the receiver.
                    if clock == 7 {
                        cpu.write_reg(3, 11, 0);
                    }
                    cpu.s.pending = 0;
                    let cycle = cpu.step(&mut bus);
                    assert_eq!(bus.input.is_none(), clock == due, "{ctrl:x} {clock}");
                    assert_eq!(cpu.s.pending & 2 != 0, clock == due && auto == 0);
                    assert_eq!(cycle == Cycle::Wait, clock == due && auto == 1);
                }
                assert_eq!(cpu.read_reg(3, 10), 0x5678 + frame);
                if auto == 1 {
                    assert_eq!(cpu.read_dm(&mut bus, 0x3900), 0x5678 + frame);
                }
            }
        }
    }
}

#[test]
fn continuous_rx_request_leads_tx_by_a_bit_and_a_half() {
    let (mut cpu, mut bus) = sport1(0x400f, 1, 0, 0);
    cpu.write_reg(3, 11, 1);
    let mut events = Vec::new();
    for clock in 1..=134 {
        if clock == 10 {
            cpu.write_reg(3, 11, 2);
        }
        if clock == 80 {
            cpu.write_reg(3, 11, 3);
        }
        bus.input = Some(0);
        cpu.step(&mut bus);
        if cpu.s.pending != 0 {
            events.push((clock, cpu.s.pending));
            cpu.s.pending = 0;
        }
    }
    assert_eq!(events, [(6, 4), (64, 2), (70, 4), (128, 2), (134, 4)]);
}

#[test]
fn tx_register_reads_back_and_autobuffer_replaces_it() {
    let (mut cpu, mut bus) = sport1(0x400f, 0, 0, 0x802);
    cpu.write_dm(&mut bus, 0x3800, 0xaaaa);
    cpu.write_reg(3, 11, 1);
    cpu.step(&mut bus);
    cpu.write_reg(3, 11, 2);
    assert_eq!(cpu.read_reg(3, 11), 2);
    for _ in 1..64 {
        cpu.step(&mut bus);
    }
    assert_eq!(cpu.read_reg(3, 11), 0);
    assert_eq!(bus.tx, [(1, 1), (1, 0xaaaa)]);
}

#[test]
fn sport1_needs_its_serial_configuration() {
    let (mut cpu, mut bus) = sport1(0x400f, 0, 0, 0);
    assert_eq!(State::power_on().control[31], 0x041f);
    cpu.write_dm(&mut bus, 0x3fff, 0x800);
    cpu.write_reg(3, 11, 1);
    for _ in 0..64 {
        cpu.step(&mut bus);
    }
    assert!(bus.bits.is_empty());
    assert_eq!(cpu.s.pending, 0);
}

#[test]
fn software_reboot_keeps_registers_ports_and_timer() {
    let (mut cpu, mut bus) = sport1(0x400f, 0, 0, 0x803);
    cpu.write_reg(0, 0, 0x1234);
    cpu.write_reg(3, 1, TIMER);
    cpu.write_reg(3, 3, 63);
    cpu.write_reg(3, 15, 5);
    cpu.write_dm(&mut bus, 0x3ffc, 9);
    cpu.write_dm(&mut bus, 0x3ffd, 99);
    cpu.write_reg(3, 11, 0xbeef);
    cpu.write_dm(&mut bus, 0x3fff, 0xe00);
    for clock in 1..=32 {
        assert_eq!(cpu.step(&mut bus), Cycle::Boot);
        // Autobuffering is off again, so TX raises a plain request.
        let latched = u16::from(clock >= 10) | if clock >= 3 { 4 } else { 0 };
        assert_eq!(cpu.s.pending, latched, "{clock}");
    }
    assert_eq!(bus.tx, [(1, 0xbeef)]);
    assert_eq!(cpu.read_dm(&mut bus, 0x3fff), 0xc00);
    assert_eq!(cpu.read_dm(&mut bus, 0x3fef), 0x800);
    assert_eq!(cpu.read_reg(0, 0), 0x1234);
    assert_eq!(cpu.read_reg(3, 1), TIMER);
    assert_eq!(cpu.read_reg(3, 2), 0x55);
    assert_eq!(cpu.read_reg(3, 3), 0);
    assert_eq!(cpu.step(&mut bus), Cycle::Instruction(0));
}

#[test]
fn timer_expiry_follows_count_period_and_scale() {
    let (mut cpu, mut bus) = start(&[0x02_8000]);
    for (address, value) in [(0x3ffb, 2), (0x3ffc, 3), (0x3ffd, 4)] {
        cpu.write_dm(&mut bus, address, value);
    }
    cpu.write_reg(3, 1, TIMER);
    let mut expired = Vec::new();
    for clock in 1..=42 {
        cpu.step(&mut bus);
        if cpu.s.pending != 0 {
            expired.push(clock);
            cpu.s.pending = 0;
        }
    }
    assert_eq!(expired, [12, 27, 42]);
}

#[test]
fn a_faster_divider_mid_word_cannot_skip_the_tx_request() {
    // Sixteen bits: the request is late but inside the word. Eight bits:
    // the word is over at once and still asks before TX is taken.
    for (ctrl, left, word) in [(0x400f, 3, 32), (0x4007, 1, 16)] {
        for auto in [0, 0x802] {
            let (mut cpu, mut bus) = sport1(ctrl, 9, 0, auto);
            cpu.write_dm(&mut bus, 0x3800, 0x55);
            cpu.write_reg(3, 11, 1);
            for _ in 0..29 {
                cpu.step(&mut bus);
            }
            assert_eq!((cpu.s.pending, cpu.s.index[4]), (0, 0x3800));
            cpu.write_dm(&mut bus, 0x3ff1, 0);
            let cycle = cpu.step(&mut bus);
            if auto == 0 {
                assert_eq!(cpu.s.pending, 4);
                continue;
            }
            assert_eq!(cycle, Cycle::Wait);
            assert_eq!(cpu.s.index[4], 0x3801);
            for _ in 1..left {
                cpu.step(&mut bus);
            }
            assert_eq!(bus.tx, [(1, 1)]);
            for _ in 0..word {
                cpu.step(&mut bus);
            }
            assert_eq!(bus.tx, [(1, 1), (1, 0x55)]);
            assert_eq!(cpu.s.index[4], 0x3802);
        }
    }
}

#[test]
fn a_slower_divider_mid_word_cannot_repeat_the_tx_request() {
    for auto in [0, 0x802] {
        let (mut cpu, mut bus) = sport1(0x400f, 0, 0, auto);
        cpu.write_reg(3, 11, 1);
        let mut requests = Vec::new();
        for clock in 1..=350 {
            let index = cpu.s.index[4];
            cpu.step(&mut bus);
            if cpu.s.pending != 0 || cpu.s.index[4] != index {
                requests.push(clock);
                cpu.s.pending = 0;
                if auto == 0 {
                    cpu.write_reg(3, 11, 2);
                }
            }
            if clock == 10 {
                cpu.write_dm(&mut bus, 0x3ff1, 9);
            }
        }
        assert_eq!(requests, [3, 350]);
        assert_eq!(bus.tx, [(1, 1)]);
    }
}

#[test]
fn both_ports_autobuffer_in_the_same_clock() {
    let mut cpu = Adsp21xx::new(Model::Adsp2115, ID);
    let mut bus = Fixture::new(&[0x02_8000]);
    for _ in 0..32 {
        cpu.step(&mut bus);
    }
    cpu.write_reg(2, 4, 1); // M4
    cpu.write_reg(2, 0, 0x3800); // I4 feeds SPORT0
    cpu.write_reg(2, 1, 0x3900); // I5 feeds SPORT1
    cpu.write_dm(&mut bus, 0x3800, 0x1111);
    cpu.write_dm(&mut bus, 0x3900, 0x2222);
    for (address, value) in [
        (0x3ff3, 0x802),
        (0x3ff6, 0x400f),
        (0x3fef, 0xa02),
        (0x3ff2, 0x400f),
        (0x3fff, 0x1c00),
    ] {
        cpu.write_dm(&mut bus, address, value);
    }
    cpu.write_reg(3, 9, 1);
    cpu.write_reg(3, 11, 2);
    let cycles: Vec<_> = (0..5).map(|_| cpu.step(&mut bus)).collect();
    // Each transfer takes its own clock.
    assert_eq!(
        cycles[1..],
        [Cycle::Idle, Cycle::Wait, Cycle::Wait, Cycle::Idle]
    );
    assert_eq!(cpu.s.index[4..6], [0x3801, 0x3901]);
    for _ in 5..64 {
        cpu.step(&mut bus);
    }
    assert_eq!(bus.tx, [(0, 1), (1, 2), (0, 0x1111), (1, 0x2222)]);
}

#[test]
fn slowest_divider_keeps_exact_request_and_word_clocks() {
    let (mut cpu, mut bus) = sport1(0x610f, 0xffff, 0xffff, 0);
    cpu.write_reg(3, 11, 0xbeef);
    let (request, word) = (3 << 16, 32 << 16);
    for clock in 1..=word {
        cpu.step(&mut bus);
        assert_eq!(cpu.s.pending != 0, clock >= request);
        assert_eq!(bus.tx.is_empty(), clock < word);
    }
    // The longest receive frame, 2^33 clocks, is still a valid state.
    cpu.s.ports[1].rx_phase = (1 << 33) - 1;
    assert_eq!(Adsp21xx::validate(&cpu.s, &cpu.model), Ok(()));
    bus.input = Some(7);
    cpu.step(&mut bus);
    assert_eq!(cpu.read_reg(3, 10), 7);
}

struct Wire(Vec<u8>);
impl Put for Wire {
    fn put(&mut self, bytes: &[u8]) {
        self.0.extend_from_slice(bytes);
    }
}

#[test]
fn restore_after_the_request_does_not_ask_again() {
    for auto in [0, 0x802] {
        let (mut cpu, mut bus) = sport1(0x400f, 1, 0, auto);
        cpu.write_reg(3, 11, 1);
        for _ in 0..20 {
            cpu.step(&mut bus);
        }
        cpu.s.pending = 0;
        let mut file = Wire(Vec::new());
        cpu.s.put_file(&mut file);
        let mut runs = Vec::new();
        for restore in [false, true] {
            if restore {
                cpu.reset_line(true);
                let mut cut = State::power_on();
                cut.get_file(&mut &file.0[..]).unwrap();
                assert_eq!(Adsp21xx::validate(&cut, &cpu.model), Ok(()));
                cpu.load_scalars(&cut);
                bus.tx.clear();
            }
            for clock in 21..=70 {
                cpu.step(&mut bus);
                assert_eq!(cpu.s.pending, 0);
                let fetched = usize::from(cpu.s.index[4] - 0x3800);
                let due = if clock < 70 { 1 } else { 2 };
                assert_eq!(fetched, if auto == 0 { 0 } else { due }, "{clock}");
            }
            runs.push((cpu.s, bus.tx.clone()));
        }
        assert_eq!(runs[0], runs[1]);
    }
}
