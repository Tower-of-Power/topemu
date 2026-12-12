// SPDX-License-Identifier: MPL-2.0
//! Optional exception lookup by normalized image SHA-1.

use sha1::{Digest, Sha1};

use crate::board::ProfileMatch;

use crate::{
    Board, Eeprom, Image, Lane, Mapper, ParallelKind, ParallelSave, Part, Provenance, Save,
    SaveGate, Wiring,
};

#[derive(Clone, Copy)]
enum ProfileSave {
    None,
    Unsupported,
    Serial(Part, Wiring),
    Parallel(ParallelSave),
}

#[derive(Clone, Copy)]
struct Profile {
    mapper: Mapper,
    save: ProfileSave,
    jcart: bool,
}

struct BoardProfileRow {
    sha1: [u8; 20],
    bytes: u32,
    profile: Option<Profile>,
}

#[allow(clippy::unreadable_literal)] // Generated from the documented CSV.
const ROWS: &[BoardProfileRow] = include!(concat!(env!("OUT_DIR"), "/board_profiles.rs"));

pub(super) fn lookup(image: &Image, ticks_per_ms: u32) -> ProfileMatch {
    lookup_in(ROWS, image, ticks_per_ms)
}

#[cfg(feature = "identify")]
pub(super) fn headerless_xband(bytes: &[u8]) -> bool {
    find(ROWS, Sha1::digest(bytes).into()).is_some_and(|row| {
        row.bytes as usize == bytes.len()
            && row
                .profile
                .is_some_and(|profile| profile.mapper == Mapper::Xband)
    })
}

fn lookup_in(rows: &[BoardProfileRow], image: &Image, ticks_per_ms: u32) -> ProfileMatch {
    let len = image.bytes().len();
    if !rows.iter().any(|row| row.bytes as usize == len) {
        return ProfileMatch::None;
    }
    let sha1 = <[u8; 20]>::from(Sha1::digest(image.bytes()));
    let Some(row) = find(rows, sha1).filter(|row| row.bytes as usize == len) else {
        return ProfileMatch::None;
    };
    let Some(profile) = row.profile else {
        return ProfileMatch::Unresolved;
    };
    ProfileMatch::Exception(profile.board(ticks_per_ms))
}

impl Profile {
    fn board(self, ticks_per_ms: u32) -> Board {
        let (save, provenance) = match self.save {
            ProfileSave::None => (Save::None, Provenance::Exception),
            ProfileSave::Unsupported => (Save::None, Provenance::SaveDisabled),
            ProfileSave::Serial(part, wiring) => (
                Save::Eeprom(Eeprom::new(part, wiring, 0, ticks_per_ms)),
                Provenance::Exception,
            ),
            ProfileSave::Parallel(save) => (Save::Parallel(save), Provenance::Exception),
        };
        Board {
            mapper: self.mapper,
            save,
            jcart: self.jcart,
            provenance,
            ..Board::linear(ticks_per_ms)
        }
    }
}

fn find(rows: &[BoardProfileRow], sha1: [u8; 20]) -> Option<&BoardProfileRow> {
    rows.binary_search_by_key(&sha1, |row| row.sha1)
        .ok()
        .map(|index| &rows[index])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Format, HeaderRule, ProfileReason, SelectionError};

    #[test]
    fn embedded_table_distinguishes_exceptions_disputes_and_references() {
        assert!(ROWS.windows(2).all(|rows| rows[0].sha1 < rows[1].sha1));
        // Hash identifiers from board-profiles.csv. The tests use no dumps.
        let nba_jam = [
            0x99, 0xc5, 0xbc, 0x57, 0xfd, 0xea, 0x7f, 0x9d, 0xf0, 0xcd, 0x8d, 0xec, 0x54, 0x16,
            0x0b, 0x16, 0x23, 0x42, 0x34, 0x4d,
        ];
        let college_slam = [
            0x0d, 0xbb, 0xe7, 0x40, 0xb1, 0x40, 0x77, 0xfe, 0x86, 0x48, 0x95, 0x5f, 0x7e, 0x17,
            0x96, 0x5e, 0xa2, 0x5f, 0x38, 0x2a,
        ];
        let fantastic_dizzy_chip = [
            0xb3, 0x20, 0x17, 0x4d, 0x3b, 0x43, 0xf3, 0x0b, 0x47, 0x78, 0x18, 0xa2, 0x7b, 0x4d,
            0xa3, 0x04, 0x62, 0xa5, 0x20, 0x03,
        ];
        assert!(matches!(
            find(ROWS, nba_jam).unwrap().profile,
            Some(Profile {
                save: ProfileSave::Serial(Part::X24c02, Wiring::Acclaim16),
                ..
            })
        ));
        assert!(find(ROWS, college_slam).unwrap().profile.is_none());
        assert!(find(ROWS, fantastic_dizzy_chip).is_none());
        // Re-check R2 on prior discussion: two-chip boards come only from explicit or
        // revision profiles, even where the CSV marks a chip `exception`.
        let sonic_knuckles_base = [
            0x88, 0xd6, 0x49, 0x9d, 0x87, 0x4d, 0xcb, 0x57, 0x21, 0xff, 0x58, 0xd7, 0x6f, 0xe1,
            0xb9, 0xaf, 0x81, 0x11, 0x92, 0xe3,
        ];
        assert!(find(ROWS, sonic_knuckles_base).is_none());
        assert!(ROWS.iter().all(|row| {
            row.profile
                .is_none_or(|profile| !matches!(profile.mapper, Mapper::LockOn { .. }))
        }));
    }

    #[test]
    fn xband_profile_selects_two_lane_retained_sram() {
        let sha1 = [
            0xf4, 0xd9, 0xc4, 0xe2, 0xb0, 0x9f, 0x1c, 0xb9, 0xba, 0x91, 0x37, 0xb5, 0xcd, 0xc4,
            0xf5, 0xe9, 0x2d, 0x8d, 0x8b, 0xd6,
        ];
        let row = find(ROWS, sha1).unwrap();
        let board = row.profile.unwrap().board(1000);
        assert_eq!(row.bytes, 0x8_0000);
        assert_eq!(board.mapper, Mapper::Xband);
        assert!(matches!(
            board.save,
            Save::Parallel(ParallelSave {
                kind: ParallelKind::Sram,
                start: 0x20_0000,
                end: 0x20_ffff,
                bytes: 0x1_0000,
                lane: Lane::Both,
                retained: true,
                gate: SaveGate::Always,
                ..
            })
        ));
    }

    #[test]
    fn mega_net_hash_selects_the_modem_board() {
        // Mega Net (Brazil) (Program), 256 KiB. A hash identifier only.
        let sha1 = [
            0x79, 0x69, 0xfe, 0x1b, 0x43, 0xd2, 0x9b, 0x65, 0xa1, 0xe2, 0x4e, 0x11, 0x8f, 0x4a,
            0x6f, 0xea, 0x27, 0x43, 0x7e, 0x9c,
        ];
        let row = find(ROWS, sha1).unwrap();
        assert_eq!(row.bytes, 0x4_0000);
        let board = row.profile.unwrap().board(1000);
        assert_eq!(board.mapper, Mapper::MegaNet);
        assert_eq!(board.save, Save::None);
        assert_eq!(board.provenance, Provenance::Exception);
    }

    #[test]
    fn accolade_parallel_eeprom_exceptions_load_with_saves_disabled() {
        // Summer Challenge, Winter Challenge revisions 0 and 1, and
        // Jack Nicklaus' Power Challenge Golf. These are hash identifiers.
        for sha1 in [
            [
                0x28, 0xd1, 0x8b, 0xa3, 0xd2, 0xac, 0x3f, 0x8f, 0xec, 0xe0, 0xbf, 0x65, 0x2e, 0x87,
                0xd4, 0x91, 0xc5, 0x65, 0xb8, 0xdf,
            ],
            [
                0xd2, 0xaf, 0xa7, 0x82, 0xf8, 0xd0, 0x5a, 0xfc, 0x0c, 0x3a, 0x3d, 0x66, 0x84, 0xbd,
                0x49, 0x66, 0x03, 0x47, 0x05, 0xc6,
            ],
            [
                0x6c, 0x94, 0x8c, 0x98, 0xbb, 0xf5, 0x2b, 0x84, 0x9f, 0xfa, 0x19, 0x20, 0xe1, 0x27,
                0xc7, 0x4a, 0xe0, 0x4d, 0x75, 0xd1,
            ],
            [
                0x8d, 0x7e, 0xdf, 0xe8, 0x7d, 0xa7, 0x32, 0xec, 0xd9, 0x82, 0x0a, 0x6a, 0xfb, 0xb9,
                0xc5, 0x70, 0x0c, 0xce, 0x43, 0xb2,
            ],
        ] {
            let profile = find(ROWS, sha1).unwrap().profile.unwrap();
            let board = profile.board(1000);
            assert_eq!(board.mapper, Mapper::Linear);
            assert_eq!(board.save, Save::None);
            assert_eq!(board.provenance, Provenance::SaveDisabled);
        }
    }

    #[test]
    fn normalized_digest_lookup_respects_profile_precedence() {
        let mut raw = [0; 0x200];
        raw[0x1b0..0x1bc].copy_from_slice(b"RA\xe8\x40\x00\x20\x00\x01\x00\x20\x00\x01");
        let image = Image::load(&raw, Format::Raw).unwrap();
        let mut row = BoardProfileRow {
            sha1: Sha1::digest(raw).into(),
            bytes: 0x200,
            profile: Some(Profile {
                mapper: Mapper::Linear,
                save: ProfileSave::Serial(Part::X24c02, Wiring::Acclaim16),
                jcart: false,
            }),
        };
        let select = |row: &BoardProfileRow, explicit, revision| {
            Board::select_with_lookup(&image, 1000, explicit, revision, |image, ms| {
                lookup_in(core::slice::from_ref(row), image, ms)
            })
        };
        let Ok(board) = select(&row, None, None) else {
            panic!("exception board was not selected");
        };
        assert_eq!(board.provenance, Provenance::Exception);
        assert_eq!(
            board.save,
            Save::Eeprom(Eeprom::new(Part::X24c02, Wiring::Acclaim16, 0, 1000))
        );
        row.profile.as_mut().unwrap().save = ProfileSave::Unsupported;
        assert!(matches!(select(&row, None, None), Ok(board)
            if board.provenance == Provenance::SaveDisabled && board.save == Save::None));
        let linear = Board::linear(1000);
        let explicit = Some(linear);
        let revision = Some(Board {
            mapper: Mapper::Ssf,
            ..linear
        });
        assert!(
            matches!(select(&row, explicit, revision), Ok(board) if board.provenance == Provenance::Explicit && board.mapper == Mapper::Linear)
        );
        assert!(
            matches!(select(&row, None, revision), Ok(board) if board.provenance == Provenance::Revision && board.mapper == Mapper::Ssf)
        );

        row.sha1[0] ^= 1;
        assert!(
            matches!(select(&row, None, None), Ok(board) if board.provenance == Provenance::HeaderDefault(HeaderRule::SegaEeprom))
        );
    }
    #[test]
    fn unresolved_catalog_hash_selects_the_same_board_as_no_table() {
        let cases = [[0; 0x200], {
            let mut header = [0; 0x200];
            header[0x1b0..0x1bc].copy_from_slice(b"RA\xe8\x40\x00\x20\x00\x01\x00\x20\x00\x01");
            header
        }];
        for raw in cases {
            let image = Image::load(&raw, Format::Raw).unwrap();
            let select = |rows| {
                Board::select_with_lookup(&image, 1000, None, None, |image, ms| {
                    lookup_in(rows, image, ms)
                })
            };
            let unresolved = [BoardProfileRow {
                sha1: Sha1::digest(raw).into(),
                bytes: 0x200,
                profile: None,
            }];
            let default = select(&[]).unwrap();
            let marked = select(&unresolved).unwrap();
            let rule = match default.provenance {
                Provenance::HeaderDefault(rule) => Some(rule),
                Provenance::PlainLinear => None,
                other => panic!("unexpected default {other:?}"),
            };
            assert_eq!(marked.provenance, Provenance::Unverified(rule));
            assert_eq!(marked.fingerprint(0), default.fingerprint(0));
            assert_eq!(
                Board {
                    provenance: default.provenance,
                    ..marked
                },
                default
            );
        }
    }

    #[test]
    fn unresolved_catalog_does_not_turn_a_missing_mapper_into_a_board() {
        let mut raw = [0; 0x200];
        raw[0x183..0x189].copy_from_slice(b"T-5740");
        let image = Image::load(&raw, Format::Raw).unwrap();
        let select = |lookup| Board::select_with_lookup(&image, 1000, None, None, |_, _| lookup);
        assert_eq!(
            select(ProfileMatch::None),
            Err(SelectionError::NeedsProfile(ProfileReason::SerialEeprom))
        );
        assert_eq!(
            select(ProfileMatch::Unresolved),
            Err(SelectionError::NeedsProfile(ProfileReason::KnownUnresolved))
        );
    }
}
