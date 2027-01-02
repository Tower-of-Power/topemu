// SPDX-License-Identifier: MPL-2.0
//! Arcade cabinet host (ADR-0075). `TestBoard` publishes one sample per tick,
//! one full raster per frame. DIP selections are part of the boot identity.
use crate::{
    PauseHandle,
    md::NoMemory,
    save_set::{Lineage, SaveSet},
    set_output::Output,
    system::stopped,
};
use alloc::{boxed::Box, format, string::String, vec, vec::Vec};
use core::num::NonZeroU64;
use top_core::{
    CdMedia, Slot, System,
    arcade::{
        Arcade, ArcadeExt, ArcadeMachine, BoardId, DipBank, GameDef, KeptMemory, LoadedRegions,
        NvramKind, PlayerInput, ScreenOrientation, atarisy2,
        drivers::{atomiswave::Saves as AtomiswaveSaves, cps3, psikyo_sh2, zn1_capcom},
        frogger, irem_m52,
        romset::{atomiswave, naomi},
        test_board::RATE,
    },
};
use top_host_api::{
    AvInfo, ControlError, CoreInfo, CoreSession, DeviceControls, DeviceInput, DevicePath,
    EnhancementClass, EventError, ExecutionAlternative, ExecutionIdentity, ExecutionPhase,
    ExecutionProfile, ExecutionReport, FrameOutputs, FrameRef, HostEvent, HostEventKind,
    IntegrityReport, LayerTap, Level, MediaControl, MemoryMap, OptionCategory, OptionDef,
    OptionSet, OptionValue, PcmBatch, PortDevice, PortSet, Probe, Ratio, ResetKind, RunControl,
    RunOutcome, SaveId, SessionCaps, StateContext, StateError, StateSink, StateSource, StateToken,
    StopReason, Time, VideoOut,
    controls::admit_device,
    keys::{DeviceKeys, KeySet, admit_keys},
};
mod debug;
#[cfg(test)]
mod debug_tests;
pub mod devices;
mod state;
#[cfg(test)]
mod tests;

pub const NVRAM: SaveId = SaveId {
    console: 0,
    decl: 0,
    at: DevicePath::CONSOLE,
};
pub const EEPROM: SaveId = SaveId { decl: 1, ..NVRAM };

/// The row of an integrity report for a NAOMI GD-ROM set. There is no option
/// for it yet, because the media board cannot start a game itself.
const DIMM_START: (&str, &str) = (
    "naomi.gd_rom_start",
    "game in the DIMM memory, media board not running",
);

// Indices 0 and 1 already identify content-owned battery RAM and EEPROM.
pub const CPS3_EEPROM: SaveId = SaveId { decl: 2, ..NVRAM };
pub const CPS3_FRAM: SaveId = SaveId { decl: 3, ..NVRAM };
pub const CPS3_SIMMS: SaveId = SaveId { decl: 4, ..NVRAM };
pub const MIE_EEPROM: SaveId = SaveId { decl: 5, ..NVRAM };
pub const BOOT_FLASH: SaveId = SaveId { decl: 6, ..NVRAM };
/// The serial memory of a NAOMI cartridge.
pub const CART_SERIAL: SaveId = SaveId { decl: 7, ..NVRAM };

/// Balanced adds Proved paths alone, so it keeps the identity of the model.
const BALANCED: ExecutionReport = ExecutionReport {
    selected: ExecutionProfile::Play,
    identity: ExecutionIdentity::Exact,
};

/// Primary cabinet memory. CPS-3 also has cartridge and SIMM saves.
#[must_use]
pub fn cabinet_save(game: &GameDef) -> Option<SaveId> {
    let part = game.driver.nvram.first()?;
    if game.driver.board_id == BoardId::Cps3 {
        return Some(CPS3_EEPROM);
    }
    Some(SaveId {
        decl: u8::from(matches!(
            part.kind,
            NvramKind::Eeprom93c46
                | NvramKind::Eeprom93c56
                | NvramKind::ParallelEeprom
                | NvramKind::Eeprom28c16
        )),
        ..NVRAM
    })
}
pub const JOYSTICK: u32 = 1;
pub const WHEEL: u32 = 5;
/// The handlebar of Paperboy.
pub const YOKE: u32 = 6;
/// A wheel without stops and its pedal.
pub const FREE_WHEEL: u32 = 7;
/// The stick of 720 Degrees.
pub const STICK: u32 = 8;
/// The wheel, the pedal and the buttons of APB.
pub const POLICE_CAR: u32 = 9;
/// The Mahjong panel of G-Taste.
pub const MAHJONG: u32 = 10;
/// Which screens of a cabinet with two the host shows.
pub const SCREENS_VIEW: &str = "arcade_screens_view";
pub const TEST_MODE: &str = "arcade_test_mode";
pub const COINAGE: &str = "arcade_coinage";
const PCM_RATE: Ratio = ratio(RATE, 1);
const ASPECT: Ratio = ratio(10, 7);
const CAPS: SessionCaps = SessionCaps {
    probe: true,
    layers: false,
    timestamped_input: false,
    managed_states: false,
    determinism_claim: true,
    preserves_state_on_load_failure: true,
};

const fn ratio(numerator: u64, denominator: u64) -> Ratio {
    Ratio {
        numerator,
        denominator: NonZeroU64::new(denominator).unwrap(),
    }
}

/// Shape of the picture after the cabinet turns it. `width` and `height`
/// are the turned raster, so a monitor on its side is the taller one.
fn picture_aspect(
    board: BoardId,
    orientation: ScreenOrientation,
    width: u16,
    height: u16,
) -> Ratio {
    match board {
        BoardId::TestBoard => ASPECT,
        BoardId::Cps1
        | BoardId::Cps2
        | BoardId::Cps3
        | BoardId::System32
        | BoardId::Atomiswave
        | BoardId::Naomi
        | BoardId::MidwayYUnit
        | BoardId::MidwayTUnit
        | BoardId::MidwayWolfUnit
        | BoardId::AtariSystem2
        | BoardId::PsikyoSh2
        | BoardId::Zn1Capcom => {
            if height > width {
                ratio(3, 4)
            } else {
                ratio(4, 3)
            }
        }
        // Every raster here is about as tall as wide, so its shape does not
        // tell. Traverse USA and Shot Rider have a monitor on its side.
        BoardId::IremM52 => match orientation {
            ScreenOrientation::Rot90
            | ScreenOrientation::Rot270
            | ScreenOrientation::Rot90FlipX => ratio(3, 4),
            _ => ratio(4, 3),
        },
        BoardId::Frogger => ratio(7, 8),
        BoardId::Model1 => ratio(u64::from(width), u64::from(height)),
    }
}

/// Shape of the picture with every monitor of the cabinet.
fn cabinet_aspect(game: &GameDef, width: u16, height: u16) -> Ratio {
    let driver = game.driver;
    let mut aspect = picture_aspect(driver.board_id, driver.screen.orientation, width, height);
    if driver.board_id == BoardId::PsikyoSh2 {
        aspect.numerator *= u64::from(psikyo_sh2::monitors(game));
    }
    aspect
}

/// The part of a picture with two screens that the host shows. A host choice,
/// in no state.
#[derive(Clone, Copy, Default)]
enum View {
    #[default]
    Both,
    Left,
    Right,
}

impl View {
    const ALL: [Self; 3] = [Self::Both, Self::Left, Self::Right];

    const fn key(self) -> &'static str {
        match self {
            Self::Both => "both",
            Self::Left => "left",
            Self::Right => "right",
        }
    }
}

/// Confirmed frames from one copy of the CPS-3 flash to the next. One copy reads
/// all 80 MiB, and an installation from disc writes in almost every frame. The
/// save thread writes a file that keeps changing every three seconds, so a
/// shorter time gives it nothing.
const SIMM_REST: u8 = 180;

/// When the CPS-3 flash goes to the save set. A host choice, in no state.
#[derive(Default)]
struct SimmCopy {
    /// Confirmed frames until the next copy can be made.
    rest: u8,
    /// A confirmed write is not in the set yet.
    waits: bool,
    /// The machine is ahead of its last confirmed cut.
    ahead: bool,
}

pub struct ArcadeSession {
    system: System<Arcade>,
    recovery: Box<Slot<ArcadeMachine>>,
    video: Output,
    view: View,
    info: CoreInfo,
    options: Vec<OptionDef>,
    ports: [PortDevice; 7],
    pause: PauseHandle,
    saves: SaveSet,
    flash_revision: u64,
    simms: SimmCopy,
    history: Option<state::Timeline>,
    debugger: debug::Debugger,
    dips: Vec<u8>,
    clock: NonZeroU64,
    fps: Ratio,
}
impl ArcadeSession {
    /// Start a cabinet with verified media and a bank byte per DIP declaration.
    ///
    /// # Errors
    /// The machine rejected a bank, save image or state layout.
    pub fn boot(
        game: &'static GameDef,
        regions: &LoadedRegions,
        dips: &[u8],
        kept: Option<&[u8]>,
        instance: NonZeroU64,
    ) -> Result<Self, top_state::StateError> {
        let system = Arcade::from_game(game, regions, dips, kept, instance)?;
        Ok(Self::started(system, dips))
    }

    /// Mount retained serial memory independently of the main battery.
    ///
    /// # Errors
    /// The board rejects an incompatible cabinet, region, DIP bank or image.
    pub fn boot_with_eeprom(
        game: &'static GameDef,
        regions: &LoadedRegions,
        dips: &[u8],
        kept: Option<&[u8]>,
        eeprom: Option<&[u8]>,
        instance: NonZeroU64,
    ) -> Result<Self, top_state::StateError> {
        let system = Arcade::from_game_with_eeprom(game, regions, dips, kept, eeprom, instance)?;
        Ok(Self::started(system, dips))
    }

    /// Mount a retained image for each durable memory of the board.
    ///
    /// # Errors
    /// The board rejects an incompatible cabinet, region, DIP bank or image.
    pub fn boot_with_saves(
        game: &'static GameDef,
        regions: &LoadedRegions,
        dips: &[u8],
        kept: KeptMemory<'_>,
        instance: NonZeroU64,
    ) -> Result<Self, top_state::StateError> {
        let system = Arcade::from_game_with_saves(game, regions, dips, kept, instance)?;
        Ok(Self::started(system, dips))
    }

    /// Mount independently owned cabinet settings, cartridge FRAM and SIMMs,
    /// with the disc of a set that installs from one.
    ///
    /// # Errors
    /// Rejects an unsupported cartridge, mismatched base, malformed save or a
    /// missing disc.
    pub fn boot_cps3(
        game: &'static GameDef,
        regions: &LoadedRegions,
        saves: cps3::Saves<'_>,
        disc: Option<CdMedia>,
        instance: NonZeroU64,
    ) -> Result<Self, top_state::StateError> {
        let system = Arcade::from_cps3(game, regions, saves, disc, instance)?;
        Ok(Self::started(system, &[]))
    }

    /// Mount the battery SRAM of an Atomiswave cabinet and the changes of its
    /// boot flash.
    ///
    /// # Errors
    /// The board rejects an incompatible cabinet, region, DIP bank or image.
    pub fn boot_atomiswave(
        game: &'static GameDef,
        regions: &LoadedRegions,
        dips: u8,
        saves: AtomiswaveSaves<'_>,
        instance: NonZeroU64,
    ) -> Result<Self, top_state::StateError> {
        let system = Arcade::from_atomiswave(game, regions, dips, saves, instance)?;
        Ok(Self::started(system, &[dips]))
    }

    fn started(system: System<Arcade>, dips: &[u8]) -> Self {
        let game = system.machine().game();
        let mut saves = SaveSet::new();
        if let Some(id) = cabinet_save(game) {
            saves.add(id, system.machine().nvram());
        }
        if let Some(bytes) = system.machine().eeprom() {
            saves.add(EEPROM, bytes);
        }
        if let Some(bytes) = system.machine().eeprom_mie() {
            saves.add(MIE_EEPROM, bytes);
        }
        if let Some(bytes) = system.machine().cart_serial() {
            saves.add(CART_SERIAL, bytes);
        }
        let mut flash_revision = 0;
        if let ArcadeMachine::Cps3(board) = system.machine() {
            if let Some(fram) = board.fram() {
                saves.add(CPS3_FRAM, fram);
            }
            saves.add(CPS3_SIMMS, &board.simms());
            flash_revision = board.flash_revision();
        }
        if let ArcadeMachine::Atomiswave(board) = system.machine() {
            saves.add(BOOT_FLASH, &board.boot_flash_changes());
            flash_revision = board.boot_flash_revision();
        }
        let screen = game.driver.screen;
        let visible = screen.visible;
        let (width, height) = match screen.orientation {
            ScreenOrientation::Rot0 | ScreenOrientation::Rot180 | ScreenOrientation::FlipY => {
                (visible.width, visible.height)
            }
            ScreenOrientation::Rot90
            | ScreenOrientation::Rot270
            | ScreenOrientation::Rot90FlipX => (visible.height, visible.width),
        };
        let refresh = screen.refresh;
        let aspect = cabinet_aspect(game, width, height);
        let debugger = debug::Debugger::new(system.machine());
        Self {
            recovery: Box::new(system.slot()),
            system,
            video: Output {
                width,
                height,
                aspect,
                orientation: screen.orientation,
                pixels: vec![0; usize::from(width) * usize::from(height) * 4].into(),
                samples: Vec::new(),
            },
            view: View::default(),
            info: CoreInfo {
                name: "TopEmu Arcade".into(),
                version: env!("CARGO_PKG_VERSION").into(),
                build_id: env!("CARGO_PKG_VERSION").into(),
                systems: vec!["Arcade".into()],
                content_types: vec!["arc".into(), "zip".into(), "7z".into()],
            },
            clock: game.driver.clock.numerator,
            fps: ratio(refresh.numerator.get(), refresh.denominator.get()),
            options: cabinet_options(game),
            ports: [
                PortDevice {
                    id: JOYSTICK,
                    label: "JAMMA".into(),
                },
                PortDevice {
                    id: FREE_WHEEL,
                    label: "Steering wheel".into(),
                },
                PortDevice {
                    id: WHEEL,
                    label: "Driving panel".into(),
                },
                PortDevice {
                    id: YOKE,
                    label: "Yoke".into(),
                },
                PortDevice {
                    id: STICK,
                    label: "720 stick".into(),
                },
                PortDevice {
                    id: POLICE_CAR,
                    label: "APB panel".into(),
                },
                PortDevice {
                    id: MAHJONG,
                    label: "Mahjong panel".into(),
                },
            ],
            pause: PauseHandle::default(),
            saves,
            flash_revision,
            simms: SimmCopy::default(),
            history: None,
            debugger,
            dips: dips.to_vec(),
        }
    }

    /// Large CPS-3, Atomiswave and NAOMI states await the ADR-0071 capture
    /// measurements.
    #[must_use]
    pub fn rewind_by_default(&self) -> bool {
        !matches!(
            self.system.machine(),
            ArcadeMachine::Cps3(_) | ArcadeMachine::Atomiswave(_) | ArcadeMachine::Naomi(_)
        )
    }

    #[must_use]
    pub const fn cut(&self) -> Time {
        self.system.cut()
    }

    fn frame_number(&self) -> u64 {
        self.system
            .machine()
            .game()
            .driver
            .frames_at(self.cut().edge.saturating_sub(1))
    }

    fn players(&self) -> usize {
        match self.system.machine() {
            ArcadeMachine::System32(c) => c.players(),
            ArcadeMachine::AtariSystem2(c) => c.wheels().max(1),
            ArcadeMachine::PsikyoSh2(c) => c.players(),
            _ => 2,
        }
    }

    /// What the cabinet has at a player's port.
    fn panel(&self, port: u32) -> u32 {
        match self.system.machine() {
            ArcadeMachine::System32(c) if port == 0 && c.driving() => WHEEL,
            ArcadeMachine::AtariSystem2(c) if c.has_police_car() => POLICE_CAR,
            ArcadeMachine::AtariSystem2(c) if c.has_stick() => STICK,
            ArcadeMachine::AtariSystem2(c) if c.wheels() > 0 => FREE_WHEEL,
            ArcadeMachine::AtariSystem2(_) => YOKE,
            ArcadeMachine::PsikyoSh2(c) if c.mahjong().is_some() => MAHJONG,
            _ => JOYSTICK,
        }
    }
    #[must_use]
    pub const fn ticks_per_second(&self) -> NonZeroU64 {
        self.clock
    }
    #[must_use]
    pub fn pause_handle(&self) -> PauseHandle {
        self.pause.clone()
    }
    #[must_use]
    pub fn retained_picture(&self) -> FrameRef<'_> {
        let mut frame = self.video.frame();
        if matches!(self.view, View::Both) {
            return frame;
        }
        frame.width /= 2;
        frame.aspect.numerator /= 2;
        if matches!(self.view, View::Right) {
            frame.pixels = &frame.pixels[frame.width as usize * 4..];
        }
        frame
    }
    #[must_use]
    pub const fn saves(&mut self) -> &mut SaveSet {
        &mut self.saves
    }
    #[must_use]
    pub const fn system(&self) -> &System<Arcade> {
        &self.system
    }

    /// The state hash of a movie anchor at the current cut (ADR-0003 §7).
    ///
    /// # Errors
    /// Refuses a provisional machine.
    pub fn state_hash(&mut self) -> Result<top_state::StateHash, StateError> {
        let (mut scratch, mut cache) = self.system.hash_tools();
        self.system
            .state_hash(&mut scratch, &mut cache)
            .map_err(crate::state::positional_error)
    }

    /// A raw wheel and pedal sample at the current cut. Only tests have it,
    /// because a movie holds what comes as a host event.
    #[cfg(test)]
    fn set_driving_inputs(
        &mut self,
        axes: top_core::arcade::drivers::model1::DrivingInputs,
    ) -> Result<(), top_state::StateError> {
        self.system.arcade_set_driving_inputs(axes)
    }

    fn restored(&mut self, picture: Option<&crate::HostedRewindPicture>, lineage: Lineage) {
        self.debugger.timeline_changed();
        self.video.samples.clear();
        match self.system.machine() {
            ArcadeMachine::System32(c) => self.video.width = c.visible_width(),
            ArcadeMachine::Cps3(c) => self.video.resize_cps3(c.width()),
            ArcadeMachine::Zn1Capcom(c) => self.video.width = c.width(),
            // Every other board has one width, which `boot` sets. With two
            // screens it is that of both, whatever the view shows.
            _ => {}
        }
        if let Some(rgb) = self.system.machine().frame_rgb() {
            self.video.restore_rgb(&rgb);
        } else {
            self.video.restore(picture);
        }
        self.save_media(Some(lineage));
    }

    /// Gives the save set the confirmed flash writes that still wait for
    /// their copy. Every load and rewind starts here, because the writes are in
    /// the machine that it replaces. Does nothing at a cut that is not
    /// confirmed, so the way back from run-ahead makes no copy.
    pub fn settle_saves(&mut self) {
        if self.simms.waits && !self.simms.ahead {
            self.simms.rest = 0;
            self.save_media(None);
        }
    }

    fn save_media(&mut self, restored: Option<Lineage>) {
        self.simms.ahead = false;
        if restored == Some(Lineage::Retained) {
            return;
        }
        let mut record = |id, bytes: &[u8]| match restored {
            Some(lineage) => self.saves.restored(id, bytes, lineage),
            None => self.saves.confirm(id, bytes),
        };
        let machine = self.system.machine();
        if let Some(id) = cabinet_save(machine.game()) {
            record(id, machine.nvram());
        }
        if let Some(bytes) = machine.eeprom() {
            record(EEPROM, bytes);
        }
        if let Some(bytes) = machine.eeprom_mie() {
            record(MIE_EEPROM, bytes);
        }
        if let Some(bytes) = machine.cart_serial() {
            record(CART_SERIAL, bytes);
        }
        if let ArcadeMachine::Cps3(board) = machine {
            if let Some(fram) = board.fram() {
                record(CPS3_FRAM, fram);
            }
            let changed = self.flash_revision != board.flash_revision();
            self.simms.rest = self.simms.rest.saturating_sub(1);
            self.simms.waits = restored.is_none() && changed && self.simms.rest != 0;
            if restored.is_some() || changed && !self.simms.waits {
                record(CPS3_SIMMS, &board.simms());
                self.flash_revision = board.flash_revision();
                self.simms.rest = SIMM_REST;
            }
        }
        if let ArcadeMachine::Atomiswave(board) = machine
            && (restored.is_some() || self.flash_revision != board.boot_flash_revision())
        {
            record(BOOT_FLASH, &board.boot_flash_changes());
            self.flash_revision = board.boot_flash_revision();
        }
    }

    /// The end of the frame that the cut is in.
    fn frame_end(&self) -> Option<Time> {
        let driver = self.system.machine().game().driver;
        driver.next_frame(self.cut().edge).map(Time::arcade)
    }

    fn advance(&mut self, end: Time) -> Result<(), StopReason> {
        self.video.samples.clear();
        debug::play(
            &mut self.system,
            &mut self.debugger,
            end,
            &mut self.recovery,
            &mut self.video,
        )
    }
}
impl CoreSession for ArcadeSession {
    fn execution(&self) -> Option<ExecutionReport> {
        Some(if self.system.machine().balanced() {
            BALANCED
        } else {
            ExecutionReport::EXACT
        })
    }

    fn lighter_execution(&self) -> Option<ExecutionAlternative> {
        let machine = self.system.machine();
        (machine.game().driver.board_id.offers_balanced() && !machine.balanced()).then_some(
            ExecutionAlternative {
                report: BALANCED,
                saving: "execution-play-saving",
                differences: &[],
            },
        )
    }

    fn switch_proved(&mut self, choice: ExecutionProfile) -> Result<(), EventError> {
        if !self
            .system
            .machine()
            .game()
            .driver
            .board_id
            .offers_balanced()
        {
            return Err(EventError::Unsupported);
        }
        let on = match choice {
            ExecutionProfile::Exact => false,
            ExecutionProfile::Play => true,
            ExecutionProfile::Fast => return Err(EventError::Unsupported),
        };
        self.system
            .arcade_set_balanced(on)
            .map_err(|_| EventError::Refused)
    }

    fn info(&self) -> &CoreInfo {
        &self.info
    }
    fn caps(&self) -> &SessionCaps {
        &CAPS
    }
    fn av_info(&self) -> AvInfo {
        let shown = self.retained_picture();
        AvInfo {
            width: shown.width,
            height: shown.height,
            max_width: if matches!(self.system.machine(), ArcadeMachine::Cps3(_)) {
                cps3::MAX_WIDTH.into()
            } else {
                self.video.pitch() / 4
            },
            max_height: self.video.height.into(),
            aspect: shown.aspect,
            fps: self.fps,
            sample_rate: PCM_RATE,
        }
    }
    fn options(&mut self) -> &mut dyn OptionSet {
        self
    }
    fn ports(&mut self) -> &mut dyn PortSet {
        self
    }
    fn media(&mut self) -> Option<&mut dyn MediaControl> {
        None
    }
    fn memory(&self) -> &dyn MemoryMap {
        &NoMemory
    }
    fn levels(&self) -> Option<&[Level]> {
        None
    }

    fn push_event(&mut self, event: HostEvent) -> Result<(), EventError> {
        let cut = self.cut();
        match event.at {
            Some(at) if at.domain != cut.domain || at.edge > cut.edge => {
                return Err(EventError::Unsupported);
            }
            Some(at) if at.edge < cut.edge => return Err(EventError::Past),
            _ => {}
        }
        let mut held = self.system.machine().inputs();
        match event.kind {
            HostEventKind::Pad { port, buttons } if (port as usize) < self.players() => {
                held.players[port as usize].bits = devices::pad(buttons);
            }
            HostEventKind::Device { path, input } => {
                admit_device(&*self, cut, event.at, path, &input)?;
                let actions = input.actions;
                if let ArcadeMachine::System32(c) = self.system.machine() {
                    let mut panel = c.panel();
                    if path == DevicePath::CONSOLE {
                        panel.board_test = actions & (1 << devices::BOARD_TEST) != 0;
                    } else if c.driving() {
                        let byte = |i: usize| input.axes[i].to_le_bytes()[0];
                        panel.steering = byte(0);
                        panel.accelerator = byte(1);
                        panel.brake = byte(2);
                    }
                    self.system
                        .arcade_set_system32_panel(panel)
                        .map_err(|_| EventError::Refused)?;
                }
                if path != DevicePath::CONSOLE
                    && let ArcadeMachine::AtariSystem2(c) = self.system.machine()
                {
                    let wheels = c.wheels() > 0;
                    let [x, y, ..] = input.axes.map(|axis| axis.to_le_bytes()[0]);
                    let set = if wheels {
                        self.system.arcade_set_wheel(path.port as usize, [x, y])
                    } else {
                        self.system.arcade_set_yoke([x, y])
                    };
                    set.map_err(|_| EventError::Refused)?;
                }
                if path == DevicePath::CONSOLE {
                    held.switches.bits = actions.to_le_bytes()[0];
                    for (i, p) in held.players[..self.players()].iter_mut().enumerate() {
                        p.bits &= !PlayerInput::START;
                        if actions & (1 << (8 + i)) != 0 {
                            p.bits |= PlayerInput::START;
                        }
                    }
                } else {
                    let p = &mut held.players[path.port as usize];
                    p.bits = (p.bits & PlayerInput::START)
                        | u16::try_from(actions).map_err(|_| EventError::Unsupported)?;
                }
            }
            HostEventKind::Keys { path, down } => {
                admit_keys(&*self, cut, event.at, path, &down)?;
                let keys = u32::try_from(down.0[0]).map_err(|_| EventError::Unsupported)?;
                return self
                    .system
                    .arcade_set_mahjong_keys(keys)
                    .map_err(|_| EventError::Refused);
            }
            HostEventKind::Option { key, value } if self.redraws_held_picture(&key) => {
                let mut views = View::ALL.into_iter();
                self.view = views
                    .find(|view| view.key() == value)
                    .ok_or(EventError::Unsupported)?;
                return Ok(());
            }
            HostEventKind::Reset(ResetKind::Soft) => {
                self.system
                    .arcade_reset()
                    .map_err(|_| EventError::Refused)?;
                self.debugger.timeline_changed();
                return Ok(());
            }
            _ => return Err(EventError::Unsupported),
        }
        self.system
            .arcade_set_inputs(held)
            .map_err(|_| EventError::Refused)
    }

    fn run_frame<'frame>(
        &'frame mut self,
        ctl: RunControl,
        out: &mut FrameOutputs<'_, 'frame>,
    ) -> RunOutcome {
        out.video = VideoOut::None;
        let cut = self.cut();
        let retained = ctl.phase == ExecutionPhase::Retained;
        if retained && self.pause.take_debug_pause() {
            return RunOutcome::Stopped(stopped(cut, cut));
        }
        let Some(end) = self.frame_end() else {
            return RunOutcome::Stopped(stopped(cut, cut));
        };
        let mut stop = self.advance(end).err();
        let pcm = &self.video.samples;
        if ctl.audio && !pcm.is_empty() {
            let scaled = u128::from(cut.edge) * u128::from(RATE);
            let clock = u128::from(self.clock.get());
            // CPS-2, ZN-1 and the Holly boards sample on edge zero. Count edges
            // strictly before this cut, including the first one of a partial
            // period.
            let first = match self.system.machine().game().driver.board_id {
                BoardId::Cps2 | BoardId::Atomiswave | BoardId::Naomi | BoardId::Zn1Capcom => {
                    scaled.div_ceil(clock)
                }
                // These emit after one full interval. An edge at the cut is pending.
                BoardId::Cps3
                | BoardId::PsikyoSh2
                | BoardId::MidwayYUnit
                | BoardId::MidwayTUnit
                | BoardId::MidwayWolfUnit
                | BoardId::AtariSystem2 => scaled.saturating_sub(1) / clock,
                // A sample waits for the end of a cycle of the sound CPU.
                BoardId::IremM52 => irem_m52::samples(cut.edge).into(),
                _ => scaled / clock,
            };
            out.audio.push(PcmBatch {
                first: u64::try_from(first).unwrap_or(u64::MAX),
                rate: PCM_RATE,
                frames: pcm,
            });
        }
        if ctl.phase == ExecutionPhase::Speculative {
            self.simms.ahead = true;
        } else {
            self.save_media(None);
        }
        let cut = self.cut();
        let done = cut == end;
        if done {
            self.debugger.expire_step(end, &mut stop);
            // The player's pause keeps the frame it finished.
            if retained && self.pause.take_field_pause() {
                stop.get_or_insert_with(|| stopped(cut, cut));
            }
        }
        if let Some(stop) = &mut stop {
            stop.field_finalized = done;
            self.locate(stop);
        }
        if done && ctl.video {
            out.video = VideoOut::Software(self.retained_picture());
        }
        stop.map_or(RunOutcome::FrameDone, RunOutcome::Stopped)
    }

    fn save_state(
        &mut self,
        ctx: StateContext,
        sink: &mut dyn StateSink,
    ) -> Result<StateToken, StateError> {
        sink.write(&self.save_bytes(ctx)?)?;
        Ok(StateToken::Unmanaged)
    }

    fn load_state(&mut self, ctx: StateContext, src: StateSource<'_>) -> Result<(), StateError> {
        let StateSource::Bytes(bytes) = src else {
            return Err(StateError::Unsupported);
        };
        self.load_bytes(ctx, bytes)
    }

    fn release_state(&mut self, _: StateToken) {}

    fn reset(&mut self, kind: ResetKind) -> Result<(), EventError> {
        self.push_event(HostEvent {
            at: None,
            kind: HostEventKind::Reset(kind),
        })
    }

    fn integrity(&self) -> IntegrityReport {
        let mut report = IntegrityReport {
            options: self
                .options
                .iter()
                .map(|o| o.key.as_str())
                .filter_map(|key| Some((key.into(), self.value(key)?.into())))
                .collect(),

            ..IntegrityReport::default()
        };
        if self.system.machine().starts_in_dimm_memory() {
            let (key, value) = DIMM_START;
            report.options.push((key.into(), value.into()));
            report.enhancements.push(EnhancementClass::MachineAltering);
        }
        report
    }

    fn probe(&mut self) -> Option<&mut dyn Probe> {
        Some(self)
    }
    fn layers(&mut self) -> Option<&mut dyn LayerTap> {
        None
    }
}

/// The switches presented by a session and by its per-game settings page.
/// Apply cabinet-specific switch defaults. Early and late T boards share
/// a board ID but expose different power-up settings.
#[must_use]
pub fn cabinet_options(game: &GameDef) -> Vec<OptionDef> {
    if game.driver.board_id == BoardId::IremM52 {
        return irem_options(game.driver.dips);
    }
    if game.driver.board_id == BoardId::AtariSystem2 {
        return atari_options(game.driver.dips);
    }
    if game.driver.board_id == BoardId::PsikyoSh2 {
        let mut rows = psikyo_options(game.driver.dips);
        if psikyo_sh2::monitors(game) == 2 {
            rows.push(view_option());
        }
        return rows;
    }
    let mut options = board_options(game.driver.board_id);
    if matches!(
        game.driver.board_id,
        BoardId::MidwayYUnit | BoardId::MidwayTUnit | BoardId::MidwayWolfUnit
    ) {
        for (row, switch) in options
            .iter_mut()
            .zip(game.driver.dips.iter().flat_map(|b| b.switches))
        {
            if switch.default == 0 {
                row.default = "on".into();
            }
        }
    }
    options
}

#[must_use]
pub fn board_options(board: BoardId) -> Vec<OptionDef> {
    match board {
        BoardId::TestBoard => option_schema(),
        BoardId::Cps1 | BoardId::Model1 => dip_options(),
        BoardId::Cps2 | BoardId::Cps3 => Vec::new(),
        BoardId::Atomiswave => switch_options(&atomiswave::DIPS, |bit| {
            ["Atomiswave monitor", "Atomiswave test menu"][bit].into()
        }),
        BoardId::Naomi => {
            // No source gives a function for SW1:2 to SW1:4 (U-5865).
            let mut rows = switch_options(&naomi::DIPS, |_| "NAOMI monitor".into());
            rows.truncate(1);
            rows
        }
        BoardId::Frogger => switch_options(&frogger::DIPS, |bit| format!("Frogger DIP {bit}")),
        BoardId::MidwayYUnit | BoardId::MidwayTUnit | BoardId::MidwayWolfUnit => {
            dip_options().into_iter().take(16).collect()
        }
        BoardId::System32 => dip_options().into_iter().take(4).collect(),
        BoardId::IremM52 => {
            // The switches of every cabinet, each once.
            let mut rows = irem_options(irem_m52::DIPS);
            for banks in [
                irem_m52::DIPS_WILLIAMS,
                irem_m52::DIPS_YARD,
                irem_m52::DIPS_YARD_VS,
                irem_m52::DIPS_TRAVERSE,
                irem_m52::DIPS_SHOT,
                irem_m52::DIPS_ANGEL,
                irem_m52::DIPS_ALPHA,
            ] {
                for row in irem_options(banks) {
                    if rows.iter().all(|other| other.key != row.key) {
                        rows.push(row);
                    }
                }
            }
            rows
        }
        BoardId::AtariSystem2 => {
            let cabinets = [
                atarisy2::PAPERBOY_DIPS,
                atarisy2::SUPER_SPRINT_DIPS,
                atarisy2::CHAMPIONSHIP_DIPS,
                atarisy2::SKATE_DIPS,
                atarisy2::APB_DIPS,
            ];
            let mut rows: Vec<OptionDef> = Vec::new();
            for row in cabinets.into_iter().flat_map(atari_options) {
                if rows.iter().all(|known| known.key != row.key) {
                    rows.push(row);
                }
            }
            rows
        }
        BoardId::PsikyoSh2 => {
            // Every game with two international versions offers the same values.
            let mut rows = psikyo_options(&[
                psikyo_sh2::DIPS,
                psikyo_sh2::GUNBIRD2_DIPS,
                psikyo_sh2::MJGTASTE_DIPS,
            ]);
            rows.push(view_option());
            rows
        }
        BoardId::Zn1Capcom => {
            // No source gives a function for the other three.
            let mut rows = switch_options(&zn1_capcom::DIPS, |_| "ZN-1 test mode".into());
            rows.retain(|row| row.key == "arcade_zn1_sw2");
            rows
        }
    }
}

/// The switches of an Irem cabinet, with labels in English.
fn irem_options(banks: &[DipBank]) -> Vec<OptionDef> {
    let label = |key: &str| match key {
        "mpatrol_lives" | "mpatrol_lives_w" | "alpha_lives" => "Lives",
        "mpatrol_bonus" => "Bonus life",
        "irem_coinage" | "zippy_coinage" | "angel_coinage" => "Coinage",
        "irem_flip" => "Flip screen",
        "irem_cabinet" | "shot_cabinet" | "alpha_cabinet" => "Cabinet",
        "irem_coin_mode" => "Coin mode",
        "irem_stop" => "Stop mode",
        "mpatrol_sector" => "Sector selection",
        "irem_invulnerable" => "Invulnerability",
        "irem_service" => "Service mode",
        "irem_slow" => "Slow motion",
        "yard_time" => "Time cost of a dead ball",
        "yard_level" => "Level selection",
        "yard_continue" => "Continue in Vs. mode",
        "yard_pause" => "Pause of the defence",
        "zippy_collision" | "shot_collision" => "Fuel lost in a collision",
        "zippy_fuel" => "Fuel consumption",
        "zippy_continue" | "alpha_continue" => "Continue",
        "zippy_speed" | "shot_speed" => "Speed unit",
        "zippy_title" => "Title",
        "angel_time" => "Time for each course",
        "angel_crash" => "Seconds lost in a crash",
        "angel_sound" => "Background sound",
        "shot_coin_a" | "alpha_coin_a" => "Coin A",
        "shot_coin_b" | "alpha_coin_b" => "Coin B",
        _ => "Switch 2:4",
    };
    banks
        .iter()
        .flat_map(|bank| switch_options(bank, |index| label(bank.switches[index].key).into()))
        .collect()
}

/// The switches of an Atari System 2 cabinet, with labels in English.
fn atari_options(banks: &[DipBank]) -> Vec<OptionDef> {
    let label = |key: &str| match key {
        "atarisy2_coinage" => "Coinage",
        "atarisy2_right_coin" => "Right coin value",
        "atarisy2_left_coin" => "Left coin value",
        "atarisy2_coin_multiplier" => "Coin value",
        "atarisy2_bonus_coins" | "apb_bonus_coins" => "Bonus coins",
        "paperboy_difficulty" | "sprint_difficulty" | "720_difficulty" | "apb_difficulty" => {
            "Difficulty"
        }
        "sprint_obstacles" => "Obstacles",
        "sprint_wrenches" => "Wrenches for an upgrade",
        "csprint_score_reset" => "High score reset",
        "paperboy_bonus_life" | "720_bonus_life" => "Bonus life",
        "720_added_coins" => "Most coins to add",
        "720_start_coins" | "apb_start_coins" => "Coins to play",
        "apb_attract_lights" => "Lights in the demo",
        "apb_continues" => "Most continues",
        "paperboy_lives" => "Lives",
        "paperboy_sw2" => "Switch 5/6A:2",
        _ => "Switch 5/6A:1",
    };
    banks
        .iter()
        .flat_map(|bank| switch_options(bank, |index| label(bank.switches[index].key).into()))
        .collect()
}

/// The region pads and harnesses of Psikyo SH-2 boards, with labels in English.
fn psikyo_options(banks: &[DipBank]) -> Vec<OptionDef> {
    let label = |key: &str| match key {
        "psikyo_region" => "Psikyo PS5 region",
        "mjgtaste_controls" => "G-Taste controls",
        _ => "Psikyo region",
    };
    banks
        .iter()
        .flat_map(|bank| switch_options(bank, |index| label(bank.switches[index].key).into()))
        .collect()
}

/// The screens to show, with labels in English.
fn view_option() -> OptionDef {
    OptionDef {
        key: SCREENS_VIEW.into(),
        label: "Two-screen arcade view".into(),
        description: String::new(),
        category: None,
        values: View::ALL
            .map(|view| OptionValue {
                key: view.key().into(),
                label: view.key().into(),
            })
            .into(),
        default: View::default().key().into(),
        takes_effect_on_load: false,
        enhancement: Some(EnhancementClass::FinalPresentation),
    }
}

/// One row for each switch of a bank, with the values that the board declares.
fn switch_options(bank: &DipBank, label: impl Fn(usize) -> String) -> Vec<OptionDef> {
    let value = |key: &str| OptionValue {
        key: key.into(),
        label: key.into(),
    };
    bank.switches
        .iter()
        .enumerate()
        .map(|(index, switch)| OptionDef {
            key: format!("arcade_{}", switch.key),
            label: label(index),
            description: String::new(),
            category: None,
            values: switch.settings.iter().map(|s| value(s.key)).collect(),
            default: switch
                .settings
                .iter()
                .find(|s| s.bits == switch.default)
                .map_or_else(String::new, |s| s.key.into()),
            takes_effect_on_load: true,
            enhancement: Some(EnhancementClass::Configuration),
        })
        .collect()
}

/// The options of the test board, with labels in English.
#[must_use]
pub fn option_schema() -> Vec<OptionDef> {
    let option = |key: &str, label: &str, values: &[(&str, &str)], on_load, class| OptionDef {
        key: key.into(),
        label: label.into(),
        description: String::new(),
        category: None,
        values: values
            .iter()
            .map(|&(key, label)| OptionValue {
                key: key.into(),
                label: label.into(),
            })
            .collect(),
        default: values[0].0.into(),
        takes_effect_on_load: on_load,
        enhancement: Some(class),
    };
    vec![
        option(
            TEST_MODE,
            "Test mode",
            &[("off", "Off"), ("on", "On")],
            true,
            EnhancementClass::Configuration,
        ),
        option(
            COINAGE,
            "Coinage",
            &[("one", "1 credit per coin"), ("two", "2 credits per coin")],
            true,
            EnhancementClass::Configuration,
        ),
    ]
}

pub const BANK_KEYS: [&str; 3] = ["dip_a", "dip_b", "dip_c"];

#[must_use]
pub fn dip_options() -> Vec<OptionDef> {
    let mut rows = Vec::new();
    for (bank, label) in BANK_KEYS.into_iter().zip(["A", "B", "C"]) {
        for n in 1..=8 {
            rows.push(OptionDef {
                key: format!("arcade_{bank}_sw{n}"),
                label: format!("DIP {label}{n}"),
                description: String::new(),
                category: None,
                values: [("off", "Off"), ("on", "On")]
                    .map(|(key, label)| OptionValue {
                        key: key.into(),
                        label: label.into(),
                    })
                    .into(),
                default: "off".into(),
                takes_effect_on_load: true,
                enhancement: Some(EnhancementClass::Configuration),
            });
        }
    }
    rows
}

impl OptionSet for ArcadeSession {
    fn categories(&self) -> &[OptionCategory] {
        &[]
    }
    fn schema(&self) -> &[OptionDef] {
        &self.options
    }
    fn value(&self, key: &str) -> Option<&str> {
        if matches!(
            self.system.machine().game().driver.board_id,
            BoardId::Cps1
                | BoardId::System32
                | BoardId::Model1
                | BoardId::MidwayYUnit
                | BoardId::MidwayTUnit
                | BoardId::MidwayWolfUnit
        ) {
            let index = self.options.iter().position(|row| row.key == key)?;
            return Some(if self.dips[index / 8] & (1 << (index % 8)) == 0 {
                "on"
            } else {
                "off"
            });
        }
        if self.redraws_held_picture(key) {
            return Some(self.view.key());
        }
        let switch_key = key.strip_prefix("arcade_")?;
        self.system
            .machine()
            .game()
            .driver
            .dips
            .iter()
            .zip(&self.dips)
            .find_map(|(bank, bits)| {
                let switch = bank.switches.iter().find(|s| s.key == switch_key)?;
                Some(
                    switch
                        .settings
                        .iter()
                        .find(|v| v.bits == bits & switch.mask)?
                        .key,
                )
            })
    }
    fn redraws_held_picture(&self, key: &str) -> bool {
        key == SCREENS_VIEW && self.options.iter().any(|row| row.key == key)
    }
}

impl PortSet for ArcadeSession {
    fn devices(&self, port: u32) -> &[PortDevice] {
        // Match the static family declaration. Only device() and controls()
        // describe the harness fitted to this particular cabinet.
        match port {
            0 => &self.ports,
            1 | 2 => &self.ports[..2],
            3 => &self.ports[..1],
            _ => &[],
        }
    }
    fn device(&self, port: u32) -> Option<u32> {
        ((port as usize) < self.players()).then(|| self.panel(port))
    }
    fn set_device(&mut self, port: u32, device: u32) -> Result<(), ControlError> {
        if self.device(port) == Some(device) {
            Ok(())
        } else {
            Err(ControlError::Unsupported)
        }
    }

    fn controls(&self, path: DevicePath) -> Option<&'static DeviceControls> {
        if path == DevicePath::CONSOLE {
            return Some(&devices::ARCADE_CABINET);
        }
        if path.sockets != [0; 3] || path.port as usize >= self.players() {
            return None;
        }
        match (path.port, self.panel(path.port)) {
            (port, FREE_WHEEL) => devices::WHEELS.get(port as usize),
            (_, WHEEL) => Some(&devices::DRIVING),
            (_, YOKE) => Some(&devices::YOKE),
            (_, STICK) => Some(&devices::STICK),
            (_, POLICE_CAR) => Some(&devices::POLICE_CAR),
            (_, MAHJONG) => None,
            (2, _) => Some(&devices::ARCADE_P3),
            (3, _) => Some(&devices::ARCADE_P4),
            _ => devices::controls(path),
        }
    }
    fn device_state(&self, path: DevicePath) -> Option<DeviceInput> {
        self.controls(path)?;
        let held = self.system.machine().inputs();
        let actions = if path == DevicePath::CONSOLE {
            let mut actions = u32::from(held.switches.bits);
            for (i, p) in held.players[..self.players()].iter().enumerate() {
                if p.bits & PlayerInput::START != 0 {
                    actions |= 1 << (8 + i);
                }
            }
            actions
        } else {
            u32::from(held.players[path.port as usize].bits & !PlayerInput::START)
        };
        let mut sample = DeviceInput {
            actions,
            ..DeviceInput::default()
        };
        if let ArcadeMachine::System32(c) = self.system.machine() {
            let panel = c.panel();
            if path == DevicePath::CONSOLE {
                sample.actions |= u32::from(panel.board_test) << devices::BOARD_TEST;
            } else if c.driving() {
                sample.axes[..3].copy_from_slice(
                    &[panel.steering, panel.accelerator, panel.brake].map(i32::from),
                );
            }
        }
        if let ArcadeMachine::AtariSystem2(c) = self.system.machine()
            && path != DevicePath::CONSOLE
        {
            let axes = if c.wheels() > 0 {
                c.wheel(path.port as usize)
            } else {
                c.yoke()
            };
            sample.axes[..2].copy_from_slice(&axes.map(i32::from));
        }
        Some(sample)
    }

    fn keys(&self, path: DevicePath) -> Option<&'static DeviceKeys> {
        (path == DevicePath::port(0) && self.panel(0) == MAHJONG).then_some(&devices::MAHJONG_PANEL)
    }

    fn key_state(&self, path: DevicePath) -> Option<KeySet> {
        self.keys(path)?;
        let ArcadeMachine::PsikyoSh2(c) = self.system.machine() else {
            return None;
        };
        Some(KeySet([c.mahjong()?.into(), 0, 0, 0]))
    }
}
