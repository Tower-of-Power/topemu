// SPDX-License-Identifier: MPL-2.0
use std::{
    convert::Infallible,
    fs::OpenOptions,
    num::NonZeroU64,
    panic::{self, AssertUnwindSafe},
    path::Path,
    time::Instant,
};

use serde::{Deserialize, Serialize};
use top_core::{
    Board, HackId, InputEvent, Md, MdLoadError, MdOptions, MdOutput, Play, PortId, RenderError,
    RunOutcome, System, Time, VideoHacks,
    av::{
        AudioSink, Field, FieldWriter, PcmBatch, PixelCode, SourceLine, SourceSpan, audio_digest,
    },
    buttons,
    cartridge::Format,
};
use top_session::{MEASURED, Surface};

pub mod declared;
mod md;
pub mod s32x;
mod sms;
pub use md::sweep;
pub use sms::{SgHints, SmsProfile, sms_sweep};

use crate::instructions::Instructions;

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Change {
    pub field: u64,
    pub port: u8,
    pub buttons: u16,
}

pub fn default_script() -> Vec<Change> {
    [
        (600, buttons::START),
        (606, 0),
        (900, buttons::A),
        (901, 0),
        (1200, buttons::START),
        (1206, 0),
        (1800, buttons::START),
        (1806, 0),
        (2100, buttons::A),
        (2101, 0),
        (2400, buttons::START),
        (2406, 0),
    ]
    .into_iter()
    .map(|(field, buttons)| Change {
        field,
        port: 0,
        buttons,
    })
    .collect()
}

#[derive(Deserialize, Serialize)]
#[allow(clippy::struct_excessive_bools)] // Independent command-line switches.
pub struct Settings {
    pub fields: u64,
    pub stuck_fields: usize,
    pub black_fields: u64,
    pub silent_below: u16,
    pub pal: bool,
    pub bios_boot: bool,
    pub wall_time: bool,
    pub script: Vec<Change>,
    pub japan: bool,
    pub s32x_bios: Option<[std::path::PathBuf; 3]>,
    /// SSP1601 internal ROM for the Mega Drive boards that carry an SVP.
    #[serde(skip)]
    pub svp_irom: Option<Box<[u8]>>,
    /// Folder of the firmware files of declared families. The images in use
    /// are in the identity of their runs.
    #[serde(skip)]
    pub firmware: std::path::PathBuf,
}

#[derive(Clone, Copy, Default, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    #[default]
    Completed,
    Panicked,
    Stopped,
    LoadError,
    NeedsBoardProfile,
    RunError,
    Ambiguous,
    UnsupportedFamily,
    UnavailableBios,
    HostFailure,
    HostTimeout,
    NotApplicable,
}

#[derive(Default, Serialize)]
pub struct Pass {
    status: Status,
    fields: u64,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    faults: Vec<Fault>,
    #[serde(skip_serializing_if = "Option::is_none")]
    stop_tick: Option<u64>,
    /// Registry-default hypotheses the strict replay needed, in order.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    hypotheses: Vec<Hypothesis>,
}

/// A default-enabled registered hack the game required, and where.
#[derive(Serialize)]
struct Hypothesis {
    field: u64,
    tick: u64,
    unknowns: Vec<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    debug_write: Option<DebugWrite>,
}

#[derive(Serialize)]
struct DebugWrite {
    selector: u8,
    word: u16,
    master: u8,
    writer_pc: Option<u32>,
}

impl DebugWrite {
    fn from_error(error: RenderError) -> Option<Self> {
        if let RenderError::DebugWrite {
            selector,
            word,
            master,
            pc,
            ..
        } = error
        {
            Some(Self {
                selector,
                word,
                master,
                writer_pc: pc,
            })
        } else {
            None
        }
    }
}

#[derive(Serialize)]
struct Fault {
    reason: &'static str,
    unknowns: Vec<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    debug_write: Option<DebugWrite>,
}

impl Fault {
    fn render(error: RenderError) -> Self {
        let (reason, ids): (_, &[_]) = match error {
            RenderError::UnknownClock => ("unknown_clock", &["U-0118"]),
            RenderError::DmaCopyCd4Clear => ("dma_copy_cd4_clear", &["U-0300"]),
            RenderError::Slot => ("slot", &["U-0002"]),
            RenderError::PbcTransferBusy => ("pbc_transfer_busy", &["U-0503"]),
            RenderError::CpuClockMultiplier => ("cpu_clock_multiplier", &[]),
            RenderError::LegacySchedule => ("legacy_schedule", &["U-0002"]),
            RenderError::UnsupportedPlaneSize => ("plane_size", &["U-0105"]),
            RenderError::DebugWrite { required, .. } if required.bits() != 0 => {
                ("disabled_hacks", &["U-0003"])
            }
            RenderError::DebugMode
            | RenderError::DebugWrite { .. }
            | RenderError::PsgOverride(_) => ("debug_mode", &["U-0003"]),
            RenderError::DisabledHacks(hacks) => {
                return Self {
                    reason: "disabled_hacks",
                    unknowns: hack_unknowns(hacks),
                    debug_write: None,
                };
            }
        };
        Self {
            reason,
            unknowns: ids.to_vec(),
            debug_write: DebugWrite::from_error(error),
        }
    }
}

/// Each `HackId` with the unknown named by its docs/hacks registry entry.
const HACKS: [(HackId, &str); 12] = [
    (HackId::H32Phase, "U-0002"),
    (HackId::NtscV30, "U-0100"),
    (HackId::FirstBlankSchedule, "U-0291"),
    (HackId::DisplayTransition, "U-0292"),
    (HackId::LineZeroPrefetch, "U-0293"),
    (HackId::OddSatWrite, "U-0109"),
    (HackId::H32SpriteMask, "U-0110"),
    (HackId::WindowSliver, "U-0294"),
    (HackId::DebugForcing, "U-0003"),
    (HackId::SvpCartridgeBoot, "U-0197"),
    (HackId::DebugUnresolved, "U-0003"),
    (HackId::NativeMode4Timing, "U-0002"),
];

fn hack_unknowns(hacks: VideoHacks) -> Vec<&'static str> {
    let mut ids = Vec::new();
    for (id, unknown) in HACKS {
        if hacks.used(id) && !ids.contains(&unknown) {
            ids.push(unknown);
        }
    }
    ids
}

fn union(a: VideoHacks, b: VideoHacks) -> VideoHacks {
    HACKS.into_iter().fold(
        a,
        |set, (id, _)| {
            if b.used(id) { set.with(id, true) } else { set }
        },
    )
}

/// The hypotheses of a strict stop, when every one is a registry default
/// that the normal pass already runs with and the replay has not enabled.
fn default_hypotheses(outcome: &RunOutcome<Infallible>, enabled: VideoHacks) -> Option<VideoHacks> {
    let RunOutcome::DeviceStopped { errors, stops, .. } = outcome else {
        return None;
    };
    let mut missing = VideoHacks::STRICT;
    for (_, error) in errors {
        let hacks = match error {
            RenderError::DisabledHacks(hacks)
            | RenderError::DebugWrite {
                required: hacks, ..
            } if hacks.bits() != 0 => hacks,
            _ => {
                return None;
            }
        };
        missing = union(missing, *hacks);
    }
    let defaults = MdOptions::DEFAULT_HACKS.bits();
    (stops.is_empty()
        && missing.bits() != 0
        && missing.bits() & !defaults == 0
        && missing.bits() & enabled.bits() == 0)
        .then_some(missing)
}

impl Pass {
    fn stopped(&mut self, outcome: RunOutcome<Infallible>) {
        self.status = Status::Stopped;
        match outcome {
            RunOutcome::DeviceStopped { cut, errors, .. } => {
                self.stop_tick = Some(cut.edge);
                self.faults
                    .extend(errors.into_iter().map(|(_, error)| Fault::render(error)));
            }
            RunOutcome::UnknownHardware { cut, evidence } => {
                self.stop_tick = Some(cut.edge);
                self.faults.push(Fault {
                    reason: "unknown_hardware",
                    unknowns: vec![evidence],
                    debug_write: None,
                });
            }
            _ => self.status = Status::RunError,
        }
    }
}

#[derive(Default, Serialize)]
#[allow(clippy::struct_excessive_bools)] // Independent observations in the report.
pub struct Report {
    normal: Pass,
    strict: Pass,
    pub class: &'static str,
    stuck: bool,
    black: bool,
    /// A stuck candidate may respond, time out or have an incomplete probe.
    #[serde(skip_serializing_if = "Option::is_none")]
    stuck_probe: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    black_probe: Option<&'static str>,
    /// One-based numbers of the first and last fields with a non-backdrop dot.
    first_picture_field: Option<u64>,
    last_picture_field: Option<u64>,
    longest_black_run: u64,
    silent: bool,
    pcm_peak: u16,
    sram_written: bool,
    vid2: Option<String>,
    aud1: Option<String>,
    user_instructions: Option<u64>,
    user_instructions_per_emulated_second: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    wall_seconds: Option<f64>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    thumbnail_errors: Vec<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    video_changes: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    cartridge_board: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    cartridge_board_inferred: Option<bool>,
    #[serde(skip)]
    unresolved_sms_board: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    booted: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    progress_fields: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    input_response: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    unsupported_peripheral: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    required_override: Option<&'static str>,
    /// The firmware slots without an image.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    needs_firmware: Vec<&'static str>,
}

impl Report {
    pub fn with_status(status: Status) -> Self {
        let mut report = Self::default();
        report.normal.status = status;
        report.strict.status = Status::NotApplicable;
        report.class = report.classify();
        report
    }

    pub fn without_peripheral(peripheral: &'static str) -> Self {
        Self {
            booted: Some(false),
            unsupported_peripheral: Some(peripheral),
            class: "unsupported_peripheral",
            ..Self::with_status(Status::NotApplicable)
        }
    }

    fn record_field_output(&mut self, field: &Field<'_>, audio: &Audio) -> Option<u64> {
        let vid2 = field.digest()?;
        let aud1 = audio_digest(audio.first, &audio.frames)?;
        self.normal.fields += 1;
        self.vid2 = Some(format!("{vid2:016x}"));
        self.aud1 = Some(format!("{aud1:016x}"));
        if let Some(peak) = audio
            .frames
            .iter()
            .flatten()
            .map(|sample| sample.unsigned_abs())
            .max()
        {
            self.pcm_peak = self.pcm_peak.max(peak);
        }
        Some(vid2)
    }

    fn record_cost(&mut self, instructions: Option<u64>, ticks: u64, clock: u64) {
        self.user_instructions = instructions;
        if let Some(count) = instructions.filter(|_| ticks != 0) {
            self.user_instructions_per_emulated_second =
                u64::try_from(u128::from(count) * u128::from(clock) / u128::from(ticks)).ok();
        }
    }

    fn classify(&self) -> &'static str {
        match (&self.normal.status, &self.strict.status) {
            (Status::Panicked, _) | (_, Status::Panicked) => "panic",
            (Status::NeedsBoardProfile, _) => "needs_board_profile",
            (Status::LoadError, _) => "load_error",
            (Status::Ambiguous, _) => "ambiguous",
            (Status::UnavailableBios, _) => "unavailable_bios",
            (Status::HostFailure, _) => "host_failure",
            (Status::HostTimeout, _) => "host_timeout",
            (Status::RunError, _)
            | (_, Status::RunError | Status::LoadError | Status::NeedsBoardProfile) => "run_error",
            (Status::Stopped, _) => "device_stop",
            _ if self.unsupported_peripheral.is_some() => "unsupported_peripheral",
            _ if self.unresolved_sms_board && self.black && self.first_picture_field.is_none() => {
                "needs_board_profile"
            }
            _ if self.stuck => "stuck",
            _ if self.black && self.first_picture_field.is_none() => "no_picture",
            _ if self.black => "black",
            _ if self.silent => "silent",
            (_, Status::Stopped) => "strict_stop",
            _ if !self.strict.hypotheses.is_empty() => "hypotheses",
            _ if self.required_override.is_some() => "required_override",
            _ => "ok",
        }
    }
}

#[derive(Default)]
struct Audio {
    first: u64,
    frames: Vec<[i16; 2]>,
}

impl AudioSink for Audio {
    fn push(&mut self, batch: PcmBatch<'_>) {
        if self.frames.is_empty() {
            self.first = batch.first;
        }
        self.frames.extend_from_slice(batch.frames);
    }
}

/// Whether the loader gives this image a board with an SVP.
pub fn selects_svp(image: &[u8]) -> bool {
    top_cart::Image::load(image, Format::Auto).is_ok_and(|image| {
        // The clock does not take part in the choice of the board.
        top_cart::Board::select_explained(&image, 1, None, None)
            .is_ok_and(|board| board.mapper == top_cart::Mapper::Svp)
    })
}

fn load(image: &[u8], settings: &Settings, options: MdOptions) -> Result<System<Md>, MdLoadError> {
    // The loader refuses the ROM on a board without the chip.
    let svp_irom = settings
        .svp_irom
        .as_deref()
        .filter(|_| selects_svp(image))
        .unwrap_or_default();
    System::load_image(
        Board {
            pal: settings.pal,
            ..Board::EARLY_NTSC
        },
        image,
        Format::Auto,
        Box::new([]),
        svp_irom,
        options,
        NonZeroU64::MIN,
    )
}

/// A cartridge whose header leaves the board open is a board-profile case,
/// not a broken image. A machine profile the loader cannot build (Mega CD)
/// stays a load error.
fn load_status(error: MdLoadError) -> Status {
    if matches!(error, MdLoadError::NeedsBoardProfile(_)) {
        Status::NeedsBoardProfile
    } else {
        Status::LoadError
    }
}

fn input(md: &mut System<Md>, index: u64, changes: &mut &[Change]) -> bool {
    while let Some((change, rest)) = changes
        .split_first()
        .filter(|(change, _)| change.field == index)
    {
        let port = if change.port == 0 {
            PortId::One
        } else {
            PortId::Two
        };
        if md
            .submit_input(md.cut(), port, InputEvent::Pad(change.buttons))
            .is_err()
        {
            return false;
        }
        *changes = rest;
    }
    true
}

fn thumbnail(
    path: &Path,
    field: &Field<'_>,
    rows: (u16, u16),
) -> Result<(), Box<dyn std::error::Error>> {
    let mut surface = Surface::md();
    let info = surface.resolve_md_field(field, rows, MEASURED);
    let frame = surface.frame(&info);
    let target_width = u32::try_from(
        u64::from(frame.height) * frame.aspect.numerator / frame.aspect.denominator.get(),
    )?
    .max(1);
    let mut rgb = Vec::with_capacity(target_width as usize * frame.height as usize * 3);
    for row in frame
        .pixels
        .chunks_exact(frame.pitch as usize)
        .take(frame.height as usize)
    {
        for x in 0..target_width {
            let at = (((2 * x + 1) * frame.width) / (2 * target_width)) as usize * 4;
            let [_, r, g, b] = u32::from_ne_bytes(row[at..at + 4].try_into()?).to_be_bytes();
            rgb.extend_from_slice(&[r, g, b]);
        }
    }
    if path.is_symlink() {
        return Err("refusing symlink thumbnail".into());
    }
    let mut options = OpenOptions::new();
    options.create(true).write(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        options.mode(0o600);
    }
    let mut encoder = png::Encoder::new(options.open(path)?, target_width, frame.height);
    encoder.set_color(png::ColorType::Rgb);
    encoder.set_depth(png::BitDepth::Eight);
    let mut png = encoder.write_header()?;
    png.write_image_data(&rgb)?;
    png.finish()?;
    Ok(())
}

/// Replay with every hypothesis disabled. A stop that only needs registry
/// defaults (which the normal pass runs with) is recorded as a hypothesis,
/// and the replay restarts with exactly those hypotheses enabled, so later
/// stops still describe the game. Only the first round is `strict_video`;
/// later rounds select hypotheses through the registry, which leaves
/// strict-only checks such as U-0300 to the fields before the first one.
fn strict(image: &[u8], settings: &Settings, pass: &mut Pass) {
    let mut enabled = VideoHacks::STRICT;
    loop {
        let options = if enabled == VideoHacks::STRICT {
            MdOptions {
                strict_video: true,
                ..MdOptions::default()
            }
        } else {
            MdOptions {
                video_hacks: Some(enabled),
                ..MdOptions::default()
            }
        };
        let mut md = match load(image, settings, options) {
            Ok(md) => md,
            Err(MdLoadError::SvpIromMissing) if !enabled.used(HackId::SvpCartridgeBoot) => {
                // Boot configuration is required before execution can begin.
                let missing = VideoHacks::STRICT.with(HackId::SvpCartridgeBoot, true);
                pass.hypotheses.push(Hypothesis {
                    field: 0,
                    tick: 0,
                    debug_write: None,
                    unknowns: hack_unknowns(missing),
                });
                enabled = union(enabled, missing);
                continue;
            }
            Err(error) => {
                pass.status = load_status(error);
                return;
            }
        };
        let mut changes = settings.script.as_slice();
        let mut recovery = md.slot();
        pass.fields = 0;
        let mut restart = false;
        for index in 0..settings.fields {
            let Some(interval) = md
                .predict_field()
                .filter(|_| input(&mut md, index, &mut changes))
            else {
                pass.status = Status::RunError;
                return;
            };
            let target = Time::md(interval.end);
            let outcome = md.run_until(&mut Play, target, &mut recovery);
            if outcome == RunOutcome::Reached(target) {
                pass.fields += 1;
                continue;
            }
            if let (Some(missing), RunOutcome::DeviceStopped { cut, errors, .. }) =
                (default_hypotheses(&outcome, enabled), &outcome)
            {
                pass.hypotheses.push(Hypothesis {
                    field: index,
                    tick: cut.edge,
                    debug_write: errors
                        .iter()
                        .find_map(|(_, error)| DebugWrite::from_error(*error)),
                    unknowns: hack_unknowns(missing),
                });
                enabled = union(enabled, missing);
                restart = true;
            } else {
                pass.stopped(outcome);
            }
            break;
        }
        if !restart {
            return;
        }
    }
}

fn normal(image: &[u8], settings: &Settings, capture: Option<(&Path, &str)>, report: &mut Report) {
    let mut md = match load(image, settings, MdOptions::default()) {
        Ok(md) => md,
        Err(error) => {
            report.normal.status = load_status(error);
            return;
        }
    };
    let mut changes = if capture.is_some() {
        settings.script.as_slice()
    } else {
        &[]
    };
    let mut recovery = md.slot();
    let mut lines = vec![SourceLine::default(); 520];
    let mut spans = vec![SourceSpan::default(); 220_000];
    let mut codes = vec![PixelCode(0); 220_000];
    let mut staging = MdOutput::with_capacity(2_000, codes.len(), 1_000);
    staging.compare_backdrop(true);
    let mut audio = Audio::default();
    let mut liveness = Liveness {
        black_fields: 0,
        tail: std::collections::VecDeque::new(),
        ram: md.work_ram().to_vec(),
    };
    let start = (capture.is_some() && settings.wall_time).then(Instant::now);
    let mut instructions = capture.map_or_else(Instructions::default, |_| Instructions::start());
    let mut ticks = 0;
    for index in 0..settings.fields {
        let Some(interval) = md
            .predict_field()
            .filter(|_| input(&mut md, index, &mut changes))
        else {
            report.normal.status = Status::RunError;
            break;
        };
        let target = Time::md(interval.end);
        let mut video = FieldWriter::new(&mut lines, &mut spans, &mut codes);
        audio.first = md.audio_position();
        audio.frames.clear();
        let outcome = md.run_with_output(
            &mut Play,
            target,
            &mut recovery,
            &mut staging,
            &mut video,
            &mut audio,
        );
        report.sram_written |= staging.sram_written();
        if outcome != RunOutcome::Reached(target) {
            report.normal.stopped(outcome);
            if let Some(stop) = report.normal.stop_tick {
                ticks += stop.saturating_sub(interval.start);
            }
            break;
        }
        let field = video.finish(md.field_info(index, interval));
        if report.record_field_output(&field, &audio).is_none() {
            report.normal.status = Status::RunError;
            break;
        }
        ticks += interval.end - interval.start;
        liveness.field(&md, staging.non_backdrop(), index + 1, settings, report);

        let number = index + 1;
        if let Some((output, sha1)) = capture
            && matches!(number, 600 | 1800 | 3600)
        {
            instructions.pause();
            if thumbnail(
                &output.join(format!("{sha1}-{number}.png")),
                &field,
                md.video_field_rows(field.info.parity),
            )
            .is_err()
            {
                report.thumbnail_errors.push(number);
            }
            instructions.resume();
        }
    }
    let clock = if settings.pal { 53_203_424 } else { 53_693_175 } * 3;
    report.record_cost(instructions.finish(), ticks, clock);
    report.wall_seconds = start.map(|start| start.elapsed().as_secs_f64());
    if matches!(report.normal.status, Status::Completed) {
        report.silent = report.pcm_peak < settings.silent_below;
        liveness.finish(&mut md, &mut recovery, &mut staging, settings, report);
    }
}

/// Black and stuck evidence over the trailing fields of the normal pass.
struct Liveness {
    black_fields: u64,
    tail: std::collections::VecDeque<u32>,
    ram: Vec<u8>,
}

impl Liveness {
    fn field(
        &mut self,
        md: &System<Md>,
        non_backdrop: bool,
        number: u64,
        settings: &Settings,
        report: &mut Report,
    ) {
        observe_picture(&mut self.black_fields, non_backdrop, number, report);
        // A game that polls the VDP with interrupts masked also samples as a
        // tight mask-7 loop. Only a field that leaves work RAM unchanged counts.
        let ram_changed = md.work_ram() != self.ram.as_slice();
        if ram_changed {
            self.ram.copy_from_slice(md.work_ram());
        }
        if !ram_changed && md.main_registers().sr & 0x0700 == 0x0700 {
            self.tail.push_back(md.main_debug_pc());
            if self.tail.len() > settings.stuck_fields {
                self.tail.pop_front();
            }
        } else {
            self.tail.clear();
        }
    }

    fn finish(
        &self,
        md: &mut System<Md>,
        recovery: &mut top_core::Slot<top_core::MdMachine>,
        staging: &mut MdOutput,
        settings: &Settings,
        report: &mut Report,
    ) {
        report.black = self.black_fields >= settings.black_fields;
        let black_tail = report.black && report.last_picture_field.is_some();
        let window = self
            .tail
            .iter()
            .min()
            .zip(self.tail.iter().max())
            .filter(|(low, high)| self.tail.len() == settings.stuck_fields && *high - *low < 16)
            .map(|(&low, &high)| low..high + 16);
        if window.is_none() && !black_tail {
            return;
        }
        // An interrupted diagnostic cannot establish an unresponsive loop.
        let mut progress = false;
        let mut picture = false;
        let probe = panic::catch_unwind(AssertUnwindSafe(|| {
            for index in 0..PROBE_FIELDS {
                let interval = md.predict_field()?;
                if let Some(pad) = probe_pad(index) {
                    md.submit_input(md.cut(), PortId::One, InputEvent::Pad(pad))
                        .ok()?;
                }
                let target = Time::md(interval.end);
                if md.run_with_output(&mut Play, target, recovery, staging, &mut (), &mut ())
                    != RunOutcome::Reached(target)
                {
                    return None;
                }
                picture |= staging.non_backdrop();
                progress |= md.work_ram() != self.ram.as_slice()
                    || md.main_registers().sr & 0x0700 != 0x0700
                    || window
                        .as_ref()
                        .is_some_and(|range| !range.contains(&md.main_debug_pc()));
                if (window.is_none() || progress) && (!black_tail || picture) {
                    break;
                }
            }
            Some(())
        }));
        let complete = matches!(probe, Ok(Some(())));
        if window.is_some() {
            report.stuck = complete && !progress;
            report.stuck_probe = Some(if progress {
                "responsive"
            } else if complete {
                "unresponsive"
            } else {
                "incomplete"
            });
        }
        if black_tail {
            report.black_probe = Some(if picture {
                "picture"
            } else if complete {
                "no_picture"
            } else {
                "incomplete"
            });
        }
    }
}

fn observe_picture(trailing_black: &mut u64, visible: bool, number: u64, report: &mut Report) {
    if visible {
        *trailing_black = 0;
        report.first_picture_field.get_or_insert(number);
        report.last_picture_field = Some(number);
    } else {
        *trailing_black += 1;
        report.longest_black_run = report.longest_black_run.max(*trailing_black);
    }
}

/// Release a held button first, then pulse each for six fields with a gap.
/// The remaining fields allow a delayed response outside the measured pass.
const PROBE_FIELDS: u64 = 120;

fn probe_pad(index: u64) -> Option<u16> {
    match index {
        0 | 7 | 14 | 21 | 28 => Some(0),
        1 => Some(buttons::START),
        8 => Some(buttons::A),
        15 => Some(buttons::B),
        22 => Some(buttons::C),
        _ => None,
    }
}

fn run_pass(pass: &mut Pass, run: impl FnOnce(&mut Pass)) {
    if panic::catch_unwind(AssertUnwindSafe(|| run(pass))).is_err() {
        pass.status = Status::Panicked;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn panicking_passes_are_isolated() {
        let mut first = Report::default();
        run_pass(&mut first.strict, |pass| {
            pass.fields = 1;
            panic!("simulated emulation panic");
        });
        assert_eq!(first.classify(), "panic");
        assert_eq!(first.strict.fields, 1);

        let mut second = Report::default();
        run_pass(&mut second.strict, |pass| pass.fields = 2);
        assert_eq!(second.classify(), "ok");
        assert_eq!(second.strict.fields, 2);
    }

    fn disabled(hacks: VideoHacks) -> RunOutcome<Infallible> {
        RunOutcome::DeviceStopped {
            cut: Time::md(30),
            errors: vec![(
                top_core::SourceId::Device(0),
                RenderError::DisabledHacks(hacks),
            )],
            stops: Vec::new(),
        }
    }

    #[test]
    fn only_unenabled_registry_defaults_are_hypotheses() {
        let transition = VideoHacks::STRICT.with(HackId::DisplayTransition, true);
        assert_eq!(
            default_hypotheses(&disabled(transition), VideoHacks::STRICT),
            Some(transition)
        );
        assert_eq!(default_hypotheses(&disabled(transition), transition), None);
        let svp_boot = VideoHacks::STRICT.with(HackId::SvpCartridgeBoot, true);
        assert_eq!(
            default_hypotheses(&disabled(svp_boot), VideoHacks::STRICT),
            Some(svp_boot)
        );
        let off = VideoHacks::STRICT.with(HackId::H32Phase, true);
        assert_eq!(default_hypotheses(&disabled(off), VideoHacks::STRICT), None);
        let plane = RunOutcome::DeviceStopped {
            cut: Time::md(30),
            errors: vec![(
                top_core::SourceId::Device(0),
                RenderError::UnsupportedPlaneSize,
            )],
            stops: Vec::new(),
        };
        assert_eq!(default_hypotheses(&plane, VideoHacks::STRICT), None);
        assert_eq!(
            hack_unknowns(MdOptions::DEFAULT_HACKS),
            ["U-0292", "U-0003", "U-0197"]
        );
    }

    #[test]
    fn classes_separate_the_game_from_the_harness() {
        let mut report = Report::default();
        assert_eq!(report.classify(), "ok");
        report.strict.hypotheses.push(Hypothesis {
            field: 0,
            tick: 30,
            debug_write: None,
            unknowns: vec!["U-0292"],
        });
        assert_eq!(report.classify(), "hypotheses");
        report.strict.status = Status::Stopped;
        assert_eq!(report.classify(), "strict_stop");
        report.black = true;
        assert_eq!(report.classify(), "no_picture");
        report.first_picture_field = Some(1);
        assert_eq!(report.classify(), "black");
        report.normal.status = Status::NeedsBoardProfile;
        assert_eq!(report.classify(), "needs_board_profile");
        report.normal.status = Status::Panicked;
        assert_eq!(report.classify(), "panic");
    }

    #[test]
    fn board_refusals_are_separate_from_machine_profile_failures() {
        for reason in [
            top_core::cartridge::ProfileReason::LargeImage,
            top_core::cartridge::ProfileReason::SerialEeprom,
            top_core::cartridge::ProfileReason::KnownUnresolved,
        ] {
            assert!(matches!(
                load_status(MdLoadError::NeedsBoardProfile(reason)),
                Status::NeedsBoardProfile
            ));
        }
        assert!(matches!(
            load_status(MdLoadError::NeedsProfile),
            Status::LoadError
        ));
        assert!(matches!(
            load_status(MdLoadError::SvpIrom),
            Status::LoadError
        ));
    }

    #[test]
    fn strict_stop_carries_the_unknown_id() {
        let mut report = Report::default();
        report.strict.stopped(RunOutcome::DeviceStopped {
            cut: Time::md(30),
            errors: vec![(
                top_core::SourceId::Device(0),
                RenderError::UnsupportedPlaneSize,
            )],
            stops: Vec::new(),
        });
        assert_eq!(report.classify(), "strict_stop");
        assert_eq!(report.strict.stop_tick, Some(30));
        assert_eq!(report.strict.faults[0].unknowns, ["U-0105"]);
    }
}
