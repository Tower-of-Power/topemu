// SPDX-License-Identifier: MPL-2.0
//! CP System III cartridge, SIMM sockets and CD identities. Each 2 MiB
//! byte lane stays in its own region. A child changing installation medium
//! shares a search location with its parent and supplies its entire recipe.
//!
//! # Security cartridge
//! Each title has one pair of key words, shared by all its regions and
//! revisions. The pair is a property of the cartridge, like the hash of its
//! boot flash, so it stands beside the set. The function that uses it is in
//! `top-arcade-cps3/src/cartridge.rs`. No ROM bytes are stored here.
//! 2nd Impact runs on a cartridge that lost its key words: both are zero
//! and only instructions pass through the cipher.
//!
//! # References
//! - docs/research/cps3/README.md:180–225 (single-source).
//! - MAME ec9abd86c6c9029f67e9cf4908ef5426b78d3eab,
//!   src/mame/capcom/cps3.cpp:896–902 (keys), 2127 (cartridge FRAM),
//!   2424–2574 (chips in each socket), 4353–4445 (sets and titles). Names
//!   and hashes: `cps3/chips.rs`.
//! - `observed`: the boot flash of every set below gives the same reset pair
//!   with its key.

// One chip in each line.
#[rustfmt::skip]
mod chips;

use super::{ChdEntry, LoadOp, RegionId, RomEntry, RomFlags, RomRegion, RomSetDef, sha1};

/// What the security cartridge of a title does to its program.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Security {
    pub key: [u32; 2],
    /// The program SIMMs hold enciphered instructions and plain operands.
    pub plain_operands: bool,
}

/// One cartridge with its SIMM sockets.
#[derive(Debug)]
pub struct CartridgeSet {
    pub title: &'static str,
    pub security: Security,
    /// The cartridge has the FRAM of the early boards.
    pub fram: bool,
    /// Flash chips in each SIMM socket. A set with a disc starts with them
    /// blank, and the others give the bytes of every one.
    pub simms: [u8; 6],
    pub set: RomSetDef,
}

/// What all the sets of a title have in common.
struct Family {
    /// The set that names the archive of all the others.
    archive: &'static str,
    security: Security,
    fram: bool,
    simms: [u8; 6],
}

const RED_EARTH: Family = Family {
    archive: "redearth",
    security: Security {
        key: [0x9e30_0ab1, 0xa175_b82c],
        plain_operands: false,
    },
    fram: true,
    simms: [4, 0, 8, 8, 2, 0],
};

const NEW_GENERATION: Family = Family {
    archive: "sfiii",
    security: Security {
        key: [0xb5fe_053e, 0xfc03_925a],
        plain_operands: false,
    },
    fram: true,
    simms: [4, 0, 8, 8, 2, 0],
};

const SECOND_IMPACT: Family = Family {
    archive: "sfiii2",
    security: Security {
        key: [0, 0],
        plain_operands: true,
    },
    fram: false,
    simms: [4, 4, 8, 8, 8, 0],
};

const VENTURE: Family = Family {
    archive: "jojo",
    security: Security {
        key: [0x0220_3ee3, 0x0130_1972],
        plain_operands: false,
    },
    fram: false,
    simms: [4, 4, 8, 8, 2, 0],
};

const THIRD_STRIKE: Family = Family {
    archive: "sfiii3",
    security: Security {
        key: [0xa554_32b4, 0x0c12_9981],
        plain_operands: false,
    },
    fram: false,
    simms: [4, 4, 8, 8, 8, 8],
};

const BIZARRE_ADVENTURE: Family = Family {
    archive: "jojoba",
    security: Security {
        key: [0x2332_3ee3, 0x0302_1972],
        plain_operands: false,
    },
    fram: false,
    simms: [4, 4, 8, 8, 8, 0],
};

impl Family {
    const fn cartridge(&self, title: &'static str, set: RomSetDef) -> CartridgeSet {
        CartridgeSet {
            title,
            security: self.security,
            fram: self.fram,
            simms: self.simms,
            set,
        }
    }

    const fn set(&self, name: &'static str) -> RomSetDef {
        RomSetDef {
            archive_parent: if same(name, self.archive) {
                None
            } else {
                Some(self.archive)
            },
            ..RomSetDef::empty(name)
        }
    }
}

const fn same(a: &str, b: &str) -> bool {
    let (a, b) = (a.as_bytes(), b.as_bytes());
    let mut i = 0;
    while i < a.len() && i < b.len() && a[i] == b[i] {
        i += 1;
    }
    i == a.len() && i == b.len()
}

/// High byte is the physical slot, low byte its zero-based flash position.
#[must_use]
pub const fn simm(slot: u8, chip: u8) -> RegionId {
    RegionId::Other(u16::from_be_bytes([slot, chip]))
}

const fn part(region: RegionId, name: &'static str, crc32: u32, hash: &[u8; 40]) -> RomEntry {
    RomEntry {
        name,
        region,
        offset: 0,
        length: match region {
            RegionId::MainCpu => 0x8_0000,
            _ => 0x20_0000,
        },
        sha1: sha1(hash),
        crc32,
        op: LoadOp::Raw,
        flags: RomFlags::NONE,
    }
}

const fn regions<const N: usize>(parts: &[RomEntry; N]) -> [RomRegion; N] {
    let mut sockets = [RomRegion {
        id: RegionId::MainCpu,
        length: 0,
        erased: 0xff,
    }; N];
    let mut i = 0;
    while i < N {
        sockets[i].id = parts[i].region;
        sockets[i].length = parts[i].length;
        i += 1;
    }
    sockets
}

const fn joined<const N: usize>(tables: &[&[RomEntry]]) -> [RomEntry; N] {
    let mut all = [tables[0][0]; N];
    let (mut table, mut to) = (0, 0);
    while table < tables.len() {
        let mut from = 0;
        while from < tables[table].len() {
            all[to] = tables[table][from];
            from += 1;
            to += 1;
        }
        table += 1;
    }
    assert!(to == N);
    all
}

/// A set that installs its SIMMs from a disc.
const fn installed(
    family: &Family,
    name: &'static str,
    title: &'static str,
    boot: &'static [RomEntry; 1],
    disc: &'static [ChdEntry; 1],
) -> CartridgeSet {
    const BOOT: [RomRegion; 1] = [RomRegion {
        id: RegionId::MainCpu,
        length: 0x8_0000,
        erased: 0xff,
    }];
    let set = RomSetDef {
        regions: &BOOT,
        entries: boot,
        disks: disc,
        ..family.set(name)
    };
    family.cartridge(title, set)
}

/// A set that comes with the contents of its SIMMs.
macro_rules! programmed {
    ($family:ident, $name:literal, $title:literal, $boot:ident, $($table:ident),+) => {{
        const PARTS: [RomEntry; 1 $(+ chips::$table.len())+] =
            joined(&[&chips::$boot, $(&chips::$table),+]);
        const SOCKETS: [RomRegion; PARTS.len()] = regions(&PARTS);
        let set = RomSetDef {
            regions: &SOCKETS,
            entries: &PARTS,
            ..$family.set($name)
        };
        $family.cartridge($title, set)
    }};
}

/// Every cartridge of this catalogue. Of the sets that differ only in the disc
/// the newest stands first: an archive with another name is taken for it.
#[rustfmt::skip]
pub const CARTRIDGES: &[CartridgeSet] = &[
    installed(&RED_EARTH, "redearth", "Red Earth (Europe 961121, CD)", &chips::REDEARTH_EURO, &chips::CAP_WZD_5),
    installed(&RED_EARTH, "warzard", "Warzard (Japan 961121, CD)", &chips::WARZARD_JAPAN, &chips::CAP_WZD_5),
    programmed!(RED_EARTH, "redearthn", "Red Earth (Asia 961121, NoCD)", REDEARTH_ASIA_NOCD, RED_EARTH_961121, RED_EARTH_DATA),
    installed(&RED_EARTH, "redearthr1", "Red Earth (Europe 961023, CD)", &chips::REDEARTH_EURO, &chips::CAP_WZD_3),
    installed(&RED_EARTH, "warzardr1", "Warzard (Japan 961023, CD)", &chips::WARZARD_JAPAN, &chips::CAP_WZD_3),
    programmed!(RED_EARTH, "redearthnr1", "Red Earth (Asia 961023, NoCD)", REDEARTH_ASIA_NOCD, RED_EARTH_961023, RED_EARTH_DATA),

    installed(&NEW_GENERATION, "sfiii", "Street Fighter III: New Generation (Europe 970204, CD)", &chips::SFIII_EURO, &chips::CAP_SF3_3),
    installed(&NEW_GENERATION, "sfiiiu", "Street Fighter III: New Generation (USA 970204, CD)", &chips::SFIII_USA_B1, &chips::CAP_SF3_3),
    installed(&NEW_GENERATION, "sfiiia", "Street Fighter III: New Generation (Asia 970204, CD)", &chips::SFIII_ASIA_BD, &chips::CAP_SF3_3),
    installed(&NEW_GENERATION, "sfiiij", "Street Fighter III: New Generation (Japan 970204, CD)", &chips::SFIII_JAPAN, &chips::CAP_SF3_3),
    installed(&NEW_GENERATION, "sfiiih", "Street Fighter III: New Generation (Hispanic 970204, CD)", &chips::SFIII_HISPANIC, &chips::CAP_SF3_3),
    programmed!(NEW_GENERATION, "sfiiin", "Street Fighter III: New Generation (Asia 970204, NoCD, boot flash 1)", SFIII_ASIA_NOCD, NEW_GENERATION_970204),
    programmed!(NEW_GENERATION, "sfiiina", "Street Fighter III: New Generation (Asia 970204, NoCD, boot flash 2)", SFIII_ASIA_NOCD_2, NEW_GENERATION_970204),

    installed(&SECOND_IMPACT, "sfiii2", "Street Fighter III 2nd Impact: Giant Attack (USA 970930, CD)", &chips::SFIII2_USA, &chips::CAP_3GA000),
    installed(&SECOND_IMPACT, "sfiii2j", "Street Fighter III 2nd Impact: Giant Attack (Japan 970930, CD)", &chips::SFIII2_JAPAN, &chips::CAP_3GA000),
    installed(&SECOND_IMPACT, "sfiii2h", "Street Fighter III 2nd Impact: Giant Attack (Hispanic 970930, CD)", &chips::SFIII2_HISPANIC, &chips::CAP_3GA000),
    programmed!(SECOND_IMPACT, "sfiii2n", "Street Fighter III 2nd Impact: Giant Attack (Asia 970930, NoCD)", SFIII2_ASIA_NOCD, SECOND_IMPACT_970930),

    installed(&VENTURE, "jojo", "JoJo's Venture (Europe 990128, CD)", &chips::JOJO_EURO, &chips::CAP_JJK_3),
    installed(&VENTURE, "jojou", "JoJo's Venture (USA 990128, CD)", &chips::JOJO_USA, &chips::CAP_JJK_3),
    installed(&VENTURE, "jojoa", "JoJo's Venture (Asia 990128, CD)", &chips::JOJO_ASIA, &chips::CAP_JJK_3),
    installed(&VENTURE, "jojoj", "JoJo no Kimyou na Bouken (Japan 990128, CD)", &chips::JOJO_JAPAN, &chips::CAP_JJK_3),
    programmed!(VENTURE, "jojon", "JoJo's Venture (Asia 990128, NoCD)", JOJO_ASIA_NOCD, VENTURE_990128, VENTURE_DATA),
    installed(&VENTURE, "jojor1", "JoJo's Venture (Europe 990108, CD)", &chips::JOJO_EURO, &chips::CAP_JJK_2),
    installed(&VENTURE, "jojour1", "JoJo's Venture (USA 990108, CD)", &chips::JOJO_USA, &chips::CAP_JJK_2),
    installed(&VENTURE, "jojoar1", "JoJo's Venture (Asia 990108, CD)", &chips::JOJO_ASIA, &chips::CAP_JJK_2),
    installed(&VENTURE, "jojojr1", "JoJo no Kimyou na Bouken (Japan 990108, CD)", &chips::JOJO_JAPAN, &chips::CAP_JJK_2),
    programmed!(VENTURE, "jojonr1", "JoJo's Venture (Asia 990108, NoCD)", JOJO_ASIA_NOCD, VENTURE_990108, VENTURE_DATA),
    installed(&VENTURE, "jojor2", "JoJo's Venture (Europe 981202, CD)", &chips::JOJO_EURO, &chips::CAP_JJK000),
    installed(&VENTURE, "jojour2", "JoJo's Venture (USA 981202, CD)", &chips::JOJO_USA, &chips::CAP_JJK000),
    installed(&VENTURE, "jojoar2", "JoJo's Venture (Asia 981202, CD)", &chips::JOJO_ASIA, &chips::CAP_JJK000),
    installed(&VENTURE, "jojojr2", "JoJo no Kimyou na Bouken (Japan 981202, CD)", &chips::JOJO_JAPAN, &chips::CAP_JJK000),
    programmed!(VENTURE, "jojonr2", "JoJo's Venture (Asia 981202, NoCD)", JOJO_ASIA_NOCD, VENTURE_981202, VENTURE_DATA),

    installed(&THIRD_STRIKE, "sfiii3", "Street Fighter III 3rd Strike: Fight for the Future (Europe 990608, CD)", &chips::SFIII3_EURO, &chips::CAP_33S_2),
    installed(&THIRD_STRIKE, "sfiii3u", "Street Fighter III 3rd Strike: Fight for the Future (USA 990608, CD)", &chips::SFIII3_USA, &chips::CAP_33S_2),
    installed(&THIRD_STRIKE, "sfiii3j", "Street Fighter III 3rd Strike: Fight for the Future (Japan 990608, CD)", &chips::SFIII3_JAPAN, &chips::CAP_33S_2),
    programmed!(THIRD_STRIKE, "sfiii3n", "Street Fighter III 3rd Strike: Fight for the Future (Japan 990608, NoCD)", SFIII3_JAPAN_NOCD, THIRD_STRIKE_990608, THIRD_STRIKE_DATA),
    programmed!(THIRD_STRIKE, "sfiii3na", "Street Fighter III 3rd Strike: Fight for the Future (Asia 990608, NoCD)", SFIII3_ASIA_NOCD, THIRD_STRIKE_990608, THIRD_STRIKE_DATA),
    installed(&THIRD_STRIKE, "sfiii3r1", "Street Fighter III 3rd Strike: Fight for the Future (Europe 990512, CD)", &chips::SFIII3_EURO, &chips::CAP_33S_1),
    installed(&THIRD_STRIKE, "sfiii3ur1", "Street Fighter III 3rd Strike: Fight for the Future (USA 990512, CD)", &chips::SFIII3_USA, &chips::CAP_33S_1),
    installed(&THIRD_STRIKE, "sfiii3jr1", "Street Fighter III 3rd Strike: Fight for the Future (Japan 990512, CD)", &chips::SFIII3_JAPAN, &chips::CAP_33S_1),
    programmed!(THIRD_STRIKE, "sfiii3nr1", "Street Fighter III 3rd Strike: Fight for the Future (Japan 990512, NoCD)", SFIII3_JAPAN_NOCD, THIRD_STRIKE_990512, THIRD_STRIKE_DATA),
    programmed!(THIRD_STRIKE, "sfiii3nar1", "Street Fighter III 3rd Strike: Fight for the Future (Asia 990512, NoCD)", SFIII3_ASIA_NOCD, THIRD_STRIKE_990512, THIRD_STRIKE_DATA),

    programmed!(BIZARRE_ADVENTURE, "jojoba", "JoJo's Bizarre Adventure (Europe 991015, NoCD)", JOJOBA_EURO_NOCD, BIZARRE_ADVENTURE_991015, BIZARRE_ADVENTURE_SIMM2, BIZARRE_ADVENTURE_DATA),
    programmed!(BIZARRE_ADVENTURE, "jojoban", "JoJo no Kimyou na Bouken: Mirai e no Isan (Japan 991015, NoCD)", JOJOBA_JAPAN_NOCD, BIZARRE_ADVENTURE_991015, BIZARRE_ADVENTURE_SIMM2, BIZARRE_ADVENTURE_DATA),
    installed(&BIZARRE_ADVENTURE, "jojobar1", "JoJo's Bizarre Adventure (Europe 990927, CD)", &chips::JOJOBA_EURO, &chips::CAP_JJM_1),
    installed(&BIZARRE_ADVENTURE, "jojobajr1", "JoJo no Kimyou na Bouken: Mirai e no Isan (Japan 990927, CD)", &chips::JOJOBA_JAPAN, &chips::CAP_JJM_1),
    programmed!(BIZARRE_ADVENTURE, "jojobanr1", "JoJo no Kimyou na Bouken: Mirai e no Isan (Japan 990927, NoCD)", JOJOBA_JAPAN_NOCD, BIZARRE_ADVENTURE_990927, BIZARRE_ADVENTURE_SIMM2, BIZARRE_ADVENTURE_DATA),
    programmed!(BIZARRE_ADVENTURE, "jojobaner1", "JoJo's Bizarre Adventure (Europe 990927, NoCD)", JOJOBA_EURO_NOCD, BIZARRE_ADVENTURE_990927, BIZARRE_ADVENTURE_SIMM2, BIZARRE_ADVENTURE_DATA),
    installed(&BIZARRE_ADVENTURE, "jojobar2", "JoJo's Bizarre Adventure (Europe 990913, CD)", &chips::JOJOBA_EURO, &chips::CAP_JJM_0),
    installed(&BIZARRE_ADVENTURE, "jojobajr2", "JoJo no Kimyou na Bouken: Mirai e no Isan (Japan 990913, CD)", &chips::JOJOBA_JAPAN, &chips::CAP_JJM_0),
    programmed!(BIZARRE_ADVENTURE, "jojobanr2", "JoJo no Kimyou na Bouken: Mirai e no Isan (Japan 990913, NoCD)", JOJOBA_JAPAN_NOCD, BIZARRE_ADVENTURE_990913, BIZARRE_ADVENTURE_DATA),
    programmed!(BIZARRE_ADVENTURE, "jojobaner2", "JoJo's Bizarre Adventure (Europe 990913, NoCD)", JOJOBA_EURO_NOCD, BIZARRE_ADVENTURE_990913, BIZARRE_ADVENTURE_DATA),
];

#[test]
fn a_set_without_a_disc_fills_every_chip_of_its_sockets() {
    for cart in CARTRIDGES {
        let filled = cart.set.disks.is_empty();
        for (slot, &chips) in (1..).zip(&cart.simms) {
            for chip in 0..8 {
                let region = cart.set.regions.iter().any(|r| r.id == simm(slot, chip));
                assert_eq!(
                    region,
                    filled && chip < chips,
                    "{} {slot}.{chip}",
                    cart.set.set_name
                );
            }
        }
    }
}

/// Guards the order of the table. `by_disc` in `top-content` takes the first of
/// these sets when no disc, or more than one, is beside a renamed archive.
#[test]
fn sets_that_differ_only_in_the_disc_stand_newest_first() {
    let date = |cart: &CartridgeSet| -> u32 {
        let mut numbers = cart.title.split(|c: char| !c.is_ascii_digit());
        numbers.rfind(|n| n.len() == 6).unwrap().parse().unwrap()
    };
    let mut pairs = 0;
    for (i, cart) in CARTRIDGES.iter().enumerate() {
        for later in &CARTRIDGES[i + 1..] {
            let discs = !cart.set.disks.is_empty() && !later.set.disks.is_empty();
            if discs && cart.set.entries[0].sha1 == later.set.entries[0].sha1 {
                assert!(date(cart) > date(later), "{}", later.set.set_name);
                pairs += 1;
            }
        }
    }
    assert_ne!(pairs, 0);
}

#[test]
fn the_parent_of_each_archive_is_a_set_and_no_set_repeats() {
    for (i, cart) in CARTRIDGES.iter().enumerate() {
        let set = &cart.set;
        for other in &CARTRIDGES[..i] {
            assert_ne!(other.set.set_name, set.set_name);
            assert_ne!(other.title, cart.title);
            let media = |set: &RomSetDef| (set.entries[0].sha1, set.disks.first().map(|d| d.sha1));
            let chips = |set: &RomSetDef| set.entries.get(1).map(|e| e.sha1);
            assert!(media(&other.set) != media(set) || chips(&other.set) != chips(set));
        }
        if let Some(parent) = set.archive_parent {
            let parent = CARTRIDGES
                .iter()
                .find(|c| c.set.set_name == parent)
                .unwrap();
            assert_eq!(parent.set.archive_parent, None);
            assert_eq!(parent.security, cart.security);
        }
    }
}
