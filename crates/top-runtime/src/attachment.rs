// SPDX-License-Identifier: MPL-2.0
//! The media a player adds to a game: how the choice is stored, how the file is
//! found again, and the stem of the slots (ADR-0066 §2.7, B5 to B7, S4, S7).
//!
//! An attachment is a setting of the game: one option per role, under the key of
//! the entry. The option holds the identity of the medium, and the place where
//! it was last read as a hint. A file is taken only when its bytes give the
//! stored identity, so a file that moved is found and one that changed is not.
//!
//! Nothing here shows text to the player. [`Missing`] has what the text of B7
//! needs and no path, so none can reach it.

use std::{collections::BTreeSet, fmt, io, path::PathBuf};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use top_content::{ContentId, MediumId, MediumScheme, MemberId, Profile, Source};

use crate::{config::Config, content_key};

/// The option of a role is this and the role. It is on players' disks.
const OPTION: &str = "attached.";

/// A medium the player added, and where it was last read.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Attachment {
    pub medium: MediumId,
    /// Only a hint: the file there may be another one now, or gone.
    pub hint: Option<Source>,
}

/// The option of a role holds something else than an attachment. The value is
/// not repeated, because it may contain a path.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Unreadable {
    pub role: String,
}

impl fmt::Display for Unreadable {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(out, "The stored medium of {} is not readable", self.role)
    }
}

impl std::error::Error for Unreadable {}

#[derive(Deserialize, Serialize)]
struct Stored {
    scheme: u8,
    digest: String,
    size: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    path: Option<PathBuf>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    member: Option<StoredMember>,
}

#[derive(Deserialize, Serialize)]
struct StoredMember {
    index: usize,
    name: String,
    /// The archive has other games, so its title shows the member.
    multiple: bool,
}

impl Attachment {
    /// The attachment of a medium that was just read from `source`.
    #[must_use]
    pub fn new(medium: MediumId, source: &Source) -> Self {
        let hint = std::path::absolute(&source.path).ok().map(|path| Source {
            path,
            member: source.member.clone(),
        });
        Self { medium, hint }
    }

    /// What the player added to the game with this key in this role.
    ///
    /// # Errors
    /// Refuses a value that is not an attachment. The game does not start as if
    /// nothing were attached, because it would show other slots.
    pub fn stored(config: &Config, key: &str, role: &str) -> Result<Option<Self>, Unreadable> {
        let Some(value) = config
            .game_options
            .get(key)
            .and_then(|options| options.get(&option(role)))
        else {
            return Ok(None);
        };
        Self::decode(role, value)
            .map(Some)
            .ok_or_else(|| Unreadable { role: role.into() })
    }

    /// Every medium attached to any game, for a host that looks where the files
    /// are before a start. A value that is not readable is left out.
    pub fn media(config: &Config) -> impl Iterator<Item = MediumId> + '_ {
        config
            .game_options
            .values()
            .flatten()
            .filter_map(|(name, value)| {
                let role = name.strip_prefix(OPTION)?;
                Self::decode(role, value).map(|attachment| attachment.medium)
            })
    }

    /// The keys of the games that have something attached, and the digests of
    /// what is attached, which are the keys of those files when they are
    /// cartridges.
    #[must_use]
    pub fn keys(config: &Config) -> BTreeSet<String> {
        let games = config
            .game_options
            .iter()
            .filter(|(_, options)| options.keys().any(|name| name.starts_with(OPTION)));
        games
            .map(|(key, _)| key.clone())
            .chain(Self::media(config).map(|medium| digest_text(&medium)))
            .collect()
    }

    /// Store this attachment for the game. Returns whether the settings changed.
    pub fn store(&self, config: &mut Config, key: &str) -> bool {
        let value = self.encode();
        let options = config.game_options.entry(key.to_owned()).or_default();
        let option = option(&self.medium.role);
        if options.get(&option) == Some(&value) {
            return false;
        }
        options.insert(option, value);
        true
    }

    /// Take the medium of this role out of the game. Returns whether the
    /// settings changed.
    pub fn remove(config: &mut Config, key: &str, role: &str) -> bool {
        let Some(options) = config.game_options.get_mut(key) else {
            return false;
        };
        let removed = options.remove(&option(role)).is_some();
        if options.is_empty() {
            config.game_options.remove(key);
        }
        removed
    }

    fn encode(&self) -> String {
        // JSON has text alone. A path that is not text gives no hint, and the
        // digest still finds the file.
        let hint = self
            .hint
            .as_ref()
            .filter(|hint| hint.path.to_str().is_some());
        let stored = Stored {
            scheme: self.medium.scheme as u8,
            digest: digest_text(&self.medium),
            size: self.medium.size,
            path: hint.map(|hint| hint.path.clone()),
            member: hint
                .and_then(|hint| hint.member.as_ref())
                .map(|member| StoredMember {
                    index: member.index(),
                    name: member.name().to_owned(),
                    multiple: member.shows_member_name(),
                }),
        };
        serde_json::to_string(&stored).expect("numbers and text")
    }

    fn decode(role: &str, value: &str) -> Option<Self> {
        let stored: Stored = serde_json::from_str(value).ok()?;
        let member = stored
            .member
            .map(|member| MemberId::listed(member.index, member.name, member.multiple));
        Some(Self {
            medium: MediumId {
                role: role.into(),
                scheme: match stored.scheme {
                    1 => MediumScheme::Sha256,
                    2 => MediumScheme::Fingerprint,
                    _ => return None,
                },
                digest: digest(&stored.digest)?,
                size: stored.size,
            },
            hint: stored.path.map(|path| Source { path, member }),
        })
    }
}

fn option(role: &str) -> String {
    format!("{OPTION}{role}")
}

fn digest(text: &str) -> Option<[u8; 32]> {
    let mut digest = [0; 32];
    let text = text.as_bytes();
    if text.len() != 64 {
        return None;
    }
    for (byte, pair) in digest.iter_mut().zip(text.chunks_exact(2)) {
        let digit = |digit: u8| char::from(digit).to_digit(16);
        *byte = u8::try_from((digit(pair[0])? << 4) | digit(pair[1])?).ok()?;
    }
    Some(digest)
}

/// A medium read from a file, with what the family makes of its bytes.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Found<T> {
    pub medium: MediumId,
    /// Where it was read, for the next hint.
    pub source: Source,
    pub payload: T,
}

/// The identity of a medium that is one run of bytes.
#[must_use]
pub fn image_medium(role: &str, image: &[u8]) -> MediumId {
    MediumId {
        role: role.into(),
        scheme: MediumScheme::Sha256,
        digest: Sha256::digest(image).into(),
        size: image.len() as u64,
    }
}

/// The digest of a medium as the player sees it.
#[must_use]
pub fn digest_text(medium: &MediumId) -> String {
    content_key::hex("", &medium.digest)
}

/// Read a medium that is one run of bytes, a cartridge for example.
///
/// # Errors
/// Returns the error of the file or of the archive.
pub fn read_image(role: &str, source: &Source) -> io::Result<Found<Vec<u8>>> {
    let (payload, source) = source.read_library_payload_bounded()?;
    Ok(Found {
        medium: image_medium(role, &payload),
        source,
        payload,
    })
}

/// The media that no file gives. It holds no path (B7), and lists every one, so
/// the player can mend them together.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Missing {
    pub media: Vec<MediumId>,
}

impl fmt::Display for Missing {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (index, medium) in self.media.iter().enumerate() {
            let scheme = match medium.scheme {
                MediumScheme::Sha256 => "SHA-256",
                MediumScheme::Fingerprint => "fingerprint",
            };
            let digest = digest_text(medium);
            let comma = if index == 0 { "" } else { ", " };
            write!(
                out,
                "{comma}{} of {} bytes with {scheme} {digest}",
                medium.role, medium.size
            )?;
        }
        out.write_str(" not found")
    }
}

impl std::error::Error for Missing {}

/// Find the attached media again: first at the hint, then in the files that
/// `candidates` gives for the digest. `read` opens a file as the medium asked
/// for, [`read_image`] or the family's own reader, and what it returns is
/// accepted only with the stored identity. The payload is of the bytes that
/// were checked, so a file replaced meanwhile cannot get in.
///
/// It reads whole files. A host with a window calls it on its worker.
///
/// # Errors
/// Lists every medium that was not found. A file that cannot be read counts as
/// one that is not there.
pub fn find<T>(
    attached: &[Attachment],
    mut read: impl FnMut(&MediumId, &Source) -> io::Result<Found<T>>,
    mut candidates: impl FnMut(&MediumId) -> Vec<Source>,
) -> Result<Vec<Found<T>>, Missing> {
    let mut found = Vec::with_capacity(attached.len());
    let mut missing = Vec::new();
    for Attachment { medium, hint } in attached {
        let mut open = |source: &Source| {
            read(medium, source)
                .ok()
                .filter(|found| found.medium == *medium)
        };
        let medium_found = hint.as_ref().and_then(&mut open).or_else(|| {
            candidates(medium)
                .iter()
                .filter(|source| Some(*source) != hint.as_ref())
                .find_map(&mut open)
        });
        match medium_found {
            Some(medium) => found.push(medium),
            None => missing.push(medium.clone()),
        }
    }
    if missing.is_empty() {
        Ok(found)
    } else {
        Err(Missing { media: missing })
    }
}

/// When a slot takes another medium.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Change {
    /// At the next power-on.
    PowerOn,
    /// Also while the machine runs. Such a medium never enters the stem (S7).
    Live,
}

/// One medium of the assembled machine.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Placed {
    pub medium: MediumId,
    /// The slot it was attached to. None is a medium of the entry itself.
    pub attached: Option<Change>,
}

/// The stem of the slots. `plain` is the stem the game has alone, and stays with
/// nothing attached (S4). `media` is the complete list in the order of the
/// machine (P1 to P5), which is not always the entry first.
///
/// The stems of S5 do not come from here.
#[must_use]
pub fn slot_stem(plain: String, slug: &str, profile: Profile, media: &[Placed]) -> String {
    if media
        .iter()
        .all(|placed| placed.attached != Some(Change::PowerOn))
    {
        return plain;
    }
    let media = media
        .iter()
        .filter(|placed| placed.attached != Some(Change::Live))
        .map(|placed| placed.medium.clone())
        .collect();
    ContentId { profile, media }.set_key(slug)
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::{image_medium as medium, *};
    use crate::config::ConfigFile;

    const KEY: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
    const SECOND: &str = "cartridge.2";

    fn write(folder: &Path, name: &str, image: &[u8]) -> Source {
        let path = folder.join(name);
        std::fs::write(&path, image).unwrap();
        Source::file(path)
    }

    fn read(wanted: &MediumId, source: &Source) -> io::Result<Found<Vec<u8>>> {
        read_image(&wanted.role, source)
    }

    /// The text on disk is permanent, so it is written out here.
    #[test]
    fn the_stored_form_is_frozen() {
        let mut config = Config::default();
        let attached = Attachment {
            medium: medium(SECOND, b"second"),
            hint: Some(Source {
                path: "/games/set.zip".into(),
                member: Some(MemberId::listed(3, "two/b.bin".into(), true)),
            }),
        };
        assert!(attached.store(&mut config, KEY));
        assert!(!attached.store(&mut config, KEY), "nothing changed");
        assert_eq!(
            config.game_options[KEY]["attached.cartridge.2"],
            concat!(
                r#"{"scheme":1,"digest":"#,
                r#""16367aacb67a4a017c8da8ab95682ccb390863780f7114dda0a0e0c55644c7c4","#,
                r#""size":6,"path":"/games/set.zip","#,
                r#""member":{"index":3,"name":"two/b.bin","multiple":true}}"#
            )
        );
        assert_eq!(
            Attachment::stored(&config, KEY, SECOND),
            Ok(Some(attached.clone()))
        );
        assert_eq!(Attachment::stored(&config, KEY, "disc"), Ok(None));

        let disc = Attachment {
            medium: MediumId {
                scheme: MediumScheme::Fingerprint,
                size: 1 << 40,
                ..medium("disc", b"disc")
            },
            hint: None,
        };
        disc.store(&mut config, KEY);
        assert_eq!(
            Attachment::media(&config).collect::<Vec<_>>(),
            [attached.medium.clone(), disc.medium.clone()]
        );
        assert_eq!(Attachment::stored(&config, KEY, "disc"), Ok(Some(disc)));

        assert!(Attachment::remove(&mut config, KEY, "disc"));
        assert!(!Attachment::remove(&mut config, KEY, "disc"));
        assert_eq!(
            Attachment::stored(&config, KEY, SECOND),
            Ok(Some(attached)),
            "each role is its own setting"
        );
        assert!(Attachment::remove(&mut config, KEY, SECOND));
        assert!(config.game_options.is_empty());
    }

    /// A bare digest has a file of its own, the other keys share one.
    #[test]
    fn an_attachment_is_the_same_after_the_settings_are_saved() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("settings.toml");
        let attached = Attachment {
            medium: medium(SECOND, b"second"),
            hint: Some(Source {
                path: r#"/jogos/coleção "2"/C:\set.zip"#.into(),
                member: Some(MemberId::listed(3, r"two\b.bin".into(), true)),
            }),
        };
        let mut file = ConfigFile::open_desktop(path.clone()).unwrap();
        for key in [KEY, "tdo-empty"] {
            attached.store(&mut file.settings, key);
        }
        file.save().unwrap();
        drop(file);

        let file = ConfigFile::open_desktop(path).unwrap();
        for key in [KEY, "tdo-empty"] {
            let stored = Attachment::stored(&file.settings, key, SECOND);
            assert_eq!(stored, Ok(Some(attached.clone())), "{key}");
        }
    }

    #[test]
    fn a_value_that_is_no_attachment_is_refused_without_its_text() {
        let hex = "ab".repeat(32);
        for value in [
            String::new(),
            "/secret/b.bin".into(),
            r#"{"path":"/secret/b.bin"}"#.into(),
            format!(r#"{{"scheme":3,"digest":"{hex}","size":1,"path":"/secret/b.bin"}}"#),
            r#"{"scheme":1,"digest":"/secret/b.bin","size":1}"#.into(),
            format!(r#"{{"scheme":1,"digest":"{}é","size":1}}"#, &hex[2..]),
            format!(r#"{{"scheme":1,"digest":"+{}","size":1}}"#, &hex[1..]),
        ] {
            let mut config = Config::default();
            config
                .game_options
                .entry(KEY.into())
                .or_default()
                .insert(option(SECOND), value.clone());
            let error = Attachment::stored(&config, KEY, SECOND).unwrap_err();
            assert_eq!(error.role, SECOND, "{value}");
            assert!(!format!("{error} {error:?}").contains("secret"));
        }
    }

    #[test]
    fn the_hint_is_read_first_and_no_search_is_made() {
        let folder = tempfile::tempdir().unwrap();
        let source = write(folder.path(), "b.bin", b"second");
        let attached = Attachment::new(medium(SECOND, b"second"), &source);
        let found = find(&[attached], read, |_| panic!("the hint was good")).unwrap();
        assert_eq!(found[0].payload, b"second");
        assert_eq!(found[0].source, source);
    }

    #[test]
    fn a_moved_file_is_found_and_gives_the_next_hint() {
        let folder = tempfile::tempdir().unwrap();
        let old = write(folder.path(), "old.bin", b"second");
        let attached = Attachment::new(medium(SECOND, b"second"), &old);
        let new = folder.path().join("new.bin");
        std::fs::rename(&old.path, &new).unwrap();
        // The index may be out of date: its first file has other bytes now.
        let stale = write(folder.path(), "stale.bin", b"sec0nd");

        let found = find(std::slice::from_ref(&attached), read, |wanted| {
            assert_eq!(*wanted, attached.medium);
            vec![stale.clone(), Source::file(&new)]
        })
        .unwrap()
        .remove(0);
        assert_eq!(found.payload, b"second");

        let mut config = Config::default();
        attached.store(&mut config, KEY);
        assert!(Attachment::new(found.medium, &found.source).store(&mut config, KEY));
        let stored = Attachment::stored(&config, KEY, SECOND).unwrap().unwrap();
        assert_eq!(stored.hint, Some(Source::file(new)));
    }

    #[test]
    fn a_changed_file_is_refused_and_the_refusal_has_no_path() {
        let folder = tempfile::tempdir().unwrap();
        let changed = write(folder.path(), "secret.bin", b"second");
        let gone = Source::file(folder.path().join("secret-gone.bin"));
        let good = write(folder.path(), "good.bin", b"third");
        let attached = [
            Attachment::new(medium(SECOND, b"second"), &changed),
            Attachment::new(medium("cartridge.3", b"third"), &good),
            Attachment::new(medium("cartridge.4", b"fourth"), &gone),
        ];
        // The same size, so that only the digest tells.
        std::fs::write(&changed.path, b"sec0nd").unwrap();

        let missing = find(&attached, read, |_| vec![changed.clone()]).unwrap_err();
        assert_eq!(
            missing.media,
            [attached[0].medium.clone(), attached[2].medium.clone()],
            "every one is listed, in order"
        );
        let text = missing.to_string();
        assert!(text.starts_with(
            "cartridge.2 of 6 bytes with SHA-256 \
             16367aacb67a4a017c8da8ab95682ccb390863780f7114dda0a0e0c55644c7c4, cartridge.4 of 6"
        ));
        let folder = folder.path().to_str().unwrap();
        for text in [text, format!("{missing:?}")] {
            assert!(!text.contains("secret") && !text.contains(folder), "{text}");
        }
    }

    /// The set keys are those of the vectors in `top-content`.
    #[test]
    fn only_a_medium_that_waits_for_the_power_on_moves_the_stem() {
        let own = |role: &str, image: &[u8]| Placed {
            medium: medium(role, image),
            attached: None,
        };
        let added = |role: &str, image: &[u8], change| Placed {
            attached: Some(change),
            ..own(role, image)
        };
        let gamecom = Profile::from_key("tiger.gamecom").unwrap();
        let stem = |media: &[Placed]| slot_stem("today".into(), "x", gamecom, media);
        let both = "x-set-08a7adb0130792e4a579c439ea06feea2adfa830b2d06d0ce18f94ec55ab7a97";
        let first = own("cartridge", b"first");
        let second = added(SECOND, b"second", Change::PowerOn);
        let floppy = added("floppy", b"floppy", Change::Live);

        assert_eq!(stem(&[]), "today");
        assert_eq!(stem(std::slice::from_ref(&first)), "today");
        assert_eq!(stem(&[first.clone(), floppy.clone()]), "today");
        assert_eq!(stem(&[first.clone(), second.clone()]), both);
        assert_eq!(stem(&[first, second, floppy]), both);
        // Opened from the other cartridge, the same machine has the same slots.
        let under = added("cartridge", b"first", Change::PowerOn);
        assert_eq!(stem(&[under, own(SECOND, b"second")]), both);
    }
}
