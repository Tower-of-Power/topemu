// SPDX-License-Identifier: MPL-2.0
//! The Game.com outside a session (ADR-0052): the keys and touch screen on
//! port 0, the memory that the console keeps (ADR-0070), firmware selection,
//! and starting a session.
//!
//! The console runs with its two own ROM images only; a start without them is
//! refused and names what is missing. The model is read when the game starts,
//! the colours apply at once.

use std::{io, num::NonZeroU64, sync::Arc};

use top_content::{Family, firmware::gamecom::IMAGES};
use top_core::gamecom::{EXTENDED_RAM_LEN, Media};
use top_host_api::{
    CoreSession, DevicePath, FrameRef, GunGeometry, OptionDef, PortSet, SaveDecl, StateError, Time,
    saves::{ClockPart, FirstImage, SaveForm, SaveOwner, SaveSize},
};
use top_session::{
    GAMECOM_MODEL_KEY, GAMECOM_PALETTE_KEY, GamecomBootError, GamecomFirmware, GamecomPalette,
    GamecomSession, PauseHandle,
    gamecom::{Cartridge, EXTENDED_RAM, GAMECOM_CONSOLE, Model, devices::CONSOLE},
    gamecom_option_schema,
    save_set::SaveSet,
};

use super::{DeviceDecl, FamilyRuntime, PortDecl};
use crate::{
    BoxClock, FrameReceiver, Runtime, RuntimeOptions,
    config::Config,
    save_media::{Attached, FileSize, SaveFolder, SaveStore},
    save_names::{Holder, SaveFiles, save_files},
    session::{RuntimeRewind, RuntimeSession, no_integrity_gate, runtime_rewind},
    start::{
        FamilyStart, FirmwareError, FirmwareFault, Image, ImageInUse, Medium, StartError,
        StartFacts, StartRequest,
    },
};

pub static RUNTIME: &dyn FamilyRuntime = &Gamecom;

struct Gamecom;

/// The places of the cartridges. The Pocket Pro has the first alone.
const SLOTS: [&str; 2] = ["cartridge", "cartridge.2"];

/// The RAM that the lithium cell keeps (U-4451). Its place in the list is that
/// of [`EXTENDED_RAM`].
const SAVES: &[SaveDecl] = &[SaveDecl {
    key: "extended-ram",
    label: "Console memory",
    owner: SaveOwner::Console,
    size: SaveSize::Fixed(0x2000),
    form: SaveForm::Raw,
    clock: ClockPart::None,
    extension: "sav",
    first: FirstImage::Fill(0),
}];

const PORTS: &[PortDecl] = &[PortDecl {
    path: DevicePath::port(0),
    label: "Console",
    devices: &[DeviceDecl {
        id: GAMECOM_CONSOLE,
        label: "Game.com keys and touch screen",
        controls: Some(&CONSOLE),
        keys: None,
    }],
}];

fn images() -> [Image; 2] {
    IMAGES.map(|(slot, image)| Image {
        slot,
        len: image.len as u64,
        sha1: image.sha1,
    })
}

/// The console that these settings choose, the game's own before those for all
/// games.
fn model(config: &Config, key: &str) -> Model {
    let game = config.game_options.get(key);
    let chosen = game
        .and_then(|game| game.get(GAMECOM_MODEL_KEY))
        .or_else(|| config.options.get(GAMECOM_MODEL_KEY));
    match chosen.map(String::as_str) {
        Some("pocket_pro") => Model::PocketPro,
        _ => Model::Original,
    }
}

/// The name of a model in the names of its files. Permanent.
const fn console_name(model: Model) -> &'static str {
    match model {
        Model::Original => "original",
        Model::PocketPro => "pocket-pro",
    }
}

/// The names of the files of a console's memory.
fn memory_files(model: Model) -> io::Result<SaveFiles> {
    let holder = Holder::Console(console_name(model));
    let row = usize::from(EXTENDED_RAM.decl);
    save_files("gamecom", SAVES, row, holder)
        .map_err(|error| io::Error::other(format!("Save file name: {error:?}")))
}

impl FamilyRuntime for Gamecom {
    fn ports(&self) -> &'static [PortDecl] {
        PORTS
    }

    fn saves(&self) -> &'static [SaveDecl] {
        SAVES
    }

    fn console(&self, config: &Config, key: &str) -> &'static str {
        console_name(model(config, key))
    }

    fn options(&self) -> Vec<OptionDef> {
        gamecom_option_schema()
    }

    fn starts(&self) -> bool {
        true
    }

    fn check_medium(&self, _role: &str, Medium::Bytes(image): &Medium) -> Result<(), StartError> {
        match Cartridge::new((**image).into()) {
            Ok(_) => Ok(()),
            Err(error) => Err(StartError::Content(Box::new(GamecomBootError::Cartridge(
                error,
            )))),
        }
    }

    fn prepare(&self, start: &StartRequest<'_>) -> Result<Box<dyn FamilyStart>, StartError> {
        let model = model(start.config, start.key);
        let mut cartridges = [None, None];
        for (index, role) in SLOTS.into_iter().enumerate() {
            let Some(medium @ Medium::Bytes(image)) = start.content.medium(role) else {
                continue;
            };
            if index >= usize::from(model.slots()) {
                return Err(StartError::NoSlot { role: role.into() });
            }
            self.check_medium(role, medium)?;
            cartridges[index] = Some(image.clone());
        }
        let (firmware, paths) = firmware(start)?;
        Ok(Box::new(Start {
            model,
            palette: start
                .option(GAMECOM_PALETTE_KEY)
                .and_then(GamecomPalette::from_key)
                .unwrap_or_default(),
            firmware,
            paths,
            cartridges,
        }))
    }
}

fn firmware(start: &StartRequest<'_>) -> Result<(GamecomFirmware, Vec<ImageInUse>), FirmwareError> {
    let images = images();
    let files = start.read_firmware(Family::Gamecom, &images)?;
    let (bytes, paths): (Vec<_>, Vec<_>) = files.into_iter().unzip();
    // Each slot has verified its image, so both are there.
    GamecomFirmware::find(bytes.into_iter().map(Vec::into_boxed_slice))
        .map(|firmware| {
            let paths = paths.into_iter().map(Some);
            (firmware, images.into_iter().zip(paths).collect())
        })
        .map_err(|_| FirmwareError {
            family: Family::Gamecom,
            fault: FirmwareFault::Missing(images.to_vec()),
        })
}

/// A console and the file of its memory, until the driver takes it.
struct Console {
    session: GamecomSession,
    files: Option<SaveStore>,
}

/// Switches a console on with its memory in the folder `saves`. Every game on
/// the same model has the same one. Without a folder the memory is new and goes
/// to no file.
fn open(
    model: Model,
    media: Media,
    palette: GamecomPalette,
    saves: Option<SaveFolder>,
) -> io::Result<Console> {
    let mut files = saves.map(SaveStore::open).transpose()?;
    let found = match &mut files {
        Some(store) => {
            let size = FileSize::Exactly(EXTENDED_RAM_LEN as u64);
            store.attach(EXTENDED_RAM, &memory_files(model)?, size)?
        }
        None => Attached::default(),
    };
    let memory = found.memory.as_deref();
    let mut session = GamecomSession::boot_kept(model, media, memory, palette, NonZeroU64::MIN)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
    if let Some(why) = found.detached {
        session.saves().detach(EXTENDED_RAM, why);
    }
    Ok(Console { session, files })
}

/// Everything a start needs.
#[derive(Clone)]
struct Start {
    model: Model,
    palette: GamecomPalette,
    firmware: GamecomFirmware,
    /// The files of the internal ROM and the system ROM.
    paths: Vec<ImageInUse>,
    cartridges: [Option<Arc<[u8]>>; 2],
}

impl Start {
    fn boot(&self, saves: Option<SaveFolder>) -> io::Result<Console> {
        let cartridges = self
            .cartridges
            .each_ref()
            .map(|image| image.as_deref().map(Into::into));
        let media = self
            .firmware
            .clone()
            .media(cartridges)
            .map_err(|error| io::Error::other(error.to_string()))?;
        open(self.model, media, self.palette, saves)
    }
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

    fn expected_save(&self) -> io::Result<Option<(String, usize)>> {
        Ok(memory_files(self.model)?
            .memory
            .map(|name| (name, EXTENDED_RAM_LEN)))
    }

    fn facts(&self) -> StartFacts {
        StartFacts {
            model: Some(match self.model {
                Model::Original => "Game.com",
                Model::PocketPro => "Game.com Pocket Pro",
            }),
            firmware: self.paths.clone(),
            ..StartFacts::default()
        }
    }
}

runtime_rewind!(GamecomSession, no_integrity_gate);

impl RuntimeSession for Console {
    fn core(&mut self) -> &mut dyn CoreSession {
        &mut self.session
    }

    fn cut(&self) -> Time {
        self.session.cut()
    }

    fn ticks_per_second(&self) -> NonZeroU64 {
        GamecomSession::ticks_per_second()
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

    fn software_gun_geometry(&self) -> Option<GunGeometry> {
        Some(GamecomSession::gun_geometry())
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
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use top_content::{
        Profile,
        firmware::{Slot, gamecom::SYSTEM_LEN},
    };
    use top_host_api::{
        StateContext, StateSource,
        controls::{PointerRole, Surface},
    };

    use super::{
        super::{check_ports, check_saves},
        *,
    };
    use crate::{
        HostPointer, PortStatus, attachment::image_medium, config::Config, save_media,
        start::Content, tests::Scratch,
    };

    static IMAGE: [u8; 0x8000] = [0xa1; 0x8000];

    /// Firmware with HALT at the reset address.
    fn media() -> Media {
        let mut internal = vec![0xff; 0x1000];
        // HALT, then BR T back to it.
        internal[0x20..][..3].copy_from_slice(&[0xf1, 0xd8, 0xfd]);
        Media {
            internal_rom: internal.into(),
            system_rom: vec![0; 0x4_0000].into(),
            cartridges: [None, None],
        }
    }

    fn start_console(model: Model, dir: Option<&Path>) -> Console {
        let dir = dir.map(|dir| dir.to_owned().into());
        open(model, media(), GamecomPalette::Grey, dir).unwrap()
    }

    /// Writes what waits and switches the console off.
    fn off(mut console: Console) {
        let mut media = save_media::SaveMedia::take(&mut console).unwrap().unwrap();
        media
            .commit(std::time::Duration::ZERO, &mut console)
            .unwrap();
        media.close(&mut console).unwrap();
    }

    fn save(console: &mut Console, fill: u8) {
        console
            .session
            .saves()
            .confirm(EXTENDED_RAM, &[fill; 0x2000]);
    }

    fn names(dir: &Path) -> Vec<String> {
        let mut names: Vec<_> = std::fs::read_dir(dir)
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .filter(|path| path.extension().is_some_and(|extension| extension == "sav"))
            .map(|path| path.file_name().unwrap().to_str().unwrap().to_owned())
            .collect();
        names.sort();
        names
    }

    fn content(roles: &[&str]) -> Content {
        let media = roles
            .iter()
            .map(|role| (image_medium(role, &IMAGE), Medium::Bytes(IMAGE.into())));
        Content::new(Profile::from_key("tiger.gamecom").unwrap(), media)
    }

    fn refused(config: &Config, content: &Content, firmware: &Path) -> StartError {
        let request = StartRequest {
            config,
            key: "game",
            content,
            firmware,
        };
        Gamecom
            .prepare(&request)
            .err()
            .expect("no firmware is here")
    }

    fn fault(error: StartError) -> FirmwareFault {
        let StartError::Firmware(error) = error else {
            panic!("{error}");
        };
        error.fault
    }

    #[test]
    fn the_memory_is_declared_as_the_console_has_it() {
        check_saves("gamecom", SAVES).unwrap();
        let session = start_console(Model::Original, None).session;
        let ram = session.extended_ram();
        assert_eq!(
            SAVES[0].size,
            SaveSize::Fixed(u32::try_from(ram.len()).unwrap())
        );
        assert!(ram.iter().all(|&byte| byte == 0));
    }

    #[test]
    fn the_list_is_what_the_session_answers_and_the_stylus_is_the_host_pointer() {
        let mut session = GamecomSession::boot_media(
            Model::Original,
            Media {
                internal_rom: vec![0xff; 0x1000].into(),
                system_rom: vec![0; 0x4_0000].into(),
                cartridges: [None, None],
            },
            GamecomPalette::Grey,
            NonZeroU64::MIN,
        )
        .unwrap();
        assert_eq!(check_ports(PORTS, session.ports()), Ok(()));
        assert_eq!(
            PortStatus::read(session.ports()).pointer,
            Some(HostPointer {
                port: 0,
                role: PointerRole::Contact,
                surface: Surface::Picture,
            })
        );
    }

    #[test]
    fn a_console_keeps_its_memory_and_another_model_has_its_own() {
        let dir = Scratch::new();
        off(start_console(Model::Original, Some(&dir.0)));
        assert_eq!(names(&dir.0), [""; 0], "a first image makes no file");

        for (model, fill) in [(Model::Original, 1), (Model::PocketPro, 2)] {
            let mut console = start_console(model, Some(&dir.0));
            save(&mut console, fill);
            off(console);
        }
        assert_eq!(
            names(&dir.0),
            [
                "gamecom-extended-ram-original.sav",
                "gamecom-extended-ram-pocket-pro.sav"
            ]
        );
        let console = start_console(Model::Original, Some(&dir.0));
        assert_eq!(console.session.extended_ram(), [1; 0x2000]);
        off(console);

        let files = memory_files(Model::Original).unwrap();
        assert!(save_media::reset(&dir.0, &files).unwrap());
        let console = start_console(Model::Original, Some(&dir.0));
        assert_eq!(console.session.extended_ram(), [0; 0x2000], "as new");
        off(console);
        let console = start_console(Model::PocketPro, Some(&dir.0));
        assert_eq!(console.session.extended_ram(), [2; 0x2000]);
        off(console);

        let path = dir.0.join("gamecom-extended-ram-pocket-pro.sav");
        std::fs::write(&path, [0; 12]).unwrap();
        let refused = open(
            Model::PocketPro,
            media(),
            GamecomPalette::Grey,
            Some(dir.0.clone().into()),
        );
        let refused = refused.err().unwrap().to_string();
        assert!(refused.contains("12 bytes"), "{refused}");
    }

    /// Exercise the whole path from bus writes to a file and back. The
    /// replacement cartridge sees both writes before executing anything.
    #[test]
    fn cpu_and_dma_writes_survive_a_cartridge_change() {
        use crate::tool::{Frame, run_frame};

        let dir = Scratch::new();
        let boot = |fill: u8| {
            let mut images = media();
            images.cartridges[0] = Some(Cartridge::new(vec![fill; 0x8000].into()).unwrap());
            let set = |file, value| [0x58, value, file];
            let program = [
                set(2, 0xe0).as_slice(),
                &set(3, 0),
                &set(4, 0x5a),
                &[0x39, 0x22], // MOV @RR2, R4 stores 5Ah at E000h.
                &set(0x39, 252),
                &set(0x3a, 127),     // DMA destination at byte 1FFFh.
                &set(0x37, 3),       // Four pixels from zeroed video RAM.
                &set(0x3b, 2),       // Map colour zero to two.
                &set(0x34, 0x87),    // Video to extended RAM, overwrite.
                &[0xf1, 0xd8, 0xfd], // HALT loop.
            ]
            .concat();
            images.internal_rom[0x20..][..program.len()].copy_from_slice(&program);
            let folder = Some(dir.0.clone().into());
            open(Model::Original, images, GamecomPalette::Grey, folder).unwrap()
        };
        let mut first = boot(1);
        // The oscillator warms up for nearly two frames.
        let frame = run_frame(first.core(), &Frame::default()).unwrap();
        run_frame(first.core(), &frame).unwrap();
        let mut expected = vec![0; EXTENDED_RAM_LEN];
        expected[0] = 0x5a;
        expected[0x1fff] = 0xaa;
        assert_eq!(first.session.extended_ram(), expected);
        off(first);

        let path = dir.0.join("gamecom-extended-ram-original.sav");
        assert_eq!(std::fs::read(path).unwrap(), expected);
        let mut second = boot(2);
        assert_eq!(second.session.extended_ram(), expected);
        assert!(second.session.saves().offer(EXTENDED_RAM).is_none());
        off(second);
    }

    /// A state of a console with other contents, as every state from before the
    /// memory had a file.
    #[test]
    fn a_state_loads_whatever_the_console_keeps_and_leaves_the_file() {
        let dir = Scratch::new();
        let mut old = start_console(Model::Original, None).session;
        let state = crate::session::save_file(&mut old).unwrap();
        let mut console = start_console(Model::Original, Some(&dir.0));
        save(&mut console, 5);
        off(console);
        let mut console = start_console(Model::Original, Some(&dir.0));
        let source = StateSource::Bytes(&state);
        console
            .core()
            .load_state(StateContext::File, source)
            .unwrap();
        assert_eq!(console.session.extended_ram(), [0; 0x2000]);
        assert!(console.session.saves().detached(EXTENDED_RAM).is_some());
        off(console);
        let console = start_console(Model::Original, Some(&dir.0));
        assert_eq!(console.session.extended_ram(), [5; 0x2000]);
        off(console);
    }

    #[test]
    fn a_refusal_names_images_by_length_and_digest() {
        let dir = tempfile::tempdir().unwrap();
        let mut config = Config::default();
        let content = content(&SLOTS[..1]);
        let missing = FirmwareFault::Missing(images().to_vec());
        let error = refused(&config, &content, dir.path());
        for (_, image) in IMAGES {
            assert!(error.to_string().contains(image.sha1), "{error}");
            assert!(error.to_string().contains(&image.len.to_string()));
        }
        assert_eq!(fault(error), missing);

        // The right size with the wrong contents is no image of the console,
        // whether it was found or chosen.
        let path = dir.path().join("private-name.bin");
        std::fs::write(&path, vec![0; usize::try_from(SYSTEM_LEN).unwrap()]).unwrap();
        assert_eq!(fault(refused(&config, &content, dir.path())), missing);
        let system = Slot::GamecomSystem;
        let chosen = path.to_str().unwrap().into();
        config.bios.insert(system.key().into(), chosen);
        let error = refused(&config, &content, dir.path());
        assert!(!error.to_string().contains("private-name"), "{error}");
        assert!(matches!(
            fault(error),
            FirmwareFault::Unusable { image, .. } if image.slot == system
        ));
    }

    /// The cartridges are looked at before the firmware, which is not here.
    #[test]
    fn a_games_own_model_wins_over_the_general_one() {
        let mut config = Config::default();
        let content = content(&SLOTS);
        let nowhere = Path::new("");
        let one_slot = |config: &Config| match refused(config, &content, nowhere) {
            StartError::NoSlot { role } => {
                assert_eq!(role, SLOTS[1]);
                true
            }
            StartError::Firmware(_) => false,
            error => panic!("{error}"),
        };
        let key = GAMECOM_MODEL_KEY.to_owned();
        assert!(!one_slot(&config), "the first console has two slots");
        config.options.insert(key.clone(), "pocket_pro".into());
        assert!(one_slot(&config));
        let own = config.game_options.entry("game".into()).or_default();
        own.insert(key, "original".into());
        assert!(!one_slot(&config));
    }
}
