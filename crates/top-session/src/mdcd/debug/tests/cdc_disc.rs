// SPDX-License-Identifier: MPL-2.0
//! CDC provenance of a synthetic disc on the Mega CD board.

use super::*;
use crate::{MdSettings, mcd_cdc_fixture as fixture};
use top_host_api::{CdlConfig, MdCdcProvenance, MdProbeExt, TraceCpuMask};

type Session = NativeSession<MdCd>;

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

#[test]
fn every_strobe_names_its_disc_bytes_and_leaves_the_machine_alone() {
    let mut plain = disc();
    let mut direct = disc();
    let mut split = disc();
    direct.md_set_cdc_provenance(true).unwrap();
    split.md_set_cdc_provenance(true).unwrap();
    // The breakpoint makes the session repeat the field from a checkpoint.
    drain(&mut split);
    let before = history(&split);
    assert_eq!(before.cut, split.cut());
    assert!(before.transfers.is_empty() && before.sectors.len() >= 2);
    for session in [&mut plain, &mut direct, &mut split] {
        finish(session);
    }
    let view = check(&direct);
    assert!(view.running && view.overlays.is_none() && view.generations.is_empty());
    assert_eq!(view, history(&split));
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
    let state = session.save_slot("power on").unwrap();
    session.md_set_cdc_provenance(true).unwrap();
    finish(&mut session);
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
fn integrity_mode_refuses_and_discards_the_history() {
    let mut session = disc();
    session.md_set_cdc_provenance(true).unwrap();
    assert!(run(&mut session).is_none());
    session.set_integrity_mode(true).unwrap();
    assert_eq!(session.md_cdc_provenance(), Err(DebugError::Refused));
    for enabled in [true, false] {
        assert_eq!(
            session.md_set_cdc_provenance(enabled),
            Err(DebugError::Refused)
        );
    }
    session.set_integrity_mode(false).unwrap();
    assert_eq!(session.md_cdc_provenance(), Err(DebugError::Unavailable));
}
