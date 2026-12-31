// SPDX-License-Identifier: MPL-2.0
//! CDC provenance and transfer chains of a synthetic disc on the 32X CD board.

use super::*;
use crate::{SUB_68K, X32CD_PROFILE_KEY, mcd_cdc_fixture as fixture};
use alloc::vec;
use top_host_api::{CdlConfig, DebugError, MdProbeExt, Rule, RuleSelector, TraceCpuMask};

type Session = NativeSession<S32xCd>;

fn disc() -> Session {
    let mut settings = MdSettings::default();
    settings.add_x32cd_options();
    settings.select(X32CD_PROFILE_KEY, "exact").unwrap();
    let firmware = S32xCdFirmware {
        cd: fixture::bios(),
        adapter: fixture::adapter(),
    };
    settings
        .load_x32cd_disc(firmware, vec![fixture::disc()], Some(0), NonZeroU64::MIN)
        .unwrap()
}

fn finish(session: &mut Session) {
    for _ in 0..fixture::FIELDS {
        assert_eq!(debug_frame(session), HostOutcome::FrameDone);
        if session.system.cd_prg_ram()[fixture::FLAG..][..2] == fixture::DONE {
            return;
        }
    }
    panic!("the guest never finished");
}

#[test]
fn disc_bytes_reach_each_store_with_their_generation() {
    let mut plain = disc();
    let mut session = disc();
    // Both start from one seek, which no transfer depends on.
    for _ in 0..fixture::SEEK_FIELDS {
        assert_eq!(debug_frame(&mut plain), HostOutcome::FrameDone);
    }
    let seek = plain.save_slot("seek").unwrap();
    session.load_slot(&seek).unwrap();
    assert_eq!(session.md_cdc_provenance(), Err(DebugError::Unavailable));
    session.md_set_cdc_provenance(true).unwrap();
    session.md_set_transfer_chains(true).unwrap();
    let files = session.md_disc_files(0).unwrap();
    let id = session
        .set_rule(Rule {
            source: SUB_68K,
            selector: RuleSelector::Instruction {
                pc: fixture::drain_pc(),
            },
        })
        .unwrap();
    let stop = (0..fixture::FIELDS).find_map(|_| match debug_frame(&mut session) {
        HostOutcome::FrameDone => None,
        HostOutcome::Stopped(reason) => Some(reason),
    });
    assert_eq!(stop.expect("two decoded sectors").stops[0].rule_id, id);
    session.clear_rule(id).unwrap();
    // Fetches by the Sub would push the DMA out of the bounded history.
    let cpus = TraceCpuMask::M68K;
    session.set_cdl_logging(Some(CdlConfig { cpus })).unwrap();
    finish(&mut session);
    finish(&mut plain);
    assert_eq!(
        plain.x32cd_state_hash().unwrap(),
        session.x32cd_state_hash().unwrap()
    );

    session.md_set_cdc_provenance(false).unwrap();
    let view = session.md_cdc_provenance().unwrap();
    assert!(!view.running);
    let system = &session.system;
    fixture::check_routes(&view, system.cd_prg_ram(), system.work_ram(), None);
    fixture::check_files(&view, &files);
    assert_eq!(session.md_disc_files(1), Err(DebugError::InvalidTarget));
    fixture::check_generations(&view, &session.md_overlays().unwrap());

    session.md_set_transfer_chains(false).unwrap();
    let query = fixture::vram_chains();
    let chains = session.md_transfer_chains(&query).unwrap();
    assert!(!chains.running);
    fixture::check_chains(&chains);

    session.md_set_cdc_provenance(true).unwrap();
    let fresh = session.md_cdc_provenance().unwrap();
    assert!(fresh.running && fresh.segment > view.segment);
    assert!(fresh.sectors.is_empty() && fresh.transfers.is_empty());
    session.set_integrity_mode(true).unwrap();
    assert_eq!(session.md_cdc_provenance(), Err(DebugError::Refused));
    assert_eq!(session.md_disc_files(0), Err(DebugError::Refused));
    assert_eq!(
        session.md_set_cdc_provenance(true),
        Err(DebugError::Refused)
    );
    assert_eq!(session.md_transfer_chains(&query), Err(DebugError::Refused));
    assert_eq!(
        session.md_set_transfer_chains(true),
        Err(DebugError::Refused)
    );
}

#[test]
fn a_drive_request_that_changes_nothing_keeps_running_chains() {
    type Request = fn(&mut Session);

    let query = fixture::vram_chains();
    let mut session = disc();
    session.md_set_transfer_chains(true).unwrap();
    let requests: [(Request, bool); 7] = [
        (|session| session.set_ejected(false).unwrap(), false),
        (|session| session.set_ejected(true).unwrap(), true),
        (|session| session.set_ejected(true).unwrap(), false),
        (|session| session.set_image_index(0).unwrap(), false),
        // One past the last disc leaves the drive empty.
        (|session| session.set_image_index(1).unwrap(), true),
        (|session| session.set_image_index(1).unwrap(), false),
        (|session| session.set_ejected(false).unwrap(), true),
    ];
    for (request, changes) in requests {
        let before = session.md_transfer_chains(&query).unwrap();
        request(&mut session);
        let after = session.md_transfer_chains(&query).unwrap();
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
        |session| session.set_ejected(true).unwrap(),
        // One past the last disc leaves the drive empty.
        |session| session.set_image_index(1).unwrap(),
    ];
    let mut segment = session.md_transfer_chains(&query).unwrap().segment;
    for change in changes {
        change(&mut session);
        let after = session.md_transfer_chains(&query).unwrap();
        assert!(after.running && after.segment > segment);
        segment = after.segment;
    }
    session.md_set_transfer_chains(false).unwrap();
    let frozen = session.md_transfer_chains(&query).unwrap();
    // The machine has not run, so the first reset is still pending.
    for change in &changes[1..] {
        change(&mut session);
        assert_eq!(session.md_transfer_chains(&query).unwrap(), frozen);
    }
}
