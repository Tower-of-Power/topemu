// SPDX-License-Identifier: MPL-2.0
//! Starting a Magnavox Odyssey from a built-in card or the manifest of a
//! movie (ADR-0042 §2.4, "The manifest is also the recipe").
//!
//! | Part | Content |
//! | --- | --- |
//! | `media` | the card, by the digest of its links; nothing for an empty slot (ADR-0066 §3.1) |
//! | `boot` `card_links` | the 64 bytes of its canonical links. A card has no file that a player could be asked for, so the movie carries it |
//! | `boot` `power` | how the two flip-flops come up: the fill profile, then the seed as a big-endian `u64` |
//! | `boot` `rifle` | the byte 1 with the rifle on the accessory jack; absent without it |
//! | `entries` | the board run and the vertical profile, which are options |
//!
//! There is no firmware and nothing durable.
use std::{fmt, num::NonZeroU64};

use top_content::{ContentId, MediumId, MediumScheme, Profile};
use top_core::odyssey::{
    Config, FillProfile, LinkSet, PowerOn, PowerOnError, card_bytes, card_digest, card_from_bytes,
};
use top_host_api::entry_binds;
use top_session::{
    OdysseySession,
    odyssey::{ODYSSEY_RUN_KEY, ODYSSEY_VERTICAL_KEY, odyssey_select},
};
use top_workbench::{
    BenchMovie, Console as Row, DigestScheme, Manifest, Medium, ReplayLaw, SeatManifest,
};

use crate::{
    content_key,
    movie::{self, BadManifest, Mismatch},
};

/// What a host needs to start one: a card and the console it goes into.
pub use top_core::odyssey::{Card, Config as Console};

/// The identity of a card (ADR-0066 §3.1).
///
/// # Panics
/// Never: the system is in the list.
#[must_use]
pub fn content(card: Card) -> ContentId {
    let links = card.links();
    ContentId {
        profile: Profile::from_key("magnavox.odyssey").expect("a system of the library"),
        media: vec![MediumId {
            role: CARD.into(),
            scheme: MediumScheme::Fingerprint,
            digest: card_digest(&links),
            size: card_bytes(&links).len() as u64,
        }],
    }
}

/// The key of a card's settings and states.
#[must_use]
pub fn card_key(card: Card) -> String {
    content_key::odyssey_card(card_digest(&card.links()))
}

/// Prepare a built-in card, including the rifle if its wiring supplies power.
/// The board and vertical hold can be set for one card or for all of them.
/// A movie carries its own settings and accessory choice instead.
#[must_use]
pub fn for_card(card: Card, settings: &crate::config::Config) -> Console {
    let links = card.links();
    let mut console = Console {
        rifle: links.powers_rifle(),
        links,
        ..Console::default()
    };
    let own = settings.game_options.get(&card_key(card));
    for option in [ODYSSEY_RUN_KEY, ODYSSEY_VERTICAL_KEY] {
        let value = own.and_then(|game| game.get(option));
        if let Some(value) = value.or_else(|| settings.options.get(option)) {
            // A value this build does not know leaves the default.
            odyssey_select(&mut console, option, value);
        }
    }
    console
}

/// Names in the manifest. They are part of the movie format.
pub const CARD: &str = "card";
pub const CARD_LINKS: &str = "card_links";
pub const POWER: &str = "power";
pub const RIFLE: &str = "rifle";

#[derive(Debug)]
pub enum ReplayLaunchError {
    /// The row does not describe one Odyssey.
    Unsupported,
    Start(PowerOnError),
    /// The manifest disagrees with itself.
    Manifest(BadManifest),
    /// The console was built and is not the movie's.
    Mismatch(Mismatch),
}

impl fmt::Display for ReplayLaunchError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unsupported => f.write_str("the movie is not of a single Magnavox Odyssey"),
            Self::Start(error) => write!(f, "the movie's console does not start: {error:?}"),
            Self::Manifest(error) => error.fmt(f),
            Self::Mismatch(mismatch) => mismatch.fmt(f),
        }
    }
}

impl std::error::Error for ReplayLaunchError {}

pub(crate) fn replay_law(session: &OdysseySession) -> ReplayLaw {
    ReplayLaw {
        core: "odyssey".into(),
        profile: "exact".into(),
        epoch: session.behaviour_epoch(),
        schema: session.schema_digest(),
        field_cut: 0,
    }
}

pub(crate) fn console(config: &Config) -> Row {
    let links = card_bytes(&config.links);
    let card = (config.links != LinkSet::EMPTY).then(|| Medium {
        role: CARD.into(),
        scheme: DigestScheme::Fingerprint,
        digest: card_digest(&config.links),
        size: links.len() as u64,
    });
    let mut power = vec![config.power.profile as u8];
    power.extend(config.power.seed.to_be_bytes());
    let mut boot = vec![(CARD_LINKS.into(), links.into()), (POWER.into(), power)];
    if config.rifle {
        boot.push((RIFLE.into(), vec![1]));
    }
    Row {
        name: "odyssey".into(),
        media: card.into_iter().collect(),
        boot,
        ..Row::default()
    }
}

fn power(bytes: &[u8]) -> Option<PowerOn> {
    let (&[profile], seed) = bytes.split_first_chunk()?;
    let profiles = [FillProfile::Seeded, FillProfile::Zeros, FillProfile::Ones];
    Some(PowerOn {
        profile: profiles.into_iter().find(|&known| known as u8 == profile)?,
        seed: u64::from_be_bytes(seed.try_into().ok()?),
    })
}

/// Power on the console that `movie` was made on, once its manifest agrees
/// with itself. See [`from_manifest`].
///
/// # Errors
/// Refuses a movie without a manifest or of several machines, a damaged
/// manifest, and whatever [`from_manifest`] refuses.
pub fn from_movie(movie: &BenchMovie) -> Result<OdysseySession, ReplayLaunchError> {
    let Manifest::Bound { seats, .. } = &movie.manifest else {
        return Err(ReplayLaunchError::Unsupported);
    };
    let [row] = &seats[..] else {
        return Err(ReplayLaunchError::Unsupported);
    };
    movie::check_digests(&movie.manifest).map_err(ReplayLaunchError::Manifest)?;
    from_manifest(row)
}

/// Power on the console that `row` describes. It needs no file.
///
/// The caller has checked the row with [`movie::check_digests`].
///
/// # Errors
/// Refuses a row of another shape and a console that is not the movie's in the
/// end, naming the first difference.
pub fn from_manifest(row: &SeatManifest) -> Result<OdysseySession, ReplayLaunchError> {
    let [console] = &row.consoles[..] else {
        return Err(ReplayLaunchError::Unsupported);
    };
    let boot = |key: &str| {
        let pair = console.boot.iter().find(|(name, _)| name == key);
        pair.map(|(_, value)| value.as_slice())
    };
    let rifle = match boot(RIFLE) {
        None => false,
        Some([1]) => true,
        Some(_) => return Err(ReplayLaunchError::Unsupported),
    };
    let mut config = boot(CARD_LINKS)
        .and_then(card_from_bytes)
        .zip(boot(POWER).and_then(power))
        .map(|(links, power)| Config {
            links,
            rifle,
            power,
            ..Config::default()
        })
        .ok_or(ReplayLaunchError::Unsupported)?;
    // What this build does not know is found by the comparison below, which
    // names it.
    for entry in row.entries.iter().filter(|entry| entry_binds(entry)) {
        odyssey_select(&mut config, &entry.id, &entry.value);
    }
    let mut session =
        OdysseySession::boot(config, NonZeroU64::MIN).map_err(ReplayLaunchError::Start)?;
    let live = movie::seat_manifest(&mut session, &row.system, &[])
        .ok_or(ReplayLaunchError::Unsupported)?;
    movie::compare(row, &live).map_err(ReplayLaunchError::Mismatch)?;
    Ok(session)
}

#[cfg(test)]
mod tests {
    use top_core::odyssey::{BoardRun, Card, VerticalLock};

    use super::*;

    #[test]
    fn odyssey_card_wiring_selects_the_rifle_independently_of_board_settings() {
        let mut settings = crate::config::Config::default();
        settings
            .options
            .insert(ODYSSEY_RUN_KEY.into(), "bk12".into());
        let own = settings
            .game_options
            .entry(card_key(Card::Card9))
            .or_default();
        own.insert(ODYSSEY_RUN_KEY.into(), "blak-1".into());
        own.insert(ODYSSEY_VERTICAL_KEY.into(), "free".into());
        for card in Card::ALL {
            let console = for_card(card, &settings);
            assert_eq!(console.links, card.links());
            assert_eq!(console.rifle, matches!(card.number(), 9 | 10));
            let expected = if card == Card::Card9 {
                (BoardRun::Blak1972Run1, VerticalLock::Free)
            } else {
                (BoardRun::Bk12, VerticalLock::Locked)
            };
            assert_eq!((console.run, console.lock), expected);
        }
    }

    /// The text is on players' disks: the digest was computed by a separate
    /// program (ADR-0066 rule K2).
    #[test]
    fn a_card_keeps_its_settings_key() {
        assert_eq!(
            card_key(Card::Card1),
            "odyssey-card-c5799962f3870de90a8e03d092c65594dc249d510fa811429c4ed894226b01a9"
        );
        let content = content(Card::Card1);
        assert_eq!(content.profile.key(), "magnavox.odyssey");
        let row = console(&Config {
            links: Card::Card1.links(),
            ..Config::default()
        });
        // A movie names the card by the same digest.
        assert_eq!(row.media[0].digest, content.media[0].digest);
        assert_eq!(row.media[0].size, content.media[0].size);
    }

    fn row(config: Config) -> SeatManifest {
        let mut session = OdysseySession::boot(config, NonZeroU64::MIN).unwrap();
        movie::seat_manifest(&mut session, "odyssey", &[]).unwrap()
    }

    fn refused(row: &SeatManifest) -> Mismatch {
        match from_manifest(row) {
            Err(ReplayLaunchError::Mismatch(mismatch)) => mismatch,
            Err(other) => panic!("{other}"),
            Ok(_) => panic!("another console was accepted"),
        }
    }

    #[test]
    fn the_row_builds_the_console_without_a_file() {
        let made = Config {
            links: Card::Card7.links(),
            run: BoardRun::Bk12,
            lock: VerticalLock::Free,
            power: PowerOn {
                seed: 0x0123_4567_89ab_cdef,
                profile: FillProfile::Ones,
            },
            ..Config::default()
        };
        for (links, rifle) in [(made.links, false), (LinkSet::EMPTY, true)] {
            let row = row(Config {
                links,
                rifle,
                ..made
            });
            let named = row.consoles[0].boot.iter().any(|(key, _)| key == RIFLE);
            assert_eq!(named, rifle);
            assert_eq!(
                row.consoles[0].media.len(),
                usize::from(links != LinkSet::EMPTY)
            );
            let session = from_manifest(&row).unwrap();
            let config = session.config();
            assert_eq!((config.links, config.rifle), (links.canonical(), rifle));
            assert_eq!((config.run, config.lock), (made.run, made.lock));
            assert_eq!(config.power.seed, made.power.seed);
            assert_eq!(config.power.profile, made.power.profile);
        }
    }

    #[test]
    fn a_row_that_is_not_this_console_is_named() {
        let stock = || {
            row(Config {
                links: Card::Card1.links(),
                ..Config::default()
            })
        };
        let mut other = stock();
        other.consoles[0].media[0].digest[0] ^= 1;
        assert_eq!(refused(&other), Mismatch::Medium(CARD.into()));

        let mut other = stock();
        other.law.epoch += 1;
        assert_eq!(refused(&other), Mismatch::Epoch(other.law.epoch));

        let mut other = stock();
        let entry = other.entries.iter_mut().find(|entry| entry_binds(entry));
        let entry = entry.unwrap();
        entry.value = "of_another_build".into();
        let id = entry.id.clone();
        assert_eq!(refused(&other), Mismatch::Entry(id));

        let damages: [fn(&mut Row); 4] = [
            |console| console.boot[0].1[63] = 1,
            |console| console.boot[1].1[0] = 3,
            |console| console.boot.clear(),
            |console| console.boot.push((RIFLE.into(), vec![0])),
        ];
        for damage in damages {
            let mut other = stock();
            damage(&mut other.consoles[0]);
            assert!(matches!(
                from_manifest(&other),
                Err(ReplayLaunchError::Unsupported)
            ));
        }
    }
}
