// SPDX-License-Identifier: MPL-2.0
use super::*;
use top_host_api::{SmsFaultKind, SmsProbeExt};

#[test]
fn a_pad_mirror_is_unclaimed_on_the_game_gear_and_answers_on_an_export_master_system() {
    // in a,($de); in a,($f2); jr to the start
    let program = [0xdb, 0xde, 0xdb, 0xf2, 0x18, 0xfa];
    for (board, expected) in [(GG, 1), (SMS, 0)] {
        let mut session = boot(board, &program, 1);
        session.set_sms_faults(true).unwrap();
        capture(&mut session, ExecutionPhase::Retained);
        let found = session.sms_faults_view().unwrap().found;
        assert_eq!(found.len(), expected);
        if let [found] = found[..] {
            assert_eq!(found.kind, SmsFaultKind::UnclaimedPortRead);
            assert_eq!((found.measured, found.pc), (0xde, Some(0)));
            assert!(found.count > 1);
        }
    }
}
