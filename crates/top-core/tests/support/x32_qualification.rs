// SPDX-License-Identifier: MPL-2.0
//! ADR-0076 qualification witnesses. Pin both guest results for legacy replay.
//! A new cooperative schedule must also run these programs against Exact.
//! The two `cooperative_*` tests keep the length of a turn out of what a
//! program sees at a shared register and at an interrupt.
use super::*;
use crate::{mcd::Boot, x32cd::Profile};

const SLEEP: &[u8] = &[0, 0, 0, 8, 6, 3, 0xf0, 0, 0, 0x1b, 0, 9];
const MAIN_VECTORS: &[u8] = &[0, 0xff, 0xff, 0xfc, 0, 0xff, 0x10, 0];
const END: u64 = 20_000;

// Use a firmware boot on both boards. Diagnostic boot would force serial
// dispatch even for Play. CD binds its schedule at construction.
fn signatures<T>(
    writer: &[u8],
    boot: [&[u8]; 2],
    read: impl Fn(&MdMachine, &XIsland, &map::Map) -> T,
) -> [(&'static str, [T; 2]); 3] {
    let adapter = || {
        let mut firmware = S32xFirmware {
            overlay: Box::new([0; 256]),
            master: Box::new([0; 2048]),
            slave: Box::new([0; 1024]),
        };
        firmware.master[..boot[0].len()].copy_from_slice(boot[0]);
        firmware.slave[..boot[1].len()].copy_from_slice(boot[1]);
        firmware
    };
    let cart = [false, true].map(|cooperative| {
        let mut system = System::<S32x>::load_cartridge(
            Board::EARLY_NTSC,
            Image::from_raw(vec![0; 0x200].into()),
            Box::default(),
            MdOptions::default(),
            adapter(),
            NonZeroU64::MIN,
        )
        .unwrap();
        system.machine.sys.md.seed_writer(MAIN_VECTORS, writer);
        if cooperative {
            run(&mut system, &mut Play, END);
        } else {
            run(
                &mut system,
                &mut Inspect::trace(Silent, TableKind::Exact),
                END,
            );
        }
        let m = &system.machine.sys;
        assert_eq!(m.slot.island.cooperative.active, cooperative);
        read(&m.md, &m.slot.island, &m.slot.link.map)
    });
    let cd = |mode| {
        [Profile::Exact, Profile::Play].map(|profile| {
            let mut system = crate::x32cd::differential::adapter_machine(mode, profile, adapter());
            system.machine.sys.md.seed_writer(MAIN_VECTORS, writer);
            let mut slot = system.slot();
            let end = Time::md(END);
            let result = match profile {
                Profile::Exact => system.run_until(
                    &mut Inspect::trace(Silent, TableKind::Exact),
                    end,
                    &mut slot,
                ),
                Profile::Play => system.run_until(&mut Play, end, &mut slot),
            };
            assert_eq!(result, RunOutcome::Reached(end));
            let m = &system.machine.sys;
            assert_eq!(m.slot.island.cooperative.active, profile == Profile::Play);
            read(&m.md, &m.slot.island, &m.slot.link.map)
        })
    };
    [
        ("32X", cart),
        ("32X CD cartridge", cd(Boot::Cartridge)),
        ("32X CD disc", cd(Boot::Disc)),
    ]
}

fn release_pair() -> Vec<u8> {
    let mut writer = Vec::new();
    store(&mut writer, 0xa1_5100, 3, true); // ADEN and release both SHs
    emit(&mut writer, &[0x60fe]); // BRA .
    writer
}

#[test]
fn cooperative_comm_handshake_keeps_the_pace_of_the_serial_pair() {
    // The master publishes a count in COMM0 and waits for it in COMM2, where
    // the slave copies COMM0 all the time. A turn that did not end at COMM
    // would cost a whole turn of waiting per count.
    let vectors = [0, 16, 0x0603, 0xf000, 0, 16, 0x0603, 0xf000];
    let (mut master, mut slave) = (Vec::new(), Vec::new());
    emit(&mut master, &vectors);
    emit(
        &mut master,
        &[
            0xd104, 0xe200, // R1 = COMM0, R2 = count
            0x7201, 0x2121, // next count to COMM0
            0x8511, 0x3200, 0x8bfc, // wait for COMM2
            0xaff9, 0x0009, 0x0009, // next
            0x2000, 0x4020,
        ],
    );
    emit(&mut slave, &vectors);
    emit(
        &mut slave,
        &[
            0xd102, 0x6011, 0x8111, 0xaffc, 0x0009, 0x0009, 0x2000, 0x4020,
        ],
    );
    let results = signatures(&release_pair(), [&master, &slave], |_, x, _| {
        x.pair.inspect()[0].regs.r[2]
    });
    for (board, [serial, cooperative]) in results {
        assert!(
            serial > 16 && cooperative * 4 >= serial * 3,
            "{board} {serial} {cooperative}"
        );
    }
}

#[test]
fn cooperative_interrupt_entry_follows_the_raster_edge() {
    let mut master = Vec::new();
    emit(&mut master, &[0, 16, 0x0603, 0xf000, 0, 16, 0x0603, 0xf000]);
    emit(
        &mut master,
        &[
            0xd105, 0xd506, // R1 = interrupt mask, R5 = FRC
            0xe004, 0x8110, // enable HINT
            0xe000, 0x400e, // accept every level
            0xaffe, 0x0009, // wait
            0x6650, 0x8451, 0xaffe, 0x0009, // $20: sample FRC, then stay
            0x2000, 0x4000, 0xffff, 0xfe12,
        ],
    );
    master.resize(69 * 4, 0); // autovector of level 10
    emit(&mut master, &[0, 0x20]);
    // Move the release against the raster, so the edge meets the turn of the
    // master at other places.
    for delay in [0, 1, 3, 7, 13, 24, 40, 75] {
        let mut writer = Vec::new();
        emit(&mut writer, &vec![0x4e71; delay]); // NOP
        writer.extend(release_pair());
        let results = signatures(&writer, [&master, SLEEP], |_, x, _| {
            let r = x.pair.inspect()[0].regs.r;
            (r[6] & 0xff) << 8 | r[0] & 0xff
        });
        for (board, [serial, cooperative]) in results {
            // FRC counts eight clocks. A turn is 25 counts long. The legacy
            // board charges boot and entry up to 5 counts differently, and
            // has the same values with turns of 10 and 50 clocks.
            assert!(
                serial > 25 && serial.abs_diff(cooperative) <= 5,
                "{board} {delay} {serial} {cooperative}"
            );
        }
    }
}

#[test]
fn legacy_cooperative_sdram_reads_lose_the_direct_wait() {
    let mut master = Vec::new();
    emit(&mut master, &[0, 16, 0x0603, 0xf000, 0, 16, 0x0603, 0xf000]);
    emit(
        &mut master,
        &[
            0xd10b, 0xe001, 0x2100, // enable the cache via CCR
            0xd40b, 0xd50b, 0xd90c, // cached word, FRC, through alias
            0xe05a, 0x2901, // seed backing memory through R9
            0xb016, 0x0009, // warm the loop and the data line
            0xb014, 0xe100, // measure hits with R1 cleared
            0x6703, 0x6813, // save elapsed ticks and last word in R7/R8
            0x6493, 0xb00f, 0xe100, // repeat via the through alias, clear R1 again
            0xea55, 0x001b, // completion marker and SLEEP
        ],
    );
    master.resize(0x40, 0);
    for address in [0xffff_fe92_u32, 0x0600_3100, 0xffff_fe12, 0x2600_3100] {
        master.extend(address.to_be_bytes());
    }
    // $50: sample FRC high then low at each end, as in testroms/x32/peer/sh.s.
    emit(
        &mut master,
        &[
            0xe220, 0x6050, 0x8451, 0x6603, // count = 32, start low byte in R6
            0x6141, 0x4210, 0x8bfc, // MOV.W @R4,R1 / DT R2 / BF back
            0x6050, 0x8451, 0x3068, // end minus start
            0x000b, 0x600c, // RTS / EXTU.B R0,R0
        ],
    );
    let results = signatures(&release_pair(), [&master, SLEEP], |_, x, _| {
        let r = x.pair.inspect()[0].regs.r;
        assert_eq!([r[10], r[2], r[8], r[1]], [0x55, 0, 0x5a, 0x5a]);
        assert!(r[7] > 0 && r[0] > 0, "FRC must advance in both loops");
        [r[7], r[0]]
    });
    for (board, [serial, legacy]) in results {
        // The divide-by-eight timer can round the two intervals differently.
        assert!(
            serial[1] > serial[0] + 1,
            "{board} serial hot/direct {serial:?}"
        );
        assert!(
            legacy[1].abs_diff(legacy[0]) <= 1,
            "{board} legacy hot/direct {legacy:?}"
        );
    }
}

#[test]
fn legacy_cooperative_tas_has_one_winner_where_serial_has_two() {
    // U-0599. The 0x40 marker distinguishes a losing T bit from a CPU
    // that never published. Both boards must actually set the backing byte.
    let boot = split_tas_boot();
    let results = signatures(
        &release_pair(),
        boot.each_ref().map(AsRef::as_ref),
        |_, x, _| {
            assert_eq!(x.pair.sdram()[0x3140], 0x80);
            let comm = x.cd_comm();
            [0, 2].map(|i| u16::from_be_bytes([comm[i], comm[i + 1]]))
        },
    );
    for (board, [serial, legacy]) in results {
        assert_eq!(serial, [0x41, 0x41], "{board}");
        assert!(
            matches!(legacy, [0x41, 0x40] | [0x40, 0x41]),
            "{board} {legacy:?}"
        );
    }
}

#[test]
fn legacy_cooperative_autofill_drops_a_disjoint_main_write() {
    // U-0050/U-0055. Keep FM clear and both SHs in reset. Fill words
    // $00–$DF, leaving the seeded pixel at word $100 outside the fill.
    let mut writer = Vec::new();
    for (address, value) in [
        (0xa1_5100, 1),
        (0x84_0200, 0x1357),
        (0xa1_5184, 223),
        (0xa1_5186, 0),
        (0xa1_5188, 0x5a5a),
    ] {
        store(&mut writer, address, value, true);
    }
    emit(&mut writer, &[0x3039, 0xa1, 0x518a]); // status before write
    store(&mut writer, 0x84_0200, 0x2468, true);
    emit(&mut writer, &[0x3239, 0xa1, 0x518a]); // status after write
    emit(&mut writer, &[0x4e71; 90]); // outlast even the serial fill
    emit(
        &mut writer,
        &[
            0x3439, 0xa1, 0x518a, // status at readback
            0x3639, 0x84, 0x01be, // last filled word
            0x3839, 0x84, 0x0200, // disjoint pixel
            0x60fe,
        ],
    );
    let results = signatures(&writer, [SLEEP; 2], |md, _, map| {
        assert!(map.aden && !map.released && !map.irq.fm);
        let d = md.main_registers().d;
        assert_eq!([d[0] & 2, d[1] & 2, d[2] & 2], [2, 2, 0]);
        assert_eq!(d[3] & 0xffff, 0x5a5a);
        d[4] & 0xffff
    });
    for (board, [serial, legacy]) in results {
        assert_eq!(serial, 0x2468, "{board}");
        assert_eq!(legacy, 0x1357, "{board}");
    }
}
