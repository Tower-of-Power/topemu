// SPDX-License-Identifier: MPL-2.0
//! Movies of running machines (ADR-0042): what a machine says about itself,
//! and whether it is the one a movie was made on.
mod cheats;
mod deck;
mod roll;
mod verify;

pub(crate) use roll::Editor;
pub use roll::{RollCommand, RollEdit, RollPad, RollPage, RollSample};
pub use top_workbench::{Fill, PadColumn, RollError, SeatIndex};

use std::{
    fmt, fs,
    io::{self, Read as _},
    path::Path,
};

use sha2::{Digest as _, Sha256};
use top_host_api::{
    EnhancementClass, entry_binds,
    wire::{Entry, EntryKind, entry_order},
};
pub use top_workbench::{
    BenchMovie, Divergence, FileError, MAX_MOVIE_FILE_BYTES, MAX_MOVIE_TURNS, Mark, MovieStart,
    Outcome, Record,
};
use top_workbench::{Console, Manifest, Medium, SeatIdentity, SeatManifest};

pub(crate) use cheats::Cheats;
pub(crate) use deck::{Deck, Door, MovieState, Playback, SEAT, Turn, cheats_at, door};
pub use deck::{MovieCommand, MovieEvent, MovieMode, MovieRefusal, MovieStatus, RecordOffer};
pub(crate) use verify::{Claim, live_seat, preconditions};
pub use verify::{Verification, VerifyRefusal};

use crate::{RuntimeSession, session::Inspected};

/// Read an untrusted movie file without reading past [`MAX_MOVIE_FILE_BYTES`].
///
/// Refuses non-regular files and files whose metadata reports more than
/// [`MAX_MOVIE_FILE_BYTES`] before allocating, then caps the read at one byte
/// past the limit so a file that grows during reading is still refused without
/// being read whole.
///
/// # Errors
/// Returns an I/O error if the file cannot be opened, is not a regular file,
/// exceeds [`MAX_MOVIE_FILE_BYTES`], or fails to read.
pub fn read_file(path: &Path) -> io::Result<Vec<u8>> {
    read_file_bounded(path, MAX_MOVIE_FILE_BYTES)
}

fn read_file_bounded(path: &Path, limit: u64) -> io::Result<Vec<u8>> {
    // Before the file is opened, because to open a pipe can block.
    if !fs::metadata(path)?.is_file() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "the movie path is not a regular file",
        ));
    }
    let file = fs::File::open(path)?;
    let meta = file.metadata()?;
    if meta.len() > limit {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!(
                "the movie file is {} bytes, more than the {limit} byte limit",
                meta.len()
            ),
        ));
    }
    let hint = usize::try_from(meta.len().min(1024 * 1024)).unwrap_or(0);
    read_stream_bounded(file, limit, hint)
}

fn read_stream_bounded(reader: impl io::Read, limit: u64, hint: usize) -> io::Result<Vec<u8>> {
    let mut bytes = Vec::with_capacity(hint);
    reader
        .take(limit.saturating_add(1))
        .read_to_end(&mut bytes)?;
    if u64::try_from(bytes.len()).unwrap_or(u64::MAX) > limit {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("the movie file exceeds the {limit} byte limit"),
        ));
    }
    Ok(bytes)
}

/// The manifest row of a machine that has not run yet. `None` for one that
/// cannot record.
///
/// `content` holds the rows only the host knows
/// ([`RuntimeOptions::content`](crate::RuntimeOptions::content)).
pub fn seat_manifest(
    session: &mut dyn RuntimeSession,
    system: &str,
    content: &[Entry],
) -> Option<SeatManifest> {
    if session.core().local_play_only() {
        return None;
    }
    let law = session.replay_law()?;
    let consoles = session.manifest_consoles()?;
    let inspected = Inspected::of(session, content);
    let execution = inspected.execution?;
    if !execution.valid() || law.profile != execution.identity.tag() {
        return None;
    }
    let mut entries = inspected.entries;
    // A Proved choice has the law of Exact. Say that it was made, without
    // binding it (ADR-0076 §3): a divergence then names a suspect.
    let selected = execution.selected.key();
    if selected != execution.identity.tag() {
        entries.push(Entry {
            id: RECORDED_PROFILE.into(),
            kind: EntryKind::Option,
            class: EnhancementClass::FinalPresentation,
            value: selected.into(),
            default: false,
            digests: Vec::new(),
        });
        entries.sort_by(entry_order);
    }
    Some(SeatManifest {
        system: system.to_owned(),
        law,
        entries,
        consoles,
    })
}

const RECORDED_PROFILE: &str = "execution.recorded";

/// The execution profile that the first machine of a movie ran in while it
/// was recorded. For a report: only the profile of the law binds.
#[must_use]
pub fn recorded_profile(movie: &BenchMovie) -> Option<&str> {
    let Manifest::Bound { seats, .. } = &movie.manifest else {
        return None;
    };
    let seat = seats.first()?;
    let entry = seat.entries.iter().find(|e| e.id == RECORDED_PROFILE);
    Some(entry.map_or(seat.law.profile.as_str(), |entry| entry.value.as_str()))
}

/// The digests of ADR-0042 §2.4.
#[must_use]
pub fn seat_identity(row: &SeatManifest) -> SeatIdentity {
    SeatIdentity {
        system: row.system.clone(),
        media: Sha256::digest(row.media_bytes()).into(),
        options: Sha256::digest(row.options_bytes()).into(),
        law: short(&Sha256::digest(row.law_bytes()).into()),
    }
}

pub(crate) fn short(digest: &[u8; 32]) -> [u8; 16] {
    let mut short = [0; 16];
    short.copy_from_slice(&digest[..16]);
    short
}

/// A manifest whose digests are not those of what it holds.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BadManifest {
    /// The identity and the row of this seat disagree.
    Seat(SeatIndex),
    /// A durable image of this seat does not have its digest.
    Durable(SeatIndex),
}

impl fmt::Display for BadManifest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Seat(seat) => write!(f, "the identity of machine {} is damaged", seat.0 + 1),
            Self::Durable(seat) => write!(f, "a save of machine {} is damaged", seat.0 + 1),
        }
    }
}

impl std::error::Error for BadManifest {}

/// Recompute every digest of a manifest, which the decoder of the file cannot
/// do. Nothing of a movie is used before this.
///
/// # Errors
/// Names the first seat that disagrees with itself.
pub fn check_digests(manifest: &Manifest) -> Result<(), BadManifest> {
    let Manifest::Bound { identity, seats } = manifest else {
        return Ok(());
    };
    for (index, (placed, row)) in (0..=u8::MAX)
        .map(SeatIndex)
        .zip(identity.seats.iter().zip(seats))
    {
        if placed.seat != seat_identity(row) {
            return Err(BadManifest::Seat(index));
        }
        let mut images = row.consoles.iter().flat_map(|console| &console.durable);
        if images.any(|image| <[u8; 32]>::from(Sha256::digest(&image.bytes)) != image.sha256) {
            return Err(BadManifest::Durable(index));
        }
    }
    Ok(())
}

/// The first part of a machine that is not the movie's. The texts are the
/// names that the family wrote into the manifest.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Mismatch {
    System,
    Core,
    /// The movie needs this execution profile.
    Profile(String),
    /// The movie needs the build line with this behaviour epoch.
    Epoch(u32),
    Schema,
    FieldCut,
    /// Another number or another kind of consoles.
    Consoles,
    /// A medium, by its role.
    Medium(String),
    /// A firmware image, by its role.
    Firmware(String),
    /// A save, by its role.
    Durable(String),
    /// A value of the boot record, by its key.
    Boot(String),
    Ports,
    /// An option, hack, cheat, patch or pack, by its id.
    Entry(String),
}

impl fmt::Display for Mismatch {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::System => f.write_str("the movie is of another system"),
            Self::Core => f.write_str("the movie is of another core"),
            Self::Profile(profile) => write!(f, "the movie needs the profile {profile}"),
            Self::Epoch(epoch) => write!(f, "the movie needs a build with epoch {epoch}"),
            Self::Schema => f.write_str("the movie needs a build with another state schema"),
            Self::FieldCut => f.write_str("the movie ends its fields elsewhere"),
            Self::Consoles => f.write_str("the movie has other consoles"),
            Self::Medium(role) => write!(f, "another medium: {role}"),
            Self::Firmware(role) => write!(f, "another firmware: {role}"),
            Self::Durable(role) => write!(f, "another save: {role}"),
            Self::Boot(key) => write!(f, "another start value: {key}"),
            Self::Ports => f.write_str("other ports"),
            Self::Entry(id) => write!(f, "another setting: {id}"),
        }
    }
}

impl std::error::Error for Mismatch {}

impl Mismatch {
    /// Whether the user may still ask for an unchecked playback (V1).
    #[must_use]
    pub const fn is_law(&self) -> bool {
        matches!(
            self,
            Self::Core | Self::Profile(_) | Self::Epoch(_) | Self::Schema | Self::FieldCut
        )
    }
}

/// Compare a live machine with the row of a movie, field by field (V1).
/// Entries that only alter the presentation do not bind.
///
/// # Errors
/// Names the first difference.
pub fn compare(movie: &SeatManifest, live: &SeatManifest) -> Result<(), Mismatch> {
    let same = |equal, mismatch: Mismatch| if equal { Ok(()) } else { Err(mismatch) };
    same(movie.system == live.system, Mismatch::System)?;
    let (law, own) = (&movie.law, &live.law);
    same(law.core == own.core, Mismatch::Core)?;
    if law.profile != own.profile {
        return Err(Mismatch::Profile(law.profile.clone()));
    }
    same(law.epoch == own.epoch, Mismatch::Epoch(law.epoch))?;
    same(law.schema == own.schema, Mismatch::Schema)?;
    same(law.field_cut == own.field_cut, Mismatch::FieldCut)?;
    same(
        movie.consoles.len() == live.consoles.len(),
        Mismatch::Consoles,
    )?;
    for (theirs, ours) in movie.consoles.iter().zip(&live.consoles) {
        compare_console(theirs, ours)?;
    }
    compare_entries(&movie.entries, &live.entries)
}

fn compare_console(movie: &Console, live: &Console) -> Result<(), Mismatch> {
    let role = |medium: &Medium| medium.role.clone();
    if movie.name != live.name {
        return Err(Mismatch::Consoles);
    }
    if let Some(medium) = first_difference(&movie.media, &live.media) {
        return Err(Mismatch::Medium(role(medium)));
    }
    if let Some(medium) = first_difference(&movie.firmware, &live.firmware) {
        return Err(Mismatch::Firmware(role(medium)));
    }
    if let Some(image) = first_difference(&movie.durable, &live.durable) {
        return Err(Mismatch::Durable(image.role.clone()));
    }
    if let Some((key, _)) = first_difference(&movie.boot, &live.boot) {
        return Err(Mismatch::Boot(key.clone()));
    }
    if movie.ports == live.ports {
        Ok(())
    } else {
        Err(Mismatch::Ports)
    }
}

/// The first element of `movie` that `live` does not have at its place, or the
/// first one that `live` has besides.
pub(crate) fn first_difference<'a, T: PartialEq>(movie: &'a [T], live: &'a [T]) -> Option<&'a T> {
    let at = movie.iter().zip(live).take_while(|(a, b)| a == b).count();
    movie.get(at).or_else(|| live.get(at))
}

fn compare_entries(movie: &[Entry], live: &[Entry]) -> Result<(), Mismatch> {
    let missing = |from: &[Entry], other: &[Entry]| {
        from.iter()
            .filter(|entry| entry_binds(entry))
            .find(|entry| !other.contains(entry))
            .map(|entry| entry.id.clone())
    };
    match missing(movie, live).or_else(|| missing(live, movie)) {
        Some(id) => Err(Mismatch::Entry(id)),
        None => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row() -> SeatManifest {
        seat_manifest(&mut crate::tests::native(None), "md", &[]).unwrap()
    }

    #[test]
    fn a_comparison_names_the_first_difference() {
        let movie = row();
        assert_eq!(compare(&movie, &row()), Ok(()));
        let changed = |change: fn(&mut SeatManifest)| {
            let mut live = row();
            change(&mut live);
            compare(&movie, &live)
        };
        assert_eq!(
            changed(|live| live.law.epoch += 1),
            Err(Mismatch::Epoch(movie.law.epoch))
        );
        assert_eq!(
            changed(|live| live.consoles[0].media[0].digest[0] ^= 1),
            Err(Mismatch::Medium("cartridge".into()))
        );
        assert_eq!(
            changed(|live| live.consoles[0].durable.clear()),
            Err(Mismatch::Durable("save".into()))
        );
        assert_eq!(
            changed(|live| live.consoles[0].boot[1].1[0] ^= 1),
            Err(Mismatch::Boot("straps".into()))
        );
        assert_eq!(
            changed(|live| live.entries.clear()),
            Err(Mismatch::Entry(
                movie
                    .entries
                    .iter()
                    .find(|entry| entry_binds(entry))
                    .unwrap()
                    .id
                    .clone()
            ))
        );
    }

    /// ADR-0069 M2.
    #[test]
    fn two_dates_are_one_seat_of_a_bench_and_two_starts_of_a_movie() {
        use top_host_api::clock::{CivilTime, ClockSource, ClockStart};
        let seat = |now, away| {
            let start = ClockStart {
                source: ClockSource::Host,
                now: CivilTime::new(now).unwrap(),
                away: vec![("cartridge".into(), away)],
            };
            let mut seat = row();
            seat.consoles[0].boot.extend(start.to_boot());
            seat
        };
        let first = seat(1_000, 0);
        for (other, key) in [
            (seat(90_000, 0), "clock.start"),
            (seat(1_000, 5), "clock.away.cartridge"),
        ] {
            assert_eq!(seat_identity(&first), seat_identity(&other));
            let mismatch = Mismatch::Boot(key.into());
            assert_eq!(compare(&first, &other), Err(mismatch));
        }
        // The option binds in a movie too.
        let mut fixed = seat(1_000, 0);
        fixed.entries.push(Entry {
            id: "gba.rtc".into(),
            ..first
                .entries
                .iter()
                .find(|e| entry_binds(e))
                .unwrap()
                .clone()
        });
        assert_eq!(seat_identity(&first), seat_identity(&fixed));
        let mismatch = Mismatch::Entry("gba.rtc".into());
        assert_eq!(compare(&first, &fixed), Err(mismatch));
        // A console without a clock has the identity that it had.
        assert_eq!(seat_identity(&first), seat_identity(&row()));
    }

    /// `ContentId::digest` has its own vectors (ADR-0066 K3) and does not
    /// follow this format. If a new container version changes the encoding,
    /// this test goes and the vectors stay.
    #[test]
    fn a_content_list_is_encoded_like_the_media_of_a_movie() {
        use top_content::{ContentId, MediumId, MediumScheme, Profile};
        let rows = [
            ("cartridge", MediumScheme::Sha256, [1; 32], 5),
            ("disc", MediumScheme::Fingerprint, [2; 32], 1 << 40),
        ];
        let profile = Profile::from_key("sega.mcd").unwrap();
        let content = ContentId {
            profile,
            media: rows
                .map(|(role, scheme, digest, size)| MediumId {
                    role: role.into(),
                    scheme,
                    digest,
                    size,
                })
                .into(),
        };
        let mut seat = row();
        seat.consoles = vec![top_workbench::Console {
            media: rows
                .map(|(role, scheme, digest, size)| top_workbench::Medium {
                    role: role.into(),
                    scheme: match scheme {
                        MediumScheme::Sha256 => top_workbench::DigestScheme::Sha256,
                        MediumScheme::Fingerprint => top_workbench::DigestScheme::Fingerprint,
                    },
                    digest,
                    size,
                })
                .into(),
            ..top_workbench::Console::default()
        }];
        let movie = seat.media_bytes();
        // The movie adds the length of an empty firmware list.
        let media = movie.strip_suffix(&[0; 8]).unwrap();
        let key = profile.key();
        let mut sha = Sha256::new();
        sha.update(b"topemu/content/v1\0");
        sha.update((key.len() as u64).to_be_bytes());
        sha.update(key);
        sha.update(media);
        assert_eq!(content.digest(), <[u8; 32]>::from(sha.finalize()));
    }

    #[test]
    fn a_presentation_entry_does_not_bind() {
        let movie = row();
        let mut live = row();
        let entry = live
            .entries
            .iter_mut()
            .find(|entry| !entry_binds(entry))
            .unwrap();
        entry.value = "another".into();
        assert_eq!(compare(&movie, &live), Ok(()));
    }

    /// ADR-0043 §6.2: how a side got the image does not matter.
    #[test]
    fn an_overlay_and_a_patched_file_with_one_result_are_the_same_seat() {
        let patched = |index, value: &str, digests| Entry {
            value: value.into(),
            ..top_host_api::patch_entry(index, digests)
        };
        let seat = |content: &[Entry]| {
            seat_manifest(&mut crate::tests::native(None), "md", content).unwrap()
        };
        let result: [u8; 32] = row().consoles[0].media[0].digest;
        let overlay = seat(&[
            patched(0, "first.pack 1.0", vec![[1; 32], [2; 32], [3; 32]]),
            patched(1, "second.pack 2.1", vec![[3; 32], [4; 32], result]),
        ]);
        let file = seat(&[patched(0, "", vec![[1; 32], [5; 32], result])]);
        let finished = seat(&[]);
        for (a, b) in [(&overlay, &file), (&file, &finished), (&finished, &overlay)] {
            assert_ne!(a.entries, b.entries);
            assert_eq!(seat_identity(a), seat_identity(b));
            assert_eq!(compare(a, b), Ok(()));
            assert_eq!(compare(b, a), Ok(()));
        }
    }

    #[test]
    fn an_oversized_movie_file_is_refused_without_reading_it_whole() {
        struct CountingZeros {
            read: u64,
        }
        impl io::Read for CountingZeros {
            fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
                buf.fill(0);
                self.read += buf.len() as u64;
                Ok(buf.len())
            }
        }

        let dir = tempfile::tempdir().unwrap();
        let small = dir.path().join("small.topmovie");
        fs::write(&small, b"TOPM").unwrap();
        assert_eq!(read_file(&small).unwrap(), b"TOPM");

        let oversized = dir.path().join("oversized.topmovie");
        let file = fs::File::create(&oversized).unwrap();
        file.set_len(MAX_MOVIE_FILE_BYTES + 1).unwrap();
        drop(file);
        assert_eq!(
            read_file(&oversized).unwrap_err().kind(),
            io::ErrorKind::InvalidData
        );

        let mut source = CountingZeros { read: 0 };
        let error = read_stream_bounded(&mut source, 16, 0).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::InvalidData);
        assert!(source.read <= 17, "read {} bytes", source.read);

        assert_eq!(
            read_file(dir.path()).unwrap_err().kind(),
            io::ErrorKind::InvalidData
        );
        assert_eq!(
            read_file(&dir.path().join("missing.topmovie"))
                .unwrap_err()
                .kind(),
            io::ErrorKind::NotFound
        );
    }
}
