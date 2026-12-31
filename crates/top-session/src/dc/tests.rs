// SPDX-License-Identifier: MPL-2.0
//! The session with small programs of our own.

use core::sync::atomic::{AtomicUsize, Ordering::Relaxed};

use top_core::{
    CdMedia, CdTrack,
    dc::{ConsoleProfile, ConsoleRegion, ControllerCondition, DiscSet},
    work::{Job, Serial, Shuffled},
};
use top_host_api::{DeviceInput, DevicePath};
use top_state::file::{FillProfile, PowerOn};
use top_time::civil::CivilTime;

use super::*;

mod blocks;
mod debug;
mod graphics;
mod native;
mod renderer;
mod sh4;
mod trace;
mod traffic;
mod vmu;

const RETAIN: RunControl = RunControl {
    video: true,
    audio: true,
    audio_never_needed: false,
    phase: ExecutionPhase::Retained,
};
const RED: u32 = 0x00f8_0000;
const GREEN: u32 = 0x0000_fc00;
const BORDER: u32 = 0x0012_3456;
const REGS: u32 = 0xA05F_8000;

/// Two fields of a raster register.
const fn pair(high: u32, low: u32) -> u32 {
    (high << 16) | low
}

/// `FB_R_SIZE`: the modulus, the lines and the words of a line, less one.
const fn size(modulus: u32, lines: u32, words: u32) -> u32 {
    (modulus << 20) | (lines << 10) | words
}

/// Load, control, HBLANK and VBLANK of the sync generator, `VO_STARTX`,
/// `VO_STARTY`, `VO_CONTROL`, `FB_R_SIZE` and `FB_R_CTRL`.
type Mode = [u32; 9];
const VGA: Mode = [
    0x020C_0359,
    0x100,
    pair(126, 837),
    pair(36, 516),
    172,
    pair(40, 40),
    0x0016_0000,
    size(1, 479, 319),
    0x0080_0005,
];
const NTSC: Mode = [
    0x020C_0359,
    0x150,
    pair(126, 837),
    pair(36, 516),
    164,
    pair(18, 18),
    0x0016_0000,
    size(321, 239, 319),
    0x0000_0005,
];
const PAL: Mode = [
    0x0270_035F,
    0x190,
    pair(141, 843),
    pair(44, 620),
    174,
    pair(45, 45),
    0x0016_0000,
    size(321, 239, 319),
    0x0000_0005,
];
const OFFSETS: [u32; 9] = [
    0x0D8, 0x0D0, 0x0D4, 0x0DC, 0x0EC, 0x0F0, 0x0E8, 0x05C, 0x044,
];

/// Stores longwords, then sleeps.
fn program(stores: &[(u32, u32)]) -> Box<[u8]> {
    program_with_bursts(stores, &[])
}

/// After the scalar stores, send each complete unit through store queue 0.
/// The caller programs QACR0 with the destination area.
fn program_with_bursts(stores: &[(u32, u32)], units: &[[u32; 8]]) -> Box<[u8]> {
    program_with_access(stores, units, |code, _, _| code.push(0x2102))
}

/// Load value and address into r0 and r1, then emit the bus access.
fn program_with_access(
    stores: &[(u32, u32)],
    units: &[[u32; 8]],
    access: impl Fn(&mut Vec<u16>, u32, u32),
) -> Box<[u8]> {
    const POOL: usize = 0x300;
    let mut rom = vec![0; 0x20_0000];
    let mut code = Vec::new();
    let bursts = units
        .iter()
        .flat_map(|unit| (0xE000_0000_u32..).step_by(4).zip(*unit));
    for (n, (address, value)) in stores.iter().copied().chain(bursts).enumerate() {
        for (register, word) in [(0, value), (1, address)] {
            let place = POOL + 8 * n + 4 * register;
            rom[place..place + 4].copy_from_slice(&word.to_le_bytes());
            let base = ((2 * code.len()) & !3) + 4;
            let distance = u16::from(u8::try_from((place - base) / 4).unwrap());
            code.push(0xD000 | u16::try_from(register).unwrap() << 8 | distance);
        }
        access(&mut code, address, value);
        if n >= stores.len() && address == 0xE000_001C {
            code.push(0x0183); // pref @r1
        }
    }
    code.extend([0x001B, 0xAFFD, 0x0009]); // sleep; bra to it; nop
    assert!(2 * code.len() <= POOL);
    for (bytes, word) in rom.chunks_exact_mut(2).zip(code) {
        bytes.copy_from_slice(&word.to_le_bytes());
    }
    rom.into()
}

/// The first two lines of the frame buffer begin red and green, in this mode.
fn stripes(mode: Mode) -> Box<[u8]> {
    let mut stores = vec![
        (0xA500_0000, 0xF800_F800),
        (0xA500_0500, 0x07E0_07E0),
        (REGS + 0x050, 0),
        (REGS + 0x054, 0x500),
        (REGS + 0x040, BORDER),
    ];
    stores.extend(OFFSETS.map(|offset| REGS + offset).into_iter().zip(mode));
    program(&stores)
}

fn setup(profile: ConsoleProfile, boot: Box<[u8]>) -> Setup {
    Setup {
        profile,
        boot,
        flash: None,
        discs: DiscSet::default(),
        date: CivilTime::Y2000,
        power: PowerOn {
            seed: 0,
            profile: FillProfile::Zeros,
        },
    }
}

fn with(profile: ConsoleProfile, mode: Mode) -> DcSession {
    DcSession::boot(setup(profile, stripes(mode)), NonZeroU64::MIN, &Serial).unwrap()
}

fn vga() -> DcSession {
    let profile = ConsoleProfile {
        cable: Cable::Vga,
        ..ConsoleProfile::default()
    };
    with(profile, VGA)
}

struct Heard(u64, usize);

impl top_host_api::AudioSink for Heard {
    fn push(&mut self, batch: PcmBatch<'_>) {
        self.0 = batch.first;
        self.1 += batch.frames.len();
    }
}

struct NoEffects;

impl top_host_api::EffectSink for NoEffects {
    fn stage(&mut self, _: top_host_api::Effect) {}
}

/// A picture as colours.
#[derive(Debug, Eq, PartialEq)]
struct Shown {
    width: usize,
    height: usize,
    words: Vec<u32>,
}

impl Shown {
    fn at(&self, x: usize, y: usize) -> u32 {
        self.words[y * self.width + x]
    }
}

fn run(session: &mut DcSession) -> (Shown, Heard) {
    let mut heard = Heard(0, 0);
    let mut out = FrameOutputs {
        video: VideoOut::None,
        audio: &mut heard,
        effects: &mut NoEffects,
    };
    let outcome = session.run_frame(RETAIN, &mut out);
    assert!(matches!(outcome, RunOutcome::FrameDone), "{outcome:?}");
    let VideoOut::Software(frame) = out.video else {
        panic!("no picture");
    };
    assert_eq!(frame.pitch, frame.width * 4);
    let words = frame.pixels.chunks_exact(4);
    let shown = Shown {
        width: frame.width as usize,
        height: frame.height as usize,
        words: words
            .map(|word| u32::from_ne_bytes(word.try_into().unwrap()))
            .collect(),
    };
    assert_eq!(shown.words.len(), shown.width * shown.height);
    (shown, heard)
}

/// The picture after some fields. The program sets the mode in the first one.
fn after(session: &mut DcSession, fields: usize) -> Shown {
    for _ in 1..fields {
        run(session);
    }
    run(session).0
}

fn event(session: &mut DcSession, kind: HostEventKind) -> Result<(), EventError> {
    session.push_event(HostEvent { at: None, kind })
}

fn device(port: u32, input: DeviceInput) -> HostEventKind {
    HostEventKind::Device {
        path: DevicePath::port(port),
        input,
    }
}

#[test]
fn a_vga_field_is_a_frame_with_its_sound() {
    let mut session = vga();
    let mut next = 0;
    for index in 0..4 {
        let (shown, heard) = run(&mut session);
        assert_eq!(heard.0, next);
        next += heard.1 as u64;
        if index > 1 {
            // 48,000 frames in a second of 59.94 fields.
            assert!((800..=802).contains(&heard.1), "{}", heard.1);
            assert!(session.digests().is_some());
            assert_eq!((shown.width, shown.height), (640, 480));
            assert_eq!([0, 1, 2].map(|x| shown.at(x, 0)), [RED, RED, 0]);
            assert_eq!([0, 1, 2].map(|x| shown.at(x, 1)), [GREEN, GREEN, 0]);
            assert_eq!(
                [(0, 2), (639, 0), (639, 479)].map(|(x, y)| shown.at(x, y)),
                [0; 3]
            );
        }
    }
    let info = session.av_info();
    assert_eq!((info.width, info.height), (640, 480));
    let fps = info.fps.numerator * 1_000 / info.fps.denominator.get();
    assert_eq!(fps, 59_940);
}

/// Each field brings half of the lines, and the other half stays.
#[test]
fn interlaced_fields_are_woven() {
    let mut session = with(ConsoleProfile::default(), NTSC);
    after(&mut session, 3);
    for _ in 0..3 {
        let (shown, _) = run(&mut session);
        assert_eq!((shown.width, shown.height), (640, 480));
        assert_eq!([0, 1, 2].map(|y| shown.at(0, y)), [RED, GREEN, 0]);
        assert_eq!(shown.at(2, 0), 0);
    }
}

#[test]
fn a_european_console_shows_more_lines_with_the_border() {
    let profile = ConsoleProfile::retail(ConsoleRegion::Europe);
    let mut session = with(profile, PAL);
    let shown = after(&mut session, 5);
    assert_eq!((shown.width, shown.height), (640, 576));
    // The picture begins 23 lines of a field after the window.
    let rows = [0, 45, 46, 47, 48, 525, 526, 575].map(|y| shown.at(0, y));
    let expected = [BORDER, BORDER, RED, GREEN, 0, 0, BORDER, BORDER];
    assert_eq!(rows, expected);
    let fps = session.av_info().fps;
    assert_eq!(fps.numerator * 1_000 / fps.denominator.get(), 50_000);
}

#[test]
fn wide_pixels_give_a_small_picture() {
    let mut mode = NTSC;
    // Not interlaced, 320 pixels of two clocks in a line.
    mode[0] = pair(262, 857);
    mode[1] = 0x140;
    mode[3] = pair(18, 258);
    mode[6] |= 0x100;
    mode[7] = size(161, 239, 159);
    let shown = after(&mut with(ConsoleProfile::default(), mode), 3);
    assert_eq!((shown.width, shown.height), (320, 240));
    assert_eq!(
        [(0, 0), (1, 0), (2, 0)].map(|(x, y)| shown.at(x, y)),
        [RED, RED, 0]
    );
    // 159 + 161 words from a line to the next: 0x500 bytes.
    assert_eq!([1, 2].map(|y| shown.at(0, y)), [GREEN, 0]);
}

#[test]
fn the_controllers_are_declared_devices() {
    let mut session = vga();
    assert_eq!(
        [0, 1, 4].map(|port| session.device(port)),
        [Some(1), Some(0), None]
    );
    assert_eq!(session.controls(DevicePath::port(0)), Some(&CONTROLS));
    assert_eq!(session.controls(DevicePath::port(1)), None);
    assert_eq!(session.controls(DevicePath::CONSOLE), None);
    let mut input = session.device_state(DevicePath::port(0)).unwrap();
    assert_eq!(input.axes[..4], [128, 128, 0, 0]);
    input.actions = 1;
    input.axes[3] = 200;
    assert_eq!(
        event(&mut session, device(1, input)),
        Err(EventError::Unsupported)
    );
    session.set_device(1, CONTROLLER).unwrap();
    assert!(session.set_device(1, 2).is_err());
    assert!(session.set_device(4, EMPTY).is_err());
    event(&mut session, device(1, input)).unwrap();
    let machine = session.system().machine();
    let condition = machine.controller(1).unwrap();
    assert_eq!(condition.buttons, !ControllerCondition::A);
    assert_eq!(condition.triggers, [200, 0]);
    assert_eq!(machine.controller(0), Some(ControllerCondition::idle()));

    let state = session.save_bytes(StateContext::File).unwrap();
    session.set_device(1, EMPTY).unwrap();
    assert_eq!(session.device_state(DevicePath::port(1)), None);
    session.load_bytes(StateContext::File, &state).unwrap();
    assert_eq!(session.device_state(DevicePath::port(1)), Some(input));
    // A position that the stick does not have.
    input.axes[0] = 256;
    assert!(event(&mut session, device(1, input)).is_err());
}

#[test]
fn the_switch_keeps_what_the_battery_and_the_flash_hold() {
    let mut boot = setup(ConsoleProfile::default(), stripes(VGA));
    let flash: Vec<u8> = (0..0x2_0000_u32).map(|n| n.to_le_bytes()[0]).collect();
    boot.flash = Some(flash.clone().into());
    let mut session = DcSession::boot(boot, NonZeroU64::MIN, &Serial).unwrap();
    session.set_device(2, CONTROLLER).unwrap();
    let first = after(&mut session, 2);
    // A bit more than a second.
    after(&mut session, 60);
    let date = session.system().machine().board().clock.date();
    assert_eq!(date, CivilTime::new(CivilTime::Y2000.seconds() + 1));

    let reset = HostEventKind::Reset(ResetKind::Soft);
    assert_eq!(event(&mut session, reset), Err(EventError::Unsupported));
    event(&mut session, HostEventKind::Reset(ResetKind::PowerOn)).unwrap();
    assert_eq!(session.cut(), Time::dc(0));
    assert_eq!(session.retained_picture(), None);
    assert_eq!(session.flash(), flash);
    assert_eq!(session.system().machine().board().clock.date(), date);
    assert_eq!(
        [0, 1, 2].map(|port| session.device(port)),
        [Some(1), Some(0), Some(1)]
    );
    assert_eq!(after(&mut session, 2), first);
}

#[test]
fn a_loaded_state_goes_on_as_before() {
    let mut session = vga();
    after(&mut session, 2);
    let state = session.save_bytes(StateContext::File).unwrap();
    let hash = session.state_hash().unwrap();
    let picture = run(&mut session).0;
    let digests = session.digests().unwrap();

    let mut other = vga();
    other.load_bytes(StateContext::File, &state).unwrap();
    assert_eq!(other.retained_picture(), None);
    assert_eq!(other.state_hash().unwrap(), hash);
    assert_eq!(run(&mut other).0, picture);
    assert_eq!(other.digests(), Some(digests));

    assert!(other.load_bytes(StateContext::File, &state[1..]).is_err());
    let half = &state[..state.len() / 2];
    assert!(other.load_bytes(StateContext::File, half).is_err());
    assert_eq!(
        other.load_bytes(StateContext::Netplay, &state),
        Err(StateError::Unsupported)
    );
    // Another cable is another console.
    let mut tv = with(ConsoleProfile::default(), VGA);
    assert_eq!(
        tv.load_bytes(StateContext::File, &state),
        Err(StateError::Incompatible)
    );
}

#[test]
fn input_acts_at_the_cut_only() {
    let mut session = vga();
    run(&mut session);
    let input = session.device_state(DevicePath::port(0)).unwrap();
    let at = |edge| HostEvent {
        at: Some(Time::dc(edge)),
        kind: device(0, input),
    };
    let cut = session.cut().edge;
    assert_eq!(session.push_event(at(cut - 1)), Err(EventError::Past));
    assert_eq!(session.push_event(at(cut + 1)), Err(EventError::Refused));
    session.push_event(at(cut)).unwrap();
}

#[test]
fn a_boot_rom_of_another_size_is_refused() {
    let boot = setup(ConsoleProfile::default(), vec![0; 16].into());
    let error = DcSession::boot(boot, NonZeroU64::MIN, &Serial)
        .err()
        .unwrap();
    assert!(matches!(error, BootError::Machine(PowerOnError::Build(_))));
}

#[test]
fn a_disc_changes_under_the_open_lid() {
    let disc = |lead_out| {
        let track = CdTrack {
            start: 0,
            index_one: 150,
            data: true,
        };
        CdMedia::new(Box::new([track]), lead_out).unwrap()
    };
    let mut boot = setup(ConsoleProfile::default(), stripes(VGA));
    boot.discs = DiscSet::new(Box::new([disc(190), disc(200)])).unwrap();
    let mut session = DcSession::boot(boot, NonZeroU64::MIN, &Serial).unwrap();
    let media = session.media().unwrap();
    assert_eq!((media.image_count(), media.image_index()), (2, 0));
    assert_eq!(media.set_image_index(0), Ok(()));
    assert_eq!(media.set_image_index(1), Err(ControlError::Refused));
    event(&mut session, HostEventKind::DiscEjected(true)).unwrap();
    let missing = event(&mut session, HostEventKind::DiscIndex(2));
    assert_eq!(missing, Err(EventError::Unsupported));
    event(&mut session, HostEventKind::DiscIndex(1)).unwrap();
    assert!(session.ejected());
    event(&mut session, HostEventKind::DiscEjected(false)).unwrap();
    event(&mut session, HostEventKind::Reset(ResetKind::PowerOn)).unwrap();
    assert_eq!((session.ejected(), session.image_index()), (false, 1));
}

/// Eight tiles in a row, 256 pixels wide, which hold only the background: a
/// plane that gets redder to the right.
fn drawing() -> Box<[u8]> {
    const PARAMETERS: u32 = 0x10_0000;
    const REGIONS: u32 = 0x10_0100;
    const EMPTY: u32 = 1 << 31;
    const LAST: u32 = 1 << 31;
    let mut stores: Vec<_> = OFFSETS
        .map(|offset| REGS + offset)
        .into_iter()
        .zip(VGA)
        .collect();
    let [left, right, height] = [0.0_f32, 256.0, 32.0].map(f32::to_bits);
    let depth = 0.5_f32.to_bits();
    let plane = [
        [4 << 29 | 1 << 23, 1 << 29 | 2 << 22, 0].as_slice(),
        &[left, 0, depth, 0x0010_0000],
        &[right, 0, depth, 0x00FF_0000],
        &[right, height, depth, 0x00FF_0000],
    ];
    let words_at = |base: u32| (0xA500_0000 + base..).step_by(4);
    stores.extend(words_at(PARAMETERS).zip(plane.concat()));
    let tiles = (0..8).flat_map(|x| {
        let last = if x == 7 { LAST } else { 0 };
        [last | x << 2, EMPTY, EMPTY, EMPTY, EMPTY, EMPTY]
    });
    stores.extend(words_at(REGIONS).zip(tiles));
    stores.extend(
        [
            (0x008, 0),                  // SOFTRESET
            (0x020, PARAMETERS),         // PARAM_BASE
            (0x02C, REGIONS),            // REGION_BASE
            (0x048, 1),                  // FB_W_CTRL
            (0x04C, 160),                // FB_W_LINESTRIDE
            (0x060, 0),                  // FB_W_SOF1
            (0x068, 0x07FF_0000),        // FB_X_CLIP
            (0x06C, 0x03FF_0000),        // FB_Y_CLIP
            (0x07C, 1 << 21),            // FPU_PARAM_CFG
            (0x088, 0.25_f32.to_bits()), // ISP_BACKGND_D
            (0x08C, 1 << 24),            // ISP_BACKGND_T
            (0x014, 1),                  // STARTRENDER
        ]
        .map(|(offset, value)| (REGS + offset, value)),
    );
    program(&stores)
}

#[test]
fn rendered_pixels_survive_a_file_without_the_workers_or_their_scratch() {
    static WORKERS: Shuffled = Shuffled { seed: 7, width: 2 };
    let boot = |workers| {
        let profile = ConsoleProfile {
            cable: Cable::Vga,
            ..ConsoleProfile::default()
        };
        DcSession::boot(setup(profile, drawing()), NonZeroU64::MIN, workers).unwrap()
    };
    // The program draws once and sleeps. Only saved texture memory can
    // supply the gradient to a machine that has never run the renderer.
    let mut live = boot(&WORKERS);
    after(&mut live, 2);
    let file = live.save_bytes(StateContext::File).unwrap();
    let mut restored = boot(&Serial);
    restored.load_bytes(StateContext::File, &file).unwrap();
    assert_eq!(restored.retained_picture(), None);
    let encoded = restored.save_bytes(StateContext::File).unwrap();
    assert!(encoded.iter().eq(&file), "file changed after reload");
    for field in 0..4 {
        let expected = run(&mut live).0;
        assert!(expected.at(16, 16) < expected.at(240, 16));
        assert_eq!(run(&mut restored).0, expected);
        assert_eq!(
            restored.digests().unwrap(),
            live.digests().unwrap(),
            "field {field}"
        );
    }
    assert_eq!(restored.state_hash().unwrap(), live.state_hash().unwrap());
}

/// Counts the batches and the most jobs in one.
struct Counted {
    inner: Shuffled,
    batches: AtomicUsize,
    most: AtomicUsize,
}

impl Workers for Counted {
    fn width(&self) -> usize {
        self.inner.width()
    }

    fn run(&self, jobs: &mut [&mut Job<'_>]) {
        self.batches.fetch_add(1, Relaxed);
        self.most.fetch_max(jobs.len(), Relaxed);
        self.inner.run(jobs);
    }
}

#[test]
fn the_executor_of_the_caller_draws_and_changes_nothing() {
    let play = |workers| {
        let profile = ConsoleProfile {
            cable: Cable::Vga,
            ..ConsoleProfile::default()
        };
        let boot = setup(profile, drawing());
        let mut session = DcSession::boot(boot, NonZeroU64::MIN, workers).unwrap();
        let shown = after(&mut session, 4);
        let digests = session.digests().unwrap();
        let state = session.save_bytes(StateContext::File).unwrap();
        (shown, digests, state)
    };
    let expected = play(&Serial);
    let row = [0, 1, 2, 3, 4, 5, 6, 7].map(|tile| expected.0.at(32 * tile + 16, 16));
    assert!(row.is_sorted_by(|left, right| left < right), "{row:x?}");
    assert_eq!(
        [(256, 16), (0, 32)].map(|(x, y)| expected.0.at(x, y)),
        [0; 2]
    );
    // A job draws four tiles (`JOB_TILES` of the machine).
    for (width, batches, most) in [(1, 2, 1), (2, 1, 2), (16, 1, 2)] {
        let workers: &'static Counted = Box::leak(Box::new(Counted {
            inner: Shuffled { seed: 5, width },
            batches: AtomicUsize::new(0),
            most: AtomicUsize::new(0),
        }));
        assert!(play(workers) == expected, "width {width}");
        let counts = [&workers.batches, &workers.most].map(|count| count.load(Relaxed));
        assert_eq!(counts, [batches, most], "width {width}");
    }
}
