// SPDX-License-Identifier: MPL-2.0
//! CDC provenance of a synthetic disc on the 32X CD board.

use super::*;
use crate::{SUB_68K, X32CD_PROFILE_KEY, mcd_cdc_fixture as fixture};
use alloc::vec;
use top_host_api::{CdlConfig, DebugError, MdProbeExt, Rule, RuleSelector, TraceCpuMask};

type Session = NativeSession<S32xCd>;

/// Both SH-2s run from power-on. They idle here because their stores would
/// fill the overlay journal, which the 68000 side needs.
fn idle_adapter() -> S32xFirmware {
    let mut master = Box::new([0; 2048]);
    let mut slave = Box::new([0; 1024]);
    // Reset PC and SP, then BRA to itself and NOP.
    let boot = [0, 0, 0, 8, 6, 3, 0xff, 0, 0xaf, 0xfe, 0, 9];
    master[..boot.len()].copy_from_slice(&boot);
    slave[..boot.len()].copy_from_slice(&boot);
    S32xFirmware {
        overlay: Box::new([0; 256]),
        master,
        slave,
    }
}

fn disc() -> Session {
    let mut settings = MdSettings::default();
    settings.add_x32cd_options();
    settings.select(X32CD_PROFILE_KEY, "exact").unwrap();
    let firmware = S32xCdFirmware {
        cd: fixture::bios(),
        adapter: idle_adapter(),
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
    assert_eq!(session.md_cdc_provenance(), Err(DebugError::Unavailable));
    session.md_set_cdc_provenance(true).unwrap();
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
    fixture::check_generations(&view, &session.md_overlays().unwrap());

    session.md_set_cdc_provenance(true).unwrap();
    let fresh = session.md_cdc_provenance().unwrap();
    assert!(fresh.running && fresh.segment > view.segment);
    assert!(fresh.sectors.is_empty() && fresh.transfers.is_empty());
    session.set_integrity_mode(true).unwrap();
    assert_eq!(session.md_cdc_provenance(), Err(DebugError::Refused));
    assert_eq!(
        session.md_set_cdc_provenance(true),
        Err(DebugError::Refused)
    );
}
