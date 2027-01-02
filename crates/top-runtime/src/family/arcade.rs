// SPDX-License-Identifier: MPL-2.0
//! Arcade launch and durable cabinet memory (ADR-0075).
use super::{DeviceDecl, FamilyRuntime, PortDecl};
use crate::{
    BoxClock, FrameReceiver, Runtime, RuntimeOptions,
    attachment::image_medium,
    config::Config,
    movie::{BenchMovie, Mismatch},
    save_media::{Attached, FileSize, SaveFolder, SaveStore},
    save_names::{Holder, SaveFiles, save_files},
    session::{RuntimeRewind, RuntimeSession, no_integrity_gate, runtime_rewind},
    start::{Content, FamilyStart, Medium, StartError, StartFacts, StartRequest},
};
use std::{
    io,
    num::NonZeroU64,
    path::{Path, PathBuf},
    sync::Arc,
};
use top_content::{
    MediumId, MediumScheme, Profile, Source,
    arcade::{self, CPS3_MARKER, Error, MARKER},
};
use top_core::{
    CdMedia,
    arcade::{
        BoardId, GameDef, KeptMemory, LoadedRegions, REGISTRY, assemble_regions,
        drivers::naomi::CART_SERIAL_BYTES,
        romset::naomi::{CART_SERIAL as CART_SERIAL_REGION, GD_DISK},
    },
};
use top_families::System;
use top_host_api::{
    CoreSession, DevicePath, ExecutionProfile, FrameRef, OptionDef, PortSet, SaveDecl, SaveId,
    StateError, Time,
    saves::{ClockPart, FirstImage, SaveForm, SaveOwner, SaveSize},
};
use top_session::{
    ArcadeSession, PauseHandle,
    arcade::{
        BANK_KEYS, CART_SERIAL, EEPROM, FREE_WHEEL, JOYSTICK, MAHJONG, MIE_EEPROM, POLICE_CAR,
        STICK, WHEEL, YOKE, board_options, cabinet_options, cabinet_save,
        devices::{self, ARCADE_CABINET, ARCADE_P1, ARCADE_P2, ARCADE_P3, ARCADE_P4, DRIVING},
        dip_options, option_schema,
    },
    save_set::{DetachReason, SaveSet},
};
use top_workbench::ReplayLaw;

#[path = "arcade/atomiswave.rs"]
mod atomiswave;
#[path = "arcade/cps3.rs"]
mod cps3;
#[cfg(test)]
#[path = "arcade/fixtures.rs"]
pub(crate) mod fixtures;
#[path = "arcade/mvs.rs"]
mod mvs;
#[path = "arcade/replay.rs"]
mod replay;

pub static RUNTIME: &dyn FamilyRuntime = &Cabinets;
struct Cabinets;
/// Media of a movie.
pub(crate) use cps3::ROLE as CPS3_FLASH;
pub(crate) use replay::SET;
/// The place of the game that a media board read from its GD-ROM.
const GD_GAME: &str = "disk.0";
/// The place of the disc in the drive of a CPS-3.
pub(crate) const DISC: &str = "disc";
const SAVES: &[SaveDecl] = &[
    SaveDecl {
        key: "battery",
        label: "Cabinet memory",
        owner: SaveOwner::Content { role: "cartridge" },
        size: SaveSize::Fixed(256),
        form: SaveForm::Raw,
        clock: ClockPart::None,
        extension: "sav",
        first: FirstImage::Fill(0),
    },
    SaveDecl {
        key: "eeprom",
        label: "Cabinet EEPROM",
        owner: SaveOwner::Content { role: "cartridge" },
        size: SaveSize::Fixed(128),
        form: SaveForm::Raw,
        clock: ClockPart::None,
        extension: "eep",
        // Rad Mobile and the Psikyo sets supply a factory image. Other
        // cabinets start erased. The chip of a cabinet sets the length.
        first: FirstImage::Generated,
    },
    cps3::EEPROM,
    cps3::FRAM,
    cps3::SIMMS,
    SaveDecl {
        key: "mie-eeprom",
        label: "MIE I/O EEPROM",
        owner: SaveOwner::Content { role: "cartridge" },
        size: SaveSize::Fixed(128),
        form: SaveForm::Raw,
        clock: ClockPart::None,
        extension: "eep",
        first: FirstImage::Fill(0xFF),
    },
    atomiswave::BOOT_FLASH_CHANGES,
    SaveDecl {
        key: "cart-serial",
        label: "Cartridge serial memory",
        owner: SaveOwner::Content { role: "cartridge" },
        size: SaveSize::Fixed(133),
        form: SaveForm::Raw,
        clock: ClockPart::None,
        extension: "eep",
        // The set supplies the first image.
        first: FirstImage::Generated,
    },
];
const PORTS: &[PortDecl] = &[
    PortDecl {
        path: DevicePath::port(0),
        label: "Player 1",
        devices: &[DeviceDecl {
            id: JOYSTICK,
            label: "JAMMA",
            controls: Some(&ARCADE_P1),
            keys: None,
        }],
    },
    PortDecl {
        path: DevicePath::port(1),
        label: "Player 2",
        devices: &[DeviceDecl {
            id: JOYSTICK,
            label: "JAMMA",
            controls: Some(&ARCADE_P2),
            keys: None,
        }],
    },
    PortDecl {
        path: DevicePath::CONSOLE,
        label: "Cabinet",
        devices: &[DeviceDecl {
            id: 0,
            label: "Cabinet",
            controls: Some(&ARCADE_CABINET),
            keys: None,
        }],
    },
];

// MVS keeps the two original JAMMA ports. Native boards choose the
// connected seats and the device attached at the first port at power-on.
const NATIVE_PORTS: &[PortDecl] = &[
    PortDecl {
        devices: &[
            PORTS[0].devices[0],
            DeviceDecl {
                id: FREE_WHEEL,
                label: "Steering wheel",
                controls: Some(&devices::WHEELS[0]),
                keys: None,
            },
            DeviceDecl {
                id: WHEEL,
                label: "Driving panel",
                controls: Some(&DRIVING),
                keys: None,
            },
            DeviceDecl {
                id: YOKE,
                label: "Yoke",
                controls: Some(&devices::YOKE),
                keys: None,
            },
            DeviceDecl {
                id: STICK,
                label: "720 stick",
                controls: Some(&devices::STICK),
                keys: None,
            },
            DeviceDecl {
                id: POLICE_CAR,
                label: "APB panel",
                controls: Some(&devices::POLICE_CAR),
                keys: None,
            },
            DeviceDecl {
                id: MAHJONG,
                label: "Mahjong panel",
                controls: None,
                keys: Some(&devices::MAHJONG_PANEL),
            },
        ],
        ..PORTS[0]
    },
    PortDecl {
        devices: &[
            PORTS[1].devices[0],
            DeviceDecl {
                id: FREE_WHEEL,
                label: "Steering wheel",
                controls: Some(&devices::WHEELS[1]),
                keys: None,
            },
        ],
        ..PORTS[1]
    },
    PortDecl {
        path: DevicePath::port(2),
        label: "Player 3",
        devices: &[
            DeviceDecl {
                id: JOYSTICK,
                label: "JAMMA",
                controls: Some(&ARCADE_P3),
                keys: None,
            },
            DeviceDecl {
                id: FREE_WHEEL,
                label: "Steering wheel",
                controls: Some(&devices::WHEELS[2]),
                keys: None,
            },
        ],
    },
    PortDecl {
        path: DevicePath::port(3),
        label: "Player 4",
        devices: &[DeviceDecl {
            id: JOYSTICK,
            label: "JAMMA",
            controls: Some(&ARCADE_P4),
            keys: None,
        }],
    },
    PORTS[2],
];

fn refused(error: Error) -> StartError {
    StartError::Content(Box::new(error))
}
fn check_program(game: &GameDef) -> Result<(), Error> {
    if top_core::arcade::drivers::midway::inventory_only(game) {
        return Err(Error::Rom(top_core::arcade::RomError::Missing(
            "U64 PIC (undumped)",
        )));
    }
    if top_core::arcade::drivers::atomiswave::needs_network_board(game) {
        return Err(Error::NetworkBoard(game.set.set_name));
    }
    Ok(())
}
fn content(media: impl IntoIterator<Item = (String, Arc<[u8]>)>) -> Content {
    content_for("arcade", media)
}
fn content_for(key: &str, media: impl IntoIterator<Item = (String, Arc<[u8]>)>) -> Content {
    Content::new(
        Profile::from_key(key).expect("registered family"),
        media
            .into_iter()
            .map(|(role, bytes)| (image_medium(&role, &bytes), Medium::Bytes(bytes))),
    )
}
fn resolve(
    path: &Path,
    firmware: &Path,
    selection: Option<&str>,
    native: bool,
    cache: Option<&Path>,
) -> Result<Content, Error> {
    if !native && let Some(set) = arcade::mvs::load(path, firmware, selection)? {
        return Ok(mvs::content(set));
    }
    let resolved = arcade::resolve(&REGISTRY, path, firmware, selection)?;
    // Audit all sockets, but keep protected media out of the launch content.
    check_program(resolved.game)?;
    let game = arcade::gd::contents(&REGISTRY, &resolved)?;
    let disc = arcade::cd::open(&REGISTRY, &resolved, cache)?;
    let mut content = set_content("arcade", resolved);
    if let Some(bytes) = game {
        content.id.media.push(image_medium(GD_GAME, &bytes));
        content.media.push(Medium::Bytes(bytes));
    }
    if let Some(disc) = disc {
        content.id.media.push(disc_medium(&disc));
        content.media.push(Medium::Disc(Box::new(disc)));
    }
    Ok(content)
}
/// The identity of the whole timeline, with the subcode of each sector.
fn disc_medium(disc: &CdMedia) -> MediumId {
    MediumId {
        role: DISC.into(),
        scheme: MediumScheme::Fingerprint,
        digest: disc.fingerprint().unwrap_or(disc.media_digest()),
        size: u64::from(disc.lead_out()) * (2352 + 96),
    }
}
pub(super) fn set_content(key: &str, resolved: arcade::Resolved) -> Content {
    let descriptor = descriptor(resolved.game);
    let first = ("cartridge".to_owned(), Arc::from(descriptor));
    let members = resolved
        .members
        .into_iter()
        .map(|(i, bytes)| (format!("rom.{i}"), bytes));
    content_for(key, std::iter::once(first).chain(members))
}
pub(super) fn regions(
    registry: &top_core::arcade::DriverRegistry,
    game: &GameDef,
    content: &Content,
) -> Result<LoadedRegions, StartError> {
    // Resolution has already selected a role per socket. Use the role
    // here to avoid rehashing every large graphics ROM for every lookup.
    struct Members<'a>(Vec<(top_core::arcade::Signature, &'a [u8])>);
    impl top_core::arcade::MemberSource for Members<'_> {
        fn find(&self, _: &str, signature: top_core::arcade::Signature) -> Option<&[u8]> {
            self.0
                .iter()
                .find(|(key, _)| *key == signature)
                .map(|(_, data)| *data)
        }
    }
    let layout = registry.resolve(game.set).map_err(|e| refused(e.into()))?;
    let members = Members(
        layout
            .loads()
            .iter()
            .enumerate()
            .filter_map(|(i, l)| {
                let bytes = content.medium(&format!("rom.{i}"))?.bytes()?;
                Some((l.signature?, bytes.as_ref()))
            })
            .collect(),
    );
    let mut regions = assemble_regions(&layout, &members).map_err(|e| refused(e.into()))?;
    if let Some(Medium::Bytes(bytes)) = content.medium(GD_GAME) {
        regions = regions
            .with_disk_contents(GD_DISK, bytes.to_vec())
            .map_err(|e| refused(e.into()))?;
    }
    Ok(regions)
}
fn info(game: &GameDef) -> super::SetInfo {
    super::SetInfo {
        set_name: game.set.set_name,
        board: game.driver.board_id.key(),
        parent_set: game.set.parent.or(game.set.archive_parent),
        title: game.title,
        descriptor: descriptor(game),
    }
}

/// A merged row names a registered child of this container, never a file path.
pub(super) fn selected(source: &Source) -> Option<super::SetInfo> {
    let game = REGISTRY.game(source.merged_set_name()?)?;
    let parent = game.set.archive_parent.or(game.set.parent)?;
    let stem = if source.path.is_dir() {
        source.path.file_name()?
    } else if matches!(
        top_content::ArchiveFormat::from_extension(&source.path),
        Some(top_content::ArchiveFormat::Zip | top_content::ArchiveFormat::SevenZip)
    ) {
        source.path.file_stem()?
    } else {
        return None;
    };
    let stem = stem.to_str()?;
    stem.eq_ignore_ascii_case(parent).then(|| info(game))
}

/// Enumerate supported children with verified game sockets. Launch also
/// checks any external firmware using the configured search path.
///
/// # Errors
/// Returns any error inspecting the container.
pub fn merged_sets(path: &Path) -> io::Result<Vec<(Source, super::SetInfo)>> {
    Ok(arcade::merged_games(&REGISTRY, path)?
        .into_iter()
        .filter(|game| check_program(game).is_ok())
        .map(|game| (Source::merged_set(path, game.set.set_name), info(game)))
        .collect())
}

/// The folders whose changes can add or remove a set with a disc in the
/// result of `merged_sets`, or give this archive another set than `set`.
#[must_use]
pub fn disk_folders(path: &Path, set: &str) -> Vec<PathBuf> {
    arcade::disk_folders(&REGISTRY, path, set)
}

/// Resolve an explicit library selection without mutating global options.
///
/// # Errors
/// Refuses a stale selection or missing or mismatched sockets.
pub fn merged_content(
    source: &Source,
    firmware: &Path,
    cache: Option<&Path>,
) -> Result<Content, StartError> {
    let name = source.merged_set_name();
    if selected(source).is_none() {
        return Err(refused(Error::UnknownSet(name.unwrap_or_default().into())));
    }
    resolve(&source.path, firmware, name, true, cache).map_err(refused)
}

fn descriptor(game: &GameDef) -> &'static [u8] {
    match game.set.set_name {
        "test_board" => MARKER,
        "cps3_test" => CPS3_MARKER,
        name => name.as_bytes(),
    }
}
fn mvs_options() -> impl Iterator<Item = OptionDef> {
    crate::neogeo_option_schema()
        .1
        .into_iter()
        .filter(|row| row.key.starts_with("neogeo_dip_"))
}

/// Native sets use the primary descriptor's image key. MVS has no cartridge
/// descriptor and uses the key of the whole set instead.
#[must_use]
pub fn game_options(key: &str) -> Vec<OptionDef> {
    if key.starts_with("arcade-set-") || crate::content_key::is_neogeo_set(key) {
        return mvs_options().collect();
    }
    REGISTRY
        .games
        .iter()
        .find(|game| crate::content_key::image(descriptor(game)) == key)
        .map_or_else(Vec::new, cabinet_options)
}

fn game(bytes: &[u8]) -> Result<&'static GameDef, StartError> {
    let name = if bytes == MARKER {
        "test_board"
    } else if bytes == CPS3_MARKER {
        "cps3_test"
    } else {
        std::str::from_utf8(bytes)
            .ok()
            .filter(|s| !matches!(*s, "test_board" | "cps3_test"))
            .ok_or_else(|| refused(Error::InvalidMarker))?
    };
    let game = REGISTRY
        .game(name)
        .ok_or_else(|| refused(Error::InvalidMarker))?;
    check_program(game).map_err(refused)?;
    Ok(game)
}
fn dips(start: &StartRequest<'_>, game: &GameDef) -> Result<Vec<u8>, StartError> {
    game.driver
        .dips
        .iter()
        .enumerate()
        .map(|(index, bank)| {
            let choices = bank
                .switches
                .iter()
                .filter_map(|s| {
                    let key = if matches!(
                        game.driver.board_id,
                        BoardId::Cps1
                            | BoardId::System32
                            | BoardId::Model1
                            | BoardId::MidwayYUnit
                            | BoardId::MidwayTUnit
                            | BoardId::MidwayWolfUnit
                    ) {
                        format!("arcade_{}_{}", BANK_KEYS[index], s.key)
                    } else {
                        format!("arcade_{}", s.key)
                    };
                    start.option(&key).map(|value| (s.key, value))
                })
                .collect::<Vec<_>>();
            bank.pack(&choices)
                .ok_or_else(|| StartError::Start(io::Error::other("Invalid DIP setting")))
        })
        .collect()
}
impl FamilyRuntime for Cabinets {
    fn ports(&self) -> &'static [PortDecl] {
        NATIVE_PORTS
    }
    fn saves(&self) -> &'static [SaveDecl] {
        SAVES
    }
    fn console(&self, _: &Config, key: &str) -> &'static str {
        REGISTRY
            .games
            .iter()
            .filter(|game| game.driver.board_id == BoardId::Cps3)
            .find(|game| crate::content_key::image(descriptor(game)) == key)
            .map_or("", cps3::cabinet)
    }
    fn profile_limit(&self, game: Option<&str>) -> Option<ExecutionProfile> {
        let balanced = game.is_some_and(|key| {
            REGISTRY
                .games
                .iter()
                .filter(|game| game.driver.board_id.offers_balanced())
                .any(|game| crate::content_key::image(descriptor(game)) == key)
        });
        Some(if balanced {
            ExecutionProfile::Play
        } else {
            ExecutionProfile::Exact
        })
    }
    fn options(&self) -> Vec<OptionDef> {
        let mut rows = option_schema();
        rows.extend(dip_options());
        rows.extend(board_options(BoardId::Frogger));
        rows.extend(board_options(BoardId::IremM52));
        rows.extend(board_options(BoardId::AtariSystem2));
        rows.extend(board_options(BoardId::Atomiswave));
        rows.extend(board_options(BoardId::Naomi));
        rows.extend(board_options(BoardId::PsikyoSh2));
        rows.extend(board_options(BoardId::Zn1Capcom));
        rows.extend(mvs_options());
        rows
    }
    fn starts(&self) -> bool {
        true
    }
    fn scan_set(&self, path: &Path) -> Option<super::SetInfo> {
        arcade::scan(&REGISTRY, path).map(info)
    }
    fn whole_set(
        &self,
        path: &Path,
        firmware: &Path,
        config: &Config,
        explicit: bool,
        cache: Option<&Path>,
    ) -> Option<Result<Content, StartError>> {
        let native = self.scan_set(path).is_some();
        if !native && !explicit {
            return None;
        }
        let selection = config
            .options
            .get("arcade_set")
            .map(String::as_str)
            .filter(|s| !s.is_empty());
        Some(resolve(path, firmware, selection, native, cache).map_err(refused))
    }
    fn check_medium(&self, role: &str, medium: &Medium) -> Result<(), StartError> {
        if role != "cartridge" {
            return Err(StartError::NoSlot { role: role.into() });
        }
        game(medium.bytes_for(role)?).map(drop)
    }
    fn prepare(&self, start: &StartRequest<'_>) -> Result<Box<dyn FamilyStart>, StartError> {
        if let Some(Medium::Bytes(image)) = start.content.medium("mvs") {
            return mvs::prepare(start, image);
        }
        let set = Start::of(start.content)?;
        Ok(Box::new(Start {
            dips: dips(start, set.game)?,
            profile: start.config.launch_profile(System::Arcade, start.key),
            ..set
        }))
    }
}

/// The set that a movie names, from the player's files. [`Start::rebuild`]
/// then gives it the switches of the movie.
///
/// # Errors
/// Refuses a name that is no set of ours, without quoting it, and files that
/// are not this set.
pub(crate) fn movie_start(path: &Path, firmware: &Path, name: &str) -> Result<Start, StartError> {
    let Some(game) = REGISTRY.game(name) else {
        return Err(StartError::Content(Box::new(Mismatch::Consoles)));
    };
    let content = resolve(path, firmware, Some(name), true, None).map_err(|error| match error {
        // The set is known, so the file is one of another set.
        Error::UnknownSet(_) => StartError::Content(
            format!(
                "the file is not of the Arcade set {} of the movie",
                game.set.set_name
            )
            .into(),
        ),
        error => refused(error),
    })?;
    Start::of(&content)
}

pub(crate) struct Console {
    session: ArcadeSession,
    files: Option<SaveStore>,
    /// What a movie says about this start, or the part that no movie holds.
    row: Result<top_workbench::Console, &'static str>,
}
#[derive(Clone)]
pub(crate) struct Start {
    game: &'static GameDef,
    regions: Arc<LoadedRegions>,
    dips: Vec<u8>,
    digest: [u8; 32],
    profile: ExecutionProfile,
    disc: Option<Box<CdMedia>>,
}
impl Start {
    /// The set of a native board, with every switch off and in Accurate.
    fn of(content: &Content) -> Result<Self, StartError> {
        let Some(Medium::Bytes(first)) = content.medium("cartridge") else {
            return Err(refused(Error::InvalidMarker));
        };
        let game = game(first)?;
        let disc = match content.medium(DISC) {
            Some(Medium::Disc(disc)) => Some(disc.clone()),
            _ => None,
        };
        Ok(Self {
            game,
            regions: Arc::new(regions(&REGISTRY, game, content)?),
            dips: vec![0; game.driver.dips.len()],
            digest: image_medium("cartridge", first).digest,
            profile: ExecutionProfile::Exact,
            disc,
        })
    }

    /// The digest of the chips, as a movie has it.
    pub(crate) fn chips_digest(&self) -> [u8; 32] {
        self.regions.digest
    }

    /// The session of [`FamilyStart::replay`], without its thread.
    pub(crate) fn rebuild(&self, movie: &BenchMovie, saves: Option<&Path>) -> io::Result<Console> {
        replay::rebuild(self, movie, saves)
    }

    fn files(&self, id: SaveId) -> io::Result<SaveFiles> {
        save_files(
            "arcade",
            SAVES,
            usize::from(id.decl),
            Holder::Content(self.digest),
        )
        .map_err(|e| io::Error::other(format!("Cabinet save name: {e:?}")))
    }
    pub(crate) fn boot(&self, saves: Option<SaveFolder>) -> io::Result<Console> {
        let (session, files, kept) = match self.game.driver.board_id {
            BoardId::Cps3 => cps3::boot(self, saves),
            BoardId::Atomiswave => atomiswave::boot(self, saves),
            _ => self.boot_cabinet(saves),
        }?;
        self.console(session, files, &kept)
    }

    /// The console of a session that started with the images in `kept`.
    fn console(
        &self,
        mut session: ArcadeSession,
        files: Option<SaveStore>,
        kept: &Kept,
    ) -> io::Result<Console> {
        for &(id, why) in &kept.detached {
            session.saves().detach(id, why);
        }
        if self.profile != ExecutionProfile::Exact {
            session
                .switch_proved(self.profile)
                .map_err(|e| io::Error::other(format!("Arcade profile: {e:?}")))?;
        }
        let row = replay::row(self, kept, &session);
        Ok(Console {
            session,
            files,
            row,
        })
    }

    /// Power the board on with the images in `kept`, and no file.
    fn mount(&self, kept: &Kept) -> io::Result<ArcadeSession> {
        match self.game.driver.board_id {
            BoardId::Cps3 => cps3::mount(self, kept),
            BoardId::Atomiswave => atomiswave::mount(self, kept).map_err(|e| boot_error(&e)),
            _ => self.mount_cabinet(kept),
        }
    }

    fn mount_cabinet(&self, kept: &Kept) -> io::Result<ArcadeSession> {
        let save = cabinet_save(self.game);
        let images = KeptMemory {
            battery: save.and_then(|id| kept.get(id)),
            // The one memory of many boards is an EEPROM.
            eeprom: kept.get(EEPROM).filter(|_| save != Some(EEPROM)),
            eeprom_mie: kept.get(MIE_EEPROM),
            cart_serial: kept.get(CART_SERIAL),
        };
        ArcadeSession::boot_with_saves(
            self.game,
            &self.regions,
            &self.dips,
            images,
            NonZeroU64::MIN,
        )
        .map_err(|e| boot_error(&e))
    }

    fn boot_cabinet(&self, saves: Option<SaveFolder>) -> io::Result<Booted> {
        let save = cabinet_save(self.game);
        let mut files = saves
            .filter(|_| save.is_some())
            .map(SaveStore::open)
            .transpose()?;
        let mut kept = Kept::default();
        if let (Some(store), Some(id)) = (&mut files, save) {
            let parts = self.game.driver.nvram;
            let mut attach = |id, len: usize| {
                let found = store.attach(id, &self.files(id)?, FileSize::Exactly(len as u64))?;
                kept.add(id, found);
                io::Result::Ok(())
            };
            attach(id, parts[0].length)?;
            if self.game.driver.board_id == BoardId::Naomi {
                attach(EEPROM, parts[1].length)?;
                attach(MIE_EEPROM, parts[2].length)?;
            }
            if self.regions.get(CART_SERIAL_REGION).is_some() {
                attach(CART_SERIAL, CART_SERIAL_BYTES)?;
            }
        }
        let session = self.mount_cabinet(&kept)?;
        Ok((session, files, kept))
    }
}

/// The save images that a start takes, as its files supplied them.
#[derive(Default)]
struct Kept {
    images: Vec<(SaveId, Vec<u8>)>,
    detached: Vec<(SaveId, DetachReason)>,
}

impl Kept {
    fn add(&mut self, id: SaveId, found: Attached) {
        self.images.extend(found.memory.map(|image| (id, image)));
        self.detached.extend(found.detached.map(|why| (id, why)));
    }

    fn get(&self, id: SaveId) -> Option<&[u8]> {
        self.images
            .iter()
            .find(|(own, _)| *own == id)
            .map(|(_, image)| image.as_slice())
    }

    /// The player starts without this image, and its file stays as it is.
    fn leave(&mut self, id: SaveId) {
        self.images.retain(|(own, _)| *own != id);
        self.detached.push((id, DetachReason::Unfit));
    }
}

type Booted = (ArcadeSession, Option<SaveStore>, Kept);

/// A board that refuses its set names the reason in words. The player reads
/// it as it is.
fn boot_error(error: &top_core::StateError) -> io::Error {
    io::Error::other(match error {
        top_core::StateError::IncompatibleOption(reason) => format!("Arcade boot: {reason}"),
        error => format!("Arcade boot: {error:?}"),
    })
}
impl FamilyStart for Start {
    fn session(&self) -> io::Result<Box<dyn CoreSession>> {
        Ok(Box::new(self.boot(None)?.session))
    }
    fn spawn(
        &self,
        clock: BoxClock,
        saves: Option<SaveFolder>,
        options: RuntimeOptions,
    ) -> io::Result<(Runtime, FrameReceiver)> {
        let start = self.clone();
        Runtime::spawn_with(clock, None, options, move |_| start.boot(saves))
    }
    fn replay(
        &self,
        clock: BoxClock,
        options: RuntimeOptions,
        movie: Arc<BenchMovie>,
        saves: Option<&Path>,
    ) -> io::Result<(Runtime, FrameReceiver)> {
        let start = self.clone();
        let saves = saves.map(Path::to_path_buf);
        Runtime::spawn_with(clock, None, options, move |_| {
            start.rebuild(&movie, saves.as_deref())
        })
    }
    fn replays(&self) -> bool {
        true
    }
    fn expected_save(&self) -> io::Result<Option<(String, usize)>> {
        if self.game.driver.board_id == BoardId::Cps3 {
            return Ok(cps3::eeprom_files(self.game)?
                .memory
                .map(|name| (name, 128)));
        }
        let Some(id) = cabinet_save(self.game) else {
            return Ok(None);
        };
        Ok(self
            .files(id)?
            .memory
            .map(|name| (name, self.game.driver.nvram[0].length)))
    }
    fn facts(&self) -> StartFacts {
        StartFacts {
            model: Some(self.game.title),
            ..StartFacts::default()
        }
    }
}
runtime_rewind!(
    ArcadeSession,
    no_integrity_gate,
    default = ArcadeSession::rewind_by_default
);

impl RuntimeSession for Console {
    fn core(&mut self) -> &mut dyn CoreSession {
        &mut self.session
    }

    fn cut(&self) -> Time {
        self.session.cut()
    }

    fn ticks_per_second(&self) -> NonZeroU64 {
        self.session.ticks_per_second()
    }

    fn slot_ready(&self) -> bool {
        self.session.slot_ready()
    }

    fn pause_handle(&mut self) -> Option<PauseHandle> {
        Some(self.session.pause_handle())
    }

    fn active_lines(&self) -> Option<u32> {
        Some(self.session.av_info().height)
    }

    fn port_one_device(&self) -> Option<u32> {
        PortSet::device(&self.session, 0)
    }

    fn restored_picture(&self) -> Option<FrameRef<'_>> {
        Some(self.session.retained_picture())
    }

    fn rewind_session(&mut self) -> Option<&mut dyn RuntimeRewind> {
        Some(&mut self.session)
    }

    fn saves(&mut self) -> Option<&mut SaveSet> {
        Some(self.session.saves())
    }

    fn take_save_store(&mut self) -> Option<SaveStore> {
        self.files.take()
    }

    fn commit_durable(&mut self) -> io::Result<()> {
        self.session.settle_saves();
        Ok(())
    }

    fn finish_console(&mut self) -> io::Result<()> {
        self.commit_durable()
    }

    fn state_hash(&mut self) -> Result<u64, StateError> {
        self.session.state_hash()
    }

    fn replay_law(&mut self) -> Option<ReplayLaw> {
        let system = self.session.system();
        Some(ReplayLaw {
            core: top_content::Family::Arcade.key().into(),
            // Balanced adds Proved paths alone. The manifest names it apart.
            profile: "exact".into(),
            epoch: system.behaviour_epoch(),
            schema: system.state().schema_digest(),
            field_cut: top_content::Family::Arcade.frame_cut(),
        })
    }

    fn manifest_consoles(&mut self) -> Option<Vec<top_workbench::Console>> {
        Some(vec![self.row.clone().ok()?])
    }

    fn unrecordable_part(&self) -> Option<&'static str> {
        self.row.as_ref().err().copied()
    }

    fn game_data_in_state(&mut self) -> Option<&'static str> {
        replay::game_data(&mut self.session)
    }
}

#[cfg(test)]
mod tests {
    use super::fixtures::{
        atomiswave as atomiswave_start, naomi, synthetic_system32, test_board as board,
    };
    use super::*;
    use crate::{
        family::{check_ports, check_saves},
        save_media::SaveMedia,
        tests::Scratch,
        tool,
    };
    use sha2::{Digest as _, Sha256};
    use top_core::arcade::test_board::NVRAM_LEN;
    use top_host_api::{AddressSpace, DeviceInput, HostEvent, HostEventKind, PixelFormat};

    /// A stored choice cannot start a board in a profile that it does not have.
    #[test]
    fn only_boards_with_proved_paths_offer_balanced() {
        use ExecutionProfile::{Exact, Play};
        let mut config = Config::default();
        assert!(config.set_launch_profile(System::Arcade, None, Play, Some(Play)));
        assert_eq!(config.profile_ceiling(System::Arcade, None), Exact);
        for game in REGISTRY.games {
            let key = crate::content_key::image(descriptor(game));
            let limit = if game.driver.board_id.offers_balanced() {
                Play
            } else {
                Exact
            };
            let name = game.set.set_name;
            assert_eq!(config.profile_ceiling(System::Arcade, Some(&key)), limit);
            assert_eq!(config.launch_profile(System::Arcade, &key), limit, "{name}");
            let default = Config::default().launch_profile(System::Arcade, &key);
            assert_eq!(default, Exact, "{name}");
        }
        let unknown = crate::content_key::image(b"unknown");
        assert_eq!(config.launch_profile(System::Arcade, &unknown), Exact);
    }

    #[test]
    fn midway_options_and_undumped_pic_gate() {
        for (name, default) in [
            ("mkla4", 0xdfffu16),
            ("mk", 0xfe7d),
            ("mk2", 0xfc7d),
            ("umk3", 0xfd7d),
        ] {
            let g = game(name.as_bytes()).unwrap();
            let rows = game_options(&crate::content_key::image(descriptor(g)));
            assert_eq!(rows.len(), 16);
            for (i, row) in rows.iter().enumerate() {
                assert_eq!(
                    row.default,
                    if default & (1 << i) == 0 { "on" } else { "off" }
                );
            }
            assert_eq!(cabinet_save(g), Some(top_session::arcade::NVRAM));
        }
        let Err(StartError::Content(reason)) = game(b"mk3") else {
            panic!("missing U64 must prevent launch")
        };
        assert!(matches!(
            reason.downcast_ref::<Error>(),
            Some(Error::Rom(arcade::RomError::Missing("U64 PIC (undumped)")))
        ));
    }

    #[test]
    fn system32_native_rows_and_per_cabinet_eeprom_files() {
        let root = Scratch::new();
        let mut names = Vec::new();
        for key in ["radm", "spidman", "spidmanu", "holo"] {
            let folder = root.0.join(key);
            std::fs::create_dir(&folder).unwrap();
            let row = RUNTIME.scan_set(&folder).unwrap();
            assert_eq!(row.descriptor, key.as_bytes());
            assert_eq!(
                game_options(&crate::content_key::image(row.descriptor)).len(),
                4
            );
            assert!(
                RUNTIME
                    .whole_set(&folder, &root.0, &Config::default(), false, None)
                    .unwrap()
                    .is_err()
            );
            let start = synthetic_system32(key);
            let id = cabinet_save(start.game).unwrap();
            let (name, len) = start.expected_save().unwrap().unwrap();
            assert_eq!(len, 128);
            assert!(name.ends_with("-eeprom.eep"));
            assert!(!names.contains(&name));
            names.push(name.clone());
            let mut first = start.boot(None).unwrap();
            check_ports(NATIVE_PORTS, &first.session).unwrap();
            let erased = if key == "radm" { 0x37 } else { 0xff };
            assert_eq!(first.session.saves().image(id).unwrap(), &[erased; 128]);
            assert_eq!(
                first.session.options().value("arcade_dip_a_sw2"),
                Some("on")
            );
            std::fs::write(root.0.join(name), [0x6d; 128]).unwrap();
            let mut loaded = start.boot(Some(root.0.clone().into())).unwrap();
            assert_eq!(loaded.session.saves().image(id).unwrap(), &[0x6d; 128]);
        }
    }

    #[test]
    fn cps2_inventory_name_alone_does_not_claim_a_folder_or_automatic_launch() {
        let root = Scratch::new();
        let path = root.0.join("1944");
        std::fs::create_dir(&path).unwrap();
        std::fs::write(path.join("unrelated.md"), b"other content").unwrap();
        assert!(RUNTIME.scan_set(&path).is_none());
        let config = Config::default();
        assert!(
            RUNTIME
                .whole_set(&path, &root.0, &config, false, None)
                .is_none()
        );
        let Some(Err(StartError::Content(error))) =
            RUNTIME.whole_set(&path, &root.0, &config, true, None)
        else {
            panic!("explicit cabinet audit should diagnose missing media");
        };
        assert!(matches!(
            error.downcast_ref::<Error>(),
            Some(Error::Rom(arcade::RomError::Missing("dl-1425.bin")))
        ));
    }

    #[test]
    fn cps2_descriptors_name_every_registered_cabinet_and_its_save() {
        for entry in REGISTRY
            .games
            .iter()
            .filter(|g| g.driver.board_id == BoardId::Cps2)
        {
            let name = entry.set.set_name;
            assert_eq!(game(descriptor(entry)).unwrap().set.set_name, name);
            assert!(cabinet_save(entry).is_some());
        }
        assert!(game(b"ssf2tbd").is_err());
        assert!(game(b"gigaman2").is_err());
        assert!(game(b"qsound").is_err());
    }

    #[test]
    fn atomiswave_cartridges_are_listed_and_only_the_network_set_is_refused() {
        let root = Scratch::new();
        let folder = root.0.join("dolphin");
        std::fs::create_dir(&folder).unwrap();
        assert_eq!(RUNTIME.scan_set(&folder).unwrap().descriptor, b"dolphin");
        // A missing file is named.
        let Some(Err(StartError::Content(error))) =
            RUNTIME.whole_set(&folder, &root.0, &Config::default(), false, None)
        else {
            panic!("a set without files must not resolve");
        };
        assert!(matches!(
            error.downcast_ref::<Error>(),
            Some(Error::Rom(arcade::RomError::Missing("bios0.ic23")))
        ));

        assert_eq!(game(b"dolphin").unwrap().set.set_name, "dolphin");
        let Err(StartError::Content(error)) = game(b"xtrmhnt2") else {
            panic!("a cartridge with a network board must not start");
        };
        assert!(matches!(
            error.downcast_ref::<Error>(),
            Some(Error::NetworkBoard("xtrmhnt2"))
        ));
        assert_eq!(
            error.to_string(),
            "The network board of the xtrmhnt2 cartridge is not emulated"
        );
    }

    #[test]
    fn a_naomi_cartridge_is_listed_and_names_a_missing_firmware_file() {
        let root = Scratch::new();
        let folder = root.0.join("virnba");
        std::fs::create_dir(&folder).unwrap();
        assert_eq!(RUNTIME.scan_set(&folder).unwrap().descriptor, b"virnba");
        assert_eq!(game(b"virnba").unwrap().set.set_name, "virnba");
        let Some(Err(StartError::Content(error))) =
            RUNTIME.whole_set(&folder, &root.0, &Config::default(), false, None)
        else {
            panic!("a set without files must not resolve");
        };
        assert!(matches!(
            error.downcast_ref::<Error>(),
            Some(Error::Rom(arcade::RomError::Missing("315-6146.bin")))
        ));
    }

    #[test]
    fn the_game_of_a_gd_rom_goes_from_the_content_to_the_disk_of_the_set() {
        use top_core::arcade::{RomError, RomSetDef, romset::naomi::discs::IKARUGA_GAME};

        let disc_only = Box::leak(Box::new(RomSetDef {
            disks: IKARUGA_GAME.set.disks,
            ..RomSetDef::empty("synthetic")
        }));
        let set = GameDef {
            set: disc_only,
            ..IKARUGA_GAME
        };
        let game: Arc<[u8]> = vec![0x5A; 4].into();
        let content = content([(GD_GAME.to_owned(), game.clone())]);
        let loaded = regions(&REGISTRY, &set, &content).unwrap();
        assert_eq!(loaded.disk_contents(GD_DISK), Some(&*game));
        // A set without a GD-ROM refuses a game from one.
        let board = REGISTRY.game("test_board").unwrap();
        let Err(StartError::Content(error)) = regions(&REGISTRY, board, &content) else {
            panic!("the board has no disk");
        };
        assert!(matches!(
            error.downcast_ref::<Error>(),
            Some(Error::Rom(RomError::UnknownRegion(GD_DISK)))
        ));
    }

    #[test]
    fn naomi_set_starts_from_its_folder_with_firmware_and_monitor_choice() {
        use top_core::arcade::romset::naomi::{
            DIAGNOSTIC_BIOS_BYTES, DIAGNOSTIC_CART_BYTES, DIAGNOSTIC_MIE_BYTES,
        };

        let scratch = Scratch::new();
        let folder = scratch.0.join("naomi_diag");
        let firmware = scratch.0.join("firmware");
        let bios = firmware.join("naomi_bios_diag");
        std::fs::create_dir(&folder).unwrap();
        std::fs::create_dir_all(&bios).unwrap();
        std::fs::write(folder.join("naomi_diag.cart"), DIAGNOSTIC_CART_BYTES).unwrap();
        std::fs::write(bios.join("naomi_diag.ic27"), DIAGNOSTIC_BIOS_BYTES).unwrap();
        std::fs::write(bios.join("naomi_diag.mie"), DIAGNOSTIC_MIE_BYTES).unwrap();
        let row = RUNTIME.scan_set(&folder).unwrap();
        assert_eq!((row.set_name, row.board), ("naomi_diag", "naomi"));
        let monitor = |config: &Config| -> Result<Option<String>, String> {
            let content = RUNTIME
                .whole_set(&folder, &firmware, config, false, None)
                .unwrap()
                .unwrap();
            let start = RUNTIME
                .prepare(&StartRequest {
                    config,
                    content: &content,
                    firmware: &firmware,
                    key: "game",
                })
                .map_err(|error| error.to_string())?;
            let mut session = start.session().unwrap();
            let rows = session.options();
            assert_eq!(rows.schema().len(), 1);
            Ok(rows.value("arcade_sw1_1").map(str::to_owned))
        };
        let mut config = Config::default();
        assert_eq!(monitor(&config), Ok(Some("31khz".into())));
        config.options.insert("arcade_sw1_1".into(), "15khz".into());
        assert_eq!(monitor(&config), Ok(Some("15khz".into())));
        // A value that no switch has is refused, never read as the default.
        config.options.insert("arcade_sw1_1".into(), "24khz".into());
        assert_eq!(monitor(&config), Err("Invalid DIP setting".into()));
    }

    #[test]
    fn a_board_that_refuses_its_set_is_quoted_to_the_player() {
        assert_eq!(
            boot_error(&top_core::StateError::IncompatibleOption("Wrong program")).to_string(),
            "Arcade boot: Wrong program"
        );
        assert_eq!(
            boot_error(&top_core::StateError::InvalidScalar).to_string(),
            "Arcade boot: InvalidScalar"
        );
    }

    #[test]
    fn cps2_cabinet_attaches_only_a_128_byte_eeprom() {
        let scratch = Scratch::new();
        let game = REGISTRY.game("cps2_test").unwrap();
        let start = Start {
            game,
            regions: Arc::new(
                top_core::arcade::romset::cps2::diagnostic_regions(&REGISTRY).unwrap(),
            ),
            dips: Vec::new(),
            digest: image_medium("cartridge", descriptor(game)).digest,
            profile: ExecutionProfile::Exact,
            disc: None,
        };
        let (name, len) = start.expected_save().unwrap().unwrap();
        assert_eq!(len, 128);
        assert!(name.ends_with("-eeprom.eep"));
        let path = scratch.0.join(name);
        let open = || start.boot(Some(scratch.0.clone().into()));
        std::fs::write(&path, [0; 256]).unwrap();
        assert!(open().is_err());
        let retained = [0x53; 128];
        std::fs::write(&path, retained).unwrap();
        let mut console = open().unwrap();
        let id = cabinet_save(game).unwrap();
        assert_eq!(console.session.saves().image(id), Some(retained.as_slice()));
        let mut bytes = [0; 128];
        console
            .session
            .probe()
            .unwrap()
            .peek(AddressSpace(0), 0, &mut bytes)
            .unwrap();
        assert_eq!(bytes, retained);
    }

    #[test]
    fn arcade_declared_ports_and_save_round_trip() {
        let scratch = Scratch::new();
        let start = board();
        let open = || start.boot(Some(scratch.0.clone().into())).unwrap();
        let mut console = open();
        check_ports(NATIVE_PORTS, &console.session).unwrap();
        check_saves("arcade", SAVES).unwrap();
        let serial = &SAVES[usize::from(CART_SERIAL.decl)];
        assert_eq!(serial.key, "cart-serial");
        let length = u32::try_from(CART_SERIAL_BYTES).unwrap();
        assert_eq!(serial.size, SaveSize::Fixed(length));
        console
            .session
            .push_event(HostEvent {
                at: None,
                kind: HostEventKind::Device {
                    path: DevicePath::CONSOLE,
                    input: DeviceInput {
                        actions: 1,
                        ..DeviceInput::default()
                    },
                },
            })
            .unwrap();
        let picture = tool::run_frame(&mut console.session, &tool::Frame::default()).unwrap();
        assert_eq!(
            (picture.width, picture.height, picture.peak),
            (320, 224, 4096)
        );
        assert!(picture.visible);
        let mut media = SaveMedia::take(&mut console).unwrap().unwrap();
        media
            .commit(std::time::Duration::ZERO, &mut console)
            .unwrap();
        media.close(&mut console).unwrap();
        drop(console);
        let mut bytes = [0; 256];
        open()
            .session
            .probe()
            .unwrap()
            .peek(AddressSpace(0), 0, &mut bytes)
            .unwrap();
        assert_eq!(bytes[0], 1);
    }
    #[test]
    fn arcade_whole_folder_and_marker_have_same_content_and_dips() {
        let scratch = Scratch::new();
        let folder = scratch.0.join("test_board");
        std::fs::create_dir(&folder).unwrap();
        let file = folder.join("board.arc");
        std::fs::write(&file, MARKER).unwrap();
        let mut config = Config::default();
        config.options.insert("arcade_coinage".into(), "two".into());
        let load = |path: &Path| {
            RUNTIME
                .whole_set(path, &scratch.0, &config, false, None)
                .unwrap()
                .unwrap()
        };
        let content = load(&folder);
        assert_eq!(load(&file).id, content.id);
        let start = RUNTIME
            .prepare(&StartRequest {
                config: &config,
                content: &content,
                firmware: &scratch.0,
                key: "game",
            })
            .unwrap();
        assert_eq!(
            start.session().unwrap().options().value("arcade_coinage"),
            Some("two")
        );
        assert_eq!(start.expected_save().unwrap().unwrap().1, NVRAM_LEN);
        assert!(
            RUNTIME
                .check_medium("cartridge", &Medium::Bytes(b"invalid".as_slice().into()))
                .is_err()
        );
    }

    #[test]
    fn frogger_verified_folder_boots_without_a_battery() {
        let scratch = Scratch::new();
        let options = game_options(&crate::content_key::image(b"frogger"));
        assert_eq!(options.len(), 8);
        assert!(
            options
                .iter()
                .all(|row| row.key.starts_with("arcade_frogger_dip_"))
        );
        let folder = scratch.0.join("frogger_diag");
        std::fs::create_dir(&folder).unwrap();
        let [main, sound] = top_core::arcade::frogger::diagnostic_programs();
        std::fs::write(folder.join("renamed-a"), main).unwrap();
        let sound_path = folder.join("renamed-b");
        std::fs::write(&sound_path, &sound).unwrap();
        let mut config = Config::default();
        config
            .options
            .insert("arcade_frogger_dip_3".into(), "1".into());
        let load = || {
            RUNTIME
                .whole_set(&folder, &scratch.0, &config, false, None)
                .unwrap()
        };
        let content = load().unwrap();
        let start = RUNTIME
            .prepare(&StartRequest {
                config: &config,
                content: &content,
                firmware: &scratch.0,
                key: "game",
            })
            .unwrap();
        assert!(start.expected_save().unwrap().is_none());
        let mut session = start.session().unwrap();
        assert_eq!(session.options().value("arcade_frogger_dip_3"), Some("1"));
        let frame = tool::run_frame(session.as_mut(), &tool::Frame::default()).unwrap();
        assert_eq!((frame.width, frame.height), (224, 256));
        assert!(frame.visible && frame.peak > 0);
        std::fs::write(sound_path, vec![0; sound.len()]).unwrap();
        assert!(load().is_err());
    }

    #[test]
    fn irem_m52_folder_boots_with_its_switches() {
        let scratch = Scratch::new();
        for (set, count, first) in [
            ("mpatrol", 11, "arcade_mpatrol_lives"),
            ("mpatrolw", 11, "arcade_mpatrol_lives_w"),
            ("10yard", 10, "arcade_yard_time"),
            ("vs10yardj", 12, "arcade_yard_continue"),
            ("travrusa", 12, "arcade_zippy_collision"),
            ("motorace", 11, "arcade_zippy_collision"),
            ("shtriderb", 6, "arcade_shot_coin_a"),
            ("newtangl", 10, "arcade_angel_time"),
            ("alpha1v", 5, "arcade_alpha_lives"),
        ] {
            let options = game_options(&crate::content_key::image(set.as_bytes()));
            assert_eq!(options.len(), count);
            assert_eq!(options[0].key, first);
        }
        let folder = scratch.0.join("m52_diag");
        std::fs::create_dir(&folder).unwrap();
        let programs = top_core::arcade::irem_m52::diagnostic_programs();
        for (name, program) in ["a", "b", "c", "d"].iter().zip(programs) {
            std::fs::write(folder.join(name), program).unwrap();
        }
        let mut config = Config::default();
        config
            .options
            .insert("arcade_irem_coinage".into(), "free".into());
        let content = RUNTIME
            .whole_set(&folder, &scratch.0, &config, false, None)
            .unwrap()
            .unwrap();
        let start = RUNTIME
            .prepare(&StartRequest {
                config: &config,
                content: &content,
                firmware: &scratch.0,
                key: "game",
            })
            .unwrap();
        assert!(start.expected_save().unwrap().is_none());
        let mut session = start.session().unwrap();
        let options = session.options();
        assert_eq!(options.value("arcade_irem_coinage"), Some("free"));
        assert_eq!(options.value("arcade_irem_flip"), Some("off"));
        let frame = tool::run_frame(session.as_mut(), &tool::Frame::default()).unwrap();
        assert_eq!((frame.width, frame.height), (240, 252));
        assert!(frame.visible && frame.peak > 0);
    }

    #[test]
    fn atari_system_2_folder_boots_with_its_switches_and_eeprom() {
        let scratch = Scratch::new();
        for set in ["paperboy", "paperboyr1", "paperboyr2"] {
            let options = game_options(&crate::content_key::image(set.as_bytes()));
            assert_eq!(options.len(), 9);
            assert_eq!(options[6].key, "arcade_paperboy_lives");
            assert_eq!(options[6].default, "4");
        }
        for (set, count) in [("ssprint", 6), ("csprints1", 7)] {
            let options = game_options(&crate::content_key::image(set.as_bytes()));
            assert_eq!(options.len(), count, "{set}");
            assert_eq!(options[5].key, "arcade_sprint_wrenches");
            assert_eq!(options[5].default, "3");
        }
        for (set, key, default) in [
            ("720gr1", "arcade_720_bonus_life", "3000"),
            ("apbf", "arcade_apb_attract_lights", "on"),
        ] {
            let options = game_options(&crate::content_key::image(set.as_bytes()));
            assert_eq!(options.len(), 8, "{set}");
            assert_eq!(options[4].key, key);
            assert_eq!(options[4].default, default);
        }
        let folder = scratch.0.join("atarisy2_diag");
        std::fs::create_dir(&folder).unwrap();
        let programs = top_core::arcade::atarisy2::diagnostic_programs();
        for (name, program) in ["a", "b", "c", "d"].iter().zip(programs) {
            std::fs::write(folder.join(name), program).unwrap();
        }
        let mut config = Config::default();
        config
            .options
            .insert("arcade_atarisy2_coinage".into(), "2c1".into());
        let content = RUNTIME
            .whole_set(&folder, &scratch.0, &config, false, None)
            .unwrap();
        let start = RUNTIME
            .prepare(&StartRequest {
                config: &config,
                content: &content.unwrap(),
                firmware: &scratch.0,
                key: "game",
            })
            .unwrap();
        let (name, length) = start.expected_save().unwrap().unwrap();
        assert_eq!(name.rsplit('.').next(), Some("eep"), "{name}");
        assert_eq!(length, 512);
        let mut session = start.session().unwrap();
        let options = session.options();
        assert_eq!(options.value("arcade_atarisy2_coinage"), Some("2c1"));
        assert_eq!(
            options.value("arcade_paperboy_difficulty"),
            Some("medium_hard")
        );
        let first = tool::run_frame(session.as_mut(), &tool::Frame::default()).unwrap();
        let frame = tool::run_frame(session.as_mut(), &first).unwrap();
        assert_eq!((frame.width, frame.height), (512, 384));
        // The program turns the handlebar at rest, 80 and 80, into the palette
        // word 808F. It fills the whole screen from the second field on.
        let mut picture = Sha256::new();
        for word in [512, 384, PixelFormat::Xrgb8888 as u32] {
            picture.update(word.to_le_bytes());
        }
        for _ in 0..512 * 384 {
            picture.update(0xffa0_00a0_u32.to_ne_bytes());
        }
        let picture: [u8; 32] = picture.finalize().into();
        assert_eq!(frame.picture, Some(picture), "picture");
        assert!(frame.peak > 0, "sound");
    }

    #[test]
    fn naomi_runtime_persists_mie_eeprom_and_defaults_erased_without_file() {
        let scratch = Scratch::new();
        let start = naomi();

        // 1. Fresh boot without any saved files succeeds with erased EEPROMs (0xFF).
        let mut first = start.boot(Some(scratch.0.clone().into())).unwrap();
        assert_eq!(first.session.saves().image(EEPROM).unwrap(), &[0xFF; 128]);
        assert_eq!(
            first.session.saves().image(MIE_EEPROM).unwrap(),
            &[0xFF; 128]
        );
        drop(first);

        // 2. Write distinct persisted mainboard + MIE EEPROM files and verify restore.
        let main_name = start.files(EEPROM).unwrap().memory.unwrap();
        let mie_name = start.files(MIE_EEPROM).unwrap().memory.unwrap();
        assert_ne!(main_name, mie_name);
        let mut main_bytes = [0xFFu8; 128];
        main_bytes[10] = 0xBE;
        main_bytes[11] = 0xEF;
        let mut mie_bytes = [0xFFu8; 128];
        mie_bytes[0x2A] = 0x5A;
        std::fs::write(scratch.0.join(&main_name), main_bytes).unwrap();
        std::fs::write(scratch.0.join(&mie_name), mie_bytes).unwrap();

        let mut loaded = start.boot(Some(scratch.0.clone().into())).unwrap();
        assert_eq!(loaded.session.saves().image(EEPROM).unwrap(), &main_bytes);
        assert_eq!(
            loaded.session.saves().image(MIE_EEPROM).unwrap(),
            &mie_bytes
        );

        // Flush through SaveMedia and confirm both EEPROM files remain intact on reboot.
        let mut media = SaveMedia::take(&mut loaded).unwrap().unwrap();
        media
            .commit(std::time::Duration::ZERO, &mut loaded)
            .unwrap();
        media.close(&mut loaded).unwrap();
        drop(loaded);

        let mut rebooted = start.boot(Some(scratch.0.clone().into())).unwrap();
        assert_eq!(rebooted.session.saves().image(EEPROM).unwrap(), &main_bytes);
        assert_eq!(
            rebooted.session.saves().image(MIE_EEPROM).unwrap(),
            &mie_bytes
        );
    }

    #[test]
    fn naomi_runtime_keeps_the_serial_memory_of_a_cartridge() {
        use top_core::arcade::{
            LoadOp, RomEntry, RomFlags, RomSetDef, Signature,
            drivers::naomi,
            romset::naomi::{self as sets, DIAGNOSTIC_BIOS_BYTES, DIAGNOSTIC_MIE_BYTES},
        };
        static IMAGE: [u8; 132] = [0x3C; 132];

        let entry = |name, region, bytes: &[u8]| {
            let sig = Signature::of(bytes);
            RomEntry {
                name,
                region,
                offset: 0,
                length: bytes.len(),
                sha1: sig.sha1,
                crc32: sig.crc32,
                op: LoadOp::Raw,
                flags: RomFlags::NONE,
            }
        };
        let set = Box::leak(Box::new(RomSetDef {
            regions: Box::leak(Box::new([
                sets::boot_eprom_region(),
                sets::mie_program_region(sets::MIE_PROGRAM_BYTES),
                sets::cart_m2_region(0),
                sets::cart_serial_region(),
            ])),
            entries: Box::leak(Box::new([
                entry("boot", sets::BOOT_EPROM, DIAGNOSTIC_BIOS_BYTES),
                entry("mie", sets::MIE_PROGRAM, DIAGNOSTIC_MIE_BYTES),
                entry("serial", sets::CART_SERIAL, &IMAGE),
            ])),
            ..RomSetDef::empty("naomi_diag_m2_save")
        }));
        let regions = assemble_regions(
            &REGISTRY.resolve(set).unwrap(),
            &[
                ("boot", DIAGNOSTIC_BIOS_BYTES),
                ("mie", DIAGNOSTIC_MIE_BYTES),
                ("serial", &IMAGE[..]),
            ][..],
        )
        .unwrap();
        let game = Box::leak(Box::new(GameDef {
            title: "NAOMI cartridge save test",
            driver: &naomi::DRIVER,
            set,
        }));
        let start = Start {
            game,
            regions: Arc::new(regions),
            dips: vec![1],
            digest: image_medium("cartridge", descriptor(game)).digest,
            profile: ExecutionProfile::Exact,
            disc: None,
        };
        let scratch = Scratch::new();
        let boot = || start.boot(Some(scratch.0.clone().into()));

        let mut first = boot().unwrap();
        let image = first.session.saves().image(CART_SERIAL).unwrap().to_vec();
        assert_eq!(image[..132], IMAGE);
        drop(first);

        let mut kept = image;
        kept[60] = 0xA5;
        let name = start.files(CART_SERIAL).unwrap().memory.unwrap();
        assert!(name.ends_with("-cart-serial.eep"), "{name}");
        std::fs::write(scratch.0.join(name), &kept).unwrap();
        let mut second = boot().unwrap();
        assert_eq!(
            second.session.saves().image(CART_SERIAL).unwrap(),
            &kept[..]
        );
    }

    #[test]
    fn a_psikyo_set_offers_its_switches_and_keeps_an_eeprom() {
        let (one, two) = (
            ("arcade_region", "world"),
            ("arcade_psikyo_region", "international_b"),
        );
        let mut kept = Vec::new();
        for (name, region) in [
            ("s1945ii", Some(one)),
            ("soldivid", Some(one)),
            ("daraku", Some(one)),
            ("sbombera", Some(one)),
            ("gunbird2", Some(two)),
            ("gunbird2a", Some(two)),
            ("s1945iii", Some(two)),
            ("dragnblz", Some(two)),
            ("gnbarich", Some(two)),
            ("tgm2", None),
            ("tgm2p", None),
            ("mjgtaste", Some(("arcade_mjgtaste_controls", "panel"))),
        ] {
            let game = REGISTRY.game(name).unwrap();
            let rows = game_options(&crate::content_key::image(descriptor(game)));
            let rows: Vec<_> = rows.iter().map(|r| (&*r.key, &*r.default)).collect();
            assert_eq!(rows, region.as_slice(), "{name}");
            assert_eq!(cabinet_save(game), Some(EEPROM), "{name}");
            let digest = image_medium("cartridge", descriptor(game)).digest;
            let files = save_files(
                "arcade",
                SAVES,
                usize::from(EEPROM.decl),
                Holder::Content(digest),
            );
            kept.push(files.unwrap().memory.unwrap());
        }
        // A clone in the archive of its parent has a file of its own.
        kept.sort();
        kept.dedup();
        assert_eq!(kept.len(), 12);
    }

    #[test]
    fn a_zn1_set_offers_its_test_mode_and_keeps_an_eeprom() {
        let names = [
            "ts2",
            "ts2u",
            "ts2ua",
            "ts2j",
            "ts2ja",
            "starglad",
            "stargladj",
            "glpracr",
            "glpracrj",
        ];
        for name in names {
            let game = game(name.as_bytes()).unwrap();
            let rows = game_options(&crate::content_key::image(descriptor(game)));
            let rows: Vec<_> = rows.iter().map(|r| (&*r.key, &*r.default)).collect();
            assert_eq!(rows, [("arcade_zn1_sw2", "off")]);
            assert_eq!(cabinet_save(game), Some(EEPROM));
        }
    }

    #[test]
    fn atomiswave_set_starts_from_its_folder_with_firmware_beside_it() {
        use top_core::arcade::romset::atomiswave::{DIAGNOSTIC_BIOS_BYTES, DIAGNOSTIC_CART_BYTES};

        for name in ["aw_diag", "dolphin"] {
            let game = REGISTRY.game(name).unwrap();
            let rows = game_options(&crate::content_key::image(descriptor(game)));
            let rows: Vec<_> = rows.iter().map(|r| (&*r.key, &*r.default)).collect();
            assert_eq!(rows, [("arcade_sw1", "31khz"), ("arcade_sw2", "off")]);
        }
        let scratch = Scratch::new();
        let folder = scratch.0.join("aw_diag");
        let firmware = scratch.0.join("firmware");
        let bios = firmware.join("awbios_diag");
        std::fs::create_dir(&folder).unwrap();
        std::fs::create_dir_all(&bios).unwrap();
        std::fs::write(folder.join("aw_diag.prog"), DIAGNOSTIC_CART_BYTES).unwrap();
        let row = RUNTIME.scan_set(&folder).unwrap();
        assert_eq!((row.set_name, row.board), ("aw_diag", "atomiswave"));
        let mut config = Config::default();
        config.options.insert("arcade_sw1".into(), "15khz".into());
        let load = || {
            RUNTIME
                .whole_set(&folder, &firmware, &config, false, None)
                .unwrap()
        };
        assert!(load().is_err());
        std::fs::write(bios.join("awbios_diag.ic23"), DIAGNOSTIC_BIOS_BYTES).unwrap();
        let content = load().unwrap();
        let start = RUNTIME
            .prepare(&StartRequest {
                config: &config,
                content: &content,
                firmware: &firmware,
                key: "game",
            })
            .unwrap();
        assert_eq!(start.expected_save().unwrap().unwrap().1, 131_072);
        let mut session = start.session().unwrap();
        assert_eq!(session.options().value("arcade_sw1"), Some("15khz"));
        assert_eq!(session.options().value("arcade_sw2"), Some("off"));
    }

    #[test]
    fn model1_switches_are_read_by_bank() {
        let game = &top_core::arcade::drivers::model1::RACING;
        let content = content([("cartridge".to_owned(), Arc::from(descriptor(game)))]);
        let packed = |key: &str, value: &str| {
            let mut config = Config::default();
            config.options.insert(key.into(), value.into());
            let request = StartRequest {
                config: &config,
                content: &content,
                firmware: Path::new(""),
                key: "game",
            };
            dips(&request, game).unwrap()
        };
        // The global page also has a switch 1, of another board.
        let set = packed("arcade_sw1", "31khz");
        assert_eq!(set.len(), 3);
        assert_ne!(packed("arcade_dip_a_sw1", "on"), set);
    }

    #[test]
    fn atomiswave_battery_memory_and_flash_changes_are_files_of_the_cabinet() {
        use top_session::{arcade::BOOT_FLASH, save_set::DetachReason};

        let (start, code) = atomiswave_start(0x5A);
        let scratch = Scratch::new();
        let path = scratch.0.join(start.expected_save().unwrap().unwrap().0);
        let flash_name = start.files(BOOT_FLASH).unwrap().memory.unwrap();
        let flash_path = scratch.0.join(flash_name);
        let open = || start.boot(Some(scratch.0.clone().into()));

        let mut console = open().unwrap();
        let picture = tool::run_frame(&mut console.session, &tool::Frame::default()).unwrap();
        assert_eq!((picture.width, picture.height), (640, 480));
        let mut media = SaveMedia::take(&mut console).unwrap().unwrap();
        media
            .commit(std::time::Duration::ZERO, &mut console)
            .unwrap();
        media.close(&mut console).unwrap();
        drop(console);
        let kept = std::fs::read(&path).unwrap();
        assert_eq!(kept.len(), 131_072);
        assert_ne!(kept[..4], [0; 4]);
        // The file has the written byte, the digest of the firmware and none
        // of its code.
        let written = std::fs::read(&flash_path).unwrap();
        assert!(written.starts_with(b"TOPW"));
        assert!(
            !written
                .windows(8)
                .any(|w| code.chunks_exact(8).any(|c| c == w))
        );
        let body = written.len() - 32 - 16_385;
        assert_eq!(written[body + 16_384], 0x5A);

        let id = cabinet_save(start.game).unwrap();
        let mut again = open().unwrap();
        assert_eq!(again.session.saves().image(id), Some(kept.as_slice()));
        assert_eq!(
            again.session.saves().image(BOOT_FLASH),
            Some(&written[body..body + 16_385])
        );
        drop(again);

        // Another firmware does not take the file. The player reads why, and
        // can start without it.
        let without = |start: &Start| {
            let folder = SaveFolder {
                path: scratch.0.clone(),
                leave_unfit: true,
            };
            let mut console = start.boot(Some(folder)).unwrap();
            let saves = console.session.saves();
            let notice = saves.take_notice().unwrap();
            assert_eq!(
                (notice.id, notice.detached),
                (BOOT_FLASH, DetachReason::Unfit)
            );
            assert_eq!(saves.image(BOOT_FLASH), Some(&[0; 16_384][..]));
            assert_eq!(saves.image(id), Some(kept.as_slice()));
            // The program writes the flash again. The refused file still stays.
            tool::run_frame(&mut console.session, &tool::Frame::default()).unwrap();
            let changes = console.session.saves().image(BOOT_FLASH).unwrap();
            assert_eq!(changes.len(), 16_385);
            let mut media = SaveMedia::take(&mut console).unwrap().unwrap();
            media
                .commit(std::time::Duration::ZERO, &mut console)
                .unwrap();
            media.close(&mut console).unwrap();
            drop(console);
            std::fs::write(&path, &kept).unwrap();
        };
        let (other, _) = atomiswave_start(0x5B);
        assert_eq!(
            other.files(BOOT_FLASH).unwrap(),
            start.files(BOOT_FLASH).unwrap()
        );
        let refused = other.boot(Some(scratch.0.clone().into())).err().unwrap();
        assert_eq!(refused.kind(), io::ErrorKind::InvalidData);
        assert!(refused.to_string().contains("another original image"));
        without(&other);
        assert_eq!(std::fs::read(&flash_path).unwrap(), written);

        // A file of the wrong length, and a whole one with a mark that has no
        // value.
        std::fs::write(&flash_path, &written[..written.len() - 1]).unwrap();
        assert!(open().is_err());
        let mut short = written[..body + 16_384].to_vec();
        short[body - 8..body].copy_from_slice(&16_384_u64.to_be_bytes());
        let checksum = image_medium("file", &short).digest;
        short.extend(checksum);
        std::fs::write(&flash_path, &short).unwrap();
        let refused = open().err().unwrap().to_string();
        assert!(refused.contains("do not fit the firmware"), "{refused}");
        without(&start);
        assert_eq!(std::fs::read(&flash_path).unwrap(), short);
        std::fs::write(&flash_path, &written).unwrap();

        std::fs::write(&path, &kept[..32_768]).unwrap();
        assert!(open().is_err());
    }
}
