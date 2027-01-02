// SPDX-License-Identifier: MPL-2.0
//! Starting a console of a declared family (ADR-0064 §2.5).
//!
//! A host resolves an entry of its library to [`Content`] and asks the family
//! to prepare it. The family reads its settings and its firmware, checks
//! everything, and gives back a [`FamilyStart`] that starts any number of
//! times. What fails goes up as a typed [`StartError`]: the words for a player
//! are the host's.
//!
//! No text here has a path of the player's.

use std::{
    error::Error,
    fmt, io,
    path::{Path, PathBuf},
    sync::Arc,
};

use top_content::{
    ContentId, Family, MediumId, Profile,
    facts::{Catalogue, Confidence, Origin, Table},
    firmware::{Folder, Slot},
};
use top_core::CdMedia;
use top_host_api::CoreSession;

use crate::{
    BoxClock, FrameReceiver, Runtime, RuntimeOptions,
    config::Config,
    movie::{BenchMovie, MovieRefusal},
    save_media::SaveFolder,
};

pub struct StartRequest<'a> {
    pub config: &'a Config,
    /// The settings key of the entry (ADR-0066 §2.4).
    pub key: &'a str,
    pub content: &'a Content,
    /// Folder of the firmware files. A choice of the player is in `config`.
    pub firmware: &'a Path,
}

/// What the entry and its settings resolved to (ADR-0066).
#[derive(Clone, Debug)]
pub struct Content {
    pub id: ContentId,
    /// One for each `id.media`, in that order. May be empty.
    pub media: Vec<Medium>,
}

#[derive(Clone)]
pub enum Medium {
    /// One run of bytes, such as a cartridge.
    Bytes(Arc<[u8]>),
    /// An opened disc. Its sectors come from the image while the machine runs.
    Disc(Box<CdMedia>),
}

// The payload of a medium is never printed.
impl fmt::Debug for Medium {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Bytes(bytes) => f.debug_tuple("Bytes").field(&bytes.len()).finish(),
            Self::Disc(disc) => f.debug_tuple("Disc").field(&disc.lead_out()).finish(),
        }
    }
}

impl Medium {
    /// The bytes of a medium that is one run of them.
    #[must_use]
    pub const fn bytes(&self) -> Option<&Arc<[u8]>> {
        match self {
            Self::Bytes(bytes) => Some(bytes),
            Self::Disc(_) => None,
        }
    }

    /// The bytes for the slot `role`, which takes no disc.
    ///
    /// # Errors
    /// Refuses a disc.
    pub fn bytes_for(&self, role: &str) -> Result<&Arc<[u8]>, StartError> {
        self.bytes()
            .ok_or_else(|| StartError::NoSlot { role: role.into() })
    }
}

impl Content {
    #[must_use]
    pub fn new(profile: Profile, media: impl IntoIterator<Item = (MediumId, Medium)>) -> Self {
        let (ids, media) = media.into_iter().unzip();
        let id = ContentId {
            profile,
            media: ids,
        };
        Self { id, media }
    }

    /// The medium in the place `role` of the machine.
    #[must_use]
    pub fn medium(&self, role: &str) -> Option<&Medium> {
        let place = self.id.media.iter().position(|medium| medium.role == role);
        self.media.get(place?)
    }
}

/// A disc and its settings identity. Keep the provider with the prepared
/// console so trial starts and the live driver see the same timeline.
pub struct DiscStart {
    pub id: top_content::ContentId,
    pub start: Box<dyn FamilyStart>,
}

/// A console ready to start, any number of times.
pub trait FamilyStart: Send + Sync {
    /// The session alone: a trial start, a tool, a test.
    ///
    /// # Errors
    /// Reports what the machine refuses.
    fn session(&self) -> io::Result<Box<dyn CoreSession>>;

    /// Start the runtime, paused.
    ///
    /// # Errors
    /// Reports what [`Self::session`] does, and the errors of
    /// [`Runtime::spawn_with`].
    fn spawn(
        &self,
        clock: BoxClock,
        saves: Option<SaveFolder>,
        options: RuntimeOptions,
    ) -> io::Result<(Runtime, FrameReceiver)>;

    /// Start the machine that `movie` was made on, paused, for the player of
    /// the runtime. The caller then gives it the movie. Media and firmware are
    /// those of this start. The settings and the saves are the movie's.
    ///
    /// `saves` is the player's folder of saves, for data that the movie names
    /// only by its digest. Nothing is written there, also after an error.
    ///
    /// # Errors
    /// Refuses a damaged movie and one of another machine, and names the first
    /// difference. A family without movies refuses each one.
    fn replay(
        &self,
        _clock: BoxClock,
        _options: RuntimeOptions,
        _movie: Arc<BenchMovie>,
        _saves: Option<&Path>,
    ) -> io::Result<(Runtime, FrameReceiver)> {
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            MovieRefusal::CannotRecord,
        ))
    }

    /// Whether [`Self::replay`] takes a movie.
    fn replays(&self) -> bool {
        false
    }

    /// Supply the frontend's one clock choice at launch (ADR-0069 S7).
    /// Tools that do not supply one get a deterministic start.
    fn set_clock(&mut self, _choice: top_host_api::clock::ClockChoice) {}

    /// All fixed-size memories to check before replacing a running game.
    ///
    /// # Errors
    /// Reports an error computing a file name.
    fn expected_saves(&self) -> io::Result<Vec<(String, usize)>> {
        Ok(self.expected_save()?.into_iter().collect())
    }

    /// A fixed-size save file in the saves folder whose length should be
    /// checked before starting (ADR-0070 B4).
    ///
    /// # Errors
    /// Reports an error computing the file name.
    fn expected_save(&self) -> io::Result<Option<(String, usize)>> {
        Ok(None)
    }

    /// For logs and the status line.
    fn facts(&self) -> StartFacts;
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct StartFacts {
    /// The console the player chose, when the family has more than one.
    pub model: Option<&'static str>,
    /// What is plugged in beside the content, such as a speech module.
    pub modules: Vec<&'static str>,
    /// The firmware in use, with its file. Without a file a log names the
    /// image by its digest.
    pub firmware: Vec<ImageInUse>,
    /// Evidence for each resolved hardware option, keyed by its option name.
    /// These diagnostics do not enter content or state identity.
    pub hardware: Vec<(&'static str, HardwareSource)>,
}

/// Keep only the winning evidence after the host releases the tables.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum HardwareSource {
    Explicit,
    User {
        source: String,
        confidence: Confidence,
    },
    Reviewed {
        source: String,
        confidence: Confidence,
    },
    Pcb(&'static str),
    HomebrewHeader,
    BootCode,
}

impl From<Origin<'_>> for HardwareSource {
    fn from(origin: Origin<'_>) -> Self {
        match origin {
            Origin::User { source, confidence } => Self::User {
                source: source.into(),
                confidence,
            },
            Origin::Reviewed { source, confidence } => Self::Reviewed {
                source: source.into(),
                confidence,
            },
            Origin::Pcb(source) => Self::Pcb(source),
            Origin::HomebrewHeader => Self::HomebrewHeader,
            Origin::BootCode => Self::BootCode,
        }
    }
}

/// An image a console runs with, and the file it came from.
pub type ImageInUse = (Image, Option<PathBuf>);

/// Why a family does not start its content.
#[derive(Debug)]
pub enum StartError {
    Firmware(FirmwareError),
    /// The console has no place for the medium in this role.
    NoSlot {
        role: String,
    },
    /// A typed error of the family about its content.
    Content(Box<dyn Error + Send + Sync>),
    Start(io::Error),
}

impl fmt::Display for StartError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Firmware(error) => error.fmt(f),
            Self::NoSlot { role } => write!(f, "The console has no slot {role}"),
            Self::Content(error) => error.fmt(f),
            Self::Start(error) => error.fmt(f),
        }
    }
}

// The text has the cause, so `source` does not repeat it.
impl Error for StartError {}

/// One firmware image a console needs. It is named by its slot, its length and
/// its digest, and never by a file.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Image {
    pub slot: Slot,
    pub len: u64,
    pub sha1: &'static str,
}

impl fmt::Display for Image {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (slot, len, sha1) = (self.slot.key(), self.len, self.sha1);
        write!(f, "{slot} ({len} bytes, SHA-1 {sha1})")
    }
}

/// Why a family has not the firmware it needs.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FirmwareError {
    pub family: Family,
    pub fault: FirmwareFault,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum FirmwareFault {
    /// These images were not found.
    Missing(Vec<Image>),
    /// The file for a slot is another image, of this length and SHA-1.
    Wrong {
        image: Image,
        found: u64,
        sha1: String,
    },
    /// The file chosen for a slot is not its image, or cannot be read.
    Unusable { image: Image, detail: String },
    /// No set of the firmware catalogue is complete (ADR-0091 §5).
    Catalogue(Box<top_content::firmware::catalogue::Diagnostic>),
}

impl fmt::Display for FirmwareError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let family = self.family.label();
        match &self.fault {
            FirmwareFault::Missing(images) => {
                write!(f, "{family} needs firmware:")?;
                images.iter().enumerate().try_for_each(|(place, image)| {
                    write!(f, "{} {image}", if place == 0 { "" } else { "," })
                })
            }
            FirmwareFault::Wrong { image, found, sha1 } => write!(
                f,
                "Wrong {family} firmware: {image}: the image has {found} bytes, SHA-1 {sha1}"
            ),
            FirmwareFault::Unusable { image, detail } => {
                write!(f, "Unusable {family} firmware: {image}: {detail}")
            }
            // It names the machine itself.
            FirmwareFault::Catalogue(diagnostic) => diagnostic.fmt(f),
        }
    }
}

impl Error for FirmwareError {}

impl From<FirmwareError> for StartError {
    fn from(error: FirmwareError) -> Self {
        Self::Firmware(error)
    }
}

impl StartRequest<'_> {
    /// Read the two optional hardware tables once during preparation.
    ///
    /// # Errors
    /// Refuses unreadable or malformed files without exposing their paths.
    pub fn catalogue(&self) -> Result<Catalogue, StartError> {
        fn table(path: Option<&Path>, label: &'static str) -> Result<Table, StartError> {
            let Some(path) = path else {
                return Ok(Table::default());
            };
            let load = |error: io::Error| {
                StartError::Content(Box::new(io::Error::new(error.kind(), label)))
            };
            match std::fs::File::open(path) {
                Ok(file) => Table::load(file).map_err(load),
                Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Table::default()),
                Err(error) => Err(load(error)),
            }
        }
        Ok(Catalogue {
            reviewed: table(
                self.config.reviewed_content_facts.as_deref(),
                "Cannot load reviewed hardware facts",
            )?,
            user: table(
                self.config.user_content_facts.as_deref(),
                "Cannot load player hardware facts",
            )?,
        })
    }

    /// A setting: the game's own value before the value for all games.
    #[must_use]
    pub fn option(&self, name: &str) -> Option<&str> {
        self.config
            .game_options
            .get(self.key)
            .and_then(|game| game.get(name))
            .or_else(|| self.config.options.get(name))
            .map(String::as_str)
    }

    /// The file the player chose for a slot.
    #[must_use]
    pub fn chosen_firmware(&self, slot: Slot) -> Option<PathBuf> {
        let path = self.config.bios.get(slot.key())?.as_str()?;
        (!path.is_empty()).then(|| path.into())
    }

    /// Read the images a console needs, in their order: the file the player
    /// chose for a slot, or else the one in the firmware folder.
    ///
    /// # Errors
    /// Lists every image that is missing, or says why a chosen file is refused.
    pub fn read_firmware(
        &self,
        family: Family,
        images: &[Image],
    ) -> Result<Vec<(Vec<u8>, PathBuf)>, FirmwareError> {
        let refuse = |fault| FirmwareError { family, fault };
        let slots: Vec<_> = images.iter().map(|image| image.slot).collect();
        let folder = Folder::scan_for(self.firmware, &slots).unwrap_or_default();
        let mut missing = Vec::new();
        let mut found = Vec::new();
        for &image in images {
            let Some(path) = self
                .chosen_firmware(image.slot)
                .or_else(|| folder.detected(image.slot).map(|dump| dump.path.clone()))
            else {
                missing.push(image);
                continue;
            };
            let bytes = image.slot.read(&path).map_err(|error| {
                refuse(FirmwareFault::Unusable {
                    image,
                    detail: error.to_string(),
                })
            })?;
            found.push((bytes, path));
        }
        if missing.is_empty() {
            Ok(found)
        } else {
            Err(refuse(FirmwareFault::Missing(missing)))
        }
    }
}
