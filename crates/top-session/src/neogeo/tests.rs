// SPDX-License-Identifier: MPL-2.0
//! Session tests for [`NeoGeoSession`] (F-NG-SESSION, #897):
//!
//! - Continuity loopback and savestate round trips (`Positional`, `File`, named
//!   slots, private `Slot`) on a synthetic cartridge for both MVS and AES.
//! - Rewind capture and restore, the saved states reached again, claim refusal
//!   and durable lineage check.
//! - Speculative run-ahead leaving retained state and digests identical.
//! - Identical movie replay with sealed MVS RTC seed verification.
//! - Single session gate (plan D10) across probes, mutation, cheats,
//!   Debug DIPs and YM2610 sound-command injection.
//! - DBG3 (LSPC), DBG5 (YM2610 + VGM capture + sound player) and DBG6
//!   (system panel, live DIPs, Debug DIPs) wired through `Probe`.
//! - External restore detaching `NeoGeoSaves` and surfacing a notice.

use super::*;
use crate::debug::neo::test_rules::{conditional_access, conditional_pc};
use crate::neogeo_persist::{BiosChangePolicy, CabinetId, CardId, MemFiles, Store};
use crate::{NeoGeoOpenRequest, neogeo_open_saves};
use sha2::{Digest, Sha256};
use top_core::neogeo::{Cartridge, Firmware, Fit, Input};
use top_host_api::Ym2610ProbeExt;
use top_host_api::clock::{CivilTime, ClockChoice, HostInstant};
use top_host_api::{EffectSink, PcmBatch, Ym2610MixControl, Ym2610MixSource};

/// 2026-12-18 12:00:00.
pub(super) const BASE_CAL: CivilTime = CivilTime::new(1_797_595_200).unwrap();
/// 2027-01-04 06:30:00.
const OTHER_CAL: CivilTime = CivilTime::new(1_799_044_200).unwrap();
const CAB_1: CabinetId = CabinetId([0x11; 16]);
const CARD_1: CardId = CardId([0xaa; 16]);

pub(super) fn words(out: &mut [u8], at: usize, code: &[u16]) {
    for (i, word) in code.iter().enumerate() {
        out[at + 2 * i..at + 2 * i + 2].copy_from_slice(&word.to_be_bytes());
    }
}

fn synthetic_z80() -> Vec<u8> {
    let mut m = vec![0; 0x1_0000];
    // LD A,0; OUT (08),A (NMI enable); HALT; JR -3
    m[..7].copy_from_slice(&[0x3e, 0x00, 0xd3, 0x08, 0x76, 0x18, 0xfd]);
    // NMI handler: IN A,(00); OUT (0C),A; RETN
    m[0x66..0x6c].copy_from_slice(&[0xdb, 0x00, 0xd3, 0x0c, 0xed, 0x45]);
    m
}

fn synthetic_cartridge() -> Cartridge {
    let mut p = vec![0; 0x10_0000];
    // Keep the NEO-GEO header at $0100..=$0112 clean; BIOS jumps to $0120.
    p[0x100..0x107].copy_from_slice(b"NEO-GEO");
    // Debug DIP pointer at $00010E -> work RAM $100200.
    p[0x10e..0x112].copy_from_slice(&0x0010_0200u32.to_be_bytes());
    for vector in [0x64, 0x68, 0x6c] {
        p[vector..vector + 4].copy_from_slice(&0x0000_0200u32.to_be_bytes());
    }
    let nop = 0x4e71;
    words(&mut p, 0x120, &[0x46fc, 0x2000, 0x7000]); // MOVE #$2000,SR; MOVEQ #0,D0
    words(&mut p, 0x126, &[nop; 9]);
    words(&mut p, 0x138, &[0x13fc, 0x005a, 0x0032, 0x0000]); // MOVE.B #$5A,$320000.l
    words(
        &mut p,
        0x140,
        &[
            0x5240, // ADDQ.W #1,D0
            0x33c0, 0x0010, 0x0000, // MOVE.W D0,$100000.l
            0x13c0, 0x0030, 0x0001, // MOVE.B D0,$300001.l (kick watchdog)
            0x60f0, // BRA.S loop
        ],
    );
    words(
        &mut p,
        0x200,
        &[
            0x5279, 0x0010, 0x0002, // ADDQ.W #1,$100002.l
            0x33fc, 0x0007, 0x003c, 0x000c, // MOVE.W #7,$3C000C.l
            0x4e73, // RTE
        ],
    );
    Cartridge {
        p: p.into_boxed_slice(),
        s: vec![0; 0x2_0000].into_boxed_slice(),
        m1: synthetic_z80().into_boxed_slice(),
        va: vec![0; 0x100].into_boxed_slice(),
        vb: Some(vec![0; 0x100].into_boxed_slice()),
        c: vec![0; 0x100].into_boxed_slice(),
        ..Cartridge::default()
    }
}

pub(super) fn synthetic_firmware_exec(board: Board) -> Firmware {
    synthetic_firmware_with_sound(board, synthetic_z80())
}

fn synthetic_firmware_with_sound(board: Board, z80: Vec<u8>) -> Firmware {
    let mut bios = vec![0; 0x2_0000];
    bios[..8].copy_from_slice(&[0x00, 0x10, 0xf3, 0x00, 0x00, 0xc0, 0x01, 0x00]);
    words(
        &mut bios,
        0x100,
        &[
            0x5279, 0x0010, 0x0004, // ADDQ.W #1,$100004.l
            0x13fc, 0x0000, 0x003a, 0x0013, // MOVE.B #0,$3A0013.l (cartridge vectors)
            0x4ef9, 0x0000, 0x0120, // JMP $000120.l
        ],
    );
    let (sm1, sfix) = if board.has_system_pair() {
        (
            Some(z80.into_boxed_slice()),
            Some(vec![0; 0x2_0000].into_boxed_slice()),
        )
    } else {
        (None, None)
    };
    Firmware::new(
        board,
        bios.into_boxed_slice(),
        sm1,
        sfix,
        vec![0; 0x1_0000].into_boxed_slice(),
    )
    .unwrap()
}

pub(super) fn boot_mvs_with_saves(clock: ClockChoice) -> NeoGeoSession {
    let fw = synthetic_firmware_exec(Board::Mvs);
    let bios_sha256: [u8; 32] = Sha256::digest(fw.bios()).into();
    let mut store = Store::new(MemFiles::default());
    let loaded = store.load(Some(CAB_1), Some(CARD_1), &[]).unwrap();
    let start = neogeo_open_saves(&NeoGeoOpenRequest {
        board: Board::Mvs,
        bios_sha256,
        cabinet_id: Some(CAB_1),
        card_id: Some(CARD_1),
        loaded: &loaded,
        clock,
        bios_policy: BiosChangePolicy::Keep,
        fit: Fit::JAMMA_NO_LOCKOUT,
        dips: 0xff,
    })
    .unwrap();
    let settings = ResolvedNeoGeoSettings::new(Board::Mvs, NeoGeoFirmwareClass::Stock);
    NeoGeoSession::boot_with_saves(Board::Mvs, fw, Some(synthetic_cartridge()), start, settings)
        .unwrap()
}

pub(super) fn boot_aes() -> NeoGeoSession {
    NeoGeoSession::boot(
        Board::Aes,
        synthetic_firmware_exec(Board::Aes),
        Some(synthetic_cartridge()),
    )
    .unwrap()
}

struct Silent;
impl AudioSink for Silent {
    fn push(&mut self, _: PcmBatch<'_>) {}
}

struct CaptureEffects(Vec<Effect>);
impl EffectSink for CaptureEffects {
    fn stage(&mut self, effect: Effect) {
        self.0.push(effect);
    }
}

struct BytesSink(Vec<u8>);
impl StateSink for BytesSink {
    fn write(&mut self, bytes: &[u8]) -> Result<(), StateError> {
        self.0.extend_from_slice(bytes);
        Ok(())
    }
}

pub(super) fn run_one_field(session: &mut NeoGeoSession) -> (RunOutcome, Vec<Effect>) {
    let ctl = RunControl {
        video: true,
        audio: true,
        audio_never_needed: false,
        phase: ExecutionPhase::Retained,
    };
    let mut audio = Silent;
    let mut effects = CaptureEffects(Vec::new());
    let outcome = {
        let mut out = FrameOutputs {
            video: VideoOut::None,
            audio: &mut audio,
            effects: &mut effects,
        };
        session.run_frame(ctl, &mut out)
    };
    (outcome, effects.0)
}

#[test]
fn continuity_loopback_and_savestate_round_trip_on_both_boards() {
    for board in [Board::Mvs, Board::Aes] {
        let mut straight = if board == Board::Mvs {
            boot_mvs_with_saves(ClockChoice::Fixed(BASE_CAL))
        } else {
            boot_aes()
        };
        let mut split = if board == Board::Mvs {
            boot_mvs_with_saves(ClockChoice::Fixed(BASE_CAL))
        } else {
            boot_aes()
        };

        for _ in 0..2 {
            assert_eq!(run_one_field(&mut straight).0, RunOutcome::FrameDone);
            assert_eq!(run_one_field(&mut split).0, RunOutcome::FrameDone);
        }
        assert!(split.slot_ready());

        // File round trip.
        let mut file_bytes = BytesSink(Vec::new());
        split
            .save_state(StateContext::File, &mut file_bytes)
            .unwrap();
        split
            .load_state(StateContext::File, StateSource::Bytes(&file_bytes.0))
            .unwrap();
        // External File restore detaches durable saves on MVS.
        if board == Board::Mvs {
            assert!(split.saves_detached());
            assert!(split.take_save_notice().is_some());
        }

        // Positional round trip.
        let mut pos_bytes = BytesSink(Vec::new());
        split
            .save_state(StateContext::SameInstance, &mut pos_bytes)
            .unwrap();
        split
            .load_state(StateContext::SameInstance, StateSource::Bytes(&pos_bytes.0))
            .unwrap();

        // Named slot round trip.
        let named = split.save_named_slot("loopback").unwrap();
        split.load_named_slot(&named).unwrap();

        // Run two more fields and compare straight vs split.
        for _ in 0..2 {
            assert_eq!(run_one_field(&mut straight).0, RunOutcome::FrameDone);
            assert_eq!(run_one_field(&mut split).0, RunOutcome::FrameDone);
        }
        assert_eq!(straight.digests(), split.digests());
        assert_eq!(straight.state_hash().unwrap(), split.state_hash().unwrap());

        // Corrupt state fails without altering live state.
        let before = split.state_hash().unwrap();
        let mut corrupt = file_bytes.0.clone();
        if let Some(last) = corrupt.last_mut() {
            *last ^= 0xff;
        }
        assert!(
            split
                .load_state(StateContext::File, StateSource::Bytes(&corrupt))
                .is_err()
        );
        assert_eq!(split.state_hash().unwrap(), before);
    }
}

#[test]
fn rewind_restores_exact_state_and_refuses_under_integrity_claim() {
    let mut session = boot_mvs_with_saves(ClockChoice::Fixed(BASE_CAL));
    let budget = session.positional_len() * 8;
    assert!(session.configure_rewind(budget, 8));

    assert_eq!(run_one_field(&mut session).0, RunOutcome::FrameDone);
    let hash_after_1 = session.state_hash().unwrap();
    assert!(session.capture_rewind().unwrap().is_some());
    // One cut: the mirror, without the pages that still have their origin.
    let (cuts, bytes, limited) = session.rewind_storage();
    assert_eq!((cuts, limited), (1, false));
    assert!((1..session.positional_len()).contains(&bytes), "{bytes}");

    assert_eq!(run_one_field(&mut session).0, RunOutcome::FrameDone);
    let _ = session.capture_rewind().unwrap();
    assert_eq!(run_one_field(&mut session).0, RunOutcome::FrameDone);
    assert!(session.rewind_available() >= 2);

    session.rewind(2).unwrap();
    assert_eq!(session.state_hash().unwrap(), hash_after_1);

    // Private slot rollback retains confirmation on a clean session.
    let mut fresh = boot_mvs_with_saves(ClockChoice::Fixed(BASE_CAL));
    let mut slot = fresh.new_slot();
    assert_eq!(run_one_field(&mut fresh).0, RunOutcome::FrameDone);
    fresh.save_slot(&mut slot).unwrap();
    assert_eq!(run_one_field(&mut fresh).0, RunOutcome::FrameDone);
    fresh.load_slot(&mut slot).unwrap();
    assert!(!fresh.saves_detached());

    // Integrity claim refuses rewind and reconfiguration.
    let mut claimed = boot_mvs_with_saves(ClockChoice::Fixed(BASE_CAL));
    assert!(claimed.configure_rewind(budget, 8));
    claimed
        .enter_integrity_claim(IntegrityClaim::Hardcore)
        .unwrap();
    assert!(!claimed.configure_rewind(budget, 8));
    assert_eq!(claimed.rewind(1), Err(StateError::Refused));
}

#[test]
fn rewind_keeps_mvs_saves_attached_and_writes_restored_and_second_save() {
    use crate::neogeo_persist::{CabinetBody, Pumped};

    let mut cart = synthetic_cartridge();
    let mut p = cart.p.into_vec();
    words(
        &mut p,
        0x120,
        &[
            0x46fc, 0x2000, // MOVE #$2000,SR
            0x13fc, 0x0000, 0x003a, 0x001d, // MOVE.B #$00,$3A001D.l (unlock backup RAM)
            0x1039, 0x0030, 0x0000, // loop: MOVE.B $300000.l,D0 (P1 active-low)
            0x13c0, 0x00d0, 0x0000, // MOVE.B D0,$D00000.l (save P1 byte)
            0x13c0, 0x0030, 0x0001, // MOVE.B D0,$300001.l (kick watchdog)
            0x60ec, // BRA.S loop
        ],
    );
    cart.p = p.into_boxed_slice();

    let fw = synthetic_firmware_exec(Board::Mvs);
    let bios_sha256: [u8; 32] = Sha256::digest(fw.bios()).into();
    let mut store = Store::new(MemFiles::default());
    let loaded = store.load(Some(CAB_1), Some(CARD_1), &[]).unwrap();
    let start = neogeo_open_saves(&NeoGeoOpenRequest {
        board: Board::Mvs,
        bios_sha256,
        cabinet_id: Some(CAB_1),
        card_id: Some(CARD_1),
        loaded: &loaded,
        clock: ClockChoice::Fixed(BASE_CAL),
        bios_policy: BiosChangePolicy::Keep,
        fit: Fit::JAMMA_NO_LOCKOUT,
        dips: 0xff,
    })
    .unwrap();
    let settings = ResolvedNeoGeoSettings::new(Board::Mvs, NeoGeoFirmwareClass::Stock);
    let mut session =
        NeoGeoSession::boot_with_saves(Board::Mvs, fw, Some(cart), start, settings).unwrap();
    let read_backup0 = |store: &mut Store<MemFiles>| {
        let loaded = store.load(Some(CAB_1), Some(CARD_1), &[]).unwrap();
        let (body, _) = CabinetBody::open(loaded.cabinet.as_deref().unwrap()).unwrap();
        body.backup[0]
    };

    let budget = session.positional_len() * 8;
    assert!(session.configure_rewind(budget, 8));
    assert_eq!(run_one_field(&mut session).0, RunOutcome::FrameDone);
    assert!(session.capture_rewind().unwrap().is_some());
    assert_eq!(
        session.saves.as_mut().unwrap().writer().pump(&mut store),
        Ok(Pumped::Committed)
    );
    assert_eq!(read_backup0(&mut store), 0xff);
    let mut file_bytes = BytesSink(Vec::new());
    session
        .save_state(StateContext::File, &mut file_bytes)
        .unwrap();

    // First in-game save (P1 button A active-low -> 0xef).
    session
        .submit_input(
            session.cut(),
            Input::Pad {
                port: 0,
                pressed: 0x10,
            },
        )
        .unwrap();
    assert_eq!(run_one_field(&mut session).0, RunOutcome::FrameDone);
    assert!(session.capture_rewind().unwrap().is_some());
    assert_eq!(
        session.saves.as_mut().unwrap().writer().pump(&mut store),
        Ok(Pumped::Committed)
    );
    assert_eq!(read_backup0(&mut store), 0xef);

    // Rewind restores the earlier image and writes it immediately without detaching.
    session.rewind(1).unwrap();
    assert!(!session.saves_detached());
    assert!(session.take_save_notice().is_none());
    assert_eq!(
        session.saves.as_mut().unwrap().writer().pump(&mut store),
        Ok(Pumped::Committed)
    );
    assert_eq!(read_backup0(&mut store), 0xff);

    // Second in-game save (P1 button B active-low -> 0xdf) reaches disk.
    session
        .submit_input(
            session.cut(),
            Input::Pad {
                port: 0,
                pressed: 0x20,
            },
        )
        .unwrap();
    assert_eq!(run_one_field(&mut session).0, RunOutcome::FrameDone);
    assert_eq!(
        session.saves.as_mut().unwrap().writer().pump(&mut store),
        Ok(Pumped::Committed)
    );
    assert_eq!(read_backup0(&mut store), 0xdf);

    // External savestate load still detaches and notifies once.
    session
        .load_state(StateContext::File, StateSource::Bytes(&file_bytes.0))
        .unwrap();
    assert!(session.saves_detached());
    assert!(session.take_save_notice().is_some());
    assert!(session.take_save_notice().is_none());
    assert!(session.save_write().is_none());
    assert_eq!(read_backup0(&mut store), 0xdf);
}

/// Compared here, so that a failure does not print two whole states.
fn holds(session: &mut NeoGeoSession, state: &[u8]) -> bool {
    image(session) == state
}

fn image(session: &mut NeoGeoSession) -> Vec<u8> {
    let mut image = vec![0; session.positional_len()];
    let scratch = &mut session.states.scratch;
    session
        .system
        .save_neogeo_positional(&mut image, scratch)
        .unwrap();
    image
}

/// ADR-0071 step 5: going back reaches the state that was saved at that cut.
#[test]
fn history_reaches_the_saved_states() {
    for board in [Board::Mvs, Board::Aes] {
        let mut session = match board {
            Board::Mvs => boot_mvs_with_saves(ClockChoice::Fixed(BASE_CAL)),
            Board::Aes => boot_aes(),
        };
        let len = session.positional_len();
        assert!(session.configure_rewind(64 * len, 20));
        let mut saved: Vec<(Time, Vec<u8>)> = Vec::new();
        for round in 0..8_usize {
            for step in 0..5_usize {
                assert_eq!(run_one_field(&mut session).0, RunOutcome::FrameDone);
                let capture = session.capture_rewind().unwrap().unwrap();
                // Some results never come.
                if step % 3 != 0
                    && let Some(result) = capture.compress()
                {
                    assert!(session.accept_rewind(result));
                }
                assert!(session.capture_rewind().unwrap().is_none());
                saved.push((session.cut(), image(&mut session)));
            }
            saved.drain(..saved.len().saturating_sub(21));
            // Half of the times from a cut that neither of them holds.
            if round % 2 == 1 {
                assert_eq!(run_one_field(&mut session).0, RunOutcome::FrameDone);
            }
            let live = session.cut();
            let available = session.rewind_available();
            saved.retain(|(cut, _)| cut.edge < live.edge);
            assert_eq!(available, saved.len());
            assert_eq!(session.rewind(available + 1), Err(StateError::Invalid));
            assert_eq!(session.rewind(0), Err(StateError::Invalid));
            let fields = 1 + (round * 5) % available;
            session.rewind(fields).unwrap();
            saved.truncate(available - fields + 1);
            let (cut, state) = saved.last().unwrap();
            assert_eq!(session.cut(), *cut);
            assert!(holds(&mut session, state));
        }
    }
}

#[test]
fn run_ahead_preserves_retained_state_and_digests() {
    let mut base = boot_mvs_with_saves(ClockChoice::Fixed(BASE_CAL));
    let mut ahead = boot_mvs_with_saves(ClockChoice::Fixed(BASE_CAL));
    ahead.set_run_ahead(NonZeroU8::new(2));

    for _ in 0..3 {
        assert_eq!(run_one_field(&mut base).0, RunOutcome::FrameDone);
        assert_eq!(run_one_field(&mut ahead).0, RunOutcome::FrameDone);
        assert_eq!(base.digests(), ahead.digests());
        assert_eq!(base.state_hash().unwrap(), ahead.state_hash().unwrap());
    }
}

#[test]
fn a_session_stamps_the_cabinet_with_the_time_of_its_host() {
    let utc = 1_800_000_000;
    let mut session = boot_mvs_with_saves(ClockChoice::Host(HostInstant {
        utc,
        offset_seconds: 0,
    }));
    session.set_save_anchor(utc + 7_200);
    assert_eq!(run_one_field(&mut session).0, RunOutcome::FrameDone);
    let saves = session.saves_mut().unwrap();
    // One field ran, so the two hours were a pause.
    assert_eq!(saves.writer().newest_cabinet().unwrap().anchor, utc);
    assert!(
        session
            .integrity()
            .options
            .contains(&(NEOGEO_RTC_KEY.into(), "host".into()))
    );
}

#[test]
fn a_pause_before_the_first_field_of_an_entered_date_is_made_up_for() {
    let utc = 1_800_000_000;
    let mut session = boot_mvs_with_saves(ClockChoice::Entered(BASE_CAL));
    session.set_save_anchor(utc);
    session.set_save_anchor(utc + 7_200);
    assert_eq!(run_one_field(&mut session).0, RunOutcome::FrameDone);
    let saves = session.saves_mut().unwrap();
    assert_eq!(saves.writer().newest_cabinet().unwrap().anchor, utc);
}

#[test]
fn movie_replay_with_sealed_rtc_seed_is_identical_and_rejects_mismatch() {
    let mut recorder = boot_mvs_with_saves(ClockChoice::Fixed(BASE_CAL));
    assert_eq!(run_one_field(&mut recorder).0, RunOutcome::FrameDone);
    recorder.begin_movie().unwrap();

    for field in 0..3u64 {
        let cut = recorder.cut();
        recorder
            .submit_input(
                cut,
                Input::Pad {
                    port: 0,
                    pressed: u8::try_from(field + 1).unwrap(),
                },
            )
            .unwrap();
        if field == 1 {
            recorder.submit_input(cut, Input::Dips(0xbf)).unwrap(); // live bit 6
            recorder
                .submit_input(cut, Input::CardWriteProtect(true))
                .unwrap();
        }
        assert_eq!(run_one_field(&mut recorder).0, RunOutcome::FrameDone);
    }
    let expected_digests = recorder.digests();
    let expected_hash = recorder.state_hash().unwrap();
    let movie = recorder.finish_movie().unwrap();
    assert!(movie.rtc_seed.is_some());

    // Replay on a fresh session with matching RTC seed.
    let mut replay = boot_mvs_with_saves(ClockChoice::Fixed(BASE_CAL));
    movie.restore_start(&mut replay).unwrap();
    let mut cursor = 0;
    for _ in 0..3 {
        movie.replay_due(&mut replay, &mut cursor).unwrap();
        assert_eq!(run_one_field(&mut replay).0, RunOutcome::FrameDone);
    }
    assert_eq!(cursor, movie.entries.len());
    assert_eq!(replay.digests(), expected_digests);
    assert_eq!(replay.state_hash().unwrap(), expected_hash);

    // Mismatched RTC seed is refused before loading checkpoint.
    let mut wrong_rtc = boot_mvs_with_saves(ClockChoice::Fixed(OTHER_CAL));
    assert_eq!(
        movie.restore_start(&mut wrong_rtc),
        Err(StateError::Incompatible)
    );
}

#[test]
fn session_gate_refuses_probes_mutation_cheats_debug_dips_and_sound_commands() {
    let mut session = boot_mvs_with_saves(ClockChoice::Fixed(BASE_CAL));

    // With probe open before claim, set hold_68000 and preview mix.
    {
        let probe = session
            .probe()
            .expect("probe open before claim")
            .ym2610_ext_mut()
            .unwrap();
        probe.ym2610_set_hold_68000(true).unwrap();
        probe
            .set_ym2610_mix(Ym2610MixControl::default().with_muted(Ym2610MixSource::Fm(0), true))
            .unwrap();
    }

    // Fresh cold session admits Hardcore and clears hold_68000 + preview mix.
    let mut claimed = boot_mvs_with_saves(ClockChoice::Fixed(BASE_CAL));
    claimed
        .enter_integrity_claim(IntegrityClaim::Hardcore)
        .unwrap();
    assert!(claimed.probe().is_none());
    assert_eq!(claimed.admit_debug(), Err(DebugError::Refused));
    assert_eq!(
        claimed.ym2610_send_sound_command(0x01),
        Err(DebugError::Refused)
    );
    assert_eq!(
        claimed.ym2610_set_hold_68000(true),
        Err(DebugError::Refused)
    );
    assert_eq!(claimed.ym2610_reset_sound(), Err(DebugError::Refused));
    assert_eq!(
        Probe::neogeo_write_debug_dips(&mut claimed, [0x01, 0x02]),
        Err(DebugError::Refused)
    );
    assert_eq!(
        claimed.set_cheats(top_cheats::Patches::default()),
        Err(DebugError::Refused)
    );
    assert_eq!(claimed.begin_movie(), Err(StateError::Refused));
    assert_eq!(
        claimed.load_state(StateContext::File, StateSource::Bytes(&[])),
        Err(StateError::Refused)
    );

    // Non-cold-boot session (after sound command) refuses entering a claim.
    assert!(
        session
            .enter_integrity_claim(IntegrityClaim::Hardcore)
            .is_err()
    );

    // User-entered RTC seed refused by Hardcore/Ranked, admitted by Verify.
    let mut user_rtc = boot_mvs_with_saves(ClockChoice::Entered(BASE_CAL));
    assert!(matches!(
        user_rtc.enter_integrity_claim(IntegrityClaim::Hardcore),
        Err(DebugError::IntegrityOption(_))
    ));
    assert!(matches!(
        user_rtc.enter_integrity_claim(IntegrityClaim::Ranked),
        Err(DebugError::IntegrityOption(_))
    ));
    assert!(
        user_rtc
            .enter_integrity_claim(IntegrityClaim::Verify)
            .is_ok()
    );

    // Universe/diagnostic/unqualified firmware refused by all claims.
    for class in [
        NeoGeoFirmwareClass::Universe,
        NeoGeoFirmwareClass::DiagnosticOverride,
        NeoGeoFirmwareClass::Unqualified,
    ] {
        let settings = ResolvedNeoGeoSettings::new(Board::Aes, class);
        let mut s = NeoGeoSession::boot_with_options(
            Board::Aes,
            synthetic_firmware_exec(Board::Aes),
            Some(synthetic_cartridge()),
            &CabinetBoot::default(),
            &CardBoot::default(),
            None,
            settings,
        )
        .unwrap();
        for claim in [
            IntegrityClaim::Hardcore,
            IntegrityClaim::Ranked,
            IntegrityClaim::Verify,
        ] {
            assert!(matches!(
                s.enter_integrity_claim(claim),
                Err(DebugError::IntegrityOption(_))
            ));
        }
    }
}

#[test]
fn cartridge_stores_refuse_edits_and_freezes_without_changing_the_cut() {
    use top_core::neogeo::{CartRamProfile, ProtectionKind};

    let mut cart = synthetic_cartridge();
    cart.cart_ram = CartRamProfile::Ram8K;
    cart.protection = ProtectionKind::Pvc;
    let mut session =
        NeoGeoSession::boot(Board::Mvs, synthetic_firmware_exec(Board::Mvs), Some(cart)).unwrap();
    let cut = session.cut();
    let hash = session.state_hash().unwrap();
    let epoch = session.system.neogeo_debug_epoch();
    let probe = session.probe().unwrap();
    assert_eq!(probe.editable_spaces(), [AddressSpace(2), AddressSpace(3)]);
    for id in 13..=18 {
        let space = AddressSpace(id);
        let len = probe.memory_len(space).unwrap();
        assert!(len > 0);
        let mut byte = [0];
        probe.peek(space, 0, &mut byte).unwrap();
        assert_eq!(
            probe.edit_memory(space, 0, &[!byte[0]]),
            Err(DebugError::Refused)
        );
        assert_eq!(
            probe.write_bytes(space, 0, &[!byte[0]], cut),
            Err(DebugError::Refused)
        );
        assert_eq!(probe.add_freeze(space, 0, 1), Err(DebugError::Unsupported));
        probe.peek(space, len - 1, &mut byte).unwrap();
        assert_eq!(
            probe.peek(space, len, &mut byte),
            Err(DebugError::Unavailable)
        );
    }
    assert!(probe.freezes().is_empty());
    assert!(probe.mutation_transcript().unwrap().entries.is_empty());
    assert!(!probe.armed());
    assert_eq!(session.cut(), cut);
    assert_eq!(session.system.neogeo_debug_epoch(), epoch);
    assert_eq!(session.state_hash().unwrap(), hash);

    let probe = session.probe().unwrap();
    probe.edit_memory(AddressSpace(2), 0, &[0x5a]).unwrap();
    let mut work = [0];
    probe.peek(AddressSpace(2), 0, &mut work).unwrap();
    assert_eq!(work, [0x5a]);
}

#[test]
fn mvs_store_reads_follow_the_guest_slot_without_redirecting_indexed_reads() {
    use top_core::neogeo::{BoardVariant, CartRamProfile, NeoGeoDebugMemory, ProtectionKind};

    let mut first = synthetic_cartridge();
    first.cart_ram = CartRamProfile::Ram8K;
    first.va.fill(0xa1);
    first.vb = None;
    // The test BIOS jumps to $120. Select slot 1, then loop in its P ROM.
    words(&mut first.p, 0x120, &[0x13fc, 1, 0x0038, 0x0021, 0x60fe]);
    let mut second = synthetic_cartridge();
    words(&mut second.p, 0x128, &[0x60fe]);
    second.protection = ProtectionKind::Pvc;
    second.m1 = vec![0x76; 0x2_0000].into_boxed_slice();
    second.va = vec![0xa2; 0x200].into_boxed_slice();
    second.vb = Some(vec![0xb2; 0x300].into_boxed_slice());
    let variant = BoardVariant::Mv4F;
    let system = System::neogeo_boot_slots(
        variant,
        synthetic_firmware_exec(Board::Mvs),
        &[Some(first), Some(second)],
        &CabinetBoot::for_variant(variant),
        &CardBoot::default(),
        &[],
        NonZeroU64::MIN,
    )
    .unwrap();
    let mut session = NeoGeoSession::from_neogeo_system(system);
    for slot in 0..=1 {
        if slot == 1 {
            assert_eq!(run_one_field(&mut session).0, RunOutcome::FrameDone);
        }
        let cut = session.cut();
        let hash = session.state_hash().unwrap();
        let sys = &session.system;
        assert_eq!(session.active_slot(), slot);
        let at = |index, memory| sys.neogeo_debug_memory_at(index, memory);
        let shared = at(0, NeoGeoDebugMemory::AdpcmA);
        assert!(core::ptr::eq(shared, at(0, NeoGeoDebugMemory::AdpcmB)));
        assert!(sys.neogeo_debug_pcm_regions_at(0).1.is_none());
        assert!(core::ptr::eq(
            at(0, NeoGeoDebugMemory::BoardSm1),
            at(2, NeoGeoDebugMemory::BoardSm1)
        ));
        for (space, memory, lengths, markers) in [
            (
                13,
                NeoGeoDebugMemory::M1,
                [0x1_0000, 0x2_0000],
                [0x3e, 0x76],
            ),
            (14, NeoGeoDebugMemory::BoardSm1, [0x1_0000; 2], [0x3e; 2]),
            (15, NeoGeoDebugMemory::AdpcmA, [0x100, 0x200], [0xa1, 0xa2]),
            (16, NeoGeoDebugMemory::AdpcmB, [0x100, 0x300], [0xa1, 0xb2]),
            (17, NeoGeoDebugMemory::CartRam, [8192, 0], [0; 2]),
            (18, NeoGeoDebugMemory::PvcRam, [0, 8192], [0; 2]),
        ] {
            for index in 0..2 {
                let bytes = at(index, memory);
                assert_eq!(bytes.len(), lengths[index]);
                if !bytes.is_empty() {
                    assert_eq!(bytes[0], markers[index]);
                }
            }
            if memory != NeoGeoDebugMemory::BoardSm1 {
                assert!(at(2, memory).is_empty());
            }
            assert!(at(usize::MAX, memory).is_empty());
            let live = at(usize::from(slot), memory);
            let id = AddressSpace(space);
            assert_eq!(session.memory_len(id), Some(live.len() as u64));
            let mut out = [0];
            if let Some(&first) = live.first() {
                session.peek(id, 0, &mut out).unwrap();
                assert_eq!(out, [first]);
            } else {
                assert_eq!(session.peek(id, 0, &mut out), Err(DebugError::Unavailable));
            }
        }
        assert_eq!(session.cut(), cut);
        assert_eq!(session.state_hash().unwrap(), hash);
    }
}

#[test]
fn a_freeze_arms_the_probe_and_a_search_does_not() {
    use top_host_api::{
        MemorySearchEndian, MemorySearchFormat, MemorySearchInitial, MemorySearchRequest,
        MemorySearchSignedness, MemorySearchWidth,
    };

    // "Work RAM" in the list of debugger spaces.
    const WORK_RAM: top_host_api::AddressSpace = top_host_api::AddressSpace(2);
    let mut session = boot_mvs_with_saves(ClockChoice::Fixed(BASE_CAL));
    assert!(!session.probe().unwrap().armed());
    let request = MemorySearchRequest {
        space: WORK_RAM,
        address: 0x1000,
        len: 32,
        format: MemorySearchFormat {
            width: MemorySearchWidth::Byte,
            endian: MemorySearchEndian::Little,
            signedness: MemorySearchSignedness::Unsigned,
        },
        initial: MemorySearchInitial::Unknown,
    };
    session
        .probe()
        .unwrap()
        .memory_search_start(request)
        .unwrap();
    assert!(session.probe().unwrap().memory_search_page(0, 1).is_ok());
    assert!(!session.probe().unwrap().armed());

    let id = session
        .probe()
        .unwrap()
        .add_freeze(WORK_RAM, 0x1000, 1)
        .unwrap();
    assert!(session.probe().unwrap().armed());
    run_one_field(&mut session);
    assert!(session.probe().unwrap().armed());
    session.probe().unwrap().remove_freeze(id).unwrap();
    assert!(!session.probe().unwrap().armed());
}

#[test]
fn a_held_68000_arms_the_probe_until_it_is_released() {
    let mut session = boot_mvs_with_saves(ClockChoice::Fixed(BASE_CAL));
    assert!(!session.probe().unwrap().armed());
    let probe = session.probe().unwrap();
    probe
        .ym2610_ext_mut()
        .unwrap()
        .ym2610_set_hold_68000(true)
        .unwrap();
    assert!(probe.armed());
    run_one_field(&mut session);
    let probe = session.probe().unwrap();
    assert!(probe.armed());
    probe
        .ym2610_ext_mut()
        .unwrap()
        .ym2610_set_hold_68000(false)
        .unwrap();
    assert!(!probe.armed());
}

#[test]
fn probe_wires_dbg3_dbg5_and_dbg6_panels() {
    let mut mvs = boot_mvs_with_saves(ClockChoice::Fixed(BASE_CAL));
    assert_eq!(run_one_field(&mut mvs).0, RunOutcome::FrameDone);

    // DBG3: LSPC viewer.
    assert!(Probe::lspc_supported(&mvs));
    assert!(Probe::lspc(&mvs).is_some());
    assert!(Probe::lspc_sprite_tile(&mvs, 0).is_some());
    assert!(Probe::lspc_fix_tile(&mvs, 0, 0).is_some());

    // DBG5: YM2610 panel, sound-command player, VGM capture.
    assert!(mvs.ym2610_ext().is_some());
    assert!(mvs.ym2610_view().is_ok());
    mvs.set_ym2610_vgm_capture(true).unwrap();
    assert!(mvs.ym2610_view().unwrap().vgm.recording);
    let capture = mvs.ym2610_vgm_capture_take().unwrap();
    assert_eq!(capture.chip_hz, crate::debug::ym2610::MVS_YM2610_HZ);
    mvs.clear_ym2610_vgm_capture().unwrap();
    mvs.ym2610_send_sound_command(0x33).unwrap();
    assert_eq!(mvs.ym2610_view().unwrap().player.command, 0x33);
    mvs.ym2610_reset_sound().unwrap();

    // DBG6: System panel, live DIPs and Debug DIPs.
    assert!(Probe::neogeo_system_supported(&mvs));
    let sys_view = mvs.neogeo_ext().unwrap().neogeo_system_view().unwrap();
    assert!(sys_view.is_mvs);
    assert!(sys_view.dips.is_some());
    assert_eq!(sys_view.debug_dips.pointer, Some(0x0010_0200));

    // Reject boot-class DIP bit change; accept live-class bits 6 and 7.
    assert_eq!(
        Probe::neogeo_set_live_dips(&mut mvs, 0xfe),
        Err(DebugError::InvalidTarget)
    );
    Probe::neogeo_set_live_dips(&mut mvs, 0x3f).unwrap();

    // Write Debug DIPs through the session gate.
    Probe::neogeo_write_debug_dips(&mut mvs, [0x12, 0x34]).unwrap();
    assert_eq!(
        mvs.neogeo_ext()
            .unwrap()
            .neogeo_system_view()
            .unwrap()
            .debug_dips
            .values,
        Some([0x12, 0x34])
    );

    // AES rejects live DIPs.
    let mut aes = boot_aes();
    assert_eq!(
        Probe::neogeo_set_live_dips(&mut aes, 0xbf),
        Err(DebugError::Unsupported)
    );
}

#[test]
#[allow(clippy::too_many_lines)] // One session checks cheats against the same identity and gate.
fn ram_codes_apply_through_the_session_gate_and_preserve_identity() {
    let rom = [0x3c; 20];
    let codes = ["100010:5a", "100020:1234"];
    let entry = top_cheats::IndexEntry {
        served_for: rom,
        validated: Some(rom),
        kind: "ram",
        codes: &codes,
    };
    // Mismatched ROM hash refuses the whole entry before reaching the session.
    assert_eq!(
        top_cheats::admit_index_entry(top_cheats::System::NeoGeo, &[0x4d; 20], &entry),
        Err(top_cheats::AdmitError::HashMismatch)
    );

    let mut session = boot_mvs_with_saves(ClockChoice::Fixed(BASE_CAL));
    let identity_before = session.replay_identity().clone();
    let state_id_before = session.system.neogeo_state_identity();

    let mut admitted =
        top_cheats::admit_index_entry(top_cheats::System::NeoGeo, &rom, &entry).unwrap();
    // Mix in a ROM patch to confirm retain_supported drops non-RAM kinds.
    admitted.push(top_cheats::Patch::RomByte {
        address: 0x00_0100,
        value: 0xff,
        compare: None,
    });
    // Later code at the same address overrides earlier code without tripping
    // neogeo_debug_write_memory's duplicate-target check.
    admitted.push(top_cheats::Patch::RamByte {
        address: 0x10_0010,
        value: 0xa5,
    });
    // Out-of-range/mirror/backup addresses must never write even if supplied directly.
    admitted.push(top_cheats::Patch::RamByte {
        address: 0x11_0030,
        value: 0xee,
    });
    admitted.push(top_cheats::Patch::RamWord {
        address: 0x10_ffff,
        value: 0x7788,
    });
    admitted.push(top_cheats::Patch::RamByte {
        address: 0xd0_0000,
        value: 0x99,
    });

    let support = session
        .set_cheats(top_cheats::Patches::from_patches(admitted))
        .unwrap();
    assert_eq!(
        support,
        top_cheats::Support {
            rom: false,
            ram: true,
        }
    );
    assert!(session.cheats().rom_is_empty());

    assert!(session.apply_cheats_field());
    {
        let work = session
            .system
            .neogeo_debug_memory(top_core::neogeo::NeoGeoDebugMemory::Work);
        assert_eq!(work[0x0010], 0xa5);
        assert_eq!((work[0x0020], work[0x0021]), (0x12, 0x34));
        assert_eq!(work[0x0030], 0x00);
        assert_eq!(work[0xffff], 0x00);
        let backup = session
            .system
            .neogeo_debug_memory(top_core::neogeo::NeoGeoDebugMemory::Backup);
        assert_eq!(backup[0], 0x00);
    }

    // Overwrite work RAM; the next field reapplies the enabled cheat code.
    session
        .system
        .neogeo_debug_write_memory(&[top_core::neogeo::NeoGeoMemoryWrite {
            space: top_core::neogeo::NeoGeoWriteSpace::Main,
            address: 0x10_0010,
            bytes: vec![0x00],
        }])
        .unwrap();
    assert_eq!(run_one_field(&mut session).0, RunOutcome::FrameDone);
    let work = session
        .system
        .neogeo_debug_memory(top_core::neogeo::NeoGeoDebugMemory::Work);
    assert_eq!(work[0x0010], 0xa5);

    // RAM codes are session state and never change replay or savestate identity.
    assert_eq!(session.replay_identity(), &identity_before);
    assert_eq!(session.system.neogeo_state_identity(), state_id_before);

    // Integrity reports MachineAltering and refuses entering claims.
    assert!(
        session
            .integrity()
            .enhancements
            .contains(&EnhancementClass::MachineAltering)
    );
    assert!(matches!(
        session.enter_integrity_claim(IntegrityClaim::Hardcore),
        Err(DebugError::IntegrityOption(_))
    ));

    // Patch gate refuses claims and reports patched metadata.
    let mut patched = boot_mvs_with_saves(ClockChoice::Fixed(BASE_CAL));
    assert!(!patched.cartridge_patched());
    patched.mark_cartridge_patched().unwrap();
    assert!(patched.cartridge_patched());
    let report = patched.integrity();
    assert!(
        report
            .options
            .iter()
            .any(|(k, v)| k == "neogeo_patched_rom" && v == "true")
    );
    assert!(
        report
            .enhancements
            .contains(&EnhancementClass::MachineAltering)
    );
    for claim in [
        IntegrityClaim::Hardcore,
        IntegrityClaim::Ranked,
        IntegrityClaim::Verify,
    ] {
        assert!(matches!(
            patched.enter_integrity_claim(claim),
            Err(DebugError::IntegrityOption(_))
        ));
    }

    // Active claims refuse both set_cheats and mark_cartridge_patched.
    let mut claimed = boot_mvs_with_saves(ClockChoice::Fixed(BASE_CAL));
    claimed
        .enter_integrity_claim(IntegrityClaim::Hardcore)
        .unwrap();
    assert_eq!(
        claimed.set_cheats(top_cheats::Patches::from_patches([
            top_cheats::Patch::RamByte {
                address: 0x10_0010,
                value: 0x01,
            },
        ])),
        Err(DebugError::Refused)
    );
    assert_eq!(claimed.mark_cartridge_patched(), Err(DebugError::Refused));
}

fn boot_mvs_variant_controller(
    variant: top_core::neogeo::BoardVariant,
    controller: ControllerKind,
) -> NeoGeoSession {
    let cabinet = CabinetBoot {
        fit: variant.fit(),
        ..CabinetBoot::default()
    };
    let system = System::neogeo_boot_variant_with_controller(
        variant,
        controller,
        synthetic_firmware_exec(Board::Mvs),
        Some(synthetic_cartridge()),
        &cabinet,
        &CardBoot::default(),
        NonZeroU64::MIN,
    )
    .unwrap();
    NeoGeoSession::from_neogeo_system(system)
}

#[test]
#[allow(clippy::too_many_lines)] // Keep special controller inputs beside the observed mux output.
fn special_controller_ports_and_push_events_route_to_core_mux() {
    use top_core::neogeo::BoardVariant;

    // Mahjong panel: port 0 advertises NEOGEO_MAHJONG, port 1 stays NEOGEO_JOYPAD.
    let mut mahjong = boot_mvs_variant_controller(BoardVariant::Mv1, ControllerKind::Mahjong);
    assert_eq!(mahjong.device(0), Some(NEOGEO_MAHJONG));
    assert_eq!(mahjong.device(1), Some(NEOGEO_JOYPAD));
    mahjong
        .push_event(HostEvent {
            at: None,
            kind: HostEventKind::NeoGeoMahjong {
                rows: [0x05, 0x02, 0x10],
            },
        })
        .unwrap();
    assert_eq!(
        mahjong
            .integrity()
            .options
            .iter()
            .find(|(k, _)| k == NEOGEO_CONTROLLER_KEY),
        Some(&(NEOGEO_CONTROLLER_KEY.into(), "mahjong".into()))
    );

    // Irritating Maze: port 0 advertises NEOGEO_IRRMAZE_TRACKBALL; mouse/trackball accepted.
    let mut irrmaze = boot_mvs_variant_controller(BoardVariant::Mv1B, ControllerKind::IrrMaze);
    assert_eq!(irrmaze.device(0), Some(NEOGEO_IRRMAZE_TRACKBALL));
    irrmaze
        .push_event(HostEvent {
            at: None,
            kind: HostEventKind::Trackball {
                port: 0,
                input: top_host_api::TrackballInput {
                    delta: [5, -3],
                    buttons: 0x03,
                },
            },
        })
        .unwrap();
    irrmaze
        .push_event(HostEvent {
            at: None,
            kind: HostEventKind::Mouse {
                port: 0,
                dx: 2,
                dy: 4,
                buttons: 0x01,
            },
        })
        .unwrap();
    assert_eq!(
        irrmaze.push_event(HostEvent {
            at: None,
            kind: HostEventKind::NeoGeoMahjong { rows: [1, 0, 0] },
        }),
        Err(EventError::Unsupported)
    );

    // kizuna4p: accepts TapPad sockets 0..4 and keeps P1/P2 start/select independent.
    let mut kizuna = boot_mvs_variant_controller(BoardVariant::Mv1C, ControllerKind::Kizuna4p);
    assert_eq!(kizuna.device(0), Some(NEOGEO_KIZUNA_4P));
    assert_eq!(kizuna.device(1), Some(NEOGEO_KIZUNA_4P));
    kizuna
        .push_event(HostEvent {
            at: None,
            kind: HostEventKind::TapPad {
                ea: false,
                port: 0,
                socket: 0,
                buttons: 1 << 3, // P1 Start
            },
        })
        .unwrap();
    kizuna
        .push_event(HostEvent {
            at: None,
            kind: HostEventKind::TapPad {
                ea: false,
                port: 0,
                socket: 1,
                buttons: 1 << 4, // P2 Up (does not clobber P1 Start)
            },
        })
        .unwrap();
    kizuna
        .push_event(HostEvent {
            at: None,
            kind: HostEventKind::TapPad {
                ea: false,
                port: 0,
                socket: 3,
                buttons: (1 << 3) | (1 << 7), // P4 Start + Right
            },
        })
        .unwrap();
    assert_eq!(kizuna.start_select, 0x01);
    assert_eq!(kizuna.extra_starts, 0x02);

    // Pop 'n Bounce dial: accepts both Trackball and Paddle events on ports 0 and 1.
    let mut dial = boot_mvs_variant_controller(BoardVariant::Mv1, ControllerKind::PopBounceDial);
    assert_eq!(dial.device(0), Some(NEOGEO_POPBOUNCE_DIAL));
    assert_eq!(dial.device(1), Some(NEOGEO_POPBOUNCE_DIAL));
    dial.push_event(HostEvent {
        at: None,
        kind: HostEventKind::Trackball {
            port: 0,
            input: top_host_api::TrackballInput {
                delta: [10, 0],
                buttons: 1,
            },
        },
    })
    .unwrap();
    dial.push_event(HostEvent {
        at: None,
        kind: HostEventKind::Paddle {
            port: 1,
            position: 40,
            fire: false,
        },
    })
    .unwrap();
    dial.push_event(HostEvent {
        at: None,
        kind: HostEventKind::Paddle {
            port: 1,
            position: 52,
            fire: true,
        },
    })
    .unwrap();
    assert_eq!(dial.dial_prev, [None, Some(52)]);
}

#[test]
fn a_clock_event_is_admitted_recorded_and_replayed() {
    let event = |at, path, act| HostEvent {
        at,
        kind: HostEventKind::Clock { path, act },
    };
    let here = DevicePath::CONSOLE;
    let day = ClockAct::Advance(86_400);
    let mut recorder = boot_mvs_with_saves(ClockChoice::Fixed(BASE_CAL));
    recorder.begin_movie().unwrap();
    run_one_field(&mut recorder);
    recorder
        .push_event(event(None, here, ClockAct::Set(OTHER_CAL)))
        .unwrap();
    recorder.push_event(event(None, here, day)).unwrap();
    let rtc = recorder.system.neogeo_rtc().unwrap();
    let calendar = rtc.calendar();
    assert_eq!(
        (calendar.month, calendar.day, calendar.hour, calendar.minute),
        (1, 5, 6, 30)
    );
    assert_eq!(rtc.date_writes(), 1);
    let cut = recorder.cut();
    let at = |edge| Some(Time { edge, ..cut });
    for (at, path, error) in [
        (at(cut.edge - 1), here, EventError::Past),
        (at(cut.edge + 1), here, EventError::Refused),
        (None, DevicePath::port(0), EventError::Unsupported),
    ] {
        assert_eq!(recorder.push_event(event(at, path, day)), Err(error));
    }
    run_one_field(&mut recorder);
    let movie = recorder.finish_movie().unwrap();
    assert_eq!(movie.entries.len(), 2);

    let mut replay = boot_mvs_with_saves(ClockChoice::Fixed(BASE_CAL));
    movie.restore_start(&mut replay).unwrap();
    let mut cursor = 0;
    for _ in 0..2 {
        movie.replay_due(&mut replay, &mut cursor).unwrap();
        run_one_field(&mut replay);
    }
    assert_eq!(cursor, 2);
    assert_eq!(replay.state_hash().unwrap(), recorder.state_hash().unwrap());

    let mut changed = boot_mvs_with_saves(ClockChoice::Fixed(BASE_CAL));
    changed.push_event(event(None, here, day)).unwrap();
    assert!(changed.cold_boot_invalidated);
    for claim in [
        IntegrityClaim::Hardcore,
        IntegrityClaim::Ranked,
        IntegrityClaim::Verify,
    ] {
        let mut claimed = boot_mvs_with_saves(ClockChoice::Fixed(BASE_CAL));
        claimed.integrity_claim = Some(claim);
        assert_eq!(
            claimed.push_event(event(None, here, day)),
            Err(EventError::Refused)
        );
    }
}

fn synthetic_aes_pal_system() -> System<NeoGeo> {
    System::neogeo_boot_variant(
        top_core::neogeo::BoardVariant::AesPal,
        synthetic_firmware_exec(Board::Aes),
        Some(synthetic_cartridge()),
        &CabinetBoot::default(),
        &CardBoot::default(),
        NonZeroU64::MIN,
    )
    .unwrap()
}

#[test]
fn pal_rewind_captures_each_field_once_and_restores_adjacent_cuts() {
    let mut pal = NeoGeoSession::from_neogeo_system(synthetic_aes_pal_system());
    assert!(pal.configure_rewind(pal.positional_len() * 8, 8));
    let mut hashes = Vec::new();
    for field in 1..=3 {
        assert_eq!(run_one_field(&mut pal).0, RunOutcome::FrameDone);
        assert_eq!(pal.cut().edge, field * 7_667_712_000);
        hashes.push(pal.state_hash().unwrap());
        assert!(pal.capture_rewind().unwrap().is_some());
        assert!(pal.capture_rewind().unwrap().is_none());
    }
    assert_eq!(pal.rewind_available(), 2);
    for index in [1, 0] {
        pal.rewind(1).unwrap();
        assert_eq!(pal.rewind_available(), index);
        assert_eq!(pal.state_hash().unwrap(), hashes[index]);
        assert_eq!(pal.retained_picture().unwrap().height, 256);
    }
    assert_eq!(run_one_field(&mut pal).0, RunOutcome::FrameDone);
    assert_eq!(pal.state_hash().unwrap(), hashes[1]);
}

#[test]
fn pal_aes_session_reports_320x256_pal_and_exact_rational_rate() {
    let mut pal = NeoGeoSession::from_neogeo_system(synthetic_aes_pal_system());
    assert_eq!(pal.tv_standard(), TvStandard::Pal);
    assert_eq!(pal.field_ticks(), 7_667_712_000);
    assert_eq!(pal.field_rate(), (8_055_943, 159_744));

    let av = pal.av_info();
    assert_eq!((av.width, av.height), (320, 256));
    assert_eq!(av.fps, ratio(8_055_943, 159_744));
    assert_eq!(av.sample_rate, ratio(48_000, 1));
    assert_eq!(pal.grid().output_pair(), 8_055_943);
    assert!(
        pal.integrity()
            .options
            .contains(&(NEOGEO_BOARD_KEY.into(), "aes-pal".into()))
    );

    assert_eq!(run_one_field(&mut pal).0, RunOutcome::FrameDone);
    assert_eq!(pal.cut().edge, 7_667_712_000);
    let frame = pal.retained_picture().unwrap();
    assert_eq!((frame.width, frame.height), (320, 256));
    assert_eq!(frame.pixels.len(), 320 * 256 * 4);
    assert_eq!(frame.field.unwrap().standard, VideoStandard::Pal);
    let saved = pal.save_named_slot("PAL").unwrap();
    assert_eq!(run_one_field(&mut pal).0, RunOutcome::FrameDone);
    let expected = pal.state_hash().unwrap();
    pal.load_named_slot(&saved).unwrap();
    assert_eq!(pal.cut().edge, 7_667_712_000);
    assert_eq!(pal.retained_picture().unwrap().height, 256);
    assert_eq!(run_one_field(&mut pal).0, RunOutcome::FrameDone);
    assert_eq!(pal.state_hash().unwrap(), expected);

    // NTSC AES session stays unchanged at 320x224 and 8_055_943 / 135_168 Hz.
    let ntsc_sys = System::neogeo_boot(
        Board::Aes,
        synthetic_firmware_exec(Board::Aes),
        Some(synthetic_cartridge()),
        NonZeroU64::MIN,
    )
    .unwrap();
    let ntsc = NeoGeoSession::from_neogeo_system(ntsc_sys);
    assert_eq!(
        ntsc.replay_identity().firmware_class,
        NeoGeoFirmwareClass::Stock
    );
    let ntsc_av = ntsc.av_info();
    assert_eq!((ntsc_av.width, ntsc_av.height), (320, 224));
    assert_eq!(ntsc_av.fps, ratio(8_055_943, 135_168));
    assert_eq!(ntsc_av.sample_rate, ratio(48_000, 1));
    assert_eq!(ntsc.grid().output_pair(), pal.grid().output_pair());
}

#[test]
fn unqualified_aes_pal_refuses_all_claims_and_preserves_specific_bios_reasons() {
    use NeoGeoFirmwareClass::{DiagnosticOverride, Stock, Universe, Unqualified};

    for (bios, class, reason) in [
        (Stock, Unqualified, UNQUALIFIED_CLAIM_REFUSAL),
        (Universe, Universe, UNIVERSE_CLAIM_REFUSAL),
        (
            DiagnosticOverride,
            DiagnosticOverride,
            DIAGNOSTIC_CLAIM_REFUSAL,
        ),
    ] {
        let mut session = NeoGeoSession::from_neogeo_system_with_saves(
            synthetic_aes_pal_system(),
            None,
            None,
            None,
            ResolvedNeoGeoSettings::new(Board::Aes, bios),
        );
        assert_eq!(session.resolved_settings().firmware_class, class);
        assert_eq!(session.replay_identity().firmware_class, class);
        assert!(
            session
                .integrity()
                .options
                .contains(&("neogeo_firmware_class".into(), class.as_str().into()))
        );
        for claim in [
            IntegrityClaim::Hardcore,
            IntegrityClaim::Ranked,
            IntegrityClaim::Verify,
        ] {
            assert_eq!(
                session.enter_integrity_claim(claim),
                Err(DebugError::IntegrityOption(reason))
            );
            assert_eq!(session.active_integrity_claim(), None);
        }
    }
}

#[test]
fn cartridge_debugger_uses_the_running_oscillator_and_visible_lines() {
    use crate::debug::neo::NeoBoard;
    use top_core::neogeo::BoardVariant;

    for (variant, lines, cut, visible) in [
        (BoardVariant::AesPal, 312, 0, 56..312),
        (BoardVariant::Aes, 264, 248, 24..248),
        (BoardVariant::Mv1, 264, 248, 24..248),
    ] {
        let board = variant.board();
        let system = System::neogeo_boot_variant(
            variant,
            synthetic_firmware_exec(board),
            Some(synthetic_cartridge()),
            &CabinetBoot::for_variant(variant),
            &CardBoot::default(),
            NonZeroU64::MIN,
        )
        .unwrap();
        let mut session = NeoGeoSession::from_neogeo_system(system);
        session.set_neo_events(true).unwrap();
        let grid = session.neo_events_view().unwrap().profile.unwrap().grid;
        assert_eq!(
            (grid.lines(), grid.cut_line(), grid.dots()),
            (lines, cut, 384)
        );
        assert_eq!(grid.field_ticks(), session.field_ticks());
        assert_eq!(grid.beam(session.field_ticks()).line, cut);
        assert_eq!(session.system.bus_time()(1), board_time(board, 1));
        assert_eq!(
            session.system.bus_profile().watchdog_period_ticks,
            board.grid().watchdog()
        );
        assert_eq!(session.system.sprite_lines().unwrap().len(), visible.len());
        assert_eq!(
            session.system.fault_profile().picture,
            Some((grid, visible))
        );
    }
}

struct CollectAudio(Vec<[i16; 2]>);

impl AudioSink for CollectAudio {
    fn push(&mut self, batch: PcmBatch<'_>) {
        self.0.extend_from_slice(batch.frames);
    }
}

fn run_one_field_audio(session: &mut NeoGeoSession, audio: &mut CollectAudio) -> RunOutcome {
    let ctl = RunControl {
        video: true,
        audio: true,
        audio_never_needed: false,
        phase: ExecutionPhase::Retained,
    };
    let mut effects = CaptureEffects(Vec::new());
    let mut out = FrameOutputs {
        video: VideoOut::None,
        audio,
        effects: &mut effects,
    };
    session.run_frame(ctl, &mut out)
}

/// Z80 program for cartridge YM2610 DBG5 regression tests: enables NMI
/// (`OUT ($08), A`), starts SSG tone A and ADPCM-A voice 0 (block 0..0), and
/// in the NMI handler at `$0066` reads port `$00`, writes `cmd ^ 0x55` to
/// reply port `$0C`, and returns.
fn ym2610_cart_z80() -> Vec<u8> {
    let mut code = vec![0u8; 0x1_0000];
    let init: &[u8] = &[
        0x31, 0xfe, 0xff, // LD SP, $FFFE
        0xd3, 0x08, // OUT ($08), A (enable NMI)
        // SSG channel A: period = 4, mixer = $3E (tone A on), vol = 15.
        0x3e, 0x00, 0xd3, 0x04, 0x3e, 0x04, 0xd3, 0x05, // A:$00 = 4
        0x3e, 0x07, 0xd3, 0x04, 0x3e, 0x3e, 0xd3, 0x05, // A:$07 = $3E
        0x3e, 0x08, 0xd3, 0x04, 0x3e, 0x0f, 0xd3, 0x05, // A:$08 = $0F
        // ADPCM-A master = $3F, voice 0 pan/level = $DF, start = 0, end = 0, key on.
        0x3e, 0x01, 0xd3, 0x06, 0x3e, 0x3f, 0xd3, 0x07, // B:$01 = $3F
        0x3e, 0x08, 0xd3, 0x06, 0x3e, 0xdf, 0xd3, 0x07, // B:$08 = $DF
        0x3e, 0x10, 0xd3, 0x06, 0x3e, 0x00, 0xd3, 0x07, // B:$10 = 0
        0x3e, 0x18, 0xd3, 0x06, 0x3e, 0x00, 0xd3, 0x07, // B:$18 = 0
        0x3e, 0x20, 0xd3, 0x06, 0x3e, 0x00, 0xd3, 0x07, // B:$20 = 0
        0x3e, 0x28, 0xd3, 0x06, 0x3e, 0x00, 0xd3, 0x07, // B:$28 = 0
        0x3e, 0x00, 0xd3, 0x06, 0x3e, 0x01, 0xd3, 0x07, // B:$00 = $01
        0x18, 0xfe, // JR -2
    ];
    code[..init.len()].copy_from_slice(init);
    let nmi: &[u8] = &[
        0xdb, 0x00, // IN A, ($00)
        0xee, 0x55, // XOR $55
        0xd3, 0x0c, // OUT ($0C), A
        0xed, 0x45, // RETN
    ];
    code[0x66..0x66 + nmi.len()].copy_from_slice(nmi);
    code
}

fn boot_ym2610_cart_session(board: Board) -> NeoGeoSession {
    let z80 = ym2610_cart_z80();
    let fw = synthetic_firmware_with_sound(board, z80.clone());
    let mut cart = synthetic_cartridge();
    cart.m1 = z80.into_boxed_slice();
    let mut va = vec![0u8; 0x100];
    va[..64].fill(0x35);
    let mut vb = vec![0u8; 0x100];
    vb[..32].fill(0x73);
    cart.va = va.into_boxed_slice();
    cart.vb = Some(vb.into_boxed_slice());

    NeoGeoSession::boot(board, fw, Some(cart)).unwrap()
}

/// Read the start bank from M1 bank 5 (16 KiB) via IN A,(C).
/// Only V-A at 6 MiB has the test byte. Zero substitution or mirroring
/// would decode two positive steps instead of the negative first level.
#[test]
fn ym2610_banked_m1_selects_high_v_rom_audio_on_mvs_and_aes() {
    for board in [Board::Mvs, Board::Aes] {
        let mut m1 = vec![0; 0x2_0000];
        let program = [
            0x01, 0x0b, 0x05, 0xed, 0x78, // LD BC,$050B / IN A,(C)
            0x3e, 0x18, 0xd3, 0x06, // B:$18 (voice 0 start high)
            0x3a, 0x00, 0x80, 0xd3, 0x07, // LD A,($8000) / OUT ($07),A
            0x3e, 0x01, 0xd3, 0x06, 0x3e, 0x3f, 0xd3, 0x07, // master
            0x3e, 0x08, 0xd3, 0x06, 0x3e, 0x9f, 0xd3, 0x07, // left only
            0x3e, 0x00, 0xd3, 0x06, 0x3e, 0x01, 0xd3, 0x07, // key on
            0x76, // HALT
        ];
        m1[..program.len()].copy_from_slice(&program);
        m1[5 * 0x4000] = 0x60;
        let fw = synthetic_firmware_with_sound(board, m1[..0x1_0000].to_vec());
        let mut cart = synthetic_cartridge();
        cart.m1 = m1.into_boxed_slice();
        cart.va = vec![0; 0x70_0000].into_boxed_slice();
        cart.va[0x60_0000] = 0x97;
        cart.vb = None;
        let mut session = NeoGeoSession::boot(board, fw, Some(cart)).unwrap();
        let mut audio = CollectAudio(Vec::new());
        assert_eq!(
            run_one_field_audio(&mut session, &mut audio),
            RunOutcome::FrameDone
        );
        let view = session.ym2610_view().unwrap();
        assert!(view.mix.is_default());
        assert_eq!(view.adpcm_a.voices[0].start_addr, 0x60_0000);
        // Predictors -6 and +24 at full gain, each held for >2 output pairs.
        assert!(audio.0.contains(&[-48, 0]), "{board:?}");
        assert!(audio.0.contains(&[180, 0]), "{board:?}");
        assert!(audio.0.iter().all(|pair| pair[1] == 0));
    }
}

#[test]
fn ym2610_cartridge_mute_and_solo_leave_canonical_digests_unchanged() {
    for board in [Board::Mvs, Board::Aes] {
        let mut plain = boot_ym2610_cart_session(board);
        let mut muted = boot_ym2610_cart_session(board);
        let mut soloed = boot_ym2610_cart_session(board);

        muted
            .set_ym2610_mix(
                Ym2610MixControl::default()
                    .with_muted(Ym2610MixSource::Ssg(0), true)
                    .with_muted(Ym2610MixSource::AdpcmA(0), true),
            )
            .unwrap();
        soloed
            .set_ym2610_mix(Ym2610MixControl::default().with_solo(Ym2610MixSource::Ssg(0), true))
            .unwrap();

        let (mut plain_pcm, mut muted_pcm, mut solo_pcm) = (
            CollectAudio(Vec::new()),
            CollectAudio(Vec::new()),
            CollectAudio(Vec::new()),
        );
        for _ in 0..3 {
            assert_eq!(
                run_one_field_audio(&mut plain, &mut plain_pcm),
                RunOutcome::FrameDone,
                "{board:?}"
            );
            assert_eq!(
                run_one_field_audio(&mut muted, &mut muted_pcm),
                RunOutcome::FrameDone,
                "{board:?}"
            );
            assert_eq!(
                run_one_field_audio(&mut soloed, &mut solo_pcm),
                RunOutcome::FrameDone,
                "{board:?}"
            );
        }

        assert_eq!(plain.digests(), muted.digests(), "{board:?}");
        assert_eq!(plain.digests(), soloed.digests(), "{board:?}");
        assert_eq!(
            plain.state_hash().unwrap(),
            muted.state_hash().unwrap(),
            "{board:?}"
        );
        assert_eq!(
            plain.state_hash().unwrap(),
            soloed.state_hash().unwrap(),
            "{board:?}"
        );

        assert!(!plain_pcm.0.is_empty(), "{board:?}");
        assert_eq!(muted_pcm.0.len(), plain_pcm.0.len(), "{board:?}");
        assert_eq!(solo_pcm.0.len(), plain_pcm.0.len(), "{board:?}");
        assert!(plain_pcm.0.iter().any(|&f| f != [0; 2]), "{board:?}");
        assert!(muted_pcm.0.iter().all(|&f| f == [0; 2]), "{board:?}");
        assert!(solo_pcm.0.iter().any(|&f| f != [0; 2]), "{board:?}");
        assert_ne!(solo_pcm.0, plain_pcm.0, "{board:?}");

        let view = plain.ym2610_view().unwrap();
        assert!(view.adpcm_b.is_some(), "{board:?}");
        assert_eq!(view.ssg.channels[0].period, 4, "{board:?}");
        assert_eq!(view.ssg.channels[0].volume, 15, "{board:?}");
        assert_eq!(view.adpcm_a.master_level, 0x3f, "{board:?}");
        assert_eq!(view.adpcm_a.voices[0].start_addr, 0, "{board:?}");
        assert_eq!(view.adpcm_a.voices[0].end_addr, 0xff, "{board:?}");
    }
}

#[test]
fn ym2610_cartridge_vgm_capture_records_writes_and_adpcm_blocks_on_mvs_and_aes() {
    for (board, expected_hz) in [
        (Board::Mvs, crate::debug::ym2610::MVS_YM2610_HZ),
        (Board::Aes, crate::debug::ym2610::AES_YM2610_HZ),
    ] {
        let mut s = boot_ym2610_cart_session(board);
        {
            let probe = s.probe().unwrap().ym2610_ext_mut().unwrap();
            assert_eq!(
                probe.ym2610_vgm_capture_take(),
                Err(DebugError::Unavailable),
                "{board:?}"
            );
            probe.set_ym2610_vgm_capture(true).unwrap();
            assert!(probe.armed(), "{board:?}");
        }
        let mut pcm = CollectAudio(Vec::new());
        assert_eq!(run_one_field_audio(&mut s, &mut pcm), RunOutcome::FrameDone);

        let capture = {
            let probe = s.probe().unwrap().ym2610_ext_mut().unwrap();
            probe.set_ym2610_vgm_capture(false).unwrap();
            assert!(!probe.armed(), "{board:?}");
            probe.ym2610_vgm_capture_take().unwrap()
        };
        let page = s.ym2610_vgm_page(0, 128).unwrap();
        assert_eq!(page.status, s.ym2610_view().unwrap().vgm);
        assert_eq!(page.status.duration_ticks, capture.duration_ticks);
        assert_eq!(page.status.dropped, capture.dropped);
        assert_eq!(page.writes, capture.writes.as_slice());
        assert_eq!(capture.chip_hz, expected_hz, "{board:?}");
        assert!(capture.duration_ticks > 0, "{board:?}");
        assert_eq!(capture.adpcm_a.len(), 256, "{board:?}");
        assert_eq!(&capture.adpcm_a[..64], &[0x35u8; 64], "{board:?}");
        assert_eq!(capture.adpcm_b.len(), 256, "{board:?}");
        assert_eq!(&capture.adpcm_b[..32], &[0x73u8; 32], "{board:?}");
        assert!(
            capture
                .writes
                .iter()
                .any(|w| w.bank == 0 && w.reg == 0x08 && w.value == 0x0f),
            "{board:?}"
        );
        assert!(
            capture
                .writes
                .iter()
                .any(|w| w.bank == 1 && w.reg == 0x00 && w.value == 0x01),
            "{board:?}"
        );

        s.clear_ym2610_vgm_capture().unwrap();
        assert_eq!(
            s.ym2610_vgm_capture_take(),
            Err(DebugError::Unavailable),
            "{board:?}"
        );

        // Hold the 68000, let any in-flight bus cycle settle into the parked state,
        // then send a sound command and verify the 68000 stays frozen while Z80 echoes cmd ^ 0x55.
        let d0_before = {
            let probe = s.probe().unwrap().ym2610_ext_mut().unwrap();
            probe.ym2610_set_hold_68000(true).unwrap();
            probe
                .registers(crate::debug::neo::NEO_M68K)
                .unwrap()
                .into_iter()
                .find(|r| r.name == "D0")
                .unwrap()
                .value
        };
        assert_eq!(run_one_field_audio(&mut s, &mut pcm), RunOutcome::FrameDone);
        let m68k_parked = {
            let probe = s.probe().unwrap().ym2610_ext_mut().unwrap();
            let regs = probe.registers(crate::debug::neo::NEO_M68K).unwrap();
            let d0_parked = regs.iter().find(|r| r.name == "D0").unwrap().value;
            assert!(
                d0_parked.saturating_sub(d0_before) <= 1,
                "{board:?}: 68000 drifted while parking ({d0_before} -> {d0_parked})"
            );
            probe.ym2610_send_sound_command(0x2a).unwrap();
            regs
        };
        assert_eq!(run_one_field_audio(&mut s, &mut pcm), RunOutcome::FrameDone);
        let probe = s.probe().unwrap().ym2610_ext_mut().unwrap();
        assert_eq!(
            probe.registers(crate::debug::neo::NEO_M68K).unwrap(),
            m68k_parked,
            "{board:?}"
        );
        let view = probe.ym2610_view().unwrap();
        assert!(view.player.hold_68000, "{board:?}");
        assert!(view.player.nmi_enabled, "{board:?}");
        assert_eq!(view.player.command, 0x2a, "{board:?}");
        assert_eq!(view.player.reply, 0x2a ^ 0x55, "{board:?}");
        assert_eq!(view.player.recent_commands.len(), 1, "{board:?}");
        assert_eq!(view.player.recent_commands[0].command, 0x2a, "{board:?}");
        assert!(s.cold_boot_invalidated, "{board:?}");
    }
}

/// Synthetic cartridge that configures LSPCMODE (`$3C0006`) with `animation_speed = 2`
/// and runs a deterministic 68000 loop mutating `D0`, `A0` and work RAM.
fn lspc_and_trace_cartridge() -> Cartridge {
    let mut p = vec![0; 0x10_0000];
    p[0x100..0x107].copy_from_slice(b"NEO-GEO");
    words(
        &mut p,
        0x120,
        &[
            0x46fc, 0x2700, // MOVE #$2700,SR
            0x33fc, 0x0200, 0x003c, 0x0006, // MOVE.W #$0200,$3C0006.l (speed=2, anim on)
            0x7000, // MOVEQ #0,D0
            0x41f9, 0x0010, 0x0000, // LEA $100000.l,A0
            0x5280, // loop ($134): ADDQ.L #1,D0
            0x3080, // MOVE.W D0,(A0)
            0x13c0, 0x0030, 0x0001, // MOVE.B D0,$300001.l (kick watchdog)
            0x60f4, // BRA.S $134
        ],
    );
    Cartridge {
        p: p.into_boxed_slice(),
        s: vec![0; 0x2_0000].into_boxed_slice(),
        m1: synthetic_z80().into_boxed_slice(),
        va: vec![0; 0x100].into_boxed_slice(),
        vb: Some(vec![0; 0x100].into_boxed_slice()),
        c: vec![0; 0x100].into_boxed_slice(),
        ..Cartridge::default()
    }
}

fn boot_aes_lspc_trace() -> NeoGeoSession {
    NeoGeoSession::boot(
        Board::Aes,
        synthetic_firmware_exec(Board::Aes),
        Some(lspc_and_trace_cartridge()),
    )
    .unwrap()
}

#[test]
fn neogeo_probe_ext_exposes_passive_lspc_counters_without_side_effects() {
    use crate::debug::neo::NEO_M68K_SPACE;
    use top_host_api::NeoGeoProbeExt;

    let mut inspected = boot_aes_lspc_trace();
    let mut reference = boot_aes_lspc_trace();

    // At power-on: animation=0, divider=0, speed=0.
    let initial = inspected
        .probe()
        .unwrap()
        .neogeo_ext()
        .expect("NeoGeoSession implements NeoGeoProbeExt")
        .neogeo_lspc_counters()
        .expect("LSPC counters available before claim");
    assert_eq!(
        (
            initial.animation,
            initial.animation_divider,
            initial.animation_speed,
        ),
        (0, 0, 0)
    );

    // With animation_speed=2, field 1 increments 0->1 and reloads divider=2;
    // fields 2 and 3 decrement divider 2->1->0; field 4 increments 1->2 and reloads 2.
    let expected = [(1, 2, 2), (1, 1, 2), (1, 0, 2), (2, 2, 2)];
    for want in expected {
        assert_eq!(run_one_field(&mut inspected).0, RunOutcome::FrameDone);
        assert_eq!(run_one_field(&mut reference).0, RunOutcome::FrameDone);

        let before = inspected.state_hash().unwrap();
        let probe = inspected.probe().unwrap();
        let ext = probe.neogeo_ext().unwrap();
        let first = ext.neogeo_lspc_counters().unwrap();
        let second = ext.neogeo_lspc_counters().unwrap();
        let view = probe.lspc().unwrap();
        assert_eq!(first, second, "repeated reads are identical");
        assert_eq!(
            (
                first.animation,
                first.animation_divider,
                first.animation_speed
            ),
            want
        );
        assert!(!first.substitution_disabled);
        assert_eq!(first.mode_read & 7, u16::from(first.animation));
        assert_eq!(
            (
                first.animation,
                first.animation_divider,
                first.animation_speed
            ),
            (view.animation, view.animation_divider, view.animation_speed)
        );
        // MMIO refusal at $3C0006 stays intact.
        let mut mmio = [0u8; 2];
        assert_eq!(
            probe.peek(NEO_M68K_SPACE, 0x3c_0006, &mut mmio),
            Err(DebugError::Unavailable)
        );

        assert_eq!(inspected.state_hash().unwrap(), before);
        assert_eq!(inspected.digests(), reference.digests());
        assert_eq!(
            inspected.state_hash().unwrap(),
            reference.state_hash().unwrap()
        );
    }

    // Integrity claim closes the session gate on NeoGeoProbeExt too.
    let mut claimed = boot_aes_lspc_trace();
    claimed
        .enter_integrity_claim(IntegrityClaim::Hardcore)
        .unwrap();
    assert!(Probe::neogeo_ext(&claimed).is_none());
    assert!(NeoGeoProbeExt::neogeo_lspc_counters(&claimed).is_none());
    assert_eq!(
        NeoGeoProbeExt::neogeo_system_view(&claimed),
        Err(DebugError::Refused)
    );
}

#[test]
fn banked_cdl_branch_has_a_physical_position_and_no_guessed_target() {
    use top_host_api::CdlConfig;

    let mut cart = synthetic_cartridge();
    let mut p = cart.p.into_vec();
    p.resize(0x20_0000, 0);
    // Bank zero places the second MiB of P at $200000.
    words(&mut p, 0x120, &[0x4ef9, 0x0020, 0x0100]); // JMP $200100
    words(&mut p, 0x10_0100, &[0x7000, 0x60fc]); // MOVEQ #0,D0 / BRA.S $200100
    cart.p = p.into_boxed_slice();
    let mut session =
        NeoGeoSession::boot(Board::Aes, synthetic_firmware_exec(Board::Aes), Some(cart)).unwrap();
    session.set_cdl_logging(Some(CdlConfig::default())).unwrap();
    assert_eq!(run_one_field(&mut session).0, RunOutcome::FrameDone);
    let cut = session.cut();
    let listing = session.cdl_export_source().unwrap();
    assert_eq!(session.cut(), cut);
    assert!(listing.contains("physical byte offsets"));
    assert!(listing.contains("JMP $00200100.L"));
    assert!(listing.contains("MOVEQ #0,D0"));
    let branch = listing
        .lines()
        .find(|line| line.trim_start().starts_with("$100102  60FC"))
        .expect("the instruction spans the code and operand flag runs");
    assert!(branch.contains("BRA") && branch.ends_with("<PC-relative unresolved>"));
    assert!(!branch.contains("$100100"));
    assert_eq!(branch.matches('$').count(), 1);
}

#[test]
fn cartridge_writers_follow_the_board_clock_across_stops_and_resume() {
    use crate::debug::neo::{NEO_M68K, NEO_M68K_SPACE};
    use top_host_api::{
        AccessKind, AccessPhase, AccessSpace, LastWriter, Rule, RuleAction, RuleSelector,
    };

    for board in [Board::Aes, Board::Mvs] {
        let boot = || {
            NeoGeoSession::boot(
                board,
                synthetic_firmware_exec(board),
                Some(synthetic_cartridge()),
            )
            .unwrap()
        };
        let mut session = boot();
        let start = session.cut();
        session.set_last_writer_tracking(true).unwrap();
        let id = session
            .set_rule(Rule {
                source: NEO_M68K,
                selector: RuleSelector::Access {
                    space: AccessSpace::Architectural(NEO_M68K_SPACE),
                    addresses: 0x10_0000..=0x10_0001,
                    kind: AccessKind::Write,
                    lanes: 3,
                    phase: AccessPhase::Post,
                    value: None,
                    status: None,
                    action: RuleAction::Stop,
                },
            })
            .unwrap();
        for value in 1..=2 {
            let RunOutcome::Stopped(reason) = run_one_field(&mut session).0 else {
                panic!("expected a work RAM write");
            };
            let cut = session.cut();
            assert_eq!(reason.cut, cut);
            assert_eq!(reason.stops.len(), 1);
            let (space, offset) = session
                .last_writer_storage(NEO_M68K_SPACE, 0x10_0001)
                .unwrap();
            let LastWriter::Covered {
                from,
                through,
                write,
            } = session.last_writer(space, offset).unwrap()
            else {
                panic!("the stopped write must be retained");
            };
            assert_eq!((from, through), (start, cut));
            assert_eq!(write.at, reason.stops[0].at);
            assert_eq!(write.at.domain, cut.domain);
            assert_eq!(write.at.edge + 1, cut.edge);
            assert_eq!(write.value, value);
            assert_eq!(session.cut(), cut);
        }
        session.clear_rule(id).unwrap();
        session.set_last_writer_tracking(false).unwrap();
        let mut plain = boot();
        assert_eq!(run_one_field(&mut session).0, RunOutcome::FrameDone);
        assert_eq!(run_one_field(&mut plain).0, RunOutcome::FrameDone);
        assert_eq!(session.cut(), plain.cut());
        assert_eq!(session.digests(), plain.digests());
        assert_eq!(session.state_hash().unwrap(), plain.state_hash().unwrap());
    }
}

#[test]
fn writer_ring_discards_staged_writes_at_and_beyond_the_cut() {
    use top_core::{CycleKind, Observer, ProbeEvent, Size};

    let mut session = boot_aes();
    let cut = session.cut();
    let debug = &mut session.debug;
    debug.set_writer_tracking(true);
    debug.observe_from(&session.system, cut);
    for at in [cut.edge, cut.edge + 1] {
        let _ = debug.exec.obs.probe(
            &ProbeEvent::After {
                master: 0,
                addr: 0x10_0000,
                size: Size::Word,
                pc: None,
                kind: CycleKind::Write,
                data: 1,
                at,
            },
            false,
        );
    }
    debug.finish_run(&session.system, cut, true);
    assert_eq!(debug.writer_runs_at(AddressSpace(2), 0), 0);
}

#[test]
fn m68k_trace_captures_ordered_pc_clock_and_registers() {
    use crate::debug::neo::NEO_M68K;
    use top_host_api::{StepUnit, TraceConfig, TraceCpuMask, TraceRegisters};

    let mut traced = boot_aes_lspc_trace();
    traced
        .probe()
        .unwrap()
        .set_trace_logging(Some(TraceConfig {
            capacity: 32,
            cpus: TraceCpuMask::M68K,
            capture_registers: true,
        }))
        .unwrap();
    for _ in 0..13 {
        traced
            .probe()
            .unwrap()
            .step(StepUnit::Instruction { master: NEO_M68K })
            .unwrap();
        assert!(matches!(
            run_one_field(&mut traced).0,
            RunOutcome::Stopped(_)
        ));
    }
    let log = traced.probe().unwrap().trace_log().unwrap();
    // Each `StepUnit::Instruction` on the 68000 commits at `T + 1`, so the next
    // instruction has already opened at `T` (13 retired + 1 opened = 14 entries,
    // with zero duplicates across consecutive steps).
    let pcs: Vec<u32> = log.entries.iter().map(|e| e.pc).collect();
    assert_eq!(
        pcs,
        [
            0xc0_0100, 0xc0_0106, 0xc0_010e, 0x120, 0x124, 0x12c, 0x12e, 0x134, 0x136, 0x138,
            0x13e, 0x134, 0x136, 0x138,
        ]
    );
    assert!(
        log.entries
            .windows(2)
            .all(|pair| pair[0].seq < pair[1].seq && pair[0].cut.edge < pair[1].cut.edge)
    );
    let regs_at = |idx: usize| match log.entries[idx].registers {
        Some(TraceRegisters::M68k { d, a, sr }) => (d, a, sr),
        other => panic!("expected M68k registers at index {idx}, got {other:?}"),
    };
    let (d7, a7, sr7) = regs_at(7);
    assert_eq!(
        (d7[0], a7[0], a7[7], sr7 & 0x2700),
        (0, 0x10_0000, 0x10_f300, 0x2700)
    );
    assert_eq!(regs_at(8).0[0], 1);
    assert_eq!(regs_at(12).0[0], 2);
    assert_eq!(regs_at(13).0[0], 2);
}

#[test]
fn m68k_trace_breakpoint_stop_and_resume_keeps_registers_without_duplicates() {
    use crate::debug::neo::NEO_M68K;
    use top_host_api::{Rule, RuleSelector, TraceConfig, TraceCpuMask, TraceRegisters};

    let mut session = boot_aes_lspc_trace();
    let probe = session.probe().unwrap();
    probe
        .set_trace_logging(Some(TraceConfig {
            capacity: 32,
            cpus: TraceCpuMask::M68K,
            capture_registers: true,
        }))
        .unwrap();
    let bp = probe
        .set_rule(Rule {
            source: NEO_M68K,
            selector: RuleSelector::Instruction { pc: 0x134 },
        })
        .unwrap();

    // First stop at $134: because `ProbeRules::ORDINARY` cuts at `T + 1` after the
    // previous instruction's commit at `T`, $134 has already opened with its starting
    // registers (D0 = 0) and is recorded once.
    assert!(matches!(
        run_one_field(&mut session).0,
        RunOutcome::Stopped(_)
    ));
    let before = session.probe().unwrap().trace_log().unwrap();
    assert_eq!(
        before.entries.iter().map(|e| e.pc).collect::<Vec<_>>(),
        [
            0xc0_0100, 0xc0_0106, 0xc0_010e, 0x120, 0x124, 0x12c, 0x12e, 0x134,
        ]
    );
    assert!(
        before
            .entries
            .iter()
            .all(|e| matches!(e.registers, Some(TraceRegisters::M68k { .. })))
    );

    // Resume to the next hit of $134: $134 is NOT duplicated on resume, and the second
    // hit opens with D0 = 1 and full M68k registers on every entry.
    assert!(matches!(
        run_one_field(&mut session).0,
        RunOutcome::Stopped(_)
    ));
    session.probe().unwrap().clear_rule(bp).unwrap();
    let after = session.probe().unwrap().trace_log().unwrap();
    assert_eq!(
        after.entries.iter().map(|e| e.pc).collect::<Vec<_>>(),
        [
            0xc0_0100, 0xc0_0106, 0xc0_010e, 0x120, 0x124, 0x12c, 0x12e, 0x134, 0x136, 0x138,
            0x13e, 0x134,
        ]
    );
    assert!(
        after
            .entries
            .iter()
            .all(|e| matches!(e.registers, Some(TraceRegisters::M68k { .. })))
    );
    let Some(TraceRegisters::M68k { d: d_first_134, .. }) = after.entries[7].registers else {
        panic!("expected M68k registers at first $134");
    };
    let Some(TraceRegisters::M68k { d: d_at_136, .. }) = after.entries[8].registers else {
        panic!("expected M68k registers at $136");
    };
    let Some(TraceRegisters::M68k {
        d: d_second_134, ..
    }) = after.entries[11].registers
    else {
        panic!("expected M68k registers at second $134");
    };
    assert_eq!((d_first_134[0], d_at_136[0], d_second_134[0]), (0, 1, 1));
}

fn mapping(slot: u64) -> top_host_api::evidence::InstructionMapping {
    use top_host_api::evidence::{
        ContinuitySegment, EvidencePlane, EvidenceView, InstructionMapping, OccurrenceId,
        PhysicalSpan, ProducerDescriptor, ProducerId, ProducerKind, StoreDescriptor, StoreId,
    };

    let producer = ProducerId(1);
    let store = StoreId(1);
    let producers = [ProducerDescriptor {
        id: producer,
        name: "test",
        source: None,
        kind: ProducerKind::Cpu { isa: "test16" },
        space: AddressSpace(1),
        unit: NonZeroU8::MIN,
    }];
    let stores = [StoreDescriptor {
        id: store,
        name: "code",
        byte_len: 0x4000,
    }];
    let planes = [EvidencePlane { producer, store }];
    let dictionary = EvidenceView::new(&producers, &stores, &planes, &[], 0).unwrap();
    InstructionMapping {
        scope: dictionary
            .location_scope(
                producer,
                0,
                PhysicalSpan {
                    store,
                    start: 0,
                    end: 0x4000,
                },
                OccurrenceId {
                    segment: ContinuitySegment(1),
                    ordinal: 1,
                },
            )
            .unwrap(),
        bank: Some(5),
        slot: Some(slot),
    }
}

#[test]
fn retained_mapping_trace_and_profile_withdraw_together_and_reset_on_load() {
    use crate::debug::{
        neo::NeoCpu,
        neo_analysis::{Analysis, Stage as Journal},
    };
    use top_core::observe::{StackBoundary, StackFlow, StackLevel};
    use top_host_api::TraceConfig;

    let session = boot_aes();
    let board = &session.system;
    let mut analysis = Analysis::default();
    analysis.set_trace(Some(TraceConfig::default())).unwrap();
    analysis.set_profiler::<System<NeoGeo>>(true);
    let mut journal = Journal::default();
    analysis.begin(&mut journal, board, Time::ng_aes(0), false);
    let entry = journal.mark();
    journal.insn(NeoCpu::M68k, 0x120, 1, Some(mapping(9)));
    journal.rewind(&entry);
    journal.insn(NeoCpu::M68k, 0x120, 1, Some(mapping(2)));
    journal.boundary(
        0,
        StackBoundary {
            at: 4,
            pc: 0x122,
            level: StackLevel {
                sp: 4,
                supervisor: false,
            },
            flow: StackFlow::Ordinary,
            interrupt_frame: None,
        },
        None,
    );
    let cut = journal.mark();
    journal.insn_end(NeoCpu::M68k);
    journal.insn(NeoCpu::M68k, 0x122, 4, Some(mapping(3)));
    journal.rewind(&cut);
    analysis.finish(&mut journal, board, Time::ng_aes(4), true, &[]);
    let trace = analysis.trace_view();
    let profile = analysis.profiler_view().unwrap();
    assert_eq!(trace.contexts.rows(), &[mapping(2)]);
    assert_eq!(trace.entries.len(), 1);
    assert_eq!(trace.entries[0].len, 0);
    assert_eq!(trace.contexts, profile.m68k.contexts);
    assert_eq!(
        profile.m68k.pcs[0].address.context,
        trace.entries[0].context
    );
    assert_eq!(profile.m68k.total.ticks, 3);

    analysis.begin(&mut journal, board, Time::ng_aes(4), false);
    journal.insn(NeoCpu::M68k, 0x122, 4, Some(mapping(4)));
    analysis.finish(&mut journal, board, Time::ng_aes(4), false, &[]);
    assert_eq!(analysis.trace_view(), trace);
    assert_eq!(analysis.profiler_view().unwrap(), profile);
    analysis.discontinuity();
    assert!(analysis.trace_view().contexts.rows().is_empty());
    assert!(
        analysis
            .profiler_view()
            .unwrap()
            .m68k
            .contexts
            .rows()
            .is_empty()
    );
    assert_eq!(trace.contexts.rows(), &[mapping(2)]);
}

#[test]
fn m68k_trace_wraps_ring_buffer_and_matches_untraced_run() {
    use top_host_api::{TraceConfig, TraceCpuMask, TraceRegisters};

    let mut traced = boot_aes_lspc_trace();
    let mut plain = boot_aes_lspc_trace();

    traced
        .probe()
        .unwrap()
        .set_trace_logging(Some(TraceConfig {
            capacity: 8,
            cpus: TraceCpuMask::M68K,
            capture_registers: false,
        }))
        .unwrap();
    assert_eq!(run_one_field(&mut traced).0, RunOutcome::FrameDone);
    assert_eq!(run_one_field(&mut plain).0, RunOutcome::FrameDone);

    let wrapped = traced.probe().unwrap().trace_log().unwrap();
    assert_eq!(wrapped.entries.len(), 8);
    assert!(wrapped.total_recorded > 8);
    assert_eq!(wrapped.dropped, wrapped.total_recorded - 8);
    assert!(wrapped.entries.iter().all(|e| e.registers.is_none()));
    assert!(
        wrapped
            .entries
            .windows(2)
            .all(|pair| pair[0].seq + 1 == pair[1].seq && pair[0].cut.edge < pair[1].cut.edge)
    );

    // Also verify parity with registers enabled over a second field, then disable trace.
    traced
        .probe()
        .unwrap()
        .set_trace_logging(Some(TraceConfig {
            capacity: 16,
            cpus: TraceCpuMask::M68K,
            capture_registers: true,
        }))
        .unwrap();
    assert_eq!(run_one_field(&mut traced).0, RunOutcome::FrameDone);
    assert_eq!(run_one_field(&mut plain).0, RunOutcome::FrameDone);
    let regs_log = traced.probe().unwrap().trace_log().unwrap();
    assert_eq!(regs_log.entries.len(), 16);
    assert!(
        regs_log
            .entries
            .iter()
            .all(|e| matches!(e.registers, Some(TraceRegisters::M68k { .. })))
    );

    traced.probe().unwrap().set_trace_logging(None).unwrap();
    assert!(!traced.probe().unwrap().armed());
    assert_eq!(traced.digests(), plain.digests());
    assert_eq!(traced.state_hash().unwrap(), plain.state_hash().unwrap());
}

#[test]
fn ym2610_vgm_withdrawn_pass_contributes_neither_selection_nor_writes() {
    use top_core::{NeoBusEvent, Observer, Rewind};

    let mut session = boot_aes();
    let start = session.cut();
    session.set_ym2610_vgm_capture(true).unwrap();
    let debug = &mut session.debug;
    debug.observe_from(&session.system, start);
    let obs = &mut debug.exec.obs;
    let write = |port, value, delta: u64| NeoBusEvent::YmWrite {
        port,
        value,
        at: start.edge + delta,
    };
    // ADR-0013 withdraws the first pass, then retains just the replay prefix.
    obs.neo_bus(write(0, 8, 1));
    let mark = obs.mark();
    obs.neo_bus(write(2, 1, 2));
    obs.neo_bus(write(3, 42, 3));
    obs.rewind(&mark);
    obs.neo_bus(write(1, 11, 3));
    obs.neo_bus(write(1, 12, 4));
    debug.finish_run(&session.system, Time::ng_aes(start.edge + 4), true);

    let page = session.ym2610_vgm_page(0, 10).unwrap();
    assert_eq!(page.status.write_count, 1);
    assert_eq!(page.writes.len(), 1);
    let w = page.writes[0];
    assert_eq!((w.tick, w.bank, w.reg, w.value), (3, 0, 8, 11));
}

fn cycle_guest() -> NeoGeoSession {
    let mut cart = synthetic_cartridge();
    let mut p = cart.p.into_vec();
    p.resize(0x30_0000, 0);
    p[0x10_0000..0x10_0002].copy_from_slice(&[0x10, 0x11]);
    p[0x20_0000..0x20_0002].copy_from_slice(&[0x20, 0x21]);
    words(
        &mut p,
        0x120,
        &[
            0x3039, 0x0020, 0x0000, // MOVE.W $200000,D0
            0x33fc, 1, 0x002f, 0xfff0, // select bank 1
            0x3239, 0x0020, 0x0000, // MOVE.W $200000,D1
            0x60fe,
        ],
    );
    cart.p = p.into();
    cart.m1[..14].copy_from_slice(&[
        0x3a, 0x00, 0xf0, // LD A,($F000)
        0x01, 0x08, 0x03, 0xed, 0x78, // LD BC,$0308 / IN A,(C)
        0xd3, 0x08, // OUT ($08),A
        0x3a, 0x00, 0xf0, 0x76, // LD A,($F000) / HALT
    ]);
    cart.m1[0xf000] = 0x63;
    cart.m1[0x1800] = 0x74;
    NeoGeoSession::boot(Board::Aes, synthetic_firmware_exec(Board::Aes), Some(cart)).unwrap()
}

#[test]
fn retained_cycles_follow_both_bank_switches_across_replay_and_overflow() {
    use crate::debug::neo::NEO_M68K;
    use top_core::neogeo::NeoGeoDebugMemory as Store;
    use top_host_api::{
        NeoGeoProbeExt, StepUnit,
        evidence::{EvidenceBacking, EvidencePlane, ProducerId},
    };
    let mut plain = cycle_guest();
    let mut direct = cycle_guest();
    let mut split = cycle_guest();
    for session in [&mut direct, &mut split] {
        session.set_neogeo_cycle_capture(true).unwrap();
    }
    for _ in 0..6 {
        split
            .step(StepUnit::Instruction { master: NEO_M68K })
            .unwrap();
        assert!(matches!(
            run_one_field(&mut split).0,
            RunOutcome::Stopped(_)
        ));
        let view = split.physical_evidence().unwrap().read().unwrap();
        assert!(
            view.records()
                .iter()
                .all(|r| r.part.event.at.edge < split.cut().edge)
        );
    }
    for session in [&mut plain, &mut direct, &mut split] {
        assert_eq!(run_one_field(session).0, RunOutcome::FrameDone);
    }
    for session in [&mut direct, &mut split] {
        assert_eq!(session.state_hash().unwrap(), plain.state_hash().unwrap());
        assert_eq!(session.digests(), plain.digests());
    }
    let a = direct.physical_evidence().unwrap().read().unwrap();
    let b = split.physical_evidence().unwrap().read().unwrap();
    assert_eq!(a.records(), b.records());
    assert_eq!(a.dropped, b.dropped);
    assert!(a.dropped > 0);
    let samples = |master, memory: Store, address| {
        let plane = EvidencePlane {
            producer: ProducerId(master),
            store: memory.cycle_store(0).unwrap(),
        };
        a.select(plane)
            .unwrap()
            .filter(|r| r.logical == address)
            .map(|r| {
                let EvidenceBacking::Physical(span) = r.backing else {
                    unreachable!()
                };
                (span.start, r.data)
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(
        samples(0, Store::Program, 0x20_0000),
        [(0x10_0000, 0x1110), (0x20_0000, 0x2120)]
    );
    assert_eq!(
        samples(1, Store::M1, 0xf000),
        [(0xf000, 0x63), (0x1800, 0x74)]
    );
    assert_eq!(direct.neogeo_cycle_seed().unwrap().banks.p_bank, 0);
    assert_eq!(direct.neogeo_system_view().unwrap().banks.p_bank, 1);
}

#[test]
fn cycle_capture_seeds_mid_run_restarts_on_load_and_respects_the_gate() {
    use top_host_api::NeoGeoProbeExt;
    let mut session = cycle_guest();
    assert!(matches!(
        session.physical_evidence().unwrap().read(),
        Err(DebugError::Unavailable)
    ));
    let mut initial = BytesSink(Vec::new());
    session
        .save_state(StateContext::File, &mut initial)
        .unwrap();
    assert_eq!(run_one_field(&mut session).0, RunOutcome::FrameDone);
    let before = session.state_hash().unwrap();
    session.set_neogeo_cycle_capture(true).unwrap();
    let seed = session.neogeo_cycle_seed().unwrap();
    assert_eq!(seed.cut, session.cut());
    assert_eq!(seed.banks.p_bank_base, 0x20_0000);
    assert_eq!(seed.banks.z80_banks[0], 3);
    assert!(seed.banks.z80_source_cartridge);
    assert_eq!(seed, session.neogeo_cycle_seed().unwrap());
    assert_eq!(before, session.state_hash().unwrap());
    assert_eq!(run_one_field(&mut session).0, RunOutcome::FrameDone);
    assert!(
        !session
            .physical_evidence()
            .unwrap()
            .read()
            .unwrap()
            .records()
            .is_empty()
    );
    session
        .load_state(StateContext::File, StateSource::Bytes(&initial.0))
        .unwrap();
    assert!(
        session
            .physical_evidence()
            .unwrap()
            .read()
            .unwrap()
            .records()
            .is_empty()
    );
    let restored = session.neogeo_cycle_seed().unwrap();
    assert_eq!(restored.cut, session.cut());
    assert_eq!(restored.banks.p_bank_base, 0x10_0000);
    assert_eq!(restored.banks.z80_banks[0], 30);
    session.set_neogeo_cycle_capture(false).unwrap();
    assert_eq!(session.neogeo_cycle_seed(), Err(DebugError::Unavailable));
    let mut claimed = boot_aes();
    claimed
        .enter_integrity_claim(IntegrityClaim::Hardcore)
        .unwrap();
    assert_eq!(
        claimed.set_neogeo_cycle_capture(true),
        Err(DebugError::Refused)
    );
    assert!(matches!(
        claimed.physical_evidence().unwrap().read(),
        Err(DebugError::Refused)
    ));
}

#[test]
fn only_a_successful_card_replacement_restarts_cycle_history() {
    use top_host_api::NeoGeoProbeExt;
    let mut session = boot_mvs_with_saves(ClockChoice::Fixed(BASE_CAL));
    session.set_neogeo_cycle_capture(true).unwrap();
    let initial = session.neogeo_cycle_seed().unwrap();
    assert_eq!(run_one_field(&mut session).0, RunOutcome::FrameDone);
    let cut = session.cut();
    let replacement = CardId([0xbb; 16]);
    assert!(
        session
            .insert_card_at(cut, replacement, Some(&[]), 0, false)
            .unwrap()
            .is_err()
    );
    assert_eq!(session.neogeo_cycle_seed().unwrap(), initial);
    let view = session.physical_evidence().unwrap().read().unwrap();
    assert!(!view.records().is_empty());
    session
        .insert_card_at(cut, replacement, None, 0, false)
        .unwrap()
        .unwrap();
    assert_eq!(session.neogeo_cycle_seed().unwrap().cut, cut);
    let view = session.physical_evidence().unwrap().read().unwrap();
    assert!(view.records().is_empty());
    assert_eq!(view.dropped, 0);
}

#[test]
fn out_of_band_edits_restart_cycle_history_at_the_current_cut() {
    use top_host_api::NeoGeoProbeExt;
    let mut session = boot_aes();
    session.set_neogeo_cycle_capture(true).unwrap();
    for edit in 0..3 {
        assert_eq!(run_one_field(&mut session).0, RunOutcome::FrameDone);
        let cut = session.cut();
        assert_ne!(session.neogeo_cycle_seed().unwrap().cut, cut);
        match edit {
            0 => session.neogeo_write_debug_dips([0x12, 0x34]).unwrap(),
            1 => session.ym2610_send_sound_command(0x56).unwrap(),
            _ => session.import_libretro_card(&[0x78; MEMCARD_BYTES]),
        }
        assert_eq!(session.neogeo_cycle_seed().unwrap().cut, cut);
        let view = session.physical_evidence().unwrap().read().unwrap();
        assert!(view.records().is_empty());
        assert_eq!(view.dropped, 0);
    }
}

fn telemetry_session_z80() -> Vec<u8> {
    let mut m = vec![0; 0x1_0000];
    // LD A,0; OUT (08),A (enable NMI); HALT; JR -3
    m[..7].copy_from_slice(&[0x3e, 0x00, 0xd3, 0x08, 0x76, 0x18, 0xfd]);
    // NMI: IN A,(00); OUT (0C),A; OUT (04),A; OUT (05),A; OUT (18),A; RETN
    m[0x66..0x72].copy_from_slice(&[
        0xdb, 0x00, 0xd3, 0x0c, 0xd3, 0x04, 0xd3, 0x05, 0xd3, 0x18, 0xed, 0x45,
    ]);
    m
}

fn telemetry_session_cartridge() -> Cartridge {
    let mut p = vec![0; 0x10_0000];
    p[0x100..0x107].copy_from_slice(b"NEO-GEO");
    for vector in [0x64, 0x68, 0x6c] {
        p[vector..vector + 4].copy_from_slice(&0x0000_0200u32.to_be_bytes());
    }
    words(
        &mut p,
        0x120,
        &[
            0x46fc, 0x2000, // MOVE #$2000,SR (allows cold-boot IRQ3)
            0x33fc, 0x1234, 0x003c, 0x0000, // MOVE.W #$1234,$3C0000.l (VRAMADDR)
            0x33fc, 0x5678, 0x003c, 0x0002, // MOVE.W #$5678,$3C0002.l (VRAMRW)
            0x33fc, 0x1234, 0x0040, 0x0000, // MOVE.W #$1234,$400000.l (palette word)
            0x13fc, 0x00ab, 0x0040, 0x0002, // MOVE.B #$AB,$400002.l (palette high lane)
            0x13fc, 0x00cd, 0x0040, 0x0003, // MOVE.B #$CD,$400003.l (palette low lane)
            0x13fc, 0x005a, 0x0032, 0x0000, // MOVE.B #$5A,$320000.l (sound command)
            0x13fc, 0x0001, 0x0030, 0x0001, // MOVE.B #1,$300001.l (byte watchdog kick)
            0x33fc, 0x0000, 0x0030, 0x0000, // MOVE.W #0,$300000.l (word watchdog kick)
            0x33fc, 0x0030, 0x003c, 0x0006, // MOVE.W #$0030,$3C0006.l (IRQ2 enable + reload)
            0x33fc, 0x0000, 0x003c, 0x0008, // MOVE.W #0,$3C0008.l (timer high)
            0x33fc, 0x0200, 0x003c, 0x000a, // MOVE.W #$0200,$3C000A.l (timer low: 512 dots)
            0x1239, 0x0032, 0x0000, // MOVE.B $320000.l,D1 (reply byte read)
            0x3439, 0x0032, 0x0000, // MOVE.W $320000.l,D2 (reply word read)
            0x60f2, // BRA.S $017C
        ],
    );
    words(
        &mut p,
        0x200,
        &[
            0x5279, 0x0010, 0x0002, // ADDQ.W #1,$100002.l
            0x33fc, 0x0007, 0x003c, 0x000c, // MOVE.W #7,$3C000C.l (ack all IRQs)
            0x4e73, // RTE
        ],
    );
    Cartridge {
        p: p.into_boxed_slice(),
        m1: telemetry_session_z80().into_boxed_slice(),
        ..Cartridge::default()
    }
}

fn assert_session_telemetry_views(
    board: Board,
    bus: &top_host_api::NeoBusView,
    events: &top_host_api::NeoEventsView,
) {
    use top_host_api::{
        MAX_NEO_BUS_RECORDS, MAX_NEO_EVENTS, NeoEventKind, NeoMailboxKind, NeoResetCause,
    };

    assert!(bus.enabled && events.enabled);
    assert_eq!(bus.gaps, 0);
    assert_eq!(events.gaps, 0);
    assert!(bus.mailbox.len() <= MAX_NEO_BUS_RECORDS);
    assert!(events.events.len() <= MAX_NEO_EVENTS);
    assert!(
        events
            .events
            .windows(2)
            .all(|w| w[0].at.domain == board.domain() && w[0].at.edge <= w[1].at.edge)
    );
    assert!(bus.totals.irqs_asserted >= 3);
    assert!(bus.totals.irqs_accepted >= 3);
    assert!(bus.totals.commands_posted >= 1);
    assert!(bus.totals.commands_read >= 1);
    assert!(bus.totals.nmis_raised >= 1);
    assert!(bus.totals.replies_posted >= 1);
    assert!(bus.totals.replies_read >= 1);
    assert!(bus.totals.watchdog_kicks >= 2);
    assert_eq!(bus.totals.host_resets, 1);
    assert!(
        bus.mailbox
            .iter()
            .any(|m| matches!(m.kind, NeoMailboxKind::NmiGate { enabled: true }))
    );
    assert!(
        bus.mailbox
            .iter()
            .any(|m| matches!(m.kind, NeoMailboxKind::NmiGate { enabled: false }))
    );
    assert!(events.events.iter().any(|e| matches!(
        e.kind,
        NeoEventKind::LspcWrite {
            port: 0,
            value: 0x1234
        }
    )));
    assert!(events.events.iter().any(|e| matches!(
        e.kind,
        NeoEventKind::PaletteWrite {
            offset: 0,
            value: 0x1234,
            lanes: 0b11
        }
    )));
    assert!(events.events.iter().any(|e| matches!(
        e.kind,
        NeoEventKind::YmWrite {
            port: 0,
            value: 0x5a
        }
    )));
    assert!(
        events
            .events
            .iter()
            .any(|e| matches!(e.kind, NeoEventKind::Irq { level: 3, .. }))
    );
    assert!(events.events.iter().any(|e| matches!(
        e.kind,
        NeoEventKind::IrqAccepted {
            level: 3,
            vector: Some(27)
        }
    )));
    assert!(events.events.iter().any(|e| matches!(
        e.kind,
        NeoEventKind::Reset {
            cause: NeoResetCause::Host
        }
    )));
}

#[test]
fn cartridge_session_events_and_bus_views_cover_all_classes_without_changing_hash() {
    let z80 = telemetry_session_z80();
    let cart = telemetry_session_cartridge();
    for board in [Board::Aes, Board::Mvs] {
        let make = || {
            NeoGeoSession::boot(
                board,
                synthetic_firmware_with_sound(board, z80.clone()),
                Some(cart.clone()),
            )
            .unwrap()
        };

        let mut plain = make();
        let mut observed = make();
        observed.set_neo_bus(true).unwrap();
        observed.set_neo_events(true).unwrap();

        let reset_at = plain.cut();
        assert_eq!(run_one_field(&mut plain).0, RunOutcome::FrameDone);
        assert_eq!(run_one_field(&mut observed).0, RunOutcome::FrameDone);
        assert_ne!(reset_at, plain.cut());

        let host_reset_at = plain.cut();
        plain.submit_input(host_reset_at, Input::Reset).unwrap();
        observed.submit_input(host_reset_at, Input::Reset).unwrap();
        assert_eq!(run_one_field(&mut plain).0, RunOutcome::FrameDone);
        assert_eq!(run_one_field(&mut observed).0, RunOutcome::FrameDone);
        assert_eq!(observed.state_hash().unwrap(), plain.state_hash().unwrap());

        let bus = observed.neo_bus_view().unwrap();
        let events = observed.neo_events_view().unwrap();
        assert_session_telemetry_views(board, &bus, &events);
    }
}

#[test]
fn cartridge_session_watchdog_ring_evicts_past_bound() {
    use top_host_api::MAX_NEO_BUS_RECORDS;

    let mut p = vec![0; 0x10_0000];
    p[0x100..0x107].copy_from_slice(b"NEO-GEO");
    words(
        &mut p,
        0x120,
        &[
            0x46fc, 0x2700, // MOVE #$2700,SR
            0x13fc, 0x0000, 0x0030, 0x0001, // MOVE.B #0,$300001.l (kick watchdog)
            0x60f6, // BRA.S $0124
        ],
    );
    let cart = Cartridge {
        p: p.into_boxed_slice(),
        m1: synthetic_z80().into_boxed_slice(),
        ..Cartridge::default()
    };
    let mut session =
        NeoGeoSession::boot(Board::Aes, synthetic_firmware_exec(Board::Aes), Some(cart)).unwrap();
    session.set_neo_bus(true).unwrap();
    assert_eq!(run_one_field(&mut session).0, RunOutcome::FrameDone);
    let bus = session.neo_bus_view().unwrap();
    assert_eq!(bus.watchdog.len(), MAX_NEO_BUS_RECORDS);
    assert!(bus.dropped_watchdog > 0);
    assert_eq!(
        bus.totals.watchdog_kicks,
        u64::try_from(MAX_NEO_BUS_RECORDS).unwrap() + bus.dropped_watchdog
    );
}

fn physical_flags<const N: usize>(
    session: &NeoGeoSession,
    cpu: u16,
    memory: top_core::neogeo::NeoGeoDebugMemory,
    start: u64,
) -> [top_host_api::CdlFlags; N] {
    use top_host_api::{CdlFlags, NeoGeoProbeExt, evidence::ProducerId};
    let mut flags = [CdlFlags::NONE; N];
    session
        .neogeo_cdl_read(
            memory.cycle_store(0).unwrap(),
            Some(ProducerId(cpu)),
            start,
            &mut flags,
        )
        .unwrap();
    flags
}

#[test]
fn cartridge_cdl_replays_consumption_and_bank_changes_once() {
    use top_core::neogeo::NeoGeoDebugMemory as Mem;
    use top_host_api::{CdlConfig, CdlFlags as F, StepUnit, evidence::EvidenceKind};

    let mut plain = cycle_guest();
    let mut direct = cycle_guest();
    let mut split = cycle_guest();
    for session in [&mut direct, &mut split] {
        session.set_cdl_logging(Some(CdlConfig::default())).unwrap();
    }
    for _ in 0..8 {
        split
            .step(StepUnit::Instruction {
                master: crate::NEO_M68K,
            })
            .unwrap();
        assert!(matches!(
            run_one_field(&mut split).0,
            RunOutcome::Stopped(_)
        ));
        let view = split.physical_evidence().unwrap().read().unwrap();
        assert!(
            view.records()
                .iter()
                .all(|row| row.part.event.at.edge < split.cut().edge)
        );
    }
    for session in [&mut plain, &mut direct, &mut split] {
        assert_eq!(run_one_field(session).0, RunOutcome::FrameDone);
    }
    for session in [&mut direct, &mut split] {
        assert_eq!(session.state_hash().unwrap(), plain.state_hash().unwrap());
        assert_eq!(session.digests(), plain.digests());
        assert_eq!(
            physical_flags(session, 0, Mem::Program, 0x120),
            [
                F::CODE,
                F::OPERAND,
                F::OPERAND,
                F::OPERAND,
                F::OPERAND,
                F::OPERAND
            ]
        );
        for offset in [0x10_0000, 0x20_0000] {
            assert_eq!(
                physical_flags(session, 0, Mem::Program, offset),
                [F::DATA_READ; 2]
            );
        }
        assert_eq!(
            physical_flags(session, 1, Mem::M1, 0),
            [F::CODE, F::OPERAND, F::OPERAND]
        );
        for offset in [0xf000, 0x1800] {
            assert_eq!(physical_flags(session, 1, Mem::M1, offset), [F::DATA_READ]);
        }
    }
    let a = direct.physical_evidence().unwrap().freeze().unwrap();
    let b = split.physical_evidence().unwrap().freeze().unwrap();
    assert_eq!(a.view.records(), b.view.records());
    assert_eq!(a.origins, b.origins);
    assert_eq!(a.view.dropped, b.view.dropped);
    assert!(a.view.dropped > 0);
    for (row, origin) in a.view.records().iter().zip(a.origins) {
        if let EvidenceKind::Instruction { fetch: Some(part) } = row.kind {
            assert_eq!(origin.mapping_revision, Some(part.event.at.edge));
        }
    }
}

#[test]
fn cartridge_cdl_uses_q1_q5_all_sound_windows_and_only_committed_ram() {
    use top_core::neogeo::{CartRamProfile, NeoGeoDebugMemory as Mem, ProtectionKind};
    use top_host_api::{
        CdlConfig, CdlFlags as F,
        evidence::{EvidencePlane, ProducerId},
    };
    let mut cart = synthetic_cartridge();
    cart.cart_ram = CartRamProfile::Ram8K;
    cart.protection = ProtectionKind::Pvc;
    words(
        &mut cart.p,
        0x120,
        &[
            0x3039, 0, 0x007e, // cartridge vectors
            0x13fc, 0, 0x003a, 0x0003, // board vectors
            0x3239, 0, 0x007e, 0x13fc, 0, 0x003a, 0x001b, // Q5 selects M1
            0x33fc, 0x1234, 0x001e, 0x0120, // mirrored work RAM
            0x3039, 0x0010, 0x0120, 0x33fc, 0x5678, 0x0020, 2, // cartridge RAM
            0x3039, 0x0020, 2, 0x33fc, 0x2468, 0x002f, 0xe012, // PVC RAM
            0x3039, 0x002f, 0xe012, 0x33fc, 0x1111, 0x00d0, 2, // locked backup RAM
            0x13fc, 0, 0x003a, 0x001d, 0x33fc, 0x2222, 0x00d0, 4, 0x60fe,
        ],
    );
    // Common NOPs bridge the Q5 switch. Each bank read selects bank 1.
    let mut sound = vec![0; 0x2_0000];
    let mut code = Vec::new();
    for (port, high) in [(8, 0xf0), (9, 0xe0), (10, 0xc0), (11, 0x80)] {
        code.extend_from_slice(&[0x3a, 0x10, high, 0x3e, 1, 0xdb, port, 0x3a, 0x10, high]);
    }
    code.extend_from_slice(&[0xc3, 0, 0x80]); // JP $8000
    sound[0x80..0x80 + code.len()].copy_from_slice(&code);
    sound[0x4000] = 0x76; // HALT
    cart.m1 = sound.clone().into();
    let firmware = synthetic_firmware_with_sound(Board::Mvs, sound);
    let mut session = NeoGeoSession::boot(Board::Mvs, firmware, Some(cart)).unwrap();
    session.set_cdl_logging(Some(CdlConfig::default())).unwrap();
    assert_eq!(run_one_field(&mut session).0, RunOutcome::FrameDone);
    for memory in [Mem::Bios, Mem::Program] {
        assert_eq!(physical_flags(&session, 0, memory, 0x7e), [F::DATA_READ; 2]);
    }
    for (memory, offset) in [(Mem::Work, 0x120), (Mem::CartRam, 2), (Mem::PvcRam, 0x12)] {
        assert_eq!(
            physical_flags(&session, 0, memory, offset),
            [F::DATA_READ | F::DATA_WRITE; 2]
        );
    }
    assert_eq!(
        physical_flags(&session, 0, Mem::Backup, 2),
        [F::NONE, F::NONE, F::DATA_WRITE, F::DATA_WRITE]
    );
    assert_eq!(physical_flags(&session, 1, Mem::BoardSm1, 0), [F::CODE]);
    assert_eq!(physical_flags(&session, 1, Mem::M1, 0), [F::NONE]);
    assert_eq!(physical_flags(&session, 1, Mem::M1, 0x4000), [F::CODE]);
    for offset in [
        0xf010, 0xe010, 0xc010, 0x8010, 0x810, 0x1010, 0x2010, 0x4010,
    ] {
        assert_eq!(physical_flags(&session, 1, Mem::M1, offset), [F::DATA_READ]);
    }
    let view = session.physical_evidence().unwrap().read().unwrap();
    for (producer, memory) in [(2, Mem::AdpcmA), (3, Mem::AdpcmB)] {
        let plane = EvidencePlane {
            producer: ProducerId(producer),
            store: memory.cycle_store(0).unwrap(),
        };
        assert_eq!(view.select(plane).unwrap().count(), 0);
        assert_eq!(physical_flags(&session, producer, memory, 0), [F::NONE]);
    }
}

#[test]
fn cartridge_cdl_frozen_reader_survives_live_ram_edit_until_clear_or_load() {
    use top_core::neogeo::NeoGeoDebugMemory as Mem;
    use top_host_api::{CdlConfig, CdlFlags};

    let mut session = boot_aes();
    let mut initial = BytesSink(Vec::new());
    session
        .save_state(StateContext::File, &mut initial)
        .unwrap();
    session.set_cdl_logging(Some(CdlConfig::default())).unwrap();
    assert_eq!(run_one_field(&mut session).0, RunOutcome::FrameDone);

    let frozen = session.physical_evidence().unwrap().freeze().unwrap();
    let work = frozen
        .images
        .iter()
        .find(|image| Some(image.store) == Mem::Work.cycle_store(0))
        .unwrap()
        .bytes
        .clone();
    let before = work[4];
    let access = frozen.access;
    session.edit_memory(AddressSpace(2), 4, &[!before]).unwrap();
    let mut live = [0];
    session.peek(AddressSpace(2), 4, &mut live).unwrap();
    assert_eq!(live, [!before]);
    assert!(access.upgrade().is_some());
    assert_eq!(work[4], before);
    assert_eq!(physical_flags(&session, 0, Mem::Work, 4), [CdlFlags::NONE]);
    let edited = session.physical_evidence().unwrap().freeze().unwrap();
    assert!(edited.view.records().is_empty());
    assert!(edited.images.is_empty());
    assert!(edited.access.ptr_eq(&access));

    session.clear_cdl().unwrap();
    assert!(access.upgrade().is_none());
    let fresh = session
        .physical_evidence()
        .unwrap()
        .freeze()
        .unwrap()
        .access;
    assert!(fresh.upgrade().is_some());
    session
        .load_state(StateContext::File, StateSource::Bytes(&initial.0))
        .unwrap();
    assert!(fresh.upgrade().is_none());
}

#[test]
fn cartridge_cdl_filters_cpus_shares_sample_rom_and_revokes_old_cuts() {
    use top_core::neogeo::NeoGeoDebugMemory as Mem;
    use top_host_api::{
        CdlConfig, CdlFlags as F, NeoGeoProbeExt, TraceCpuMask, evidence::ProducerId,
    };
    let mut cart = synthetic_cartridge();
    cart.vb = None;
    let mut session =
        NeoGeoSession::boot(Board::Aes, synthetic_firmware_exec(Board::Aes), Some(cart)).unwrap();
    let mut initial = BytesSink(Vec::new());
    session
        .save_state(StateContext::File, &mut initial)
        .unwrap();
    session
        .set_cdl_logging(Some(CdlConfig {
            cpus: TraceCpuMask::M68K,
        }))
        .unwrap();
    assert_eq!(run_one_field(&mut session).0, RunOutcome::FrameDone);
    assert_eq!(physical_flags(&session, 1, Mem::M1, 0), [F::NONE]);
    assert_eq!(physical_flags(&session, 3, Mem::AdpcmA, 0), [F::NONE]);
    let frozen = session.physical_evidence().unwrap().freeze().unwrap();
    assert!(
        frozen
            .view
            .records()
            .iter()
            .all(|r| r.part.event.producer == ProducerId(0))
    );
    assert!(
        !frozen
            .view
            .stores()
            .iter()
            .any(|s| Some(s.id) == Mem::AdpcmB.cycle_store(0))
    );
    let access = frozen.access;
    session.clear_cdl().unwrap();
    assert!(access.upgrade().is_none());
    assert_eq!(physical_flags(&session, 0, Mem::Program, 0x120), [F::NONE]);
    assert_eq!(
        session.neogeo_cdl_read(
            Mem::Program.cycle_store(0).unwrap(),
            Some(ProducerId(1)),
            0,
            &mut [F::NONE]
        ),
        Err(DebugError::InvalidTarget)
    );
    let access = session
        .physical_evidence()
        .unwrap()
        .freeze()
        .unwrap()
        .access;
    session.set_cdl_logging(None).unwrap();
    assert!(access.upgrade().is_some());
    session
        .load_state(StateContext::File, StateSource::Bytes(&initial.0))
        .unwrap();
    assert!(access.upgrade().is_none());
}

#[test]
fn cartridge_cdl_marks_executed_ram_and_discards_branch_lookahead() {
    use top_core::neogeo::NeoGeoDebugMemory as Mem;
    use top_host_api::{CdlConfig, CdlFlags as F, NeoGeoProbeExt};
    let mut cart = synthetic_cartridge();
    let mut p = cart.p.into_vec();
    p.resize(0x20_0000, 0);
    words(
        &mut p,
        0x120,
        &[
            0x33fc, 0x4e75, 0x0010, 0x0100, // place RTS in RAM
            0x4eb9, 0x0010, 0x0100, // JSR $100100
            0x33fc, 0x4e71, 0x0010, 0x0100, // overwrite with NOP
            0x4ef9, 0x0020, 0x0100, // jump into banked P
        ],
    );
    words(&mut p, 0x10_0100, &[0x60fe, 0x4e71]);
    cart.p = p.into();
    let mut session =
        NeoGeoSession::boot(Board::Aes, synthetic_firmware_exec(Board::Aes), Some(cart)).unwrap();
    session.set_neogeo_cycle_capture(true).unwrap();
    session.set_cdl_logging(Some(CdlConfig::default())).unwrap();
    enable_mapped_code(&mut session);
    assert_eq!(run_one_field(&mut session).0, RunOutcome::FrameDone);
    let trace = session.trace_log().unwrap();
    let row = trace.entries.iter().find(|r| r.pc == 0x10_0100).unwrap();
    let mapping = trace.contexts.get(row.context.unwrap()).unwrap();
    assert_eq!(
        mapping.scope.plane().store,
        Mem::Work.cycle_store(0).unwrap()
    );
    assert_eq!(
        mapping.scope.at(0x10_0100).unwrap().physical_offset(),
        0x100
    );
    assert_eq!(row.instruction_bytes(), &[0x4e, 0x75]);
    let profile = session.md_profiler_view().unwrap().m68k;
    let cost = profile.pcs.iter().find(|r| r.address.pc == row.pc).unwrap();
    assert_eq!(
        profile.contexts.get(cost.address.context.unwrap()),
        Some(mapping)
    );
    assert_eq!(
        physical_flags(&session, 0, Mem::Program, 0x10_0100),
        [F::CODE, F::OPERAND, F::NONE, F::NONE]
    );
    let written = F::DATA_WRITE | F::MODIFIED_CODE;
    assert_eq!(
        physical_flags(&session, 0, Mem::Work, 0x100),
        [written | F::CODE, written | F::OPERAND]
    );
    let raw = session.physical_evidence().unwrap().read().unwrap();
    assert!(
        raw.records()
            .iter()
            .all(|row| matches!(row.kind, top_host_api::evidence::EvidenceKind::Cycle { .. }))
    );
    let cut = session.physical_evidence().unwrap().freeze().unwrap();
    assert!(cut.view.records().iter().any(|row| matches!(
        row.kind,
        top_host_api::evidence::EvidenceKind::Instruction { .. }
    )));
    session.set_neogeo_cycle_capture(false).unwrap();
    assert_eq!(
        physical_flags(&session, 0, Mem::Program, 0x10_0100),
        [F::CODE]
    );
}

fn banked_code_guest() -> NeoGeoSession {
    let mut cart = synthetic_cartridge();
    let mut p = cart.p.into_vec();
    p.resize(0x30_0000, 0);
    words(
        &mut p,
        0x120,
        &[
            0x4eb9, 0x0020, 0x0100, // JSR $200100
            0x33fc, 1, 0x002f, 0xfff0, // P bank 1
            0x4eb9, 0x0020, 0x0100, 0x4e72, 0x2700, // STOP after the second return
        ],
    );
    for (base, value) in [(0x10_0100, 0x1111), (0x20_0100, 0x2222)] {
        words(
            &mut p,
            base,
            &[
                0x33fc, value, 0x0010, 0x0100, // work RAM
                0x33fc, value, 0x003c, 0, // LSPC
                0x4e75,
            ],
        );
    }
    cart.p = p.into();
    // Call a RET through each linear ZMC window, select bank 1, then
    // call the same address. All eight callees have identical bytes.
    let mut code = vec![0x31, 0xfe, 0xff]; // LD SP,$FFFE
    for (port, high, base) in [
        (8, 0xf0, 0x800),
        (9, 0xe0, 0x1000),
        (10, 0xc0, 0x2000),
        (11, 0x80, 0x4000),
    ] {
        code.extend_from_slice(&[0xcd, 0, high, 0x3e, 1, 0xdb, port, 0xcd, 0, high]);
        cart.m1[usize::from(high) << 8] = 0xc9;
        cart.m1[base] = 0xc9;
    }
    code.push(0x76);
    cart.m1[..code.len()].copy_from_slice(&code);
    NeoGeoSession::boot(Board::Aes, synthetic_firmware_exec(Board::Aes), Some(cart)).unwrap()
}

fn enable_mapped_code(session: &mut NeoGeoSession) {
    use top_host_api::{MAX_TRACE_CAPACITY, TraceConfig};
    session
        .set_trace_logging(Some(TraceConfig {
            capacity: MAX_TRACE_CAPACITY,
            ..TraceConfig::default()
        }))
        .unwrap();
    session.set_md_profiler(true).unwrap();
}

fn assert_mapped_pc(session: &NeoGeoSession, source: SourceId, pc: u32, expected: [(u16, u64); 2]) {
    let trace = session.trace_log().unwrap();
    let profile = session.md_profiler_view().unwrap();
    let cpu = if source == crate::NEO_M68K {
        &profile.m68k
    } else {
        &profile.z80
    };
    let mut traced = Vec::new();
    for row in trace
        .entries
        .iter()
        .filter(|row| row.source == source && row.pc == pc)
    {
        let mapping = trace.contexts.get(row.context.unwrap()).unwrap();
        assert_eq!(mapping.scope.cpu(), Some(source));
        assert_eq!(mapping.slot, Some(0));
        assert_eq!(row.bank, mapping.legacy_bank());
        if !traced.contains(&mapping) {
            traced.push(mapping);
        }
    }
    let costs: Vec<_> = cpu.pcs.iter().filter(|r| r.address.pc == pc).collect();
    assert_eq!(costs.len(), 2);
    assert_ne!(costs[0].address.context, costs[1].address.context);
    assert_eq!(traced.len(), 2);
    for (mapping, (store, offset)) in traced.into_iter().zip(expected) {
        assert_eq!(mapping.scope.plane().store.0, store);
        assert_eq!(
            mapping.scope.at(u64::from(pc)).unwrap().physical_offset(),
            offset
        );
        assert!(costs.iter().any(|r| r.cost.executions > 0
            && cpu.contexts.get(r.address.context.unwrap()) == Some(mapping)));
    }
}

#[test]
fn cartridge_trace_profile_and_producers_follow_p_and_four_zmc_banks_across_replay() {
    use top_host_api::{NeoGeoProbeExt, StepUnit};
    let mut plain = banked_code_guest();
    let mut direct = banked_code_guest();
    let mut split = banked_code_guest();
    for session in [&mut direct, &mut split] {
        enable_mapped_code(session);
        session.set_last_writer_tracking(true).unwrap();
        session.set_neo_events(true).unwrap();
        session.set_neogeo_cycle_capture(true).unwrap();
    }
    for _ in 0..9 {
        split
            .step(StepUnit::Instruction {
                master: crate::NEO_M68K,
            })
            .unwrap();
        assert!(matches!(
            run_one_field(&mut split).0,
            RunOutcome::Stopped(_)
        ));
    }
    for session in [&mut plain, &mut direct, &mut split] {
        assert_eq!(run_one_field(session).0, RunOutcome::FrameDone);
    }
    assert_eq!(direct.trace_log().unwrap(), split.trace_log().unwrap());
    assert_eq!(
        direct.md_profiler_view().unwrap(),
        split.md_profiler_view().unwrap()
    );
    assert_eq!(
        direct.neo_events_view().unwrap(),
        split.neo_events_view().unwrap()
    );
    for session in [&mut direct, &mut split] {
        assert_eq!(session.state_hash().unwrap(), plain.state_hash().unwrap());
        assert_eq!(session.digests(), plain.digests());
        assert_mapped_pc(
            session,
            crate::NEO_M68K,
            0x20_0100,
            [(0x100, 0x10_0100), (0x100, 0x20_0100)],
        );
        for (addr, base) in [
            (0xf000, 0x800),
            (0xe000, 0x1000),
            (0xc000, 0x2000),
            (0x8000, 0x4000),
        ] {
            assert_mapped_pc(
                session,
                crate::NEO_Z80,
                addr,
                [(0x101, u64::from(addr)), (0x101, base)],
            );
        }
        assert_producers(session);
    }
}

fn assert_producers(session: &NeoGeoSession) {
    use top_host_api::{LastWriter, NeoEventKind, NeoGeoProbeExt, evidence::EvidenceKind};
    let LastWriter::Covered { write, .. } = session.last_writer(AddressSpace(2), 0x100).unwrap()
    else {
        panic!("missing write");
    };
    let writer = session.neogeo_writer_pc(write).unwrap().unwrap();
    assert_eq!(writer.pc, 0x20_0100);
    assert_eq!(writer.mapping.unwrap().bank, Some(1));
    let raw = session.physical_evidence().unwrap().read().unwrap();
    let effect = raw
        .records()
        .iter()
        .find(|r| {
            r.part.event.at == write.at
                && r.logical == 0x10_0100
                && matches!(
                    r.kind,
                    EvidenceKind::Cycle {
                        kind: top_core::CycleKind::Write,
                        ..
                    }
                )
        })
        .unwrap();
    assert_eq!(
        session.neogeo_evidence_pc(effect.part.event).unwrap(),
        Some(writer)
    );
    let events = session.neo_events_view().unwrap();
    let banks: Vec<_> = events
        .events
        .iter()
        .filter(|e| matches!(e.kind, NeoEventKind::LspcWrite { .. }))
        .map(|e| {
            let producer = e.producer.unwrap();
            assert_eq!(producer.pc, 0x20_0108);
            producer.mapping.unwrap().bank.unwrap()
        })
        .collect();
    assert_eq!(banks, [0, 1]);
    let history = session.call_history(crate::NEO_M68K).unwrap();
    let calls: Vec<_> = history
        .events
        .iter()
        .filter(|(b, _)| b.pc == 0x20_0100)
        .map(|(b, _)| {
            let transfer = session
                .neogeo_transfer(crate::NEO_M68K, b.at)
                .unwrap()
                .unwrap();
            (
                transfer.producer.unwrap().pc,
                transfer.destination.unwrap().bank.unwrap(),
            )
        })
        .collect();
    assert_eq!(calls, [(0x120, 0), (0x12e, 1)]);

    let sound = session.call_history(crate::NEO_Z80).unwrap();
    let returns: Vec<_> = sound
        .events
        .iter()
        .filter(|(b, _)| matches!(b.flow, top_core::observe::StackFlow::Return { .. }))
        .map(|(b, _)| {
            let origin = session
                .neogeo_transfer(crate::NEO_Z80, b.at)
                .unwrap()
                .unwrap()
                .producer
                .unwrap();
            origin
                .mapping
                .unwrap()
                .scope
                .at(u64::from(origin.pc))
                .unwrap()
                .physical_offset()
        })
        .collect();
    assert_eq!(
        returns,
        [
            0xf000, 0x800, 0xe000, 0x1000, 0xc000, 0x2000, 0x8000, 0x4000
        ]
    );
}

#[test]
fn protected_cartridge_fetches_preserve_selectors_and_ram_overlays() {
    use top_core::neogeo::{CartRamProfile, ProtectionKind};
    for (protection, register, value, selectors) in [
        (ProtectionKind::SmaKof99, 0xfff0, 1 << 14, [0, 1]),
        (ProtectionKind::Pvc, 0xfff2, 0x1000, [0x10_0000, 0x20_0000]),
    ] {
        let mut cart = synthetic_cartridge();
        cart.protection = protection;
        cart.cart_ram = CartRamProfile::Ram8K;
        let mut p = cart.p.into_vec();
        p.resize(0x30_0000, 0);
        let mut program = vec![
            0x4eb9, 0x0020, 0x2100, // JSR beyond the RAM overlay
            0x33fc, value, 0x002f, register, 0x4eb9, 0x0020, 0x2100,
        ];
        for (high, low) in [(0x0020, 0x0100), (0x002f, 0xe100)] {
            if high == 0x0020 || protection == ProtectionKind::Pvc {
                program.extend([0x33fc, 0x4e75, high, low, 0x4eb9, high, low]);
            }
        }
        program.extend([0x4e72, 0x2700]);
        words(&mut p, 0x120, &program);
        words(&mut p, 0x10_2100, &[0x4e75]);
        words(&mut p, 0x20_2100, &[0x4e75]);
        cart.p = p.into();
        let mut session =
            NeoGeoSession::boot(Board::Aes, synthetic_firmware_exec(Board::Aes), Some(cart))
                .unwrap();
        enable_mapped_code(&mut session);
        assert_eq!(run_one_field(&mut session).0, RunOutcome::FrameDone);
        assert_mapped_pc(
            &session,
            crate::NEO_M68K,
            0x20_2100,
            [(0x100, 0x10_2100), (0x100, 0x20_2100)],
        );
        let trace = session.trace_log().unwrap();
        let banks: Vec<_> = trace
            .entries
            .iter()
            .filter(|row| row.pc == 0x20_2100)
            .map(|row| {
                trace
                    .contexts
                    .get(row.context.unwrap())
                    .unwrap()
                    .bank
                    .unwrap()
            })
            .collect();
        assert_eq!(banks, selectors);
        for (pc, store) in [(0x20_0100, 0x102), (0x2f_e100, 0x103)] {
            if store == 0x103 && protection != ProtectionKind::Pvc {
                continue;
            }
            let row = trace.entries.iter().find(|row| row.pc == pc).unwrap();
            let origin = trace.contexts.get(row.context.unwrap()).unwrap();
            assert_eq!(origin.bank, None);
            assert_eq!(origin.scope.plane().store.0, store);
            assert_eq!(
                origin.scope.at(u64::from(pc)).unwrap().physical_offset(),
                0x100
            );
        }
    }
}

#[test]
fn cartridge_opcode_identity_tracks_vector_and_sound_overlays_without_cdl() {
    let mut cart = synthetic_cartridge();
    let mut sound = vec![0; 0x1_0000];
    sound[..3].copy_from_slice(&[0xc3, 0, 0]); // JP 0 in both stores
    cart.m1.copy_from_slice(&sound);
    let mut bios = synthetic_firmware_with_sound(Board::Mvs, sound.clone())
        .bios()
        .to_vec();
    words(&mut bios, 0x40, &[0x4e75]);
    words(&mut cart.p, 0x40, &[0x4e75]);
    words(
        &mut cart.p,
        0x120,
        &[
            0x4eb9, 0, 0x40, // cartridge vectors
            0x13fc, 0, 0x003a, 0x0003, // board vectors
            0x4eb9, 0, 0x40, 0x13fc, 0, 0x003a, 0x001b, // M1 replaces SM1
            0x60fe,
        ],
    );
    let firmware = Firmware::new(
        Board::Mvs,
        bios.into(),
        Some(sound.into()),
        Some(vec![0; 0x2_0000].into()),
        vec![0; 0x1_0000].into(),
    )
    .unwrap();
    let mut session = NeoGeoSession::boot(Board::Mvs, firmware, Some(cart)).unwrap();
    enable_mapped_code(&mut session);
    assert_eq!(run_one_field(&mut session).0, RunOutcome::FrameDone);
    assert_mapped_pc(&session, crate::NEO_M68K, 0x40, [(0x100, 0x40), (1, 0x40)]);
    assert_mapped_pc(&session, crate::NEO_Z80, 0, [(3, 0), (0x101, 0)]);
}

#[test]
fn cartridge_frozen_reader_revoked_by_undo_and_redo_after_disable() {
    let mut session = boot_aes();
    session.edit_memory(AddressSpace(2), 4, &[0x55]).unwrap();
    for undo in [true, false] {
        session
            .set_cdl_logging(Some(top_host_api::CdlConfig::default()))
            .unwrap();
        let access = session
            .physical_evidence()
            .unwrap()
            .freeze()
            .unwrap()
            .access;
        session.set_cdl_logging(None).unwrap();
        assert!(access.upgrade().is_some());
        if undo {
            session.undo_mutation().unwrap();
        } else {
            session.redo_mutation().unwrap();
        }
        assert!(access.upgrade().is_none());
    }
}

#[test]
fn cartridge_conditions_use_start_registers_and_replace_atomically() {
    use crate::debug::neo::NEO_M68K;
    use top_host_api::{TraceConfig, TraceCpuMask, TraceRegisters};

    let mut session = boot_aes_lspc_trace();
    let at_loop = |text| conditional_pc(NEO_M68K, 0x134, text);
    for text in [None, Some(""), Some("   ")] {
        let mut rule = at_loop("1");
        let top_host_api::RuleSelector::Conditional { options, .. } = &mut rule.selector else {
            unreachable!();
        };
        options.condition = text.map(Into::into);
        assert_eq!(
            session.set_rule(rule),
            Err(DebugError::InvalidCondition { offset: 0 })
        );
    }
    let condition = "m68k.d0 == 2 && p_bank == 0 && p_bank_base == 0 && slot == 0 \
                     && q1 && m68k.a7 == m68k.ssp && m68k.pc == $134 && lspc.auto_anim_speed == 2";
    let id = session.set_rule(at_loop(condition)).unwrap();
    let false_id = session.set_rule(at_loop("!q1 || p_bank == 1")).unwrap();
    assert_eq!(
        session.replace_rule(id, at_loop("q1 && ?")),
        Err(DebugError::InvalidCondition { offset: 6 })
    );
    session
        .set_trace_logging(Some(TraceConfig {
            capacity: 32,
            cpus: TraceCpuMask::M68K,
            capture_registers: true,
        }))
        .unwrap();

    // The ADDQ opens at D0=0, 1, 2. A false rule on the same PC never
    // joins the stop, and the retained trace contains each start once.
    let RunOutcome::Stopped(reason) = run_one_field(&mut session).0 else {
        panic!("missed third ADDQ");
    };
    assert_eq!(reason.stops.len(), 1);
    assert_eq!(reason.stops[0].rule_id, id);
    let trace = session.trace_log().unwrap();
    let starts: Vec<_> = trace
        .entries
        .iter()
        .filter(|row| row.pc == 0x134)
        .map(|row| {
            let Some(TraceRegisters::M68k { d, .. }) = &row.registers else {
                panic!("missing instruction sample");
            };
            d[0]
        })
        .collect();
    assert_eq!(starts, [0, 1, 2]);
    let next = session.replace_rule(id, at_loop("m68k.d0 == 4")).unwrap();
    let RunOutcome::Stopped(reason) = run_one_field(&mut session).0 else {
        panic!("missed fifth ADDQ");
    };
    assert_eq!(reason.stops[0].rule_id, next);
    session.clear_rule(next).unwrap();
    session.clear_rule(false_id).unwrap();
    session.set_trace_logging(None).unwrap();
    assert!(!session.armed());
    let mut plain = boot_aes_lspc_trace();
    assert_eq!(run_one_field(&mut session).0, RunOutcome::FrameDone);
    assert_eq!(run_one_field(&mut plain).0, RunOutcome::FrameDone);
    assert_eq!(session.state_hash().unwrap(), plain.state_hash().unwrap());
    assert_eq!(session.digests(), plain.digests());
}

#[test]
fn false_conditions_preserve_uninterrupted_cartridge_state_video_and_pcm() {
    use crate::debug::neo::{NEO_M68K, NEO_Z80};

    for board in [Board::Aes, Board::Mvs] {
        let mut plain = boot_ym2610_cart_session(board);
        let mut armed = boot_ym2610_cart_session(board);
        armed
            .set_rule(conditional_access(
                NEO_M68K,
                0x10_0000,
                top_host_api::AccessKind::Write,
                "q1 && sound_cmd == $5a && ym.reg == 0 && lspc.line > 311",
            ))
            .unwrap();
        // BIOS before the Q1 write, then the cartridge loop after it.
        armed
            .set_rule(conditional_pc(NEO_M68K, 0xc0_0106, "q1"))
            .unwrap();
        armed
            .set_rule(conditional_pc(
                NEO_M68K,
                0x140,
                "!q1 || (m68k.d0 == 2 && p_bank != 0)",
            ))
            .unwrap();
        // JR -2 at the end of the synthetic sound setup.
        armed
            .set_rule(conditional_pc(
                NEO_Z80,
                85,
                "z80_bank0 != 30 || z80.sp != $fffe",
            ))
            .unwrap();
        let mut expected = CollectAudio(Vec::new());
        let mut actual = CollectAudio(Vec::new());
        assert_eq!(
            run_one_field_audio(&mut plain, &mut expected),
            RunOutcome::FrameDone
        );
        assert_eq!(
            run_one_field_audio(&mut armed, &mut actual),
            RunOutcome::FrameDone
        );
        assert!(expected.0.iter().any(|&frame| frame != [0; 2]));
        assert_eq!(actual.0, expected.0);
        assert_eq!(armed.cut(), plain.cut());
        assert_eq!(armed.state_hash().unwrap(), plain.state_hash().unwrap());
        assert!(plain.digests().is_some());
        assert_eq!(armed.digests(), plain.digests());
    }
}

#[test]
fn z80_pc_condition_sees_all_four_bank_changes_and_resumes_once() {
    use crate::debug::neo::NEO_Z80;

    let mut cart = lspc_and_trace_cartridge();
    // Each IN A,(C) selects a window with the high byte of BC.
    for (index, bank) in [5, 6, 7, 8].into_iter().enumerate() {
        let start = index * 5;
        let port = 8 + u8::try_from(index).unwrap();
        cart.m1[start..start + 5].copy_from_slice(&[0x01, port, bank, 0xed, 0x78]);
    }
    cart.m1[20..24].copy_from_slice(&[0x3c, 0x18, 0xfd, 0x76]); // INC A / JR -3
    let mut session =
        NeoGeoSession::boot(Board::Aes, synthetic_firmware_exec(Board::Aes), Some(cart)).unwrap();
    let banks = "z80_bank0 == 5 && z80_bank1 == 6 && z80_bank2 == 7 && z80_bank3 == 8";
    session
        .set_rule(conditional_pc(NEO_Z80, 18, banks))
        .unwrap();
    let condition = format!(
        "{banks} && z80.pc == 20 && z80.bc == $080b && z80.b == 8 \
         && z80.c == 11 && m68k.ssp == $10f300"
    );
    let id = session
        .set_rule(conditional_pc(NEO_Z80, 20, &condition))
        .unwrap();
    let mut prior = session.cut();
    for _ in 0..2 {
        let RunOutcome::Stopped(reason) = run_one_field(&mut session).0 else {
            panic!("missed banked Z80 instruction");
        };
        assert_eq!(reason.stops.len(), 1);
        assert_eq!(reason.stops[0].rule_id, id);
        assert!(reason.cut.edge > prior.edge);
        prior = reason.cut;
    }
}

#[test]
fn cartridge_watches_see_the_committed_mailbox_and_sound_selection() {
    use crate::debug::neo::NEO_M68K;
    use top_host_api::{AccessKind, StopDetail};

    for board in [Board::Aes, Board::Mvs] {
        let mut session = boot_ym2610_cart_session(board);
        let write = |address, text| conditional_access(NEO_M68K, address, AccessKind::Write, text);
        let command = session
            .set_rule(write(
                0x32_0000,
                "width == 1 && lanes == 2 && value == $5a && sound_cmd == value && q1",
            ))
            .unwrap();
        let data = session
            .set_rule(write(
                0x10_0001,
                "address == $100000 && value == m68k.d0 && width == 2 && lanes == 3 && p_bank == 0 \
                 && ym.bank == 1 && ym.reg1 == 0 && sound_reply == $0f",
            ))
            .unwrap();
        assert_eq!(
            session.replace_rule(data, write(0x10_0001, "q1 && cd.dma_active")),
            Err(DebugError::InvalidCondition { offset: 6 })
        );
        for (id, expected) in [(command, 0x32_0000), (data, 0x10_0000)] {
            let RunOutcome::Stopped(reason) = run_one_field(&mut session).0 else {
                panic!("missed conditional write");
            };
            assert_eq!(reason.stops.len(), 1);
            let stop = &reason.stops[0];
            assert_eq!(stop.rule_id, id);
            assert!(
                matches!(stop.detail, StopDetail::Access { address, .. } if address == expected)
            );
            session.clear_rule(id).unwrap();
        }
        assert!(!session.armed());
    }
}

#[test]
fn video_writer_rewind_restores_the_prefix_and_withdraws_ring_loss() {
    use top_core::{Observer, Rewind};
    use top_host_api::{NeoGeoVideoQuery, NeoGeoVideoRegion};

    let mut session = boot_aes();
    let start = session.cut();
    let debug = &mut session.debug;
    debug.set_writer_tracking(true);
    debug.observe_from(&session.system, start);
    let obs = &mut debug.exec.obs;
    obs.neo_vram_write(start, 0, 1);
    let mark = obs.mark();
    for edge in 1..=8192 {
        obs.neo_vram_write(Time::ng_aes(start.edge + edge), 0, 2);
    }
    obs.rewind(&mark);
    let cut = Time::ng_aes(start.edge + 2);
    obs.neo_vram_write(Time::ng_aes(start.edge + 1), 0, 3);
    obs.neo_vram_write(cut, 0, 4);
    debug.finish_run(&session.system, cut, true);
    let page = debug
        .lspc_writes(
            &NeoGeoVideoQuery {
                region: Some(NeoGeoVideoRegion::Vram),
                bank: None,
                indices: 0..1,
                offset: 0,
                limit: 2,
            },
            cut,
        )
        .unwrap();
    assert_eq!(
        (page.from, page.cut, page.dropped, page.matched),
        (start, cut, 0, 2)
    );
    assert_eq!((page.writes[0].value, page.writes[1].value), (1, 3));
}

#[test]
fn unrelated_ram_edit_keeps_the_logical_writer_but_invalidates_live_fetches() {
    use top_core::{Observer, ProbeEvent};
    use top_host_api::{LastWriter, WriterOrigin};

    let mut session = boot_aes();
    let start = session.cut();
    session.set_last_writer_tracking(true).unwrap();
    session.debug.observe_from(&session.system, start);
    session.debug.exec.obs.cart = Some(Box::new(crate::neogeo::mapping::Capture::new(
        &session.system,
    )));
    let _ = session.debug.exec.obs.probe(
        &ProbeEvent::Insn {
            master: 0,
            pc: 0x120,
            at: start.edge,
        },
        false,
    );
    session.edit_memory(AddressSpace(2), 4, &[0x55]).unwrap();
    session.debug.exec.obs.neo_vram_write(start, 0x8001, 0x1234);
    let cut = Time::ng_aes(start.edge + 1);
    session.debug.finish_run(&session.system, cut, true);
    let LastWriter::Covered { write, .. } = session
        .debug
        .last_writer(&session.system, AddressSpace(9), 0x1_0002, cut)
        .unwrap()
    else {
        panic!("video write missing after edit");
    };
    assert_eq!(write.origin, WriterOrigin::Instruction { pc: 0x120 });
    assert_eq!(session.debug.writer_pc(write).unwrap().mapping, None);
}

fn indirect_guest(board: Board) -> NeoGeoSession {
    let mut cart = synthetic_cartridge();
    let mut p = cart.p.into_vec();
    p.resize(0x30_0000, 0);
    words(
        &mut p,
        0x120,
        &[
            0x13fc, 0, 0x003a, 0x001b, // M1 on MVS
            0x41f9, 0x0020, 0x0100, // LEA $200100,A0
            0x43f9, 0x0020, 0x0120, // LEA $200120,A1
            0x4e90, // JSR (A0)
            0x33fc, 1, 0x002f, 0xfff0, // switch the P window
            0x4e90, 0x4e72, 0x2700, // JSR (A0), STOP
        ],
    );
    for base in [0x10_0000, 0x20_0000] {
        words(&mut p, base + 0x100, &[0x4ed1]); // JMP (A1)
        words(&mut p, base + 0x120, &[0x4e75]); // RTS
    }
    cart.p = p.into();
    // Common NOPs bridge the MVS sound ROM switch. Push a return
    // address explicitly so each window can return to the next test.
    let mut sound = vec![0; 0x2_0000];
    let mut code = vec![0x31, 0xfe, 0xff]; // LD SP,$FFFE
    for (port, high, base) in [
        (8, 0xf0, 0x800),
        (9, 0xe0, 0x1000),
        (10, 0xc0, 0x2000),
        (11, 0x80, 0x4000),
    ] {
        code.extend([0x21, 0, high]); // LD HL,window
        for switch in [false, true] {
            if switch {
                code.extend([0x3e, 1, 0xdb, port]); // LD A,1 / IN A,(port)
            }
            let [lo, hi] = u16::try_from(0x80 + code.len() + 5).unwrap().to_le_bytes();
            code.extend([0x11, lo, hi, 0xd5, 0xe9]); // LD DE,next / PUSH DE / JP (HL)
        }
        sound[usize::from(high) << 8] = 0xc9;
        sound[base] = 0xc9;
    }
    code.push(0x76);
    sound[0x80..0x80 + code.len()].copy_from_slice(&code);
    cart.m1 = sound.clone().into();
    NeoGeoSession::boot(
        board,
        synthetic_firmware_with_sound(board, sound),
        Some(cart),
    )
    .unwrap()
}

#[test]
fn indirect_edges_keep_both_p_and_all_four_m1_mappings_across_stops() {
    use top_host_api::{CdlConfig, NeoGeoProbeExt, StepUnit, evidence::EdgeKind};
    for board in [Board::Aes, Board::Mvs] {
        let mut direct = indirect_guest(board);
        let mut split = indirect_guest(board);
        for session in [&mut direct, &mut split] {
            session.neogeo_start_edges(CdlConfig::default()).unwrap();
        }
        assert_eq!(run_one_field(&mut direct).0, RunOutcome::FrameDone);
        let log = direct.neogeo_edges().unwrap().unwrap();
        assert_eq!(log.evicted, 0);
        // A non-pending hit retains its tick. Compare to the direct
        // execution strictly before the returned cut, including ties.
        for (master, pc) in [
            (crate::NEO_M68K, 0x134),
            (crate::NEO_M68K, 0x20_0100),
            (crate::NEO_M68K, 0x20_0120),
            (crate::NEO_Z80, 0xf000),
            (crate::NEO_Z80, 0x8000),
        ] {
            split.step(StepUnit::RunTo { master, pc }).unwrap();
            let RunOutcome::Stopped(reason) = run_one_field(&mut split).0 else {
                panic!("missed {pc:x}");
            };
            let hit = &reason.stops[0];
            assert_eq!(reason.cut.edge, hit.at.edge + u64::from(!hit.pending));
            let expected: Vec<_> = log
                .edges
                .iter()
                .copied()
                .filter(|e| e.last.edge < reason.cut.edge)
                .collect();
            assert_eq!(split.neogeo_edges().unwrap().unwrap().edges, expected);
        }
        assert_eq!(run_one_field(&mut split).0, RunOutcome::FrameDone);
        assert_eq!(split.state_hash().unwrap(), direct.state_hash().unwrap());
        assert_eq!(split.neogeo_edges().unwrap().unwrap().edges, log.edges);
        for base in [0x10_0000, 0x20_0000] {
            for (kind, from, to) in [
                (
                    EdgeKind::Call,
                    if base == 0x10_0000 { 0x134 } else { 0x13e },
                    base + 0x100,
                ),
                (EdgeKind::Jump, base + 0x100, base + 0x120),
                (
                    EdgeKind::Return,
                    base + 0x120,
                    if base == 0x10_0000 { 0x136 } else { 0x140 },
                ),
            ] {
                assert!(log.edges.iter().any(|e| e.key.kind == kind
                    && e.key.origin.scope().plane().store.0 == 0x100
                    && e.key.destination.scope().plane().store.0 == 0x100
                    && e.key.origin.physical_offset() == from
                    && e.key.destination.physical_offset() == to));
            }
        }
        for (pc, bank) in [
            (0xf000, 0x800),
            (0xe000, 0x1000),
            (0xc000, 0x2000),
            (0x8000, 0x4000),
        ] {
            let offsets: Vec<_> = log
                .edges
                .iter()
                .filter(|e| e.key.kind == EdgeKind::Jump && e.key.destination.logical() == pc)
                .map(|e| {
                    assert_eq!(e.key.origin.scope().plane().store.0, 0x101);
                    assert_eq!(e.key.destination.scope().plane().store.0, 0x101);
                    assert_eq!(e.key.origin.logical(), e.key.origin.physical_offset());
                    e.key.destination.physical_offset()
                })
                .collect();
            assert_eq!(offsets, [pc, bank]);
        }
    }
}

#[test]
fn edge_ring_evicts_oldest_and_clears_on_restore() {
    use top_host_api::{CdlConfig, NeoGeoProbeExt, TraceCpuMask};
    let mut cart = synthetic_cartridge();
    for index in 0..300 {
        let pc = 0x120 + 8 * index;
        words(
            &mut cart.p,
            pc,
            &[0x41f9, 0, u16::try_from(pc + 8).unwrap(), 0x4ed0],
        );
    }
    words(&mut cart.p, 0x120 + 8 * 300, &[0x4e72, 0x2700]);
    let mut session =
        NeoGeoSession::boot(Board::Aes, synthetic_firmware_exec(Board::Aes), Some(cart)).unwrap();
    let mut initial = BytesSink(Vec::new());
    session
        .save_state(StateContext::File, &mut initial)
        .unwrap();
    session
        .neogeo_start_edges(CdlConfig {
            cpus: TraceCpuMask::M68K,
        })
        .unwrap();
    assert_eq!(run_one_field(&mut session).0, RunOutcome::FrameDone);
    let log = session.neogeo_edges().unwrap().unwrap();
    assert_eq!(log.edges.len(), 256);
    // One BIOS JMP, then 300 distinct indirect transfers.
    assert_eq!(log.evicted, 45);
    assert_eq!(log.edges[0].key.origin.logical(), 0x126 + 44 * 8);
    assert!(log.edges.iter().all(|edge| edge.count == 1));
    session
        .load_state(StateContext::File, StateSource::Bytes(&initial.0))
        .unwrap();
    let restored = session.neogeo_edges().unwrap().unwrap();
    assert!(restored.edges.is_empty());
    assert_eq!((restored.evicted, restored.lost), (0, 0));
}

#[test]
fn observed_irq_and_nmi_entries_use_the_handler_opcode_and_returning_cpu() {
    use top_host_api::{CdlConfig, NeoGeoProbeExt, evidence::EdgeKind};
    let mut session = NeoGeoSession::boot(
        Board::Aes,
        synthetic_firmware_exec(Board::Aes),
        Some(telemetry_session_cartridge()),
    )
    .unwrap();
    session.neogeo_start_edges(CdlConfig::default()).unwrap();
    assert_eq!(run_one_field(&mut session).0, RunOutcome::FrameDone);
    let edges = session.neogeo_edges().unwrap().unwrap().edges;
    for (cpu, handler, ret) in [(0, 0x200, 0x20e), (1, 0x66, 0x70)] {
        assert!(edges.iter().any(|e| e.key.kind == EdgeKind::Interrupt
            && e.key.origin.scope().plane().producer.0 == cpu
            && e.key.destination.scope().plane().producer.0 == cpu
            && e.key.destination.physical_offset() == handler));
        assert!(edges.iter().any(|e| e.key.kind == EdgeKind::Return
            && e.key.origin.scope().plane().producer.0 == cpu
            && e.key.origin.physical_offset() == ret));
    }
}
