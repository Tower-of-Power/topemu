// SPDX-License-Identifier: MPL-2.0
//! What a title is, apart from where its file lies (ADR-0066 §2.3 and §2.4).
//!
//! A [`ContentId`] is the system and an ordered list of media, which may be
//! empty. It holds no path and nothing the player can set.
//!
//! Two texts are permanent, because digests on disk hold them: the key of a
//! [`Profile`] and the role of a medium. Neither is ever renamed, and neither is
//! used again for another thing.
//!
//! [`ContentId::digest`] is defined by ADR-0066 rule K3 and by the vectors in
//! this file. No other format moves it, the movie container included. Nothing
//! that already has a settings key gets it from here (rule K1).

use std::fmt::Write as _;

use sha2::{Digest, Sha256};

const DOMAIN: &[u8] = b"topemu/content/v1\0";

/// The system a title runs on: one key of a closed list, the key the library
/// uses for the system.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct Profile(&'static str);

impl Profile {
    /// Every system. A key joins the list and never leaves it.
    pub const ALL: &[Self] = &[
        Self("3do.tdo"),
        Self("atari.2600"),
        Self("atari.5200"),
        Self("atari.7800"),
        Self("atari.a8"),
        Self("atari.jaguar"),
        Self("atari.jaguarcd"),
        Self("atari.lynx"),
        Self("magnavox.odyssey"),
        Self("magnavox.odyssey2"),
        Self("mattel.intv"),
        Self("nec.pce"),
        Self("nec.pcecd"),
        Self("nec.pceld"),
        Self("nec.pcfx"),
        Self("nec.sgx"),
        Self("nintendo.fds"),
        Self("nintendo.gb"),
        Self("nintendo.gba"),
        Self("nintendo.gbc"),
        Self("nintendo.nes"),
        Self("nintendo.snes"),
        Self("nintendo.vb"),
        Self("sega.32x"),
        Self("sega.32xcd"),
        Self("sega.gg"),
        Self("sega.mcd"),
        Self("sega.md"),
        Self("sega.mld"),
        Self("sega.sc3000"),
        Self("sega.sg1000"),
        Self("sega.sms"),
        Self("snk.neogeo"),
        Self("snk.ngcd"),
        Self("snk.ngp"),
        Self("snk.ngpc"),
        Self("tiger.gamecom"),
    ];

    #[must_use]
    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.iter().copied().find(|profile| profile.0 == key)
    }

    #[must_use]
    pub const fn key(self) -> &'static str {
        self.0
    }
}

/// What the digest of a medium is of. The values are those of the movie
/// container (ADR-0042 §2.4) and are never reused.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
#[repr(u8)]
pub enum MediumScheme {
    /// SHA-256 of the image bytes.
    Sha256 = 1,
    /// The fingerprint the family defines for a medium that is not one run of
    /// bytes: a disc, a link set, a package.
    Fingerprint = 2,
}

/// One medium in the machine.
#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub struct MediumId {
    /// The place of the medium in the machine, such as `cartridge.2`.
    pub role: String,
    pub scheme: MediumScheme,
    pub digest: [u8; 32],
    pub size: u64,
}

/// The identity of a title, or of a console with everything in it.
#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub struct ContentId {
    /// The system of the assembled machine.
    pub profile: Profile,
    /// In the structural order of ADR-0041. Empty is the console alone.
    pub media: Vec<MediumId>,
}

impl ContentId {
    /// The digest of rule K3.
    #[must_use]
    pub fn digest(&self) -> [u8; 32] {
        let mut sha = Sha256::new();
        sha.update(DOMAIN);
        put_text(&mut sha, self.profile.key());
        put_len(&mut sha, self.media.len());
        for medium in &self.media {
            put_text(&mut sha, &medium.role);
            sha.update([medium.scheme as u8]);
            sha.update(medium.digest);
            sha.update(medium.size.to_be_bytes());
        }
        sha.finalize().into()
    }

    /// The file stem of a list of media, `<slug>-set-<64 hex>`. The slug is the
    /// short word of the family, as in its other file names.
    #[must_use]
    pub fn set_key(&self, slug: &str) -> String {
        let mut key = format!("{slug}-set-");
        for byte in self.digest() {
            write!(key, "{byte:02x}").expect("writing to a string");
        }
        key
    }
}

fn put_len(sha: &mut Sha256, len: usize) {
    sha.update((len as u64).to_be_bytes());
}

fn put_text(sha: &mut Sha256, text: &str) {
    put_len(sha, text.len());
    sha.update(text);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// SHA-256 of `topemu/odyssey-card/v1`, a zero byte and the 64 link bytes
    /// of the card, computed by the same separate program.
    const ODYSSEY_CARD_1: [u8; 32] = [
        0xc5, 0x79, 0x99, 0x62, 0xf3, 0x87, 0x0d, 0xe9, 0x0a, 0x8e, 0x03, 0xd0, 0x92, 0xc6, 0x55,
        0x94, 0xdc, 0x24, 0x9d, 0x51, 0x0f, 0xa8, 0x11, 0x42, 0x9c, 0x4e, 0xd8, 0x94, 0x22, 0x6b,
        0x01, 0xa9,
    ];

    fn medium(role: &str, image: &[u8]) -> MediumId {
        MediumId {
            role: role.into(),
            scheme: MediumScheme::Sha256,
            digest: Sha256::digest(image).into(),
            size: image.len() as u64,
        }
    }

    fn key(profile: &str, media: Vec<MediumId>) -> String {
        let profile = Profile::from_key(profile).unwrap();
        ContentId { profile, media }.set_key("x")
    }

    /// The hex was computed from the text of rule K3 by a separate program.
    #[test]
    fn the_digest_of_a_list_is_frozen() {
        let first = || medium("cartridge", b"first");
        let disc = MediumId {
            scheme: MediumScheme::Fingerprint,
            size: 0x12_3456_789a,
            ..medium("disc", b"second")
        };
        for (profile, media, expected) in [
            // One list under two systems of one family.
            (
                "sega.md",
                vec![first()],
                "5ed6cc30d350ad4d4f4926595c8e393d11aee1b1abc06da12ff5239ac53683f7",
            ),
            (
                "sega.32x",
                vec![first()],
                "9bf812c2295bcad64f2c2f010696f0a937dd7191e275fe0ede8273ddd21f3748",
            ),
            (
                "tiger.gamecom",
                vec![first(), medium("cartridge.2", b"second")],
                "08a7adb0130792e4a579c439ea06feea2adfa830b2d06d0ce18f94ec55ab7a97",
            ),
            (
                "tiger.gamecom",
                vec![
                    medium("cartridge", b"second"),
                    medium("cartridge.2", b"first"),
                ],
                "4aeec3ae9e449bdd50f8127fddf21613b3cd79a94589ad3196a62bdb5d6ce9a9",
            ),
            (
                "nintendo.vb",
                vec![first()],
                "241df5e01ba9d698a0a742fe254fd828dd281bdb9d63f1b7f03bdfee4333af00",
            ),
            (
                "sega.mcd",
                vec![first(), disc],
                "0c89f721bb3fb3ded473a64e38a5f3b657a459c3b43f6231484c05776d333fbd",
            ),
            // Card 1 of the Odyssey: its links are the medium.
            (
                "magnavox.odyssey",
                vec![MediumId {
                    role: "card".into(),
                    scheme: MediumScheme::Fingerprint,
                    digest: ODYSSEY_CARD_1,
                    size: 64,
                }],
                "69884cb8d05833965cfd5b07779872a23906b2304f523c341c9f68761318a408",
            ),
            (
                "sega.mcd",
                vec![],
                "6647ec38d28bb56769efafcc573be9a0bc500ad302fdbac92d30d72457a27724",
            ),
        ] {
            assert_eq!(
                key(profile, media),
                format!("x-set-{expected}"),
                "{profile}"
            );
        }
    }

    #[test]
    fn a_profile_is_one_of_the_list_and_its_key_is_unique() {
        for profile in Profile::ALL {
            assert_eq!(Profile::from_key(profile.key()), Some(*profile));
        }
        assert!(Profile::ALL.is_sorted_by(|a, b| a < b));
        // The row of the library that shows every game is no system.
        assert_eq!(Profile::from_key("all"), None);
    }
}
