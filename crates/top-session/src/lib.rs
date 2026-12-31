// SPDX-License-Identifier: MPL-2.0
//! Native frame delivery and presentation policy (ADR-0005 and ADR-0006).
#![no_std]
#![deny(clippy::float_arithmetic)]

extern crate alloc;
pub mod a7800;
pub use a7800::A7800Session;
mod a2600;
mod a2600_input;
mod a5200;
pub use a5200::{
    A5200_ARTIFACT_KEY, A5200_ASPECT_KEY, A5200_CROP_KEY, A5200_FRAME_CUT, A5200_KEYPAD,
    A5200_MASTERPLAY, A5200_PALETTE_KEY, A5200_STICK, A5200_TRAKBALL, A5200Artifact, A5200Aspect,
    A5200Checkpoint, A5200Crop, A5200Identity, A5200Palette, A5200Presentation, A5200Seed,
    A5200Session, A5200SharedObserver,
};
pub mod a8;
pub use a8::{
    A8_ASPECT_KEY, A8_CROP_KEY, A8_RUN_AHEAD_KEY, A8Crop, A8NtscPicture, A8PalPicture, A8Session,
    a8_pal_colour,
};
mod achievements;
pub mod cps_changer;
mod set_output;
mod set_state;
pub use cps_changer::CpsChangerSession;
pub mod arcade;
pub use arcade::ArcadeSession;
pub mod aux_screen;
pub use aux_screen::{AuxBank, AuxMonoPalette, AuxSurfacePresenter};
mod atari_picture;
pub use a2600::{
    A2600_AMIGA_MOUSE, A2600_ASPECT_KEY, A2600_ATARI_MOUSE, A2600_BOOSTER_GRIP, A2600_COMPUMATE,
    A2600_DRIVING, A2600_ELF_FAST_KEY, A2600_FAST_LOAD_KEY, A2600_FRAME_CUT, A2600_JOYSTICK,
    A2600_JOYSTICK_2B, A2600_KEYPAD, A2600_MEGA_DRIVE_PAD, A2600_MINDLINK, A2600_PADDLE_PAIR,
    A2600_PADDLES, A2600_PALETTE_KEY, A2600_PHOSPHOR_KEY, A2600_PORT_KEYS, A2600_POWER_ON_KEY,
    A2600_RUN_AHEAD_KEY, A2600_STANDARD_KEY, A2600_TRACKBALL, A2600_WINDOW_KEY, A2600Facts,
    A2600Session, A2600Settings, Aspect, ConsoleSwitches, Crop, Layout, Persistence, Window,
    a2600_controller_choice, a2600_controller_value, a2600_option_schema, a2600_settings,
    apply_a2600_rom_patches,
};
pub use a2600_input::submit_a2600_input;
pub use top_core::a2600::EEPROM_LEN as A2600_EEPROM_LEN;
pub use top_core::a2600::{PowerOnError as A2600PowerOnError, TapeMedia as A2600TapeMedia};

pub use top_core::profile;
pub use top_core::{PRO_SD_IDENTITY_FIELD, ProBattery, ProFpgaModel, ProLoadError, ProMount};
pub use top_probe::{
    a2600 as a2600_symbols, a5200 as a5200_symbols,
    listing::Cpu as SymbolCpu,
    ngp as ngp_symbols, snes_symbols,
    symbols::{Symbols, gba as gba_symbols, pce as pce_symbols, v810 as v810_symbols},
};
mod board_choice;
mod debug;
pub use debug::evidence;
pub use debug::snes::SnesDebugSession;
pub use debug::snes_cdl::SnesWidthHint;
pub use debug::snes_ppu::{
    encode_rgba_png as snes_ppu_encode_png, export_oam_sheet_png as snes_ppu_export_oam_sheet_png,
    export_palette_png as snes_ppu_export_palette_png,
    export_tilemap_png as snes_ppu_export_tilemap_png,
    export_tiles_png as snes_ppu_export_tiles_png,
    render_oam_sheet_rgba as snes_ppu_oam_sheet_rgba, render_palette_rgba as snes_ppu_palette_rgba,
    render_sprite_rgba as snes_ppu_sprite_rgba, render_tilemap_rgba as snes_ppu_tilemap_rgba,
    render_tiles_rgba as snes_ppu_tiles_rgba,
};
pub use debug::snes_stack::{SnesCallFrame, SnesCallKind};
mod palette;
pub use debug::cdl::{PhysicalCdl, PhysicalCdlSpace};
pub use debug::evidence::SparseCdl;
pub use debug::lspc::cartridge_lspc_view;
pub use debug::lynx::{
    LYNX_CLAIM_SUZY_DONE, LYNX_EVENT_SUZY_DONE, LynxCollectorFlags, LynxCpuRule, LynxObservedEvent,
    LynxSharedObserver,
};
pub use debug::memory_search::Search as PhysicalMemorySearch;
pub use debug::neo::{
    NEO_M68K, NEO_M68K_SPACE, NEO_Z80, NEO_Z80_SPACE, NeoMapAccess, NeoMapRegion,
};
pub use debug::neo_system::{
    cartridge_protection_view, cartridge_system_view, debug_dips_write_error,
};
pub use debug::ngp::{
    FLASH0 as NGP_FLASH0, FLASH1 as NGP_FLASH1, NgpDebugSession, NgpRun,
    SHARED_RAM as NGP_SHARED_RAM, SOUND_Z80 as NGP_SOUND_Z80,
    SOUND_Z80_PORTS as NGP_SOUND_Z80_PORTS, SOUND_Z80_SPACE as NGP_SOUND_Z80_SPACE, TLCS900H,
    TLCS900H_SPACE, VIDEO as NGP_VIDEO, WORK_RAM as NGP_WORK_RAM,
};
pub use debug::overlays::{
    OverlayExtent, OverlayHistory, OverlayImage, OverlayOrigin, OverlayPass, OverlayRange,
};
pub use debug::provenance::{ProvenanceMark, ProvenancePass, ProvenanceRecorder, ProvenanceSlot};
pub use debug::tdo_audio::tdo_audio_view;
pub use debug::tdo_portfolio::{TdoPortfolioDebugger, tdo_portfolio_view};
pub use debug::tdo_system::{
    TdoOperaIndex, TdoSystemCapture, TdoSystemCaptureMark, parse_tdo_nvram, tdo_nvram_view,
    tdo_pbus_view,
};
pub use debug::tdo_video::{TdoVideoObserver, tdo_video_view};
pub use debug::writers::PhysicalWriters;
pub use debug::ym2610::{cartridge_ym2610_vgm_capture, cartridge_ym2610_view};
pub use debug::{DebugSession, M68K, M68K_SPACE, PaletteEdit, PauseHandle, VDP, Z80, Z80_SPACE};
mod effects;
mod float_mode;
pub use float_mode::{FloatMode, WrongFloatMode, thread_float_mode_holds};
pub mod wswan;
pub use wswan::WswanSession;
pub mod gamecom;
pub use gamecom::{
    GAMECOM_FIELD_TICKS, GAMECOM_MODEL_KEY, GAMECOM_PALETTE_KEY, GamecomBootError, GamecomFirmware,
    GamecomMovie, GamecomPalette, GamecomSession, gamecom_option_schema,
};
pub mod gb;
pub mod gb_pair;
pub mod gb_quad;
pub mod gba;
pub use gb::GbSession;
pub use gba::{GbaSession, link::GbaLinkSession};
mod gg_pair;
pub use gg_pair::{GG_AUDIO_FOCUS_KEY, GgPairSession, GgSeatDigests};
pub mod cd32;
mod cd_rewind;
pub mod cdi;
pub use cdi::CdiSession;
pub mod channelf;
pub use channelf::ChannelFSession;
pub mod coleco;
pub use coleco::ColecoSession;
pub mod dc;
pub use dc::DcSession;
pub mod intv;
pub use intv::IntvSession;
mod hd;
#[cfg(test)]
#[path = "../tests/support/mcd_cdc.rs"]
mod mcd_cdc_fixture;
#[cfg(test)]
#[path = "../tests/support/mcd.rs"]
mod mcd_fixture;
pub mod odyssey2;
pub use odyssey2::Odyssey2Session;
pub mod pippin;
pub use pippin::PippinSession;
pub mod psx;
pub use psx::PsxSession;
pub mod pyuta;
pub use pyuta::PyutaSession;
pub mod saturn;
pub mod tvboy;
pub use tvboy::TvBoySession;
pub mod vb;
pub use vb::VbSession;
mod history;
mod hosted_rewind;
#[cfg(feature = "rewind-bench")]
pub use history::RewindSample;
pub use hosted_rewind::{HostedRewindPicture, HostedRewindRing};
pub use top_core::sms::{GgLinkOptions, GgPairBoard, GgPairSessionIdentity, GgSeat};
pub mod tdo;
pub use tdo::{
    ResolvedTdoSettings, TDO_ARM_CLOCK_KEY, TDO_ARM_OVERCLOCK_CLAIM_REFUSAL,
    TDO_CD_SPEED_CLAIM_REFUSAL, TDO_CD_SPEED_KEY, TDO_CEL_RESOLUTION_CLAIM_REFUSAL,
    TDO_CEL_RESOLUTION_KEY, TDO_CEL_SPEED_KEY, TDO_EXECUTION_KEY, TDO_FAST_CD_WARNING,
    TDO_FAST_CEL_CLAIM_REFUSAL, TDO_OPEN_FIRMWARE_CLAIM_REFUSAL, TDO_PATCHED_NORSA_CLAIM_REFUSAL,
    TDO_PLAY_PROFILE_CLAIM_REFUSAL, TDO_PLAY_PROFILE_DEBUG_REFUSAL, TDO_RGB_REVISION,
    TDO_RUN_AHEAD_CLAIM_REFUSAL, TDO_TOPEMU_OPEN_ROM_CLAIM_REFUSAL, TdoCheckpoint, TdoInput,
    TdoLaunchError, TdoMovie, TdoMovieEntry, TdoNvramProfiles, TdoNvramStatus, TdoPresentation,
    TdoReplayIdentity, TdoSession, tdo_arm_clock_option, tdo_cd_speed_option,
    tdo_cel_resolution_option, tdo_cel_speed_option, tdo_nvram_filename, tdo_option_schema,
};
pub use top_core::tdo::{
    TdoCdSpeed, TdoCdSpeedQualification, TdoCelSpeed, TdoClockMultiplier, TdoClockMultiplierError,
    TdoExecutionProfile, qualified_tdo_cd_speeds, tdo_cd_speed_native_only_reason,
    tdo_cd_speed_qualification,
};
pub mod jag;
pub mod lynx;
pub use lynx::{
    LYNX_FRAME_CUT, LYNX_HLE_BOOT_KEY, LynxCheckpoint, LynxInitialSaves, LynxLaunchError,
    LynxManifestData, LynxPresentation, LynxSession,
};
mod lynx_link;
pub use lynx_link::{
    LYNX_LINK_AUDIO_FOCUS_KEY, LYNX_LINK_GRID_GAP, LynxLinkDigests, LynxLinkGridLayout,
    LynxLinkLaunchError, LynxLinkSeatBoot, LynxLinkSeatRect, LynxLinkSession, LynxNetplayError,
    LynxNetplayInput, LynxNetplayOutcome, LynxNetplaySession, LynxPeerIdentity,
    lynx_link_grid_columns, lynx_link_grid_layout, lynx_link_save_filename, lynx_seat_key,
    lynx_seat_label, parse_lynx_seat_key,
};
pub use persistence::LynxSaveStore;
pub use top_core::lynx::link::LynxSeat;
pub mod marty;
pub use marty::MartySession;
mod mars;
mod mars_debug;
mod mars_replay;
pub use mars_debug::{SH_MASTER, SH_MASTER_SPACE, SH_SLAVE, SH_SLAVE_SPACE};
pub use mdcd::{SUB_68K, SUB_68K_SPACE, WORD_RAM_SPACE};
pub use settings::X32CD_PROFILE_KEY;
mod md;
mod md_replay;
mod mdcd;
pub use md_replay::{MdComposition, MdFirmwareIdentity, MediumIdentity};
pub mod mld;
pub use mld::MldSession;
pub mod n64;
pub use n64::{N64Boot, N64BootError, N64Session};
pub mod nes;
pub mod odyssey;
pub use odyssey::OdysseySession;
pub mod pcfx;
pub use nes::{
    ApuDebugSnapshot, ApuDmcView, ApuEnvelopeView, ApuFrameCounterView, ApuNoiseView, ApuPulseView,
    ApuStems, ApuTriangleView, MAX_NES_A12_LOG, MAX_NES_DMC_FETCH_LOG, NES_3D_KEY, NES_ASPECT_KEY,
    NES_CONSOLE_KEY, NES_EXPANSION_AUDIO_MOD_KEY, NES_FAMILY_TRAINER_A, NES_FAMILY_TRAINER_B,
    NES_FOUR_SCORE, NES_HORI_4P, NES_JOYPAD, NES_NTSC_FILTER_KEY, NES_OVERSCAN_CROP_KEY,
    NES_PALETTE_DATA_KEY, NES_PALETTE_FILE_KEY, NES_PALETTE_KEY, NES_PORT_KEYS, NES_PORT1_KEY,
    NES_PORT2_KEY, NES_POWER_ON_RAM_KEY, NES_POWER_PAD_A, NES_POWER_PAD_B, NES_REGION_KEY,
    NES_RUN_AHEAD_KEY, NES_SNES_MOUSE, NES_SPRITE_LIMIT_KEY, NES_VAUS, NES_ZAPPER, Nes3dView,
    NesA12EdgeDirection, NesA12EdgeEntry, NesA12LogView, NesApuMix, NesApuRevision, NesApuSnapshot,
    NesApuView, NesAudioChannel, NesBoardIrqState, NesBoardKind, NesBoardRegisters,
    NesBoardSnapshot, NesBoardView, NesBootError, NesBootOptions, NesBreak, NesChrBankMap,
    NesChrBankSelect, NesChrPaletteSelect, NesChrView, NesConsoleChoice, NesCropPreset,
    NesDmcDmaSnapshot, NesDmcFetchEntry, NesDmcFetchLogView, NesEventFrame, NesEventGrid,
    NesEventKind, NesEventsView, NesExpansionAudioSample, NesExpansionAudioSnapshot,
    NesFdsAudioSnapshot, NesFdsEnvelopeView, NesFrameEvent, NesMemory, NesMmc5AudioSnapshot,
    NesMmc5PcmView, NesMmc5PulseView, NesN163AudioSnapshot, NesN163ChannelView, NesNametableSlot,
    NesNametableView, NesOamView, NesPaletteMode, NesPaletteView, NesPowerOnRamChoice,
    NesPpuSnapshot, NesPpuView, NesPrgBacking, NesPrgWindow, NesRegionChoice, NesSession, NesStep,
    NesStop, NesSunsoft5bAudioSnapshot, NesSunsoft5bChannelView, NesVrc6AudioSnapshot,
    NesVrc6PulseView, NesVrc6SawView, NesVrc7AudioSnapshot, NesVrc7ChannelView, encode_pal_hex,
    nes_option_schema, nes_port_device_from_option, nes_port_device_key,
};
pub use pcfx::{
    PCFX_BIOS, PCFX_DRAM, PCFX_FXBMP, PCFX_FXBMP_KEY, PCFX_INTERNAL_BACKUP, PCFX_IO, PCFX_MEMORY,
    PCFX_MOUSE, PCFX_PAD, PCFX_RGB_REVISION, PCFX_V810, PcfxBackupBootError, PcfxBoot,
    PcfxCheckpoint, PcfxMovie, PcfxMovieEntry, PcfxPresentation, PcfxSession, pcfx_fxbmp_option,
};
pub use top_core::pcfx::{
    PcfxBios, PcfxBiosError, PcfxBiosRevision, PcfxHostEvent, PcfxPortDevice, PcfxProfile,
    PcfxSaveStore,
};
mod neogeo;
pub mod neogeo_persist;
mod neogeo_saves;
pub mod nes_video;
mod ngcd;
mod ngcd_video;
mod ngp;
mod ngp_saves;
pub use mars::S32xView;
pub use mars_replay::S32xMedia;
pub use neogeo::{
    NEOGEO_ACHIEVEMENT_CONSOLE_ID, NEOGEO_ACHIEVEMENT_GUEST_BASE, NEOGEO_ACHIEVEMENT_LEN,
    NEOGEO_BIOS_KEY, NEOGEO_BOARD_KEY, NEOGEO_CONTROLLER_KEY, NEOGEO_CROP_304_KEY,
    NEOGEO_DIP_CHUTES_KEY, NEOGEO_DIP_COMM_ID_KEY, NEOGEO_DIP_CONTROLLER_KEY,
    NEOGEO_DIP_FREE_PLAY_KEY, NEOGEO_DIP_FREEZE_KEY, NEOGEO_DIP_LINK_KEY, NEOGEO_DIP_SETTING_KEY,
    NEOGEO_FIELD_CUT, NEOGEO_IRRMAZE_TRACKBALL, NEOGEO_JOYPAD, NEOGEO_KIZUNA_4P, NEOGEO_MAHJONG,
    NEOGEO_POPBOUNCE_DIAL, NEOGEO_REGION_KEY, NEOGEO_RTC_KEY, NEOGEO_RUN_AHEAD_KEY,
    NeoGeoFirmwareClass, NeoGeoManifestData, NeoGeoPowerOn, NeoGeoReplayIdentity, NeoGeoSession,
    NeoGeoSlotMedia, ResolvedNeoGeoSettings, neogeo_achievement_guest, neogeo_achievement_offset,
    neogeo_option_schema, pad_bits as neogeo_pad_bits,
};
pub use neogeo_saves::{
    FIXED_CLOCK as NEOGEO_FIXED_CLOCK, NeoGeoSaves, NeoGeoStart, OpenError as NeoGeoOpenError,
    OpenRequest as NeoGeoOpenRequest, RtcSeed as NeoGeoRtcSeed, StagedCard as NeoGeoStagedCard,
    cart_ram_boot as neogeo_cart_ram_boot, open as neogeo_open_saves,
};
pub use nes_video::{
    NES_ACTIVE_HEIGHT, NES_ACTIVE_WIDTH, NES_DEFAULT_CROP_NTSC, NES_FULL_APERTURE, NES_PAR_NTSC,
    NES_PAR_PAL, NES_PAR_PAL_APPROX, NES_PAR_SQUARE, NTSC_V1_SHA256, NesAspectMode,
    NesCustomPalette, NesOverscanCrop, NesPalError, NesPalette, NesPaletteStandard,
    NesPaletteVersion, NesPresentationSettings, NesPresentedFrame, NesPresenter, NtscFilter,
    PAL_BASE_BYTES, PAL_BASE_ENTRIES, PAL_EXPANDED_BYTES, PAL_EXPANDED_ENTRIES, PAL_V1_SHA256,
    display_aspect_ratio as nes_display_aspect_ratio, pixel_aspect_ratio as nes_pixel_aspect_ratio,
};
pub use ngcd::{
    NGCD_FAST_CD_WARNING, NGCD_PROTECTION_OPTION_KEY, NGCD_RUN_AHEAD_KEY, NGCD_SPEED_OPTION_KEY,
    NgcdFirmwareClass, NgcdReplayIdentity, NgcdSession, ResolvedNgcdSettings,
    UNIVERSE_CDZ_CARD_PREP_FIELDS, UNIVERSE_CDZ_CARD_PREP_INPUTS, UniverseCardPrepError,
    is_blank_card, ngcd_card_filename, ngcd_default_hypotheses, ngcd_protection_option,
    ngcd_speed_option, prepare_universe_cdz_card,
};
pub use ngcd_video::{NGCD_RGB_REVISION, NgcdPresentation};
pub use ngp::{
    MovieInput, NGP_ACHIEVEMENT_GUEST_BASE, NGP_ACHIEVEMENT_LEN, NGP_AUDIO_FOCUS_KEY,
    NGP_HLE_BIOS_KEY, NGP_LCD_GHOSTING_KEY, NGP_LCD_GRID_KEY, NGP_MODEL_KEY, NGP_POWER_KEY,
    NGP_RTC_KEY, NGP_RUN_AHEAD_KEY, NgpBoot, NgpBootError, NgpEnd, NgpFirmwareClass, NgpMovie,
    NgpMovieEntry, NgpPairSession, NgpReplayIdentity, NgpSeat, NgpSession, ngp_achievement_guest,
    ngp_achievement_offset, ngp_option_schema,
};
pub use ngp_saves::{
    Confirmed as NgpConfirmed, NgpSaves, NgpStart, OpenError as NgpOpenError,
    cartridge_key as ngp_cartridge_key, open as ngp_open_saves,
    open_factory as ngp_open_factory_saves,
};
pub use top_core::neogeo::{
    Availability as NeoGeoAvailability, Board as NeoGeoBoard, BoardVariant as NeoGeoBoardVariant,
    BootError as NeoGeoBootError, CabinetBoot as NeoGeoCabinetBoot, CardBoot as NeoGeoCardBoot,
    CardSlot as NeoGeoCardSlot, ControllerKind as NeoGeoControllerKind, Firmware as NeoGeoFirmware,
    Fit as NeoGeoFit, Input as NeoGeoInput, Peripherals as NeoGeoPeripherals,
    Wiring as NeoGeoWiring,
    board::MEMCARD_BYTES as NEOGEO_MEMCARD_BYTES,
    mvs::{
        DIP_CABINET as NEOGEO_DIP_CABINET, DIP_FREE_PLAY as NEOGEO_DIP_FREE_PLAY,
        DIP_FREEZE as NEOGEO_DIP_FREEZE, DIP_LINK_ENABLE as NEOGEO_DIP_LINK_ENABLE,
        DIP_LINK_ID as NEOGEO_DIP_LINK_ID, DIP_LIVE_MASK as NEOGEO_DIP_LIVE_MASK,
        DIP_MAHJONG as NEOGEO_DIP_MAHJONG, DIP_SETTING_MODE as NEOGEO_DIP_SETTING_MODE,
    },
    rtc::{Calendar as NeoGeoCalendar, Upd4990a as NeoGeoUpd4990a},
};
pub use top_core::ngcd::{
    CdSpeed, HARDCORE_PROTECTION_NOTICE, NgcdOptions, ProtectionMode, SPEED_QUALIFICATION_LABEL,
    is_speed_available, native_only_reason, qualified_speeds,
};
pub use top_core::{
    CD_BRAM_LEN, PcbCapacity, PcbConfig, PcbSlot, S32x, S32xCdFirmware, S32xCdProfile,
    S32xFirmware, S32xPeer, S32xProfile,
};
mod x32_video;
pub use x32_video::{S32X_VIDEO_VIEW_KEY, S32xLayers, run_s32x_field, run_s32xcd_field};
mod x32cd;
pub use x32cd::{X32CdAv, X32CdCapture, X32CdCheckpoint, X32CdField, X32CdRunError};
mod memory;
mod observe;
pub mod pce;
mod persistence;
pub use pce::{
    PCE_LCD_KEY, PCE_RUN_AHEAD_KEY, PCE_VIEWPORT_KEY, PceCheckpoint, PcePadSwitches, PceSession,
    PceViewport, pce_option_schema, pce_save_filename,
};
mod picture_codec;
mod rewind;
mod save_notice;
pub mod save_set;
mod sms;
mod snes;
mod state;
pub use sms::{
    SC_KEYBOARD, SC_RESET, SG_TABLET, SG_TABLET_ID, SG_TABLET_PORT, SmsSession, SmsStaging,
};
pub use snes::{
    SNES_BOARD_KEY, SNES_DUAL_JUSTIFIER, SNES_IPL_KEY, SNES_JOYPAD, SNES_JUSTIFIER, SNES_MOUSE,
    SNES_MULTITAP, SNES_PORT_KEYS, SNES_PORT1_KEY, SNES_PORT2_KEY, SNES_REGION_KEY,
    SNES_RUN_AHEAD_KEY, SNES_SUPER_SCOPE, SNES_XBAND_KEYBOARD, SNES_XBAND_OFFLINE_MODEM_KEY,
    SnesBoot, SnesBootError, SnesCheatError, SnesFirmwareClass, SnesGunInput, SnesInputEvent,
    SnesMouseInput, SnesMovie, SnesMovieEntry, SnesMovieError, SnesNetplayError, SnesNetplayInput,
    SnesNetplayMismatch, SnesNetplayOutcome, SnesNetplayPolicy, SnesNetplaySession,
    SnesPeerIdentity, SnesPeripheral, SnesPort1Input, SnesPort2Input, SnesReplayIdentity,
    SnesResyncReason, SnesRtcWrite, SnesSaveKey, SnesSession, SnesSgbBoot, SnesXbandBoot,
    snes_option_schema, snes_pad_from_host_buttons, snes_peripheral_from_option,
};
pub use top_core::cartridge::sms::{
    BatterySave as SmsBatterySave, BoardChoice as SmsBoardChoice,
    PayloadIdentity as SmsPayloadIdentity, SaveKey as SmsSaveKey,
};
pub use top_core::sms::{ScContact, SgSessionIdentity, Sms, SmsBios, SmsBoard, SmsSessionIdentity};

pub use effects::EffectJournal;
pub use observe::{Admit, Observation, ObservationFact, ObservationView};
pub use persistence::{
    GgPairBootError, PcbBatteryWrite, SavePage, SaveStoreId, SaveWrite, WriteAck,
    pcfx_backup_filename,
};
pub use rewind::{RewindCapture, RewindCounters, RewindResult};
pub use state::{
    GuardError, SlotInfo, guarded_load, inspect_slot, slot_file, slot_front, wrap_slot,
};
mod run_ahead;
mod sealed;
pub use sealed::{SealedField, SealedFieldResolver};
mod settings;
mod system;
mod tia;
mod video;

pub use board_choice::{
    AUTO_BOARD, BOARD_CHOICES, BoardChoice, board_choice, describe_board, select_board, short_board,
};
pub use settings::ProCdContent;
pub use settings::{
    GUN_CROSSHAIR_KEY, GUN_SHOT_MARKER_KEY, INTERLACE_KEY, MCD_RESOLUTION_KEY, MD_ACTIVATOR,
    MD_BOARD_KEY, MD_EA_TAP, MD_M68K_CLOCK_KEY, MD_MEGA_MOUSE, MD_PS2_HIGH, MD_PS2_LOW,
    MD_REGION_KEY, MD_SATURN_KEYBOARD, MD_SEGA_MOUSE, MD_TEAM_PLAYER, MD_TEN_KEY,
    MD_XBAND_KEYBOARD, MdSettings, MegaSdContent, MegaSdFirmware, Mode1Content, PAD_KEYS,
    PBC_SMS_PAD, PbcLaunch, SMS_3D_DEFAULT, SMS_3D_KEY, SMS_ANAGLYPH_COLOUR_KEY, SMS_APERTURE_KEY,
    SMS_GLASSES_KEY, SMS_PADDLE, SMS_PHASER, SMS_PORT_KEYS, SMS_SPORTS_PAD, SMS_SWAP_EYES_KEY,
    SMS_TV_KEY, SVP_CLOCK_KEY, SmsSettings, TMSS_KEY, X32_FAST_CARTRIDGE_ROM_KEY,
    X32CdMode1Content, XbandSaveImages, fired_video_hack_titles, md_keyboard_device,
    md_m68k_clock_option, md_port_choice, sms_3d_option, sms_anaglyph_colour_option,
    sms_glasses_option, sms_swap_eyes_option, sms_tv_option, svp_clock_option,
};
pub use system::{MdCdStaging, MdStaging, MountedMedia, SessionSystem};
pub use top_core::cartridge::{Format, Header, Image, Territories, header_from_prefix};
/// What a load can refuse, for a shell to explain to the player.
pub use top_core::{
    CdBiosIdentity, CdLoadError, CdRegion, MdCd, MdLoadError, StateError,
    cartridge::{
        Board as CartBoard, CartError, ImageError, Mapper as CartMapper, ProfileReason, Provenance,
    },
};

/// How many bytes from the start of a cartridge file
/// [`cartridge_territories`] reads.
pub const CARTRIDGE_HEADER_PREFIX: usize = top_core::cartridge::HEADER_PREFIX;

/// The territories a Mega Drive cartridge file's header declares, for a
/// game library to show, from the file's first [`CARTRIDGE_HEADER_PREFIX`]
/// bytes and its length. `None` for a file that is not a cartridge, or that
/// declares none the parser reads (crates/top-cart/src/lib.rs, ROM header, S1).
#[must_use]
pub fn cartridge_territories(prefix: &[u8], len: u64) -> Option<Territories> {
    let header = top_core::cartridge::header_from_prefix(prefix, usize::try_from(len).ok()?)?;
    top_core::cartridge::Header::new(&header).territories()
}
pub use top_state::{file::Directory, xxh64};
pub use video::{
    DacProfile, DacTable, MEASURED, PLACEHOLDER, Surface, SurfaceDigest, TI_COMPONENT, TI_COMPOSITE,
};

use alloc::{boxed::Box, vec, vec::Vec};
use system::{DOTS, LINES, PCM, SAMPLE_RATE};
use top_core::{
    Composition, System,
    av::{AudioSink, FieldWriter, PcmBatch, PixelCode, SourceLine, SourceSpan},
};
use top_host_api::{FieldInfo, Line, SourceId};

/// Digests of the last complete field. Absent for a failed or incomplete run.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FrameDigests {
    pub vid2: u64,
    pub aud1: u64,
}

pub struct NativeSession<C: Composition>
where
    System<C>: SessionSystem,
{
    port_movie: Option<PortMovie>,
    system: System<C>,
    // Keep state scratch and snapshot slots off the stack while launchers
    // pass a session by value through preflight and startup.
    staging: Box<<System<C> as SessionSystem>::Staging>,
    capture: Capture,
    surface: Surface,
    palette: Option<palette::Capture>,
    profile: DacProfile,
    crop_active: bool,
    settings: <System<C> as SessionSystem>::Settings,
    info: top_host_api::CoreInfo,
    caps: top_host_api::SessionCaps,
    integrity_gate: IntegrityGate,
    next_index: u64,
    field_info: Option<FieldInfo>,
    digests: Option<FrameDigests>,
    /// The session's enabled cheat patches. Session state only: never
    /// serialized into a state image (see top-cheats).
    cheats: top_cheats::Patches,
}

impl<C: Composition> top_core::DiagnosticMachine for NativeSession<C>
where
    System<C>: SessionSystem + top_core::DiagnosticMachine,
{
    fn set_diagnostics(&mut self, enabled: bool) {
        self.system.set_diagnostics(enabled);
    }

    fn suspend_diagnostics(&mut self, suspended: bool) {
        self.system.suspend_diagnostics(suspended);
    }

    fn drain_diagnostics(&mut self, sink: &mut dyn FnMut(top_core::DiagnosticEvent)) -> u64 {
        self.system.drain_diagnostics(sink)
    }

    fn diagnostic_drive(&self) -> Option<top_core::DriveStatus> {
        self.system.diagnostic_drive()
    }
}

impl<C: Composition> NativeSession<C>
where
    System<C>: SessionSystem,
{
    #[must_use]
    pub const fn cut(&self) -> top_host_api::Time {
        self.system.cut()
    }

    #[must_use]
    pub const fn behaviour_epoch(&self) -> u32 {
        self.system.behaviour_epoch()
    }

    #[must_use]
    pub const fn digests(&self) -> Option<FrameDigests> {
        self.digests
    }

    #[must_use]
    pub fn surface_digest(&self) -> Option<SurfaceDigest> {
        self.field_info.filter(|info| info.complete)?;
        Some(System::<C>::surface_digest(
            &self.staging,
            &self.surface,
            self.profile,
        ))
    }

    #[must_use]
    pub fn using_svp_cartridge_boot(&self) -> bool {
        self.system.using_svp_cartridge_boot()
    }

    /// Replace the session's enabled cheat patches. The ROM part is
    /// installed on the cartridge read path now; the RAM part applies
    /// at the start of the next field. Reports which patch kinds this
    /// composition can apply; an unsupported kind never applies, and
    /// the caller can say so in the panel. While an integrity claim or
    /// integrity mode is active, cheats are refused without dropping
    /// the active claim.
    pub fn set_cheats(&mut self, mut patches: top_cheats::Patches) -> top_cheats::Support {
        if self.integrity_gate.forced {
            return top_cheats::Support {
                rom: false,
                ram: false,
            };
        }
        let Some(supported) = self.system.try_install_cheats(&self.staging, &patches) else {
            return top_cheats::Support::NONE;
        };
        patches.retain_supported(supported);
        // Any patch that will actually apply, ROM-only included,
        // alters the run: record it in the integrity gate at
        // install time, so the integrity report can never claim
        // stock behaviour for a session that ran with cheats.
        if !patches.is_empty() {
            self.integrity_gate.record_outside_write();
        }
        self.cheats = patches;
        supported
    }

    /// The session's enabled cheat patches.
    #[must_use]
    pub fn cheats(&self) -> &top_cheats::Patches {
        &self.cheats
    }

    /// Uninstall any active cheat patches when entering integrity mode.
    pub(crate) fn clear_cheats_for_integrity(&mut self) {
        if !self.cheats.is_empty() {
            let empty = top_cheats::Patches::new();
            let _ = self.system.install_cheats(&empty);
            self.cheats = empty;
        }
    }

    /// Apply this field's cheat RAM writes at the current cut. Called
    /// at the start of every field run; a no-op when cheats are off or
    /// integrity mode is active. A write that changes RAM counts as an
    /// outside write, so a cheated run never claims stock integrity.
    pub(crate) fn apply_cheats_at_cut(&mut self) {
        if self.integrity_gate.forced || self.cheats.ram_is_empty() {
            return;
        }
        if self.system.apply_cheats_field(&self.cheats) {
            System::<C>::cheats_applied(&mut self.staging, &self.cheats);
            self.integrity_gate.record_outside_write();
        }
    }
}

#[derive(Clone)]
struct Capture {
    view: Option<(FieldInfo, usize, usize)>,
    lines: Vec<SourceLine>,
    spans: Vec<SourceSpan>,
    codes: Vec<PixelCode>,
    projected: Vec<Line>,
    pcm: Pcm,
}

impl Capture {
    fn new() -> Self {
        Self::with_capacity(LINES, DOTS, DOTS)
    }

    fn with_capacity(lines: usize, spans: usize, codes: usize) -> Self {
        Self {
            view: None,
            lines: vec![SourceLine::default(); lines],
            spans: vec![SourceSpan::default(); spans],
            codes: vec![PixelCode(0); codes],
            projected: Vec::with_capacity(lines),
            pcm: Pcm {
                first: 0,
                frames: Vec::with_capacity(PCM),
                complete: true,
            },
        }
    }

    fn field(&self) -> Option<top_host_api::Field<'_>> {
        let (info, spans, codes) = self.view?;
        Some(top_host_api::Field {
            info,
            lines: &self.projected,
            spans: &self.spans[..spans],
            codes: &self.codes[..codes],
            select: &[],
        })
    }

    fn start<'a, 'p>(
        &'a mut self,
        first: u64,
        prefix: Option<top_core::av::FieldPrefix>,
        palette: Option<&'p mut Vec<PixelCode>>,
    ) -> (palette::Writer<'a, 'p>, &'a mut Pcm, &'a mut Vec<Line>) {
        let mut writer = FieldWriter::new(&mut self.lines, &mut self.spans, &mut self.codes);
        if let Some(prefix) = prefix {
            writer.resume(prefix);
        } else {
            self.pcm.first = first;
            self.pcm.frames.clear();
            self.pcm.complete = true;
        }
        self.projected.clear();
        (
            palette::Writer::new(writer, palette, prefix.is_none()),
            &mut self.pcm,
            &mut self.projected,
        )
    }
}

struct Pcm {
    first: u64,
    frames: Vec<[i16; 2]>,
    complete: bool,
}

impl Clone for Pcm {
    /// The capacity is the field's sample budget, so a copy must keep it.
    fn clone(&self) -> Self {
        let mut frames = Vec::with_capacity(self.frames.capacity());
        frames.extend_from_slice(&self.frames);
        Self {
            first: self.first,
            frames,
            complete: self.complete,
        }
    }
}

impl Pcm {
    /// AUD1 of a field whose every sample was captured.
    fn digest(&self) -> Option<u64> {
        self.complete
            .then(|| top_core::av::audio_digest(self.first, &self.frames))
            .flatten()
    }
}

impl AudioSink for Pcm {
    fn push(&mut self, batch: PcmBatch<'_>) {
        if self.first + self.frames.len() as u64 != batch.first
            || batch.rate != SAMPLE_RATE
            || batch.frames.len() > self.frames.capacity() - self.frames.len()
        {
            self.complete = false;
        }
        if self.complete {
            self.frames.extend_from_slice(batch.frames);
        }
    }
}

const MD_VIDEO: SourceId = SourceId(top_core::av::SourceId::MegaDrive as u32);

fn project(field: &top_core::av::Field<'_>, projected: &mut Vec<Line>) -> top_host_api::FieldInfo {
    project_in_domain(field, projected, top_host_api::DomainId::Md)
}

fn project_in_domain(
    field: &top_core::av::Field<'_>,
    projected: &mut Vec<Line>,
    domain: top_host_api::DomainId,
) -> FieldInfo {
    projected.extend(field.lines.iter().map(|line| Line {
        source: SourceId(field.source as u32),
        raster: line.raster,
        origin: top_host_api::Time {
            domain,
            edge: line.origin,
        },
        spans: line.first_span..line.first_span + line.span_count,
    }));
    project_info_in_domain(field.info, domain)
}

fn project_info(info: top_core::av::FieldInfo) -> FieldInfo {
    project_info_in_domain(info, top_host_api::DomainId::Md)
}

fn project_info_in_domain(
    info: top_core::av::FieldInfo,
    domain: top_host_api::DomainId,
) -> FieldInfo {
    FieldInfo {
        index: info.index,
        start: top_host_api::Time {
            domain,
            edge: info.start,
        },
        end: top_host_api::Time {
            domain,
            edge: info.end,
        },
        parity: info.parity,
        aligned: info.aligned,
        start_cut: info.start_cut,
        complete: info.complete,
        standard: info.standard,
        aperture: info.aperture,
    }
}

impl Surface {
    /// Resolve a standalone core field through the MD presentation path.
    pub fn resolve_md_field(
        &mut self,
        field: &top_core::av::Field<'_>,
        rows: (u16, u16),
        profile: DacProfile,
    ) -> FieldInfo {
        let mut lines = Vec::with_capacity(field.lines.len());
        let info = project(field, &mut lines);
        self.set_md_raster_order(rows.0, rows.1);
        self.resolve(
            &top_host_api::Field {
                info,
                lines: &lines,
                spans: field.spans,
                codes: field.codes,
                select: &[],
            },
            profile,
        );
        info
    }
}

pub mod execution;
pub use top_host_api::IntegrityClaim;

// Mutation paths check the gate at dispatch, including handles acquired
// while it was open. Pads, warm reset and port changes are recorded events.
#[derive(Default)]
struct IntegrityGate {
    forced: bool,
    claim: Option<IntegrityClaim>,
    cold_boot_invalidated: bool,
    /// External writes, including debug palette edits (ADR-0006 §1.6).
    outside_writes: u64,
}

impl IntegrityGate {
    fn check_enhanced_psg(enabled: bool) -> Result<(), top_host_api::DebugError> {
        if enabled {
            Err(top_host_api::DebugError::IntegrityOption(
                top_host_api::ENHANCED_PSG_COLD_BOOT,
            ))
        } else {
            Ok(())
        }
    }

    const fn check(&self) -> Result<(), top_host_api::EventError> {
        if self.forced {
            Err(top_host_api::EventError::Refused)
        } else {
            Ok(())
        }
    }

    const fn active_claim(&self) -> Option<IntegrityClaim> {
        self.claim
    }

    const fn is_tainted(&self, cut_edge: u64) -> bool {
        cut_edge != 0 || self.cold_boot_invalidated || self.outside_writes != 0
    }

    const fn check_entry(&self, cut_edge: u64) -> Result<(), top_host_api::DebugError> {
        if self.is_tainted(cut_edge) {
            Err(top_host_api::DebugError::IntegrityRequiresColdBoot)
        } else {
            Ok(())
        }
    }

    fn record_outside_write(&mut self) {
        self.outside_writes = self.outside_writes.wrapping_add(1);
        self.cold_boot_invalidated = true;
    }

    const fn invalidate_cold_boot(&mut self) {
        self.cold_boot_invalidated = true;
    }

    fn record_load_report(&mut self, report: top_state::file::LoadReport) {
        self.cold_boot_invalidated = true;
        if report.compatibility == top_state::file::Compatibility::Migrated || report.tainted {
            self.outside_writes = self.outside_writes.wrapping_add(1);
        }
    }

    const fn enter(&mut self, claim: IntegrityClaim) {
        self.forced = true;
        self.claim = Some(claim);
    }

    /// Close the mutation gate without minting an [`IntegrityClaim`], for
    /// legacy `set_integrity_mode(true)` calls on a tainted or ineligible timeline.
    const fn force_without_claim(&mut self) {
        self.forced = true;
        self.cold_boot_invalidated = true;
    }

    const fn leave(&mut self) {
        if self.forced || self.claim.is_some() {
            self.cold_boot_invalidated = true;
        }
        self.forced = false;
        self.claim = None;
    }
}

mod verify;
pub use verify::{VerifyGate, VerifyHold};
mod cd_movie;
mod port_movie;
pub use cd_movie::{CdSwap, CdSwapEvent, CdSwapMovie, CdSwapReplayError};
pub use port_movie::{PortChange, PortMovie};

/// A recognized cartridge family for which this session cannot be built.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct UnsupportedCartridgeFamily(pub &'static str);

impl core::fmt::Display for UnsupportedCartridgeFamily {
    fn fmt(&self, out: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(
            out,
            "{} cartridge playback is unavailable in this build.",
            self.0
        )
    }
}

impl core::error::Error for UnsupportedCartridgeFamily {}
