// SPDX-License-Identifier: MPL-2.0
//! Tag, version and layout hash of every chunk a 3DO savestate carries.

#[test]
fn chunk_layouts() {
    use top_arm::armv3::Arm60State;
    use top_clio::ClioState;
    use top_core::Composition;
    use top_dspp::DsppState;
    use top_machine_tdo::{
        ARM_CHUNK, ARM_VERSION, AUDIO_CHUNK, AUDIO_VERSION, BOARD_CHUNK, BOARD_VERSION,
        DRIVE_CHUNK, DRIVE_VERSION, MeiDriveState, PBUS_CHUNK, PBUS_VERSION, Tdo, TdoAudioState,
        TdoBoardState, TdoMachine, TdoPbusState, XBUS_CHUNK, XBUS_VERSION, XbusFabricState,
    };
    use top_madam::MadamState;
    use top_state::{Stateful, file};

    assert_eq!(Tdo::REFERENCE_DOMAIN, top_time::DomainId::Tdo);
    assert_eq!(
        (TdoMachine::CHUNK, TdoMachine::VERSION),
        (BOARD_CHUNK, BOARD_VERSION)
    );
    let chunks = [
        (BOARD_CHUNK, BOARD_VERSION, file::layout::<TdoBoardState>()),
        (ARM_CHUNK, ARM_VERSION, file::layout::<Arm60State>()),
        (
            top_madam::CHUNK,
            top_madam::VERSION,
            file::layout::<MadamState>(),
        ),
        (
            top_clio::CHUNK,
            top_clio::VERSION,
            file::layout::<ClioState>(),
        ),
        (
            top_dspp::CHUNK,
            top_dspp::VERSION,
            file::layout::<DsppState>(),
        ),
        (XBUS_CHUNK, XBUS_VERSION, file::layout::<XbusFabricState>()),
        (DRIVE_CHUNK, DRIVE_VERSION, file::layout::<MeiDriveState>()),
        (PBUS_CHUNK, PBUS_VERSION, file::layout::<TdoPbusState>()),
        (AUDIO_CHUNK, AUDIO_VERSION, file::layout::<TdoAudioState>()),
    ];
    assert_eq!(
        chunks,
        [
            (*b"TDOB", 2, 0x193e_2f31_8fe2_d0c3),
            (*b"ARM6", 1, 0x7b88_2cf7_8d4f_c8ee),
            (*b"MADA", 9, 0x91d3_10ab_2fb0_a5ac),
            (*b"CLIO", 2, 0x032c_bd80_c1f7_56b2),
            (*b"DSPP", 1, 0x369f_b4a1_f2fa_564b),
            (*b"TXBS", 2, 0xdf34_da47_0354_c4ad),
            (*b"TDRV", 3, 0x3692_cd71_61a6_ce09),
            (*b"TPBS", 2, 0x7da4_2e00_204b_0185),
            (*b"TAUD", 1, 0x17e8_ffe5_7231_fdf9),
        ]
    );
}
