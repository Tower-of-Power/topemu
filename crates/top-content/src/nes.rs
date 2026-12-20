// SPDX-License-Identifier: MPL-2.0
//! Shared NES byte resolver and confirmed battery-save transport for host callers.

use std::{
    fmt,
    fs::File,
    io::{self, Read, Write},
    path::{Path, PathBuf},
};

pub use top_cart::nes::{container, loader, save};
use top_core::nes::NesConsoleProfile;

use crate::FamilyProvenance;
use container::{Console, HardwareFields, NesContainer, Timing};
use loader::{Load, LoadError, ResolvedCartridge};
use save::{BatteryRam, ConfirmedSave, SaveError};

/// The selected media route with the common host identification diagnostics.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Resolution<'a> {
    pub media: Load<'a>,
    pub provenance: FamilyProvenance,
    pub conflicting_hints: bool,
}

/// Resolve bytes for scanning, direct launch, or a retry with a per-game choice.
/// The caller supplies the extracted member bytes for archived content.
///
/// # Errors
/// Returns the loader's typed refusal or malformed image diagnostic.
pub fn resolve<'a>(
    bytes: &'a [u8],
    explicit: &HardwareFields,
) -> Result<Resolution<'a>, LoadError> {
    let media = loader::load(bytes, explicit)?;
    let (provenance, conflicting_hints) = match &media {
        Load::Cartridge(cart) => (
            if cart.container == NesContainer::Headerless {
                FamilyProvenance::Catalogue
            } else {
                FamilyProvenance::Header
            },
            cart.conflicting_hints(),
        ),
        Load::Other(_) => (FamilyProvenance::Header, false),
    };
    Ok(Resolution {
        media,
        provenance,
        conflicting_hints,
    })
}

/// Project the independent timing and console selections to a stock Core1 profile.
/// Returns `None` when Core1 has no profile for the selected pair.
#[must_use]
pub const fn core_profile(cart: &ResolvedCartridge<'_>) -> Option<NesConsoleProfile> {
    match (cart.effective_timing.value, cart.console.value) {
        (Timing::Ntsc, Console::Nes) => Some(NesConsoleProfile::Nes001),
        (Timing::Ntsc, Console::Nes101) => Some(NesConsoleProfile::Nes101),
        (Timing::Ntsc, Console::Famicom) => Some(NesConsoleProfile::FamicomRf),
        (Timing::Ntsc, Console::AvFamicom) => Some(NesConsoleProfile::AvFamicom),
        (Timing::Pal, Console::Nes) => Some(NesConsoleProfile::PalNes),
        (Timing::Dendy, Console::Famicom) => Some(NesConsoleProfile::Dendy),
        _ => None,
    }
}

/// Host transport or save validation error.
#[derive(Debug)]
pub enum BatteryError {
    Io(io::Error),
    Invalid(SaveError),
}

impl fmt::Display for BatteryError {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(error) => fmt::Display::fmt(error, out),
            Self::Invalid(error) => fmt::Display::fmt(error, out),
        }
    }
}

impl std::error::Error for BatteryError {}

impl From<io::Error> for BatteryError {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}

/// Path keyed by NES family, full payload, resolved mapper aperture, and size.
#[must_use]
pub fn battery_path(directory: &Path, region: BatteryRam) -> PathBuf {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let key = region.key();
    let mut digest = String::with_capacity(64);
    for byte in key.payload_sha256 {
        digest.push(char::from(HEX[usize::from(byte >> 4)]));
        digest.push(char::from(HEX[usize::from(byte & 15)]));
    }
    let (mapper, submapper, start, aperture, bytes) = (
        key.mapper,
        key.submapper,
        key.aperture_start,
        key.aperture_bytes,
        key.bytes,
    );
    directory.join(format!(
        "nes-{digest}-{mapper}.{submapper}-{start:04x}-{aperture:04x}-{bytes}.sav"
    ))
}

/// Load the exact-length battery image, or zero-fill a virgin region.
///
/// # Errors
/// Returns a read error or a size/checksum mismatch for an existing file.
pub fn read_battery(
    directory: &Path,
    region: BatteryRam,
    checksum: Option<[u8; 32]>,
) -> Result<Box<[u8]>, BatteryError> {
    let file = match File::open(battery_path(directory, region)) {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound && checksum.is_none() => {
            return Ok(region.fresh());
        }
        Err(error) => return Err(error.into()),
    };
    let expected = region.key().bytes;
    let read_limit = u64::try_from(expected)
        .unwrap_or(u64::MAX)
        .saturating_add(1);
    let mut bytes = Vec::with_capacity(expected);
    file.take(read_limit).read_to_end(&mut bytes)?;
    region
        .validate(&bytes, checksum)
        .map_err(BatteryError::Invalid)?;
    Ok(bytes.into_boxed_slice())
}

/// Publish a confirmed snapshot using a unique temporary file in the save directory.
/// Concurrent writes leave the last successfully renamed snapshot intact.
///
/// # Errors
/// Propagates temporary file creation, write, sync, or atomic replacement failures.
pub fn write_battery(directory: &Path, save: ConfirmedSave<'_>) -> io::Result<()> {
    let mut temp = tempfile::NamedTempFile::new_in(directory)?;
    temp.write_all(save.bytes())?;
    temp.as_file().sync_all()?;
    temp.persist(battery_path(directory, save.region()))
        .map_err(|error| error.error)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn battery_fixture() -> Vec<u8> {
        let mut bytes = vec![0; 16 + 16 * 1024];
        bytes[..4].copy_from_slice(b"NES\x1a");
        bytes[4] = 1;
        bytes[6] = 2;
        bytes[7] = 8;
        bytes[10] = 0x50;
        bytes[11] = 7;
        bytes
    }

    #[test]
    fn renamed_files_and_pathless_retry_share_byte_resolution_and_save_key() {
        let directory = tempfile::tempdir().unwrap();
        let europe = directory.path().join("Game (E).nes");
        let japan = directory.path().join("Game (J) (Vs).bin");
        let bytes = battery_fixture();
        std::fs::write(&europe, &bytes).unwrap();
        std::fs::rename(&europe, &japan).unwrap();
        let opened = std::fs::read(&japan).unwrap();
        let scan = resolve(&bytes, &HardwareFields::default()).unwrap();
        assert_eq!(scan, resolve(&opened, &HardwareFields::default()).unwrap());
        assert_eq!(scan.provenance, FamilyProvenance::Header);
        let choice = HardwareFields {
            timing: Some(Timing::Pal),
            ..HardwareFields::default()
        };
        let retry = resolve(&opened, &choice).unwrap();
        assert!(retry.conflicting_hints);
        let (Load::Cartridge(scan), Load::Cartridge(retry)) = (scan.media, retry.media) else {
            panic!("expected a cartridge on both paths");
        };
        assert_eq!(core_profile(&scan), Some(NesConsoleProfile::Nes001));
        assert_eq!(core_profile(&retry), Some(NesConsoleProfile::PalNes));
        assert_eq!(scan.battery_ram(), retry.battery_ram());
    }

    #[test]
    fn confirmed_raw_battery_round_trip_and_atomic_replacement() {
        let directory = tempfile::tempdir().unwrap();
        let bytes = battery_fixture();
        let Load::Cartridge(cart) = resolve(&bytes, &HardwareFields::default()).unwrap().media
        else {
            panic!("expected a cartridge");
        };
        let region = cart.battery_ram().unwrap();
        assert_eq!(
            read_battery(directory.path(), region, None).unwrap(),
            region.fresh()
        );
        let expected = vec![0x51; region.key().bytes];
        write_battery(directory.path(), region.confirmed(&expected).unwrap()).unwrap();
        let replacement = vec![0x82; region.key().bytes];
        write_battery(directory.path(), region.confirmed(&replacement).unwrap()).unwrap();
        let checksum = save::save_checksum(&replacement);
        assert_eq!(
            &*read_battery(directory.path(), region, Some(checksum)).unwrap(),
            replacement.as_slice()
        );
        assert_eq!(std::fs::read_dir(directory.path()).unwrap().count(), 1);
        std::fs::write(battery_path(directory.path(), region), [1]).unwrap();
        assert!(matches!(
            read_battery(directory.path(), region, None),
            Err(BatteryError::Invalid(SaveError::Length { .. }))
        ));
    }
}
