// SPDX-License-Identifier: MPL-2.0
mod audio;
mod ext;
mod input;
mod memory;
mod message;
mod neogeo;
mod nes;
mod ngcd;
mod options;
mod pcfx;
mod state;
mod video;
mod xband;

#[cfg(test)]
#[path = "../tests/support/md_mix.rs"]
mod md_mix;
#[cfg(test)]
mod sc_tests;

#[cfg(feature = "loopback")]
#[path = "../tests/support/dac.rs"]
mod synthetic;

#[cfg(feature = "loopback")]
#[path = "../tests/support/ngcd.rs"]
mod ngcd_fixture;

use std::{
    ffi::{CStr, CString, c_char, c_void},
    io::Read,
    num::NonZeroU64,
    path::{Path, PathBuf},
    ptr, slice,
    sync::Mutex,
};

use sha2::{Digest, Sha256};
use top_cart::identify::{
    Family, FamilyError, FamilyProvenance, FileName, Foreign, PBC_KEY, PBC_LABEL, identify_family,
};
use top_core::nes::prelude::*;
use top_core::{Md, MdLoadError, cartridge::Format};
use top_gfx::deinterlace::{Deinterlacer, Interlace};
use top_host_api::{
    CoreSession, Effect, EffectSink, ExecutionPhase, FrameOutputs, OptionSet, PixelFormat,
    ResetKind, RunControl, VideoOut,
};
use top_libretro_abi as abi;
use top_session::{
    INTERLACE_KEY, MdSettings, NativeSession, SmsBios, SmsBoard, SmsBoardChoice, SmsSession,
    SmsSettings, TMSS_KEY,
};

use audio::{Audio, Delivery};
use memory::Mirrors;

#[derive(Clone, Copy, Default)]
struct Environment(Option<abi::Environment>);

impl Environment {
    fn call<T>(self, command: u32, data: &mut T) -> bool {
        // SAFETY: each caller provides the published payload for its command.
        self.0
            .is_some_and(|callback| unsafe { callback(command, ptr::from_mut(data).cast()) })
    }

    /// Passes static data the frontend only reads and may keep.
    fn publish<T>(self, command: u32, data: &'static T) -> bool {
        // SAFETY: the command's payload is const in the header, so the
        // frontend never writes through this pointer.
        self.0.is_some_and(|callback| unsafe {
            callback(command, ptr::from_ref(data).cast_mut().cast())
        })
    }

    fn query(self, command: u32) -> bool {
        // SAFETY: callers use commands permitting a null capability query.
        self.0
            .is_some_and(|callback| unsafe { callback(command, ptr::null_mut()) })
    }
}

struct NoEffects;

impl EffectSink for NoEffects {
    fn stage(&mut self, _: Effect) {}
}

enum Session {
    Mars(Box<NativeSession<top_core::S32x>>),
    Md(Box<NativeSession<Md>>),
    Sms(Box<SmsSession>),
    Ngcd(Box<top_session::NgcdSession>),
    NeoGeo(Box<top_session::NeoGeoSession>),
    Nes(Box<nes::LoadedNes>),
    Pcfx(Box<pcfx::LoadedPcfx>),
}

impl Session {
    fn region(&self) -> u32 {
        let pal = match self {
            Self::Md(session) => session.is_pal(),
            Self::Mars(session) => session.is_pal(),
            Self::Sms(session) => session.board().is_pal(),
            Self::Nes(nes) => matches!(
                nes.session.system().nes_config().profile,
                top_core::nes::NesConsoleProfile::PalNes | top_core::nes::NesConsoleProfile::Dendy
            ),
            Self::NeoGeo(session) => session.tv_standard() == top_core::neogeo::TvStandard::Pal,
            Self::Ngcd(_) | Self::Pcfx(_) => false,
        };
        if pal {
            abi::RETRO_REGION_PAL
        } else {
            abi::RETRO_REGION_NTSC
        }
    }

    fn md_settings(&self) -> Option<&MdSettings> {
        match self {
            Self::Md(s) => Some(s.settings()),
            Self::Mars(s) => Some(s.settings()),
            Self::Sms(_) | Self::Ngcd(_) | Self::NeoGeo(_) | Self::Nes(_) | Self::Pcfx(_) => None,
        }
    }

    fn dither_settings(&self, environment: Environment) -> top_gfx::dither::Dither {
        let geometry = match self {
            Session::Md(session) => Some(session.gun_geometry()),
            Session::Mars(session) => Some(session.gun_geometry()),
            Session::Sms(session) => session.gun_geometry(),
            Session::Ngcd(_) | Session::NeoGeo(_) | Session::Nes(_) | Session::Pcfx(_) => {
                return top_gfx::dither::Dither::default();
            }
        };
        top_gfx::dither::Dither::native(
            options::dither_mode(environment),
            geometry,
            matches!(self, Session::Mars(_)).then_some(top_host_api::S32xView::Composite),
        )
    }

    fn execution_phase(&self) -> ExecutionPhase {
        match self {
            // For NGCD the frontend owns retention and SAVE_RAM writes.
            // Leave native card confirmation to the native host.
            Self::Ngcd(_) => ExecutionPhase::Replay,
            // Neo Geo uses Retained only when its durable neogeo_persist store is open.
            Self::NeoGeo(session) if session.saves().is_none() => ExecutionPhase::Replay,
            Self::Md(_)
            | Self::Mars(_)
            | Self::Sms(_)
            | Self::NeoGeo(_)
            | Self::Nes(_)
            | Self::Pcfx(_) => ExecutionPhase::Retained,
        }
    }

    fn as_core(&self) -> &dyn CoreSession {
        match self {
            Self::Md(session) => session.as_ref(),
            Self::Mars(session) => session.as_ref(),
            Self::Sms(session) => session.as_ref(),
            Self::Ngcd(session) => session.as_ref(),
            Self::NeoGeo(session) => session.as_ref(),
            Self::Nes(loaded) => &loaded.session,
            Self::Pcfx(loaded) => &loaded.session,
        }
    }

    fn as_core_mut(&mut self) -> &mut dyn CoreSession {
        match self {
            Self::Md(session) => session.as_mut(),
            Self::Mars(session) => session.as_mut(),
            Self::Sms(session) => session.as_mut(),
            Self::Ngcd(session) => session.as_mut(),
            Self::NeoGeo(session) => session.as_mut(),
            Self::Nes(loaded) => &mut loaded.session,
            Self::Pcfx(loaded) => &mut loaded.session,
        }
    }
}

struct Loaded {
    session: Session,
    av: abi::SystemAvInfo,
    format: PixelFormat,
    presenter: Deinterlacer,
    dither: top_gfx::dither::Filter,
    packed: Vec<u16>,
    delivery: Option<Delivery>,
    dropped: u64,
    /// `retro_serialize_size`, fixed from load to unload (frontend plan 3.2).
    state_size: usize,
    mirrors: Mirrors,
    sc_keyboard: bool,
    neogeo_store: Option<neogeo::PersistStore>,
    neogeo_crop_304: bool,
    neogeo_crop_buf: Vec<u8>,
    /// The text each extension table lends last, freed at unload.
    ext_text: [CString; 3],
}

struct Core {
    environment: Environment,
    menu_options: Option<MdSettings>,
    video: Option<abi::VideoRefresh>,
    sample: Option<abi::AudioSample>,
    batch: Option<abi::AudioSampleBatch>,
    poll: Option<abi::InputPoll>,
    input: Option<abi::InputState>,
    log: Option<abi::Log>,
    devices: [u32; input::PORTS.len()],
    bitmask: bool,
    can_dupe: bool,
    initialized: bool,
    disc_delivery: ngcd::ContentDelivery,
    ngcd_menu_profile: ngcd::MenuProfile,
    loaded: Option<Loaded>,
}

impl Core {
    const fn new() -> Self {
        Self {
            environment: Environment(None),
            menu_options: None,
            video: None,
            sample: None,
            batch: None,
            poll: None,
            input: None,
            log: None,
            devices: [abi::RETRO_DEVICE_JOYPAD; input::PORTS.len()],
            bitmask: false,
            can_dupe: false,
            initialized: false,
            disc_delivery: ngcd::ContentDelivery::Legacy,
            ngcd_menu_profile: ngcd::MenuProfile::EMPTY,
            loaded: None,
        }
    }

    fn init(&mut self) {
        self.bitmask = self
            .environment
            .query(abi::RETRO_ENVIRONMENT_GET_INPUT_BITMASKS);
        let mut log = abi::LogCallback::default();
        self.log = self
            .environment
            .call(abi::RETRO_ENVIRONMENT_GET_LOG_INTERFACE, &mut log)
            .then_some(log.log)
            .flatten();
        let mut can_dupe = false;
        self.can_dupe = self
            .environment
            .call(abi::RETRO_ENVIRONMENT_GET_CAN_DUPE, &mut can_dupe)
            && can_dupe;
        if !nes::FILTERED && !pcfx::FILTERED {
            input::register_keyboard(self.environment);
        }
        self.initialized = true;
    }

    fn missing_svp_irom(&self) {
        if let Some(log) = self.log {
            // SAFETY: a valid frontend log callback and static format with no arguments.
            unsafe {
                log(abi::LogLevel::Error, c"TopEmu: expected 2048-byte svp.bin (SVP internal ROM) in the system directory.\n".as_ptr());
            }
        }
        message::notify(
            self.environment,
            "Place the 2,048-byte SVP internal ROM (svp.bin) in the libretro system directory.",
        );
    }

    #[allow(clippy::too_many_lines)] // Resolve content and register its loaded ABI state together.
    fn load(&mut self, name: FileName<'_>, bytes: &[u8]) -> bool {
        if !self.initialized || self.loaded.is_some() {
            return false;
        }
        let key = options::family_key(self.environment);
        let choice = options::family(key.as_deref());
        let resolution =
            identify_family(name, bytes, bytes.len() as u64, None).and_then(|candidates| {
                candidates.resolve_launch(choice, key.as_deref() == Some(PBC_KEY))
            });
        let resolution = match resolution {
            Ok(resolution) => resolution,
            Err(error) => {
                let reason = match error {
                    // Do not ask for a choice the core option cannot make.
                    FamilyError::Ambiguous { first, second }
                        if !options::offers(first) && !options::offers(second) =>
                    {
                        format!(
                            "{} or {} cartridge playback is unavailable in this build.",
                            family_label(first),
                            family_label(second),
                        )
                    }
                    FamilyError::Ambiguous { first, second } => format!(
                        "Ambiguous cartridge ({} or {}). Set Cartridge system in Core Options and retry.",
                        family_label(first), family_label(second),
                    ),
                    FamilyError::AmbiguousAtari => format!("{error} Set Cartridge system in Core Options and retry."),
                    FamilyError::Foreign(Foreign::NotCartridge) => {
                        "Could not identify a supported cartridge. For a raw cartridge, set Cartridge system in Core Options and retry.".into()
                    }
                    FamilyError::Foreign(_) => error.to_string(),
                };
                self.diagnostic(abi::LogLevel::Error, &reason);
                return false;
            }
        };
        let payload = resolution.payload;
        let session = if resolution.pbc {
            let Some(session) = self.load_pbc(bytes) else {
                return false;
            };
            Session::Md(Box::new(session))
        } else {
            match payload.family {
                Family::NeoGeoCd => return false,
                Family::MegaDrive => {
                    let Some(session) = self.load_md(bytes) else {
                        return false;
                    };
                    Session::Md(Box::new(session))
                }
                family @ (Family::MasterSystem | Family::GameGear) => {
                    let Some(session) = self.load_sms(bytes, family, key.as_deref()) else {
                        return false;
                    };
                    Session::Sms(Box::new(session))
                }
                family @ (Family::Sg1000 | Family::Sc3000) => {
                    let Some(session) = self.load_sg(bytes, family, key.as_deref()) else {
                        return false;
                    };
                    Session::Sms(Box::new(session))
                }
                Family::S32x => match self.load_mars(bytes) {
                    Ok(s) => Session::Mars(s),
                    Err(error) => {
                        self.diagnostic(abi::LogLevel::Error, &error.to_string());
                        return false;
                    }
                },
                // Pocket, Neo Geo, Game Boy, Lynx, SNES, NES and PC Engine have separate libretro work (#314, #968, #275, #449, #866, #586).
                // A new family is not supported here until it has some.
                family => {
                    let error = top_session::UnsupportedCartridgeFamily(family.label());
                    self.diagnostic(abi::LogLevel::Error, &error.to_string());
                    return false;
                }
            }
        };
        if !resolution.pbc && payload.conflicting_hints {
            let family = family_label(payload.family);
            if payload.provenance == FamilyProvenance::Explicit {
                self.diagnostic(
                    abi::LogLevel::Warn,
                    &format!("You chose {family}, but this file looks like it is for another system. Choose Auto if it does not start."),
                );
            } else if let Some(log) = self.log {
                let message = CString::new(format!(
                    "TopEmu: Auto selected {family} from the matching extension and header. Both Mega Drive and TMR SEGA headers were found."
                ))
                .expect("diagnostic text");
                // SAFETY: a static format and one live NUL-terminated argument.
                unsafe { log(abi::LogLevel::Info, c"%s\n".as_ptr(), message.as_ptr()) };
            }
        }
        if let Session::Md(md) = &session
            && !md.is_pbc()
        {
            if md.using_svp_cartridge_boot() {
                message::notify(
                    self.environment,
                    "SVP internal ROM not found. Running without it (HACK-0010). Place svp.bin in the system directory for full accuracy.",
                );
            }
            if !md.using_svp_cartridge_boot()
                || md
                    .integrity()
                    .hacks
                    .iter()
                    .any(|key| key == top_session::SVP_CLOCK_KEY)
            {
                message::loaded(self.environment, md);
            }
        }
        self.install_session(
            session,
            resolution.pbc || payload.family != Family::MegaDrive,
        )
    }

    fn install_session(&mut self, mut session: Session, hide_md_options: bool) -> bool {
        input::reconcile(&mut session, self.devices);
        let state_size = match &mut session {
            Session::Md(session) => session.host_state_size(),
            Session::Mars(session) => session.host_state_size(),
            Session::Sms(session) => session.host_state_size(),
            Session::Ngcd(session) => session.host_state_size(),
            Session::NeoGeo(session) => session.host_state_size(),
            Session::Nes(loaded) => loaded.session.host_state_size(),
            Session::Pcfx(loaded) => loaded.session.host_state_size(),
        };
        let Ok(state_size) = state_size else {
            return false;
        };
        if !nes::FILTERED && !pcfx::FILTERED {
            options::pbc_visibility(self.environment, hide_md_options);
            xband::option_visibility(
                self.environment,
                matches!(&session, Session::Md(md) if md.is_xband_pair()),
            );
        }
        input::register_loaded(self.environment, &mut session);
        // Declare RA support per ADR-0022 §4; ignore refusal gracefully so
        // decline-everything hosts keep loading normally.
        let mut support_achievements = supports_achievements(&session);
        self.environment.call(
            abi::RETRO_ENVIRONMENT_SET_SUPPORT_ACHIEVEMENTS,
            &mut support_achievements,
        );
        let mirrors = Mirrors::new(&mut session);
        mirrors.publish(self.environment, &session);
        self.loaded = Some(Loaded {
            av: video::av(session.as_core().av_info()),
            session,
            format: video::negotiate(self.environment),
            presenter: Deinterlacer::default(),
            dither: top_gfx::dither::Filter::default(),
            packed: Vec::new(),
            delivery: None,
            dropped: 0,
            state_size,
            mirrors,
            sc_keyboard: true,
            neogeo_store: None,
            neogeo_crop_304: false,
            neogeo_crop_buf: Vec::new(),
            ext_text: Default::default(),
        });
        true
    }

    fn diagnostic(&self, level: abi::LogLevel, reason: &str) {
        let message = CString::new(format!("TopEmu: {reason}")).expect("diagnostic text");
        if !message::diagnostic(self.environment, &message, level)
            && let Some(log) = self.log
        {
            // SAFETY: a static format and one live NUL-terminated argument.
            unsafe { log(level, c"%s\n".as_ptr(), message.as_ptr()) };
        }
    }

    fn load_sms(&self, bytes: &[u8], family: Family, key: Option<&str>) -> Option<SmsSession> {
        let board = if family == Family::GameGear {
            SmsBoard::GameGear3155378Ntsc
        } else {
            SmsBoard::for_sms_cartridge_with_tv(bytes, key, options::pal_tv(self.environment))
        };
        let cartridge_board = options::sms_board(self.environment).unwrap_or_else(|key| {
            self.diagnostic(
                abi::LogLevel::Warn,
                &format!("Unknown cartridge board {key:?}. Using Auto."),
            );
            top_session::SmsBoardChoice::default()
        });
        let global = options::enhanced_psg_override(self.environment);
        let explicit = options::enhanced_psg_game(self.environment);
        let saved =
            match enhanced_psg_preference(self.environment, Sha256::digest(bytes).into(), explicit)
            {
                Ok(enabled) => enabled,
                Err(error) => {
                    self.diagnostic(
                        abi::LogLevel::Warn,
                        &format!("Could not store or read Enhanced PSG for this game. {error}"),
                    );
                    explicit.unwrap_or(false)
                }
            };
        let enabled = global.resolve(saved);
        let settings = SmsSettings::new(board)
            .with_enhanced_psg(enabled)
            .with_cartridge_board(cartridge_board)
            .with_swap_eyes(options::sms_swap_eyes(self.environment).as_deref() == Some("on"))
            .with_glasses(options::sms_glasses(self.environment).as_deref() == Some("on"))
            .with_3d(
                options::sms_eye(self.environment)
                    .as_deref()
                    .unwrap_or(top_session::SMS_3D_DEFAULT),
            )
            .with_anaglyph_colour(
                options::sms_anaglyph_colour(self.environment)
                    .as_deref()
                    .unwrap_or("colour"),
            );
        let bios = match self.load_sms_bios(board) {
            Ok(bios) => bios,
            Err(error) => {
                self.diagnostic(abi::LogLevel::Error, &error.to_string());
                return None;
            }
        };
        let Ok(session) =
            settings.load_with_firmware(bytes.into(), None, None, bios, NonZeroU64::MIN)
        else {
            self.diagnostic(
                abi::LogLevel::Error,
                &format!("Could not start this {} cartridge.", family_label(family)),
            );
            return None;
        };
        if enabled || global != top_host_api::EnhancedPsgOverride::Game {
            let on_off = |value| if value { "On" } else { "Off" };
            self.diagnostic(
                abi::LogLevel::Info,
                &format!(
                    "Enhanced PSG (Enhancement). Running game: {}. Saved game setting: {}.",
                    on_off(enabled),
                    on_off(saved),
                ),
            );
        }
        Some(session)
    }

    fn load_sg(&self, bytes: &[u8], family: Family, key: Option<&str>) -> Option<SmsSession> {
        let board = SmsBoard::for_sg_cartridge(family == Family::Sc3000, key);
        let system = board.cartridge_system();
        let explicit = options::sg_board(self.environment).and_then(|key| {
            SmsBoardChoice::parse_key(&key)
                .filter(|&choice| choice.for_system(system) == choice)
                .or_else(|| {
                    self.diagnostic(
                        abi::LogLevel::Warn,
                        "That cartridge board does not apply to this system. Using the saved board or Auto.",
                    );
                    None
                })
        });
        let sha256 = Sha256::digest(bytes);
        let hash = format!("{sha256:x}");
        let choice = match sg_board_preference(self.environment, &hash, explicit) {
            Ok(choice) => choice,
            Err(error) => {
                self.diagnostic(
                    abi::LogLevel::Warn,
                    &format!("Could not store or read the cartridge board. {error}"),
                );
                explicit.unwrap_or_default()
            }
        };
        let settings = SmsSettings::new(board).with_cartridge_board(choice);
        let notice = settings.discrete_cartridge_notice(top_session::SmsPayloadIdentity {
            sha256: sha256.into(),
            bytes: bytes.len() as u64,
        });
        let Ok(session) = settings.load(bytes.into(), None, None, NonZeroU64::MIN) else {
            self.diagnostic(
                abi::LogLevel::Error,
                &format!("Could not start this {} cartridge.", family.label()),
            );
            return None;
        };
        self.report_sg_board(notice.as_deref());
        Some(session)
    }

    fn report_sg_board(&self, notice: Option<&str>) {
        if let Some(notice) = notice {
            self.diagnostic(abi::LogLevel::Info, notice);
        }
    }

    fn load_sms_bios(&self, board: SmsBoard) -> std::io::Result<Option<SmsBios>> {
        let Some(name) = board
            .bios_filename()
            .filter(|_| options::sms_bios_enabled(self.environment))
        else {
            return Ok(None);
        };
        let file_error = |error| std::io::Error::other(format!("{name}: {error}"));
        let Some(file) = firmware_file(self.environment, name).map_err(file_error)? else {
            return Ok(None);
        };
        let mut bytes = Vec::new();
        file.take(board.bios_capacity() as u64 + 1)
            .read_to_end(&mut bytes)
            .map_err(file_error)?;
        let bios = SmsBios::new(board, bytes.into_boxed_slice()).map_err(|_| {
            std::io::Error::other(format!(
                "{name}: BIOS file size does not fit this board profile."
            ))
        })?;
        let level = if bios.revision().is_some() {
            abi::LogLevel::Info
        } else {
            abi::LogLevel::Warn
        };
        self.diagnostic(level, &format!("{name}: {}", bios.notice()));
        Ok(Some(bios))
    }

    fn load_pbc(&self, bytes: &[u8]) -> Option<NativeSession<Md>> {
        let start = || -> Result<_, String> {
            let launch = options::pbc_launch(self.environment).map_err(str::to_owned)?;
            if self
                .devices
                .into_iter()
                .any(|device| !input::pbc_device(device))
            {
                return Err("The Power Base Converter requires a supported two-button or three-button controller.".into());
            }
            let mut settings = MdSettings::portable();
            options::read_values(self.environment, &mut settings);
            let board = if launch.is_card() {
                top_cart::sms::BoardChoice::default()
            } else {
                options::sms_board(self.environment)
                    .map_err(|board| format!("Unknown Master System cartridge board {board:?}."))?
            };
            let session = launch
                .load(&settings, bytes.into(), board, NonZeroU64::MIN)
                .map_err(|error| error.to_string())?;
            let region = if session.is_pal() { "PAL" } else { "NTSC" };
            let diagnostics = session.pbc_diagnostics().expect("converter session");
            self.diagnostic(
                abi::LogLevel::Info,
                &format!(
                    "{PBC_LABEL} ({}, {region}, {}). {diagnostics}",
                    launch.host_label(),
                    launch.slot_label()
                ),
            );
            Ok(session)
        };
        start()
            .map_err(|reason| self.diagnostic(abi::LogLevel::Error, &reason))
            .ok()
    }

    fn load_mars(&self, bytes: &[u8]) -> std::io::Result<Box<NativeSession<top_core::S32x>>> {
        let directory = frontend_directory(
            self.environment,
            abi::RETRO_ENVIRONMENT_GET_SYSTEM_DIRECTORY,
        )?
        .ok_or_else(|| {
            std::io::Error::other("32X firmware requires a libretro system directory.")
        })?;
        let paths = ["32X_G_BIOS.BIN", "32X_M_BIOS.BIN", "32X_S_BIOS.BIN"]
            .map(|name| Some(directory.join(name)));
        let bios = top_content::firmware::mars_bios(&paths)?;
        let mut settings = MdSettings::portable();
        settings.add_s32x_hacks();
        options::read_values(self.environment, &mut settings);
        let tmss = if settings.value(TMSS_KEY) == Some("on") {
            optional_firmware(self.environment, "tmss.bin")?.unwrap_or_default()
        } else {
            Box::default()
        };
        settings
            .load_s32x(bytes, Format::Auto, tmss, bios, NonZeroU64::MIN, None)
            .map(Box::new)
            .map_err(|e| std::io::Error::other(format!("32X cartridge refused: {e:?}")))
    }

    fn md_firmware(&self, settings: &MdSettings) -> Option<Box<[u8]>> {
        if settings.value(TMSS_KEY) == Some("on") {
            let Ok(image) = optional_firmware(self.environment, "tmss.bin") else {
                message::notify(
                    self.environment,
                    "The selected tmss.bin must be a readable 2,048-byte boot ROM.",
                );
                return None;
            };
            Some(image.unwrap_or_default())
        } else {
            Some(Box::new([]))
        }
    }

    fn load_md(&self, bytes: &[u8]) -> Option<NativeSession<Md>> {
        let mut settings = MdSettings::portable();
        options::read_values(self.environment, &mut settings);
        let tmss = self.md_firmware(&settings)?;
        let mut loaded = settings.load(bytes, Format::Auto, tmss.clone(), &[], NonZeroU64::MIN);
        if matches!(loaded, Err(MdLoadError::SvpIromMissing))
            || loaded
                .as_ref()
                .is_ok_and(NativeSession::using_svp_cartridge_boot)
        {
            match optional_firmware(self.environment, "svp.bin") {
                Ok(Some(irom)) => {
                    loaded = settings.load(bytes, Format::Auto, tmss, &irom, NonZeroU64::MIN);
                }
                Ok(None) if loaded.is_ok() => {}
                _ => {
                    self.missing_svp_irom();
                    return None;
                }
            }
        }
        let session = loaded.ok()?;
        #[cfg(feature = "loopback")]
        let session = {
            let mut session = session;
            session.set_dac_profile(synthetic::SYNTHETIC);
            session
        };
        Some(session)
    }

    fn unload(&mut self) {
        input::clear_keyboard();
        if let Some(mut loaded) = self.loaded.take() {
            if let Session::Pcfx(pcfx) = &mut loaded.session {
                pcfx.pump_saves(self.environment);
            }
            if nes::FILTERED {
                if let Session::Nes(nes) = &mut loaded.session {
                    nes.pump_saves(self.environment);
                }
            } else if !pcfx::FILTERED {
                options::pbc_visibility(self.environment, true);
                xband::option_visibility(self.environment, false);
            }
            input::clear(self.environment);
            Mirrors::clear_map(self.environment);
            if let Session::Md(session) = &loaded.session
                && !session.is_pbc()
            {
                self.menu_options = Some(session.settings().clone());
            }
            if let Some(log) = self.log.filter(|_| loaded.dropped != 0) {
                let message = std::ffi::CString::new(format!(
                    "TopEmu: dropped {} audio frames.\n",
                    loaded.dropped
                ))
                .expect("fixed text and an unsigned count");
                // SAFETY: a "%s" format with one live NUL-terminated string.
                unsafe { log(abi::LogLevel::Warn, c"%s".as_ptr(), message.as_ptr()) };
            }
        }
    }

    fn device(&mut self, port: u32, device: u32) {
        if pcfx::FILTERED {
            if let Some(selection) = self.devices.get_mut(port as usize)
                && pcfx::supports_device(device)
            {
                *selection = device;
            }
            return;
        }
        if nes::FILTERED {
            if let Some(selection) = self.devices.get_mut(port as usize)
                && matches!(device, abi::RETRO_DEVICE_NONE | abi::RETRO_DEVICE_JOYPAD)
            {
                *selection = device;
            }
            return;
        }
        if port == input::SC_KEYBOARD_PORT {
            if let Some(Loaded {
                session: Session::Sms(session),
                sc_keyboard,
                ..
            }) = &mut self.loaded
                && session.board().is_sc()
                && matches!(device, abi::RETRO_DEVICE_NONE | abi::RETRO_DEVICE_KEYBOARD)
            {
                *sc_keyboard = device == abi::RETRO_DEVICE_KEYBOARD;
            }
            return;
        }
        let Some(selection) = self.devices.get_mut(port as usize) else {
            return;
        };
        let md_supported = || {
            (port != 0
                || (device & 255 != abi::RETRO_DEVICE_LIGHTGUN
                    && !matches!(
                        device,
                        top_session::MD_EA_TAP | top_session::MD_XBAND_KEYBOARD
                    )))
                && (matches!(
                    device,
                    abi::RETRO_DEVICE_JOYPAD | abi::RETRO_DEVICE_LIGHTGUN
                ) || MdSettings::portable()
                    .port_devices()
                    .iter()
                    .any(|entry| entry.id == device))
        };
        let supported = match self.loaded.as_mut().map(|loaded| &mut loaded.session) {
            Some(Session::Md(session)) if session.is_pbc() => input::pbc_device(device),
            Some(session @ (Session::Md(_) | Session::Mars(_))) if md_supported() => {
                // Keep the frontend's request even if a full queue defers it.
                let _ = session.as_core_mut().ports().set_device(port, device);
                true
            }
            Some(Session::Md(_) | Session::Mars(_)) => false,
            Some(Session::Sms(session)) => {
                device == abi::RETRO_DEVICE_NONE
                    || session
                        .ports()
                        .devices(port)
                        .iter()
                        .any(|entry| entry.id == device)
            }
            Some(Session::Ngcd(_) | Session::NeoGeo(_) | Session::Nes(_)) => {
                matches!(device, abi::RETRO_DEVICE_NONE | abi::RETRO_DEVICE_JOYPAD)
            }
            Some(Session::Pcfx(_)) => pcfx::supports_device(device),
            None => {
                md_supported()
                    || matches!(
                        device,
                        top_session::SMS_PHASER
                            | top_session::SMS_PADDLE
                            | top_session::SMS_SPORTS_PAD
                    )
            }
        };
        if !supported {
            return;
        }
        *selection = device;
    }

    #[allow(clippy::too_many_lines)] // Keep one frame and its ABI callbacks in order.
    fn run(&mut self) {
        let Some(loaded) = &mut self.loaded else {
            return;
        };
        input::reconcile(&mut loaded.session, self.devices);
        loaded.mirrors.import(&mut loaded.session);
        if let Some(poll) = self.poll {
            // SAFETY: the frontend installed the poll callback for this image.
            unsafe { poll() };
        }
        input::sample_frame(
            &mut loaded.session,
            self.input,
            self.devices,
            self.bitmask,
            loaded.sc_keyboard,
        );
        let mode = if let Session::Sms(session) = &mut loaded.session {
            options::update_sms(self.environment, session);
            Interlace::Single
        } else if let Session::NeoGeo(session) = &mut loaded.session {
            loaded.neogeo_crop_304 = neogeo::update_options(self.environment, session);
            Interlace::Single
        } else if let Session::Nes(nes) = &mut loaded.session {
            nes::update(self.environment, &mut nes.session);
            Interlace::Single
        } else if matches!(loaded.session, Session::Ngcd(_) | Session::Pcfx(_)) {
            Interlace::Single
        } else {
            options::update(self.environment, &mut loaded.session);
            Interlace::from(
                loaded
                    .session
                    .md_settings()
                    .and_then(|s| s.value(INTERLACE_KEY)),
            )
        };
        let flags = video::enabled(self.environment);
        let control = RunControl {
            video: flags & abi::RETRO_AV_ENABLE_VIDEO != 0,
            audio: flags & abi::RETRO_AV_ENABLE_AUDIO != 0,
            audio_never_needed: flags & abi::RETRO_AV_ENABLE_HARD_DISABLE_AUDIO != 0,
            phase: loaded.session.execution_phase(),
        };
        let mut audio = Audio {
            delivery: *loaded
                .delivery
                .get_or_insert_with(|| Delivery::choose(self.batch, self.sample)),
            dropped: 0,
            calls_left: 8,
        };
        let mut out = FrameOutputs {
            video: VideoOut::None,
            audio: &mut audio,
            effects: &mut NoEffects,
        };
        // MD's video standard is a load-time setting. Compare the native
        // timing before the run, independently of any changes to geometry.
        let mut av = video::av(loaded.session.as_core().av_info());
        let dither_settings = loaded.session.dither_settings(self.environment);
        let pcfx_loaded = matches!(loaded.session, Session::Pcfx(_));
        let crop_304 = loaded.neogeo_crop_304 && matches!(loaded.session, Session::NeoGeo(_));
        if let Session::NeoGeo(session) = &mut loaded.session {
            neogeo::set_time(session);
        }
        let _ = loaded.session.as_core_mut().run_frame(control, &mut out);
        if let VideoOut::Software(frame) = out.video {
            let frame = if crop_304 {
                neogeo::crop_304(frame, &mut loaded.neogeo_crop_buf)
            } else {
                frame
            };
            let frame = loaded
                .presenter
                .prepare(&mut loaded.dither, frame, mode, dither_settings);
            av.geometry.base_width = frame.width;
            av.geometry.base_height = frame.height;
            if pcfx_loaded {
                av.timing.fps = pcfx::steady_fps(frame.height, av.timing.fps, loaded.av.timing.fps);
            }
            if av.timing.fps.to_bits() != loaded.av.timing.fps.to_bits() {
                self.environment
                    .call(abi::RETRO_ENVIRONMENT_SET_SYSTEM_AV_INFO, &mut av);
            } else if (frame.width, frame.height)
                != (
                    loaded.av.geometry.base_width,
                    loaded.av.geometry.base_height,
                )
                || av.geometry.aspect_ratio.to_bits() != loaded.av.geometry.aspect_ratio.to_bits()
            {
                self.environment
                    .call(abi::RETRO_ENVIRONMENT_SET_GEOMETRY, &mut av.geometry);
            }
            loaded.av = av;
            if let Some(refresh) = self.video {
                video::deliver(&mut loaded.packed, refresh, frame, loaded.format);
            }
        } else {
            loaded.presenter.invalidate();
            if matches!(out.video, VideoOut::Duplicate)
                && self.can_dupe
                && let Some(refresh) = self.video
            {
                let geometry = loaded.av.geometry;
                let bytes_per_pixel = if loaded.format == PixelFormat::Xrgb8888 {
                    4
                } else {
                    2
                };
                // SAFETY: the frontend advertised null-frame duplication.
                unsafe {
                    refresh(
                        ptr::null(),
                        geometry.base_width,
                        geometry.base_height,
                        geometry.base_width as usize * bytes_per_pixel,
                    );
                };
            }
        }
        loaded.dropped = loaded.dropped.saturating_add(audio.dropped);
        if let (Session::NeoGeo(session), Some(store)) =
            (&mut loaded.session, &mut loaded.neogeo_store)
        {
            neogeo::pump_saves(self.environment, session, store);
        }
        if let Session::Nes(nes) = &mut loaded.session {
            nes.pump_saves(self.environment);
        }
        if let Session::Pcfx(pcfx) = &mut loaded.session {
            pcfx.pump_saves(self.environment);
            pcfx.report_private_save(self.environment);
        }
        loaded.mirrors.export(&mut loaded.session);
        self.report_guest_diagnostics();
    }

    fn report_guest_diagnostics(&mut self) {
        let Some(loaded) = &mut self.loaded else {
            return;
        };
        for diagnostic in loaded.session.as_core_mut().take_guest_diagnostics() {
            self.guest_diagnostic(&diagnostic);
        }
    }

    /// Libretro has no copy action: show the notice title and put the full
    /// prompt in the log, once per kind and session (frontend.md, "Guest diagnostics").
    fn guest_diagnostic(&self, diagnostic: &top_host_api::guest::GuestDiagnostic) {
        use top_host_api::guest;
        let notice = guest::notice(diagnostic);
        // Point to the log only when there is one to read.
        let developers = if self.log.is_some() {
            " Developers: details are in the frontend log."
        } else {
            ""
        };
        if let Ok(text) = CString::new(format!("TopEmu: {}{developers}", guest::PLAYER_BODY)) {
            // Content diagnostics also reach frontends with only SET_MESSAGE.
            message::diagnostic(self.environment, &text, abi::LogLevel::Warn);
        }
        let prompt = guest::prompt(
            diagnostic,
            &guest::PromptContext {
                rom_sha1: None,
                symbol: &|_, _| None,
            },
        );
        let text = format!(
            "TopEmu guest diagnostic {}: {}\n{}\n\n{prompt}",
            diagnostic.kind.id(),
            notice.title,
            notice.body
        );
        if let (Some(log), Ok(text)) = (self.log, CString::new(text)) {
            // SAFETY: a static format and one live NUL-terminated argument.
            unsafe { log(abi::LogLevel::Warn, c"%s\n".as_ptr(), text.as_ptr()) };
        }
    }

    fn reset(&mut self) {
        if let Some(loaded) = &mut self.loaded {
            input::reconcile(&mut loaded.session, self.devices);
            loaded.mirrors.import(&mut loaded.session);
            let _ = loaded.session.as_core_mut().reset(ResetKind::Soft);
            loaded.presenter.invalidate();
            loaded.mirrors.export(&mut loaded.session);
        }
    }

    /// # Safety
    /// `data` must be writable for `size` bytes for the call.
    unsafe fn serialize(&mut self, data: *mut c_void, size: usize) -> bool {
        let Some(loaded) = &mut self.loaded else {
            return false;
        };
        if data.is_null() || size < loaded.state_size || size > isize::MAX as usize {
            return false;
        }
        let context = state::context(self.environment);
        input::reconcile(&mut loaded.session, self.devices);
        loaded.mirrors.import(&mut loaded.session);
        // SAFETY: forwarded from the caller.
        let saved = unsafe { state::serialize(&mut loaded.session, context, data, size) };
        loaded.mirrors.export(&mut loaded.session);
        saved
    }

    fn unserialize(&mut self, bytes: &[u8]) -> bool {
        let Some(loaded) = &mut self.loaded else {
            return false;
        };
        if let Err(error) = state::unserialize(
            &mut loaded.session,
            self.environment,
            bytes,
            &loaded.mirrors,
        ) {
            if let top_host_api::StateError::IncompatibleOption(option) = error {
                self.diagnostic(
                    abi::LogLevel::Warn,
                    &format!("The saved game has a different {option} setting."),
                );
            }
            return false;
        }
        input::reconcile(&mut loaded.session, self.devices);
        // Publish the restored bytes before the next run. Weave history
        // belongs to the replaced timeline.
        loaded.mirrors.export(&mut loaded.session);
        loaded.presenter.invalidate();
        if let Session::Ngcd(session) = &mut loaded.session
            && let Some(Effect {
                kind: top_host_api::EffectKind::Message(notice),
                ..
            }) = session.take_card_notice()
        {
            message::notify(self.environment, &notice.text);
        }
        if let Session::Pcfx(pcfx) = &mut loaded.session {
            pcfx.report_private_save(self.environment);
        }
        true
    }
}

fn supports_achievements(session: &Session) -> bool {
    // Exported systems with RetroAchievements console IDs (ADR-0022 §4):
    // MD = 1, PBC = 11, 32X = 10, SMS = 11, GG = 15, SG-1000 = 33, NGCD = 56, Neo Geo = 27.
    // NES/FDS is not yet enrolled in libretro achievements.
    match session {
        // No verified PC-FX memory map exists.
        Session::Nes(_) | Session::Pcfx(_) => false,
        Session::Md(_)
        | Session::Mars(_)
        | Session::Sms(_)
        | Session::Ngcd(_)
        | Session::NeoGeo(_) => true,
    }
}

fn family_label(family: Family) -> &'static str {
    family.label()
}

/// A board preference is host configuration, separate from battery RAM.
fn sg_board_preference(
    environment: Environment,
    hash: &str,
    explicit: Option<SmsBoardChoice>,
) -> std::io::Result<SmsBoardChoice> {
    use std::{fs, io::ErrorKind};

    let Some(directory) =
        frontend_directory(environment, abi::RETRO_ENVIRONMENT_GET_SAVE_DIRECTORY)?
    else {
        return Ok(explicit.unwrap_or_default());
    };
    let path = directory.join(format!("top-cartridge-board-{hash}.cfg"));
    match explicit {
        Some(choice) if choice == SmsBoardChoice::default() => {
            match fs::remove_file(path) {
                Ok(()) => (),
                Err(error) if error.kind() == ErrorKind::NotFound => (),
                Err(error) => return Err(error),
            }
            Ok(choice)
        }
        Some(choice) => {
            use std::io::Write;

            let pid = std::process::id();
            for attempt in 0u32.. {
                let temporary = path.with_extension(format!("{pid}-{attempt}.tmp"));
                let mut file = match fs::File::create_new(&temporary) {
                    Ok(file) => file,
                    Err(error) if error.kind() == ErrorKind::AlreadyExists => continue,
                    Err(error) => return Err(error),
                };
                let written = file.write_all(choice.key().as_bytes());
                drop(file);
                let result = written.and_then(|()| fs::rename(&temporary, &path));
                if result.is_err() {
                    let _ = fs::remove_file(temporary);
                }
                return result.map(|()| choice);
            }
            unreachable!("the temporary file sequence is open-ended")
        }
        None => match fs::read_to_string(path) {
            Ok(key) => Ok(SmsBoardChoice::from_key(key.trim())),
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(SmsBoardChoice::default()),
            Err(error) => Err(error),
        },
    }
}

fn enhanced_psg_preference(
    environment: Environment,
    content: [u8; 32],
    explicit: Option<bool>,
) -> std::io::Result<bool> {
    use std::{fmt::Write as _, fs, io::ErrorKind};

    let Some(directory) =
        frontend_directory(environment, abi::RETRO_ENVIRONMENT_GET_SAVE_DIRECTORY)?
    else {
        return Ok(explicit.unwrap_or(false));
    };
    let mut name = String::from("top-enhanced-psg-");
    for byte in content {
        write!(name, "{byte:02x}").expect("writing to a String");
    }
    name.push_str(".on");
    let path = directory.join(name);
    match explicit {
        Some(true) => fs::File::create_new(path).map(|_| true).or_else(|error| {
            if error.kind() == ErrorKind::AlreadyExists {
                Ok(true)
            } else {
                Err(error)
            }
        }),
        Some(false) => fs::remove_file(path).map(|()| false).or_else(|error| {
            if error.kind() == ErrorKind::NotFound {
                Ok(false)
            } else {
                Err(error)
            }
        }),
        None => path.try_exists(),
    }
}

fn frontend_directory(environment: Environment, command: u32) -> std::io::Result<Option<PathBuf>> {
    let mut directory: *const c_char = ptr::null();
    if !environment.call(command, &mut directory) || directory.is_null() {
        return Ok(None);
    }
    // SAFETY: the directory getters return a borrowed C string.
    let directory = unsafe { CStr::from_ptr(directory) }
        .to_str()
        .map_err(|error| std::io::Error::new(std::io::ErrorKind::InvalidData, error))?;
    Ok(Some(PathBuf::from(directory)))
}

fn firmware_file(environment: Environment, name: &str) -> std::io::Result<Option<std::fs::File>> {
    use std::io::ErrorKind;

    let Some(directory) =
        frontend_directory(environment, abi::RETRO_ENVIRONMENT_GET_SYSTEM_DIRECTORY)?
    else {
        return Ok(None);
    };
    match std::fs::File::open(directory.join(name)) {
        Ok(file) => Ok(Some(file)),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

fn optional_firmware(environment: Environment, name: &str) -> std::io::Result<Option<Box<[u8]>>> {
    use std::io::{Error, ErrorKind};
    let Some(file) = firmware_file(environment, name)? else {
        return Ok(None);
    };
    let mut bytes = Vec::new();
    file.take(2049).read_to_end(&mut bytes)?;
    if bytes.len() == 2048 {
        Ok(Some(bytes.into_boxed_slice()))
    } else {
        Err(Error::new(ErrorKind::InvalidData, "expected 2048 bytes"))
    }
}

static CORE: Mutex<Core> = Mutex::new(Core::new());

fn core<R: Default>(f: impl FnOnce(&mut Core) -> R) -> R {
    // The ABI serializes calls. Decline reentry rather than waiting on a
    // frontend that calls back into an entry point during a notification.
    CORE.try_lock()
        .map_or_else(|_| R::default(), |mut state| f(&mut state))
}

macro_rules! exports {
    ($($(#[$attr:meta])* fn $name:ident($($arg:ident: $ty:ty),*) $(-> $ret:ty)? : $signature:ident $body:block)*) => {$(
        const _: abi::$signature = $name;
        $(#[$attr])*
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $name($($arg: $ty),*) $(-> $ret)? $body
    )*};
}

exports! {
    fn retro_set_environment(callback: Option<abi::Environment>): SetEnvironment {
        core(|state| {
            state.environment = Environment(callback);
            if nes::FILTERED {
                nes::register(state.environment);
                return;
            }
            if pcfx::FILTERED {
                pcfx::register(state.environment);
                return;
            }
            let mut settings = MdSettings::portable();
            settings.add_xband_hack();
            options::register(state.environment, &mut settings);
            state.ngcd_menu_profile = ngcd::MenuProfile::EMPTY;
            options::refresh_ngcd_options(state.environment, &settings, &mut state.ngcd_menu_profile);
            xband::option_visibility(state.environment, false);
            input::register_devices(state.environment, settings.port_devices());
            state.menu_options = Some(settings);
            xband::register(state.environment);
            state.disc_delivery = ngcd::register_content(state.environment);
            // A refusal is RetroArch's expected answer; nothing depends on it.
            state.environment.publish(
                abi::RETRO_ENVIRONMENT_SET_PROC_ADDRESS_CALLBACK,
                &ext::INTERFACE,
            );
        });
    }
    fn retro_set_video_refresh(callback: Option<abi::VideoRefresh>): SetVideoRefresh {
        core(|state| state.video = callback);
    }
    fn retro_set_audio_sample(callback: Option<abi::AudioSample>): SetAudioSample {
        core(|state| state.sample = callback);
    }
    fn retro_set_audio_sample_batch(callback: Option<abi::AudioSampleBatch>): SetAudioSampleBatch {
        core(|state| state.batch = callback);
    }
    fn retro_set_input_poll(callback: Option<abi::InputPoll>): SetInputPoll {
        core(|state| state.poll = callback);
    }
    fn retro_set_input_state(callback: Option<abi::InputState>): SetInputState {
        core(|state| state.input = callback);
    }
    fn retro_init(): Init {
        core(Core::init);
    }
    fn retro_deinit(): Deinit {
        core(|state| {
            state.unload();
            *state = Core::new();
        });
    }
    fn retro_api_version() -> u32: ApiVersion {
        abi::RETRO_API_VERSION
    }
    fn retro_get_system_info(info: *mut abi::SystemInfo): GetSystemInfo {
        if !info.is_null() {
            // SAFETY: the frontend provides writable storage for this output.
            let library_name = if nes::FILTERED {
                nes::NAME
            } else if pcfx::FILTERED {
                pcfx::NAME
            } else {
                c"TopEmu"
            };
            let valid_extensions = if nes::FILTERED {
                nes::EXTENSIONS
            } else if pcfx::FILTERED {
                pcfx::EXTENSIONS
            } else {
                c"md|gen|bin|smd|32x|sms|gg|sg|sg1000|sc|sc3000|cue|chd|iso"
            };
            unsafe { info.write(abi::SystemInfo {
                library_name: library_name.as_ptr(),
                library_version: concat!(env!("TOP_APP_VERSION"), "\0").as_ptr().cast(),
                valid_extensions: valid_extensions.as_ptr(),
                need_fullpath: pcfx::FILTERED,
                block_extract: false,
            }); }
        }
    }
    fn retro_get_system_av_info(info: *mut abi::SystemAvInfo): GetSystemAvInfo {
        if !info.is_null() {
            // SAFETY: the frontend provides writable storage for this output.
            unsafe { info.write(core(|state| state.loaded.as_ref().map_or_else(
                abi::SystemAvInfo::default, |loaded| loaded.av,
            ))); }
        }
    }
    fn retro_set_controller_port_device(port: u32, device: u32): SetControllerPortDevice {
        core(|state| state.device(port, device));
    }
    fn retro_reset(): Reset {
        core(Core::reset);
    }
    fn retro_run(): Run {
        core(Core::run);
    }
    fn retro_serialize_size() -> usize: SerializeSize {
        core(|state| state.loaded.as_ref().map_or(0, |loaded| loaded.state_size))
    }
    fn retro_serialize(data: *mut c_void, size: usize) -> bool: Serialize {
        // SAFETY: the frontend lends `size` writable bytes for the call.
        core(|state| unsafe { state.serialize(data, size) })
    }
    fn retro_unserialize(data: *const c_void, size: usize) -> bool: Unserialize {
        if data.is_null() || size > isize::MAX as usize {
            return false;
        }
        // SAFETY: the frontend lends `size` readable bytes for the call. A
        // buffer it hands back was written by retro_serialize, so it is
        // initialised; the core keeps no reference after the call.
        let bytes = unsafe { slice::from_raw_parts(data.cast::<u8>(), size) };
        core(|state| state.unserialize(bytes))
    }
    fn retro_cheat_reset(): CheatReset {}
    fn retro_cheat_set(_index: u32, _enabled: bool, _code: *const c_char): CheatSet {}
    fn retro_load_game(game: *const abi::GameInfo) -> bool: LoadGame {
        // SAFETY: libretro lends this entry and any nested data for the call.
        core(|state| unsafe { state.load_content(game.as_ref()) })
    }
    fn retro_load_game_special(kind: u32, games: *const abi::GameInfo, count: usize) -> bool: LoadGameSpecial {
        if nes::FILTERED || pcfx::FILTERED || !matches!(kind, xband::ID | ngcd::ID) || count != 2 || games.is_null() {
            return false;
        }
        // SAFETY: libretro lends count entries and their payloads for this call.
        let games = unsafe { &*games.cast::<[abi::GameInfo; 2]>() };
        if kind == ngcd::ID {
            // SAFETY: both entries and their nested data live for the callback.
            return core(|state| unsafe { state.load_ngcd_profile(games) });
        }
        let [modem, game] = games.each_ref().map(|info| {
            if info.data.is_null() || info.size == 0 || info.size > isize::MAX as usize {
                return None;
            }
            // SAFETY: the frontend lends a contiguous payload of the given length.
            Some(unsafe { slice::from_raw_parts(info.data.cast::<u8>(), info.size) })
        });
        let (Some(modem), Some(game)) = (modem, game) else { return false };
        core(|state| state.load_xband(modem, game))
    }
    fn retro_unload_game(): UnloadGame { core(Core::unload); }
    fn retro_get_region() -> u32: GetRegion {
        core(|state| state.loaded.as_ref().map_or(abi::RETRO_REGION_NTSC, |loaded| loaded.session.region()))
    }
    fn retro_get_memory_data(id: u32) -> *mut c_void: GetMemoryData {
        core(|state| state.loaded.as_ref().and_then(|loaded| loaded.mirrors.data(id)))
            .unwrap_or(ptr::null_mut())
    }
    fn retro_get_memory_size(id: u32) -> usize: GetMemorySize {
        core(|state| state.loaded.as_ref().map_or(0, |loaded| loaded.mirrors.size(id)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    impl Session {
        fn md(&self) -> &NativeSession<Md> {
            let Self::Md(session) = self else {
                panic!("expected an MD session")
            };
            session
        }
    }

    thread_local! {
        static MESSAGE: RefCell<Option<String>> = const { RefCell::new(None) };
    }

    unsafe extern "C" fn missing_firmware(command: u32, data: *mut c_void) -> bool {
        match command {
            abi::RETRO_ENVIRONMENT_GET_MESSAGE_INTERFACE_VERSION => {
                // SAFETY: the frontend is given a writable u32 for this query.
                unsafe { data.cast::<u32>().write(1) };
                true
            }
            abi::RETRO_ENVIRONMENT_SET_MESSAGE_EXT => {
                // SAFETY: the core lends the payload and NUL-terminated text for this call.
                let text = unsafe { CStr::from_ptr((*data.cast::<abi::MessageExt>()).msg) };
                MESSAGE.with(|stored| {
                    *stored.borrow_mut() = Some(text.to_string_lossy().into_owned());
                });
                true
            }
            _ => false,
        }
    }

    thread_local! {
        static PBC_OPTIONS: RefCell<(&'static CStr, &'static CStr, &'static CStr)> =
            const { RefCell::new((c"auto", c"md1", c"ntsc")) };
        static PBC_OPTION_DISPLAY: RefCell<Vec<(String, bool)>> = const { RefCell::new(Vec::new()) };
        static PAD_INPUT: RefCell<u32> = const { RefCell::new(u32::MAX) };
    }

    unsafe extern "C" fn pbc_environment(command: u32, data: *mut c_void) -> bool {
        if command == abi::RETRO_ENVIRONMENT_SET_CORE_OPTIONS_DISPLAY {
            // SAFETY: the core passes a readable display command with a C string key.
            let (key, visible) = unsafe {
                let display = &*data.cast::<abi::CoreOptionDisplay>();
                (
                    CStr::from_ptr(display.key).to_str().unwrap().to_owned(),
                    display.visible,
                )
            };
            if key.starts_with("pbc_") {
                PBC_OPTION_DISPLAY.with(|display| display.borrow_mut().push((key, visible)));
            }
            return true;
        }
        if command != abi::RETRO_ENVIRONMENT_GET_VARIABLE {
            // SAFETY: this helper handles the same message commands.
            return unsafe { missing_firmware(command, data) };
        }
        // SAFETY: GET_VARIABLE lends a Variable and its NUL-terminated key.
        let variable = unsafe { &mut *data.cast::<abi::Variable>() };
        let key = unsafe { CStr::from_ptr(variable.key) };
        let value = PBC_OPTIONS.with(|options| {
            let (system, host, region) = *options.borrow();
            match key.to_bytes() {
                b"top_system" => Some(system),
                b"pbc_host" => Some(host),
                b"md_region" => Some(region),
                b"pbc_pad" => Some(c"md3"),
                b"top_sms_board" => Some(c"sms-sega"),
                _ => None,
            }
        });
        variable.value = value.map_or(ptr::null(), CStr::as_ptr);
        value.is_some()
    }

    unsafe extern "C" fn pbc_input(port: u32, _: u32, _: u32, id: u32) -> i16 {
        i16::from(port == 0 && PAD_INPUT.with(|button| *button.borrow() == id))
    }

    fn assert_diagnostic(phrase: &str) {
        MESSAGE.with(|message| {
            assert!(message.borrow().as_ref().unwrap().contains(phrase));
        });
    }

    #[test]
    fn guest_diagnostic_reaches_the_libretro_frontend() {
        use top_host_api::guest::{GuestAccess, GuestCpu, GuestDiagnostic, GuestDiagnosticKind};
        let core = Core {
            initialized: true,
            environment: Environment(Some(missing_firmware)),
            ..Core::new()
        };
        core.guest_diagnostic(&GuestDiagnostic {
            kind: GuestDiagnosticKind::X32RvWindowFetch,
            cpu: GuestCpu::M68000,
            access: GuestAccess::Fetch,
            address: 0x88_020a,
            at: 0,
            cause: None,
            detail: top_host_api::guest::GuestDetail::None,
        });
        // Without a log callback the message does not point to a log.
        assert_diagnostic(&format!("TopEmu: {}", top_host_api::guest::PLAYER_BODY));
        MESSAGE.with(|message| {
            assert!(!message.borrow().as_ref().unwrap().contains("log"));
        });
    }

    #[test]
    fn atari_cartridge_is_refused_before_installing_a_session() {
        let mut core = Core {
            initialized: true,
            environment: Environment(Some(missing_firmware)),
            ..Core::new()
        };
        let mut rom = vec![0; 4096];
        rom[0] = 0xff;
        let name = FileName {
            base: Some("synthetic.a26"),
            extension: Some("a26"),
        };
        assert!(!core.load(name, &rom));
        assert!(core.loaded.is_none());
        assert_diagnostic("Atari 2600 cartridge playback is unavailable in this build.");

        assert!(!core.load(FileName::default(), &rom));
        assert!(core.loaded.is_none());
        assert_diagnostic("Choose a cartridge system for this possible Atari image.");
    }

    #[test]
    fn atari_5200_cartridge_is_refused_before_installing_a_session() {
        let mut core = Core {
            initialized: true,
            environment: Environment(Some(missing_firmware)),
            ..Core::new()
        };
        let mut rom = vec![0xff; 4096];
        rom[..2].copy_from_slice(&[0xa9, 0xa5]);
        // CART type 19 is a 5200 board and type 1 an Atari 8-bit one.
        let cart = |kind: u8| {
            let mut image = b"CART\0\0\0".to_vec();
            image.push(kind);
            image.extend([0; 8]);
            image.extend(&rom);
            image
        };
        for (extension, image, system) in [
            ("a52", rom.clone(), "Atari 5200"),
            ("car", cart(19), "Atari 5200"),
            ("car", cart(1), "Atari XEGS"),
            ("car", rom.clone(), "Atari 5200"),
        ] {
            let name = FileName {
                base: None,
                extension: Some(extension),
            };
            assert!(!core.load(name, &image));
            assert!(core.loaded.is_none());
            assert_diagnostic(&format!(
                "TopEmu: {system} cartridge playback is unavailable in this build."
            ));
        }
    }

    #[test]
    fn sg_board_notice_reaches_the_libretro_frontend() {
        let mut core = Core {
            initialized: true,
            environment: Environment(Some(missing_firmware)),
            ..Core::new()
        };
        let rom = vec![0; 0x8000];
        let name = FileName {
            base: Some("synthetic.sg"),
            extension: Some("sg"),
        };
        assert!(core.load(name, &rom));
        assert_diagnostic("SG/SC linear. Inferred from the cartridge size.");
        core.unload();

        // Exercise the same message callback for a known hash without game bytes.
        let settings = SmsSettings::new(SmsBoard::Sg1000Ntsc);
        let system = settings.board().cartridge_system();
        let identity = top_session::SmsPayloadIdentity {
            bytes: rom.len() as u64,
            sha256: top_cart::sms::sg_board_exceptions(system)[0].sha256,
        };
        core.report_sg_board(settings.discrete_cartridge_notice(identity).as_deref());
        assert_diagnostic("Dahjee A. Board chosen by a compatibility exception (U-0530).");
    }

    #[test]
    #[cfg_attr(
        any(feature = "tower-nes", feature = "tower-pcfx"),
        ignore = "this core serves another system"
    )]
    fn native_md_hides_converter_options_until_unload() {
        let mut core = Core {
            initialized: true,
            environment: Environment(Some(pbc_environment)),
            ..Core::new()
        };
        let mut rom = vec![0; 0x200];
        rom[0x100..0x104].copy_from_slice(b"SEGA");
        let assert_visibility = |visible| {
            let actual =
                PBC_OPTION_DISPLAY.with(|display| std::mem::take(&mut *display.borrow_mut()));
            assert_eq!(
                actual,
                ["pbc_host", "pbc_slot", "pbc_pad"].map(|key| (key.to_owned(), visible))
            );
        };
        assert!(core.load(FileName::default(), &rom));
        assert_visibility(false);
        core.unload();
        assert_visibility(true);
    }

    #[test]
    fn pbc_pathless_launch_timing_start_pause_reset_save_and_unload() {
        let mut core = Core {
            initialized: true,
            environment: Environment(Some(pbc_environment)),
            input: Some(pbc_input),
            ..Core::new()
        };
        let mut rom = vec![0; 0x8000];
        let main = [
            0x3a, 0x10, 0xc0, 0x3c, 0x32, 0x10, 0xc0, // Increment boot count.
            0x3e, 0x0d, 0xd3, 0x3f, // Drive TH low and sample TR.
            0xdb, 0xdc, 0x32, 0x11, 0xc0, 0x18, 0xf9, // Sample buttons.
        ];
        rom[..main.len()].copy_from_slice(&main);
        rom[0x66..0x6f].copy_from_slice(&[
            0x3a, 0x12, 0xc0, 0x3c, 0x32, 0x12, 0xc0, 0xed, 0x45, // Count NMI and return.
        ]);
        rom[0x7ff0..0x7ff8].copy_from_slice(b"TMR SEGA");
        rom[0x7fff] = 0x4c;
        assert!(core.load(FileName::default(), &rom));
        assert!(matches!(
            core.loaded.as_ref().unwrap().session,
            Session::Sms(_)
        ));
        core.unload();

        for (host, reason) in [
            (c"genesis3", "The Genesis 3 cannot use"),
            (c"nomad", "The Nomad cannot use"),
            (c"cdx", "without a CD or 32X attachment"),
            (c"32x", "without a CD or 32X attachment"),
        ] {
            MESSAGE.with(|stored| *stored.borrow_mut() = None);
            PBC_OPTIONS.with(|options| *options.borrow_mut() = (c"pbc", host, c"ntsc"));
            assert!(!core.load(FileName::default(), &rom));
            assert!(core.loaded.is_none());
            assert_diagnostic(reason);
        }
        for (host, region, pal) in [(c"md1", c"ntsc", false), (c"md2", c"pal", true)] {
            PBC_OPTIONS.with(|options| *options.borrow_mut() = (c"pbc", host, region));
            assert!(core.load(FileName::default(), &rom));
            assert!(core.loaded.as_ref().unwrap().session.md().is_pbc());
            assert_eq!(core.loaded.as_ref().unwrap().session.md().is_pal(), pal);
            let av = core.loaded.as_ref().unwrap().av;
            let expected = if pal {
                53_203_424.0 / (313.0 * 3420.0)
            } else {
                53_693_175.0 / (262.0 * 3420.0)
            };
            assert!((av.timing.fps - expected).abs() < 1e-10);
            assert!((av.geometry.aspect_ratio - 4.0 / 3.0).abs() < f32::EPSILON);
            assert_diagnostic("Picture timing is approximate in this build (U-0002/U-0503)");
            assert_diagnostic(", Cartridge).");
            let memory = abi::RETRO_MEMORY_SYSTEM_RAM;
            let save = abi::RETRO_MEMORY_SAVE_RAM;
            let mirrors = &core.loaded.as_ref().unwrap().mirrors;
            assert_eq!(mirrors.size(memory), 8192);
            assert_eq!(mirrors.size(save), 32768);
            let ram = mirrors.data(memory).unwrap().cast::<u8>();
            let sram = mirrors.data(save).unwrap().cast::<u8>();
            // SAFETY: the live frontend owns the stable mirrors until unload.
            unsafe { sram.write(0x5a) };
            PAD_INPUT.with(|button| *button.borrow_mut() = abi::RETRO_DEVICE_ID_JOYPAD_START);
            core.run();
            // SAFETY: the offsets are in the live mirrors for the loaded game.
            assert_eq!(
                unsafe {
                    [
                        ram.add(0x10).read(),
                        ram.add(0x11).read() & 0x20,
                        ram.add(0x12).read(),
                    ]
                },
                [1, 0, 0]
            );
            PAD_INPUT.with(|button| *button.borrow_mut() = abi::RETRO_DEVICE_ID_JOYPAD_SELECT);
            core.run();
            core.run();
            // SAFETY: the offsets are in the live mirrors for the loaded game.
            assert_eq!(
                unsafe { [ram.add(0x11).read() & 0x20, ram.add(0x12).read()] },
                [0x20, 1]
            );
            let mut state = vec![0; core.loaded.as_ref().unwrap().state_size];
            // SAFETY: the buffer is writable for the requested serialization size.
            assert!(unsafe { core.serialize(state.as_mut_ptr().cast(), state.len()) });
            core.reset();
            core.run();
            // SAFETY: the offsets are in the live mirrors for the loaded game.
            assert_eq!(
                unsafe { [ram.add(0x10).read(), ram.add(0x12).read()] },
                [2, 1]
            );
            // SAFETY: the save mirror is still live.
            unsafe { sram.write(0x99) };
            assert!(core.unserialize(&state));
            // SAFETY: the offsets are in the live mirrors for the loaded game.
            assert_eq!(unsafe { [ram.add(0x10).read(), sram.read()] }, [1, 0x5a]);
            core.unload();
            assert!(core.loaded.is_none());
        }
    }

    thread_local! {
        static DITHER_MODE: RefCell<&'static CStr> = const { RefCell::new(c"off") };
    }

    unsafe extern "C" fn dither_environment(command: u32, data: *mut c_void) -> bool {
        if command != abi::RETRO_ENVIRONMENT_GET_VARIABLE {
            return false;
        }
        // SAFETY: GET_VARIABLE lends a writable Variable and a live C string.
        let variable = unsafe { &mut *data.cast::<abi::Variable>() };
        let key = unsafe { CStr::from_ptr(variable.key) };
        if key.to_bytes() != top_gfx::dither::KEY.as_bytes() {
            return false;
        }
        variable.value = DITHER_MODE.with(|mode| mode.borrow().as_ptr());
        true
    }

    fn load_idle_md(core: &mut Core) {
        let mut rom = vec![0; 0x800];
        rom[..8].copy_from_slice(&[0, 255, 16, 0, 0, 0, 2, 0]);
        rom[0x100..0x104].copy_from_slice(b"SEGA");
        rom[0x200..0x206].copy_from_slice(&[0x4e, 0x72, 0x27, 0, 0x60, 0xfe]);
        assert!(core.load(FileName::default(), &rom));
    }

    thread_local! {
        static MIX_EDIT: RefCell<(&'static str, CString)> = RefCell::new(("", CString::default()));
    }

    unsafe extern "C" fn mix_environment(command: u32, data: *mut c_void) -> bool {
        match command {
            abi::RETRO_ENVIRONMENT_GET_VARIABLE_UPDATE => {
                // SAFETY: the frontend is given a writable update flag.
                unsafe { data.cast::<bool>().write(true) };
                true
            }
            abi::RETRO_ENVIRONMENT_GET_VARIABLE => {
                // SAFETY: the query lends a Variable and a NUL-terminated key.
                let variable = unsafe { &mut *data.cast::<abi::Variable>() };
                let key = unsafe { CStr::from_ptr(variable.key) };
                MIX_EDIT.with_borrow(|(name, value)| {
                    if key.to_bytes() != name.as_bytes() {
                        return false;
                    }
                    variable.value = value.as_ptr();
                    true
                })
            }
            _ => false,
        }
    }

    #[test]
    #[cfg_attr(
        any(feature = "tower-nes", feature = "tower-pcfx"),
        ignore = "this core serves another system"
    )]
    fn mix_reports_informed_presentation() {
        let mut core = Core {
            initialized: true,
            ..Core::new()
        };
        load_idle_md(&mut core);
        core.environment = Environment(Some(mix_environment));
        md_mix::check(|_, key, value| {
            MIX_EDIT.replace((key, CString::new(value).unwrap()));
            core.run();
            ext::integrity_text(core.loaded.as_ref().unwrap())
        });
        core.unload();
        MIX_EDIT.take();
    }

    fn saved_md_file(core: &mut Core) -> Vec<u8> {
        let mut bytes = vec![0; core.loaded.as_ref().unwrap().state_size];
        // SAFETY: the buffer covers the advertised serialization size.
        assert!(unsafe { core.serialize(bytes.as_mut_ptr().cast(), bytes.len()) });
        bytes
    }

    #[test]
    #[cfg_attr(
        any(feature = "tower-nes", feature = "tower-pcfx"),
        ignore = "this core serves another system"
    )]
    fn entering_custom_preserves_the_running_board_history() {
        let mut core = Core {
            initialized: true,
            ..Core::new()
        };
        load_idle_md(&mut core);
        core.environment = Environment(Some(mix_environment));
        MIX_EDIT.replace(("md_mix_profile", CString::new("cdx").unwrap()));
        core.run();
        let before = saved_md_file(&mut core);
        // Apply the entire update at this cut, before another sample can
        // hide a history reset. Only the listening controls should change.
        MIX_EDIT.replace(("md_mix_profile", CString::new("custom").unwrap()));
        let loaded = core.loaded.as_mut().unwrap();
        options::update(core.environment, &mut loaded.session);
        let settings = loaded.session.md_settings().unwrap();
        assert_eq!(settings.value("md_mix_profile"), Some("custom"));
        assert_eq!(settings.value("md_custom_board"), Some("cdx"));
        assert_eq!(saved_md_file(&mut core), before);
        core.unload();
        MIX_EDIT.take();
    }

    #[test]
    fn dither_modes_preserve_emulation_digests_and_saved_state_on_replay() {
        let mut core = Core {
            initialized: true,
            environment: Environment(Some(dither_environment)),
            ..Core::new()
        };
        load_idle_md(&mut core);
        core.run();
        let initial = saved_md_file(&mut core);
        let mut expected = None;
        for mode in [c"off", c"blend", c"smart", c"off"] {
            assert!(core.unserialize(&initial));
            DITHER_MODE.with(|current| *current.borrow_mut() = mode);
            for _ in 0..3 {
                core.run();
            }
            let digests = core
                .loaded
                .as_ref()
                .unwrap()
                .session
                .md()
                .digests()
                .unwrap();
            let result = (digests, saved_md_file(&mut core));
            if let Some(expected) = &expected {
                assert_eq!(&result, expected);
            } else {
                expected = Some(result);
            }
        }
        core.unload();
        DITHER_MODE.with(|current| *current.borrow_mut() = c"off");
    }

    #[test]
    #[cfg_attr(
        any(feature = "tower-nes", feature = "tower-pcfx"),
        ignore = "this core serves another system"
    )]
    fn xband_keyboard_is_accepted_only_on_port_two() {
        let mut core = Core::new();
        let original = core.devices[0];
        core.device(0, top_session::MD_XBAND_KEYBOARD);
        assert_eq!(core.devices[0], original);
        core.device(1, top_session::MD_XBAND_KEYBOARD);
        assert_eq!(core.devices[1], top_session::MD_XBAND_KEYBOARD);
    }

    #[test]
    #[cfg_attr(
        any(feature = "tower-nes", feature = "tower-pcfx"),
        ignore = "this core serves another system"
    )]
    fn full_restored_queue_defers_device_change_without_refusing_or_stalling() {
        let mut core = Core {
            initialized: true,
            ..Core::new()
        };
        let mut rom = vec![0; 0x800];
        rom[..8].copy_from_slice(&[0, 255, 16, 0, 0, 0, 2, 0]);
        rom[0x100..0x104].copy_from_slice(b"SEGA");
        rom[0x200..0x206].copy_from_slice(&[0x4e, 0x72, 0x27, 0, 0x60, 0xfe]);
        assert!(core.load(FileName::default(), &rom));
        let loaded = core.loaded.as_mut().unwrap();
        loop {
            match loaded
                .session
                .as_core_mut()
                .push_event(top_host_api::HostEvent {
                    at: Some(top_host_api::Time::md(1)),
                    kind: top_host_api::HostEventKind::Pad {
                        port: 1,
                        buttons: 1,
                    },
                }) {
                Ok(()) => (),
                Err(top_host_api::EventError::Full) => break,
                other => panic!("{other:?}"),
            }
        }
        let mut bytes = vec![0; loaded.state_size];
        // SAFETY: the buffer is writable for its entire length.
        assert!(unsafe {
            state::serialize(
                &mut loaded.session,
                top_host_api::StateContext::File,
                bytes.as_mut_ptr().cast(),
                bytes.len(),
            )
        });
        core.device(1, 260);
        assert_eq!(core.devices[1], 260);
        core.run();
        assert!(core.unserialize(&bytes));
        let cut = core.loaded.as_ref().unwrap().session.md().cut();
        core.run();
        assert!(core.loaded.as_ref().unwrap().session.md().cut().edge > cut.edge);
        core.run();
        assert_eq!(
            core.loaded
                .as_mut()
                .unwrap()
                .session
                .as_core_mut()
                .ports()
                .device(1),
            Some(260)
        );
    }

    #[test]
    #[cfg_attr(
        any(feature = "tower-nes", feature = "tower-pcfx"),
        ignore = "this core serves another system"
    )]
    fn frontend_device_wins_when_rewinding_across_set_device() {
        let mut core = Core {
            initialized: true,
            ..Core::new()
        };
        let mut rom = vec![0; 0x800];
        rom[..8].copy_from_slice(&[0, 255, 16, 0, 0, 0, 2, 0]);
        rom[0x100..0x104].copy_from_slice(b"SEGA");
        rom[0x200..0x206].copy_from_slice(&[0x4e, 0x72, 0x27, 0, 0x60, 0xfe]);
        assert!(core.load(FileName::default(), &rom));
        let mut bytes = vec![0; core.loaded.as_ref().unwrap().state_size];
        // SAFETY: the buffer is writable for its entire length.
        assert!(unsafe {
            state::serialize(
                &mut core.loaded.as_mut().unwrap().session,
                top_host_api::StateContext::File,
                bytes.as_mut_ptr().cast(),
                bytes.len(),
            )
        });
        core.device(1, 260);
        assert!(core.unserialize(&bytes));
        assert_eq!(
            core.loaded
                .as_mut()
                .unwrap()
                .session
                .as_core_mut()
                .ports()
                .device(1),
            Some(260)
        );
        // Rewinding a gun state after selecting a pad must keep the pad too.
        assert!(unsafe {
            state::serialize(
                &mut core.loaded.as_mut().unwrap().session,
                top_host_api::StateContext::File,
                bytes.as_mut_ptr().cast(),
                bytes.len(),
            )
        });
        core.device(1, 257);
        assert!(core.unserialize(&bytes));
        assert_eq!(
            core.loaded
                .as_mut()
                .unwrap()
                .session
                .as_core_mut()
                .ports()
                .device(1),
            Some(257)
        );
    }

    #[test]
    fn missing_svp_firmware_loads_and_names_the_system_directory() {
        let mut core = Core {
            environment: Environment(Some(missing_firmware)),
            initialized: true,
            ..Core::new()
        };
        let mut rom = vec![0; 0x1000];
        rom[0x100..0x104].copy_from_slice(b"SEGA");
        rom[0x1c8..0x1ca].copy_from_slice(b"SV");
        assert!(core.load(FileName::default(), &rom));
        assert!(
            core.loaded
                .as_ref()
                .unwrap()
                .session
                .md()
                .using_svp_cartridge_boot()
        );
        let shown = MESSAGE.with(|stored| stored.borrow_mut().take()).unwrap();
        assert!(shown.contains("Running without it (HACK-0010)"));
        assert!(shown.contains("svp.bin in the system directory"));
    }
}
