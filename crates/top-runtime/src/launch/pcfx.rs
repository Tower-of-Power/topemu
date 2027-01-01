// SPDX-License-Identifier: MPL-2.0
//! The row of a PC-FX or a PC-FXGA in the manifest of a movie, and the launch
//! from it (ADR-0042 §2.4, "The manifest is also the recipe").
//!
//! | Part | Content |
//! | --- | --- |
//! | `media` `disc` | each disc in tray order (fingerprint), with the bytes of its sectors and subchannel as the size |
//! | `media` `program` | each file of a direct upload in order (SHA-256) |
//! | `firmware` `bios` | the BIOS of the console or of the card (SHA-256) |
//! | `durable` `internal`, `fxbmp` | the backup memories at the start. A freshly formatted one is left out |
//! | `boot` `board` | 1 byte: `0` PC-FX, `1` PC-FXGA |
//! | `boot` `fxbmp` | byte `1` when the FX-BMP card is fitted; left out otherwise |
//! | `boot` `first_disc` | the disc in the tray at power-on, a big-endian `u32` counted from 0; left out without discs |
//! | `boot` `port1`, `port2` | 1 byte each, [`PcfxPortDevice`]: the devices at power-on. Later changes are records |
//!
//! The devices are not in the ports of the row, which tell the consoles of one
//! seat apart. A disc without a fingerprint has no row, and the refusal of a
//! recording names it ([`PcfxSession::unrecordable_part`]).

use std::{fmt, num::NonZeroU64};

use sha2::{Digest as _, Sha256};
use top_core::{
    CdMedia,
    pcfx::{HuExeProgram, PcfxBios, PcfxBoard, PcfxPortDevice, PcfxSaveStore},
};
use top_session::{MediumIdentity, PcfxBackupBootError, PcfxBoot, PcfxSession};
use top_workbench::{
    BenchMovie, Console, DigestScheme, DurableImage, Manifest, Medium, ReplayLaw, SeatManifest,
};

use crate::{
    movie::{self, BadManifest, Mismatch},
    pcfx::PcfxRuntimeSession,
};

/// Names in the manifest of a PC-FX. They are part of the movie format. The
/// backup memories have the names of [`PcfxSaveStore::name`].
pub const DISC: &str = "disc";
pub const PROGRAM: &str = "program";
pub const BIOS: &str = "bios";
pub const BOARD: &str = "board";
pub const FXBMP: &str = "fxbmp";
pub const FIRST_DISC: &str = "first_disc";
pub const PORTS: [&str; 2] = ["port1", "port2"];

/// The files that the host found for a movie.
pub struct PcfxMedia {
    pub bios: PcfxBios,
    /// In tray order.
    pub discs: Vec<CdMedia>,
    pub program: Option<HuExeProgram>,
}

#[derive(Debug)]
pub enum ReplayLaunchError {
    /// The row does not describe a console that can be started.
    Unsupported,
    /// The console refused to power on.
    Boot(PcfxBackupBootError),
    /// The manifest disagrees with itself.
    Manifest(BadManifest),
    /// The console was built and is not the movie's.
    Mismatch(Mismatch),
}

impl fmt::Display for ReplayLaunchError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unsupported => f.write_str("the movie is not of a single PC-FX"),
            Self::Boot(error) => error.fmt(f),
            Self::Manifest(error) => error.fmt(f),
            Self::Mismatch(mismatch) => mismatch.fmt(f),
        }
    }
}

impl std::error::Error for ReplayLaunchError {}

impl From<Mismatch> for ReplayLaunchError {
    fn from(mismatch: Mismatch) -> Self {
        Self::Mismatch(mismatch)
    }
}

pub(crate) fn replay_law(session: &PcfxSession) -> ReplayLaw {
    ReplayLaw {
        core: "pcfx".into(),
        profile: "exact".into(),
        epoch: session.behaviour_epoch(),
        schema: session.schema_digest(),
        field_cut: 0,
    }
}

fn image(role: &str, image: MediumIdentity) -> Medium {
    Medium {
        role: role.into(),
        scheme: DigestScheme::Sha256,
        digest: image.sha256,
        size: image.bytes,
    }
}

fn disc(fingerprint: [u8; 32], lead_out: u32) -> Medium {
    Medium {
        role: DISC.into(),
        scheme: DigestScheme::Fingerprint,
        digest: fingerprint,
        size: u64::from(lead_out) * (2352 + 96),
    }
}

/// The row of `session`. `None` for a console that no launch from a movie
/// builds.
pub(crate) fn console(session: &PcfxSession) -> Option<Console> {
    let held = session.movie_media()?;
    let profile = session.profile();
    let board = u8::from(profile.board() == PcfxBoard::Fxga);
    let mut boot = vec![(BOARD.into(), vec![board])];
    if profile.fxbmp() {
        boot.push((FXBMP.into(), vec![1]));
    }
    if let Some(first) = held.first {
        let first = u32::from(first).to_be_bytes();
        boot.push((FIRST_DISC.into(), first.to_vec()));
    }
    for (key, device) in PORTS.into_iter().zip(held.ports) {
        boot.push((key.into(), vec![device as u8]));
    }
    let durable = PcfxSaveStore::ALL.into_iter().zip(held.saves);
    let durable = durable.filter_map(|(store, bytes)| {
        let bytes = bytes?.into_vec();
        Some(DurableImage {
            role: store.name().into(),
            sha256: Sha256::digest(&bytes).into(),
            bytes,
        })
    });
    let discs = held.discs.into_iter();
    let program = held.program.into_iter();
    Some(Console {
        name: "pcfx".into(),
        media: discs
            .map(|(fingerprint, lead_out)| disc(fingerprint, lead_out))
            .chain(program.map(|file| image(PROGRAM, file)))
            .collect(),
        firmware: vec![image(BIOS, held.bios)],
        durable: durable.collect(),
        boot,
        ports: Vec::new(),
    })
}

/// What a movie started with, for a host to look for its files.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RecordedStart {
    pub board: PcfxBoard,
    /// The SHA-256 of the BIOS.
    pub bios: [u8; 32],
    pub fxbmp: bool,
    /// The disc in the tray, counted from 0.
    pub first: u8,
    pub ports: [PcfxPortDevice; 2],
}

impl RecordedStart {
    /// `None` for a row that is not of a PC-FX.
    #[must_use]
    pub fn of(row: &Console) -> Option<Self> {
        let value = |key: &str| {
            let mut pairs = row.boot.iter().filter(|(name, _)| name == key);
            let (_, value) = pairs.next()?;
            pairs.next().is_none().then_some(&value[..])
        };
        let present = |key: &str| row.boot.iter().any(|(name, _)| name == key);
        let [bios] = &row.firmware[..] else {
            return None;
        };
        let device = |key| match value(key)? {
            [0] => Some(PcfxPortDevice::None),
            [1] => Some(PcfxPortDevice::Pad),
            [2] => Some(PcfxPortDevice::Mouse),
            _ => None,
        };
        let [first, second] = PORTS.map(device);
        Some(Self {
            board: match value(BOARD)? {
                [0] => PcfxBoard::Console,
                [1] => PcfxBoard::Fxga,
                _ => return None,
            },
            bios: bios.digest,
            fxbmp: match present(FXBMP).then(|| value(FXBMP)) {
                None => false,
                Some(Some([1])) => true,
                Some(_) => return None,
            },
            first: if present(FIRST_DISC) {
                let index = u32::from_be_bytes(value(FIRST_DISC)?.try_into().ok()?);
                u8::try_from(index).ok()?
            } else {
                0
            },
            ports: [first?, second?],
        })
    }

    /// The start of a movie. `None` for a movie that [`from_movie`] refuses
    /// anyway.
    #[must_use]
    pub fn of_movie(movie: &BenchMovie) -> Option<Self> {
        let Manifest::Bound { seats, .. } = &movie.manifest else {
            return None;
        };
        Self::of(seats.first()?.consoles.first()?)
    }
}

/// Power on the console that `movie` was made on, once its manifest agrees with
/// itself. See [`from_manifest`].
///
/// # Errors
/// Refuses a movie without a manifest or of several machines, a damaged
/// manifest, and whatever [`from_manifest`] refuses.
pub fn from_movie(
    movie: &BenchMovie,
    media: PcfxMedia,
) -> Result<PcfxRuntimeSession, ReplayLaunchError> {
    let Manifest::Bound { seats, .. } = &movie.manifest else {
        return Err(ReplayLaunchError::Unsupported);
    };
    let [row] = &seats[..] else {
        return Err(ReplayLaunchError::Unsupported);
    };
    movie::check_digests(&movie.manifest).map_err(ReplayLaunchError::Manifest)?;
    from_manifest(row, media)
}

/// The media of a console, in the terms of its row. `None` with a disc that has
/// no fingerprint, since a recording has no row for one either.
fn given(media: &PcfxMedia) -> Option<Vec<Medium>> {
    let discs = media.discs.iter();
    let discs = discs.map(|held| Some(disc(held.fingerprint()?, held.lead_out())));
    let mut given = discs.collect::<Option<Vec<_>>>()?;
    let files = media.program.iter().flat_map(HuExeProgram::files);
    let files = files.map(|&(sha256, bytes)| image(PROGRAM, MediumIdentity { sha256, bytes }));
    given.extend(files);
    Some(given)
}

/// Power on the console that `row` describes, with `media` in it. The card, the
/// disc in the tray, the devices and the saves come from the manifest, and no
/// save file is opened.
///
/// The caller has checked the row with [`movie::check_digests`].
///
/// # Errors
/// Refuses a row of another shape, files that are not the movie's, and a
/// console that is not the movie's in the end, naming the first difference.
pub fn from_manifest(
    row: &SeatManifest,
    media: PcfxMedia,
) -> Result<PcfxRuntimeSession, ReplayLaunchError> {
    let [console] = &row.consoles[..] else {
        return Err(ReplayLaunchError::Unsupported);
    };
    let start = RecordedStart::of(console).ok_or(ReplayLaunchError::Unsupported)?;
    let mut saves: [Option<&[u8]>; 2] = [None, None];
    for durable in &console.durable {
        let mut stores = PcfxSaveStore::ALL.into_iter();
        let store = stores.find(|store| store.name() == durable.role);
        let store = store.ok_or(ReplayLaunchError::Unsupported)?;
        if saves[store as usize].replace(&durable.bytes).is_some() {
            return Err(ReplayLaunchError::Unsupported);
        }
    }
    // The files come first: with fewer discs or the BIOS of the other board, the
    // console would not start and not say which file is wrong.
    let held = given(&media).ok_or_else(|| Mismatch::Medium(DISC.into()))?;
    if let Some(medium) = movie::first_difference(&console.media, &held) {
        return Err(Mismatch::Medium(medium.role.clone()).into());
    }
    let (sha256, bytes) = media.bios.identity();
    if console.firmware != [image(BIOS, MediumIdentity { sha256, bytes })] {
        return Err(Mismatch::Firmware(BIOS.into()).into());
    }
    let boot = match media.program {
        Some(program) => PcfxBoot::huexe(media.bios, start.fxbmp, program),
        None => PcfxBoot::disc(media.bios, start.fxbmp, media.discs),
    };
    let boot = boot.starting_with(start.ports, start.first);
    let [internal, card] = saves;
    let session = PcfxSession::boot_with_backups(boot, NonZeroU64::MIN, internal, card);
    let session = session.map_err(|error| match error {
        PcfxBackupBootError::Backup(store) => {
            ReplayLaunchError::Mismatch(Mismatch::Durable(store.name().into()))
        }
        PcfxBackupBootError::Firmware(_) => ReplayLaunchError::Boot(error),
    })?;
    let mut runtime = PcfxRuntimeSession::from(session);
    let live = movie::seat_manifest(&mut runtime, &row.system, &[])
        .ok_or(ReplayLaunchError::Unsupported)?;
    movie::compare(row, &live)?;
    Ok(runtime)
}
