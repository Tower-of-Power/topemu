// SPDX-License-Identifier: MPL-2.0
use super::{
    Core, Environment, Format, MdLoadError, MdSettings, NonZeroU64, Session, abi, options, ptr,
};

use top_core::cartridge::Image;

pub(super) const GAME_SAVE_ID: u32 = 0x101;
pub(super) const ID: u32 = u32::from_be_bytes(*b"XBND");

// The ABI borrows a terminated table of immutable static C strings and arrays.
struct Registration<T>(T);
// SAFETY: these tables are immutable and all pointers target static data.
unsafe impl Sync for Registration<[abi::SubsystemInfo; 3]> {}
// SAFETY: these tables are immutable and all pointers target static data.
unsafe impl Sync for Registration<[abi::SubsystemRomInfo; 2]> {}
// SAFETY: these tables are immutable and all pointers target static data.
unsafe impl Sync for Registration<abi::SubsystemMemoryInfo> {}

static MODEM_SAVE: Registration<abi::SubsystemMemoryInfo> =
    Registration(abi::SubsystemMemoryInfo {
        extension: c"srm".as_ptr(),
        r#type: abi::RETRO_MEMORY_SAVE_RAM,
    });
static GAME_SAVE: Registration<abi::SubsystemMemoryInfo> = Registration(abi::SubsystemMemoryInfo {
    extension: c"srm".as_ptr(),
    r#type: GAME_SAVE_ID,
});
const SLOT: abi::SubsystemRomInfo = abi::SubsystemRomInfo {
    desc: c"XBAND (USA)".as_ptr(),
    valid_extensions: c"md|gen|bin|smd|mdx".as_ptr(),
    need_fullpath: false,
    block_extract: false,
    required: true,
    memory: &raw const MODEM_SAVE.0,
    num_memory: 1,
};
static ROMS: Registration<[abi::SubsystemRomInfo; 2]> = Registration([
    SLOT,
    abi::SubsystemRomInfo {
        desc: c"Mega Drive game".as_ptr(),
        memory: &raw const GAME_SAVE.0,
        num_memory: 1,
        ..SLOT
    },
]);
static NGCD_ROMS: Registration<[abi::SubsystemRomInfo; 2]> = Registration([
    abi::SubsystemRomInfo {
        desc: c"Neo Geo CD console profile".as_ptr(),
        valid_extensions: c"toml".as_ptr(),
        ..SLOT
    },
    abi::SubsystemRomInfo {
        desc: c"Neo Geo CD disc".as_ptr(),
        valid_extensions: super::ngcd::EXTENSIONS.as_ptr(),
        need_fullpath: true,
        block_extract: true,
        required: false,
        memory: ptr::null(),
        num_memory: 0,
    },
]);
static SUBSYSTEMS: Registration<[abi::SubsystemInfo; 3]> = Registration([
    abi::SubsystemInfo {
        desc: c"XBAND + Mega Drive game".as_ptr(),
        ident: c"xband".as_ptr(),
        roms: ROMS.0.as_ptr(),
        num_roms: 2,
        id: ID,
    },
    abi::SubsystemInfo {
        desc: c"Neo Geo CD console + disc".as_ptr(),
        ident: c"ngcd_console".as_ptr(),
        roms: NGCD_ROMS.0.as_ptr(),
        num_roms: 2,
        id: super::ngcd::ID,
    },
    abi::SubsystemInfo {
        desc: ptr::null(),
        ident: ptr::null(),
        roms: ptr::null(),
        num_roms: 0,
        id: 0,
    },
]);

pub(super) fn register(environment: Environment) {
    environment.publish(abi::RETRO_ENVIRONMENT_SET_SUBSYSTEM_INFO, &SUBSYSTEMS.0);
}

pub(super) fn option_visibility(environment: Environment, visible: bool) {
    environment.call(
        abi::RETRO_ENVIRONMENT_SET_CORE_OPTIONS_DISPLAY,
        &mut abi::CoreOptionDisplay {
            key: c"HACK-0022".as_ptr(),
            visible,
        },
    );
}

impl Core {
    pub(super) fn load_xband(&mut self, modem: &[u8], game: &[u8]) -> bool {
        if !self.initialized || self.loaded.is_some() {
            return false;
        }
        let mut settings = MdSettings::portable();
        settings.add_xband_hack();
        options::read_values(self.environment, &mut settings);
        let Some(tmss) = self.md_firmware(&settings) else {
            return false;
        };
        let loaded = Image::load(modem, Format::Auto)
            .and_then(|modem| Image::load(game, Format::Auto).map(|game| (modem, game)))
            .map_err(MdLoadError::Image)
            .and_then(|(modem, game)| {
                settings.load_xband(
                    modem,
                    game,
                    tmss,
                    NonZeroU64::MIN,
                    top_session::XbandSaveImages::default(),
                )
            });
        let session = match loaded {
            Ok(session) => session,
            Err(error) => {
                self.diagnostic(
                    abi::LogLevel::Error,
                    &format!("XBAND cartridge pair refused: {error:?}"),
                );
                return false;
            }
        };
        if session.xband_offline() {
            self.diagnostic(
                abi::LogLevel::Info,
                "XBAND disconnected modem status enabled (HACK-0022).",
            );
        }
        self.install_session(Session::Md(Box::new(session)), false)
    }
}
