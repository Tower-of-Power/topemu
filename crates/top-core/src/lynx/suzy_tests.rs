// SPDX-License-Identifier: MPL-2.0
use alloc::vec;

use top_state::file::Error;
use top_time::Time;

use super::{
    Lynx, LynxExt, LynxModel, LynxRunExt, LynxStateExt, LynxVideoArena,
    tests::{before_access, check_tie, positional, tamper, until},
    video_tests::{
        Pcm, armed, capture_av, check_video_tie, fixture, set_standard_palette, setup_display,
    },
};
use crate::{RunOutcome, System};

const IDLE: &[u8] = &[0x80, 0xfe];
const VIDEO: u16 = 0x2008;

fn suzy_write(s: &mut System<Lynx>, reg: u8, data: u8) {
    tamper(s, |machine| {
        let bus = &mut machine.bus;
        if bus.suzy.write(reg, data, |_, _| unreachable!()) {
            bus.mikey.suzy_done();
        }
    });
}

fn mikey_write(s: &mut System<Lynx>, reg: u8, data: u8) {
    tamper(s, |machine| {
        let bus = &mut machine.bus;
        bus.mikey.write(reg, data, bus.suzy.eligible());
    });
}

fn sleep(s: &mut System<Lynx>) -> bool {
    mikey_write(s, 0x91, 0);
    s.machine().bus.mikey.sleeping()
}

fn busy(s: &System<Lynx>) -> bool {
    s.lynx_peek(0xfc92) & 1 != 0
}

fn prepare(s: &mut System<Lynx>, rows: u16) {
    tamper(s, |machine| {
        let bus = &mut machine.bus;
        // Normal, literal 4 bpp, depth-1 reload, retained palette, no collision.
        let scb = [0xc4, 0x98, 0x20, 0, 0, 0, 0x12, 0, 0, 0, 0, 0, 1, 0, 1];
        for (i, byte) in scb.into_iter().enumerate() {
            assert!(bus.dram.set(0x1000 + i, byte));
        }
        for i in 0..usize::from(rows) {
            for (j, byte) in [3, 0x90, 0].into_iter().enumerate() {
                assert!(bus.dram.set(0x1200 + i * 3 + j, byte));
            }
            let offset = usize::from(VIDEO) + i * 80;
            assert!(bus.dram.set(offset, 0x56));
        }
        assert!(bus.dram.set(0x1200 + usize::from(rows) * 3, 0));
    });
    let [lo, hi] = VIDEO.to_le_bytes();
    for (reg, byte) in [(0x08, lo), (0x09, hi), (0x10, 0), (0x11, 0x10)] {
        suzy_write(s, reg, byte);
    }
}

fn launch(s: &mut System<Lynx>) {
    suzy_write(s, 0x90, 1);
    mikey_write(s, 0x90, 0);
    suzy_write(s, 0x91, 1);
    assert!(sleep(s));
}

#[test]
fn lynx_suzy_handshake_sdoneack_and_irq_resleep() {
    let mut s = fixture(LynxModel::LynxII, IDLE);
    prepare(&mut s, 4);
    assert!(s.machine().bus.mikey.done_pending());
    assert!(!sleep(&mut s)); // Idle request.
    suzy_write(&mut s, 0x91, 1);
    assert!(busy(&s));
    mikey_write(&mut s, 0x90, 0xff); // ACK after SPRGO.
    assert!(!sleep(&mut s)); // Busy without permission.
    suzy_write(&mut s, 0x90, 1);
    mikey_write(&mut s, 0x91, 1);
    assert!(!s.machine().bus.mikey.sleeping()); // Only zero requests sleep.
    assert!(sleep(&mut s));
    until(&mut s, 110);
    assert_eq!(s.lynx_peek(VIDEO), 0x96);
    assert_eq!(s.lynx_registers().p & 4, 4);
    mikey_write(&mut s, 0x19, 0x80);
    mikey_write(&mut s, 0x81, 0x40);
    until(&mut s, 111);
    assert!(busy(&s));
    assert!(!s.machine().bus.mikey.sleeping());
    assert!(!s.machine().bus.mikey.done_pending());
    assert!(!sleep(&mut s)); // Enabled IRQ wins even with I set.
    tamper(&mut s, |machine| {
        machine.bus.suzy.read(0x83, |_, _| unreachable!());
    });
    assert_eq!(s.lynx_peek(0xfc92) & 4, 4);
    suzy_write(&mut s, 0x92, 4);
    assert_eq!(s.lynx_peek(0xfc92) & 4, 0);
    mikey_write(&mut s, 0x80, 0x40);
    suzy_write(&mut s, 0x90, 0);
    assert!(!sleep(&mut s));
    until(&mut s, 160);
    assert_eq!(s.lynx_peek(VIDEO + 80), 0x56);
    suzy_write(&mut s, 0x90, 1);
    assert!(sleep(&mut s)); // IRQ continuation requires no ACK.
    until(&mut s, 1000);
    assert_eq!(s.lynx_peek(VIDEO + 80), 0x96);
    assert!(!busy(&s));
    assert!(s.machine().bus.mikey.done_pending());
    assert!(!s.machine().bus.mikey.sleeping());

    prepare(&mut s, 1);
    suzy_write(&mut s, 0x91, 1);
    assert!(!sleep(&mut s)); // An unacknowledged completion survives SPRGO.
    suzy_write(&mut s, 0x91, 0);
    assert!(!busy(&s));
    assert!(s.machine().bus.mikey.done_pending());
    launch(&mut s); // ACK before SPRGO.
    until(&mut s, 1500);
    assert!(s.machine().bus.mikey.done_pending());
    assert!(!busy(&s));
    // A terminal initial link finishes even without bus permission.
    suzy_write(&mut s, 0x90, 0);
    mikey_write(&mut s, 0x90, 0);
    suzy_write(&mut s, 0x11, 0);
    suzy_write(&mut s, 0x91, 1);
    assert!(!busy(&s));
    assert!(s.machine().bus.mikey.done_pending());
    prepare(&mut s, 1);
    launch(&mut s);
    suzy_write(&mut s, 0x91, 0);
    assert!(!s.machine().bus.mikey.sleeping());
    assert!(!busy(&s));
    assert!(s.machine().bus.mikey.done_pending());
}

#[test]
fn lynx_tie_cpusleep_irq_wake_and_suzy_tick() {
    let make = || {
        let mut s = fixture(LynxModel::LynxII, IDLE);
        prepare(&mut s, 4);
        launch(&mut s);
        // Pixel 0 would commit at 94. Put Timer 6's sixth borrow there
        // (initial phase 1 + 1 tick = 2; borrows at 14, 30, 46, 62, 78, 94)
        // and start a 400-tick zero-divisor divide to pin Phase 7 math gating.
        tamper(&mut s, |machine| machine.bus.mikey.tick_timers());
        mikey_write(&mut s, 0x1a, 5);
        mikey_write(&mut s, 0x19, 0x88);
        suzy_write(&mut s, 0x63, 0);
        s
    };
    check_tie(make, 94, |s, after| {
        let bus = &s.machine().bus;
        assert!(busy(s));
        assert_eq!(s.lynx_registers().p & 4, 4);
        assert_eq!(bus.mikey.sleeping(), !after);
        assert!(!bus.mikey.done_pending());
        assert_eq!(
            bus.suzy.math_ticks(),
            if s.cut().edge == 93 { 307 } else { 306 }
        );
        assert_eq!(s.lynx_peek(VIDEO), 0x56);
    });
}

#[test]
fn lynx_tie_suzy_complete_and_cpusleep_sdoneack() {
    for reg in [0x90, 0x91] {
        let make = || {
            // First guest write after natural completion is ACK or a failed sleep.
            let mut s = fixture(LynxModel::LynxII, &[0x9c, reg, 0xfd, 0x80, 0xfe]);
            prepare(&mut s, 1);
            launch(&mut s);
            s
        };
        let mut edge = make();
        let complete = (100..256)
            .find(|&at| {
                until(&mut edge, at + 1);
                edge.machine().bus.mikey.done_pending()
            })
            .expect("one active SCB completes");
        check_tie(make, complete, |s, after| {
            assert_eq!(s.lynx_peek(VIDEO), 0x96);
            assert_eq!(busy(s), !after);
            assert_eq!(s.machine().bus.mikey.sleeping(), !after);
            assert_eq!(s.machine().bus.mikey.done_pending(), after);
        });
        let effect = before_access(&mut edge, u16::from_le_bytes([reg, 0xfd]));
        check_tie(make, effect, |s, after| {
            assert_eq!(s.machine().bus.mikey.done_pending(), !after || reg == 0x91);
            assert!(!s.machine().bus.mikey.sleeping());
        });
    }
}

#[test]
fn lynx_tie_suzy_ram_write_and_lcd_dma_burst() {
    let make = |lcd| {
        let mut s = fixture(LynxModel::LynxII, IDLE);
        set_standard_palette(&mut s);
        setup_display(
            &mut s,
            158,
            41,
            104,
            103,
            if lcd { 0x0d } else { 0x0c },
            0x2000,
        );
        // Keep the CPU at a grant boundary when injecting the sleep request.
        tamper(&mut s, |machine| machine.bus.board.bus_until = 3_101);
        until(&mut s, 3_101);
        tamper(&mut s, |machine| machine.bus.board.bus_until = 3_101);
        prepare(&mut s, 4);
        launch(&mut s);
        s
    };
    check_video_tie(
        || make(true),
        3_195,
        |s, _, after| {
            let bus = &s.machine().bus;
            assert!(bus.mikey.sleeping());
            assert_eq!(bus.mikey.lcd_ref().burst_group(), u8::from(after));
            assert_eq!(bus.board.bus_until, if after { 3_195 + 28 } else { 3_101 });
            assert_eq!(s.lynx_peek(VIDEO), 0x56);
            assert_eq!(
                &bus.mikey.lcd_ref().pens()[16..18],
                if after { &[5, 6] } else { &[0, 0] }
            );
        },
    );
    // First pixel commits after 10 header + 20 setup + 2 offset + 60 row + 10 source = 102 ticks.
    let mut baseline = make(false);
    until(&mut baseline, 3_203);
    assert_eq!(baseline.lynx_peek(VIDEO), 0x56);
    until(&mut baseline, 3_204);
    assert_eq!(baseline.lynx_peek(VIDEO), 0x96);
    let mut stolen = make(true);
    // Cold LCD DMA grant is deferred while decoding, then adds 28 burst + 10 handshake ticks.
    until(&mut stolen, 3_203 + 28 + 10);
    assert_eq!(stolen.lynx_peek(VIDEO), 0x56);
    until(&mut stolen, 3_203 + 28 + 10 + 1);
    assert_eq!(stolen.lynx_peek(VIDEO), 0x96);
}

fn restore_mid_sprite(s: &mut System<Lynx>, at: u64) {
    let expected = positional(s);
    let mut slot = s.slot();
    s.save(&mut slot).unwrap();
    let mut tools = s.lynx_file_tools().unwrap();
    let mut bytes = vec![0; tools.bound];
    let file = s.lynx_save_file(&mut bytes, &mut tools);
    until(s, at + 10);
    s.load(&mut slot).unwrap();
    assert_eq!(positional(s), expected);
    until(s, at + 10);
    let later = positional(s);
    let mut scratch = s.state_scratch();
    assert!(
        s.lynx_decode(&expected[..expected.len() - 1], &mut scratch)
            .is_err()
    );
    assert_eq!(positional(s), later);
    s.lynx_decode(&expected, &mut scratch).unwrap();
    assert_eq!(positional(s), expected);
    match file {
        Ok(len) => {
            until(s, at + 10);
            bytes[len - 1] ^= 0x80;
            assert!(s.lynx_load_file(&bytes[..len], &mut tools).is_err());
            assert_eq!(positional(s), later);
            bytes[len - 1] ^= 0x80;
            s.lynx_load_file(&bytes[..len], &mut tools).unwrap();
        }
        Err(Error::SchemaDrift(key)) => assert!(matches!(&key.tag, b"LXBD" | b"SUZY")),
        Err(error) => panic!("unexpected File error: {error:?}"),
    }
    assert_eq!(positional(s), expected);
}

fn irq_fixture() -> System<Lynx> {
    // At IRQ wake, mask Timer 6, clear its pending bit and go back to
    // CPUSLEEP. Reset keeps CPU I set; no handler is entered.
    let mut s = fixture(
        LynxModel::LynxII,
        &[
            0x64, 0x00, 0x9c, 0x19, 0xfd, 0xa9, 0x40, 0x8d, 0x80, 0xfd, 0x9c, 0x91, 0xfd, 0x80,
            0xfe,
        ],
    );
    set_standard_palette(&mut s);
    setup_display(&mut s, 158, 41, 104, 0, 0x0d, 0x2000);
    prepare(&mut s, 96);
    mikey_write(&mut s, 0x1a, 0);
    mikey_write(&mut s, 0x19, 0x8e);
    launch(&mut s);
    until(&mut s, 15);
    s
}

#[test]
fn lynx_mid_sprite_irq_stop_split_restore() {
    let mut straight = irq_fixture();
    let field = straight.lynx_field();
    let mut straight_arena = LynxVideoArena::new();
    let mut writer = straight_arena.writer();
    let mut pcm = Pcm::default();
    let mut recovery = straight.slot();
    assert!(matches!(
        straight.run_lynx_field_av(field, &mut recovery, &mut writer, &mut pcm),
        RunOutcome::Reached(_)
    ));
    let expected = straight.finish_lynx_field(field, writer).unwrap();
    assert!(!expected.codes.is_empty());
    assert!(expected.digest().is_some());
    assert!(!busy(&straight));

    let mut split = irq_fixture();
    let mut arena = LynxVideoArena::new();
    let mut writer = arena.writer();
    let mut split_pcm = Pcm::default();
    let mut watch = armed(Some((u32::from(VIDEO), false)));
    let RunOutcome::Stopped { cut, stops } =
        capture_av(&mut split, &mut watch, 1000, &mut writer, &mut split_pcm)
    else {
        panic!("Suzy RAM probe did not stop");
    };
    assert!(stops[0].pending);
    assert_eq!(split.lynx_peek(VIDEO), 0x56);
    let mut prefix = irq_fixture();
    until(&mut prefix, cut.edge);
    assert_eq!(positional(&split), positional(&prefix));
    restore_mid_sprite(&mut split, cut.edge);

    // Advance to the CPU's granted Timer 6 MMIO write, still before its
    // effect. Retain the suspended renderer alongside the CPU receipt.
    let mut after_irq = irq_fixture();
    until(&mut after_irq, 896);
    let effect = before_access(&mut after_irq, 0xfd19);
    let grant_cut = after_irq.cut().edge;
    assert!(grant_cut < effect);
    assert!(busy(&after_irq));
    assert!(!after_irq.machine().bus.mikey.sleeping());
    assert!(!after_irq.machine().bus.mikey.done_pending());
    assert!(matches!(capture_av(
        &mut split, &mut armed(None), grant_cut, &mut writer, &mut split_pcm,
    ), RunOutcome::Reached(t) if t.edge == grant_cut));
    assert_eq!(positional(&split), positional(&after_irq));
    restore_mid_sprite(&mut split, grant_cut);

    let mut recovery = split.slot();
    assert!(matches!(
        split.run_lynx_field_av(field, &mut recovery, &mut writer, &mut split_pcm),
        RunOutcome::Reached(_)
    ));
    let actual = split.finish_lynx_field(field, writer).unwrap();
    assert_eq!(actual.digest(), expected.digest());
    assert_eq!(actual.codes, expected.codes);
    assert_eq!(actual.spans, expected.spans);
    assert_eq!(actual.lines, expected.lines);
    assert_eq!(split_pcm, pcm);
    assert_eq!(split.lynx_ram(), straight.lynx_ram());
    assert_eq!(positional(&split), positional(&straight));
}

#[test]
#[ignore = "requires stock firmware, pinned cartridges and reviewed VID2 checkpoints in TOP_CORPUS_DIR"]
fn lynx_suzy_corpus_milestones() {
    extern crate std;
    use alloc::format;
    use core::num::NonZeroU64;
    use sha1::{Digest, Sha1};
    use std::{env, fs, path::PathBuf};
    use top_cart::lynx::{ResolveOptions, resolve};

    use super::{LynxBoot, LynxConfig, LynxInput};

    let Some(corpus) = env::var_os("TOP_CORPUS_DIR").map(PathBuf::from) else {
        return;
    };
    let oracles = corpus.join("oracles/lynx");
    let firmware = fs::read(oracles.join("lynxboot.img")).unwrap();
    let manifest = include_str!("../../../../corpus/testroms/lynx.sha1");
    let fixtures = manifest.lines().filter_map(|line| {
        let (sha, path) = line.split_once("  ")?;
        (path.contains("/sprites") || path.ends_with("/sdoneack.lnx"))
            .then(|| (sha, corpus.join("testroms/lynx").join(path)))
    });
    let commercial = "6a90e6627086e13d99bacbcaafea7ab2f6aba8a0";
    for (sha, path) in fixtures.chain(core::iter::once((
        commercial,
        oracles.join(format!("{commercial}.lyx")),
    ))) {
        let image = fs::read(path).unwrap();
        assert_eq!(format!("{:x}", Sha1::digest(&image)), sha);
        let resolved = resolve(&image, ResolveOptions::default()).unwrap();
        assert!(resolved.catalogue().is_some(), "{sha}");
        let mut s = System::<Lynx>::lynx_power_on_resolved(
            LynxConfig::default(),
            LynxBoot::from_slot(Some(&firmware)).unwrap(),
            &resolved,
            NonZeroU64::MIN,
        )
        .unwrap();

        // External checkpoint format: decimal field count, hexadecimal
        // VID2, then optional (decimal tick, hexadecimal pad bits) pairs.
        // Commercial checkpoint covers a field during gameplay.
        let checkpoint = fs::read_to_string(oracles.join(format!("{sha}.vid2"))).unwrap();
        let mut fields = checkpoint.split_ascii_whitespace();
        let count = fields.next().unwrap().parse::<u32>().unwrap();
        assert!(count != 0, "{sha}");
        let expected = u64::from_str_radix(fields.next().unwrap(), 16).unwrap();
        while let Some(tick) = fields.next() {
            let at = Time::lynx(tick.parse().unwrap());
            let buttons = u8::from_str_radix(fields.next().unwrap(), 16).unwrap();
            s.submit_lynx(
                at,
                LynxInput::Pad {
                    buttons,
                    pause: false,
                },
            )
            .unwrap();
        }
        let mut arena = LynxVideoArena::new();
        let mut recovery = s.slot();
        let mut last = None;
        for _ in 0..count {
            let field = s.lynx_field();
            let mut writer = arena.writer();
            assert!(
                matches!(
                    s.run_lynx_field_av(field, &mut recovery, &mut writer, &mut ()),
                    RunOutcome::Reached(_)
                ),
                "{sha}"
            );
            last = s.finish_lynx_field(field, writer).unwrap().digest();
        }
        assert_eq!(last, Some(expected), "{sha}");
    }
}
