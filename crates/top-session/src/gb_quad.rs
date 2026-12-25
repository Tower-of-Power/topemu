// SPDX-License-Identifier: MPL-2.0
//! Four ordered Game Boy seats with independent confirmed battery images.

use alloc::{boxed::Box, string::String, vec, vec::Vec};
use core::{fmt::Write as _, num::NonZeroU64};

pub use top_core::gb::{
    GbQuadExt,
    dmg07::{Dmg07Options, GbQuad, GbQuadSeat},
};
use top_core::{
    Play, RunOutcome as CoreOutcome, System,
    av::{self, PixelCode},
    gb::{
        Gb, GbInput, GbProfile,
        dmg07::{GbQuadIdentity, GbQuadMachine, GbQuadOutput, QUAD_DELIVERY_TICKS},
        gb_buttons,
        pair::{GbSeat, LcdState},
    },
};
use top_host_api::{
    AvInfo, ControlError, CoreInfo, CoreSession, DevicePath, EnhancementClass, EventError,
    ExecutionPhase, FieldInfo, FrameOutputs, FrameRef, HostEvent, HostEventKind, IntegrityReport,
    LayerTap, Level, MediaControl, MemoryDescriptor, MemoryMap, OptionDef, OptionSet, OptionValue,
    PixelFormat, PortDevice, PortSet, Probe, Ratio, ResetKind, RunControl, RunOutcome, SessionCaps,
    StateContext, StateError, StateSink, StateSource, StateToken, Time, VideoOut,
    clock::ClockReading, controls::admit_path,
};
use top_state::Scratch;

use crate::{
    WriteAck,
    gb::CartClock,
    gb_pair::{GbPairSaveWrite, gb_seat_save_filename},
    md::event_error,
    system::stopped,
};

mod rewind;

pub use crate::gb_pair::GB_AUDIO_FOCUS_KEY;
pub const GB_QUAD_CABLE_KEYS: [&str; 4] = [
    "gb.link.dmg07.cable.a",
    "gb.link.dmg07.cable.b",
    "gb.link.dmg07.cable.c",
    "gb.link.dmg07.cable.d",
];
const WIDTH: usize = 160;
const HEIGHT: usize = 144;
const GAP: usize = 8;
const GRID_WIDTH: usize = WIDTH * 2 + GAP;
const GRID_HEIGHT: usize = HEIGHT * 2 + GAP;
const SAMPLE_RATE: Ratio = ratio(48_000, 1);
const NATIVE_HZ: NonZeroU64 = NonZeroU64::new(16_777_216).unwrap();
const CAPS: SessionCaps = SessionCaps {
    probe: false,
    layers: false,
    timestamped_input: true,
    managed_states: false,
    determinism_claim: true,
    preserves_state_on_load_failure: System::<GbQuad>::PRESERVES_STATE_ON_LOAD_FAILURE,
};

const fn ratio(numerator: u64, denominator: u64) -> Ratio {
    Ratio {
        numerator,
        denominator: match NonZeroU64::new(denominator) {
            Some(value) => value,
            None => NonZeroU64::MIN,
        },
    }
}

#[derive(Default)]
struct Writer {
    queued: Option<GbPairSaveWrite>,
    flight: Option<GbPairSaveWrite>,
    ignored_generation: Option<u64>,
    next_id: u64,
}

impl Writer {
    fn queue(&mut self, bytes: Vec<u8>) {
        self.queued = Some(GbPairSaveWrite {
            id: self.next_id,
            bytes,
        });
        self.next_id = self.next_id.wrapping_add(1);
    }
}

#[derive(Default)]
struct Samples {
    first: u64,
    frames: Vec<[i16; 2]>,
}

struct FocusedOutput<'a> {
    seat: GbQuadSeat,
    silence: bool,
    samples: &'a mut Samples,
}

impl GbQuadOutput for FocusedOutput<'_> {
    fn pcm(&mut self, seat: GbQuadSeat, batch: av::PcmBatch<'_>) {
        if seat != self.seat {
            return;
        }
        let frames = &mut self.samples.frames;
        if frames.is_empty() {
            self.samples.first = batch.first;
        }
        if self.silence {
            frames.resize(frames.len() + batch.frames.len(), [0; 2]);
        } else {
            frames.extend_from_slice(batch.frames);
        }
    }
}

pub struct GbQuadSession {
    system: Box<System<GbQuad>>,
    scratch: Box<Scratch<GbQuadMachine>>,
    identity: GbQuadIdentity,
    captured_audio: Samples,
    capture_phase: Option<ExecutionPhase>,
    audio: Samples,
    pixels: Vec<u8>,
    info: CoreInfo,
    field: Option<FieldInfo>,
    pad: [PortDevice; 1],
    focus: GbQuadSeat,
    schema: [OptionDef; 1],
    levels: Vec<Level>,
    writers: [Writer; 4],
    clocks: [CartClock; 4],
    saves_detached: bool,
    unconfirmed_timeline: bool,
    movie: Option<GbQuadMovie>,
    rewind: Option<crate::history::History<GbQuadMachine>>,
}

impl GbQuadSession {
    #[must_use]
    pub fn from_gb_quad_system(system: System<GbQuad>) -> Self {
        let scratch = Box::new(system.state_scratch());
        let identity = system.gb_quad_identity();
        let mut session = Self {
            system: Box::new(system),
            scratch,
            identity,
            captured_audio: Samples::default(),
            capture_phase: None,
            audio: Samples::default(),
            pixels: vec![0; GRID_WIDTH * GRID_HEIGHT * 4],
            info: CoreInfo {
                name: "TopEmu".into(),
                version: env!("CARGO_PKG_VERSION").into(),
                build_id: env!("CARGO_PKG_VERSION").into(),
                systems: vec!["gb".into(), "gbc".into()],
                content_types: vec!["gb".into(), "gbc".into()],
            },
            field: None,
            pad: [PortDevice {
                id: 1,
                label: "Game Boy controls".into(),
            }],
            focus: GbQuadSeat::A,
            schema: [OptionDef {
                key: GB_AUDIO_FOCUS_KEY.into(),
                label: "Audio focus".into(),
                description: "Choose the seat heard through the stereo output.".into(),
                category: None,
                values: GbQuadSeat::ALL
                    .map(|seat| OptionValue {
                        key: seat.key().into(),
                        label: seat.label().into(),
                    })
                    .into(),
                default: "a".into(),
                takes_effect_on_load: false,
                enhancement: Some(EnhancementClass::FinalPresentation),
            }],
            levels: Vec::new(),
            writers: core::array::from_fn(|_| Writer::default()),
            clocks: Default::default(),
            saves_detached: false,
            unconfirmed_timeline: false,
            movie: None,
            rewind: None,
        };
        session.refresh_presentation();
        session
    }

    #[must_use]
    pub fn cut(&self) -> Time {
        self.system.cut()
    }

    #[must_use]
    pub const fn ticks_per_second(&self) -> NonZeroU64 {
        NATIVE_HZ
    }

    #[must_use]
    pub const fn session_identity(&self) -> GbQuadIdentity {
        self.identity
    }

    #[must_use]
    pub const fn system(&self) -> &System<GbQuad> {
        &self.system
    }

    pub const fn set_audio_focus(&mut self, focus: GbQuadSeat) {
        self.focus = focus;
    }

    /// Take over the clock of a seat, as [`CartClock::open`] started it.
    pub fn set_clock(&mut self, seat: GbQuadSeat, mut clock: CartClock) {
        clock.replaced();
        if let Some(cart) = self.system.gb_quad_cart(seat) {
            clock.follow(cart, self.system.cut());
        }
        self.clocks[seat as usize] = clock;
    }

    /// The clock of each cartridge that has one, for the player.
    #[must_use]
    pub fn clock_readings(&self) -> Vec<ClockReading> {
        let read = |seat: GbQuadSeat| {
            let path = DevicePath::port(seat as u32);
            self.clocks[seat as usize].reading(self.system.gb_quad_cart(seat)?, path)
        };
        GbQuadSeat::ALL.into_iter().filter_map(read).collect()
    }

    /// Tell the host's time now, in UTC seconds. It is for the stamps of the
    /// next saves only.
    pub fn set_save_epoch(&mut self, epoch: u64) {
        for clock in &mut self.clocks {
            clock.set_host_time(epoch);
        }
    }

    /// The session ends: write a clock that only ticked since the last write.
    pub fn save_clock(&mut self, seat: GbQuadSeat) {
        if self.clocks[seat as usize].runs() {
            self.confirm_save(seat, true);
        }
    }

    #[must_use]
    pub fn battery_save_filename(&self, seat: GbQuadSeat) -> Option<String> {
        let (params, digest) = self.identity.seats[seat as usize]?;
        if !params.cart.battery {
            return None;
        }
        let mut stem = String::new();
        for byte in digest {
            let _ = write!(stem, "{byte:02x}");
        }
        let (profile, mapper, ram) = (
            params.profile as u8,
            params.cart.mapper as u8,
            params.cart.ram_bytes,
        );
        let _ = write!(stem, "-{profile:02x}-{mapper:02x}-{ram:x}");
        Some(slot_name(&stem, seat))
    }

    #[must_use]
    pub fn take_save_write(&mut self, seat: GbQuadSeat) -> Option<GbPairSaveWrite> {
        let writer = &mut self.writers[seat as usize];
        if writer.flight.is_some() {
            return None;
        }
        let write = writer.queued.take()?;
        writer.flight = Some(write.clone());
        Some(write)
    }

    pub fn acknowledge_save(&mut self, seat: GbQuadSeat, id: u64, ack: WriteAck) {
        let writer = &mut self.writers[seat as usize];
        if let Some(write) = writer.flight.take_if(|job| job.id == id)
            && ack == WriteAck::Incomplete
            && writer.queued.is_none()
        {
            writer.queued = Some(write);
        }
    }

    fn confirm_saves(&mut self) {
        for seat in GbQuadSeat::ALL {
            self.confirm_save(seat, false);
        }
    }

    fn confirm_save(&mut self, seat: GbQuadSeat, force: bool) {
        if self.saves_detached || self.unconfirmed_timeline {
            return;
        }
        let Some(cart) = self
            .system
            .gb_quad_cart(seat)
            .filter(|cart| cart.config().battery)
        else {
            return;
        };
        let cut = self.system.cut();
        let clock = &mut self.clocks[seat as usize];
        clock.follow(cart, cut);
        let writer = &mut self.writers[seat as usize];
        let due = cart
            .dirty_generation()
            .is_some_and(|dirty| writer.ignored_generation != Some(dirty));
        if !force && !due {
            return;
        }
        let snapshot = cart.durable_now();
        if let Ok(bytes) = clock.encode(cart, &snapshot, cut, NATIVE_HZ) {
            writer.queue(bytes);
            let _ = self.system.gb_quad_confirm_saved(seat, snapshot.generation);
        }
    }

    /// Drive one exclusive advance, capped at the next delivery boundary.
    ///
    /// # Errors
    /// Rejects an invalid or reversed target.
    pub fn advance_to(&mut self, target: Time, phase: ExecutionPhase) -> Result<bool, StateError> {
        let from = self.cut();
        if target.domain != from.domain || target.edge < from.edge || target.edge == u64::MAX {
            return Err(StateError::Invalid);
        }
        if target == from {
            return Ok(false);
        }
        let delivery = self.system.gb_quad_next_cut();
        if self.capture_phase != Some(phase) {
            self.captured_audio.frames.clear();
            self.capture_phase = Some(phase);
        }
        let silence = self.identity.seats[self.focus as usize].is_none();
        let mut output = FocusedOutput {
            seat: if silence { GbQuadSeat::A } else { self.focus },
            silence,
            samples: &mut self.captured_audio,
        };
        let CoreOutcome::Reached(cut) = self.system.gb_quad_run(&mut Play, target, &mut output)
        else {
            return Err(StateError::Invalid);
        };
        self.unconfirmed_timeline |= phase != ExecutionPhase::Retained;
        if cut != delivery {
            return Ok(false);
        }
        self.finish_slice(phase);
        Ok(true)
    }

    fn finish_slice(&mut self, phase: ExecutionPhase) {
        let cut = self.cut();
        let start =
            Time::gb(cut.edge.saturating_sub(1) / QUAD_DELIVERY_TICKS * QUAD_DELIVERY_TICKS);
        let expected = (u128::from(start.edge) * 375).saturating_sub(1) / 131_072;
        self.field = Some(FieldInfo {
            index: start.edge / QUAD_DELIVERY_TICKS,
            start,
            end: cut,
            parity: av::Parity::Progressive,
            aligned: true,
            start_cut: None,
            complete: u128::from(self.captured_audio.first) == expected,
            standard: av::VideoStandard::Ntsc,
            aperture: av::Aperture::FullRaster,
        });
        core::mem::swap(&mut self.audio, &mut self.captured_audio);
        self.captured_audio.frames.clear();
        self.refresh_presentation();
        if phase == ExecutionPhase::Retained {
            self.confirm_saves();
        }
    }

    fn refresh_presentation(&mut self) {
        self.levels.clear();
        for seat in GbQuadSeat::ALL {
            let i = seat as usize;
            self.levels.extend(self.system.gb_quad_rumble(seat));
            let x = i % 2 * (WIDTH + GAP);
            let y = i / 2 * (HEIGHT + GAP);
            let panel = self.system.gb_quad_lcd(seat).zip(self.identity.seats[i]);
            for row in 0..HEIGHT {
                let start = ((y + row) * GRID_WIDTH + x) * 4;
                let output = &mut self.pixels[start..start + WIDTH * 4];
                if let Some((lcd, (params, _))) = panel.as_ref() {
                    let source = &lcd.pixels[row * WIDTH * 4..(row + 1) * WIDTH * 4];
                    for (dst, src) in output.chunks_exact_mut(4).zip(source.chunks_exact(4)) {
                        let code = u32::from_le_bytes([src[0], src[1], src[2], src[3]]);
                        dst.copy_from_slice(
                            &lcd_rgb(code, lcd.state, params.profile).to_ne_bytes(),
                        );
                    }
                } else {
                    for pixel in output.chunks_exact_mut(4) {
                        pixel.copy_from_slice(&0x0020_2020_u32.to_ne_bytes());
                    }
                }
            }
        }
    }

    #[must_use]
    pub fn picture(&self) -> FrameRef<'_> {
        FrameRef {
            pixels: &self.pixels,
            width: u32::try_from(GRID_WIDTH).unwrap_or_default(),
            height: u32::try_from(GRID_HEIGHT).unwrap_or_default(),
            pitch: u32::try_from(GRID_WIDTH * 4).unwrap_or_default(),
            format: PixelFormat::Xrgb8888,
            aspect: ratio(41, 37),
            field: self.field.as_ref(),
        }
    }

    fn dispatch(&mut self, at: Time, kind: &HostEventKind) -> Result<(), EventError> {
        match kind {
            HostEventKind::Pad { port, buttons } => {
                let seat = usize::try_from(*port)
                    .ok()
                    .and_then(|i| GbQuadSeat::ALL.get(i))
                    .copied()
                    .ok_or(EventError::Unsupported)?;
                self.system
                    .gb_quad_submit(seat, at, GbInput::Buttons(pad_bits(*buttons)))
                    .map_err(event_error)
            }
            HostEventKind::Reset(ResetKind::Soft) if at == self.cut() => {
                self.system.gb_quad_reset().map_err(event_error)
            }
            HostEventKind::Option { key, value } if at == self.cut() => self.set_option(key, value),
            HostEventKind::Clock { path, act } => {
                admit_path(self.cut(), Some(at), *path)?;
                let seat = GbQuadSeat::ALL
                    .into_iter()
                    .find(|seat| *path == DevicePath::port(*seat as u32))
                    .ok_or(EventError::Unsupported)?;
                self.system
                    .gb_quad_change_clock(seat, *act)
                    .map_err(event_error)
            }
            _ => Err(EventError::Unsupported),
        }
    }

    fn set_option(&mut self, key: &str, value: &str) -> Result<(), EventError> {
        if key == GB_AUDIO_FOCUS_KEY {
            self.focus = GbQuadSeat::ALL
                .into_iter()
                .find(|seat| seat.key() == value)
                .ok_or(EventError::Unsupported)?;
            return Ok(());
        }
        let i = GB_QUAD_CABLE_KEYS
            .iter()
            .position(|cable| *cable == key)
            .ok_or(EventError::Unsupported)?;
        let connected = match value {
            "connected" => true,
            "disconnected" => false,
            _ => return Err(EventError::Unsupported),
        };
        self.system
            .gb_quad_set_cable(GbQuadSeat::ALL[i], connected)
            .map_err(|_| EventError::Refused)
    }

    /// Snapshot one atomic quad cut.
    ///
    /// # Errors
    /// Rejects an unencodable or provisional cut.
    pub fn save_bytes(&mut self) -> Result<Vec<u8>, StateError> {
        let mut bytes = vec![0; self.system.gb_quad_state_len()];
        self.system
            .gb_quad_encode(&mut bytes, &mut self.scratch)
            .map_err(state_error)?;
        Ok(bytes)
    }

    /// Restore a quad cut. Previously confirmed saves remain host-owned.
    ///
    /// # Errors
    /// Rejects a corrupted or incompatible snapshot.
    pub fn load_bytes(&mut self, ctx: StateContext, bytes: &[u8]) -> Result<(), StateError> {
        self.system
            .gb_quad_decode(bytes, &mut self.scratch)
            .map_err(state_error)?;
        if let Some(history) = &mut self.rewind {
            history.forget();
        }
        self.restored();
        for seat in GbQuadSeat::ALL {
            self.writers[seat as usize].ignored_generation = self
                .system
                .gb_quad_cart(seat)
                .and_then(top_core::gb::GbCart::dirty_generation);
        }
        for clock in &mut self.clocks {
            clock.replaced();
        }
        if ctx == StateContext::File {
            self.saves_detached = true;
            self.movie = None;
        }
        Ok(())
    }

    /// Drop the output of the replaced timeline and show the restored cut.
    fn restored(&mut self) {
        self.captured_audio.frames.clear();
        self.capture_phase = None;
        self.audio = Samples::default();
        self.field = None;
        self.unconfirmed_timeline = false;
        self.refresh_presentation();
    }

    /// Begin recording admissions at the current cut.
    ///
    /// # Errors
    /// Rejects a second recording or an unencodable checkpoint.
    pub fn begin_movie(&mut self) -> Result<(), StateError> {
        if self.movie.is_some() {
            return Err(StateError::Invalid);
        }
        self.movie = Some(GbQuadMovie {
            checkpoint: self.save_bytes()?,
            identity: self.identity,
            entries: Vec::new(),
        });
        Ok(())
    }

    pub fn finish_movie(&mut self) -> Option<GbQuadMovie> {
        self.movie.take()
    }
}

fn lcd_rgb(code: u32, state: LcdState, profile: GbProfile) -> u32 {
    if state == LcdState::Blanked || code & PixelCode::SOURCE_BLANK != 0 {
        return if profile.is_monochrome() {
            0x00f3_f1df
        } else {
            0x00ff_ffff
        };
    }
    if code & (1 << 16) == 0 {
        return [0x00e8_edcd, 0x00a8_b676, 0x0059_6c49, 0x0022_2d25][(code & 3) as usize];
    }
    let expand = |shift| {
        let channel = (code >> shift) & 31;
        channel << 3 | channel >> 2
    };
    (expand(0u32) << 16) | (expand(5) << 8) | expand(10)
}

const fn state_error(error: top_state::StateError) -> StateError {
    match error {
        top_state::StateError::Identity | top_state::StateError::Layout => StateError::Incompatible,
        top_state::StateError::IncompatibleOption(reason) => StateError::IncompatibleOption(reason),
        _ => StateError::Invalid,
    }
}

/// Derive the same battery key before coupling a standalone console.
#[must_use]
pub fn gb_quad_save_filename(system: &System<Gb>, seat: GbQuadSeat) -> Option<String> {
    let standalone = gb_seat_save_filename(system, GbSeat::A)?;
    Some(slot_name(standalone.strip_suffix(".sav")?, seat))
}

fn slot_name(stem: &str, seat: GbQuadSeat) -> String {
    if seat == GbQuadSeat::A {
        alloc::format!("{stem}.sav")
    } else {
        alloc::format!("{stem}-link-{}.sav", seat.key())
    }
}

fn pad_bits(buttons: u16) -> u8 {
    let mapping = [
        (7, gb_buttons::RIGHT),
        (6, gb_buttons::LEFT),
        (4, gb_buttons::UP),
        (5, gb_buttons::DOWN),
        (8, gb_buttons::A),
        (0, gb_buttons::B),
        (2, gb_buttons::SELECT),
        (3, gb_buttons::START),
    ];
    mapping.into_iter().fold(0, |mask, (id, gb)| {
        mask | if buttons & (1 << id) != 0 { gb } else { 0 }
    })
}

impl CoreSession for GbQuadSession {
    fn info(&self) -> &CoreInfo {
        &self.info
    }
    fn caps(&self) -> &SessionCaps {
        &CAPS
    }

    fn av_info(&self) -> AvInfo {
        let picture = self.picture();
        AvInfo {
            width: picture.width,
            height: picture.height,
            max_width: picture.width,
            max_height: picture.height,
            aspect: picture.aspect,
            fps: ratio(262_144, 4_389),
            sample_rate: SAMPLE_RATE,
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
        Some(&self.levels)
    }
    fn probe(&mut self) -> Option<&mut dyn Probe> {
        None
    }
    fn layers(&mut self) -> Option<&mut dyn LayerTap> {
        None
    }

    fn push_event(&mut self, ev: HostEvent) -> Result<(), EventError> {
        let accepted_at = self.cut();
        let at = ev.at.unwrap_or(accepted_at);
        self.dispatch(at, &ev.kind)?;
        if let Some(movie) = &mut self.movie
            && !matches!(&ev.kind, HostEventKind::Option { key, .. } if key == GB_AUDIO_FOCUS_KEY)
        {
            movie.entries.push(GbMovieEntry {
                accepted_at,
                at,
                kind: ev.kind,
            });
        }
        Ok(())
    }

    fn run_frame<'frame>(
        &'frame mut self,
        ctl: RunControl,
        out: &mut FrameOutputs<'_, 'frame>,
    ) -> RunOutcome {
        out.video = VideoOut::None;
        let target = self.system.gb_quad_next_cut();
        if self.advance_to(target, ctl.phase) != Ok(true) {
            return RunOutcome::Stopped(stopped(self.cut(), target));
        }
        if ctl.phase == ExecutionPhase::Retained && ctl.audio && !self.audio.frames.is_empty() {
            out.audio.push(top_host_api::PcmBatch {
                first: self.audio.first,
                rate: SAMPLE_RATE,
                frames: &self.audio.frames,
            });
        }
        if ctl.video {
            out.video = VideoOut::Software(self.picture());
        }
        RunOutcome::FrameDone
    }

    fn save_state(
        &mut self,
        _: StateContext,
        sink: &mut dyn StateSink,
    ) -> Result<StateToken, StateError> {
        sink.write(&self.save_bytes()?)?;
        Ok(StateToken::Unmanaged)
    }

    fn load_state(&mut self, ctx: StateContext, source: StateSource<'_>) -> Result<(), StateError> {
        match source {
            StateSource::Bytes(bytes) => self.load_bytes(ctx, bytes),
            StateSource::Managed(_) => Err(StateError::Unsupported),
        }
    }

    fn release_state(&mut self, _: StateToken) {}

    fn reset(&mut self, kind: ResetKind) -> Result<(), EventError> {
        self.push_event(HostEvent {
            at: None,
            kind: HostEventKind::Reset(kind),
        })
    }

    fn integrity(&self) -> IntegrityReport {
        IntegrityReport::default()
    }
}

impl PortSet for GbQuadSession {
    fn devices(&self, port: u32) -> &[PortDevice] {
        if port < 4 { &self.pad } else { &[] }
    }
    fn device(&self, port: u32) -> Option<u32> {
        (port < 4).then_some(1)
    }
    fn set_device(&mut self, port: u32, device: u32) -> Result<(), ControlError> {
        if self.device(port) == Some(device) {
            Ok(())
        } else {
            Err(ControlError::Unsupported)
        }
    }
}

impl OptionSet for GbQuadSession {
    fn categories(&self) -> &[top_host_api::OptionCategory] {
        &[]
    }
    fn schema(&self) -> &[OptionDef] {
        &self.schema
    }
    fn value(&self, key: &str) -> Option<&str> {
        (key == GB_AUDIO_FOCUS_KEY).then_some(self.focus.key())
    }
}

impl MemoryMap for GbQuadSession {
    fn descriptors(&self) -> &[MemoryDescriptor] {
        &[]
    }
    fn view(&self, _: usize) -> Option<&[u8]> {
        None
    }
}

/// One recorded input for [`GbQuadMovie`], with its admission cut and effect
/// timestamp. Kept local to the quad session until it moves onto the common
/// movie container (follow-up #4417).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct GbMovieEntry {
    pub accepted_at: Time,
    pub at: Time,
    pub kind: HostEventKind,
}

/// Starting checkpoint and ordered admissions on the Game Boy timebase.
#[derive(Clone, Debug)]
pub struct GbQuadMovie {
    checkpoint: Vec<u8>,
    identity: GbQuadIdentity,
    entries: Vec<GbMovieEntry>,
}

impl GbQuadMovie {
    #[must_use]
    pub fn entries(&self) -> &[GbMovieEntry] {
        &self.entries
    }

    /// Restore the starting cut without adopting the movie's battery contents.
    ///
    /// # Errors
    /// Rejects a movie for a different configuration or a bad checkpoint.
    pub fn restore_start(&self, session: &mut GbQuadSession) -> Result<(), StateError> {
        if self.identity != session.identity {
            return Err(StateError::Incompatible);
        }
        session.load_bytes(StateContext::File, &self.checkpoint)
    }

    /// Replay from the current cut through the logged admissions.
    ///
    /// # Errors
    /// Rejects an incompatible session, invalid target or refused input.
    pub fn replay_to(
        &self,
        session: &mut GbQuadSession,
        cursor: &mut usize,
        target: Time,
    ) -> Result<(), StateError> {
        if self.identity != session.identity || session.movie.is_some() {
            return Err(StateError::Incompatible);
        }
        if target.domain != session.cut().domain
            || target.edge < session.cut().edge
            || *cursor > self.entries.len()
        {
            return Err(StateError::Invalid);
        }
        loop {
            let cut = session.cut();
            if let Some(entry) = self.entries.get(*cursor) {
                if entry.accepted_at.edge < cut.edge {
                    return Err(StateError::Invalid);
                }
                if entry.accepted_at == cut {
                    session
                        .dispatch(entry.at, &entry.kind)
                        .map_err(|_| StateError::Invalid)?;
                    *cursor += 1;
                    continue;
                }
            }
            if cut == target {
                return Ok(());
            }
            let at = self
                .entries
                .get(*cursor)
                .map_or(target.edge, |entry| entry.accepted_at.edge.min(target.edge));
            session.advance_to(Time::gb(at), ExecutionPhase::Replay)?;
            if session.cut() == cut {
                return Err(StateError::Invalid);
            }
        }
    }
}
