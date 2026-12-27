// SPDX-License-Identifier: MPL-2.0
//! Address maps of known cartridges, for plain images without a description.
//!
//! An image is recognised by its size and the SHA-1 of each part. A part is
//! the content of one address range; a plain image holds the parts one after
//! the other in address order. The table names no title.
//!
//! # Origin
//!
//! The hashes, addresses, sizes, cartridge RAM and peripheral needs come from
//! the MAME software lists `hash/intv.xml` and `hash/intvecs.xml` (CC0-1.0,
//! single source), read on 2026-12-24. Entries the lists mark as not working
//! and the two peripheral units are left out. The place of the RAM is that of
//! `src/mame/mattel/intv_m.cpp`, lines 600-605. That a plain image has its
//! parts in address order is the usual form of such files, not a rule
//! anyone wrote down; an image in another order is not recognised.
//!
//! A peripheral marked [`Use::No`] may only mean that the lists say nothing.

use alloc::vec::Vec;

use sha1::{Digest, Sha1};

use super::{Features, JlpConfig, MapDescription, RamRange, RomSegment, Use, Width};

type Hash = [u8; 20];

/// The content of one address range.
struct Part {
    start: u16,
    words: u16,
    page: Option<u8>,
    sha1: Hash,
}

/// One known cartridge.
struct Entry {
    parts: &'static [Part],
    /// First and last address of 8-bit cartridge RAM.
    ram: Option<(u16, u16)>,
    voice: Use,
    ecs: Use,
}

const fn nibble(digit: u8) -> u8 {
    match digit {
        b'0'..=b'9' => digit - b'0',
        b'a'..=b'f' => digit - b'a' + 10,
        _ => panic!("not a hexadecimal digit"),
    }
}

const fn hash(text: &str) -> Hash {
    let digits = text.as_bytes();
    assert!(digits.len() == 40);
    let mut bytes = [0; 20];
    let mut index = 0;
    while index < 20 {
        bytes[index] = nibble(digits[2 * index]) << 4 | nibble(digits[2 * index + 1]);
        index += 1;
    }
    bytes
}

const fn part(start: u16, words: u16, sha1: &str) -> Part {
    Part {
        start,
        words,
        page: None,
        sha1: hash(sha1),
    }
}

const fn paged(start: u16, words: u16, page: u8, sha1: &str) -> Part {
    Part {
        page: Some(page),
        ..part(start, words, sha1)
    }
}

/// A cartridge with ROM only.
const fn plain(parts: &'static [Part]) -> Entry {
    Entry {
        parts,
        ram: None,
        voice: Use::No,
        ecs: Use::No,
    }
}

impl Entry {
    fn bytes(&self) -> usize {
        self.parts
            .iter()
            .map(|part| 2 * usize::from(part.words))
            .sum()
    }

    fn describe(&self) -> MapDescription {
        let mut offset = 0;
        let rom = self
            .parts
            .iter()
            .map(|part| {
                let image_offset = offset;
                offset += u32::from(part.words);
                RomSegment {
                    image_offset,
                    start: part.start,
                    end: part.start + (part.words - 1),
                    width: Width::Sixteen,
                    page: part.page,
                }
            })
            .collect();
        let ram = self.ram.map(|(start, end)| RamRange {
            start,
            end,
            width: Width::Eight,
        });
        MapDescription {
            rom,
            ram: ram.into_iter().collect(),
            features: Features {
                voice: self.voice,
                ecs: self.ecs,
                jlp: JlpConfig::NONE,
            },
        }
    }
}

/// The map of a known plain image, high byte first.
#[must_use]
pub fn lookup(image: &[u8]) -> Option<MapDescription> {
    find(TABLE, image)
}

/// The map of a plain image: the known one, or the default
/// ([`MapDescription::standard`]).
#[must_use]
pub fn describe(image: &[u8]) -> MapDescription {
    lookup(image).unwrap_or_else(|| {
        MapDescription::standard(u32::try_from(image.len() / 2).unwrap_or(u32::MAX))
    })
}

fn find(table: &[Entry], image: &[u8]) -> Option<MapDescription> {
    // Most entries share their part sizes: hash each range once.
    let mut known: Vec<((usize, usize), Hash)> = Vec::new();
    let mut matches = |start: usize, part: &Part| {
        let range = (start, start + 2 * usize::from(part.words));
        let found = known.iter().find(|(other, _)| *other == range);
        let sha1: Hash = found.map_or_else(
            || Sha1::digest(&image[range.0..range.1]).into(),
            |(_, sha1)| *sha1,
        );
        if found.is_none() {
            known.push((range, sha1));
        }
        sha1 == part.sha1
    };
    table
        .iter()
        .filter(|entry| entry.bytes() == image.len())
        .find(|entry| {
            let mut start = 0;
            entry.parts.iter().all(|part| {
                let same = matches(start, part);
                start += 2 * usize::from(part.words);
                same
            })
        })
        .map(Entry::describe)
}

const TABLE: &[Entry] = &[
    plain(&[part(
        0x5000,
        0x2000,
        "009683f3a40adbdd97b7256d64614feff12469ae",
    )]),
    plain(&[part(
        0x5000,
        0x1800,
        "08454a5f7b44730aa8249623785dd7a6471ab98f",
    )]),
    Entry {
        parts: &[
            part(0x5000, 0x2000, "08880cf77ed6ab9a20b9a2161ac2bb998b42bc78"),
            part(0xd000, 0x1000, "a6d317c3e342c53d6ddbbf7bd774a84a6b44dfb8"),
        ],
        ram: None,
        voice: Use::Optional,
        ecs: Use::No,
    },
    plain(&[part(
        0x4800,
        0x2000,
        "094b207668c03a6d903270490f495ddc237cd8d7",
    )]),
    plain(&[part(
        0x5000,
        0x1000,
        "0a0230a5c06f3593d683458aec3d81654904f16d",
    )]),
    Entry {
        parts: &[
            part(0x5000, 0x2000, "0a1557a2d5720b7116fab60d7ab528189a23be03"),
            part(0xd000, 0x1000, "ff2280d8894b996f6561e75544b62ec81b195e65"),
        ],
        ram: None,
        voice: Use::No,
        ecs: Use::Required,
    },
    plain(&[
        part(0x5000, 0x2000, "0c29a0b4de011874f27c517f1f9ef16b16fdb4fc"),
        part(0xd000, 0x1000, "dbcc9090a3614a86dfa9747079857fe6e0c65b97"),
        part(0xf000, 0x1000, "8553cdaae55e2c0d579a0f06f857c79323d7efb6"),
    ]),
    plain(&[
        part(0x5000, 0x2000, "0cd925a9e42c8cba27462b10e8925a0d64aa8870"),
        part(0x7000, 0x1000, "5c8181af208daa76c0b992ce4d78fb918f752cae"),
        part(0x9000, 0x1000, "52e4f152b68238b3a102aeec4efa789462de2cc5"),
    ]),
    plain(&[
        part(0x5000, 0x2000, "0f54ee719269ac96443ceab78f96224ce1516296"),
        part(0xd000, 0x1000, "b18daefc51c709e7f0e20df0b937faded3a51fe9"),
        part(0xf000, 0x1000, "c11533e250ab71ea27d0fec0225ddfbd69b17c41"),
    ]),
    plain(&[part(
        0x5000,
        0x2000,
        "109e0a05e73239962ded327827c7957960802744",
    )]),
    plain(&[part(
        0x5000,
        0x1000,
        "12895e3e9ce094e393fe996383be1d48ba5be77f",
    )]),
    plain(&[part(
        0x5000,
        0x2000,
        "12a96e4111082f1cf5bee27f850f28e20009681b",
    )]),
    plain(&[part(
        0x5000,
        0x2000,
        "134af61bc7b06489d35a7474f8a29ef80db6f332",
    )]),
    plain(&[part(
        0x4800,
        0x2000,
        "1390f0076470504037720b20f84404d502988231",
    )]),
    plain(&[part(
        0x5000,
        0x1000,
        "13aa104e884701d74e144b85b9583579d1980e80",
    )]),
    plain(&[part(
        0x5000,
        0x1000,
        "13e321593daf93c2e3e964a05e43e4bb21da6ea6",
    )]),
    plain(&[part(
        0x5000,
        0x2000,
        "1744dd7db17b715cd2ef1c1b315d412ea6e20163",
    )]),
    plain(&[part(
        0x5000,
        0x1000,
        "17c37fbc5ff14c55931ae27e21603dff3db66dbe",
    )]),
    plain(&[
        part(0x5000, 0x2000, "18193484e0a4995d3ffd9826a9dc3b6579950acf"),
        part(0x9000, 0x2000, "abc79afabc4273c01657de04de567e34b479bc70"),
    ]),
    plain(&[part(
        0x5000,
        0x2000,
        "1a70d73512da0f78957bbd74b14077303e4fb905",
    )]),
    plain(&[part(
        0x4800,
        0x2000,
        "1b6fd19e745e50e8ea679bd5adfb719d1f276bc5",
    )]),
    plain(&[part(
        0x5000,
        0x2000,
        "1cf301a48856cff7ac5e2162889fd0f3956d911c",
    )]),
    plain(&[part(
        0x5000,
        0x1000,
        "1f4087be2c0a51ed08e49e6498794a9d26dc0d65",
    )]),
    plain(&[part(
        0x5000,
        0x2000,
        "1faa1d401bc7484492f3e1de433ed73019cbb5b5",
    )]),
    plain(&[
        part(0x5000, 0x1000, "20db3279fb6b792799722e5157c20d5b5227e059"),
        part(0xd000, 0x1000, "3bfc013252af2b05c35be21b01ebaeadd5ce4d0b"),
    ]),
    plain(&[
        part(0x5000, 0x2000, "211c6012c7d1a1216282bead1b01c58101dd11be"),
        part(0xd000, 0x1000, "807276b1180f8c90e10f5ba4c1a7cdec2b08e458"),
        part(0xf000, 0x1000, "72d7ccbc4e00becae6ad0887da76f583eafbb895"),
    ]),
    plain(&[part(
        0x5000,
        0x2000,
        "23a4aafcbf5449ef0f8a684e2f87e85761e83af7",
    )]),
    plain(&[part(
        0x5000,
        0x1000,
        "24a10945009acadfe502a5bd5fb5b960885716f4",
    )]),
    plain(&[
        part(0x5000, 0x2000, "277a3ad0bdbad4fa8086655bb7508ff4bb0dde5c"),
        part(0xd000, 0x1000, "bbc103a8fc3d979a05dc42aa5b773355ab11df60"),
        part(0xf000, 0x1000, "463b7a8f2e139fcb8434c565b2b275b313a9d52e"),
    ]),
    Entry {
        parts: &[
            part(0x5000, 0x2000, "2c101e5241856691debc75b8012e35e696689c3d"),
            part(0xd000, 0x1000, "8d4a7ca33fc9ac5db8b1bdcf8806d899c898ae03"),
        ],
        ram: None,
        voice: Use::Optional,
        ecs: Use::No,
    },
    plain(&[part(
        0x7000,
        0x1000,
        "2ca1ef7426e62c50dfd5b375428cf09e76600944",
    )]),
    plain(&[part(
        0x5000,
        0x1000,
        "2d8ddc0881b63b2f691a97eab182ed4c3ca56816",
    )]),
    plain(&[part(
        0x5000,
        0x2000,
        "2e148e09261ed89be0578abbb568b7225fc8621b",
    )]),
    plain(&[part(
        0x5000,
        0x1000,
        "2e3461853f60a1928c5c93bb23deb9229e0230c9",
    )]),
    plain(&[part(
        0x5000,
        0x2000,
        "2e6760f418f4e54a244fe1baa57e573573cc1b7d",
    )]),
    Entry {
        parts: &[
            part(0x5000, 0x2000, "2fdeb148f4376f1fa8eeff3a887465dfd8ffbb7d"),
            part(0xd000, 0x2000, "997a9b9ecb88df4f90f1f8c3cbf817c057c4a933"),
        ],
        ram: None,
        voice: Use::Optional,
        ecs: Use::No,
    },
    plain(&[
        part(0x5000, 0x2000, "2fe2c9f0823c0040ba7731749d84063f41032da6"),
        part(0x9000, 0x2000, "90dbe6347c50e83c330c4dd526ecddd54fa174dc"),
    ]),
    plain(&[part(
        0x5000,
        0x1000,
        "31cf8f77d889c48d2b31670e58b2ec38187f2748",
    )]),
    plain(&[part(
        0x5000,
        0x1000,
        "3395c6764f60d90d96966b28ee96742b5782d59f",
    )]),
    plain(&[part(
        0x5000,
        0x1000,
        "3524384c2e096f22b7cb9608e0a8b9c78f4ef458",
    )]),
    Entry {
        parts: &[
            part(0x5000, 0x2000, "35b92617f6ff725e1b7f5d255c21a4e7fa8a3bc7"),
            part(0xd000, 0x1000, "275ac1f258aaa611163398d9b95a84bad69cd1ae"),
        ],
        ram: None,
        voice: Use::No,
        ecs: Use::Required,
    },
    plain(&[part(
        0x5000,
        0x2000,
        "35e27d918cad45129fcc3924fbb4f2fef8f31776",
    )]),
    plain(&[part(
        0x5000,
        0x3000,
        "3d467d13e34e231971e8aef86968f199c145b9b2",
    )]),
    plain(&[part(
        0x5000,
        0x1000,
        "3eea6f5c02942eb3ac96967e3b667911459d09f8",
    )]),
    plain(&[part(
        0x5000,
        0x2000,
        "3f6939a673f0ace5d02d7ebb5d9e44dfd4d80413",
    )]),
    plain(&[part(
        0x5000,
        0x1000,
        "45d4cc27ccb966b007c3c2d32766f568f613319f",
    )]),
    plain(&[
        part(0x5000, 0x2000, "46302bcdc15afc28968649cbdeb804e0190c251e"),
        part(0xd000, 0x1000, "3eb7cb8a62080ff8ac2ac83c888cf5155a97d991"),
        part(0xf000, 0x1000, "83a49852a6612be840e8ae75302784b99251946f"),
    ]),
    plain(&[part(
        0x5000,
        0x1000,
        "47057bd3811689692ac9ef3deed7248e01a5f4f5",
    )]),
    plain(&[
        part(0x5000, 0x2000, "477ab844aaea8fd18fc8b8c846dbfb78280b924d"),
        part(0x9000, 0x2000, "acb7359db142c1b77c3a17d1547ecc8a259d3f02"),
        part(0xd000, 0x1000, "5a2fa6bd9a6c173581da5d08699a44198da0231c"),
        part(0xf000, 0x1000, "c266e320a9b2266c7db44bc0965e2b68ffa18e27"),
    ]),
    plain(&[part(
        0x5000,
        0x1800,
        "4783cf6d52748e1cc4eb463033b79aee72db28cf",
    )]),
    plain(&[part(
        0x5000,
        0x3000,
        "48023975e4ba875b745b5b9aac0fb562922b50c3",
    )]),
    plain(&[part(
        0x5000,
        0x2000,
        "49646878c9698c9749b3665110acde0906b8f69c",
    )]),
    plain(&[part(
        0x5000,
        0x2000,
        "4bbac2b5264f4d357e7223b2373b078c622c08a9",
    )]),
    Entry {
        parts: &[part(
            0x5000,
            0x2000,
            "4ccf494f9664d5b9e05237d1bc2eee8a7830f067",
        )],
        ram: Some((0xd000, 0xd3ff)),
        voice: Use::No,
        ecs: Use::No,
    },
    Entry {
        parts: &[
            part(0x5000, 0x2000, "4cd87295b6c473a6d48b836c11e29169a2a28d11"),
            part(0xd000, 0x1000, "d86953713d178c287f502955458f9943d1dfe0a1"),
            part(0xf000, 0x1000, "ff4a42b95f99f02cabcf8018b55f4d113404833a"),
        ],
        ram: None,
        voice: Use::No,
        ecs: Use::Required,
    },
    plain(&[
        part(0x5000, 0x2000, "4cf770275315480d11c2bb8506fe49175e4f1a68"),
        part(0x9000, 0x3000, "f7d9d7c932be1cbf65dcfff0cfdab9e8b8f86661"),
        part(0xd000, 0x1000, "140986d67ba22e5c344e27ac74fa3e14f35097e7"),
    ]),
    Entry {
        parts: &[part(
            0x5000,
            0x2000,
            "4e8b7c7308162f58d36b4afe748a408f8e40c63b",
        )],
        ram: None,
        voice: Use::No,
        ecs: Use::Required,
    },
    plain(&[part(
        0x5000,
        0x1000,
        "4fef3342c0e7100113b4022e4395ad552fddacf1",
    )]),
    plain(&[part(
        0x5000,
        0x1000,
        "525dffeb7b53c88bd2e8076c421388ed72e2c90d",
    )]),
    plain(&[part(
        0x5000,
        0x2000,
        "53d10e890571ef67d39874582f3668b29c580590",
    )]),
    plain(&[part(
        0x5000,
        0x1000,
        "58842e4425ad5a8f6ec65528c4b485039057f289",
    )]),
    plain(&[part(
        0x5000,
        0x1000,
        "58c55d4708155e687bf4d359a5a1a66ff97a7ca7",
    )]),
    plain(&[
        part(0x5000, 0x2000, "594b1474396a5414d40d367a8d7c8f783eae701c"),
        part(0x9000, 0x2000, "e2b5569606030ba26d0dcd0a6e3c3e338f23d70a"),
    ]),
    plain(&[part(
        0x5000,
        0x1000,
        "5bbbdadb74fe62546594a4778928cf1287016083",
    )]),
    plain(&[part(
        0x5000,
        0x1000,
        "5bd74fd0246da1441f4af76dc9592f7809f8a821",
    )]),
    plain(&[
        part(0x5000, 0x2000, "5de3bb1ec6f1a30d94b58abb3a594e3f6202e9f0"),
        part(0x9000, 0x2000, "7a612c7316b6fa56171fcfc6243cae5b097429db"),
        part(0xd000, 0x1000, "3b30d44d0b61bedb167f517440eb2662a2df69cf"),
        part(0xf000, 0x1000, "6bea72aab5398dd0cd5c13eab57fc2f9d23fb952"),
    ]),
    plain(&[part(
        0x5000,
        0x1000,
        "5e83a945f231f55d5ddfa9527f9b94da06e77058",
    )]),
    plain(&[
        part(0x5000, 0x1000, "5e83a945f231f55d5ddfa9527f9b94da06e77058"),
        part(0x7000, 0x1000, "f4174fdbcd4639bc7356f93552dda913d86e18ac"),
    ]),
    plain(&[part(
        0x5000,
        0x2000,
        "60132870a1bf5f5b9d0aa19b4dd9c13a94702f70",
    )]),
    plain(&[
        part(0x5000, 0x2000, "61205b84aa3673d7a50da4f92ed0ed78e34ac951"),
        part(0xd000, 0x1800, "a024e5189e52ae07aa666fdcba612a6e9d7da4bc"),
    ]),
    plain(&[part(
        0x5000,
        0x2000,
        "63fadc61f9fe850bead7df76ed915ea00e569cb5",
    )]),
    Entry {
        parts: &[
            part(0x5000, 0x2000, "66dc40f0cf3d6326452620912ac6aec0f21a0484"),
            part(0xd000, 0x1000, "b879b3ee76315b5369593cf142da6dab8eaebf71"),
        ],
        ram: None,
        voice: Use::No,
        ecs: Use::Required,
    },
    plain(&[part(
        0x5000,
        0x3000,
        "66ddc9c56edee06564c1252c7c6bc3123da8c31d",
    )]),
    plain(&[part(
        0x5000,
        0x2000,
        "6beb8682f75e2616009faeabc08e88871fc172bd",
    )]),
    plain(&[part(
        0x5000,
        0x1000,
        "6c1011b98ac76653632fd13e93466802f7d4dea9",
    )]),
    plain(&[part(
        0x5000,
        0x2000,
        "6c1aa94983c25ed484cc85dadabf0102b5c46726",
    )]),
    plain(&[part(
        0x5000,
        0x1000,
        "6cdb18d1dd3cd57058263904934b37d4713342e6",
    )]),
    plain(&[part(
        0x5000,
        0x2000,
        "6eeaeb4ca39d30b6255814cd9f92cf8d092c393d",
    )]),
    plain(&[part(
        0x5000,
        0x1000,
        "71a2bf83f18fdbf4db3af66681fcfa506bf0d31c",
    )]),
    plain(&[part(
        0x5000,
        0x1000,
        "71b305f30283a11ccd594071a7e9ea06db6a2071",
    )]),
    plain(&[
        part(0x5000, 0x2000, "73f61c7dce233a605c8cecd49aec13b1d5985315"),
        part(0x9000, 0x2000, "65c2ec11e5d1a9d8d8f2e044428cbf5bf2022532"),
    ]),
    plain(&[
        part(0x5000, 0x2000, "761e379d43ba1551198dab8199764356fc615b1b"),
        part(0xd000, 0x1000, "54f8dfe0d5413097c280f72b45f6684bc9e1a3d5"),
        part(0xf000, 0x1000, "27891c3026f0a1fb34a13438502960485d33b24f"),
    ]),
    plain(&[
        part(0x5000, 0x2000, "774264e61849e9dbfb111f618a07296ff8399b52"),
        part(0x9000, 0x2000, "0a1b012719f4b7a89fa57ef6ee4d7f8e556b10f7"),
    ]),
    plain(&[
        part(0x5000, 0x2000, "777e5a0e7033b5f80197eb069cd204e62d09eb63"),
        part(0x9000, 0x2000, "5a95ea2924d3b0bfc4e353d6ffc4966f4bdfcd58"),
    ]),
    plain(&[
        part(0x5000, 0x2000, "780183183d4d1fc1a23a9a0435788c3b750003d1"),
        part(0xd000, 0x2000, "ad5d06b040f2ddea2b4ab9f0e98d77ee7c310498"),
    ]),
    plain(&[
        part(0x5000, 0x2000, "794f7fbf5592a1c4962264db3b21d543763462ad"),
        part(0xd000, 0x2000, "3e6c17470ce5a92b28fa476c94ae0b84ab01e9c2"),
    ]),
    plain(&[part(
        0x5000,
        0x1000,
        "7aa48d1249d52a51223e99a98799b01f46cfc3d9",
    )]),
    plain(&[part(
        0x5000,
        0x2000,
        "7cbb5fce8b9d44412b98d32a5ea752ec51590785",
    )]),
    plain(&[part(
        0x5000,
        0x1000,
        "7da15a0b713cfc79e577650bd372b37cb3f6d7a4",
    )]),
    plain(&[part(
        0x5000,
        0x1000,
        "7dfc58a14d57c7bd520007b2fb7e9173f3175752",
    )]),
    plain(&[
        part(0x5000, 0x2000, "8322893973edbb4d9a231b5a8931914b72294d29"),
        part(0x9000, 0x2000, "dd85452f73f1d97c7871fd26eec334bc6cb1caa2"),
    ]),
    plain(&[part(
        0x5000,
        0x3000,
        "85af8649c04198b00cecdea2661192db6631dc80",
    )]),
    plain(&[part(
        0x5000,
        0x2000,
        "86053c388dbee82216159fa7f4d95756ffd9d37d",
    )]),
    plain(&[part(
        0x5000,
        0x2000,
        "88c68c9766932df8ef11f5110881fa9b6954d965",
    )]),
    plain(&[
        part(0x5000, 0x2000, "89a725d2c404a27ce5f931a896c1f411ea6707bd"),
        part(0xd000, 0x1000, "532cb88d9a6797ca218c5364275cb57691eb1322"),
    ]),
    plain(&[part(
        0x5000,
        0x2000,
        "8b09884a69f4aa8663f42a201dd70df98f4da0fc",
    )]),
    Entry {
        parts: &[
            part(0x5000, 0x2000, "8b9b7d938590ede5fe651f165f405ffc9e41cabd"),
            part(0xd000, 0x1000, "f0fcc934ba19a9e88b470a99a2d984820369c57c"),
        ],
        ram: None,
        voice: Use::Optional,
        ecs: Use::No,
    },
    plain(&[part(
        0x5000,
        0x1000,
        "8bf07ba83bd0de42393187c6a3df60b8e341505d",
    )]),
    plain(&[part(
        0x5000,
        0x2000,
        "8d4eba89b8edb4c51ff0e2e4914e73f2a07bc9a6",
    )]),
    plain(&[
        part(0x5000, 0x2000, "9094f89777e7aa4d4caea7f35c91ee5403e14877"),
        part(0x9000, 0x2000, "23390658f2c634ba5a3d1f40d72854c44ba3deb0"),
    ]),
    plain(&[part(
        0x5000,
        0x1800,
        "918e59d79672577b8b327c5d00c95d03e5e0c920",
    )]),
    Entry {
        parts: &[
            part(0x5000, 0x2000, "926971342db595baab8c352b6179935774ccbcdb"),
            part(0xd000, 0x2000, "1ef12665079d1ce50bd2419b668344a08c9a872f"),
            paged(
                0xf000,
                0x1000,
                0,
                "fab397b49c5a7db53a501caea42fce169da5a31a",
            ),
            paged(
                0xf000,
                0x1000,
                1,
                "df2a8c950dd1c398db901a624c04322d2b4f2782",
            ),
        ],
        ram: None,
        voice: Use::Required,
        ecs: Use::Required,
    },
    plain(&[
        part(0x5000, 0x2000, "937300637b3fba2126be4ee119b9f1e902b9f15b"),
        part(0xd000, 0x1000, "ef78c2159eb810853ba0e2c2bd0f27d15de8f7c3"),
    ]),
    plain(&[part(
        0x5000,
        0x1000,
        "93807afeee023ce6c787b073705c8bf32bbd8abf",
    )]),
    Entry {
        parts: &[part(
            0x5000,
            0x2000,
            "954d5911a3a41e8f9b4664ab4f60484b2d2648b3",
        )],
        ram: None,
        voice: Use::Optional,
        ecs: Use::No,
    },
    plain(&[
        part(0x5000, 0x2000, "968875dbb5c9af72b746cde4f9a6dc4677d8aceb"),
        part(0x9000, 0x2000, "5348845531a326cf66991697c55efd9287b4874b"),
        part(0xd000, 0x1000, "2cfdee85347c1226c48d15cdfd6b8819136db130"),
        part(0xf000, 0x1000, "9f53d330453807c18dcb4c0ed37ad0e77251213a"),
    ]),
    Entry {
        parts: &[part(
            0x5000,
            0x2000,
            "97073f31a8c9b5b04e773fcb145c4235a4712ff7",
        )],
        ram: Some((0xd000, 0xd7ff)),
        voice: Use::No,
        ecs: Use::No,
    },
    plain(&[part(
        0x6000,
        0x2000,
        "97c69dc3da5aee80e6ef1baf90b6c3ec8025abff",
    )]),
    plain(&[part(
        0x5000,
        0x1800,
        "997d1b679768296fc2db120a93cc1880318637cf",
    )]),
    plain(&[part(
        0x5000,
        0x1000,
        "99da0316641a7639ef4be71e5904b2399f36d4cb",
    )]),
    plain(&[
        part(0x5000, 0x2000, "9a0b509b328aa0e9feff16cc0ce42150c8619e6c"),
        part(0xd000, 0x1000, "2a6ba9e022bd5684eb7c2c38bdc267dee3e5b85a"),
        part(0xf000, 0x1000, "9be241701112e5fe9a3cbec874e64826fd02e25c"),
    ]),
    plain(&[part(
        0x5000,
        0x1000,
        "9a45cd3b59ddb6c9e0fcff0cd4dc6f71afd6953d",
    )]),
    plain(&[part(
        0x5000,
        0x2000,
        "9c36d2fec6c1c2bc01bb3863997e267f74325e06",
    )]),
    plain(&[part(
        0x5000,
        0x1000,
        "9c855e864cf926dfd3d09c071e499d7ccd537908",
    )]),
    plain(&[part(
        0x5000,
        0x2000,
        "9ceab1a49090c4d8b55b3e85c845b1d3a5537ddb",
    )]),
    plain(&[part(
        0x5000,
        0x1000,
        "9d5c237c7fb1cf3c444f916e84ee4180d9732c4c",
    )]),
    plain(&[part(
        0x5000,
        0x2000,
        "9d983308ef7051eef0c324e696776a6f9b9c38d4",
    )]),
    plain(&[part(
        0x5000,
        0x1500,
        "9e1666a68d50bb4a1f618cc2f9bcd7dfbadc8188",
    )]),
    plain(&[part(
        0x5000,
        0x2000,
        "9eced3a6d0ca3a303793d96050dbec2ab1f35df6",
    )]),
    plain(&[part(
        0x5000,
        0x2000,
        "a0ef9a23976de6ee88c1f970a6585ded2a2b8c04",
    )]),
    plain(&[
        part(0x5000, 0x1000, "a232a43407bfa5781b30c5afded8df4af75e1788"),
        part(0xd000, 0x1000, "4e1b1c2bf93952d52827b13752e61584a66672ea"),
    ]),
    plain(&[part(
        0x5000,
        0x1f00,
        "a351edd058431ed2aeccc0554041a17258c01c28",
    )]),
    plain(&[part(
        0x5000,
        0x2000,
        "a5479d68f90d77234b6acc4d7ee93a356d5fd961",
    )]),
    plain(&[
        part(0x5000, 0x2000, "a691ad56285526738760f18b8d86b07195039df0"),
        part(0x9000, 0x2000, "3a4dddbcb04aeacea15a03267dc55d8a913434a6"),
    ]),
    plain(&[part(
        0x5000,
        0x2000,
        "a6a60d4c17866a790351eebec9603890deeda0ff",
    )]),
    plain(&[part(
        0x5000,
        0x1000,
        "a6c03e253e615a06f838e623df5f557636fdf8e1",
    )]),
    plain(&[part(
        0x5000,
        0x2000,
        "a7ab293fc906d18db415f647634be2f2bed1e93a",
    )]),
    plain(&[part(
        0x5000,
        0x1000,
        "a84392c29a69a7bff5f1b521a0e836622405180a",
    )]),
    plain(&[part(
        0x5000,
        0x2000,
        "ac889a1d76b40be1a7e7562c8cb8b3f9d00f3728",
    )]),
    plain(&[part(
        0x5000,
        0x1000,
        "b2995abe45c57e85c36927ba82c428bfbe06cb70",
    )]),
    plain(&[part(
        0x5000,
        0x2000,
        "b3c429b046a75384e02568708b7029e725073dc7",
    )]),
    Entry {
        parts: &[
            part(0x5000, 0x2000, "b3e84a8decdf0cc6fe6471671c256a18dc61f34a"),
            part(0xd000, 0x1000, "e38fd12edffe278a283e08b42965fab6fd65b03d"),
        ],
        ram: None,
        voice: Use::No,
        ecs: Use::Required,
    },
    plain(&[part(
        0x5000,
        0x2000,
        "b4ca75d4b6c4e937aa021e23e0fb98ef707705c7",
    )]),
    plain(&[part(
        0x5000,
        0x1000,
        "b5d4e3b153a79fe34b07281a033e87445af6dbd0",
    )]),
    plain(&[
        part(0x5000, 0x2000, "b663031fff53ff36942c5f325d25e913dd8367f1"),
        part(0xd000, 0x1000, "dcc708901b391fc62bf799fa2e9db4551f93ba8f"),
    ]),
    plain(&[part(
        0x5000,
        0x1000,
        "b7773c3cc93afe4820287c3f1c14345a1a14e1ee",
    )]),
    plain(&[part(
        0x5000,
        0x1000,
        "b7a811a854dacd5e1b8e809baa5ce6ca1168ab53",
    )]),
    plain(&[
        part(0x5000, 0x2000, "b7f75755f019f5f89f99942924bc22bb2c78bd1e"),
        part(0xd000, 0x1000, "2425e6bb365d3d617e80e29580f098eeb5af779b"),
        part(0xf000, 0x1000, "c723206a8f5b8e445b7ca45ad4bf05d1b36a5ab9"),
    ]),
    Entry {
        parts: &[
            part(0x5000, 0x2000, "b843bda4e0be8e2a11e766961d4145e2e6d8c199"),
            part(0x9000, 0x2000, "cfe303f4942e8f1fe64510ac74839e47b5d2d8dc"),
        ],
        ram: Some((0xd000, 0xd3ff)),
        voice: Use::No,
        ecs: Use::No,
    },
    plain(&[part(
        0x5000,
        0x1000,
        "bd024190395a6d5c9aecadb49d59511e265ff7b3",
    )]),
    plain(&[
        part(0x5000, 0x2000, "bdb657130dc9421fad842bbbc9ba7ac380ed0c86"),
        part(0xd000, 0x1000, "3919925e229e7ec57d726245f13c034f78b7d863"),
        part(0xf000, 0x1000, "cb60703bffcbfaec77098a9525136c32cbe260f8"),
    ]),
    plain(&[part(
        0x5000,
        0x2000,
        "bede92706fbd137de5c24cff335f80e3447718fc",
    )]),
    plain(&[part(
        0x5000,
        0x2000,
        "c2125776338cbce61aabce80fbdb911a9814e564",
    )]),
    plain(&[part(
        0x5000,
        0x2000,
        "c82058d9678fe2453b0f9b7a4a0864af802f6eb9",
    )]),
    plain(&[part(
        0x5000,
        0x1000,
        "c84f2a2f0007de06057f7e22a489f76def482c86",
    )]),
    Entry {
        parts: &[part(
            0x5000,
            0x2000,
            "c946b40ba51c48d8fedc4cdb40c27e3779e2b84b",
        )],
        ram: None,
        voice: Use::Optional,
        ecs: Use::No,
    },
    plain(&[part(
        0x5000,
        0x1000,
        "c94a09bd76b65366717c39cbf42c60afb34b37cc",
    )]),
    plain(&[part(
        0x5000,
        0x2000,
        "ca18f2938168ec681ee34cb25a08c87b752a5024",
    )]),
    plain(&[part(
        0x5000,
        0x2000,
        "ca3f0d52fc077c98becefe3e566895807840152a",
    )]),
    plain(&[part(
        0x5000,
        0x1000,
        "ccb48a11f3cbfa580f2c6a1012c8d794eee9a5ec",
    )]),
    plain(&[
        part(0x5000, 0x2000, "ce0bd5a79474dadf9f025edf121c466c2686ce75"),
        part(0x9000, 0x2000, "e87a81345822f3417830f181169970c9aefaf9e3"),
    ]),
    plain(&[part(
        0x5000,
        0x2000,
        "d211da07ab620854ee7a2de3bc103d71d649612f",
    )]),
    plain(&[part(
        0x5000,
        0x2000,
        "d2d93bb89701906793a696b8b07a514fcff7428b",
    )]),
    plain(&[part(
        0x5000,
        0x1000,
        "d3529cad339b3fd5c67b4f503e9360188be9d3e8",
    )]),
    plain(&[part(
        0x5000,
        0x1000,
        "d3934c328465f0fb423e6a43fcc57018b78da6b9",
    )]),
    plain(&[part(
        0x5000,
        0x2000,
        "d3d1ea456991a5dd71804f62f59e88debd9cd86f",
    )]),
    plain(&[part(
        0x5000,
        0x1000,
        "d6036c7e7c0da20878fd7acc9f6b476135d1e8d1",
    )]),
    plain(&[part(
        0x4800,
        0x2000,
        "d6054e8ead16f3e076c26880fe641543e8519e18",
    )]),
    plain(&[part(
        0x5000,
        0x2000,
        "d68c49bdc62674f51fa26218a4e1422ec46bd41d",
    )]),
    plain(&[part(
        0x5000,
        0x2000,
        "d70bd2d71227faba51de575df110818ed50bdee7",
    )]),
    plain(&[part(
        0x5000,
        0x1000,
        "d72d2a9817e75039d57b1ec877dfe2b96a306b61",
    )]),
    plain(&[
        part(0x5000, 0x2000, "dd08e16ba509cd1761e1007f616267e5f96f9127"),
        part(0x9000, 0x2000, "4507d0159b1fc2c18d44330eaa70d677629b5d82"),
    ]),
    plain(&[part(
        0x5000,
        0x1000,
        "dd6b105c7de9f29e98f11466b063b477af7c3260",
    )]),
    plain(&[part(
        0x5000,
        0x2000,
        "deffe81ac52caa93401ca2aaed734a1fb69c498d",
    )]),
    plain(&[part(
        0x5000,
        0x2000,
        "e038024463fc6b5577983621d861152602b281a6",
    )]),
    plain(&[part(
        0x5000,
        0x1000,
        "e1f3c3aab41cb1850771cd566acd6fe4c1161041",
    )]),
    plain(&[part(
        0x5000,
        0x2000,
        "e46a7e8d118b33a0a17130cf27bc8a4b1d2f93e2",
    )]),
    plain(&[part(
        0x5000,
        0x1000,
        "e500b803cba6e73228a919fdedc109f0022cee3a",
    )]),
    plain(&[
        part(0x5000, 0x2000, "e791fe7ae0af267689fc831e60c407c02c5ee280"),
        part(0xd000, 0x3000, "d462c44ddbe91fdbfad8ef26658dc07cea4a6dbc"),
    ]),
    plain(&[part(
        0x5000,
        0x2000,
        "e7c2aff48dac09f2c04b867c00a587c00c0c541f",
    )]),
    plain(&[part(
        0x5000,
        0x1000,
        "e7e4b8ad30ee69cd9e75f2b3e3d94b75e7288110",
    )]),
    plain(&[
        part(0x5000, 0x2000, "e836a9712238843a2e319d8d9618b58373ebacbd"),
        part(0xd000, 0x2000, "446514366065262ea9658e4ba399e84b2a249fb8"),
    ]),
    plain(&[
        part(0x5000, 0x2000, "e8ab54118bebfeb0f9385c9ec200a4b95a9ad280"),
        part(0x9000, 0x2000, "b0529b35e78a945df2e874bebbe770e3929d2f97"),
    ]),
    plain(&[part(
        0x5000,
        0x2000,
        "ea729d124f02b87e3357ae62cce0f49242073141",
    )]),
    plain(&[part(
        0x5000,
        0x2000,
        "eacd83365da40a1a3d6c77ca2da4a0393460e02f",
    )]),
    plain(&[
        part(0x5000, 0x2000, "ec276c57a954c9bbe032ed166de660e77a7087be"),
        part(0xd000, 0x2000, "1bc4d9af71b01cae44099297aeb0f00056463b03"),
    ]),
    plain(&[part(
        0x5000,
        0x2000,
        "ec7c70dbec461c9ec5ce0d37290c5ed7116d537c",
    )]),
    plain(&[
        part(0x5000, 0x2000, "ee2edd084c371d39dfcd725ed4aa5679e0c34a27"),
        part(0xd000, 0x1000, "fe7b5f3969e214ac23d20c5c137dc23f4515108d"),
    ]),
    Entry {
        parts: &[
            part(0x5000, 0x2000, "f15230e32f4ee7e6371d8c4e214b8562044cfebf"),
            part(0x9000, 0x2000, "464798a8fefb6bf6e91f81ff6fd6caed4cfa002e"),
            part(0xd000, 0x1000, "3a8327cf2aee60a5ad98bf124784b50a8aff2fab"),
            part(0xf000, 0x1000, "691ece0f6426ea5ada71f8615ca6eed24bef4578"),
        ],
        ram: Some((0x8800, 0x8fff)),
        voice: Use::No,
        ecs: Use::Required,
    },
    plain(&[
        part(0x5000, 0x2000, "f36b7b8b69d5dea70a769ed44efee67f2df3cb7e"),
        part(0x9000, 0x2000, "5c87a1b43bd88358e91efa8bd72f4121c96e63a2"),
    ]),
    plain(&[part(
        0x5000,
        0x2000,
        "f3cfbe285a12194ef2f6087fc70d0ed887c4ec91",
    )]),
    plain(&[part(
        0x5000,
        0x2000,
        "f8a3224023b0dd27bc4a38b722e2d8016b08ce73",
    )]),
    plain(&[part(
        0x5000,
        0x1000,
        "f93df55f45ee9b589db5763cefe6742860b38e79",
    )]),
    plain(&[
        part(0x5000, 0x2000, "f96ce3b97e2250d5a37710c55f59e29319f2cf28"),
        part(0xd000, 0x1000, "9a03652e525316ec9e889b0989d22a35fb6a8358"),
        part(0xf000, 0x1000, "82ae81c3eb35e7e7e53c4f81a86bdf5ac3d925ff"),
    ]),
    plain(&[
        part(0x5000, 0x2000, "f9d1d53968f99372aa5923164e68a648308682ec"),
        part(0x9000, 0x2000, "c508ca7e7ac6f1fe65a345ccda0ae333872a7624"),
    ]),
    plain(&[
        part(0x5000, 0x2000, "fa8f02330397fc47665e727fb7f214b551130b29"),
        part(0x9000, 0x3000, "5cfc7a9bb09937d499b3cdfd5e84a3e975f543a6"),
        part(0xd000, 0x1000, "2833c891028772d2a3acf23dce67e3cd597d486f"),
    ]),
    plain(&[part(
        0x5000,
        0x1800,
        "faa9b42fabc84f26ca15d296f9a5e16f36e465c2",
    )]),
    plain(&[part(
        0x5000,
        0x1000,
        "fbb2df69cfda87976cf279be6ad028e00c47ce9d",
    )]),
    plain(&[part(
        0x5000,
        0x2000,
        "fc468df3ab11c52f157a0c6b881c61f43cb5c88a",
    )]),
    plain(&[part(
        0x5000,
        0x2000,
        "fd7bb50812e207b03295ff2abf973b935a0d28de",
    )]),
    plain(&[part(
        0x5000,
        0x1000,
        "fd942dde74c6006a70dbc6902a2e0ed416edaa55",
    )]),
    Entry {
        parts: &[
            part(0x5000, 0x2000, "ffc8986782a461e1c99de24f92578295216e7b5f"),
            part(0xd000, 0x1000, "fa6203172faf46d89fd3a9276f642cbaf6b6f2ab"),
        ],
        ram: None,
        voice: Use::No,
        ecs: Use::Required,
    },
];

#[cfg(test)]
mod tests {
    use alloc::vec;

    use super::*;

    #[test]
    fn known_images_get_their_map_and_others_the_default() {
        // Images of ours: one byte value for each part.
        const OURS: &[Entry] = &[
            plain(&[part(
                0x5000,
                0x100,
                "3ef8a08ec90e244fe2a8948b701eafcc1d065712",
            )]),
            plain(&[
                part(0x5000, 0x100, "3ef8a08ec90e244fe2a8948b701eafcc1d065712"),
                part(0xd000, 0x80, "2ea71ed094afce3ada72bb847eaf1886618ba957"),
            ]),
            Entry {
                parts: &[
                    paged(
                        0xf000,
                        0x1000,
                        0,
                        "2db2531f8e62bc6052649a5cf16870292c8e3988",
                    ),
                    paged(
                        0xf000,
                        0x1000,
                        1,
                        "2a203b9997ac7daadf80a16b2e012f5e4ff2d429",
                    ),
                ],
                ram: Some((0xd000, 0xd3ff)),
                voice: Use::Optional,
                ecs: Use::Required,
            },
        ];
        let two = [vec![1; 0x200], vec![2; 0x100]].concat();
        let map = find(OURS, &two).unwrap();
        assert_eq!(map.validate(0x180), Ok(()));
        assert_eq!((map.rom[0].start, map.rom[0].end), (0x5000, 0x50ff));
        assert_eq!((map.rom[1].start, map.rom[1].end), (0xd000, 0xd07f));
        assert_eq!(map.rom[1].image_offset, 0x100);
        let pages = [vec![3; 0x2000], vec![4; 0x2000]].concat();
        let map = find(OURS, &pages).unwrap();
        assert_eq!(map.validate(0x2000), Ok(()));
        assert_eq!(map.rom[1].page, Some(1));
        assert_eq!(map.ram[0].end, 0xd3ff);
        assert_eq!(map.features.ecs, Use::Required);
        // The size matches and one part does not.
        let mut other = two;
        other[0x2ff] = 0;
        assert_eq!(find(OURS, &other), None);
        assert_eq!(describe(&other), MapDescription::standard(0x180));
        assert_eq!(lookup(&[]), None);
    }

    #[test]
    fn every_entry_is_a_valid_map_and_none_repeats() {
        for (index, entry) in TABLE.iter().enumerate() {
            let words = u32::try_from(entry.bytes() / 2).unwrap();
            assert_eq!(entry.describe().validate(words), Ok(()), "{index}");
            let same = |other: &Entry| {
                other.parts.len() == entry.parts.len()
                    && other
                        .parts
                        .iter()
                        .zip(entry.parts)
                        .all(|(a, b)| a.sha1 == b.sha1)
            };
            assert!(!TABLE[..index].iter().any(same), "{index}");
        }
    }
}
