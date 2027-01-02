// SPDX-License-Identifier: MPL-2.0
//! Intellivision firmware selection for a desktop or headless launch
//! (ADR-0050). A model selects its Executive. The GROM and the optional
//! Intellivoice and ECS ROMs are common to all three consoles. The ECS
//! accepts either the three identified segments or their concatenation
//! (U-4304). No image is selected by filename.
//!
//! This project's open boot firmware can start homebrew that does not call
//! the Executive ([`resolve_for_cartridge`], ADR-0050). The stock images win
//! whenever they are complete, unless the player asks for the open ones.

use std::{
    fmt, io,
    num::NonZeroU64,
    path::{Path, PathBuf},
};

use sha1::Sha1;
use sha2::{Digest as _, Sha256};
use top_content::{
    firmware::{
        Folder, Slot,
        identity::local_first,
        intv::{image, slots},
    },
    intv::{BoardProfile, Cartridge, Firmware, FirmwareRole, cartridge, firmware, open_firmware},
};
use top_core::intv::{ECS_ROM_WORDS, FIRMWARE, FirmwareIdentity, Units};
use top_session::{
    IntvSession,
    intv::{IntvBoot, JLP_FLASH_SAVE, SAVES},
};

use crate::{
    content_key,
    save_media::{Attached, FileSize, SaveFolder, SaveStore},
    save_names::{Holder, save_files},
};

/// Missing console slots and individually identified ECS segments. The
/// latter have no desktop slot and are found by content in the BIOS folder.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct MissingImages {
    pub slots: Vec<(Slot, FirmwareIdentity)>,
    pub ecs: Vec<FirmwareIdentity>,
}

impl MissingImages {
    /// Iterate over the configurable BIOS slots for the desktop.
    pub fn iter(&self) -> std::slice::Iter<'_, (Slot, FirmwareIdentity)> {
        self.slots.iter()
    }
}

impl<'a> IntoIterator for &'a MissingImages {
    type Item = &'a (Slot, FirmwareIdentity);
    type IntoIter = std::slice::Iter<'a, (Slot, FirmwareIdentity)>;

    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}

/// Why the firmware could not be read. The text names an image by its length
/// and digest and never by a file path.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum FirmwareError {
    /// These images were not found.
    Missing(MissingImages),
    /// The file chosen for a slot is not its image, or cannot be read.
    Unusable {
        slot: Slot,
        image: FirmwareIdentity,
        detail: String,
    },
}

impl fmt::Display for FirmwareError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let name = |f: &mut fmt::Formatter<'_>, slot: Slot, image: &FirmwareIdentity| {
            let (key, bytes, sha1) = (slot.key(), image.bytes, image.sha1);
            write!(f, " {key} ({bytes} bytes, SHA-1 {sha1})")
        };
        match self {
            Self::Missing(images) => {
                f.write_str("Missing Intellivision firmware:")?;
                for (slot, image) in images {
                    name(f, *slot, image)?;
                }
                for image in &images.ecs {
                    write!(
                        f,
                        " ECS ${:04X} ({} bytes, SHA-1 {})",
                        image.address, image.bytes, image.sha1
                    )?;
                }
                Ok(())
            }
            Self::Unusable {
                slot,
                image,
                detail,
            } => {
                f.write_str("Unusable Intellivision firmware:")?;
                name(f, *slot, image)?;
                write!(f, ": {detail}")
            }
        }
    }
}

impl std::error::Error for FirmwareError {}

/// Launch media with their verified slots for the diagnostic log.
#[derive(Clone, Debug)]
pub struct ResolvedFirmware {
    pub console: Firmware,
    pub speech_rom: Option<Box<[u8]>>,
    pub paths: Vec<(Slot, PathBuf)>,
    /// Open images in use, with the SHA-256 of their bytes. The words of the
    /// boot stub are hashed high byte first.
    pub bundled: Vec<(&'static str, [u8; 32])>,
}

/// Which boot firmware the player asks for.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum FirmwareChoice {
    /// The stock images. The open ones stand in for a missing set if the
    /// cartridge starts on them.
    #[default]
    Automatic,
    /// The open images, whatever else is present.
    Open,
}

fn images(profile: BoardProfile) -> MissingImages {
    MissingImages {
        slots: slots(profile.model)
            .into_iter()
            .chain(profile.voice.then_some(Slot::IntvSpeech))
            .filter_map(|slot| Some((slot, *image(slot)?)))
            .collect(),
        ecs: FIRMWARE
            .into_iter()
            .filter(|known| profile.ecs && known.role == FirmwareRole::EcsRom)
            .collect(),
    }
}

fn sha1_hex(bytes: &[u8]) -> String {
    format!("{:x}", Sha1::digest(bytes))
}

/// The slots a folder is read for, with the images that go in them.
fn scan(profile: BoardProfile, bios_dir: &Path) -> io::Result<Folder> {
    let wanted: Vec<_> = images(profile).iter().map(|(slot, _)| *slot).collect();
    Folder::scan_for(bios_dir, &wanted)
}

/// A combined image still has to supply three distinct, verified segments.
/// Keep at most one copy of each, even if a folder contains duplicate sets.
fn find_ecs(folder: &Path, missing: &mut Vec<FirmwareIdentity>, files: &mut Vec<Vec<u8>>) {
    let segment = ECS_ROM_WORDS * 2 / 3;
    let _ = top_content::firmware::images::visit(
        folder,
        |size| size == segment as u64 || size == (ECS_ROM_WORDS * 2) as u64,
        |image| {
            let digests = image.fact("intv-ecs-segments", |bytes| {
                let digests: Vec<_> = bytes.chunks_exact(segment).map(sha1_hex).collect();
                digests.join(" ")
            });
            // The digests only say whether the file is worth reading.
            if digests.is_none_or(|digests| {
                digests
                    .split(' ')
                    .all(|sha1| missing.iter().all(|known| known.sha1 != sha1))
            }) {
                return;
            }
            for bytes in image.bytes().unwrap_or_default().chunks_exact(segment) {
                let sha1 = sha1_hex(bytes);
                if let Some(index) = missing.iter().position(|known| known.sha1 == sha1) {
                    missing.remove(index);
                    files.push(bytes.to_vec());
                }
            }
        },
    );
}

/// The verified file of a slot: the chosen one, else the one in the folder.
fn read_slot<'a>(
    (slot, image): (Slot, FirmwareIdentity),
    explicit: impl Fn(Slot) -> Option<&'a Path>,
    folder: &Folder,
) -> Result<Option<(PathBuf, Vec<u8>)>, FirmwareError> {
    let Some(path) = explicit(slot)
        .map(Path::to_owned)
        .or_else(|| folder.detected(slot).map(|dump| dump.path.clone()))
    else {
        return Ok(None);
    };
    match slot.read(&path) {
        Ok(bytes) => Ok(Some((path, bytes))),
        Err(error) => Err(FirmwareError::Unusable {
            slot,
            image,
            detail: error.to_string(),
        }),
    }
}

/// Read only the slots connected at power-on. An explicit selection takes
/// precedence over a file identified in the BIOS folder.
///
/// # Errors
/// Lists every image that is missing, or says why a chosen file is refused.
pub fn resolve_firmware<'a>(
    profile: BoardProfile,
    explicit: impl Fn(Slot) -> Option<&'a Path>,
    bios_dir: &Path,
) -> Result<ResolvedFirmware, FirmwareError> {
    let folder = scan(profile, bios_dir).unwrap_or_default();
    let required = images(profile);
    let mut missing = MissingImages {
        slots: Vec::new(),
        ecs: required.ecs,
    };
    let mut files = Vec::new();
    let mut paths = Vec::new();
    let mut speech_rom = None;
    for (slot, image) in required.slots {
        let Some((path, bytes)) = read_slot((slot, image), &explicit, &folder)? else {
            missing.slots.push((slot, image));
            continue;
        };
        if slot == Slot::IntvSpeech {
            speech_rom = Some(bytes.into_boxed_slice());
        } else {
            files.push(bytes);
        }
        paths.push((slot, path));
    }
    if !missing.ecs.is_empty() {
        // The second search is for what the first one left.
        let find = || {
            find_ecs(bios_dir, &mut missing.ecs, &mut files);
            missing.ecs.is_empty()
        };
        local_first(find, |&complete| complete);
    }
    if !missing.slots.is_empty() || !missing.ecs.is_empty() {
        return Err(FirmwareError::Missing(missing));
    }
    let files: Vec<&[u8]> = files.iter().map(Vec::as_slice).collect();
    let console = firmware(profile, &files).map_err(|_| FirmwareError::Missing(images(profile)))?;
    Ok(ResolvedFirmware {
        console,
        speech_rom,
        paths,
        bundled: Vec::new(),
    })
}

/// Whether the console's stock images are not all there, so that the open ones
/// may stand in. A chosen file that is unusable is not a missing one: the
/// player should hear about it.
fn console_missing(stock: &Result<ResolvedFirmware, FirmwareError>) -> bool {
    matches!(stock, Err(FirmwareError::Missing(missing))
        if missing.iter().any(|(slot, _)| *slot != Slot::IntvSpeech))
}

/// [`resolve_firmware`] for a launch that may run on the open images.
///
/// They stand in for the console's images if the cartridge starts on them
/// ([`open_firmware::starts_here`]), and replace them if `choice` is
/// [`FirmwareChoice::Open`]. A stock graphics ROM without its Executive stays
/// in use when they stand in. The reverse is not a usable set, because the
/// stock graphics ROM also holds Executive code. They do not stand in if the
/// BIOS folder is there but cannot be read. The open images have no
/// speech ROM and no ECS ROM, so a console with the ECS always needs the
/// stock set.
///
/// # Errors
/// As [`resolve_firmware`]. A cartridge that needs the Executive is refused
/// with the names of the missing stock images.
pub fn resolve_for_cartridge<'a>(
    profile: BoardProfile,
    choice: FirmwareChoice,
    cartridge: &Cartridge,
    explicit: impl Fn(Slot) -> Option<&'a Path>,
    bios_dir: &Path,
) -> Result<ResolvedFirmware, FirmwareError> {
    let automatic = choice == FirmwareChoice::Automatic;
    let mut refusal = None;
    if profile.ecs || automatic {
        let stock = resolve_firmware(profile, &explicit, bios_dir);
        if profile.ecs || !console_missing(&stock) {
            return stock;
        }
        refusal = Some(stock);
    }
    let folder = scan(profile, bios_dir);
    if let Some(refusal) = refusal {
        // The stock images may be in a folder that cannot be read.
        let unreadable = folder
            .as_ref()
            .is_err_and(|error| error.kind() != io::ErrorKind::NotFound);
        let read = |address| cartridge.read(address);
        if unreadable || !open_firmware::starts_here(profile.model, read) {
            return refusal;
        }
    }
    let folder = folder.unwrap_or_default();
    let mut paths = Vec::new();
    let mut speech_rom = None;
    let mut grom = None;
    for (slot, image) in images(profile).slots {
        let wanted = slot == Slot::IntvSpeech || (automatic && slot == Slot::IntvGrom);
        if !wanted {
            continue;
        }
        match read_slot((slot, image), &explicit, &folder)? {
            Some((path, bytes)) => {
                let socket = if slot == Slot::IntvSpeech {
                    &mut speech_rom
                } else {
                    &mut grom
                };
                *socket = Some(bytes.into_boxed_slice());
                paths.push((slot, path));
            }
            None if slot == Slot::IntvSpeech => {
                return Err(FirmwareError::Missing(MissingImages {
                    slots: vec![(slot, image)],
                    ecs: Vec::new(),
                }));
            }
            None => {}
        }
    }
    let stub = open_firmware::EXECUTIVE.map(u16::to_be_bytes);
    let mut bundled = vec![(
        "TopEmu Intellivision boot stub",
        Sha256::digest(stub.as_flattened()).into(),
    )];
    if grom.is_none() {
        bundled.push((
            "TopEmu Intellivision graphics ROM",
            Sha256::digest(open_firmware::GROM).into(),
        ));
    }
    Ok(ResolvedFirmware {
        console: Firmware::open(profile.model, grom),
        speech_rom,
        paths,
        bundled,
    })
}

/// Name of the JLP flash save file of a cartridge in the saves folder
/// (ADR-0070 §2.3). Derived from the cartridge bytes, never from its filename.
#[must_use]
pub fn jlp_save_filename(rom: &[u8]) -> String {
    format!("intv-{}.jlp", content_key::image(rom))
}

/// A running Intellivision session and its ADR-0070 save store (when the
/// cartridge has JLP flash storage and a saves folder was supplied).
pub struct Console {
    pub session: IntvSession,
    pub(crate) files: Option<SaveStore>,
}

/// Powers an Intellivision on with a cartridge and optional `.cfg` description,
/// attaching the ADR-0070 JLP flash save file when the cartridge allocates JLP
/// flash and `saves` is provided.
///
/// # Errors
/// Returns cartridge parsing, save-file validation, or console power-on errors.
pub fn open(
    profile: BoardProfile,
    firmware: Firmware,
    speech_rom: Option<Box<[u8]>>,
    rom: &[u8],
    description: Option<&[u8]>,
    saves: Option<SaveFolder>,
) -> io::Result<Console> {
    let mut content = cartridge(rom, description).map_err(io::Error::other)?;
    let flash_bytes = content.cartridge.flash_bytes();
    let mut files = None;
    let mut attached = Attached::default();
    if flash_bytes > 0
        && let Some(folder) = saves
    {
        let mut store = SaveStore::open(folder)?;
        let holder = Holder::Content(Sha256::digest(rom).into());
        let names = save_files("intv", &SAVES, JLP_FLASH_SAVE.decl.into(), holder)
            .map_err(|error| io::Error::other(format!("Save file name: {error:?}")))?;
        let size = FileSize::Exactly(u64::try_from(flash_bytes).unwrap_or(u64::MAX));
        attached = store.attach(JLP_FLASH_SAVE, &names, size)?;
        if let Some(bytes) = attached.memory.as_deref() {
            let loaded = content.cartridge.load_flash(bytes);
            debug_assert!(loaded, "attached save matches JLP flash length");
        }
        files = Some(store);
    }
    let mut session = IntvSession::boot(
        IntvBoot {
            profile,
            firmware,
            units: Units {
                cartridge: Some(content.cartridge),
                speech_rom,
            },
        },
        NonZeroU64::MIN,
    )
    .map_err(|error| io::Error::other(format!("Intellivision: {error:?}")))?;
    if let Some(why) = attached.detached {
        session.saves().detach(JLP_FLASH_SAVE, why);
    }
    Ok(Console { session, files })
}

#[cfg(test)]
pub(crate) mod tests {
    use std::num::NonZeroU64;

    use top_content::intv::Model;
    use top_host_api::{CoreSession as _, DevicePath, KeySet};
    use top_session::intv::{IntvBoot, IntvSession};

    use super::*;
    use crate::input::{Button, Control, ControlChange, Input, InputProvider, declared_devices};

    #[test]
    fn a_refusal_names_the_images_of_the_model_by_length_and_digest() {
        let dir = tempfile::tempdir().unwrap();
        for model in [Model::MasterComponent, Model::Sears, Model::IntellivisionII] {
            let profile = BoardProfile {
                model,
                ..BoardProfile::default()
            };
            let error = resolve_firmware(profile, |_| None, dir.path()).unwrap_err();
            assert_eq!(error, FirmwareError::Missing(images(profile)));
            assert_eq!(images(profile).slots.len(), 2);
            for (_, image) in images(profile).slots {
                assert!(error.to_string().contains(image.sha1));
                assert!(error.to_string().contains(&image.bytes.to_string()));
            }
        }

        // The right size with the wrong contents is no image of the console,
        // whether it was found or chosen.
        let profile = BoardProfile::default();
        let path = dir.path().join("private-name.bin");
        std::fs::write(&path, vec![0; 0x800]).unwrap();
        assert_eq!(
            resolve_firmware(profile, |_| None, dir.path()).unwrap_err(),
            FirmwareError::Missing(images(profile))
        );
        let grom = |slot: Slot| (slot == Slot::IntvGrom).then_some(path.as_path());
        let error = resolve_firmware(profile, grom, dir.path()).unwrap_err();
        let slot = Slot::IntvGrom;
        assert!(matches!(&error, FirmwareError::Unusable { slot: of, .. } if *of == slot));
        assert!(!error.to_string().contains("private-name"), "{error}");
    }

    /// 4,096 words at `$5000` with a header and code after the title. `code`
    /// runs from `$5020` on.
    fn homebrew(code: &[u16]) -> Vec<u8> {
        let mut words = vec![0_u16; 0x1000];
        // Program start $5020, title $5014.
        words[4..6].copy_from_slice(&[0x20, 0x50]);
        words[0xa..0xd].copy_from_slice(&[0x14, 0x50, 0x80]);
        // The title is empty. DECR R7 loops after it.
        words[0x14..0x17].copy_from_slice(&[126, 0, 0x17]);
        words[0x20..0x20 + code.len()].copy_from_slice(code);
        words.into_iter().flat_map(u16::to_be_bytes).collect()
    }

    fn plug(rom: &[u8]) -> Cartridge {
        cartridge(rom, None).unwrap().cartridge
    }

    #[test]
    fn open_firmware_stands_in_only_for_a_cartridge_that_starts_on_it() {
        let dir = tempfile::tempdir().unwrap();
        let resolve = |profile, choice, rom: &[u8]| {
            resolve_for_cartridge(profile, choice, &plug(rom), |_| None, dir.path())
        };
        let own = homebrew(&[0x17]);
        // JSR R5, $1ABC: a service of the Executive.
        let calls = homebrew(&[0x0004, 0x0118, 0x02bc]);
        for model in [Model::MasterComponent, Model::Sears, Model::IntellivisionII] {
            let profile = BoardProfile {
                model,
                ..BoardProfile::default()
            };
            let missing = FirmwareError::Missing(images(profile));
            let found = resolve(profile, FirmwareChoice::Automatic, &own).unwrap();
            assert_eq!(found.console, Firmware::open(model, None));
            assert_eq!((found.paths.len(), found.bundled.len()), (0, 2));
            for rom in [&calls, &vec![0; 0x2000]] {
                let error = resolve(profile, FirmwareChoice::Automatic, rom).unwrap_err();
                assert_eq!(error, missing);
                // Asking for it is enough.
                let found = resolve(profile, FirmwareChoice::Open, rom).unwrap();
                assert!(found.console.is_open());
            }
            let ecs = BoardProfile {
                ecs: true,
                ..profile
            };
            for choice in [FirmwareChoice::Automatic, FirmwareChoice::Open] {
                let error = resolve(ecs, choice, &own).unwrap_err();
                assert_eq!(error, FirmwareError::Missing(images(ecs)));
                // Only the speech ROM is missing with the open images.
                let voice = BoardProfile {
                    voice: true,
                    ..profile
                };
                let Err(FirmwareError::Missing(missing)) = resolve(voice, choice, &own) else {
                    panic!("started without the speech ROM");
                };
                let slots: Vec<Slot> = missing.iter().map(|(slot, _)| *slot).collect();
                assert_eq!(slots, [Slot::IntvSpeech]);
            }
        }
    }

    #[test]
    fn stock_firmware_wins_over_the_open_images() {
        let stock = ResolvedFirmware {
            console: Firmware {
                executive: vec![1; 0x1000].into(),
                grom: vec![1; 0x800].into(),
                extension: None,
                ecs_rom: None,
            },
            speech_rom: None,
            paths: Vec::new(),
            bundled: Vec::new(),
        };
        assert!(!console_missing(&Ok(stock)));
        let profile = BoardProfile {
            voice: true,
            ..BoardProfile::default()
        };
        // The Executive, the graphics ROM and the speech ROM, in that order.
        let slots = images(profile).slots;
        for (missing, open) in [
            (&slots[..], true),
            (&slots[..1], true),
            (&slots[1..2], true),
            (&slots[2..], false),
        ] {
            let error = FirmwareError::Missing(MissingImages {
                slots: missing.to_vec(),
                ecs: Vec::new(),
            });
            assert_eq!(console_missing(&Err(error)), open);
        }

        // A wrong file that the player chose is reported and not passed over,
        // until the player asks for the open images.
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("wrong.bin");
        std::fs::write(&path, vec![0; 0x800]).unwrap();
        let grom = |slot: Slot| (slot == Slot::IntvGrom).then_some(path.as_path());
        let resolve = |choice| {
            let cartridge = plug(&homebrew(&[0x17]));
            resolve_for_cartridge(
                BoardProfile::default(),
                choice,
                &cartridge,
                grom,
                dir.path(),
            )
        };
        assert!(matches!(
            resolve(FirmwareChoice::Automatic),
            Err(FirmwareError::Unusable { .. })
        ));
        assert!(resolve(FirmwareChoice::Open).unwrap().paths.is_empty());

        // A folder that is not there holds no stock image. One that cannot be
        // read may hold them.
        let resolve = |bios_dir: &Path| {
            let cartridge = plug(&homebrew(&[0x17]));
            let profile = BoardProfile::default();
            let choice = FirmwareChoice::Automatic;
            resolve_for_cartridge(profile, choice, &cartridge, |_| None, bios_dir)
        };
        assert!(resolve(&dir.path().join("none")).is_ok());
        assert!(matches!(resolve(&path), Err(FirmwareError::Missing(_))));
    }

    #[test]
    fn intellivoice_checks_its_own_digest_only_when_attached() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("private-name.bin");
        std::fs::write(&path, [0; 2048]).unwrap();
        let speech = Slot::IntvSpeech;
        let explicit = |slot| (slot == speech).then_some(path.as_path());
        let stock = BoardProfile::default();
        assert_eq!(
            resolve_firmware(stock, explicit, dir.path()).unwrap_err(),
            FirmwareError::Missing(images(stock))
        );
        for model in [Model::MasterComponent, Model::Sears, Model::IntellivisionII] {
            let profile = BoardProfile {
                model,
                voice: true,
                ..stock
            };
            let error = resolve_firmware(profile, |_| None, dir.path()).unwrap_err();
            assert_eq!(error, FirmwareError::Missing(images(profile)));
            assert!(
                error
                    .to_string()
                    .contains("618563e512ff5665183664f52270fa9606c9d289")
            );
            let error = resolve_firmware(profile, explicit, dir.path()).unwrap_err();
            assert!(matches!(&error, FirmwareError::Unusable { slot, .. } if *slot == speech));
            assert!(!error.to_string().contains("private-name"));
        }
    }

    #[test]
    fn ecs_firmware_is_required_by_segment_only_when_fitted() {
        let dir = tempfile::tempdir().unwrap();
        let profile = BoardProfile {
            ecs: true,
            voice: true,
            ..BoardProfile::default()
        };
        let path = dir.path().join("private-name.bin");
        std::fs::write(&path, vec![0; ECS_ROM_WORDS * 2]).unwrap();
        let error = resolve_firmware(profile, |_| None, dir.path()).unwrap_err();
        let required = images(profile);
        assert_eq!(required.slots.len(), 3);
        assert_eq!(required.ecs.len(), 3);
        assert!(images(BoardProfile::default()).ecs.is_empty());
        for segment in &required.ecs {
            assert!(error.to_string().contains(segment.sha1));
        }
        assert!(!error.to_string().contains("private-name"));
        assert_eq!(error, FirmwareError::Missing(required.clone()));

        // Give the scanner the identities of our own three test segments.
        let segments = [0_u8, 1, 2].map(|fill| vec![fill; 8192]);
        let mut synthetic = required.ecs;
        for (image, sha1) in synthetic.iter_mut().zip([
            "0631457264ff7f8d5fb1edc2c0211992a67c73e6",
            "4d7b2a36c5387decf799352a3751883b7ceb96aa",
            "135f7b2979b6eab8736354fb5c77aba53168d851",
        ]) {
            image.sha1 = sha1;
        }
        for combined in [true, false] {
            let folder = tempfile::tempdir().unwrap();
            if combined {
                std::fs::write(folder.path().join("all"), segments.concat()).unwrap();
            } else {
                for (file, bytes) in ["c", "a", "b"].into_iter().zip(&segments) {
                    std::fs::write(folder.path().join(file), bytes).unwrap();
                }
            }
            let mut missing = synthetic.clone();
            let mut found = Vec::new();
            find_ecs(folder.path(), &mut missing, &mut found);
            assert!(missing.is_empty());
            found.sort_unstable();
            assert_eq!(found, segments);
        }
    }

    /// What a player holds down.
    struct Held(Vec<Control>);

    impl InputProvider for Held {
        fn poll(&mut self, _: u64, change: &mut dyn FnMut(ControlChange)) {
            for control in self.0.drain(..) {
                change(ControlChange {
                    control,
                    pressed: true,
                });
            }
        }
    }

    pub(crate) fn session(ecs: bool) -> IntvSession {
        let boot = IntvBoot {
            profile: BoardProfile {
                ecs,
                ..BoardProfile::default()
            },
            firmware: Firmware {
                executive: vec![0; 0x1000].into(),
                grom: vec![0; 0x800].into(),
                extension: None,
                ecs_rom: ecs.then(|| vec![0; ECS_ROM_WORDS].into()),
            },
            units: top_core::intv::Units::default(),
        };
        IntvSession::boot(boot, NonZeroU64::MIN).unwrap()
    }

    /// One field of a player who holds these controls and nothing else.
    fn hold(session: &mut IntvSession, held: Vec<Control>) {
        let mut input = Input::new(Held(held), Vec::new());
        input.observe_declared(&declared_devices(session.ports()));
        let cut = session.cut();
        input
            .latch(0, cut, [None; 2], |event| session.push_event(event))
            .unwrap();
    }

    #[test]
    fn keys_and_a_direction_pad_drive_the_hand_controllers_without_a_table_here() {
        let mut session = session(false);
        let mut hold = |held| {
            hold(&mut session, held);
            [0, 1].map(|port| {
                let state = session.ports().device_state(DevicePath::port(port));
                let state = state.unwrap();
                ([state.axes[0], state.axes[1]], state.actions)
            })
        };
        let rest = ([0, 0], 0);
        // Up, right and the B button: both ends, so the north-east diagonal.
        let up_right = ([90, -90], 1);
        let keys = [0x52, 0x4f, 0x16].map(Control::Key);
        assert_eq!(hold(keys.into()), [up_right, rest]);
        let pad = [Button::Up, Button::Right, Button::B];
        let second = pad.map(|button| Control::Gamepad(1, button));
        assert_eq!(hold(second.into()), [rest, up_right]);
        // The top, bottom left and bottom right buttons of each player.
        for (keys, action) in [([0x04, 0x11], 1), ([0x16, 0x10], 0), ([0x07, 0x37], 8)] {
            let pressed = ([0, 0], 1 << action);
            assert_eq!(hold(keys.map(Control::Key).into()), [pressed; 2]);
        }
    }

    #[test]
    fn the_extra_gamepads_only_drive_the_ecs_pair() {
        let mut session = session(true);
        hold(
            &mut session,
            vec![
                Control::Gamepad(2, Button::B),
                Control::Gamepad(3, Button::Y),
            ],
        );
        let actions = [0, 1, 2, 3].map(|port| {
            session
                .ports()
                .device_state(DevicePath::port(port))
                .unwrap()
                .actions
        });
        assert_eq!(actions, [0, 0, 1, 2]);
    }

    #[test]
    fn the_number_row_and_the_numeric_keypad_play_one_keypad_each() {
        let mut session = session(false);
        // `1` to `9`, `[`, `0` and `]`, and the same places of the numeric
        // keypad, in the order of the console's keys.
        let row = (0x1e..=0x26).chain([0x2f, 0x27, 0x30]);
        let numeric = (0x59..=0x61).chain([0x55, 0x62, 0x58]);
        let columns = [row.collect::<Vec<u16>>(), numeric.collect()];
        for (port, column) in columns.iter().enumerate() {
            for (code, usage) in (0..).zip(column) {
                hold(&mut session, vec![Control::Key(*usage)]);
                let mut expected = [Some(KeySet::EMPTY); 2];
                expected[port] = Some(KeySet::EMPTY.with(code));
                let held = [0, 1].map(|port| session.ports().key_state(DevicePath::port(port)));
                assert_eq!(held, expected, "{usage:#x}");
            }
        }
    }

    #[test]
    fn every_key_of_the_panel_reaches_its_own_hand_controller() {
        use top_session::intv::KEYS;

        let ports = [0, 1].map(DevicePath::port);
        for (index, path) in ports.into_iter().enumerate() {
            let mut session = session(false);
            let mut input = Input::new(Held(Vec::new()), Vec::new());
            input.observe_declared(&declared_devices(session.ports()));
            let mut fields = 0..;
            for key in KEYS.keys {
                let down = KeySet::EMPTY.with(key.code);
                // Pressed for one field, then let go for as long as a tap lasts.
                for held in std::iter::once(down).chain(std::iter::repeat_n(
                    KeySet::EMPTY,
                    usize::from(KEYS.tap) + 1,
                )) {
                    input.set_panel_keys(path, held);
                    let cut = session.cut();
                    input
                        .latch(fields.next().unwrap(), cut, [None; 2], |event| {
                            session.push_event(event)
                        })
                        .unwrap();
                    if held == down {
                        let mut expected = [Some(KeySet::EMPTY); 2];
                        expected[index] = Some(down);
                        let states = ports.map(|port| session.ports().key_state(port));
                        assert_eq!(states, expected, "{}", key.key);
                    }
                }
                assert_eq!(session.ports().key_state(path), Some(KeySet::EMPTY));
            }
        }
    }

    #[test]
    fn jlp_flash_persists_through_adr_0070_save_media() {
        use std::{fs, time::Duration};

        use top_content::intv::JLP_FLASH_SECTOR_BYTES;
        use top_session::save_set::DetachReason;

        use crate::save_media::SaveMedia;

        let dir = tempfile::tempdir().unwrap();
        let rom = [0x01, 0x23].repeat(0x100);
        let cfg = b"[mapping]\n$0000 - $00FF = $5000\n[vars]\njlp = 1\njlp_flash = 1\n";
        let path = dir.path().join(jlp_save_filename(&rom));
        let fw = || Firmware {
            executive: vec![0; 0x1000].into(),
            grom: vec![0; 0x800].into(),
            extension: None,
            ecs_rom: None,
        };
        let start = |saves| {
            open(
                BoardProfile::default(),
                fw(),
                None,
                &rom,
                Some(cfg.as_slice()),
                saves,
            )
        };

        // Non-JLP cartridge opens no save store.
        let plain = open(
            BoardProfile::default(),
            fw(),
            None,
            &rom,
            None,
            Some(dir.path().to_owned().into()),
        )
        .unwrap();
        assert!(plain.files.is_none());
        assert!(plain.session.jlp_flash().is_none());

        // New JLP flash cartridge creates no file until confirmed writes occur.
        let mut console = start(Some(dir.path().to_owned().into())).unwrap();
        let mut media = SaveMedia::take(&mut console).unwrap().unwrap();
        media.commit(Duration::ZERO, &mut console).unwrap();
        assert!(!path.exists(), "a new JLP flash save makes no file");

        let mut written = vec![0xff; JLP_FLASH_SECTOR_BYTES];
        written[0..4].copy_from_slice(&[0x12, 0x34, 0xab, 0xcd]);
        console.session.saves().confirm(JLP_FLASH_SAVE, &written);
        media.commit(Duration::ZERO, &mut console).unwrap();

        // A second concurrent console starts detached because the file is locked.
        let mut second = start(Some(dir.path().to_owned().into())).unwrap();
        assert_eq!(
            second.session.saves().detached(JLP_FLASH_SAVE),
            Some(DetachReason::Locked)
        );
        drop(second);

        media.close(&mut console).unwrap();
        drop(console);
        assert_eq!(fs::read(&path).unwrap(), written);

        // Next start loads the persisted JLP flash back into the cartridge.
        let mut next = start(Some(dir.path().to_owned().into())).unwrap();
        assert_eq!(next.session.jlp_flash().unwrap(), written.as_slice());
        assert_eq!(next.session.saves().detached(JLP_FLASH_SAVE), None);
        drop(next);

        // Unfit save file size is refused by default and left untouched when leave_unfit=true.
        fs::write(&path, [0xaa; 17]).unwrap();
        let error = start(Some(dir.path().to_owned().into())).err().unwrap();
        assert_eq!(error.kind(), io::ErrorKind::InvalidData);
        let folder = SaveFolder {
            path: dir.path().to_owned(),
            leave_unfit: true,
        };
        let mut without = start(Some(folder)).unwrap();
        assert_eq!(
            without.session.jlp_flash().unwrap(),
            vec![0xff; JLP_FLASH_SECTOR_BYTES].as_slice()
        );
        assert_eq!(
            without.session.saves().detached(JLP_FLASH_SAVE),
            Some(DetachReason::Unfit)
        );
        assert_eq!(fs::read(&path).unwrap(), [0xaa; 17]);
        assert!(start(None).unwrap().files.is_none());
    }

    #[test]
    fn pal_console_reports_16mhz_runtime_session_clock() {
        use top_core::intv::VideoStandard;
        use top_time::Time;

        use crate::session::RuntimeSession as _;

        let rom = [0x01, 0x23].repeat(0x100);
        let fw = || Firmware {
            executive: vec![0; 0x1000].into(),
            grom: vec![0; 0x800].into(),
            extension: None,
            ecs_rom: None,
        };
        let ntsc = open(BoardProfile::default(), fw(), None, &rom, None, None).unwrap();
        let pal = open(
            BoardProfile {
                video: VideoStandard::Pal,
                ..BoardProfile::default()
            },
            fw(),
            None,
            &rom,
            None,
            None,
        )
        .unwrap();
        assert_eq!(ntsc.cut(), Time::md(0));
        assert_eq!(ntsc.ticks_per_second().get(), 161_079_525);
        assert_eq!(pal.cut(), Time::lynx(0));
        assert_eq!(pal.ticks_per_second().get(), 16_000_000);
        assert_eq!(pal.session.ticks_per_second().get(), 16_000_000);
    }
}
