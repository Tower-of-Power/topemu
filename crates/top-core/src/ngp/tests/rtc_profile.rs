// SPDX-License-Identifier: MPL-2.0
//! RTC1. The battery calendar and its alarm behind the board, the RTC boot
//! inputs and console profile, Power against the NMI gate through the real
//! pin path, and the BIOS off path. The device rules have their own tests in
//! `top-ngp`. Everything here is project-authored bytes. The stock-BIOS
//! lifecycle test is media-gated and reports a skip without `NGP_BIOS_DIR`.
use super::*;
use top_ngp::rtc::Policy;
use top_tlcs900::Registers;

const SECOND: u64 = TICKS_PER_SECOND;

/// `LD (nnnnnn),#n` with a 24-bit address.
fn store(address: u32, value: u8) -> [u8; 5] {
    let [a, b, c, _] = address.to_le_bytes();
    [0xf1, a, b, c, value]
}

/// Put the CPU to sleep in STOP mode on a RAM loop. The raster and calendar
/// keep running, which keeps second-long runs cheap, and an INT0 wake resumes
/// at the `JR` that follows the HALT.
fn sleep(s: &mut System<Ngp>) {
    for (address, value) in [
        (0x6e, 4),
        (0x6f, 0xb1),
        (0x4100, 0x05),
        (0x4101, 0x68),
        (0x4102, 0xfe),
    ] {
        poke(s, address, value);
    }
    s.access(&KEY).with_auxiliary(|m| {
        m.cpu = Cpu::new(Registers {
            pc: 0x4100,
            ..Registers::COLD
        });
    });
}

fn run_to(s: &mut System<Ngp>, end: u64) {
    if s.cut().edge < end {
        run(s, end);
    }
}

/// 2024-06-15 10:29:59, weekday 3, with an armed minute alarm for 10:30 and
/// INT0 in edge mode. The first second boundary is the carry.
fn arm_alarm(s: &mut System<Ngp>) {
    poke(s, 0x7b, 4);
    for (address, value) in (0x91..=0x97).zip([0x24, 0x06, 0x15, 0x10, 0x29, 0x59, 3]) {
        poke(s, address, value);
    }
    for (address, value) in [(0x90, 1), (0x99, 0x10), (0x9a, 0x30), (0x90, 3)] {
        poke(s, address, value);
    }
}

fn armed() -> System<Ngp> {
    let mut s = fixture(Model::Ngpc);
    sleep(&mut s);
    arm_alarm(&mut s);
    s
}

fn int0(s: &System<Ngp>) -> bool {
    s.machine().mcu.pending(Source::Int0)
}

#[test]
fn alarm_raises_edge_mode_int0_at_the_carry_across_cuts_and_restores() {
    let mut s = armed();
    run(&mut s, SECOND);
    // The carry is due at the exclusive cut and has not run yet.
    assert!(!int0(&s) && !s.machine().rtc.line());
    let mut resumed = restore(&s);
    run(&mut s, SECOND + 1);
    run(&mut resumed, SECOND + 1);
    for machine in [&s, &resumed] {
        assert_eq!(machine.ngp_peek(0x95), 0x30);
        assert!(machine.machine().rtc.line());
        assert!(int0(machine), "the alarm raised enabled edge-mode INT0");
    }
    assert_eq!(hash(&mut s), hash(&mut resumed));
    // Disarm after the carry: the line drops, the latched edge stays pending.
    poke(&mut s, 0x90, 1);
    assert!(!s.machine().rtc.line());
    assert!(!s.machine().mcu.level(Source::Int0));
    assert!(int0(&s));
    let mut again = restore(&s);
    run(&mut s, SECOND + 5000);
    run(&mut again, SECOND + 5000);
    assert_eq!(hash(&mut s), hash(&mut again));
}

#[test]
fn a_disarm_before_the_carry_leaves_no_match() {
    for placement in [0, 1] {
        let mut s = armed();
        run(&mut s, SECOND - placement);
        poke(&mut s, 0x90, 1);
        let mut resumed = restore(&s);
        run(&mut s, SECOND + 1);
        run(&mut resumed, SECOND + 1);
        for machine in [&s, &resumed] {
            assert!(!int0(machine) && !machine.machine().rtc.line());
            assert_eq!(machine.ngp_peek(0x95), 0x30, "the calendar still rolls");
        }
        assert_eq!(hash(&mut s), hash(&mut resumed));
    }
}

#[test]
fn phase_and_pending_alarm_are_restored_exactly() {
    let mut s = armed();
    let mid = SECOND / 2 + 37;
    run(&mut s, mid);
    let mut resumed = restore(&s);
    assert_eq!(resumed.machine().rtc, s.machine().rtc);
    let profile = s.ngp_console_profile();
    assert_eq!(profile.rtc.phase, 6_144_037);
    assert_eq!(resumed.ngp_console_profile().rtc, profile.rtc);
    assert!(profile.rtc.selected == 6 && !profile.rtc.line);
    // A cut on the due edge already carries the second into the profile.
    run(&mut s, SECOND);
    let due = s.ngp_console_profile().rtc;
    assert_eq!((due.fields[4], due.phase, due.line), (0x30, 0, true));
    run(&mut s, SECOND + 1);
    run(&mut resumed, SECOND + 1);
    let mut held = restore(&s);
    assert!(held.machine().rtc.line() && int0(&held));
    assert_eq!(hash(&mut s), hash(&mut resumed));
    assert_eq!(hash(&mut s), hash(&mut held));
}

#[test]
fn a_held_alarm_wakes_stop_mode_through_int0() {
    let mut s = armed();
    run(&mut s, SECOND);
    assert!(s.machine().cpu.halted());
    run(&mut s, SECOND + 40_000);
    // The wake path restarted the CPU on the loop after the HALT.
    assert!(!s.machine().cpu.halted());
    assert!(int0(&s), "a masked INT0 resumes without being acknowledged");
}

#[test]
fn gate_enable_against_power_fall_through_the_board() {
    let t = 1000;
    // A write at cut c lands before tick c. Cuts t - 1 and t precede the
    // fall, cut t + 1 follows it, so only the first two see an open gate.
    for (gate, nmi) in [(t - 1, true), (t, true), (t + 1, false)] {
        let mut s = fixture(Model::Ngpc);
        s.submit_ngp(Time::ngp(t), Input::Power(true)).unwrap();
        run(&mut s, gate);
        poke(&mut s, 0xb3, 4);
        let mut resumed = restore(&s);
        run_to(&mut s, t + 1);
        run_to(&mut resumed, t + 1);
        for machine in [&s, &resumed] {
            assert_eq!(machine.machine().mcu.pending(Source::Nmi), nmi, "{gate}");
            assert!(!machine.machine().mcu.level(Source::Nmi));
        }
        assert_eq!(hash(&mut s), hash(&mut resumed));
        // Releasing and pressing again after the gate opened is an ordinary edge.
        for machine in [&mut s, &mut resumed] {
            machine
                .access(&KEY)
                .with_auxiliary(|m| m.mcu.clear(Source::Nmi));
            machine
                .submit_ngp(Time::ngp(t + 2), Input::Power(false))
                .unwrap();
            machine
                .submit_ngp(Time::ngp(t + 3), Input::Power(true))
                .unwrap();
            run(machine, t + 4);
            assert!(machine.machine().mcu.pending(Source::Nmi));
        }
        assert_eq!(hash(&mut s), hash(&mut resumed));
    }
}

#[test]
fn forged_pin_levels_are_rejected() {
    // The NMI pin must follow Power and INT0 must follow the alarm line, or a
    // restored state would miss or invent an edge.
    for (name, source, level) in [
        ("NMI low while Power is released", Source::Nmi, false),
        ("INT0 high with no alarm line", Source::Int0, true),
    ] {
        let mut forged = hello(Model::Ngpc);
        run(&mut forged, 16_384);
        forged
            .access(&KEY)
            .with_auxiliary(|m| m.mcu.pin(source, level));
        let mut live = hello(Model::Ngpc);
        let before = hash(&mut live);
        let mut scratch = live.state_scratch();
        assert_eq!(
            live.load_ngp_positional(&snapshot(&forged), &mut scratch),
            Err(StateError::InvalidScalar),
            "{name}"
        );
        assert_eq!(live.cut(), Time::ngp(0));
        assert_eq!(hash(&mut live), before);
    }
}

fn media() -> (Box<[u8]>, Cartridge) {
    let (bios, cart) = guest_media(&[0xf1, 0, 0x40, 0, 0xa5, 0x68, 0xfe]);
    (
        bios.into(),
        Cartridge {
            image: cart.into(),
            evidence: Evidence::Auto,
            timing: Timing::IMMEDIATE,
        },
    )
}

fn boot(start: &Start) -> Result<System<Ngp>, BootError> {
    let (bios, cart) = media();
    System::ngp_boot(Model::Ngpc, bios, Some(cart), start, NonZeroU64::MIN)
}

fn calendar(s: &System<Ngp>) -> Vec<u8> {
    (0x91..=0x97).map(|a| s.ngp_peek(a)).collect()
}

const SEED: [u8; 7] = [0x25, 1, 2, 3, 4, 5, 2];

/// A machine whose guest set the clock and left bytes in both RAMs.
fn configured() -> (System<Ngp>, ConsoleProfile) {
    let mut s = boot(&Start::FIXED).unwrap();
    for (address, value) in (0x91..=0x97).zip([0x24, 6, 0x15, 0x10, 0x29, 0x30, 3]) {
        poke(&mut s, address, value);
    }
    poke(&mut s, 0x9a, 0x30);
    poke(&mut s, 0x90, 3);
    poke(&mut s, 0x4010, 0x77);
    poke(&mut s, 0x7010, 0x66);
    run(&mut s, 16_384);
    let profile = s.ngp_console_profile();
    (s, profile)
}

/// The reset vector is the battery insertion path. RAM the BIOS has run on
/// (`$6C7A`) starts in system call 0, at launch and after a host reset (#2175).
#[test]
fn retained_ram_starts_in_system_call_0_and_virgin_ram_at_reset() {
    let mut bios = media().0;
    bios[0xfe00..0xfe04].copy_from_slice(&0x00ff_0200_u32.to_le_bytes());
    let program = store(0x4020, 0x5a);
    bios[0x200..0x205].copy_from_slice(&program);
    bios[0x205..0x207].copy_from_slice(&[0x68, 0xfe]);
    let boot = |profile| {
        System::ngp_boot(
            Model::Ngpc,
            bios.clone(),
            Some(media().1),
            &Start {
                rtc: Inputs::FIXED,
                profile,
            },
            NonZeroU64::MIN,
        )
        .unwrap()
    };
    let marks = |s: &System<Ngp>| (s.ngp_peek(0x4000), s.ngp_peek(0x4020));

    let mut virgin = boot(None);
    run(&mut virgin, 16_384);
    assert_eq!(marks(&virgin), (0xa5, 0), "the reset stub ran");
    let mut unused = boot(Some(virgin.ngp_console_profile()));
    run(&mut unused, 16_384);
    assert_eq!(marks(&unused), (0xa5, 0), "$6C7A is zero");

    poke(&mut virgin, 0x6c7a, 0xa5);
    let mut retained = boot(Some(virgin.ngp_console_profile()));
    assert_eq!(retained.machine().cpu.registers().index[3], 0x6c00);
    assert_eq!(retained.ngp_peek(0x6e), 0xf0);
    assert_eq!(boot(None).ngp_peek(0x6e), 0x80);
    run(&mut retained, 16_384);
    assert_eq!(marks(&retained), (0xa5, 0x5a));

    poke(&mut virgin, 0x4000, 0);
    virgin.submit_ngp(Time::ngp(16_400), Input::Reset).unwrap();
    run(&mut virgin, 40_000);
    assert_eq!(marks(&virgin), (0, 0x5a), "the reset stub did not run");
}

#[test]
fn a_retained_profile_boots_with_its_ram_and_the_time_spent_off() {
    let (_, profile) = configured();
    assert!(profile.valid());
    assert_eq!((profile.work[0], profile.work[0x10]), (0xa5, 0x77));
    assert_eq!(profile.shared[0x10], 0x66);
    assert_eq!(profile.rtc.phase, 16_384);

    let start = |off| Start {
        rtc: Inputs::host(SEED, off),
        profile: Some(profile.clone()),
    };
    let b = boot(&start(45)).unwrap();
    // The RAM is there before the first instruction, and the BIOS-set clock
    // wins over the host seed: 10:29:30 plus 45 s crosses the minute.
    assert_eq!(b.cut(), Time::ngp(0));
    assert_eq!((b.ngp_peek(0x4010), b.ngp_peek(0x7010)), (0x77, 0x66));
    assert_eq!(calendar(&b), [0x24, 6, 0x15, 0x10, 0x30, 0x15, 3]);
    assert!(b.machine().rtc.line(), "the alarm latched while off");
    // IIMC resets to level mode: the held line is visible to the firmware as a
    // level and sets no pending request until an edge mode is selected.
    assert!(b.machine().mcu.level(Source::Int0));
    assert!(!int0(&b));
    assert_eq!(b.ngp_boot_record()[..16], Inputs::host(SEED, 45).to_bytes());

    // Replay inputs are recorded, not identity. Another elapsed time, seed or
    // profile is the same machine, and a state loads across them (#2279).
    let id = |s: &System<Ngp>| s.ngp_state_identity();
    let other_time = boot(&start(46)).unwrap();
    let mut other_seed = start(45);
    other_seed.rtc.seed = [0x26, 1, 2, 3, 4, 5, 2];
    let other_seed = boot(&other_seed).unwrap();
    let mut other_ram = profile.clone();
    other_ram.work[0x20] = 1;
    let other_ram = boot(&Start {
        rtc: Inputs::host(SEED, 45),
        profile: Some(other_ram),
    })
    .unwrap();
    for other in [&other_time, &other_seed, &other_ram] {
        assert_eq!(id(&b), id(other));
        assert_ne!(b.ngp_boot_record(), other.ngp_boot_record());
    }
    assert_eq!(calendar(&other_seed), calendar(&b));
    assert_eq!(id(&b), id(&boot(&start(45)).unwrap()));
    let mut fresh = boot(&start(45)).unwrap();
    let mut scratch = fresh.state_scratch();
    fresh
        .load_ngp_positional(&snapshot(&other_ram), &mut scratch)
        .unwrap();
    assert_eq!(snapshot(&fresh), snapshot(&other_ram));

    // Fixed: the configured calendar and phase zero, with the control byte
    // and alarm kept. Setting the calendar alone never fires a match.
    let fixed = boot(&Start {
        rtc: Inputs::fixed(SEED),
        profile: Some(profile.clone()),
    })
    .unwrap();
    assert_eq!(calendar(&fixed), SEED);
    assert_eq!(fixed.ngp_console_profile().rtc.control, 3);
    assert!(!fixed.machine().rtc.line());
}

#[test]
fn boot_refusals_are_distinct() {
    let (_, profile) = configured();
    let refused = |start: Start| boot(&start).err();
    let seed = Inputs::fixed(SEED);
    let mut bad = SEED;
    bad[2] = 0x32;
    assert_eq!(
        refused(Start {
            rtc: Inputs::fixed(bad),
            profile: None
        }),
        Some(BootError::Calendar)
    );
    assert_eq!(
        refused(Start {
            rtc: Inputs::host(SEED, 1),
            profile: None
        }),
        Some(BootError::ElapsedTime)
    );
    let mut fixed_with_time = seed;
    fixed_with_time.off_seconds = 1;
    assert_eq!(
        refused(Start {
            rtc: fixed_with_time,
            profile: Some(profile.clone())
        }),
        Some(BootError::ElapsedTime)
    );
    let mut short = profile.clone();
    short.work = vec![0; 16].into();
    let mut forged = profile.clone();
    forged.rtc.selected = 16;
    for broken in [short, forged] {
        assert_eq!(
            refused(Start {
                rtc: seed,
                profile: Some(broken)
            }),
            Some(BootError::Profile)
        );
    }
    let (bios, _) = media();
    assert_eq!(
        System::ngp_boot(
            Model::Ngpc,
            bios.clone(),
            Some(Cartridge {
                image: Box::default(),
                evidence: Evidence::Auto,
                timing: Timing::IMMEDIATE
            }),
            &Start::FIXED,
            NonZeroU64::MIN
        )
        .err(),
        Some(BootError::Cartridge)
    );
    assert_eq!(
        System::ngp_boot(
            Model::Ngpc,
            bios[..16].into(),
            None,
            &Start::FIXED,
            NonZeroU64::MIN
        )
        .err(),
        Some(BootError::Firmware)
    );
    assert!(System::ngp_bios(Model::Ngp, bios, SEED, NonZeroU64::MIN).is_ok());
}

/// Boot one recorded start and run a scripted session through odd cuts,
/// optionally restoring through a positional snapshot in the middle.
fn session(start: &Start, restore_at: Option<u64>) -> System<Ngp> {
    let script = [
        (300, Input::Pad(1)),
        (900, Input::Pad(0)),
        (5_000, Input::Power(true)),
        (6_000, Input::Power(false)),
    ];
    let build = || {
        let mut s = boot(start).unwrap();
        sleep(&mut s);
        for (at, input) in script {
            s.submit_ngp(Time::ngp(at), input).unwrap();
        }
        s
    };
    let mut s = build();
    for cut in [1, 5_001, SECOND - 1, SECOND, SECOND + 1] {
        if restore_at.is_some_and(|at| at <= cut) && s.cut().edge < cut {
            let mut fresh = build();
            let mut scratch = fresh.state_scratch();
            fresh
                .load_ngp_positional(&snapshot(&s), &mut scratch)
                .unwrap();
            s = fresh;
        }
        run_to(&mut s, cut);
    }
    run(&mut s, 2 * SECOND + 3);
    s
}

#[test]
fn replay_is_deterministic_for_both_policies_and_binds_its_inputs() {
    let (_, profile) = configured();
    let fresh = |rtc| Start { rtc, profile: None };
    let retained = |rtc| Start {
        rtc,
        profile: Some(profile.clone()),
    };
    let starts = [
        fresh(Inputs::fixed(SEED)),
        fresh(Inputs::fixed([0x26, 0x12, 0x31, 0x23, 0x59, 0x50, 4])),
        fresh(Inputs::host(SEED, 0)),
        retained(Inputs::host(SEED, 45)),
        retained(Inputs::host(SEED, 100_000)),
        retained(Inputs::fixed(SEED)),
    ];
    let mut seen = Vec::new();
    for start in &starts {
        let mut straight = session(start, None);
        let mut resumed = session(start, Some(SECOND - 1));
        let mut again = session(start, None);
        assert_eq!(hash(&mut straight), hash(&mut again), "{:?}", start.rtc);
        assert_eq!(hash(&mut straight), hash(&mut resumed), "{:?}", start.rtc);
        assert_eq!(calendar(&straight), calendar(&resumed));
        seen.push((
            straight.ngp_boot_record(),
            hash(&mut straight),
            calendar(&straight),
        ));
    }
    // Every distinct input set is a distinct recording; the host policy over
    // a virgin profile and the fixed policy with the same seed differ only in
    // the recorded policy byte, never in the calendar they produce.
    for (i, a) in seen.iter().enumerate() {
        for b in &seen[i + 1..] {
            assert_ne!(a.0, b.0);
        }
    }
    assert_eq!(seen[0].2, seen[2].2);
    assert_ne!(seen[0].2, seen[1].2);
    assert_ne!(seen[3].2, seen[4].2);
    assert_eq!(starts[2].rtc.policy, Policy::Host);
}

/// A fixture whose BIOS image holds `code` at `$FF0200`, run from there with
/// the CPU able to enter STOP and the watchdog off. `at_bios` places the
/// same bytes in work RAM instead.
fn off_path(code: &[u8], at_bios: bool) -> System<Ngp> {
    let mut s = hello(Model::Ngpc);
    poke(&mut s, 0x6e, 4);
    poke(&mut s, 0x6f, 0xb1);
    let pc = if at_bios {
        s.access(&KEY)
            .with_auxiliary(|m| m.config.bios[0x200..0x200 + code.len()].copy_from_slice(code));
        0xff_0200
    } else {
        for (i, &byte) in code.iter().enumerate() {
            poke(&mut s, 0x4100 + u32::try_from(i).unwrap(), byte);
        }
        0x4100
    };
    s.access(&KEY).with_auxiliary(|m| {
        m.cpu = Cpu::new(Registers {
            pc,
            ..Registers::COLD
        });
    });
    s
}

fn off_code(writes: &[u8]) -> Vec<u8> {
    let mut code: Vec<u8> = writes.iter().flat_map(|&v| store(0xb6, v)).collect();
    code.extend([0x05, 0x68, 0xfe]);
    code
}

#[test]
fn the_bios_off_path_is_reported_and_survives_cuts_and_restores() {
    let code = off_code(&[0x05, 0x50]);
    let end = 20_000;
    let mut straight = off_path(&code, true);
    run(&mut straight, end);
    let report = straight.ngp_shutdown().expect("marker then STOP halt");
    assert!(report.marker < report.halted && report.halted < end);
    assert!((0xff_0200..0xff_0300).contains(&report.pc));
    assert!(!straight.ngp_powered_on());
    assert_eq!(straight.ngp_peek(0xb6), 0x50);
    let expected = hash(&mut straight);
    for cut in [
        1,
        60,
        report.marker + 1,
        report.halted,
        report.halted + 1,
        5_000,
    ] {
        let mut split = off_path(&code, true);
        run(&mut split, cut);
        let mut resumed = off_path(&code, true);
        let mut scratch = resumed.state_scratch();
        resumed
            .load_ngp_positional(&snapshot(&split), &mut scratch)
            .unwrap();
        run(&mut split, end);
        run(&mut resumed, end);
        assert_eq!(hash(&mut split), expected, "split at {cut}");
        assert_eq!(hash(&mut resumed), expected, "restored at {cut}");
        assert_eq!(resumed.ngp_shutdown(), Some(report));
    }
}

#[test]
fn only_a_powered_on_bios_sequence_counts_as_shutdown() {
    let run_code = |code: &[u8], at_bios| {
        let mut s = off_path(code, at_bios);
        run(&mut s, 20_000);
        s
    };
    // The same bytes in work RAM are not the BIOS.
    assert_eq!(
        run_code(&off_code(&[0x05, 0x50]), false).ngp_shutdown(),
        None
    );
    // The battery wait: marker and STOP halt with no powered-on operation.
    let wait = run_code(&off_code(&[0x50]), true);
    assert_eq!(wait.ngp_shutdown(), None);
    assert!(!wait.ngp_powered_on());
    // A wake write between the marker and the halt cancels it.
    let woken = run_code(&off_code(&[0x05, 0x50, 0x05]), true);
    assert_eq!(woken.ngp_shutdown(), None);
    assert!(woken.ngp_powered_on());
    // Powered-on operation alone is not an off path.
    assert_eq!(run_code(&off_code(&[0x05]), true).ngp_shutdown(), None);
}

#[test]
fn the_shutdown_marker_is_pending_only_until_the_halt_or_a_wake() {
    let code = off_code(&[0x05, 0x50]);
    let mut done = off_path(&code, true);
    run(&mut done, 20_000);
    let report = done.ngp_shutdown().expect("marker then STOP halt");
    assert!(report.halted > report.marker + 1);
    let mut early = off_path(&code, true);
    run(&mut early, report.marker + 1);
    assert_eq!(early.ngp_shutdown_marker(), Some(report.marker));
    assert_eq!(early.ngp_shutdown(), None);
    assert_eq!(done.ngp_shutdown_marker(), None, "the halt completed it");
    // The battery wait and a woken sequence never leave a marker pending.
    for writes in [&[0x50][..], &[0x05, 0x50, 0x05][..]] {
        let mut s = off_path(&off_code(writes), true);
        run(&mut s, 20_000);
        assert_eq!(s.ngp_shutdown_marker(), None);
    }
    let mut ram = off_path(&off_code(&[0x05, 0x50]), false);
    run(&mut ram, 20_000);
    assert_eq!(ram.ngp_shutdown_marker(), None, "not from the BIOS");
}

/// RTC1 review nit 1: the disarm-against-carry tie through timed beats. The
/// guest stores `$01` to `$90` (disarm) from work RAM while the minute carry
/// falls before, on and after the tick on which that store lands. The landing
/// tick is measured on the same program, so no cycle count is assumed. The
/// board applies the second before it starts any beat of a tick, so the carry
/// wins the tie: the alarm matches and latches INT0 before the disarm lowers
/// the line.
#[test]
fn a_guest_disarm_on_the_carry_tick_loses_to_the_carry() {
    const COARSE: u64 = 64;
    let mut code = store(0x90, 1).to_vec();
    code.extend([0x05, 0x68, 0xfe]);
    let build = |carry: u64| {
        let mut s = off_path(&code, false);
        arm_alarm(&mut s);
        s.access(&KEY).with_auxiliary(|m| m.rtc.next = carry);
        s
    };
    // The control byte reads `$01` from the first cut that includes the store.
    // The store lands after more than the first 400 ticks (instruction fetch
    // and bus timing at the default gear), so find the cut coarsely, then tick
    // by tick.
    let mut coarse = build(SECOND);
    let mut end = 0;
    while coarse.ngp_peek(0x90) != 1 {
        end += COARSE;
        assert!(end <= 100_000, "the guest store never ran");
        run(&mut coarse, end);
    }
    let mut probe = build(SECOND);
    run(&mut probe, end - COARSE + 1);
    let landed = (end - COARSE + 1..=end)
        .find(|&cut| {
            run_to(&mut probe, cut);
            probe.ngp_peek(0x90) == 1
        })
        .map(|cut| cut - 1)
        .expect("the store lands inside the coarse window");
    assert!(landed >= 3, "the CPU needs a few ticks to reach the store");
    for (carry, matches) in [(landed - 1, true), (landed, true), (landed + 1, false)] {
        let mut s = build(carry);
        run(&mut s, landed + 40);
        assert_eq!(s.ngp_peek(0x95), 0x30, "the calendar rolls in every order");
        assert_eq!(s.ngp_peek(0x90), 1, "the store landed");
        assert!(!s.machine().rtc.line(), "the disarm lowered the line");
        assert_eq!(int0(&s), matches, "carry at {carry}, store at {landed}");
    }
}

/// Media-gated. A virgin profile, the setup screen, a guest power-off if the
/// firmware takes the press in this script, and a reboot from the profile it
/// left. Nothing here depends on a pinned digest of the firmware.
#[test]
fn stock_profile_lifecycle() {
    let Some(dir) = bios_dir("stock_profile_lifecycle") else {
        return;
    };
    for (model, name, sha1) in [
        (
            Model::Ngp,
            "ngp.bin",
            "470781ddb614d4eca11e5a3d8a97be0e04314af6",
        ),
        (
            Model::Ngpc,
            "ngpc.bin",
            "edc13192054a59be49c6d55f83b70e2510968e86",
        ),
    ] {
        let bios = std::fs::read(std::path::Path::new(&dir).join(name)).unwrap();
        assert_eq!(alloc::format!("{:x}", sha1::Sha1::digest(&bios)), sha1);
        let boot = |start: &Start, presses: &[(u64, bool)]| {
            let mut s =
                System::ngp_boot(model, bios.clone().into(), None, start, NonZeroU64::MIN).unwrap();
            for &(field, down) in presses {
                s.submit_ngp(Time::ngp(field * Grid::FIELD), Input::Power(down))
                    .unwrap();
            }
            s
        };
        // Virgin setup, then a second press that a running firmware may take
        // as the request to power off, held past its count of 31 fields.
        let presses = [(90, true), (120, false), (330, true), (370, false)];
        let mut s = boot(&Start::FIXED, &presses);
        let mut shutdown = None;
        for field in (390..=1800).step_by(30) {
            run(&mut s, field * Grid::FIELD);
            if let Some(report) = s.ngp_shutdown() {
                shutdown = Some(report);
                break;
            }
        }
        let profile = s.ngp_console_profile();
        assert!(profile.valid());
        assert!(
            profile.work.iter().any(|&b| b != 0),
            "the BIOS initialized its RAM"
        );
        match shutdown {
            Some(report) => {
                assert!(report.marker < report.halted && report.pc >= 0xff_0000);
                std::println!("{model:?} guest power-off after {} ticks", report.halted);
            }
            None => std::println!("{model:?} firmware did not shut down in this script"),
        }

        // Reboot from the profile an hour later. The BIOS-set clock advances,
        // the RAM is in place before the first instruction.
        let start = Start {
            rtc: Inputs::host(rtc::FIXED, 3600),
            profile: Some(profile.clone()),
        };
        let mut reboot = boot(&start, &[(90, true), (120, false)]);
        assert_eq!(reboot.ngp_peek(0x6c7a), profile.work[0x2c7a]);
        let expected = rtc::start(&Inputs::host(rtc::FIXED, 3600), Some(&profile.rtc)).unwrap();
        assert_eq!(calendar(&reboot), expected.calendar, "an hour on");
        let mut split = boot(&start, &[(90, true), (120, false)]);
        run(&mut split, 60 * Grid::FIELD);
        let mut resumed = boot(&start, &[(90, true), (120, false)]);
        resumed
            .load_ngp_positional(&snapshot(&split), &mut resumed.state_scratch())
            .unwrap();
        for machine in [&mut reboot, &mut split, &mut resumed] {
            run_to(machine, 300 * Grid::FIELD);
        }
        assert_eq!(hash(&mut reboot), hash(&mut split));
        assert_eq!(hash(&mut reboot), hash(&mut resumed));
        // A virgin boot of the same media never saw this profile.
        let mut virgin = boot(&Start::FIXED, &[(90, true), (120, false)]);
        run(&mut virgin, 300 * Grid::FIELD);
        assert_ne!(hash(&mut virgin), hash(&mut reboot));
    }
}
