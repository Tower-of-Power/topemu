// SPDX-License-Identifier: MPL-2.0
#![cfg(unix)]

#[path = "../../top-libretro/tests/support/dac.rs"]
mod dac;
#[path = "support/f6b.rs"]
mod f6b;
#[path = "support/f_sms_lr1.rs"]
mod f_sms_lr1;
#[path = "../../top-session/tests/support/mars_cartridge.rs"]
mod mars_fixture;
#[path = "support/ngcd.rs"]
mod ngcd;

use std::{
    env,
    ffi::{CStr, c_char},
    num::NonZeroU64,
    path::PathBuf,
    sync::{Mutex, MutexGuard, PoisonError},
};
use top_core::{
    Md,
    cartridge::{Format, sms::BoardChoice},
};
use top_host_api::{
    AudioSink, AvInfo, CoreSession, Effect, EffectSink, ExecutionPhase, FrameOutputs, FrameRef,
    HostEvent, HostEventKind, OptionSet, PcmBatch, PixelFormat, ResetKind, RunControl, RunOutcome,
    VideoOut,
};
use top_libretro_abi as abi;
use top_libretro_host::{
    AudioMode, AudioStats, Content, DigestRecorder, HostConfig, InputScript, InputStats,
    LibretroSession, LoadError, VideoDigest,
};
use top_session::{MdSettings, NativeSession};

const FIELDS: u64 = 600;
const PLAY: RunControl = RunControl {
    video: true,
    audio: true,
    audio_never_needed: false,
    phase: ExecutionPhase::Retained,
};

/// An original cartridge program assembled from instruction words in memory.
/// It changes a CRAM entry and a PSG attenuation in response to port 1 B,
/// over a constant YM2612 DAC level panned to the left channel.
#[allow(clippy::too_many_lines)] // One instruction word per line.
fn program(mode: u16) -> Vec<u8> {
    let code = [
        0x33fc,
        0x8144,
        0x00c0,
        0x0004, // MOVE.W #$8144,$C00004.L
        0x33fc,
        0x8c00 | mode,
        0x00c0,
        0x0004,
        0x13fc,
        0x0040,
        0x00a1,
        0x0009, // TH is an output
        0x13fc,
        0x0040,
        0x00a1,
        0x0003, // TH high: read RetroPad B
        0x13fc,
        0x0080,
        0x00c0,
        0x0011, // PSG channel 0 frequency
        0x13fc,
        0x0013,
        0x00c0,
        0x0011,
        // Hold the Z80 bus and pan the YM2612 DAC left, so that the two
        // stereo channels differ and a swapped pair fails the streams.
        0x33fc,
        0x0100,
        0x00a1,
        0x1100, // MOVE.W #$100,$A11100.L: request the Z80 bus
        0x33fc,
        0x0100,
        0x00a1,
        0x1200, // MOVE.W #$100,$A11200.L: release the Z80 reset
        0x3039,
        0x00a1,
        0x1100, // MOVE.W $A11100.L,D0
        0x0800,
        0x0008, // BTST #8,D0
        0x66f4, // BNE.S back to the MOVE.W until the bus is granted
        0x13fc,
        0x002b,
        0x00a0,
        0x4000, // MOVE.B #$2B,$A04000.L: YM2612 port 0 register $2B
        0x343c,
        0x0060,
        0x51ca,
        0xfffe, // MOVE.W #$60,D2 / DBRA D2,*: wait out the busy flag
        0x13fc,
        0x0080,
        0x00a0,
        0x4001, // MOVE.B #$80,$A04001.L: DAC on
        0x343c,
        0x0060,
        0x51ca,
        0xfffe, // MOVE.W #$60,D2 / DBRA D2,*: wait out the busy flag
        0x13fc,
        0x002a,
        0x00a0,
        0x4000, // MOVE.B #$2A,$A04000.L: register $2A
        0x343c,
        0x0060,
        0x51ca,
        0xfffe, // MOVE.W #$60,D2 / DBRA D2,*: wait out the busy flag
        0x13fc,
        0x00f0,
        0x00a0,
        0x4001, // MOVE.B #$F0,$A04001.L: DAC sample
        0x343c,
        0x0060,
        0x51ca,
        0xfffe, // MOVE.W #$60,D2 / DBRA D2,*: wait out the busy flag
        0x13fc,
        0x00b6,
        0x00a0,
        0x4002, // MOVE.B #$B6,$A04002.L: port 1 register $B6
        0x343c,
        0x0060,
        0x51ca,
        0xfffe, // MOVE.W #$60,D2 / DBRA D2,*: wait out the busy flag
        0x13fc,
        0x0080,
        0x00a0,
        0x4003, // MOVE.B #$80,$A04003.L: channel 6 left only
        0x343c,
        0x0060,
        0x51ca,
        0xfffe, // MOVE.W #$60,D2 / DBRA D2,*: wait out the busy flag
        0x72ff, // MOVEQ #-1,D1: force the first update
        // poll:
        0x1039,
        0x00a1,
        0x0003, // MOVE.B $A10003.L,D0
        0x0240,
        0x0010, // ANDI.W #$10,D0
        0xb240, // CMP.W D0,D1
        0x67f2, // BEQ.S poll
        0x3200, // MOVE.W D0,D1
        0x23fc,
        0xc000,
        0,
        0x00c0,
        4,      // CRAM write, index 0
        0xd040, // ADD.W D0,D0
        0x0040,
        0x0a82, // ORI.W #$0A82,D0
        0x33c0,
        0x00c0,
        0x0000, // MOVE.W D0,$C00000.L
        0x3001, // MOVE.W D1,D0
        0xe848, // LSR.W #4,D0
        0x0040,
        0x0092, // ORI.W #$92,D0
        0x13c0,
        0x00c0,
        0x0011, // MOVE.B D0,$C00011.L
        0x60ca, // BRA.S poll
    ];
    let mut image = vec![0; 0x800];
    image[..8].copy_from_slice(&[0x00, 0xff, 0x10, 0x00, 0, 0, 2, 0]);
    image[0x100..0x104].copy_from_slice(b"SEGA");
    for (out, word) in image[0x200..].chunks_exact_mut(2).zip(code) {
        out.copy_from_slice(&word.to_be_bytes());
    }
    image
}

fn native(bytes: &[u8], pal: bool, active: bool) -> NativeSession<Md> {
    let mut settings = MdSettings::default();
    if pal {
        settings.select("md_region", "pal").unwrap();
    }
    if active {
        settings.select("md_aperture", "active").unwrap();
    }
    let mut session = settings
        .load(bytes, Format::Auto, Box::new([]), &[], NonZeroU64::MIN)
        .unwrap();
    session.set_dac_profile(dac::SYNTHETIC);
    session
}

fn library_path(var: &str) -> PathBuf {
    env::var_os(var).map_or_else(
        || panic!("{var}: run tools/libretro-loopback.sh"),
        PathBuf::from,
    )
}

/// One library image serves one session: the tests take turns.
fn lock() -> MutexGuard<'static, ()> {
    static LOCK: Mutex<()> = Mutex::new(());
    LOCK.lock().unwrap_or_else(PoisonError::into_inner)
}

fn hosted(bytes: &[u8], config: HostConfig) -> Result<LibretroSession, LoadError> {
    hosted_from("TOP_F6A_CORE", bytes, config)
}

fn hosted_from(var: &str, bytes: &[u8], config: HostConfig) -> Result<LibretroSession, LoadError> {
    // SAFETY: the loop-back script builds this crate's own library and loads
    // it on the calling thread, with no second owner of that library image.
    unsafe {
        LibretroSession::load(
            &library_path(var),
            Content::Data {
                path: None,
                bytes: bytes.to_owned(),
            },
            config,
        )
    }
}

struct Log {
    _image: libloading::Library,
    record: abi::Log,
    count: unsafe extern "C" fn() -> usize,
    last: unsafe extern "C" fn() -> *const c_char,
}

impl Log {
    fn open() -> Self {
        // SAFETY: the script builds this test's C shim with the signatures below.
        unsafe {
            let image = libloading::Library::new(library_path("TOP_F6A_LOG")).unwrap();
            Self {
                record: *image.get(b"loopback_log").unwrap(),
                count: *image.get(b"loopback_log_count").unwrap(),
                last: *image.get(b"loopback_log_last").unwrap(),
                _image: image,
            }
        }
    }

    fn count(&self) -> usize {
        // SAFETY: the log library is live and callbacks run on this thread.
        unsafe { (self.count)() }
    }

    fn last(&self) -> &CStr {
        // SAFETY: the shim returns its own NUL-terminated static buffer.
        unsafe { CStr::from_ptr((self.last)()) }
    }
}

struct NoEffects;

impl EffectSink for NoEffects {
    fn stage(&mut self, _: Effect) {
        panic!("no edge effects in F6a");
    }
}

#[derive(Default)]
struct Audio {
    frames: Vec<[i16; 2]>,
    digest: DigestRecorder,
    first: u64,
}

impl AudioSink for Audio {
    fn push(&mut self, batch: PcmBatch<'_>) {
        assert_eq!(batch.rate.numerator, 48_000);
        assert_eq!(batch.rate.denominator.get(), 1);
        assert!(self.frames.is_empty(), "one PCM batch per field");
        self.first = batch.first;
        self.frames.extend_from_slice(batch.frames);
        self.digest.push(batch);
    }
}

fn picture<'a>(video: &VideoOut<'a>) -> FrameRef<'a> {
    let VideoOut::Software(frame) = video else {
        panic!("missing software frame");
    };
    *frame
}

fn digest(frame: FrameRef<'_>) -> VideoDigest {
    let mut recorder = DigestRecorder::default();
    recorder.record_video(&VideoOut::Software(frame));
    recorder.video[0]
}

fn run<'a>(session: &'a mut dyn CoreSession, ctl: RunControl, audio: &mut Audio) -> VideoOut<'a> {
    audio.frames.clear();
    audio.digest.audio.clear();
    let mut outputs = FrameOutputs {
        video: VideoOut::None,
        audio,
        effects: &mut NoEffects,
    };
    assert_eq!(session.run_frame(ctl, &mut outputs), RunOutcome::FrameDone);
    outputs.video
}

fn assert_av(native: AvInfo, hosted: AvInfo) {
    // Compare the values representable by libretro's timing and aspect fields.
    #[allow(clippy::cast_precision_loss)]
    let as_double = |r: top_host_api::Ratio| r.numerator as f64 / r.denominator.get() as f64;
    assert_eq!((native.width, native.height), (hosted.width, hosted.height));
    assert_eq!(
        (native.max_width, native.max_height),
        (hosted.max_width, hosted.max_height)
    );
    assert_eq!(hosted.sample_rate, native.sample_rate);
    assert_eq!(
        as_double(hosted.fps).to_bits(),
        as_double(native.fps).to_bits()
    );
    #[allow(clippy::cast_possible_truncation)]
    let aspect = as_double(native.aspect) as f32;
    assert_eq!(
        as_double(hosted.aspect).to_bits(),
        f64::from(aspect).to_bits()
    );
}

fn assert_pixels(reference: FrameRef<'_>, actual: FrameRef<'_>, format: PixelFormat) {
    assert_eq!(actual.format, format);
    assert_eq!(
        (reference.width, reference.height),
        (actual.width, actual.height)
    );
    if format == PixelFormat::Xrgb8888 {
        assert_eq!(digest(reference), digest(actual));
        return;
    }
    let width = actual.width as usize;
    let pitch = actual.pitch as usize;
    assert!(pitch >= width * 2);
    for (expected, observed) in reference
        .pixels
        .chunks_exact(reference.pitch as usize)
        .zip(actual.pixels.chunks_exact(pitch))
        .take(actual.height as usize)
    {
        for (xrgb, packed) in expected[..width * 4]
            .chunks_exact(4)
            .zip(observed[..width * 2].chunks_exact(2))
        {
            let [_, red, green, blue] = u32::from_ne_bytes(xrgb.try_into().unwrap()).to_be_bytes();
            let scale = |byte: u8, bits: u16| u16::from(byte) / (256 >> bits);
            let green_bits = if format == PixelFormat::Rgb565 { 6 } else { 5 };
            let word = (scale(red, 5) << (green_bits + 5))
                | (scale(green, green_bits) << 5)
                | scale(blue, 5);
            assert_eq!(u16::from_ne_bytes(packed.try_into().unwrap()), word);
        }
    }
}

fn audio_stats(mode: AudioMode, count: usize) -> AudioStats {
    if count == 0 {
        return AudioStats::default();
    }
    match mode {
        AudioMode::Batch => AudioStats {
            calls: 1,
            offered: count,
            accepted: count,
        },
        AudioMode::SingleSample => AudioStats {
            calls: count,
            offered: count,
            accepted: count,
        },
        AudioMode::ShortThenZero => AudioStats {
            calls: 2,
            offered: count + count.div_ceil(2),
            accepted: count / 2,
        },
        AudioMode::Zero => AudioStats {
            calls: 1,
            offered: count,
            accepted: 0,
        },
        AudioMode::OneAtATime => AudioStats {
            calls: 8,
            offered: count * 8 - 28,
            accepted: 8,
        },
    }
}

struct Case {
    mode: AudioMode,
    format: PixelFormat,
    decline: bool,
    hide_output: bool,
    active: bool,
}

impl Default for Case {
    fn default() -> Self {
        Self {
            mode: AudioMode::Batch,
            format: PixelFormat::Xrgb8888,
            decline: false,
            hide_output: false,
            active: false,
        }
    }
}

fn family_registration(options: &[top_host_api::OptionDef]) {
    use top_core::cartridge::sms::System as CartSystem;

    let [
        dither,
        family,
        board,
        sg_board,
        bios,
        view,
        swap_eyes,
        glasses,
        colour,
        global,
        game,
        disc_system,
        model,
        disc_bios,
        region,
        speed,
        protection,
        pbc @ ..,
    ] = options
    else {
        panic!("missing cartridge and audio options");
    };
    assert_eq!(dither.key, "dither_blending");
    assert_eq!(family.key, "top_system");
    assert_eq!(family.default, "auto");
    assert_eq!(
        family
            .values
            .iter()
            .map(|value| (value.key.as_str(), value.label.as_str()))
            .collect::<Vec<_>>(),
        [
            ("auto", "Auto"),
            ("32x", "32X"),
            ("md", "Mega Drive"),
            ("pbc", "Mega Drive with Power Base Converter"),
            ("sms", "Master System"),
            ("gg", "Game Gear"),
            ("sms1-export-ntsc", "Master System I export NTSC"),
            ("sms2-export-ntsc", "Master System II export NTSC"),
            ("sms-japan-ntsc", "Japanese Master System NTSC"),
            ("mark-iii-ntsc", "Mark III NTSC"),
            ("sms1-export-pal", "Master System I export PAL"),
            ("sms2-export-pal", "Master System II export PAL"),
            ("sg-1000-ntsc", "SG-1000 NTSC"),
            ("sg-1000-ii-171-5141-ntsc", "SG-1000 II (171-5141) NTSC"),
            ("sc-3000-ntsc", "SC-3000 NTSC"),
            ("sc-3000-pal", "SC-3000 PAL"),
        ]
    );
    assert!(family.description.contains("next content load"));

    assert_eq!(board.key, "top_sms_board");
    assert_eq!(board.default, "auto");
    assert!(board.description.contains("next content load"));
    assert!(
        board
            .values
            .iter()
            .map(|value| (value.key.as_str(), value.label.as_str()))
            .eq(BoardChoice::OPTIONS
                .iter()
                .filter(|&&(_, _, choice)| choice.for_system(CartSystem::MasterSystem) == choice)
                .map(|&(key, label, _)| (key, label)))
    );

    sg_board_registration(sg_board);

    assert_eq!(bios.key, "top_sms_bios");
    assert_eq!(bios.default, "auto");
    assert!(bios.description.contains("next content load"));
    assert!(
        bios.values
            .iter()
            .map(|value| value.key.as_str())
            .eq(["auto", "direct"])
    );
    sms_3d_registration(view, swap_eyes, glasses, colour);
    assert_eq!(global.key, top_host_api::ENHANCED_PSG_KEY);
    assert_eq!(global.default, "game");
    assert_eq!(global.description, top_host_api::ENHANCED_PSG_HELP);
    assert_eq!(game.key, "sms_enhanced_psg_game");
    assert_eq!(game.default, "saved");
    for (option, key, default) in [
        (disc_system, "top_ngcd_system", "auto"),
        (model, "top_ngcd_board", "auto"),
        (disc_bios, "top_ngcd_bios", "original"),
        (region, "top_ngcd_region", "auto"),
        (speed, top_session::NGCD_SPEED_OPTION_KEY, "native"),
        (protection, top_session::NGCD_PROTECTION_OPTION_KEY, "off"),
    ] {
        assert_eq!(option.key, key);
        assert_eq!(option.default, default);
        assert!(option.description.contains("next content load"));
    }
    assert!(
        speed
            .values
            .iter()
            .map(|value| value.key.as_str())
            .eq(["native", "1.25x", "1.5x", "2x", "4x", "8x", "max"])
    );
    let pbc_options = top_session::PbcLaunch::options();
    assert_eq!(pbc.len(), pbc_options.len());
    for (actual, expected) in pbc.iter().zip(pbc_options) {
        assert_eq!(actual.key, expected.key);
        assert_eq!(actual.default, expected.default);
        assert_eq!(actual.values, expected.values);
        assert!(actual.description.contains("next content load"));
    }
}

fn sms_3d_registration(
    view: &top_host_api::OptionDef,
    swap_eyes: &top_host_api::OptionDef,
    glasses: &top_host_api::OptionDef,
    colour: &top_host_api::OptionDef,
) {
    assert_eq!(view.key, "top_sms_3d");
    assert_eq!(view.default, "anaglyph-red-blue");
    assert!(view.description.contains("left eye"));
    assert!(view.values.iter().map(|value| value.key.as_str()).eq([
        "anaglyph-red-blue",
        "anaglyph-red-cyan",
        "anaglyph-green-magenta",
        "left",
        "right",
        "both"
    ]));
    let swap = top_session::sms_swap_eyes_option();
    assert_eq!(swap_eyes.key, swap.key);
    assert_eq!(swap_eyes.default, swap.default);
    assert_eq!(swap_eyes.values, swap.values);
    assert_eq!(glasses.key, "top_sms_glasses");
    assert_eq!(glasses.default, "off");
    assert!(
        glasses
            .values
            .iter()
            .map(|value| value.key.as_str())
            .eq(["off", "on"])
    );
    assert_eq!(colour.key, "top_sms_anaglyph_colour");
    assert_eq!(colour.default, "colour");
    assert_eq!(colour.values[1].key, "half-colour");
}

fn sg_board_registration(sg_board: &top_host_api::OptionDef) {
    use top_core::cartridge::sms::System as CartSystem;

    assert_eq!(sg_board.key, "top_sg_board");
    assert_eq!(sg_board.default, "saved");
    assert!(sg_board.description.contains("next content load"));
    assert!(
        sg_board
            .values
            .iter()
            .map(|value| (value.key.as_str(), value.label.as_str()))
            .eq(core::iter::once(("saved", "Use saved board")).chain(
                BoardChoice::OPTIONS
                    .iter()
                    .filter(|&&(_, _, choice)| choice.for_system(CartSystem::Sc3000) == choice)
                    .map(|&(key, label, _)| (key, label))
            ))
    );
}

fn registration(host: &mut LibretroSession) {
    let mut settings = MdSettings::portable();
    settings.add_xband_hack();
    let options = host.options();
    assert_eq!(options.categories().len(), settings.categories().len() - 1);
    let expected: Vec<_> = settings
        .schema()
        .iter()
        .filter(|row| row.category.as_deref() != Some("input"))
        .collect();
    let md_count = expected.len();
    // The global option list includes NGCD so frontends can select a console before boot.
    assert_eq!(
        options.schema().len(),
        md_count + 17 + top_session::PbcLaunch::options().len(),
    );
    for (actual, expected) in options.schema().iter().zip(expected) {
        assert_eq!(actual.key, expected.key);
        assert_eq!(actual.default, expected.default);
        assert_eq!(actual.values, expected.values);
        assert_eq!(actual.category, expected.category);
        assert_eq!(
            actual.description.contains("next content load"),
            expected.takes_effect_on_load
        );
    }
    family_registration(&options.schema()[md_count..]);

    assert_eq!(options.value("dac_profile"), Some("measured/1"));
    for port in 0..2 {
        // Light guns, the EA 4 Way Play adapter and the XBAND keyboard are port 2 devices.
        let devices = settings.port_devices();
        let expected = if port == 0 { &devices[..10] } else { devices };
        assert_eq!(host.ports().devices(port), expected);
    }
    let labels: Vec<_> = host
        .input_descriptions()
        .iter()
        .filter(|row| row.port == 0 && row.device == abi::RETRO_DEVICE_JOYPAD)
        .map(|row| (row.id, row.label.as_str()))
        .collect();
    assert_eq!(
        labels,
        [
            (1, "A"),
            (0, "B"),
            (8, "C"),
            (10, "X"),
            (9, "Y"),
            (11, "Z"),
            (2, "Mode"),
            (3, "Start"),
            (4, "Up"),
            (5, "Down"),
            (6, "Left"),
            (7, "Right")
        ]
    );
    assert_eq!(host.input_descriptions().len(), 52);
    for index in 0..2 {
        let gun: Vec<_> = host
            .input_descriptions()
            .iter()
            .filter(|row| {
                row.port == 1 && row.device == abi::RETRO_DEVICE_LIGHTGUN && row.index == index
            })
            .map(|row| row.id)
            .collect();
        assert_eq!(gun, [2, 6, 3, 4, 13, 14, 16, 15]);
    }
}

#[allow(clippy::too_many_lines)] // Keep each per-field oracle beside the run it checks.
fn streams(case: &Case, log: &Log) {
    let bytes = program(0x81);
    let mut reference = native(&bytes, false, case.active);
    let mut config = HostConfig {
        decline_environment: case.decline,
        pixel_format_limit: Some(case.format),
        disable_input_bitmask: case.format == PixelFormat::Rgb565,
        options_without_categories: case.format == PixelFormat::Rgb565,
        audio: case.mode,
        log: Some(log.record),
        ..HostConfig::default()
    };
    if case.active {
        config
            .variables
            .insert("md_aperture".into(), c"active".into());
    }
    let mut core = hosted(&bytes, config).unwrap();
    assert_eq!(core.info().name, "Tower of Power");
    assert_eq!(
        core.info().content_types,
        [
            "md", "gen", "bin", "smd", "32x", "sms", "gg", "sg", "sg1000", "sc", "sc3000", "cue",
            "chd", "iso"
        ]
    );
    assert_av(reference.av_info(), core.av_info());
    if !case.decline {
        registration(&mut core);
    }

    let mut reference_pcm = Audio::default();
    let mut actual_pcm = Audio::default();
    let mut drop_total = 0;
    let seen = log.count();
    let mut script = InputScript::default();
    for field in (8..FIELDS).step_by(7) {
        script.set_pad(field, 0, u16::from(field % 2 == 0));
        script.set_pad(field + 1, 1, 1 << abi::RETRO_DEVICE_ID_JOYPAD_Y);
    }
    let mut input_pictures = [VideoDigest::None; 2];
    let mut cadence = (usize::MAX, 0);
    let mut state_size = None;
    for field in 0..FIELDS {
        script.apply(field, &mut reference).unwrap();
        script.apply(field, &mut core).unwrap();
        let expected = picture(&run(&mut reference, PLAY, &mut reference_pcm));
        if [3, 10].contains(&field) {
            assert!(reference_pcm.frames.iter().any(|&sample| sample != [0; 2]));
            assert!(
                reference_pcm
                    .frames
                    .iter()
                    .all(|&[left, right]| left != right),
                "the guest's stereo channels differ"
            );
            assert!(expected.pixels.iter().any(|&byte| byte != 0));
            input_pictures[usize::from(field == 10)] = digest(expected);
        }
        let ctl = if case.hide_output && field % 5 < 3 {
            RunControl {
                video: field % 5 == 0,
                audio: field % 5 == 1,
                ..PLAY
            }
        } else {
            PLAY
        };
        let observed = run(&mut core, ctl, &mut actual_pcm);
        if ctl.video {
            assert_pixels(expected, picture(&observed), case.format);
            if !case.decline {
                assert_av(reference.av_info(), core.av_info());
            }
        } else {
            assert_eq!(observed, VideoOut::None);
        }
        assert_eq!(core.video_calls(), usize::from(ctl.video));
        let scalar = case.decline || case.format == PixelFormat::Rgb565;
        assert_eq!(
            core.input_stats(),
            InputStats {
                polls: 1,
                mask_reads: if scalar { 0 } else { 2 },
                button_reads: if scalar { 24 } else { 0 },
            }
        );
        let count = reference_pcm.frames.len();
        if field > 1 {
            cadence.0 = cadence.0.min(count);
            cadence.1 = cadence.1.max(count);
        }
        let stats = if ctl.audio {
            audio_stats(case.mode, count)
        } else {
            AudioStats::default()
        };
        assert_eq!(core.audio_stats(), stats, "field {field}");
        assert_eq!(actual_pcm.frames, reference_pcm.frames[..stats.accepted]);
        if ctl.audio {
            drop_total += count - stats.accepted;
        }
        if !case.hide_output && matches!(case.mode, AudioMode::Batch | AudioMode::SingleSample) {
            assert_eq!(actual_pcm.digest.audio, reference_pcm.digest.audio);
        }
        // Item 3, under every host here, the declining one included.
        if [0, 300, FIELDS - 1].contains(&field) {
            f6b::state_bytes(&mut core, &mut reference, &mut state_size);
        }
    }
    // Item 10b: what the host exports after its scripted runs.
    f6b::exported_state(&mut core, &mut reference, &bytes, false);
    assert_ne!(
        input_pictures[0], input_pictures[1],
        "the guest uses the pad"
    );
    assert_eq!(cadence.1, cadence.0 + 1);
    // H0 declines these optional menu, subsystem and keyboard commands.
    // The decline-everything host returns before recording diagnostics.
    let optional_calls = [
        (
            abi::RETRO_ENVIRONMENT_SET_CORE_OPTIONS_DISPLAY,
            abi::Phase::Register,
        ),
        (
            abi::RETRO_ENVIRONMENT_SET_CORE_OPTIONS_UPDATE_DISPLAY_CALLBACK,
            abi::Phase::Register,
        ),
        (
            abi::RETRO_ENVIRONMENT_SET_SUBSYSTEM_INFO,
            abi::Phase::Register,
        ),
        (
            abi::RETRO_ENVIRONMENT_SET_KEYBOARD_CALLBACK,
            abi::Phase::Init,
        ),
        (
            abi::RETRO_ENVIRONMENT_SET_CORE_OPTIONS_DISPLAY,
            abi::Phase::Load,
        ),
    ]
    .map(|(command, phase)| top_libretro_host::Diagnostic::Environment { command, phase });
    let expected = if case.decline {
        &[][..]
    } else {
        &optional_calls[..]
    };
    assert_eq!(core.diagnostics().as_ref(), expected);
    assert_eq!(log.count(), seen);
    drop(core);
    assert_eq!(log.count(), seen + usize::from(drop_total != 0));
    if drop_total != 0 {
        assert_eq!(
            log.last().to_str().unwrap(),
            format!("Tower of Power: dropped {drop_total} audio frames.\n")
        );
    }
}

fn pal_and_live_options() {
    let bytes = program(0x87);
    let mut reference = native(&bytes, true, false);
    let mut host = hosted(
        &bytes,
        HostConfig {
            variables: [
                ("md_region".into(), c"pal".into()),
                ("md_interlace".into(), c"single".into()),
            ]
            .into(),
            ..HostConfig::default()
        },
    )
    .unwrap();
    assert_av(reference.av_info(), host.av_info());
    let pal_timing = host.av_info().fps;
    let mut audio = Audio::default();
    for _ in 0..3 {
        let expected = picture(&run(&mut reference, PLAY, &mut Audio::default()));
        let actual = picture(&run(&mut host, PLAY, &mut audio));
        assert_pixels(expected, actual, PixelFormat::Xrgb8888);
    }

    let mut select = |key: &str, value: &str| {
        host.push_event(HostEvent {
            at: None,
            kind: HostEventKind::Option {
                key: key.into(),
                value: value.into(),
            },
        })
        .unwrap();
    };
    select("md_interlace", "bob");
    select("md_aperture", "active");
    select("md_region", "ntsc"); // Applies at the next load.
    let actual = picture(&run(&mut host, PLAY, &mut audio));
    assert_eq!((actual.width, actual.height), (1280, 448));
    let pitch = actual.pitch as usize;
    for pair in actual.pixels.chunks_exact(pitch * 2) {
        assert_eq!(pair[..pitch], pair[pitch..]);
    }
    assert_eq!(host.av_info().fps, pal_timing);
    host.reset(ResetKind::Soft).unwrap();
    assert!(matches!(
        run(&mut host, PLAY, &mut audio),
        VideoOut::Software(_)
    ));
}

#[test]
fn l1() {
    let _lock = lock();
    let log = Log::open();
    for case in [
        Case::default(),
        Case {
            format: PixelFormat::Rgb565,
            active: true,
            ..Case::default()
        },
        Case {
            format: PixelFormat::Rgb1555,
            decline: true,
            ..Case::default()
        },
        Case {
            hide_output: true,
            ..Case::default()
        },
        Case {
            mode: AudioMode::ShortThenZero,
            ..Case::default()
        },
        Case {
            mode: AudioMode::Zero,
            ..Case::default()
        },
        Case {
            mode: AudioMode::OneAtATime,
            ..Case::default()
        },
        Case {
            mode: AudioMode::SingleSample,
            ..Case::default()
        },
    ] {
        streams(&case, &log);
    }
    pal_and_live_options();
    assert!(
        hosted(
            &program(0x81),
            HostConfig {
                variables: [("md_tmss".into(), c"on".into())].into(),
                ..HostConfig::default()
            }
        )
        .is_ok()
    );
}

/// F6b: the state items of §3.4 on L1.
#[test]
fn l1_state() {
    let _lock = lock();
    f6b::l1_state();
}

/// §3.4 L2: the same items over the assembled workloads, reported beside L1.
#[test]
#[ignore = "L2: assemble the workloads and set TOP_MD_TESTROM_DIR"]
fn l2() {
    let _lock = lock();
    let dir = PathBuf::from(env::var_os("TOP_MD_TESTROM_DIR").expect("TOP_MD_TESTROM_DIR"));
    for name in [
        "full-machine",
        "ordinary",
        "game",
        "dma",
        "game-h32",
        "game-pal",
    ] {
        let rom = std::fs::read(dir.join(format!("{name}.bin"))).unwrap();
        let pal = name == "game-pal";
        f6b::l2_streams(&rom, pal);
        f6b::workload(&rom, pal);
        eprintln!("L2 {name}: streams, state bytes, round trips, refused loads and rewind pass");
    }
}

#[test]
fn mars_callback_round_trip() {
    use sha1::{Digest, Sha1};
    use top_host_api::{StateContext, StateSource};
    let _guard = lock();
    let dir = library_path("TOP_F6A_CORE")
        .parent()
        .unwrap()
        .join("mars-bios-fixture");
    std::fs::create_dir(&dir).unwrap();
    let rom = mars_fixture::cartridge();
    assert_eq!(
        format!("{:x}", Sha1::digest(&rom)),
        "c3c31b4b9eddca60149937cd49c3cdf36b17c79b"
    );
    let config = || HostConfig {
        system_directory: Some(std::ffi::CString::new(dir.as_os_str().as_encoded_bytes()).unwrap()),
        ..HostConfig::default()
    };
    let bios = mars_fixture::firmware();
    let slots = [
        ("32X_G_BIOS.BIN", bios.overlay.as_slice()),
        ("32X_M_BIOS.BIN", bios.master.as_slice()),
        ("32X_S_BIOS.BIN", bios.slave.as_slice()),
    ];
    for (name, data) in slots {
        assert!(hosted(&rom, config()).is_err());
        let path = dir.join(name);
        std::fs::write(&path, vec![0x55; data.len()]).unwrap();
        assert!(hosted(&rom, config()).is_err());
        std::fs::write(path, data).unwrap();
    }
    for region in [c"ntsc", c"pal"] {
        let mut cfg = config();
        cfg.variables.insert("md_region".into(), region.into());
        let mut settings = MdSettings::portable();
        settings
            .select("md_region", region.to_str().unwrap())
            .unwrap();
        let mut native = settings
            .load_s32x(
                &rom,
                Format::Raw,
                Box::default(),
                mars_fixture::firmware(),
                NonZeroU64::MIN,
                None,
            )
            .unwrap();
        let mut host = hosted(&rom, cfg).unwrap();
        assert_av(native.av_info(), host.av_info());
        let context = if region == c"pal" {
            StateContext::File
        } else {
            StateContext::SameBinary
        };
        let (mut reference, mut actual) = (Audio::default(), Audio::default());
        let mut script = InputScript::default();
        script.set_pad(1, 0, 1 << abi::RETRO_DEVICE_ID_JOYPAD_B);
        let mut saved = None;
        for field in 0..5 {
            if field == 2 {
                let ram = host.memory_data(abi::RETRO_MEMORY_SAVE_RAM).unwrap();
                assert_eq!(&ram[..2], &[0xca, 0xfe]);
                ram[3] = 0x5a;
                let mut changed = native.save_ram().to_vec();
                changed[3] = 0x5a;
                native.import_save(&changed).unwrap();
                native.reset(ResetKind::Soft).unwrap();
                host.reset(ResetKind::Soft).unwrap();
            }
            if field == 4 {
                let (a, b): &(Vec<u8>, Vec<u8>) = saved.as_ref().unwrap();
                native.load_state(context, StateSource::Bytes(a)).unwrap();
                host.load_state(context, StateSource::Bytes(b)).unwrap();
            }
            script.apply(field, &mut native).unwrap();
            script.apply(field, &mut host).unwrap();
            let a = picture(&run(&mut native, PLAY, &mut reference));
            let b = picture(&run(&mut host, PLAY, &mut actual));
            assert_pixels(a, b, PixelFormat::Xrgb8888);
            assert_eq!(reference.frames, actual.frames);
            assert_eq!(
                native.save_ram(),
                host.memory_data(abi::RETRO_MEMORY_SAVE_RAM).unwrap()
            );
            let a = f6b::native_state(&mut native, context);
            let b = f6b::serialize(&mut host, context);
            assert!(
                b.starts_with(&a),
                "native and libretro machine state differ after field {field}"
            );
            if field == 2 {
                saved = Some((a, b));
            }
        }
    }
    std::fs::remove_dir_all(dir).unwrap();
}
