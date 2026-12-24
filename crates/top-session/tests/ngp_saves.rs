// SPDX-License-Identifier: MPL-2.0
//! PERSIST1 at the session boundary: a store load becomes the boot inputs, and
//! only confirmed cuts reach the writer. Project-authored bytes only: the
//! paired reset stub and tiny guest programs, no firmware and no game.
use core::num::NonZeroU64;
use top_core::{
    Play, RunOutcome, System, Time,
    cartridge::ngp::{Evidence, Timing},
    ngp::{
        BIOS_LEN, Backup, Cartridge, Model, Ngp, NgpExt, NgpViewExt,
        persist::{
            Lineage, MemFiles, Notice, Phase, ProfileBody, Pumped, Skipped, Store, Terminal,
        },
    },
};
use top_host_api::clock::{CivilTime, ClockChoice, HostInstant};
use top_session::{
    NgpConfirmed, NgpOpenError, NgpSaves, ngp_cartridge_key, ngp_open_factory_saves, ngp_open_saves,
};

/// Saturday, 2024-06-15 10:29:59.
const WALL: CivilTime = CivilTime::new(1_718_447_399).unwrap();
const NOW: u64 = 1_800_000_000;
const SECOND: u64 = 12_288_000;

/// The host at `utc` in a zone where the player's wall shows [`WALL`].
fn host(utc: u64) -> ClockChoice {
    let ahead = i128::from(WALL.seconds()) - i128::from(utc);
    ClockChoice::Host(HostInstant {
        utc,
        offset_seconds: ahead.try_into().unwrap(),
    })
}

/// The paired reset stub of the synthetic fixtures, and optionally a BIOS-space
/// shutdown routine the cartridge jumps to.
fn bios(shutdown: bool) -> Vec<u8> {
    let mut bios = vec![0xff; BIOS_LEN];
    let reset = [
        6, 7, 0x47, 0, 0x6c, 0, 0, 0x08, 0x3c, 0x20, 0x08, 0x3d, 0xff, 0x08, 0x3e, 0x80, 0x08,
        0x3f, 0x7f, 0x08, 0x5c, 0xff, 0x08, 0x5d, 0xff, 0x08, 0x68, 0x17, 0x08, 0x69, 0x17, 0x08,
        0x6a, 0x10, 0xf1, 0, 0x40, 0, 0, 0xe2, 0x1c, 0, 0x20, 0x20, 0xb0, 0xd8,
    ];
    bios[..reset.len()].copy_from_slice(&reset);
    bios[0xff00..0xff04].copy_from_slice(&[0, 0, 0xff, 0]);
    if shutdown {
        let store = |address: u8, value: u8| [0xf1, address, 0, 0, value];
        let mut code = Vec::new();
        for (address, value) in [(0x6e, 4), (0x6f, 0xb1), (0xb6, 0x05), (0xb6, 0x50)] {
            code.extend(store(address, value));
        }
        code.extend([0x05, 0x68, 0xfe]);
        bios[0x200..0x200 + code.len()].copy_from_slice(&code);
    }
    bios
}

/// A cartridge whose entry runs `program`.
fn cart(title: &[u8; 12], program: &[u8]) -> Vec<u8> {
    let mut cart = vec![0xff; 0x8_0000];
    cart[..64].fill(0);
    cart[..28].copy_from_slice(b" LICENSED BY SNK CORPORATION");
    cart[28..32].copy_from_slice(&0x20_0040u32.to_le_bytes());
    cart[35] = 16;
    cart[36..48].copy_from_slice(title);
    cart[64..64 + program.len()].copy_from_slice(program);
    cart
}

/// Stop the watchdog, which is on at reset and would fire after 2^17 ticks,
/// then `LD (4000+n),value` and a loop.
fn writes(n: u8, value: u8) -> Vec<u8> {
    let mut code = vec![0xf1, 0x6e, 0, 0, 0, 0xf1, 0x6f, 0, 0, 0xb1];
    code.extend([0xf1, n, 0x40, 0, value, 0x68, 0xfe]);
    code
}

fn game_a() -> Cartridge {
    cartridge(cart(b"TOPEMU GAME1", &writes(0, 0xa5)))
}

fn game_b() -> Cartridge {
    cartridge(cart(b"TOPEMU GAME2", &writes(1, 0xb5)))
}

fn cartridge(image: Vec<u8>) -> Cartridge {
    Cartridge {
        image: image.into(),
        evidence: Evidence::Auto,
        timing: Timing::IMMEDIATE,
    }
}

struct Session {
    system: System<Ngp>,
    saves: NgpSaves,
}

fn run(system: &mut System<Ngp>, end: u64) {
    let target = Time::ngp(end);
    let mut slot = system.slot();
    assert_eq!(
        system.run_until(&mut Play, target, &mut slot),
        RunOutcome::Reached(target)
    );
}

fn open(
    store: &mut Store<MemFiles>,
    model: Model,
    game: &Cartridge,
    shutdown: bool,
    now: u64,
) -> Session {
    open_at(store, model, game, shutdown, host(now))
}

fn open_at(
    store: &mut Store<MemFiles>,
    model: Model,
    game: &Cartridge,
    shutdown: bool,
    clock: ClockChoice,
) -> Session {
    let key = ngp_cartridge_key(Some(game)).unwrap();
    let loaded = store.load(model as u8, key).unwrap();
    let opened = ngp_open_saves(model, Some(game), &loaded, clock).unwrap();
    let cartridge = Cartridge {
        image: game.image.clone(),
        evidence: game.evidence,
        timing: game.timing,
    };
    let system = System::<Ngp>::ngp_boot_saved(
        model,
        bios(shutdown).into(),
        Some(cartridge),
        &opened.start,
        opened.flash.as_ref(),
        NonZeroU64::MIN,
    )
    .unwrap();
    Session {
        system,
        saves: opened.saves,
    }
}

fn save(store: &mut Store<MemFiles>, s: &mut Session, anchor: u64) -> Option<Pumped> {
    s.saves.confirm(&s.system, anchor);
    s.saves.writer().pump(store).ok()
}

#[test]
fn a_confirmed_cut_survives_close_and_reopen_and_the_clock_advances() {
    let mut store = Store::new(MemFiles::default());
    let mut a = open(&mut store, Model::Ngpc, &game_a(), false, NOW);
    assert_eq!(a.system.ngp_peek(0x4000), 0);
    run(&mut a.system, 16_384);
    assert_eq!(a.system.ngp_peek(0x4000), 0xa5);
    assert_eq!(save(&mut store, &mut a, NOW), Some(Pumped::Committed));
    // Nothing changed: the next confirmed cut writes nothing.
    run(&mut a.system, 17_000);
    assert_eq!(save(&mut store, &mut a, NOW + 1), Some(Pumped::Idle));
    // Reopen an hour later: the RAM is in place and the elapsed time recorded.
    let again = open(&mut store, Model::Ngpc, &game_a(), false, NOW + 3600);
    assert_eq!(again.system.ngp_peek(0x4000), 0xa5);
    assert_eq!(again.system.ngp_boot_record()[8..16], 3600u64.to_be_bytes());
    // The other model never saw this profile.
    let mono = open(&mut store, Model::Ngp, &game_a(), false, NOW + 3600);
    assert_eq!(mono.system.ngp_peek(0x4000), 0);
}

#[test]
fn a_saves_b_advances_the_shared_profile_and_an_old_a_state_cannot_undo_it() {
    let mut store = Store::new(MemFiles::default());
    let mut a = open(&mut store, Model::Ngpc, &game_a(), false, NOW);
    run(&mut a.system, 16_384);
    assert_eq!(save(&mut store, &mut a, NOW), Some(Pumped::Committed));
    let mut b = open(&mut store, Model::Ngpc, &game_b(), false, NOW + 10);
    assert_eq!(b.system.ngp_peek(0x4000), 0xa5, "B sees A's profile");
    run(&mut b.system, 16_384);
    assert_eq!(save(&mut store, &mut b, NOW + 10), Some(Pumped::Committed));
    let after_b = store.files().files.clone();
    // The player loads an old state of game A: a foreign timeline.
    a.saves.restore(Lineage::Foreign);
    assert!(a.saves.detached());
    assert_eq!(a.saves.take_notice(), Some(Notice::Detached));
    run(&mut a.system, 17_000);
    // A detached writer builds no images at all (ADR-0019 D7: nothing
    // reattaches or flushes), so the cut is skipped before the writer.
    assert_eq!(a.saves.confirm(&a.system, NOW + 20), NgpConfirmed::Skipped);
    assert_eq!(a.saves.writer().pump(&mut store), Ok(Pumped::Idle));
    assert_eq!(store.files().files, after_b, "the store is byte-identical");
    // Reloading A keeps B's profile: B's byte at `$4001` is there. `$4000` is
    // zero because this fixture's reset stub clears it on every boot, B's
    // included, so B's saved profile (not A's older one) is what loads.
    let reload = open(&mut store, Model::Ngpc, &game_a(), false, NOW + 30);
    assert_eq!(
        (
            reload.system.ngp_peek(0x4000),
            reload.system.ngp_peek(0x4001)
        ),
        (0, 0xb5)
    );
}

#[test]
fn two_sessions_from_one_load_cannot_both_publish() {
    let mut store = Store::new(MemFiles::default());
    let mut a = open(&mut store, Model::Ngpc, &game_a(), false, NOW);
    let mut b = open(&mut store, Model::Ngpc, &game_b(), false, NOW);
    run(&mut a.system, 16_384);
    run(&mut b.system, 16_384);
    assert_eq!(save(&mut store, &mut a, NOW), Some(Pumped::Committed));
    assert_eq!(save(&mut store, &mut b, NOW), Some(Pumped::Detached));
    assert!(b.saves.detached());
    assert_eq!(b.saves.take_notice(), Some(Notice::Detached));
    let reload = open(&mut store, Model::Ngpc, &game_b(), false, NOW + 1);
    assert_eq!(
        (
            reload.system.ngp_peek(0x4000),
            reload.system.ngp_peek(0x4001)
        ),
        (0xa5, 0),
        "only the first writer's profile is durable"
    );
}

#[test]
fn a_retained_restore_keeps_confirmation_going() {
    let mut store = Store::new(MemFiles::default());
    let mut a = open(&mut store, Model::Ngpc, &game_a(), false, NOW);
    run(&mut a.system, 16_384);
    a.saves.restore(Lineage::Retained { cut: 100 });
    assert!(!a.saves.detached());
    assert_eq!(save(&mut store, &mut a, NOW), Some(Pumped::Committed));
}

#[test]
fn a_frontend_close_fences_publication_and_presses_power() {
    let mut store = Store::new(MemFiles::default());
    let mut a = open(&mut store, Model::Ngpc, &game_a(), false, NOW);
    run(&mut a.system, 16_384);
    assert_eq!(save(&mut store, &mut a, NOW), Some(Pumped::Committed));
    a.saves.request_close(&mut a.system).unwrap();
    assert_eq!(a.saves.writer().fence().phase(), Phase::Close);
    assert_eq!(
        a.saves.writer().fence().deadline(),
        Some(16_384 + top_core::ngp::persist::FENCE_TICKS)
    );
    run(&mut a.system, 17_000);
    assert_eq!(a.saves.confirm(&a.system, NOW + 5), NgpConfirmed::Skipped);
}

#[test]
fn a_bios_shutdown_is_the_terminal_cut_and_ends_the_writer() {
    let mut store = Store::new(MemFiles::default());
    let game = cartridge(cart(b"TOPEMU DOWN1", &[0x1b, 0x00, 0x02, 0xff, 0x68, 0xfe]));
    let mut s = open(&mut store, Model::Ngpc, &game, true, NOW);
    let mut step = 20_000;
    while s.system.ngp_shutdown().is_none() {
        run(&mut s.system, step);
        step += 20_000;
        assert!(step < 400_000, "the shutdown routine ran");
    }
    let report = s.system.ngp_shutdown().unwrap();
    assert!(report.marker < report.halted && report.pc >= 0xff_0000);
    assert_eq!(
        s.saves.confirm(&s.system, NOW + 9),
        NgpConfirmed::Terminal(Terminal::Queued)
    );
    assert_eq!(s.saves.writer().pump(&mut store), Ok(Pumped::Committed));
    assert!(s.saves.writer().finished());
    assert_eq!(
        s.saves.confirm(&s.system, NOW + 10),
        NgpConfirmed::Terminal(Terminal::Skipped(Skipped::Ended))
    );
    // Reopen: the profile left by the shutdown is retained. The console ran for
    // less than a second, so all of the time since the start is made up for.
    let again = open(&mut store, Model::Ngpc, &game, true, NOW + 100);
    assert_eq!(again.system.ngp_boot_record()[8..16], 100u64.to_be_bytes());
}

#[test]
fn a_member_of_another_model_or_cartridge_is_refused_by_the_open() {
    let mut store = Store::new(MemFiles::default());
    let mut a = open(&mut store, Model::Ngpc, &game_a(), false, NOW);
    run(&mut a.system, 16_384);
    assert_eq!(save(&mut store, &mut a, NOW), Some(Pumped::Committed));
    // A flash member offered to a session with no cartridge.
    let key = ngp_cartridge_key(Some(&game_a())).unwrap();
    let loaded = store.load(Model::Ngpc as u8, key).unwrap();
    let wrong = ngp_open_saves(Model::Ngpc, None, &loaded, ClockChoice::Fixed(WALL));
    assert_eq!(wrong.err(), Some(NgpOpenError::NoCartridge));
    // The Pocket profile offered to the Color model.
    let mut mono = open(&mut store, Model::Ngp, &game_a(), false, NOW);
    run(&mut mono.system, 16_384);
    assert_eq!(save(&mut store, &mut mono, NOW), Some(Pumped::Committed));
    let loaded = store.load(Model::Ngp as u8, key).unwrap();
    let wrong = ngp_open_saves(
        Model::Ngpc,
        Some(&game_a()),
        &loaded,
        ClockChoice::Fixed(WALL),
    );
    assert_eq!(wrong.err(), Some(NgpOpenError::Model));
}

/// The clock part of the durable profile: its anchor and the chip.
fn saved_clock(store: &mut Store<MemFiles>, game: &Cartridge) -> (u64, Backup) {
    let key = ngp_cartridge_key(Some(game)).unwrap();
    let loaded = store.load(Model::Ngpc as u8, key).unwrap();
    let (body, _) = ProfileBody::open(&loaded.profile.unwrap()).unwrap();
    (body.anchor, body.rtc)
}

fn calendar(s: &Session) -> [u8; 7] {
    s.system.ngp_rtc_view().calendar
}

#[test]
fn a_pause_is_made_up_for_and_fast_forward_leaves_no_anchor_in_the_future() {
    let mut store = Store::new(MemFiles::default());
    let mut a = open(&mut store, Model::Ngpc, &game_a(), false, NOW);
    run(&mut a.system, 3 * SECOND);
    // Three seconds of play in two hours of the host.
    assert_eq!(
        save(&mut store, &mut a, NOW + 7200),
        Some(Pumped::Committed)
    );
    assert_eq!(saved_clock(&mut store, &game_a()).0, NOW + 3);
    let again = open(&mut store, Model::Ngpc, &game_a(), false, NOW + 7200);
    assert_eq!(calendar(&again)[..6], [0x24, 0x06, 0x15, 0x12, 0x29, 0x59]);

    // Three seconds of play in one of the host.
    let mut store = Store::new(MemFiles::default());
    let mut a = open(&mut store, Model::Ngpc, &game_a(), false, NOW);
    run(&mut a.system, 3 * SECOND);
    assert_eq!(save(&mut store, &mut a, NOW + 1), Some(Pumped::Committed));
    assert_eq!(saved_clock(&mut store, &game_a()).0, NOW + 1);
}

#[test]
fn a_guest_that_sets_its_date_is_not_corrected_at_the_next_start() {
    let mut store = Store::new(MemFiles::default());
    // The hour becomes 20, and then a byte of work RAM makes the profile dirty.
    let mut program = vec![0xf1, 0x94, 0, 0, 0x20];
    program.extend(writes(0, 0xa5));
    let game = cartridge(cart(b"TOPEMU CLOCK", &program));
    let mut a = open(&mut store, Model::Ngpc, &game, false, NOW);
    run(&mut a.system, 16_384);
    assert_eq!(a.system.ngp_rtc_view().date_writes, 1);
    // Two hours of pause came before the guest set its date.
    assert_eq!(
        save(&mut store, &mut a, NOW + 7200),
        Some(Pumped::Committed)
    );
    assert_eq!(saved_clock(&mut store, &game).0, NOW + 7200);
    let again = open(&mut store, Model::Ngpc, &game, false, NOW + 7200);
    assert_eq!(calendar(&again)[3], 0x20);
}

#[test]
fn a_fixed_date_leaves_the_saved_clock_as_it_was() {
    let fixed = ClockChoice::Fixed(CivilTime::Y2000);
    let mut store = Store::new(MemFiles::default());
    let mut a = open(&mut store, Model::Ngpc, &game_a(), false, NOW);
    run(&mut a.system, 16_384);
    save(&mut store, &mut a, NOW);
    let before = saved_clock(&mut store, &game_a());

    let mut b = open_at(&mut store, Model::Ngpc, &game_b(), false, fixed);
    assert_eq!(calendar(&b), [0, 1, 1, 0, 0, 0, 6]);
    run(&mut b.system, 2 * SECOND);
    assert_eq!(
        save(&mut store, &mut b, NOW + 900),
        Some(Pumped::Committed),
        "the work RAM is saved"
    );
    assert_eq!(saved_clock(&mut store, &game_a()), before);
    // The player's own clock goes on.
    let again = open(&mut store, Model::Ngpc, &game_a(), false, NOW + 3600);
    assert_eq!(again.system.ngp_peek(0x4001), 0xb5);
    assert_eq!(calendar(&again)[..6], [0x24, 0x06, 0x15, 0x11, 0x29, 0x59]);
}

#[test]
fn a_profile_first_written_under_a_fixed_date_has_no_clock_to_go_on_from() {
    let fixed = ClockChoice::Fixed(CivilTime::Y2000);
    let mut store = Store::new(MemFiles::default());
    let mut a = open_at(&mut store, Model::Ngpc, &game_b(), false, fixed);
    run(&mut a.system, 2 * SECOND);
    assert_eq!(save(&mut store, &mut a, NOW), Some(Pumped::Committed));
    assert_eq!(saved_clock(&mut store, &game_b()).0, 0);
    let mut b = open(&mut store, Model::Ngpc, &game_a(), false, NOW + 60);
    assert_eq!(b.system.ngp_peek(0x4001), 0xb5, "the work RAM is there");
    assert_eq!(calendar(&b)[..6], [0x24, 0x06, 0x15, 0x10, 0x29, 0x59]);
    run(&mut b.system, 16_384);
    save(&mut store, &mut b, NOW + 60);
    assert_eq!(saved_clock(&mut store, &game_a()).0, NOW + 60);
}

#[test]
fn an_entered_date_replaces_the_saved_one_and_is_saved() {
    let mut store = Store::new(MemFiles::default());
    let mut a = open(&mut store, Model::Ngpc, &game_b(), false, NOW);
    run(&mut a.system, 16_384);
    save(&mut store, &mut a, NOW);
    let entered = ClockChoice::Entered(CivilTime::Y2000);
    let mut b = open_at(&mut store, Model::Ngpc, &game_a(), false, entered);
    assert_eq!(calendar(&b), [0, 1, 1, 0, 0, 0, 6]);
    run(&mut b.system, 16_384);
    save(&mut store, &mut b, NOW + 500);
    assert_eq!(saved_clock(&mut store, &game_a()).0, NOW + 500);
    let again = open(&mut store, Model::Ngpc, &game_a(), false, NOW + 560);
    assert_eq!(calendar(&again)[..6], [0, 1, 1, 0, 1, 0]);
}

#[test]
fn an_entered_date_waits_for_the_hosts_time() {
    let mut store = Store::new(MemFiles::default());
    let entered = ClockChoice::Entered(CivilTime::Y2000);
    let mut a = open_at(&mut store, Model::Ngpc, &game_a(), false, entered);
    // A cut before the host said what time it is.
    a.saves.confirm(&a.system, 0);
    run(&mut a.system, 16_384);
    assert_eq!(save(&mut store, &mut a, NOW), Some(Pumped::Committed));
    assert_eq!(saved_clock(&mut store, &game_a()).0, NOW);
}

#[test]
fn a_factory_restore_under_a_fixed_date_drops_the_saved_clock() {
    let mut store = Store::new(MemFiles::default());
    let mut a = open(&mut store, Model::Ngpc, &game_b(), false, NOW);
    run(&mut a.system, 16_384);
    save(&mut store, &mut a, NOW);

    let game = game_a();
    let key = ngp_cartridge_key(Some(&game)).unwrap();
    let loaded = store.load(Model::Ngpc as u8, key).unwrap();
    let fixed = ClockChoice::Fixed(CivilTime::Y2000);
    let opened = ngp_open_factory_saves(Model::Ngpc, Some(&game), &loaded, fixed).unwrap();
    let mut b = Session {
        system: System::<Ngp>::ngp_boot_saved(
            Model::Ngpc,
            bios(false).into(),
            Some(game),
            &opened.start,
            opened.flash.as_ref(),
            NonZeroU64::MIN,
        )
        .unwrap(),
        saves: opened.saves,
    };
    run(&mut b.system, 16_384);
    assert_eq!(save(&mut store, &mut b, NOW + 5), Some(Pumped::Committed));
    assert_eq!(saved_clock(&mut store, &game_a()).0, 0);
    let again = open(&mut store, Model::Ngpc, &game_a(), false, NOW + 3600);
    assert_eq!(calendar(&again)[..6], [0x24, 0x06, 0x15, 0x10, 0x29, 0x59]);
}
