// SPDX-License-Identifier: MPL-2.0
//! Effective GBA Game Pak content, shared by file and in-memory hosts.

use std::{io, path::Path};

use sha2::{Digest, Sha256};
use top_core::gba::{
    GBA_MULTIBOOT_IMAGE_MAX, GBA_MULTIBOOT_IMAGE_MIN, MediaId,
    cart::{ROM_MAX, video_pak},
};

use crate::{
    Family, FamilyChoice, Source,
    patch::{self, PatchError, PatchFormat},
};

pub use top_cart::gba::{
    BoardProfile, CatalogRecord, FlashId, Header, Overrides, SaveHardware, SaveMarker,
    SaveResolution, SaveSource, SaveStatus, catalog_record, header, resolve, scan_markers,
};

/// The size of a GBA Video pak, the only image past the 32 MiB cartridge window.
pub const VIDEO_PAK_BYTES: usize = video_pak::IMAGE_MAX;

/// An explicitly supplied content patch.
pub struct ContentPatch<'a> {
    pub format: PatchFormat,
    pub bytes: &'a [u8],
}

/// What a GBA file holds, from its name. A multiboot image has no content
/// signature of its own: it shares the cartridge header.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ImageKind {
    #[default]
    Cartridge,
    /// A `.mb` program for EWRAM, started over the cable or by the direct
    /// preset.
    Multiboot,
}

impl ImageKind {
    /// `path` is the game's own name, the member name for archived games.
    #[must_use]
    pub fn of(path: &Path) -> Self {
        if path
            .extension()
            .is_some_and(|extension| extension.eq_ignore_ascii_case("mb"))
        {
            Self::Multiboot
        } else {
            Self::Cartridge
        }
    }

    /// The library badge of this kind.
    #[must_use]
    pub const fn badge(self) -> Option<&'static str> {
        match self {
            Self::Cartridge => None,
            Self::Multiboot => Some("Multiboot"),
        }
    }
}

pub struct Payload {
    pub kind: ImageKind,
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
    if bytes.is_empty() || bytes.len() > VIDEO_PAK_BYTES {
        return Err(LoadError::Size);
    }
    let id = MediaId {
        len: bytes.len() as u64,
        sha256: Sha256::digest(&bytes).into(),
    };
    // Only a catalogued Video pak has the mapper that reaches past the window.
    if bytes.len() > ROM_MAX && !catalog_record(&id.sha256).is_some_and(|record| record.video_pak) {
        return Err(LoadError::Size);
    }
    Ok(Payload {
        kind: ImageKind::Cartridge,
        bytes: bytes.into_boxed_slice(),
        id,
        imported_patch,
    })
}

/// Read a loose cartridge, multiboot image or archive member, then prepare the
/// effective bytes.
///
/// # Errors
/// Refuses unresolved and foreign media, invalid archive members and patches,
/// and multiboot images outside the transferable sizes.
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
    let mut payload = prepare(bytes, patch)?;
    payload.kind = ImageKind::of(source.game_path());
    if payload.kind == ImageKind::Multiboot
        && !(GBA_MULTIBOOT_IMAGE_MIN..=GBA_MULTIBOOT_IMAGE_MAX).contains(&payload.bytes.len())
    {
        return Err(LoadError::Size);
    }
    Ok((payload, source))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs, fs::File, io::Write};
    use zip::{ZipWriter, write::SimpleFileOptions};

    #[test]
    fn loose_and_archived_gba_payloads_keep_the_patched_identity() {
        let dir = tempfile::tempdir().unwrap();
        let mut image = vec![0; 512];
        image[..4].copy_from_slice(&0xeaff_fffeu32.to_le_bytes());
        let loose = dir.path().join("test.AGB");
        fs::write(&loose, &image).unwrap();
        let archive = dir.path().join("test.zip");
        let mut zip = ZipWriter::new(File::create(&archive).unwrap());
        zip.start_file("nested/test.gba", SimpleFileOptions::default())
            .unwrap();
        zip.write_all(&image).unwrap();
        zip.finish().unwrap();
        let ips = b"PATCH\x00\x00\x20\x00\x02\x42\x91EOF";
        let mut expected = image.clone();
        expected[0x20..0x22].copy_from_slice(&[0x42, 0x91]);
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
            verify_boot(payload);
        }
    }

    #[test]
    fn an_unlisted_image_past_the_cartridge_window_is_refused() {
        assert!(matches!(
            prepare(vec![0; ROM_MAX + 2], None),
            Err(LoadError::Size)
        ));
        assert!(prepare(vec![0; ROM_MAX], None).is_ok());
    }

    fn verify_boot(payload: Payload) {
        use std::num::NonZeroU64;
        use top_core::{
            System,
            gba::{
                GBA_BEHAVIOR_EPOCH, Gba, GbaConfig, GbaConsole, GbaContent, GbaCut, GbaDebugExt,
                GbaEntry, GbaExt, GbaFirmwareSource, GbaIdentity, Size, layout_identity,
                resolve_gba_firmware,
            },
        };

        let (boot, bios) =
            resolve_gba_firmware(GbaFirmwareSource::Open, GbaEntry::DirectCart, None).unwrap();
        let cart = top_core::gba::GbaCartConfig::default();
        let mut system = System::<Gba>::new_gba(GbaConfig {
            identity: GbaIdentity {
                console: GbaConsole::Agb001,
                boot,
                content: GbaContent::Cartridge(payload.id),
                save_hardware: SaveHardware::None,
                wiring_sha256: GbaConfig::wiring_digest(SaveHardware::None, &cart),
                extensions_sha256: [0; 32],
                behavior_epoch: GBA_BEHAVIOR_EPOCH,
                schema_sha256: layout_identity(),
                clock_rev: 1,
                tie_rev: 1,
                frame_cut_rev: 1,
                audio_rev: 1,
            },
            instance: NonZeroU64::MIN,
            bios,
            rom: payload.bytes,
            cartridge: cart,
        })
        .unwrap();
        let end = GbaCut::new(24_000);
        assert_eq!(system.run_to(end, &mut ()).unwrap(), end);
        assert_eq!(
            system.debug_peek(end, 0x0800_0020, Size::Word).unwrap(),
            0x9142
        );
    }

    #[test]
    fn mb_files_resolve_as_multiboot_images_with_a_badge() {
        let dir = tempfile::tempdir().unwrap();
        let image = vec![0; 0x200];
        let loose = dir.path().join("test.MB");
        fs::write(&loose, &image).unwrap();
        let archive = dir.path().join("test.zip");
        let mut zip = ZipWriter::new(File::create(&archive).unwrap());
        zip.start_file("nested/test.mb", SimpleFileOptions::default())
            .unwrap();
        zip.write_all(&image).unwrap();
        zip.finish().unwrap();
        for source in [Source::file(loose), Source::file(archive)] {
            let (payload, _) = load(&source, FamilyChoice::Auto, None).unwrap();
            assert_eq!(payload.kind, ImageKind::Multiboot);
            assert_eq!(payload.kind.badge(), Some("Multiboot"));
            assert_eq!(&*payload.bytes, &image);
        }
        // 256 KiB is the last size EWRAM holds; below 200 bytes there is no
        // entry word.
        for (len, fits) in [
            (0xc7, false),
            (0xc8, true),
            (0x4_0000, true),
            (0x4_0001, false),
        ] {
            let path = dir.path().join("size.mb");
            fs::write(&path, vec![0; len]).unwrap();
            let loaded = load(&Source::file(path), FamilyChoice::Auto, None);
            assert_eq!(loaded.is_ok(), fits, "{len:#x}");
        }
        assert_eq!(ImageKind::of(Path::new("game.gba")).badge(), None);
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
