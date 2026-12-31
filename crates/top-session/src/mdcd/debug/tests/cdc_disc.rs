// SPDX-License-Identifier: MPL-2.0
//! CDC provenance and transfer chains of a synthetic disc on the Mega CD board.

use super::*;
use crate::{MdSettings, mcd_cdc_fixture as fixture};
use top_host_api::{
    CdlConfig, HostEvent, HostEventKind, MdCdcProvenance, MdDiscFiles, MdDiscFilesStatus,
    MdProbeExt, MdTransferChains, MediaControl, TraceCpuMask,
};

type Session = NativeSession<MdCd>;

/// One NTSC field in Mega Drive ticks, three to a master clock.
const FIELD: u64 = 3 * 3420 * 262;

fn disc() -> Session {
    MdSettings::default()
        .load_disc_set(
            fixture::bios(),
            false,
            NonZeroU64::MIN,
            vec![fixture::disc()],
            Some(0),
        )
        .unwrap()
}

fn done(session: &Session) -> bool {
    session.system.cd_prg_ram()[fixture::FLAG..][..2] == fixture::DONE
}

/// Run whole fields until the guest has moved everything.
fn finish(session: &mut Session) {
    for _ in 0..fixture::FIELDS {
        assert!(run(session).is_none());
        if done(session) {
            return;
        }
    }
    panic!("the guest never finished");
}

/// Stop before the first transfer.
fn drain(session: &mut Session) {
    let id = session
        .set_rule(breakpoint(SUB_68K, fixture::drain_pc()))
        .unwrap();
    let stop = (0..fixture::FIELDS).find_map(|_| run(session));
    assert_eq!(stop.expect("two decoded sectors").stops[0].rule_id, id);
    session.clear_rule(id).unwrap();
}

fn history(session: &Session) -> MdCdcProvenance {
    session.md_cdc_provenance().unwrap()
}

fn check(session: &Session) -> MdCdcProvenance {
    let view = history(session);
    let system = &session.system;
    fixture::check_routes(
        &view,
        system.cd_prg_ram(),
        system.work_ram(),
        Some(system.debug_pcm_ram()),
    );
    view
}

fn chains(session: &Session) -> MdTransferChains {
    session.md_transfer_chains(&fixture::vram_chains()).unwrap()
}

#[test]
fn every_strobe_names_its_disc_bytes_and_leaves_the_machine_alone() {
    let mut plain = disc();
    let mut direct = disc();
    let mut split = disc();
    for session in [&mut direct, &mut split] {
        session.md_set_cdc_provenance(true).unwrap();
        session.md_set_transfer_chains(true).unwrap();
    }
    let files = direct.md_disc_files(0).unwrap();
    // The breakpoint makes the session repeat the field from a checkpoint.
    drain(&mut split);
    let before = history(&split);
    assert_eq!(before.cut, split.cut());
    assert!(before.transfers.is_empty() && before.sectors.len() >= 2);
    let before = chains(&split);
    assert_eq!(before.cut, split.cut());
    assert!(before.running && before.chains.is_empty());
    for session in [&mut plain, &mut direct, &mut split] {
        finish(session);
    }
    let view = check(&direct);
    assert!(view.running && view.overlays.is_none() && view.generations.is_empty());
    assert_eq!(view, history(&split));
    assert_eq!(direct.md_disc_files(0).unwrap(), files);
    fixture::check_files(&view, &files);
    let moved = chains(&direct);
    fixture::check_chains(&moved);
    assert_eq!(moved.chains, chains(&split).chains);
    let expected = digests(&mut plain);
    assert_eq!(digests(&mut direct), expected);
    assert_eq!(digests(&mut split), expected);
}

#[test]
fn ram_dma_joins_the_generation_it_installed() {
    let mut session = disc();
    session.md_set_cdc_provenance(true).unwrap();
    drain(&mut session);
    // Fetches by the Sub would push the DMA out of the bounded history.
    let cpus = TraceCpuMask::M68K;
    session.set_cdl_logging(Some(CdlConfig { cpus })).unwrap();
    finish(&mut session);
    let view = check(&session);
    fixture::check_generations(&view, &session.md_overlays().unwrap());

    // The stop keeps the generations. A later overlay capture has others.
    session.md_set_cdc_provenance(false).unwrap();
    let frozen = MdCdcProvenance {
        running: false,
        ..view
    };
    assert_eq!(history(&session), frozen);
    session.set_cdl_logging(None).unwrap();
    assert_eq!(history(&session), frozen);
    session.set_cdl_logging(Some(CdlConfig { cpus })).unwrap();
    assert!(run(&mut session).is_none());
    assert_ne!(
        Some(session.md_overlays().unwrap().segment),
        frozen.overlays
    );
    session.md_set_cdc_provenance(false).unwrap();
    assert_eq!(history(&session), frozen);
}

#[test]
fn a_frozen_history_lasts_until_a_restart_or_another_timeline() {
    let mut session = disc();
    assert_eq!(session.md_cdc_provenance(), Err(DebugError::Unavailable));
    session.md_set_cdc_provenance(true).unwrap();
    finish(&mut session);
    let state = session.save_slot("finished").unwrap();
    session.md_set_cdc_provenance(false).unwrap();
    let frozen = check(&session);
    assert!(!frozen.running);
    assert!(run(&mut session).is_none());
    assert_eq!(history(&session), frozen);
    assert_ne!(frozen.cut, session.cut());

    session.md_set_cdc_provenance(true).unwrap();
    let fresh = history(&session);
    assert!(fresh.running && fresh.segment > frozen.segment);
    assert_eq!(fresh.cut, session.cut());
    assert!(fresh.sectors.is_empty() && fresh.transfers.is_empty());

    session.load_slot(&state).unwrap();
    let loaded = history(&session);
    assert!(loaded.running && loaded.segment > fresh.segment);
    assert_eq!(loaded.cut, session.cut());
    session.md_set_cdc_provenance(false).unwrap();
    session.load_slot(&state).unwrap();
    assert_eq!(session.md_cdc_provenance(), Err(DebugError::Unavailable));
}

#[test]
fn a_disc_change_leaves_a_frozen_history_with_the_files_of_its_disc() {
    let audio = fixture::disc_of(false, |_| [0; 2352]);
    let mut session = MdSettings::default()
        .load_disc_set(
            fixture::bios(),
            false,
            NonZeroU64::MIN,
            vec![fixture::disc(), audio],
            Some(0),
        )
        .unwrap();
    session.md_set_cdc_provenance(true).unwrap();
    finish(&mut session);
    session.md_set_cdc_provenance(false).unwrap();
    let frozen = check(&session);
    session.set_ejected(true).unwrap();
    session.set_image_index(1).unwrap();
    session.set_ejected(false).unwrap();
    assert!(run(&mut session).is_none());
    assert_eq!(session.image_index(), 1);
    assert_eq!(history(&session), frozen);
    fixture::check_files(&frozen, &session.md_disc_files(0).unwrap());
    let other = session.md_disc_files(1).unwrap();
    assert_eq!(
        *other,
        MdDiscFiles::unavailable(MdDiscFilesStatus::NoDataTrack)
    );
    assert_eq!(session.md_disc_files(2), Err(DebugError::InvalidTarget));
}

#[test]
fn the_files_of_a_disc_are_read_once_with_or_without_a_debugger() {
    let mut session = disc();
    let files = session.md_disc_files(0).unwrap();
    assert!(session.staging.debug.is_none());
    assert!(Arc::ptr_eq(&files, &session.md_disc_files(0).unwrap()));
    session.md_set_cdc_provenance(true).unwrap();
    assert!(Arc::ptr_eq(&files, &session.md_disc_files(0).unwrap()));
}

#[test]
fn integrity_mode_refuses_and_discards_the_history() {
    let mut session = disc();
    session.md_set_cdc_provenance(true).unwrap();
    assert!(run(&mut session).is_none());
    session.set_integrity_mode(true).unwrap();
    assert_eq!(session.md_cdc_provenance(), Err(DebugError::Refused));
    assert_eq!(session.md_disc_files(0), Err(DebugError::Refused));
    for enabled in [true, false] {
        assert_eq!(
            session.md_set_cdc_provenance(enabled),
            Err(DebugError::Refused)
        );
    }
    session.set_integrity_mode(false).unwrap();
    assert_eq!(session.md_cdc_provenance(), Err(DebugError::Unavailable));
}

#[test]
fn frozen_chains_keep_their_cut_until_another_timeline() {
    let query = fixture::vram_chains();
    let mut session = disc();
    let missing = Err(DebugError::Unavailable);
    assert_eq!(session.md_transfer_chains(&query), missing);
    session.md_set_transfer_chains(true).unwrap();
    finish(&mut session);
    let state = session.save_slot("finished").unwrap();
    session.md_set_transfer_chains(false).unwrap();
    let frozen = chains(&session);
    assert!(!frozen.running);
    fixture::check_chains(&frozen);
    assert!(run(&mut session).is_none());
    assert_eq!(chains(&session), frozen);
    assert_ne!(frozen.cut, session.cut());

    session.md_set_transfer_chains(true).unwrap();
    let fresh = chains(&session);
    assert!(fresh.running && fresh.segment > frozen.segment);
    assert_eq!((fresh.cut, fresh.transfers), (session.cut(), 0));
    session.load_slot(&state).unwrap();
    assert!(chains(&session).segment > fresh.segment);
    session.md_set_transfer_chains(false).unwrap();
    session.load_slot(&state).unwrap();
    assert_eq!(session.md_transfer_chains(&query), missing);
}

#[test]
fn integrity_mode_refuses_and_discards_the_chains() {
    let query = fixture::vram_chains();
    let mut session = disc();
    session.md_set_transfer_chains(true).unwrap();
    assert!(run(&mut session).is_none());
    session.set_integrity_mode(true).unwrap();
    assert_eq!(session.md_transfer_chains(&query), Err(DebugError::Refused));
    for enabled in [true, false] {
        assert_eq!(
            session.md_set_transfer_chains(enabled),
            Err(DebugError::Refused)
        );
    }
    session.set_integrity_mode(false).unwrap();
    assert_eq!(
        session.md_transfer_chains(&query),
        Err(DebugError::Unavailable)
    );
}

#[test]
fn a_scheduled_reset_restarts_running_chains_when_it_fires() {
    let mut session = disc();
    session.md_set_transfer_chains(true).unwrap();
    assert!(run(&mut session).is_none());
    let before = chains(&session);
    // In the middle of the field after the next one.
    let at = Time::md(session.system.next_md_tick().edge + FIELD * 3 / 2);
    session
        .push_event(HostEvent {
            at: Some(at),
            kind: HostEventKind::Reset(top_host_api::ResetKind::Soft),
        })
        .unwrap();
    assert_eq!(chains(&session), before);
    assert!(run(&mut session).is_none());
    assert!(session.system.next_md_tick().edge < at.edge);
    let waiting = chains(&session);
    assert_eq!(waiting.segment, before.segment);
    assert!(waiting.revision > before.revision);
    assert!(run(&mut session).is_none());
    assert!(session.system.next_md_tick().edge > at.edge);
    let after = chains(&session);
    assert!(after.running && after.segment > before.segment);
    assert_eq!(after.cut, session.cut());
}

#[test]
fn a_drive_request_that_changes_nothing_keeps_running_chains() {
    use crate::mdcd::CdSwap::{Disc, Tray};
    let mut session = disc();
    session.md_set_transfer_chains(true).unwrap();
    assert!(run(&mut session).is_none());
    // One past the last disc leaves the drive empty.
    for (swap, changes) in [
        (Tray(false), false),
        (Tray(true), true),
        (Tray(true), false),
        (Disc(0), false),
        (Disc(1), true),
        (Disc(1), false),
        (Tray(false), true),
    ] {
        let before = chains(&session);
        session.apply_media_event(swap).unwrap();
        let after = chains(&session);
        assert_eq!(after != before, changes);
        assert_eq!(after.segment > before.segment, changes);
    }
}

#[test]
fn resets_and_disc_changes_restart_running_chains_only() {
    let query = fixture::vram_chains();
    let mut session = disc();
    session.md_set_transfer_chains(true).unwrap();
    let changes: [fn(&mut Session); 3] = [
        |session| session.reset(top_host_api::ResetKind::Soft).unwrap(),
        |session| {
            session
                .apply_media_event(crate::mdcd::CdSwap::Tray(true))
                .unwrap();
        },
        // One past the last disc leaves the drive empty.
        |session| {
            let empty = crate::mdcd::CdSwap::Disc(1);
            session.apply_media_event(empty).unwrap();
        },
    ];
    for change in changes {
        assert!(run(&mut session).is_none());
        let before = chains(&session);
        assert!(before.running && before.revision > 0);
        change(&mut session);
        let after = chains(&session);
        assert!(after.running && after.segment > before.segment);
        assert_eq!((after.cut, after.revision), (session.cut(), 0));
    }
    session.md_set_transfer_chains(false).unwrap();
    let frozen = chains(&session);
    for change in changes {
        change(&mut session);
        assert_eq!(session.md_transfer_chains(&query).unwrap(), frozen);
    }
}
