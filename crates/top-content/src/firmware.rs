// SPDX-License-Identifier: MPL-2.0
//! Host-side firmware lookup. A catalog match identifies the image; matching
//! size alone only establishes that it is a candidate.
pub mod ngcd;

use sha1::{Digest, Sha1};
use sha2::Sha256;
use std::{
    fs::{self, File},
    io::{self, Read},
    path::{Path, PathBuf},
};
use top_core::{CdRegion, SegaPacBios};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Slot {
    Tmss,
    Mars68k,
    MarsMaster,
    MarsSlave,
    CdUsa,
    CdEurope,
    CdJapan,
    Svp,
}

impl Slot {
    #[must_use]
    pub const fn for_cd(region: top_core::CdRegion) -> Self {
        match region {
            top_core::CdRegion::Japan => Slot::CdJapan,
            top_core::CdRegion::Usa => Slot::CdUsa,
            top_core::CdRegion::Europe => Slot::CdEurope,
        }
    }

    pub const ALL: [Self; 8] = [
        Self::Tmss,
        Self::Mars68k,
        Self::MarsMaster,
        Self::MarsSlave,
        Self::CdUsa,
        Self::CdEurope,
        Self::CdJapan,
        Self::Svp,
    ];

    #[must_use]
    pub const fn key(self) -> &'static str {
        match self {
            Self::Tmss => "tmss",
            Self::Mars68k => "32x_68000",
            Self::MarsMaster => "32x_master",
            Self::MarsSlave => "32x_slave",
            Self::CdUsa => "mega_cd_usa",
            Self::CdEurope => "mega_cd_europe",
            Self::CdJapan => "mega_cd_japan",
            Self::Svp => "svp",
        }
    }

    #[must_use]
    pub const fn size(self) -> u64 {
        match self {
            Self::Mars68k => 256,
            Self::MarsSlave => 1024,
            Self::Tmss | Self::MarsMaster | Self::Svp => 2048,
            Self::CdUsa | Self::CdEurope | Self::CdJapan => 131_072,
        }
    }

    /// Check the size on the opened file and bound the read, including if the
    /// size changes during the read.
    ///
    /// # Errors
    /// Reports an unreadable file, a wrong size or a match for a different slot.
    pub fn read(self, path: &Path) -> io::Result<Vec<u8>> {
        self.read_and_identify(path).map(|(bytes, _)| bytes)
    }

    /// Inspect a file chosen for this slot.
    ///
    /// # Errors
    /// Reports an unreadable file, a wrong size or a match for a different slot.
    pub fn inspect(self, path: &Path) -> io::Result<Dump> {
        self.read_and_identify(path).map(|(_, dump)| dump)
    }

    fn read_and_identify(self, path: &Path) -> io::Result<(Vec<u8>, Dump)> {
        let bytes = read_image(open_image(path)?, self.size())?;
        let dump = Dump::identify(path.to_owned(), &bytes, CATALOG);
        dump.validate_slot(self)?;
        Ok((bytes, dump))
    }
}

/// BIOS model metadata; the emulated board remains Model 1 in M1.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CdClass {
    Model1,
    Model2,
    Cdx,
    WonderMega,
    WonderMega2,
    LaserActive,
}
impl CdClass {
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Model1 => "Model 1",
            Self::Model2 => "Model 2",
            Self::Cdx => "CDX / Multi-Mega",
            Self::WonderMega => "WonderMega",
            Self::WonderMega2 => "WonderMega M2 / X'Eye",
            Self::LaserActive => "LaserActive",
        }
    }
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CdSelection {
    Automatic(u8),
    Explicit,
    Refused,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CdRevision {
    pub model: CdClass,
    pub selection: CdSelection,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct Known {
    slot: Slot,
    sha1: &'static str,
    revision: &'static str,
    cd: Option<CdRevision>,
}

// Authored M6 C2 firmware doubles (testroms/32xcd/SHA1SUMS).
const C2_CD_SHA1: &str = "c552d45a2cf0dcf85d3ad915a1b961eed9ef3f16";
const C2_MARS: &[Known] = &[
    Known {
        slot: Slot::Mars68k,
        sha1: "d7cb40d0fd468f359136970cd18c1e30340498b2",
        cd: None,
        revision: "Test image (32X CD 68000)",
    },
    Known {
        slot: Slot::MarsMaster,
        sha1: "37d58b1a9ceffc30860c7adb17afb825a6bc25d8",
        cd: None,
        revision: "Test image (32X CD SH-2 master)",
    },
    Known {
        slot: Slot::MarsSlave,
        sha1: "8d5c7aaca635b5b6f5c96da3f690340eddc66321",
        cd: None,
        revision: "Test image (32X CD SH-2 slave)",
    },
];

// Digest and length metadata only. Each row cites its dump catalog.
// Confidence: single-source (catalog identification).
const CATALOG: &[Known] = &[
    // No-Intro / TOSEC: https://abdess.github.io/retrobios/systems/sega/#gen_bootmd-2-kb-download
    Known {
        slot: Slot::Tmss,
        sha1: "3f50b76b0529db7f79c396b5e808cc0786ffc311",
        cd: None,
        revision: "World (May 1990)",
    },
    // Authored cold-start regression ROMs, reconstructed by the session tests.
    Known {
        slot: Slot::Mars68k,
        sha1: "9d6d02fe9a987a948cfaf97a218abb5be7460250",
        cd: None,
        revision: "Test image (synthetic 32X 68000)",
    },
    Known {
        slot: Slot::MarsMaster,
        sha1: "bb321d7e5e5f1f03fc9cb79b9541985aad3f4e99",
        cd: None,
        revision: "Test image (synthetic 32X SH-2 master)",
    },
    Known {
        slot: Slot::MarsSlave,
        sha1: "65b08bbe18290692c9bc3956ba51a71e4b7c464c",
        cd: None,
        revision: "Test image (synthetic 32X SH-2 slave)",
    },
    // MAME 0.289 good retail dumps: https://data.spludlow.co.uk/mame/machine/32x
    Known {
        slot: Slot::Mars68k,
        sha1: "dbebd76a448447cb6e524ac3cb0fd19fc065d944",
        cd: None,
        revision: "Retail 68000",
    },
    Known {
        slot: Slot::MarsMaster,
        sha1: "1e5b0b2441a4979b6966d942b20cc76c413b8c5e",
        cd: None,
        revision: "Retail Master SH-2",
    },
    Known {
        slot: Slot::MarsSlave,
        sha1: "4103668c1bbd66c5e24558e73d4f3f92061a109a",
        cd: None,
        revision: "Retail Slave SH-2",
    },
    // bios-catalog-launch.md §1.1, No-Intro; single-source catalog identification.
    Known {
        slot: Slot::CdUsa,
        sha1: "f4f315adcef9b8feb0364c21ab7f0eaf5457f3ed",
        revision: "Sega CD (USA) (Rev B)",
        cd: Some(CdRevision {
            model: CdClass::Model1,
            selection: CdSelection::Automatic(1),
        }),
    },
    Known {
        slot: Slot::CdUsa,
        sha1: "c5c24e6439a148b7f4c7ea269d09b7a23fe25075",
        revision: "Sega CD (USA)",
        cd: Some(CdRevision {
            model: CdClass::Model1,
            selection: CdSelection::Automatic(2),
        }),
    },
    Known {
        slot: Slot::CdUsa,
        sha1: "5adb6c3af218c60868e6b723ec47e36bbdf5e6f0",
        revision: "Sega CD 2 (USA) (Rev A)",
        cd: Some(CdRevision {
            model: CdClass::Model2,
            selection: CdSelection::Automatic(3),
        }),
    },
    Known {
        slot: Slot::CdUsa,
        sha1: "5a8c4b91d3034c1448aac4b5dc9a6484fce51636",
        revision: "Sega CD 2 (USA)",
        cd: Some(CdRevision {
            model: CdClass::Model2,
            selection: CdSelection::Automatic(4),
        }),
    },
    Known {
        slot: Slot::CdUsa,
        sha1: "328a3228c29fba244b9db2055adc1ec4f7a87e6b",
        revision: "Sega CD 2A (USA)",
        cd: Some(CdRevision {
            model: CdClass::Model2,
            selection: CdSelection::Automatic(5),
        }),
    },
    Known {
        slot: Slot::CdUsa,
        sha1: "8af162223bb12fc19b414f126022910372790103",
        revision: "LaserActive (USA) (v1.02)",
        cd: Some(CdRevision {
            model: CdClass::LaserActive,
            selection: CdSelection::Refused,
        }),
    },
    Known {
        slot: Slot::CdUsa,
        sha1: "aa811861f8874775075bd3f53008c8aaf59b07db",
        revision: "LaserActive (USA) (v1.04)",
        cd: Some(CdRevision {
            model: CdClass::LaserActive,
            selection: CdSelection::Refused,
        }),
    },
    Known {
        slot: Slot::CdUsa,
        sha1: "2b125c0545afa089b617f2558e686ea723bdc06e",
        revision: "Sega CDX (USA)",
        cd: Some(CdRevision {
            model: CdClass::Cdx,
            selection: CdSelection::Explicit,
        }),
    },
    Known {
        slot: Slot::CdUsa,
        sha1: "651f14d5a5e0ecb974a60c0f43b1d2006323fb09",
        revision: "X'Eye (USA)",
        cd: Some(CdRevision {
            model: CdClass::WonderMega2,
            selection: CdSelection::Explicit,
        }),
    },
    Known {
        slot: Slot::CdEurope,
        sha1: "f891e0ea651e2232af0c5c4cb46a0cae2ee8f356",
        revision: "Mega-CD (Europe)",
        cd: Some(CdRevision {
            model: CdClass::Model1,
            selection: CdSelection::Automatic(1),
        }),
    },
    Known {
        slot: Slot::CdEurope,
        sha1: "9de4eda59f544db2d5fd7e6514601f7b648d8eb4",
        revision: "Mega-CD 2 (Europe) (v2.11)",
        cd: Some(CdRevision {
            model: CdClass::Model2,
            selection: CdSelection::Automatic(2),
        }),
    },
    Known {
        slot: Slot::CdEurope,
        sha1: "f5f60f03501908962446ee02fc27d98694dd157d",
        revision: "Mega-CD 2 (Europe) (Rev A)",
        cd: Some(CdRevision {
            model: CdClass::Model2,
            selection: CdSelection::Automatic(3),
        }),
    },
    Known {
        slot: Slot::CdEurope,
        sha1: "7063192ae9f6b696c5b81bc8f0a9fe6f0c400e58",
        revision: "Mega-CD 2 (Europe)",
        cd: Some(CdRevision {
            model: CdClass::Model2,
            selection: CdSelection::Automatic(4),
        }),
    },
    Known {
        slot: Slot::CdEurope,
        sha1: "75548ac9aaa6e81224499f9a1403b2b42433f5b7",
        revision: "Multi-Mega (Europe)",
        cd: Some(CdRevision {
            model: CdClass::Cdx,
            selection: CdSelection::Explicit,
        }),
    },
    Known {
        slot: Slot::CdJapan,
        sha1: "4846f448160059a7da0215a5df12ca160f26dd69",
        revision: "Mega-CD (Japan) (Rev E)",
        cd: Some(CdRevision {
            model: CdClass::Model1,
            selection: CdSelection::Automatic(1),
        }),
    },
    Known {
        slot: Slot::CdJapan,
        sha1: "9e1495e62b000e1e1c868c0f3b6982e1abbb8a94",
        revision: "Mega-CD (Japan) (Rev D)",
        cd: Some(CdRevision {
            model: CdClass::Model1,
            selection: CdSelection::Automatic(2),
        }),
    },
    Known {
        slot: Slot::CdJapan,
        sha1: "0d5485e67c3f033c41d677cc9936afd6ad618d5f",
        revision: "Mega-CD (Japan) (Rev C)",
        cd: Some(CdRevision {
            model: CdClass::Model1,
            selection: CdSelection::Automatic(3),
        }),
    },
    Known {
        slot: Slot::CdJapan,
        sha1: "6a40a5cec00c3b49a4fd013505c5580baa733a29",
        revision: "Mega-CD (Japan) (Rev B)",
        cd: Some(CdRevision {
            model: CdClass::Model1,
            selection: CdSelection::Automatic(4),
        }),
    },
    Known {
        slot: Slot::CdJapan,
        sha1: "062e6a912e3683f7f127cbfd6314b44f93c42db7",
        revision: "Mega-CD (Japan) (Rev A)",
        cd: Some(CdRevision {
            model: CdClass::Model1,
            selection: CdSelection::Automatic(5),
        }),
    },
    Known {
        slot: Slot::CdJapan,
        sha1: "230ebfc49dc9e15422089474bcc9fa040f2c57eb",
        revision: "Mega-CD (Japan) (Rev H)",
        cd: Some(CdRevision {
            model: CdClass::Model1,
            selection: CdSelection::Automatic(6),
        }),
    },
    Known {
        slot: Slot::CdJapan,
        sha1: "e4193c6ae44c3cea002707d2a88f1fbcced664de",
        revision: "Mega-CD (Asia) (Ja) (Rev H)",
        cd: Some(CdRevision {
            model: CdClass::Model1,
            selection: CdSelection::Automatic(7),
        }),
    },
    Known {
        slot: Slot::CdJapan,
        sha1: "204758d5a64c24e96e1a9fe6bd82e1878fef7ade",
        revision: "Mega-CD (Japan) (v1.11B)",
        cd: Some(CdRevision {
            model: CdClass::Model1,
            selection: CdSelection::Automatic(8),
        }),
    },
    Known {
        slot: Slot::CdJapan,
        sha1: "d203cfe22c03ae479dd8ca33840cf8d9776eb3ff",
        revision: "Mega-CD 2 (Japan)",
        cd: Some(CdRevision {
            model: CdClass::Model2,
            selection: CdSelection::Automatic(9),
        }),
    },
    Known {
        slot: Slot::CdJapan,
        sha1: "26237b333db4a4c6770297fa5e655ea95840d5d9",
        revision: "LaserActive (Japan) (v1.02)",
        cd: Some(CdRevision {
            model: CdClass::LaserActive,
            selection: CdSelection::Refused,
        }),
    },
    Known {
        slot: Slot::CdJapan,
        sha1: "b3b1d880e288b6dc79eec0ff1b0480c229ec141d",
        revision: "LaserActive (Japan) (v1.05)",
        cd: Some(CdRevision {
            model: CdClass::LaserActive,
            selection: CdSelection::Refused,
        }),
    },
    Known {
        slot: Slot::CdJapan,
        sha1: "f30d109d1c2f7c9feaf38600c65834261db73d1f",
        revision: "Mega-CD (Japan) (Beta)",
        cd: Some(CdRevision {
            model: CdClass::Model1,
            selection: CdSelection::Explicit,
        }),
    },
    Known {
        slot: Slot::CdJapan,
        sha1: "3fc9358072f74bd24e3e297ea11b2bf15a7af891",
        revision: "WonderMega (Japan) (En)",
        cd: Some(CdRevision {
            model: CdClass::WonderMega,
            selection: CdSelection::Explicit,
        }),
    },
    Known {
        slot: Slot::CdJapan,
        sha1: "b3f32e409bd5508c89ed8be33d41a58d791d0e5d",
        revision: "WonderMega M2 (Japan) (En)",
        cd: Some(CdRevision {
            model: CdClass::WonderMega2,
            selection: CdSelection::Explicit,
        }),
    },
    // corpus/firmware/svp-irom.toml and MAME 0.289:
    // https://data.spludlow.co.uk/mame/machine/md_rom_svp
    Known {
        slot: Slot::Svp,
        sha1: "0b951ea9c6094b3c34e4f0b64d031c75c237564f",
        cd: None,
        revision: "Virtua Racing SSP1601",
    },
];

#[derive(Debug)]
pub struct Dump {
    pub path: PathBuf,
    pub size: u64,
    pub sha1: String,
    known: Option<Known>,
    pac: Option<SegaPacBios>,
}

impl Dump {
    fn identify(path: PathBuf, bytes: &[u8], catalog: &[Known]) -> Self {
        let size = bytes.len() as u64;
        let hash = format!("{:x}", Sha1::digest(bytes));
        let known = catalog
            .iter()
            .find(|entry| entry.slot.size() == size && entry.sha1 == hash)
            .copied();
        let pac = known
            .filter(|row| row.cd.is_some_and(|cd| cd.model == CdClass::LaserActive))
            .and_then(|_| SegaPacBios::identify(Sha256::digest(bytes).into()));
        Self {
            path,
            size,
            sha1: hash,
            known,
            pac,
        }
    }

    fn validate_slot(&self, slot: Slot) -> io::Result<()> {
        if let Some(known) = self.known.filter(|known| known.slot != slot) {
            return Err(io::Error::other(format!(
                "{} is verified for {}, but {} is selected.",
                known.revision,
                known.slot.key(),
                slot.key()
            )));
        }
        Ok(())
    }

    /// # Errors
    /// Refuses Sega PAC firmware in the ordinary Mega CD profile.
    pub fn check_cd_supported(&self) -> io::Result<()> {
        if self
            .cd_revision()
            .is_some_and(|cd| cd.selection == CdSelection::Refused)
        {
            return Err(io::Error::other(
                "The LaserActive BIOS requires the Sega PAC profile. Choose another BIOS for Mega CD.",
            ));
        }
        Ok(())
    }

    #[must_use]
    pub fn cd_revision(&self) -> Option<CdRevision> {
        self.known.and_then(|entry| entry.cd)
    }

    #[must_use]
    pub fn revision(&self) -> Option<&'static str> {
        self.known.map(|entry| entry.revision)
    }
}

#[derive(Debug, Default)]
pub struct Folder {
    dumps: Vec<Dump>,
}

impl Folder {
    /// Scan the folder itself. Unreadable files are skipped, as are subfolders
    /// and files of sizes that no slot accepts.
    ///
    /// # Errors
    /// Reports failure to open the folder.
    pub fn scan(path: &Path) -> io::Result<Self> {
        Self::scan_with(path, CATALOG)
    }

    fn scan_with(path: &Path, catalog: &[Known]) -> io::Result<Self> {
        let mut dumps = Vec::new();
        for entry in fs::read_dir(path)?.flatten() {
            let path = entry.path();
            let Ok(size) = image_size(&path) else {
                continue;
            };
            if Slot::ALL.iter().any(|slot| slot.size() == size)
                && let Ok(bytes) = open_image(&path).and_then(|file| read_image(file, size))
            {
                dumps.push(Dump::identify(path, &bytes, catalog));
            }
        }
        dumps.sort_unstable_by(|a, b| a.path.cmp(&b.path));
        Ok(Self { dumps })
    }

    /// Unknown size matches are candidates for every slot of that size.
    /// Verified images are only considered for the slot they identify.
    pub fn candidates(&self, slot: Slot) -> impl Iterator<Item = &Dump> {
        self.dumps.iter().filter(move |dump| {
            dump.size == slot.size()
                && dump.known.is_none_or(|known| {
                    known.slot == slot
                        && known
                            .cd
                            .is_none_or(|cd| cd.selection != CdSelection::Refused)
                })
        })
    }

    #[must_use]
    pub fn detected(&self, slot: Slot) -> Option<&Dump> {
        if let Some(known) = self
            .dumps
            .iter()
            .filter(|dump| {
                dump.known.is_some_and(|known| {
                    known.slot == slot
                        && known
                            .cd
                            .is_none_or(|cd| matches!(cd.selection, CdSelection::Automatic(_)))
                })
            })
            .min_by_key(|dump| match dump.cd_revision().map(|cd| cd.selection) {
                Some(CdSelection::Automatic(rank)) => rank,
                _ => 0,
            })
        {
            return Some(known);
        }
        let mut candidates = self.candidates(slot);
        let first = candidates.next()?;
        let unique_size = Slot::ALL
            .iter()
            .filter(|other| other.size() == slot.size())
            .count()
            == 1;
        (unique_size && candidates.next().is_none()).then_some(first)
    }

    /// Exact, region-matched Sega PAC firmware choices, including alternate revisions.
    pub fn sega_pac_candidates(&self, region: CdRegion) -> impl Iterator<Item = &Dump> {
        self.dumps
            .iter()
            .filter(move |dump| dump.pac.is_some_and(|pac| pac.region() == region))
    }

    /// The preferred regional BIOS, or the alternate if it is the only one available.
    #[must_use]
    pub fn detected_sega_pac(&self, region: CdRegion) -> Option<&Dump> {
        self.sega_pac_candidates(region)
            .min_by_key(|dump| !dump.pac.is_some_and(SegaPacBios::preferred))
    }

    /// An explicit choice wins, even if its file is currently unavailable.
    /// Only SVP can fall back to a file beside the cartridge.
    #[must_use]
    pub fn resolve(
        &self,
        slot: Slot,
        override_path: Option<&Path>,
        cartridge: Option<&Path>,
    ) -> Option<PathBuf> {
        override_path
            .map(Path::to_owned)
            .or_else(|| self.detected(slot).map(|dump| dump.path.clone()))
            .or_else(|| {
                cartridge
                    .filter(|_| slot == Slot::Svp)
                    .map(|cart| cart.with_file_name("svp.bin"))
                    .filter(|path| path.exists())
            })
    }
}

/// Read and validate a 128 KiB Mega CD BIOS for `region`, binding its
/// catalog status: a catalog-known image for another slot is refused by
/// [`Slot::read_and_identify`]; an unknown-hash, size-valid image stays a
/// `Candidate` under the explicit regional profile (mode1-attachment.md).
///
/// # Errors
/// Reports an unreadable file, a wrong size, a verified image for a
/// different slot, or an invalid core BIOS identity.
pub fn cd_bios(path: &Path, region: top_core::CdRegion) -> io::Result<(top_core::CdBios, Dump)> {
    cd_bios_with_catalog(path, region, CATALOG)
}

fn cd_bios_with_catalog(
    path: &Path,
    region: top_core::CdRegion,
    catalog: &[Known],
) -> io::Result<(top_core::CdBios, Dump)> {
    let (bytes, dump) = read_cd_image(path, catalog)?;
    dump.validate_slot(Slot::for_cd(region))?;
    dump.check_cd_supported()?;
    make_cd_bios(bytes, region, &dump).map(|bios| (bios, dump))
}

fn read_cd_image(path: &Path, catalog: &[Known]) -> io::Result<(Vec<u8>, Dump)> {
    let bytes = read_image(open_image(path)?, top_core::CD_BIOS_LEN as u64)?;
    let dump = Dump::identify(path.to_owned(), &bytes, catalog);
    Ok((bytes, dump))
}

fn make_cd_bios(bytes: Vec<u8>, region: CdRegion, dump: &Dump) -> io::Result<top_core::CdBios> {
    let status = if dump.revision().is_some() {
        top_core::CdBiosStatus::Verified
    } else {
        top_core::CdBiosStatus::Candidate
    };
    top_core::CdBios::new(
        bytes.into_boxed_slice(),
        region,
        top_core::CdModel::Model1,
        status,
    )
    .map_err(|error| io::Error::other(format!("CD BIOS rejected: {error:?}")))
}

/// Read a verified Sega PAC BIOS for the given NTSC region.
///
/// # Errors
/// Refuses unreadable files, unknown or mismatched firmware, and PAL slots.
pub fn sega_pac_bios(path: &Path, region: CdRegion) -> io::Result<(top_core::CdBios, Dump)> {
    let (bytes, dump) = read_cd_image(path, CATALOG)?;
    let pac = dump.pac.ok_or_else(|| {
        io::Error::other(format!("Unrecognized Sega PAC BIOS (SHA-1 {}).", dump.sha1))
    })?;
    if pac.region() != region {
        let label = |region| match region {
            CdRegion::Japan => "Japan",
            CdRegion::Usa => "USA",
            CdRegion::Europe => "Europe",
        };
        return Err(io::Error::other(format!(
            "This is the {} Sega PAC BIOS. The selected region is {}.",
            label(pac.region()),
            label(region)
        )));
    }
    let bios = top_core::CdBios::new(
        bytes.into_boxed_slice(),
        region,
        top_core::CdModel::Model1,
        top_core::CdBiosStatus::Verified,
    )
    .map_err(|error| io::Error::other(format!("Sega PAC BIOS rejected: {error:?}")))?;
    Ok((bios, dump))
}

fn read_mars_image<const N: usize>(
    slot: Slot,
    label: &str,
    path: Option<&Path>,
    fixture: bool,
) -> io::Result<Box<[u8; N]>> {
    let path = path
        .ok_or_else(|| io::Error::other(format!("Choose the {label} BIOS in Settings → BIOS.")))?;
    let (bytes, dump) = slot
        .read_and_identify(path)
        .map_err(|error| io::Error::other(format!("{label} BIOS ({}): {error}", path.display())))?;
    let authored = fixture
        && C2_MARS
            .iter()
            .any(|image| image.slot == slot && image.sha1 == dump.sha1);
    if dump.revision().is_none() && !authored {
        return Err(io::Error::other(format!(
            "Unrecognized {label} BIOS SHA-1 {:x} ({}).",
            Sha1::digest(&bytes),
            path.display()
        )));
    }
    bytes
        .into_boxed_slice()
        .try_into()
        .map_err(|_| io::Error::other("Invalid adapter BIOS size"))
}

/// Read and identify the three distinct adapter ROMs before creating the machine.
/// # Errors
/// Names the missing slot, unreadable file or unidentified image.
pub fn mars_bios(paths: &[Option<PathBuf>; 3]) -> io::Result<top_core::S32xFirmware> {
    read_mars_set(paths, false).map_err(|(_, error)| error)
}

fn read_mars_set(
    paths: &[Option<PathBuf>; 3],
    fixture: bool,
) -> Result<top_core::S32xFirmware, (Slot, io::Error)> {
    Ok(top_core::S32xFirmware {
        overlay: read_mars_image(Slot::Mars68k, "32X 68000 (M)", paths[0].as_deref(), fixture)
            .map_err(|e| (Slot::Mars68k, e))?,
        master: read_mars_image(
            Slot::MarsMaster,
            "32X SH-2 master",
            paths[1].as_deref(),
            fixture,
        )
        .map_err(|e| (Slot::MarsMaster, e))?,
        slave: read_mars_image(
            Slot::MarsSlave,
            "32X SH-2 slave",
            paths[2].as_deref(),
            fixture,
        )
        .map_err(|e| (Slot::MarsSlave, e))?,
    })
}

/// Firmware preflight is independent of the title's advertised territories.
#[derive(Debug)]
pub enum S32xCdFirmwareError {
    Missing(Slot),
    InvalidDump {
        slot: Slot,
        source: io::Error,
    },
    UnsupportedBoard,
    RegionMismatch {
        expected: CdRegion,
        actual: CdRegion,
    },
}

impl Folder {
    /// Resolve each role once, retaining explicit choices and catalog auto ranks.
    /// A valid set does not establish that the disc will boot (crates/top-core/src/x32cd/mod.rs note 9).
    ///
    /// # Errors
    /// Identifies missing or invalid slots, incompatible boards and wrong regions.
    pub fn x32cd_firmware(
        &self,
        board: top_core::Board,
        override_path: impl Fn(Slot) -> Option<PathBuf>,
    ) -> Result<top_core::S32xCdFirmware, S32xCdFirmwareError> {
        self.x32cd_firmware_with_metadata(board, override_path)
            .map(|(firmware, _)| firmware)
    }

    /// Resolve the firmware and return the CD catalog entry for launch status.
    ///
    /// # Errors
    /// Identifies missing or invalid slots, incompatible boards and wrong regions.
    pub fn x32cd_firmware_with_metadata(
        &self,
        board: top_core::Board,
        override_path: impl Fn(Slot) -> Option<PathBuf>,
    ) -> Result<(top_core::S32xCdFirmware, Dump), S32xCdFirmwareError> {
        self.load_x32cd_firmware(board, override_path, false)
    }

    /// Resolve 32X CD firmware for a runner or test that opts into the authored C2 doubles.
    ///
    /// # Errors
    /// Identifies missing or invalid slots, incompatible boards and wrong regions.
    pub fn x32cd_firmware_with_c2_doubles(
        &self,
        board: top_core::Board,
        override_path: impl Fn(Slot) -> Option<PathBuf>,
    ) -> Result<top_core::S32xCdFirmware, S32xCdFirmwareError> {
        self.load_x32cd_firmware(board, override_path, true)
            .map(|(firmware, _)| firmware)
    }

    fn load_x32cd_firmware(
        &self,
        board: top_core::Board,
        override_path: impl Fn(Slot) -> Option<PathBuf>,
        allow_c2: bool,
    ) -> Result<(top_core::S32xCdFirmware, Dump), S32xCdFirmwareError> {
        use S32xCdFirmwareError::{InvalidDump, Missing, UnsupportedBoard};
        let region = CdRegion::from_board(board).ok_or(UnsupportedBoard)?;
        let resolve = |slot| {
            self.resolve(slot, override_path(slot).as_deref(), None)
                .ok_or(Missing(slot))
        };
        let slot = Slot::for_cd(region);
        let path = resolve(slot)?;
        let (bytes, dump) =
            read_cd_image(&path, CATALOG).map_err(|source| InvalidDump { slot, source })?;
        check_x32cd_cd(&dump, region, allow_c2)?;
        let cd =
            make_cd_bios(bytes, region, &dump).map_err(|source| InvalidDump { slot, source })?;
        let paths = [
            Some(resolve(Slot::Mars68k)?),
            Some(resolve(Slot::MarsMaster)?),
            Some(resolve(Slot::MarsSlave)?),
        ];
        let adapter = read_mars_set(&paths, allow_c2)
            .map_err(|(slot, source)| InvalidDump { slot, source })?;
        Ok((top_core::S32xCdFirmware { cd, adapter }, dump))
    }
}

fn check_x32cd_cd(
    dump: &Dump,
    expected: CdRegion,
    allow_c2: bool,
) -> Result<(), S32xCdFirmwareError> {
    if !allow_c2 && dump.sha1 == C2_CD_SHA1 {
        return Err(S32xCdFirmwareError::InvalidDump {
            slot: Slot::for_cd(expected),
            source: io::Error::other("This Mega CD BIOS is a 32X CD test image."),
        });
    }
    dump.check_cd_supported()
        .map_err(|source| S32xCdFirmwareError::InvalidDump {
            slot: Slot::for_cd(expected),
            source,
        })?;
    if let Some(known) = dump.known
        && let Some(actual) = [CdRegion::Japan, CdRegion::Usa, CdRegion::Europe]
            .into_iter()
            .find(|&r| Slot::for_cd(r) == known.slot)
        && actual != expected
    {
        return Err(S32xCdFirmwareError::RegionMismatch { expected, actual });
    }
    Ok(())
}

fn image_size(path: &Path) -> io::Result<u64> {
    let meta = fs::metadata(path)?;
    if !meta.is_file() {
        return Err(io::Error::other("Choose a regular file."));
    }
    Ok(meta.len())
}

fn open_image(path: &Path) -> io::Result<File> {
    image_size(path)?;
    let file = File::open(path)?;
    if !file.metadata()?.is_file() {
        return Err(io::Error::other("Choose a regular file."));
    }
    Ok(file)
}

fn read_image(file: File, size: u64) -> io::Result<Vec<u8>> {
    let wrong_size = || io::Error::other(format!("Expected {size} bytes."));
    if file.metadata()?.len() != size {
        return Err(wrong_size());
    }
    let mut bytes = Vec::new();
    file.take(size + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 != size {
        return Err(wrong_size());
    }
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Scratch(PathBuf);
    impl Drop for Scratch {
        fn drop(&mut self) {
            fs::remove_dir_all(&self.0).unwrap();
        }
    }

    #[test]
    fn l1_catalog_matches_all_28_spec_rows() {
        let spec = include_str!("../../../docs/specs/mcd/bios-catalog-launch.md");
        let entries: Vec<_> = CATALOG.iter().filter(|entry| entry.cd.is_some()).collect();
        assert_eq!(entries.len(), 28);
        let distinct: std::collections::BTreeSet<_> =
            entries.iter().map(|entry| entry.sha1).collect();
        assert_eq!(distinct.len(), 28);
        for entry in entries {
            let row = spec.lines().find(|line| line.contains(entry.sha1)).unwrap();
            let columns: Vec<_> = row.split('|').map(str::trim).collect();
            assert_eq!(entry.revision, columns[1]);
            assert_eq!(
                entry.slot,
                match columns[2] {
                    "USA" => Slot::CdUsa,
                    "Europe" => Slot::CdEurope,
                    "Japan" => Slot::CdJapan,
                    _ => panic!("slot"),
                }
            );
            let cd = entry.cd.unwrap();
            assert_eq!(cd.model.label(), columns[3]);
            assert_eq!(
                match cd.selection {
                    CdSelection::Automatic(rank) => format!("auto #{rank}"),
                    CdSelection::Explicit => "explicit choice only".into(),
                    CdSelection::Refused => "refused".into(),
                },
                columns[4]
            );
            for slot in [Slot::CdUsa, Slot::CdJapan, Slot::CdEurope] {
                let dump = Dump {
                    path: "synthetic".into(),
                    size: slot.size(),
                    sha1: entry.sha1.into(),
                    known: Some(*entry),
                    pac: None,
                };
                assert_eq!(dump.validate_slot(slot).is_ok(), slot == entry.slot);
            }
        }
    }

    fn forged(name: &str, selection: CdSelection, slot: Slot) -> Dump {
        let mut dump = Dump::identify(name.into(), &vec![0; 131_072], &[]);
        dump.known = Some(Known {
            slot,
            sha1: "67dfd19f3eb3649d6f3f6631e44d0bd36b8d8d19",
            revision: "Synthetic",
            cd: Some(CdRevision {
                model: if selection == CdSelection::Refused {
                    CdClass::LaserActive
                } else {
                    CdClass::Model1
                },
                selection,
            }),
        });
        dump
    }

    #[test]
    fn sega_pac_selection_is_region_specific_and_prefers_the_owner_defaults() {
        let folder = Folder {
            dumps: [
                ("us-1.02", SegaPacBios::Usa102),
                ("jp-1.05", SegaPacBios::Japan105),
                ("us-1.04", SegaPacBios::Usa104),
                ("jp-1.02", SegaPacBios::Japan102),
            ]
            .into_iter()
            .map(|(name, row)| {
                let mut dump = forged(name, CdSelection::Refused, Slot::for_cd(row.region()));
                dump.pac = Some(row);
                dump
            })
            .collect(),
        };
        for row in [SegaPacBios::Usa104, SegaPacBios::Japan102] {
            let region = row.region();
            assert_eq!(folder.sega_pac_candidates(region).count(), 2);
            assert_eq!(folder.detected_sega_pac(region).unwrap().pac, Some(row));
            assert!(folder.detected(Slot::for_cd(region)).is_none());
        }
        assert!(folder.detected_sega_pac(CdRegion::Europe).is_none());
        let only_alternate = Folder {
            dumps: folder.dumps.into_iter().take(1).collect(),
        };
        assert_eq!(
            only_alternate.detected_sega_pac(CdRegion::Usa).unwrap().pac,
            Some(SegaPacBios::Usa102)
        );
    }

    #[test]
    #[allow(clippy::too_many_lines)] // Synthetic catalog rows and ranked-selection discriminators.
    fn l2_automatic_selection_uses_region_and_rank_only() {
        let dir = std::env::temp_dir().join(format!("top-cd-selection-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let scratch = Scratch(dir);
        let catalog = [
            Known {
                slot: Slot::CdUsa,
                sha1: "67dfd19f3eb3649d6f3f6631e44d0bd36b8d8d19",
                revision: "a-rank-3",
                cd: Some(CdRevision {
                    model: CdClass::Model2,
                    selection: CdSelection::Automatic(3),
                }),
            },
            Known {
                slot: Slot::CdUsa,
                sha1: "2fc7018c641b699707c9bc5ec21ebb79d08a40ea",
                revision: "b-cdx",
                cd: Some(CdRevision {
                    model: CdClass::Cdx,
                    selection: CdSelection::Explicit,
                }),
            },
            Known {
                slot: Slot::CdUsa,
                sha1: "8938d9576b43d50f82ae868c71917923d0ba0892",
                revision: "c-refused",
                cd: Some(CdRevision {
                    model: CdClass::LaserActive,
                    selection: CdSelection::Refused,
                }),
            },
            Known {
                slot: Slot::CdJapan,
                sha1: "9156fa1e81f4bc076482aacefcd7e3c7afc5ddba",
                revision: "d-other-region",
                cd: Some(CdRevision {
                    model: CdClass::Model1,
                    selection: CdSelection::Automatic(1),
                }),
            },
            Known {
                slot: Slot::CdUsa,
                sha1: "509084be083913cbc7ecc0a710035f9f05ca9338",
                revision: "e-rank-1",
                cd: Some(CdRevision {
                    model: CdClass::Model1,
                    selection: CdSelection::Automatic(1),
                }),
            },
            Known {
                slot: Slot::CdJapan,
                sha1: "2a78cdb1664f1315ff7a647c44210e379ec36318",
                revision: "f-beta",
                cd: Some(CdRevision {
                    model: CdClass::Model1,
                    selection: CdSelection::Explicit,
                }),
            },
            Known {
                slot: Slot::CdUsa,
                sha1: "fff3124f8be6897fafc6097da575739ad8841ef5",
                revision: "g-xeye",
                cd: Some(CdRevision {
                    model: CdClass::WonderMega2,
                    selection: CdSelection::Explicit,
                }),
            },
        ];
        for (byte, entry) in catalog.iter().enumerate() {
            fs::write(
                scratch.0.join(entry.revision),
                vec![u8::try_from(byte).unwrap(); 131_072],
            )
            .unwrap();
        }
        fs::write(scratch.0.join("unknown"), vec![0xff; 131_072]).unwrap();
        let scan = || Folder::scan_with(&scratch.0, &catalog).unwrap();
        assert_eq!(
            scan().detected(Slot::CdJapan).unwrap().path,
            scratch.0.join("d-other-region")
        );
        assert_eq!(
            scan().detected(Slot::CdUsa).unwrap().path,
            scratch.0.join("e-rank-1")
        );
        fs::remove_file(scratch.0.join("e-rank-1")).unwrap();
        assert_eq!(
            scan().detected(Slot::CdUsa).unwrap().path,
            scratch.0.join("a-rank-3")
        );
        fs::remove_file(scratch.0.join("a-rank-3")).unwrap();
        fs::remove_file(scratch.0.join("d-other-region")).unwrap();
        let folder = scan();
        assert!(folder.detected(Slot::CdUsa).is_none());
        assert!(folder.detected(Slot::CdJapan).is_none());
        assert!(folder.resolve(Slot::CdUsa, None, None).is_none());
        let choices: Vec<_> = folder
            .candidates(Slot::CdUsa)
            .map(|dump| dump.path.file_name().unwrap().to_str().unwrap())
            .collect();
        assert_eq!(choices, ["b-cdx", "g-xeye", "unknown"]);
        assert_eq!(
            folder.resolve(Slot::CdUsa, Some(Path::new("chosen")), None),
            Some("chosen".into())
        );
    }

    #[test]
    fn l3_laseractive_preflight_refuses_explicit_choice() {
        let dump = forged("laseractive", CdSelection::Refused, Slot::CdUsa);
        assert_eq!(
            dump.check_cd_supported().unwrap_err().to_string(),
            "The LaserActive BIOS requires the Sega PAC profile. Choose another BIOS for Mega CD."
        );
        let dir = std::env::temp_dir().join(format!("top-laseractive-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let scratch = Scratch(dir);
        let path = scratch.0.join("stand-in.bin");
        fs::write(&path, vec![0; 131_072]).unwrap();
        let catalog = [dump.known.unwrap()];
        let refused = cd_bios_with_catalog(&path, top_core::CdRegion::Usa, &catalog).unwrap_err();
        assert_eq!(
            refused.to_string(),
            dump.check_cd_supported().unwrap_err().to_string()
        );
        forged("cdx", CdSelection::Explicit, Slot::CdUsa)
            .check_cd_supported()
            .unwrap();
    }

    #[test]
    fn x32cd_resolves_all_four_roles_and_never_substitutes_a_bad_override() {
        use S32xCdFirmwareError::{InvalidDump, Missing, UnsupportedBoard};
        let scratch =
            Scratch(std::env::temp_dir().join(format!("top-x32cd-fw-{}", std::process::id())));
        fs::create_dir(&scratch.0).unwrap();
        let board = top_core::Board::EARLY_NTSC;
        let mut overlay = [0; 256];
        overlay[0x70..0x74].copy_from_slice(&[0, 0xff, 0, 0]);
        // Authored vectors and sleep loop from the session test catalog.
        let mut master = [0; 2048];
        master[..14].copy_from_slice(&[0, 0, 0, 8, 6, 3, 0xf0, 0, 0, 0x1b, 0xaf, 0xfd, 0, 9]);
        let cd = vec![0; top_core::CD_BIOS_LEN];
        let files = [
            (Slot::CdUsa, cd.as_slice()),
            (Slot::Mars68k, &overlay[..]),
            (Slot::MarsMaster, &master[..]),
            (Slot::MarsSlave, &master[..1024]),
        ];
        let dir = &scratch.0;
        let path = |slot: Slot| dir.join(slot.key());
        let load = || {
            Folder::scan(dir).unwrap().x32cd_firmware(board, |slot| {
                (slot == Slot::CdUsa && path(slot).exists()).then(|| path(slot))
            })
        };
        for (slot, bytes) in files {
            assert!(matches!(load(), Err(Missing(role)) if role == slot));
            fs::write(path(slot), bytes).unwrap();
        }
        let set = load().unwrap();
        assert_eq!(set.cd.identity().region, CdRegion::Usa);
        assert_eq!(set.cd.identity().status, top_core::CdBiosStatus::Candidate);
        assert_eq!(set.disc_acceptance(), top_core::DiscAcceptance::Unverified);
        let folder = Folder::scan(dir).unwrap();
        for (slot, _) in files {
            let result = folder.x32cd_firmware(board, |role| {
                if role == slot {
                    Some(path(if slot == Slot::Mars68k {
                        Slot::MarsSlave
                    } else {
                        Slot::Mars68k
                    }))
                } else {
                    (role == Slot::CdUsa).then(|| path(role))
                }
            });
            assert!(matches!(result, Err(InvalidDump { slot: bad, .. }) if bad == slot));
        }
        fs::write(path(Slot::MarsMaster), [0xa5; 2048]).unwrap();
        assert!(matches!(
            folder.x32cd_firmware(board, |slot| Some(path(slot))),
            Err(InvalidDump {
                slot: Slot::MarsMaster,
                ..
            })
        ));
        let domestic_pal = top_core::Board {
            pal: true,
            overseas: false,
            ..board
        };
        assert!(matches!(
            folder.x32cd_firmware(domestic_pal, |_| None),
            Err(UnsupportedBoard)
        ));
    }

    #[test]
    fn x32cd_distinguishes_wrong_region_from_refused_dump() {
        let japan = forged("jp", CdSelection::Automatic(0), Slot::CdJapan);
        assert!(matches!(
            check_x32cd_cd(&japan, CdRegion::Usa, false),
            Err(S32xCdFirmwareError::RegionMismatch {
                expected: CdRegion::Usa,
                actual: CdRegion::Japan
            })
        ));
        let pac = forged("pac", CdSelection::Refused, Slot::CdUsa);
        assert!(matches!(
            check_x32cd_cd(&pac, CdRegion::Usa, false),
            Err(S32xCdFirmwareError::InvalidDump {
                slot: Slot::CdUsa,
                source,
            }) if source.to_string().contains("LaserActive")
        ));
    }

    #[test]
    fn x32cd_cd_firmware_double_requires_opt_in() {
        let mut dump = forged("test BIOS", CdSelection::Explicit, Slot::CdUsa);
        dump.known = None;
        dump.sha1 = C2_CD_SHA1.into();
        assert!(matches!(
            check_x32cd_cd(&dump, CdRegion::Usa, false),
            Err(S32xCdFirmwareError::InvalidDump {
                slot: Slot::CdUsa,
                ..
            })
        ));
        assert!(check_x32cd_cd(&dump, CdRegion::Usa, true).is_ok());
    }

    #[test]
    fn regional_override_reports_verified_wrong_slot() {
        let bytes = vec![0; top_core::CD_BIOS_LEN];
        let catalog = [Known {
            slot: Slot::CdJapan,
            sha1: "67dfd19f3eb3649d6f3f6631e44d0bd36b8d8d19",
            cd: None,
            revision: "Synthetic Japan",
        }];
        let dump = Dump::identify("stand-in".into(), &bytes, &catalog);
        dump.validate_slot(Slot::CdJapan).unwrap();
        let reason = dump.validate_slot(Slot::CdUsa).unwrap_err().to_string();
        assert!(reason.contains("mega_cd_japan") && reason.contains("mega_cd_usa"));
    }

    #[test]
    fn bios_detection_uses_hash_then_unambiguous_size() {
        let dir = std::env::temp_dir().join(format!("top-firmware-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let scratch = Scratch(dir);
        let write = |name, bytes: &[u8]| {
            let path = scratch.0.join(name);
            fs::write(&path, bytes).unwrap();
            path
        };
        let rom = scratch.0.join("game.md");
        let tmss = write("renamed.image", &[1; 2048]);
        let known = [Known {
            slot: Slot::Tmss,
            sha1: "26ad4b31297bba77aef87b93bf185e908d26b101",
            cd: None,
            revision: "Test",
        }];
        let svp = write("svp.bin", &[0; 2048]);
        let slave = write("no-extension", &[0; 1024]);
        let dir = &scratch.0;
        let folder = Folder::scan_with(dir, &known).unwrap();
        assert_eq!(folder.detected(Slot::Tmss).unwrap().path, tmss);
        assert_eq!(
            folder.detected(Slot::Tmss).unwrap().revision(),
            Some("Test")
        );
        assert_eq!(folder.detected(Slot::MarsSlave).unwrap().path, slave);
        assert_eq!(folder.detected(Slot::MarsSlave).unwrap().revision(), None);
        assert_eq!(
            folder.resolve(Slot::Tmss, Some(&svp), Some(&rom)),
            Some(svp.clone())
        );
        assert_eq!(folder.resolve(Slot::Tmss, None, Some(&rom)), Some(tmss));
        assert_eq!(
            folder.resolve(Slot::Svp, None, Some(&rom)),
            Some(svp.clone())
        );
        assert_eq!(folder.resolve(Slot::CdUsa, None, Some(&rom)), None);
        assert!(folder.detected(Slot::Svp).is_none());
        assert_eq!(
            folder
                .candidates(Slot::Svp)
                .map(|dump| &dump.path)
                .collect::<Vec<_>>(),
            vec![&svp]
        );
        let verified_svp = write("renamed-svp.image", &[2; 2048]);
        let catalog_with_svp = [
            known[0],
            Known {
                slot: Slot::Svp,
                sha1: "15721c7f4c8b27318880bf5fe021b4478253bde2",
                cd: None,
                revision: "Test SVP",
            },
        ];
        let folder = Folder::scan_with(dir, &catalog_with_svp).unwrap();
        assert_eq!(
            folder.resolve(Slot::Svp, None, Some(&rom)),
            Some(verified_svp)
        );
        assert_eq!(
            folder.resolve(Slot::Svp, Some(&svp), Some(&rom)),
            Some(svp.clone())
        );
        write("other-slave", &[1; 1024]);
        assert!(
            Folder::scan(dir)
                .unwrap()
                .detected(Slot::MarsSlave)
                .is_none()
        );
    }
}
