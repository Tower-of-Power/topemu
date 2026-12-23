// SPDX-License-Identifier: MPL-2.0
//! Find the moved discs of a saved pairing by their content.
//!
//! A pairing keeps each disc's canonical fingerprint, which is the same for
//! every image of one disc, so a renamed, moved or converted image can be
//! recognised. The search reads every sector of the images it tries. It runs
//! only when the player asks for it, on a worker, and over the images the
//! library already lists: it never walks a folder.
//!
//! The disc identity cache makes a repeated search cheap. An image it has
//! already read is not hashed again while its files are unchanged.
use std::{
    collections::HashSet,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU32, AtomicU64, Ordering},
};

use top_content::{ErrorKind, ImportOptions, PairedDisc, Source};
use top_runtime::config::Config;

use super::{Edit, disc_failure, invalid_pair, ngcd, saved};
use crate::{
    folders::Folders,
    game_key,
    launch::Refusal,
    load_error::{self, PairingProblem, Problem},
    pairing::{Mode1, portable_cue},
};

/// How far a search is, written by its worker and read by the dialog.
#[derive(Default)]
pub(crate) struct Progress {
    image: AtomicU32,
    images: AtomicU32,
    /// Total frames of the current image, then the frames read, 32 bits each.
    frames: AtomicU64,
}

impl Progress {
    fn start(&self, image: u32, images: u32) {
        self.frames.store(0, Ordering::Relaxed);
        self.images.store(images, Ordering::Relaxed);
        self.image.store(image, Ordering::Relaxed);
    }

    fn frames(&self, done: u32, total: u32) {
        self.frames
            .store(u64::from(total) << 32 | u64::from(done), Ordering::Relaxed);
    }

    /// The image being read, how many there are to read, and the percentage
    /// of this one.
    pub(crate) fn read(&self) -> (u32, u32, u64) {
        let frames = self.frames.load(Ordering::Relaxed);
        let done = frames & u64::from(u32::MAX);
        (
            self.image.load(Ordering::Relaxed),
            self.images.load(Ordering::Relaxed),
            (done * 100).checked_div(frames >> 32).unwrap_or(0),
        )
    }
}

/// Look among `images` for the discs of `source`'s saved pairing whose files
/// are gone. The edit changes only the paths of those discs: their order and
/// fingerprints stay, and with them the slots and Backup RAM.
///
/// A disc that is present but holds other content refuses the search. The
/// player may have replaced it on purpose.
///
/// # Errors
/// The refusal names the first disc that was not found. A cancelled search
/// is refused too, and its caller has stopped listening by then.
pub(crate) fn find(
    config: &Config,
    folders: &Folders,
    source: &Source,
    images: &[PathBuf],
    cancelled: &(dyn Fn() -> bool + Sync),
    progress: &Progress,
) -> Result<Edit, Refusal> {
    let (bytes, source) = super::read(source)
        .map_err(|error| Refusal::new(source, None, load_error::unreadable(&error)))?;
    let key = game_key(&bytes);
    let pair = saved(config, &source, &key)?
        .ok_or_else(|| invalid_pair(&source, "The cartridge has no saved pairing."))?;
    let streaming = ngcd::stream_options(folders, config);
    let directory = source.path.parent().unwrap_or(Path::new("."));
    let mut members = pair.members().to_vec();
    let mut missing = Vec::new();
    for (index, member) in members.iter().enumerate() {
        let path = directory.join(&member.path);
        match top_content::open_paired_disc(
            &path,
            Some(&member.fingerprint),
            &ImportOptions::cancelling(cancelled),
            &streaming,
        ) {
            Ok(_) => {}
            Err(error) if error.kind() == ErrorKind::MissingMember => missing.push(index),
            Err(error) => {
                return Err(disc_failure(
                    &source,
                    index + 1,
                    &path,
                    error.kind(),
                    &error,
                ));
            }
        }
    }

    let images = ordered(&source, &members, &missing, images);
    let total = u32::try_from(images.len()).unwrap_or(u32::MAX);
    let report = |done, total| progress.frames(done, total);
    let options = ImportOptions::cancelling(cancelled).with_progress(&report);
    let mut seen = HashSet::new();
    for (number, path) in (1..).zip(&images) {
        let Some(&first) = missing.first() else {
            break;
        };
        progress.start(number, total);
        // A listed file can be gone, and two links can name one file.
        let Ok(canonical) = std::fs::canonicalize(path) else {
            continue;
        };
        if !seen.insert(canonical.clone()) {
            continue;
        }
        let disc = match top_content::open_paired_disc(&canonical, None, &options, &streaming) {
            Ok(disc) => disc,
            Err(error) if error.kind() == ErrorKind::Cancelled => {
                return Err(disc_failure(&source, first + 1, path, error.kind(), &error));
            }
            // An image that does not open is not the disc.
            Err(_) => continue,
        };
        let fingerprint = disc.fingerprint();
        if let Some(at) = missing
            .iter()
            .position(|&index| members[index].fingerprint == fingerprint)
        {
            members[missing.remove(at)].path =
                portable_cue(&source.path, path).map_err(|error| invalid_pair(&source, error))?;
        }
    }
    if let Some(&index) = missing.first() {
        return Err(not_found(&source, index + 1, &members[index], total));
    }
    let pair = Mode1::new(&source, members).map_err(|error| invalid_pair(&source, error))?;
    Ok(Edit {
        source,
        key,
        pair: Some(pair),
    })
}

/// The order to try `images` in: those named like a missing disc, then those
/// nearest the cartridge, then by path. The first match is used, so copies of
/// one disc always give the same choice.
#[allow(clippy::similar_names)]
fn ordered(
    source: &Source,
    members: &[PairedDisc],
    missing: &[usize],
    images: &[PathBuf],
) -> Vec<PathBuf> {
    let names = missing
        .iter()
        .filter_map(|&index| members[index].path.file_name())
        .collect::<HashSet<_>>();
    let mut images = images.to_vec();
    images.sort_by_cached_key(|path| {
        let named = path.file_name().is_some_and(|name| names.contains(name));
        let steps = portable_cue(&source.path, path)
            .map_or(usize::MAX, |relative| relative.components().count());
        (!named, steps, path.clone())
    });
    images
}

/// The search does not offer itself again: the library has to change first.
fn not_found(source: &Source, number: usize, member: &PairedDisc, images: u32) -> Refusal {
    Refusal::new(
        source,
        None,
        Problem::pairing(
            PairingProblem::Disc {
                number,
                kind: ErrorKind::MissingMember,
            },
            format!(
                "Disc {number} in this Mega CD pairing is not in your library. Add the folder it is in to the library and search again, or choose the disc again."
            ),
            format!(
                "{}: no match among {images} disc images",
                member.path.display()
            ),
        ),
    )
}
