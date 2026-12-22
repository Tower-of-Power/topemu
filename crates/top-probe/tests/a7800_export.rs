// SPDX-License-Identifier: MPL-2.0
use std::collections::BTreeMap;

use top_probe::{
    a2600::{CDL_CODE, CDL_DATA_READ, CDL_OPERAND},
    a7800::{A7800Symbols, MariaData, MariaRecord, export_dasm},
};

#[test]
fn export_preserves_physical_order_across_banks_and_labels_maria_data() {
    // Two physical banks share a SALLY window, then a fixed segment holds
    // a DLL entry, one DL object and its terminator.
    let image = [
        0xd0, 0xfe, 0xea, 0xea, 0xa9, 0x10, 0x60, 0xff, 0x83, 0xc0, 0x03, 0x00, 0x1f, 0x90, 0x20,
        0x00, 0x00,
    ];
    let mut flags = [0; 17];
    flags[..2].copy_from_slice(&[CDL_CODE, CDL_OPERAND]);
    flags[4..7].copy_from_slice(&[CDL_CODE, CDL_OPERAND, CDL_CODE]);
    flags[8..].fill(CDL_DATA_READ);
    flags[13] |= CDL_CODE; // A DLL/DL record wins over conflicting CPU usage.
    let opcodes = BTreeMap::from([(0, 0x8000), (4, 0x8000), (6, 0x8002)]);
    let maria = BTreeMap::from([
        (
            8,
            MariaData {
                address: 0xc000,
                kind: MariaRecord::Dll,
            },
        ),
        (
            11,
            MariaData {
                address: 0xc003,
                kind: MariaRecord::ShortHeader,
            },
        ),
        (
            15,
            MariaData {
                address: 0xc007,
                kind: MariaRecord::Terminator,
            },
        ),
    ]);
    let mut symbols = A7800Symbols::default();
    symbols
        .add_dasm(
            "synthetic.sym",
            "--- Symbol List\nLoop 8000\nReturnPoint 8002\n--- End of Symbol List.\n",
            None,
        )
        .unwrap();
    let export = export_dasm(&image, &flags, &opcodes, &maria, &symbols).unwrap();
    assert_eq!(
        (export.code_bytes, export.data_bytes, export.unseen_bytes),
        (5, 9, 3)
    );
    assert_eq!(export.source.matches("rorg $8000").count(), 2);
    assert!(export.source.contains("bne Code0_8000"));
    assert!(export.source.contains("ReturnPoint\n        rts"));
    assert!(
        export
            .source
            .contains("MariaDll_000008\n        ; DLL at $C000, DL $C003, 4 scanlines")
    );
    assert!(export.source.contains("MariaDl_00000B\n"));
    assert!(export.source.contains(".byte $00,$1F,$90,$20"));
    assert!(
        export
            .source
            .contains("MariaDl_00000F\n        ; DL terminator")
    );
}

#[test]
fn incomplete_instruction_and_unobserved_bytes_stay_data() {
    let image = [0xa9, 0x23, 0xea];
    let export = export_dasm(
        &image,
        &[CDL_CODE, 0, 0],
        &BTreeMap::from([(0, 0xffff)]),
        &BTreeMap::new(),
        &A7800Symbols::default(),
    )
    .unwrap();
    assert_eq!((export.code_bytes, export.unseen_bytes), (0, 2));
    assert!(export.source.contains(".byte $A9"));
    assert!(export.source.contains(".byte $23,$EA"));
}
