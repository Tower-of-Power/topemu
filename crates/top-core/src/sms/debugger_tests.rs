// SPDX-License-Identifier: MPL-2.0
use super::{Sms, SmsBoard, SmsDebugExt, SmsExt, System, owner::KEY, tests::hash};

#[test]
fn snapshot_preserves_flags_and_both_latches() {
    for board in [SmsBoard::Sms2ExportNtsc, SmsBoard::GameGear3155378Ntsc] {
        let mut system = System::<Sms>::sms_direct_boot(
            board,
            [0x76].as_slice().into(),
            core::num::NonZeroU64::MIN,
        )
        .unwrap();
        system.access(&KEY).drive(|machine| {
            let vdp = machine.vdp.sega_mut();
            vdp.flag_collision();
            vdp.flag_overflow(9);
            vdp.write_data(0x5a);
            vdp.write_control(0xa6);
        });
        let before = hash(&mut system);
        for _ in 0..10 {
            let v = system.sms_debug_vdp();
            assert_eq!(v.status & 0x60, 0x60);
            assert_eq!(v.read_buffer, 0x5a);
            assert_eq!(v.address & 255, 0xa6);
            assert!(v.second_command_byte);
            assert_eq!(v.cram.len(), if board.is_gg() { 64 } else { 32 });
            assert_eq!(system.sms_debug_byte(0), 0x76);
            assert_eq!(hash(&mut system), before);
        }
    }
}
