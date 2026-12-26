// SPDX-License-Identifier: MPL-2.0
//! Deterministic session fixture for headless frontend tests.
//!
//! The synthetic time axis uses one edge per PCM sample in the reference
//! domain. Each 60 Hz field advances 800 edges.
#![no_std]
#![deny(clippy::float_arithmetic)]

extern crate alloc;

pub mod sc;

use alloc::{vec, vec::Vec};
use core::num::NonZeroU64;
use top_host_api::{
    AddressSpace, Aperture, AvInfo, ControlError, CoreInfo, CoreSession, DebugCpu, DebugError,
    DebugStop, DomainId, EventError, FieldInfo, FrameOutputs, FrameRef, HostEvent, IntegrityReport,
    LastWriter, LayerTap, Level, ListingLine, Location, MediaControl, MemoryDescriptor, MemoryMap,
    OptionCategory, OptionDef, OptionSet, Parity, PcmBatch, PixelFormat, PortDevice, PortSet,
    Probe, Ratio, Register, ResetKind, Rule, RuleId, RuleSelector, RunControl, RunOutcome,
    SessionCaps, SourceId, StateContext, StateError, StateSink, StateSource, StateToken, StepUnit,
    StopDetail, StopReason, Time, VideoOut, VideoStandard,
};

const WIDTH: u32 = 64;
const HEIGHT: u32 = 48;
const PITCH: u32 = WIDTH * 4;
const RATE: Ratio = Ratio {
    numerator: 48_000,
    denominator: NonZeroU64::MIN,
};
const SAMPLES: usize = 800;
const FIELD_EDGES: u64 = SAMPLES as u64;
const MAX_FIELDS: u64 = u64::MAX / FIELD_EDGES;
const ASPECT: Ratio = Ratio {
    numerator: 4,
    denominator: NonZeroU64::new(3).unwrap(),
};
const FPS: Ratio = Ratio {
    numerator: 60,
    denominator: NonZeroU64::MIN,
};

/// Public fixture IDs for probe clients.
pub const SOURCE: SourceId = SourceId(0);
pub const RAM: AddressSpace = AddressSpace(0);

/// The behaviour epoch of the fixture, for tests of recordings.
pub const EPOCH: u32 = 1;
/// Stands for the digest of a state schema: the state is the field counter.
pub const SCHEMA: u64 = u64::from_be_bytes(*b"FIELDS64");

/// Generates a moving checkerboard, a 400 Hz square wave, and an eight-byte
/// big-endian field counter in read-only RAM. A field rule uses the
/// completed-field count: a rule for 1 stops at the end of the first frame.
pub struct TestPatternSession {
    execution: Option<top_host_api::ExecutionReport>,
    info: CoreInfo,
    pixels: [u8; (PITCH * HEIGHT) as usize],
    pcm: [[i16; 2]; SAMPLES],
    ram: [u8; 8],
    field: FieldInfo,
    fields: u64,
    breakpoint: Option<(RuleId, u64)>,
    pc_rules: Vec<(RuleId, u32)>,
    step: Option<(RuleId, StepUnit)>,
    next_rule_id: RuleId,
}

impl TestPatternSession {
    #[must_use]
    pub fn new() -> Self {
        Self {
            execution: Some(top_host_api::ExecutionReport::EXACT),
            info: CoreInfo {
                name: "Test pattern".into(),
                version: env!("CARGO_PKG_VERSION").into(),
                build_id: env!("CARGO_PKG_VERSION").into(),
                systems: Vec::new(),
                content_types: Vec::new(),
            },
            pixels: [0; (PITCH * HEIGHT) as usize],
            pcm: [[0; 2]; SAMPLES],
            ram: [0; 8],
            field: field_info(0, 0, 0),
            fields: 0,
            breakpoint: None,
            pc_rules: Vec::new(),
            step: None,
            next_rule_id: 1,
        }
    }

    /// Supply synthetic host evidence without changing the pattern or its state.
    #[must_use]
    pub fn with_execution(mut self, report: Option<top_host_api::ExecutionReport>) -> Self {
        self.execution = report;
        self
    }

    /// A hash of the whole state, which is the field counter (FNV-1a).
    #[must_use]
    pub fn state_hash(&self) -> u64 {
        self.ram.iter().fold(0xcbf2_9ce4_8422_2325, |hash, &byte| {
            (hash ^ u64::from(byte)).wrapping_mul(0x0000_0100_0000_01b3)
        })
    }

    fn set_fields(&mut self, fields: u64) {
        self.fields = fields;
        self.ram = fields.to_be_bytes();
    }

    // One synthetic instruction retires per field, in a four-instruction loop.
    fn pc(&self) -> u32 {
        u32::try_from(self.fields % 4).unwrap()
    }

    fn allocate_rule(&mut self) -> Result<RuleId, DebugError> {
        let id = self.next_rule_id;
        self.next_rule_id = id.checked_add(1).ok_or(DebugError::Refused)?;
        Ok(id)
    }

    fn advance(&mut self) -> Option<StopReason> {
        let start = self.fields * FIELD_EDGES;
        self.set_fields((self.fields + 1).min(MAX_FIELDS));
        self.field = field_info(self.fields - 1, start, self.fields * FIELD_EDGES);
        let at = self.field.end;
        let mut stops = Vec::new();
        let pc = self.pc();
        let mut hit = |rule_id, detail, location| {
            stops.push(DebugStop {
                source: SOURCE,
                at,
                occurrence: 0,
                rule_id,
                pending: false,
                detail,
                location,
                activity: None,
            });
        };
        if let Some((id, _)) = self.breakpoint.filter(|(_, index)| *index == self.fields) {
            hit(id, StopDetail::FieldEnd, None);
        }
        for &(id, target) in &self.pc_rules {
            if target == pc {
                hit(
                    id,
                    StopDetail::Instruction { pc },
                    self.location(SOURCE).ok(),
                );
            }
        }
        if let Some((id, unit)) = self.step.take() {
            if unit == StepUnit::Field {
                hit(id, StopDetail::FieldEnd, None);
            } else {
                hit(id, StopDetail::Step(unit), self.location(SOURCE).ok());
            }
        }
        stops.sort_by_key(|s| s.rule_id);
        (!stops.is_empty()).then(|| StopReason {
            cut: at,
            stops,
            device_errors: Vec::new(),
            step_pending: false,
            field_target: at,
            field_finalized: true,
        })
    }

    fn draw(&mut self) {
        let offset = usize::try_from(self.field.index % 16).unwrap_or_default();
        for (y, row) in self.pixels.chunks_exact_mut(PITCH as usize).enumerate() {
            for (x, pixel) in row.chunks_exact_mut(4).enumerate() {
                let rgb: u32 = if ((x + offset) / 8 + y / 8) % 2 == 0 {
                    0x00_E2_A4_4B
                } else {
                    0x00_28_47_6E
                };
                pixel.copy_from_slice(&rgb.to_ne_bytes());
            }
        }
    }
}

const fn field_info(index: u64, start: u64, end: u64) -> FieldInfo {
    FieldInfo {
        index,
        start: Time::md(start),
        end: Time::md(end),
        parity: Parity::Progressive,
        aligned: true,
        start_cut: None,
        complete: true,
        standard: VideoStandard::Ntsc,
        aperture: Aperture::FullRaster,
    }
}

impl Default for TestPatternSession {
    fn default() -> Self {
        Self::new()
    }
}

impl CoreSession for TestPatternSession {
    fn execution(&self) -> Option<top_host_api::ExecutionReport> {
        self.execution.clone()
    }

    fn info(&self) -> &CoreInfo {
        &self.info
    }

    fn caps(&self) -> &SessionCaps {
        &SessionCaps {
            probe: true,
            layers: false,
            timestamped_input: false,
            managed_states: false,
            determinism_claim: false,
            preserves_state_on_load_failure: true,
        }
    }

    fn av_info(&self) -> AvInfo {
        AvInfo {
            width: WIDTH,
            height: HEIGHT,
            max_width: WIDTH,
            max_height: HEIGHT,
            aspect: ASPECT,
            fps: FPS,
            sample_rate: RATE,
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
        Some(&[])
    }
    fn push_event(&mut self, _ev: HostEvent) -> Result<(), EventError> {
        Ok(())
    }

    fn run_frame<'frame>(
        &'frame mut self,
        ctl: RunControl,
        out: &mut FrameOutputs<'_, 'frame>,
    ) -> RunOutcome {
        out.video = VideoOut::None;
        if self.fields == MAX_FIELDS {
            return RunOutcome::FrameDone;
        }
        let stop = self.advance();
        if ctl.video {
            self.draw();
            out.video = VideoOut::Software(FrameRef {
                pixels: &self.pixels,
                width: WIDTH,
                height: HEIGHT,
                pitch: PITCH,
                format: PixelFormat::Xrgb8888,
                aspect: ASPECT,
                field: Some(&self.field),
            });
        }
        if ctl.audio {
            let first = self.field.start.edge;
            for (index, sample) in self.pcm.iter_mut().enumerate() {
                let phase = (first + index as u64) % 120;
                *sample = [if phase < 60 { 4096 } else { -4096 }; 2];
            }
            out.audio.push(PcmBatch {
                first,
                rate: RATE,
                frames: &self.pcm,
            });
        }
        stop.map_or(RunOutcome::FrameDone, RunOutcome::Stopped)
    }

    fn save_state(
        &mut self,
        ctx: StateContext,
        sink: &mut dyn StateSink,
    ) -> Result<StateToken, StateError> {
        if ctx == StateContext::SameInstanceManaged {
            return Err(StateError::Unsupported);
        }
        sink.write(&self.fields.to_be_bytes())?;
        Ok(StateToken::Unmanaged)
    }

    fn load_state(&mut self, ctx: StateContext, src: StateSource<'_>) -> Result<(), StateError> {
        let StateSource::Bytes(bytes) = src else {
            return Err(StateError::Unsupported);
        };
        if ctx == StateContext::SameInstanceManaged {
            return Err(StateError::Unsupported);
        }
        let fields = u64::from_be_bytes(bytes.try_into().map_err(|_| StateError::Invalid)?);
        if fields > MAX_FIELDS {
            return Err(StateError::Invalid);
        }
        self.set_fields(fields);
        self.step = None;
        Ok(())
    }

    fn release_state(&mut self, _token: StateToken) {}
    fn reset(&mut self, _kind: ResetKind) -> Result<(), EventError> {
        self.set_fields(0);
        self.step = None;
        Ok(())
    }

    fn integrity(&self) -> IntegrityReport {
        IntegrityReport::default()
    }
    fn probe(&mut self) -> Option<&mut dyn Probe> {
        Some(self)
    }
    fn layers(&mut self) -> Option<&mut dyn LayerTap> {
        None
    }
}

impl OptionSet for TestPatternSession {
    fn categories(&self) -> &[OptionCategory] {
        &[]
    }
    fn schema(&self) -> &[OptionDef] {
        &[]
    }
    fn value(&self, _key: &str) -> Option<&str> {
        None
    }
}

impl PortSet for TestPatternSession {
    fn devices(&self, _port: u32) -> &[PortDevice] {
        &[]
    }
    fn device(&self, _port: u32) -> Option<u32> {
        None
    }
    fn set_device(&mut self, _port: u32, _device: u32) -> Result<(), ControlError> {
        Err(ControlError::Unsupported)
    }
}

impl MemoryMap for TestPatternSession {
    fn descriptors(&self) -> &[MemoryDescriptor] {
        &[MemoryDescriptor {
            space: RAM,
            start: 0,
            len: 8,
            read_only: true,
            big_endian: true,
        }]
    }

    fn view(&self, region: usize) -> Option<&[u8]> {
        (region == 0).then_some(&self.ram)
    }
}

fn label(pc: u32) -> (alloc::string::String, u32) {
    (
        if pc == 0 { "start" } else { "pattern" }.into(),
        pc.saturating_sub(1),
    )
}

impl Probe for TestPatternSession {
    fn sources(&self) -> &[(SourceId, &'static str)] {
        &[(SOURCE, "Pattern")]
    }
    fn cpus(&self) -> &[DebugCpu] {
        &[DebugCpu {
            source: SOURCE,
            name: "Pattern",
            address_digits: 2,
            space: RAM,
            ram_start: 0,
        }]
    }
    fn address_spaces(&self) -> &[(AddressSpace, &'static str)] {
        &[(RAM, "Counter")]
    }
    fn location(&self, master: SourceId) -> Result<Location, DebugError> {
        if master != SOURCE {
            return Err(DebugError::Unavailable);
        }
        let pc = self.pc();
        Ok(Location {
            pc,
            bytes: vec![u8::try_from(pc).unwrap()],
            complete: true,
            label: Some(label(pc)),
        })
    }
    fn listing(
        &self,
        master: SourceId,
        pc: u32,
        rows: usize,
    ) -> Result<Vec<ListingLine>, DebugError> {
        if master != SOURCE || pc >= 4 {
            return Err(DebugError::InvalidTarget);
        }
        Ok((pc..4)
            .take(rows)
            .map(|pc| ListingLine {
                pc,
                bytes: vec![u8::try_from(pc).unwrap()],
                label: Some(label(pc)),
                text: "FIELD".into(),
                target: (pc == 3).then(|| label(0)),
            })
            .collect())
    }
    fn armed(&self) -> bool {
        self.breakpoint.is_some() || self.step.is_some() || !self.pc_rules.is_empty()
    }
    fn rules(&self) -> Vec<(RuleId, Rule)> {
        self.pc_rules
            .iter()
            .map(|&(id, pc)| {
                (
                    id,
                    Rule {
                        source: SOURCE,
                        selector: RuleSelector::Instruction { pc },
                    },
                )
            })
            .chain(self.breakpoint.map(|(id, index)| {
                (
                    id,
                    Rule {
                        source: SOURCE,
                        selector: RuleSelector::Field { index },
                    },
                )
            }))
            .collect()
    }
    fn break_at_label(&mut self, name: &str) -> Result<RuleId, DebugError> {
        let pc = match name {
            "start" => 0,
            "pattern" => 1,
            _ => return Err(DebugError::InvalidTarget),
        };
        self.set_rule(Rule {
            source: SOURCE,
            selector: RuleSelector::Instruction { pc },
        })
    }
    fn set_rule(&mut self, rule: Rule) -> Result<RuleId, DebugError> {
        if rule.source != SOURCE {
            return Err(DebugError::Unsupported);
        }
        match rule.selector {
            RuleSelector::Instruction { pc } if pc < 4 => {
                let id = self.allocate_rule()?;
                self.pc_rules.push((id, pc));
                Ok(id)
            }
            RuleSelector::Field { index } if self.breakpoint.is_none() => {
                if index <= self.fields || index > MAX_FIELDS {
                    return Err(DebugError::InvalidTarget);
                }
                let id = self.allocate_rule()?;
                self.breakpoint = Some((id, index));
                Ok(id)
            }
            _ => Err(DebugError::Unsupported),
        }
    }
    fn clear_rule(&mut self, id: RuleId) -> Result<(), DebugError> {
        if self.breakpoint.is_some_and(|(r, _)| r == id) {
            self.breakpoint = None;
        } else if self.step.is_some_and(|(r, _)| r == id) {
            self.step = None;
        } else if let Some(i) = self.pc_rules.iter().position(|(r, _)| *r == id) {
            self.pc_rules.remove(i);
        } else {
            return Err(DebugError::UnknownRule);
        }
        Ok(())
    }
    fn step(&mut self, unit: StepUnit) -> Result<RuleId, DebugError> {
        if !matches!(
            unit,
            StepUnit::Field | StepUnit::Instruction { master: SOURCE }
        ) {
            return Err(DebugError::Unsupported);
        }
        let id = self.allocate_rule()?;
        self.step = Some((id, unit));
        Ok(id)
    }

    fn pause(&mut self) -> Result<Time, DebugError> {
        Ok(Time {
            domain: DomainId::Md,
            edge: self.fields * FIELD_EDGES,
        })
    }

    fn peek(&self, space: AddressSpace, address: u64, out: &mut [u8]) -> Result<(), DebugError> {
        if space != RAM {
            return Err(DebugError::Unavailable);
        }
        let start = usize::try_from(address).map_err(|_| DebugError::Unavailable)?;
        let end = start
            .checked_add(out.len())
            .ok_or(DebugError::Unavailable)?;
        out.copy_from_slice(self.ram.get(start..end).ok_or(DebugError::Unavailable)?);
        Ok(())
    }

    fn registers(&self, master: SourceId) -> Result<Vec<Register>, DebugError> {
        if master != SOURCE {
            return Err(DebugError::Unavailable);
        }
        Ok(vec![Register {
            bits: 64,
            name: "field",
            value: self.fields,
        }])
    }

    fn last_writer(&self, _storage: AddressSpace, _offset: u64) -> Result<LastWriter, DebugError> {
        Err(DebugError::Unsupported)
    }

    fn write(
        &mut self,
        _space: AddressSpace,
        _address: u64,
        _lanes: u8,
        _value: u64,
        _at: Time,
    ) -> Result<(), DebugError> {
        Err(DebugError::Unsupported)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use top_host_api::{AudioSink, Effect, EffectSink, ExecutionPhase};

    #[derive(Default, Debug, Eq, PartialEq)]
    struct Recording {
        first: u64,
        pcm: Vec<[i16; 2]>,
    }

    impl AudioSink for Recording {
        fn push(&mut self, batch: PcmBatch<'_>) {
            assert_eq!(batch.rate, RATE);
            assert!(self.pcm.is_empty());
            self.first = batch.first;
            self.pcm.extend_from_slice(batch.frames);
        }
    }

    struct NoEffects;
    impl EffectSink for NoEffects {
        fn stage(&mut self, _: Effect) {
            panic!("pattern has no edge effects");
        }
    }

    #[derive(Default)]
    struct StateBuffer(Vec<u8>);

    impl StateSink for StateBuffer {
        fn write(&mut self, bytes: &[u8]) -> Result<(), StateError> {
            self.0.extend_from_slice(bytes);
            Ok(())
        }
    }

    const PLAY: RunControl = RunControl {
        video: true,
        audio: true,
        audio_never_needed: false,
        phase: ExecutionPhase::Retained,
    };
    const HIDDEN: RunControl = RunControl {
        video: false,
        audio: false,
        audio_never_needed: true,
        phase: ExecutionPhase::Speculative,
    };

    #[derive(Debug, Eq, PartialEq)]
    struct Frame {
        outcome: RunOutcome,
        picture: Option<(FieldInfo, Vec<u8>)>,
        sound: Recording,
    }

    fn run(session: &mut dyn CoreSession, control: RunControl) -> Frame {
        let mut sound = Recording::default();
        let mut out = FrameOutputs {
            video: VideoOut::Duplicate,
            audio: &mut sound,
            effects: &mut NoEffects,
        };
        let outcome = session.run_frame(control, &mut out);
        // The sink is the host's again while the frame is still borrowed.
        let FrameOutputs { video, .. } = out;
        assert_eq!(!sound.pcm.is_empty(), control.audio);
        let picture = match video {
            VideoOut::Software(frame) => {
                assert_eq!(
                    (frame.width, frame.height, frame.pitch),
                    (WIDTH, HEIGHT, PITCH)
                );
                assert_eq!(frame.format, PixelFormat::Xrgb8888);
                assert_eq!(frame.pixels.len(), (HEIGHT * PITCH) as usize);
                Some((*frame.field.unwrap(), frame.pixels.to_vec()))
            }
            VideoOut::None => None,
            other => panic!("unexpected output {other:?}"),
        };
        Frame {
            outcome,
            picture,
            sound,
        }
    }

    #[test]
    fn pattern_moves_and_tone_keeps_its_phase_across_fields() {
        let mut session = TestPatternSession::new();
        let first = run(&mut session, PLAY);
        let second = run(&mut session, PLAY);
        let (field, pixels) = first.picture.unwrap();
        let (next_field, next_pixels) = second.picture.unwrap();
        assert_ne!(pixels, next_pixels);
        assert_eq!(field.start, Time::md(0));
        assert_eq!(field.end, next_field.start);
        assert_eq!(next_field.index, 1);
        assert_eq!(first.sound.first, 0);
        assert_eq!(second.sound.first, 800);
        assert_eq!(first.sound.pcm.len(), 800);
        assert_eq!(first.sound.pcm[0], [4096; 2]);
        assert_eq!(first.sound.pcm[60], [-4096; 2]);
        assert_eq!(second.sound.pcm[0], [-4096; 2]);
        assert_eq!(second.sound.pcm[40], [4096; 2]);
    }

    #[test]
    fn delivery_flags_and_phase_do_not_change_the_next_field() {
        let mut reference = TestPatternSession::new();
        run(&mut reference, PLAY);
        let expected = run(&mut reference, PLAY);
        for (video, audio) in [(false, false), (true, false), (false, true), (true, true)] {
            let mut session = TestPatternSession::new();
            let hidden = run(
                &mut session,
                RunControl {
                    video,
                    audio,
                    ..HIDDEN
                },
            );
            assert_eq!(hidden.picture.is_some(), video);
            assert_eq!(!hidden.sound.pcm.is_empty(), audio);
            assert_eq!(run(&mut session, PLAY), expected);
        }
    }

    #[test]
    fn breakpoint_finalizes_once_and_leaves_peek_at_the_returned_cut() {
        let mut session = TestPatternSession::new();
        let probe = session.probe().unwrap();
        let id = probe
            .set_rule(Rule {
                source: SOURCE,
                selector: RuleSelector::Field { index: 2 },
            })
            .unwrap();
        assert_eq!(probe.clear_rule(id + 1), Err(DebugError::UnknownRule));
        assert_eq!(run(&mut session, PLAY).outcome, RunOutcome::FrameDone);
        let frame = run(&mut session, PLAY);
        let RunOutcome::Stopped(stop) = frame.outcome else {
            panic!("expected a breakpoint");
        };
        assert_eq!(stop.cut, Time::md(1600));
        assert_eq!(stop.cut, stop.field_target);
        assert_eq!(frame.picture.unwrap().0.end, stop.cut);
        assert!(stop.field_finalized);
        assert_eq!(stop.stops[0].rule_id, id);
        assert!(!stop.stops[0].pending);
        assert_eq!(
            session.memory().view(0),
            Some(2_u64.to_be_bytes().as_slice())
        );
        let probe = session.probe().unwrap();
        assert_eq!(probe.pause(), Ok(stop.cut));
        let mut bytes = [0xAA; 2];
        assert_eq!(probe.peek(RAM, 6, &mut bytes), Ok(()));
        assert_eq!(bytes, [0, 2]);
        assert_eq!(probe.peek(RAM, 7, &mut bytes), Err(DebugError::Unavailable));
        assert_eq!(bytes, [0, 2]);
        assert_eq!(run(&mut session, PLAY).picture.unwrap().0.index, 2);
    }

    #[test]
    fn rule_fires_again_after_a_load_or_a_reset_until_it_is_cleared() {
        fn stops_at_second_field(session: &mut TestPatternSession) -> bool {
            assert_eq!(run(session, PLAY).outcome, RunOutcome::FrameDone);
            matches!(run(session, PLAY).outcome, RunOutcome::Stopped(_))
        }
        let rule = |index| Rule {
            source: SOURCE,
            selector: RuleSelector::Field { index },
        };
        let mut session = TestPatternSession::new();
        let mut power_on = StateBuffer::default();
        session
            .save_state(StateContext::SameInstance, &mut power_on)
            .unwrap();
        let probe = session.probe().unwrap();
        assert_eq!(probe.set_rule(rule(0)), Err(DebugError::InvalidTarget));
        let id = probe.set_rule(rule(2)).unwrap();
        assert_eq!(probe.set_rule(rule(3)), Err(DebugError::Unsupported));
        assert!(stops_at_second_field(&mut session));
        session
            .load_state(StateContext::SameInstance, StateSource::Bytes(&power_on.0))
            .unwrap();
        assert!(stops_at_second_field(&mut session));
        session.reset(ResetKind::Soft).unwrap();
        assert!(stops_at_second_field(&mut session));
        session.reset(ResetKind::Soft).unwrap();
        assert_eq!(session.probe().unwrap().clear_rule(id), Ok(()));
        assert!(!stops_at_second_field(&mut session));
    }

    #[test]
    fn requests_the_fixture_does_not_serve_are_refused() {
        let mut session = TestPatternSession::new();
        let mut sink = StateBuffer::default();
        let managed = StateContext::SameInstanceManaged;
        assert_eq!(
            session.save_state(managed, &mut sink),
            Err(StateError::Unsupported)
        );
        assert!(sink.0.is_empty());
        for (context, source) in [
            (managed, StateSource::Bytes(&[0; 8])),
            (StateContext::File, StateSource::Managed([0; 16])),
        ] {
            assert_eq!(
                session.load_state(context, source),
                Err(StateError::Unsupported)
            );
        }
        let other = SourceId(SOURCE.0 + 1);
        let probe = session.probe().unwrap();
        let rule = Rule {
            source: other,
            selector: RuleSelector::Field { index: 1 },
        };
        assert_eq!(probe.set_rule(rule), Err(DebugError::Unsupported));
        assert_eq!(probe.registers(other), Err(DebugError::Unavailable));
        assert_eq!(probe.registers(SOURCE).unwrap()[0].value, 0);
        let mut byte = [0];
        assert_eq!(
            probe.peek(AddressSpace(RAM.0 + 1), 0, &mut byte),
            Err(DebugError::Unavailable)
        );
    }

    #[test]
    fn restore_repeats_output_and_invalid_state_preserves_ram() {
        let mut session = TestPatternSession::new();
        assert!(session.caps().preserves_state_on_load_failure);
        run(&mut session, PLAY);
        let mut saved = StateBuffer::default();
        session
            .save_state(StateContext::SameBinary, &mut saved)
            .unwrap();
        let expected = run(&mut session, PLAY);
        let bad = session.load_state(StateContext::File, StateSource::Bytes(&saved.0[..7]));
        assert_eq!(bad, Err(StateError::Invalid));
        assert_eq!(
            session.memory().view(0),
            Some(2_u64.to_be_bytes().as_slice())
        );
        session
            .load_state(StateContext::File, StateSource::Bytes(&saved.0))
            .unwrap();
        assert_eq!(run(&mut session, PLAY), expected);
        session.reset(ResetKind::PowerOn).unwrap();
        assert_eq!(session.memory().view(0), Some([0; 8].as_slice()));
    }
}
