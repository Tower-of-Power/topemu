// SPDX-License-Identifier: MPL-2.0
//! F-NG-PERSIST (#893) acceptance tests for ADR-0021 "Durable storage" (plan D9).
//!
//! Uses only tiny project-authored 68000/Z80 synthetic ROMs (no BIOS, no game
//! ROM, no dumps). Covers:
//! - A/B/A (game A -> game B saves to same cabinet & card -> old state of A -> unload)
//! - multiple memory cards, eject/reinsert, write-protect, export
//! - stale concurrent writers (conflict detaches every key of the losing session)
//! - retry after every publication step (member writes, manifest before/after rename)
//! - run-ahead speculative rollback (discarded speculation never publishes)
//! - BIOS-change migration policy (Keep, `FreshGeneration`, `NewCabinet`)
//! - RTC battery continuity, reset behaviour, Fixed/Host/Sealed replay
use core::num::NonZeroU64;
use top_core::neogeo::prelude::*;
use top_core::{
    Play, RunOutcome, System, Time,
    neogeo::{
        Board, CART_RAM_8K_BYTES, CartRamProfile, Cartridge, Firmware, Fit, Input, NeoGeo,
        board::MEMCARD_BYTES,
        rtc::{Calendar, RtcPolicy},
    },
};
use top_session::{
    NeoGeoOpenRequest, NeoGeoRtcChoice, NeoGeoSaves, neogeo_cart_ram_boot, neogeo_open_saves,
    neogeo_persist::{
        BiosChangePolicy, CabinetId, CardBody, CardId, CartRamKey, Confirm, Lineage, MemFiles,
        Notice, Outcome, Pumped, Skipped, Store,
    },
};

const NOW: u64 = 1_800_000_000;
const BASE_CAL: Calendar = Calendar {
    year: 26,
    month: 12,
    weekday: 5,
    day: 18,
    hour: 12,
    minute: 0,
    second: 0,
};
const OTHER_CAL: Calendar = Calendar {
    year: 31,
    month: 1,
    weekday: 3,
    day: 1,
    hour: 0,
    minute: 0,
    second: 0,
};
const CAB_1: CabinetId = CabinetId([0x11; 16]);
const CAB_2: CabinetId = CabinetId([0x22; 16]);
const CARD_A: CardId = CardId([0xaa; 16]);
const CARD_B: CardId = CardId([0xbb; 16]);

fn words(out: &mut [u8], at: usize, code: &[u16]) {
    for (i, word) in code.iter().enumerate() {
        out[at + 2 * i..at + 2 * i + 2].copy_from_slice(&word.to_be_bytes());
    }
}

/// Synthetic firmware tagged by `bios_tag` so two distinct BIOS images produce
/// distinct SHA-256 digests. Jumps straight into cartridge code at `$000100`.
fn firmware(board: Board, bios_tag: u8) -> Firmware {
    let mut bios = vec![0u8; 0x2_0000];
    bios[..8].copy_from_slice(&[0x00, 0x10, 0xf3, 0x00, 0x00, 0xc0, 0x01, 0x00]);
    bios[0x1fff0] = bios_tag;
    words(
        &mut bios,
        0x100,
        &[
            0x13fc, 0x0000, 0x003a, 0x0013, // MOVE.B #0,$3A0013.l (cartridge vectors)
            0x4ef9, 0x0000, 0x0100, // JMP $000100.l
        ],
    );
    let (sm1, sfix) = if board.has_system_pair() {
        (
            Some(vec![0x76u8; 0x2_0000].into_boxed_slice()),
            Some(vec![0u8; 0x2_0000].into_boxed_slice()),
        )
    } else {
        (None, None)
    };
    Firmware::new(
        board,
        bios.into_boxed_slice(),
        sm1,
        sfix,
        vec![0u8; 0x1_0000].into_boxed_slice(),
    )
    .unwrap()
}

/// Synthetic cartridge that unlocks backup RAM (Q6) and card locks (Q2/Q3),
/// writes `backup_val` to `$D00000 + backup_off`, writes `card_val` to card
/// word `$800000 + 2 * card_off`, then spins kicking the watchdog.
#[allow(clippy::cast_possible_truncation)]
fn cart(backup_off: u32, backup_val: u8, card_off: u32, card_val: u8) -> Cartridge {
    let mut p = vec![0u8; 0x10_0000];
    let mut code = Vec::new();
    // Unlock backup RAM (Q6 set at $3A001D) and card locks (Q2 clear at $3A0005, Q3 set at $3A0017).
    code.extend([
        0x13fc, 0x0000, 0x003a, 0x001d, // MOVE.B #0,$3A001D
        0x13fc, 0x0000, 0x003a, 0x0005, // MOVE.B #0,$3A0005
        0x13fc, 0x0000, 0x003a, 0x0017, // MOVE.B #0,$3A0017
    ]);
    let b_addr = 0x00d0_0000 + backup_off;
    code.extend([
        0x13fc,
        u16::from(backup_val),
        (b_addr >> 16) as u16,
        (b_addr & 0xffff) as u16,
    ]);
    let c_addr = 0x0080_0000 + 2 * card_off;
    code.extend([
        0x33fc,
        u16::from(card_val),
        (c_addr >> 16) as u16,
        (c_addr & 0xffff) as u16,
    ]);
    // Loop kicking the watchdog.
    code.extend([
        0x13fc, 0x0000, 0x0030, 0x0001, // MOVE.B #0,$300001
        0x60f6, // BRA.S loop
    ]);
    words(&mut p, 0x100, &code);
    Cartridge {
        p: p.into_boxed_slice(),
        m1: vec![0x76u8; 0x1_0000].into_boxed_slice(),
        ..Cartridge::default()
    }
}

struct Harness {
    system: System<NeoGeo>,
    saves: NeoGeoSaves,
    bios_change: Option<top_session::neogeo_persist::BiosChangeNotice>,
    rtc_seed: Option<top_session::NeoGeoRtcSeed>,
}

#[allow(clippy::too_many_arguments)]
fn open_session(
    store: &mut Store<MemFiles>,
    board: Board,
    bios_tag: u8,
    cabinet_id: Option<CabinetId>,
    card_id: Option<CardId>,
    rtc: NeoGeoRtcChoice,
    bios_policy: BiosChangePolicy,
    cartridge: Cartridge,
) -> Harness {
    let fw = firmware(board, bios_tag);
    // Compute the exact BIOS SHA-256 the machine uses.
    let probe = System::neogeo_boot(board, fw.clone(), None, NonZeroU64::MIN).unwrap();
    let bios_sha256 = probe.neogeo_bios_sha256();
    let loaded = store.load(cabinet_id, card_id, &[]).unwrap();
    let opened = neogeo_open_saves(&NeoGeoOpenRequest {
        board,
        bios_sha256,
        cabinet_id,
        card_id,
        loaded: &loaded,
        rtc,
        bios_policy,
        fit: Fit::default(),
        dips: 0xff,
    })
    .unwrap();
    let system = System::neogeo_boot_with(
        board,
        fw,
        Some(cartridge),
        &opened.cabinet,
        &opened.card,
        NonZeroU64::MIN,
    )
    .unwrap();
    Harness {
        system,
        saves: opened.saves,
        bios_change: opened.bios_change,
        rtc_seed: opened.rtc_seed,
    }
}

fn run_to(system: &mut System<NeoGeo>, edge: u64) {
    let board = system.neogeo_board();
    // Callers supply MVS ticks (128 per 68000 clock). Preserve that clock budget on AES.
    let scale = u64::from(board.grid().m68000().get()) / 128;
    let target = Time {
        domain: board.domain(),
        edge: edge.saturating_mul(scale),
    };
    let mut slot = system.slot();
    assert_eq!(
        system.run_until(&mut Play, target, &mut slot),
        RunOutcome::Reached(target)
    );
}

#[test]
fn aba_old_state_restore_leaves_b_cabinet_and_card_byte_identical() {
    let mut store = Store::new(MemFiles::default());

    // Game A runs and saves to CAB_1 and CARD_A.
    let mut a = open_session(
        &mut store,
        Board::Mvs,
        1,
        Some(CAB_1),
        Some(CARD_A),
        NeoGeoRtcChoice::Host {
            now: NOW,
            calendar: BASE_CAL,
        },
        BiosChangePolicy::Keep,
        cart(0x00, 0xaa, 0x00, 0x11),
    );
    let mut old_a = a.system.slot();
    a.system.save(&mut old_a).unwrap();
    run_to(&mut a.system, 100_000);
    assert_eq!(a.system.neogeo_backup().unwrap()[0], 0xaa);
    assert_eq!(a.system.neogeo_card_bytes()[0], 0x11);
    assert_eq!(a.saves.confirm(&a.system, NOW), Confirm::Queued);
    assert_eq!(a.saves.writer().pump(&mut store), Ok(Pumped::Committed));

    // Game B opens the same cabinet and card, saves its own data.
    let mut b = open_session(
        &mut store,
        Board::Mvs,
        1,
        Some(CAB_1),
        Some(CARD_A),
        NeoGeoRtcChoice::Host {
            now: NOW + 10,
            calendar: OTHER_CAL,
        },
        BiosChangePolicy::Keep,
        cart(0x01, 0xbb, 0x01, 0x22),
    );
    assert_eq!(b.system.neogeo_backup().unwrap()[0], 0xaa);
    assert_eq!(b.system.neogeo_card_bytes()[0], 0x11);
    run_to(&mut b.system, 100_000);
    assert_eq!(b.system.neogeo_backup().unwrap()[1], 0xbb);
    assert_eq!(b.system.neogeo_card_bytes()[1], 0x22);
    assert_eq!(b.saves.confirm(&b.system, NOW + 10), Confirm::Queued);
    assert_eq!(b.saves.writer().pump(&mut store), Ok(Pumped::Committed));
    let after_b = store.files().files.clone();

    // Restore old savestate of A (foreign timeline), keep playing and unload.
    a.system.load(&mut old_a).unwrap();
    a.saves.restore(Lineage::Foreign);
    assert!(a.saves.detached());
    assert_eq!(a.saves.take_notice(), Some(Notice::Detached));
    run_to(&mut a.system, 120_000);
    assert_eq!(
        a.saves.confirm(&a.system, NOW + 20),
        Confirm::Skipped(Skipped::Detached)
    );
    assert_eq!(a.saves.writer().pump(&mut store), Ok(Pumped::Idle));
    assert_eq!(store.files().files, after_b);

    // Reopening sees B's cabinet and card completely intact.
    let reloaded = open_session(
        &mut store,
        Board::Mvs,
        1,
        Some(CAB_1),
        Some(CARD_A),
        NeoGeoRtcChoice::Host {
            now: NOW + 30,
            calendar: OTHER_CAL,
        },
        BiosChangePolicy::Keep,
        cart(0x02, 0x00, 0x02, 0x00),
    );
    assert_eq!(
        &reloaded.system.neogeo_backup().unwrap()[..2],
        &[0xaa, 0xbb]
    );
    assert_eq!(&reloaded.system.neogeo_card_bytes()[..2], &[0x11, 0x22]);
}

#[test]
fn eject_swap_reinsert_write_protect_and_export_manage_multiple_cards() {
    let mut store = Store::new(MemFiles::default());
    let mut s = open_session(
        &mut store,
        Board::Aes,
        1,
        None,
        Some(CARD_A),
        NeoGeoRtcChoice::Fixed(BASE_CAL),
        BiosChangePolicy::Keep,
        cart(0x00, 0x00, 0x00, 0x41),
    );
    run_to(&mut s.system, 100_000);
    assert_eq!(s.system.neogeo_card_bytes()[0], 0x41);
    assert_eq!(s.saves.confirm(&s.system, NOW), Confirm::Queued);
    assert_eq!(s.saves.writer().pump(&mut store), Ok(Pumped::Committed));

    // Eject CARD_A, insert blank CARD_B with write-protect enabled.
    let at = s.system.cut();
    assert_eq!(s.saves.eject_card(&mut s.system, at).unwrap(), Some(CARD_A));
    let at = s.system.cut();
    s.saves
        .insert_card_at(&mut s.system, at, CARD_B, None, 0, true)
        .unwrap()
        .unwrap();
    assert!(s.system.neogeo_card().write_protected());
    // Write-protected CARD_B blocks writes and stores its switch state.
    s.system.neogeo_replace_card(&[0x99u8; MEMCARD_BYTES], true);
    run_to(&mut s.system, 150_000);
    assert_eq!(s.saves.confirm(&s.system, NOW + 1), Confirm::Queued);
    assert_eq!(s.saves.writer().pump(&mut store), Ok(Pumped::Committed));

    // Toggle write-protect off at a timestamped input.
    let at = s.system.cut();
    s.saves
        .set_card_write_protect(&mut s.system, at, false)
        .unwrap();
    run_to(&mut s.system, 180_000);
    assert!(!s.system.neogeo_card().write_protected());

    // Reinsert CARD_A from store and verify both cards coexist and export cleanly.
    let (card_a_sealed, card_a_head, _) = store.load_card(CARD_A).unwrap();
    let exported_a = NeoGeoSaves::export_stored_card(card_a_sealed.as_deref().unwrap()).unwrap();
    assert_eq!(exported_a.export_raw()[0], 0x41);
    assert_eq!(exported_a.export_raw().len(), MEMCARD_BYTES);
    s.saves
        .insert_card(
            &mut s.system,
            CARD_A,
            card_a_sealed.as_deref(),
            card_a_head,
            false,
        )
        .unwrap();
    assert_eq!(NeoGeoSaves::export_card(&s.system)[0], 0x41);
    assert_eq!(store.list_cards().unwrap(), vec![CARD_A, CARD_B]);
    assert!(
        CardBody::open(&store.load_card(CARD_B).unwrap().0.unwrap())
            .unwrap()
            .0
            .write_protected
    );
}

#[test]
fn stale_concurrent_writers_detach_every_key_on_conflict() {
    let mut store = Store::new(MemFiles::default());
    let mut a = open_session(
        &mut store,
        Board::Mvs,
        1,
        Some(CAB_1),
        Some(CARD_A),
        NeoGeoRtcChoice::Fixed(BASE_CAL),
        BiosChangePolicy::Keep,
        cart(0x00, 0xa1, 0x00, 0xa2),
    );
    let mut b = open_session(
        &mut store,
        Board::Mvs,
        1,
        Some(CAB_1),
        Some(CARD_A),
        NeoGeoRtcChoice::Fixed(BASE_CAL),
        BiosChangePolicy::Keep,
        cart(0x00, 0xb1, 0x00, 0xb2),
    );
    run_to(&mut a.system, 100_000);
    run_to(&mut b.system, 100_000);
    assert_eq!(a.saves.confirm(&a.system, NOW), Confirm::Queued);
    assert_eq!(b.saves.confirm(&b.system, NOW), Confirm::Queued);

    assert_eq!(a.saves.writer().pump(&mut store), Ok(Pumped::Committed));
    let after_a = store.files().files.clone();
    assert_eq!(b.saves.writer().pump(&mut store), Ok(Pumped::Detached));
    assert!(b.saves.detached());
    assert_eq!(b.saves.take_notice(), Some(Notice::Detached));
    assert_eq!(b.saves.offer(), None);
    assert_eq!(store.files().files, after_a);
}

#[test]
fn retry_after_each_publication_step_keeps_captured_anchor_and_commits_once() {
    for (step, lose_ack) in [(1u32, false), (2, false), (3, false), (3, true)] {
        let mut store = Store::new(MemFiles::default());
        let mut s = open_session(
            &mut store,
            Board::Mvs,
            1,
            Some(CAB_1),
            Some(CARD_A),
            NeoGeoRtcChoice::Fixed(BASE_CAL),
            BiosChangePolicy::Keep,
            cart(0x00, 0x5a, 0x00, 0x6b),
        );
        run_to(&mut s.system, 100_000);
        assert_eq!(s.saves.confirm(&s.system, NOW), Confirm::Queued);

        // Inject failure at step 1 (cabinet), 2 (card), or 3 (manifest).
        store.files().fail_at = Some(step);
        store.files().lose_ack = lose_ack;
        let job = s.saves.offer().unwrap().clone();
        assert!(s.saves.writer().pump(&mut store).is_err());

        // Clear fault and retry: exact same job id and original anchor.
        store.files().fail_at = None;
        store.files().lose_ack = false;
        let retry = s.saves.offer().unwrap().clone();
        assert_eq!(retry.id, job.id);
        assert_eq!(retry.cabinet.as_ref().unwrap().anchor, NOW);
        let result = store.commit(&retry.commit());
        assert!(s.saves.acknowledge(retry.id, Outcome::of(&result)));
        assert!(!s.saves.detached());
        assert_eq!(s.saves.expected().cabinet, Some((CAB_1, 1)));
        assert_eq!(s.saves.expected().card_head(&CARD_A), 1);
    }
}

#[test]
fn run_ahead_speculative_rollback_never_publishes_speculation() {
    let mut store = Store::new(MemFiles::default());
    let mut s = open_session(
        &mut store,
        Board::Mvs,
        1,
        Some(CAB_1),
        Some(CARD_A),
        NeoGeoRtcChoice::Fixed(BASE_CAL),
        BiosChangePolicy::Keep,
        cart(0x00, 0x77, 0x00, 0x88),
    );
    // Retained checkpoint at cut 0 before speculative run-ahead.
    let mut retained = s.system.slot();
    s.system.save(&mut retained).unwrap();
    let cut = s.system.cut().edge;

    // Speculative frames execute ahead without calling confirm().
    run_to(&mut s.system, 100_000);
    assert_eq!(s.system.neogeo_backup().unwrap()[0], 0x77);
    assert!(s.saves.offer().is_none());
    assert!(store.files().files.is_empty());

    // Roll back to the retained cut on the same timeline.
    s.system.load(&mut retained).unwrap();
    s.saves.restore(Lineage::Retained { cut });
    assert!(!s.saves.detached());
    assert!(s.saves.offer().is_none());

    // Subsequent retained execution confirms and publishes normally.
    run_to(&mut s.system, 100_000);
    assert_eq!(s.saves.confirm(&s.system, NOW), Confirm::Queued);
    assert_eq!(s.saves.writer().pump(&mut store), Ok(Pumped::Committed));
}

#[test]
fn bios_change_policies_keep_fresh_generation_and_new_cabinet() {
    let mut store = Store::new(MemFiles::default());
    let mut first = open_session(
        &mut store,
        Board::Mvs,
        1,
        Some(CAB_1),
        None,
        NeoGeoRtcChoice::Fixed(BASE_CAL),
        BiosChangePolicy::Keep,
        cart(0x00, 0x33, 0x00, 0x00),
    );
    run_to(&mut first.system, 100_000);
    assert_eq!(first.saves.confirm(&first.system, NOW), Confirm::Queued);
    assert_eq!(first.saves.writer().pump(&mut store), Ok(Pumped::Committed));
    let before = store.files().files.clone();

    // Keep (default): reports notice, preserves bytes, clean confirm writes nothing.
    let mut kept = open_session(
        &mut store,
        Board::Mvs,
        2,
        Some(CAB_1),
        None,
        NeoGeoRtcChoice::Host {
            now: NOW + 60,
            calendar: OTHER_CAL,
        },
        BiosChangePolicy::Keep,
        cart(0x00, 0x33, 0x00, 0x00),
    );
    assert!(kept.bios_change.is_some());
    assert_eq!(kept.system.neogeo_backup().unwrap()[0], 0x33);
    assert_eq!(kept.rtc_seed.unwrap().policy, RtcPolicy::Retained);
    assert_eq!(kept.rtc_seed.unwrap().applied_off_seconds, 60);
    run_to(&mut kept.system, 100_000);
    assert_eq!(
        kept.saves.confirm(&kept.system, NOW + 60),
        Confirm::Skipped(Skipped::Clean)
    );
    assert_eq!(store.files().files, before);

    // FreshGeneration: same cabinet id, fresh zeroed RAM, writes generation 2.
    let mut fresh = open_session(
        &mut store,
        Board::Mvs,
        2,
        Some(CAB_1),
        None,
        NeoGeoRtcChoice::Fixed(BASE_CAL),
        BiosChangePolicy::FreshGeneration,
        cart(0x04, 0x44, 0x00, 0x00),
    );
    assert!(fresh.bios_change.is_some());
    assert_eq!(fresh.system.neogeo_backup().unwrap()[0], 0x00);
    run_to(&mut fresh.system, 100_000);
    assert_eq!(
        fresh.saves.confirm(&fresh.system, NOW + 70),
        Confirm::Queued
    );
    assert_eq!(fresh.saves.writer().pump(&mut store), Ok(Pumped::Committed));
    assert_eq!(fresh.saves.expected().cabinet, Some((CAB_1, 2)));

    // NewCabinet: allocates CAB_2 at head 0 and leaves CAB_1 at head 2.
    let mut new_cab = open_session(
        &mut store,
        Board::Mvs,
        3,
        Some(CAB_1),
        None,
        NeoGeoRtcChoice::Fixed(BASE_CAL),
        BiosChangePolicy::NewCabinet(CAB_2),
        cart(0x05, 0x55, 0x00, 0x00),
    );
    assert_eq!(new_cab.saves.cabinet_id(), Some(CAB_2));
    assert_eq!(new_cab.saves.expected().cabinet, Some((CAB_2, 0)));
    run_to(&mut new_cab.system, 100_000);
    assert_eq!(
        new_cab.saves.confirm(&new_cab.system, NOW + 80),
        Confirm::Queued
    );
    assert_eq!(
        new_cab.saves.writer().pump(&mut store),
        Ok(Pumped::Committed)
    );
    assert_eq!(store.list_cabinets().unwrap(), vec![CAB_1, CAB_2]);
}

#[test]
fn rtc_battery_continuity_handles_off_time_backwards_clock_and_sealed_replay() {
    let mut store = Store::new(MemFiles::default());
    let mut s1 = open_session(
        &mut store,
        Board::Mvs,
        1,
        Some(CAB_1),
        None,
        NeoGeoRtcChoice::Host {
            now: NOW,
            calendar: BASE_CAL,
        },
        BiosChangePolicy::Keep,
        cart(0x00, 0x01, 0x00, 0x00),
    );
    assert_eq!(s1.rtc_seed.unwrap().policy, RtcPolicy::Virgin);
    run_to(&mut s1.system, 100_000);
    // Soft reset inside a session preserves the battery-backed RTC chip.
    let rtc_before_reset = s1.system.neogeo_rtc().unwrap();
    s1.system
        .submit_neogeo(s1.system.cut(), Input::Reset)
        .unwrap();
    run_to(&mut s1.system, 110_000);
    assert_eq!(
        s1.system.neogeo_rtc().unwrap().calendar(),
        rtc_before_reset.calendar()
    );
    assert_eq!(s1.saves.confirm(&s1.system, NOW), Confirm::Queued);
    assert_eq!(s1.saves.writer().pump(&mut store), Ok(Pumped::Committed));

    // Reopen 3,600 s later with an unrelated host calendar: advances stored
    // calendar by 1 hour and never overwrites it with OTHER_CAL.
    let s2 = open_session(
        &mut store,
        Board::Mvs,
        1,
        Some(CAB_1),
        None,
        NeoGeoRtcChoice::Host {
            now: NOW + 3_600,
            calendar: OTHER_CAL,
        },
        BiosChangePolicy::Keep,
        cart(0x00, 0x01, 0x00, 0x00),
    );
    let seed = s2.rtc_seed.unwrap();
    assert_eq!(seed.policy, RtcPolicy::Retained);
    assert_eq!(seed.applied_off_seconds, 3_600);
    assert_eq!(seed.start_calendar.year, BASE_CAL.year);
    assert_eq!(seed.start_calendar.hour, BASE_CAL.hour + 1);

    // Host clock moving backwards applies 0 elapsed seconds.
    let s3 = open_session(
        &mut store,
        Board::Mvs,
        1,
        Some(CAB_1),
        None,
        NeoGeoRtcChoice::Host {
            now: NOW - 500,
            calendar: OTHER_CAL,
        },
        BiosChangePolicy::Keep,
        cart(0x00, 0x01, 0x00, 0x00),
    );
    assert_eq!(s3.rtc_seed.unwrap().applied_off_seconds, 0);

    // Sealed replay reproduces the exact seed without touching host time.
    let replay = open_session(
        &mut store,
        Board::Mvs,
        1,
        Some(CAB_1),
        None,
        NeoGeoRtcChoice::Sealed(seed),
        BiosChangePolicy::Keep,
        cart(0x00, 0x01, 0x00, 0x00),
    );
    assert_eq!(replay.rtc_seed, Some(seed));
    assert_eq!(replay.system.neogeo_rtc(), Some(seed.rtc));
}

#[test]
fn open_refuses_cabinet_on_aes_same_new_cabinet_id_and_future_generation() {
    use top_session::NeoGeoOpenError;

    let mut store = Store::new(MemFiles::default());
    let loaded = store.load(Some(CAB_1), None, &[]).unwrap();
    let aes_err = neogeo_open_saves(&NeoGeoOpenRequest {
        board: Board::Aes,
        bios_sha256: [0; 32],
        cabinet_id: Some(CAB_1),
        card_id: None,
        loaded: &loaded,
        rtc: NeoGeoRtcChoice::Fixed(BASE_CAL),
        bios_policy: BiosChangePolicy::Keep,
        fit: Fit::default(),
        dips: 0xff,
    })
    .err();
    assert_eq!(aes_err, Some(NeoGeoOpenError::CabinetOnAes));

    // Save CAB_1 under BIOS 1, then request NewCabinet(CAB_1) under BIOS 2.
    let mut s = open_session(
        &mut store,
        Board::Mvs,
        1,
        Some(CAB_1),
        None,
        NeoGeoRtcChoice::Fixed(BASE_CAL),
        BiosChangePolicy::Keep,
        cart(0x00, 0x12, 0x00, 0x00),
    );
    run_to(&mut s.system, 100_000);
    assert_eq!(s.saves.confirm(&s.system, NOW), Confirm::Queued);
    assert_eq!(s.saves.writer().pump(&mut store), Ok(Pumped::Committed));

    let loaded = store.load(Some(CAB_1), None, &[]).unwrap();
    let same_id_err = neogeo_open_saves(&NeoGeoOpenRequest {
        board: Board::Mvs,
        bios_sha256: [0xff; 32],
        cabinet_id: Some(CAB_1),
        card_id: None,
        loaded: &loaded,
        rtc: NeoGeoRtcChoice::Fixed(BASE_CAL),
        bios_policy: BiosChangePolicy::NewCabinet(CAB_1),
        fit: Fit::default(),
        dips: 0xff,
    })
    .err();
    assert_eq!(same_id_err, Some(NeoGeoOpenError::NewCabinetSameId));

    // Card member claiming generation > expected head is refused.
    let forged = CardBody {
        id: CARD_A,
        write_protected: false,
        bytes: [0u8; MEMCARD_BYTES],
    }
    .seal(9);
    let mut bad_loaded = store.load(None, Some(CARD_A), &[]).unwrap();
    bad_loaded.card = Some(forged);
    let gen_err = neogeo_open_saves(&NeoGeoOpenRequest {
        board: Board::Aes,
        bios_sha256: [0; 32],
        cabinet_id: None,
        card_id: Some(CARD_A),
        loaded: &bad_loaded,
        rtc: NeoGeoRtcChoice::Fixed(BASE_CAL),
        bios_policy: BiosChangePolicy::Keep,
        fit: Fit::default(),
        dips: 0xff,
    })
    .err();
    assert_eq!(gen_err, Some(NeoGeoOpenError::Generation));
}

/// Synthetic `BrezzaSoft` cartridge whose P bytes depend only on `(profile, tag)`
/// so repeated opens derive the exact same `CartRamKey`. On boot it copies the
/// P1 pad byte (`$300000`) to `$200000` and the P2 pad byte (`$340000`) to
/// `$201FFE..=$201FFF`, then loops kicking the watchdog.
fn cart_ram_cartridge(profile: CartRamProfile, tag: u8) -> Cartridge {
    let mut p = vec![0xffu8; 0x20_0000];
    p[..0x1000].fill(0);
    p[0x0ff0] = tag;
    let code = [
        0x13f9, 0x0030, 0x0000, 0x0020, 0x0000, // MOVE.B $300000.l,$200000.l
        0x13f9, 0x0034, 0x0000, 0x0020, 0x1ffe, // MOVE.B $340000.l,$201FFE.l
        0x13f9, 0x0034, 0x0000, 0x0020, 0x1fff, // MOVE.B $340000.l,$201FFF.l
        0x13fc, 0x0000, 0x0030, 0x0001, // MOVE.B #0,$300001.l (watchdog kick)
        0x60f6, // BRA.S loop
    ];
    words(&mut p, 0x100, &code);
    Cartridge {
        p: p.into_boxed_slice(),
        m1: vec![0x76u8; 0x1_0000].into_boxed_slice(),
        cart_ram: profile,
        ..Cartridge::default()
    }
}

/// Drive the bytes that [`cart_ram_cartridge`] writes via active-low pad inputs.
fn set_cart_ram_inputs(system: &mut System<NeoGeo>, b0: u8, b1: u8) {
    let at = system.cut();
    system
        .submit_neogeo(
            at,
            Input::Pad {
                port: 0,
                pressed: !b0,
            },
        )
        .unwrap();
    system
        .submit_neogeo(
            at,
            Input::Pad {
                port: 1,
                pressed: !b1,
            },
        )
        .unwrap();
}

fn open_cart_ram_session(
    store: &mut Store<MemFiles>,
    recipe_id: &str,
    cartridge: Cartridge,
    cabinet_id: Option<CabinetId>,
) -> (Harness, CartRamKey) {
    let board = if cabinet_id.is_some() {
        Board::Mvs
    } else {
        Board::Aes
    };
    let fw = firmware(board, 1);
    let probe =
        System::neogeo_boot(board, fw.clone(), Some(cartridge.clone()), NonZeroU64::MIN).unwrap();
    let bios_sha256 = probe.neogeo_bios_sha256();
    let key = CartRamKey::derive(recipe_id, &probe.neogeo_region_digests());
    let loaded = store.load(cabinet_id, None, &[key]).unwrap();
    let cart_ram_boot = neogeo_cart_ram_boot(&loaded, key).unwrap();
    let opened = neogeo_open_saves(&NeoGeoOpenRequest {
        board,
        bios_sha256,
        cabinet_id,
        card_id: None,
        loaded: &loaded,
        rtc: NeoGeoRtcChoice::Fixed(BASE_CAL),
        bios_policy: BiosChangePolicy::Keep,
        fit: Fit::default(),
        dips: 0xff,
    })
    .unwrap();
    let system = System::neogeo_boot_with_cart_ram(
        board,
        fw,
        Some(cartridge),
        &opened.cabinet,
        &opened.card,
        &cart_ram_boot,
        NonZeroU64::MIN,
    )
    .unwrap();
    (
        Harness {
            system,
            saves: opened.saves,
            bios_change: opened.bios_change,
            rtc_seed: opened.rtc_seed,
        },
        key,
    )
}

#[test]
fn cart_ram_survives_reopen_via_offer_ack_and_detects_generation_conflict() {
    let mut store = Store::new(MemFiles::default());

    // First launch starts zeroed, writes bytes, confirms, offers and acks.
    let (mut first, key) = open_cart_ram_session(
        &mut store,
        "synthetic-jockeygp",
        cart_ram_cartridge(CartRamProfile::Ram8K, 1),
        Some(CAB_1),
    );
    assert!(
        first
            .system
            .neogeo_cart_ram()
            .unwrap()
            .iter()
            .all(|&b| b == 0)
    );
    set_cart_ram_inputs(&mut first.system, 0x42, 0xba);
    run_to(&mut first.system, 100_000);
    assert_eq!(first.system.neogeo_cart_ram().unwrap()[0], 0x42);
    assert_eq!(
        &first.system.neogeo_cart_ram().unwrap()[0x1ffe..0x2000],
        &[0xba, 0xba]
    );
    assert_eq!(
        first.saves.confirm_cart_ram(&first.system, NOW, key),
        Confirm::Queued
    );
    let job = first.saves.offer().unwrap().clone();
    assert_eq!(job.cart_rams.len(), 1);
    assert_eq!(job.cart_rams[0].key, key);
    let res = store.commit(&job.commit());
    assert!(first.saves.acknowledge(job.id, Outcome::of(&res)));
    assert_eq!(first.saves.expected().cart_ram_head(&key), 1);

    // Reopen with identical P derives the same key and loads the persisted 8 KiB RAM.
    let (reopened, key2) = open_cart_ram_session(
        &mut store,
        "synthetic-jockeygp",
        cart_ram_cartridge(CartRamProfile::Ram8K, 1),
        Some(CAB_1),
    );
    assert_eq!(key2, key);
    let loaded_ram = reopened.system.neogeo_cart_ram().unwrap();
    assert_eq!(loaded_ram.len(), CART_RAM_8K_BYTES);
    assert_eq!(loaded_ram[0], 0x42);
    assert_eq!(&loaded_ram[0x1ffe..0x2000], &[0xba, 0xba]);

    // Two stale concurrent writers on the same cartridge key (head 1): first
    // commits generation 2, second hits a generation conflict and detaches.
    let (mut w1, w1_key) = open_cart_ram_session(
        &mut store,
        "synthetic-jockeygp",
        cart_ram_cartridge(CartRamProfile::Ram8K, 1),
        Some(CAB_1),
    );
    let (mut w2, w2_key) = open_cart_ram_session(
        &mut store,
        "synthetic-jockeygp",
        cart_ram_cartridge(CartRamProfile::Ram8K, 1),
        Some(CAB_1),
    );
    assert_eq!(w1_key, key);
    assert_eq!(w2_key, key);
    set_cart_ram_inputs(&mut w1.system, 0x11, 0xaa);
    set_cart_ram_inputs(&mut w2.system, 0x22, 0xbb);
    run_to(&mut w1.system, 100_000);
    run_to(&mut w2.system, 100_000);
    assert_eq!(
        w1.saves.confirm_cart_ram(&w1.system, NOW + 1, key),
        Confirm::Queued
    );
    assert_eq!(
        w2.saves.confirm_cart_ram(&w2.system, NOW + 1, key),
        Confirm::Queued
    );

    let j1 = w1.saves.offer().unwrap().clone();
    let r1 = store.commit(&j1.commit());
    assert!(w1.saves.acknowledge(j1.id, Outcome::of(&r1)));
    assert_eq!(w1.saves.expected().cart_ram_head(&key), 2);
    let after_w1 = store.files().files.clone();

    let j2 = w2.saves.offer().unwrap().clone();
    let r2 = store.commit(&j2.commit());
    let out2 = Outcome::of(&r2);
    assert_eq!(out2, Outcome::Conflict);
    assert!(w2.saves.acknowledge(j2.id, out2));
    assert!(w2.saves.detached());
    assert_eq!(w2.saves.take_notice(), Some(Notice::Detached));
    assert_eq!(w2.saves.offer(), None);
    assert_eq!(store.files().files, after_w1);
}

#[test]
fn aba_witness_for_cartridge_ram_store_preserves_b_and_independent_keys() {
    let mut store = Store::new(MemFiles::default());

    // Cartridge A saves generation 1 to key_a (and shared cabinet CAB_1).
    let (mut a, key_a) = open_cart_ram_session(
        &mut store,
        "synthetic-jockeygp",
        cart_ram_cartridge(CartRamProfile::Ram8K, 1),
        Some(CAB_1),
    );
    let mut old_a = a.system.slot();
    a.system.save(&mut old_a).unwrap();
    set_cart_ram_inputs(&mut a.system, 0xaa, 0x11);
    run_to(&mut a.system, 100_000);
    assert_eq!(
        a.saves.confirm_cart_ram(&a.system, NOW, key_a),
        Confirm::Queued
    );
    let job_a = a.saves.offer().unwrap().clone();
    let res_a = store.commit(&job_a.commit());
    assert!(a.saves.acknowledge(job_a.id, Outcome::of(&res_a)));

    // Cartridge B (different key) opens the same store and saves to key_b.
    let (mut b, key_b) = open_cart_ram_session(
        &mut store,
        "synthetic-vliner",
        cart_ram_cartridge(CartRamProfile::Ram8KVlinerIo, 2),
        Some(CAB_1),
    );
    assert_ne!(key_a, key_b);
    assert!(b.system.neogeo_cart_ram().unwrap().iter().all(|&b| b == 0));
    set_cart_ram_inputs(&mut b.system, 0xbb, 0x22);
    run_to(&mut b.system, 100_000);
    assert_eq!(
        b.saves.confirm_cart_ram(&b.system, NOW + 10, key_b),
        Confirm::Queued
    );
    let job_b = b.saves.offer().unwrap().clone();
    let res_b = store.commit(&job_b.commit());
    assert!(b.saves.acknowledge(job_b.id, Outcome::of(&res_b)));
    let after_b = store.files().files.clone();

    // Restore old savestate of A (foreign lineage), keep playing and unload.
    a.system.load(&mut old_a).unwrap();
    a.saves.restore(Lineage::Foreign);
    assert!(a.saves.detached());
    assert_eq!(a.saves.take_notice(), Some(Notice::Detached));
    run_to(&mut a.system, 120_000);
    assert_eq!(
        a.saves.confirm_cart_ram(&a.system, NOW + 20, key_a),
        Confirm::Skipped(Skipped::Detached)
    );
    assert!(a.saves.offer().is_none());
    assert_eq!(store.files().files, after_b);

    // Reopening A and B with identical P bytes derives the same keys and sees
    // both persisted cartridge RAM images byte-identical.
    let (reopened_a, re_key_a) = open_cart_ram_session(
        &mut store,
        "synthetic-jockeygp",
        cart_ram_cartridge(CartRamProfile::Ram8K, 1),
        Some(CAB_1),
    );
    assert_eq!(re_key_a, key_a);
    assert_eq!(reopened_a.system.neogeo_cart_ram().unwrap()[0], 0xaa);
    assert_eq!(
        &reopened_a.system.neogeo_cart_ram().unwrap()[0x1ffe..0x2000],
        &[0x11, 0x11]
    );

    let (reopened_b, re_key_b) = open_cart_ram_session(
        &mut store,
        "synthetic-vliner",
        cart_ram_cartridge(CartRamProfile::Ram8KVlinerIo, 2),
        Some(CAB_1),
    );
    assert_eq!(re_key_b, key_b);
    assert_eq!(reopened_b.system.neogeo_cart_ram().unwrap()[0], 0xbb);
    assert_eq!(
        &reopened_b.system.neogeo_cart_ram().unwrap()[0x1ffe..0x2000],
        &[0x22, 0x22]
    );
}
