// SPDX-License-Identifier: MPL-2.0
//! Atari 5200 host cartridge launch and seed selection.

use std::{
    io,
    num::NonZeroU64,
    path::{Path, PathBuf},
};

use top_core::{
    a5200::{Config, Error, FirmwareRole},
    cartridge::a5200::{ResolveError, Scheme, resolve},
};
use top_session::{A5200Seed, A5200Session};

#[derive(Debug)]
pub enum LaunchError {
    Cartridge(ResolveError),
    Machine(Error),
}

/// Resolve once, then mount the normalized payload with its concrete mapper.
///
/// # Errors
/// Returns typed cartridge, firmware or core errors before publishing a session.
pub fn boot_session(
    image: &[u8],
    scheme: Option<Scheme>,
    config: Config,
    role: FirmwareRole,
    firmware: Option<&[u8]>,
    seed: A5200Seed,
    instance: NonZeroU64,
) -> Result<A5200Session, LaunchError> {
    let resolved = resolve(image, scheme).map_err(LaunchError::Cartridge)?;
    A5200Session::boot(&resolved, config, role, firmware, seed, instance)
        .map_err(LaunchError::Machine)
}

/// Draw a seed before constructing or advancing the machine.
///
/// # Errors
/// Returns an error if the operating system cannot provide entropy.
pub fn fresh_seed() -> io::Result<A5200Seed> {
    let mut bytes = [0; 8];
    getrandom::fill(&mut bytes).map_err(|error| io::Error::other(error.to_string()))?;
    Ok(A5200Seed::Host(u64::from_le_bytes(bytes)))
}

/// User selection of the Atari 5200 monitor.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum BiosChoice {
    #[default]
    Auto,
    Stock,
    Open,
}

impl BiosChoice {
    pub const KEY: &str = "a5200.bios";

    #[must_use]
    pub fn from_option(value: Option<&str>) -> Self {
        match value {
            Some("stock") => Self::Stock,
            Some("open") => Self::Open,
            _ => Self::Auto,
        }
    }

    #[must_use]
    pub fn option_def() -> top_host_api::OptionDef {
        use top_host_api::{EnhancementClass, OptionDef, OptionValue};

        OptionDef {
            key: Self::KEY.into(),
            label: "Boot BIOS".into(),
            description:
                "Automatic uses the stock BIOS when available. The open BIOS is for casual play."
                    .into(),
            category: Some("general".into()),
            values: [
                ("auto", "Automatic"),
                ("stock", "Stock BIOS"),
                ("open", "Open BIOS"),
            ]
            .into_iter()
            .map(|(key, label)| OptionValue {
                key: key.into(),
                label: label.into(),
            })
            .collect(),
            default: "auto".into(),
            takes_effect_on_load: true,
            enhancement: Some(EnhancementClass::Configuration),
        }
    }

    /// Resolve the selected firmware before starting the machine.
    ///
    /// # Errors
    /// Reports an invalid or unreadable chosen stock image, or missing stock
    /// firmware in Stock mode.
    pub fn resolve(
        self,
        folder: &top_content::firmware::Folder,
        stock_override: Option<&Path>,
    ) -> io::Result<SelectedBios> {
        use top_content::firmware::Slot;

        let stock = Slot::A5200Stock;
        if self != Self::Open {
            if let Some(path) = folder.resolve(stock, stock_override, None) {
                match stock.read(&path) {
                    Ok(bytes) => return Ok(SelectedBios::Stock { bytes, path }),
                    Err(error) if self == Self::Auto && error.kind() == io::ErrorKind::NotFound => {
                    }
                    Err(error) => return Err(error),
                }
            }
            if self == Self::Stock {
                return Err(io::Error::new(io::ErrorKind::NotFound, stock.key()));
            }
        }
        Ok(SelectedBios::Open {
            fallback: self == Self::Auto,
        })
    }
}

/// Firmware ready to pass to the cold-start path.
#[derive(Clone, Debug)]
pub enum SelectedBios {
    Stock { bytes: Vec<u8>, path: PathBuf },
    Open { fallback: bool },
}

impl SelectedBios {
    #[must_use]
    pub const fn role(&self) -> FirmwareRole {
        match self {
            Self::Stock { .. } => FirmwareRole::Stock,
            Self::Open { .. } => FirmwareRole::Open,
        }
    }

    #[must_use]
    pub fn bytes(&self) -> Option<&[u8]> {
        match self {
            Self::Stock { bytes, .. } => Some(bytes),
            Self::Open { .. } => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use top_content::firmware::{Folder, Slot};
    use top_core::a5200::OPEN_BIOS;

    #[test]
    fn auto_falls_back_only_when_stock_is_missing() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("monitor");
        let empty = Folder::default();
        assert!(matches!(
            BiosChoice::Auto.resolve(&empty, Some(&path)).unwrap(),
            SelectedBios::Open { fallback: true }
        ));
        assert_eq!(
            BiosChoice::Stock.resolve(&empty, None).unwrap_err().kind(),
            io::ErrorKind::NotFound
        );
        std::fs::write(&path, OPEN_BIOS).unwrap();
        assert!(Slot::A5200Open.inspect(&path).is_ok());
        let folder = Folder::scan(dir.path()).unwrap();
        assert!(folder.detected(Slot::A5200Stock).is_none());
        assert_eq!(
            BiosChoice::Auto
                .resolve(&folder, Some(&path))
                .unwrap_err()
                .kind(),
            io::ErrorKind::InvalidData
        );
        assert!(matches!(
            BiosChoice::Open.resolve(&folder, Some(&path)).unwrap(),
            SelectedBios::Open { fallback: false }
        ));
    }
}
