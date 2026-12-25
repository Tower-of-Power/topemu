// SPDX-License-Identifier: MPL-2.0
//! Two ordered Game Boy seats, with independent battery writers and confirmed prints.

use alloc::{boxed::Box, collections::BTreeSet, string::String, vec, vec::Vec};
use core::{fmt::Write as _, num::NonZeroU64};
use top_core::{
    Play, RunOutcome as CoreOutcome, Slot,
    av::{self, PixelCode},
    gb::{
        GbInput, gb_buttons,
        pair::{GbPairIdentity, GbPairMachine, GbPairOutput, LcdState, PrintedPage, Signal},
    },
};
pub use top_core::{
    System,
    gb::{
        Gb, GbConfig, GbExt, GbPairExt, GbProfile,
        pair::{
            Adapter, Exchange, Fitting, GbPair, GbPairOptions, GbSeat, Handset, IrRoute,
            LINE_LATENCY_TICKS, MEMORY_BYTES, PAIR_DELIVERY_TICKS, Phone, SerialTopology,
            ServiceAnswer, ServiceEvent, ServiceRequest,
        },
    },
};
use top_host_api::{
    AvInfo, ControlError, CoreInfo, CoreSession, DevicePath, Effect, EffectKind, EffectSink,
    EnhancementClass, EventError, ExecutionPhase, FieldInfo, FrameOutputs, FrameRef,
    GB_PRINTER_MAX_HEIGHT, GB_PRINTER_WIDTH, GbPrintedPage, HostEvent, HostEventKind,
    IntegrityReport, LayerTap, Level, MediaControl, MemoryDescriptor, MemoryMap, OptionDef,
    OptionSet, OptionValue, PixelFormat, PortDevice, PortSet, Probe, Ratio, ResetKind, RunControl,
    RunOutcome, SessionCaps, SourceId, StateContext, StateError, StateSink, StateSource,
    StateToken, Time, VideoOut, clock::ClockReading, controls::admit_path,
};
use top_state::Scratch;

use crate::{FrameDigests, WriteAck, gb::CartClock, md::event_error, system::stopped};

mod line;
mod rewind;

const WIDTH: usize = 160;
const HEIGHT: usize = 144;
const GAP: usize = 8;
const COMPOSITE_WIDTH: usize = WIDTH * 2 + GAP;
const SAMPLE_RATE: Ratio = ratio(48_000, 1);
const NATIVE_HZ: NonZeroU64 = NonZeroU64::new(16_777_216).unwrap();
/// Selects which seat is heard through the stereo output.
pub const GB_AUDIO_FOCUS_KEY: &str = "gb.link.audio";
// A session's journal starts at cold boot and survives all state loads.
const TIMELINE_EPOCH: u64 = 0;
const PRINTER_SOURCE: u32 = u32::from_be_bytes(*b"GBPT");
const FILE_HEADER: &[u8] = b"GBPR\x00\x02";

const fn ratio(numerator: u64, denominator: u64) -> Ratio {
    Ratio {
        numerator,
        denominator: match NonZeroU64::new(denominator) {
            Some(value) => value,
            None => NonZeroU64::MIN,
        },
    }
}

const CAPS: SessionCaps = SessionCaps {
    probe: false,
    layers: false,
    timestamped_input: true,
    managed_states: false,
    determinism_claim: true,
    preserves_state_on_load_failure: System::<GbPair>::PRESERVES_STATE_ON_LOAD_FAILURE,
};

/// An independent immutable write for one battery slot.
#[derive(Clone, Debug)]
pub struct GbPairSaveWrite {
    pub id: u64,
    pub bytes: Vec<u8>,
}

#[derive(Default)]
struct Writer {
    queued: Option<GbPairSaveWrite>,
    flight: Option<GbPairSaveWrite>,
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

    fn take(&mut self) -> Option<GbPairSaveWrite> {
        if self.flight.is_some() {
            return None;
        }
        self.flight = self.queued.take();
        self.flight.clone()
    }

    fn acknowledge(&mut self, id: u64, ack: WriteAck) {
        if let Some(write) = self.flight.take_if(|job| job.id == id)
            && ack == WriteAck::Incomplete
            && self.queued.is_none()
        {
            self.queued = Some(write);
        }
    }
}

#[derive(Default)]
struct SliceOutput {
    pcm: [Vec<[i16; 2]>; 2],
    first: [u64; 2],
    pages: Vec<PrintedPage>,
}

impl GbPairOutput for SliceOutput {
    fn pcm(&mut self, seat: GbSeat, batch: av::PcmBatch<'_>) {
        let i = seat as usize;
        if self.pcm[i].is_empty() {
            self.first[i] = batch.first;
        }
        self.pcm[i].extend_from_slice(batch.frames);
    }

    fn printed(&mut self, page: PrintedPage) {
        self.pages.push(page);
    }
}

/// Where one advance puts its output.
struct Outward<'a> {
    capture: &'a mut SliceOutput,
    handset: Option<&'a mut Handset>,
}

impl GbPairOutput for Outward<'_> {
    fn pcm(&mut self, seat: GbSeat, batch: av::PcmBatch<'_>) {
        self.capture.pcm(seat, batch);
    }

    fn printed(&mut self, page: PrintedPage) {
        self.capture.printed(page);
    }

    fn phone(&mut self, at: u64, signal: Signal<'_>) {
        if let Some(handset) = &mut self.handset {
            handset.signal(signal, at);
        }
    }
}

/// A pair delivery front end. Durable writes and the print journal are host state.
pub struct GbPairSession {
    system: Box<System<GbPair>>,
    scratch: Box<Scratch<GbPairMachine>>,
    capture: SliceOutput,
    capture_phase: Option<ExecutionPhase>,
    audio: (u64, Vec<[i16; 2]>),
    pixels: Vec<u8>,
    info: CoreInfo,
    field: Option<FieldInfo>,
    pad: [PortDevice; 1],
    focus: GbSeat,
    schema: [OptionDef; 1],
    levels: Vec<Level>,
    digests: Option<[FrameDigests; 2]>,
    confirmed: BTreeSet<(u64, u64, u32, u16)>,
    writers: [Writer; 2],
    /// The adapter memory that its writer already has.
    mobile_saved: Option<[u8; MEMORY_BYTES]>,
    mobile_writer: Writer,
    writers_detached: bool,
    clocks: [CartClock; 2],
    movie: Option<GbPairMovie>,
    prediction: Option<Box<Slot<GbPairMachine>>>,
    rewind: Option<crate::history::History<GbPairMachine>>,
    /// The phone on the adapter, if a telephone line is plugged in.
    handset: Option<Handset>,
    /// The end of the sound that [`Self::advance_on_line`] has handed out.
    played: u64,
}

impl GbPairSession {
    #[must_use]
    pub fn from_gb_pair_system(system: System<GbPair>) -> Self {
        let scratch = Box::new(system.state_scratch());
        let mobile_saved = system.gb_pair_mobile().map(|mobile| *mobile.memory());
        let mut session = Self {
            system: Box::new(system),
            scratch,
            capture: SliceOutput::default(),
            capture_phase: None,
            audio: (0, Vec::new()),
            pixels: vec![0; COMPOSITE_WIDTH * HEIGHT * 4],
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
            focus: GbSeat::A,
            schema: [OptionDef {
                key: GB_AUDIO_FOCUS_KEY.into(),
                label: "Audio focus".into(),
                description: "Choose the seat heard through the stereo output.".into(),
                category: None,
                values: [("a", "Seat A"), ("b", "Seat B")]
                    .map(|(key, label)| OptionValue {
                        key: key.into(),
                        label: label.into(),
                    })
                    .into(),
                default: "a".into(),
                takes_effect_on_load: false,
                enhancement: Some(EnhancementClass::FinalPresentation),
            }],
            levels: Vec::new(),
            digests: None,
            confirmed: BTreeSet::new(),
            writers: core::array::from_fn(|_| Writer::default()),
            mobile_saved,
            mobile_writer: Writer::default(),
            writers_detached: false,
            clocks: Default::default(),
            movie: None,
            prediction: None,
            rewind: None,
            handset: None,
            played: 0,
        };
        session.refresh_levels();
        session.compose();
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
    pub fn session_identity(&self) -> GbPairIdentity {
        self.system.gb_pair_identity()
    }

    #[must_use]
    pub fn system(&self) -> &System<GbPair> {
        &self.system
    }

    #[must_use]
    pub const fn digests(&self) -> Option<[FrameDigests; 2]> {
        self.digests
    }

    /// Present one privately executed slice ahead of the retained cut.
    pub fn set_run_ahead(&mut self, enabled: bool) {
        self.prediction = enabled.then(|| Box::new(self.system.slot()));
    }

    fn predict_picture(&mut self) -> Result<(), StateError> {
        let Some(mut slot) = self.prediction.take() else {
            return Ok(());
        };
        let result = self.predict_with(&mut slot);
        self.prediction = Some(slot);
        result
    }

    fn predict_with(&mut self, slot: &mut Slot<GbPairMachine>) -> Result<(), StateError> {
        self.system.save(slot).map_err(state_error)?;
        let target = self.system.gb_pair_next_cut();
        if matches!(self.system.gb_pair_run(&mut Play, target, &mut ()), CoreOutcome::Reached(cut) if cut == target)
        {
            self.compose();
        }
        self.system.load(slot).map_err(state_error)
    }

    pub const fn set_audio_focus(&mut self, focus: GbSeat) {
        self.focus = focus;
    }

    #[must_use]
    pub fn battery_save_filename(&self, seat: GbSeat) -> Option<String> {
        let (params, digest) = self.session_identity().seats[seat as usize];
        save_filename(params.profile, params.cart, digest, seat)
    }

    /// Take over the clock of a seat, as [`CartClock::open`] started it.
    pub fn set_clock(&mut self, seat: GbSeat, mut clock: CartClock) {
        clock.replaced();
        clock.follow(self.system.gb_pair_cart(seat), self.system.cut());
        self.clocks[seat as usize] = clock;
    }

    /// The clock of each cartridge that has one, for the player.
    #[must_use]
    pub fn clock_readings(&self) -> Vec<ClockReading> {
        let read = |seat: GbSeat| {
            let path = DevicePath::port(seat as u32);
            self.clocks[seat as usize].reading(self.system.gb_pair_cart(seat), path)
        };
        GbSeat::ALL.into_iter().filter_map(read).collect()
    }

    /// Tell the host's time now, in UTC seconds. It is for the stamps of the
    /// next saves only.
    pub fn set_save_epoch(&mut self, epoch: u64) {
        for clock in &mut self.clocks {
            clock.set_host_time(epoch);
        }
    }

    /// The session ends: write a clock that only ticked since the last write.
    pub fn save_clock(&mut self, seat: GbSeat) {
        if self.clocks[seat as usize].runs() {
            self.confirm_save(seat, true);
        }
    }

    pub fn take_save_write(&mut self, seat: GbSeat) -> Option<GbPairSaveWrite> {
        self.writers[seat as usize].take()
    }

    pub fn acknowledge_save(&mut self, seat: GbSeat, id: u64, ack: WriteAck) {
        self.writers[seat as usize].acknowledge(id, ack);
    }

    /// The save file of the attached Mobile Adapter GB. An adapter keeps its
    /// memory when it moves to the other seat, so the seat is not in the name.
    #[must_use]
    pub fn mobile_save_filename(&self) -> Option<&'static str> {
        self.system.gb_pair_mobile()?;
        Some(mobile_save_filename(
            self.session_identity().options.mobile.adapter,
        ))
    }

    /// The next image of the adapter's memory, from confirmed frames only.
    pub fn take_mobile_write(&mut self) -> Option<GbPairSaveWrite> {
        self.mobile_writer.take()
    }

    pub fn acknowledge_mobile_write(&mut self, id: u64, ack: WriteAck) {
        self.mobile_writer.acknowledge(id, ack);
    }

    fn confirm_save(&mut self, seat: GbSeat, force: bool) {
        let cart = self.system.gb_pair_cart(seat);
        let clock = &mut self.clocks[seat as usize];
        if self.writers_detached {
            return;
        }
        clock.follow(cart, self.system.cut());
        if !force && !cart.battery_dirty() {
            return;
        }
        let snapshot = cart.durable_now();
        if let Ok(bytes) = clock.encode(cart, &snapshot, self.system.cut(), NATIVE_HZ) {
            self.writers[seat as usize].queue(bytes);
            let _ = self.system.gb_pair_confirm_saved(seat, snapshot.generation);
        }
    }

    fn confirm_saves(&mut self) {
        if self.writers_detached {
            return;
        }
        for seat in GbSeat::ALL {
            self.confirm_save(seat, false);
        }
        if let Some(memory) = self.system.gb_pair_mobile().map(|mobile| *mobile.memory())
            && self.mobile_saved != Some(memory)
        {
            self.mobile_saved = Some(memory);
            self.mobile_writer.queue(memory.to_vec());
        }
    }

    /// Drive a bounded exact advance. Retained output is confirmed on delivery cuts.
    ///
    /// # Errors
    /// Rejects invalid targets and refuses to advance an invalid machine.
    pub fn advance_to(
        &mut self,
        target: Time,
        phase: ExecutionPhase,
        effects: &mut dyn EffectSink,
    ) -> Result<bool, StateError> {
        let from = self.cut();
        if target.domain != from.domain || target.edge < from.edge || target.edge == u64::MAX {
            return Err(StateError::Invalid);
        }
        if target == from {
            return Ok(false);
        }
        let delivery = self.system.gb_pair_next_cut();
        if self.capture_phase != Some(phase) {
            self.capture = SliceOutput::default();
            self.capture_phase = Some(phase);
        }
        let mut out = Outward {
            capture: &mut self.capture,
            // The other phone hears only what is retained.
            handset: self
                .handset
                .as_mut()
                .filter(|_| phase == ExecutionPhase::Retained),
        };
        let outcome = self.system.gb_pair_run(&mut Play, target, &mut out);
        let CoreOutcome::Reached(cut) = outcome else {
            return Err(StateError::Invalid);
        };
        if cut == from || cut != delivery {
            return Ok(false);
        }
        self.finish_slice(phase, effects);
        Ok(true)
    }

    fn finish_slice(&mut self, phase: ExecutionPhase, effects: &mut dyn EffectSink) {
        let cut = self.cut();
        let start =
            Time::gb(cut.edge.saturating_sub(1) / PAIR_DELIVERY_TICKS * PAIR_DELIVERY_TICKS);
        self.field = Some(FieldInfo {
            index: start.edge / PAIR_DELIVERY_TICKS,
            start,
            end: cut,
            parity: av::Parity::Progressive,
            aligned: true,
            start_cut: None,
            complete: true,
            standard: av::VideoStandard::Ntsc,
            aperture: av::Aperture::FullRaster,
        });
        let mut capture = core::mem::take(&mut self.capture);
        let positions = self.system.gb_pair_pcm_positions();
        let expected = sample_position(start.edge);
        let [a, b] = GbSeat::ALL.map(|seat| {
            let i = seat as usize;
            if capture.first[i] != expected
                || capture.first[i] + capture.pcm[i].len() as u64 != positions[i]
            {
                return None;
            }
            Some(FrameDigests {
                vid2: panel_digest(&self.system, seat),
                aud1: av::audio_digest(capture.first[i], &capture.pcm[i])?,
            })
        });
        self.digests = a.zip(b).map(|(a, b)| [a, b]);
        if let Some(field) = &mut self.field {
            field.complete = self.digests.is_some();
        }
        self.compose();
        self.refresh_levels();
        let focus = self.focus as usize;
        self.audio = (
            capture.first[focus],
            core::mem::take(&mut capture.pcm[focus]),
        );
        if phase == ExecutionPhase::Retained {
            for page in capture.pages {
                let stamp = (
                    TIMELINE_EPOCH,
                    page.at.edge,
                    PRINTER_SOURCE + u32::from(page.seat as u8),
                    0,
                );
                if self.confirmed.insert(stamp) {
                    effects.stage(print_effect(page, stamp.2));
                }
            }
            self.confirm_saves();
        }
    }

    fn refresh_levels(&mut self) {
        self.levels.clear();
        self.levels.extend(
            GbSeat::ALL
                .into_iter()
                .filter_map(|seat| self.system.gb_pair_rumble(seat)),
        );
    }

    fn compose(&mut self) {
        let identity = self.session_identity();
        for seat in GbSeat::ALL {
            let screen = self.system.gb_pair_lcd(seat);
            let i = seat as usize;
            for (p, bytes) in screen.pixels.chunks_exact(4).enumerate() {
                let x = p % WIDTH + i * (WIDTH + GAP);
                let y = p / WIDTH;
                let start = (y * COMPOSITE_WIDTH + x) * 4;
                let code = u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);
                let rgb = lcd_rgb(code, screen.state, identity.seats[i].0.profile);
                self.pixels[start..start + 4].copy_from_slice(&rgb.to_ne_bytes());
            }
        }
    }

    #[must_use]
    pub fn picture(&self) -> FrameRef<'_> {
        FrameRef {
            pixels: &self.pixels,
            width: u32::try_from(COMPOSITE_WIDTH).unwrap_or_default(),
            height: 144,
            pitch: u32::try_from(COMPOSITE_WIDTH * 4).unwrap_or_default(),
            format: PixelFormat::Xrgb8888,
            aspect: ratio(41, 18),
            field: self.field.as_ref(),
        }
    }

    fn dispatch(&mut self, at: Time, kind: &HostEventKind) -> Result<(), EventError> {
        match kind {
            HostEventKind::Pad { port, buttons } => {
                let seat = usize::try_from(*port)
                    .ok()
                    .and_then(|port| GbSeat::ALL.get(port))
                    .copied()
                    .ok_or(EventError::Unsupported)?;
                self.system
                    .gb_pair_submit(seat, at, GbInput::Buttons(pad_bits(*buttons)))
                    .map_err(event_error)
            }
            HostEventKind::Reset(ResetKind::Soft) => {
                self.system.gb_pair_reset(at).map_err(event_error)
            }
            HostEventKind::Option { key, value }
                if at == self.cut() && key == GB_AUDIO_FOCUS_KEY =>
            {
                self.focus = match value.as_str() {
                    "a" => GbSeat::A,
                    "b" => GbSeat::B,
                    _ => return Err(EventError::Unsupported),
                };
                Ok(())
            }
            HostEventKind::Option { key, value } if at == self.cut() && key == "gb.link.cable" => {
                let connected = match value.as_str() {
                    "connected" => true,
                    "disconnected" => false,
                    _ => return Err(EventError::Unsupported),
                };
                self.system
                    .gb_pair_set_cable(connected)
                    .map_err(|_| EventError::Refused)
            }
            HostEventKind::Clock { path, act } => {
                admit_path(self.cut(), Some(at), *path)?;
                let seat = GbSeat::ALL
                    .into_iter()
                    .find(|seat| *path == DevicePath::port(*seat as u32))
                    .ok_or(EventError::Unsupported)?;
                self.system
                    .gb_pair_change_clock(seat, *act)
                    .map_err(event_error)
            }
            _ => Err(EventError::Unsupported),
        }
    }

    /// Give the attached Mobile Adapter GB an event of its outside service at
    /// the current cut. A movie records it, so a replay needs no service.
    ///
    /// # Errors
    /// Refuses an event that the adapter does not wait for, and any event
    /// without an adapter or away from a delivery cut.
    pub fn push_service_event(&mut self, event: ServiceEvent) -> Result<(), EventError> {
        self.deliver(&event)?;
        let at = self.cut();
        if let Some(movie) = &mut self.movie {
            movie.entries.push(GbPairMovieEntry {
                accepted_at: at,
                at,
                input: GbPairInput::Service(event),
            });
        }
        Ok(())
    }

    fn deliver(&mut self, event: &ServiceEvent) -> Result<(), EventError> {
        self.system
            .gb_pair_deliver_mobile(event)
            .map_err(|_| EventError::Refused)
    }

    /// Snapshot one atomic pair cut.
    ///
    /// # Errors
    /// Rejects an unencodable or provisional cut.
    pub fn save_bytes(&mut self) -> Result<Vec<u8>, StateError> {
        let mut bytes = vec![0; self.system.gb_pair_state_len() + FILE_HEADER.len()];
        bytes[..FILE_HEADER.len()].copy_from_slice(FILE_HEADER);
        self.system
            .gb_pair_encode(&mut bytes[FILE_HEADER.len()..], &mut self.scratch)
            .map_err(state_error)?;
        bytes.extend_from_slice(&top_state::xxh64(0, &bytes).to_be_bytes());
        Ok(bytes)
    }

    /// Restore a pair cut. The confirmation journal stays with the current session.
    ///
    /// # Errors
    /// Refuses a corrupted image or incompatible ordered configuration.
    pub fn load_bytes(&mut self, ctx: StateContext, bytes: &[u8]) -> Result<(), StateError> {
        let (body, checksum) = bytes
            .split_at_checked(bytes.len().saturating_sub(8))
            .ok_or(StateError::Invalid)?;
        if checksum != top_state::xxh64(0, body).to_be_bytes() {
            return Err(StateError::Invalid);
        }
        let payload = body.strip_prefix(FILE_HEADER).ok_or(StateError::Invalid)?;
        self.system
            .gb_pair_decode(payload, &mut self.scratch)
            .map_err(state_error)?;
        if let Some(history) = &mut self.rewind {
            history.forget();
        }
        for clock in &mut self.clocks {
            clock.replaced();
        }
        if ctx == StateContext::File {
            self.writers_detached = true;
            self.movie = None;
        }
        self.restored();
        Ok(())
    }

    /// Drop the output of the replaced timeline and show the restored cut.
    fn restored(&mut self) {
        self.capture = SliceOutput::default();
        self.capture_phase = None;
        self.audio.1.clear();
        self.played = 0;
        if let Some(handset) = &mut self.handset {
            *handset = Handset::default();
        }
        self.field = None;
        self.digests = None;
        self.refresh_levels();
        self.compose();
    }
}

fn sample_position(edge: u64) -> u64 {
    // The existing GB mixer schedules floor(n * 131_072 / 375).
    let n = (u128::from(edge) * 375).saturating_sub(1) / 131_072;
    u64::try_from(n).unwrap_or_default()
}

fn panel_digest(system: &System<GbPair>, seat: GbSeat) -> u64 {
    let lcd = system.gb_pair_lcd(seat);
    match lcd.state {
        LcdState::Blanked => top_state::xxh64(0, b"GB LCD blanked"),
        LcdState::Picture => top_state::xxh64(0, lcd.pixels),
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

fn state_error(error: top_state::StateError) -> StateError {
    match error {
        top_state::StateError::Identity | top_state::StateError::Layout => StateError::Incompatible,
        top_state::StateError::IncompatibleOption(reason) => StateError::IncompatibleOption(reason),
        _ => StateError::Invalid,
    }
}

fn print_effect(page: PrintedPage, source: u32) -> Effect {
    Effect {
        time: page.at,
        source: SourceId(source),
        ordinal: 0,
        kind: EffectKind::GbPrintedPage(GbPrintedPage {
            seat: page.seat as u8,
            width: GB_PRINTER_WIDTH,
            height: page.height,
            pixels: page.pixels,
            sheets: page.sheets,
            top_margin: page.margins >> 4,
            bottom_margin: page.margins & 15,
            palette: page.palette,
            exposure: page.exposure,
        }),
    }
}

/// The pair uses the standalone save key for A and adds a seat suffix for B.
#[must_use]
pub fn gb_seat_save_filename(system: &System<Gb>, seat: GbSeat) -> Option<String> {
    use sha2::{Digest, Sha256};
    let cart = system.gb_cart();
    save_filename(
        system.gb_profile(),
        cart.config(),
        Sha256::digest(cart.rom()).into(),
        seat,
    )
}

/// The save file of one Mobile Adapter GB. Each colour is its own adapter.
#[must_use]
pub const fn mobile_save_filename(adapter: Adapter) -> &'static str {
    match adapter {
        Adapter::Blue => "mobile-adapter-gb-blue.sav",
        Adapter::Yellow => "mobile-adapter-gb-yellow.sav",
        Adapter::Green => "mobile-adapter-gb-green.sav",
        Adapter::Red => "mobile-adapter-gb-red.sav",
    }
}

fn save_filename(
    profile: GbProfile,
    config: top_core::gb::GbCartConfig,
    digest: [u8; 32],
    seat: GbSeat,
) -> Option<String> {
    if !config.battery {
        return None;
    }
    let mut name = String::new();
    for byte in digest {
        let _ = write!(name, "{byte:02x}");
    }
    let profile = profile as u8;
    let mapper = config.mapper as u8;
    let ram = config.ram_bytes;
    let seat_suffix = if seat == GbSeat::B { "-link-b" } else { "" };
    let _ = write!(name, "-{profile:02x}-{mapper:02x}-{ram:x}{seat_suffix}.sav");
    Some(name)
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

impl CoreSession for GbPairSession {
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
            movie.entries.push(GbPairMovieEntry {
                accepted_at,
                at,
                input: GbPairInput::Host(ev.kind),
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
        let target = self.system.gb_pair_next_cut();
        if self.advance_to(target, ctl.phase, out.effects) != Ok(true) {
            return RunOutcome::Stopped(stopped(self.cut(), target));
        }
        if ctl.phase == ExecutionPhase::Retained && ctl.audio && !self.audio.1.is_empty() {
            out.audio.push(top_host_api::PcmBatch {
                first: self.audio.0,
                rate: SAMPLE_RATE,
                frames: &self.audio.1,
            });
        }
        if ctl.video {
            if ctl.phase == ExecutionPhase::Retained && self.predict_picture().is_err() {
                return RunOutcome::Stopped(stopped(self.cut(), target));
            }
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

impl PortSet for GbPairSession {
    fn devices(&self, port: u32) -> &[PortDevice] {
        if port < 2 { &self.pad } else { &[] }
    }
    fn device(&self, port: u32) -> Option<u32> {
        (port < 2).then_some(1)
    }

    fn set_device(&mut self, port: u32, device: u32) -> Result<(), ControlError> {
        if self.device(port) == Some(device) {
            Ok(())
        } else {
            Err(ControlError::Unsupported)
        }
    }
}

impl OptionSet for GbPairSession {
    fn categories(&self) -> &[top_host_api::OptionCategory] {
        &[]
    }
    fn schema(&self) -> &[OptionDef] {
        &self.schema
    }

    fn value(&self, key: &str) -> Option<&str> {
        (key == GB_AUDIO_FOCUS_KEY).then_some(match self.focus {
            GbSeat::A => "a",
            GbSeat::B => "b",
        })
    }
}

impl MemoryMap for GbPairSession {
    fn descriptors(&self) -> &[MemoryDescriptor] {
        &[]
    }
    fn view(&self, _: usize) -> Option<&[u8]> {
        None
    }
}

/// An input that changes the state of the pair.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum GbPairInput {
    Host(HostEventKind),
    /// From the outside service of the attached Mobile Adapter GB.
    Service(ServiceEvent),
}

/// One input, with its admission cut and the time of its effect.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct GbPairMovieEntry {
    pub accepted_at: Time,
    pub at: Time,
    pub input: GbPairInput,
}

/// Ordered movie checkpoint and accepted input log. Replay uses private output.
#[derive(Clone, Debug)]
pub struct GbPairMovie {
    checkpoint: Vec<u8>,
    identity: GbPairIdentity,
    entries: Vec<GbPairMovieEntry>,
}

impl GbPairMovie {
    #[must_use]
    pub fn entries(&self) -> &[GbPairMovieEntry] {
        &self.entries
    }

    /// Restore the exact starting state while retaining prior print confirmations.
    ///
    /// # Errors
    /// Refuses a movie for a different pair or an invalid checkpoint.
    pub fn restore_start(&self, session: &mut GbPairSession) -> Result<(), StateError> {
        if self.identity != session.session_identity() {
            return Err(StateError::Incompatible);
        }
        session.load_bytes(StateContext::File, &self.checkpoint)
    }

    /// Replay from the current cut to a target, through logged admissions.
    ///
    /// # Errors
    /// Refuses an incompatible pair, missed admission or rejected recorded input.
    pub fn replay_to(
        &self,
        session: &mut GbPairSession,
        cursor: &mut usize,
        target: Time,
    ) -> Result<(), StateError> {
        struct Discard;
        impl EffectSink for Discard {
            fn stage(&mut self, _: Effect) {}
        }

        if self.identity != session.session_identity() || session.movie.is_some() {
            return Err(StateError::Incompatible);
        }
        if target.domain != session.cut().domain || target.edge < session.cut().edge {
            return Err(StateError::Invalid);
        }
        loop {
            let cut = session.cut();
            if let Some(entry) = self.entries.get(*cursor) {
                if entry.accepted_at.edge < cut.edge {
                    return Err(StateError::Invalid);
                }
                if entry.accepted_at == cut {
                    match &entry.input {
                        GbPairInput::Host(kind) => session.dispatch(entry.at, kind),
                        GbPairInput::Service(event) => session.deliver(event),
                    }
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
            session.advance_to(Time::gb(at), ExecutionPhase::Replay, &mut Discard)?;
            if session.cut() == cut {
                return Err(StateError::Invalid);
            }
        }
    }
}

impl GbPairSession {
    /// Record the current pair cut and future accepted inputs.
    ///
    /// # Errors
    /// Refuses a second recording or an unencodable starting cut.
    pub fn begin_movie(&mut self) -> Result<(), StateError> {
        if self.movie.is_some() {
            return Err(StateError::Invalid);
        }
        self.movie = Some(GbPairMovie {
            checkpoint: self.save_bytes()?,
            identity: self.session_identity(),
            entries: Vec::new(),
        });
        Ok(())
    }

    pub fn finish_movie(&mut self) -> Option<GbPairMovie> {
        self.movie.take()
    }
}

/// Printer paper in 8-bit grayscale, with the packet's margins and exposure.
#[derive(Debug, Eq, PartialEq)]
pub struct GreyPage {
    pub height: u16,
    pub pixels: Vec<u8>,
}

/// Convert a confirmed printer page to viewable paper.
///
/// # Errors
/// Rejects invalid page geometry, metadata or shade codes.
pub fn printer_paper(page: &GbPrintedPage) -> Result<GreyPage, StateError> {
    let width = usize::from(GB_PRINTER_WIDTH);
    if page.width != GB_PRINTER_WIDTH
        || page.height > GB_PRINTER_MAX_HEIGHT
        || page.height % 8 != 0
        || page.top_margin > 15
        || page.bottom_margin > 15
        || page.exposure > 127
        || page.pixels.len() != width * usize::from(page.height)
        || page.pixels.iter().any(|&pixel| pixel > 3)
    {
        return Err(StateError::Invalid);
    }
    // The host treats one margin unit as one tile row (U-2070).
    let top = u16::from(page.top_margin) * 8;
    let bottom = u16::from(page.bottom_margin) * 8;
    let height = (top + page.height + bottom).max(1);
    let mut pixels = vec![255; width * usize::from(height)];
    let start = width * usize::from(top);
    for (out, &shade) in pixels[start..].iter_mut().zip(&page.pixels) {
        let exposure = i32::from(page.exposure) - 64;
        let scale = if exposure < 0 { 64 } else { 63 };
        let darkness = i32::from(shade) * 85 * (scale * 4 + exposure) / (scale * 4);
        *out = u8::try_from(255 - darkness.clamp(0, 255)).unwrap_or_default();
    }
    Ok(GreyPage { height, pixels })
}

/// Encode an 8-bit grayscale PNG with a deterministic stored DEFLATE block.
///
/// # Errors
/// Rejects invalid page geometry, metadata or shade codes.
pub fn printed_page_png(page: &GbPrintedPage) -> Result<Vec<u8>, StateError> {
    let paper = printer_paper(page)?;
    let mut scanlines = Vec::with_capacity(paper.pixels.len() + usize::from(paper.height));
    for row in paper.pixels.chunks_exact(usize::from(GB_PRINTER_WIDTH)) {
        scanlines.push(0);
        scanlines.extend_from_slice(row);
    }
    let mut png = Vec::new();
    png.extend_from_slice(b"\x89PNG\r\n\x1a\n");
    let mut header = [0; 13];
    header[..4].copy_from_slice(&u32::from(GB_PRINTER_WIDTH).to_be_bytes());
    header[4..8].copy_from_slice(&u32::from(paper.height).to_be_bytes());
    header[8] = 8;
    png_chunk(&mut png, *b"IHDR", &header);

    let mut compressed = vec![0x78, 0x01];
    let blocks = scanlines.chunks(usize::from(u16::MAX));
    let count = blocks.len();
    for (i, block) in blocks.enumerate() {
        let len = u16::try_from(block.len()).map_err(|_| StateError::Invalid)?;
        compressed.push(u8::from(i + 1 == count));
        compressed.extend_from_slice(&len.to_le_bytes());
        compressed.extend_from_slice(&(!len).to_le_bytes());
        compressed.extend_from_slice(block);
    }
    let (a, b) = scanlines.iter().fold((1u32, 0u32), |(a, b), &byte| {
        let a = (a + u32::from(byte)) % 65_521;
        (a, (a + b) % 65_521)
    });
    compressed.extend_from_slice(&(b << 16 | a).to_be_bytes());
    png_chunk(&mut png, *b"IDAT", &compressed);
    png_chunk(&mut png, *b"IEND", &[]);
    Ok(png)
}

fn png_chunk(out: &mut Vec<u8>, tag: [u8; 4], bytes: &[u8]) {
    out.extend_from_slice(&u32::try_from(bytes.len()).unwrap_or_default().to_be_bytes());
    out.extend_from_slice(&tag);
    out.extend_from_slice(bytes);
    let crc = tag.iter().chain(bytes).fold(u32::MAX, |crc, &byte| {
        let mut crc = crc ^ u32::from(byte);
        for _ in 0..8 {
            crc = (crc >> 1) ^ (0xedb8_8320 & 0u32.wrapping_sub(crc & 1));
        }
        crc
    });
    out.extend_from_slice(&(!crc).to_be_bytes());
}
