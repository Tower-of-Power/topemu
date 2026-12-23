// SPDX-License-Identifier: MPL-2.0
//! Maintainer probe for ADR-0037. See docs/tools/PCFX-ACCEPTANCE.md.

#[path = "../../../testroms/pcfx/v810.rs"]
mod fixture;

use std::{
    collections::{BTreeMap, BTreeSet},
    env, fs,
    num::NonZeroU64,
    path::{Path, PathBuf},
};

use sha1::{Digest, Sha1};
use top_content::{ImportOptions, PcfxBoard, StreamOptions, firmware, pcfx, stream_disc};
use top_core::{
    Apply, ApplyClass, CdMedia, CdSector, CdTrack, CycleStatus, Event, Flow, Inspect, Observer,
    Play, ProbeEvent, RunOutcome, System, TableKind, Time,
    av::{FrameSink, Parity, PcmBatch, PixelCode, Span, pcfx::PcfxSample},
    pcfx::{
        Pcfx, PcfxBios, PcfxHostEvent, PcfxPortDevice, PcfxProfile, PcfxSaveStore, PcfxSpace,
        PcfxTimebase, PcfxVdc, PcfxWidth,
        board::{PCFX_BIOS_SHA1, PCFX_FXGA_BIOS_SHA1},
        debug,
        huc6261::Yuv,
    },
};

const LOAD: u32 = 0x1_0000;
const MAILBOX: usize = 0x1_1000;
const PASS: u16 = 0xa55a;
const WIDTH: usize = 1024;
const HEIGHT: usize = 240;
const LOOP_PCS: usize = 16;
const OPEN_LIMIT: usize = 128;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Menu,
    Audio,
    Synthetic,
    Disc,
    FxgaDisc,
    HuExe,
}

/// Which run path a probe drives. The observed one visits every clock.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Run {
    Observed,
    Play,
    /// Both, comparing state, picture and sound after every field.
    Compare,
}

struct Options {
    mode: Mode,
    frames: u64,
    stall: u64,
    pad: BTreeMap<u64, u16>,
    dump: Option<PathBuf>,
    run: Run,
    fxbmp: bool,
}

impl Options {
    fn read() -> Self {
        let mode = match env::var("PCFX_PROBE").as_deref().unwrap_or("menu") {
            "menu" => Mode::Menu,
            "audio" => Mode::Audio,
            "synthetic" => Mode::Synthetic,
            "disc" => Mode::Disc,
            "fxga-disc" => Mode::FxgaDisc,
            "huexe" => Mode::HuExe,
            value => panic!("unknown PCFX_PROBE {value:?}"),
        };
        let frames = number("PCFX_FRAMES", 300);
        assert!(frames > 0);
        let mut pad = BTreeMap::new();
        if let Ok(script) = env::var("PCFX_PAD") {
            for event in script.split(',') {
                let (frame, mask) = event.split_once('=').expect("PCFX_PAD uses frame=hex-mask");
                let frame = frame.parse().expect("invalid pad frame");
                let mask = u16::from_str_radix(mask.trim_start_matches("0x"), 16)
                    .expect("invalid pad mask");
                assert!(
                    frame < frames && mask & !0x5fff == 0,
                    "invalid pad event {event}"
                );
                assert!(
                    pad.insert(frame, mask).is_none(),
                    "duplicate pad frame {frame}"
                );
            }
        }
        Self {
            mode,
            frames,
            stall: number("PCFX_STALL_FIELDS", 90),
            pad,
            dump: env::var_os("PCFX_PNG_DIR").map(PathBuf::from),
            run: match env::var("PCFX_RUN").as_deref() {
                Err(_) | Ok("observed") => Run::Observed,
                Ok("play") => Run::Play,
                Ok("compare") => Run::Compare,
                Ok(value) => panic!("unknown PCFX_RUN {value:?}"),
            },
            fxbmp: env::var_os("PCFX_FXBMP").is_some_and(|value| value == "1"),
        }
    }
}

fn number(name: &str, default: u64) -> u64 {
    env::var_os(name).map_or(default, |value| {
        value
            .to_str()
            .and_then(|v| v.parse().ok())
            .unwrap_or_else(|| panic!("invalid {name}"))
    })
}

fn bios(mode: Mode, board: PcfxBoard) -> Option<PcfxBios> {
    if mode == Mode::Audio {
        let mut program = fixture::Asm::new();
        program.op16(0x1a, 0, 0); // HALT; the test drives the KING ports.
        return Some(
            PcfxBios::synthetic(fixture::boot_image(&program.finish()).into_boxed_slice())
                .expect("audio witness firmware"),
        );
    }
    let path = bios_path(board)?;
    Some(
        firmware::pcfx::load_for_board(board, Some(&path))
            .unwrap_or_else(|error| panic!("{error}")),
    )
}

fn bios_path(board: PcfxBoard) -> Option<PathBuf> {
    let sha1 = match board {
        PcfxBoard::Console => PCFX_BIOS_SHA1[0],
        PcfxBoard::Fxga => PCFX_FXGA_BIOS_SHA1,
    };
    let path = env::var_os("PCFX_BIOS").map(PathBuf::from).or_else(|| {
        let directory = PathBuf::from(env::var_os("PCFX_BIOS_DIR")?);
        [directory.join(format!("{sha1}.bin")), directory.join(sha1)]
            .into_iter()
            .find(|path| path.is_file())
    });
    let path = path.filter(|path| path.exists());
    if path.is_none() {
        eprintln!("SKIP PC-FX: provide BIOS SHA-1 {sha1} via PCFX_BIOS_DIR or PCFX_BIOS");
    }
    path
}

/// The BIOS boots a disc only if all 2,048 bytes of its first sector equal the
/// copyright block in the ROM, so the synthetic disc borrows that block from
/// the supplied image at run time.
fn copyright_sector() -> Option<[u8; 2048]> {
    const MARKER: &[u8] = b"PC-FX:Hu_CD-ROM ";
    let rom = std::fs::read(bios_path(PcfxBoard::Console)?).unwrap();
    let start = rom
        .windows(MARKER.len() + 1)
        .position(|window| window.starts_with(MARKER) && window[MARKER.len()] != 0)
        .expect("copyright block in the BIOS");
    Some(rom[start..start + 2048].try_into().unwrap())
}

/// An audio disc, or a bootable data disc for the given first sector.
fn synthetic_disc(record: Option<&[u8; 2048]>) -> CdMedia {
    let audio = record.is_none();
    let count = if audio { 150 } else { 3 };
    let mut sectors = vec![
        CdSector {
            raw: [0; 2352],
            subcode: [0; 96]
        };
        150 + count
    ];
    if audio {
        for sector in &mut sectors[150..] {
            for (index, pair) in sector.raw.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                let sample = if index % 84 < 42 { 8192i16 } else { -8192 };
                pair[..2].copy_from_slice(&sample.to_le_bytes());
                pair[2..].copy_from_slice(&(-sample).to_le_bytes());
            }
        }
    }
    if let Some(record) = record {
        let mut user = [*record, [0; 2048], [0; 2048]];
        user[1][..6].copy_from_slice(b"TopEmu");
        for (index, value) in [2u32, 1, LOAD, LOAD].into_iter().enumerate() {
            user[1][0x20 + index * 4..0x24 + index * 4].copy_from_slice(&value.to_le_bytes());
        }
        user[1][0x30..0x34].copy_from_slice(b"TOP ");
        let mut program = fixture::Asm::new();
        program.op32(0x2f, 0, 1, 1); // MOVHI: address base 0x10000.
        program.op32(0x28, 0, 2, PASS); // MOVEA: mailbox value.
        program.op32(0x35, 1, 2, 0x1000); // ST.H: 0x11000.
        program.op16(0x1a, 0, 0); // HALT.
        let program = program.finish();
        user[2][..program.len()].copy_from_slice(&program);
        for ((frame, sector), data) in (150..).zip(&mut sectors[150..]).zip(&user) {
            top_mmi_synth::digital::encode_mode1_sector(frame, data, &mut sector.raw);
        }
    }
    CdMedia::try_new(
        Box::new([CdTrack {
            start: 0,
            index_one: 150,
            data: !audio,
        }]),
        u32::try_from(sectors.len()).unwrap(),
    )
    .unwrap()
    .with_sectors(sectors.into_boxed_slice())
    .unwrap()
}

fn disc(mode: Mode) -> Option<(Box<[CdMedia]>, PcfxBoard)> {
    let mut board = PcfxBoard::Console;
    let disc = match mode {
        Mode::Menu => return Some((Box::default(), board)),
        Mode::HuExe => return Some((Box::default(), PcfxBoard::Fxga)),
        Mode::Audio => synthetic_disc(None),
        Mode::Synthetic => synthetic_disc(Some(&copyright_sector()?)),
        Mode::Disc | Mode::FxgaDisc => {
            let path = env::var_os("PCFX_DISC")
                .map(PathBuf::from)
                .filter(|path| path.exists());
            let Some(path) = path else {
                eprintln!("SKIP PC-FX: provide a CHD or CUE via PCFX_DISC");
                return None;
            };
            let imported = stream_disc(&path, &ImportOptions::new(), &StreamOptions::default())
                .unwrap_or_else(|error| panic!("disc import failed: {error}"));
            board = pcfx::disc_board(Some(&imported)).expect("disc board evidence");
            if mode == Mode::FxgaDisc {
                assert_eq!(board, PcfxBoard::Fxga, "expected a catalogued FXGA disc");
            }
            imported.into_parts().0
        }
    };
    let digest = disc
        .media_digest()
        .map(|byte| format!("{byte:02x}"))
        .join("");
    println!("disc normalized SHA-256={digest}");
    Some((Box::new([disc]), board))
}

fn write_io(core: &mut System<Pcfx>, clock: u64, writes: &[(u32, u32)]) {
    let at = Time::pcfx(clock * PcfxTimebase::CLOCK);
    for &(address, data) in writes {
        core.submit_pcfx(
            at,
            PcfxHostEvent::Write {
                space: PcfxSpace::Io,
                address,
                width: PcfxWidth::Half,
                data,
            },
        )
        .unwrap();
    }
}

fn start_audio(core: &mut System<Pcfx>) {
    write_io(core, 0, &[(0x12a, 63), (0x12c, 63)]);
    write_io(core, 1, &[(0x600, 1), (0x604, 4), (0x604, 1)]); // Bus selection.
    // PLAY AUDIO(10), 150 sectors from LBA 0. PIO through KING R00 and R01.
    for (clock, byte) in (2..).zip([0x45, 0, 0, 0, 0, 0, 0, 0, 150, 0]) {
        write_io(
            core,
            clock,
            &[
                (0x600, 0),
                (0x604, byte),
                (0x600, 1),
                (0x604, 0x11),
                (0x604, 1),
            ],
        );
        let end = Time::pcfx(clock * PcfxTimebase::CLOCK + 1);
        assert!(matches!(
            core.run_pcfx_with_output(&mut Play, end, &mut ()),
            RunOutcome::Reached(_)
        ));
    }
    write_io(
        core,
        12,
        &[
            (0x600, 1),
            (0x604, 0),
            (0x604, 0x10),
            (0x604, 0),
            (0x604, 0x10),
            (0x604, 0),
        ],
    ); // Acknowledge status and command-complete message.
}

#[derive(Default)]
struct Trace {
    pc: BTreeSet<u32>,
    instructions: u64,
    entry: Option<u32>,
    entered_payload: bool,
    io: BTreeMap<&'static str, [u64; 2]>,
    signals: BTreeMap<u16, u64>,
    exceptions: BTreeMap<u32, (u64, u32, u32)>,
    open_count: u64,
    open: BTreeMap<(u16, u32), [u64; 2]>,
    nonzero_cdda: u64,
}

fn device(resource: u16, address: u32, write: bool) -> &'static str {
    let chips = ["HuC6261", "VDC-A", "VDC-B", "KING"];
    let port = if resource == debug::IO {
        address & 0x7fff_ffff
    } else {
        match address {
            0..=0x001f_ffff => return "DRAM",
            0x8000_0000..=0x807f_ffff => address & 0x7f_ffff,
            0xa000_0000..=0xafff_ffff if !write => return chips[((address >> 26) & 3) as usize],
            0xb000_0000..=0xbfff_ffff if write => return chips[((address >> 26) & 3) as usize],
            0xe000_0000..=0xe7ff_ffff => return "backup",
            0xe800_0000..=0xe9ff_ffff => return "FX-BMP",
            0xf000_0000..=u32::MAX => return "BIOS",
            _ => return "memory hole",
        }
    };
    if (0x0050_0000..=0x005f_ffff).contains(&port) {
        return "HuC6273";
    }
    match port >> 8 {
        0 => "K-port",
        1 => "SoundBox",
        2 => "Rainbow",
        3..=6 => chips[((port >> 8) - 3) as usize],
        7 => "expansion reset",
        0xc => "system control",
        0xe => "interrupt controller",
        0xf => "timer",
        _ => "I/O hole",
    }
}

impl Observer for Trace {
    type Reason = ();
    const ENABLED: bool = true;

    fn event(&mut self, _: u8, _: &Event) {}

    fn apply(&mut self, resource: u16, event: &Apply) {
        match resource {
            debug::IO | debug::MEMORY => {
                let write = event.class == ApplyClass::Change;
                let lane = usize::from(write);
                self.io
                    .entry(device(resource, event.addr, write))
                    .or_default()[lane] += 1;
                if event.status == CycleStatus::OpenBus {
                    self.open_count += 1;
                    let key = (resource, event.addr);
                    if self.open.len() < OPEN_LIMIT || self.open.contains_key(&key) {
                        self.open.entry(key).or_default()[lane] += 1;
                    }
                }
            }
            debug::CPU_EXCEPTION => {
                let (count, pc, handler) = self.exceptions.entry(event.written).or_default();
                *count += 1;
                *pc = event.addr;
                *handler = event.sampled;
            }
            debug::CDDA_PAIR => {
                *self.signals.entry(resource).or_default() += 1;
                self.nonzero_cdda += u64::from(event.sampled);
            }
            debug::ADPCM_WORDS => {
                *self.signals.entry(resource).or_default() += u64::from(event.sampled);
            }
            _ => *self.signals.entry(resource).or_default() += 1,
        }
    }

    fn probe(&mut self, event: &ProbeEvent, _: bool) -> Flow<()> {
        if let ProbeEvent::Insn { pc, .. } = *event {
            self.instructions += 1;
            self.entered_payload |= Some(pc) == self.entry;
            if self.pc.len() <= LOOP_PCS {
                self.pc.insert(pc);
            }
        }
        Flow::Continue
    }
}

struct Capture {
    rgb: Vec<u8>,
    samples: u64,
    energy: [u128; 2],
    peak: [u16; 2],
    parity: Parity,
}

impl Capture {
    fn new() -> Self {
        Self {
            rgb: Vec::new(),
            samples: 0,
            energy: [0; 2],
            peak: [0; 2],
            parity: Parity::Progressive,
        }
    }

    /// Whether both saw the same picture and sound so far.
    fn same(&self, other: &Self) -> bool {
        self.rgb == other.rgb
            && self.samples == other.samples
            && self.energy == other.energy
            && self.peak == other.peak
    }

    fn begin(&mut self, parity: Parity) {
        self.parity = parity;
        let size = WIDTH * HEIGHT * 3 * if parity == Parity::Progressive { 1 } else { 2 };
        if self.rgb.len() != size {
            self.rgb.resize(size, 0);
            self.rgb.fill(0);
        }
        for (row, pixels) in self
            .rgb
            .as_chunks_mut::<{ WIDTH * 3 }>()
            .0
            .iter_mut()
            .enumerate()
        {
            if parity == Parity::Progressive || (row % 2 == 1) == (parity == Parity::Odd) {
                pixels.fill(0);
            }
        }
    }

    fn dump(&self, path: &Path) {
        fs::create_dir_all(path).unwrap();
        let height = u32::try_from(self.rgb.len() / (WIDTH * 3)).unwrap();
        let output = fs::File::create(path.join("pcfx-final.png")).unwrap();
        let mut png = png::Encoder::new(output, 1024, height);
        png.set_color(png::ColorType::Rgb);
        png.write_header()
            .unwrap()
            .write_image_data(&self.rgb)
            .unwrap();
    }
}

impl FrameSink for Capture {
    fn span(&mut self, span: Span, codes: &[PixelCode]) {
        self.raster_span(span.start, span, codes);
    }

    fn raster_span(&mut self, origin: u64, span: Span, codes: &[PixelCode]) {
        if !(22..262).contains(&span.raster) {
            return;
        }
        let row = usize::from(span.raster - 22);
        let row = match self.parity {
            Parity::Progressive => row,
            Parity::Even => row * 2,
            Parity::Odd => row * 2 + 1,
        };
        let pixels = &mut self.rgb[row * WIDTH * 3..(row + 1) * WIDTH * 3];
        let start = usize::try_from((span.start - origin) / PcfxTimebase::CLOCK).unwrap();
        let hold = usize::try_from(span.period / PcfxTimebase::CLOCK).unwrap();
        for (&code, run) in codes
            .iter()
            .zip(pixels[(start * 3).min(WIDTH * 3)..].chunks_mut(hold * 3))
        {
            let pixel = match PcfxSample::decode(code) {
                Some(PcfxSample::Yuv([y, u, v])) => Yuv::new(y, u, v).to_rgb(),
                _ => [0; 3],
            };
            for dst in run.as_chunks_mut::<3>().0 {
                *dst = pixel;
            }
        }
    }

    fn pcm(&mut self, batch: PcmBatch<'_>) {
        for pair in batch.frames {
            self.samples += 1;
            for (side, sample) in pair.iter().enumerate() {
                let magnitude = sample.unsigned_abs();
                self.peak[side] = self.peak[side].max(magnitude);
                self.energy[side] += u128::from(magnitude).pow(2);
            }
        }
    }
}

#[derive(Eq, PartialEq)]
struct LoopSignature {
    pc: BTreeSet<u32>,
    picture: [u8; 20],
    streaming_progress: [u64; 3],
}

#[derive(Default)]
struct LoopWatch {
    last: Option<LoopSignature>,
    fields: u64,
}

impl LoopWatch {
    fn observe(&mut self, trace: &Trace, picture: [u8; 20]) -> u64 {
        if trace.pc.len() > LOOP_PCS {
            *self = Self::default();
            return 0;
        }
        let current = LoopSignature {
            pc: trace.pc.clone(),
            picture,
            streaming_progress: [
                trace
                    .signals
                    .get(&debug::SCSI_DMA_KRAM)
                    .copied()
                    .unwrap_or_default(),
                trace.nonzero_cdda,
                trace
                    .signals
                    .get(&debug::ADPCM_WORDS)
                    .copied()
                    .unwrap_or_default(),
            ],
        };
        self.fields = if self.last.as_ref() == Some(&current) {
            self.fields + 1
        } else {
            1
        };
        self.last = Some(current);
        self.fields
    }
}

fn boot_board(options: &Options) -> Option<(System<Pcfx>, Option<u32>)> {
    let (discs, board) = disc(options.mode)?;
    let bios = bios(options.mode, board)?;
    let profile = match board {
        PcfxBoard::Console => PcfxProfile::console(&bios, options.fxbmp),
        PcfxBoard::Fxga => PcfxProfile::fxga(&bios, options.fxbmp),
    };
    println!(
        "board={board:?} BIOS={:?} FX-BMP={}",
        profile.bios(),
        profile.fxbmp()
    );
    let boot = if options.mode == Mode::HuExe {
        let Some(paths) = env::var_os("PCFX_HUEXE") else {
            eprintln!("SKIP PC-FXGA: provide an ordered path list via PCFX_HUEXE");
            return None;
        };
        let paths: Vec<_> = env::split_paths(&paths).collect();
        let program = pcfx::load_huexe(&paths).expect("HuEXE upload");
        let entry = program.entry();
        println!("HuEXE images={} entry={entry:08x}", paths.len());
        (
            System::pcfx_power_on_with_program(profile, bios, NonZeroU64::MIN, &program).unwrap(),
            Some(entry),
        )
    } else {
        let entry = (options.mode == Mode::Synthetic).then_some(LOAD);
        (
            System::pcfx_power_on_with_discs(profile, bios, NonZeroU64::MIN, discs).unwrap(),
            entry,
        )
    };
    Some(boot)
}

fn connect(core: &mut System<Pcfx>, mode: Mode) {
    core.submit_pcfx(
        Time::pcfx(0),
        PcfxHostEvent::Device {
            port: 0,
            device: PcfxPortDevice::Pad,
        },
    )
    .unwrap();
    if mode == Mode::Audio {
        start_audio(core);
    }
}

/// Neither run asks for a stop, so only the type of the reason differs.
fn plain<R: std::fmt::Debug>(outcome: RunOutcome<R>) -> RunOutcome<()> {
    match outcome {
        RunOutcome::Reached(cut) => RunOutcome::Reached(cut),
        other => panic!("PC-FX run stopped: {other:?}"),
    }
}

fn state(core: &System<Pcfx>) -> Vec<u8> {
    let mut tools = core.pcfx_file_tools().unwrap();
    let mut image = vec![0; tools.bound];
    let len = core.pcfx_save_file(&mut image, &mut tools).unwrap();
    image.truncate(len);
    image
}

#[test]
#[ignore = "maintainer PC-FX media acceptance probe"]
fn pcfx_acceptance() {
    let options = Options::read();
    let Some((mut core, entry)) = boot_board(&options) else {
        return;
    };
    connect(&mut core, options.mode);
    let mut exec = Inspect::trace(
        Trace {
            entry,
            ..Trace::default()
        },
        TableKind::Exact,
    );
    let mut capture = Capture::new();
    let mut twin = (options.run == Run::Compare).then(|| {
        let (mut twin, _) = boot_board(&options).expect("second board");
        connect(&mut twin, options.mode);
        (twin, Capture::new())
    });
    let started = std::time::Instant::now();
    let mut fields = 0;
    let mut picture = [0; 20];
    let mut watchdog = LoopWatch::default();
    let mut fault = None;
    let mut reason = "field budget reached";
    for frame in 0..options.frames {
        if let Some(&buttons) = options.pad.get(&frame) {
            core.submit_pcfx(core.cut(), PcfxHostEvent::Pad { port: 0, buttons })
                .unwrap();
            watchdog = LoopWatch::default();
        }
        let field = core.pcfx_field();
        capture.begin(field.parity());
        exec.obs.pc.clear();
        let outcome = if options.run == Run::Play {
            plain(core.run_pcfx_field(&mut Play, field, &mut capture))
        } else {
            core.run_pcfx_field(&mut exec, field, &mut capture)
        };
        if let Some((twin, other)) = &mut twin {
            if let Some(&buttons) = options.pad.get(&frame) {
                twin.submit_pcfx(twin.cut(), PcfxHostEvent::Pad { port: 0, buttons })
                    .unwrap();
            }
            other.begin(field.parity());
            let fast = plain(twin.run_pcfx_field(&mut Play, twin.pcfx_field(), other));
            assert_eq!(fast, outcome, "outcome of field {frame}");
            let states = [state(twin), state(&core)];
            if states[0] != states[1] {
                if let Some(directory) = &options.dump {
                    for (name, bytes) in ["play", "observed"].iter().zip(&states) {
                        fs::write(directory.join(format!("{name}.state")), bytes).unwrap();
                    }
                }
                panic!("state after field {frame}");
            }
            assert!(other.same(&capture), "output of field {frame}");
        }
        picture = Sha1::digest(&capture.rgb).into();
        if !matches!(outcome, RunOutcome::Reached(_)) {
            fault = Some(outcome);
            reason = "run fault";
            break;
        }
        fields += 1;
        if options.mode == Mode::Synthetic && exec.obs.entered_payload && mailbox(&core) == PASS {
            reason = "synthetic payload executed from DRAM";
            break;
        }
        let allow_stop = options.mode != Mode::Audio
            && options.stall != 0
            && options
                .pad
                .last_key_value()
                .is_none_or(|(&last, _)| frame >= last);
        if allow_stop && watchdog.observe(&exec.obs, picture) >= options.stall {
            reason = "unchanged small PC loop or halted CPU";
            break;
        }
    }
    println!(
        "host time per field={:?}",
        started.elapsed() / u32::try_from(fields.max(1)).unwrap()
    );
    report(&core, &exec.obs, &capture, fields, reason, picture);
    if let Some(directory) = options.dump {
        capture.dump(&directory);
    }
    assert!(fault.is_none(), "PC-FX probe stopped: {fault:?}");
    judge(options.mode, &core, &exec.obs, &capture);
}

/// What each mode must have shown by the end of its run.
fn judge(mode: Mode, core: &System<Pcfx>, trace: &Trace, capture: &Capture) {
    match mode {
        Mode::Audio => {
            assert!(trace.nonzero_cdda > 0, "the drive emitted no audible pairs");
            assert!(
                capture.peak.iter().all(|&peak| peak > 0),
                "the stereo mixer emitted silence"
            );
        }
        Mode::Synthetic => {
            assert!(
                trace.entered_payload,
                "the BIOS did not enter the disc program"
            );
            assert_eq!(
                mailbox(core),
                PASS,
                "the disc program did not write the DRAM mailbox"
            );
        }
        Mode::HuExe => assert!(
            trace.entered_payload,
            "the V810 did not execute the HuEXE entry"
        ),
        Mode::Menu | Mode::Disc | Mode::FxgaDisc => {}
    }
}

fn mailbox(core: &System<Pcfx>) -> u16 {
    u16::from_le_bytes(core.pcfx_dram()[MAILBOX..MAILBOX + 2].try_into().unwrap())
}

fn report(
    core: &System<Pcfx>,
    trace: &Trace,
    capture: &Capture,
    fields: u64,
    reason: &str,
    picture: [u8; 20],
) {
    println!(
        "fields={fields} stop={reason} ticks={} PC={:08x} CPU={:?} instructions={} loop_pcs={:08x?}",
        core.cut().edge,
        core.pcfx_v810().pc(),
        core.pcfx_v810().halt(),
        trace.instructions,
        trace.pc
    );
    let rgb_sha1 = picture.map(|byte| format!("{byte:02x}")).join("");
    let rms = capture.energy.map(|energy| {
        let hundredths = (energy * 10_000 / u128::from(capture.samples.max(1))).isqrt();
        format!("{}.{:02}", hundredths / 100, hundredths % 100)
    });
    println!(
        "RGB24 SHA-1={rgb_sha1} PCM pairs={} peak={:?} RMS=[{}, {}]",
        capture.samples, capture.peak, rms[0], rms[1],
    );
    println!("device CPU beats [reads, writes]={:?}", trace.io);
    let signals = [
        ("IRQ transitions", debug::IRQ_LINES),
        ("field wraps", debug::FIELD_WRAP),
        ("video timing", debug::VIDEO_TIMING),
        ("SCSI DMA low ACK", debug::SCSI_DMA_ACK_LOW),
        ("SCSI DMA high ACK", debug::SCSI_DMA_ACK_HIGH),
        ("SCSI DMA KRAM words", debug::SCSI_DMA_KRAM),
        ("ADPCM words", debug::ADPCM_WORDS),
        ("CD-DA pairs and mutes", debug::CDDA_PAIR),
    ];
    for (label, resource) in signals {
        println!(
            "{label}={}",
            trace.signals.get(&resource).copied().unwrap_or_default()
        );
    }
    println!("nonzero CD-DA pairs={}", trace.nonzero_cdda);
    for store in PcfxSaveStore::ALL {
        println!(
            "{} write generation={:?}",
            store.name(),
            core.pcfx_backup(store).map(|(_, generation)| generation)
        );
    }
    println!(
        "KING status={:04x} Rainbow phase={:?}",
        core.pcfx_king().status,
        core.pcfx_rainbow().phase
    );
    println!(
        "V810 exceptions code -> (count, last return PC, handler)={:x?}",
        trace.exceptions
    );
    println!(
        "PSW={:08x} interrupt [sources, mask, level 0, level 1]={:04x?}",
        core.pcfx_v810().system_register(5),
        [0xe00, 0xe40, 0xe80, 0xec0].map(|port| core.pcfx_peek(
            PcfxSpace::Io,
            port,
            PcfxWidth::Half
        ))
    );
    for vdc in [PcfxVdc::A, PcfxVdc::B] {
        let chip = core.pcfx_vdc(vdc);
        println!(
            "{vdc:?} registers={:04x?} beam={:?}",
            (0u8..20)
                .map(|index| chip.peek_register(index).unwrap_or(0xffff))
                .collect::<Vec<_>>(),
            chip.beam()
        );
    }
    println!(
        "unmapped beats={} (up to {OPEN_LIMIT} distinct addresses listed)",
        trace.open_count
    );
    for (&(resource, address), &[reads, writes]) in &trace.open {
        let space = if resource == debug::IO {
            "I/O"
        } else {
            "memory"
        };
        println!("  {space} {address:08x} reads={reads} writes={writes}");
    }
}
