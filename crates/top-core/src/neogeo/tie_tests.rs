// SPDX-License-Identifier: MPL-2.0
//! ADR-0021 "What happens at one tick", one witness per row the first cut can
//! reach. Card, calendar and slot-switch rows belong to later cuts; this file
//! records that instead of inventing those devices.
//!
//! A row's sample is fixed and the other event moves across t−1, t and t+1.
//! Where a one-tick gap is not a legal CPU edge, the nearest legal edge is
//! used and the test says so.

use super::tests::{BOARDS, at, boot, boot_with, firmware, run};
use super::{
    Board, Cartridge, Firmware, Input, MAIN, NeoGeo, NeoGeoDebugMemory, SOUND, System, bus,
    ipl_receiver, main_cpu,
};
use crate::Resource;
use alloc::vec;
use core::num::NonZeroU64;
use top_bus::{CycleKind, CycleReq, CycleStatus, Size, Transaction};
use top_m68000::{M68000, Registers};
use top_time::Time;

fn tick(board: Board) -> u64 {
    let grid = board.grid();
    // The Z80 period is three 68000 clocks on both grids, so four Z80 clocks
    // is a legal effect edge for either CPU.
    4 * u64::from(grid.z80().get())
}

fn arm(sys: &mut System<NeoGeo>) {
    // Park both CPUs past the window. Deadlines and planted effects still run.
    sys.machine.sys.main.delay_execution(u32::MAX);
    let far = 1_u64 << 62;
    sys.machine.sys.sound.resume_suspended(far);
}

fn req(
    board: Board,
    master: u8,
    kind: CycleKind,
    addr: u32,
    size: Size,
    data: u32,
    at: u64,
) -> CycleReq {
    let grid = board.grid();
    let mut cycle = CycleReq {
        master,
        seq: 1,
        kind,
        addr,
        size,
        data,
        request: Time {
            domain: board.domain(),
            edge: at,
        },
        fc: 5,
        refresh: None,
        extra_clocks: 0,
    };
    let (timing, _) = bus::cycle_timing(grid, &cycle);
    let effect = timing.effect.expect("the cycle has an end");
    let shift = effect - timing.grant;
    assert!(at >= shift, "effect {at} cannot hold a {shift}-tick cycle");
    cycle.request.edge = at - shift;
    let (timing, _) = bus::cycle_timing(grid, &cycle);
    assert_eq!(timing.effect, Some(at));
    cycle
}

fn plant(sys: &mut System<NeoGeo>, cycle: CycleReq) {
    let grid = sys.neogeo_board().grid();
    let (timing, clocks) = bus::cycle_timing(grid, &cycle);
    let index = usize::from(cycle.master);
    let record = &mut sys.machine.sys.controls.records[index];
    *record = Transaction::posted(cycle);
    let target = if cycle.master == MAIN {
        Resource::Main
    } else {
        Resource::Sound
    } as u16;
    assert!(record.grant(target, timing, clocks));
}

fn go(sys: &mut System<NeoGeo>, edge: u64) {
    run(sys, edge);
}

fn retire(sys: &mut System<NeoGeo>, master: u8) -> u32 {
    sys.machine.sys.controls.records[usize::from(master)]
        .retire()
        .expect("the effect was committed")
        .data
}

fn set_vectors(sys: &mut System<NeoGeo>) {
    assert!(
        sys.machine
            .sys
            .controls
            .regs
            .latch
            .write(0x3a_0013)
            .is_some()
    );
    assert!(sys.machine.sys.controls.regs.latch.cartridge_vectors());
}

#[test]
fn a_power_on_unmapped_read_returns_the_initial_prefetch_word() {
    // U-2401: IRC is the power-on 0 until the first prefetch completes.
    // There is no 0xFFFF recursion guard.
    for board in BOARDS {
        let mut sys = boot(board);
        assert_eq!(sys.machine.sys.main.registers().irc, 0, "{board:?}");
        let word = req(
            board,
            MAIN,
            CycleKind::Read,
            0x36_0000,
            Size::Word,
            0,
            tick(board),
        );
        let (data, status) = sys.machine.sys.main_bus(&word, 0);
        assert_eq!((data, status), (0, CycleStatus::OpenBus), "{board:?}");
    }
}

#[test]
fn an_unmapped_read_returns_the_prefetch_word() {
    for board in BOARDS {
        let mut sys = boot(board);
        let mut regs = crate::md::initial_main();
        regs.irc = 0xbeef;
        sys.machine.sys.main = M68000::from_registers(main_cpu(board), regs, 0);
        let word = req(
            board,
            MAIN,
            CycleKind::Read,
            0x36_0000,
            Size::Word,
            0,
            tick(board),
        );
        let (data, status) = sys.machine.sys.main_bus(&word, 0);
        assert_eq!((data, status), (0xbeef, CycleStatus::OpenBus), "{board:?}");
        let even = req(
            board,
            MAIN,
            CycleKind::Read,
            0xe0_0000,
            Size::Byte,
            0,
            tick(board),
        );
        let (data, status) = sys.machine.sys.main_bus(&even, 0);
        assert_eq!((data, status), (0xbe, CycleStatus::OpenBus), "{board:?}");
        let odd = req(
            board,
            MAIN,
            CycleKind::Read,
            0x3c_0001,
            Size::Byte,
            0,
            tick(board),
        );
        let (data, status) = sys.machine.sys.main_bus(&odd, 0);
        assert_eq!(
            (data, status),
            (0xef, CycleStatus::OpenBus),
            "{board:?}: odd LSPC byte"
        );
        assert_eq!(sys.neogeo_debug_main_byte(0x36_0000), Some(0xbe));
        // An absent cartridge is filled with ones. It is not the prefetch word.
        let mut empty = System::neogeo_boot(board, firmware(board), None, NonZeroU64::MIN).unwrap();
        empty.machine.sys.main = M68000::from_registers(
            main_cpu(board),
            Registers {
                irc: 0xbeef,
                ..crate::md::initial_main()
            },
            0,
        );
        let program = req(
            board,
            MAIN,
            CycleKind::Read,
            0x100,
            Size::Byte,
            0,
            tick(board),
        );
        let (data, status) = empty.machine.sys.main_bus(&program, 0);
        assert_eq!((data, status), (0xff, CycleStatus::Ok), "{board:?}");
    }
}

#[test]
fn host_levels_are_visible_to_a_read_at_the_same_tick() {
    for board in BOARDS {
        let t = tick(board);
        let read = |sys: &mut System<NeoGeo>| {
            plant(
                sys,
                req(board, MAIN, CycleKind::Read, 0x30_0000, Size::Byte, 0, t),
            );
            arm(sys);
            go(sys, t + 1);
            u8::try_from(retire(sys, MAIN)).unwrap()
        };
        // Event at t−1 and at t: the host is applied before the 68000 effect.
        for when in [t - 1, t] {
            let mut sys = boot(board);
            sys.submit_neogeo(
                at(board, when),
                Input::Pad {
                    port: 0,
                    pressed: 0x01,
                },
            )
            .unwrap();
            assert_eq!(read(&mut sys), !0x01, "{board:?} event {when}");
        }
        // Event at t+1: the read at t still sees the old level.
        let mut sys = boot(board);
        sys.submit_neogeo(
            at(board, t + 1),
            Input::Pad {
                port: 0,
                pressed: 0x01,
            },
        )
        .unwrap();
        assert_eq!(read(&mut sys), 0xff, "{board:?}");
        // Coins, service and test use the same host step. One of each sticks
        // at its own tick on both boards.
        let mut sys = boot(board);
        sys.submit_neogeo(at(board, t), Input::Coins(0b0001))
            .unwrap();
        sys.submit_neogeo(at(board, t), Input::Service(true))
            .unwrap();
        sys.submit_neogeo(at(board, t), Input::Test(true)).unwrap();
        arm(&mut sys);
        go(&mut sys, t + 1);
        let inputs = sys.machine.sys.controls.regs.inputs;
        assert_eq!(inputs.coins, 0b0001, "{board:?}");
        assert!(inputs.service && inputs.test, "{board:?}");
    }
}

#[test]
fn a_vblank_at_t_is_pending_for_a_later_ipl_sample() {
    for board in BOARDS {
        let t = board.lspc_grid().vblank_slot();
        let mut sys = boot(board);
        sys.machine.sys.controls.regs.acknowledge(7);
        sys.machine
            .sys
            .controls
            .ipl
            .drive(&board.grid(), &ipl_receiver(board), 0, at(board, 0));
        arm(&mut sys);
        go(&mut sys, t + 1);
        let grid = board.grid();
        let recv = ipl_receiver(board);
        assert_eq!(
            sys.machine.sys.controls.ipl.sample(&grid, &recv, t).level,
            0,
            "{board:?}: the sample at t is the line from before t"
        );
        assert_eq!(
            sys.machine
                .sys
                .controls
                .ipl
                .sample(&grid, &recv, t + 1)
                .level,
            1,
            "{board:?}"
        );
        assert_eq!(sys.machine.sys.controls.regs.irq.level(), 1, "{board:?}");
    }
}

#[test]
fn an_acknowledge_at_t_drops_the_request_set_at_t() {
    for board in BOARDS {
        let t = board.lspc_grid().vblank_slot();
        let mut sys = boot(board);
        sys.machine.sys.controls.regs.acknowledge(7);
        plant(
            &mut sys,
            req(board, MAIN, CycleKind::Write, 0x3c_000c, Size::Word, 7, t),
        );
        arm(&mut sys);
        go(&mut sys, t + 1);
        assert_eq!(
            sys.machine.sys.controls.regs.irq.flops(),
            0,
            "{board:?}: VBlank set at t is cleared by the write at t"
        );
    }
}

#[test]
fn a_timer_reload_at_the_expiry_sees_the_old_count_then_the_new_one() {
    for board in BOARDS {
        let mut sys = boot(board);
        let video = &mut sys.machine.sys.memory.video;
        // Bit 4 enables the raster request, bit 5 reloads when the low word is written.
        video.port_write(6, 0x30, 0);
        video.port_write(8, 0, 0);
        video.port_write(10, 30, 0);
        let t = video.timer_deadline();
        assert!(t > tick(board), "{board:?}");
        plant(
            &mut sys,
            req(board, MAIN, CycleKind::Write, 0x3c_000a, Size::Word, 8, t),
        );
        arm(&mut sys);
        go(&mut sys, t + 1);
        assert_ne!(
            sys.machine.sys.memory.video.timer_deadline(),
            t,
            "{board:?}: the write after the dot step loaded a new count"
        );
        assert_ne!(
            sys.machine.sys.controls.regs.irq.flops() & top_neogeo::irq::RASTER,
            0,
            "{board:?}: the old expiry still requested the raster"
        );
    }
}

#[test]
fn a_watchdog_expiry_wins_over_a_kick_on_the_same_tick() {
    for board in BOARDS {
        let grid = board.grid();
        let t = grid.watchdog();
        let period = u64::from(grid.m68000().get());
        assert_eq!(t % period, 0, "{board:?}: the expiry is a 68000 edge");
        let mark = |sys: &mut System<NeoGeo>| {
            set_vectors(sys);
            assert!(sys.machine.sys.memory.ram[super::memory::WORK].set(0, 0x5a));
        };
        let vectors =
            |sys: &System<NeoGeo>| sys.machine.sys.controls.regs.latch.cartridge_vectors();
        let ram = |sys: &System<NeoGeo>| sys.machine.sys.memory.ram[super::memory::WORK].bytes()[0];

        let mut expired = boot(board);
        mark(&mut expired);
        arm(&mut expired);
        go(&mut expired, t + 1);
        assert!(!vectors(&expired) && ram(&expired) == 0x5a, "{board:?}");

        let mut same = boot(board);
        mark(&mut same);
        plant(
            &mut same,
            req(board, MAIN, CycleKind::Write, 0x30_0001, Size::Byte, 0, t),
        );
        arm(&mut same);
        go(&mut same, t + 1);
        assert!(
            !vectors(&same) && ram(&same) == 0x5a,
            "{board:?}: the kick at t does not postpone the expiry"
        );

        // t−1 is not a 68000 edge (the period is greater than one tick).
        // The previous legal edge is one clock before the expiry.
        let mut before = boot(board);
        mark(&mut before);
        plant(
            &mut before,
            req(
                board,
                MAIN,
                CycleKind::Write,
                0x30_0001,
                Size::Byte,
                0,
                t - period,
            ),
        );
        arm(&mut before);
        go(&mut before, t + 1);
        assert!(
            vectors(&before) && ram(&before) == 0x5a,
            "{board:?}: a kick on the previous edge postpones the expiry"
        );
    }
}

#[test]
fn a_host_reset_at_t_drops_the_68000_effect_at_t() {
    for board in BOARDS {
        let t = tick(board);
        let mut dropped = boot(board);
        assert!(dropped.machine.sys.memory.ram[super::memory::WORK].set(0, 0x11));
        dropped.submit_neogeo(at(board, t), Input::Reset).unwrap();
        plant(
            &mut dropped,
            req(
                board,
                MAIN,
                CycleKind::Write,
                0x10_0002,
                Size::Byte,
                0x22,
                t,
            ),
        );
        arm(&mut dropped);
        go(&mut dropped, t + 1);
        assert_eq!(
            dropped.machine.sys.memory.ram[super::memory::WORK].bytes()[2],
            0x11,
            "{board:?}: the write at t was cancelled"
        );

        let mut applied = boot(board);
        applied
            .submit_neogeo(at(board, t + 1), Input::Reset)
            .unwrap();
        plant(
            &mut applied,
            req(
                board,
                MAIN,
                CycleKind::Write,
                0x10_0002,
                Size::Byte,
                0x22,
                t,
            ),
        );
        arm(&mut applied);
        go(&mut applied, t + 1);
        assert_eq!(
            applied.machine.sys.memory.ram[super::memory::WORK].bytes()[2],
            0x22,
            "{board:?}: the write at t lands before a reset at t+1"
        );
    }
}

#[test]
fn the_z80_sees_a_command_posted_at_the_same_tick_and_not_its_own_reply() {
    for board in BOARDS {
        let t = tick(board);
        let mut sys = boot(board);
        plant(
            &mut sys,
            req(
                board,
                MAIN,
                CycleKind::Write,
                0x32_0000,
                Size::Byte,
                0x5a,
                t,
            ),
        );
        plant(
            &mut sys,
            req(board, SOUND, CycleKind::IoRead, 0, Size::Byte, 0, t),
        );
        arm(&mut sys);
        go(&mut sys, t + 1);
        assert_eq!(
            retire(&mut sys, SOUND),
            0x5a,
            "{board:?}: port 00 sees the command"
        );
        assert!(!sys.machine.sys.controls.regs.link.pending(), "{board:?}");

        let mut reply = boot(board);
        plant(
            &mut reply,
            req(board, SOUND, CycleKind::IoWrite, 0x0c, Size::Byte, 0x44, t),
        );
        plant(
            &mut reply,
            req(board, MAIN, CycleKind::Read, 0x32_0000, Size::Byte, 0, t),
        );
        arm(&mut reply);
        go(&mut reply, t + 1);
        assert_eq!(
            retire(&mut reply, MAIN),
            0,
            "{board:?}: the 68000 read at t is ordered first"
        );
        assert_eq!(reply.machine.sys.controls.regs.link.reply_byte(), 0x44);
        // A read that starts after t sees the reply.
        assert_eq!(reply.neogeo_debug_main_byte(0x32_0000), Some(0x44));
    }
}

#[test]
fn a_command_and_an_nmi_disable_inside_one_tick_are_never_sampled() {
    for board in BOARDS {
        let t = tick(board);
        let mut sys = boot(board);
        sys.machine.sys.controls.regs.link.enable_nmi(0);
        assert!(sys.machine.sys.controls.regs.link.nmi_enabled());
        arm(&mut sys);
        plant(
            &mut sys,
            req(board, MAIN, CycleKind::Write, 0x32_0000, Size::Byte, 1, t),
        );
        plant(
            &mut sys,
            req(board, SOUND, CycleKind::IoWrite, 0x18, Size::Byte, 0, t),
        );
        go(&mut sys, t + 1);
        let link = sys.machine.sys.controls.regs.link;
        assert!(!link.nmi_enabled() && link.pending(), "{board:?}");
        assert_eq!(
            link.nmi(t + 1),
            top_neogeo::link::NmiSample::default(),
            "{board:?}: asserted and dropped inside t"
        );
    }
}

#[test]
fn a_vector_or_bank_write_at_t_is_visible_to_a_read_that_starts_at_t() {
    for board in BOARDS {
        let t = tick(board);
        let mut sys = boot_with(board, false);
        // Cartridge program byte 1 is 0 in the fixture; the BIOS byte is 0x10.
        plant(
            &mut sys,
            req(board, MAIN, CycleKind::Write, 0x3a_0013, Size::Byte, 0, t),
        );
        arm(&mut sys);
        go(&mut sys, t + 1);
        assert_eq!(sys.neogeo_debug_main_byte(1), Some(0x00), "{board:?}");

        let mut later = boot_with(board, false);
        plant(
            &mut later,
            req(
                board,
                MAIN,
                CycleKind::Write,
                0x3a_0013,
                Size::Byte,
                0,
                t + u64::from(board.grid().m68000().get()),
            ),
        );
        arm(&mut later);
        go(&mut later, t + 1);
        assert_eq!(
            later.neogeo_debug_main_byte(1),
            Some(0x10),
            "{board:?}: a write after t leaves the read at t on the BIOS"
        );
    }
}

#[test]
fn a_p_bank_write_at_t_changes_the_window_for_the_next_read() {
    for board in BOARDS {
        let t = tick(board);
        let mut p = vec![0; 2 * top_cart::neogeo::MIB];
        p[0x10_0000] = 0x11;
        p[0x20_0000] = 0x22;
        let mut sys = System::neogeo_boot(
            board,
            firmware(board),
            Some(Cartridge {
                p: p.into_boxed_slice(),
                m1: vec![0x76; 0x100].into_boxed_slice(),
                ..Cartridge::default()
            }),
            NonZeroU64::MIN,
        )
        .unwrap();
        plant(
            &mut sys,
            req(board, MAIN, CycleKind::Write, 0x2f_fff0, Size::Word, 1, t),
        );
        arm(&mut sys);
        go(&mut sys, t + 1);
        assert_eq!(
            sys.neogeo_debug_main_byte(0x20_0000),
            Some(0x22),
            "{board:?}"
        );
    }
}

#[test]
fn a_z80_fetch_at_t_keeps_the_rom_source_from_before_the_latch_write() {
    for board in BOARDS {
        let t = tick(board);
        let mut sm1 = None;
        let mut sfix = None;
        if board.has_system_pair() {
            sm1 = Some(vec![0x11; 0x2_0000].into_boxed_slice());
            sfix = Some(vec![0; 0x2_0000].into_boxed_slice());
        }
        let base = firmware(board);
        let bios = base.bios().to_vec();
        let image = Firmware::new(
            board,
            bios.into_boxed_slice(),
            sm1,
            sfix,
            vec![0; 0x1_0000].into_boxed_slice(),
        )
        .unwrap();
        let mut sys = System::neogeo_boot(
            board,
            image,
            Some(Cartridge {
                m1: vec![0x22; 0x1_0000].into_boxed_slice(),
                ..Cartridge::default()
            }),
            NonZeroU64::MIN,
        )
        .unwrap();
        // Q5 set selects the cartridge. On the AES the source is already the cartridge.
        plant(
            &mut sys,
            req(board, MAIN, CycleKind::Write, 0x3a_001d, Size::Byte, 0, t),
        );
        plant(
            &mut sys,
            req(board, SOUND, CycleKind::Fetch, 0, Size::Byte, 0, t),
        );
        arm(&mut sys);
        go(&mut sys, t + 1);
        let fetched = u8::try_from(retire(&mut sys, SOUND)).unwrap();
        let expected = if board.has_system_pair() { 0x11 } else { 0x22 };
        assert_eq!(fetched, expected, "{board:?}");
        assert_eq!(
            sys.machine.sys.z80_peek(0),
            0x22,
            "{board:?}: a fetch granted after t sees the new source"
        );
    }
}

#[test]
fn a_palette_bank_write_at_the_sample_is_for_the_next_pixel() {
    for board in BOARDS {
        let t = board.lspc_grid().line_sample();
        let mut sys = boot(board);
        assert!(!sys.machine.sys.memory.video.bank());
        // Clear Q7: Geolith polarity selects palette bank 1.
        plant(
            &mut sys,
            req(board, MAIN, CycleKind::Write, 0x3a_000f, Size::Byte, 0, t),
        );
        arm(&mut sys);
        go(&mut sys, t + 1);
        assert!(
            sys.machine.sys.memory.video.bank(),
            "{board:?}: the bank changes at t for pixels after the sample"
        );
        // Shadow is the same latch step. Set Q0 and check it stuck after the sample.
        let mut shadow = boot(board);
        plant(
            &mut shadow,
            req(board, MAIN, CycleKind::Write, 0x3a_0011, Size::Byte, 0, t),
        );
        arm(&mut shadow);
        go(&mut shadow, t + 1);
        assert!(shadow.machine.sys.controls.regs.latch.shadow(), "{board:?}");
    }
}

#[test]
fn a_palette_write_at_the_line_sample_lands_after_the_sampler() {
    for board in BOARDS {
        let t = board.lspc_grid().line_sample();
        let mut plain = boot(board);
        arm(&mut plain);
        go(&mut plain, t + 1);
        let picture = plain.neogeo_video().digest();
        let mut written = boot(board);
        plant(
            &mut written,
            req(
                board,
                MAIN,
                CycleKind::Write,
                0x40_0000,
                Size::Word,
                0x0fff,
                t,
            ),
        );
        arm(&mut written);
        go(&mut written, t + 1);
        assert_eq!(
            written.neogeo_video().digest(),
            picture,
            "{board:?}: the sampler at t used the palette from before the write"
        );
        assert_ne!(
            written.neogeo_debug_memory(NeoGeoDebugMemory::Palette)[..2],
            [0, 0]
        );
    }
}

#[test]
fn a_ym_timer_flag_clears_on_a_write_at_the_overflow() {
    for board in BOARDS {
        let update = board.ym_clock().fm_period();
        let prepare = |sys: &mut System<NeoGeo>| {
            let chip = &mut sys.machine.sys.audio.chip;
            chip.write(4, 0x24);
            chip.write(5, 0xff);
            chip.write(4, 0x25);
            chip.write(5, 3);
            chip.write(4, 0x27);
            chip.write(5, 0x05);
        };
        let mut same = boot(board);
        prepare(&mut same);
        // Address then data would be two effects. The clear is one data write
        // after the address is already selected.
        same.machine.sys.audio.chip.write(4, 0x27);
        plant(
            &mut same,
            req(
                board,
                SOUND,
                CycleKind::IoWrite,
                5,
                Size::Byte,
                0x15,
                update,
            ),
        );
        arm(&mut same);
        go(&mut same, update + 1);
        assert!(
            !same.machine.sys.audio.chip.irq(),
            "{board:?}: overflow then clear inside t"
        );

        let mut after = boot(board);
        prepare(&mut after);
        arm(&mut after);
        go(&mut after, update + 1);
        assert!(
            after.machine.sys.audio.chip.irq(),
            "{board:?}: the clear at t+1 leaves the flag pending"
        );
    }
}

#[test]
fn an_output_deadline_at_the_cut_stays_pending() {
    for board in BOARDS {
        let period = board.grid().output_pair();
        let mut exclusive = boot(board);
        run(&mut exclusive, period);
        // Tick 0 emits the silent pair. The pair due at `period` is excluded.
        assert_eq!(exclusive.machine.sys.audio.mixer.index(), 1, "{board:?}");
        let mut included = boot(board);
        run(&mut included, period + 1);
        assert_eq!(included.machine.sys.audio.mixer.index(), 2, "{board:?}");
    }
}

#[test]
fn card_calendar_and_slot_rows_belong_to_later_cuts() {
    // I-NG-CARD1, I-NG-MVS1 and SLOTS1 own the card, uPD4990A and slot-switch
    // rows. This cut has none of those devices: the windows read the prefetch
    // word, which is the open-bus rule, not a stand-in for the missing chip.
    for board in BOARDS {
        let mut sys = boot(board);
        let mut regs = crate::md::initial_main();
        regs.irc = 0xabcd;
        sys.machine.sys.main = M68000::from_registers(main_cpu(board), regs, 0);
        for addr in [0x80_0000, 0xd0_0000] {
            let cycle = req(
                board,
                MAIN,
                CycleKind::Read,
                addr,
                Size::Word,
                0,
                tick(board),
            );
            let (data, status) = sys.machine.sys.main_bus(&cycle, 0);
            assert_eq!(
                (data, status),
                (0xabcd, CycleStatus::OpenBus),
                "{board:?} {addr:#x}"
            );
        }
    }
}
