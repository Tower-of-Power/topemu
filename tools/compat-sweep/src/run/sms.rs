// SPDX-License-Identifier: MPL-2.0
use std::collections::VecDeque;

use top_core::{
    av::SourceId,
    cartridge::sms::{Board, BoardChoice, Mapper, Selection, System as CartSystem},
    sms::{
        SOURCE_WIDTH, ScContact, Sms, SmsBoard, SmsExt, SmsFileTools, SmsInput, SmsStateExt,
        VideoAperture,
    },
};
use top_session::{SessionSystem, SmsStaging};

use super::{
    Audio, Change, Deserialize, Field, FieldWriter, Instant, Instructions, NonZeroU64,
    PROBE_FIELDS, PixelCode, Report, Serialize, Settings, SourceLine, SourceSpan, Status, System,
    audio_digest, buttons, observe_picture,
};

#[derive(Clone, Copy, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SmsProfile {
    Sms2ExportNtsc,
    GameGear3155378Ntsc,
    Sg1000Ntsc,
    Sc3000Ntsc,
    Sc3000Pal,
}

impl SmsProfile {
    const fn board(self) -> SmsBoard {
        match self {
            Self::Sms2ExportNtsc => SmsBoard::Sms2ExportNtsc,
            Self::GameGear3155378Ntsc => SmsBoard::GameGear3155378Ntsc,
            Self::Sg1000Ntsc => SmsBoard::Sg1000Ntsc,
            Self::Sc3000Ntsc => SmsBoard::Sc3000Ntsc,
            Self::Sc3000Pal => SmsBoard::Sc3000Pal,
        }
    }

    pub const fn family(self) -> &'static str {
        match self {
            Self::Sms2ExportNtsc => "sms",
            Self::GameGear3155378Ntsc => "gg",
            Self::Sg1000Ntsc => "sg",
            Self::Sc3000Ntsc | Self::Sc3000Pal => "sc",
        }
    }

    pub const fn discrete(self) -> bool {
        self.board().is_discrete_ti()
    }

    pub fn wiring(self, len: u64, hints: &SgHints) -> Result<Board, Status> {
        if !self.discrete() {
            return Ok(BoardChoice::default().select(len).board);
        }
        let Some(key) = &hints.board else {
            return Ok(Board::for_sg_payload(len));
        };
        let cart_system = if self.board().is_sc() {
            CartSystem::Sc3000
        } else {
            CartSystem::Sg1000
        };
        BoardChoice::parse_key(key)
            .filter(|choice| choice.for_system(cart_system) == *choice)
            .and_then(|choice| match choice.request() {
                Some(top_core::cartridge::sms::BoardRequest::Supported(board)) => Some(board),
                _ => None,
            })
            .ok_or(Status::NeedsBoardProfile)
    }
}

/// Optional, independently established metadata keyed by full payload SHA-256.
/// Bare images give no reliable evidence of expansion boards or peripherals.
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct SgHints {
    pub board: Option<String>,
    pub peripheral: Option<Peripheral>,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Peripheral {
    Cassette,
    Tablet,
    Multivision,
    Sf7000,
}

impl Peripheral {
    const fn label(self) -> &'static str {
        match self {
            Self::Cassette => "cassette",
            Self::Tablet => "tablet",
            Self::Multivision => "multivision",
            Self::Sf7000 => "sf7000",
        }
    }
}

pub fn sms_sweep(
    image: Box<[u8]>,
    profile: SmsProfile,
    settings: &Settings,
    hints: &SgHints,
) -> Report {
    if settings.bios_boot {
        return Report::with_status(Status::UnavailableBios);
    }
    if settings.pal && !profile.board().is_pal() {
        return Report::with_status(Status::NeedsBoardProfile);
    }
    let mut report = Report::default();
    report.strict.status = Status::NotApplicable;
    if super::panic::catch_unwind(super::AssertUnwindSafe(|| {
        sms_run(image, profile, settings, hints, &mut report);
    }))
    .is_err()
    {
        report.normal.status = Status::Panicked;
    }
    report.class = report.classify();
    report
}

struct Capture {
    staging: SmsStaging,
    lines: Vec<SourceLine>,
    spans: Vec<SourceSpan>,
    codes: Vec<PixelCode>,
    audio: Audio,
    width: usize,
}

impl Capture {
    fn new(system: &System<Sms>) -> Self {
        let board = system.sms_board();
        let (width, lines) = if board.is_discrete_ti() {
            let aperture = system.sms_video_aperture().expect("TI aperture");
            (aperture.width, aperture.height)
        } else {
            (SOURCE_WIDTH, board.lines_per_field())
        };
        let (width, lines) = (usize::from(width), usize::from(lines));
        Self {
            staging: system.staging(()),
            lines: vec![SourceLine::default(); lines],
            spans: vec![SourceSpan::default(); lines],
            codes: vec![PixelCode(0); lines * width],
            width,
            audio: Audio::default(),
        }
    }

    fn field(
        &mut self,
        system: &mut System<Sms>,
        index: u64,
        report: &mut Report,
    ) -> Result<(Field<'_>, &Audio), Status> {
        let (target, interval) = system.predict_field().ok_or(Status::HostFailure)?;
        let lines = self.lines.len();
        let mut video = FieldWriter::new(&mut self.lines, &mut self.spans, &mut self.codes);
        self.audio.first = system.audio_position();
        self.audio.frames.clear();
        if let Err(stop) = system.play(target, &mut self.staging, &mut video, &mut self.audio) {
            report.normal.stop_tick = Some(stop.cut.edge);
            return Err(if stop.device_errors.is_empty() {
                Status::HostFailure
            } else {
                Status::Stopped
            });
        }
        let mut field = video.finish(system.field_info(index, interval));
        if field.lines.len() != lines
            || field.codes.len() != field.lines.len() * self.width
            || self.audio.first + self.audio.frames.len() as u64 != system.audio_position()
        {
            return Err(Status::HostFailure);
        }
        field.source = if system.sms_board().is_gg() {
            SourceId::GameGear
        } else if system.sms_board().is_discrete_ti() {
            SourceId::DiscreteTiVdp
        } else {
            SourceId::MasterSystem
        };
        Ok((field, &self.audio))
    }
}

fn submit(system: &mut System<Sms>, change: Change) -> Result<(), Status> {
    // The existing script uses MD masks. A aliases button 1 on a two-button
    // pad, and port one's Start bit drives the profile's console button.
    let mut held = change.buttons & 0x3f;
    if change.buttons & buttons::A != 0 {
        held |= buttons::B;
    }
    let input = match (system.sms_board().is_gg(), change.port) {
        (_, 0) if system.sms_board().is_sc() => SmsInput::PadA(held),
        (_, 0) => SmsInput::PadAWithConsole {
            held,
            pressed: change.buttons & buttons::START != 0,
        },
        (false, _) => SmsInput::PadB(held),
        (true, _) => return Ok(()), // Game Gear has only the local pad.
    };
    system
        .submit_input(system.cut(), input)
        .map_err(|_| Status::HostFailure)
}

fn sms_run(
    image: Box<[u8]>,
    profile: SmsProfile,
    settings: &Settings,
    hints: &SgHints,
    report: &mut Report,
) {
    let len = image.len() as u64;
    let discrete = profile.discrete();
    let wiring = match profile.wiring(len, hints) {
        Ok(wiring) => wiring,
        Err(status) => {
            report.normal.status = status;
            return;
        }
    };
    let inferred = hints.board.is_none();
    report.cartridge_board = Some(wiring.label());
    report.cartridge_board_inferred = Some(inferred);
    if let Some(peripheral) = hints.peripheral {
        report.unsupported_peripheral = Some(peripheral.label());
    }
    if !inferred && wiring != Board::for_sg_payload(len) {
        report.required_override = Some(wiring.label());
    }
    let system =
        System::sms_boot_cartridge(profile.board(), image, Some(wiring), None, NonZeroU64::MIN);
    report.booted = discrete.then(|| system.is_ok());
    match system {
        Ok(mut system) => {
            if !discrete {
                let selection = BoardChoice::default().select(len);
                report.unresolved_sms_board =
                    pilot_needs_board(selection, system.sms_content_hash());
            }
            if let Err(status) = measure(&mut system, settings, report) {
                report.normal.status = status;
            }
        }
        Err(_) => report.normal.status = Status::LoadError,
    }
}

// reference 469 diagnostic controls only. These hashes never select cartridge wiring.
// Both boards remain unresolved.
const PILOT_UNRESOLVED: [[u8; 32]; 2] = [
    [
        0x13, 0x77, 0x18, 0x9c, 0x09, 0x71, 0x16, 0xfd, 0x49, 0xf9, 0x29, 0x83, 0x68, 0xfd, 0x31,
        0x38, 0xa2, 0x8f, 0xbe, 0x48, 0xa0, 0x8f, 0xf7, 0xb0, 0x97, 0xd9, 0x36, 0x0a, 0xc8, 0x91,
        0xbb, 0x9b,
    ],
    [
        0xc5, 0xb5, 0x12, 0x6b, 0x0f, 0xdc, 0xac, 0xc7, 0x0f, 0x35, 0x0c, 0x36, 0x73, 0xf8, 0xd0,
        0x81, 0xb8, 0xd5, 0x9d, 0x2d, 0xb2, 0x51, 0xef, 0x91, 0x7b, 0xf3, 0xca, 0x8d, 0xd3, 0xd6,
        0x34, 0x30,
    ],
];

fn pilot_needs_board(selection: Selection, sha256: [u8; 32]) -> bool {
    selection.inferred()
        && matches!(selection.board.mapper(), Mapper::Sega(_))
        && PILOT_UNRESOLVED.contains(&sha256)
}

fn measure(
    system: &mut System<Sms>,
    settings: &Settings,
    report: &mut Report,
) -> Result<(), Status> {
    let mut capture = Capture::new(system);
    let mut progress = Progress {
        ram: system.sms_wram().to_vec(),
        memory_control: system.sms_memory_control(),
        cart_ram: if system.sms_board().is_discrete_ti() {
            system.sms_cart_ram().to_vec()
        } else {
            Vec::new()
        },
        video: None,
    };
    let mut pcs = VecDeque::new();
    let mut queued_inputs = settings.script.iter().peekable();
    let mut trailing_black = 0;
    let mut field_transitions = 0;
    let mut progress_fields = 0;
    let discrete = system.sms_board().is_discrete_ti();
    let probe_at = settings.fields.saturating_sub(24);
    let mut input_probe = None;
    let mut saved = system.sms_save_bytes().to_vec();
    let start = settings.wall_time.then(Instant::now);
    let instructions = Instructions::start();
    let result = (|| {
        for index in 0..settings.fields {
            if discrete && index == probe_at {
                input_probe = Some(InputProbe::new(system)?);
            }
            while let Some(change) = queued_inputs.next_if(|change| change.field == index) {
                submit(system, *change)?;
            }
            let (field, audio) = capture.field(system, index, report)?;
            // Report the picture in the profile's presentation aperture.
            let picture = visible_colour(&field, system.sms_video_aperture(), discrete);
            // A complete Field borrows only the video arenas. Take its PCM
            // from the same emulated field before reusing those arenas.
            let vid2 = report
                .record_field_output(&field, audio)
                .ok_or(Status::HostFailure)?;
            if let Some(probe) = &mut input_probe {
                probe.reference.push(Observation::new(system, vid2, audio)?);
            }
            observe_picture(&mut trailing_black, picture, index + 1, report);
            let (active, video_changed) = progress.update(system, vid2);
            field_transitions += u64::from(video_changed);
            progress_fields += u64::from(active);
            if active {
                pcs.clear();
            } else {
                pcs.push_back(system.sms_cpu().regs.pc);
                if pcs.len() > settings.stuck_fields {
                    pcs.pop_front();
                }
            }
            if saved != system.sms_save_bytes() {
                report.sram_written = true;
                saved.copy_from_slice(system.sms_save_bytes());
            }
        }
        Ok(())
    })();
    report.record_cost(
        instructions.finish(),
        system.cut().edge,
        system.sms_board().ticks_per_second(),
    );
    report.wall_seconds = start.map(|start| start.elapsed().as_secs_f64());
    report.video_changes = Some(field_transitions);
    result?;
    if let Some(probe) = input_probe {
        let response = probe.compare(system, &mut capture, probe_at, settings, report)?;
        report.input_response = Some(match (system.sms_board().is_sc(), response) {
            (false, true) => "pad_observed",
            (false, false) => "pad_unobserved",
            (true, true) => "matrix_observed",
            (true, false) => "matrix_unobserved",
        });
        report.progress_fields = Some(progress_fields);
    }
    report.black = trailing_black >= settings.black_fields;
    report.silent = report.pcm_peak < settings.silent_below;
    if pcs.len() == settings.stuck_fields
        && let Some((&low, &high)) = pcs.iter().min().zip(pcs.iter().max())
        && high - low < 16
    {
        let window = low..=high.saturating_add(15);
        let responsive = if discrete {
            matches!(
                report.input_response,
                Some("pad_observed" | "matrix_observed")
            )
        } else {
            probe(system, &mut capture, &mut progress, window, report)?
        };
        report.stuck = !responsive;
        report.stuck_probe = Some(if responsive {
            "responsive"
        } else {
            "unresponsive"
        });
    }
    Ok(())
}

/// Complete native fields contain one contiguous source row per raster line.
/// The low 12 bits carry the colour for either profile; source flags sit above.
fn visible_colour(field: &Field<'_>, aperture: Option<VideoAperture>, discrete: bool) -> bool {
    aperture.is_some_and(|area| {
        field.lines.iter().any(|line| {
            (area.y..area.y + area.height).contains(&line.raster)
                && field.spans[line.first_span as usize..][..line.span_count as usize]
                    .iter()
                    .any(|span| {
                        let Ok(x) = u32::try_from(span.start / span.period) else {
                            return false;
                        };
                        let first = u32::from(area.x).saturating_sub(x);
                        let end = u32::from(area.x + area.width)
                            .saturating_sub(x)
                            .min(u32::from(span.count));
                        first < end
                            && field.codes
                                [(span.first + first) as usize..(span.first + end) as usize]
                                .iter()
                                .any(|code| {
                                    if discrete {
                                        // TI indices 0 and 1 are transparent and black.
                                        code.0 & 0xf > 1
                                    } else {
                                        code.0 & 0xfff != 0
                                    }
                                })
                    })
        })
    })
}

struct Progress {
    ram: Vec<u8>,
    memory_control: u8,
    cart_ram: Vec<u8>,
    video: Option<u64>,
}

impl Progress {
    fn update(&mut self, system: &System<Sms>, vid2: u64) -> (bool, bool) {
        let ram = system.sms_wram();
        let ram_changed = self.ram != ram;
        self.ram.copy_from_slice(ram);
        let cart_changed =
            system.sms_board().is_discrete_ti() && self.cart_ram != system.sms_cart_ram();
        if cart_changed {
            self.cart_ram.copy_from_slice(system.sms_cart_ram());
        }
        let io_changed = self.memory_control != system.sms_memory_control();
        self.memory_control = system.sms_memory_control();
        let video_changed = self
            .video
            .replace(vid2)
            .is_some_and(|previous| previous != vid2);
        (
            ram_changed || cart_changed || io_changed || video_changed,
            video_changed,
        )
    }
}

#[derive(PartialEq)]
struct Observation {
    video: u64,
    pcm: u64,
    pc: u16,
    ram: Vec<u8>,
    cart_ram: Vec<u8>,
}

impl Observation {
    fn new(system: &System<Sms>, video: u64, audio: &Audio) -> Result<Self, Status> {
        Ok(Self {
            video,
            pcm: audio_digest(audio.first, &audio.frames).ok_or(Status::HostFailure)?,
            pc: system.sms_cpu().regs.pc,
            ram: system.sms_wram().to_vec(),
            cart_ram: system.sms_cart_ram().to_vec(),
        })
    }
}

/// Compare the same final fields from the same cut with and without a short
/// pad or matrix sequence. Ordinary game animation and PCM run in both arms.
struct InputProbe {
    tools: SmsFileTools,
    state: Vec<u8>,
    reference: Vec<Observation>,
}

impl InputProbe {
    fn new(system: &System<Sms>) -> Result<Self, Status> {
        let mut tools = system.sms_file_tools().map_err(|_| Status::HostFailure)?;
        let mut state = vec![0; tools.size_bound()];
        let length = system
            .sms_save_file(&mut state, &mut tools)
            .map_err(|_| Status::HostFailure)?;
        state.truncate(length);
        Ok(Self {
            tools,
            state,
            reference: Vec::new(),
        })
    }

    fn compare(
        mut self,
        system: &mut System<Sms>,
        capture: &mut Capture,
        first: u64,
        settings: &Settings,
        report: &mut Report,
    ) -> Result<bool, Status> {
        system
            .sms_load_file(&self.state, &mut self.tools)
            .map_err(|_| Status::HostFailure)?;
        let mut script = settings
            .script
            .iter()
            .skip_while(|change| change.field < first)
            .peekable();
        for (offset, expected) in self.reference.iter().enumerate() {
            let index = first + offset as u64;
            while let Some(change) = script.next_if(|change| change.field == index) {
                submit(system, *change)?;
            }
            if system.sms_board().is_sc() {
                // Matrix contacts from S-SG-SYS: Return, Space and A.
                for (start, row, bit) in [(1, 5, 6), (8, 1, 4), (15, 0, 2)] {
                    if offset == start || offset == start + 5 {
                        let contact = ScContact::new(row, bit).expect("wired SC contact");
                        system
                            .submit_input(
                                system.cut(),
                                SmsInput::ScContact {
                                    contact,
                                    pressed: offset == start,
                                },
                            )
                            .map_err(|_| Status::HostFailure)?;
                    }
                }
            } else if let Some(held) = match offset {
                1 => Some(buttons::B),
                8 => Some(buttons::C),
                15 => Some(buttons::UP | buttons::RIGHT),
                0 | 6 | 13 | 20 => Some(0),
                _ => None,
            } {
                system
                    .submit_input(system.cut(), SmsInput::PadA(held))
                    .map_err(|_| Status::HostFailure)?;
            }
            let (field, audio) = capture.field(system, index, report)?;
            let digest = field.digest().ok_or(Status::HostFailure)?;
            if Observation::new(system, digest, audio)? != *expected {
                return Ok(true);
            }
        }
        Ok(false)
    }
}

fn probe(
    system: &mut System<Sms>,
    capture: &mut Capture,
    progress: &mut Progress,
    window: std::ops::RangeInclusive<u16>,
    report: &mut Report,
) -> Result<bool, Status> {
    let gg = system.sms_board().is_gg();
    for index in 0..PROBE_FIELDS {
        // Release first so an already-held scripted console button can be
        // re-armed. Keep the probe's output out of the measured pass.
        if matches!(index, 0 | 1 | 7) {
            let pressed = index == 1;
            let input = if gg {
                SmsInput::Start(pressed)
            } else {
                SmsInput::Pause(pressed)
            };
            system
                .submit_input(system.cut(), input)
                .map_err(|_| Status::HostFailure)?;
        }
        // Try each pad button after Pause, with a released field between presses.
        if !gg {
            let held = match index {
                9 => Some(buttons::B),
                16 => Some(buttons::C),
                8 | 15 | 22 => Some(0),
                _ => None,
            };
            if let Some(held) = held {
                system
                    .submit_input(system.cut(), SmsInput::PadA(held))
                    .map_err(|_| Status::HostFailure)?;
            }
        }
        let (field, _) = capture.field(system, index, report)?;
        let vid2 = field.digest().ok_or(Status::HostFailure)?;
        // Rebase WRAM after the SMS press field. A Pause handler can leave
        // its stack writes behind even after it restores registers. Later
        // fields can still show a lasting change to video or the latch.
        if !gg && index == 1 {
            progress.ram.copy_from_slice(system.sms_wram());
            continue;
        }
        let (active, _) = progress.update(system, vid2);
        if active || !window.contains(&system.sms_cpu().regs.pc) {
            return Ok(true);
        }
    }
    Ok(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn discrete_probe_observes_pad_and_keyboard_from_the_same_cut() {
        let input_loop = [0xdb, 0xdc, 0x32, 0x00, 0xc0, 0x18, 0xf9];
        let sc_setup = [0x3e, 0x92, 0xd3, 0xdf, 0x3e, 5, 0xd3, 0xde];
        for (profile, setup, response) in [
            (SmsProfile::Sg1000Ntsc, &[][..], "pad_observed"),
            (SmsProfile::Sc3000Ntsc, &sc_setup[..], "matrix_observed"),
            (SmsProfile::Sc3000Pal, &sc_setup[..], "matrix_observed"),
        ] {
            let report_for = |program: &[u8]| {
                let mut payload = vec![0; 0x2000];
                payload[..program.len()].copy_from_slice(program);
                sms_sweep(
                    payload.into_boxed_slice(),
                    profile,
                    &Settings {
                        fields: 24,
                        stuck_fields: 16,
                        black_fields: 16,
                        silent_below: 32,
                        pal: profile.board().is_pal(),
                        bios_boot: false,
                        wall_time: false,
                        script: Vec::new(),
                        japan: false,
                        s32x_bios: None,
                        svp_irom: None,
                        firmware: std::path::PathBuf::new(),
                    },
                    &SgHints::default(),
                )
            };
            let report = report_for(&[setup, &input_loop].concat());
            assert_eq!(report.normal.fields, 24, "{}", report.class);
            assert_eq!(report.input_response, Some(response));
            assert!(report.vid2.is_some() && report.aud1.is_some());

            let idle = report_for(&[0x76]);
            assert_eq!(idle.normal.fields, 24, "{}", idle.class);
            assert_eq!(
                idle.input_response,
                Some(if profile.board().is_sc() {
                    "matrix_unobserved"
                } else {
                    "pad_unobserved"
                }),
            );
        }
    }

    #[test]
    fn black_pilot_control_reports_board_profile_required() {
        let inferred = BoardChoice::default().select(0x20_000);
        let explicit = BoardChoice::from_key("sms-sega").select(0x20_000);
        for hash in PILOT_UNRESOLVED {
            assert!(pilot_needs_board(inferred, hash));
            assert!(!pilot_needs_board(explicit, hash));
        }
        let mut report = Report {
            black: true,
            unresolved_sms_board: pilot_needs_board(inferred, PILOT_UNRESOLVED[0]),
            ..Report::default()
        };
        assert_eq!(report.classify(), "needs_board_profile");

        report.first_picture_field = Some(1);
        assert_eq!(report.classify(), "black");

        report.first_picture_field = None;
        let mut different_payload = PILOT_UNRESOLVED[0];
        different_payload[31] ^= 1;
        report.unresolved_sms_board = pilot_needs_board(inferred, different_payload);
        assert_eq!(report.classify(), "no_picture");
    }
}
