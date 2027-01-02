// SPDX-License-Identifier: MPL-2.0
//! Saturn console. The host chooses the area before lookup (plan
//! D11 and D12). The BIOS decides whether to boot the mounted disc.
//! The SMPC area selects one pair of files, shared by every title and
//! licensed model in that area (ADR-0070 §3.1).
//!
//! The .sav file is exactly the 32 KiB of odd-address bytes. The .rtc
//! file is SAT1, the clock-set flag (0 or 1), seven SMPC date bytes,
//! four SETSMEM bytes and an optional big-endian u64 stamp (ADR-0069 K6).
//! Only the session's confirmed snapshots cross the write boundary.

use std::{io, num::NonZeroU64};

use top_content::{
    Family,
    firmware::{Folder, Slot, saturn::images},
};
use top_core::saturn::{Area, BACKUP_RAM_BYTES, Battery, Launch, Model, Profile, Saturn, Start};
use top_host_api::{
    CoreSession, DevicePath, EnhancementClass, OptionDef, OptionValue, PortSet, SaveDecl, SaveId,
    StateContext, StateError, StateSource, Time,
    clock::{
        CivilTime, ClockChoice, ClockDecl, ClockKind, ClockOrigin, ClockReading, ClockSource,
        resolve,
    },
    saves::{ClockPart, FirstImage, SaveForm, SaveOwner, SaveSize},
};
use top_session::{
    GuardError, guarded_load,
    saturn::{BACKUP, CONSOLE_CONTROLS, DIGITAL_PAD, PAD_CONTROLS, SaturnSession},
    save_set::{DetachReason, SaveSet},
};

use super::{DeviceDecl, FamilyRuntime, PortDecl, clock_start_option};
use crate::{
    BoxClock, FrameReceiver, Runtime, RuntimeOptions, RuntimeSession,
    config::Config,
    io_worker::at_path,
    save_media::{Attached, FileSize, SaveFolder, SaveStore, utc},
    save_names::{Holder, SaveFiles, save_files},
    start::{
        FamilyStart, FirmwareError, FirmwareFault, Image, ImageInUse, Medium, StartError,
        StartFacts, StartRequest,
    },
};

pub const SAVES: &[SaveDecl] = &[SaveDecl {
    key: "backup",
    label: "Internal backup RAM",
    owner: SaveOwner::Console,
    size: SaveSize::Fixed(BACKUP_RAM_BYTES),
    form: SaveForm::Raw,
    clock: ClockPart::Beside,
    extension: "sav",
    first: FirstImage::Generated,
}];

pub const CLOCKS: &[ClockDecl] = &[ClockDecl {
    path: DevicePath::CONSOLE,
    role: SAVES[0].key,
    kind: ClockKind::Date {
        fixed: CivilTime::Y2000,
    },
}];

fn console_name(area: Area) -> &'static str {
    match area {
        Area::Japan => "jp",
        Area::AsiaNtsc => "asia-ntsc",
        Area::NorthAmerica => "us",
        Area::CentralSouthAmericaNtsc => "latin-ntsc",
        Area::Korea => "kr",
        Area::AsiaPal => "asia-pal",
        Area::EuropePal => "eu-pal",
        Area::CentralSouthAmericaPal => "latin-pal",
    }
}

fn names(area: Area) -> io::Result<SaveFiles> {
    save_files(
        "saturn",
        SAVES,
        usize::from(BACKUP.decl),
        Holder::Console(console_name(area)),
    )
    .map_err(|why| io::Error::other(format!("Saturn save name: {why:?}")))
}

const MAGIC: &[u8; 4] = b"SAT1";

fn encode((battery, stamp): (Battery, u64)) -> Vec<u8> {
    let mut bytes = MAGIC.to_vec();
    bytes.push(u8::from(battery.clock_set));
    bytes.extend(battery.clock);
    bytes.extend(battery.memory);
    bytes.extend(stamp.to_be_bytes());
    bytes
}

fn decode(bytes: &[u8]) -> Option<(Battery, Option<u64>)> {
    let (body, stamp) = bytes.strip_prefix(MAGIC)?.split_at_checked(12)?;
    let battery = Battery {
        clock_set: match body[0] {
            0 => false,
            1 => true,
            _ => return None,
        },
        clock: body[1..8].try_into().ok()?,
        memory: body[8..].try_into().ok()?,
    };
    let stamp = if stamp.is_empty() {
        None
    } else {
        Some(u64::from_be_bytes(stamp.try_into().ok()?))
    };
    battery.valid().then_some((battery, stamp))
}

/// An open console and the save files that the driver takes at start.
pub struct Console {
    session: SaturnSession,
    files: Option<SaveStore>,
    origin: ClockOrigin,
}

impl Console {
    /// Switch on with verified firmware and an optional folder of console saves.
    ///
    /// # Errors
    /// Refuses unsuitable firmware, unreadable or malformed saves and invalid
    /// machine parameters. A folder may request a detached start on unfit data.
    pub fn open(
        model: Model,
        boot_rom: Option<&[u8]>,
        choice: ClockChoice,
        folder: Option<SaveFolder>,
    ) -> io::Result<Self> {
        let firmware = model
            .firmware()
            .verify(boot_rom)
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidInput, error))?;
        Self::start(model.profile(), firmware, choice, folder, None)
    }

    fn start(
        profile: Profile,
        boot_rom: &[u8],
        choice: ClockChoice,
        folder: Option<SaveFolder>,
        disc: Option<top_core::CdMedia>,
    ) -> io::Result<Self> {
        let paths = names(profile.area)?;
        let clock_error_path = folder
            .as_ref()
            .filter(|folder| !folder.leave_unfit)
            .zip(paths.clock.as_ref())
            .map(|(folder, name)| folder.path.join(name));
        let mut files = folder.map(SaveStore::open).transpose()?;
        let mut found = match &mut files {
            None => Attached::default(),
            Some(store) => store.attach(
                BACKUP,
                &paths,
                FileSize::Exactly(u64::from(BACKUP_RAM_BYTES)),
            )?,
        };
        let saved = found.clock.as_deref().and_then(decode);
        if found.clock.is_some() && saved.is_none() {
            if let Some(path) = clock_error_path {
                let error = io::Error::new(
                    io::ErrorKind::InvalidData,
                    "Invalid Saturn SMPC battery file",
                );
                return Err(at_path(&path, error));
            }
            found.memory = None;
            found.detached = Some(DetachReason::Unfit);
        }

        let role = BACKUP.role(SAVES);
        let kept = saved.map(|(_, stamp)| (role.as_str(), stamp));
        let (start, notices) = resolve(choice, kept.as_slice())
            .map_err(|_| io::Error::other("Repeated clock role"))?;
        let origin = ClockOrigin::of(&start, &notices, &role);
        let launch = Launch {
            profile,
            boot_rom,
            start: Start {
                now: start.now,
                away: origin.away.filter(|_| origin.source == ClockSource::Host),
                kept: saved.map(|(battery, _)| battery),
            },
            backup: found.memory.as_deref(),
        };
        let system =
            Saturn::power_on_with_disc(launch, disc, NonZeroU64::MIN).map_err(io::Error::other)?;
        let mut session = SaturnSession::from_system(system, origin.source, SaveSet::new());
        if let Some(reason) = found.detached {
            session.saves().detach(BACKUP, reason);
        }
        match choice {
            ClockChoice::Host(host) => session.follow_clock(host.utc),
            ClockChoice::Entered(_) => session.follow_clock(utc()),
            ClockChoice::Fixed(_) => {}
        }
        Ok(Self {
            session,
            files,
            origin,
        })
    }
}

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

    fn state_hash(&mut self) -> Result<u64, StateError> {
        self.session.state_hash()
    }

    fn port_one_device(&self) -> Option<u32> {
        self.session.device(0)
    }

    fn port_two_device(&self) -> Option<u32> {
        self.session.device(1)
    }

    fn load_user(&mut self, bytes: &[u8]) -> Result<(), GuardError> {
        guarded_load(
            &mut self.session,
            StateContext::File,
            StateSource::Bytes(bytes),
        )?;
        self.finish_field();
        Ok(())
    }

    fn saves(&mut self) -> Option<&mut SaveSet> {
        Some(self.session.saves())
    }

    fn take_save_store(&mut self) -> Option<SaveStore> {
        self.files.take()
    }

    fn finish_field(&mut self) {
        if self.origin.source != ClockSource::Fixed {
            self.session.follow_clock(utc());
        }
    }

    fn save_clock(&mut self, id: SaveId, utc: u64) -> Option<Vec<u8>> {
        if id != BACKUP {
            return None;
        }
        self.session.save_clock(utc).map(encode)
    }

    fn save_clock_revision(
        &mut self,
        id: SaveId,
        revision: u64,
        sidecar: &[u8],
        utc: u64,
    ) -> Option<Vec<u8>> {
        if id != BACKUP {
            return None;
        }
        self.session
            .save_clock_revision(revision, sidecar, utc)
            .map(encode)
    }

    fn save_kept(&mut self, id: SaveId, revision: u64) {
        if id == BACKUP {
            self.session.save_kept(revision);
        }
    }

    fn clock_readings(&self) -> Vec<ClockReading> {
        vec![ClockReading {
            path: DevicePath::CONSOLE,
            origin: Some(self.origin),
            value: self.session.clock_value(),
        }]
    }
}

pub static RUNTIME: &dyn FamilyRuntime = &SegaSaturn;

struct SegaSaturn;

const PADS: &[DeviceDecl] = &[DeviceDecl {
    id: DIGITAL_PAD,
    label: "Digital pad",
    controls: Some(&PAD_CONTROLS),
    keys: None,
}];

const PORTS: &[PortDecl] = &[
    PortDecl {
        path: DevicePath::port(0),
        label: "Port 1",
        devices: PADS,
    },
    PortDecl {
        path: DevicePath::port(1),
        label: "Port 2",
        devices: PADS,
    },
    PortDecl {
        path: DevicePath::CONSOLE,
        label: "Console",
        devices: &[DeviceDecl {
            id: 0,
            label: "Console",
            controls: Some(&CONSOLE_CONTROLS),
            keys: None,
        }],
    },
];

const REGION: &str = "saturn.region";
const REGIONS: [(&str, &str, Area); 3] = [
    ("usa", "North America", Area::NorthAmerica),
    ("japan", "Japan", Area::Japan),
    ("europe", "Europe", Area::EuropePal),
];

fn region(config: &Config, key: &str) -> (&'static str, &'static str, Area) {
    let choice = config
        .game_options
        .get(key)
        .and_then(|row| row.get(REGION))
        .or_else(|| config.options.get(REGION));
    REGIONS
        .into_iter()
        .find(|&(key, _, _)| choice.is_some_and(|s| s == key))
        .unwrap_or(REGIONS[0])
}

impl FamilyRuntime for SegaSaturn {
    fn ports(&self) -> &'static [PortDecl] {
        PORTS
    }

    fn saves(&self) -> &'static [SaveDecl] {
        SAVES
    }

    fn clocks(&self) -> &'static [ClockDecl] {
        CLOCKS
    }

    fn console(&self, config: &Config, key: &str) -> &'static str {
        console_name(region(config, key).2)
    }

    fn options(&self) -> Vec<OptionDef> {
        vec![
            OptionDef {
                key: REGION.into(),
                label: "Console region".into(),
                description:
                    "Selects the boot ROM, video standard and console memory at the next start."
                        .into(),
                category: None,
                values: REGIONS
                    .into_iter()
                    .map(|(key, label, _)| OptionValue {
                        key: key.into(),
                        label: label.into(),
                    })
                    .collect(),
                default: REGIONS[0].0.into(),
                takes_effect_on_load: true,
                enhancement: Some(EnhancementClass::Configuration),
            },
            clock_start_option("saturn.rtc", Family::Saturn),
        ]
    }

    fn starts(&self) -> bool {
        true
    }

    fn check_medium(&self, role: &str, _: &Medium) -> Result<(), StartError> {
        Err(StartError::NoSlot { role: role.into() })
    }

    fn prepare(&self, start: &StartRequest<'_>) -> Result<Box<dyn FamilyStart>, StartError> {
        let content = start.content;
        if content.id.profile.key() != Family::Saturn.system().info().key
            || !content.id.media.is_empty()
            || !content.media.is_empty()
        {
            return Err(StartError::Content(
                "Saturn expects an imported CD or an empty drive".into(),
            ));
        }
        Ok(Box::new(Prepared::console(start)?))
    }
    /// Prepare a previously imported disc using its own region override.
    ///
    /// # Errors
    /// Returns the same firmware diagnostics as the empty console.
    fn prepare_disc(
        &self,
        config: &Config,
        folder: &std::path::Path,
        disc: &top_content::ResidentDisc,
    ) -> Result<crate::start::DiscStart, StartError> {
        let console = crate::tool::empty_console(Family::Saturn);
        let mut prepared = Prepared::console(&StartRequest {
            config,
            key: &crate::content_key::saturn_disc(disc.fingerprint()),
            firmware: folder,
            content: &console,
        })?;
        prepared.disc = Some(disc.toc().clone());
        let mut id = console.id;
        id.media.push(top_content::MediumId {
            role: "disc".into(),
            scheme: top_content::MediumScheme::Fingerprint,
            digest: disc.fingerprint(),
            size: u64::from(disc.toc().lead_out()) * (2352 + 96),
        });
        Ok(crate::start::DiscStart {
            id,
            start: Box::new(prepared),
        })
    }
}

/// Report the revision actually read, even when a player chose an older one.
fn firmware(start: &StartRequest<'_>, slot: Slot) -> Result<(Vec<u8>, ImageInUse), FirmwareError> {
    let refuse = |fault| FirmwareError {
        family: Family::Saturn,
        fault,
    };
    let image = Image {
        slot,
        len: slot.size(),
        sha1: images(slot).next().expect("stock Saturn slot").sha1,
    };
    let path = start
        .chosen_firmware(slot)
        .or_else(|| {
            Some(
                Folder::scan_for(start.firmware, &[slot])
                    .ok()?
                    .detected(slot)?
                    .path
                    .clone(),
            )
        })
        .ok_or_else(|| refuse(FirmwareFault::Missing(vec![image])))?;
    let (bytes, dump) = slot.read_identified(&path).map_err(|error| {
        refuse(FirmwareFault::Unusable {
            image,
            detail: error.kind().to_string(),
        })
    })?;
    let known = images(slot)
        .find(|rom| rom.sha1 == dump.sha1)
        .ok_or_else(|| {
            refuse(FirmwareFault::Wrong {
                image,
                found: dump.size,
                sha1: dump.sha1,
            })
        })?;
    Ok((
        bytes,
        (
            Image {
                sha1: known.sha1,
                ..image
            },
            Some(path),
        ),
    ))
}

#[derive(Clone)]
struct Prepared {
    label: &'static str,
    model: Model,
    rom: Vec<u8>,
    image: ImageInUse,
    choice: ClockChoice,
    disc: Option<top_core::CdMedia>,
}

impl Prepared {
    fn console(start: &StartRequest<'_>) -> Result<Self, FirmwareError> {
        let (_, label, area) = region(start.config, start.key);
        let model = Model::Sega(area);
        let slot = if area == Area::Japan {
            Slot::SaturnJapan
        } else {
            Slot::SaturnOverseas
        };
        let (rom, image) = firmware(start, slot)?;
        Ok(Self {
            label,
            model,
            rom,
            image,
            choice: ClockChoice::Fixed(CivilTime::Y2000),
            disc: None,
        })
    }

    fn boot(&self, saves: Option<SaveFolder>) -> io::Result<Console> {
        Console::start(
            self.model.profile(),
            &self.rom,
            self.choice,
            saves,
            self.disc.clone(),
        )
    }
}

impl FamilyStart for Prepared {
    fn session(&self) -> io::Result<Box<dyn CoreSession>> {
        Ok(Box::new(self.boot(None)?.session))
    }

    fn set_clock(&mut self, choice: ClockChoice) {
        self.choice = choice;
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

    fn expected_saves(&self) -> io::Result<Vec<(String, usize)>> {
        Ok(names(self.model.profile().area)?
            .memory
            .into_iter()
            .map(|name| (name, BACKUP_RAM_BYTES as usize))
            .collect())
    }

    fn facts(&self) -> StartFacts {
        StartFacts {
            model: Some(self.label),
            firmware: vec![self.image.clone()],
            ..StartFacts::default()
        }
    }
}

#[cfg(test)]
#[path = "saturn/tests.rs"]
mod tests;
