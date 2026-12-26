// SPDX-License-Identifier: MPL-2.0
//! The native Neo Geo Pocket and Pocket Color session (ADR-0019).
//!
//! The session turns a store load into a boot, runs the machine one field at
//! a time, and owns everything the machine must never see: the host clock
//! anchor, the durable writer, rewind, run-ahead, recordings and the
//! integrity gate. The machine is [`System<Ngp>`]; the session is the only
//! layer that knows about files, time of day and the frontend.
//!
//! # Behaviour
//!
//! 1. **Field cut.** [`CoreSession::run_frame`] runs to the next entry of the
//!    raster into line 152 ([`System::ngp_field_end`]), predicted from the
//!    raster at the start of the run. A field that starts or ends off that
//!    grid (after a restore mid-field, or a mid-field `REF` write) is
//!    reported as incomplete or unaligned and has no digests.
//! 2. **States.** A Positional image is valid at any cut. A File and a named
//!    slot are taken at field cuts only. Every load stages the whole image
//!    first: a refusal changes neither the machine, the output nor either
//!    durable image. A load or a rewind ends any recording in progress. A state
//!    of an earlier launch loads: the clock, console settings and cartridge
//!    save it holds replace this launch's, and the session is detached.
//! 3. **Confirmed saves.** Only a completed, retained, non-speculative field
//!    feeds the durable writer. Run-ahead and rewind never do. An external
//!    restore (File or Positional bytes) detaches both images for the rest of
//!    the session and notifies once. A private slot rollback or a rewind inside
//!    one launch keeps ordinary confirmation (ADR-0019 "One host writer",
//!    item 4, amended 2026-12-25).
//!    A field run in the speculative phase leaves the timeline speculative until
//!    the host restores a state: nothing after it is a save source, as for the
//!    Neo Geo CD card.
//! 4. **Host clock.** The session never reads a clock. The host supplies its
//!    time for each confirmed image ([`NgpSession::set_anchor`]), and where the
//!    console's clock starts arrives in [`NgpBoot::clock`] (ADR-0069).
//! 5. **Integrity.** A claim is entered at the cold-boot cut with stock
//!    firmware, a qualified geometry, no cheats and (except for Verify) a
//!    prescribed clock. It then refuses rewind, run-ahead, state loads and
//!    cheats. Verify takes no live input and publishes nothing, and an
//!    out-of-band close cannot end it (ADR-0019 "Options and integrity").
//! 6. **Cheats.** RAM codes write work or shared RAM at the start of each
//!    field through the admitted debugger write path, a word in little-endian
//!    order, whole or not at all. ROM codes are refused: the cartridge is flash
//!    and `top_cheats::System::NeoGeoPocket` has no ROM form. A games-index
//!    entry reaches this hook through `top_cheats::admit_index_entry`, which
//!    refuses an entry written for a different ROM hash.
//! 7. **Achievements.** The 16 KiB map of the `RetroAchievements` console table
//!    (offsets `$0000..=$3FFF` = guest `$4000..=$7FFF`, work then shared RAM)
//!    reads through [`NgpSession::read_achievement_memory`]; see the
//!    `achievements` module header. It was the last prerequisite of the
//!    Hardcore claim (#342).
//! 8. **LCD presentation.** Ghosting (`ngp.lcd.ghosting`) and the pixel grid
//!    (`ngp.lcd.grid`) are final-presentation enhancements. They paint the
//!    resolved XRGB surface after VID2, in [`present`], and never touch the
//!    machine. History is dropped on an unaligned field, a restore, or when
//!    ghosting turns off. A claim shows the raw 160×152 picture. The blend
//!    and the seam are a product choice, not a panel measurement. Integer
//!    scaling uses the square-pixel aspect [`ASPECT`], the same way the Game
//!    Gear's 160×144 window uses 10:9, so a whole number of lines is a whole
//!    number of panel pixels.
//! 9. **HLE BIOS.** The optional HLE BIOS (`ngp.hle_bios`) is a boot-time
//!    `MachineAltering` enhancement, off by default. It boots cartridges
//!    without an SNK BIOS dump by handling the S-NGP-SYS system-call table in
//!    `TopEmu`, reports `ngp.hle_bios = on` and `MachineAltering` in the run
//!    report, and is refused under `Hardcore`, `Ranked` and `Verify`.
//!
//! 10. **Power.** A stock BIOS initializes the board after a cold boot and
//!     halts until the player presses Power. Launching a game means switching
//!     the console on, so [`NgpSession::boot`] queues that press as guest
//!     input: down 90 default fields after tick zero, up 30 fields later. The
//!     BIOS ignores a short press. With virgin RAM, the Color image (SHA-1
//!     `edc13192054a59be49c6d55f83b70e2510968e86`) and the monochrome World
//!     image (`470781ddb614d4eca11e5a3d8a97be0e04314af6`) both return to the
//!     wait after 25 fields and switch on after 26 (our own runs, U-1329).
//!     The two events are at fixed ticks and sit in the machine's own queue.
//!     Savestates, rewind and movies therefore hold them while they are due
//!     and never replay them afterwards. A soft reset returns the BIOS to the
//!     same wait and queues the same press. The HLE BIOS starts the cartridge
//!     by itself and treats Power as "off", so it gets neither press. The
//!     player still answers the first-boot setup screens.
//!     [`NGP_POWER_KEY`] switches on a console that waits, without a fence,
//!     and closes one that is on. A close holds Power for 40 fields, because a
//!     running BIOS shuts down only at the 31st VBlank with the button down.
//!
//! # Known unknowns
//!
//! None of its own. The field cut follows ADR-0019; the raster, power and
//! flash behaviour it relies on are U-1329, U-1332, U-1336 and U-1352.
//!
//! # References
//!
//! ADR-0019 "One clock grid", "Power and confirmed persistence", "Options and
//! integrity"; ADR-0016 for the shared-card precedent; the A2600 and NGCD
//! sessions for the shape of the host contract.

use alloc::{boxed::Box, vec, vec::Vec};
use core::num::{NonZeroU8, NonZeroU64};
use top_core::{
    Play, ProfiledPlay, Slot, SubmitError, System, av,
    ngp::{
        BootError, Cartridge, Input, Inputs, Machine, Model, Ngp, NgpEditExt, NgpExt, NgpMemory,
        NgpMemoryWrite, NgpStateExt, NgpViewExt, Policy, Start, VIDEO_HEIGHT, VIDEO_WIDTH,
        persist::{self, Lineage, Loaded, Notice, Warning},
    },
    profile::{Callbacks, Hooks, SampleState, Stage},
};
use top_host_api::{
    AddressSpace, Aperture, AudioSink, AvInfo, ControlError, CoreInfo, CoreSession, DebugError,
    DeviceFault, DevicePath, Diagnostic, Effect, EffectKind, EnhancementClass, EventError,
    ExecutionPhase, FieldInfo, FrameOutputs, FrameRef, HostEvent, HostEventKind, IntegrityReport,
    LayerTap, Level, MediaControl, MemoryDescriptor, MemoryMap, Message, MessageLevel,
    MessageTarget, MessageType, OptionCategory, OptionDef, OptionSet, OptionValue, Parity,
    PcmBatch, PixelFormat, PortDevice, PortSet, Probe, Ratio, ResetKind, RunControl, RunOutcome,
    SessionCaps, SourceId, StateContext, StateError, StateSink, StateSource, StateToken,
    StopReason, Time, VideoOut, VideoStandard,
    clock::{ClockAct, ClockChoice, ClockOrigin, ClockReading, ClockValue},
    controls::admit_path,
};

use crate::{
    FrameDigests, IntegrityClaim, Pcm, PortChange, PortMovie,
    ngp_saves::{Confirmed, NgpSaves, NgpStart, OpenError, boot_clock, open, open_factory},
    state::Buffer,
    system::stopped,
};

mod achievements;
mod pair;
pub use pair::{NGP_AUDIO_FOCUS_KEY, NgpPairSession, NgpSeat};
mod present;
pub use achievements::{
    NGP_ACHIEVEMENT_GUEST_BASE, NGP_ACHIEVEMENT_LEN, ngp_achievement_guest, ngp_achievement_offset,
};
#[cfg(test)]
mod achievements_tests;
mod state;
#[cfg(test)]
mod tests;

/// The board model: Auto, the Pocket or the Pocket Color. Read at boot.
pub const NGP_MODEL_KEY: &str = "ngp.model";
/// The RTC policy: host time or a fixed calendar. Read at boot.
pub const NGP_RTC_KEY: &str = "ngp.rtc";
/// Run-ahead depth in fields. Live.
pub const NGP_RUN_AHEAD_KEY: &str = "ngp.run_ahead";
/// LCD pixel grid. Live final presentation, off while a claim is held.
pub const NGP_LCD_GRID_KEY: &str = "ngp.lcd.grid";
/// LCD ghosting. Live final presentation, off while a claim is held.
pub const NGP_LCD_GHOSTING_KEY: &str = "ngp.lcd.ghosting";
/// Optional HLE BIOS for users without a stock SNK dump. Machine-altering
/// enhancement, off by default, read at boot, refused under Hardcore, Ranked
/// and Verify.
pub const NGP_HLE_BIOS_KEY: &str = "ngp.hle_bios";
/// An event, not a setting: the frontend presses Power. It switches a waiting
/// console on ([`NgpSession::press_power`]) and closes a running one.
pub const NGP_POWER_KEY: &str = "ngp.power";

// The panel is 160 × 152.
#[allow(clippy::cast_possible_truncation)]
const WIDTH: u32 = VIDEO_WIDTH as u32;
#[allow(clippy::cast_possible_truncation)]
const HEIGHT: u32 = VIDEO_HEIGHT as u32;
const TICKS_PER_SECOND: NonZeroU64 = NonZeroU64::new(12_288_000).unwrap();
const PIXELS: usize = VIDEO_WIDTH * VIDEO_HEIGHT;
const JOYPAD: u32 = 1;
/// The default field is 199 lines of 1,030 ticks (ADR-0019 "One clock grid").
const NOMINAL_FIELD: u64 = 199 * 1_030;
/// Pairs in the longest field: 256 lines is 263,680 ticks, 1,030 pairs.
const PAIRS: usize = 1_040;
/// `12,288,000 / 204,970` fields a second.
const FPS: Ratio = ratio(1_228_800, 20_497);
/// Square pixels of a 160 × 152 panel.
const ASPECT: Ratio = ratio(20, 19);
const PCM_RATE: Ratio = ratio(48_000, 1);
const VID2_SEED: u64 = u64::from_be_bytes(*b"NGPVID2\0");

const fn ratio(numerator: u64, denominator: u64) -> Ratio {
    Ratio {
        numerator,
        denominator: NonZeroU64::new(denominator).unwrap(),
    }
}

const CLAIM_SYNTHETIC: &str =
    "A synthetic test boot is refused under Hardcore, Ranked, and Verify.";
const CLAIM_HLE: &str = "The HLE BIOS enhancement is refused under Hardcore, Ranked, and Verify. Supply a stock SNK BIOS dump to enter an integrity claim.";
const CLAIM_FIRMWARE: &str = "Only the stock production firmware is admitted under Hardcore, Ranked, and Verify. Diagnostic and unrecognized firmware are refused.";
const CLAIM_GEOMETRY: &str =
    "A cartridge with unqualified flash geometry is refused under Hardcore, Ranked, and Verify.";
const CLAIM_CHEATS: &str = "Cheats are refused under Hardcore, Ranked, and Verify.";
const CLAIM_SEED: &str = "A user-entered clock seed is refused under Hardcore and Ranked. Use host time or the prescribed fixed calendar.";

/// The firmware the machine runs, as an integrity claim sees it.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NgpFirmwareClass {
    /// One of the three production images of ADR-0019 "Content, model and
    /// firmware resolution".
    Stock,
    /// The Japanese English beta, admitted by explicit choice for diagnosis.
    Diagnostic,
    /// The paired synthetic fixture. Never a production path.
    Synthetic,
    /// `TopEmu`'s optional HLE BIOS enhancement (no stock SNK dump).
    Hle,
    /// Any other image.
    Unrecognized,
}

impl NgpFirmwareClass {
    fn of(system: &System<Ngp>) -> Self {
        if system.ngp_hle() {
            return Self::Hle;
        }
        if system.ngp_synthetic() {
            return Self::Synthetic;
        }
        let sha1 = system.ngp_bios_sha1();
        let is = |hex: &str| sha1 == hex20(hex);
        if is("470781ddb614d4eca11e5a3d8a97be0e04314af6")
            || is("2f6429b68446536d8b03f35d02f1e98beb6460a0")
            || is("edc13192054a59be49c6d55f83b70e2510968e86")
        {
            Self::Stock
        } else if is("50db9b1c267baf88a0d969dea4f72d92e46cdfaf") {
            Self::Diagnostic
        } else {
            Self::Unrecognized
        }
    }

    /// A stable name for the integrity report.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Stock => "stock",
            Self::Diagnostic => "diagnostic",
            Self::Synthetic => "synthetic",
            Self::Hle => "hle",
            Self::Unrecognized => "unrecognized",
        }
    }
}

fn hex20(hex: &str) -> [u8; 20] {
    let mut out = [0; 20];
    for (byte, pair) in out.iter_mut().zip(hex.as_bytes().chunks_exact(2)) {
        let digit = |c: u8| char::from(c).to_digit(16).unwrap_or(0);
        *byte = u8::try_from(digit(pair[0]) * 16 + digit(pair[1])).unwrap_or(0);
    }
    out
}

/// What a recording and a peer must agree on to replay it (ADR-0019 IDEN).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct NgpReplayIdentity {
    pub machine: [u8; 16],
    pub behaviour_epoch: u32,
    pub schema: u64,
    pub model: Model,
    /// RTC policy, seed, applied off seconds, start phase, start calendar and
    /// the initial profile hash.
    pub boot: [u8; 59],
    /// SHA-256 of the durable flash save the cartridge started from, zero for
    /// the pristine base.
    pub flash: [u8; 32],
    pub bios_sha1: [u8; 20],
    pub firmware: NgpFirmwareClass,
}

/// How a session ended on its own.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NgpEnd {
    /// The BIOS shut the console down and its terminal cut was confirmed.
    Shutdown,
    /// A frontend close passed its deadline with no confirmed shutdown.
    Abrupt,
}

/// Why a boot did not happen.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NgpBootError {
    /// The store load did not fit this model or cartridge.
    Open(OpenError),
    /// The machine refused its inputs.
    Boot(BootError),
}

/// The inputs of a boot.
pub struct NgpBoot<'a> {
    pub model: Model,
    /// The validated 64 KiB firmware image, or `None` to boot with the
    /// optional HLE BIOS enhancement (requires a cartridge).
    pub bios: Option<Box<[u8]>>,
    pub cartridge: Option<Cartridge>,
    /// Where the console's clock starts.
    pub clock: ClockChoice,
    /// What the store holds, or `None` for a session with no durable saves.
    pub loaded: Option<&'a Loaded>,
    /// Boot a virgin console profile and keep the cartridge's save.
    pub factory: bool,
    /// The caller assigns a distinct instance to each live machine lineage.
    pub instance: NonZeroU64,
}

/// What a recording holds at one cut.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MovieInput<I> {
    /// An input for the queue of the board.
    Board(I),
    /// The player changed the clock (ADR-0069 A5).
    Clock(ClockAct),
}

/// One accepted input of a recording.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct NgpMovieEntry {
    /// The cut the session stood at when it accepted the input.
    pub cut: Time,
    /// The tick the input takes effect at.
    pub at: Time,
    pub input: MovieInput<Input>,
}

/// An input recording: the File checkpoint of the start, the boot and flash
/// records only a verified replay must agree on, and the accepted inputs in
/// order.
pub struct NgpMovie {
    checkpoint: Vec<u8>,
    /// The boot record of the machine the recording started on.
    pub boot: [u8; 59],
    /// The flash record of the machine the recording started on.
    pub flash: [u8; 32],
    pub entries: Vec<NgpMovieEntry>,
}

impl NgpMovie {
    /// Restore the starting cut. The checkpoint holds the clock, console
    /// profile and flash, so the launch that replays it may have other inputs.
    ///
    /// # Errors
    /// Refuses a checkpoint of another board, BIOS or cartridge.
    pub fn restore_start(&self, session: &mut NgpSession) -> Result<(), StateError> {
        session.load_state(StateContext::File, StateSource::Bytes(&self.checkpoint))
    }

    /// Feed the inputs accepted at the session's current cut, advancing
    /// `cursor`. Call once before each field.
    ///
    /// # Errors
    /// Reports an input the session refuses, or one recorded for a cut the
    /// session has already passed.
    pub fn replay_due(
        &self,
        session: &mut NgpSession,
        cursor: &mut usize,
    ) -> Result<(), EventError> {
        if session.claim == Some(IntegrityClaim::Verify)
            && (self.boot != session.system.ngp_boot_record()
                || self.flash != session.system.ngp_flash_record())
        {
            return Err(EventError::Refused);
        }
        let cut = session.cut();
        while let Some(entry) = self.entries.get(*cursor) {
            match entry.cut.edge.cmp(&cut.edge) {
                core::cmp::Ordering::Less => return Err(EventError::Past),
                core::cmp::Ordering::Greater => break,
                core::cmp::Ordering::Equal => {
                    match entry.input {
                        MovieInput::Board(input) => session.accept_input(entry.at, input)?,
                        MovieInput::Clock(act) => session.change_clock(act)?,
                    }
                    *cursor += 1;
                }
            }
        }
        Ok(())
    }
}

struct Prediction {
    slot: Slot<Machine>,
    picture: Picture,
}

struct Picture {
    words: Vec<u32>,
    pixels: Vec<[u8; 4]>,
    info: Option<FieldInfo>,
}

impl Picture {
    fn new() -> Self {
        Self {
            words: vec![0; PIXELS],
            pixels: vec![[0; 4]; PIXELS],
            info: None,
        }
    }

    fn render(&mut self, system: &System<Ngp>, info: FieldInfo) {
        system.ngp_xrgb8888(&mut self.words);
        for (dst, word) in self.pixels.iter_mut().zip(&self.words) {
            *dst = word.to_ne_bytes();
        }
        self.info = Some(info);
    }

    fn frame(&self) -> Option<FrameRef<'_>> {
        Some(FrameRef {
            pixels: self.pixels.as_flattened(),
            width: WIDTH,
            height: HEIGHT,
            pitch: WIDTH * 4,
            format: PixelFormat::Xrgb8888,
            aspect: ASPECT,
            field: Some(self.info.as_ref()?),
        })
    }
}

/// The header of one field. The panel is progressive and never interlaced.
const fn field_info(
    index: u64,
    start: Time,
    end: Time,
    aligned: bool,
    complete: bool,
) -> FieldInfo {
    FieldInfo {
        index,
        start,
        end,
        parity: Parity::Progressive,
        aligned,
        start_cut: None,
        complete,
        standard: VideoStandard::Ntsc,
        aperture: Aperture::FullRaster,
    }
}

/// VID2 of the last finished image: the board's pixel codes in little-endian
/// order, seeded by the model.
fn vid2(system: &System<Ngp>, scratch: &mut Vec<u8>) -> u64 {
    scratch.clear();
    for pixel in system.ngp_frame().pixels() {
        scratch.extend_from_slice(&pixel.to_le_bytes());
    }
    top_state::xxh64(VID2_SEED ^ u64::from(system.ngp_model() as u8), scratch)
}

/// The machine and the debugger that watches it. Method calls fall through to the machine,
/// so the rest of the session keeps writing `self.system`.
pub(crate) struct DebugMachine {
    inner: crate::NgpDebugSession,
}

impl core::ops::Deref for DebugMachine {
    type Target = System<Ngp>;

    fn deref(&self) -> &System<Ngp> {
        self.inner.system_ref()
    }
}

impl core::ops::DerefMut for DebugMachine {
    fn deref_mut(&mut self) -> &mut System<Ngp> {
        self.inner.system_mut()
    }
}

impl DebugMachine {
    fn new(system: System<Ngp>) -> Self {
        Self {
            inner: crate::NgpDebugSession::new(system),
        }
    }

    /// The machine's cut. Named apart from [`System::cut`] so a const call does not
    /// look like it goes through [`core::ops::Deref`].
    const fn guest_cut(&self) -> Time {
        self.inner.system_ref().cut()
    }

    fn debug(&mut self) -> &mut crate::NgpDebugSession {
        &mut self.inner
    }

    fn debug_ref(&self) -> &crate::NgpDebugSession {
        &self.inner
    }
}

/// The Neo Geo Pocket session.
#[allow(clippy::struct_excessive_bools)]
pub struct NgpSession {
    pub(crate) system: DebugMachine,
    pub(crate) states: Box<state::States>,
    recovery: Box<Slot<Machine>>,
    prediction: Option<Box<Prediction>>,
    run_ahead: Option<NonZeroU8>,
    lcd_grid: bool,
    lcd_ghosting: bool,
    picture: Picture,
    display: present::Display,
    scratch: Vec<u8>,
    pcm: Pcm,
    digests: Option<FrameDigests>,
    next_index: u64,
    saves: Option<NgpSaves>,
    clock_origin: Option<ClockOrigin>,
    anchor: u64,
    warnings: Vec<Warning>,
    confirmable: Option<Time>,
    speculative: bool,
    abrupt: bool,
    identity: NgpReplayIdentity,
    movie: Option<NgpMovie>,
    port_movie: Option<PortMovie>,
    pub(crate) claim: Option<IntegrityClaim>,
    pub(crate) cold_boot_invalidated: bool,
    cheats_active: bool,
    cheats: top_cheats::Patches,
    option_categories: Vec<OptionCategory>,
    option_defs: Vec<OptionDef>,
    info: CoreInfo,
    caps: SessionCaps,
    ports: [PortDevice; 1],
    /// Host profiling callbacks, outside the saved state.
    profiling: Option<Callbacks>,
}

impl NgpSession {
    /// Open the store load, boot the machine and attach the writer.
    ///
    /// # Errors
    /// A store member that does not fit this model or cartridge, or a machine
    /// that refuses its inputs. Nothing in the store is touched.
    ///
    /// # Panics
    /// Never: a fresh machine has room for the two Power events.
    pub fn boot(boot: NgpBoot<'_>) -> Result<Self, NgpBootError> {
        let NgpBoot {
            model,
            bios,
            cartridge,
            clock,
            loaded,
            factory,
            instance,
        } = boot;
        let anchor = match clock {
            ClockChoice::Host(host) => host.utc,
            ClockChoice::Fixed(_) | ClockChoice::Entered(_) => 0,
        };
        let (mut system, saves, origin, warnings) = if let Some(loaded) = loaded {
            let opened = if factory {
                open_factory(model, cartridge.as_ref(), loaded, clock)
            } else {
                open(model, cartridge.as_ref(), loaded, clock)
            }
            .map_err(NgpBootError::Open)?;
            let NgpStart {
                start,
                flash,
                saves,
                clock: origin,
                warnings,
            } = opened;
            let system = if let Some(bios) = bios {
                System::ngp_boot_saved(model, bios, cartridge, &start, flash.as_ref(), instance)
            } else {
                let cartridge = cartridge.ok_or(NgpBootError::Boot(BootError::Cartridge))?;
                System::ngp_boot_hle_saved(model, cartridge, &start, flash.as_ref(), instance)
            }
            .map_err(NgpBootError::Boot)?;
            (system, Some(saves), origin, warnings)
        } else {
            let (rtc, origin) = boot_clock(clock, None);
            let start = Start { rtc, profile: None };
            let system = if let Some(bios) = bios {
                System::ngp_boot(model, bios, cartridge, &start, instance)
            } else {
                let cartridge = cartridge.ok_or(NgpBootError::Boot(BootError::Cartridge))?;
                System::ngp_boot_hle(model, cartridge, &start, instance)
            }
            .map_err(NgpBootError::Boot)?;
            (system, None, origin, Vec::new())
        };
        // Before the session captures anything, so that a cold-boot claim and
        // every state of this machine include the press.
        if !system.ngp_hle() {
            let down = persist::POWER_ON_TICKS;
            for (at, input) in [
                (down, Input::Power(true)),
                (down + persist::RELEASE_TICKS, Input::Power(false)),
            ] {
                system
                    .submit_ngp(Time::ngp(at), input)
                    .expect("a fresh machine has an empty event queue");
            }
        }
        let mut session = Self::from_system(system);
        session.saves = saves;
        session.clock_origin = Some(origin);
        session.anchor = anchor;
        session.warnings = warnings;
        Ok(session)
    }

    /// Wrap a machine that was already booted: a headless harness or a
    /// synthetic fixture. It has no durable writer until one is attached.
    #[must_use]
    pub fn from_system(system: System<Ngp>) -> Self {
        let (machine, behaviour_epoch, schema) = system.ngp_state_identity();
        let identity = NgpReplayIdentity {
            machine,
            behaviour_epoch,
            schema,
            model: system.ngp_model(),
            boot: system.ngp_boot_record(),
            flash: system.ngp_flash_record(),
            bios_sha1: system.ngp_bios_sha1(),
            firmware: NgpFirmwareClass::of(&system),
        };
        let (option_categories, option_defs) = ngp_option_schema();
        Self {
            states: Box::new(state::States::new(&system)),
            recovery: Box::new(system.slot()),
            prediction: None,
            run_ahead: None,
            lcd_grid: false,
            lcd_ghosting: false,
            picture: Picture::new(),
            display: present::Display::new(),
            scratch: Vec::with_capacity(PIXELS * 2),
            pcm: Pcm {
                first: 0,
                frames: Vec::with_capacity(PAIRS),
                complete: true,
            },
            digests: None,
            next_index: 0,
            saves: None,
            clock_origin: None,
            anchor: 0,
            warnings: Vec::new(),
            confirmable: None,
            speculative: false,
            abrupt: false,
            identity,
            movie: None,
            port_movie: None,
            claim: None,
            cold_boot_invalidated: false,
            cheats_active: false,
            cheats: top_cheats::Patches::new(),
            option_categories,
            option_defs,
            info: CoreInfo {
                name: "TopEmu · Neo Geo Pocket".into(),
                version: env!("CARGO_PKG_VERSION").into(),
                build_id: env!("CARGO_PKG_VERSION").into(),
                systems: vec!["Neo Geo Pocket".into(), "Neo Geo Pocket Color".into()],
                content_types: vec!["cartridge".into()],
            },
            caps: SessionCaps {
                timestamped_input: true,
                determinism_claim: true,
                preserves_state_on_load_failure: true,
                ..SessionCaps::default()
            },
            ports: [PortDevice {
                id: JOYPAD,
                label: "Neo Geo Pocket pad".into(),
            }],
            profiling: None,
            system: DebugMachine::new(system),
        }
    }

    /// Install names from a `game.map` or `game.sym` sidecar. They label the debugger
    /// and change nothing the machine does.
    pub fn set_symbols(&mut self, symbols: top_probe::ngp::NgpSymbols) {
        self.system.debug().set_symbols(symbols);
    }

    /// Install host profiling callbacks outside saved state. Field runs report
    /// the stages of [`Stage`] while they are set; run-ahead predictions are not
    /// profiled.
    pub const fn set_profiling(&mut self, hooks: Option<Callbacks>) {
        self.profiling = hooks;
    }

    /// Attach a durable writer to a session built with [`Self::from_system`].
    pub fn attach_saves(&mut self, saves: NgpSaves) {
        self.saves = Some(saves);
    }

    /// The durable writer, to run its jobs through the store.
    pub fn saves_mut(&mut self) -> Option<&mut NgpSaves> {
        self.saves.as_mut()
    }

    /// The warnings the store load produced, once.
    pub fn take_warnings(&mut self) -> Vec<Warning> {
        core::mem::take(&mut self.warnings)
    }

    /// The host's time now, in seconds since the Unix epoch, for the next
    /// confirmed image. It is host metadata: the machine never sees it.
    pub const fn set_anchor(&mut self, seconds: u64) {
        self.anchor = seconds;
    }

    #[must_use]
    pub const fn cut(&self) -> Time {
        self.system.guest_cut()
    }

    #[must_use]
    pub const fn digests(&self) -> Option<FrameDigests> {
        self.digests
    }

    #[must_use]
    pub const fn replay_identity(&self) -> &NgpReplayIdentity {
        &self.identity
    }

    /// The clock of the console, for the player.
    #[must_use]
    pub fn clock_reading(&self) -> ClockReading {
        let calendar = self.system.ngp_rtc_view().calendar;
        let [year, month, day, hour, minute, second, _] =
            calendar.map(|bcd| (bcd >> 4) * 10 + (bcd & 15));
        ClockReading {
            path: DevicePath::CONSOLE,
            origin: self.clock_origin,
            value: ClockValue::date(2000 + u16::from(year), month, day, [hour, minute, second]),
        }
    }

    /// The board the session resolved.
    #[must_use]
    pub const fn model(&self) -> Model {
        self.identity.model
    }

    #[must_use]
    pub const fn ticks_per_second() -> NonZeroU64 {
        TICKS_PER_SECOND
    }

    #[must_use]
    pub fn retained_picture(&self) -> Option<FrameRef<'_>> {
        self.picture.frame()
    }

    /// Whether the guest shut the console down, or a frontend close ran out of
    /// time. The host then ends the session once the writer has finished.
    #[must_use]
    pub fn ended(&self) -> Option<NgpEnd> {
        if self.abrupt {
            Some(NgpEnd::Abrupt)
        } else {
            self.system.ngp_shutdown().map(|_| NgpEnd::Shutdown)
        }
    }

    /// Select a run-ahead depth, or `None` to turn prediction off. A claim
    /// admits none, so the request is ignored while one is active.
    pub fn set_run_ahead(&mut self, depth: Option<NonZeroU8>) {
        let depth = depth.filter(|_| self.claim.is_none());
        self.run_ahead = depth;
        if depth.is_none() {
            self.prediction = None;
        }
    }

    /// Select the LCD grid and ghosting. Both are final presentation. A claim
    /// keeps the choice and still shows the raw picture until it ends.
    pub fn set_lcd(&mut self, grid: bool, ghosting: bool) {
        if ghosting != self.lcd_ghosting {
            self.display.invalidate();
        }
        self.lcd_grid = grid;
        self.lcd_ghosting = ghosting;
    }

    fn presented_size(&self) -> (u32, u32) {
        if self.lcd_grid && self.claim.is_none() {
            (WIDTH * present::CELL, HEIGHT * present::CELL)
        } else {
            (WIDTH, HEIGHT)
        }
    }

    /// Queue a native input on the Pocket grid in acceptance order. A Power
    /// press is the guest's input, never the session's (ADR-0019 D8).
    ///
    /// # Errors
    /// Refuses past or foreign ticks, a full queue, and any live input under
    /// Verify.
    pub fn submit_input(&mut self, at: Time, input: Input) -> Result<(), EventError> {
        if self.claim == Some(IntegrityClaim::Verify) {
            return Err(EventError::Refused);
        }
        self.accept_input(at, input)
    }

    fn accept_input(&mut self, at: Time, input: Input) -> Result<(), EventError> {
        self.system.submit_ngp(at, input).map_err(event_error)?;
        self.accepted(at, MovieInput::Board(input));
        Ok(())
    }

    fn change_clock(&mut self, act: ClockAct) -> Result<(), EventError> {
        self.system.ngp_change_clock(act).map_err(event_error)?;
        self.accepted(self.system.cut(), MovieInput::Clock(act));
        Ok(())
    }

    fn accepted(&mut self, at: Time, input: MovieInput<Input>) {
        // Every accepted input leaves the cold-boot timeline.
        self.cold_boot_invalidated = true;
        if let Some(movie) = &mut self.movie {
            movie.entries.push(NgpMovieEntry {
                cut: self.system.cut(),
                at,
                input,
            });
        }
    }

    /// Close the console from the frontend at the next accepted cut: fence
    /// publication and press Power for a fixed span. The guest decides whether
    /// to shut down, and the close budget bounds the wait.
    ///
    /// # Errors
    /// Refuses under Verify, and when the Power events cannot be queued.
    pub fn request_close(&mut self) -> Result<(), EventError> {
        if self.claim == Some(IntegrityClaim::Verify) {
            return Err(EventError::Refused);
        }
        if let Some(saves) = &mut self.saves {
            saves.request_close(&mut self.system).map_err(event_error)?;
        } else {
            let at = self.system.cut().edge;
            self.system
                .submit_ngp(Time::ngp(at), Input::Power(true))
                .map_err(event_error)?;
            self.system
                .submit_ngp(
                    Time::ngp(at + persist::CLOSE_HOLD_TICKS),
                    Input::Power(false),
                )
                .map_err(event_error)?;
        }
        self.cold_boot_invalidated = true;
        Ok(())
    }

    /// The player presses Power. A console that is on is closed
    /// ([`Self::request_close`]). One that waits in its BIOS is switched on,
    /// which is ordinary guest input and never fences publication.
    ///
    /// # Errors
    /// Refuses under Verify, and when the Power events cannot be queued.
    pub fn press_power(&mut self) -> Result<(), EventError> {
        if self.system.ngp_hle() || self.system.ngp_powered_on() {
            return self.request_close();
        }
        self.hold_power(self.cut().edge)
    }

    /// Hold Power from tick `at` for long enough that the BIOS accepts it. The
    /// release goes first, so a full queue never leaves the button down.
    fn hold_power(&mut self, at: u64) -> Result<(), EventError> {
        self.submit_input(Time::ngp(at + persist::RELEASE_TICKS), Input::Power(false))?;
        self.submit_input(Time::ngp(at), Input::Power(true))
    }

    /// Reset the machine and, with a real BIOS, switch it on again.
    fn soft_reset(&mut self, at: Time) -> Result<(), EventError> {
        self.submit_input(at, Input::Reset)?;
        if self.system.ngp_hle() {
            return Ok(());
        }
        self.hold_power(at.edge + persist::POWER_ON_TICKS)
    }

    /// Replace the session's enabled cheat patches. Only RAM codes apply, and
    /// none under a claim; the answer says what was kept.
    pub fn set_cheats(&mut self, mut patches: top_cheats::Patches) -> top_cheats::Support {
        let support = self.install_cheats(&patches);
        patches.retain_supported(support);
        self.cheats_active = !patches.is_empty();
        self.cheats = patches;
        support
    }

    /// Which patch kinds this machine can apply right now. The ROM read path
    /// is not patchable, and a claim admits no cheat.
    #[must_use]
    pub const fn install_cheats(&self, _: &top_cheats::Patches) -> top_cheats::Support {
        top_cheats::Support {
            rom: false,
            ram: self.claim.is_none(),
        }
    }

    /// Apply this field's cheat RAM writes at the current cut. Returns true
    /// when guest RAM changed.
    pub fn apply_cheats_field(&mut self) -> bool {
        apply_cheats(&mut self.system, &self.cheats)
    }

    #[must_use]
    pub fn cheats(&self) -> &top_cheats::Patches {
        &self.cheats
    }

    #[must_use]
    pub const fn active_integrity_claim(&self) -> Option<IntegrityClaim> {
        self.claim
    }

    #[must_use]
    pub const fn integrity_mode(&self) -> bool {
        self.claim.is_some()
    }

    /// Delegate to [`Self::enter_integrity_claim`] with
    /// [`IntegrityClaim::Hardcore`] or [`Self::leave_integrity_claim`].
    ///
    /// # Errors
    /// Same as [`Self::enter_integrity_claim`].
    pub fn set_integrity_mode(&mut self, enabled: bool) -> Result<(), DebugError> {
        if enabled {
            if self.claim.is_some() {
                return Ok(());
            }
            self.enter_integrity_claim(IntegrityClaim::Hardcore)
        } else {
            self.leave_integrity_claim();
            Ok(())
        }
    }

    /// Admit an ADR-0005 integrity claim (`Hardcore`, `Ranked` or `Verify`).
    ///
    /// # Errors
    /// Refuses a synthetic boot, non-stock firmware, an unqualified flash
    /// geometry, enabled cheats, a user-entered clock seed (Verify admits one)
    /// and any timeline that did not start from a cold boot.
    pub fn enter_integrity_claim(&mut self, claim: IntegrityClaim) -> Result<(), DebugError> {
        match self.identity.firmware {
            NgpFirmwareClass::Stock => {}
            NgpFirmwareClass::Synthetic => {
                return Err(DebugError::IntegrityOption(CLAIM_SYNTHETIC));
            }
            NgpFirmwareClass::Hle => {
                return Err(DebugError::IntegrityOption(CLAIM_HLE));
            }
            NgpFirmwareClass::Diagnostic | NgpFirmwareClass::Unrecognized => {
                return Err(DebugError::IntegrityOption(CLAIM_FIRMWARE));
            }
        }
        if self.system.ngp_flash_read_only() {
            return Err(DebugError::IntegrityOption(CLAIM_GEOMETRY));
        }
        if self.cheats_active {
            return Err(DebugError::IntegrityOption(CLAIM_CHEATS));
        }
        if claim != IntegrityClaim::Verify && self.user_entered_seed() {
            return Err(DebugError::IntegrityOption(CLAIM_SEED));
        }
        if self.cold_boot_invalidated || self.cut().edge != 0 {
            return Err(DebugError::IntegrityRequiresColdBoot);
        }
        crate::execution::admit_without_run_ahead(self, claim, |s| &mut s.run_ahead)?;
        self.claim = Some(claim);
        self.display.clear();
        self.prediction = None;
        self.states.rewind = None;
        self.movie = None;
        self.port_movie = None;
        Ok(())
    }

    pub const fn leave_integrity_claim(&mut self) {
        if self.claim.take().is_some() {
            self.cold_boot_invalidated = true;
        }
        self.display.invalidate();
    }

    /// The fixed policy with a calendar other than the prescribed default.
    fn user_entered_seed(&self) -> bool {
        let boot = &self.identity.boot;
        boot[0] == Policy::Fixed as u8 && boot[1..8] != Inputs::FIXED.seed
    }

    /// Start recording accepted inputs from this cut.
    ///
    /// # Errors
    /// The cut must take a File checkpoint: a field cut.
    pub fn begin_movie(&mut self) -> Result<(), StateError> {
        if self.claim.is_some() {
            return Err(StateError::Refused);
        }
        let mut checkpoint = Buffer(Vec::new());
        self.save_state(StateContext::File, &mut checkpoint)?;
        self.movie = Some(NgpMovie {
            checkpoint: checkpoint.0,
            boot: self.system.ngp_boot_record(),
            flash: self.system.ngp_flash_record(),
            entries: Vec::new(),
        });
        Ok(())
    }

    pub fn finish_movie(&mut self) -> Option<NgpMovie> {
        self.movie.take()
    }

    /// Start recording accepted port changes from this cut.
    ///
    /// # Errors
    /// The cut must take a File checkpoint: a field cut.
    pub fn begin_port_movie(&mut self) -> Result<(), StateError> {
        if self.claim.is_some() {
            return Err(StateError::Refused);
        }
        let mut checkpoint = Buffer(Vec::new());
        self.save_state(StateContext::File, &mut checkpoint)?;
        self.port_movie = Some(PortMovie::new(checkpoint.0));
        Ok(())
    }

    pub fn finish_port_movie(&mut self) -> Option<PortMovie> {
        self.port_movie.take()
    }

    /// After restoring the start, advance to each cut and replay the entries
    /// in order alongside the recording's other host inputs.
    ///
    /// # Errors
    /// Refuses a different cut or a device the console does not have.
    pub fn replay_port_change(&mut self, change: PortChange) -> Result<(), ControlError> {
        if self.cut() != change.at {
            return Err(ControlError::Invalid);
        }
        self.set_device(change.port, change.device)
    }

    /// The writer's notice, once, as a message effect. Deliver it even when
    /// the host is paused at a load or a save conflict.
    pub fn take_save_notice(&mut self) -> Option<Effect> {
        let notice = self.saves.as_mut()?.take_notice()?;
        let text = match notice {
            Notice::Detached => {
                "The console profile and cartridge save are private to this session. Progress is kept in savestates. Reopen the console to resume the shared saves."
            }
            Notice::Refused => {
                "The Neo Geo Pocket save store could not be used and was left untouched. Progress is not being saved."
            }
        };
        Some(Effect {
            time: self.cut(),
            source: SourceId(0),
            ordinal: 0,
            kind: EffectKind::Message(Message {
                text: text.into(),
                duration_ms: 6_000,
                priority: 1,
                level: MessageLevel::Warn,
                target: MessageTarget::All,
                kind: MessageType::Notification,
                progress: -1,
            }),
        })
    }

    /// Hand the images of the confirmed cut the session stands at to the
    /// writer. Run-ahead, rewind and replay frames never get here.
    fn confirm_saves(&mut self) {
        let cut = self.system.cut();
        if self.claim == Some(IntegrityClaim::Verify)
            || self.speculative
            || self.confirmable != Some(cut)
        {
            return;
        }
        let Some(saves) = &mut self.saves else {
            return;
        };
        if matches!(saves.confirm(&self.system, self.anchor), Confirmed::Abrupt) {
            self.abrupt = true;
        }
    }

    /// A timeline change the picture, the votes and a recording cannot follow.
    pub(crate) fn restored_timeline(&mut self) {
        self.digests = None;
        self.confirmable = None;
        self.speculative = false;
        self.prediction = None;
        self.picture.info = None;
        self.display.clear();
        self.pcm.first = u64::MAX;
        self.next_index = self.system.cut().edge / NOMINAL_FIELD;
        // A recording cannot span a load or a rewind: its later cuts no longer
        // follow its earlier events.
        self.movie = None;
        self.port_movie = None;
        if let Some(saves) = &mut self.saves {
            saves.follow_clock(&self.system, self.anchor);
        }
        self.system.debug().note_timeline_changed();
    }

    /// Tell the writer how a restore relates to its timeline.
    pub(crate) fn restore_lineage(&mut self, lineage: Lineage) {
        if let Some(saves) = &mut self.saves {
            saves.restore(lineage);
        }
    }

    fn advance_field(&mut self, ctl: RunControl, sink: &mut dyn AudioSink) -> RunOutcome {
        let from = self.system.cut();
        let target = self.system.ngp_field_end();
        let opened = self.system.ngp_field_aligned();
        self.speculative |= ctl.phase == ExecutionPhase::Speculative;
        apply_cheats(&mut self.system, &self.cheats);
        self.confirmable = None;
        self.digests = None;
        self.picture.info = None;
        self.pcm.first = self.system.ngp_audio_index();
        self.pcm.frames.clear();
        self.pcm.complete = opened;
        let mut audio = OutputAudio {
            capture: &mut self.pcm,
            sink: ctl.audio.then_some(sink),
        };
        // Host profiling and an armed debugger do not share one run. A rule, a step,
        // a trace, a code/data log, the BIOS-call log, the Pocket profiler or a
        // last-writer watch takes the debugger path, and this field is not profiled.
        let observing = self.system.debug_ref().observing();
        let hooks = self.profiling.filter(|_| !observing);
        let mut at_field_end = None;
        let outcome = if let Some(hooks) = hooks {
            let _core = hooks.scope(Stage::Scheduler);
            let outcome = if let Some(callbacks) = hooks.sampling {
                let state = SampleState::new(callbacks);
                let outcome = self.system.run_ngp_with_audio(
                    &mut ProfiledPlay(state.hooks()),
                    target,
                    &mut self.recovery,
                    &mut audio,
                );
                state.finish();
                outcome
            } else {
                self.system.run_ngp_with_audio(
                    &mut ProfiledPlay(hooks),
                    target,
                    &mut self.recovery,
                    &mut audio,
                )
            };
            // An unarmed profiled run has no debugger stops. Drop that type so it
            // meets the debugger path at the field close below.
            forget_stops(outcome)
        } else {
            // The debugger's run is the Play run when nothing is armed, and the
            // stoppable run when a rule, a step or a logger is. Either way the
            // retained pairs are published.
            let run = self.system.debug().run_until_with_audio(target, &mut audio);
            // A stop before the field ends leaves the picture and the field count
            // alone. A stop on the field's own cut still closes the field, then
            // reports the stop.
            match run {
                crate::NgpRun::Reached(cut) => top_core::RunOutcome::Reached(cut),
                crate::NgpRun::Stopped(reason) if reason.cut != target => {
                    return RunOutcome::Stopped(reason);
                }
                crate::NgpRun::Stopped(mut reason) => {
                    reason.field_finalized = true;
                    let cut = reason.cut;
                    at_field_end = Some(reason);
                    top_core::RunOutcome::Reached(cut)
                }
                crate::NgpRun::Failed(outcome) => outcome,
            }
        };
        if let Err(stop) = settle(self.system.cut(), target, outcome) {
            return RunOutcome::Stopped(stop);
        }
        // A mid-field `REF` write can move the entry ahead of the promised
        // target. Such a field is displaced: it has no digests and is no
        // confirmed cut, and the next field is predicted afresh.
        let closed = self.system.ngp_field_aligned();
        let info = field_info(self.next_index, from, target, closed, opened);
        self.next_index = self.next_index.wrapping_add(1);
        let picture = vid2(&self.system, &mut self.scratch);
        self.digests = self
            .pcm
            .digest()
            .filter(|_| closed)
            .map(|aud1| FrameDigests {
                vid2: picture,
                aud1,
            });
        if ctl.video {
            self.picture.render(&self.system, info);
        }
        if !self.speculative && closed {
            self.confirmable = Some(target);
        }
        if ctl.phase == ExecutionPhase::Retained {
            self.confirm_saves();
        }
        at_field_end.map_or(RunOutcome::FrameDone, RunOutcome::Stopped)
    }

    /// Run `depth` fields ahead on private storage, paint the last one and put
    /// the live machine back. Nothing here reaches the writer.
    ///
    /// The caller runs this only when the debugger is not observing. The plain
    /// `Play` path then matches the field that just finished. A breakpoint, a
    /// step, a trace, a logger or a profiler skips prediction, and the picture
    /// is the machine's own.
    fn predict(&mut self, depth: NonZeroU8) -> bool {
        let prediction = self.prediction.get_or_insert_with(|| {
            Box::new(Prediction {
                slot: self.system.slot(),
                picture: Picture::new(),
            })
        });
        if self.system.save(&mut prediction.slot).is_err() {
            return false;
        }
        let mut complete = true;
        let mut start = self.system.cut();
        for _ in 0..depth.get() {
            // The header describes the last field of the prediction.
            start = self.system.cut();
            let target = self.system.ngp_field_end();
            apply_cheats(&mut self.system, &self.cheats);
            let reached = matches!(
                self.system.run_until(&mut Play, target, &mut self.recovery),
                top_core::RunOutcome::Reached(cut) if cut == target
            );
            if !reached {
                complete = false;
                break;
            }
        }
        if complete {
            let info = field_info(
                self.next_index + u64::from(depth.get()) - 1,
                start,
                self.system.cut(),
                self.system.ngp_field_aligned(),
                true,
            );
            prediction.picture.render(&self.system, info);
        }
        self.system
            .load(&mut prediction.slot)
            .expect("restore the native Pocket prediction slot");
        complete
    }
}

/// Write one field of RAM cheats into work and shared RAM. A word is written
/// whole or not at all, little-endian, and only inside one view.
fn apply_cheats(system: &mut System<Ngp>, patches: &top_cheats::Patches) -> bool {
    if patches.ram_is_empty() {
        return false;
    }
    let mut changed = false;
    for patch in patches.ram_writes() {
        let (address, bytes) = match *patch {
            top_cheats::Patch::RamByte { address, value } => (address, vec![value]),
            top_cheats::Patch::RamWord { address, value } => {
                (address, value.to_le_bytes().to_vec())
            }
            top_cheats::Patch::RomWord { .. } | top_cheats::Patch::RomByte { .. } => continue,
        };
        let last = address.saturating_add(u32::try_from(bytes.len() - 1).unwrap_or(0));
        let (Some((space, offset)), Some((tail, _))) =
            (NgpMemory::locate(address), NgpMemory::locate(last))
        else {
            continue;
        };
        if space != tail {
            continue;
        }
        let write = NgpMemoryWrite {
            space,
            offset,
            bytes,
        };
        if let Ok(changes) = system.ngp_debug_write(&[write]) {
            changed |= !changes.is_empty();
        }
    }
    changed
}

impl NgpSession {
    /// Paint the host picture from the field just produced. Prediction, when
    /// it completed, is what the player sees; the digest already used the
    /// machine's own pixels.
    fn compose(&mut self, predicted: bool, ghost: bool) {
        let strict = self.claim.is_some();
        let ghost = ghost && !strict;
        let grid = self.lcd_grid && !strict;
        let NgpSession {
            prediction,
            picture,
            display,
            ..
        } = self;
        let source = if predicted {
            prediction.as_ref().and_then(|prediction| {
                prediction
                    .picture
                    .info
                    .map(|info| (prediction.picture.pixels.as_slice(), info))
            })
        } else {
            picture.info.map(|info| (picture.pixels.as_slice(), info))
        };
        if let Some((pixels, info)) = source {
            display.compose(pixels, info, ghost, grid);
        }
    }
}

impl CoreSession for NgpSession {
    fn execution(&self) -> Option<top_host_api::ExecutionReport> {
        Some(top_host_api::ExecutionReport::EXACT)
    }

    fn info(&self) -> &CoreInfo {
        &self.info
    }

    fn caps(&self) -> &SessionCaps {
        &self.caps
    }

    fn av_info(&self) -> AvInfo {
        let (width, height) = self.presented_size();
        AvInfo {
            width,
            height,
            max_width: WIDTH * present::CELL,
            max_height: HEIGHT * present::CELL,
            aspect: ASPECT,
            fps: FPS,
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
        self
    }

    fn levels(&self) -> Option<&[Level]> {
        None
    }

    fn probe(&mut self) -> Option<&mut dyn Probe> {
        // An integrity claim refuses the debugger, as on Neo Geo CD.
        self.claim.is_none().then_some(self.system.debug())
    }

    fn layers(&mut self) -> Option<&mut dyn LayerTap> {
        None
    }

    fn push_event(&mut self, ev: HostEvent) -> Result<(), EventError> {
        let at = ev.at.unwrap_or_else(|| self.cut());
        match ev.kind {
            HostEventKind::Pad { port: 0, buttons } => {
                self.submit_input(at, Input::Pad(pad_bits(buttons)))
            }
            HostEventKind::Option { key, value } if key == NGP_RUN_AHEAD_KEY => {
                if self.claim.is_some() {
                    return Err(EventError::Refused);
                }
                let depth = match value.as_str() {
                    "0" => None,
                    "1" => NonZeroU8::new(1),
                    "2" => NonZeroU8::new(2),
                    _ => return Err(EventError::Unsupported),
                };
                self.set_run_ahead(depth);
                Ok(())
            }
            HostEventKind::Option { key, value }
                if key == NGP_LCD_GRID_KEY || key == NGP_LCD_GHOSTING_KEY =>
            {
                let on = match value.as_str() {
                    "on" => true,
                    "off" => false,
                    _ => return Err(EventError::Unsupported),
                };
                if key == NGP_LCD_GRID_KEY {
                    self.set_lcd(on, self.lcd_ghosting);
                } else {
                    self.set_lcd(self.lcd_grid, on);
                }
                Ok(())
            }
            HostEventKind::Option { key, .. } if key == NGP_POWER_KEY => self.press_power(),
            HostEventKind::Reset(ResetKind::Soft) => self.soft_reset(at),
            HostEventKind::Clock { path, act } => {
                admit_path(self.cut(), ev.at, path)?;
                if self.claim.is_some() {
                    return Err(EventError::Refused);
                }
                if path != DevicePath::CONSOLE {
                    return Err(EventError::Unsupported);
                }
                self.change_clock(act)
            }
            _ => Err(EventError::Unsupported),
        }
    }

    fn run_frame<'frame>(
        &'frame mut self,
        ctl: RunControl,
        out: &mut FrameOutputs<'_, 'frame>,
    ) -> RunOutcome {
        let retained = ctl.phase == ExecutionPhase::Retained;
        if retained {
            self.open_rewind();
        }
        let result = self.advance_field(ctl, out.audio);
        let done = result == RunOutcome::FrameDone && retained;
        if done && let Some(notice) = self.take_save_notice() {
            out.effects.stage(notice);
        }
        let predicted = ctl.video
            && done
            && self.claim.is_none()
            && !self.system.debug_ref().observing()
            && self.run_ahead.is_some_and(|depth| self.predict(depth));
        if ctl.video && result == RunOutcome::FrameDone {
            // A speculative field is not the picture the player keeps. Blending
            // it in, or remembering it, would ghost across a frame that rewind
            // or run-ahead is about to discard.
            let ghost = self.lcd_ghosting && ctl.phase != ExecutionPhase::Speculative;
            self.compose(predicted, ghost);
        }
        let this: &'frame Self = self;
        out.video = if !ctl.video || result != RunOutcome::FrameDone {
            VideoOut::None
        } else {
            this.display
                .frame()
                .map_or(VideoOut::None, VideoOut::Software)
        };
        result
    }

    fn save_state(
        &mut self,
        ctx: StateContext,
        sink: &mut dyn StateSink,
    ) -> Result<StateToken, StateError> {
        self.save_bytes(ctx, sink)?;
        Ok(StateToken::Unmanaged)
    }

    fn load_state(&mut self, ctx: StateContext, src: StateSource<'_>) -> Result<(), StateError> {
        let StateSource::Bytes(input) = src else {
            return Err(StateError::Unsupported);
        };
        self.load_bytes(ctx, input)
    }

    fn release_state(&mut self, _: StateToken) {}

    fn reset(&mut self, kind: ResetKind) -> Result<(), EventError> {
        self.push_event(HostEvent {
            at: None,
            kind: HostEventKind::Reset(kind),
        })
    }

    fn integrity(&self) -> IntegrityReport {
        let boot = &self.identity.boot;
        let mut options = vec![
            (NGP_MODEL_KEY.into(), model_key(self.identity.model).into()),
            (NGP_RTC_KEY.into(), rtc_key(boot[0]).into()),
            ("ngp.rtc_seed".into(), hex(&boot[1..8])),
            ("ngp.bios_sha1".into(), hex(&self.identity.bios_sha1)),
            (
                "ngp.firmware_class".into(),
                self.identity.firmware.as_str().into(),
            ),
            ("ngp.boot_record".into(), hex(boot)),
            ("ngp.flash_record".into(), hex(&self.identity.flash)),
        ];
        if self.system.ngp_flash_read_only() {
            options.push(("ngp.flash_geometry".into(), "unqualified".into()));
        }
        let hle = self.identity.firmware == NgpFirmwareClass::Hle;
        options.push((NGP_HLE_BIOS_KEY.into(), on_off(hle).into()));
        options.push((NGP_LCD_GRID_KEY.into(), on_off(self.lcd_grid).into()));
        options.push((
            NGP_LCD_GHOSTING_KEY.into(),
            on_off(self.lcd_ghosting).into(),
        ));
        let mut enhancements = Vec::new();
        if self.cheats_active || hle {
            enhancements.push(EnhancementClass::MachineAltering);
        }
        if self.claim.is_none() && (self.lcd_grid || self.lcd_ghosting) {
            enhancements.push(EnhancementClass::FinalPresentation);
        }
        IntegrityReport {
            options,
            hacks: Vec::new(),
            enhancements,
        }
    }
}

impl OptionSet for NgpSession {
    fn categories(&self) -> &[OptionCategory] {
        &self.option_categories
    }

    fn schema(&self) -> &[OptionDef] {
        &self.option_defs
    }

    fn value(&self, key: &str) -> Option<&str> {
        match key {
            NGP_MODEL_KEY => Some(model_key(self.identity.model)),
            NGP_RTC_KEY => Some(rtc_key(self.identity.boot[0])),
            NGP_RUN_AHEAD_KEY => Some(match self.run_ahead.map(NonZeroU8::get) {
                None => "0",
                Some(1) => "1",
                Some(_) => "2",
            }),
            NGP_LCD_GRID_KEY => Some(on_off(self.lcd_grid)),
            NGP_LCD_GHOSTING_KEY => Some(on_off(self.lcd_ghosting)),
            NGP_HLE_BIOS_KEY => Some(on_off(self.identity.firmware == NgpFirmwareClass::Hle)),
            _ => None,
        }
    }
}

impl PortSet for NgpSession {
    fn devices(&self, port: u32) -> &[PortDevice] {
        if port == 0 { &self.ports } else { &[] }
    }

    fn device(&self, port: u32) -> Option<u32> {
        (port == 0).then_some(JOYPAD)
    }

    fn set_device(&mut self, port: u32, device: u32) -> Result<(), ControlError> {
        if self.device(port) == Some(device) {
            Ok(())
        } else {
            Err(ControlError::Unsupported)
        }
    }
}

impl MemoryMap for NgpSession {
    fn descriptors(&self) -> &[MemoryDescriptor] {
        const WORK: MemoryDescriptor = MemoryDescriptor {
            space: AddressSpace(u32::from_be_bytes(*b"WORK")),
            start: 0x4000,
            len: 0x3000,
            read_only: true,
            big_endian: false,
        };
        const SHARED: MemoryDescriptor = MemoryDescriptor {
            space: AddressSpace(u32::from_be_bytes(*b"SHRD")),
            start: 0x7000,
            len: 0x1000,
            read_only: true,
            big_endian: false,
        };
        &[WORK, SHARED]
    }

    fn view(&self, region: usize) -> Option<&[u8]> {
        match region {
            0 => Some(self.system.ngp_memory(NgpMemory::Work)),
            1 => Some(self.system.ngp_memory(NgpMemory::Shared)),
            _ => None,
        }
    }
}

/// The options of the Pocket session: the board and clock (read at boot) and
/// run-ahead (live), for the desktop's settings pages and the session itself.
#[must_use]
pub fn ngp_option_schema() -> (Vec<OptionCategory>, Vec<OptionDef>) {
    let categories = vec![
        OptionCategory {
            key: "general".into(),
            label: "General".into(),
            description: "Board, clock, BIOS and latency of the Pocket and Pocket Color.".into(),
        },
        OptionCategory {
            key: "video".into(),
            label: "Video".into(),
            description: "LCD picture and presentation.".into(),
        },
    ];
    let def = |category: &str,
               key: &str,
               label: &str,
               description: &str,
               values: &[(&str, &str)],
               default: &str| {
        OptionDef {
            key: key.into(),
            label: label.into(),
            description: description.into(),
            category: Some(category.into()),
            values: values
                .iter()
                .map(|&(key, label)| OptionValue {
                    key: key.into(),
                    label: label.into(),
                })
                .collect(),
            default: default.into(),
            takes_effect_on_load: false,
            enhancement: Some(EnhancementClass::Configuration),
        }
    };
    let mut model = def(
        "general",
        NGP_MODEL_KEY,
        "Console",
        "Auto runs every cartridge on the Pocket Color, with the compatibility palette for monochrome games.",
        &[
            ("auto", "Auto (Pocket Color)"),
            ("ngpc", "Neo Geo Pocket Color"),
            ("ngp", "Neo Geo Pocket"),
        ],
        "auto",
    );
    model.takes_effect_on_load = true;
    let mut rtc = def(
        "general",
        NGP_RTC_KEY,
        "Clock",
        "Host time seeds a new console from today's date and then keeps its own clock. Fixed time applies the same calendar at every boot.",
        &[("host", "Host time"), ("fixed", "Fixed (2000-01-01)")],
        "host",
    );
    rtc.takes_effect_on_load = true;
    let mut run_ahead = def(
        "general",
        NGP_RUN_AHEAD_KEY,
        "Run-ahead",
        "Show the picture a field or two ahead of the controls, to hide input delay. It costs the same processing time again for each field. Refused under Hardcore, Ranked and Verify.",
        &[("0", "Off"), ("1", "1 field"), ("2", "2 fields")],
        "0",
    );
    run_ahead.enhancement = Some(EnhancementClass::InformedPresentation);
    let lcd = |key: &str, label: &str, description: &str| {
        let mut row = def(
            "video",
            key,
            label,
            description,
            &[("off", "Off"), ("on", "On")],
            "off",
        );
        row.enhancement = Some(EnhancementClass::FinalPresentation);
        row
    };
    let grid = lcd(
        NGP_LCD_GRID_KEY,
        "LCD grid",
        "Draw a dark seam between the panel's pixels. Integer scaling keeps each cell whole. Integrity mode shows the raw 160×152 picture.",
    );
    let ghosting = lcd(
        NGP_LCD_GHOSTING_KEY,
        "LCD ghosting",
        "Keep a quarter of the previous picture, so the panel holds its last image. Integrity mode shows the raw 160×152 picture.",
    );
    let mut hle = def(
        "general",
        NGP_HLE_BIOS_KEY,
        "HLE BIOS",
        "Boot cartridges without an SNK BIOS dump by handling the system-call table in TopEmu. Off by default. Known limits: no BIOS setup screens, limited shutdown and resume behaviour, and titles that rely on BIOS-specific internals may not work as on the stock firmware. Refused under Hardcore, Ranked and Verify.",
        &[("off", "Off"), ("on", "On")],
        "off",
    );
    hle.takes_effect_on_load = true;
    hle.enhancement = Some(EnhancementClass::MachineAltering);
    (categories, vec![model, rtc, hle, grid, ghosting, run_ahead])
}

const fn on_off(enabled: bool) -> &'static str {
    if enabled { "on" } else { "off" }
}

const fn model_key(model: Model) -> &'static str {
    match model {
        Model::Ngp => "ngp",
        Model::Ngpc => "ngpc",
    }
}

const fn rtc_key(policy: u8) -> &'static str {
    if policy == Policy::Fixed as u8 {
        "fixed"
    } else {
        "host"
    }
}

fn hex(bytes: &[u8]) -> alloc::string::String {
    use core::fmt::Write;
    let mut out = alloc::string::String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        let _ = write!(out, "{byte:02x}");
    }
    out
}

/// The libretro joypad bitmask of the host, as the pad byte of the board:
/// stick up, down, left, right, A, B and Option in bits 0 to 6.
fn pad_bits(buttons: u16) -> u8 {
    // RETRO_DEVICE_ID_JOYPAD ids: B 0, Select 2, Start 3, Up 4, Down 5, Left 6,
    // Right 7, A 8. Option is Start.
    let mut pad = 0;
    for (wire, id) in [4, 5, 6, 7, 8, 0, 3].into_iter().enumerate() {
        pad |= u8::from(buttons & (1 << id) != 0) << wire;
    }
    pad
}

const fn event_error(error: SubmitError) -> EventError {
    match error {
        SubmitError::Past => EventError::Past,
        SubmitError::Full => EventError::Full,
        SubmitError::Invalid => EventError::Unsupported,
    }
}

/// Drop a stop type an unarmed run never produces, so the profiled path and the
/// debugger path close a field the same way.
fn forget_stops<A, B>(outcome: top_core::RunOutcome<A>) -> top_core::RunOutcome<B> {
    use top_core::RunOutcome::{
        AuditError, DeviceStopped, InvalidPolicy, InvalidTarget, MediaFault, Reached, StateError,
        Stopped, UnknownHardware,
    };
    match outcome {
        Reached(cut) => Reached(cut),
        Stopped { .. } => unreachable!("an unarmed Pocket run has no debugger stop"),
        DeviceStopped { cut, errors, .. } => DeviceStopped {
            cut,
            errors,
            stops: alloc::vec::Vec::new(),
        },
        UnknownHardware { cut, evidence } => UnknownHardware { cut, evidence },
        MediaFault { cut, fault } => MediaFault { cut, fault },
        InvalidTarget => InvalidTarget,
        InvalidPolicy => InvalidPolicy,
        AuditError(error) => AuditError(error),
        StateError(error) => StateError(error),
    }
}

fn settle<R>(cut: Time, target: Time, outcome: top_core::RunOutcome<R>) -> Result<(), StopReason> {
    use top_core::RunOutcome::{DeviceStopped, MediaFault, Reached, UnknownHardware};
    let stop = match outcome {
        Reached(cut) if cut == target => return Ok(()),
        DeviceStopped { cut, errors, .. } => crate::md::device_stop(cut, target, errors),
        MediaFault { cut, .. } => stopped(cut, target),
        UnknownHardware { cut, evidence } => StopReason {
            device_errors: vec![DeviceFault {
                source: SourceId(0),
                code: 0,
                diagnostics: vec![Diagnostic::Evidence(evidence)],
            }],
            ..stopped(cut, target)
        },
        _ => stopped(cut, target),
    };
    Err(stop)
}

struct OutputAudio<'a> {
    capture: &'a mut Pcm,
    sink: Option<&'a mut dyn AudioSink>,
}

impl av::AudioSink for OutputAudio<'_> {
    fn push(&mut self, batch: av::PcmBatch<'_>) {
        if let Some(sink) = &mut self.sink {
            sink.push(PcmBatch {
                first: batch.first,
                frames: batch.frames,
                rate: PCM_RATE,
            });
        }
        av::AudioSink::push(&mut *self.capture, batch);
    }
}
