// SPDX-License-Identifier: MPL-2.0
//! Packs — the envelope of graphics packs and content overlays, format 1.
//!
//! # Used in
//!
//! Host-side content loading in `top-content`. This is not hardware
//! behaviour: the format is this project's own, specified by ADR-0043. No
//! pack or patch loader of another program was consulted.
//!
//! # Overview
//!
//! A pack is a folder with a hand-written `pack.toml`, or a zip of one.
//! [`Pack::open`] reads the manifest into a typed [`Manifest`] and finds
//! every file it names; it decodes no picture, so a library scan may call
//! it. [`Pack::picture`] decodes the picture of one rule. [`check`] is the
//! author's tool: every fault of a pack, pictures included, and its digest.
//!
//! Nothing here reaches a running game. The compositor, the sector layer and
//! the patch chain read [`Manifest`] and add no key to it.
//!
//! # Behaviour and quirks
//!
//! 1. **Root** (§2.1). `pack.toml` is at the root of the folder or zip, or a
//!    zip holds it in exactly one of its root folders.
//! 2. **Names** (§2.1). Compared in Unicode NFC and case-sensitively on
//!    every host, from the folder's or zip's own listing and never by asking
//!    the filesystem. Two names equal in NFC make the pack unusable, in a
//!    folder as in a zip. Ignored names cannot be named by a manifest.
//! 3. **Links** (§2.1). A named file that is a symbolic link, or lies beneath
//!    one, is refused. A link that nothing names is ignored.
//! 4. **Unknown keys** (§2.4) are errors, and so is a known key in a pack or
//!    overlay form that has no use for it.
//!    An overlay that lists no change is refused too (amendment of
//!    2026-12-23).
//! 5. **Newer format** (§2.4). Checked first, and then reported alone.
//! 6. **Digest** `pack-digest-v1` (§2.5, frozen). SHA-256 of `TOP-PACK`, a
//!    zero byte, `u32` 1, the `u32` count of files, then for each file in
//!    ascending order of its path bytes: `u32` path length, path, `u64` file
//!    length and the file's SHA-256. Integers are little-endian. The files
//!    are `pack.toml` and each one it names, once, under the path as written.
//!    A file named by two spellings that only NFC unites is refused, because
//!    the definition gives it no single path.
//! 7. **Pictures** (§3.3). `colours = "game"` takes an indexed PNG of at most
//!    64 colours; `"own"` takes 8-bit RGB, RGBA or grey with alpha.
//!
//! The key set of format 1 and `pack-digest-v1` are frozen. A change to
//! either is a new `format` or a new version name, never an edit.
//!
//! # Known unknowns
//!
//! - None recorded.
//!
//! # References
//!
//! 1. ADR-0043, "Graphics packs, content overlays and FMV replacement",
//!    §2, §3.2, §3.3, §4.5 and §8.4.
//! 2. [TOML 1.0.0](https://toml.io/en/v1.0.0). The parser also accepts what
//!    TOML 1.1 adds.
//! 3. [PNG, third edition](https://www.w3.org/TR/png-3/).

mod error;
mod manifest;
mod parse;
mod picture;
mod source;
#[cfg(test)]
mod tests;

use std::{
    collections::{BTreeMap, HashMap, btree_map},
    fmt,
    io::{self, Read},
    path::Path,
};

use sha2::{Digest, Sha256};

pub use error::{PackError, PathFault, PictureForm, Problem};
pub use manifest::{
    Asset, Body, ByteRange, CellKey, Colours, Conditions, FORMAT, FileReplacement, Flip, Game,
    GameIdentity, Graphics, GraphicsSystem, Grid, Layer, Manifest, Matching, Overlay, PaletteKey,
    Place, Rule, SectorMode, SectorRange, Volume,
};
pub use picture::{Picture, Pixels};

use source::{Lookup, Source};

/// The manifest's file name.
const MANIFEST: &str = "pack.toml";
/// Bounds the memory one manifest can ask for.
const MAX_MANIFEST: u64 = 16 << 20;
/// Bounds the memory one compressed picture can ask for.
const MAX_PICTURE_FILE: u64 = 64 << 20;

/// `pack-digest-v1`: what a pack does, whatever container it is in.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct PackDigest(pub [u8; 32]);

impl fmt::Display for PackDigest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.iter().try_for_each(|byte| write!(f, "{byte:02x}"))
    }
}

/// Length and SHA-256 of one file.
type FileDigest = (u64, [u8; 32]);

/// An open pack whose manifest is valid and whose named files exist.
pub struct Pack {
    source: Source,
    manifest: Manifest,
    assets: Vec<Asset>,
    /// Of the manifest bytes that were parsed.
    manifest_digest: FileDigest,
}

/// Everything [`check`] has to say about a pack.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Report {
    /// The pack's name, or its file name while the manifest cannot tell.
    pub pack: String,
    /// Absent when the manifest or a file it names is refused. A pack whose
    /// only faults are in its pictures has one.
    pub digest: Option<PackDigest>,
    pub errors: Vec<PackError>,
}

/// Validate a pack and decode each of its pictures.
#[must_use]
pub fn check(path: &Path) -> Report {
    let (pack, mut errors, name) = load(path);
    let mut digest = None;
    if let Some(mut pack) = pack {
        if errors.is_empty() {
            match pack.digest() {
                Ok(value) => digest = Some(value),
                Err(error) => errors.push(error),
            }
        }
        for index in 0..pack.rules().len() {
            // A picture that is not there has been reported already.
            let image = &pack.rules()[index].image.path;
            if matches!(pack.source.lookup(image), Lookup::File)
                && let Err(faults) = pack.picture(index)
            {
                errors.extend(faults);
            }
        }
    }
    Report {
        pack: name,
        digest,
        errors,
    }
}

impl Pack {
    /// Open a folder or a zip and validate its manifest. Pictures are not
    /// decoded.
    ///
    /// # Errors
    /// Every fault of the envelope and the manifest, and every named file
    /// that is absent or refused.
    pub fn open(path: &Path) -> Result<Self, Vec<PackError>> {
        match load(path) {
            (Some(pack), errors, _) if errors.is_empty() => Ok(pack),
            (_, errors, _) => Err(errors),
        }
    }

    #[must_use]
    pub const fn manifest(&self) -> &Manifest {
        &self.manifest
    }

    fn rules(&self) -> &[Rule] {
        match &self.manifest.body {
            Body::Graphics(graphics) => &graphics.rules,
            Body::Overlay(_) => &[],
        }
    }

    /// Compute `pack-digest-v1`. Reads every named file.
    ///
    /// # Errors
    /// A file that cannot be read.
    pub fn digest(&mut self) -> Result<PackDigest, PackError> {
        let mut files = BTreeMap::from([(MANIFEST.to_owned(), self.manifest_digest)]);
        for index in 0..self.assets.len() {
            let asset = self.assets[index].clone();
            if let btree_map::Entry::Vacant(place) = files.entry(asset.path.clone()) {
                place.insert(self.read_with(&asset, |reader, _| hash(reader))?);
            }
        }
        let count = |length: usize| u32::try_from(length).unwrap_or(u32::MAX).to_le_bytes();
        let mut all = Sha256::new();
        all.update(b"TOP-PACK\0");
        all.update(1_u32.to_le_bytes());
        all.update(count(files.len()));
        for (path, (length, digest)) in &files {
            all.update(count(path.len()));
            all.update(path.as_bytes());
            all.update(length.to_le_bytes());
            all.update(digest);
        }
        Ok(PackDigest(all.finalize().into()))
    }

    /// Lend a named file's content to `read`, with the length its folder or
    /// zip declares. A zip member is decompressed as it is read.
    ///
    /// # Errors
    /// A file that cannot be read, or an error of `read`.
    pub fn read_with<T>(
        &mut self,
        asset: &Asset,
        read: impl FnOnce(&mut dyn Read, u64) -> io::Result<T>,
    ) -> Result<T, PackError> {
        self.source
            .read_with(&asset.path, read)
            .map_err(|error| PackError {
                pack: self.manifest.name.clone(),
                line: Some(asset.line),
                problem: Problem::FileUnreadable {
                    path: asset.path.clone(),
                    reason: error.to_string(),
                },
            })
    }

    /// Read a named file whole.
    ///
    /// # Errors
    /// A file that cannot be read or is longer than `limit` bytes.
    pub fn read(&mut self, asset: &Asset, limit: u64) -> Result<Vec<u8>, PackError> {
        self.read_with(asset, |reader, _| read_whole(reader, limit))
    }

    /// Decode the picture of a rule of a graphics pack, after checking its
    /// size against the rule's grid and its form against the rule's colours.
    ///
    /// # Errors
    /// Every static fault of the picture.
    ///
    /// # Panics
    /// If the pack has no rule of that index.
    pub fn picture(&mut self, rule: usize) -> Result<Picture, Vec<PackError>> {
        let Body::Graphics(graphics) = &self.manifest.body else {
            panic!("an overlay has no rules");
        };
        let scale = graphics.scale;
        let rule = graphics.rules[rule].clone();
        let bytes = self
            .read(&rule.image, MAX_PICTURE_FILE)
            .map_err(|error| vec![error])?;
        let wanted = picture::Wanted {
            path: &rule.image.path,
            grid: &rule.grid,
            scale,
            colours: rule.colours,
        };
        picture::decode(&bytes, &wanted).map_err(|problems| {
            problems
                .into_iter()
                .map(|problem| PackError {
                    pack: self.manifest.name.clone(),
                    line: Some(rule.image.line),
                    problem,
                })
                .collect()
        })
    }
}

/// Open as much of a pack as its faults allow, with the name to call it by.
fn load(path: &Path) -> (Option<Pack>, Vec<PackError>, String) {
    let file_name = path
        .file_name()
        .unwrap_or(path.as_os_str())
        .to_string_lossy()
        .into_owned();
    let whole = |problems: Vec<Problem>| {
        let errors = problems
            .into_iter()
            .map(|problem| PackError {
                pack: file_name.clone(),
                line: None,
                problem,
            })
            .collect();
        (None, errors, file_name.clone())
    };
    let mut source = match Source::open(path) {
        Ok(source) => source,
        Err(problems) => return whole(problems),
    };
    match source.lookup(MANIFEST) {
        Lookup::File => {}
        Lookup::Link => {
            return whole(vec![Problem::Link {
                path: MANIFEST.into(),
            }]);
        }
        Lookup::NotAFile | Lookup::Missing { .. } => {
            return whole(vec![Problem::NoManifest { found: None }]);
        }
    }
    let bytes = source.read_with(MANIFEST, |reader, _| {
        let mut bytes = Vec::new();
        reader.take(MAX_MANIFEST + 1).read_to_end(&mut bytes)?;
        Ok(bytes)
    });
    let bytes = match bytes {
        Ok(bytes) => bytes,
        Err(error) => {
            return whole(vec![Problem::FileUnreadable {
                path: MANIFEST.into(),
                reason: error.to_string(),
            }]);
        }
    };
    if bytes.len() as u64 > MAX_MANIFEST {
        return whole(vec![Problem::ManifestTooLarge {
            limit: MAX_MANIFEST,
        }]);
    }
    let text = match std::str::from_utf8(&bytes) {
        Ok(text) => text,
        Err(error) => return whole(vec![Problem::Syntax(error.to_string())]),
    };

    let parsed = parse::parse(text);
    let name = parsed.name.unwrap_or(file_name);
    let mut faults: Vec<(u32, Problem)> = parsed
        .faults
        .into_iter()
        .map(|fault| (fault.line, fault.problem))
        .collect();
    faults.extend(missing_files(&source, &parsed.assets));
    faults.sort_by_key(|&(line, _)| line);
    let errors = faults
        .into_iter()
        .map(|(line, problem)| PackError {
            pack: name.clone(),
            line: Some(line),
            problem,
        })
        .collect();
    let pack = parsed.manifest.map(|manifest| Pack {
        source,
        manifest,
        assets: parsed.assets,
        manifest_digest: (bytes.len() as u64, Sha256::digest(&bytes).into()),
    });
    (pack, errors, name)
}

fn missing_files(source: &Source, assets: &[Asset]) -> Vec<(u32, Problem)> {
    let mut spellings: HashMap<String, &str> = HashMap::new();
    let mut faults = Vec::new();
    for asset in assets {
        let path = asset.path.clone();
        let problem = match source.lookup(&path) {
            Lookup::File => {
                let first = *spellings
                    .entry(source::normalised(&path))
                    .or_insert(&asset.path);
                if first == path {
                    continue;
                }
                Problem::TwoSpellings {
                    path,
                    other: first.to_owned(),
                }
            }
            Lookup::Link => Problem::Link { path },
            Lookup::NotAFile => Problem::NotAFile { path },
            Lookup::Missing { found } => Problem::MissingFile { path, found },
        };
        faults.push((asset.line, problem));
    }
    faults
}

fn read_whole(reader: &mut dyn Read, limit: u64) -> io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    reader
        .take(limit.saturating_add(1))
        .read_to_end(&mut bytes)?;
    if bytes.len() as u64 > limit {
        return Err(io::Error::other(format!("it is larger than {limit} bytes")));
    }
    Ok(bytes)
}

fn hash(reader: &mut dyn Read) -> io::Result<FileDigest> {
    let mut digest = Sha256::new();
    let mut length = 0;
    let mut buffer = vec![0; 64 << 10];
    loop {
        match reader.read(&mut buffer) {
            Ok(0) => return Ok((length, digest.finalize().into())),
            Ok(count) => {
                digest.update(&buffer[..count]);
                length += count as u64;
            }
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            Err(error) => return Err(error),
        }
    }
}
