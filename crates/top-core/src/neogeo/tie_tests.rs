// SPDX-License-Identifier: MPL-2.0
//! ADR-0021 "What happens at one tick", one witness per row the integrated
//! board can reach. Card and slot-switch rows belong to later cuts; this file
//! records that instead of inventing those devices.
//!
//! A row's sample is fixed and the other event moves across t−1, t and t+1.
//! Where a one-tick gap is not a legal CPU edge, the nearest legal edge is
//! used and the test says so.

mod backing;

use super::prelude::*;
use super::tests::{BOARDS, at, boot, boot_with, firmware, run, tamper};
use super::{
    Board, Cartridge, Firmware, Input, MAIN, NeoGeo, SOUND, System, bus, ipl_receiver, main_cpu,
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
    tamper(sys, |m| m.main.delay_execution(u32::MAX));
    let z80 = u64::from(sys.neogeo_board().grid().z80().get());
    let far = ((1_u64 << 60) / z80) * z80;
    tamper(sys, |m| m.sound.resume_suspended(far));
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
    tamper(sys, |m| {
        let record = &mut m.controls.records[index];
        *record = Transaction::posted(cycle);
        let target = if cycle.master == MAIN {
            Resource::Main
        } else {
            Resource::Sound
        } as u16;
        assert!(record.grant(target, timing, clocks));
    });
}

fn go(sys: &mut System<NeoGeo>, edge: u64) {
    run(sys, edge);
}

fn retire(sys: &mut System<NeoGeo>, master: u8) -> u32 {
    tamper(sys, |m| m.controls.records[usize::from(master)].retire())
        .expect("the effect was committed")
        .data
}

fn set_vectors(sys: &mut System<NeoGeo>) {
    assert!(tamper(sys, |m| m.controls.regs.latch.write(0x3a_0013)).is_some());
    assert!(sys.machine().controls.regs.latch.cartridge_vectors());
}

#[test]
fn a_power_on_unmapped_read_returns_the_initial_prefetch_word() {
    // U-2401: IRC is the power-on 0 until the first prefetch completes.
    // There is no 0xFFFF recursion guard.
    for board in BOARDS {
        let mut sys = boot(board);
        assert_eq!(sys.machine().main.registers().irc, 0, "{board:?}");
        let word = req(
            board,
            MAIN,
            CycleKind::Read,
            0x36_0000,
            Size::Word,
            0,
            tick(board),
        );
        let (data, status) = tamper(&mut sys, |m| m.main_bus(&word, 0));
        assert_eq!((data, status), (0, CycleStatus::OpenBus), "{board:?}");
    }
}

#[test]
fn an_unmapped_read_returns_the_prefetch_word() {
    for board in BOARDS {
        let mut sys = boot(board);
        let mut regs = crate::cpu_identity::initial_main();
        regs.irc = 0xbeef;
        tamper(&mut sys, |m| {
            m.main = M68000::from_registers(main_cpu(board), regs, 0);
        });
        let word = req(
            board,
            MAIN,
            CycleKind::Read,
            0x36_0000,
            Size::Word,
            0,
            tick(board),
        );
        let (data, status) = tamper(&mut sys, |m| m.main_bus(&word, 0));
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
        let (data, status) = tamper(&mut sys, |m| m.main_bus(&even, 0));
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
        let (data, status) = tamper(&mut sys, |m| m.main_bus(&odd, 0));
        assert_eq!(
            (data, status),
            (0xef, CycleStatus::OpenBus),
            "{board:?}: odd LSPC byte"
        );
        // Debugger peeks do not invent a prefetch word for open bus or LSPC.
        assert_eq!(sys.neogeo_debug_main_byte(0x36_0000), None);
        assert_eq!(sys.neogeo_debug_main_byte(0x3c_0001), None);
        // An absent cartridge is filled with ones. It is not the prefetch word.
        let mut empty = System::neogeo_boot(board, firmware(board), None, NonZeroU64::MIN).unwrap();
        tamper(&mut empty, |m| {
            m.main = M68000::from_registers(
                main_cpu(board),
                Registers {
                    irc: 0xbeef,
                    ..crate::cpu_identity::initial_main()
                },
                0,
            );
        });
        let program = req(
            board,
            MAIN,
            CycleKind::Read,
            0x100,
            Size::Byte,
            0,
            tick(board),
        );
        let (data, status) = tamper(&mut empty, |m| m.main_bus(&program, 0));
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
        let inputs = sys.machine().controls.regs.inputs;
        assert_eq!(inputs.coins, 0b0001, "{board:?}");
        assert!(inputs.service && inputs.test, "{board:?}");
    }
}

#[test]
fn a_vblank_at_t_is_pending_for_a_later_ipl_sample() {
    for board in BOARDS {
        let t = board.lspc_grid().vblank_slot();
        let mut sys = boot(board);
        tamper(&mut sys, |m| m.controls.regs.acknowledge(7));
        tamper(&mut sys, |m| {
            m.controls
                .ipl
                .drive(&board.grid(), &ipl_receiver(board), 0, at(board, 0));
        });
        arm(&mut sys);
        go(&mut sys, t + 1);
        let grid = board.grid();
        let recv = ipl_receiver(board);
        assert_eq!(
            sys.machine().controls.ipl.sample(&grid, &recv, t).level,
            0,
            "{board:?}: the sample at t is the line from before t"
        );
        assert_eq!(
            sys.machine().controls.ipl.sample(&grid, &recv, t + 1).level,
            1,
            "{board:?}"
        );
        assert_eq!(sys.machine().controls.regs.irq.level(), 1, "{board:?}");
    }
}

#[test]
fn an_acknowledge_at_t_drops_the_request_set_at_t() {
    for board in BOARDS {
        let t = board.lspc_grid().vblank_slot();
        let mut sys = boot(board);
        tamper(&mut sys, |m| m.controls.regs.acknowledge(7));
        plant(
            &mut sys,
            req(board, MAIN, CycleKind::Write, 0x3c_000c, Size::Word, 7, t),
        );
        arm(&mut sys);
        go(&mut sys, t + 1);
        assert_eq!(
            sys.machine().controls.regs.irq.flops(),
            0,
            "{board:?}: VBlank set at t is cleared by the write at t"
        );
    }
}

#[test]
fn a_timer_reload_at_the_expiry_sees_the_old_count_then_the_new_one() {
    for board in BOARDS {
        let mut sys = boot(board);
        let t = tamper(&mut sys, |m| {
            let video = &mut m.memory.video;
            // Bit 4 enables the raster request, bit 5 reloads when the low word is written.
            video.port_write(6, 0x30, 0);
            video.port_write(8, 0, 0);
            video.port_write(10, 30, 0);
            video.timer_deadline()
        });
        assert!(t > tick(board), "{board:?}");
        plant(
            &mut sys,
            req(board, MAIN, CycleKind::Write, 0x3c_000a, Size::Word, 8, t),
        );
        arm(&mut sys);
        go(&mut sys, t + 1);
        assert_ne!(
            sys.machine().memory.video.timer_deadline(),
            t,
            "{board:?}: the write after the dot step loaded a new count"
        );
        assert_ne!(
            sys.machine().controls.regs.irq.flops() & top_neogeo::irq::RASTER,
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
            assert!(tamper(sys, |m| m.memory.ram[super::memory::WORK].set(0, 0x5a)));
        };
        let vectors = |sys: &System<NeoGeo>| sys.machine().controls.regs.latch.cartridge_vectors();
        let ram = |sys: &System<NeoGeo>| sys.machine().memory.ram[super::memory::WORK].bytes()[0];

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
        // Reset at t−1 and at t: the in-flight write due at t is cancelled.
        for when in [t - 1, t] {
            let mut dropped = boot(board);
            assert!(tamper(&mut dropped, |m| m.memory.ram[super::memory::WORK]
                .set(2, 0x11)));
            dropped
                .submit_neogeo(at(board, when), Input::Reset)
                .unwrap();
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
                dropped.machine().memory.ram[super::memory::WORK].bytes()[2],
                0x11,
                "{board:?}: the write at t was cancelled by reset at {when}"
            );
        }

        // Reset at t+1: the write at t lands first, then the warm reset runs.
        let mut applied = boot(board);
        set_vectors(&mut applied);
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
        go(&mut applied, t + 2);
        assert_eq!(
            applied.machine().memory.ram[super::memory::WORK].bytes()[2],
            0x22,
            "{board:?}: the write at t lands before a reset at t+1"
        );
        assert!(
            !applied.machine().controls.regs.latch.cartridge_vectors(),
            "{board:?}: the reset at t+1 then ran"
        );
    }
}

#[test]
fn a_host_reset_at_t_drops_an_mvs_backup_write_at_t() {
    // MVS backup RAM follows the same tie rule: cancelled at t, kept after t+1.
    let board = Board::Mvs;
    let t = tick(board);
    let mut dropped = boot(board);
    assert!(tamper(&mut dropped, |m| m.controls.regs.latch.write(0x3a_001d)).is_some());
    assert!(tamper(&mut dropped, |m| m
        .memory
        .backup
        .as_mut()
        .unwrap()
        .set(2, 0x11)));
    dropped.submit_neogeo(at(board, t), Input::Reset).unwrap();
    plant(
        &mut dropped,
        req(
            board,
            MAIN,
            CycleKind::Write,
            0xd0_0002,
            Size::Byte,
            0x22,
            t,
        ),
    );
    arm(&mut dropped);
    go(&mut dropped, t + 1);
    assert_eq!(
        dropped.neogeo_backup().unwrap()[2],
        0x11,
        "MVS backup write at t was cancelled"
    );

    let mut applied = boot(board);
    assert!(tamper(&mut applied, |m| m.controls.regs.latch.write(0x3a_001d)).is_some());
    applied
        .submit_neogeo(at(board, t + 1), Input::Reset)
        .unwrap();
    plant(
        &mut applied,
        req(
            board,
            MAIN,
            CycleKind::Write,
            0xd0_0002,
            Size::Byte,
            0x22,
            t,
        ),
    );
    arm(&mut applied);
    go(&mut applied, t + 2);
    assert_eq!(
        applied.neogeo_backup().unwrap()[2],
        0x22,
        "MVS backup write at t lands and survives reset at t+1"
    );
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
        assert!(!sys.machine().controls.regs.link.pending(), "{board:?}");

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
        assert_eq!(reply.machine().controls.regs.link.reply_byte(), 0x44);
        // A read that starts after t sees the reply.
        assert_eq!(reply.neogeo_debug_main_byte(0x32_0000), Some(0x44));
    }
}

#[test]
fn a_command_and_an_nmi_disable_inside_one_tick_are_never_sampled() {
    for board in BOARDS {
        let t = tick(board);
        let mut sys = boot(board);
        tamper(&mut sys, |m| m.controls.regs.link.enable_nmi(0));
        assert!(sys.machine().controls.regs.link.nmi_enabled());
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
        let link = sys.machine().controls.regs.link;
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
        let period = u64::from(board.grid().m68000().get());
        // Fixed window is 0..1 MiB, bank 0 is 1..2 MiB, bank 1 is 2..3 MiB
        // (S-NG-CART quirks 1 and 4: bank 1 maps only when 2 MiB < p_len).
        let make = || {
            let mut p = vec![0; 3 * top_cart::neogeo::MIB];
            p[0x10_0000] = 0x11;
            p[0x20_0000] = 0x22;
            System::neogeo_boot(
                board,
                firmware(board),
                Some(Cartridge {
                    p: p.into_boxed_slice(),
                    m1: vec![0x76; 0x100].into_boxed_slice(),
                    ..Cartridge::default()
                }),
                NonZeroU64::MIN,
            )
            .unwrap()
        };
        let mut sys = make();
        assert_eq!(
            sys.neogeo_debug_main_byte(0x20_0000),
            Some(0x11),
            "{board:?}: reset shows bank 0"
        );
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

        let mut later = make();
        plant(
            &mut later,
            req(
                board,
                MAIN,
                CycleKind::Write,
                0x2f_fff0,
                Size::Word,
                1,
                t + period,
            ),
        );
        arm(&mut later);
        go(&mut later, t + 1);
        assert_eq!(
            later.neogeo_debug_main_byte(0x20_0000),
            Some(0x11),
            "{board:?}: a write after t leaves the window on bank 0 at t"
        );
    }
}

#[test]
fn a_z80_fetch_at_t_keeps_the_rom_source_from_before_the_latch_write() {
    for board in BOARDS {
        let t = tick(board);
        let period = u64::from(board.grid().m68000().get());
        let make = || {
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
            System::neogeo_boot(
                board,
                image,
                Some(Cartridge {
                    m1: vec![0x22; 0x1_0000].into_boxed_slice(),
                    ..Cartridge::default()
                }),
                NonZeroU64::MIN,
            )
            .unwrap()
        };

        // Q5 set ($3A001B) selects the cartridge. On the AES the source is
        // already the cartridge. A coincident write at t takes effect after
        // the Z80 fetch at t.
        let mut sys = make();
        plant(
            &mut sys,
            req(board, MAIN, CycleKind::Write, 0x3a_001b, Size::Byte, 0, t),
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
            sys.machine().z80_peek(0),
            0x22,
            "{board:?}: a fetch granted after t sees the new source"
        );

        // A Q5 write on the previous 68000 edge is visible to the fetch at t.
        let mut before = make();
        plant(
            &mut before,
            req(
                board,
                MAIN,
                CycleKind::Write,
                0x3a_001b,
                Size::Byte,
                0,
                t - period,
            ),
        );
        plant(
            &mut before,
            req(board, SOUND, CycleKind::Fetch, 0, Size::Byte, 0, t),
        );
        arm(&mut before);
        go(&mut before, t + 1);
        assert_eq!(
            u8::try_from(retire(&mut before, SOUND)).unwrap(),
            0x22,
            "{board:?}: a Q5 write before t switches the fetch at t"
        );
    }
}

#[test]
fn a_command_at_t_is_pending_for_a_later_nmi_sample() {
    for board in BOARDS {
        let t = tick(board);
        let period = u64::from(board.grid().m68000().get());
        let run_write = |when: u64| {
            let mut sys = boot(board);
            tamper(&mut sys, |m| m.controls.regs.link.enable_nmi(0));
            plant(
                &mut sys,
                req(
                    board,
                    MAIN,
                    CycleKind::Write,
                    0x32_0000,
                    Size::Byte,
                    0x5a,
                    when,
                ),
            );
            arm(&mut sys);
            go(&mut sys, t + 1);
            sys.machine().controls.regs.link
        };
        let before = run_write(t - period);
        assert!(
            before.nmi(t).level,
            "{board:?}: command before t is eligible at t"
        );
        let same = run_write(t);
        assert!(
            !same.nmi(t).level && same.nmi(t + 1).level,
            "{board:?}: command at t is pending for a later sample"
        );
        let after = run_write(t + period);
        assert!(
            !after.nmi(t + 1).level,
            "{board:?}: command after t is not yet asserted"
        );
    }
}

#[test]
fn a_palette_bank_write_at_the_sample_is_for_the_next_pixel() {
    for board in BOARDS {
        let lspc = board.lspc_grid();
        // Physical line 24 (`FIRST_VISIBLE_LINE`), slot 573: first line published to the surface.
        let t = lspc.first_render() + 18 * lspc.line();
        let mut sys = boot(board);
        assert!(!sys.machine().memory.video.bank());
        // Clear Q7: Geolith polarity selects palette bank 1.
        plant(
            &mut sys,
            req(board, MAIN, CycleKind::Write, 0x3a_000f, Size::Byte, 0, t),
        );
        arm(&mut sys);
        go(&mut sys, t + 1);
        assert!(
            sys.machine().memory.video.bank(),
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
        assert!(shadow.machine().controls.regs.latch.shadow(), "{board:?}");
    }
}

#[test]
fn a_palette_write_at_the_line_sample_lands_after_the_sampler() {
    for board in BOARDS {
        let lspc = board.lspc_grid();
        let period = u64::from(board.grid().m68000().get());
        // Physical line 24 (`FIRST_VISIBLE_LINE`), slot 573: first published line; $401FFE is the backdrop.
        let t = lspc.first_render() + 18 * lspc.line();
        let mut plain = boot(board);
        arm(&mut plain);
        go(&mut plain, t + 1);
        let picture = plain.neogeo_video().digest();

        let mut before = boot(board);
        plant(
            &mut before,
            req(
                board,
                MAIN,
                CycleKind::Write,
                0x40_1ffe,
                Size::Word,
                0x0fff,
                t - period,
            ),
        );
        arm(&mut before);
        go(&mut before, t + 1);
        assert_ne!(
            before.neogeo_video().digest(),
            picture,
            "{board:?}: a backdrop write before t is seen by the sampler at t"
        );

        let mut written = boot(board);
        plant(
            &mut written,
            req(
                board,
                MAIN,
                CycleKind::Write,
                0x40_1ffe,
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
        // The next line's sampler sees the written backdrop.
        go(&mut written, t + lspc.line() + 1);
        assert_ne!(
            written.neogeo_video().digest(),
            picture,
            "{board:?}: the next line draws the new backdrop"
        );
    }
}

#[test]
fn a_ym_timer_flag_clears_on_a_write_at_the_overflow() {
    for board in BOARDS {
        let update = board.ym_clock().fm_period();
        let prepare = |sys: &mut System<NeoGeo>| {
            tamper(sys, |m| {
                let chip = &mut m.audio.chip;
                chip.write(4, 0x24);
                chip.write(5, 0xff);
                chip.write(4, 0x25);
                chip.write(5, 3);
                chip.write(4, 0x27);
                chip.write(5, 0x05);
            });
        };
        let mut same = boot(board);
        prepare(&mut same);
        // Address then data would be two effects. The clear is one data write
        // after the address is already selected.
        tamper(&mut same, |m| m.audio.chip.write(4, 0x27));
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
            !same.machine().audio.chip.irq(),
            "{board:?}: overflow then clear inside t"
        );

        let mut after = boot(board);
        prepare(&mut after);
        arm(&mut after);
        go(&mut after, update + 1);
        assert!(
            after.machine().audio.chip.irq(),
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
        assert_eq!(exclusive.machine().audio.mixer.index(), 1, "{board:?}");
        let mut included = boot(board);
        run(&mut included, period + 1);
        assert_eq!(included.machine().audio.mixer.index(), 2, "{board:?}");
    }
}

fn rtc_clock_command(chip: &mut top_neogeo::rtc::Upd4990a, code: u8, start: u64) {
    let mut at = start;
    for bit in 0..top_neogeo::rtc::COMMAND_BITS {
        let data = u8::from((code >> bit) & 1 != 0);
        chip.write(data, at);
        chip.write(data | top_neogeo::rtc::RTC_CLK, at + 1);
        chip.write(data, at + 2);
        at += 3;
    }
    chip.write(0, at);
}

#[test]
fn a_calendar_edge_at_t_is_visible_to_a_320001_read_at_t() {
    use top_neogeo::rtc;

    let board = Board::Mvs;
    // 4,096 Hz TP half-period is 187,500 grid units. Pick a legal 68000 edge
    // past it so the strobe anchor stays positive for edge at t−1..=t+1.
    let half = rtc::GRID_UNITS_PER_SECOND / (2 * 4_096);
    let period = u64::from(board.grid().m68000().get());
    let t = (half / period + 5) * period;

    for (edge, expected_tp, label) in [
        (t - 1, 0, "TP edge at t-1 shows new level"),
        (t, 0, "TP edge at t shows new level"),
        (t + 1, rtc::RTC_TP, "TP edge at t+1 still shows old level"),
    ] {
        let mut sys = boot(board);
        let anchor = edge - half;
        tamper(&mut sys, |m| {
            let chip = &mut m.controls.rtc;
            rtc_clock_command(chip, rtc::CMD_TP_FREQUENCY_FIRST + 3, 0);
            chip.write(rtc::RTC_STB, anchor);
            chip.write(0, anchor + 1);
        });
        plant(
            &mut sys,
            req(
                board,
                MAIN,
                CycleKind::Read,
                rtc::RTC_READ_PORT,
                Size::Byte,
                0,
                t,
            ),
        );
        arm(&mut sys);
        go(&mut sys, t + 1);
        let byte = u8::try_from(retire(&mut sys, MAIN)).unwrap();
        assert_eq!(byte & rtc::RTC_TP, expected_tp, "{label}");
    }

    // DATA OUT follows the same instant rule at the 1 Hz half-period.
    // `main_bus` reads `at` directly; `tick(board)` is only a valid placeholder edge.
    let one_hz_half = rtc::GRID_UNITS_PER_SECOND / 2;
    let mut sys = boot(board);
    tamper(&mut sys, |m| m.controls.rtc.write(rtc::RTC_STB, 0));
    let read_data_out = |sys: &mut System<NeoGeo>, at: u64| {
        let cycle = req(
            board,
            MAIN,
            CycleKind::Read,
            rtc::RTC_READ_PORT,
            Size::Byte,
            0,
            tick(board),
        );
        let (data, status) = tamper(sys, |m| m.main_bus(&cycle, at));
        assert_eq!(status, CycleStatus::Ok);
        u8::try_from(data).unwrap() & rtc::RTC_DATA_OUT
    };
    assert_eq!(read_data_out(&mut sys, one_hz_half - 1), rtc::RTC_DATA_OUT);
    assert_eq!(read_data_out(&mut sys, one_hz_half), 0);
    assert_eq!(read_data_out(&mut sys, one_hz_half + 1), 0);

    // The AES has no calendar: $320001 reads the fixed console status byte.
    let mut aes = boot(Board::Aes);
    let t_aes = tick(Board::Aes);
    plant(
        &mut aes,
        req(
            Board::Aes,
            MAIN,
            CycleKind::Read,
            rtc::RTC_READ_PORT,
            Size::Byte,
            0,
            t_aes,
        ),
    );
    arm(&mut aes);
    go(&mut aes, t_aes + 1);
    assert_eq!(u8::try_from(retire(&mut aes, MAIN)).unwrap(), 0xe7);
}

#[test]
fn a_timing_pulse_strobe_restarts_the_wave_at_its_own_tick() {
    use top_neogeo::rtc;

    let board = Board::Mvs;
    let half_old = rtc::GRID_UNITS_PER_SECOND / (2 * 4_096);
    let half_new = rtc::GRID_UNITS_PER_SECOND / (2 * 64);
    let period = u64::from(board.grid().m68000().get());
    let strobe = (half_old / period + 5) * period;

    let setup = |old_edge: u64, next_cmd: u8| {
        let mut sys = boot(board);
        let anchor = old_edge - half_old;
        tamper(&mut sys, |m| {
            let chip = &mut m.controls.rtc;
            rtc_clock_command(chip, rtc::CMD_TP_FREQUENCY_FIRST + 3, 0);
            chip.write(rtc::RTC_STB, anchor);
            chip.write(0, anchor + 1);
            rtc_clock_command(chip, next_cmd, anchor + 2);
        });
        plant(
            &mut sys,
            req(
                board,
                MAIN,
                CycleKind::Write,
                rtc::RTC_WRITE_PORT,
                Size::Byte,
                u32::from(rtc::RTC_STB),
                strobe,
            ),
        );
        arm(&mut sys);
        sys
    };

    // CMD_INTERVAL_STOP freezes TP at the old wave's level at the strobe
    // instant, witnessing whether the old edge at `old_edge` happened first.
    for (old_edge, expected_tp, label) in [
        (
            strobe + 1,
            rtc::RTC_TP,
            "strobe at edge-1 drops the old edge",
        ),
        (strobe, 0, "strobe at edge sees the old edge first"),
        (strobe - 1, 0, "strobe at edge+1 follows the old edge"),
    ] {
        let mut sys = setup(old_edge, rtc::CMD_INTERVAL_STOP);
        go(&mut sys, strobe + 1);
        let chip = sys.neogeo_rtc().unwrap();
        assert_eq!(
            chip.read_bits(strobe + 1) & rtc::RTC_TP,
            expected_tp,
            "{label}"
        );
    }

    // A TP frequency strobe restarts from `strobe` with its first new edge one
    // whole half-period later.
    let mut dropped = setup(strobe + 1, rtc::CMD_TP_FREQUENCY_FIRST);
    go(&mut dropped, strobe + 1);
    let chip = dropped.neogeo_rtc().unwrap();
    assert_eq!(chip.read_bits(strobe + 1) & rtc::RTC_TP, rtc::RTC_TP);
    assert_eq!(
        chip.read_bits(strobe + half_new - 1) & rtc::RTC_TP,
        rtc::RTC_TP
    );
    assert_eq!(chip.read_bits(strobe + half_new) & rtc::RTC_TP, 0);

    let mut coincident = setup(strobe, rtc::CMD_TP_FREQUENCY_FIRST);
    go(&mut coincident, strobe + 1);
    let chip = coincident.neogeo_rtc().unwrap();
    assert_eq!(chip.read_bits(strobe) & rtc::RTC_TP, rtc::RTC_TP);
    assert_eq!(
        chip.read_bits(strobe + half_new - 1) & rtc::RTC_TP,
        rtc::RTC_TP
    );
    assert_eq!(chip.read_bits(strobe + half_new) & rtc::RTC_TP, 0);

    let mut after = setup(strobe - 1, rtc::CMD_TP_FREQUENCY_FIRST);
    go(&mut after, strobe);
    assert_eq!(
        after.neogeo_rtc().unwrap().read_bits(strobe - 1) & rtc::RTC_TP,
        0,
        "old edge fell before the strobe at edge+1"
    );
    go(&mut after, strobe + 1);
    let chip = after.neogeo_rtc().unwrap();
    assert_eq!(chip.read_bits(strobe) & rtc::RTC_TP, rtc::RTC_TP);
    assert_eq!(
        chip.read_bits(strobe + half_new - 1) & rtc::RTC_TP,
        rtc::RTC_TP
    );
    assert_eq!(chip.read_bits(strobe + half_new) & rtc::RTC_TP, 0);
}

#[test]
fn card_and_slot_rows_belong_to_later_cuts() {
    // SLOTS1 owns the slot-switch rows. With I-NG-CARD1 landed, the card window
    // answers all ones (CycleStatus::Ok) when no card is inserted on both
    // boards (S-NG-MVS card quirk 8), and backup RAM is mapped on the MVS while
    // staying open bus on the AES.
    for board in BOARDS {
        let mut sys = boot(board);
        let mut regs = crate::cpu_identity::initial_main();
        regs.irc = 0xabcd;
        tamper(&mut sys, |m| {
            m.main = M68000::from_registers(main_cpu(board), regs, 0);
        });
        let card = req(
            board,
            MAIN,
            CycleKind::Read,
            0x80_0000,
            Size::Word,
            0,
            tick(board),
        );
        assert_eq!(
            tamper(&mut sys, |m| m.main_bus(&card, 0)),
            (0xffff, CycleStatus::Ok),
            "{board:?} card"
        );
        let backup = req(
            board,
            MAIN,
            CycleKind::Read,
            0xd0_0000,
            Size::Word,
            0,
            tick(board),
        );
        // `boot()` starts MVS backup RAM zero-filled; AES has none (open bus).
        let expected = if board == Board::Mvs {
            (0, CycleStatus::Ok)
        } else {
            (0xabcd, CycleStatus::OpenBus)
        };
        assert_eq!(
            tamper(&mut sys, |m| m.main_bus(&backup, 0)),
            expected,
            "{board:?} backup"
        );
    }
}
