// SPDX-License-Identifier: MPL-2.0
//! Effective GBA Game Pak content, shared by file and in-memory hosts.

use std::io;

use sha2::{Digest, Sha256};
use top_core::gba::{MediaId, cart::ROM_MAX};

use crate::{
    Family, FamilyChoice, Source,
    patch::{self, PatchError, PatchFormat},
};

pub use top_cart::gba::{
    BoardProfile, CatalogRecord, FlashId, Header, Overrides, SaveHardware, SaveMarker,
    SaveResolution, SaveSource, SaveStatus, header, resolve, scan_markers,
};

/// An explicitly supplied content patch.
pub struct ContentPatch<'a> {
    pub format: PatchFormat,
    pub bytes: &'a [u8],
}

pub struct Payload {
    pub bytes: Box<[u8]>,
    pub id: MediaId,
    pub imported_patch: bool,
}

#[derive(Debug)]
pub enum LoadError {
    Source(io::Error),
    Family,
    Size,
    Patch(PatchError),
}

/// Prepare already-selected cartridge bytes, optionally applying IPS/BPS/UPS.
/// The effective digest always covers the bytes after patching.
///
/// # Errors
/// Refuses invalid patches and payloads outside the cartridge size limit.
pub fn prepare(mut bytes: Vec<u8>, patch: Option<ContentPatch<'_>>) -> Result<Payload, LoadError> {
    let imported_patch = patch.is_some();
    if let Some(request) = patch {
        bytes = patch::apply(request.format, &bytes, request.bytes).map_err(LoadError::Patch)?;
    }
    if bytes.is_empty() || bytes.len() > ROM_MAX {
        return Err(LoadError::Size);
    }
    let id = MediaId {
        len: bytes.len() as u64,
        sha256: Sha256::digest(&bytes).into(),
    };
    Ok(Payload {
        bytes: bytes.into_boxed_slice(),
        id,
        imported_patch,
    })
}

/// Read a loose cartridge or archive member, then prepare the effective bytes.
///
/// # Errors
/// Refuses unresolved and foreign media, invalid archive members and patches.
pub fn load(
    source: &Source,
    choice: FamilyChoice,
    patch: Option<ContentPatch<'_>>,
) -> Result<(Payload, Source), LoadError> {
    let (bytes, source) = source.read_gba(choice).map_err(LoadError::Source)?;
    let resolution =
        crate::identify_family(Some(source.game_path()), &bytes, bytes.len() as u64, None)
            .and_then(|candidate| candidate.resolve(choice))
            .map_err(|_| LoadError::Family)?;
    if resolution.family != Family::GameBoyAdvance {
        return Err(LoadError::Family);
    }
    Ok((prepare(bytes, patch)?, source))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs, fs::File, io::Write};
    use zip::{ZipWriter, write::SimpleFileOptions};

    #[test]
    fn loose_and_archived_gba_payloads_keep_the_patched_identity() {
        let dir = tempfile::tempdir().unwrap();
        let image = vec![0; 512];
        let loose = dir.path().join("test.AGB");
        fs::write(&loose, &image).unwrap();
        let archive = dir.path().join("test.zip");
        let mut zip = ZipWriter::new(File::create(&archive).unwrap());
        zip.start_file("nested/test.gba", SimpleFileOptions::default())
            .unwrap();
        zip.write_all(&image).unwrap();
        zip.finish().unwrap();
        let ips = b"PATCH\x00\x00\x01\x00\x02\x42\x91EOF";
        let mut expected = image.clone();
        expected[1..3].copy_from_slice(&[0x42, 0x91]);
        for source in [Source::file(loose), Source::file(archive)] {
            let (payload, _) = load(
                &source,
                FamilyChoice::Auto,
                Some(ContentPatch {
                    format: PatchFormat::Ips,
                    bytes: ips,
                }),
            )
            .unwrap();
            assert!(payload.imported_patch);
            assert_eq!(&*payload.bytes, &expected);
            assert_eq!(
                payload.id.sha256,
                <[u8; 32]>::from(Sha256::digest(&expected))
            );
            assert_eq!(payload.id.len, 512);
        }
    }

    #[test]
    fn bin_requires_a_gba_choice_even_in_an_archive() {
        let dir = tempfile::tempdir().unwrap();
        let image = vec![0; 512];
        let loose = dir.path().join("test.bin");
        fs::write(&loose, &image).unwrap();
        let archive = dir.path().join("test.zip");
        let mut zip = ZipWriter::new(File::create(&archive).unwrap());
        zip.start_file("test.bin", SimpleFileOptions::default())
            .unwrap();
        zip.write_all(&image).unwrap();
        zip.finish().unwrap();
        for source in [Source::file(loose), Source::file(archive)] {
            assert!(load(&source, FamilyChoice::Auto, None).is_err());
            let (payload, _) = load(
                &source,
                FamilyChoice::Explicit(Family::GameBoyAdvance),
                None,
            )
            .unwrap();
            assert_eq!(&*payload.bytes, &image);
        }
    }
}
