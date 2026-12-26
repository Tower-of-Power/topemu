// SPDX-License-Identifier: MPL-2.0
//! SG/SC board evidence and compatibility exceptions under ADR-0015 A-SG.
//! GB-800 identification is documented in `tablet.rs`. U-0530 tracks physical
//! board identity for the provisional entries. Each observation compares the
//! default board with the selected wiring unless it also names a family override.
//! prior discussion (reviewed revision 2ba9da31) reports the headless comparisons.
//! The build identifies the original failure sweep. The issue follow-ups
//! and the original prior discussion probe logs describe the separate recovery runs.
//! Follow-up observations for the hashes in each issue:
//! - archived source
//! - archived source
//! - archived source
//! - archived source

use super::{Board, BoardRequest, Exception, SgWiring, SweepEvidence};

const SWEEP_BUILD: &str = "7713c17f";
const RAM_DRIVER: &str = "S-SG-SYS: Program media and RAM decoding (single-source)";

pub(super) const SG: &[Exception] = &[
    Exception {
        sha256: [
            0x1a, 0x74, 0xc2, 0xa0, 0x2a, 0xdf, 0x19, 0x10, 0x4a, 0x31, 0x9a, 0x50, 0x7d, 0x88,
            0x18, 0x13, 0x37, 0xeb, 0x53, 0x14, 0xc5, 0x58, 0xd6, 0x69, 0x6d, 0xdc, 0xdd, 0xdf,
            0x24, 0x36, 0x81, 0xe9,
        ],
        board: BoardRequest::Supported(Board::sg(SgWiring::DahjeeA)),
        reference: "U-0530",
        wiring: "8 KiB cart RAM at $2000 with internal RAM retained",
        sweep: Some(SweepEvidence {
            issue: 563,
            observation: "Below the PCM threshold for 3,600 fields on linear. Dahjee A reached a peak of 1,626 in a 530-field retry.",
            build: SWEEP_BUILD,
            driver_reference: None,
        }),
    },
    Exception {
        sha256: [
            0x1b, 0xab, 0xf0, 0x46, 0x85, 0xc2, 0xc1, 0xc6, 0x1a, 0x1e, 0x7d, 0xa4, 0xb4, 0xfb,
            0x0c, 0x78, 0xae, 0xe0, 0xf1, 0x86, 0x9e, 0xf3, 0xc2, 0x61, 0xb4, 0x87, 0xbd, 0xdd,
            0xb4, 0x94, 0x1a, 0xc0,
        ],
        board: BoardRequest::Supported(Board::sg(SgWiring::DahjeeB)),
        reference: "U-0530",
        wiring: "8 KiB RAM mirrored at $C000",
        sweep: Some(SweepEvidence {
            issue: 562,
            observation: "No picture in 3,600 fields. First picture at field 151 with the selected wiring.",
            build: SWEEP_BUILD,
            driver_reference: None,
        }),
    },
    Exception {
        sha256: [
            0x24, 0xf2, 0x52, 0x36, 0xf7, 0x43, 0xb5, 0xaa, 0xb1, 0x0d, 0xba, 0x38, 0xb1, 0x82,
            0xe5, 0x20, 0x28, 0xe9, 0x9c, 0x00, 0x93, 0xf0, 0x04, 0x40, 0x6c, 0x69, 0x73, 0x51,
            0x0d, 0x2b, 0x08, 0x75,
        ],
        board: BoardRequest::Supported(Board::sg(SgWiring::DahjeeA)),
        reference: "U-0530",
        wiring: "8 KiB cart RAM at $2000 with internal RAM retained",
        sweep: Some(SweepEvidence {
            issue: 563,
            observation: "Below the PCM threshold for 3,600 fields on linear. Dahjee A reached a peak of 757 in a 530-field retry.",
            build: SWEEP_BUILD,
            driver_reference: None,
        }),
    },
    Exception {
        sha256: [
            0x2c, 0x01, 0xa3, 0x38, 0x3d, 0x55, 0xb2, 0x1b, 0xda, 0x93, 0x8a, 0xaa, 0xc7, 0x88,
            0x9c, 0xe6, 0xce, 0xee, 0xd2, 0xef, 0x46, 0x45, 0x25, 0x35, 0xf3, 0x0b, 0xa9, 0xd5,
            0x78, 0xcc, 0x54, 0xe1,
        ],
        board: BoardRequest::Supported(Board::sg(SgWiring::DahjeeA)),
        reference: "U-0530",
        wiring: "8 KiB cart RAM at $2000 with internal RAM retained",
        sweep: Some(SweepEvidence {
            issue: 563,
            observation: "Below the PCM threshold for 3,600 fields on linear. Dahjee A reached a peak of 885 in a 530-field retry.",
            build: SWEEP_BUILD,
            driver_reference: None,
        }),
    },
    Exception {
        sha256: [
            0x2f, 0x44, 0x3c, 0x61, 0xe9, 0xe6, 0xa5, 0x5d, 0xc6, 0x09, 0xde, 0x4c, 0x78, 0x9d,
            0xde, 0x4a, 0x92, 0x43, 0xec, 0x68, 0x17, 0xd0, 0xff, 0x4b, 0xfb, 0x7b, 0x67, 0x62,
            0xca, 0xbe, 0x4e, 0x98,
        ],
        board: BoardRequest::Supported(Board::sg(SgWiring::DahjeeB)),
        reference: "U-0530",
        wiring: "8 KiB RAM mirrored at $C000",
        sweep: Some(SweepEvidence {
            issue: 564,
            observation: "Stalled on the default board in the 3,600-field sweep. Dahjee B reached pad reads in a 540-field retry.",
            build: SWEEP_BUILD,
            driver_reference: None,
        }),
    },
    Exception {
        sha256: [
            0x30, 0x41, 0x7f, 0xcd, 0x41, 0x2a, 0xd2, 0x81, 0xcd, 0x6f, 0x72, 0xc7, 0x7e, 0xcc,
            0x10, 0x7b, 0x2c, 0x13, 0xc7, 0x19, 0xbf, 0xf2, 0xd0, 0x45, 0xdd, 0xe0, 0x5e, 0xa7,
            0x60, 0xc7, 0x57, 0xff,
        ],
        board: BoardRequest::Supported(Board::sg(SgWiring::DahjeeA)),
        reference: "U-0530",
        wiring: "8 KiB cart RAM at $2000 with internal RAM retained",
        sweep: Some(SweepEvidence {
            issue: 563,
            observation: "Below the PCM threshold for 3,600 fields on linear. Dahjee A reached a peak of 2,047 in a 530-field retry.",
            build: SWEEP_BUILD,
            driver_reference: None,
        }),
    },
    Exception {
        sha256: [
            0x30, 0x5a, 0xd1, 0xed, 0x2a, 0xa7, 0xb6, 0x92, 0x22, 0x4b, 0x2a, 0x0d, 0xc5, 0xb5,
            0x82, 0xae, 0x86, 0xe4, 0x79, 0x8c, 0xf4, 0x0c, 0x78, 0x6c, 0x1a, 0xb7, 0x3c, 0x48,
            0xef, 0xf5, 0x9b, 0x23,
        ],
        board: BoardRequest::Supported(Board::sg(SgWiring::Castle)),
        reference: "U-0530",
        wiring: "8 KiB cart RAM at $8000",
        sweep: Some(SweepEvidence {
            issue: 562,
            observation: "No picture in 3,600 fields. First picture at field 89 with the selected wiring.",
            build: SWEEP_BUILD,
            driver_reference: Some(RAM_DRIVER),
        }),
    },
    Exception {
        sha256: [
            0x31, 0x06, 0xc3, 0x2c, 0x31, 0xeb, 0x16, 0xd9, 0xa9, 0x53, 0x4b, 0x39, 0x75, 0xe2,
            0x04, 0xa0, 0x87, 0x6c, 0x58, 0x3f, 0x48, 0xd7, 0xa7, 0x35, 0xc3, 0x25, 0x71, 0x0f,
            0x03, 0xe3, 0x1f, 0x89,
        ],
        board: BoardRequest::Supported(Board::sg(SgWiring::DahjeeA)),
        reference: "U-0530",
        wiring: "8 KiB cart RAM at $2000 with internal RAM retained",
        sweep: Some(SweepEvidence {
            issue: 563,
            observation: "Below the PCM threshold for 3,600 fields on linear. Dahjee A reached a peak of 885 in a 530-field retry.",
            build: SWEEP_BUILD,
            driver_reference: None,
        }),
    },
    Exception {
        sha256: [
            0x3e, 0xff, 0x3d, 0x6f, 0x1f, 0x74, 0x04, 0x1f, 0x7b, 0x73, 0x24, 0x55, 0x79, 0x9d,
            0x09, 0x78, 0xab, 0x49, 0x72, 0x45, 0x52, 0xff, 0x29, 0x85, 0xf3, 0x4b, 0x76, 0x47,
            0x8c, 0xd9, 0x17, 0x21,
        ],
        board: BoardRequest::Supported(Board::sg(SgWiring::DahjeeB)),
        reference: "U-0530",
        wiring: "8 KiB RAM mirrored at $C000",
        sweep: Some(SweepEvidence {
            issue: 562,
            observation: "No picture in 3,600 fields. First picture at field 2 with the selected wiring.",
            build: SWEEP_BUILD,
            driver_reference: None,
        }),
    },
    Exception {
        sha256: [
            0x49, 0x0b, 0x01, 0xe1, 0x57, 0x17, 0x2c, 0xb0, 0x6a, 0x72, 0x34, 0xd2, 0x67, 0x5d,
            0xf2, 0x2f, 0xbd, 0x3d, 0xcc, 0xad, 0x3f, 0x7d, 0x23, 0xdb, 0x11, 0xdd, 0x5e, 0x73,
            0xa5, 0x65, 0x9c, 0x59,
        ],
        board: BoardRequest::Supported(Board::sg(SgWiring::DahjeeA)),
        reference: "U-0530",
        wiring: "8 KiB cart RAM at $2000 with internal RAM retained",
        sweep: Some(SweepEvidence {
            issue: 563,
            observation: "Below the PCM threshold for 3,600 fields on linear. Dahjee A reached a peak of 899 in a 530-field retry.",
            build: SWEEP_BUILD,
            driver_reference: None,
        }),
    },
    Exception {
        sha256: [
            0x95, 0x2c, 0x8e, 0x17, 0x88, 0x59, 0x0b, 0x1d, 0x09, 0xc2, 0x33, 0x68, 0xe1, 0x33,
            0xe7, 0x6d, 0x3d, 0xb5, 0x94, 0x44, 0x78, 0x7f, 0x1a, 0xfa, 0x90, 0xbe, 0x6a, 0xb0,
            0x75, 0x04, 0x97, 0x34,
        ],
        board: BoardRequest::Supported(Board::sg(SgWiring::DahjeeA)),
        reference: "U-0530",
        wiring: "8 KiB cart RAM at $2000 with internal RAM retained",
        sweep: Some(SweepEvidence {
            issue: 563,
            observation: "Below the PCM threshold for 3,600 fields on linear. Dahjee A reached a peak of 1,026 in a 530-field retry.",
            build: SWEEP_BUILD,
            driver_reference: None,
        }),
    },
    Exception {
        sha256: [
            0xae, 0x20, 0x56, 0x8a, 0x13, 0x01, 0x0c, 0x37, 0x73, 0x92, 0x8e, 0x50, 0x73, 0xfc,
            0x25, 0xa5, 0x20, 0x06, 0xae, 0x02, 0x42, 0x26, 0x3c, 0x7a, 0x31, 0x11, 0x8a, 0x4d,
            0x56, 0xfa, 0xd8, 0xda,
        ],
        board: BoardRequest::Supported(Board::sg(SgWiring::Othello)),
        reference: "U-0530",
        wiring: "2 KiB cart RAM mirrored at $8000",
        sweep: Some(SweepEvidence {
            issue: 562,
            observation: "No picture in 3,600 fields. First picture at field 47 with the selected wiring.",
            build: SWEEP_BUILD,
            driver_reference: Some(RAM_DRIVER),
        }),
    },
    Exception {
        sha256: [
            0xce, 0xcc, 0x06, 0x58, 0x95, 0x6c, 0xa4, 0x6d, 0xbc, 0x37, 0x15, 0x9a, 0x7c, 0xd2,
            0x9a, 0x12, 0xa1, 0x4b, 0x6c, 0xb7, 0xde, 0x91, 0xcc, 0xea, 0x03, 0x00, 0x0c, 0xbc,
            0x50, 0x34, 0xd0, 0xdc,
        ],
        board: BoardRequest::Supported(Board::sg(SgWiring::DahjeeA)),
        reference: "U-0530",
        wiring: "8 KiB cart RAM at $2000 with internal RAM retained",
        sweep: Some(SweepEvidence {
            issue: 564,
            observation: "Stalled on the default board in the 3,600-field sweep. Dahjee A reached pad reads and a PCM peak of 215 in a 780-field pad retry.",
            build: SWEEP_BUILD,
            driver_reference: None,
        }),
    },
    Exception {
        sha256: [
            0xdf, 0xcc, 0x8a, 0xc9, 0x1e, 0x6f, 0x80, 0x04, 0xb9, 0xcf, 0x3d, 0x78, 0xb3, 0x87,
            0x9f, 0xce, 0xe1, 0xf0, 0x71, 0xa9, 0x7d, 0xa0, 0x05, 0x78, 0xec, 0xd3, 0x89, 0xbf,
            0x1c, 0x95, 0x4c, 0x1d,
        ],
        board: BoardRequest::Supported(Board::sg(SgWiring::DahjeeA)),
        reference: "U-0530",
        wiring: "8 KiB cart RAM at $2000 with internal RAM retained",
        sweep: Some(SweepEvidence {
            issue: 561,
            observation: "Last non-black field 382 on linear. Non-black field at 3,600 and PCM peak 2,047 on Dahjee A.",
            build: SWEEP_BUILD,
            driver_reference: None,
        }),
    },
    Exception {
        sha256: [
            0xea, 0xd9, 0xe3, 0x4e, 0x1b, 0x4f, 0x3f, 0x02, 0x9f, 0x99, 0xdd, 0x04, 0x46, 0x64,
            0x10, 0x56, 0xe3, 0x0a, 0x28, 0x59, 0x6b, 0x30, 0x50, 0x0b, 0xcd, 0x51, 0x34, 0xac,
            0x5c, 0x96, 0x86, 0x33,
        ],
        board: BoardRequest::Supported(Board::sg(SgWiring::DahjeeA)),
        reference: "U-0530",
        wiring: "8 KiB cart RAM at $2000 with internal RAM retained",
        sweep: Some(SweepEvidence {
            issue: 563,
            observation: "Below the PCM threshold for 3,600 fields on linear. Dahjee A reached a peak of 885 in a 530-field retry.",
            build: SWEEP_BUILD,
            driver_reference: None,
        }),
    },
    Exception {
        sha256: [
            0xeb, 0x34, 0xe1, 0x7e, 0xd2, 0x2f, 0x0f, 0x23, 0xa1, 0x3b, 0x39, 0xb3, 0xc7, 0x8e,
            0xcd, 0x9f, 0xe6, 0x08, 0xd3, 0xf9, 0xeb, 0xd5, 0x5f, 0x02, 0x5d, 0x98, 0x12, 0xdf,
            0xbb, 0xbf, 0x3e, 0x2f,
        ],
        board: BoardRequest::Supported(Board::sg(SgWiring::DahjeeA)),
        reference: "U-0530",
        wiring: "8 KiB cart RAM at $2000 with internal RAM retained",
        sweep: Some(SweepEvidence {
            issue: 563,
            observation: "Below the PCM threshold for 3,600 fields on linear. Dahjee A reached a peak of 647 in a 530-field retry.",
            build: SWEEP_BUILD,
            driver_reference: None,
        }),
    },
    Exception {
        sha256: [
            0xf0, 0x71, 0xcd, 0xc3, 0x46, 0x73, 0xe4, 0x8d, 0xec, 0xf2, 0x86, 0x2f, 0x70, 0xe4,
            0x43, 0x55, 0x8d, 0x91, 0x6b, 0xac, 0x5e, 0x63, 0x55, 0x3e, 0x61, 0xd0, 0xdd, 0xa5,
            0x01, 0x01, 0x34, 0x2a,
        ],
        board: BoardRequest::Supported(Board::sg(SgWiring::DahjeeB)),
        reference: "U-0530",
        wiring: "8 KiB RAM mirrored at $C000",
        sweep: Some(SweepEvidence {
            issue: 564,
            observation: "Stalled on the default board in the 3,600-field sweep. Dahjee B reached pad reads in a 540-field retry.",
            build: SWEEP_BUILD,
            driver_reference: None,
        }),
    },
    Exception {
        sha256: [
            0xf1, 0x04, 0x16, 0xa6, 0x55, 0xb2, 0xde, 0x10, 0x1a, 0xd3, 0x24, 0x69, 0x58, 0x31,
            0x46, 0x8d, 0xe7, 0xd9, 0xae, 0x56, 0x90, 0xbd, 0xc1, 0x10, 0x6f, 0x72, 0xc0, 0xe7,
            0x8f, 0x3f, 0xd9, 0xfb,
        ],
        board: BoardRequest::Supported(Board::sg(SgWiring::DahjeeB)),
        reference: "U-0530",
        wiring: "8 KiB RAM mirrored at $C000",
        sweep: Some(SweepEvidence {
            issue: 562,
            observation: "No picture in 3,600 fields. First picture at field 26 with the selected wiring.",
            build: SWEEP_BUILD,
            driver_reference: None,
        }),
    },
    Exception {
        sha256: [
            0xf6, 0x04, 0xb1, 0x37, 0x46, 0x73, 0xb2, 0x8e, 0x28, 0x9e, 0xca, 0xcb, 0x85, 0x51,
            0x4c, 0x6b, 0x33, 0xa7, 0x51, 0x6b, 0x82, 0xc8, 0xf5, 0x3c, 0x2e, 0xc9, 0x79, 0xea,
            0xda, 0x50, 0x5a, 0x60,
        ],
        board: BoardRequest::Supported(Board::sg(SgWiring::DahjeeB)),
        reference: "U-0530",
        wiring: "8 KiB RAM mirrored at $C000",
        sweep: Some(SweepEvidence {
            issue: 562,
            observation: "No picture in 3,600 fields. First picture at field 21 with the selected wiring.",
            build: SWEEP_BUILD,
            driver_reference: None,
        }),
    },
    // Board evidence, not a recovery observation. See tablet.rs references 1, 4–6.
    Exception {
        sha256: [
            0xfd, 0x29, 0x91, 0xf6, 0xc0, 0xfd, 0x3e, 0x4c, 0xa4, 0x78, 0xed, 0x16, 0xb7, 0x3a,
            0xef, 0x25, 0x74, 0x6c, 0x94, 0x82, 0xc8, 0x89, 0x6f, 0xd3, 0xbc, 0x3a, 0xe7, 0x12,
            0xdc, 0x16, 0x6e, 0xe0,
        ],
        board: BoardRequest::Supported(Board::sg(SgWiring::Tablet)),
        reference: "GB-800",
        wiring: "8 KiB ROM and cartridge-connected Graphic Board",
        sweep: None,
    },
    // The Othello driver documents the original layout. Aliases on this Taiwanese board are open.
    Exception {
        sha256: [
            0xfe, 0x71, 0x15, 0x03, 0xf5, 0x2c, 0xb2, 0x72, 0x40, 0x74, 0x8d, 0x28, 0x8a, 0x5a,
            0x1e, 0xcc, 0x7e, 0x8e, 0x52, 0x09, 0x3d, 0x9e, 0xc9, 0xc7, 0x5c, 0x78, 0xe8, 0x07,
            0xa4, 0x4c, 0xdb, 0xd1,
        ],
        board: BoardRequest::Supported(Board::sg(SgWiring::Othello)),
        reference: "U-0530",
        wiring: "2 KiB cart RAM mirrored at $8000",
        sweep: Some(SweepEvidence {
            issue: 562,
            observation: "No picture in 3,600 fields. First picture at field 48 with the selected wiring.",
            build: SWEEP_BUILD,
            driver_reference: None,
        }),
    },
];

pub(super) const SC: &[Exception] = &[
    Exception {
        sha256: [
            0x39, 0x95, 0x8a, 0x17, 0x7a, 0xa1, 0x6a, 0xf1, 0x4d, 0xd3, 0x4f, 0x66, 0x5c, 0xce,
            0xc0, 0x86, 0x51, 0x6f, 0x2a, 0xdd, 0xa7, 0x5b, 0xc4, 0x27, 0xa5, 0x27, 0x73, 0xa6,
            0x8c, 0x74, 0xab, 0x1f,
        ],
        board: BoardRequest::Supported(Board::sg(SgWiring::BasicIIIA)),
        reference: "U-0530",
        wiring: "16 KiB cart RAM at $8000 with internal RAM retained",
        sweep: Some(SweepEvidence {
            issue: 564,
            observation: "Stalled on the default board in the 3,600-field sweep. BASIC III A showed first picture at field 168 and reached keyboard polling.",
            build: SWEEP_BUILD,
            driver_reference: None,
        }),
    },
    Exception {
        sha256: [
            0x48, 0x44, 0xec, 0x1e, 0x0f, 0x6d, 0x56, 0x11, 0xcf, 0x76, 0x42, 0x2d, 0x31, 0xae,
            0x6f, 0xfd, 0x00, 0x77, 0x6b, 0x8f, 0xd2, 0x88, 0x4b, 0x6c, 0x79, 0x7e, 0xf7, 0xd8,
            0x7b, 0x33, 0x0e, 0x85,
        ],
        board: BoardRequest::Supported(Board::sg(SgWiring::BasicIIIA)),
        reference: "U-0530",
        wiring: "16 KiB cart RAM at $8000 with internal RAM retained",
        sweep: Some(SweepEvidence {
            issue: 562,
            observation: "No picture in 3,600 fields. Explicit SC plus BASIC III A showed first picture at field 66 and polled the keyboard.",
            build: SWEEP_BUILD,
            driver_reference: None,
        }),
    },
    Exception {
        sha256: [
            0x5e, 0x6e, 0xed, 0x91, 0xbf, 0x00, 0x06, 0xfe, 0xa6, 0x0c, 0x09, 0x93, 0xd8, 0x27,
            0x01, 0x50, 0x19, 0x6c, 0xd2, 0x6a, 0xa0, 0xe5, 0xe7, 0x3e, 0xb5, 0xa0, 0x45, 0x55,
            0x60, 0xee, 0xb2, 0xc4,
        ],
        board: BoardRequest::Supported(Board::sg(SgWiring::BasicIIIB)),
        reference: "U-0530",
        wiring: "32 KiB cart RAM at $8000 with internal RAM disabled",
        sweep: Some(SweepEvidence {
            issue: 562,
            observation: "No picture in 3,600 fields. First picture at field 261 with the selected wiring.",
            build: SWEEP_BUILD,
            driver_reference: None,
        }),
    },
    Exception {
        sha256: [
            0x7a, 0xf3, 0xc4, 0x0a, 0x97, 0x6c, 0xa2, 0xc1, 0xe9, 0x6c, 0xde, 0xf6, 0x0e, 0x5b,
            0x2f, 0x71, 0x9a, 0x04, 0x60, 0x32, 0x89, 0xfd, 0x08, 0xc7, 0x07, 0x97, 0x17, 0xf8,
            0x42, 0x7e, 0xa3, 0xe8,
        ],
        board: BoardRequest::Supported(Board::sg(SgWiring::BasicIIIB)),
        reference: "U-0530",
        wiring: "32 KiB cart RAM at $8000 with internal RAM disabled",
        sweep: Some(SweepEvidence {
            issue: 562,
            observation: "No picture in 3,600 fields. First picture at field 261 with the selected wiring.",
            build: SWEEP_BUILD,
            driver_reference: None,
        }),
    },
    Exception {
        sha256: [
            0x88, 0xad, 0x68, 0x04, 0x03, 0xc3, 0xaa, 0x70, 0xc6, 0xfb, 0x47, 0x05, 0x75, 0x29,
            0x36, 0xbc, 0xf2, 0x0e, 0x74, 0x59, 0x89, 0xf4, 0x49, 0x2a, 0x1e, 0xf5, 0x79, 0x8a,
            0x3c, 0xd6, 0x40, 0x3f,
        ],
        board: BoardRequest::Supported(Board::sg(SgWiring::BasicIIIA)),
        reference: "U-0530",
        wiring: "16 KiB cart RAM at $8000 with internal RAM retained",
        sweep: Some(SweepEvidence {
            issue: 562,
            observation: "No picture in 3,600 fields. First picture at field 100 with the selected wiring.",
            build: SWEEP_BUILD,
            driver_reference: None,
        }),
    },
    Exception {
        sha256: [
            0x93, 0x18, 0xe7, 0x42, 0x91, 0xeb, 0x2b, 0xb1, 0x1a, 0xc0, 0xfb, 0xa6, 0x6d, 0x58,
            0xf6, 0x46, 0x1b, 0x73, 0xc1, 0xba, 0x24, 0x06, 0x49, 0xc6, 0x08, 0xf2, 0xa8, 0x43,
            0x13, 0x2d, 0x2d, 0x1e,
        ],
        board: BoardRequest::Supported(Board::sg(SgWiring::BasicIIIA)),
        reference: "U-0530",
        wiring: "16 KiB cart RAM at $8000 with internal RAM retained",
        sweep: Some(SweepEvidence {
            issue: 562,
            observation: "No picture in 3,600 fields. First picture at field 157 with the selected wiring.",
            build: SWEEP_BUILD,
            driver_reference: None,
        }),
    },
    Exception {
        sha256: [
            0xa4, 0xad, 0xca, 0x2a, 0x36, 0xcd, 0xa9, 0x36, 0xdc, 0x94, 0x75, 0xe4, 0xa5, 0xc0,
            0x8a, 0x9f, 0xea, 0xfa, 0x95, 0x7c, 0x83, 0xc7, 0xf5, 0x86, 0xd0, 0x40, 0x79, 0xdb,
            0xba, 0x76, 0xfb, 0xba,
        ],
        board: BoardRequest::Supported(Board::sg(SgWiring::BasicIIIA)),
        reference: "U-0530",
        wiring: "16 KiB cart RAM at $8000 with internal RAM retained",
        sweep: Some(SweepEvidence {
            issue: 562,
            observation: "No picture in 3,600 fields. First picture at field 158 with the selected wiring.",
            build: SWEEP_BUILD,
            driver_reference: None,
        }),
    },
];
