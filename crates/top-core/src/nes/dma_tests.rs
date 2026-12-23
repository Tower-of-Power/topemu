// SPDX-License-Identifier: MPL-2.0
extern crate std;

use alloc::{vec, vec::Vec};
use core::num::NonZeroU64;

use top_bus::{Apply, CycleKind, Event, Flow, Observer, ProbeEvent, Reservation};
use top_time::{NesTimebase, Time};

use super::{
    Core1Snapshot, DmaArbiter, DmaStepOutcome, DmcTransfer, JoyButton, NES_MASTER_CPU,
    NES_MASTER_DMC_DMA, NES_MASTER_OAM_DMA, Nes, NesConfig, NesConsoleProfile, ScriptedDmcEvent,
    ScriptedDmcRequester,
    dma::{self, DmaBusContext},
    next_dmc_addr,
};
use super::{prelude::*, tests::tamper};
use crate::{Inspect, Play, Rewind, RunOutcome, System, TableKind};

const INSTANCE: NonZeroU64 = NonZeroU64::MIN;
const NTSC_CPU: u64 = NesTimebase::NTSC_CPU_TICKS;
const PAL_CPU: u64 = NesTimebase::PAL_CPU_TICKS;

/// Build an authored synthetic 16 KiB NROM-128 iNES 1.0 image placed at `$C000`.
/// Optional `(addr, byte)` patches write into `$C000..=$FFFF` without copyrighted bytes.
fn make_nrom128_patched(
    code_at_c000: &[u8],
    patches: &[(u16, u8)],
    reset_vector: u16,
    irq_vector: u16,
) -> Vec<u8> {
    let mut prg = vec![0xea_u8; 16_384]; // NOP fill
    prg[..code_at_c000.len()].copy_from_slice(code_at_c000);
    for &(addr, byte) in patches {
        if addr >= 0xc000 {
            prg[usize::from(addr - 0xc000)] = byte;
        }
    }
    let write_vec = |buf: &mut [u8], addr: u16, target: u16| {
        let off = usize::from(addr - 0xc000);
        let [lo, hi] = target.to_le_bytes();
        buf[off] = lo;
        buf[off + 1] = hi;
    };
    write_vec(&mut prg, 0xfffa, reset_vector);
    write_vec(&mut prg, 0xfffc, reset_vector);
    write_vec(&mut prg, 0xfffe, irq_vector);

    let mut header = [0u8; 16];
    header[..4].copy_from_slice(b"NES\x1a");
    header[4] = 1; // 16 KiB PRG-ROM
    header[5] = 0; // 8 KiB CHR-RAM

    let mut image = Vec::with_capacity(16 + prg.len());
    image.extend_from_slice(&header);
    image.extend_from_slice(&prg);
    image
}

fn run_to(sys: &mut System<Nes>, target: u64) {
    let mut slot = sys.slot();
    assert_eq!(
        sys.run_until(&mut Play, Time::nes(target), &mut slot),
        RunOutcome::Reached(Time::nes(target))
    );
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct RecordedCycle {
    master: u8,
    seq: u32,
    kind: CycleKind,
    addr: u32,
    data: u32,
    grant: u64,
}

#[derive(Clone, Default)]
struct DmaTraceObserver {
    grants: Vec<Reservation>,
    cycles: Vec<RecordedCycle>,
}

impl Rewind for DmaTraceObserver {
    type Mark = (usize, usize);

    fn mark(&mut self) -> Self::Mark {
        (self.grants.len(), self.cycles.len())
    }

    fn rewind(&mut self, &(grants, cycles): &Self::Mark) {
        self.grants.truncate(grants);
        self.cycles.truncate(cycles);
    }
}

impl Observer for DmaTraceObserver {
    type Reason = ();
    const ENABLED: bool = true;

    fn event(&mut self, master: u8, event: &Event) {
        if let Event::Cycle {
            seq,
            kind,
            addr,
            data,
            grant,
            ..
        } = *event
        {
            self.cycles.push(RecordedCycle {
                master,
                seq,
                kind,
                addr,
                data,
                grant,
            });
        }
    }

    fn apply(&mut self, _: u16, _: &Apply) {}

    fn reserve(&mut self, _: u16, reservation: &Reservation) {
        self.grants.push(*reservation);
    }

    fn probe(&mut self, _: &ProbeEvent, _: bool) -> Flow<()> {
        Flow::Continue
    }
}

fn run_traced(sys: &mut System<Nes>, target: u64) -> DmaTraceObserver {
    let mut exec = Inspect::trace(DmaTraceObserver::default(), TableKind::Exact);
    let mut slot = sys.slot();
    assert_eq!(
        sys.run_until(&mut exec, Time::nes(target), &mut slot),
        RunOutcome::Reached(Time::nes(target))
    );
    exec.obs
}

fn fill_wram_page(sys: &mut System<Nes>, page: u8) {
    let base = usize::from(page) << 8;
    let mut buf = [0u8; 256];
    for (idx, slot) in buf.iter_mut().enumerate() {
        let low = u8::try_from(idx).unwrap_or(0);
        *slot = low ^ 0xa5;
    }
    let ok = tamper(sys, |m| m.wram.write(base, &buf));
    assert!(ok);
}

fn assert_oam_matches_pattern(sys: &System<Nes>) {
    for idx in 0..=255u8 {
        let raw = idx ^ 0xa5;
        let expected = if (idx & 3) == 2 { raw & 0xe3 } else { raw };
        assert_eq!(sys.peek_oam(idx), expected, "OAM mismatch at index {idx}");
    }
}

#[test]
fn oam_dma_get_vs_put_alignment_is_513_vs_514_cycles_and_copies_all_256_bytes() {
    // $C000: LDA #$02 (2 cyc: 7..=8)
    // $C002: STA $4014 (4 cyc: 9..=12; write on m2_cycle 12)
    // $C005: LDA #$42 (2 cyc)
    // $C007: STA $00  (3 cyc)
    // $C009: JMP $C009
    let code: &[u8] = &[
        0xa9, 0x02, // LDA #$02
        0x8d, 0x14, 0x40, // STA $4014
        0xa9, 0x42, // LDA #$42
        0x85, 0x00, // STA $00
        0x4c, 0x09, 0xc0, // JMP $C009
    ];
    let rom = make_nrom128_patched(code, &[], 0xc000, 0xc009);

    for (initial_put_phase, expected_dma_cycles) in [(false, 513usize), (true, 514usize)] {
        let mut cfg = NesConfig::ntsc();
        cfg.initial_put_phase = initial_put_phase;
        let mut sys = System::<Nes>::nes_power_on(cfg, &rom, INSTANCE).unwrap();
        fill_wram_page(&mut sys, 0x02);

        let trace = run_traced(&mut sys, 560 * NTSC_CPU);
        let oam_grants: Vec<&Reservation> = trace
            .grants
            .iter()
            .filter(|r| r.master == NES_MASTER_OAM_DMA)
            .collect();
        assert_eq!(
            oam_grants.len(),
            expected_dma_cycles,
            "initial_put_phase={initial_put_phase}"
        );
        assert_eq!(oam_grants[0].grant, Time::nes(13 * NTSC_CPU));
        assert_eq!(sys.peek_cpu(0x0000), 0x42);
        assert_oam_matches_pattern(&sys);
    }
}

#[test]
fn write_cycles_are_never_halted_rmw_4014_latest_page_wins_and_stack_pushes_proceed() {
    // Part A: RMW `INC $4014` writes $40 (OldWrite) then $41 (NewWrite) on back-to-back
    // write cycles before halt; writes must never be held and page $41 must win.
    let rmw_code: &[u8] = &[
        0xee, 0x14, 0x40, // $C000: INC $4014 (6 cyc: 7..=12; OldWrite=11, NewWrite=12)
        0x4c, 0x03, 0xc0, // $C003: JMP $C003
    ];
    let rmw_rom = make_nrom128_patched(rmw_code, &[], 0xc000, 0xc003);
    let mut rmw_sys = System::<Nes>::nes_power_on(NesConfig::ntsc(), &rmw_rom, INSTANCE).unwrap();
    let rmw_trace = run_traced(&mut rmw_sys, 540 * NTSC_CPU);

    let cpu_4014_writes: Vec<(u32, u32)> = rmw_trace
        .cycles
        .iter()
        .filter(|c| c.master == NES_MASTER_CPU && c.addr == 0x4014 && c.kind == CycleKind::Write)
        .map(|c| (c.seq, c.data))
        .collect();
    assert_eq!(cpu_4014_writes.len(), 2);
    assert_eq!(cpu_4014_writes[0].1, 0x40);
    assert_eq!(cpu_4014_writes[1].1, 0x41);

    let oam_read_addrs: Vec<u32> = rmw_trace
        .cycles
        .iter()
        .filter(|c| c.master == NES_MASTER_OAM_DMA && c.kind == CycleKind::Read && c.addr != 0xc003)
        .map(|c| c.addr)
        .collect();
    assert_eq!(oam_read_addrs.len(), 256);
    assert_eq!(oam_read_addrs[0], 0x4100);
    assert_eq!(oam_read_addrs[255], 0x41ff);

    // Part B: 3 consecutive BRK stack writes (m2_cycle 9, 10, 11) must all complete
    // before a pending DMC Reload halts on VectorLow read (m2_cycle 12, GET -> G/P/G = 3 cyc).
    let mut brk_code = vec![0xea_u8; 0x30];
    brk_code[0] = 0x00; // $C000: BRK
    brk_code[1] = 0x00;
    brk_code[0x20] = 0x4c; // $C020: JMP $C020
    brk_code[0x21] = 0x20;
    brk_code[0x22] = 0xc0;
    let brk_rom = make_nrom128_patched(&brk_code, &[(0xc080, 0x5c)], 0xc000, 0xc020);
    let mut brk_sys = System::<Nes>::nes_power_on(NesConfig::ntsc(), &brk_rom, INSTANCE).unwrap();
    brk_sys.attach_scripted_dmc(ScriptedDmcRequester::from_slice(&[
        ScriptedDmcEvent::reload(9, 0xc080),
    ]));
    let brk_trace = run_traced(&mut brk_sys, 30 * NTSC_CPU);

    let dmc_grants: Vec<u64> = brk_trace
        .grants
        .iter()
        .filter(|r| r.master == NES_MASTER_DMC_DMA)
        .map(|r| r.grant.edge / NTSC_CPU)
        .collect();
    assert_eq!(dmc_grants, vec![12, 13, 14]);
    assert_eq!(
        tamper(&mut brk_sys, |m| m.dma.take_dmc_sample()),
        Some(DmcTransfer {
            address: 0xc080,
            byte: 0x5c,
            m2_cycle: 14,
        })
    );
}

#[test]
fn dmc_load_vs_reload_delays_and_ffff_to_8000_wrap() {
    assert_eq!(next_dmc_addr(0xc000), 0xc001);
    assert_eq!(next_dmc_addr(0xffff), 0x8000);

    // NOP stream at $C000 (all read cycles).
    let rom = make_nrom128_patched(&[0xea; 32], &[(0xc080, 0x7a)], 0xc000, 0xc000);

    // 1. Load on GET (m2_cycle 8) -> +4 delay -> first halt at 12 (GET), G/P/G (12, 13, 14).
    //    Reading from $FFFF (high byte of IRQ vector = $C0) wraps dmc_addr to $8000.
    let mut sys_load_get = System::<Nes>::nes_power_on(NesConfig::ntsc(), &rom, INSTANCE).unwrap();
    sys_load_get.attach_scripted_dmc(ScriptedDmcRequester::from_slice(&[ScriptedDmcEvent::load(
        8, 0xffff,
    )]));
    let trace_get = run_traced(&mut sys_load_get, 25 * NTSC_CPU);
    let cycles_get: Vec<u64> = trace_get
        .grants
        .iter()
        .filter(|r| r.master == NES_MASTER_DMC_DMA)
        .map(|r| r.grant.edge / NTSC_CPU)
        .collect();
    assert_eq!(cycles_get, vec![12, 13, 14]);
    assert_eq!(
        tamper(&mut sys_load_get, |m| m.dma.take_dmc_sample()),
        Some(DmcTransfer {
            address: 0xffff,
            byte: 0xc0,
            m2_cycle: 14,
        })
    );
    assert_eq!(sys_load_get.dma_state().dmc_addr, 0x8000);

    // 2. Load on PUT (m2_cycle 9) -> +3 delay -> first halt at 12 (GET), G/P/G (12, 13, 14).
    let mut sys_load_put = System::<Nes>::nes_power_on(NesConfig::ntsc(), &rom, INSTANCE).unwrap();
    sys_load_put.attach_scripted_dmc(ScriptedDmcRequester::from_slice(&[ScriptedDmcEvent::load(
        9, 0xc080,
    )]));
    let trace_put = run_traced(&mut sys_load_put, 25 * NTSC_CPU);
    let cycles_put: Vec<u64> = trace_put
        .grants
        .iter()
        .filter(|r| r.master == NES_MASTER_DMC_DMA)
        .map(|r| r.grant.edge / NTSC_CPU)
        .collect();
    assert_eq!(cycles_put, vec![12, 13, 14]);
    assert_eq!(
        tamper(&mut sys_load_put, |m| m.dma.take_dmc_sample()),
        Some(DmcTransfer {
            address: 0xc080,
            byte: 0x7a,
            m2_cycle: 14,
        })
    );

    // 3. Reload on PUT (m2_cycle 9) -> P/G/P/G (9, 10, 11, 12 = 4 cycles).
    let mut sys_reload = System::<Nes>::nes_power_on(NesConfig::ntsc(), &rom, INSTANCE).unwrap();
    sys_reload.attach_scripted_dmc(ScriptedDmcRequester::from_slice(&[
        ScriptedDmcEvent::reload(9, 0xc080),
    ]));
    let trace_reload = run_traced(&mut sys_reload, 25 * NTSC_CPU);
    let cycles_reload: Vec<u64> = trace_reload
        .grants
        .iter()
        .filter(|r| r.master == NES_MASTER_DMC_DMA)
        .map(|r| r.grant.edge / NTSC_CPU)
        .collect();
    assert_eq!(cycles_reload, vec![9, 10, 11, 12]);
    assert_eq!(
        tamper(&mut sys_reload, |m| m.dma.take_dmc_sample()),
        Some(DmcTransfer {
            address: 0xc080,
            byte: 0x7a,
            m2_cycle: 12,
        })
    );
}

#[test]
fn dmc_disable_abort_zero_stolen_vs_one_stolen_cycle() {
    // 1. 1-stolen-cycle abort: GET disable at cycle 8 (+2 -> end of cycle 9),
    //    Reload at PUT cycle 9 while CPU is reading -> 1 halt cycle stolen, then aborted.
    let nop_rom = make_nrom128_patched(&[0xea; 32], &[(0xc080, 0x33)], 0xc000, 0xc000);
    let mut sys_one = System::<Nes>::nes_power_on(NesConfig::ntsc(), &nop_rom, INSTANCE).unwrap();
    sys_one.attach_scripted_dmc(ScriptedDmcRequester::from_slice(&[
        ScriptedDmcEvent::disable(8),
        ScriptedDmcEvent::reload(9, 0xc080),
    ]));
    let trace_one = run_traced(&mut sys_one, 20 * NTSC_CPU);
    let dmc_one: Vec<u64> = trace_one
        .grants
        .iter()
        .filter(|r| r.master == NES_MASTER_DMC_DMA)
        .map(|r| r.grant.edge / NTSC_CPU)
        .collect();
    assert_eq!(dmc_one, vec![9]);
    assert_eq!(tamper(&mut sys_one, |m| m.dma.take_dmc_sample()), None);
    assert_eq!(sys_one.dma_state().dmc_phase, dma::DMC_IDLE);

    // 2. 0-stolen-cycle abort: same timing, but CPU executes `STA $00` whose Write lands on
    //    m2_cycle 9 -> halt denied on cycle 9 -> disable expires -> 0 cycles stolen.
    let write_code: &[u8] = &[
        0x85, 0x00, // $C000: STA $00 (cyc 7=F, 8=Op, 9=Write)
        0x4c, 0x02, 0xc0, // $C002: JMP $C002
    ];
    let write_rom = make_nrom128_patched(write_code, &[(0xc080, 0x33)], 0xc000, 0xc002);
    let mut sys_zero =
        System::<Nes>::nes_power_on(NesConfig::ntsc(), &write_rom, INSTANCE).unwrap();
    sys_zero.attach_scripted_dmc(ScriptedDmcRequester::from_slice(&[
        ScriptedDmcEvent::disable(8),
        ScriptedDmcEvent::reload(9, 0xc080),
    ]));
    let trace_zero = run_traced(&mut sys_zero, 20 * NTSC_CPU);
    assert!(
        trace_zero
            .grants
            .iter()
            .all(|r| r.master != NES_MASTER_DMC_DMA)
    );
    assert_eq!(tamper(&mut sys_zero, |m| m.dma.take_dmc_sample()), None);
    assert_eq!(sys_zero.dma_state().dmc_phase, dma::DMC_IDLE);

    // 3. Real CPU `STA $4015` (#$00) on PUT m2_cycle 12 (+3 -> expires at end of PUT 14)
    //    aborts a Reload arriving at PUT m2_cycle 14 after 1 halt cycle.
    let sta_4015_code: &[u8] = &[
        0xa9, 0x00, // $C000: LDA #$00 (cyc 7, 8)
        0x8d, 0x15, 0x40, // $C002: STA $4015 (cyc 9, 10, 11, 12=Write)
        0xea, 0xea, 0xea, // NOPs (reads on 13, 14, ...)
        0x4c, 0x05, 0xc0, // JMP $C005
    ];
    let sta_rom = make_nrom128_patched(sta_4015_code, &[(0xc080, 0x33)], 0xc000, 0xc005);
    let mut cfg = NesConfig::ntsc();
    cfg.initial_put_phase = true; // m2_cycle 12 is PUT -> disable_delay = 3 (expires end of 14)
    let mut sys_put_dis = System::<Nes>::nes_power_on(cfg, &sta_rom, INSTANCE).unwrap();
    sys_put_dis.attach_scripted_dmc(ScriptedDmcRequester::from_slice(&[
        ScriptedDmcEvent::reload(14, 0xc080),
    ]));
    let trace_put_dis = run_traced(&mut sys_put_dis, 25 * NTSC_CPU);
    let dmc_put_dis: Vec<u64> = trace_put_dis
        .grants
        .iter()
        .filter(|r| r.master == NES_MASTER_DMC_DMA)
        .map(|r| r.grant.edge / NTSC_CPU)
        .collect();
    assert_eq!(dmc_put_dis, vec![14]);
    assert_eq!(tamper(&mut sys_put_dis, |m| m.dma.take_dmc_sample()), None);
}

#[test]
fn dmc_over_oam_priority_normal_plus2_penultimate_plus1_final_plus3() {
    // Same OAM DMA program as alignment test:
    // initial_put_phase = false -> OAM Halt on 13 (PUT), Write 10 on 35 (PUT),
    // Write 254 (penultimate) on 523 (PUT), Write 255 (final) on 525 (PUT).
    let code: &[u8] = &[
        0xa9, 0x02, // LDA #$02
        0x8d, 0x14, 0x40, // STA $4014
        0xa9, 0x99, // LDA #$99
        0x85, 0x00, // STA $00
        0x4c, 0x09, 0xc0, // JMP $C009
    ];
    let rom = make_nrom128_patched(code, &[(0xc080, 0x3c)], 0xc000, 0xc009);

    for (reload_cycle, expected_total_dma, expected_dmc_get) in [
        (35u64, 513usize + 2, 38u64),   // Normal mid-OAM overlap: +2 cycles
        (523u64, 513usize + 1, 526u64), // Penultimate OAM PUT: +1 cycle
        (525u64, 513usize + 3, 528u64), // Final OAM PUT: +3 cycles
    ] {
        let mut sys = System::<Nes>::nes_power_on(NesConfig::ntsc(), &rom, INSTANCE).unwrap();
        fill_wram_page(&mut sys, 0x02);
        sys.attach_scripted_dmc(ScriptedDmcRequester::from_slice(&[
            ScriptedDmcEvent::reload(reload_cycle, 0xc080),
        ]));

        let trace = run_traced(&mut sys, 560 * NTSC_CPU);
        let total_dma = trace
            .grants
            .iter()
            .filter(|r| r.master != NES_MASTER_CPU)
            .count();
        assert_eq!(
            total_dma, expected_total_dma,
            "reload_cycle={reload_cycle} expected {expected_total_dma} DMA cycles"
        );
        assert_eq!(
            tamper(&mut sys, |m| m.dma.take_dmc_sample()),
            Some(DmcTransfer {
                address: 0xc080,
                byte: 0x3c,
                m2_cycle: expected_dmc_get,
            })
        );
        assert_eq!(sys.peek_cpu(0x0000), 0x99);
        assert_oam_matches_pattern(&sys);
    }
}

#[test]
fn open_bus_4015_internal_preservation_and_oam_4000_outside_window() {
    // 1. Repeated $4015 reads during DMC halt/dummy acknowledge Frame IRQ without
    //    mutating external open_bus; external DMC GET read ($C080 = $77) DOES update open_bus.
    let code_4015: &[u8] = &[
        0xad, 0x15, 0x40, // $C000: LDA $4015 (cyc 7=F, 8=OpLo, 9=OpHi, 10=Read $4015)
        0x85, 0x00, // $C003: STA $00
        0x4c, 0x05, 0xc0, // $C005: JMP $C005
    ];
    let rom_4015 = make_nrom128_patched(code_4015, &[(0xc080, 0x77)], 0xc000, 0xc005);
    let mut sys = System::<Nes>::nes_power_on(NesConfig::ntsc(), &rom_4015, INSTANCE).unwrap();
    sys.attach_scripted_dmc(ScriptedDmcRequester::from_slice(&[
        ScriptedDmcEvent::reload(10, 0xc080),
    ]));

    // Advance to right before m2_cycle 10 (after OpHi read at cycle 9).
    run_to(&mut sys, 10 * NTSC_CPU);
    tamper(&mut sys, |m| m.apu.flags |= 0x0c); // assert Frame IRQ flag + line
    tamper(&mut sys, |m| m.board.open_bus = 0x2a); // bit 5 = 1, distinct sentinel

    // Execute Halt (cycle 10, GET) and Dummy (cycle 11, PUT): repeated $4015 reads.
    run_to(&mut sys, 12 * NTSC_CPU);
    assert!(!sys.machine().apu.irq_asserted());
    assert_eq!(sys.machine().board.open_bus, 0x2a);

    // Execute DMC GET (cycle 12, GET from $C080 = $77): updates external open_bus to $77.
    run_to(&mut sys, 13 * NTSC_CPU);
    assert_eq!(sys.machine().board.open_bus, 0x77);

    // Execute released CPU `LDA $4015` (cycle 13) through its completion edge at 14 * NTSC_CPU
    // (+1 tick, before cycle 14's effect edge): sees bit 5 from $77 ($20), and leaves external
    // open_bus unchanged during the $4015 read.
    run_to(&mut sys, 14 * NTSC_CPU + 1);
    assert_eq!(sys.registers().a & 0x20, 0x20);
    assert_eq!(sys.machine().board.open_bus, 0x77);

    // 2. OAM DMA reading page $40 while held CPU is outside $4000-$401F ($C005)
    //    must NOT select $4015/$4016/$4017 and returns external open_bus.
    let oam_40_code: &[u8] = &[
        0xa9, 0x40, // LDA #$40
        0x8d, 0x14, 0x40, // STA $4014
        0x4c, 0x05, 0xc0, // $C005: JMP $C005 (opcode $4C held during OAM DMA)
    ];
    let oam_40_rom = make_nrom128_patched(oam_40_code, &[], 0xc000, 0xc005);
    let mut sys_oam =
        System::<Nes>::nes_power_on(NesConfig::ntsc(), &oam_40_rom, INSTANCE).unwrap();
    run_to(&mut sys_oam, 12 * NTSC_CPU);
    tamper(&mut sys_oam, |m| m.apu.flags |= 0x0c); // assert Frame IRQ
    tamper(&mut sys_oam, |m| m.joy.shift = [0x01, 0x01]);
    tamper(&mut sys_oam, |m| m.joy.shifts_done = [0, 0]);
    run_to(&mut sys_oam, 540 * NTSC_CPU);

    assert!(sys_oam.machine().apu.irq_asserted());
    assert_eq!(sys_oam.machine().joy.shifts_done, [0, 0]);
    // Halt repeated read of $C005 loaded opcode $4C onto open_bus; OAM read of $4015
    // outside split-decode window returns open_bus ($4C), not APU status.
    assert_eq!(sys_oam.peek_oam(0x15), 0x4c);
}

#[test]
fn repeated_read_strobes_on_2002_2007_4015_4016_4017() {
    // 1. $2002 repeated read clears VBlank + w before final CPU read.
    let code_2002: &[u8] = &[
        0xad, 0x02, 0x20, // LDA $2002 (cyc 7..=10)
        0x85, 0x00, // STA $00
        0x4c, 0x05, 0xc0, // JMP $C005
    ];
    let rom_2002 = make_nrom128_patched(code_2002, &[(0xc080, 0x11)], 0xc000, 0xc005);

    // Control without DMA sees VBlank = 1.
    let mut ctrl_2002 =
        System::<Nes>::nes_power_on(NesConfig::ntsc(), &rom_2002, INSTANCE).unwrap();
    run_to(&mut ctrl_2002, 9 * NTSC_CPU);
    tamper(&mut ctrl_2002, |m| m.ppu.state.flags = 0x03); // VBlank + w
    run_to(&mut ctrl_2002, 20 * NTSC_CPU);
    assert_eq!(ctrl_2002.peek_cpu(0x0000) & 0x80, 0x80);

    // With DMC DMA holding cycle 10, Halt read clears VBlank so CPU sees 0.
    let mut dma_2002 = System::<Nes>::nes_power_on(NesConfig::ntsc(), &rom_2002, INSTANCE).unwrap();
    dma_2002.attach_scripted_dmc(ScriptedDmcRequester::from_slice(&[
        ScriptedDmcEvent::reload(10, 0xc080),
    ]));
    run_to(&mut dma_2002, 9 * NTSC_CPU);
    tamper(&mut dma_2002, |m| m.ppu.state.flags = 0x03); // VBlank + w
    run_to(&mut dma_2002, 25 * NTSC_CPU);
    assert_eq!(dma_2002.peek_cpu(0x0000) & 0x80, 0x00);
    assert!(!dma_2002.machine().ppu.state.write_toggle());

    // 2. $2007 repeated read with 6-dot suppression on 4-cycle PUT-halted DMC reload:
    //    Halt (10) accepted, Dummy (11, +3 dots) suppressed, Align (12, +6 dots) accepted,
    //    DMC GET (13) non-$2007, CPU read (14, +12 dots) accepted -> v advances by 3.
    let code_2007: &[u8] = &[
        0xad, 0x07, 0x20, // LDA $2007 (cyc 7..=10)
        0x85, 0x00, // STA $00
        0x4c, 0x05, 0xc0, // JMP $C005
    ];
    let rom_2007 = make_nrom128_patched(code_2007, &[(0xc080, 0x22)], 0xc000, 0xc005);
    let mut cfg_put = NesConfig::ntsc();
    cfg_put.initial_put_phase = true; // m2_cycle 10 is PUT (4-cycle P/G/P/G reload)
    let mut sys_2007 = System::<Nes>::nes_power_on(cfg_put, &rom_2007, INSTANCE).unwrap();
    sys_2007.attach_scripted_dmc(ScriptedDmcRequester::from_slice(&[
        ScriptedDmcEvent::reload(10, 0xc080),
    ]));
    run_to(&mut sys_2007, 9 * NTSC_CPU);
    tamper(&mut sys_2007, |m| m.ppu.state.flags = 0);
    tamper(&mut sys_2007, |m| m.ppu.state.v = 0x2000);
    tamper(&mut sys_2007, |m| m.ppu.state.read_buffer = 0x10);
    assert!(tamper(&mut sys_2007, |m| m
        .ppu
        .ciram
        .write(0, &[0x11, 0x22, 0x33, 0x44])));
    run_to(&mut sys_2007, 25 * NTSC_CPU);
    assert_eq!(sys_2007.peek_cpu(0x0000), 0x22);
    assert_eq!(sys_2007.machine().ppu.state.read_buffer, 0x33);
    assert_eq!(sys_2007.machine().ppu.state.v, 0x2003);

    // 3. $4016 & $4017 repeated reads: NES-001 contiguous /OE (1 extra shift) vs
    //    FamicomRf per-cycle /OE (3 extra shifts) on 4-cycle PUT-halted DMC from $C080.
    for (addr_lo, port) in [(0x16u8, 0usize), (0x17u8, 1usize)] {
        let joy_code: &[u8] = &[
            0xad, addr_lo, 0x40, // LDA $4016 / $4017 (cyc 7..=10)
            0x85, 0x00, // STA $00
            0x4c, 0x05, 0xc0, // JMP $C005
        ];
        let joy_rom = make_nrom128_patched(joy_code, &[(0xc080, 0x00)], 0xc000, 0xc005);

        for (profile, expected_shifts, expected_bit) in [
            (NesConsoleProfile::Nes001, 2u8, 1u8), // 1 normal + 1 extra -> reads bit 1 (1)
            (NesConsoleProfile::FamicomRf, 4u8, 1u8), // 1 normal + 3 extra -> reads bit 3 (1)
        ] {
            let mut cfg = NesConfig::new(profile);
            cfg.initial_put_phase = true; // m2_cycle 10 is PUT
            let mut sys_joy = System::<Nes>::nes_power_on(cfg, &joy_rom, INSTANCE).unwrap();
            sys_joy.attach_scripted_dmc(ScriptedDmcRequester::from_slice(&[
                ScriptedDmcEvent::reload(10, 0xc080),
            ]));
            run_to(&mut sys_joy, 9 * NTSC_CPU);
            // Bit pattern 0b0000_1010: bit 0 = 0, bit 1 = 1, bit 2 = 0, bit 3 = 1.
            tamper(&mut sys_joy, |m| m.joy.shift = [0x0a, 0x0a]);
            tamper(&mut sys_joy, |m| m.joy.shifts_done = [0, 0]);
            run_to(&mut sys_joy, 25 * NTSC_CPU);
            assert_eq!(sys_joy.peek_cpu(0x0000) & 0x01, expected_bit);
            assert_eq!(sys_joy.machine().joy.shifts_done[port], expected_shifts);
        }
    }
}

#[test]
fn split_decode_4016_c016_and_merge_witness_plus_c017_and_c015() {
    // Program at $C000: LDA $4016; STA $00; JMP $C005.
    // ROM patches at $C015 = $FF, $C016 = $AB, $C017 = $CD.
    let code: &[u8] = &[
        0xad, 0x16, 0x40, // LDA $4016 (cyc 7..=10)
        0x85, 0x00, // STA $00
        0x4c, 0x05, 0xc0, // JMP $C005
    ];
    let rom = make_nrom128_patched(
        code,
        &[(0xc015, 0xff), (0xc016, 0xab), (0xc017, 0xcd)],
        0xc000,
        0xc005,
    );

    // 1. NES-001: PUT halt on $4016 + DMC GET from $C016 -> 0 extra shifts,
    //    AND-merge on driven bits ($1F) while retaining external ROM bits ($E0).
    let mut cfg_nes = NesConfig::new(NesConsoleProfile::Nes001);
    cfg_nes.initial_put_phase = true; // m2_cycle 10 is PUT -> DMC GET at 13
    let mut sys_nes = System::<Nes>::nes_power_on(cfg_nes, &rom, INSTANCE).unwrap();
    sys_nes.attach_scripted_dmc(ScriptedDmcRequester::from_slice(&[
        ScriptedDmcEvent::reload(10, 0xc016),
    ]));
    run_to(&mut sys_nes, 9 * NTSC_CPU);
    // Bit 0 = 1 (A pressed), bit 1..4 = 0.
    tamper(&mut sys_nes, |m| m.joy.shift = [JoyButton::A as u8, 0x00]);
    tamper(&mut sys_nes, |m| m.joy.shifts_done = [0, 0]);
    run_to(&mut sys_nes, 25 * NTSC_CPU);

    assert_eq!(sys_nes.machine().joy.shifts_done[0], 1); // 0 extra shifts!
    assert_eq!(sys_nes.peek_cpu(0x0000) & 0x01, 1); // CPU still read A!
    // ROM $C016 = 0xAB (1010_1011), controller drives 0x01 on 0x1F -> (0xAB & 0xE0) | (0x01 & 0x0B) = 0xA1.
    assert_eq!(
        tamper(&mut sys_nes, |m| m.dma.take_dmc_sample()),
        Some(DmcTransfer {
            address: 0xc016,
            byte: 0xa1,
            m2_cycle: 13,
        })
    );

    // Verify controller bit 0 = 0 pulls ROM bit 0 low via AND-merge (0xAB -> 0xA0).
    let mut sys_nes_low = System::<Nes>::nes_power_on(cfg_nes, &rom, INSTANCE).unwrap();
    sys_nes_low.attach_scripted_dmc(ScriptedDmcRequester::from_slice(&[
        ScriptedDmcEvent::reload(10, 0xc016),
    ]));
    run_to(&mut sys_nes_low, 9 * NTSC_CPU);
    tamper(&mut sys_nes_low, |m| m.joy.shift = [0x00, 0x00]);
    tamper(&mut sys_nes_low, |m| m.joy.shifts_done = [0, 0]);
    run_to(&mut sys_nes_low, 25 * NTSC_CPU);
    assert_eq!(
        tamper(&mut sys_nes_low, |m| m.dma.take_dmc_sample()),
        Some(DmcTransfer {
            address: 0xc016,
            byte: 0xa0,
            m2_cycle: 13,
        })
    );

    // 2. FamicomRf: PUT halt on $4016 + DMC GET from $C016 -> 4 extra shifts (5 clocks total).
    let mut cfg_fc = NesConfig::new(NesConsoleProfile::FamicomRf);
    cfg_fc.initial_put_phase = true;
    let mut sys_fc = System::<Nes>::nes_power_on(cfg_fc, &rom, INSTANCE).unwrap();
    sys_fc.attach_scripted_dmc(ScriptedDmcRequester::from_slice(&[
        ScriptedDmcEvent::reload(10, 0xc016),
    ]));
    run_to(&mut sys_fc, 9 * NTSC_CPU);
    tamper(&mut sys_fc, |m| m.joy.shift = [JoyButton::Up as u8, 0x00]); // bit 4 = 1
    tamper(&mut sys_fc, |m| m.joy.shifts_done = [0, 0]);
    run_to(&mut sys_fc, 25 * NTSC_CPU);
    assert_eq!(sys_fc.machine().joy.shifts_done[0], 5);
    assert_eq!(sys_fc.peek_cpu(0x0000) & 0x01, 1); // CPU read bit 4 (Up)

    // 3. NES-001: PUT halt on $4016 + DMC GET from $C017 -> 1 extra clock on port 2 + 1 extra on port 1.
    let mut sys_c017 = System::<Nes>::nes_power_on(cfg_nes, &rom, INSTANCE).unwrap();
    sys_c017.attach_scripted_dmc(ScriptedDmcRequester::from_slice(&[
        ScriptedDmcEvent::reload(10, 0xc017),
    ]));
    run_to(&mut sys_c017, 9 * NTSC_CPU);
    tamper(&mut sys_c017, |m| {
        m.joy.shift = [JoyButton::B as u8, JoyButton::A as u8];
    });
    tamper(&mut sys_c017, |m| m.joy.shifts_done = [0, 0]);
    run_to(&mut sys_c017, 25 * NTSC_CPU);
    assert_eq!(sys_c017.machine().joy.shifts_done[0], 2);
    assert_eq!(sys_c017.machine().joy.shifts_done[1], 1);
    assert_eq!(sys_c017.peek_cpu(0x0000) & 0x01, 1); // shifted to B on port 1
    // ROM $C017 = 0xCD (1100_1101), port 2 drives 0x01 on 0x1F -> 0xC1.
    assert_eq!(
        tamper(&mut sys_c017, |m| m.dma.take_dmc_sample()),
        Some(DmcTransfer {
            address: 0xc017,
            byte: 0xc1,
            m2_cycle: 13,
        })
    );

    // 4. NES-001: PUT halt on $4016 + DMC GET from $C015 -> selects internal $4015,
    //    delivers APU status to DMC, and acknowledges Frame IRQ.
    let mut sys_c015 = System::<Nes>::nes_power_on(cfg_nes, &rom, INSTANCE).unwrap();
    sys_c015.attach_scripted_dmc(ScriptedDmcRequester::from_slice(&[
        ScriptedDmcEvent::reload(10, 0xc015),
    ]));
    run_to(&mut sys_c015, 9 * NTSC_CPU);
    tamper(&mut sys_c015, |m| m.apu.flags |= 0x0c); // Frame IRQ asserted
    tamper(&mut sys_c015, |m| m.apu.length_counter[0] = 10); // Pulse 1 active (bit 0)
    run_to(&mut sys_c015, 25 * NTSC_CPU);
    assert!(!sys_c015.machine().apu.irq_asserted());
    // External read of $C015 ($FF) sets open_bus bit 5 = 1, so APU status = 0x40 | 0x20 | 0x01 = 0x61.
    assert_eq!(
        tamper(&mut sys_c015, |m| m.dma.take_dmc_sample()),
        Some(DmcTransfer {
            address: 0xc015,
            byte: 0x61,
            m2_cycle: 13,
        })
    );
}

#[test]
fn pal_rp2a07_logical_sync_gating_and_dma_get_controller_suppression() {
    // 1. On PAL RP2A07, DMC Reload arriving on `LDA $4016`'s DataRead (m2_cycle 10,
    //    logical_sync == false) must NOT halt until the next opcode fetch (m2_cycle 11).
    let code: &[u8] = &[
        0xad, 0x16, 0x40, // $C000: LDA $4016 (7=F, 8=OpLo, 9=OpHi, 10=DataRead)
        0x85, 0x00, // $C003: STA $00 (11=F [logical_sync=true!])
        0x4c, 0x05, 0xc0, // $C005: JMP $C005
    ];
    let rom = make_nrom128_patched(code, &[(0xc016, 0xab), (0xc080, 0x66)], 0xc000, 0xc005);
    let mut sys = System::<Nes>::nes_power_on(NesConfig::pal(), &rom, INSTANCE).unwrap();
    sys.attach_scripted_dmc(ScriptedDmcRequester::from_slice(&[
        ScriptedDmcEvent::reload(10, 0xc080),
    ]));
    run_to(&mut sys, 9 * PAL_CPU);
    tamper(&mut sys, |m| m.joy.shift = [JoyButton::A as u8, 0x00]);
    tamper(&mut sys, |m| m.joy.shifts_done = [0, 0]);

    let trace = run_traced(&mut sys, 25 * PAL_CPU);
    let dmc_cycles: Vec<u64> = trace
        .grants
        .iter()
        .filter(|r| r.master == NES_MASTER_DMC_DMA)
        .map(|r| r.grant.edge / PAL_CPU)
        .collect();
    // Cycle 10 ($4016 data read) skipped; halt begins at cycle 11 (PUT opcode fetch -> 11, 12, 13, 14).
    assert_eq!(dmc_cycles, vec![11, 12, 13, 14]);
    assert_eq!(sys.machine().joy.shifts_done[0], 1); // zero extra shifts!
    assert_eq!(sys.peek_cpu(0x0000) & 0x01, 1);

    // 2. PAL DMA-get controller suppression: directly execute DMC GET from $C016
    //    while held_addr == $4016 on PalNes -> controller clock suppressed, raw ROM byte returned.
    let mut pal_sys = System::<Nes>::nes_power_on(NesConfig::pal(), &rom, INSTANCE).unwrap();
    tamper(&mut pal_sys, |m| m.joy.shift = [0x00, 0x00]);
    tamper(&mut pal_sys, |m| m.joy.shifts_done = [0, 0]);

    let mut arbiter = DmaArbiter::cold();
    arbiter.state.dmc_phase = dma::DMC_READY;
    arbiter.state.dmc_addr = 0xc016;
    arbiter.state.held_addr = 0x4016;

    let outcome = tamper(&mut pal_sys, |m| {
        let mut ctx = DmaBusContext {
            expansion: [0; 2],
            profile: NesConsoleProfile::PalNes,
            is_put: false, // GET cycle
            at: 20 * PAL_CPU,
            m2_cycle: 20,
            wram: &m.wram,
            ppu: &mut m.ppu,
            apu: &mut m.apu,
            joy: &mut m.joy,
            cart: &mut m.cart,
            open_bus: &mut m.board.open_bus,
            last_audio_strobe: None,
        };
        let (outcome, _, cycle_oe) = arbiter.step_effect(&mut ctx);
        arbiter.finish_cycle_oe(&mut m.joy, NesConsoleProfile::PalNes, cycle_oe);
        outcome
    });
    assert_eq!(
        outcome,
        DmaStepOutcome::DmcRead(DmcTransfer {
            address: 0xc016,
            byte: 0xab,
            m2_cycle: 20,
        })
    );
    assert_eq!(pal_sys.machine().joy.shifts_done[0], 0);
}

#[test]
fn shx_held_dummy_refreshes_pin_address_and_drops_high_byte_mask() {
    // $C000: LDX #$0F     (cyc 7, 8)
    // $C002: LDY #$10     (cyc 9, 10)
    // $C004: SHX $02F5,Y  (opcode $9E; cyc 11=F, 12=OpLo, 13=OpHi, 14=IndexDummy, 15=Store)
    //        base=$02F5, Y=$10 -> effective=$0305 (page cross!), wrong_page=$0205,
    //        H = $02 + 1 = $03, masked = $0F & $03 = $03, unmasked = $0F.
    // $C007: JMP $C007
    let code: &[u8] = &[
        0xa2, 0x0f, // LDX #$0F
        0xa0, 0x10, // LDY #$10
        0x9e, 0xf5, 0x02, // SHX $02F5,Y
        0x4c, 0x07, 0xc0, // JMP $C007
    ];
    let rom = make_nrom128_patched(code, &[(0xc080, 0x44)], 0xc000, 0xc007);

    // 1. Baseline (no DMA hold): writes masked value $03 to $0305.
    let mut base = System::<Nes>::nes_power_on(NesConfig::ntsc(), &rom, INSTANCE).unwrap();
    run_to(&mut base, 25 * NTSC_CPU);
    assert_eq!(base.peek_cpu(0x0305), 0x03);

    // 2. t-1 (DMA holds OpHi cycle 13, NOT IndexDummy): still writes masked value $03.
    let mut hold_op = System::<Nes>::nes_power_on(NesConfig::ntsc(), &rom, INSTANCE).unwrap();
    hold_op.attach_scripted_dmc(ScriptedDmcRequester::from_slice(&[
        ScriptedDmcEvent::reload(13, 0xc080),
    ]));
    run_to(&mut hold_op, 30 * NTSC_CPU);
    assert_eq!(hold_op.peek_cpu(0x0305), 0x03);

    // 3. t (DMA holds IndexDummy cycle 14, GET -> Halt=14, Dummy=15, DMC GET=16,
    //    CPU release IndexDummy=17, Store=18):
    //    Halt drives initial $0205, Dummy drives refreshed $0305, Store writes unmasked $0F!
    let mut hold_dummy = System::<Nes>::nes_power_on(NesConfig::ntsc(), &rom, INSTANCE).unwrap();
    hold_dummy.attach_scripted_dmc(ScriptedDmcRequester::from_slice(&[
        ScriptedDmcEvent::reload(14, 0xc080),
    ]));
    let trace = run_traced(&mut hold_dummy, 30 * NTSC_CPU);
    assert_eq!(hold_dummy.peek_cpu(0x0305), 0x0f);

    let dmc_cycles: Vec<(u64, u32)> = trace
        .cycles
        .iter()
        .filter(|c| c.master == NES_MASTER_DMC_DMA)
        .map(|c| (c.grant / NTSC_CPU, c.addr))
        .collect();
    assert_eq!(dmc_cycles, vec![(14, 0x0205), (15, 0x0305), (16, 0xc080)]);
}

#[test]
fn split_restore_mid_oam_and_mid_dmc_dma_matches_uninterrupted_digests() {
    let code: &[u8] = &[
        0xa9, 0x02, // LDA #$02
        0x8d, 0x14, 0x40, // STA $4014 (OAM DMA starts at m2_cycle 13)
        0xa9, 0x77, // LDA #$77
        0x85, 0x00, // STA $00
        0x4c, 0x09, 0xc0, // JMP $C009
    ];
    let rom = make_nrom128_patched(code, &[(0xc080, 0x3c), (0xc090, 0x5a)], 0xc000, 0xc009);
    let script = &[
        ScriptedDmcEvent::reload(35, 0xc080), // mid-OAM overlap (+2 cyc, DMC GET at 38)
        ScriptedDmcEvent::load(100, 0xc090),  // load countdown mid-OAM (+4 -> halt 104, GET 106)
    ];
    let target = 560 * NTSC_CPU;

    // Uninterrupted Play baseline.
    let mut baseline = System::<Nes>::nes_power_on(NesConfig::ntsc(), &rom, INSTANCE).unwrap();
    fill_wram_page(&mut baseline, 0x02);
    baseline.attach_scripted_dmc(ScriptedDmcRequester::from_slice(script));
    run_to(&mut baseline, target);
    let (mut bs, mut bc) = baseline.hash_tools();
    let base_hash = baseline.state_hash(&mut bs, &mut bc).unwrap();
    let base_digest = baseline.nes_capture_core1_snapshot().unwrap().digest();
    assert_eq!(baseline.peek_cpu(0x0000), 0x77);
    assert_oam_matches_pattern(&baseline);

    // Play vs Inspect equivalence (and verify BusGrant reservations cover CPU, OAM, DMC).
    let mut observed = System::<Nes>::nes_power_on(NesConfig::ntsc(), &rom, INSTANCE).unwrap();
    fill_wram_page(&mut observed, 0x02);
    observed.attach_scripted_dmc(ScriptedDmcRequester::from_slice(script));
    let obs_trace = run_traced(&mut observed, target);
    let (mut os, mut oc) = observed.hash_tools();
    assert_eq!(observed.state_hash(&mut os, &mut oc).unwrap(), base_hash);
    assert!(obs_trace.grants.iter().any(|r| r.master == NES_MASTER_CPU));
    assert!(
        obs_trace
            .grants
            .iter()
            .any(|r| r.master == NES_MASTER_OAM_DMA)
    );
    assert!(
        obs_trace
            .grants
            .iter()
            .any(|r| r.master == NES_MASTER_DMC_DMA)
    );

    // Split/restore across four mid-DMA and sub-cycle cuts:
    // 1. Mid-OAM before φ2 sample (cycle 20 + 5)
    // 2. Mid-OAM between φ2 sample and M2 effect (cycle 20 + 17)
    // 3. Mid-DMC-over-OAM GET between sample and effect (cycle 38 + 18)
    // 4. Mid-DMC Load countdown during OAM (cycle 101 + 10)
    for split in [
        20 * NTSC_CPU + 5,
        20 * NTSC_CPU + 17,
        38 * NTSC_CPU + 18,
        101 * NTSC_CPU + 10,
    ] {
        let mut split_sys = System::<Nes>::nes_power_on(NesConfig::ntsc(), &rom, INSTANCE).unwrap();
        fill_wram_page(&mut split_sys, 0x02);
        split_sys.attach_scripted_dmc(ScriptedDmcRequester::from_slice(script));
        run_to(&mut split_sys, split);

        let snap = split_sys.nes_capture_core1_snapshot().unwrap();
        let encoded = snap.encode();
        let decoded = Core1Snapshot::decode(&encoded).unwrap();
        assert_eq!(snap.digest(), decoded.digest());

        let mut restored = System::<Nes>::nes_power_on(NesConfig::ntsc(), &rom, INSTANCE).unwrap();
        restored.attach_scripted_dmc(ScriptedDmcRequester::from_slice(script));
        restored.nes_restore_core1_snapshot(&decoded).unwrap();
        run_to(&mut restored, target);

        let (mut rs, mut rc) = restored.hash_tools();
        assert_eq!(
            restored.state_hash(&mut rs, &mut rc).unwrap(),
            base_hash,
            "state_hash diverged at split={split}"
        );
        assert_eq!(
            restored.nes_capture_core1_snapshot().unwrap().digest(),
            base_digest,
            "Core1Snapshot digest diverged at split={split}"
        );
    }
}
