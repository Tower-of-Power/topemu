// SPDX-License-Identifier: MPL-2.0
//! The desktop's global BIOS settings and the paths used at the next start.
use std::{
    borrow::Cow,
    fs, io,
    path::{Path, PathBuf},
    sync::{
        Arc, OnceLock,
        mpsc::{self, Receiver, Sender},
    },
};

use top_content::{PcfxBoard, firmware::snes::chips::ChipRom};
use top_host_api::{OptionDef, OptionSet, OptionValue};
use top_i18n::t;
use top_platform_sdl::{Window, choose_firmware, choose_folder};
use top_runtime::{
    config::{Config, ConfigFile},
    firmware::{Dump, Folder, Slot, identity, images},
};
use top_session::{CdRegion, MdSettings, SmsBios, SmsBoard, TMSS_KEY};
use top_ui::settings::{
    AlternativeBoot, BiosEdit, BiosImage, BiosImages, BiosPage, BiosRow, BiosScan,
};

use crate::launch::{a2600, gb, jag, neogeo, ngcd, ngp, pcecd, pceld, pcfx, snes, tdo};

// Git ignores every folder named `bios`.
#[path = "bios_scan.rs"]
mod scan;

pub(crate) use scan::Wake;
use scan::{Background, Update, Waiting};

/// The PC-FX board whose BIOS `key` names.
fn pcfx_board(key: &str) -> Option<PcfxBoard> {
    match key {
        pcfx::BIOS => Some(PcfxBoard::Console),
        pcfx::FXGA_BIOS => Some(PcfxBoard::Fxga),
        _ => None,
    }
}

pub(crate) const FOLDER: &str = "folder";
const OPEN_BOOT: &str = "Built-in open boot ROM";

pub(crate) fn x32cd_firmware(
    config: &Config,
    game: &str,
    default_folder: &Path,
    settings: &MdSettings,
) -> Result<(top_session::S32xCdFirmware, Dump), top_runtime::firmware::S32xCdFirmwareError> {
    let directory = path(config, FOLDER).unwrap_or(default_folder);
    let cd = settings.cd_region().map(Slot::for_cd);
    let mars: Vec<_> = MARS
        .into_iter()
        .filter(|slot| path(config, slot.key()).is_none())
        .collect();
    let slots: Vec<_> = cd.iter().chain(&mars).copied().collect();
    let folder = Folder::scan_until(directory, &slots, |folder| {
        mars.iter().all(|&slot| folder.detected(slot).is_some())
            && cd.is_none_or(|slot| has_cd_image(config, folder, game, slot))
    })
    .unwrap_or_default();
    let chosen = settings
        .cd_region()
        .map(|region| {
            let slot = Slot::for_cd(region);
            cd_image(config, &folder, game, slot).map_err(|source| {
                top_runtime::firmware::S32xCdFirmwareError::InvalidDump { slot, source }
            })
        })
        .transpose()?
        .flatten();
    folder.x32cd_firmware_with_metadata(settings.load_board(), |slot| {
        if CD_REGIONS.map(Slot::for_cd).contains(&slot) {
            chosen.clone()
        } else {
            path(config, slot.key()).map(Path::to_owned)
        }
    })
}

/// A game's own choice of the automatic rule.
const AUTOMATIC: &str = "auto";
/// The choice for all games, listed for a game only when its file is unusable
/// and so has no image to stand for it.
const GLOBAL: &str = "global";

/// The Mega CD BIOS file for `slot`: the game's own choice, then the choice
/// for all games, then the automatic rule (`Folder::detected`). A game keeps
/// its choice as the SHA-1 of the image, under the slot's key, so it survives
/// a renamed file and another console region does not see it.
fn cd_image(
    config: &Config,
    folder: &Folder,
    game: &str,
    slot: Slot,
) -> io::Result<Option<PathBuf>> {
    let own = config
        .game_options
        .get(game)
        .and_then(|options| options.get(slot.key()))
        .filter(|own| *own != GLOBAL);
    let global = path(config, slot.key());
    let Some(own) = own else {
        return Ok(folder.resolve(slot, global, None));
    };
    if own == AUTOMATIC {
        return Ok(folder.resolve(slot, None, None));
    }
    folder
        .candidates(slot)
        .find(|dump| dump.sha1 == *own)
        .map(|dump| dump.path.clone())
        .or_else(|| {
            let path = global?;
            slot.inspect(path)
                .is_ok_and(|dump| dump.sha1 == *own)
                .then(|| path.to_owned())
        })
        .map(Some)
        .ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::NotFound,
                MissingChoice(t!("md-bios-missing-for-game", hash = short_hash(own))),
            )
        })
}

/// Whether the files of `folder` are enough for [`cd_image`].
fn has_cd_image(config: &Config, folder: &Folder, game: &str, slot: Slot) -> bool {
    matches!(cd_image(config, folder, game, slot), Ok(Some(_)))
}

/// The image a game chose for itself is gone. Its text is the whole refusal.
#[derive(Debug)]
struct MissingChoice(String);

impl std::fmt::Display for MissingChoice {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for MissingChoice {}

pub(crate) fn is_missing_choice(error: &io::Error) -> bool {
    error
        .get_ref()
        .is_some_and(<dyn std::error::Error + Send + Sync>::is::<MissingChoice>)
}

fn short_hash(sha1: &str) -> &str {
    sha1.get(..8).unwrap_or(sha1)
}

/// How the settings name one image: its catalogue name, which has the region
/// and version, and the model. An image the catalogue does not know is
/// labelled as such, with its file and hash.
fn cd_image_label(dump: &Dump) -> String {
    if let (Some(revision), Some(cd)) = (dump.revision(), dump.cd_revision()) {
        return format!("{revision} · {}", cd.model.label());
    }
    t!(
        "md-bios-unverified",
        file = name(&dump.path),
        hash = short_hash(&dump.sha1)
    )
}

/// The images one region can use: those the automatic rule ranks, in its
/// order, then the ones it never picks, then the unverified ones.
fn cd_images(config: &Config, folder: &Folder, region: CdRegion) -> BiosImages {
    let slot = Slot::for_cd(region);
    let picked = path(config, slot.key()).and_then(|path| slot.inspect(path).ok());
    let mut dumps: Vec<_> = folder.candidates(slot).collect();
    if let Some(dump) = &picked
        && dump.check_cd_supported().is_ok()
    {
        dumps.push(dump);
    }
    dumps.sort_by_key(|dump| dump.cd_order());
    let mut images: Vec<BiosImage> = Vec::with_capacity(dumps.len());
    for dump in dumps {
        if !images.iter().any(|image| image.sha1 == dump.sha1) {
            images.push(BiosImage {
                path: dump.path.clone(),
                label: cd_image_label(dump),
                sha1: dump.sha1.clone(),
            });
        }
    }
    BiosImages {
        slot: slot.key(),
        automatic: folder.detected(slot).map_or_else(
            || t!("md-bios-automatic-none"),
            |dump| t!("md-bios-automatic", image = cd_image_label(dump)),
        ),
        chosen: picked.and_then(|dump| images.iter().position(|image| image.sha1 == dump.sha1)),
        images,
    }
}

/// The settings row that picks one game's Mega CD BIOS, for the console it
/// would start on. Until the game has its own choice the row shows the one
/// for all games. `like` lends the row its place and timing.
pub(crate) fn cd_option(
    config: &Config,
    page: &BiosPage,
    console: &crate::launch::GameConsole,
    like: &OptionDef,
) -> Option<OptionDef> {
    if !console.cd {
        return None;
    }
    let key = console.settings_key();
    let mut settings = crate::settings(config, key);
    settings.detect_region(console.region);
    let slot = Slot::for_cd(settings.cd_region()?);
    let images = page
        .images
        .iter()
        .find(|images| images.slot == slot.key())?;
    let mut values = vec![OptionValue {
        key: AUTOMATIC.into(),
        label: images.automatic.clone(),
    }];
    let default = match (images.chosen, path(config, slot.key())) {
        (Some(at), _) => images.images[at].sha1.clone(),
        (None, None) => AUTOMATIC.into(),
        // The launch refuses this file. It does not fall back to the rule.
        (None, Some(file)) => {
            values.push(OptionValue {
                key: GLOBAL.into(),
                label: t!("md-bios-unusable", file = name(file)),
            });
            GLOBAL.into()
        }
    };
    values.extend(images.images.iter().map(|image| OptionValue {
        key: image.sha1.clone(),
        label: image.label.clone(),
    }));
    if let Some(own) = config
        .game_options
        .get(key)
        .and_then(|options| options.get(slot.key()))
        && !values.iter().any(|value| value.key == *own)
    {
        values.push(OptionValue {
            key: own.clone(),
            label: t!("md-bios-missing", hash = short_hash(own)),
        });
    }
    Some(OptionDef {
        key: slot.key().into(),
        label: slot_label(slot).0.into(),
        description: String::new(),
        default,
        values,
        ..like.clone()
    })
}

fn builtin_tmss(config: &Config) -> bool {
    config
        .bios
        .get(Slot::Tmss.key())
        .and_then(|v| v.get("builtin"))
        .and_then(toml::Value::as_bool)
        == Some(true)
}

pub(crate) fn path<'a>(config: &'a Config, key: &str) -> Option<&'a Path> {
    config
        .bios
        .get(key)?
        .as_str()
        .filter(|s| !s.is_empty())
        .map(Path::new)
}

pub(crate) fn set_path(config: &mut Config, key: &str, value: Option<&str>) {
    if let Some(value) = value {
        config.bios.insert(key.to_owned(), value.into());
    } else {
        config.bios.remove(key);
    }
}

const SMS_BIOS_BOARDS: [SmsBoard; 4] = [
    SmsBoard::Sms1ExportNtsc,
    SmsBoard::Sms2ExportNtsc,
    SmsBoard::SmsJapanNtsc,
    SmsBoard::GameGear3155378Ntsc,
];

const SMS_BIOS_SIZE: &str = "The BIOS file size does not fit this board profile.";

fn read_sms_bios(board: SmsBoard, path: &Path) -> io::Result<SmsBios> {
    let read = || {
        let (bytes, _) = images::read(path, board.bios_capacity() as u64 + 1)?;
        SmsBios::new(board, bytes.into_boxed_slice()).map_err(|_| io::Error::other(SMS_BIOS_SIZE))
    };
    read().map_err(|error| io::Error::new(error.kind(), format!("{}: {error}", path.display())))
}

/// The catalogued revisions that shipped in the console `board` stands for,
/// the preferred one first (`crates/top-sms/src/bios.rs` §3.1).
fn sms_revisions(board: SmsBoard) -> &'static [&'static str] {
    match board {
        SmsBoard::Sms1ExportNtsc | SmsBoard::Sms1ExportPal => &[
            "Master System v1.3 (Snail Maze)",
            "Hang On v3.4",
            "Hang On & Safari Hunt v2.4",
            "Missile Defense 3-D v4.4",
        ],
        SmsBoard::Sms2ExportNtsc | SmsBoard::Sms2ExportPal => {
            &["Alex Kidd (export)", "Sonic the Hedgehog (Europe)"]
        }
        SmsBoard::SmsJapanNtsc => &["Master System v2.1 (Japan)"],
        SmsBoard::GameGear3155378Ntsc => &["Game Gear TMSS (USA)"],
        _ => &[],
    }
}

/// A BIOS for `board` in the folder or its archives, whatever its name.
fn find_sms_path(board: SmsBoard, folder: &Path) -> Option<PathBuf> {
    let revisions = sms_revisions(board);
    let found = identity::local_first(
        || {
            images::scan(
                folder,
                |len| {
                    matches!(len, 0x400 | 0x2000 | 0x2_0000 | 0x4_0000)
                        && len <= board.bios_capacity() as u64
                },
                |image| {
                    let name = SmsBios::revision_of(&image.identity.sha256)?;
                    revisions.iter().position(|revision| *revision == name)
                },
            )
        },
        |found| !found.is_empty(),
    );
    found
        .into_iter()
        .min_by_key(|(rank, _)| *rank)
        .map(|(_, path)| path)
}

pub(crate) fn sms_firmware(
    board: SmsBoard,
    config: &Config,
    default_folder: Option<&Path>,
) -> io::Result<Option<SmsBios>> {
    located_sms_firmware(board, config, default_folder).map(|found| found.map(|(bios, _)| bios))
}

/// The boot ROM that a movie runs, by its SHA-256: the chosen file, else an
/// image in the BIOS folder. It is the movie's console, so neither a boot ROM
/// that is switched off nor the preferred revision counts.
pub(crate) fn sms_movie_firmware(
    board: SmsBoard,
    sha256: [u8; 32],
    config: &Config,
    default_folder: &Path,
) -> Option<SmsBios> {
    let wanted = |bios: &SmsBios| bios.sha256() == sha256;
    let chosen = board
        .bios_filename()
        .and_then(|name| path(config, name))
        .and_then(|file| read_sms_bios(board, file).ok())
        .filter(wanted);
    let find = || {
        let found = identity::local_first(
            || {
                images::scan(
                    path(config, FOLDER).unwrap_or(default_folder),
                    |len| len <= board.bios_capacity() as u64,
                    |image| (image.identity.sha256 == sha256).then_some(()),
                )
            },
            |found| !found.is_empty(),
        );
        found
            .into_iter()
            .find_map(|((), path)| read_sms_bios(board, &path).ok().filter(wanted))
    };
    chosen.or_else(|| identity::second_look_if(find, Option::is_none))
}

/// The chosen file, else the file with the slot's name in the BIOS folder,
/// else an image found there by content.
fn located_sms_firmware(
    board: SmsBoard,
    config: &Config,
    default_folder: Option<&Path>,
) -> io::Result<Option<(SmsBios, PathBuf)>> {
    let Some(name) = board.bios_filename() else {
        return Ok(None);
    };
    if config.bios.get(name).and_then(toml::Value::as_bool) == Some(false) {
        return Ok(None);
    }
    if let Some(selected) = path(config, name) {
        return read_sms_bios(board, selected).map(|bios| Some((bios, selected.to_owned())));
    }
    let Some(folder) = path(config, FOLDER).or(default_folder) else {
        return Ok(None);
    };
    let named = folder.join(name);
    match read_sms_bios(board, &named) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            let find = || {
                find_sms_path(board, folder)
                    .and_then(|path| Some((read_sms_bios(board, &path).ok()?, path)))
                    .filter(|(bios, _)| bios.revision().is_some())
            };
            Ok(identity::second_look_if(find, Option::is_none))
        }
        result => result.map(|bios| Some((bios, named))),
    }
}

/// The file that [`located_sms_firmware`] takes and its digest, from what is
/// known of each file.
fn identified_sms_firmware(
    board: SmsBoard,
    config: &Config,
    default_folder: &Path,
) -> io::Result<Option<([u8; 32], PathBuf)>> {
    let Some(name) = board.bios_filename() else {
        return Ok(None);
    };
    if config.bios.get(name).and_then(toml::Value::as_bool) == Some(false) {
        return Ok(None);
    }
    let identify = |path: &Path| {
        let digest = || {
            let size = images::size(path)?;
            if size == 0 || size > board.bios_capacity() as u64 {
                return Err(io::Error::other(SMS_BIOS_SIZE));
            }
            Ok(images::identify(path)?.sha256)
        };
        digest()
            .map_err(|error| io::Error::new(error.kind(), format!("{}: {error}", path.display())))
    };
    if let Some(selected) = path(config, name) {
        return identify(selected).map(|digest| Some((digest, selected.to_owned())));
    }
    let folder = path(config, FOLDER).unwrap_or(default_folder);
    let named = folder.join(name);
    match identify(&named) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            Ok(find_sms_path(board, folder).and_then(|path| Some((identify(&path).ok()?, path))))
        }
        result => result.map(|digest| Some((digest, named))),
    }
}

/// Resolve and read the verified 64-byte SNES stock S-SMP IPL dump when
/// present in the BIOS folder or chosen explicitly in Settings → BIOS.
pub(crate) fn snes_stock_ipl(
    config: &Config,
    default_folder: Option<&Path>,
) -> io::Result<Option<[u8; 64]>> {
    if let Some(selected) = path(config, Slot::SnesIpl.key()) {
        let bytes = Slot::SnesIpl.read(selected)?;
        let ipl = <[u8; 64]>::try_from(bytes).map_err(|_| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                "SNES stock S-SMP IPL ROM must be exactly 64 bytes.",
            )
        })?;
        return Ok(Some(ipl));
    }
    let Some(dir) = path(config, FOLDER).or(default_folder) else {
        return Ok(None);
    };
    let folder = Folder::scan_for(dir, &[Slot::SnesIpl]).unwrap_or_default();
    let Some(found) = folder.resolve(Slot::SnesIpl, None, None) else {
        return Ok(None);
    };
    let bytes = Slot::SnesIpl.read(&found)?;
    let ipl = <[u8; 64]>::try_from(bytes).map_err(|_| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            "SNES stock S-SMP IPL ROM must be exactly 64 bytes.",
        )
    })?;
    Ok(Some(ipl))
}

/// Mega CD regions in the order Automatic prefers them.
const CD_REGIONS: [CdRegion; 3] = [CdRegion::Usa, CdRegion::Japan, CdRegion::Europe];

/// The boot ROMs of a 32X.
const MARS: [Slot; 3] = [Slot::Mars68k, Slot::MarsMaster, Slot::MarsSlave];

/// [`x32cd_firmware`] for a 32X cartridge with the CD unit attached, with the
/// rule of [`MdFirmware::fit_attached_cd`].
pub(crate) fn attached_x32cd_firmware(
    config: &Config,
    game: &str,
    default_folder: &Path,
    settings: &mut MdSettings,
) -> Result<(top_session::S32xCdFirmware, Dump), top_runtime::firmware::S32xCdFirmwareError> {
    MdFirmware::resolve(Some(config), game, Path::new(""), Some(default_folder))
        .fit_attached_cd(settings);
    x32cd_firmware(config, game, default_folder, settings)
}

/// Firmware for one launch. Both the preflight and the runtime use these paths.
///
/// Each image is looked for when it is first asked for, so a launch reads only
/// the files that can hold firmware of its own machine.
#[derive(Clone, Default)]
pub(crate) struct MdFirmware {
    /// `None` has no firmware at all.
    search: Option<Arc<Search>>,
    tmss: OnceLock<Option<PathBuf>>,
    svp: OnceLock<Option<PathBuf>>,
    mars: OnceLock<[Option<PathBuf>; 3]>,
    /// By [`CD_REGIONS`]. The error is why the game's own choice is unusable.
    cd: [OnceLock<Result<Option<PathBuf>, String>>; 3],
}

/// Where [`MdFirmware`] looks.
struct Search {
    config: Option<Config>,
    game: String,
    cart: PathBuf,
    folder: Option<PathBuf>,
}

impl Search {
    /// The file the player chose for `slot`.
    fn chosen(&self, slot: Slot) -> Option<&Path> {
        path(self.config.as_ref()?, slot.key())
    }

    fn scan(&self, slots: &[Slot], is_enough: impl Fn(&Folder) -> bool) -> Folder {
        self.folder
            .as_deref()
            .filter(|_| !slots.is_empty())
            .and_then(|folder| Folder::scan_until(folder, slots, is_enough).ok())
            .unwrap_or_default()
    }

    fn find<const N: usize>(&self, slots: [Slot; N]) -> [Option<PathBuf>; N] {
        let open: Vec<_> = slots
            .into_iter()
            .filter(|&slot| self.chosen(slot).is_none())
            .collect();
        let found = |folder: &Folder, slot| {
            folder.resolve(slot, self.chosen(slot), Some(self.cart.as_path()))
        };
        let folder = self.scan(&open, |folder| {
            open.iter().all(|&slot| found(folder, slot).is_some())
        });
        slots.map(|slot| found(&folder, slot))
    }

    fn cd(&self, region: CdRegion) -> Result<Option<PathBuf>, String> {
        let slot = Slot::for_cd(region);
        let Some(config) = &self.config else {
            let [path] = self.find([slot]);
            return Ok(path);
        };
        // A game's own choice is a digest, which only the folder can answer.
        let slots = if has_cd_image(config, &Folder::default(), &self.game, slot) {
            Vec::new()
        } else {
            vec![slot]
        };
        let folder = self.scan(&slots, |folder| {
            has_cd_image(config, folder, &self.game, slot)
        });
        cd_image(config, &folder, &self.game, slot).map_err(|error| error.to_string())
    }
}

impl MdFirmware {
    pub(crate) fn resolve(
        config: Option<&Config>,
        game: &str,
        cart: &Path,
        default_folder: Option<&Path>,
    ) -> Self {
        Self {
            search: Some(Arc::new(Search {
                config: config.cloned(),
                game: game.to_owned(),
                cart: cart.to_owned(),
                folder: config
                    .and_then(|config| path(config, FOLDER))
                    .or(default_folder)
                    .map(Path::to_owned),
            })),
            ..Self::default()
        }
    }

    fn find<const N: usize>(&self, slots: [Slot; N]) -> [Option<PathBuf>; N] {
        self.search
            .as_ref()
            .map_or_else(|| [const { None }; N], |search| search.find(slots))
    }

    /// The TMSS boot ROM, or `None` for the built-in one.
    pub(crate) fn tmss_path(&self) -> Option<&Path> {
        let builtin = self
            .search
            .as_ref()
            .and_then(|search| search.config.as_ref())
            .is_some_and(builtin_tmss);
        self.tmss
            .get_or_init(|| {
                if builtin {
                    return None;
                }
                let [path] = self.find([Slot::Tmss]);
                path
            })
            .as_deref()
    }

    pub(crate) fn svp(&self) -> Option<&Path> {
        self.svp
            .get_or_init(|| {
                let [path] = self.find([Slot::Svp]);
                path
            })
            .as_deref()
    }

    /// The boot ROMs of the 32X, in the order of [`MARS`].
    pub(crate) fn mars(&self) -> &[Option<PathBuf>; 3] {
        self.mars.get_or_init(|| self.find(MARS))
    }

    pub(crate) fn set_mars(&mut self, paths: [Option<PathBuf>; 3]) {
        self.mars = paths.into();
    }

    fn cd_for(&self, region: CdRegion) -> Result<Option<&PathBuf>, &String> {
        let (Some(search), Some(at)) = (
            &self.search,
            CD_REGIONS.iter().position(|&other| other == region),
        ) else {
            return Ok(None);
        };
        self.cd[at]
            .get_or_init(|| search.cd(region))
            .as_ref()
            .map(Option::as_ref)
    }

    /// A cartridge with the CD unit attached boots on its own, so under
    /// Automatic a missing BIOS of the game's region is no reason to refuse:
    /// the whole console, BIOS included, moves to a region that has one.
    /// A chosen region stays, and so does a disc boot, whose disc has to
    /// match.
    pub(crate) fn fit_attached_cd(&self, settings: &mut MdSettings) {
        if settings.region_is_automatic()
            && settings
                .cd_region()
                .is_some_and(|region| self.cd_for(region) == Ok(None))
            && let Some(region) = CD_REGIONS.into_iter().find(|&region| {
                // A chosen console board can keep the console in another region.
                let mut moved = settings.clone();
                moved.detect_region(Some(region));
                moved.cd_region() == Some(region) && matches!(self.cd_for(region), Ok(Some(_)))
            })
        {
            settings.detect_region(Some(region));
        }
    }

    pub(crate) fn cd_path(&self, settings: &MdSettings) -> io::Result<PathBuf> {
        let region = settings.cd_region().ok_or_else(|| {
            io::Error::other("The selected machine region has no Mega CD BIOS slot.")
        })?;
        let path = self
            .cd_for(region)
            .map_err(|error| io::Error::other(error.clone()))?;
        path.cloned().ok_or_else(|| {
            io::Error::other(format!(
                "Choose {} in Settings → BIOS.",
                slot_label(Slot::for_cd(region)).0
            ))
        })
    }

    pub(crate) fn tmss(&self, settings: &MdSettings) -> io::Result<Box<[u8]>> {
        if settings.value(TMSS_KEY) != Some("on") {
            return Ok(Box::new([]));
        }
        let Some(path) = self.tmss_path() else {
            return Ok(Box::default());
        };
        Slot::Tmss
            .read(path)
            .map(Vec::into_boxed_slice)
            .map_err(|error| {
                io::Error::other(TmssError {
                    path: path.to_owned(),
                    error,
                })
            })
    }
}

#[derive(Debug)]
pub(crate) struct TmssError {
    pub path: PathBuf,
    pub error: io::Error,
}

impl std::fmt::Display for TmssError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "The selected TMSS boot ROM could not be loaded. Choose a 2,048-byte file or use the built-in ROM in Settings → BIOS."
        )
    }
}

impl std::error::Error for TmssError {}

#[derive(Clone, Copy)]
enum Picker {
    Folder,
    Slot(Slot),
    Sms(SmsBoard),
    Ngcd(ngcd::Slot),
    Tdo(tdo::Slot),
    Jag(jag::Slot),
    Pcfx(PcfxBoard),
    Pac(PacSlot),
    Supercharger,
    GameBoy(top_content::firmware::gb::Role),
    Pocket(top_content::firmware::ngp::Role),
    NeoGeo(top_content::firmware::neogeo::Role),
    PceCard(pcecd::Card),
    NecPac,
    SnesChip(ChipRom),
}

type Choice = (Picker, io::Result<Option<PathBuf>>);

struct NgcdStatus {
    options: [Option<String>; 3],
    save_dir: PathBuf,
    /// Tells a late answer from the one that is waited for.
    number: u64,
    status: Option<ngcd::ProfileStatus>,
}

pub(crate) struct Settings {
    pub page: BiosPage,
    default_folder: PathBuf,
    /// Builds the page on a worker. Without it each change reads the folder
    /// at once.
    background: Option<Background>,
    /// The rows of `page` that say they wait for a file.
    waiting: Waiting,
    ngcd_status: Option<NgcdStatus>,
    ngcd_requests: u64,
    /// Why the last chosen file was refused. A page that arrives keeps it.
    notice: Option<String>,
    /// Keep a refused selection separate from the configured image. Switching
    /// language must not depend on the rejected file still being there.
    pcfx_rejection: Option<(String, crate::load_error::LaunchMessage)>,
    send: Sender<Choice>,
    receive: Receiver<Choice>,
    pending: Option<Picker>,
}

impl Settings {
    /// The page with every file checked.
    #[cfg(test)]
    pub fn new(config: &Config, default_folder: PathBuf) -> Self {
        let mut settings = Self::waiting(config, default_folder);
        settings.rescan(config);
        settings
    }

    /// The page before the BIOS folder is read: nothing is opened. Call
    /// [`Self::start`] or [`Self::refresh`] to fill it in.
    pub fn waiting(config: &Config, default_folder: PathBuf) -> Self {
        let (send, receive) = mpsc::channel();
        let page = BiosPage {
            folder: path(config, FOLDER)
                .unwrap_or(&default_folder)
                .display()
                .to_string(),
            folder_overridden: path(config, FOLDER).is_some(),
            scan: Some(BiosScan::default()),
            ..BiosPage::default()
        };
        Self {
            page,
            default_folder,
            background: None,
            waiting: Waiting::new(),
            ngcd_status: None,
            ngcd_requests: 0,
            notice: None,
            pcfx_rejection: None,
            send,
            receive,
            pending: None,
        }
    }

    /// Fill the page in on a worker, now and after each change. `wake` runs
    /// when [`Self::poll`] has something new. `cache` is the file that keeps
    /// the identities of the firmware files between two starts.
    pub fn start(&mut self, config: &Config, wake: Wake, cache: Option<PathBuf>) {
        self.background = Some(Background::new(wake, cache));
        self.rescan(config);
    }

    pub fn refresh(&mut self, config: &Config, default_folder: PathBuf) {
        self.default_folder = default_folder;
        self.rescan(config);
    }

    /// [`Self::refresh`] for a player who chose the folder or asked for a
    /// check: what earlier checks learned of these files does not count.
    pub fn check_again(&mut self, config: &Config, default_folder: PathBuf) {
        self.default_folder = default_folder;
        self.forget_identities(config);
        self.rescan(config);
    }

    /// Forget the BIOS folder and the files chosen outside it.
    fn forget_identities(&self, config: &Config) {
        identity::forget(path(config, FOLDER).unwrap_or(&self.default_folder));
        for file in config.bios.keys().filter_map(|key| path(config, key)) {
            identity::forget(file);
        }
    }

    /// Keep for the next start what the launches of this one learned.
    pub fn save_identities(&self) {
        if let Some(background) = &self.background {
            background.save();
        }
    }

    fn rescan(&mut self, config: &Config) {
        self.ngcd_status = None;
        self.pcfx_rejection = None;
        self.notice = None;
        self.page.note = None;
        if !self.request_page(config) {
            self.page = snapshot(config, &self.default_folder);
        }
    }

    /// Ask the worker for the page. `false` if there is none.
    fn request_page(&mut self, config: &Config) -> bool {
        let Some(background) = &self.background else {
            return false;
        };
        background.scan(config, &self.default_folder);
        let folder = path(config, FOLDER);
        self.page.folder_overridden = folder.is_some();
        self.page.folder = folder.unwrap_or(&self.default_folder).display().to_string();
        self.page.scan.get_or_insert_default();
        true
    }

    pub(crate) fn refresh_channelf(&mut self, config: &Config) {
        if self.request_page(config) {
            return;
        }
        let slots = &top_content::firmware::channelf::SLOTS;
        let directory = path(config, FOLDER).unwrap_or(&self.default_folder);
        let folder = Folder::scan_for(directory, slots).unwrap_or_default();
        self.replace_rows(slot_rows(config, &folder, slots));
    }

    pub(crate) fn refresh_tdo(&mut self, config: &Config) {
        if self.request_page(config) {
            return;
        }
        let directory = path(config, FOLDER).unwrap_or(&self.default_folder);
        self.replace_rows(tdo::bios_rows(config, directory));
    }

    pub(crate) fn refresh_pcfx(&mut self, config: &Config) {
        if self.request_page(config) {
            self.localize_pcfx_rejection();
            return;
        }
        let directory = path(config, FOLDER).unwrap_or(&self.default_folder);
        self.replace_rows(pcfx::bios_rows(config, directory));
        self.localize_pcfx_rejection();
    }

    fn localize_pcfx_rejection(&mut self) {
        if let Some((file, reason)) = &self.pcfx_rejection {
            self.page.note = Some(top_i18n::t!(
                "pcfx-bios-rejected",
                file = file.as_str(),
                reason = reason.text(&top_i18n::active())
            ));
        }
    }

    fn replace_rows(&mut self, rows: impl IntoIterator<Item = BiosRow>) {
        for row in rows {
            if let Some(existing) = self
                .page
                .rows
                .iter_mut()
                .find(|existing| existing.key == row.key)
            {
                *existing = row;
            }
        }
    }

    pub fn invalidate_ngcd_status(&mut self) {
        self.ngcd_status = None;
    }

    /// What a Neo Geo CD game starts with, or `None` while that is looked up.
    pub fn ngcd_status(
        &mut self,
        config: &Config,
        game: &str,
        save_dir: &Path,
    ) -> Option<&ngcd::ProfileStatus> {
        let options = ngcd::profile_options(config, game);
        if self
            .ngcd_status
            .as_ref()
            .is_none_or(|status| status.options != options || status.save_dir != save_dir)
        {
            let directory = path(config, FOLDER).unwrap_or(&self.default_folder);
            self.ngcd_requests += 1;
            let number = self.ngcd_requests;
            let status = if let Some(background) = &self.background {
                background.ngcd_status(number, config, game, directory, save_dir);
                None
            } else {
                Some(ngcd::profile_status(config, game, directory, save_dir))
            };
            self.ngcd_status = Some(NgcdStatus {
                options,
                save_dir: save_dir.to_path_buf(),
                number,
                status,
            });
        }
        self.ngcd_status.as_ref()?.status.as_ref()
    }

    /// Take what the worker found. Returns whether something is new.
    fn receive_updates(&mut self, locale: &top_i18n::LocaleSnapshot) -> bool {
        let mut changed = false;
        let failed = || locale.format("settings-bios-check-failed", None);
        while let Some(update) = self.background.as_ref().and_then(Background::poll) {
            changed = true;
            match update {
                Update::Page(_, None) => {
                    self.page.scan = None;
                    self.page.note = Some(self.notice.clone().unwrap_or_else(failed));
                    for (key, status) in std::mem::take(&mut self.waiting) {
                        let mut rows = self.page.rows.iter_mut();
                        if let Some(row) = rows.find(|row| row.key == key && row.status == status) {
                            row.status = locale.format("settings-bios-row-unchecked", None);
                        }
                    }
                }
                Update::Page(_, Some((page, waiting))) => {
                    self.page = page;
                    self.waiting = waiting;
                    if let Some(notice) = &self.notice {
                        self.page.note = Some(notice.clone());
                    }
                    let () = top_i18n::with_locale(locale, || self.localize_pcfx_rejection());
                }
                Update::Ngcd(number, answer) => {
                    if let Some(status) = &mut self.ngcd_status
                        && status.number == number
                    {
                        status.status =
                            Some(answer.unwrap_or_else(|| ngcd::ProfileStatus::unknown(failed())));
                    }
                }
            }
        }
        changed
    }

    pub fn edit(&mut self, edit: BiosEdit, config: &mut ConfigFile) -> io::Result<()> {
        match edit {
            BiosEdit::BrowseFolder => self.pending = Some(Picker::Folder),
            BiosEdit::ClearFolder => self.store(config, FOLDER, None)?,
            BiosEdit::UseBuiltinTmss => {
                let choice = toml::Table::from_iter([("builtin".into(), true.into())]);
                self.store(config, Slot::Tmss.key(), Some(choice.into()))?;
            }
            BiosEdit::Rescan => {
                self.check_again(&config.settings, self.default_folder.clone());
            }
            BiosEdit::BrowseFile(key) => {
                self.pending = slot(key)
                    .map(Picker::Slot)
                    .or_else(|| {
                        SMS_BIOS_BOARDS
                            .into_iter()
                            .find(|board| board.bios_filename() == Some(key))
                            .map(Picker::Sms)
                    })
                    .or_else(|| ngcd::Slot::from_key(key).map(Picker::Ngcd))
                    .or_else(|| tdo::Slot::from_key(key).map(Picker::Tdo))
                    .or_else(|| jag::Slot::from_key(key).map(Picker::Jag))
                    .or_else(|| pcfx_board(key).map(Picker::Pcfx))
                    .or_else(|| PacSlot::from_key(key).map(Picker::Pac))
                    .or_else(|| (key == a2600::BIOS_KEY).then_some(Picker::Supercharger))
                    .or_else(|| gb::bios_role(key).map(Picker::GameBoy))
                    .or_else(|| ngp::bios_role(key).map(Picker::Pocket))
                    .or_else(|| neogeo::bios_role(key).map(Picker::NeoGeo))
                    .or_else(|| pcecd::Card::from_key(key).map(Picker::PceCard))
                    .or_else(|| (key == pceld::BIOS).then_some(Picker::NecPac))
                    .or_else(|| ChipRom::from_key(key).map(Picker::SnesChip));
            }
            BiosEdit::DirectBoot(key) => self.store(config, key, Some(false.into()))?,
            BiosEdit::UseOpenGb(key) => {
                let choice = toml::Table::from_iter([("open".into(), true.into())]);
                self.store(config, key, Some(choice.into()))?;
            }
            BiosEdit::UseFolder(key) => self.store(config, key, None)?,
            BiosEdit::ChooseCandidate(key, path) => {
                if let Some(slot) = slot(key) {
                    self.choose(config, Picker::Slot(slot), &path)?;
                } else if let Some(slot) = PacSlot::from_key(key) {
                    self.choose(config, Picker::Pac(slot), &path)?;
                }
            }
        }
        Ok(())
    }

    pub fn show_picker(&mut self, window: &Window) -> io::Result<()> {
        let Some(picker) = self.pending.take() else {
            return Ok(());
        };
        let send = self.send.clone();
        let finished = move |result| {
            let _ = send.send((picker, result));
        };
        match picker {
            Picker::Folder => choose_folder(window, finished),
            Picker::Slot(_)
            | Picker::Sms(_)
            | Picker::Ngcd(_)
            | Picker::Tdo(_)
            | Picker::Jag(_)
            | Picker::Pcfx(_)
            | Picker::Pac(_)
            | Picker::Supercharger
            | Picker::GameBoy(_)
            | Picker::Pocket(_)
            | Picker::NeoGeo(_)
            | Picker::PceCard(_)
            | Picker::NecPac
            | Picker::SnesChip(_) => {
                choose_firmware(window, finished)?;
            }
        }
        Ok(())
    }

    pub fn poll(
        &mut self,
        config: &mut ConfigFile,
        locale: &top_i18n::LocaleSnapshot,
    ) -> io::Result<bool> {
        let updated = self.receive_updates(locale);
        let Ok((picker, choice)) = self.receive.try_recv() else {
            return Ok(updated);
        };
        if let Some(path) = choice? {
            top_i18n::with_locale(locale, || self.choose(config, picker, &path))?;
        }
        Ok(true)
    }

    fn choose(&mut self, config: &mut ConfigFile, picker: Picker, path: &Path) -> io::Result<()> {
        let key = match picker {
            Picker::Folder => FOLDER,
            Picker::Slot(slot) => slot.key(),
            Picker::Sms(board) => board.bios_filename().expect("SMS firmware slot"),
            Picker::Ngcd(slot) => slot.key(),
            Picker::Tdo(slot) => slot.key(),
            Picker::Jag(slot) => slot.key(),
            Picker::Pcfx(PcfxBoard::Console) => pcfx::BIOS,
            Picker::Pcfx(PcfxBoard::Fxga) => pcfx::FXGA_BIOS,
            Picker::Pac(slot) => slot.key(),
            Picker::Supercharger => a2600::BIOS_KEY,
            Picker::GameBoy(role) => role.id(),
            Picker::Pocket(role) => ngp::bios_key(role),
            Picker::NeoGeo(role) => neogeo::bios_key(role),
            Picker::PceCard(card) => card.key(),
            Picker::NecPac => pceld::BIOS,
            Picker::SnesChip(chip) => chip.key(),
        };
        let result = match picker {
            Picker::Folder => fs::read_dir(path).map(|_| ()),
            Picker::Slot(slot) => slot
                .inspect(path)
                .and_then(|dump| dump.check_cd_supported()),
            Picker::Sms(board) => read_sms_bios(board, path).map(|_| ()),
            Picker::Ngcd(slot) => slot.inspect(path).map(|_| ()),
            Picker::Tdo(slot) => slot.inspect(path),
            Picker::Jag(slot) => slot.inspect(path),
            Picker::Pcfx(board) => {
                if let Err(reason) = pcfx::inspect(path, board) {
                    self.notice = None;
                    self.pcfx_rejection = Some((images::label(path), reason));
                    self.localize_pcfx_rejection();
                    return Ok(());
                }
                Ok(())
            }
            Picker::Pac(slot) => {
                top_runtime::firmware::inspect_sega_pac_bios(path, slot.0).map(|_| ())
            }
            Picker::Supercharger => a2600::inspect_bios(path),
            Picker::GameBoy(role) => gb::inspect_bios(role, path),
            Picker::Pocket(role) => ngp::inspect_bios(role, path),
            Picker::NeoGeo(role) => neogeo::inspect_bios(role, path),
            Picker::PceCard(card) => pcecd::inspect_bios(card, path),
            Picker::NecPac => pceld::inspect_bios(path),
            Picker::SnesChip(chip) => snes::inspect_chip(chip, path),
        };
        let value = result.and_then(|()| {
            path.to_str()
                .ok_or_else(|| io::Error::other("This path cannot be saved as text."))
        });
        match value {
            Ok(value) => self.store(config, key, Some(value.into())),
            Err(error) => {
                self.pcfx_rejection = None;
                let notice = format!("Could not use {}. {error}", path.display());
                self.page.note = Some(notice.clone());
                self.notice = Some(notice);
                Ok(())
            }
        }
    }

    fn store(
        &mut self,
        config: &mut ConfigFile,
        key: &str,
        value: Option<toml::Value>,
    ) -> io::Result<()> {
        let previous = config.settings.bios.clone();
        if let Some(value) = value {
            config.settings.bios.insert(key.to_owned(), value);
        } else {
            config.settings.bios.remove(key);
        }
        let saved = config.save_preserving_defaults();
        if saved.is_err() {
            config.settings.bios = previous;
        } else if self.background.is_some()
            || key == FOLDER
            || key == a2600::BIOS_KEY
            || gb::bios_role(key).is_some()
            || ngp::bios_role(key).is_some()
            || neogeo::bios_role(key).is_some()
            || pcecd::Card::from_key(key).is_some()
            || key == pceld::BIOS
            || ngcd::Slot::from_key(key).is_some()
            || tdo::Slot::from_key(key).is_some()
            || jag::Slot::from_key(key).is_some()
            || pcfx_board(key).is_some()
            || ChipRom::from_key(key).is_some()
        {
            if key == FOLDER {
                self.forget_identities(&config.settings);
            }
            self.rescan(&config.settings);
        } else if let Some(slot) = PacSlot::from_key(key) {
            let folder = Folder::scan_for(
                path(&config.settings, FOLDER).unwrap_or(&self.default_folder),
                &CD_REGIONS.map(Slot::for_cd),
            )
            .unwrap_or_default();
            if let Some(row) = self.page.rows.iter_mut().find(|row| row.key == key) {
                *row = slot.row(&config.settings, &folder);
            }
        } else if let Some(board) = SMS_BIOS_BOARDS
            .into_iter()
            .find(|board| board.bios_filename() == Some(key))
        {
            if let Some(row) = self.page.rows.iter_mut().find(|row| row.key == key) {
                *row = sms_row(board, &config.settings, &self.default_folder);
            }
        } else {
            self.pcfx_rejection = None;
            self.notice = None;
            let cached_sms_rows = self.page.rows.split_off(Slot::ALL.len());
            self.page = page_with_sms_rows(&config.settings, &self.default_folder, cached_sms_rows);
        }
        saved
    }
}

#[derive(Clone, Copy)]
pub(crate) struct PacSlot(pub top_session::CdRegion);

impl PacSlot {
    const ALL: [Self; 2] = [
        Self(top_session::CdRegion::Usa),
        Self(top_session::CdRegion::Japan),
    ];

    fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|slot| slot.key() == key)
    }

    fn key(self) -> &'static str {
        if self.0 == top_session::CdRegion::Japan {
            "pac_jp"
        } else {
            "pac_us"
        }
    }

    fn label(self) -> &'static str {
        if self.0 == top_session::CdRegion::Japan {
            "Sega PAC BIOS · Japan"
        } else {
            "Sega PAC BIOS · USA"
        }
    }

    pub(crate) fn resolve(self, config: &Config, dir: &Path) -> io::Result<PathBuf> {
        path(config, self.key())
            .map(Path::to_owned)
            .or_else(|| {
                let slots = CD_REGIONS.map(Slot::for_cd);
                Folder::scan_until(dir, &slots, |folder| {
                    folder.detected_sega_pac(self.0).is_some()
                })
                .ok()?
                .detected_sega_pac(self.0)
                .map(|dump| dump.path.clone())
            })
            .ok_or_else(|| io::Error::other(format!("Choose {} in Settings → BIOS.", self.label())))
    }

    fn row(self, config: &Config, folder: &Folder) -> BiosRow {
        let picked = path(config, self.key());
        let auto = folder.detected_sega_pac(self.0);
        let selected = picked.or_else(|| auto.map(|dump| dump.path.as_path()));
        let mut row = BiosRow {
            key: self.key(),
            label: self.label(),
            status: "Missing · Needed to run Mega LD.".into(),
            detail: "Used by LaserActive with the Sega PAC.".into(),
            overridden: picked.is_some(),
            warning: false,
            alternative_boot: None,
            candidates: folder
                .sega_pac_candidates(self.0)
                .filter(|dump| Some(dump.path.as_path()) != selected)
                .map(|dump| (dump.path.clone(), file_label(dump)))
                .collect(),
        };
        let report = |dump: &Dump| {
            format!(
                "{} · Verified: {}",
                file_label(dump),
                dump.revision().unwrap_or("Sega PAC")
            )
        };
        if let Some(path) = picked {
            match top_runtime::firmware::inspect_sega_pac_bios(path, self.0) {
                Ok(dump) => row.status = report(&dump),
                Err(error) => {
                    row.status = format!("Unavailable · {} · {error}", path.display());
                    row.warning = true;
                }
            }
        } else if let Some(dump) = auto {
            row.status = report(dump);
        }
        row
    }
}

fn slot(key: &str) -> Option<Slot> {
    Slot::ALL.iter().copied().find(|slot| slot.key() == key)
}

pub(crate) fn bios_row_belongs_to(system: top_ui::game_list::System, key: &str) -> bool {
    use top_content::firmware::gb::Role;
    use top_ui::game_list::System;
    match system {
        System::MegaDrive => matches!(slot(key), Some(Slot::Tmss | Slot::Svp)),
        System::MegaCd => matches!(
            slot(key),
            Some(Slot::CdUsa | Slot::CdEurope | Slot::CdJapan)
        ),
        System::S32x => matches!(
            slot(key),
            Some(Slot::Mars68k | Slot::MarsMaster | Slot::MarsSlave)
        ),
        System::X32Cd => matches!(
            slot(key),
            Some(
                Slot::Mars68k
                    | Slot::MarsMaster
                    | Slot::MarsSlave
                    | Slot::CdUsa
                    | Slot::CdEurope
                    | Slot::CdJapan
            )
        ),
        System::MegaLd => PacSlot::from_key(key).is_some(),
        System::MasterSystem => [
            SmsBoard::Sms1ExportNtsc,
            SmsBoard::Sms2ExportNtsc,
            SmsBoard::SmsJapanNtsc,
        ]
        .iter()
        .any(|board| board.bios_filename() == Some(key)),
        System::GameGear => SmsBoard::GameGear3155378Ntsc.bios_filename() == Some(key),
        // HuCards need no firmware.
        System::Sc3000
        | System::Sg1000
        | System::All
        | System::Nes
        | System::PcEngine
        | System::SuperGrafx
        | System::Odyssey => false,
        System::GameBoy => {
            key == Slot::SgbBios.key()
                || key == Slot::Sgb2Bios.key()
                || matches!(
                    gb::bios_role(key),
                    Some(Role::Dmg | Role::Mgb | Role::Dmg0 | Role::Sgb | Role::Sgb2)
                )
        }
        System::GameBoyColor => {
            key == Slot::SgbBios.key()
                || key == Slot::Sgb2Bios.key()
                || matches!(
                    gb::bios_role(key),
                    Some(Role::Cgb | Role::Agb | Role::Cgb0 | Role::Sgb | Role::Sgb2)
                )
        }
        System::NeoGeo => neogeo::bios_role(key).is_some(),
        System::NeoGeoCd => ngcd::Slot::from_key(key).is_some(),
        System::Tdo => tdo::Slot::from_key(key).is_some(),
        System::Pcfx => pcfx_board(key).is_some(),
        System::Atari2600 => key == a2600::BIOS_KEY,
        System::Atari7800 => [Slot::A7800NtscBios, Slot::A7800PalBios, Slot::A7800HscRom]
            .into_iter()
            .any(|slot| key == slot.key()),
        System::Atari5200 => key == Slot::A5200Stock.key(),
        System::Atari8Bit => [
            Slot::A8XegsOs,
            Slot::A8Basic,
            Slot::A8XegsGame,
            Slot::A8XegsCombined,
        ]
        .into_iter()
        .any(|slot| key == slot.key()),
        System::Lynx => key == Slot::LynxBoot.key(),
        System::Jaguar => jag::Slot::from_key(key).is_some_and(jag::Slot::cartridge),
        System::JaguarCd => jag::Slot::from_key(key).is_some_and(jag::Slot::disc),
        System::PcEngineLd => key == pceld::BIOS,
        System::GameBoyAdvance => key == Slot::GbaBios.key(),
        System::PcEngineCd => pcecd::Card::from_key(key).is_some(),
        System::Snes => {
            key == Slot::SnesIpl.key()
                || key == Slot::SgbBios.key()
                || key == Slot::Sgb2Bios.key()
                || ChipRom::from_key(key).is_some()
        }
        System::Fds => key == Slot::FdsBios.key(),
        System::NeoGeoPocket => ngp::bios_role(key) == Some(top_content::firmware::ngp::Role::Ngp),
        System::NeoGeoPocketColor => {
            ngp::bios_role(key) == Some(top_content::firmware::ngp::Role::Ngpc)
        }
        // A slot's key starts with the key of its family.
        _ => system.family().is_some_and(|family| {
            key.strip_prefix(family.key())
                .is_some_and(|rest| rest.starts_with('-'))
        }),
    }
}

/// The rows of one system, without a player's settings.
#[cfg(test)]
pub(crate) fn scoped_page(full: &BiosPage, system: top_ui::game_list::System) -> BiosPage {
    filtered(full, |key| bios_row_belongs_to(system, key))
}

/// The page as the player sees it, of one system or of all. The ROMs of an
/// optional module are left out while no game has the module.
pub(crate) fn shown_page(
    full: &BiosPage,
    system: Option<top_ui::game_list::System>,
    config: &Config,
) -> BiosPage {
    let unused = crate::family::unused_firmware(config);
    filtered(full, |key| {
        system.is_none_or(|system| bios_row_belongs_to(system, key))
            && !unused.iter().any(|slot| slot.key() == key)
    })
}

fn filtered(full: &BiosPage, keep: impl Fn(&str) -> bool) -> BiosPage {
    BiosPage {
        folder: full.folder.clone(),
        folder_overridden: full.folder_overridden,
        note: full.note.clone(),
        scan: full.scan.clone(),
        rows: full
            .rows
            .iter()
            .filter(|row| keep(row.key))
            .map(|row| BiosRow {
                key: row.key,
                label: row.label,
                status: row.status.clone(),
                detail: row.detail.clone(),
                overridden: row.overridden,
                warning: row.warning,
                alternative_boot: row.alternative_boot,
                candidates: row.candidates.clone(),
            })
            .collect(),
        images: full
            .images
            .iter()
            .filter(|images| keep(images.slot))
            .cloned()
            .collect(),
    }
}

#[allow(clippy::too_many_lines)] // One row for each slot.
pub(crate) fn slot_label(slot: Slot) -> (&'static str, &'static str) {
    match slot {
        Slot::Tmss => (
            "Mega Drive TMSS boot ROM",
            "Used when TMSS firmware is enabled.",
        ),
        Slot::Mars68k => ("32X 68000 BIOS", "Needed to run 32X games."),
        Slot::MarsMaster => ("32X Master SH-2", "Needed to run 32X games."),
        Slot::MarsSlave => ("32X Slave SH-2", "Needed to run 32X games."),
        Slot::CdUsa => ("Mega CD BIOS · USA", "Needed to run USA Mega CD games."),
        Slot::CdEurope => (
            "Mega CD BIOS · Europe",
            "Needed to run European Mega CD games.",
        ),
        Slot::CdJapan => (
            "Mega CD BIOS · Japan",
            "Needed to run Japanese Mega CD games.",
        ),
        Slot::Svp => ("SVP internal ROM", "Virtua Racing can run without it."),
        Slot::A5200Stock => (
            "Atari 5200 stock BIOS",
            "Required for Stock BIOS mode and integrity claims.",
        ),
        Slot::A5200Open => ("Atari 5200 open BIOS", "Built-in Atari 5200 monitor."),
        Slot::A8XegsOs => ("Atari XEGS OS", "Verified 16 KiB XEGS OS ROM."),
        Slot::A8Basic => ("Atari BASIC", "Verified 8 KiB BASIC ROM."),
        Slot::A8XegsGame => ("Atari XEGS built-in game", "Verified 8 KiB game ROM."),
        Slot::A8XegsCombined => (
            "Atari XEGS combined firmware",
            "Verified 32 KiB ROM containing the game, BASIC and OS.",
        ),
        Slot::ColecoBios => ("ColecoVision BIOS (60 Hz)", "For the 60 Hz console (NTSC)."),
        Slot::ColecoPalBios => ("ColecoVision BIOS (50 Hz)", "For the 50 Hz console (PAL)."),
        Slot::LynxBoot => (
            "Atari Lynx boot ROM",
            "Required for stock Atari Lynx cartridges.",
        ),
        Slot::GamecomInternal => ("Game.com internal ROM", "Needed to run Game.com games."),
        Slot::GamecomSystem => ("Game.com system ROM", "Needed to run Game.com games."),
        Slot::Odyssey2Firmware => (
            "Odyssey² / Videopac G7000 firmware",
            "Required 1,024-byte processor ROM of the Odyssey², the Videopac G7000 and the Brazilian Odyssey.",
        ),
        Slot::C52Firmware => (
            "Videopac C52 firmware",
            "Required 1,024-byte processor ROM of the Philips C52.",
        ),
        Slot::G7400Firmware => (
            "Videopac+ G7400 firmware",
            "Required 1,024-byte processor ROM of the Philips Videopac+ G7400.",
        ),
        Slot::JopacFirmware => (
            "Jopac JO7400 firmware",
            "Required 1,024-byte processor ROM of the Brandt Jopac JO7400.",
        ),
        Slot::TvboyCharacters => (
            "TV Boy MC6847 character mask",
            "Every TV Boy cartridge requires the 280-byte MC6847 character mask.",
        ),
        Slot::Odyssey2Characters => (
            "Odyssey² / Videopac character ROM",
            "Required 512-byte character ROM of the video chip, for every Odyssey² and Videopac.",
        ),
        Slot::Ef9341Characters => (
            "Videopac+ EF9341 character ROM",
            "The G7400 and Jopac also need this 2,560-byte character table reconstructed from the data sheet.",
        ),
        Slot::VoiceInternal => (
            "The Voice speech processor ROM",
            "Needed while The Voice is plugged into the Odyssey²: 2,048 bytes inside its speech processor.",
        ),
        Slot::VoiceSpeech => (
            "The Voice speech ROM",
            "Needed while The Voice is plugged into the Odyssey²: its 16,384 bytes of speech data.",
        ),
        Slot::IntvExec => (
            "Intellivision Executive ROM",
            "Needed to run games on the Intellivision.",
        ),
        Slot::IntvSearsExec => (
            "Sears Executive ROM",
            "Needed to run games on the Sears Super Video Arcade.",
        ),
        Slot::IntvTwoExec => (
            "Intellivision II Executive ROM",
            "Needed to run games on the Intellivision II.",
        ),
        Slot::IntvGrom => (
            "Intellivision graphics ROM",
            "Needed to run games on every Intellivision model.",
        ),
        Slot::IntvSpeech => (
            "Intellivoice speech ROM",
            "The 2,048-byte ROM inside the SP0256-012 speech processor.",
        ),
        Slot::PsxJapan => (
            "PlayStation BIOS · Japan",
            "Needed to run Japanese PlayStation discs.",
        ),
        Slot::PsxAmerica => (
            "PlayStation BIOS · North America",
            "Needed to run North American PlayStation discs.",
        ),
        Slot::PsxEurope => (
            "PlayStation BIOS · Europe",
            "Needed to run European PlayStation discs.",
        ),
        Slot::ChannelfFirst => (
            "Channel F first firmware ROM",
            "Needed to run Channel F games. SL31253 or SL90025.",
        ),
        Slot::ChannelfSecond => (
            "Channel F second firmware ROM",
            "Needed to run Channel F games. SL31254.",
        ),
        Slot::N64PifNtsc => (
            "Nintendo 64 boot ROM, NTSC",
            "Optional for most games of Japan and North America. Some start only with it.",
        ),
        Slot::N64PifPal => (
            "Nintendo 64 boot ROM, PAL",
            "Optional for most games of Europe and Australia. Some start only with it.",
        ),
        Slot::N64PifMpal => (
            "Nintendo 64 boot ROM, PAL-M",
            "Optional for most games of Brazil. Some start only with it.",
        ),
        Slot::SaturnJapan => (
            "Saturn boot ROM · Japan",
            "The 512 KiB boot ROM of the Japanese Sega Saturn.",
        ),
        Slot::SaturnOverseas => (
            "Saturn boot ROM · North America and Europe",
            "The 512 KiB boot ROM shared by North America and Europe.",
        ),
        Slot::DcBoot => (
            "Dreamcast boot ROM",
            "Needed to run Sega Dreamcast discs (2 MiB, revision 1.01d).",
        ),
        Slot::PyutaJr => (
            "Pyūta Jr. system ROM",
            "The 16 KiB system ROM is required with or without a cartridge.",
        ),
        Slot::GbaBios => (
            "Game Boy Advance BIOS",
            "Optional 16 KiB dump of the Game Boy Advance BIOS. The built-in open BIOS is used by default.",
        ),
        Slot::SnesIpl => (
            "SNES stock S-SMP IPL ROM",
            "Optional 64-byte Sony S-SMP IPL dump (snes-smp-ipl). Built-in open IPL is used by default; Stock IPL is required for Hardcore, Ranked, and Verify.",
        ),
        Slot::SgbBios => (
            "Super Game Boy (SGB) SNES program BIOS",
            "Optional 262,144-byte SGB1 SNES program ROM (snes-sgb-bios, v1.0/v1.1/v1.2). Needed only when launching a Game Boy game on Super Game Boy.",
        ),
        Slot::Sgb2Bios => (
            "Super Game Boy 2 (SGB2) SNES program BIOS",
            "Optional 524,288-byte SGB2 SNES program ROM (snes-sgb2-bios, v1.0). Needed only when launching a Game Boy game on Super Game Boy 2.",
        ),
        Slot::A7800NtscBios => ("Atari 7800 NTSC BIOS", "Required for NTSC Atari 7800 boot."),
        Slot::A7800PalBios => ("Atari 7800 PAL BIOS", "Required for PAL Atari 7800 boot."),
        Slot::A7800HscRom => (
            "Atari 7800 High Score Cartridge ROM",
            "Required for the stand-alone High Score Cartridge. Optional for XM.",
        ),
        Slot::FdsBios => (
            "Famicom Disk System BIOS",
            "Required 8,192-byte RP2C33 BIOS ROM (fds-bios).",
        ),
    }
}

fn name(path: &Path) -> String {
    images::label(path)
}

fn file_label(dump: &Dump) -> String {
    format!("{} · {} bytes", name(&dump.path), dump.size)
}

#[cfg(test)]
pub(crate) fn page(config: &Config, default_folder: &Path) -> BiosPage {
    snapshot(config, default_folder)
}

fn snapshot(config: &Config, default_folder: &Path) -> BiosPage {
    let mut page = page_with_sms_rows(
        config,
        default_folder,
        SMS_BIOS_BOARDS
            .into_iter()
            .map(|board| sms_row(board, config, default_folder)),
    );
    let directory = path(config, FOLDER).unwrap_or(default_folder);
    page.rows
        .extend(ngcd::Inventory::scan(directory).rows(config));
    page.rows.extend(tdo::bios_rows(config, directory));
    page.rows.extend(jag::bios_rows(config, directory));
    page.rows.extend(pcfx::bios_rows(config, directory));
    page.rows.push(a2600::bios_row(config, directory));
    page.rows.extend(gb::bios_rows(config, directory));
    page.rows.extend(ngp::bios_rows(config, directory));
    page.rows.extend(neogeo::bios_rows(config, directory));
    page.rows.extend(pcecd::bios_rows(config, directory));
    page.rows.push(pceld::bios_row(config, directory));
    page.rows.extend(snes::bios_rows(config, directory));
    page
}

fn page_with_sms_rows(
    config: &Config,
    default_folder: &Path,
    sms_rows: impl IntoIterator<Item = BiosRow>,
) -> BiosPage {
    let dir = path(config, FOLDER).unwrap_or(default_folder);
    let (folder, folder_error) = match Folder::scan(dir) {
        Ok(folder) => (folder, None),
        Err(error) => (
            Folder::default(),
            Some(format!("Could not scan the BIOS folder. {error}")),
        ),
    };
    let mut rows = slot_rows(config, &folder, Slot::ALL);
    // Keep the remaining rows intact when editing an ordinary firmware slot.
    rows.extend(sms_rows);
    if !rows.iter().any(|row| PacSlot::from_key(row.key).is_some()) {
        rows.extend(PacSlot::ALL.map(|slot| slot.row(config, &folder)));
    }
    BiosPage {
        folder: dir.display().to_string(),
        folder_overridden: path(config, FOLDER).is_some(),
        note: folder_error,
        scan: None,
        rows,
        images: CD_REGIONS
            .map(|region| cd_images(config, &folder, region))
            .into(),
    }
}

#[allow(clippy::too_many_lines)] // Build the BIOS rows in slot order.
fn slot_rows(config: &Config, folder: &Folder, slots: &[Slot]) -> Vec<BiosRow> {
    let channel_f = top_runtime::family::channelf::model(
        config
            .options
            .get(top_runtime::family::channelf::MODEL_KEY)
            .map(String::as_str),
    );
    slots
        .iter()
        .copied()
        .map(|slot| {
            let (label, detail) = slot_label(slot);
            let detail = match slot {
                Slot::TvboyCharacters => Cow::Owned(t!("settings-bios-detail-tvboy-characters")),
                Slot::ChannelfFirst => Cow::Owned(t!("settings-bios-detail-channelf-1")),
                Slot::ChannelfSecond => Cow::Owned(t!("settings-bios-detail-channelf-2")),
                Slot::ColecoBios => Cow::Owned(top_i18n::t!("settings-bios-detail-coleco-bios")),
                Slot::ColecoPalBios => {
                    Cow::Owned(top_i18n::t!("settings-bios-detail-coleco-pal-bios"))
                }
                Slot::A5200Stock => {
                    Cow::Owned(top_i18n::t!("settings-bios-detail-a5200-stock-bios"))
                }
                Slot::A8XegsOs => Cow::Owned(top_i18n::t!("settings-bios-detail-a8-os-16k")),
                Slot::A8Basic => Cow::Owned(top_i18n::t!("settings-bios-detail-a8-basic")),
                Slot::A8XegsGame => Cow::Owned(top_i18n::t!("settings-bios-detail-a8-xegs-game")),
                Slot::A8XegsCombined => {
                    Cow::Owned(top_i18n::t!("settings-bios-detail-a8-xegs-combined"))
                }
                Slot::IntvSpeech => Cow::Owned(top_i18n::t!("settings-bios-detail-intv-speech")),
                Slot::PyutaJr => Cow::Owned(t!("settings-bios-detail-pyuta-jr")),
                Slot::SaturnJapan => Cow::Owned(t!("settings-bios-detail-saturn-japan")),
                Slot::SaturnOverseas => Cow::Owned(t!("settings-bios-detail-saturn-overseas")),
                _ => Cow::Borrowed(detail),
            };
            let key = slot.key();
            let mut row = BiosRow {
                key,
                label,
                status: format!("Missing · {detail}"),
                detail: detail.as_ref().into(),
                overridden: config.bios.contains_key(key),
                warning: false,
                alternative_boot: None,
                candidates: Vec::new(),
            };
            if slot == Slot::Tmss && builtin_tmss(config) {
                row.status = OPEN_BOOT.into();
                return row;
            }
            let picked = path(config, key);
            let inspected = picked.map(|path| slot.inspect(path));
            let compatible = |candidate: &Dump| {
                slot != Slot::ChannelfFirst
                    || top_content::firmware::channelf::accepted(channel_f, slot)
                        .any(|image| image.sha1 == candidate.sha1)
            };
            let dump = match &inspected {
                Some(Ok(dump)) => Some(dump),
                Some(Err(error)) => {
                    // The file can be anywhere, so its name alone does not find it.
                    let file = picked.unwrap_or(Path::new("")).display();
                    row.status = format!("Unavailable · {file} · {error}");
                    row.warning = true;
                    None
                }
                None if slot == Slot::ChannelfFirst => {
                    top_content::firmware::channelf::detected(folder, channel_f, slot)
                }
                None => folder.detected(slot),
            };
            if let Some(dump) = dump {
                if !compatible(dump) {
                    row.status = t!("settings-bios-channelf-system2");
                    row.warning = true;
                } else if let Err(error) = dump.check_cd_supported() {
                    row.status = format!("Unavailable · {} · {error}", dump.path.display());
                    row.warning = true;
                } else {
                    let identity = dump
                        .revision()
                        .map_or_else(|| "Unknown dump".into(), |rev| format!("Verified: {rev}"));
                    row.status = format!("{} · {identity}", file_label(dump));
                    row.detail = format!("{detail} {}", dump.path.display());
                    row.warning = dump.revision().is_none();
                }
            }
            if CD_REGIONS.map(Slot::for_cd).contains(&slot) {
                // `BiosPage::images` lists these.
                if inspected.is_none() && dump.is_none() && folder.candidates(slot).next().is_some()
                {
                    row.status = t!("md-bios-choose");
                    row.warning = true;
                }
                return row;
            }
            row.candidates = folder
                .candidates(slot)
                .filter(|candidate| compatible(candidate))
                .filter(|candidate| dump.is_none_or(|current| candidate.path != current.path))
                .map(|dump| {
                    (
                        dump.path.clone(),
                        dump.revision().map_or_else(
                            || file_label(dump),
                            |revision| format!("{} · {revision}", file_label(dump)),
                        ),
                    )
                })
                .collect();
            if inspected.is_none() {
                if slot == Slot::ChannelfFirst
                    && dump.is_none()
                    && folder.candidates(slot).next().is_some()
                {
                    row.status = t!("settings-bios-channelf-system2");
                    row.warning = true;
                } else if slot == Slot::Tmss && dump.is_none() {
                    row.status = OPEN_BOOT.into();
                } else if slot == Slot::GbaBios && dump.is_none() {
                    row.status = "Built-in open BIOS (default) · Stock BIOS absent".into();
                } else if slot == Slot::SnesIpl && dump.is_none() {
                    row.status = "Built-in open IPL (default) · Stock IPL absent".into();
                } else if slot == Slot::SgbBios && dump.is_none() {
                    row.status =
                        "Optional · Needed only when launching a Game Boy game on Super Game Boy"
                            .into();
                } else if slot == Slot::Sgb2Bios && dump.is_none() {
                    row.status =
                        "Optional · Needed only when launching a Game Boy game on Super Game Boy 2"
                            .into();
                } else if dump.is_none() && !row.candidates.is_empty() {
                    row.status = if folder
                        .candidates(slot)
                        .any(|dump| dump.revision().is_some())
                    {
                        "Choose a BIOS"
                    } else {
                        "Choose a candidate · Unknown dump"
                    }
                    .into();
                    row.warning = true;
                }
            }
            if slot == Slot::Tmss && (picked.is_some() || dump.is_some()) {
                row.alternative_boot = Some(AlternativeBoot::BuiltinTmss);
            }
            row
        })
        .collect()
}

fn sms_row(board: SmsBoard, config: &Config, default_folder: &Path) -> BiosRow {
    let key = board.bios_filename().expect("SMS firmware slot");
    let (status, warning, supplied) = match identified_sms_firmware(board, config, default_folder) {
        Ok(Some((digest, path))) => (
            format!("{} · {}", name(&path), SmsBios::notice_of(&digest)),
            SmsBios::revision_of(&digest).is_none(),
            true,
        ),
        Ok(None) => ("Direct cartridge boot".into(), false, false),
        Err(error) => (format!("Unavailable · {error}"), true, true),
    };
    BiosRow {
        key,
        label: board.label(),
        status,
        detail: format!("Optional BIOS. Folder filename {key}"),
        overridden: config.bios.contains_key(key),
        warning,
        alternative_boot: supplied.then_some(AlternativeBoot::Direct),
        candidates: Vec::new(),
    }
}

pub(crate) fn diagnostic_open_tmss() -> crate::diagnostic_log::Firmware {
    use sha2::{Digest, Sha256};
    crate::diagnostic_log::Firmware::sha256(
        "Built-in open TMSS boot ROM",
        &Sha256::digest(top_runtime::content::OPEN_TMSS_ROM).into(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{launch, load_error::tests::synthetic_cartridge};

    #[test]
    fn channelf_slot_refresh_localizes_both_chips_and_preserves_other_notes() {
        let scratch = launch::tests::Scratch::new("channelf-slot-refresh");
        let config = Config::default();
        let mut settings = Settings::new(&config, scratch.0.clone());
        settings.page.note = Some("Other firmware selection".into());
        for tag in ["de", "ja"] {
            let locale = top_i18n::LocaleSnapshot::for_tag(tag);
            let () = top_i18n::with_locale(&locale, || settings.refresh_channelf(&config));
            for (slot, message) in [
                (Slot::ChannelfFirst, "settings-bios-detail-channelf-1"),
                (Slot::ChannelfSecond, "settings-bios-detail-channelf-2"),
            ] {
                let row = settings
                    .page
                    .rows
                    .iter()
                    .find(|row| row.key == slot.key())
                    .unwrap();
                assert_eq!(row.detail, locale.format(message, None));
            }
            assert_eq!(
                settings.page.note.as_deref(),
                Some("Other firmware selection")
            );
        }
    }

    #[test]
    fn a_check_that_fails_ends_the_wait_and_can_be_repeated() {
        let scratch = launch::tests::Scratch::new("bios-check-fails");
        let config = Config::default();
        let locale = top_i18n::LocaleSnapshot::for_tag("de");
        let background = Background::new(Arc::new(|| {}), None);
        // A worker that panics or does not start drops its job.
        drop(background.job(&config, &scratch.0));
        drop(background.answer_anyway(Update::Ngcd(1, None)));
        let mut settings = Settings::waiting(&config, scratch.0.clone());
        settings.background = Some(background);
        settings.ngcd_status = Some(NgcdStatus {
            options: ngcd::profile_options(&config, ""),
            save_dir: scratch.0.clone(),
            number: 1,
            status: None,
        });
        assert!(settings.page.scan.is_some());
        // Two rows wait, and one of them was changed since.
        let row = |key, status: &str| BiosRow {
            key,
            label: "",
            status: status.into(),
            detail: String::new(),
            overridden: false,
            warning: false,
            alternative_boot: None,
            candidates: Vec::new(),
        };
        let keys = [Slot::Tmss.key(), Slot::Svp.key()];
        settings.page.rows = vec![row(keys[0], "waits"), row(keys[1], "chosen")];
        settings.waiting = keys.map(|key| (key, "waits".into())).into();

        assert!(settings.receive_updates(&locale));
        let unchecked = locale.format("settings-bios-row-unchecked", None);
        assert_eq!(settings.page.rows[0].status, unchecked);
        assert_eq!(settings.page.rows[1].status, "chosen");
        let message = locale.format("settings-bios-check-failed", None);
        assert!(settings.page.scan.is_none());
        assert_eq!(settings.page.note.as_ref(), Some(&message));
        let status = settings.ngcd_status(&config, "", &scratch.0).unwrap();
        assert_eq!(status.text, message);

        settings.check_again(&config, scratch.0.clone());
        while settings.page.scan.is_some() {
            settings.receive_updates(&locale);
            std::thread::yield_now();
        }
        assert!(settings.page.note.is_none() && !settings.page.rows.is_empty());
    }

    #[test]
    fn a_check_asked_for_by_the_player_trusts_no_older_check() {
        let scratch = launch::tests::Scratch::new("bios-check-again");
        let folder = scratch.0.join("BIOS");
        fs::create_dir(&folder).unwrap();
        let (inside, outside) = (folder.join("any.bin"), scratch.0.join("chosen.bin"));
        let mut config = ConfigFile::open(scratch.0.join("config.toml")).unwrap();
        set_path(
            &mut config.settings,
            Slot::Tmss.key(),
            Some(outside.to_str().unwrap()),
        );
        // A tool can give every file it extracts the same date.
        let date = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_000_000_000);
        let write = |fill: u8| {
            for file in [&inside, &outside] {
                fs::write(file, [fill; 64]).unwrap();
                fs::File::options()
                    .write(true)
                    .open(file)
                    .unwrap()
                    .set_modified(date)
                    .unwrap();
            }
        };
        let reads = |fill: u8| {
            [&inside, &outside]
                .map(|file| images::identify(file).unwrap() == identity::Identity::of(&[fill; 64]))
        };
        write(1);
        let mut settings = Settings::new(&config.settings, folder.clone());
        assert_eq!(reads(1), [true; 2]);
        write(2);
        assert_eq!(reads(2), [false; 2], "the kept digests");
        settings.edit(BiosEdit::Rescan, &mut config).unwrap();
        assert_eq!(reads(2), [true; 2]);

        write(3);
        assert_eq!(reads(3), [false; 2]);
        settings
            .choose(&mut config, Picker::Folder, &folder)
            .unwrap();
        assert_eq!(reads(3), [true; 2]);
    }

    #[test]
    fn pcfx_picker_localizes_rejections_and_keeps_each_override() {
        let scratch = launch::tests::Scratch::new("pcfx-picker");
        let mut config = ConfigFile::open(scratch.0.join("config.toml")).unwrap();
        let file = scratch.0.join("short.rom");
        let slots = [
            (pcfx::BIOS, "console.rom", "pcfx-bios-size"),
            (pcfx::FXGA_BIOS, "card.rom", "pcfx-fxga-size"),
        ];
        for (key, previous, _) in slots {
            set_path(&mut config.settings, key, Some(previous));
        }
        let mut settings = Settings::new(&config.settings, scratch.0.join("BIOS"));
        let locale = top_i18n::LocaleSnapshot::for_tag("ja");
        let german = top_i18n::LocaleSnapshot::for_tag("de");
        for (key, previous, message) in slots {
            fs::write(&file, [0; 16]).unwrap();
            assert!(bios_row_belongs_to(top_ui::game_list::System::Pcfx, key));
            settings
                .edit(BiosEdit::BrowseFile(key), &mut config)
                .unwrap();
            let picker = settings.pending.take().unwrap();
            settings
                .send
                .send((picker, Ok(Some(file.clone()))))
                .unwrap();
            assert!(settings.poll(&mut config, &locale).unwrap());
            let mut args = top_i18n::FluentArgs::new();
            args.set("bytes", "16");
            let reason = locale.format(message, Some(&args));
            let note = settings.page.note.as_ref().unwrap();
            assert!(note.contains("short.rom") && note.contains(&reason));
            fs::write(&file, [0; 32]).unwrap();
            let () = top_i18n::with_locale(&german, || settings.refresh_pcfx(&config.settings));
            let reason = german.format(message, Some(&args));
            let note = settings.page.note.as_ref().unwrap();
            assert!(note.contains("short.rom") && note.contains(&reason));
            assert_eq!(path(&config.settings, key), Some(Path::new(previous)));
            settings.edit(BiosEdit::Rescan, &mut config).unwrap();
            assert!(settings.pcfx_rejection.is_none());
        }
    }

    #[test]
    fn sms_bios_lookup_prefers_the_explicit_file_and_names_it_on_failure() {
        let scratch = launch::tests::Scratch::new("sms-bios");
        let board = SmsBoard::Sms1ExportNtsc;
        let slot = board.bios_filename().unwrap();
        fs::write(scratch.0.join(slot), [0; 8192]).unwrap();
        let mut config = Config::default();
        assert!(
            sms_firmware(board, &config, Some(&scratch.0))
                .unwrap()
                .is_some()
        );
        let missing = scratch.0.join("missing-firmware.bin");
        set_path(&mut config, slot, missing.to_str());
        let error = sms_firmware(board, &config, Some(&scratch.0))
            .err()
            .unwrap();
        assert_eq!(error.kind(), io::ErrorKind::NotFound);
        assert!(error.to_string().contains("missing-firmware.bin"));
        config.bios.insert(slot.into(), false.into());
        assert!(
            sms_firmware(board, &config, Some(&scratch.0))
                .unwrap()
                .is_none()
        );
    }

    #[test]
    fn the_boot_rom_of_a_movie_is_found_by_its_digest_whatever_the_settings_say() {
        let scratch = launch::tests::Scratch::new("sms-movie-bios");
        let board = SmsBoard::Sms1ExportNtsc;
        let slot = board.bios_filename().unwrap();
        let folder = scratch.0.join("folder");
        fs::create_dir(&folder).unwrap();
        fs::write(folder.join(slot), [0; 8192]).unwrap();
        fs::write(folder.join("any name.bin"), [1; 8192]).unwrap();
        let elsewhere = scratch.0.join("chosen.bin");
        fs::write(&elsewhere, [2; 8192]).unwrap();

        let mut config = Config::default();
        let find = |config: &Config, fill: u8| {
            let wanted = SmsBios::new(board, vec![fill; 8192].into()).unwrap();
            let found = sms_movie_firmware(board, wanted.sha256(), config, &folder);
            found.is_some_and(|bios| bios.sha256() == wanted.sha256())
        };
        assert_eq!(
            [0, 1, 2].map(|fill| find(&config, fill)),
            [true, true, false]
        );
        set_path(&mut config, slot, elsewhere.to_str());
        assert_eq!([0, 1, 2].map(|fill| find(&config, fill)), [true; 3]);
        config.bios.insert(slot.into(), false.into());
        assert!(find(&config, 1));
    }

    #[test]
    fn an_archive_in_the_folder_supplies_firmware_and_its_name_is_shown() {
        use std::io::Write as _;

        let scratch = launch::tests::Scratch::new("bios-archive");
        let mut zip = zip::ZipWriter::new(fs::File::create(scratch.0.join("set.zip")).unwrap());
        let options = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Stored);
        zip.start_file("sub/any name", options).unwrap();
        // The project's own monitor: the only catalogued image in the tree.
        zip.write_all(&top_core::a5200::OPEN_BIOS).unwrap();
        zip.finish().unwrap();

        let folder = Folder::scan(&scratch.0).unwrap();
        let dump = folder.detected(Slot::A5200Open).unwrap();
        assert_eq!(name(&dump.path), "set.zip / sub/any name");
        assert_eq!(
            Slot::A5200Open.read(&dump.path).unwrap(),
            top_core::a5200::OPEN_BIOS
        );
    }

    #[test]
    fn bios_config_round_trip_changes_only_the_edited_entry() {
        let scratch = launch::tests::Scratch::new("bios-config");
        let file = scratch.0.join("config.toml");
        let source = r"# Keep the file as written.
bindings = []
future = true

[bios]
folder = 'old-folder' # chosen by the player
future_rom = { path = 'future', mode = 3 }
svp = 'existing.irom'

[options]
md_tmss = 'on'
";
        fs::write(&file, source).unwrap();
        let mut config = ConfigFile::open(file.clone()).unwrap();
        let mut settings = Settings::new(&config.settings, scratch.0.join("BIOS"));
        settings
            .choose(&mut config, Picker::Folder, &scratch.0)
            .unwrap();
        let changed = fs::read_to_string(&file).unwrap();
        assert_eq!(
            changed,
            source.replace("'old-folder'", &format!("\"{}\"", scratch.0.display()))
        );
        let config = ConfigFile::open(file.clone()).unwrap();
        assert_eq!(path(&config.settings, FOLDER), Some(scratch.0.as_path()));
        assert_eq!(
            path(&config.settings, Slot::Svp.key()),
            Some(Path::new("existing.irom"))
        );
        drop(config);
        let mut config = ConfigFile::open(file.clone()).unwrap();
        settings
            .edit(BiosEdit::UseFolder(Slot::Svp.key()), &mut config)
            .unwrap();
        assert_eq!(
            fs::read_to_string(&file).unwrap(),
            changed.replace("svp = 'existing.irom'\n", "")
        );
    }

    #[test]
    fn bios_tmss_defaults_to_open_firmware_and_accepts_an_override() {
        let scratch = launch::tests::Scratch::new("bios-tmss");
        let cart = scratch.0.join("game.md");
        fs::write(&cart, synthetic_cartridge()).unwrap();
        let mut config = Config::default();
        assert!(launch::stage(&config, &scratch.0, &cart).is_ok());
        config.options.insert(TMSS_KEY.into(), "on".into());
        assert_eq!(
            page(&config, &scratch.0.join("BIOS")).rows[0].status,
            OPEN_BOOT
        );
        assert!(launch::stage(&config, &scratch.0, &cart).is_ok());

        config
            .bios
            .insert(FOLDER.into(), scratch.0.to_str().unwrap().into());
        let tmss = scratch.0.join("custom.bin");
        fs::write(&tmss, [0; 2048]).unwrap();
        let model = page(&config, &scratch.0.join("BIOS"));
        assert_eq!(model.rows[0].status, OPEN_BOOT);
        assert_eq!(model.rows[0].candidates.len(), 1);
        assert!(launch::stage(&config, &scratch.0, &cart).is_ok());
        config
            .bios
            .insert(Slot::Tmss.key().into(), tmss.to_str().unwrap().into());
        let model = page(&config, &scratch.0.join("BIOS"));
        assert!(
            model.rows[0]
                .status
                .contains("custom.bin · 2048 bytes · Unknown dump")
        );
        assert!(launch::stage(&config, &scratch.0, &cart).is_ok());
        fs::remove_file(&tmss).unwrap();
        assert!(
            page(&config, &scratch.0.join("BIOS")).rows[0]
                .status
                .starts_with(&format!("Unavailable · {} · ", tmss.display()))
        );
        assert!(launch::stage(&config, &scratch.0, &cart).is_err());
        let mut file = ConfigFile::open(scratch.0.join("config.toml")).unwrap();
        file.settings = config;
        let mut picker = Settings::new(&file.settings, scratch.0.join("BIOS"));
        assert!(matches!(
            picker.page.rows[0].alternative_boot,
            Some(AlternativeBoot::BuiltinTmss)
        ));
        picker.edit(BiosEdit::UseBuiltinTmss, &mut file).unwrap();
        assert_eq!(picker.page.rows[0].status, OPEN_BOOT);
        picker.edit(BiosEdit::ClearFolder, &mut file).unwrap();
        assert_eq!(
            picker.page.folder,
            scratch.0.join("BIOS").display().to_string()
        );
        assert!(!picker.page.folder_overridden);
        assert_eq!(picker.page.rows[0].status, OPEN_BOOT);
        let saved = ConfigFile::open(scratch.0.join("config.toml")).unwrap();
        assert!(builtin_tmss(&saved.settings));
        assert!(launch::stage(&saved.settings, &scratch.0, &cart).is_ok());
    }
}
