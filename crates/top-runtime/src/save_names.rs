// SPDX-License-Identifier: MPL-2.0
//! The file names of the save media that a family declares (ADR-0070 §2.3).
//!
//! These names are on players' disks, so a form here never changes. `<K>` is the
//! key of the declaration and `<x>` its extension.
//!
//! | Owner | Name |
//! | --- | --- |
//! | Console | `<slug>-<K>-<console>.<x>` |
//! | Content, the first raw row of a role | `<slug>-<64 hex>.<x>` |
//! | Content, further raw rows | `<slug>-<64 hex>-<K>.<x>` |
//! | Content, writes over a supplied image | `<slug>-<role>-<64 hex>.topw` |
//! | Unit | `<slug>-<K>-<32 hex>.<x>` |
//! | Clock beside any of them | the same stem, `.rtc` |
//!
//! # Rules
//!
//! 1. The digest is that of the medium with the save, not of the entry that
//!    started. So one cartridge has one file in every slot, and the number of a
//!    second place ("cartridge.2") is in no name. A second raw row in such a
//!    place has to take the key of the same part in the first one. No family has
//!    one yet, and `check_saves` refuses it until then.
//! 2. A row that is added to a list goes behind the others of its role: the
//!    first one has a name of its own form.
//! 3. Two copies of one cartridge have one name. The copy of a second seat gets
//!    its own from `.seat2` (ADR-0070 §2.7), which is not here yet.
//! 4. The families before ADR-0070 keep their names, which are not made here.
//!    [`is_slug`] refuses the beginnings that they use.

use std::io;

use sha2::{Digest, Sha256};
use top_host_api::{
    DevicePath, SaveDecl,
    saves::{ClockPart, SaveForm, SaveOwner, SaveSize},
};
use top_session::save_set::UnitTag;

use crate::content_key::hex;

/// How the names of the older families begin. Their Game Boy files begin with 64
/// digits and their Mega Drive files with the title of the game.
const OLDER: [&str; 21] = [
    "a7800", "atari", "fds", "gba", "gg", "jag", "lynx", "mega", "mobile", "neogeo", "nes", "ngcd",
    "ngp", "pce", "pcfx", "sc", "sega", "sg", "sms", "snes", "tdo",
];

/// Whose copy of a medium it is.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Holder<'a> {
    /// Which physical console, as the family's `console` answers.
    Console(&'a str),
    /// The digest of the content that the save goes with.
    Content([u8; 32]),
    /// The id of the unit.
    Unit([u8; 16]),
}

/// The files of one medium, in the folder of saves.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SaveFiles {
    /// `None` for a clock without a memory.
    pub memory: Option<String>,
    /// The clock part, when it is beside the memory.
    pub clock: Option<String>,
}

/// Why there is no name.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NoName {
    Slug,
    /// No such row, or the row is not sound.
    Declaration,
    /// The holder is not of the kind that the declaration names.
    Holder,
    /// The key of the console is empty, or has a character other than a-z, 0-9
    /// and '-'.
    Console,
}

/// The files of the medium that row `decl` of a family's list declares.
///
/// # Errors
/// Refuses a slug, a row or a holder that cannot stand in a name. The rules
/// between the rows are [`check_saves`](crate::family::check_saves).
pub fn save_files(
    slug: &str,
    decls: &[SaveDecl],
    decl: usize,
    holder: Holder<'_>,
) -> Result<SaveFiles, NoName> {
    if !is_slug(slug) {
        return Err(NoName::Slug);
    }
    let row = decls.get(decl).ok_or(NoName::Declaration)?;
    row.validate().map_err(|_| NoName::Declaration)?;
    let key = row.key;
    let (stem, extension) = match (row.owner, holder) {
        (SaveOwner::Console, Holder::Console(console)) => {
            let sound = !console.is_empty()
                && console
                    .bytes()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-');
            if !sound {
                return Err(NoName::Console);
            }
            (format!("{slug}-{key}-{console}"), row.extension)
        }
        (SaveOwner::Unit, Holder::Unit(id)) => (hex(&format!("{slug}-{key}-"), &id), row.extension),
        (SaveOwner::Content { role }, Holder::Content(digest)) => {
            if row.form == SaveForm::Raw {
                let mut stem = hex(&format!("{slug}-"), &digest);
                let first = !decls[..decl]
                    .iter()
                    .any(|other| other.owner == row.owner && other.form == SaveForm::Raw);
                if !first {
                    stem.push('-');
                    stem.push_str(key);
                }
                (stem, row.extension)
            } else {
                (hex(&format!("{slug}-{}-", kind(role)), &digest), "topw")
            }
        }
        _ => return Err(NoName::Holder),
    };
    Ok(SaveFiles {
        clock: (row.clock == ClockPart::Beside).then(|| format!("{stem}.rtc")),
        memory: (row.size != SaveSize::Fixed(0)).then(|| format!("{stem}.{extension}")),
    })
}

/// The id of the card that a socket holds when the player has chosen nothing
/// (ADR-0070 U6): the first 16 bytes of the SHA-256 of these bytes, in order:
///
/// 1. `topemu/unit-default/v1` and one zero byte;
/// 2. `slug`: its length in bytes as a big-endian `u64`, then its UTF-8 bytes
///    (`text` of ADR-0066 K3);
/// 3. `key`, in the same form;
/// 4. the port as a big-endian `u32`;
/// 5. the three socket numbers, one byte each.
///
/// The id is part of a file name, so none of this can change.
#[must_use]
pub fn default_unit(slug: &str, key: &str, at: DevicePath) -> [u8; 16] {
    let mut hash = texts(b"topemu/unit-default/v1\0", slug, key);
    hash.update(at.port.to_be_bytes());
    hash.update(at.sockets);
    let digest = hash.finalize();
    std::array::from_fn(|at| digest[at])
}

/// The id of a new unit.
///
/// # Errors
/// Reports a host without random numbers.
pub fn new_unit() -> io::Result<[u8; 16]> {
    let mut id = [0; 16];
    getrandom::fill(&mut id).map_err(|error| io::Error::other(error.to_string()))?;
    Ok(id)
}

/// What machines, states and movies know a unit by (ADR-0070 U5).
#[must_use]
pub fn unit_tag(slug: &str, key: &str, id: [u8; 16]) -> UnitTag {
    let mut hash = texts(b"topemu/unit/v1\0", slug, key);
    hash.update(id);
    hash.finalize().into()
}

fn texts(domain: &[u8], slug: &str, key: &str) -> Sha256 {
    let mut hash = Sha256::new();
    hash.update(domain);
    for text in [slug, key] {
        hash.update((text.len() as u64).to_be_bytes());
        hash.update(text);
    }
    hash
}

/// Whether the names of a family can begin so: 1 to 12 of a-z and 0-9 with a
/// letter among them, and not the beginning of an older family's names.
#[must_use]
pub fn is_slug(slug: &str) -> bool {
    slug.len() <= 12
        && slug.bytes().any(|c| c.is_ascii_lowercase())
        && slug
            .bytes()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
        && !OLDER.contains(&slug)
}

/// A role without the number of a second place: "cartridge" for "cartridge.2".
pub(crate) fn kind(role: &str) -> &str {
    role.split_once('.').map_or(role, |(kind, _)| kind)
}

#[cfg(test)]
mod tests {
    use top_host_api::saves::FirstImage;

    use super::*;

    const CONSOLE: SaveDecl = SaveDecl {
        key: "eeprom",
        label: "Console memory",
        owner: SaveOwner::Console,
        size: SaveSize::Fixed(0x400),
        form: SaveForm::Raw,
        clock: ClockPart::None,
        extension: "eep",
        first: FirstImage::Generated,
    };
    const CARTRIDGE: SaveDecl = SaveDecl {
        key: "cartridge",
        owner: SaveOwner::Content { role: "cartridge" },
        size: SaveSize::ByContent { most: 0x8_0000 },
        clock: ClockPart::Beside,
        extension: "sav",
        first: FirstImage::Fill(0xff),
        ..CONSOLE
    };
    const LIST: [SaveDecl; 8] = [
        CONSOLE,
        CARTRIDGE,
        SaveDecl {
            key: "chip",
            clock: ClockPart::None,
            extension: "eep",
            ..CARTRIDGE
        },
        SaveDecl {
            key: "second",
            owner: SaveOwner::Content {
                role: "cartridge.2",
            },
            ..CARTRIDGE
        },
        SaveDecl {
            key: "floppy",
            owner: SaveOwner::Content { role: "floppy" },
            form: SaveForm::Family,
            clock: ClockPart::None,
            ..CARTRIDGE
        },
        SaveDecl {
            key: "second-floppy",
            owner: SaveOwner::Content { role: "floppy.2" },
            form: SaveForm::Family,
            clock: ClockPart::None,
            ..CARTRIDGE
        },
        SaveDecl {
            key: "card",
            owner: SaveOwner::Unit,
            extension: "card",
            ..CONSOLE
        },
        SaveDecl {
            key: "clock",
            size: SaveSize::Fixed(0),
            clock: ClockPart::Beside,
            ..CONSOLE
        },
    ];

    #[test]
    fn the_id_of_a_default_card_never_changes() {
        for (slug, key, port, id) in [
            ("n1", "card", 2, "02b50feff0b7a0842b9651193808ea47"),
            (
                "n64",
                "controller-pak",
                0,
                "2f35c9b35a2b4aff5541b3b26ccaf644",
            ),
        ] {
            let sockets = [1, 0, 0];
            assert_eq!(
                hex("", &default_unit(slug, key, DevicePath { port, sockets })),
                id,
            );
        }
    }

    #[test]
    fn each_owner_has_its_form_of_name() {
        crate::family::check_saves("vb", &LIST).unwrap();
        let digest = "ab".repeat(32);
        let content = Holder::Content([0xab; 32]);
        for (decl, holder, memory, clock) in [
            (0, Holder::Console("eu-pal"), "vb-eeprom-eu-pal.eep", ""),
            (1, content, "vb-@.sav", "vb-@.rtc"),
            (2, content, "vb-@-chip.eep", ""),
            // The same cartridge in the second slot.
            (3, content, "vb-@.sav", "vb-@.rtc"),
            (4, content, "vb-floppy-@.topw", ""),
            (5, content, "vb-floppy-@.topw", ""),
            (
                6,
                Holder::Unit([0x0c; 16]),
                "vb-card-0c0c0c0c0c0c0c0c0c0c0c0c0c0c0c0c.card",
                "",
            ),
            (7, Holder::Console("one"), "", "vb-clock-one.rtc"),
        ] {
            let name = |name: &str| (!name.is_empty()).then(|| name.replace('@', &digest));
            assert_eq!(
                save_files("vb", &LIST, decl, holder),
                Ok(SaveFiles {
                    memory: name(memory),
                    clock: name(clock),
                }),
                "row {decl}"
            );
        }
    }

    #[test]
    fn a_name_that_could_be_another_medium_is_refused() {
        let console = |slug, key| save_files(slug, &LIST, 0, Holder::Console(key));
        assert_eq!(console("snes", "one"), Err(NoName::Slug));
        for key in ["", "One", "one.two", "../one", "one two"] {
            assert_eq!(console("vb", key), Err(NoName::Console), "{key:?}");
        }
        let unit = Holder::Unit([0; 16]);
        assert_eq!(save_files("vb", &LIST, 0, unit), Err(NoName::Holder));
        assert_eq!(save_files("vb", &LIST, 1, unit), Err(NoName::Holder));
        assert_eq!(save_files("vb", &LIST, 8, unit), Err(NoName::Declaration));
        let broken = [SaveDecl {
            extension: "topw",
            ..CONSOLE
        }];
        assert_eq!(
            save_files("vb", &broken, 0, Holder::Console("one")),
            Err(NoName::Declaration)
        );
    }

    /// One name of each older family (ADR-0070 §3.2). None can be made here.
    #[test]
    fn no_new_name_begins_like_an_older_one() {
        for old in [
            "a7800-hsc-ntsc.ram",
            "atari-2600-savekey.eeprom",
            "fds-0.fdsd",
            "gba-0-s0-sram32k.sav",
            "gg-0-sega-32k.srm",
            "jag-cd-butch2-eeprom.srm",
            "lynx-0.e2p",
            "mega-cd-usa.brm",
            "mobile-adapter-gb-blue.sav",
            "neogeo",
            "nes-0.sav",
            "ngcd-front-jp.srm",
            "ngp-saves",
            "pce-memory-base-128.srm",
            "pcfx-internal.bkp",
            "sc-0.srm",
            "sega-pac-japan.bram",
            "sg-0.srm",
            "sms-0-codemasters-8k.srm",
            "snes-0-m2-8192b.srm",
            "tdo-fz1-usa.nvram",
        ] {
            let start = old.split('-').next().unwrap();
            assert!(!is_slug(start), "{old}");
        }
        // Game Boy: a digest first.
        assert!(!is_slug(&"ab".repeat(32)));
        for slug in ["", "64", "VB", "v-b", "v.b", "abcdefghijklm"] {
            assert!(!is_slug(slug), "{slug:?}");
        }
        for slug in ["wswan", "psx", "n64", "cd32", "gamecom", "abcdefghijkl"] {
            assert!(is_slug(slug), "{slug}");
        }
    }
}
