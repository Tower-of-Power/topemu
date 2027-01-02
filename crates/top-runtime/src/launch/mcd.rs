// SPDX-License-Identifier: MPL-2.0
//! Starting a console with a Mega CD from the manifest of a movie (ADR-0042
//! §2.4, "The manifest is also the recipe"): Mega CD, 32X CD and Mega LD.
//!
//! | Part | Content |
//! | --- | --- |
//! | `law` `core`, `name` | `mcd`, `32xcd` or `mld` |
//! | `law` `profile` | `exact` |
//! | `media` `cartridge` | the program in the cartridge slot (SHA-256), when the console boots from it |
//! | `media` `disc` | each disc in tray order, by the fingerprint of all its tracks |
//! | `media` `ld_side` | each side of a `LaserDisc` in place of the discs, see [`super::ld`] |
//! | `firmware` `bios` | the boot ROM of the CD unit or of the Sega PAC, always |
//! | `firmware` `tmss`, `svp` | the boot ROM of the console and the internal ROM of the SVP, when they run |
//! | `firmware` `32x_vectors`, `32x_master`, `32x_slave` | the boot ROMs of the adapter, on a 32X CD |
//! | `durable` `bram` | the internal backup RAM at the start, always |
//! | `durable` `save` | the save of the cartridge, when there is one |
//! | `durable` `pcb_save` | the battery of the paged RAM cartridge, when it is fitted |
//! | `boot` `first_disc` | the disc in the tray at power-on, as a big-endian `u32`; absent for an empty tray |
//! | `boot` `cartridge_board` | the key of the chosen board, with a program |
//! | `boot` `backup_kib` | the size of the backup RAM cartridge, as a big-endian `u16` |
//! | `boot` `pcb` | the paged RAM cartridge: capacity in MiB, slot number, write protection |
//! | `boot` `straps` | the console board, region included, as a plain Mega Drive writes it |
//! | `entries` | the controllers and the options |
//!
//! A disc is only ever a digest here. The tray and the disc in it change while
//! the movie runs as events of its log, so the row keeps the first disc.
//!
//! The Play profile of the 32X CD is for local play only (ADR-0076 §4) and has
//! no row. Neither has a Mega `EverDrive` PRO, whose card this build cannot
//! put in a movie, nor a cartridge that a plain Mega Drive cannot record.
use std::{fmt, io, num::NonZeroU64, sync::Arc};

use sha2::{Digest as _, Sha256};
use top_content::mmi::MmiSet;
use top_core::{
    CD_BIOS_LEN, CdBios, CdLoadError, CdRegion, CdToc, LdSide, MdCd, MdMediumRole, PcbCapacity,
    PcbConfig, PcbSlot, S32xCd, S32xCdFirmware, S32xFirmware,
    cartridge::{CdBackupSize, Format},
};
use top_host_api::{StateError, entry_binds, wire::Entry};
use top_session::{
    CdMovieMedia, CdMovieSlot, MdSettings, Mode1Content, NativeSession, SaveStoreId,
    X32_FAST_CARTRIDGE_ROM_KEY, X32CdMode1Content,
    mld::{MldSession, Worker},
};
use top_workbench::{
    BenchMovie, Console, DigestScheme, DurableImage, Manifest, Medium, ReplayLaw, SeatManifest,
};

use super::{
    ld,
    md::{boot_value, named, straps},
};
use crate::{
    RuntimeSession,
    mld::DecodeWorker,
    movie::{self, BadManifest, Mismatch},
};

/// Names in the manifest. They are part of the movie format.
pub use super::{
    ld::LD_SIDE,
    md::{BOARD, CARTRIDGE, SAVE, STRAPS, SVP, TMSS},
    x32::{MASTER, SLAVE, VECTORS},
};
pub const DISC: &str = "disc";
pub const BIOS: &str = "bios";
pub const BRAM: &str = "bram";
pub const PCB_SAVE: &str = "pcb_save";
pub const FIRST_DISC: &str = "first_disc";
pub const BACKUP: &str = "backup_kib";
pub const PCB: &str = "pcb";

/// The entry with the profile of the CD unit, and its value for a console that
/// keeps every rule of the hardware.
const PROFILE: (&str, &str) = ("mcd_profile", "strict");

/// The files the host found for a movie of a Mega CD or a 32X CD. An image
/// that the movie does not name is not used.
#[derive(Clone, Copy)]
pub struct McdMedia<'a> {
    pub cartridge: &'a [u8],
    /// The user's TMSS firmware. Without it, or with one that is not the
    /// movie's, the built-in open firmware is tried.
    pub tmss: &'a [u8],
    pub svp: &'a [u8],
    pub bios: &'a [u8],
    /// The boot ROMs of the 32X, for a 32X CD.
    pub adapter: Option<&'a S32xFirmware>,
    /// In tray order.
    pub discs: &'a [CdToc],
}

/// The files the host found for a movie of a Mega LD.
#[derive(Clone)]
pub struct MldMedia<'a> {
    pub bios: &'a [u8],
    /// The disc set. `None` for a movie of an empty tray.
    pub mmi: Option<Arc<MmiSet>>,
}

#[derive(Debug)]
pub enum ReplayLaunchError {
    /// The row does not describe one console of this family.
    Unsupported,
    /// The host has no file for this role.
    MissingMedia(&'static str),
    Load(CdLoadError),
    /// The console does not take the backup RAM of the movie.
    Bram(StateError),
    /// The boot ROM cannot be used, or the decoder of a `LaserDisc` does not
    /// start.
    Host(io::Error),
    /// The manifest disagrees with itself.
    Manifest(BadManifest),
    /// The console was built and is not the movie's.
    Mismatch(Mismatch),
}

impl fmt::Display for ReplayLaunchError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unsupported => f.write_str("the movie is not of a single console with a Mega CD"),
            Self::MissingMedia(role) => write!(f, "the movie needs a file: {role}"),
            Self::Load(error) => write!(f, "the movie's console does not start: {error:?}"),
            Self::Bram(error) => write!(f, "the movie's backup RAM does not load: {error:?}"),
            Self::Host(error) => error.fmt(f),
            Self::Manifest(error) => error.fmt(f),
            Self::Mismatch(mismatch) => mismatch.fmt(f),
        }
    }
}

impl std::error::Error for ReplayLaunchError {}

fn law(core: &str, epoch: u32, schema: u64) -> ReplayLaw {
    ReplayLaw {
        core: core.into(),
        profile: "exact".into(),
        epoch,
        schema,
        field_cut: 0,
    }
}

/// Added to the behaviour epoch of a Mega CD or Mega LD movie. An anchor is a
/// hash of the saved state, and the spelling of that state changed once while
/// the behaviour did not: values that nothing reads again are now written in
/// one form. A movie of the old form is refused by its epoch, instead of
/// stopping at its first anchor as if it had diverged. Saved states of the old
/// form still load, so the epoch of the core stays.
///
/// Keep this value when you raise `BEHAVIOUR_EPOCH`. Movies compare only the
/// sum, and the sum may only grow: 29 is the old form, 30 (29 + 1) is this one,
/// and 31 (30 + 1) is this form with the next behaviour. A core epoch raised
/// with this term removed would give a sum that was already used, for movies
/// that behave differently.
const ANCHOR_FORM: u32 = 1;

pub(crate) fn replay_law(session: &NativeSession<MdCd>) -> ReplayLaw {
    law(
        "mcd",
        session.behaviour_epoch() + ANCHOR_FORM,
        session.schema_digest(),
    )
}

pub(crate) fn x32_replay_law(session: &NativeSession<S32xCd>) -> ReplayLaw {
    law("32xcd", session.behaviour_epoch(), session.schema_digest())
}

pub(crate) fn ld_replay_law(session: &MldSession) -> ReplayLaw {
    law(
        "mld",
        session.behaviour_epoch() + ANCHOR_FORM,
        session.schema_digest(),
    )
}

fn durable(role: &str, bytes: &[u8]) -> DurableImage {
    DurableImage {
        role: role.into(),
        sha256: Sha256::digest(bytes).into(),
        bytes: bytes.to_vec(),
    }
}

/// The row of a console, but for the memory that only its session can read.
fn row(name: &str, mounted: CdMovieMedia, board: top_core::Board) -> Console {
    let image = |role: &str, digest, size| Medium {
        role: role.into(),
        scheme: DigestScheme::Sha256,
        digest,
        size,
    };
    let mut media = Vec::new();
    let mut firmware = vec![image(BIOS, mounted.bios.sha256, CD_BIOS_LEN as u64)];
    let mut boot = vec![(STRAPS.into(), straps(board))];
    match mounted.slot {
        CdMovieSlot::Empty => {}
        CdMovieSlot::Program(images) => {
            for entry in images {
                let (list, role) = match entry.role {
                    MdMediumRole::Tmss => (&mut firmware, TMSS),
                    MdMediumRole::Svp => (&mut firmware, SVP),
                    _ => (&mut media, CARTRIDGE),
                };
                list.push(image(role, entry.sha256, entry.len));
            }
        }
        CdMovieSlot::Backup(size) => {
            let kib = u16::try_from(size.bytes() / 1024).unwrap_or(u16::MAX);
            boot.push((BACKUP.into(), kib.to_be_bytes().to_vec()));
        }
        CdMovieSlot::Pcb(pcb) => {
            let pcb = [
                pcb.capacity.mib(),
                pcb.slot.number(),
                pcb.write_protected.into(),
            ];
            boot.push((PCB.into(), pcb.to_vec()));
        }
    }
    for (role, (digest, size)) in [VECTORS, MASTER, SLAVE]
        .into_iter()
        .zip(mounted.adapter.into_iter().flatten())
    {
        firmware.push(image(role, digest, size));
    }
    media.extend(mounted.discs.into_iter().map(|(digest, lead_out)| Medium {
        role: DISC.into(),
        scheme: DigestScheme::Fingerprint,
        digest,
        size: u64::from(lead_out) * (2352 + 96),
    }));
    if let Some(first) = mounted.first {
        boot.push((FIRST_DISC.into(), first.to_be_bytes().to_vec()));
    }
    Console {
        name: name.into(),
        media,
        firmware,
        durable: Vec::new(),
        boot,
        ports: Vec::new(),
    }
}

/// `None` for a console that a cold start cannot build again.
pub(crate) fn console(session: &NativeSession<MdCd>) -> Option<Console> {
    let mounted = session.movie_media()?;
    let program = matches!(mounted.slot, CdMovieSlot::Program(_));
    let mut console = row("mcd", mounted, session.board_straps());
    if program {
        let board = session.settings().cartridge_board().key;
        console.boot.push((BOARD.into(), board.into()));
    }
    let bram = session.persisted_save_store(SaveStoreId::CdBram);
    console.durable.push(durable(BRAM, bram));
    let save = session.persisted_save();
    if !save.is_empty() {
        console.durable.push(durable(SAVE, save));
    }
    Some(console)
}

/// `None` for a console that a cold start cannot build again.
pub(crate) fn x32_console(session: &NativeSession<S32xCd>) -> Option<Console> {
    let mounted = session.movie_media()?;
    let program = matches!(mounted.slot, CdMovieSlot::Program(_));
    let mut console = row("32xcd", mounted, session.board_straps());
    if program {
        let board = session.settings().cartridge_board().key;
        console.boot.push((BOARD.into(), board.into()));
    }
    let bram = session.persisted_cd_bram();
    console.durable.push(durable(BRAM, bram));
    let save = session.persisted_cartridge_save();
    if !save.is_empty() {
        console.durable.push(durable(SAVE, save));
    }
    if let Some(battery) = session.initial_pcb_battery() {
        console.durable.push(durable(PCB_SAVE, battery));
    }
    Some(console)
}

/// `None` for a console that a cold start cannot build again.
pub(crate) fn ld_console(session: &MldSession) -> Option<Console> {
    let mut console = row("mld", session.movie_media()?, session.board_straps());
    let sides: Vec<_> = session.sides().iter().map(ld::side_identity).collect();
    console.media = ld::side_media(&sides);
    let bram = session.persisted_cd_bram();
    console.durable.push(durable(BRAM, bram));
    Some(console)
}

fn single_seat(movie: &BenchMovie) -> Result<&SeatManifest, ReplayLaunchError> {
    let Manifest::Bound { seats, .. } = &movie.manifest else {
        return Err(ReplayLaunchError::Unsupported);
    };
    let [row] = &seats[..] else {
        return Err(ReplayLaunchError::Unsupported);
    };
    movie::check_digests(&movie.manifest).map_err(ReplayLaunchError::Manifest)?;
    Ok(row)
}

/// Power on the Mega CD that `movie` was made on, once its manifest agrees
/// with itself. See [`from_manifest`].
///
/// # Errors
/// Refuses a movie without a manifest or of several machines, a damaged
/// manifest, and whatever [`from_manifest`] refuses.
pub fn from_movie(
    movie: &BenchMovie,
    media: McdMedia<'_>,
    user: &MdSettings,
) -> Result<NativeSession<MdCd>, ReplayLaunchError> {
    from_manifest(single_seat(movie)?, media, user)
}

/// Power on the 32X CD that `movie` was made on, once its manifest agrees with
/// itself. See [`from_x32_manifest`].
///
/// # Errors
/// Refuses a movie without a manifest or of several machines, a damaged
/// manifest, and whatever [`from_x32_manifest`] refuses.
pub fn from_x32_movie(
    movie: &BenchMovie,
    media: McdMedia<'_>,
    user: &MdSettings,
) -> Result<NativeSession<S32xCd>, ReplayLaunchError> {
    from_x32_manifest(single_seat(movie)?, media, user)
}

/// Power on the Mega LD that `movie` was made on, once its manifest agrees
/// with itself. See [`from_ld_manifest`].
///
/// # Errors
/// Refuses a movie without a manifest or of several machines, a damaged
/// manifest, and whatever [`from_ld_manifest`] refuses.
pub fn from_ld_movie(
    movie: &BenchMovie,
    media: MldMedia<'_>,
    user: &MdSettings,
) -> Result<MldSession, ReplayLaunchError> {
    from_ld_manifest(single_seat(movie)?, media, user)
}

/// A row in the terms of the loaders.
struct Recipe<'a> {
    console: &'a Console,
    /// Everything that binds comes from the row, the rest from the user.
    settings: MdSettings,
    bios: CdBios,
    strict: bool,
    program: bool,
    first: Option<u32>,
    bram: &'a [u8],
    save: Option<&'a [u8]>,
    pcb: Option<(PcbConfig, &'a [u8])>,
    backup: Option<CdBackupSize>,
}

impl<'a> Recipe<'a> {
    fn read(
        row: &'a SeatManifest,
        disc_role: &str,
        bios: &[u8],
        mut settings: MdSettings,
    ) -> Result<Self, ReplayLaunchError> {
        let unsupported = || ReplayLaunchError::Unsupported;
        let [console] = &row.consoles[..] else {
            return Err(unsupported());
        };
        let program = console
            .media
            .first()
            .is_some_and(|medium| medium.role == CARTRIDGE);
        if console.media[usize::from(program)..]
            .iter()
            .any(|medium| medium.role != disc_role)
        {
            return Err(unsupported());
        }
        let [mut bram, mut save, mut battery] = [None; 3];
        for image in &console.durable {
            let slot = match image.role.as_str() {
                BRAM => &mut bram,
                SAVE => &mut save,
                PCB_SAVE => &mut battery,
                _ => return Err(unsupported()),
            };
            if slot.replace(image.bytes.as_slice()).is_some() {
                return Err(unsupported());
            }
        }
        let first = boot_value(&console.boot, FIRST_DISC)
            .map(|bytes| bytes.try_into().map(u32::from_be_bytes))
            .transpose()
            .map_err(|_| unsupported())?;
        let backup = boot_value(&console.boot, BACKUP)
            .map(|bytes| {
                let kib = u16::from_be_bytes(bytes.try_into().ok()?);
                CdBackupSize::from_kib(kib)
            })
            .map(|size| size.ok_or_else(unsupported))
            .transpose()?;
        let pcb = boot_value(&console.boot, PCB)
            .map(|bytes| pcb(bytes).ok_or_else(unsupported))
            .transpose()?;
        let pcb = match (pcb, battery) {
            (None, None) => None,
            (Some(pcb), Some(battery)) => Some((pcb, battery)),
            _ => return Err(unsupported()),
        };
        if usize::from(program) + usize::from(backup.is_some()) + usize::from(pcb.is_some()) > 1 {
            return Err(unsupported());
        }

        // The disc has a region too, and an option can leave the choice to it.
        // The straps say what the console was in the end.
        let region = match boot_value(&console.boot, STRAPS) {
            Some([_, _, 1, ..]) => CdRegion::Europe,
            Some([_, 0, 0, ..]) => CdRegion::Japan,
            Some([_, 1, 0, ..]) => CdRegion::Usa,
            _ => return Err(unsupported()),
        };
        settings.detect_region(Some(region));
        // What this build does not know is found by the comparison at the end,
        // which names it.
        for entry in row.entries.iter().filter(|entry| entry_binds(entry)) {
            let _ = settings.select(&entry.id, &entry.value);
        }
        if let Some(key) =
            boot_value(&console.boot, BOARD).and_then(|key| std::str::from_utf8(key).ok())
        {
            settings.set_cartridge_board(key);
        }
        if bios.is_empty() {
            return Err(ReplayLaunchError::MissingMedia(BIOS));
        }
        let bios = top_content::firmware::cd_bios_image(bios.to_vec(), region)
            .map_err(ReplayLaunchError::Host)?;
        let (id, value) = PROFILE;
        Ok(Self {
            console,
            settings,
            bios,
            strict: row
                .entries
                .iter()
                .any(|entry| entry.id == id && entry.value == value),
            program,
            first,
            bram: bram.ok_or_else(unsupported)?,
            save,
            pcb,
            backup,
        })
    }

    /// The program and the discs, when the host has all that the row names.
    fn check_files(&self, media: &McdMedia<'_>) -> Result<(), ReplayLaunchError> {
        if self.program && media.cartridge.is_empty() {
            return Err(ReplayLaunchError::MissingMedia(CARTRIDGE));
        }
        if media.discs.len() < self.console.media.len() - usize::from(self.program) {
            return Err(ReplayLaunchError::MissingMedia(DISC));
        }
        Ok(())
    }
}

fn pcb(bytes: &[u8]) -> Option<PcbConfig> {
    let &[capacity, slot, write_protected @ (0 | 1)] = bytes else {
        return None;
    };
    Some(PcbConfig {
        capacity: match capacity {
            4 => PcbCapacity::Mib4,
            8 => PcbCapacity::Mib8,
            16 => PcbCapacity::Mib16,
            _ => return None,
        },
        slot: PcbSlot::new(slot)?,
        write_protected: write_protected == 1,
    })
}

/// The built console, when it is the movie's.
fn checked<S: RuntimeSession>(row: &SeatManifest, mut session: S) -> Result<S, ReplayLaunchError> {
    let live = movie::seat_manifest(&mut session, &row.system, &[])
        .ok_or(ReplayLaunchError::Unsupported)?;
    movie::compare(row, &live).map_err(ReplayLaunchError::Mismatch)?;
    Ok(session)
}

/// Power on the Mega CD that `row` describes. Everything that binds comes from
/// the row; `user` gives the presentation and is not changed.
///
/// The caller has checked the row with [`movie::check_digests`].
///
/// # Errors
/// Refuses a row of another shape, a missing file, media that the loader
/// refuses, and a console that is not the movie's in the end, naming the first
/// difference.
pub fn from_manifest(
    row: &SeatManifest,
    media: McdMedia<'_>,
    user: &MdSettings,
) -> Result<NativeSession<MdCd>, ReplayLaunchError> {
    let recipe = Recipe::read(row, DISC, media.bios, user.clone())?;
    recipe.check_files(&media)?;
    if recipe.pcb.is_some() {
        return Err(ReplayLaunchError::Unsupported);
    }
    let session = if recipe.program {
        // The cartridge starts with one disc in the closed tray.
        let ([disc, ..], Some(0)) = (media.discs, recipe.first) else {
            return Err(ReplayLaunchError::Unsupported);
        };
        recipe.settings.load_mode1(Mode1Content {
            bytes: media.cartridge,
            format: Format::Auto,
            tmss: named(recipe.console, TMSS, media.tmss).into(),
            irom: named(recipe.console, SVP, media.svp),
            bios: recipe.bios,
            toc: disc.clone(),
            instance: NonZeroU64::MIN,
            save: recipe.save,
        })
    } else {
        recipe.settings.load_disc_set_with_slot(
            recipe.bios,
            recipe.strict,
            NonZeroU64::MIN,
            media.discs.to_vec(),
            recipe.first,
            recipe.backup.map(|size| (size, recipe.save)),
        )
    };
    let mut session = session.map_err(ReplayLaunchError::Load)?;
    session
        .load_initial_cd_bram(recipe.bram)
        .map_err(ReplayLaunchError::Bram)?;
    checked(row, session)
}

/// Power on the 32X CD that `row` describes, always in the Exact profile. See
/// [`from_manifest`].
///
/// # Errors
/// Refuses what [`from_manifest`] refuses, and missing boot ROMs of the
/// adapter.
pub fn from_x32_manifest(
    row: &SeatManifest,
    media: McdMedia<'_>,
    user: &MdSettings,
) -> Result<NativeSession<S32xCd>, ReplayLaunchError> {
    let mut settings = user.clone();
    // These options exist only once they are added. A console without a
    // program has none for the timing of a cartridge.
    let timing = |entry: &Entry| entry.id == X32_FAST_CARTRIDGE_ROM_KEY;
    if row.entries.iter().any(timing) {
        settings.add_s32x_hacks();
    }
    settings.add_x32cd_options();
    let recipe = Recipe::read(row, DISC, media.bios, settings)?;
    recipe.check_files(&media)?;
    if recipe.backup.is_some() {
        return Err(ReplayLaunchError::Unsupported);
    }
    let firmware = S32xCdFirmware {
        cd: recipe.bios,
        adapter: media
            .adapter
            .ok_or(ReplayLaunchError::MissingMedia(VECTORS))?
            .clone(),
    };
    let discs = media.discs.to_vec();
    let session = if recipe.program {
        recipe.settings.load_x32cd_mode1(X32CdMode1Content {
            bytes: media.cartridge,
            tmss: named(recipe.console, TMSS, media.tmss).into(),
            firmware,
            discs,
            inserted: recipe.first,
            instance: NonZeroU64::MIN,
            save: recipe.save,
        })
    } else {
        recipe.settings.load_x32cd_disc_with_pcb(
            firmware,
            discs,
            recipe.first,
            NonZeroU64::MIN,
            recipe.pcb,
        )
    };
    let mut session = session.map_err(ReplayLaunchError::Load)?;
    session
        .load_initial_cd_bram(recipe.bram)
        .map_err(ReplayLaunchError::Bram)?;
    checked(row, session)
}

/// Power on the Mega LD that `row` describes. See [`from_manifest`].
///
/// # Errors
/// Refuses what [`from_manifest`] refuses, and a host that cannot start the
/// picture decoder.
pub fn from_ld_manifest(
    row: &SeatManifest,
    media: MldMedia<'_>,
    user: &MdSettings,
) -> Result<MldSession, ReplayLaunchError> {
    ld_manifest_with(row, media, user, |settings, bios, sides, first, worker| {
        MldSession::configured(settings, bios, NonZeroU64::MIN, sides, first, worker)
    })
}

/// [`from_ld_movie`] with a program of the project in place of the PAC BIOS.
#[cfg(test)]
pub(crate) fn from_ld_movie_authored(
    movie: &BenchMovie,
    media: MldMedia<'_>,
    boot: impl FnOnce(
        Vec<LdSide>,
        Option<u32>,
        Option<Box<dyn Worker>>,
    ) -> Result<MldSession, CdLoadError>,
) -> Result<MldSession, ReplayLaunchError> {
    let row = single_seat(movie)?;
    let user = MdSettings::default();
    ld_manifest_with(row, media, &user, |_, _, sides, first, worker| {
        boot(sides, first, worker)
    })
}

fn ld_manifest_with(
    row: &SeatManifest,
    media: MldMedia<'_>,
    user: &MdSettings,
    boot: impl FnOnce(
        MdSettings,
        CdBios,
        Vec<LdSide>,
        Option<u32>,
        Option<Box<dyn Worker>>,
    ) -> Result<MldSession, CdLoadError>,
) -> Result<MldSession, ReplayLaunchError> {
    let recipe = Recipe::read(row, LD_SIDE, media.bios, user.clone())?;
    if recipe.program || recipe.backup.is_some() || recipe.pcb.is_some() {
        return Err(ReplayLaunchError::Unsupported);
    }
    let (sides, worker) = match media.mmi {
        Some(mmi) => (ld::sides_from_mmi(&mmi), DecodeWorker::new(mmi)),
        None if recipe.console.media.is_empty() => (Vec::new(), DecodeWorker::empty()),
        None => return Err(ReplayLaunchError::MissingMedia(LD_SIDE)),
    };
    let worker = worker.map_err(ReplayLaunchError::Host)?;
    let mut session = boot(
        recipe.settings,
        recipe.bios,
        sides,
        recipe.first,
        Some(Box::new(worker)),
    )
    .map_err(ReplayLaunchError::Load)?;
    session
        .load_initial_cd_bram(recipe.bram)
        .map_err(ReplayLaunchError::Bram)?;
    checked(row, session)
}

#[cfg(test)]
mod tests {
    use top_core::{CdBiosStatus, CdModel, CdTrack};
    use top_host_api::OptionSet as _;
    use top_session::MD_REGION_KEY;

    use super::*;
    use crate::tests::mars;

    fn disc(marker: u8) -> CdToc {
        let track = CdTrack {
            start: 0,
            index_one: 150,
            data: true,
        };
        CdToc::try_new(Box::new([track]), 151)
            .unwrap()
            .with_fingerprint([marker; 32])
    }

    fn settings(options: &[(&str, &str)]) -> MdSettings {
        let mut settings = MdSettings::default();
        settings.add_x32cd_options();
        settings.select(MD_REGION_KEY, "usa").unwrap();
        for (key, value) in options {
            settings.select(key, value).unwrap();
        }
        settings
    }

    fn bios() -> CdBios {
        let image = vec![0; CD_BIOS_LEN].into();
        let status = CdBiosStatus::Candidate;
        CdBios::new(image, CdRegion::Usa, CdModel::Model1, status).unwrap()
    }

    fn firmware() -> S32xCdFirmware {
        S32xCdFirmware {
            cd: bios(),
            adapter: mars::firmware(),
        }
    }

    fn row<S: RuntimeSession>(mut session: S) -> SeatManifest {
        movie::seat_manifest(&mut session, "test", &[]).unwrap()
    }

    fn mega_cd(discs: Vec<CdToc>, backup: Option<CdBackupSize>) -> SeatManifest {
        let first = (!discs.is_empty()).then_some(0);
        let slot = backup.map(|size| (size, None));
        let session = settings(&[])
            .load_disc_set_with_slot(bios(), false, NonZeroU64::MIN, discs, first, slot)
            .unwrap();
        row(session)
    }

    static BLANK: [u8; CD_BIOS_LEN] = [0; CD_BIOS_LEN];

    fn media<'a>(
        cartridge: &'a [u8],
        adapter: Option<&'a S32xFirmware>,
        discs: &'a [CdToc],
    ) -> McdMedia<'a> {
        McdMedia {
            cartridge,
            tmss: &[],
            svp: &[],
            bios: &BLANK,
            adapter,
            discs,
        }
    }

    /// A 32X CD has the option for the timing of the cartridge only when it
    /// starts from one.
    #[test]
    fn the_options_of_a_32x_cd_come_from_the_row() {
        let adapter = mars::firmware();
        let discs = [disc(1)];
        let disc_boot = settings(&[])
            .load_x32cd_disc(firmware(), discs.to_vec(), Some(0), NonZeroU64::MIN)
            .unwrap();
        let cartridge = mars::cartridge();
        let cartridge_boot = settings(&[])
            .load_x32cd_mode1(X32CdMode1Content {
                bytes: &cartridge,
                tmss: Box::default(),
                firmware: firmware(),
                discs: discs.to_vec(),
                inserted: Some(0),
                instance: NonZeroU64::MIN,
                save: None,
            })
            .unwrap();
        let mut user = MdSettings::default();
        user.select(MD_REGION_KEY, "japan").unwrap();
        for (row, cartridge, timing) in [
            (row(disc_boot), &[][..], false),
            (row(cartridge_boot), &cartridge[..], true),
        ] {
            let has = |entry: &Entry| entry.id == X32_FAST_CARTRIDGE_ROM_KEY;
            assert_eq!(row.entries.iter().any(has), timing);
            let media = media(cartridge, Some(&adapter), &discs);
            let session = from_x32_manifest(&row, media, &user).unwrap();
            assert_eq!(session.settings().value(MD_REGION_KEY), Some("usa"));
        }
        assert_eq!(user.value(MD_REGION_KEY), Some("japan"));
    }

    #[test]
    fn a_row_of_another_shape_is_refused() {
        let size = CdBackupSize::from_kib(64).unwrap();
        let damages: [fn(&mut SeatManifest); 9] = [
            |row| row.consoles.clear(),
            |row| row.consoles[0].media[0].role = LD_SIDE.into(),
            |row| row.consoles[0].durable.clear(),
            |row| row.consoles[0].durable[0].role = "other".into(),
            |row| {
                let bram = row.consoles[0].durable[0].clone();
                row.consoles[0].durable.push(bram);
            },
            |row| row.consoles[0].boot.retain(|(key, _)| key != STRAPS),
            |row| row.consoles[0].boot.push((FIRST_DISC.into(), vec![0])),
            |row| row.consoles[0].boot.push((PCB.into(), vec![4, 1, 0])),
            |row| {
                for (_, value) in &mut row.consoles[0].boot {
                    if value[..] == 64_u16.to_be_bytes() {
                        value[1] = 65;
                    }
                }
            },
        ];
        let discs = [disc(1)];
        for (number, damage) in damages.into_iter().enumerate() {
            let mut row = mega_cd(discs.to_vec(), Some(size));
            if number == 6 {
                row.consoles[0].boot.retain(|(key, _)| key != FIRST_DISC);
            }
            damage(&mut row);
            let started = from_manifest(&row, media(&[], None, &discs), &settings(&[]));
            assert!(
                matches!(started, Err(ReplayLaunchError::Unsupported)),
                "{number}"
            );
        }
    }

    #[test]
    fn a_console_without_a_disc_starts_without_one() {
        let row = mega_cd(Vec::new(), None);
        assert!(row.consoles[0].media.is_empty());
        assert_eq!(boot_value(&row.consoles[0].boot, FIRST_DISC), None);
        from_manifest(&row, media(&[], None, &[]), &settings(&[])).unwrap();
        // The disc of the user is not one of the movie.
        let discs = [disc(1)];
        assert!(matches!(
            from_manifest(&row, media(&[], None, &discs), &settings(&[])),
            Err(ReplayLaunchError::Mismatch(Mismatch::Medium(_)))
        ));
    }
}
