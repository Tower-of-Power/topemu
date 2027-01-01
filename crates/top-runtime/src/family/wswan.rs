// SPDX-License-Identifier: MPL-2.0
//! One cartridge, one model's EEPROM and an optional cartridge clock
//! (ADR-0051 §8, ADR-0069 and ADR-0070).

use std::{io, num::NonZeroU64, sync::Arc};

use top_content::Family;
use top_core::wswan::{FIELD_TICKS, Footer, Mapper, SaveType, cartridge::SMALLEST_ROM};
use top_host_api::{
    CoreSession, DevicePath, FrameRef, HostEvent, HostEventKind, OptionDef, SaveDecl, SaveId, Time,
    clock::{CivilTime, ClockChoice, ClockDecl, ClockReading},
    wswan::Orientation,
};
use top_session::{
    PauseHandle, WswanSession,
    save_set::SaveSet,
    wswan::{
        BootError, CARTRIDGE, CLOCK_KEY, Cartridge, EEPROM, Images, MODEL_KEY, Model,
        ORIENTATION_KEY, OUTPUT_KEY, SAVES, console,
        devices::{CONSOLE, KEYS_ID, PAD, VERTICAL},
        model_option, orientation_option, output_option,
    },
};

use super::{DeviceDecl, FamilyRuntime, PortDecl, cartridge_clock, clock_start_option};
use crate::{
    BoxClock, FieldCadence, FixedVsyncField, FrameReceiver, Runtime, RuntimeOptions,
    config::Config,
    save_media::{Attached, FileSize, SaveFolder, SaveStore, utc},
    save_names::{Holder, SaveFiles, save_files},
    session::RuntimeSession,
    start::{FamilyStart, Medium, StartError, StartFacts, StartRequest},
};

pub static RUNTIME: &dyn FamilyRuntime = &WonderSwan;

struct WonderSwan;

const FIXED: ClockChoice = ClockChoice::Fixed(CivilTime::Y2000);
const CLOCKS: &[ClockDecl] = &[cartridge_clock(FIXED)];

const PORTS: &[PortDecl] = &[
    PortDecl {
        path: DevicePath::port(0),
        label: "Keys",
        devices: &[DeviceDecl {
            id: KEYS_ID,
            label: "WonderSwan keys",
            controls: Some(&PAD),
            keys: None,
        }],
    },
    PortDecl {
        path: DevicePath::CONSOLE,
        label: "Console",
        devices: &[DeviceDecl {
            id: 0,
            label: "Console",
            controls: Some(&CONSOLE),
            keys: None,
        }],
    },
];

/// The same two devices and binding keys, with defaults for the other grip.
pub const VERTICAL_PORTS: &[PortDecl] = &[
    PortDecl {
        devices: &[DeviceDecl {
            controls: Some(&VERTICAL),
            ..PORTS[0].devices[0]
        }],
        ..PORTS[0]
    },
    PORTS[1],
];

fn setting<'a>(config: &'a Config, key: &str, name: &str) -> Option<&'a str> {
    config
        .game_options
        .get(key)
        .and_then(|game| game.get(name))
        .or_else(|| config.options.get(name))
        .map(String::as_str)
}

fn selected(config: &Config, key: &str) -> Option<Model> {
    let choice = setting(config, key, MODEL_KEY)?;
    [Model::Aswan, Model::Sphinx, Model::Sphinx2]
        .into_iter()
        .find(|&model| console(model) == choice)
}

fn footer(image: &[u8]) -> Result<Footer, StartError> {
    Footer::from_rom(image)
        .filter(|_| image.len() >= SMALLEST_ROM)
        .ok_or_else(|| StartError::Content(Box::new(BootError::Cartridge)))
}

impl FamilyRuntime for WonderSwan {
    fn ports(&self) -> &'static [PortDecl] {
        PORTS
    }

    fn clocks(&self) -> &'static [ClockDecl] {
        CLOCKS
    }

    fn saves(&self) -> &'static [SaveDecl] {
        SAVES
    }

    fn console(&self, config: &Config, key: &str) -> &'static str {
        // With automatic selection a settings key alone cannot tell which
        // EEPROM a factory reset would erase.
        selected(config, key).map_or("", console)
    }

    fn has_console_memory(&self, _: &Config, _: &str) -> bool {
        true
    }

    fn options(&self) -> Vec<OptionDef> {
        vec![
            model_option(),
            clock_start_option(CLOCK_KEY, Family::Wswan),
            output_option(),
            orientation_option(),
        ]
    }

    fn starts(&self) -> bool {
        true
    }

    fn check_medium(&self, role: &str, medium: &Medium) -> Result<(), StartError> {
        if role != "cartridge" {
            return Err(StartError::NoSlot { role: role.into() });
        }
        footer(medium.bytes_for(role)?).map(drop)
    }

    fn prepare(&self, request: &StartRequest<'_>) -> Result<Box<dyn FamilyStart>, StartError> {
        Ok(Box::new(Start::prepare(request)?))
    }
}

#[derive(Clone)]
struct Start {
    model: Model,
    image: Arc<[u8]>,
    digest: [u8; 32],
    footer: Footer,
    choice: ClockChoice,
    options: Vec<HostEvent>,
}

impl Start {
    fn prepare(request: &StartRequest<'_>) -> Result<Self, StartError> {
        let [medium] = request.content.id.media.as_slice() else {
            return Err(StartError::Content(Box::new(BootError::Cartridge)));
        };
        let Some(Medium::Bytes(image)) = request.content.medium("cartridge") else {
            return Err(StartError::NoSlot {
                role: medium.role.clone(),
            });
        };
        let footer = footer(image)?;
        let default = if footer.colour() {
            Model::Sphinx
        } else {
            Model::Aswan
        };
        Ok(Self {
            model: selected(request.config, request.key).unwrap_or(default),
            image: image.clone(),
            digest: medium.digest,
            footer,
            choice: FIXED,
            options: [ORIENTATION_KEY, OUTPUT_KEY]
                .into_iter()
                .filter_map(|key| {
                    let value = setting(request.config, request.key, key)?;
                    Some(HostEvent {
                        at: None,
                        kind: HostEventKind::Option {
                            key: key.into(),
                            value: value.into(),
                        },
                    })
                })
                .collect(),
        })
    }

    /// Files and exact lengths for the parts fitted. A clock without
    /// memory owns just the .rtc file and locks that file (ADR-0070 C8).
    fn media(&self) -> io::Result<Vec<(SaveId, SaveFiles, usize)>> {
        let names = |id: SaveId, holder| {
            save_files("wswan", SAVES, id.decl.into(), holder)
                .map_err(|error| io::Error::other(format!("Save file name: {error:?}")))
        };
        let owner = names(EEPROM, Holder::Console(console(self.model)))?;
        let mut media = vec![(EEPROM, owner, self.model.internal_eeprom_bytes() as usize)];
        let length = match self.footer.save_type() {
            SaveType::Ram { bytes } => bytes,
            SaveType::Eeprom(part) => part.bytes(),
            SaveType::None | SaveType::Unknown(_) => 0,
        };
        let clock = self.footer.mapper() == Some(Mapper::Bandai2003);
        if length != 0 || clock {
            let mut files = names(CARTRIDGE, Holder::Content(self.digest))?;
            if !clock {
                files.clock = None;
            }
            if length == 0 {
                files.memory = None;
            }
            media.push((CARTRIDGE, files, length as usize));
        }
        Ok(media)
    }

    fn boot(&self, saves: Option<SaveFolder>) -> io::Result<Console> {
        let mut files = saves.map(SaveStore::open).transpose()?;
        let mut owner = Attached::default();
        let mut game = Attached::default();
        if let Some(store) = &mut files {
            for (id, names, size) in self.media()? {
                let found = store.attach(id, &names, FileSize::Exactly(size as u64))?;
                if id == EEPROM {
                    owner = found;
                } else {
                    game = found;
                }
            }
        }
        let invalid = |error| io::Error::new(io::ErrorKind::InvalidData, error);
        let cartridge = Cartridge::from_rom(self.image.as_ref().into())
            .map_err(|_| invalid(BootError::Cartridge))?;
        let images = Images {
            eeprom: owner.memory.as_deref(),
            cartridge: game.memory.as_deref(),
            clock: game.clock.as_deref(),
        };
        let mut session = WswanSession::boot(
            self.model,
            cartridge,
            None,
            images,
            self.choice,
            NonZeroU64::MIN,
        )
        .map_err(invalid)?;
        for event in &self.options {
            // Stale settings leave the default, as for the model.
            let _ = session.push_event(event.clone());
        }
        for (id, found) in [(EEPROM, owner), (CARTRIDGE, game)] {
            if let Some(why) = found.detached {
                session.saves().detach(id, why);
            }
        }
        Ok(Console { session, files })
    }
}

impl FamilyStart for Start {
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
        Ok(self
            .media()?
            .into_iter()
            .filter_map(|(_, names, size)| names.memory.map(|name| (name, size)))
            .collect())
    }

    fn facts(&self) -> StartFacts {
        StartFacts {
            model: Some(match self.model {
                Model::Aswan => "WonderSwan",
                Model::Sphinx => "WonderSwan Color",
                Model::Sphinx2 => "SwanCrystal",
            }),
            ..StartFacts::default()
        }
    }
}

struct Console {
    session: WswanSession,
    files: Option<SaveStore>,
}

impl RuntimeSession for Console {
    fn core(&mut self) -> &mut dyn CoreSession {
        &mut self.session
    }

    fn cut(&self) -> Time {
        self.session.cut()
    }

    fn ticks_per_second(&self) -> NonZeroU64 {
        WswanSession::ticks_per_second()
    }

    fn fixed_vsync_field(&self) -> Option<FixedVsyncField> {
        Some(FixedVsyncField {
            ticks: FIELD_TICKS,
            tolerance: 0,
        })
    }

    fn take_field_cadence(&mut self) -> Option<FieldCadence> {
        Some(FieldCadence {
            ticks: self.session.take_step_ticks()?,
            aligned: true,
        })
    }

    fn slot_ready(&self) -> bool {
        self.cut().edge != 0
    }

    fn pause_handle(&mut self) -> Option<PauseHandle> {
        Some(self.session.pause_handle())
    }

    fn active_lines(&self) -> Option<u32> {
        Some(self.session.av_info().height)
    }

    fn port_one_device(&self) -> Option<u32> {
        Some(KEYS_ID)
    }

    fn restored_picture(&self) -> Option<FrameRef<'_>> {
        Some(self.session.retained_picture())
    }

    fn video_view_picture(&self) -> Option<FrameRef<'_>> {
        self.restored_picture()
    }

    fn video_rotation(&self) -> top_gfx::Rotation {
        match self.session.orientation() {
            Orientation::Horizontal => top_gfx::Rotation::R0,
            Orientation::Vertical => top_gfx::Rotation::R90,
        }
    }

    fn saves(&mut self) -> Option<&mut SaveSet> {
        Some(self.session.saves())
    }

    fn take_save_store(&mut self) -> Option<SaveStore> {
        self.files.take()
    }

    fn finish_field(&mut self) {
        if self.session.clock_reading().is_some() {
            self.session.follow_clock(utc());
        }
    }

    fn clock_readings(&self) -> Vec<ClockReading> {
        self.session.clock_reading().into_iter().collect()
    }

    fn save_clock(&mut self, id: SaveId, utc: u64) -> Option<Vec<u8>> {
        if id == CARTRIDGE {
            self.session.save_clock(utc)
        } else {
            None
        }
    }
}

#[cfg(test)]
#[path = "wswan/tests.rs"]
mod tests;
