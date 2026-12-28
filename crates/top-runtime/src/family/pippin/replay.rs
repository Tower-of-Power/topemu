// SPDX-License-Identifier: MPL-2.0
//! Apple Pippin start record for the shared TOPM recorder (ADR-0042 §2.4).
//!
//! * The state file's first medium is the assembled ROM, by SHA-256. The
//!   rest are disc fingerprints in tray order, including their track maps.
//! * The console name is the model (`atmark`, `atworld`, or `kmp2000`).
//!   `pippin.rom` selects the local ROM board by catalogue key. `power`
//!   holds the fill profile and big-endian u64 seed. `adb` holds the two
//!   device ids in port order, one byte each. The session's binding option
//!   entries select the model and memory expansion.
//! * Only non-factory flash and parameter RAM enter `durable` (ADR-0070 M1).
//!   The separate Cuda counter can predate 1970 or wrap. For a resumed
//!   battery, `pippin.rtc_cuda` holds its raw big-endian u32 before the
//!   recorded time away. It is a clock start key (ADR-0069 M2). No UTC
//!   stamp enters a movie. Fixed and entered dates replace that counter.
//! * A cut start keeps this same launch recipe. The shared player then
//!   restores the checkpoint, including the tray, clock and pending input.

use std::{io, num::NonZeroU64, path::Path};

use sha2::{Digest as _, Sha256};
use top_content::firmware::pippin::{CATALOG, Revision};
use top_core::pippin::{DiscSet, Kept, Launch, Model};
use top_host_api::{
    PortSet,
    clock::{BOOT_START, ClockOrigin, ClockSource, ClockStart},
    entry_binds,
};
use top_session::{PippinSession, save_set::SaveSet};
use top_workbench::{
    BenchMovie, Console as Row, DigestScheme, DurableImage, Manifest, Medium, SeatManifest,
};

use super::{
    Console, EXPANSION_KEY, FLASH, FLASH_BYTES, MODEL_KEY, MODULES, PARAMETER_BYTES, PARAMETER_RAM,
    ROM_KEY, SAVES,
};
use crate::movie::{self, Mismatch, MovieRefusal};

const ADB: &str = "adb";
const CUDA: &str = "pippin.rtc_cuda";

/// Keep the original inputs even if the machine changes its clock or
/// programs the flash before a recording starts.
pub(super) struct Start {
    pub model: Model,
    pub revision: Revision,
    pub clock: ClockStart,
    pub kept: Kept,
    pub flash: Option<Vec<u8>>,
}

impl Start {
    fn away(&self) -> Option<u64> {
        if self.clock.source == ClockSource::Host {
            self.clock.away(&PARAMETER_RAM.role(SAVES))
        } else {
            None
        }
    }

    pub(super) fn boot(
        &self,
        rom: Box<[u8]>,
        module_mib: usize,
        discs: DiscSet,
        saves: SaveSet,
    ) -> io::Result<PippinSession> {
        let mut launch = Launch::new(self.model, rom, self.clock.now);
        launch.module_mib = module_mib;
        launch.discs = discs;
        launch.flash = self.flash.as_deref();
        launch.kept = Some(&self.kept);
        launch.away = self.away();
        PippinSession::boot(launch, NonZeroU64::MIN, saves).map_err(invalid)
    }

    fn durable(&self) -> Vec<DurableImage> {
        let mut images = Vec::new();
        let mut add = |role, bytes: &[u8]| {
            images.push(DurableImage {
                role,
                sha256: Sha256::digest(bytes).into(),
                bytes: bytes.to_vec(),
            });
        };
        if let Some(bytes) = &self.flash
            && bytes.iter().any(|&byte| byte != 0xff)
        {
            add(FLASH.role(SAVES), bytes);
        }
        let ram = &self.kept.parameters;
        if ram.iter().any(|&byte| byte != 0) {
            add(PARAMETER_RAM.role(SAVES), ram);
        }
        images
    }

    pub(super) fn row(&self, session: &PippinSession) -> Option<Row> {
        let device = |port| u8::try_from(session.device(port)?).ok();
        let ports = vec![device(0)?, device(1)?];
        session.launch_parameters().with_file_identity(|id| {
            let (rom, discs) = id.manifest.split_first()?;
            let mut power = vec![id.power.profile as u8];
            power.extend(id.power.seed.to_be_bytes());
            let mut boot = vec![
                (ROM_KEY.into(), self.revision.key().as_bytes().to_vec()),
                ("power".into(), power),
                (ADB.into(), ports),
            ];
            boot.extend(self.clock.to_boot());
            if self.away().is_some() {
                boot.push((CUDA.into(), self.kept.seconds.to_be_bytes().into()));
            }
            Some(Row {
                name: self.model.id().into(),
                firmware: vec![Medium {
                    role: ROM_KEY.into(),
                    scheme: DigestScheme::Sha256,
                    digest: rom.hash,
                    size: rom.len,
                }],
                media: discs
                    .iter()
                    .map(|disc| Medium {
                        role: "disc".into(),
                        scheme: DigestScheme::Fingerprint,
                        digest: disc.hash,
                        size: disc.len,
                    })
                    .collect(),
                durable: self.durable(),
                boot,
                ports: Vec::new(),
            })
        })
    }

    fn read(row: &Row, model: Model) -> io::Result<Self> {
        let key = boot_value(row, ROM_KEY)?;
        let revision = CATALOG
            .into_iter()
            .find(|rev| rev.key().as_bytes() == key)
            .ok_or_else(|| bad_boot(ROM_KEY))?;
        let clock = ClockStart::from_boot(&row.boot)
            .map_err(|bad| bad_boot(&bad.0))?
            .ok_or_else(|| bad_boot(BOOT_START))?;
        let role = PARAMETER_RAM.role(SAVES);
        let seconds = match &clock.away[..] {
            [] => 0,
            [(name, away)] if *name == role => match clock.source {
                ClockSource::Host => u32::from_be_bytes(
                    boot_value(row, CUDA)?
                        .try_into()
                        .map_err(|_| bad_boot(CUDA))?,
                ),
                ClockSource::Fixed | ClockSource::Entered if *away == 0 => 0,
                _ => return Err(bad_boot(BOOT_START)),
            },
            _ => return Err(bad_boot(BOOT_START)),
        };
        let mut parameters = [0; PARAMETER_BYTES as usize];
        let mut flash = None;
        for image in &row.durable {
            let bytes = &image.bytes;
            if image.role == FLASH.role(SAVES) && bytes.len() == FLASH_BYTES as usize {
                flash = Some(bytes.clone());
            } else if image.role == role && bytes.len() == parameters.len() {
                parameters.copy_from_slice(bytes);
            } else {
                return Err(invalid(Mismatch::Durable(image.role.clone())));
            }
        }
        Ok(Self {
            model,
            revision,
            clock,
            kept: Kept {
                parameters,
                seconds,
            },
            flash,
        })
    }
}

fn invalid(error: impl std::error::Error + Send + Sync + 'static) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, error)
}

fn bad_boot(key: &str) -> io::Error {
    invalid(Mismatch::Boot(key.into()))
}

fn boot_value<'a>(row: &'a Row, key: &str) -> io::Result<&'a [u8]> {
    row.boot
        .iter()
        .find(|(name, _)| name == key)
        .map(|(_, value)| value.as_slice())
        .ok_or_else(|| bad_boot(key))
}

fn model_entry(seat: &SeatManifest) -> io::Result<Model> {
    let entry = seat
        .entries
        .iter()
        .find(|entry| entry.id == MODEL_KEY && entry_binds(entry))
        .ok_or_else(|| invalid(Mismatch::Entry(MODEL_KEY.into())))?;
    Model::from_id(&entry.value).ok_or_else(|| invalid(Mismatch::Entry(MODEL_KEY.into())))
}

fn expansion(seat: &SeatManifest) -> io::Result<usize> {
    let entry = seat
        .entries
        .iter()
        .find(|entry| entry.id == EXPANSION_KEY && entry_binds(entry));
    MODULES
        .into_iter()
        .find_map(|(key, mib)| (entry?.value == key).then_some(mib))
        .ok_or_else(|| invalid(Mismatch::Entry(EXPANSION_KEY.into())))
}

impl Console {
    /// Build a sealed console for the runtime's movie player. Only the
    /// recorded revision is looked up in the caller's firmware folder.
    ///
    /// # Errors
    /// Refuses a damaged or incompatible movie, missing firmware, or a
    /// different disc set. No console save folder or host clock is opened.
    pub fn from_movie(movie: &BenchMovie, firmware: &Path, discs: DiscSet) -> io::Result<Self> {
        Self::rebuild(movie, discs, |revision| revision.load(firmware))
    }

    fn rebuild(
        movie: &BenchMovie,
        discs: DiscSet,
        load: impl FnOnce(Revision) -> io::Result<Box<[u8]>>,
    ) -> io::Result<Self> {
        movie
            .check()
            .map_err(|e| invalid(MovieRefusal::Defect(e)))?;
        let Manifest::Bound { identity, seats } = &movie.manifest else {
            return Err(invalid(MovieRefusal::Binding));
        };
        let [seat] = &seats[..] else {
            return Err(invalid(MovieRefusal::Bench));
        };
        movie::check_digests(&movie.manifest).map_err(invalid)?;
        if !identity.cables.is_empty() {
            return Err(invalid(MovieRefusal::Bench));
        }
        if seat.law.core != top_content::Family::Pippin.key() {
            return Err(invalid(Mismatch::Core));
        }
        let [row] = &seat.consoles[..] else {
            return Err(invalid(Mismatch::Consoles));
        };
        let model = model_entry(seat)?;
        if row.name != model.id() {
            return Err(invalid(Mismatch::Consoles));
        }
        let start = Start::read(row, model)?;
        let module = expansion(seat)?;
        let &[first, second] = boot_value(row, ADB)? else {
            return Err(bad_boot(ADB));
        };
        let rom = load(start.revision)?;
        let mut session = start.boot(rom, module, discs, SaveSet::sealed())?;
        for (port, device) in [(0, first), (1, second)] {
            session
                .set_device(port, u32::from(device))
                .map_err(|_| bad_boot(ADB))?;
        }
        let origin = ClockOrigin::of(&start.clock, &[], &PARAMETER_RAM.role(SAVES));
        let mut console = Self {
            session,
            start,
            files: None,
            origin,
            offered_clock: None,
        };
        let live = movie::seat_manifest(&mut console, &seat.system, &[])
            .ok_or_else(|| invalid(MovieRefusal::CannotRecord))?;
        movie::compare(seat, &live).map_err(invalid)?;
        Ok(console)
    }
}

/// Only tests can put a project-authored program in the ROM socket.
#[cfg(test)]
impl Console {
    pub(crate) fn authored(
        rom: Box<[u8]>,
        discs: DiscSet,
        choice: top_host_api::clock::ClockChoice,
        folder: Option<crate::save_media::SaveFolder>,
    ) -> Self {
        Self::authored_model(Model::Atmark, 2, rom, discs, choice, folder)
    }

    pub(crate) fn authored_model(
        model: Model,
        module_mib: usize,
        rom: Box<[u8]>,
        discs: DiscSet,
        choice: top_host_api::clock::ClockChoice,
        folder: Option<crate::save_media::SaveFolder>,
    ) -> Self {
        Self::open_rom(model, CATALOG[1], rom, module_mib, discs, choice, folder).unwrap()
    }

    pub(crate) fn from_authored_movie(
        movie: &BenchMovie,
        rom: Box<[u8]>,
        discs: DiscSet,
    ) -> io::Result<Self> {
        Self::rebuild(movie, discs, |revision| {
            assert_eq!(revision, CATALOG[1]);
            Ok(rom)
        })
    }
}
