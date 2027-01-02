// SPDX-License-Identifier: MPL-2.0
//! What a declared family tells a host, and how it starts (ADR-0064 §2.5).
//!
//! One file for each family holds its answers, its start, and what the core
//! thread needs from its session. `crate::start` has the types of a start.
//!
//! The mapping page for all games reads [`FamilyRuntime::ports`], because no
//! session is open there to ask (ADR-0065 §11, ADR-0067 K9). The page of saves
//! reads [`FamilyRuntime::saves`] for the same reason (ADR-0070 §2.2).
//!
//! # Rules
//!
//! 1. A port list names the session's own constants, by reference. It never
//!    repeats a control or a key.
//! 2. A family's tests plug in each device and call [`check_ports`], so that
//!    the list and the session cannot drift apart.
//! 3. A family is a file of `src/family/` with the name of its declaration in
//!    `top-families`, and a `pub static RUNTIME: &dyn FamilyRuntime`. The build
//!    script collects it. The mapping page then shows its declared controls.
//! 4. A family with save media calls [`check_saves`] on its list in a test, and
//!    [`check_unit_slots`] if units go in and out.
//! 5. A family that answers [`FamilyRuntime::prepare`] has no launch code in a
//!    host. The older ones here are still started by the desktop itself.

use std::{collections::BTreeSet, io, path::Path, ptr};

use top_content::{ContentId, Family};
use top_host_api::{
    DeviceControls, DeviceKeys, DevicePath, EnhancementClass, ExecutionProfile, OptionDef,
    OptionValue, PortSet, SaveDecl, SaveId,
    clock::{CivilTime, ClockChoice, ClockDecl, ClockKind},
    controls::ControlSpec,
    saves::{SaveForm, SaveOwner},
};

use top_session::NEOGEO_FIXED_CLOCK;

use crate::{
    config::Config,
    input::{Binding, Declares, HostSource},
    launch::{gb, gba},
    ngp_desktop, save_names, snes,
    start::{Content, FamilyStart, Medium, StartError, StartRequest},
};

include!(concat!(env!("OUT_DIR"), "/family.rs"));

pub(crate) use coleco::SAVES as COLECO_SAVES;
pub(crate) use dc::{SAVES as DC_SAVES, console_key as dc_console_key};
pub(crate) use psx::{CARD as PSX_CARD, SAVES as PSX_SAVES, SLOTS as PSX_SLOTS};
pub(crate) use virtual_boy::SAVES as VB_SAVES;
/// The answers of a family, if it has any.
#[must_use]
pub fn of(family: Family) -> Option<&'static dyn FamilyRuntime> {
    let row = FAMILIES.iter().find(|(row, _)| *row == family);
    row.map(|(_, runtime)| *runtime)
}

/// The family's answers when it starts through [`FamilyRuntime::prepare`].
#[must_use]
pub fn starting(family: Family) -> Option<&'static dyn FamilyRuntime> {
    of(family).filter(|runtime| runtime.starts())
}

/// Stable primary medium for library identification, independent of packaging.
pub struct SetInfo {
    pub set_name: &'static str,
    pub board: &'static str,
    pub parent_set: Option<&'static str>,
    pub title: &'static str,
    pub descriptor: &'static [u8],
}

/// Identify a set before enumerating individual files or archive members.
#[must_use]
pub fn scan_set(path: &Path) -> Option<(Family, SetInfo)> {
    FAMILIES
        .iter()
        .find_map(|&(family, runtime)| runtime.scan_set(path).map(|name| (family, name)))
}

/// Identify the whole set selected by a library row, including merged children.
#[must_use]
pub fn source_set(source: &top_content::Source) -> Option<(Family, SetInfo)> {
    if source.member.is_none() {
        scan_set(&source.path)
    } else {
        arcade::selected(source).map(|info| (Family::Arcade, info))
    }
}

pub trait FamilyRuntime: Sync {
    /// A named library entry spanning a whole container (ADR-0075).
    fn scan_set(&self, _path: &Path) -> Option<SetInfo> {
        None
    }

    /// Resolve whole-set media before choosing a single member. A decline
    /// leaves ordinary cartridge detection intact. Once claimed, incomplete
    /// sets report the family's own error. `cache` is the folder of the disc
    /// identities, when the host keeps one.
    fn whole_set(
        &self,
        _path: &Path,
        _firmware: &Path,
        _config: &Config,
        _explicit: bool,
        _cache: Option<&Path>,
    ) -> Option<Result<Content, StartError>> {
        None
    }

    /// The devices each port takes, the console's own controls included. An
    /// empty list is a family with a mapping page from before this trait.
    fn ports(&self) -> &'static [PortDecl];

    /// The lightest execution profile of this game, when the boards of one
    /// system differ (ADR-0076 §1). Without a game, the one that all of them
    /// have. `None` leaves the whole list that the system declares.
    fn profile_limit(&self, _game: Option<&str>) -> Option<ExecutionProfile> {
        None
    }

    /// Every clock that its machines can have (ADR-0069 §8). A clock that some
    /// cartridges have as a counter and others with a date is one row with a
    /// date. [`ClockReading`](top_host_api::clock::ClockReading) says what the
    /// running machine has.
    fn clocks(&self) -> &'static [ClockDecl] {
        &[]
    }

    /// Defaults that a family preserves from its earlier desktop controls.
    /// `older` is the player's table of those controls. A device can follow its
    /// rows until the player sets one of its own (ADR-0065 §5).
    fn control_defaults(
        &self,
        _path: DevicePath,
        _device: &DeviceControls,
        _control: &ControlSpec,
        _first_of_kind: bool,
        _older: &[Binding],
    ) -> Option<Vec<HostSource>> {
        None
    }

    /// Every save medium that its machines can have, one row for each physical
    /// part. A start answers which of them it has. The first of several rows
    /// of one role has a file name of its own form, so a new row goes behind.
    fn saves(&self) -> &'static [SaveDecl] {
        &[]
    }

    /// Which physical console these settings describe, for the files of the media
    /// that belong to the console: "swan", "eu-pal". `key` names the game.
    fn console(&self, _config: &Config, _key: &str) -> &'static str {
        ""
    }

    /// A board selected by a footer can have console memory even when the
    /// model is unknown until the file is opened. Close it before a switch.
    fn has_console_memory(&self, config: &Config, key: &str) -> bool {
        !self.console(config, key).is_empty()
    }

    /// Every place that takes a unit of [`Self::saves`], such as the slot for a
    /// memory card. The page of memory cards has one row for each.
    fn unit_slots(&self) -> &'static [UnitSlot] {
        &[]
    }

    /// Generated initial bytes for a [`SaveOwner::Unit`] row with
    /// [`FirstImage::Generated`](top_host_api::saves::FirstImage::Generated)
    /// (ADR-0070 §2.2, §2.9 G1). Must be pure and deterministic. Returns `None`
    /// for families whose units use `FirstImage::Fill` or have no generated
    /// image for `id`.
    fn unit_first_image(&self, _id: SaveId) -> Option<Vec<u8>> {
        None
    }

    /// What is on a unit of the row `decl` with these contents. `None` for a
    /// kind that has no list of files, and for contents of a wrong length.
    fn unit_files(&self, _decl: u8, _image: &[u8]) -> Option<UnitFiles> {
        None
    }

    /// Deletes a file of [`Self::unit_files`] in the image of a unit.
    ///
    /// # Errors
    /// The image does not change after one.
    fn remove_unit_file(
        &self,
        _decl: u8,
        _image: &mut [u8],
        _file: &UnitFileId,
    ) -> Result<(), UnitFileError> {
        Err(UnitFileError::Unsupported)
    }

    /// Copies a file into the image of another unit of the same row.
    ///
    /// # Errors
    /// The image does not change after one.
    fn copy_unit_file(
        &self,
        _decl: u8,
        _from: &[u8],
        _file: &UnitFileId,
        _to: &mut [u8],
    ) -> Result<(), UnitFileError> {
        Err(UnitFileError::Unsupported)
    }

    /// Settings of the family, in English and without a page.
    fn options(&self) -> Vec<OptionDef> {
        Vec::new()
    }

    /// Whether the family answers [`Self::prepare`]. The rest of the list is
    /// here for its ports, and the desktop starts it with code of its own.
    fn starts(&self) -> bool {
        false
    }

    /// Whether a medium can go in the place `role` of some model. It reads the
    /// medium alone, so a host can ask before it starts anything.
    ///
    /// # Errors
    /// Says what is wrong with the medium.
    fn check_medium(&self, _role: &str, _medium: &Medium) -> Result<(), StartError> {
        Ok(())
    }

    /// Read the settings, the firmware and the content, and check them. Starts
    /// nothing.
    ///
    /// # Errors
    /// Says what keeps the content from starting.
    fn prepare(&self, _start: &StartRequest<'_>) -> Result<Box<dyn FamilyStart>, StartError> {
        Err(StartError::Start(io::ErrorKind::Unsupported.into()))
    }

    /// Prepare a console with one imported disc, retaining its frame source.
    ///
    /// # Errors
    /// Reports an unsupported drive, incompatible media or firmware problems.
    fn prepare_disc(
        &self,
        _config: &Config,
        _firmware: &std::path::Path,
        _disc: &top_content::ResidentDisc,
    ) -> Result<crate::start::DiscStart, StartError> {
        Err(StartError::NoSlot {
            role: "disc".into(),
        })
    }

    /// Some of its devices have no declaration yet, and their ports keep the
    /// controls from before (ADR-0065 §5).
    fn keeps_older_controls(&self) -> bool {
        false
    }

    /// The printed card's names for keys of a title, keyed by the medium's
    /// hash (ADR-0067 C1, C1a). Names are not translated.
    fn key_names(&self, _content: &ContentId) -> Vec<KeyNames> {
        Vec::new()
    }
}

impl dyn FamilyRuntime {
    /// How the input of its games is read.
    #[must_use]
    pub fn declares(&self) -> Declares {
        if self.ports().is_empty() {
            Declares::Nothing
        } else if self.keeps_older_controls() {
            Declares::Mixed
        } else {
            Declares::Everything
        }
    }
}

/// The entry of a family in [`FAMILIES`].
#[must_use]
pub fn runtime(family: Family) -> Option<&'static dyn FamilyRuntime> {
    of(family)
}

/// The clocks of a family. Every caller comes through here, whether the family
/// has its row in [`FAMILIES`] or not.
#[must_use]
pub fn clocks(family: Family) -> &'static [ClockDecl] {
    if let Some(runtime) = runtime(family) {
        return runtime.clocks();
    }
    CLOCKS_WITHOUT_A_ROW
        .iter()
        .find(|(listed, _)| *listed == family)
        .map_or(&[], |(_, clocks)| clocks)
}

/// The date where the option "fixed" starts the clock of a family.
#[must_use]
pub fn fixed_clock(family: Family) -> Option<CivilTime> {
    clocks(family).iter().find_map(|clock| match clock.kind {
        ClockKind::Date { fixed } => Some(fixed),
        ClockKind::Counter => None,
    })
}

/// The option under `key` that says how the clock of a family starts, for its
/// list of options. It acts at the next start (ADR-0069 §8).
///
/// # Panics
/// Panics for a family whose clock has no date to start from.
#[must_use]
pub fn clock_start_option(key: &str, family: Family) -> OptionDef {
    let fixed = fixed_clock(family).expect("a clock with a date").civil();
    let value = |key: &str, label: String| OptionValue {
        key: key.into(),
        label,
    };
    OptionDef {
        key: key.into(),
        label: "Clock start time".into(),
        description: "Host time continues the saved clock by the time that passed. Fixed starts on the same date every time and stores nothing.".into(),
        category: Some("general".into()),
        values: vec![
            value("host", "Host time".into()),
            value(
                "fixed",
                format!("Fixed ({:04}-{:02}-{:02})", fixed.year, fixed.month, fixed.day),
            ),
        ],
        default: "host".into(),
        takes_effect_on_load: true,
        enhancement: Some(EnhancementClass::Configuration),
    }
}

/// The clocks of the families that have no row in [`FAMILIES`] yet. A family
/// leaves this table when it gets its row, and then its file answers
/// [`FamilyRuntime::clocks`]. Nothing but clocks may be added here.
static CLOCKS_WITHOUT_A_ROW: &[(Family, &[ClockDecl])] = &[
    (Family::GameBoy, &[cartridge_clock(gb::FIXED_CLOCK)]),
    (Family::GameBoyColor, &[cartridge_clock(gb::FIXED_CLOCK)]),
    (
        Family::GameBoyAdvance,
        &[cartridge_clock(gba::GBA_FIXED_CLOCK)],
    ),
    (Family::NeoGeo, &[console_clock(NEOGEO_FIXED_CLOCK)]),
    (
        Family::NeoGeoPocket,
        &[console_clock(ngp_desktop::FIXED_CLOCK)],
    ),
    (
        Family::NeoGeoPocketColor,
        &[console_clock(ngp_desktop::FIXED_CLOCK)],
    ),
    (Family::Snes, &[cartridge_clock(snes::FIXED_CLOCK)]),
];

const fn cartridge_clock(fixed: ClockChoice) -> ClockDecl {
    clock("cartridge", fixed)
}

const fn console_clock(fixed: ClockChoice) -> ClockDecl {
    clock("console", fixed)
}

const fn clock(role: &'static str, fixed: ClockChoice) -> ClockDecl {
    let ClockChoice::Fixed(fixed) = fixed else {
        panic!("the start of a fixed clock");
    };
    ClockDecl {
        path: DevicePath::CONSOLE,
        role,
        kind: ClockKind::Date { fixed },
    }
}

/// One place that takes a unit (ADR-0070 §2.4).
#[derive(Clone, Copy, Debug)]
pub struct UnitSlot {
    /// The path, and the row of the unit that goes in.
    pub at: SaveId,
    /// The id of the unit as a device, for the event that puts it in.
    pub device: u32,
    /// English name: "Memory card slot 1".
    pub label: &'static str,
}

/// The files on a unit, as the console's own list has them.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct UnitFiles {
    /// Without it the unit is new: the lists are empty, and a game or the
    /// console formats it.
    pub formatted: bool,
    pub files: Vec<UnitFile>,
    /// Blocks that files and damage take, and blocks for new files.
    pub used: u32,
    pub free: u32,
}

/// Which file of a unit is meant. Only its family reads it. A change of the unit
/// can make it name no file, but never another one.
pub type UnitFileId = [u8; 32];

/// Why a file of a unit is not deleted or copied. The units are as before.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum UnitFileError {
    /// The kind of unit has no list of files.
    Unsupported,
    /// The unit does not have the file.
    Missing,
    /// The file or the unit is damaged.
    Damaged,
    /// The target has a file of this name.
    Exists,
    /// The target is new.
    Unformatted,
    /// The target does not have the room, in blocks.
    Full { needed: u32, free: u32 },
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct UnitFile {
    pub id: UnitFileId,
    pub title: String,
    pub blocks: u32,
}

/// The printed card's key names for one device (and optionally one port) of a
/// title, keyed by [`KeySpec::key`](top_host_api::keys::KeySpec::key)
/// (ADR-0067 C1, C1a).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct KeyNames {
    pub device: &'static str,
    pub port: Option<u32>,
    pub names: &'static [(&'static str, &'static str)],
}

/// Look up the card name of `key` for `device` at `path`, preferring a
/// port-specific card over a shared one (ADR-0067 C1).
#[must_use]
pub fn key_name(
    cards: &[KeyNames],
    device: &str,
    path: DevicePath,
    key: &str,
) -> Option<&'static str> {
    let find = |port| {
        cards
            .iter()
            .filter(|card| card.device == device && card.port == port)
            .find_map(|card| {
                card.names
                    .iter()
                    .find_map(|&(k, name)| (k == key).then_some(name))
            })
    };
    if path != DevicePath::CONSOLE
        && let Some(name) = find(Some(path.port))
    {
        return Some(name);
    }
    find(None)
}

/// One place that takes a device.
#[derive(Clone, Copy, Debug)]
pub struct PortDecl {
    pub path: DevicePath,
    /// English name: "Controller port 1".
    pub label: &'static str,
    /// The devices it takes. The first is there when nothing was chosen.
    pub devices: &'static [DeviceDecl],
}

#[derive(Clone, Copy, Debug)]
pub struct DeviceDecl {
    /// The id that [`PortSet::set_device`] takes, or the one that
    /// [`PortSet::socket_device`] answers for a unit in a socket. It is 0 on
    /// the console and in a socket that answers none.
    pub id: u32,
    /// English name.
    pub label: &'static str,
    pub controls: Option<&'static DeviceControls>,
    pub keys: Option<&'static DeviceKeys>,
}

/// Ports looked at for one that the list does not have.
const PORTS: u32 = 8;

/// Whether a port list says what the session answers: the same choice of
/// devices on each port, and the controls and keys of the ones plugged in now.
/// A port may be empty; the console always has what the list says.
///
/// # Errors
/// Names the first place where the two differ.
pub fn check_ports(declared: &[PortDecl], session: &dyn PortSet) -> Result<(), String> {
    for path in (0..PORTS)
        .map(DevicePath::port)
        .chain([DevicePath::CONSOLE])
    {
        let there = session.controls(path).is_some()
            || session.keys(path).is_some()
            || (path != DevicePath::CONSOLE && !session.devices(path.port).is_empty());
        if there && !declared.iter().any(|port| port.path == path) {
            return Err(format!("{path:?} is not in the list"));
        }
    }
    for (place, port) in declared.iter().enumerate() {
        let path = port.path;
        if declared[..place].iter().any(|other| other.path == path) {
            return Err(format!("{path:?} is declared twice"));
        }
        // Only a port has ids to ask for. A console or a socket has the one
        // device that its answers match.
        let is_port = path.sockets == [0; 3] && path != DevicePath::CONSOLE;
        if is_port {
            let offered: BTreeSet<_> = session
                .devices(path.port)
                .iter()
                .map(|device| device.id)
                .collect();
            let listed: BTreeSet<_> = port.devices.iter().map(|device| device.id).collect();
            if offered != listed {
                return Err(format!(
                    "{path:?} takes the devices {offered:?}, and the list has {listed:?}"
                ));
            }
        }
        let id = is_port.then(|| session.device(path.port)).flatten();
        let (controls, keys) = (session.controls(path), session.keys(path));
        let fits = |device: &DeviceDecl| {
            id.is_none_or(|id| id == device.id)
                && same(device.controls, controls)
                && same(device.keys, keys)
        };
        let empty =
            path != DevicePath::CONSOLE && id.is_none() && controls.is_none() && keys.is_none();
        if !empty && !port.devices.iter().any(fits) {
            return Err(format!(
                "{path:?} holds device {id:?} with controls {:?} and keys {:?}, which the list does not have",
                controls.map(|controls| controls.key),
                keys.map(|keys| keys.key),
            ));
        }
    }
    Ok(())
}

/// Whether a list of save media can stand: every row is sound, and no two rows
/// can come to one role in a movie or to one file (ADR-0070 S4).
///
/// # Errors
/// Names the first row that cannot stay, and why.
pub fn check_saves(slug: &str, decls: &[SaveDecl]) -> Result<(), String> {
    if !decls.is_empty() && !save_names::is_slug(slug) {
        return Err(format!(
            "{slug:?} cannot start the name of a save: it has 1 to 12 of a-z and 0-9, a letter among them, and no older family uses it"
        ));
    }
    if decls.len() > usize::from(u8::MAX) + 1 {
        return Err("a list has at most 256 rows".into());
    }
    for (place, decl) in decls.iter().enumerate() {
        let (key, before) = (decl.key, &decls[..place]);
        decl.validate()
            .map_err(|error| format!("{key:?}: {error:?}"))?;
        if before.iter().any(|other| other.key == key) {
            return Err(format!("{key:?} is declared twice"));
        }
        // "a" of the console "b-c" and "a-b" of the console "c" are one name.
        let begins = |long: &SaveDecl, short: &SaveDecl| {
            short.owner == SaveOwner::Console
                && !matches!(long.owner, SaveOwner::Content { .. })
                && long
                    .key
                    .strip_prefix(short.key)
                    .is_some_and(|rest| rest.starts_with('-'))
        };
        if let Some(other) = before
            .iter()
            .find(|other| begins(decl, other) || begins(other, decl))
        {
            return Err(format!(
                "{key:?} and {:?} can come to one file name",
                other.key
            ));
        }
        let SaveOwner::Content { role } = decl.owner else {
            continue;
        };
        let raw = decl.form == SaveForm::Raw;
        let earlier = |role: &'static str| {
            before.iter().find(|other| {
                other.owner == SaveOwner::Content { role } && (other.form == SaveForm::Raw) == raw
            })
        };
        let kind = save_names::kind(role);
        if earlier(role).is_some() && (!raw || kind != role) {
            return Err(format!(
                "{key:?}: {role:?} has a row before it, and there is no name for a second one"
            ));
        }
        // One medium has one file in both places (N2), so the rows say the same.
        if kind != role {
            let first = earlier(kind)
                .ok_or_else(|| format!("{key:?}: {kind:?} has no such row before {role:?}"))?;
            let same = SaveDecl {
                key,
                label: decl.label,
                owner: decl.owner,
                ..*first
            };
            if same != *decl {
                return Err(format!(
                    "{key:?} differs from {:?}, the same medium in the first place",
                    first.key
                ));
            }
        }
    }
    Ok(())
}

/// Whether the list of slots fits the list of saves.
///
/// # Errors
/// Names the first slot that cannot stay, and why.
pub fn check_unit_slots(slots: &[UnitSlot], decls: &[SaveDecl]) -> Result<(), String> {
    for (place, slot) in slots.iter().enumerate() {
        let UnitSlot { at, device, label } = *slot;
        at.validate(decls)
            .map_err(|error| format!("{label:?}: {error:?}"))?;
        if decls[usize::from(at.decl)].owner != SaveOwner::Unit {
            return Err(format!("{label:?} takes something that is no unit"));
        }
        // Device 0 takes a unit out.
        if device == 0 {
            return Err(format!("{label:?} has no device"));
        }
        if slots[..place].iter().any(|other| other.at == at) {
            return Err(format!("{label:?} is declared twice"));
        }
    }
    Ok(())
}

/// The same declaration, by content: a constant may have two addresses.
fn same<T: PartialEq>(one: Option<&T>, other: Option<&T>) -> bool {
    match (one, other) {
        (Some(one), Some(other)) => ptr::eq(one, other) || one == other,
        (None, None) => true,
        _ => false,
    }
}

#[cfg(test)]
#[path = "family_clock_tests.rs"]
pub(crate) mod clock_tests;

#[cfg(test)]
mod tests {
    use top_host_api::{
        ControlError, PortDevice,
        saves::{ClockPart, FirstImage, SaveSize},
    };

    use super::*;

    const PAD: DeviceControls = DeviceControls {
        key: "pad",
        controls: &[],
        motors: &[],
    };
    const CASE: DeviceControls = DeviceControls { key: "case", ..PAD };
    const WHEEL: DeviceControls = DeviceControls {
        key: "wheel",
        ..PAD
    };

    const fn device(id: u32, controls: &'static DeviceControls) -> DeviceDecl {
        DeviceDecl {
            id,
            label: controls.key,
            controls: Some(controls),
            keys: None,
        }
    }

    const LIST: &[PortDecl] = &[
        PortDecl {
            path: DevicePath::CONSOLE,
            label: "Console",
            devices: &[device(0, &CASE)],
        },
        PortDecl {
            path: DevicePath::port(0),
            label: "Port 1",
            devices: &[device(1, &PAD), device(2, &WHEEL)],
        },
    ];

    struct Session {
        id: Option<u32>,
        port: Option<&'static DeviceControls>,
        case: Option<&'static DeviceControls>,
        offers: Vec<PortDevice>,
    }

    impl Session {
        fn with(id: Option<u32>, port: Option<&'static DeviceControls>) -> Self {
            Self {
                id,
                port,
                case: Some(&CASE),
                offers: offers(&[1, 2]),
            }
        }
    }

    fn offers(ids: &[u32]) -> Vec<PortDevice> {
        ids.iter()
            .map(|&id| PortDevice {
                id,
                label: String::new(),
            })
            .collect()
    }

    impl PortSet for Session {
        fn devices(&self, port: u32) -> &[PortDevice] {
            if port == 0 { &self.offers } else { &[] }
        }
        fn device(&self, port: u32) -> Option<u32> {
            // A console port is no port: it must not be asked for.
            assert_eq!(port, 0);
            self.id
        }
        fn set_device(&mut self, _: u32, _: u32) -> Result<(), ControlError> {
            Err(ControlError::Unsupported)
        }
        fn controls(&self, path: DevicePath) -> Option<&'static DeviceControls> {
            match path {
                DevicePath::CONSOLE => self.case,
                _ => self.port.filter(|_| path.port == 0),
            }
        }
    }

    #[test]
    fn a_list_matches_the_session_with_each_device() {
        for (id, port, fits) in [
            (Some(1), Some(&PAD), true),
            (Some(2), Some(&WHEEL), true),
            (None, None, true),
            (Some(1), Some(&WHEEL), false),
            (Some(3), Some(&PAD), false),
            (Some(1), None, false),
        ] {
            let result = check_ports(LIST, &Session::with(id, port));
            assert_eq!(result.is_ok(), fits, "{id:?}: {result:?}");
        }
    }

    #[test]
    fn a_list_with_too_much_or_too_little_is_refused() {
        let session = Session::with(Some(1), Some(&PAD));
        for (list, why) in [
            (vec![LIST[0], LIST[1], LIST[1]], "twice"),
            (vec![LIST[0]], "not in the list"),
            (vec![LIST[1]], "not in the list"),
        ] {
            let error = check_ports(&list, &session).unwrap_err();
            assert!(error.contains(why), "{error}");
        }
        for ids in [&[1][..], &[1, 2, 3], &[]] {
            let session = Session {
                offers: offers(ids),
                ..Session::with(Some(1), Some(&PAD))
            };
            let error = check_ports(LIST, &session).unwrap_err();
            assert!(error.contains("takes the devices"), "{error}");
        }
        // Nobody unplugs a console.
        let bare = Session {
            case: None,
            ..Session::with(None, None)
        };
        assert!(check_ports(LIST, &bare).is_err());
    }

    const CASE_MEMORY: SaveDecl = SaveDecl {
        key: "flash",
        label: "Console memory",
        owner: SaveOwner::Console,
        size: SaveSize::Fixed(0x2000),
        form: SaveForm::Raw,
        clock: ClockPart::None,
        extension: "bin",
        first: FirstImage::Fill(0),
    };

    const fn row(key: &'static str, owner: SaveOwner, form: SaveForm) -> SaveDecl {
        SaveDecl {
            key,
            owner,
            form,
            ..CASE_MEMORY
        }
    }

    const fn cartridge(key: &'static str, role: &'static str, form: SaveForm) -> SaveDecl {
        row(key, SaveOwner::Content { role }, form)
    }

    #[test]
    fn a_save_list_with_every_owner_stands() {
        use SaveForm::{Family, Raw};
        let list = [
            CASE_MEMORY,
            row("card", SaveOwner::Unit, Raw),
            row("card-large", SaveOwner::Unit, Raw),
            cartridge("cartridge", "cartridge", Raw),
            cartridge("eeprom", "cartridge", Raw),
            cartridge("program", "cartridge", Family),
            cartridge("second", "cartridge.2", Raw),
            cartridge("floppy", "floppy", Family),
            cartridge("second-floppy", "floppy.2", Family),
        ];
        assert_eq!(check_saves("vb", &list), Ok(()));
        // A family without saves can have any slug.
        assert_eq!(check_saves("snes", &[]), Ok(()));
    }

    #[test]
    fn a_save_list_that_can_lose_a_file_is_refused() {
        use SaveForm::{Family, Raw};
        let refused = |slug, list: &[SaveDecl], part: &str| {
            let error = check_saves(slug, list).unwrap_err();
            assert!(error.contains(part), "{error}");
        };
        let console = |key| row(key, SaveOwner::Console, Raw);
        refused("snes", &[CASE_MEMORY], "older family");
        refused("vb", &[console("")], "Key");
        refused("vb", &[CASE_MEMORY, CASE_MEMORY], "twice");
        refused("vb", &[console("a"), console("a-b")], "one file name");
        refused("vb", &[console("a-b"), console("a")], "one file name");
        refused(
            "vb",
            &[
                cartridge("one", "floppy", Family),
                cartridge("two", "floppy", Family),
            ],
            "no name for a second",
        );
        let first = cartridge("one", "cartridge", Raw);
        let second = cartridge("two", "cartridge.2", Raw);
        refused(
            "vb",
            &[first, second, cartridge("three", "cartridge.2", Raw)],
            "no name for a second",
        );
        refused("vb", &[second], "has no such row before");
        let floppy = cartridge("three", "floppy", Family);
        let drive = cartridge("four", "floppy.2", SaveForm::Sectors(512));
        refused("vb", &[floppy, drive], "differs from");
        for other in [
            SaveDecl {
                extension: "sav",
                ..second
            },
            SaveDecl {
                size: SaveSize::Fixed(0x4000),
                ..second
            },
            SaveDecl {
                clock: ClockPart::Beside,
                ..second
            },
        ] {
            refused("vb", &[first, other], "differs from");
        }
    }
}
