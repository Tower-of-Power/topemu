// SPDX-License-Identifier: MPL-2.0
mod file;
pub use super::chips::MdOutput;
use super::pbc::{self, Media};
use alloc::{boxed::Box, sync::Arc};
use core::num::NonZeroU64;
pub use file::{MdFileTools, MdMedium, MdMediumRole};
pub use top_md::board::cartridge_ticks_per_ms;
pub use top_vdp::{FieldInterval, HackId, RenderError, VideoHackDefaults, VideoHacks};

use top_bus::Observer;
use top_bus::av::Level;
use top_bus::av::{AudioSink, FieldInfo, FrameSink, PcmBatch};
use top_cart::{
    CartError, Cartridge, Format, Image, ImageError, ProfileReason, SelectionError, SlotPath,
};
use top_state::file::FileMachine;
use top_state::{
    Cursor, DeltaSink, Form, Get, MachineIdentity, MemBlock, PageImportError, Pending, Pod, Put,
    Scratch, StateError, Stateful, Synced, describe_instance, pod_struct, scalar_hash, xxh64,
};
pub use top_svp::ClockMultiplier as SvpClockMultiplier;
use top_svp::Svp;
use top_time::Time;
use top_vdp::VideoCursor;

use super::{
    Board, MAIN_CONFIG, Md, MdIsland, SOUND_CONFIG, VDP_FAULT_SOURCE, board,
    chips::{self, Chips, TimingState},
    continuation_identity, initial_main,
    overclock::{self, MainClock, Overclock},
};
use crate::{
    Exec, RunOutcome, System,
    profile::{Hooks, Stage},
};

/// Per-machine options. IROM is supplied separately from the cartridge image.
#[derive(Clone, Copy, Debug, Default)]
pub struct MdOptions {
    /// HACK-0021; ignored for non-SVP cartridges and strict hardware mode.
    pub svp_clock_multiplier: SvpClockMultiplier,
    /// Execution rate of the 68000 in a native cartridge machine. Ignored in
    /// strict hardware mode and by the PBC, Mega CD and 32X compositions.
    pub main_clock: MainClock,
    pub strict_video: bool,
    /// Explicit registry selection used outside strict video.
    pub video_hacks: Option<VideoHacks>,
    /// Board wiring from explicit metadata or a verified revision profile.
    pub cartridge_board: Option<top_cart::Board>,
}

impl MdOptions {
    /// Registry defaults for an MD cartridge machine, including SVP.
    pub const DEFAULT_HACKS: VideoHacks = VideoHacks::DEFAULT
        .with(HackId::SvpCartridgeBoot, true)
        .with(HackId::XbandOffline, true);

    pub(super) const fn hacks(self) -> VideoHacks {
        if self.strict_video {
            VideoHacks::STRICT
        } else if let Some(hacks) = self.video_hacks {
            hacks.with(
                HackId::SvpClockMultiplier,
                !matches!(self.svp_clock_multiplier, SvpClockMultiplier::Hardware),
            )
        } else {
            Self::DEFAULT_HACKS.with(
                HackId::SvpClockMultiplier,
                !matches!(self.svp_clock_multiplier, SvpClockMultiplier::Hardware),
            )
        }
    }

    pub(super) const fn svp_clock(self) -> SvpClockMultiplier {
        if self.hacks().used(HackId::SvpClockMultiplier) {
            self.svp_clock_multiplier
        } else {
            SvpClockMultiplier::Hardware
        }
    }

    /// The rate the 68000 runs at under these options.
    #[must_use]
    pub const fn effective_main_clock(self) -> MainClock {
        if self.strict_video {
            MainClock::Stock
        } else {
            self.main_clock
        }
    }

    pub(super) const fn vdp_hacks(self) -> VideoHacks {
        self.hacks()
            .with(HackId::SvpCartridgeBoot, false)
            .with(HackId::XbandOffline, false)
            .with(HackId::SvpClockMultiplier, false)
            .with(HackId::PbcMode4SlotPhase, false)
            // Replaced by the model. A stored toggle selects nothing.
            .with(HackId::NativeMode4Timing, false)
    }

    pub(super) const fn pbc_vdp_hacks(self) -> VideoHacks {
        if self.strict_video || self.video_hacks.is_some() {
            self.hacks()
                .with(HackId::SvpCartridgeBoot, false)
                .with(HackId::XbandOffline, false)
                .with(HackId::SvpClockMultiplier, false)
                .with(HackId::NativeMode4Timing, false)
                .with(HackId::PbcMode4SlotPhase, false)
        } else {
            VideoHacks::PBC_DEFAULT
        }
    }

    pub(super) fn custom_hacks(self, pbc: bool) -> Option<VideoHacks> {
        // HACK-0006 is retired and was on by default. Ignore its switch and
        // encode it as on: Files with other custom toggles keep their fingerprint.
        if pbc {
            // HACK-0012 was replaced by the model and was on by default for
            // the converter. It selects nothing now, and is encoded as on for
            // the same reason.
            let video = self.pbc_vdp_hacks().with(HackId::OddSatWrite, false);
            return (!self.strict_video && video != VideoHacks::PBC_DEFAULT).then(|| {
                video
                    .with(HackId::OddSatWrite, true)
                    .with(HackId::PbcMode4SlotPhase, true)
            });
        }
        let video = self.vdp_hacks().with(HackId::OddSatWrite, false);
        // HACK-0013 used to be encoded as a deviation from its default. It is
        // always clear now, so Files with other custom toggles keep their v3
        // configuration fingerprint.
        (!self.strict_video && video != VideoHacks::DEFAULT)
            .then(|| video.with(HackId::OddSatWrite, true))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MdLoadError {
    State(StateError),
    Image(ImageError),
    Cartridge(CartError),
    /// The cartridge header does not determine the board, and no board
    /// profile was supplied. Names the declaration that needs one.
    NeedsBoardProfile(ProfileReason),
    /// An unavailable Mega CD Word RAM, oscillator or 32X timing profile.
    NeedsProfile,
    SvpIromMissing,
    SvpIrom,
    XbandModemImage,
    XbandGameBoard,
    MegaEverDrivePro(crate::ProLoadError),
}

impl From<crate::EditError<CartError>> for MdLoadError {
    fn from(error: crate::EditError<CartError>) -> Self {
        match error {
            crate::EditError::State(error) => Self::State(error),
            crate::EditError::Rejected(error) => Self::Cartridge(error),
        }
    }
}

impl From<SelectionError> for MdLoadError {
    fn from(error: SelectionError) -> Self {
        match error {
            SelectionError::NeedsProfile(reason) => Self::NeedsBoardProfile(reason),
            SelectionError::ImageTooLarge { bytes, capacity } => {
                Self::Cartridge(CartError::ImageTooLarge { bytes, capacity })
            }
        }
    }
}

/// The memory a host may look at between runs, by name. [`System::memory`]
/// lends each one read-only, as bytes in guest order, at the cut the
/// machine stands on. The names and their meaning are stable: the libretro
/// memory maps, the debugger and MCP are built on them. A new region is a
/// new variant, and an existing one never changes what it covers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MdMemoryRegion {
    /// The 64 KiB of 68000 work RAM. Offset 0 is the byte at `$FF0000`,
    /// the high byte of the first word. Imported with
    /// [`System::import_ram`]. On PBC this is the 8 KiB Z80 RAM
    /// at `$C000`, mirrored at `$E000`.
    WorkRam,
    /// The 8 KiB of Z80 RAM. Offset 0 is Z80 address `$0000`, which the
    /// 68000 sees at `$A00000`. Imported with [`System::import_ram`].
    SoundRam,
    /// The cartridge's persistent image, exactly the bytes of
    /// [`System::export_save`]: what a host keeps in the save file. For a
    /// flash cartridge that is its save span, not the whole chip. Absent
    /// when the cartridge keeps nothing. Imported whole with
    /// [`System::import_save`], never by page.
    SaveRam,
}

/// One page that [`System::import_ram`] replaced: where, and at which cut.
/// The machine's state came from outside at that cut, so the session
/// reports it to its integrity gate (ADR-0003 §2.5, ADR-0006 §1.6).
#[must_use]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RamImport {
    pub cut: Time,
    pub region: MdMemoryRegion,
    /// Index of the [`top_state::PAGE`]-sized page inside the region.
    pub page: usize,
}

/// Why [`System::import_ram`] refused. A refusal changes nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RamImportError {
    /// The region is not imported by page: it has its own import, or the
    /// machine has no such memory.
    UnexposedRegion,
    /// The region has no page with that index.
    InvalidPage,
    /// `bytes` is not exactly as long as that page of the region.
    InvalidLength,
    /// The machine is not at a canonical cut.
    Provisional,
}

/// Hardware-lint observations retained at a machine cut.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VideoObservations {
    /// Registry bitset with HACK-0001 in bit zero.
    pub hacks: u16,
    pub dma_source_hazard: Option<u64>,
    pub copy_cd4_clear: Option<u64>,
}

/// Hack firings in a published run, since its last reset edge if it had one.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct VideoHackFirings {
    pub reset: bool,
    /// Registry bitset with HACK-0001 in bit zero.
    pub hacks: u16,
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum ShCartOpen {
    SaveLane,
    Undriven,
}

/// The CPU island and the devices present in a cartridge Mega Drive.
pub struct MdMachine {
    pub(super) island: MdIsland<3>,
    pub(super) chips: Chips,
    config: MachineConfig,
}

impl crate::DiagnosticMachine for MdMachine {
    fn set_diagnostics(&mut self, enabled: bool) {
        self.chips.console.diagnostics.enable(enabled);
        if enabled {
            self.chips.console.diagnostic_vdp_mode();
        }
    }

    fn suspend_diagnostics(&mut self, suspended: bool) {
        self.chips.console.diagnostics.suspend(suspended);
    }

    fn drain_diagnostics(&mut self, sink: &mut dyn FnMut(crate::DiagnosticEvent)) -> u64 {
        if self.chips.console.diagnostics.enabled() {
            self.chips.console.diagnostic_vdp_mode();
            self.chips.console.diagnostics.changed(
                crate::diagnostics::Signal::Tmss,
                self.island.board.diagnostic_tmss(),
            );
            if let Some(sha1) = self
                .chips
                .slot
                .cart
                .native()
                .and_then(|cart| cart.board().missing_chip())
            {
                self.chips.console.diagnostics.changed(
                    crate::diagnostics::Signal::Media,
                    crate::DiagnosticEvent::MissingRom { sha1 },
                );
            }
        }
        self.chips.console.diagnostics.drain(sink)
    }
}

impl MdScalars {
    /// The scalars as a state hash compares them ([`TimingState::compared`]),
    /// for a composition that hashes them as one value.
    pub(crate) const fn compared(mut self) -> Self {
        self.timing = self.timing.compared();
        self
    }

    pub(crate) fn audio_edge(&self) -> u64 {
        self.timing.audio.at()
    }

    pub(crate) fn pcm_input_valid(
        &self,
        input: &top_audio::PcmInput,
        epoch: top_time::Epoch,
        config: &MachineConfig,
    ) -> bool {
        input.valid(
            epoch,
            top_audio::grid_tick(
                self.timing.audio.index().saturating_sub(1),
                chips::ticks_per_second(config.board.pal),
            ),
            self.timing
                .audio
                .next_tick(chips::ticks_per_second(config.board.pal)),
        )
    }
}

impl MdMachine {
    pub(crate) fn replace_output(&mut self, output: Option<MdOutput>) -> Option<MdOutput> {
        core::mem::replace(&mut self.chips.av.output, output)
    }

    pub(crate) fn stage_output(&mut self) {
        self.chips.av.output = Some(MdOutput::default());
    }
    pub(crate) fn publish_output<R>(
        &mut self,
        outcome: &RunOutcome<R>,
        video: &mut impl FrameSink,
        audio: &mut impl AudioSink,
    ) -> Option<MdOutput> {
        let out = self.chips.av.output.take();
        self.chips.av.video_hack_firings = VideoHackFirings::default();
        self.chips.av.x32_sought = false;
        if matches!(
            outcome,
            RunOutcome::Reached(_)
                | RunOutcome::Stopped { .. }
                | RunOutcome::DeviceStopped { .. }
                | RunOutcome::UnknownHardware { .. }
                | RunOutcome::MediaFault { .. }
        ) && let Some(out) = &out
        {
            self.chips.av.video_hack_firings = out.video_hack_firings;
            self.chips.av.x32_sought = out.x32_sought;
            let mut offset = 0;
            for &(span, count) in &out.spans {
                if let Some(palette) = &out.palette {
                    video.palette_span(&palette[offset..offset + count]);
                }
                video.span(span, &out.codes[offset..offset + count]);
                offset += count;
            }
            if !out.audio.is_empty() {
                audio.push(PcmBatch {
                    first: out.first,
                    rate: top_audio::RATE,
                    frames: &out.audio,
                });
            }
        }
        out
    }

    pub(crate) fn pcm_input(&self) -> top_audio::PcmInput {
        self.chips
            .av
            .pcm
            .map_or(top_audio::PcmInput::SILENT, |(input, _)| input)
    }
    pub(crate) fn restore_pcm(&mut self, input: top_audio::PcmInput, epoch: top_time::Epoch) {
        self.chips.av.pcm = Some((input, epoch));
    }
    pub(crate) fn change_pcm(&mut self, edge: u64, epoch: top_time::Epoch, held: [i16; 2]) {
        // Catch up all grid samples strictly before this exact CD instant,
        // just as the PWM input does before publishing a new level.
        let at = epoch.md_ceiling(edge);
        self.chips.sound_to((), at);
        if self.chips.av.cd_mix_mode != chips::CdMixMode::Immediate {
            self.change_pcm_deferred(edge, epoch, held);
            return;
        }
        self.chips
            .av
            .pcm
            .get_or_insert((top_audio::PcmInput::SILENT, epoch))
            .0
            .change(edge, epoch, held);
    }

    pub(crate) fn skip_silent_pcm(&mut self, edge: u64, epoch: top_time::Epoch) {
        if self.chips.av.cd_mix_mode != chips::CdMixMode::Immediate {
            self.skip_silent_pcm_deferred(edge, epoch);
            return;
        }
        self.chips
            .av
            .pcm
            .as_mut()
            .expect("CD PCM input")
            .0
            .skip_silent(edge, epoch);
    }

    pub(crate) fn cdda_input(&self) -> top_audio::PcmInput {
        self.chips
            .av
            .cdda
            .map_or(top_audio::PcmInput::SILENT, |(input, _)| input)
    }
    pub(crate) fn restore_cdda(&mut self, input: top_audio::PcmInput, epoch: top_time::Epoch) {
        debug_assert!(!matches!(
            self.chips.av.expansion,
            chips::Expansion::MegaSd(_)
        ));
        self.chips.av.cdda = Some((input, epoch));
    }
    pub(crate) fn change_cdda(&mut self, edge: u64, epoch: top_time::Epoch, held: [i16; 2]) {
        let at = epoch.md_ceiling(edge);
        // On an exact MD/drive tie the composition may already have closed
        // that grid tick and advanced the FM/PSG cursor one MD tick. Do not
        // rewind it; the expansion input still receives the exact drive edge
        // and checks its own interval ordering below.
        if at > self.chips.console.timing.audio.at() {
            self.chips.sound_to((), at);
        }
        self.chips.av.change_cdda(edge, epoch, held);
    }

    pub(crate) fn set_defer_cd_mix(&mut self, defer: bool) {
        if self.chips.av.cd_mix_mode == chips::CdMixMode::Combined {
            return;
        }
        self.chips.av.cd_mix_mode = if defer {
            chips::CdMixMode::Deferred
        } else {
            chips::CdMixMode::Immediate
        };
    }

    pub(crate) fn change_pcm_deferred(
        &mut self,
        edge: u64,
        epoch: top_time::Epoch,
        held: [i16; 2],
    ) {
        self.chips.av.change_pcm(edge, epoch, held);
    }

    pub(crate) fn skip_silent_pcm_deferred(&mut self, edge: u64, epoch: top_time::Epoch) {
        self.chips.av.skip_silent_pcm(edge, epoch);
    }

    pub(crate) fn change_cdda_deferred(
        &mut self,
        edge: u64,
        epoch: top_time::Epoch,
        held: [i16; 2],
    ) {
        self.chips.av.change_cdda(edge, epoch, held);
    }

    /// Replace the silent CD-DA slot on a PAC. Each edge closes the
    /// preceding level up to its exact oscillator phase. A coincident grid
    /// sample therefore still sees the old area.
    pub(crate) fn join_ld_audio(
        &mut self,
        inputs: &mut [top_audio::PcmInput; 2],
        drive: top_time::Epoch,
        changes: impl Iterator<Item = (u64, top_time::Epoch, crate::mld::Levels)>,
    ) {
        self.chips.av.join_ld(inputs, drive, changes);
    }

    /// Complete the staged frames strictly before the MD sound cursor.
    /// In 32X CD, call only after both CD clocks and the X producer have
    /// settled through that cursor. Exact may do this at each settled edge.
    pub(crate) fn flush_cd_audio(&mut self, hooks: impl Hooks) {
        let _mix = hooks.scope(Stage::Mix);
        let pal = self.config().board.pal;
        let through = self.chips.console.timing.audio.at();
        self.chips.av.flush(through, pal);
    }

    /// Select combined audio at power-on when the driver can flush each
    /// joint CD/32X cut.
    pub(crate) fn enable_cd_pwm_mix(&mut self) {
        debug_assert_eq!(self.chips.console.timing.audio.at(), 0);
        debug_assert!(self.chips.av.pcm.is_some() && self.chips.av.cdda.is_some());
        self.chips.av.cd_mix_mode = chips::CdMixMode::Combined;
        self.restore_pwm(None);
    }

    pub(crate) fn pwm_integration(&self) -> Option<crate::x32::pwm::Integration> {
        match self.chips.av.expansion {
            chips::Expansion::Pwm(pwm) => Some(pwm),
            _ => None,
        }
    }
    pub(crate) fn restore_pwm(&mut self, state: Option<crate::x32::pwm::Integration>) {
        debug_assert!(!matches!(
            self.chips.av.expansion,
            chips::Expansion::MegaSd(_)
        ));
        self.chips.av.expansion = if self.chips.av.cd_mix_mode == chips::CdMixMode::Combined {
            chips::Expansion::Pwm(state.unwrap_or_default())
        } else {
            state.map_or(chips::Expansion::Cdda, chips::Expansion::Pwm)
        };
    }
    pub(crate) fn pwm_configure(
        &mut self,
        at: u64,
        period: u16,
        source: [i16; 2],
        next: Option<u64>,
    ) {
        if self.chips.av.cd_mix_mode == chips::CdMixMode::Combined {
            crate::x32::cooperative::Host::pwm_config(&mut self.chips, at, period, source, next);
            return;
        }
        let pal = self.config().board.pal;
        self.pwm_audio(at).configure(at, period, source, next, pal);
    }
    pub(crate) fn pwm_frame(&mut self, at: u64, period: u16, source: [i16; 2]) {
        if self.chips.av.cd_mix_mode == chips::CdMixMode::Combined {
            crate::x32::cooperative::Host::pwm_sample(&mut self.chips, at, period, source);
            return;
        }
        let pal = self.config().board.pal;
        self.pwm_audio(at).frame(at, period, source, pal);
    }
    fn pwm_audio(&mut self, at: u64) -> &mut crate::x32::pwm::Integration {
        self.chips.pwm_audio(at)
    }
}

#[cfg(test)]
impl MdMachine {
    pub(crate) fn defer_dma_reissue(&mut self, to: u64) {
        use super::scheduler::Devices;
        assert_eq!(self.cart_cycle().unwrap().req().master, chips::DMA);
        self.chips.skip(usize::from(chips::DMA), to);
    }

    pub(crate) fn vdp_dma_holds_main(&self) -> bool {
        self.chips.console.timing.dma_holds_bus()
    }

    pub(crate) fn dma_ready_marker(&self) -> Option<u64> {
        self.island.board.state.open_ready[usize::from(chips::DMA)]
    }

    pub(crate) fn system_reset_asserted(&self) -> bool {
        self.island.board.state.reset[0].level != 0
    }
    pub(crate) fn queue_reset_for_test(&mut self, at: u64, asserted: bool) {
        self.island.board.state.queue_reset(at, asserted).unwrap();
    }
}

impl MdMachine {
    pub(crate) fn census_reset_deadline(&self) -> u64 {
        self.island
            .board
            .state
            .host
            .iter()
            .filter(|event| event.input.is_none())
            .map(|event| event.at)
            .min()
            .unwrap_or(u64::MAX)
    }

    pub(crate) fn queue_button(
        &mut self,
        at: u64,
        asserted: bool,
    ) -> Result<(), crate::SubmitError> {
        self.island.board.state.queue_reset(at, asserted)
    }
    pub(crate) fn drive_system_reset(&mut self, at: u64, asserted: bool) {
        use super::scheduler::Devices;
        self.island.board.host_reset(board::HostChange {
            at,
            asserted,
            input: None,
        });
        if asserted {
            self.chips.host_reset(at);
        }
    }
}

// The complete M owner includes the CPU island, DMA route and devices.
const _: () = {
    const fn assert_send<T: Send>() {}
    assert_send::<MdMachine>();
};

/// The cartridge to fit on the edge of the one in the console slot.
enum Fitted {
    None,
    XbandGame(Image),
    LockOnTop(Image),
}

#[derive(Clone)]
#[expect(
    clippy::large_enum_variant,
    reason = "one value per machine configuration; a box would only add an indirection"
)]
enum MediaConfig {
    Native {
        cart: top_cart::CartConfig,
        /// The cartridge on the edge of `cart`: an XBAND game or a lock-on top.
        xband_game: Option<Arc<top_cart::CartConfig>>,
        file: Arc<file::Configuration>,
    },
    Pbc {
        cart: top_cart::sms::Board,
        file: Arc<file::Configuration>,
    },
}

#[derive(Clone)]
pub struct MachineConfig {
    board: Board,
    media: MediaConfig,
    svp: Option<top_svp::Config>,
    options: MdOptions,
    disk_present: bool,
    megasd_pcm: bool,
}

impl MachineConfig {
    const fn is_pbc(&self) -> bool {
        matches!(self.media, MediaConfig::Pbc { .. })
    }
}

// Optional chunk decoding needs a seed. Keep the wire seed in the
// composition so the SVP's bound chip state keeps an explicit power-on API.
#[derive(Clone, Copy)]
struct SvpImage(top_svp::Scalars);

impl Default for SvpImage {
    fn default() -> Self {
        Self(Svp::scalar_seed(0))
    }
}

impl Pod for SvpImage {
    const WIRE_LEN: usize = top_svp::Scalars::WIRE_LEN;

    fn put<W: Put>(&self, w: &mut W) {
        self.0.put(w);
    }
    fn get<R: Get>(&mut self, r: &mut R) -> Result<(), StateError> {
        self.0.get(r)
    }
    fn describe<W: Put>(w: &mut W) {
        top_svp::Scalars::describe(w);
    }
}

#[derive(Clone, Copy)]
struct XbandGameImage(top_cart::CartScalars);

impl Default for XbandGameImage {
    fn default() -> Self {
        Self(top_cart::CartScalars::power_on())
    }
}

impl Pod for XbandGameImage {
    const WIRE_LEN: usize = top_cart::CartScalars::WIRE_LEN;

    fn put<W: Put>(&self, w: &mut W) {
        self.0.put(w);
    }
    fn get<R: Get>(&mut self, r: &mut R) -> Result<(), StateError> {
        self.0.get(r)
    }
    fn describe<W: Put>(w: &mut W) {
        top_cart::CartScalars::describe(w);
    }
}

#[derive(Clone, Copy)]
pub struct MdScalars {
    island: board::IslandScalars<3>,
    timing: TimingState,
    cart: top_cart::CartScalars,
    io: top_io::IoState,
    vdp: top_vdp::PortScalars,
    fm: top_opn2::Opn2State,
    psg: top_psg::PsgState,
    svp: Option<SvpImage>,
    xband_game: Option<XbandGameImage>,
    expansion_audio: chips::ExpansionAudio,
}

// The PAC routes its own two disc stems and has no CD-DA filter. Keep
// its original positional prefix and the full codec in the same field order.
macro_rules! md_scalar_codec {
    ($($id:literal => $field:ident: $ty:ty),+ $(,)?) => {
        pod_struct!(MdScalars {
            $($id => $field: $ty,)+
            10 => expansion_audio: chips::ExpansionAudio,
        });
        impl MdScalars {
            pub(crate) const PAC_LEN: usize = 0 $(+ <$ty as Pod>::WIRE_LEN)+;

            pub(crate) fn put_pac<W: Put>(&self, w: &mut W) {
                $(self.$field.put(w);)+
            }

            pub(crate) fn get_pac<R: Get>(&mut self, r: &mut R) -> Result<(), StateError> {
                $(self.$field.get(r)?;)+
                self.expansion_audio = chips::ExpansionAudio::SILENT;
                Ok(())
            }
        }
    };
}

md_scalar_codec! {
    1 => island: board::IslandScalars<3>, 2 => timing: TimingState,
    3 => cart: top_cart::CartScalars, 4 => io: top_io::IoState, 5 => vdp: top_vdp::PortScalars,
    6 => fm: top_opn2::Opn2State, 7 => psg: top_psg::PsgState, 8 => svp: Option<SvpImage>,
    9 => xband_game: Option<XbandGameImage>,
}

fn cart_cycle(state: &super::board::Scalars<3>) -> Option<top_bus::Transaction> {
    state
        .transactions
        .iter()
        .enumerate()
        .find_map(|(slot, record)| {
            (record.phase() == top_bus::RecordPhase::Granted
                && state.route(slot).target == super::decode::Target::Cartridge)
                .then_some(*record)
        })
}

impl MdScalars {
    /// Save a pending read of the Mega CD boot ROM under one target. The line
    /// slices route it as linear ROM and the serial path as an undriven slot,
    /// but the boot ROM answers both, with the same timing.
    pub(crate) fn settle_cd_boot_rom(&mut self, boot: crate::mcd::Boot) {
        use super::{decode::Target, scheduler::ExpansionRoute};
        use crate::x32::decode::{MdSelect, cd_select};
        let board = &mut self.island.board;
        for i in 0..board.transactions.len() {
            let record = &board.transactions[i];
            let route = board.route(i);
            if matches!(
                record.phase(),
                top_bus::RecordPhase::Granted | top_bus::RecordPhase::Effected
            ) && route.target == Target::Cartridge
                && route
                    .expansion_address(record.req())
                    .is_some_and(|address| cd_select(boot, address) == MdSelect::CdBios)
            {
                board.rename_target(i, Target::Float);
            }
        }
    }

    pub(crate) fn valid_pwm_audio(
        &self,
        pwm: &crate::x32::pwm::Integration,
        config: &MachineConfig,
    ) -> bool {
        let grid = top_audio::grid_tick(
            self.timing.audio.index().saturating_sub(1),
            chips::ticks_per_second(config.board.pal),
        );
        pwm.valid(grid, self.timing.audio.at())
    }
    #[cfg(test)]
    pub(crate) fn with_pregrant_cpu(mut self, before: &Self) -> Self {
        self.island.main = before.island.main;
        self
    }

    #[cfg(test)]
    pub(crate) fn with_pregrant_reservation(mut self, before: &Self) -> Self {
        self.island.board.reservations[0] = before.island.board.reservations[0];
        self
    }

    pub(crate) fn cart_cycle(&self) -> Option<top_bus::Transaction> {
        cart_cycle(&self.island.board)
    }

    pub(crate) fn sound_holds_cart_through(&self, end: u64, cut: u64) -> bool {
        let board = &self.island.board;
        let effect = cart_cycle(board)
            .and_then(|r| r.pending_effect())
            .or(self.island.sound.retained_effect());
        board.reservations[1].holds_through(super::SOUND, end)
            && effect
                .filter(|&effect| effect >= cut)
                .is_none_or(|effect| board.reservations[0].holds_through(super::SOUND, effect))
    }

    pub(crate) fn pending_cd_crossing(&self, i: usize, boot: crate::mcd::Boot) -> bool {
        use super::scheduler::ExpansionRoute;
        let board = &self.island.board;
        let route = board.route(i);
        let record = &board.transactions[i];
        record.phase() == top_bus::RecordPhase::Granted
            && route.target == super::decode::Target::Float
            && route
                .expansion_address(record.req())
                .is_some_and(|address| boot.selects(address))
    }

    pub(crate) fn matches_cd(
        &self,
        i: usize,
        address: u32,
        external: &top_bus::Transaction,
        boot: crate::mcd::Boot,
    ) -> bool {
        let board = &self.island.board;
        let local = &board.transactions[i];
        let route = board.route(i);
        if !self.pending_cd_crossing(i, boot) {
            return address == 0 && external.phase() == top_bus::RecordPhase::Idle;
        }
        external.phase() == top_bus::RecordPhase::Granted
            && external.target() == 0
            && external.req() == local.req()
            && external.timing() == local.timing()
            && external.charged() == local.charged()
            && address == route.address
    }

    fn pending_float(&self, i: usize) -> Option<(&top_bus::CycleReq, u32)> {
        let board = &self.island.board;
        let route = board.route(i);
        let record = &board.transactions[i];
        (record.phase() == top_bus::RecordPhase::Granted
            && route.target == super::decode::Target::Float)
            .then_some((record.req(), route.address))
    }

    pub(crate) fn pending_tagged_comm(&self, i: usize, enabled: bool, tagged: bool) -> bool {
        self.pending_float(i).is_some_and(|(req, address)| {
            if i == 0 {
                crate::x32::map::md_crosses(enabled, req)
            } else {
                // A non-68000 crossing can outlive ADEN. The tag records its owner.
                tagged && crate::x32::md_non_main_read_port(address) && !req.kind.is_write()
            }
        })
    }

    pub(crate) fn matches_comm(&self, external: &top_bus::Transaction, enabled: bool) -> bool {
        self.matches_tagged_comm(external, |i| {
            self.pending_float(i).is_some_and(|(req, address)| {
                (i == 0 && crate::x32::map::md_crosses(enabled, req))
                    || (enabled
                        && crate::x32::md_non_main_read_port(address)
                        && !req.kind.is_write())
            })
        })
    }

    pub(crate) fn matches_tagged_comm(
        &self,
        external: &top_bus::Transaction,
        mut selected: impl FnMut(usize) -> bool,
    ) -> bool {
        if !external.is_valid() {
            return false;
        }
        let board = &self.island.board;
        let mut pending = board
            .transactions
            .iter()
            .enumerate()
            .filter(|(i, _)| selected(*i));
        let Some((i, local)) = pending.next() else {
            return external.phase() == top_bus::RecordPhase::Idle;
        };
        let address = board.route(i).address;
        let timing = external.timing();
        let video = crate::x32::video::selects(address, false);
        if i != 0 {
            return pending.next().is_none()
                && crate::x32::md_non_main_read_port(address)
                && external.phase() == top_bus::RecordPhase::Granted
                && external.target()
                    == crate::x32::video::storage(address, false)
                        .unwrap_or(crate::Storage::X32AdapterControl)
                        as u16
                && local.req() == external.req()
                && external.charged() == local.charged()
                && external.timing() == local.timing();
        }
        let earliest = timing
            .grant
            .saturating_add(u64::from(external.charged()) * u64::from(top_time::M68000_TICKS));
        pending.next().is_none()
            && external.phase() == top_bus::RecordPhase::Granted
            && !external.is_abandoned()
            && external.target()
                == if crate::x32::md_stream_port(local.req())
                    || crate::x32::map::ren_read(local.req())
                {
                    crate::x32::video::storage(local.req().addr, false)
                        .unwrap_or(crate::Storage::X32AdapterControl)
                } else {
                    crate::Storage::X32Comm
                } as u16
            && local.req() == external.req()
            && external.charged() == crate::x32::video::md_clocks(external.req())
            && if video {
                timing.end.is_none_or(|end| {
                    end >= earliest && end % u64::from(top_time::M68000_TICKS) == 0
                })
            } else {
                timing.end == Some(earliest)
            }
            && timing.effect == timing.end
            && local.timing() == timing
            && timing
                .end
                .map_or(video && board.reservations[0].holds_open(0), |e| {
                    board.reservations[0].holds_through(0, e)
                })
            && self.island.main.active_grant()
                == Some((external.req().seq, timing.grant, timing.effect))
    }
}
fn svp_chip(
    selected: bool,
    rom: &[u8],
    irom: &[u8],
    options: MdOptions,
) -> Result<Option<Svp<'static>>, MdLoadError> {
    if !selected {
        return if irom.is_empty() {
            Ok(None)
        } else {
            Err(MdLoadError::SvpIrom)
        };
    }
    let config = top_svp::Config {
        clock_multiplier: options.svp_clock(),
        ..top_svp::Config::BASELINE
    };
    let chip = if irom.is_empty() {
        if !options.hacks().used(HackId::SvpCartridgeBoot) {
            return Err(MdLoadError::SvpIromMissing);
        }
        Svp::without_irom(config, rom.into(), chips::SVP_PATH, 0)
    } else {
        let irom = irom.try_into().map_err(|_| MdLoadError::SvpIrom)?;
        Svp::owned(config, rom.into(), irom, chips::SVP_PATH, 0)
    };
    Ok(Some(chip))
}

impl MdMachine {
    pub(crate) fn build(
        board: Board,
        image: Image,
        tmss_rom: Box<[u8]>,
        irom: &[u8],
        options: MdOptions,
    ) -> Result<(Self, [u8; 16]), MdLoadError> {
        Self::build_with_attachment(board, image, tmss_rom, irom, options, false)
    }

    pub(crate) fn build_with_attachment(
        board: Board,
        image: Image,
        tmss_rom: Box<[u8]>,
        irom: &[u8],
        options: MdOptions,
        disk_present: bool,
    ) -> Result<(Self, [u8; 16]), MdLoadError> {
        Self::build_configured(
            board,
            image,
            tmss_rom,
            irom,
            options,
            disk_present,
            Fitted::None,
        )
    }

    fn build_configured(
        board: Board,
        image: Image,
        tmss_rom: Box<[u8]>,
        irom: &[u8],
        options: MdOptions,
        disk_present: bool,
        fitted: Fitted,
    ) -> Result<(Self, [u8; 16]), MdLoadError> {
        board.validate(&tmss_rom).map_err(MdLoadError::State)?;
        super::effects::validate(Some(<Chips as super::scheduler::Devices<3>>::extra_route))
            .map_err(|_| MdLoadError::State(StateError::InvalidScalar))?;
        let ms = cartridge_ticks_per_ms(board.pal);
        let xband = matches!(fitted, Fitted::XbandGame(_));
        let cart_board =
            top_cart::Board::select_explained(&image, ms, options.cartridge_board, None).map_err(
                |error| {
                    if xband {
                        MdLoadError::XbandModemImage
                    } else {
                        error.into()
                    }
                },
            )?;
        if xband && cart_board.mapper != top_cart::Mapper::Xband {
            return Err(MdLoadError::XbandModemImage);
        }
        let svp_board = cart_board.mapper == top_cart::Mapper::Svp;
        let svp = svp_chip(svp_board, image.bytes(), irom, options)?;
        let svp_config = svp.as_ref().map(|chip| *chip.config());
        let mut identity = [0; 16];
        identity[..8].copy_from_slice(&xxh64(0, image.bytes()).to_le_bytes());
        let profile = cart_board.fingerprint(board.fingerprint(&tmss_rom));
        let profile = xxh64(
            profile,
            &[u8::from(options.strict_video), u8::from(svp_board)],
        );
        let profile = options.custom_hacks(false).map_or(profile, |hacks| {
            xxh64(profile, &hacks.legacy_bits().to_be_bytes())
        });
        let profile = svp_config
            .filter(|config| config.clock_multiplier != SvpClockMultiplier::Hardware)
            .map_or(profile, |config| {
                xxh64(profile, &[config.clock_multiplier as u8])
            });
        let profile = options.effective_main_clock().fingerprint(profile);
        // HACK-0010 boot model: replays from the older direct entry differ.
        let profile = svp_config
            .filter(|config| config.cartridge_boot)
            .map_or(profile, |_| xxh64(profile, b"svp-documented-boot/1"));
        identity[8..].copy_from_slice(&xxh64(profile, irom).to_le_bytes());
        let mut file =
            file::Configuration::new(board, cart_board, options, image.bytes(), &tmss_rom, irom);
        let cart = match fitted {
            Fitted::XbandGame(game) => {
                let game_board = top_cart::Board::select_explained(&game, ms, None, None)
                    .map_err(|_| MdLoadError::XbandGameBoard)?;
                let offline = options.hacks().used(HackId::XbandOffline);
                file.add_xband_game(game_board, game.bytes(), offline);
                identity = file.fitted_fingerprint();
                Cartridge::new_xband(
                    image,
                    cart_board,
                    game,
                    game_board,
                    offline,
                    chips::CART_PATH,
                )
                .map_err(|_| MdLoadError::XbandGameBoard)?
            }
            Fitted::LockOnTop(top) => {
                let top_board = top_cart::Board::select_explained(&top, ms, None, None)?;
                file.add_lock_on_top(top_board, top.bytes());
                identity = file.fitted_fingerprint();
                Cartridge::new_lock_on(image, cart_board, top, top_board, chips::CART_PATH)
                    .map_err(MdLoadError::Cartridge)?
            }
            Fitted::None => Cartridge::new(image, cart_board, chips::CART_PATH)
                .map_err(MdLoadError::Cartridge)?,
        };
        let cart_config = *cart.config();
        let xband_game = cart.unit_config(SlotPath::THROUGH).map(Arc::new);
        let mut island = MdIsland {
            scheduling: super::scheduler::Scheduling::default(),
            main: top_m68000::M68000::power_on(MAIN_CONFIG, initial_main(), 0),
            sound: top_z80::Z80::power_on(SOUND_CONFIG, 0),
            board: board::BoardState::new(board, Box::new([]), tmss_rom, &chips::RECEIVERS),
        };
        island.board.svp = svp_board;
        island.board.overclock = Overclock::new(options.effective_main_clock());
        island.board.state.mode[usize::from(chips::DMA)] = super::scheduler::Mode::Dormant;
        let machine = Self {
            island,
            chips: Chips::new(board, Media::Native(cart), svp, options, disk_present),
            config: MachineConfig {
                board,
                media: MediaConfig::Native {
                    cart: cart_config,
                    xband_game,
                    file: Arc::new(file),
                },
                svp: svp_config,
                options,
                disk_present,
                megasd_pcm: false,
            },
        };
        Ok((machine, identity))
    }

    pub(crate) fn content_hash(&self) -> [u8; 32] {
        self.config.file().content_hash()
    }

    pub(crate) fn mounted_media(&self) -> alloc::vec::Vec<MdMedium> {
        self.config.file().mounted_media()
    }

    pub(crate) fn md_board(&self) -> Board {
        self.config.board
    }

    pub(crate) fn cartridge_board(&self) -> Result<top_cart::Board, CartError> {
        self.chips
            .slot
            .cart
            .native()
            .map(Cartridge::board)
            .ok_or(CartError::NoNativeInterface)
    }

    pub(crate) fn md_options(&self) -> MdOptions {
        self.config.options
    }

    pub(crate) fn work_ram(&self) -> &[u8] {
        self.island.board.work.bytes()
    }

    pub(crate) fn sound_ram(&self) -> &[u8] {
        self.island.board.sound.bytes()
    }

    /// Install the session's enabled cheat patches on the native
    /// cartridge's ROM read path. A PBC (Master System) cartridge has
    /// no native interface here and keeps the stock path.
    /// Returns false when there is no native cartridge to patch
    /// (a Power Base Converter game, a disc-only boot). On an SVP
    /// board the SVP drives the ROM window itself; the chip bus applies
    /// the same patches to those edge reads (`chips::slot::svp_cheat`).
    pub fn set_cheats(&mut self, patches: &top_cheats::Patches) -> bool {
        let Some(cart) = self
            .chips
            .slot
            .cart
            .native_mut()
            .filter(|cart| !cart.debug_rom().is_empty())
        else {
            return false;
        };
        let was_patched = cart.rom_patched();
        cart.set_cheats(patches.clone());
        if was_patched != cart.rom_patched() {
            self.island.scheduling.invalidate_decode();
        }
        true
    }

    /// The RAM pages one field of cheat RAM writes would change, as
    /// (block, page, new page bytes) for the caller's page-import
    /// barrier. Work RAM answers at `0xFF0000..0x1000000` and sound
    /// RAM at `0xA00000..0xA02000`; writes elsewhere change nothing.
    pub(crate) fn cheat_ram_pages(
        &self,
        patches: &top_cheats::Patches,
    ) -> alloc::vec::Vec<(top_state::MemId, usize, alloc::vec::Vec<u8>)> {
        struct Region<'a> {
            base: u32,
            bytes: &'a mut [u8],
        }
        impl top_cheats::Memory for Region<'_> {
            fn write_byte(&mut self, address: u32, value: u8) {
                if let Some(offset) = address.checked_sub(self.base)
                    && let Some(byte) = self.bytes.get_mut(offset as usize)
                {
                    *byte = value;
                }
            }

            fn write_word(&mut self, address: u32, bytes: [u8; 2]) {
                // Whole word or nothing: a word at the region's last
                // byte must not half-apply.
                if let Some(offset) = address
                    .checked_sub(self.base)
                    .and_then(|offset| usize::try_from(offset).ok())
                    && let Some(slot) = self.bytes.get_mut(offset..offset + 2)
                {
                    slot.copy_from_slice(&bytes);
                }
            }
        }
        let mut changed = alloc::vec::Vec::new();
        if patches.ram_is_empty() || self.config.is_pbc() {
            return changed;
        }
        for (id, base, current) in [
            (self.island.board.work.id(), 0x00FF_0000, self.work_ram()),
            (self.island.board.sound.id(), 0x00A0_0000, self.sound_ram()),
        ] {
            let mut copy = current.to_vec();
            top_cheats::apply_ram(
                top_cheats::System::MegaDrive,
                patches,
                &mut Region {
                    base,
                    bytes: &mut copy,
                },
            );
            for (page, (new, old)) in copy
                .chunks(top_state::PAGE)
                .zip(current.chunks(top_state::PAGE))
                .enumerate()
            {
                if new != old {
                    changed.push((id, page, new.to_vec()));
                }
            }
        }
        changed
    }

    pub(crate) fn main_registers(&self) -> top_m68000::Registers {
        self.island.main.registers()
    }

    pub(crate) fn sound_registers(&self) -> top_z80::Registers {
        self.island.sound.state().regs
    }

    pub(crate) fn export_save(&self) -> Result<&[u8], CartError> {
        if let Some(pro) = self.pro() {
            return Ok(pro.battery());
        }
        match &self.chips.slot.cart {
            Media::Native(cart) => Ok(cart.export_save()),
            Media::Pbc(media) => media
                .cart
                .battery_save()
                .map(|save| save.bytes)
                .ok_or(CartError::NoNativeInterface),
        }
    }

    pub(crate) fn import_save(&mut self, bytes: &[u8]) -> Result<(), CartError> {
        if let Some(pro) = self.pro_mut() {
            return pro.import_battery(bytes);
        }
        match &mut self.chips.slot.cart {
            Media::Native(cart) => cart.import_save(bytes),
            Media::Pbc(media) => {
                let ram = media.cart.sram_mut().ok_or(CartError::NoNativeInterface)?;
                if bytes.len() != ram.len() {
                    return Err(CartError::SaveLength);
                }
                assert!(ram.write(0, bytes));
                Ok(())
            }
        }
    }

    pub(crate) fn set_audio_mix(&mut self, mut mix: top_audio::MdAudioMix) {
        if self.config.is_pbc() {
            mix.fm_enabled = 0;
        }
        let prior = self.chips.console.mix;
        if prior.fm_enabled != mix.fm_enabled || prior.psg_enabled != mix.psg_enabled {
            // A different audible sum must seed its own history, including
            // transitions between two nonempty sets of muted channels.
            self.chips.av.audible_filter.unseed();
        }
        self.chips.console.mix = mix;
    }

    pub(crate) const fn audio_projection(&self) -> top_audio::MdProjection {
        self.chips.console.timing.projection()
    }

    pub(crate) const fn board_filter(&self) -> top_audio::MdBoardFilter {
        self.chips.console.timing.board_filter()
    }

    pub(crate) fn set_board_filter(&mut self, board: top_audio::MdBoardFilter) {
        self.chips.console.timing.set_board_filter(board);
        // A board change also invalidates the muted sum, even if the
        // listener switches back before the next sample.
        self.chips.av.audible_filter.select(board);
    }

    pub(crate) fn audio_position(&self) -> u64 {
        self.chips.console.timing.audio.index()
    }

    pub(crate) fn predict_field_at(&self, edge: u64) -> Option<FieldInterval> {
        let next_dot = self.chips.console.timing.next_dot;
        if self.chips.console.vdp.pbc_fixed_raster() {
            return self.chips.console.vdp.predict_pbc_field(edge, next_dot);
        }
        self.chips
            .console
            .next_raster()
            .predict_field(edge, next_dot)
    }

    pub(crate) fn field_info_at(
        &self,
        index: u64,
        interval: FieldInterval,
    ) -> crate::av::FieldInfo {
        let cursor = VideoCursor {
            next_dot: self.chips.console.timing.next_dot,
        };
        if self.chips.console.vdp.pbc_fixed_raster() {
            return self
                .chips
                .console
                .vdp
                .pbc_field_info(interval, index, cursor);
        }
        interval.info(index, &self.chips.console.next_raster(), cursor)
    }

    pub(crate) fn video_field_rows_at(&self, parity: crate::av::Parity) -> (u16, u16) {
        if self.chips.console.vdp.pbc_fixed_raster() {
            return self.chips.console.vdp.pbc_field_rows();
        }
        self.chips.console.vdp.raster().field_rows(parity)
    }

    pub(crate) fn video_columns_at(&self) -> u8 {
        if self.chips.console.vdp.pbc_fixed_raster() {
            return 32;
        }
        match self.chips.console.vdp.raster().width() {
            top_vdp::Width::H32 => 32,
            top_vdp::Width::H40 => 40,
        }
    }

    pub(crate) fn video_active_area_at(&self) -> (core::ops::Range<u16>, u16) {
        self.chips.console.vdp.active_area()
    }

    pub(crate) fn take_guest_diagnostics(
        &mut self,
        cut: u64,
    ) -> alloc::vec::Vec<top_bus::guest::GuestDiagnostic> {
        self.chips.console.guest.take(cut)
    }

    /// A run starts at `from`: discard observations a restore made stale.
    pub(crate) fn settle_guest_diagnostics(&mut self, from: u64) {
        self.chips.console.guest.settle(from);
    }

    pub(crate) fn set_guest_diagnostics(&mut self, enabled: bool) {
        self.chips.console.guest.set_enabled(enabled);
    }

    pub(crate) fn take_video_hack_firings_at(&mut self) -> VideoHackFirings {
        core::mem::take(&mut self.chips.av.video_hack_firings)
    }

    /// Whether the 68000 looked for a 32X that is not there: it read the
    /// identification in the last run, or it waits now on the adapter control
    /// register, which nothing acknowledges.
    pub(crate) fn take_x32_sought(&mut self) -> bool {
        let board = &self.island.board.state;
        let main = usize::from(super::MAIN);
        let route = board.route(main);
        let waits = board.transactions[main].phase() == top_bus::RecordPhase::Granted
            && route.target == super::decode::Target::Open
            && matches!(route.address, 0xa1_5100..=0xa1_5101);
        core::mem::take(&mut self.chips.av.x32_sought) || waits
    }

    pub(crate) fn video_hacks_at(&self) -> VideoHacks {
        self.chips.console.video_hacks.with(
            HackId::SvpClockMultiplier,
            self.chips
                .slot
                .svp
                .as_ref()
                .is_some_and(|svp| svp.config().clock_multiplier != SvpClockMultiplier::Hardware),
        )
    }

    pub(crate) fn inspect_svp(&self) -> Option<top_svp::Inspection<'_>> {
        self.chips.slot.svp.as_ref().map(Svp::inspect)
    }

    pub(crate) fn using_svp_cartridge_boot_at(&self) -> bool {
        self.chips
            .slot
            .svp
            .as_ref()
            .is_some_and(Svp::using_cartridge_boot)
    }

    pub(crate) fn multitap_bus_at(&self, edge: u64) -> (bool, usize) {
        let host = &self.island.board.state.host;
        let mut ea = self.chips.console.io.ea_connected();
        for change in host.iter().take_while(|e| e.at <= edge) {
            if let Some(input) = change.input
                && let Ok(top_io::Event::EaAttach { sockets, .. }) = input.record.event()
            {
                ea = sockets.is_some();
            }
        }
        (
            ea,
            host.len() - host.partition_point(|event| event.at != u64::MAX),
        )
    }

    pub(crate) fn accessory_at(&self, port: top_io::PortId, edge: u64) -> top_io::Accessory {
        let mut kind = self.chips.console.io.accessory(port);
        for change in self
            .island
            .board
            .state
            .host
            .iter()
            .take_while(|e| e.at <= edge)
        {
            if let Some(input) = change.input.filter(|input| input.port == port)
                && let Ok(top_io::Event::Attach(a)) = input.record.event()
            {
                kind = a.kind;
            }
        }
        kind
    }

    pub(crate) fn keyboard_capacity_at(&self, port: top_io::PortId, edge: u64) -> usize {
        let mut slots = self.chips.console.io.keyboard_capacity(port);
        for change in self
            .island
            .board
            .state
            .host
            .iter()
            .take_while(|e| e.at <= edge)
        {
            if let Some(input) = change.input.filter(|input| input.port == port) {
                match input.record.event() {
                    Ok(top_io::Event::Attach(a)) => {
                        slots = a.kind.initial_keyboard_capacity();
                    }
                    Ok(
                        top_io::Event::SaturnKey { .. }
                        | top_io::Event::Ps2Byte(_)
                        | top_io::Event::XbandKey(_),
                    ) => {
                        slots = slots.saturating_sub(1);
                    }
                    _ => {}
                }
            }
        }
        // A single host keyboard can feed both ports in the same field.
        let host_slots = self
            .island
            .board
            .state
            .host
            .iter()
            .filter(|event| event.at == u64::MAX)
            .count()
            / 2;
        slots.min(host_slots)
    }

    pub(crate) fn pad_buttons_at(&self, port: top_io::PortId, edge: u64) -> Option<u16> {
        let mut held = self.chips.console.io.pad_buttons(port);
        for change in self
            .island
            .board
            .state
            .host
            .iter()
            .take_while(|e| e.at <= edge)
        {
            if let Some(input) = change.input.filter(|input| input.port == port) {
                match input.record.event() {
                    Ok(top_io::Event::Attach(a)) => held = a.kind.is_pad().then_some(a.held),
                    Ok(top_io::Event::Pad(buttons)) if held.is_some() => held = Some(buttons),
                    _ => {}
                }
            }
        }
        held
    }

    pub(crate) fn begin_output(&mut self, output: MdOutput, wants_palette: bool) {
        let mut output = output;
        output.capture_palette(wants_palette);
        output.non_backdrop = false;
        output.sram_written = false;
        output.video_hack_firings = VideoHackFirings::default();
        output.x32_sought = false;
        self.chips.av.output = Some(output);
    }

    pub(crate) fn begin_mux_output(&mut self) {
        self.chips.av.output = Some(MdOutput {
            md_transparency: true,
            ..MdOutput::default()
        });
    }

    pub(crate) fn queue_soft_reset(
        &mut self,
        at: u64,
        pulse: u64,
    ) -> Result<(), crate::SubmitError> {
        let release = at.checked_add(pulse).ok_or(crate::SubmitError::Invalid)?;
        if release == u64::MAX {
            return Err(crate::SubmitError::Invalid);
        }
        let queue = &mut self.island.board.state;
        if queue.host[queue.host.len() - 2].at != u64::MAX {
            return Err(crate::SubmitError::Full);
        }
        queue.queue_reset(at, true)?;
        queue.queue_reset(release, false)?;
        Ok(())
    }

    pub(crate) fn queue_input(
        &mut self,
        at: u64,
        port: top_io::PortId,
        event: top_io::Event,
    ) -> Result<(), crate::SubmitError> {
        if matches!(event, top_io::Event::ConverterPause(_))
            && (!self.config.is_pbc() || port != top_io::PortId::One)
        {
            return Err(crate::SubmitError::Invalid);
        }
        // The converter reads both sockets as Master System pad groups: only
        // the two pads it supports may be exchanged while it runs.
        if self.config.is_pbc()
            && match event {
                top_io::Event::Attach(a) => {
                    !matches!(a.kind, top_io::Accessory::SmsPad | top_io::Accessory::Pad3)
                }
                top_io::Event::EaAttach { .. } => true,
                _ => false,
            }
        {
            return Err(crate::SubmitError::Invalid);
        }
        let record = top_io::InputRecord::new(event);
        if matches!(event, top_io::Event::Attach(a) if !a.kind.supports_port(port))
            || matches!(event, top_io::Event::XbandKey(_) if port != top_io::PortId::Two || record.event().is_err())
        {
            return Err(crate::SubmitError::Invalid);
        }
        self.island.board.state.queue(board::HostChange {
            at,
            asserted: false,
            input: Some(board::HostInput { port, record }),
        })
    }

    pub(crate) fn seed_writer(&mut self, overlay: &[u8], writer: &[u8]) {
        let pc = u32::from_be_bytes(overlay[4..8].try_into().unwrap());
        assert!(self.island.board.work.write((pc & 0xffff) as usize, writer));
        self.start_writer(pc, u32::from_be_bytes(overlay[..4].try_into().unwrap()), 0);
    }

    pub(crate) fn start_writer(&mut self, pc: u32, ssp: u32, at: u64) {
        let writer = &self.island.board.work.bytes()[(pc & 0xffff) as usize..];
        let mut regs = initial_main();
        regs.ssp = ssp;
        regs.au = pc + 4;
        regs.ird = u16::from_be_bytes(writer[..2].try_into().unwrap());
        regs.irc = u16::from_be_bytes(writer[2..4].try_into().unwrap());
        self.island.main = top_m68000::M68000::from_registers(MAIN_CONFIG, regs, at);
    }

    pub(crate) fn cart_cycle(&self) -> Option<top_bus::Transaction> {
        cart_cycle(&self.island.board.state)
    }

    pub(crate) fn latched_address(&self, req: &top_bus::CycleReq) -> u32 {
        self.island
            .board
            .state
            .route(usize::from(req.master))
            .address
    }

    pub(crate) fn cart_bus_address(&self, req: &top_bus::CycleReq) -> u32 {
        self.island.board.route(req).address
    }

    pub(crate) fn cart_response(
        &self,
        req: &top_bus::CycleReq,
        select: u64,
    ) -> (top_bus::Timing, u32, Option<u64>) {
        let board = &self.island.board;
        let mut route = board.state.route(usize::from(req.master));
        // Base-MD refresh eligibility uses the address on the main bus.
        route.address = board.route(req).address;
        if req.master == super::chips::DMA {
            return <Chips as super::scheduler::Devices<3>>::extra_response(
                req,
                crate::x32::cart_ready_edge(select, u64::from(top_time::MCLK_TICKS)),
            )
            .unwrap();
        }
        let ticks = if req.master == super::SOUND {
            top_time::Z80_TICKS
        } else {
            top_time::M68000_TICKS
        };
        let ticks = u64::from(ticks);
        super::scheduler::timing(
            board,
            route,
            req,
            crate::x32::cart_ready_edge(select, ticks),
            ticks,
        )
    }

    pub(crate) fn mount_pro(&mut self, cart: crate::x32::pro::Cart) {
        self.chips.slot.pro = Some(Box::new(cart));
    }

    pub(crate) fn pro(&self) -> Option<&crate::x32::pro::Cart> {
        self.chips.slot.pro.as_deref()
    }

    pub(crate) fn pro_mut(&mut self) -> Option<&mut crate::x32::pro::Cart> {
        self.chips.slot.pro.as_deref_mut()
    }

    pub(crate) fn mount_pcb_ram_cart(&mut self, cart: crate::x32cd::ram_cart::PcbRamCart) {
        self.chips.slot.pcb_ram_cart = Some(Box::new(cart));
    }

    pub(crate) fn pcb_ram_cart(&self) -> Option<&crate::x32cd::ram_cart::PcbRamCart> {
        self.chips.slot.pcb_ram_cart.as_deref()
    }

    pub(crate) fn pcb_ram_cart_mut(&mut self) -> Option<&mut crate::x32cd::ram_cart::PcbRamCart> {
        self.chips.slot.pcb_ram_cart.as_deref_mut()
    }

    pub(crate) fn read_sh_cart<const PRO: bool>(
        &mut self,
        req: &top_bus::CycleReq,
        offset: u32,
        at: u64,
    ) -> Result<u32, ShCartOpen> {
        if PRO {
            let cart = self.pro_mut().expect("mounted PRO");
            return Ok(cart.sh_access(req, offset, at));
        }
        self.chips.slot.read_sh_cart(req, offset, at)
    }

    pub(crate) fn peek_sh_cart(
        &self,
        req: &top_bus::CycleReq,
        offset: u32,
        at: u64,
    ) -> Result<u32, ShCartOpen> {
        if self.pro().is_some() {
            self.peek_sh_cart_board::<true>(req, offset, at)
        } else {
            self.peek_sh_cart_board::<false>(req, offset, at)
        }
    }

    pub(crate) fn peek_sh_cart_board<const PRO: bool>(
        &self,
        req: &top_bus::CycleReq,
        offset: u32,
        at: u64,
    ) -> Result<u32, ShCartOpen> {
        if PRO {
            return Ok(self.pro().expect("mounted PRO").peek_sh(offset, req.size));
        }
        self.chips.slot.read_sh_cart(req, offset, at)
    }

    #[cfg(any(test, debug_assertions, feature = "calendar-verify"))]
    pub(crate) fn adapter_outward_floor<X: Exec>(
        &self,
        exec: &crate::Execution<'_, X>,
        from: u64,
    ) -> u64 {
        self.adapter_outward_prefix(exec, from).0
    }

    #[cfg(feature = "x32-bench")]
    pub(crate) fn cell_admission_states(&self) -> [(&'static str, bool); 3] {
        let b = &self.island.board.state;
        [
            (
                "cell.md-state.bus-handover",
                b.busreq.level != b.busreq.seen || b.ack_pending.at != u64::MAX,
            ),
            (
                "cell.md-state.reset-capture",
                b.reset.iter().any(|r| r.level != r.seen),
            ),
            (
                "cell.md-state.interrupt-ack",
                b.transactions.iter().any(|r| {
                    r.phase() != top_bus::RecordPhase::Idle
                        && r.req().kind == top_bus::CycleKind::Iack
                }),
            ),
        ]
    }

    pub(crate) fn adapter_outward_prefix<X: Exec>(
        &self,
        exec: &crate::Execution<'_, X>,
        from: u64,
    ) -> (u64, bool) {
        self.island.adapter_empty_prefix(&self.chips, exec, from)
    }

    pub(crate) fn skip_empty_adapter<X: Exec, const PRO: bool>(
        &mut self,
        exec: &mut crate::Execution<'_, X>,
        to: u64,
    ) {
        #[cfg(feature = "serial-measurement")]
        if X::MEASURE {
            self.chips.console.work.get_or_insert_with(Default::default);
        }
        self.chips
            .render_tail::<_, PRO>(exec.exec.md_device_hooks(), to);
        #[cfg(feature = "serial-measurement")]
        if X::MEASURE
            && let Some(work) = self.chips.console.work.take()
        {
            for event in work {
                exec.measure(event.edge, event.mark);
            }
        }
        // Unlike CPU clocks, the passive DMA cursor is not retained by PR 3.
        if self.island.board.state.mode[2] == super::scheduler::Mode::Dormant {
            super::scheduler::Devices::skip(&mut self.chips, 2, to - 1);
        }
        self.island.defer_empty_adapter(to);
        if let Some((at, error)) = self.device_error() {
            exec.stop_device(at, VDP_FAULT_SOURCE, error);
        }
    }

    pub(crate) fn materialize_adapter<X: Exec>(&mut self, exec: &mut crate::Execution<'_, X>) {
        #[cfg(feature = "serial-measurement")]
        if X::MEASURE {
            self.chips.console.work.get_or_insert_with(Default::default);
        }
        self.island
            .materialize(&mut self.chips, exec.exec.md_device_hooks());
        #[cfg(feature = "serial-measurement")]
        if X::MEASURE
            && let Some(work) = self.chips.console.work.take()
        {
            for event in work {
                exec.measure(event.edge, event.mark);
            }
        }
    }

    pub(crate) fn run_adapter<X: Exec, const DIRECT: bool, const PRO: bool>(
        &mut self,
        exec: &mut crate::Execution<'_, X>,
        from: u64,
        window: &mut super::AdapterWindow<'_, DIRECT>,
    ) -> u64 {
        let rv = window.map.aden && window.map.rv;
        self.with_adapter(exec, from, rv, |island, chips, exec| {
            let mut devices = super::adapter::Devices32x::<DIRECT, PRO> {
                chips,
                slot: super::adapter::AdapterEdge {
                    window,
                    slot: crate::x32::map::CartridgeSlot::Inserted,
                },
                expansion: super::attached::NoExpansion,
            };
            super::scheduler::Runtime::new(island, &mut devices, exec, from).run_window::<DIRECT>()
        })
    }

    /// The composition chooses the port wrapper. Lend the host once and
    /// drain diagnostics after the window, including on an early post.
    pub(super) fn with_adapter<X: Exec>(
        &mut self,
        exec: &mut crate::Execution<'_, X>,
        from: u64,
        rv: bool,
        run: impl FnOnce(&mut MdIsland<3>, &mut Chips, &mut crate::Execution<'_, X>) -> u64,
    ) -> u64 {
        #[cfg(feature = "serial-measurement")]
        if X::MEASURE {
            self.chips.console.work.get_or_insert_with(Default::default);
        }
        // RV is written through the adapter crossing, which ends the window
        // that issued it. The 68000 is still inside the writing instruction.
        let main = &self.island.main;
        self.chips.console.guest.observe_rv(rv, from, || {
            main.debug_location(true).map(|pc| pc & 0xff_ffff)
        });
        let reached = run(&mut self.island, &mut self.chips, exec);
        #[cfg(feature = "serial-measurement")]
        if X::MEASURE
            && let Some(work) = self.chips.console.work.take()
        {
            for event in work {
                exec.measure(event.edge, event.mark);
            }
        }
        if let Some((at, error)) = self.device_error() {
            exec.stop_device(at, VDP_FAULT_SOURCE, error);
        }
        reached
    }

    pub(crate) fn run_x32<X: Exec>(&mut self, exec: &mut crate::Execution<'_, X>, from: u64) {
        self.chips.console.observation = 0;
        super::scheduler::Runtime::new(&mut self.island, &mut self.chips, exec, from)
            .run_with_policy::<false>();
        if let Some((at, error)) = self.device_error() {
            exec.stop_device(at, VDP_FAULT_SOURCE, error);
        }
    }

    pub(super) fn device_error(&self) -> Option<(u64, RenderError)> {
        let (at, mut error) = self.chips.console.error?;
        if let RenderError::DebugWrite {
            master, ref mut pc, ..
        } = error
        {
            *pc = match master {
                super::MAIN => self.island.main.debug_location(true).map(|p| p & 0xff_ffff),
                super::SOUND => self.island.sound.debug_location(true).map(u32::from),
                _ => None,
            };
        }
        Some((at, error))
    }

    pub(crate) fn adapter_raster(&self) -> (u64, Option<(u64, u64, bool)>) {
        (
            // The last dot keeps its original duration across an H32/H40 write.
            // Anchor the new grid to the already scheduled next dot.
            self.chips.console.timing.next_dot,
            self.chips.console.next_raster().progressive_phase(),
        )
    }

    pub(crate) fn ld_line_zero(&mut self) -> &mut Option<u64> {
        &mut self.chips.av.ld_zero
    }

    pub(crate) fn ld_tracks(&mut self) -> Option<&mut crate::mld::Tracks> {
        self.chips.av.output.as_mut()?.ld.as_deref_mut()
    }

    pub(crate) fn field_end(&self, from: u64) -> Option<u64> {
        self.predict_field_at(from).map(|field| field.end)
    }

    pub(crate) const fn reverse_rank(&self) -> bool {
        self.config.board.reverse_priority
    }

    pub(crate) fn describe_console<W: Put>(w: &mut W, pac: bool) {
        MdIsland::<3>::describe_instances(w);
        w.put(b"CLK ");
        w.put(&Self::CHUNK);
        if pac {
            file::BOARD_CLOCK_VERSION.put(w);
            TimingState::describe(w);
        } else {
            Self::VERSION.put(w);
            file::ExpansionClock::describe(w);
        }
        describe_instance::<Cartridge, _>(chips::CART_PATH, w);
        describe_instance::<top_opn2::Opn2, _>(chips::FM_PATH, w);
        describe_instance::<top_io::Io, _>(chips::IO_PATH, w);
        describe_instance::<top_psg::Psg, _>(chips::PSG_PATH, w);
        w.put(&chips::SVP_PATH);
        w.put(&Svp::CHUNK);
        <u16 as top_state::Pod>::put(&Svp::VERSION, w);
        <Option<SvpImage> as top_state::Pod>::describe(w);
        describe_instance::<top_vdp::Ports, _>(chips::VDP_PATH, w);
    }

    pub(crate) fn seed(&self) -> MdScalars {
        let mut s = MdScalars {
            island: board::IslandScalars {
                main: top_m68000::M68000::scalar_seed(initial_main(), 0),
                sound: *self.island.sound.state(),
                board: self.island.board.state,
            },
            timing: self.chips.console.timing,
            expansion_audio: self.chips.av.expansion_audio,
            cart: top_cart::CartScalars::power_on(),
            xband_game: None,
            io: self.chips.console.io.snapshot(),
            vdp: self.chips.console.vdp.scalars(),
            fm: *self.chips.console.fm.state(),
            psg: *self.chips.console.psg.state(),
            svp: self
                .chips
                .slot
                .svp
                .as_ref()
                .map(|chip| SvpImage(chip.scalars())),
        };
        self.save_scalars(&mut s);
        s
    }
}

impl Stateful for MdMachine {
    type Scalars = MdScalars;
    type Config = MachineConfig;
    const CHUNK: [u8; 4] = *b"MACH";
    // The full clock includes expansion audio. Files without a 44.1 kHz
    // source retain their earlier clock layout (`machine/file.rs`).
    const VERSION: u16 = 10;

    fn config(&self) -> &MachineConfig {
        &self.config
    }

    fn save_scalars(&self, out: &mut MdScalars) {
        self.island.save_scalars(&mut out.island);
        out.timing = self.chips.console.timing;
        out.expansion_audio = self.chips.av.expansion_audio;
        if let Some(cart) = self.chips.slot.cart.native() {
            cart.save_scalars(&mut out.cart);
            out.xband_game = cart.unit_scalars(SlotPath::THROUGH).map(XbandGameImage);
        } else {
            out.cart = top_cart::CartScalars::power_on();
            out.xband_game = None;
        }
        self.chips.console.io.save_scalars(&mut out.io);
        self.chips.console.vdp.save_scalars(&mut out.vdp);
        self.chips.console.fm.save_scalars(&mut out.fm);
        self.chips.console.psg.save_scalars(&mut out.psg);
        out.svp = self
            .chips
            .slot
            .svp
            .as_ref()
            .map(|chip| SvpImage(chip.scalars()));
    }

    fn load_scalars(&mut self, s: &MdScalars) {
        self.chips.console.diagnostics.restored();
        self.island.load_scalars(&s.island);
        self.chips.console.timing = s.timing;
        self.chips.av.expansion_audio = s.expansion_audio;
        self.chips.console.timing.seed_fm_history(s.fm.slot);
        self.chips.console.error = None;
        self.chips.console.forget_burst();
        self.chips.av.pending_cd_audio.clear();
        self.chips.av.pwm_events.clear();
        self.chips.av.audible_filter.unseed();
        self.chips.console.guest.restored();
        if let Some(output) = &mut self.chips.av.output {
            if let Some(ld) = &mut output.ld {
                ld.rollback();
            }
            output.spans.clear();
            output.codes.clear();
            if let Some(palette) = &mut output.palette {
                palette.clear();
            }
            output.audio.clear();
            output.video_hack_firings = VideoHackFirings::default();
            output.x32_sought = false;
        }
        self.chips.slot.cart_hack_firing = None;
        match &mut self.chips.slot.cart {
            Media::Native(cart) => {
                cart.load_scalars(&s.cart);
                if let Some(game) = &s.xband_game {
                    cart.load_unit_scalars(SlotPath::THROUGH, &game.0);
                }
            }
            Media::Pbc(media) => media.restore(),
        }
        if matches!(self.chips.av.expansion, chips::Expansion::MegaSd(_)) {
            let hz = self.chips.console.tick_rate();
            // v3 had no PCM cursor: migration starts the saved selection at
            // this cut. v4 keeps its exact cursor and phase.
            self.chips
                .slot
                .cart
                .native_mut()
                .unwrap()
                .enable_megasd_pcm(hz, s.timing.audio.at())
                .expect("validated MD+ attachment");
        }
        self.chips.console.io.load_scalars(&s.io);
        self.chips.console.vdp.load_scalars(&s.vdp);
        self.chips.console.fm.load_scalars(&s.fm);
        self.chips.console.psg.load_scalars(&s.psg);
        self.chips.refresh_deadlines();
        if let (Some(chip), Some(sc)) = (&mut self.chips.slot.svp, &s.svp) {
            chip.load_scalars(&sc.0);
        }
    }

    fn validate(s: &MdScalars, config: &MachineConfig) -> Result<(), StateError> {
        MdIsland::<3>::validate_profile(&s.island, &config.board, config.is_pbc())?;
        if config.is_pbc() && s.timing.dma_holds_bus() {
            return Err(StateError::InvalidScalar);
        }
        s.timing.validate(config.board)?;
        if !s.expansion_audio.filter.valid() || !s.timing.fm_phase_matches(s.fm.slot) {
            return Err(StateError::InvalidScalar);
        }
        if s.cart.megasd_pcm_hz() != 0
            && (!config.megasd_pcm
                || s.cart.megasd_pcm_hz() != chips::ticks_per_second(config.board.pal))
        {
            return Err(StateError::InvalidScalar);
        }
        let cartridge_boot = config.svp.is_some_and(|svp| svp.cartridge_boot);
        let hacks = if config.is_pbc() {
            config.options.pbc_vdp_hacks()
        } else {
            config.options.vdp_hacks()
        }
        .with(HackId::SvpCartridgeBoot, cartridge_boot)
        // Both retired, but older saves can carry their fired bits. Boot code
        // that sets R0.M4 before R1.M5 was enough to raise HACK-0013.
        .with(HackId::NativeMode4Timing, !config.is_pbc())
        .with(HackId::OddSatWrite, true);
        if s.timing.hacks & !hacks.legacy_bits() != 0 {
            return Err(StateError::InvalidScalar);
        }
        match config.media {
            MediaConfig::Native {
                ref cart,
                ref xband_game,
                ..
            } => {
                Cartridge::validate(&s.cart, cart)?;
                match (&s.xband_game, xband_game) {
                    (Some(game), Some(config)) => Cartridge::validate(&game.0, config)?,
                    (None, None) => {}
                    _ => return Err(StateError::InvalidScalar),
                }
            }
            MediaConfig::Pbc { .. }
                if s.xband_game.is_none() && pbc::valid_native_cart_placeholder(&s.cart) => {}
            MediaConfig::Pbc { .. } => return Err(StateError::InvalidScalar),
        }
        top_io::Io::validate(&s.io, &chips::io_config(config.board, config.disk_present))?;
        top_vdp::Ports::validate(&s.vdp, &chips::vdp_config(config.board))?;
        top_opn2::Opn2::validate(&s.fm, &chips::FM_CONFIG)?;
        top_psg::Psg::validate(&s.psg, &chips::PSG_CONFIG)?;
        match (s.svp, config.svp) {
            (Some(s), Some(config)) => Svp::validate(&s.0, &config),
            (None, None) => Ok(()),
            _ => Err(StateError::InvalidScalar),
        }
    }

    fn blocks<F: FnMut(&MemBlock)>(&self, mut f: F) {
        self.island.blocks(&mut f);
        match &self.chips.slot.cart {
            Media::Native(cart) => cart.blocks(&mut f),
            Media::Pbc(media) => {
                f(&media.state);
                if let Some(sram) = media.cart.sram() {
                    f(sram);
                }
            }
        }
        if let Some(svp) = &self.chips.slot.svp {
            svp.blocks(&mut f);
        }
        self.chips.console.vdp.blocks(f);
    }

    fn blocks_mut<F: FnMut(&mut MemBlock)>(&mut self, mut f: F) {
        self.island.blocks_mut(&mut f);
        match &mut self.chips.slot.cart {
            Media::Native(cart) => cart.blocks_mut(&mut f),
            Media::Pbc(media) => {
                f(&mut media.state);
                if let Some(sram) = media.cart.sram_mut() {
                    f(sram);
                }
            }
        }
        if let Some(svp) = &mut self.chips.slot.svp {
            svp.blocks_mut(&mut f);
        }
        self.chips.console.vdp.blocks_mut(f);
    }

    fn validate_block_wire(
        &self,
        id: top_state::MemId,
        wire: &[u8],
        s: &MdScalars,
        cut: Time,
    ) -> Result<(), StateError> {
        if id == overclock::REMAINDER {
            let overclock = self.island.board.overclock.as_ref();
            return overclock.ok_or(StateError::InvalidScalar)?.validate(wire);
        }
        if let MediaConfig::Pbc { cart: board, .. } = self.config.media {
            if id == pbc::STATE {
                let ([_, _, sampled], accepted) = s.island.sound.sampled_inputs();
                return pbc::validate_state(wire, board, cut.edge, sampled, accepted);
            }
            top_vdp::Ports::validate_pbc_block(id, wire)?;
        }
        Ok(())
    }

    fn describe_positional<W: Put>(&self, w: &mut W) {
        Self::describe_instances(w);
        if matches!(
            self.config.media,
            MediaConfig::Native {
                xband_game: Some(_),
                ..
            }
        ) {
            describe_instance::<Cartridge, _>(top_cart::XBAND_GAME_PATH, w);
        }
        if self.config.is_pbc() {
            pbc::describe(w);
        }
    }

    fn describe_instances<W: Put>(w: &mut W) {
        Self::describe_console(w, false);
    }

    fn scalar_instances<F: FnMut([u8; 4], [u8; 4], u64)>(s: &MdScalars, mut f: F) {
        MdIsland::<3>::scalar_instances(&s.island, &mut f);
        f(
            *b"CLK ",
            Self::CHUNK,
            scalar_hash(
                *b"CLK ",
                Self::CHUNK,
                &file::ExpansionClock {
                    timing: s.timing.compared(),
                    audio: s.expansion_audio,
                },
            ),
        );
        f(
            chips::CART_PATH,
            Cartridge::CHUNK,
            scalar_hash(chips::CART_PATH, Cartridge::CHUNK, &s.cart),
        );
        if let Some(game) = &s.xband_game {
            f(
                top_cart::XBAND_GAME_PATH,
                Cartridge::CHUNK,
                scalar_hash(top_cart::XBAND_GAME_PATH, Cartridge::CHUNK, &game.0),
            );
        }
        f(
            chips::FM_PATH,
            top_opn2::Opn2::CHUNK,
            scalar_hash(chips::FM_PATH, top_opn2::Opn2::CHUNK, &s.fm),
        );
        f(
            chips::IO_PATH,
            top_io::Io::CHUNK,
            scalar_hash(chips::IO_PATH, top_io::Io::CHUNK, &s.io),
        );
        f(
            chips::PSG_PATH,
            top_psg::Psg::CHUNK,
            scalar_hash(chips::PSG_PATH, top_psg::Psg::CHUNK, &s.psg),
        );
        f(
            chips::SVP_PATH,
            Svp::CHUNK,
            scalar_hash(chips::SVP_PATH, Svp::CHUNK, &s.svp),
        );
        f(
            chips::VDP_PATH,
            top_vdp::Ports::CHUNK,
            scalar_hash(chips::VDP_PATH, top_vdp::Ports::CHUNK, &s.vdp),
        );
    }
}

impl System<Md> {
    /// Drain the guest diagnostics observed before the current retained cut.
    pub fn take_guest_diagnostics(&mut self) -> alloc::vec::Vec<top_bus::guest::GuestDiagnostic> {
        let cut = self.cut().edge;
        self.access(&crate::md::OWNER_KEY)
            .with_auxiliary(|m| m.take_guest_diagnostics(cut))
    }

    /// Collection is on by default and has no effect on emulation.
    pub fn set_guest_diagnostics(&mut self, enabled: bool) {
        self.access(&crate::md::OWNER_KEY)
            .with_auxiliary(|m| m.set_guest_diagnostics(enabled));
    }

    /// Fixed length of a Positional image for this configuration.
    #[must_use]
    pub const fn positional_len(&self) -> usize {
        top_state::fixed_size_bound(self.state())
    }

    /// Encode the current cut in the self-contained Positional form.
    ///
    /// # Errors
    /// Refuses a short output or a provisional cut.
    pub fn encode(
        &self,
        out: &mut [u8],
        scratch: &mut Scratch<MdMachine>,
    ) -> Result<(), StateError> {
        top_state::encode(self.state(), Form::Positional, out, scratch)
    }

    /// Restore a Positional image after validating it against this configuration.
    ///
    /// # Errors
    /// Refuses an invalid or incompatible image before changing the machine.
    pub fn decode(
        &mut self,
        input: &[u8],
        scratch: &mut Scratch<MdMachine>,
    ) -> Result<(), StateError> {
        if self.is_pbc() {
            if top_state::positional_epoch(input)? != pbc::BEHAVIOUR_EPOCH {
                return Err(StateError::Identity);
            }
            if input.len() != self.positional_len() {
                return Err(StateError::Envelope);
            }
        }
        self.access(&crate::md::OWNER_KEY).replace_state(|machine| {
            top_state::decode_checked(
                machine,
                Form::Positional,
                input,
                scratch,
                MdMachine::validate_image,
            )
        })
    }

    /// Offer the scalars and every page changed since `cursor` was last
    /// acknowledged, or every page for a cursor of another history.
    ///
    /// The cursor does not move here. Pass the returned mark to
    /// [`top_state::ack`] once the consumer holds the **whole** delta. A
    /// delta that was dropped, or taken in part, is simply not
    /// acknowledged: the next call offers a superset of it (ADR-0003 §4).
    ///
    /// # Errors
    /// Refuses a provisional cut, as every other state operation does.
    /// Nothing reaches the sink then.
    pub fn delta(
        &mut self,
        cursor: &Cursor,
        sink: &mut impl DeltaSink<MdMachine>,
        scratch: &mut Scratch<MdMachine>,
    ) -> Result<Pending, StateError> {
        self.access(&crate::md::OWNER_KEY)
            .delta(cursor, sink, scratch)
    }

    /// Level effects at the current cut. MD has no level producers.
    #[must_use]
    pub const fn levels(&self) -> &[Level] {
        &[]
    }

    /// Lend the named region at the current cut: a copy-free view with no
    /// bus side effect and no way to write. `None` when this machine has
    /// no such memory.
    #[must_use]
    pub fn memory(&self, region: MdMemoryRegion) -> Option<&[u8]> {
        match region {
            MdMemoryRegion::WorkRam => Some(if self.is_pbc() {
                self.sound_ram()
            } else {
                self.work_ram()
            }),
            MdMemoryRegion::SoundRam => (!self.is_pbc()).then(|| self.sound_ram()),
            MdMemoryRegion::SaveRam => {
                let bytes = self.export_save().ok()?;
                (!bytes.is_empty()).then_some(bytes)
            }
        }
    }

    /// Import one page of a host mirror at the current cut (ADR-0003
    /// §2.5). `bytes` is the whole page `page` of `region`, in the layout
    /// [`Self::memory`] lends.
    ///
    /// A page equal to the machine's is not an import: nothing is written
    /// or stamped and the answer is `Ok(None)`. A page that differs is
    /// copied in through the write barrier, so every slot, hash cache and
    /// cursor sees it as changed, and the returned record goes to the
    /// session's integrity gate. Outstanding debugger resume keys are
    /// dropped with it. The cartridge's persistent bytes are imported
    /// with [`Self::import_save`].
    ///
    /// # Errors
    /// Refuses a region with no page import, a missing page, a wrong
    /// length and a provisional cut. A refusal changes nothing.
    pub fn import_ram(
        &mut self,
        region: MdMemoryRegion,
        page: usize,
        bytes: &[u8],
    ) -> Result<Option<RamImport>, RamImportError> {
        let board = &self.machine().island.board;
        let id = match region {
            MdMemoryRegion::WorkRam if self.is_pbc() => board.sound.id(),
            MdMemoryRegion::WorkRam => board.work.id(),
            MdMemoryRegion::SoundRam if !self.is_pbc() => board.sound.id(),
            MdMemoryRegion::SoundRam | MdMemoryRegion::SaveRam => {
                return Err(RamImportError::UnexposedRegion);
            }
        };
        let changed = self
            .access(&crate::md::OWNER_KEY)
            .import_page(id, page, bytes)
            .map_err(|error| match error {
                PageImportError::MissingBlock => RamImportError::UnexposedRegion,
                PageImportError::InvalidPage => RamImportError::InvalidPage,
                PageImportError::InvalidLength => RamImportError::InvalidLength,
                PageImportError::Provisional => RamImportError::Provisional,
            })?;
        if !changed {
            return Ok(None);
        }
        Ok(Some(RamImport {
            cut: self.cut(),
            region,
            page,
        }))
    }

    /// Powers on with raw cartridge and optional TMSS firmware bytes.
    ///
    /// # Errors
    /// Rejects invalid firmware, board or cartridge. Use [`Self::load_image`]
    /// for explicit profile selection and container normalization.
    pub fn power_on(
        board: Board,
        cartridge: Box<[u8]>,
        tmss_rom: Box<[u8]>,
        instance: NonZeroU64,
    ) -> Result<Self, StateError> {
        Self::power_on_image(
            board,
            Image::from_raw(cartridge),
            tmss_rom,
            &[],
            MdOptions::default(),
            instance,
        )
        .map_err(|error| match error {
            MdLoadError::State(error) => error,
            _ => StateError::InvalidScalar,
        })
    }

    /// Normalize a cartridge, select its board, and power on the devices.
    ///
    /// # Errors
    /// Returns the loader error, or refuses unresolved board wiring, invalid
    /// TMSS firmware, unexpected SVP IROM or missing required SVP IROM.
    pub fn load_image(
        board: Board,
        bytes: &[u8],
        format: Format,
        tmss_rom: Box<[u8]>,
        irom: &[u8],
        options: MdOptions,
        instance: NonZeroU64,
    ) -> Result<Self, MdLoadError> {
        let image = Image::load(bytes, format).map_err(MdLoadError::Image)?;
        Self::power_on_image(board, image, tmss_rom, irom, options, instance)
    }

    /// Power on a hash-identified USA XBAND with a separate Mega Drive game.
    ///
    /// # Errors
    /// Refuses unrecognized modem images, unsupported game boards and invalid firmware.
    pub fn load_xband(
        board: Board,
        modem: Image,
        game: Image,
        tmss_rom: Box<[u8]>,
        options: MdOptions,
        instance: NonZeroU64,
    ) -> Result<Self, MdLoadError> {
        // Synthetic test modems have no entry in the hash database. Only
        // fixture builds can supply their XBAND board explicitly.
        let options = MdOptions {
            #[cfg(feature = "pac-test-fixtures")]
            cartridge_board: options
                .cartridge_board
                .filter(|pcb| pcb.mapper == top_cart::Mapper::Xband),
            #[cfg(not(feature = "pac-test-fixtures"))]
            cartridge_board: None,
            ..options
        };
        let (machine, identity) = MdMachine::build_configured(
            board,
            modem,
            tmss_rom,
            &[],
            options,
            false,
            Fitted::XbandGame(game),
        )?;
        Self::sync_machine(machine, identity, instance)
    }

    /// Power on the lock-on unit, with or without a cartridge on top. The
    /// upper cartridge gets the board it would get by itself.
    ///
    /// # Errors
    /// Refuses upper boards that need the console slot and invalid firmware.
    pub fn load_lock_on(
        board: Board,
        unit: top_cart::LockOnMedia,
        top: Option<Image>,
        tmss_rom: Box<[u8]>,
        options: MdOptions,
        instance: NonZeroU64,
    ) -> Result<Self, MdLoadError> {
        let options = MdOptions {
            cartridge_board: Some(unit.board(cartridge_ticks_per_ms(board.pal))),
            ..options
        };
        let (machine, identity) = MdMachine::build_configured(
            board,
            unit.into_image(),
            tmss_rom,
            &[],
            options,
            false,
            top.map_or(Fitted::None, Fitted::LockOnTop),
        )?;
        Self::sync_machine(machine, identity, instance)
    }

    fn power_on_image(
        board: Board,
        image: Image,
        tmss_rom: Box<[u8]>,
        irom: &[u8],
        options: MdOptions,
        instance: NonZeroU64,
    ) -> Result<Self, MdLoadError> {
        let (machine, identity) = MdMachine::build(board, image, tmss_rom, irom, options)?;
        Self::sync_machine(machine, identity, instance)
    }

    fn sync_machine(
        mut machine: MdMachine,
        identity: [u8; 16],
        instance: NonZeroU64,
    ) -> Result<Self, MdLoadError> {
        machine.chips.console.guest.enable_standalone();
        Synced::new(
            machine,
            instance,
            &MachineIdentity {
                fingerprint: identity,
                behaviour_epoch: 12,
                tables: file::TABLE_REVISION,
                continuations: &continuation_identity(),
                host_event_capacity: board::HOST_CAPACITY,
            },
        )
        .map(Self::new)
        .map_err(MdLoadError::State)
    }

    /// Prepare an MD with the original Power Base Converter and resolved SMS media.
    ///
    /// # Errors
    /// Rejects inconsistent media or a state layout that cannot be constructed.
    pub fn load_pbc(
        host: pbc::PbcHost,
        pal: bool,
        md_pad: bool,
        media: pbc::PbcMedia,
        options: MdOptions,
        instance: NonZeroU64,
    ) -> Result<Self, pbc::PbcLoadError> {
        // The converter holds the 68000 in reset, so its rate selects nothing.
        let options = MdOptions {
            main_clock: MainClock::Stock,
            ..options
        };
        let board = host.board(pal);
        let pad = if md_pad {
            top_io::Accessory::Pad3
        } else {
            top_io::Accessory::SmsPad
        };
        let mounted = media.mount(pad)?;
        let file = Arc::new(file::Configuration::pbc(board, options, &mounted));
        let identity = file.pbc_fingerprint();
        let mut island = MdIsland {
            scheduling: super::scheduler::Scheduling::default(),
            main: top_m68000::M68000::power_on_held(MAIN_CONFIG, initial_main(), 0),
            sound: top_z80::Z80::new(super::pbc_sound_config(), super::pbc_entry_registers(), 0),
            board: board::BoardState::new(board, Box::new([]), Box::new([]), &chips::RECEIVERS),
        };
        island.board.enter_pbc();
        let chips = Chips::new(
            board,
            Media::Pbc(Box::new(mounted.media)),
            None,
            options,
            false,
        );
        let machine = MdMachine {
            island,
            chips,
            config: MachineConfig {
                board,
                media: MediaConfig::Pbc {
                    cart: mounted.board,
                    file,
                },
                svp: None,
                options,
                disk_present: false,
                megasd_pcm: false,
            },
        };
        Synced::new(
            machine,
            instance,
            &MachineIdentity {
                fingerprint: identity,
                behaviour_epoch: pbc::BEHAVIOUR_EPOCH,
                tables: file::TABLE_REVISION,
                continuations: &continuation_identity(),
                host_event_capacity: board::HOST_CAPACITY,
            },
        )
        .map(Self::new)
        .map_err(pbc::PbcLoadError::State)
    }

    #[cfg(test)]
    pub(super) fn power_on_pbc(
        host: pbc::PbcHost,
        pal: bool,
        md_pad: bool,
        cartridge: Option<(Box<[u8]>, top_cart::sms::Board)>,
        card: Option<Box<[u8]>>,
        options: MdOptions,
        instance: NonZeroU64,
    ) -> Result<Self, pbc::PbcLoadError> {
        Self::load_pbc(
            host,
            pal,
            md_pad,
            pbc::PbcMedia::from_slots(cartridge, card)?,
            options,
            instance,
        )
    }

    /// Attached accessory, including attachment changes queued at this cut.
    #[must_use]
    pub fn multitap_bus(&self) -> (bool, usize) {
        self.machine().multitap_bus_at(self.cut().edge)
    }

    #[must_use]
    pub fn accessory(&self, port: top_io::PortId) -> top_io::Accessory {
        self.machine().accessory_at(port, self.cut().edge)
    }

    /// Safe keyboard admission capacity, including pending events and shared queue room.
    #[must_use]
    pub fn keyboard_capacity(&self, port: top_io::PortId) -> usize {
        self.machine().keyboard_capacity_at(port, self.cut().edge)
    }

    /// Buttons at the current cut, including earlier host submissions at
    /// that edge. Reading them does not deliver events or advance I/O.
    #[must_use]
    pub fn pad_buttons(&self, port: top_io::PortId) -> Option<u16> {
        self.machine().pad_buttons_at(port, self.cut().edge)
    }

    /// Queue a controller, UART or attachment event in MD reference ticks.
    ///
    /// # Errors
    /// Rejects a past edge, another clock domain, or a full queue.
    pub fn submit_input(
        &mut self,
        at: Time,
        port: top_io::PortId,
        event: top_io::Event,
    ) -> Result<(), crate::SubmitError> {
        if at.domain != top_time::DomainId::Md {
            return Err(crate::SubmitError::Invalid);
        }
        if at.edge < self.cut().edge {
            return Err(crate::SubmitError::Past);
        }
        self.access(&crate::md::OWNER_KEY).admit_with(
            |_| crate::SubmitError::Invalid,
            |m| m.queue_input(at.edge, port, event),
        )
    }

    pub fn set_audio_mix(&mut self, mix: top_audio::MdAudioMix) {
        self.access(&crate::md::OWNER_KEY)
            .drive(|m| m.set_audio_mix(mix));
    }

    /// The board whose analogue output filter this machine models
    /// (`top_audio::md::filter`). It shapes the sound for the host: saved
    /// states carry it, and the state hash leaves it out, so movies and
    /// netplay do not have to agree on it. States saved before the filter
    /// existed load as the bypass.
    #[must_use]
    pub const fn board_filter(&self) -> top_audio::MdBoardFilter {
        self.machine().board_filter()
    }

    /// Select the board output filter between two runs. A new value drops
    /// the filter history, and the next kept sample starts from its own
    /// input. Power-on is the bypass; `MdBoardFilter::COMMON` is the usual
    /// console.
    pub fn set_board_filter(&mut self, board: top_audio::MdBoardFilter) {
        self.access(&crate::md::OWNER_KEY)
            .drive(|m| m.set_board_filter(board));
    }

    /// # Errors
    /// Returns `CartError::NoNativeInterface` for PBC media without SRAM.
    pub fn export_save(&self) -> Result<&[u8], CartError> {
        self.machine().export_save()
    }

    /// Import the cartridge PCB's persistent image.
    ///
    /// # Errors
    /// Refuses media without an import interface or an incorrect image length.
    pub fn import_save(&mut self, bytes: &[u8]) -> Result<(), crate::EditError<CartError>> {
        self.access(&crate::md::OWNER_KEY).edit(|m| {
            m.import_save(bytes).map_err(crate::EditError::Rejected)?;
            Ok(((), true))
        })
    }

    /// Separate retained bytes of the game fitted to XBAND or to the lock-on
    /// unit, if present.
    #[must_use]
    pub fn xband_game_save(&self) -> Option<&[u8]> {
        self.machine()
            .chips
            .slot
            .cart
            .native()?
            .unit_save(SlotPath::THROUGH)
    }

    /// Import the battery image of the game fitted to XBAND or to the lock-on
    /// unit.
    ///
    /// # Errors
    /// Refuses a missing battery device or the wrong byte count.
    pub fn import_xband_game_save(
        &mut self,
        bytes: &[u8],
    ) -> Result<(), crate::EditError<CartError>> {
        self.access(&crate::md::OWNER_KEY).edit(|m| {
            m.chips
                .slot
                .cart
                .native_mut()
                .ok_or(CartError::NoNativeInterface)
                .and_then(|cart| cart.import_unit_save(SlotPath::THROUGH, bytes))
                .map_err(crate::EditError::Rejected)?;
            Ok(((), true))
        })
    }

    /// Test-only path counts for the installed Opn2.
    #[cfg(feature = "opn2-coverage")]
    #[must_use]
    pub fn opn2_path_counts(&self) -> [u64; 37] {
        self.machine().chips.console.fm.path_counts()
    }

    /// Passive DSP state only when the slot actually contains an SVP.
    #[must_use]
    pub fn debug_svp(&self) -> Option<top_svp::Inspection<'_>> {
        self.machine().inspect_svp()
    }

    /// Whether this cartridge has selected the no-IROM SVP bootstrap.
    #[must_use]
    pub fn using_svp_cartridge_boot(&self) -> bool {
        self.machine().using_svp_cartridge_boot_at()
    }

    /// Hardware hypotheses observed since power-on and the last edge of each
    /// DMA hazard. These diagnostics are independent of sink delivery.
    #[must_use]
    pub fn video_observations(&self) -> VideoObservations {
        let state = &self.machine().chips.console.timing;
        let retired = VideoHacks::STRICT.with(HackId::NativeMode4Timing, true);
        VideoObservations {
            hacks: state.hacks & !retired.legacy_bits(),
            dma_source_hazard: state.hazard,
            copy_cd4_clear: state.copy_cd4_clear,
        }
    }

    /// Take the hack firings from the last run with video sinks. This
    /// observation is staged with frame output, discarded on replay of an
    /// abandoned pass, and excluded from machine snapshots and hashes.
    #[must_use]
    pub fn take_video_hack_firings(&mut self) -> VideoHackFirings {
        self.access(&crate::md::OWNER_KEY)
            .with_auxiliary(MdMachine::take_video_hack_firings_at)
    }

    /// Test-only path counts for the installed Psg.
    #[cfg(feature = "psg-coverage")]
    #[must_use]
    pub fn psg_path_counts(&self) -> [u64; 7] {
        self.machine().chips.console.psg.path_counts()
    }

    /// Index of the first PCM frame at or after the machine cut.
    #[must_use]
    pub fn audio_position(&self) -> u64 {
        self.machine().audio_position()
    }

    /// Predict the next ADR-0005 delivery interval from the current cut.
    #[must_use]
    pub fn predict_field(&self) -> Option<FieldInterval> {
        self.machine().predict_field_at(self.cut().edge)
    }

    /// Finalize metadata for a previously predicted interval. Timing changes
    /// in the interval can invalidate alignment while the cut stays fixed.
    #[must_use]
    pub fn field_info(&self, index: u64, interval: FieldInterval) -> FieldInfo {
        self.machine().field_info_at(index, interval)
    }

    /// Vertical counter jump for presentation, using the current timing mode
    /// and the captured field's parity.
    #[must_use]
    pub fn video_field_rows(&self, parity: crate::av::Parity) -> (u16, u16) {
        self.machine().video_field_rows_at(parity)
    }

    /// Number of tile columns selected by the current VDP mode.
    #[must_use]
    pub fn video_columns(&self) -> u8 {
        self.machine().video_columns_at()
    }

    /// Nominal active area for presentation in the current MD mode.
    #[must_use]
    pub fn video_active_area(&self) -> (core::ops::Range<u16>, u16) {
        self.machine().video_active_area_at()
    }

    /// Run an exclusive interval, then lend its canonical pixels and PCM
    /// to the supplied sinks. Consecutive calls can append to a `FieldWriter`.
    ///
    /// A run that stops before its target (an observer stop, a device stop,
    /// unknown hardware or a media fault) lends what it produced up to its
    /// cut, and the next call continues the same field. Only a refused run
    /// lends nothing. The machine never depends on the sinks.
    pub fn run_with_sinks<X: Exec>(
        &mut self,
        exec: &mut X,
        target: Time,
        recovery: &mut top_state::Slot<MdMachine>,
        video: &mut impl FrameSink,
        audio: &mut impl AudioSink,
    ) -> RunOutcome<<X::Obs as Observer>::Reason>
    where
        X::Obs: crate::Rewind,
    {
        self.access(&crate::md::OWNER_KEY)
            .with_auxiliary(MdMachine::stage_output);
        let outcome = self.run_until(exec, target, recovery);
        self.publish_output(&outcome, video, audio);
        outcome
    }

    /// The same output path as [`Self::run_with_sinks`], retaining the staging
    /// allocation in the caller's buffer between runs.
    pub fn run_with_output<X: Exec>(
        &mut self,
        exec: &mut X,
        target: Time,
        recovery: &mut top_state::Slot<MdMachine>,
        output: &mut MdOutput,
        video: &mut impl FrameSink,
        audio: &mut impl AudioSink,
    ) -> RunOutcome<<X::Obs as Observer>::Reason>
    where
        X::Obs: crate::Rewind,
    {
        self.access(&crate::md::OWNER_KEY)
            .with_auxiliary(|m| m.begin_output(core::mem::take(output), video.wants_palette()));
        let outcome = self.run_until(exec, target, recovery);
        if let Some(mut staging) = self.publish_output(&outcome, video, audio) {
            staging.clear_staging();
            *output = staging;
        }
        outcome
    }

    #[must_use]
    pub fn md_board(&self) -> Board {
        self.machine().config.board
    }

    /// Install the immutable track projection bound by the explicit board.
    ///
    /// # Errors
    /// Refuses absent profiles, invalid metadata or a mismatched identity.
    pub fn install_megasd_tracks(
        &mut self,
        tracks: &[top_cart::megasd::Track],
    ) -> Result<(), CartError> {
        self.access(&crate::md::OWNER_KEY).with_auxiliary(|m| {
            m.chips
                .slot
                .cart
                .native_mut()
                .ok_or(CartError::NoNativeInterface)?
                .install_megasd_tracks(tracks)
        })
    }

    /// Attach P1's immutable resident audio and CUE projection. This creates no
    /// Mega CD hardware and performs no decoding or I/O. Call before running or
    /// before loading a PCM savestate into a fresh matching machine.
    ///
    /// Consumes the resident `CdToc` without copying sector storage; checks
    /// the canonical MD+ pack fingerprint against the explicit board and
    /// extents against resident audio. No codec or file object enters the
    /// core. A matching attachment must be installed before loading a PCM
    /// savestate; a command-only P2 state may still be inspected without it.
    /// PCM playback deadlines (end/loop/fade) are device deadlines in
    /// emulated reference ticks, independent of the host mix grid; the
    /// source is projected onto the mixer as expansion PCM with no native
    /// FM/PSG timing change (`crates/top-cart/src/megasd.rs`, behaviour
    /// notes 8 and 10).
    ///
    /// # Errors
    /// Refuses a pack fingerprint mismatch, missing canonical identity, invalid
    /// extents, data tracks, or metadata that differs from the explicit profile.
    pub fn install_megasd_audio(
        &mut self,
        toc: crate::CdToc,
        tracks: &[top_cart::megasd::Track],
    ) -> Result<(), CartError> {
        use sha2::{Digest, Sha256};
        // MD+ packs are explicitly admitted as resident PCM, including raw BIN.
        // Their per-sample playback must never perform host I/O (disc-media §2.6).
        if toc.sectors().len() != toc.lead_out() as usize {
            return Err(CartError::Board);
        }
        let config = self.cartridge_board()?.megasd.ok_or(CartError::Board)?;
        let fingerprint = toc.fingerprint().ok_or(CartError::Board)?;
        let mut hash = Sha256::new();
        hash.update(b"mdplus-pack-v1\0");
        hash.update(fingerprint);
        for (i, track) in tracks
            .iter()
            .enumerate()
            .filter(|(_, track)| track.length_sectors != 0)
        {
            hash.update([
                u8::try_from(i + 1).map_err(|_| CartError::Board)?,
                track.cue_loop,
            ]);
            hash.update(track.cue_offset_sectors.to_le_bytes());
            if track
                .start_sector
                .checked_add(track.length_sectors)
                .is_none_or(|end| {
                    end > toc.lead_out()
                        || toc.pcm_frame(u64::from(track.start_sector) * 588).is_none()
                        || toc.pcm_frame(u64::from(end) * 588 - 1).is_none()
                })
            {
                return Err(CartError::Board);
            }
        }
        if <[u8; 32]>::from(hash.finalize()) != config.pack_fingerprint
            || toc.tracks().first().is_none_or(|t| t.start != 0)
            || toc.tracks().iter().any(|t| t.data)
            || toc.sectors().is_empty()
        {
            return Err(CartError::Board);
        }
        self.install_megasd_tracks(tracks)?;
        self.access(&crate::md::OWNER_KEY).with_auxiliary(|m| {
            let chips = &mut m.chips;
            let hz = chips.console.tick_rate();
            let at = chips.console.timing.audio.at();
            chips
                .slot
                .cart
                .native_mut()
                .ok_or(CartError::NoNativeInterface)?
                .enable_megasd_pcm(hz, at)?;
            chips.av.expansion = chips::Expansion::MegaSd(toc);
            m.config.megasd_pcm = true;
            Ok(())
        })
    }

    /// Exchange bytes with the Mega Net modem UART at a field boundary
    /// (`crates/top-cart/src/meganet.rs`). Queues as much of `rx` as fits, drives
    /// the carrier-detect line and moves what the guest transmitted to `tx`.
    /// Returns how many `rx` bytes were taken, or `None` when the cartridge
    /// has no Mega Net UART or the machine is inside an unfinished run; `tx`
    /// and `rx` are then untouched, so the caller offers them again. The host
    /// owns the timing of every call, so the bytes are outside input in the
    /// same sense as a memory import.
    pub fn meganet_exchange(
        &mut self,
        rx: &[u8],
        carrier: bool,
        tx: &mut alloc::vec::Vec<u8>,
    ) -> Option<usize> {
        self.access(&crate::md::OWNER_KEY)
            .edit_with(
                |_| (),
                |m| {
                    let cart = m
                        .chips
                        .slot
                        .cart
                        .native_mut()
                        .filter(|cart| cart.has_meganet())
                        .ok_or(())?;
                    let sent = tx.len();
                    cart.meganet_take_tx(tx);
                    cart.meganet_set_carrier(carrier);
                    let taken = cart.meganet_push_rx(rx);
                    Ok((taken, taken != 0 || tx.len() != sent))
                },
            )
            .ok()
    }

    /// `MegaSD` MD+ command intent and capability diagnostics for explicit profiles.
    #[must_use]
    pub fn megasd_state(&self) -> Option<&top_cart::megasd::State> {
        self.machine().chips.slot.cart.native()?.megasd_state()
    }

    /// Install the session's enabled cheat patches on the cartridge
    /// ROM read path. Session state only: nothing is serialized.
    pub fn set_cheats(&mut self, patches: &top_cheats::Patches) -> top_cheats::Support {
        top_cheats::Support {
            rom: self
                .access(&crate::md::OWNER_KEY)
                .with_auxiliary(|m| m.set_cheats(patches)),
            ram: !self.is_pbc(),
        }
    }

    /// Apply one field of cheat RAM writes at the current cut through
    /// the page-import barrier. Returns true when a page changed, for
    /// the caller's integrity bookkeeping.
    pub fn apply_cheat_ram(&mut self, patches: &top_cheats::Patches) -> bool {
        let pages = self.machine().cheat_ram_pages(patches);
        let mut changed = false;
        for (id, page, bytes) in pages {
            changed |= self
                .access(&crate::md::OWNER_KEY)
                .patch_page(id, page, &bytes)
                .unwrap_or(false);
        }
        changed
    }

    /// # Errors
    /// Returns `CartError::NoNativeInterface` when the native MD cartridge interface is absent.
    pub fn cartridge_board(&self) -> Result<top_cart::Board, CartError> {
        self.machine().cartridge_board()
    }

    #[must_use]
    pub fn md_options(&self) -> MdOptions {
        self.machine().config.options
    }

    /// Canonical audio contract. Movie/netplay compatibility must compare this
    /// alongside the configuration fingerprint and behaviour epoch, including
    /// after a migrated File load. This key is also part of hashed state.
    #[must_use]
    pub const fn audio_projection(&self) -> top_audio::MdProjection {
        self.machine().audio_projection()
    }

    /// Whether both XBAND cartridge slots are populated.
    #[must_use]
    pub fn is_xband_pair(&self) -> bool {
        self.cartridge_board()
            .is_ok_and(|board| board.mapper == top_cart::Mapper::Xband)
            && matches!(
                self.machine().config.media,
                MediaConfig::Native {
                    xband_game: Some(_),
                    ..
                }
            )
    }

    /// Whether this composition enables the disconnected XBAND modem hypothesis.
    #[must_use]
    pub fn xband_offline(&self) -> bool {
        self.is_xband_pair()
            && self
                .machine()
                .config
                .options
                .hacks()
                .used(HackId::XbandOffline)
    }

    /// Drain the observation of a completed HACK-0022 modem-status read.
    pub fn take_xband_offline_firing(&mut self) -> bool {
        self.access(&crate::md::OWNER_KEY)
            .with_auxiliary(|m| m.chips.slot.cart_hack_firing.take())
            .is_some_and(|id| id == HackId::XbandOffline)
    }

    /// Identity of the complete mounted machine for state and replay.
    #[must_use]
    pub const fn configuration_fingerprint(&self) -> [u8; 16] {
        self.state().configuration_fingerprint()
    }

    /// Whether this system was constructed with the original converter.
    #[must_use]
    pub const fn is_pbc(&self) -> bool {
        self.machine().config.is_pbc()
    }

    /// The SMS cartridge board mounted in the original converter, or `None`
    /// for native Mega Drive sessions.
    #[must_use]
    pub const fn pbc_board(&self) -> Option<top_cart::sms::Board> {
        match &self.machine().config.media {
            MediaConfig::Pbc { cart, .. } => Some(*cart),
            MediaConfig::Native { .. } => None,
        }
    }

    /// The SMS battery identity and live bytes for a PBC cartridge.
    #[must_use]
    pub fn pbc_battery_save(&self) -> Option<top_cart::sms::BatterySave<'_>> {
        match &self.machine().chips.slot.cart {
            Media::Pbc(media) => media.cart.battery_save(),
            Media::Native(_) => None,
        }
    }

    /// Read-only view of a PBC cartridge's RAM (battery-backed or volatile).
    /// Returns an empty slice when no PBC cartridge or cart RAM is present.
    #[must_use]
    pub fn pbc_cart_ram(&self) -> &[u8] {
        match &self.machine().chips.slot.cart {
            Media::Pbc(media) => media.cart.sram().map_or(&[], MemBlock::bytes),
            Media::Native(_) => &[],
        }
    }

    /// Accuracy qualifier for the MD/PBC compatibility raster.
    #[must_use]
    pub fn video_accuracy_label(&self) -> Option<&'static str> {
        self.machine()
            .config
            .is_pbc()
            .then_some(pbc::PBC_VIDEO_ACCURACY)
    }

    /// The derived palette mirror word for a CRAM index.
    #[must_use]
    pub fn debug_palette_word(&self, index: u8) -> Option<u16> {
        self.machine().chips.console.vdp.debug_palette_word(index)
    }

    /// Explicit debugger mutation; the session owns field-boundary admission.
    /// Returns `false` when nothing was written: an index out of range, a
    /// word already stored, or a machine inside an unfinished run.
    pub fn debug_set_cram(&mut self, index: u8, word: u16) -> bool {
        self.access(&crate::md::OWNER_KEY)
            .edit_with(
                |_| (),
                |m| {
                    let written = m.chips.console.vdp.debug_set_cram(index, word);
                    Ok((written, written))
                },
            )
            .unwrap_or(false)
    }

    /// Side-effect-free VDP storage at this system cut.
    #[must_use]
    pub fn debug_vdp(&self) -> top_vdp::DebugView<'_> {
        self.machine().chips.console.vdp.debug_view()
    }

    /// Side-effect-free VDP FIFO/DMA snapshot at this system cut (M4-1).
    #[must_use]
    pub fn debug_fifo_view(&self) -> top_vdp::FifoView {
        self.machine().chips.console.vdp.fifo_view()
    }

    #[must_use]
    pub fn video_hacks(&self) -> VideoHacks {
        self.machine().video_hacks_at()
    }

    pub(super) fn stage_output(&mut self) {
        self.access(&crate::md::OWNER_KEY)
            .with_auxiliary(MdMachine::stage_output);
    }

    pub(super) fn publish_output<R>(
        &mut self,
        outcome: &RunOutcome<R>,
        video: &mut impl FrameSink,
        audio: &mut impl AudioSink,
    ) -> Option<MdOutput> {
        self.access(&crate::md::OWNER_KEY)
            .with_auxiliary(|m| m.publish_output(outcome, video, audio))
    }
}

impl MdOutput {
    /// Reserve staging capacity for a run with at most these counts.
    #[must_use]
    pub fn with_capacity(spans: usize, codes: usize, pcm: usize) -> Self {
        Self {
            spans: alloc::vec::Vec::with_capacity(spans),
            codes: alloc::vec::Vec::with_capacity(codes),
            audio: alloc::vec::Vec::with_capacity(pcm),
            ..Self::default()
        }
    }

    /// Enable resolved per-dot palette attribution; disabling releases its storage.
    pub fn capture_palette(&mut self, enable: bool) {
        if enable {
            self.palette
                .get_or_insert_with(alloc::vec::Vec::new)
                .clear();
        } else {
            self.palette = None;
        }
    }

    /// Retained attribution capacity; zero while capture is disabled.
    #[must_use]
    pub fn palette_capture_capacity(&self) -> usize {
        self.palette.as_ref().map_or(0, alloc::vec::Vec::capacity)
    }

    /// Check rendered dots against the live backdrop in subsequent captures.
    pub fn compare_backdrop(&mut self, enable: bool) {
        self.compare_backdrop = enable;
    }

    /// Whether the last captured interval rendered any non-backdrop code.
    #[must_use]
    pub fn non_backdrop(&self) -> bool {
        self.non_backdrop
    }

    /// Whether the last captured interval wrote a byte of parallel save RAM.
    #[must_use]
    pub fn sram_written(&self) -> bool {
        self.sram_written
    }

    pub(crate) fn clear_staging(&mut self) {
        self.spans.clear();
        self.codes.clear();
        self.audio.clear();
    }
}

#[cfg(test)]
mod xband_test;

impl Chips {
    fn pwm_audio(&mut self, at: u64) -> &mut crate::x32::pwm::Integration {
        debug_assert!(!matches!(self.av.expansion, chips::Expansion::MegaSd(_)));
        self.sound_to((), at);
        self.pwm_channel()
    }

    /// The adapter's stem, opened at the last mixed frame if it is not yet.
    pub(super) fn pwm_channel(&mut self) -> &mut crate::x32::pwm::Integration {
        let first = self.console.timing.audio.index().saturating_sub(1);
        let previous = top_audio::grid_tick(first, self.console.tick_rate());
        self.av.pwm_channel(previous)
    }
}

impl crate::x32::cooperative::Host for Chips {
    fn cart(&mut self, req: &top_bus::CycleReq, offset: u32, at: u64) -> u32 {
        self.slot.read_sh_cart(req, offset, at).unwrap_or(0xffff)
    }

    fn cart_line(&self, offset: u32) -> Option<[u8; 16]> {
        if self.slot.pcb_ram_cart.is_some() {
            return None;
        }
        self.slot
            .cart
            .native()?
            .rom_run(offset, 16)?
            .try_into()
            .ok()
    }

    fn pro_cart(&mut self, req: &top_bus::CycleReq, offset: u32, at: u64) -> u32 {
        self.slot
            .pro
            .as_deref_mut()
            .expect("mounted PRO")
            .sh_access(req, offset, at)
    }

    fn pro_bootable(&self) -> bool {
        self.slot
            .pro
            .as_deref()
            .is_some_and(crate::x32::pro::Cart::bootable)
    }
    fn pwm_config(&mut self, at: u64, period: u16, source: [i16; 2], next: Option<u64>) {
        self.av
            .stage_pulse(chips::Pulse::configure(at, period, source, next));
    }
    fn pwm_sample(&mut self, at: u64, period: u16, source: [i16; 2]) {
        self.av.stage_pulse(chips::Pulse::frame(at, period, source));
    }
}

impl MdMachine {
    pub(crate) fn cooperative_tail<const PRO: bool>(
        &mut self,
        x: &mut crate::x32::XIsland,
        map: &mut crate::x32::map::Map,
        at: u64,
        exec: &mut crate::Execution<'_, impl Exec>,
    ) {
        let hooks = exec.exec.hooks();
        x.catch_up(map, &mut self.chips, at, hooks, exec);
        let _tail = hooks.scope(Stage::MdTail);
        self.chips.sound_to_board::<_, PRO>(hooks, at);
        // The composed machine drains PWM at the joint audio flush.
        debug_assert!(
            self.chips.av.cd_mix_mode == chips::CdMixMode::Combined
                || self.chips.av.pwm_events.is_empty()
        );
    }
}

#[cfg(test)]
mod custom_hack_tests {
    use super::*;

    /// The custom mask is part of the File fingerprint, so it keeps the value
    /// it had while HACK-0006 was on by default.
    #[test]
    fn retired_sat_hypothesis_does_not_move_the_fingerprint() {
        let custom = |hacks, pbc| {
            MdOptions {
                video_hacks: Some(hacks),
                ..MdOptions::default()
            }
            .custom_hacks(pbc)
        };
        for on in [false, true] {
            let md = MdOptions::DEFAULT_HACKS.with(HackId::OddSatWrite, on);
            let pbc = VideoHacks::PBC_DEFAULT.with(HackId::OddSatWrite, on);
            assert_eq!(custom(md, false), None);
            assert_eq!(custom(pbc, true), None);
            let old = VideoHacks::STRICT
                .with(HackId::OddSatWrite, true)
                .with(HackId::DebugForcing, true)
                .with(HackId::DebugUnresolved, true);
            assert_eq!(
                custom(md.with(HackId::DisplayTransition, false), false),
                Some(old)
            );
            assert_eq!(
                custom(pbc.with(HackId::DisplayTransition, false), true),
                Some(old.with(HackId::PbcMode4SlotPhase, true))
            );
        }
    }
}

#[cfg(test)]
mod combined_audio_tests {
    use super::*;
    use top_audio::{PcmInput, grid_tick};
    use top_time::Epoch;

    const PCM: Epoch = Epoch::new(0, 0, 1, 2, 0).unwrap();
    const DRIVE: Epoch = Epoch::new(0, 0, 1, 1, 0).unwrap();
    const HZ: u64 = chips::ticks_per_second(false);

    fn machine() -> MdMachine {
        let (mut md, _) = MdMachine::build(
            Board::EARLY_NTSC,
            Image::from_raw(alloc::vec![0; 0x200].into_boxed_slice()),
            Box::default(),
            &[],
            MdOptions::default(),
        )
        .unwrap();
        md.restore_pcm(PcmInput::SILENT, PCM);
        md.restore_cdda(PcmInput::SILENT, DRIVE);
        md.enable_cd_pwm_mix();
        md
    }

    fn start(md: &mut MdMachine) {
        md.change_pcm(0, PCM, [4000, -5000]);
        md.change_cdda(0, DRIVE, [12001, -10003]);
        md.pwm_configure(0, 137, [33, -34], None);
    }

    fn pwm_edge(md: &mut MdMachine, at: u64) {
        md.pwm_configure(at, 189, [111, -90], None);
        md.pwm_frame(at, 189, [-62, 56]);
    }

    fn finish(md: &mut MdMachine, at: u64) {
        md.chips.sound_to((), at);
        md.flush_cd_audio(());
    }

    #[test]
    fn mld_disc_overload_has_headroom_for_opposite_pcm_and_a_grid_tie() {
        let mut md = machine();
        md.chips.av.expansion = chips::Expansion::Cdda;
        md.chips.av.cd_mix_mode = chips::CdMixMode::Deferred;
        md.chips.console.mix.fm_percent = 0;
        md.chips.console.mix.psg_percent = 0;
        md.stage_output();
        md.change_pcm_deferred(0, PCM, [-20000, 20000]);
        md.chips.sound_to((), grid_tick(4, HZ));
        let mut inputs = [PcmInput::SILENT; 2];
        md.join_ld_audio(
            &mut inputs,
            DRIVE,
            [
                (0, DRIVE, [[25000, -25000]; 2]),
                (grid_tick(1, HZ), DRIVE, [[30000, -30000]; 2]),
            ]
            .into_iter(),
        );
        md.flush_cd_audio(());
        let frames = md.chips.av.output.unwrap().audio;
        assert_eq!(frames[1], [30000, -30000]);
        assert_eq!(frames[2], [i16::MAX, i16::MIN]);
    }

    #[test]
    fn combined_audio_matches_with_lagging_cd_and_pwm_at_a_grid_tie() {
        let at = grid_tick(2, HZ);
        let end = grid_tick(6, HZ);
        let build = || {
            let mut md = machine();
            md.chips.console.mix.fm_percent = 0;
            md.chips.console.mix.psg_percent = 0;
            md.stage_output();
            start(&mut md);
            md
        };
        let mut immediate = build();
        finish(&mut immediate, at);
        immediate.change_pcm(at * 2 - 1, PCM, [-8000, 7000]);
        immediate.change_cdda(at, DRIVE, [-12004, 10008]);
        pwm_edge(&mut immediate, at);
        finish(&mut immediate, end);

        let mut deferred = build();
        deferred.set_defer_cd_mix(true);
        deferred.chips.sound_to((), end);
        deferred.set_defer_cd_mix(false);
        assert!(deferred.chips.av.output.as_ref().unwrap().audio.is_empty());
        assert_eq!(deferred.pwm_integration().unwrap().grid(), 0);
        deferred.change_pcm_deferred(at * 2 - 1, PCM, [-8000, 7000]);
        deferred.change_cdda_deferred(at, DRIVE, [-12004, 10008]);
        pwm_edge(&mut deferred, at);
        finish(&mut deferred, end);

        let actual = deferred.chips.av.output.take().unwrap();
        assert_eq!(actual.first, 0);
        assert_eq!(actual.audio.len(), 6);
        assert_eq!(actual.audio, immediate.chips.av.output.unwrap().audio);
        let mut pwm = top_audio::PwmReconstruction::new(0);
        pwm.configure(0, 137, [33, -34], None, false);
        let _ = pwm.sample(0, false);
        let pwm_frame = pwm.sample(grid_tick(1, HZ), false);
        assert_ne!(pwm_frame, [0; 2]);
        assert_eq!(
            actual.audio[1].map(i32::from),
            [4000 + pwm_frame[0], -5000 + pwm_frame[1]]
        );
        // CD-DA is still in the FIR delay. PCM's new hold covers the final
        // half tick. PWM's freshly reset interpolator outputs zero.
        assert_eq!(actual.audio[2], [3998, -4999]);
        assert_eq!(deferred.pwm_integration().unwrap().grid(), grid_tick(5, HZ));
    }

    #[test]
    fn combined_audio_restores_history_on_both_sides_of_a_cdda_level_change() {
        fn restore_audio(from: &MdMachine, to: &mut MdMachine) {
            // These are the scalar hooks used by the CD and X owners.
            to.load_scalars(&from.seed());
            to.restore_pcm(from.pcm_input(), PCM);
            to.restore_cdda(from.cdda_input(), DRIVE);
            to.restore_pwm(from.pwm_integration());
        }

        let mut continuous = machine();
        let mut restored = machine();
        for md in [&mut continuous, &mut restored] {
            // Audible PSG, even during the prefix with no capture.
            md.chips.console.psg.write(0x90);
            start(md);
        }
        let sector = grid_tick(640, HZ);
        let end = grid_tick(710, HZ);
        let change = |md: &mut MdMachine| {
            md.change_cdda(sector, DRIVE, [-12004, 10008]);
            pwm_edge(md, sector);
        };
        continuous.stage_output();
        finish(&mut continuous, sector);
        finish(&mut restored, sector);
        let mut before_edge = machine();
        restore_audio(&restored, &mut before_edge);
        for md in [&mut continuous, &mut before_edge] {
            change(md);
            // At this cut the equal-edge changes are recorded, but the
            // sample at the boundary remains pending.
            finish(md, sector);
        }
        let mut after_edge = machine();
        restore_audio(&before_edge, &mut after_edge);
        finish(&mut continuous, end);
        let expected = continuous.chips.av.output.unwrap().audio;
        for md in [&mut before_edge, &mut after_edge] {
            md.stage_output();
            finish(md, end);
            let actual = md.chips.av.output.take().unwrap();
            assert_eq!(actual.first, 640);
            assert_eq!(actual.audio, expected[640..]);
        }
    }
}
