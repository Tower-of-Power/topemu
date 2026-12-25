// SPDX-License-Identifier: MPL-2.0
//! Runs the PlayStation without a window and writes what it shows.
//!
//! `psx_boot FIRMWARE FIELDS OUT_DIR [--disc IMAGE] [--every N] [--trace]
//! [--press FIELD:MASK]...`
//!
//! The pictures are PPM files, and the video memory at the end is one more.
//! With `--trace` the machine runs without the session, prints what the program
//! writes to the firmware's console, and counts the hot addresses.

use std::{
    collections::{BTreeMap, VecDeque},
    error::Error,
    fs,
    path::Path,
};

use top_content::{ImportOptions, StreamOptions, identify_disc, playstation_lead_in, stream_disc};
use top_core::psx::Device;
use top_core::psx::{DiscSet, Machine};
use top_host_api::{
    AudioSink, CoreSession, DeviceInput, DevicePath, Effect, EffectSink, ExecutionPhase,
    FrameOutputs, FrameRef, HostEvent, HostEventKind, PcmBatch, RunControl, VideoOut,
};
use top_runtime::launch::psx::{ConsoleRegion, resolve_firmware};
use top_session::PsxSession;

const RUN: RunControl = RunControl {
    video: true,
    audio: true,
    audio_never_needed: false,
    phase: ExecutionPhase::Retained,
};

type Result<T> = std::result::Result<T, Box<dyn Error>>;

fn ppm(path: &Path, width: usize, height: usize, rgb: &[u8]) -> Result<()> {
    let mut bytes = format!("P6 {width} {height} 255\n").into_bytes();
    bytes.extend_from_slice(rgb);
    Ok(fs::write(path, bytes)?)
}

/// The loudest sample of a field.
struct Peak(u16);

impl AudioSink for Peak {
    fn push(&mut self, batch: PcmBatch<'_>) {
        let loudest = batch.frames.iter().flatten().map(|s| s.unsigned_abs());
        self.0 = loudest.fold(self.0, u16::max);
    }
}

struct NoEffects;

impl EffectSink for NoEffects {
    fn stage(&mut self, _: Effect) {}
}

fn vram(machine: &Machine, path: &Path) -> Result<()> {
    let five = |v: u16| ((v & 31) << 3) as u8;
    let memory = machine.board().video_memory();
    let rgb: Vec<u8> = memory
        .iter()
        .flat_map(|p| [five(p), five(p >> 5), five(p >> 10)])
        .collect();
    ppm(path, 1024, 512, &rgb)
}

fn colours(frame: &FrameRef<'_>) -> Vec<u8> {
    frame
        .pixels
        .chunks_exact(4)
        .flat_map(|p| [p[2], p[1], p[0]])
        .collect()
}

fn main() -> Result<()> {
    let mut args = std::env::args().skip(1);
    let mut next = || args.next().ok_or("FIRMWARE FIELDS OUT_DIR");
    let (firmware, fields, out) = (next()?, next()?.parse::<u64>()?, next()?);
    let out = Path::new(&out);
    let (mut disc, mut every, mut trace, mut presses) = (None, 60, false, BTreeMap::new());
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--disc" => disc = args.next(),
            "--every" => every = args.next().ok_or("--every N")?.parse()?,
            "--trace" => trace = true,
            "--press" => {
                let value = args.next().ok_or("--press FIELD:MASK")?;
                let (field, mask) = value.split_once(':').ok_or("--press FIELD:MASK")?;
                presses.insert(field.parse::<u64>()?, u32::from_str_radix(mask, 16)?);
            }
            other => return Err(other.to_owned().into()),
        }
    }
    let firmware = [
        ConsoleRegion::NorthAmerica,
        ConsoleRegion::Japan,
        ConsoleRegion::Europe,
    ]
    .into_iter()
    .find_map(|region| resolve_firmware(region, Some(Path::new(&firmware)), Path::new("")).ok())
    .ok_or("unknown firmware")?;
    let profile = firmware.profile;
    println!("firmware {} {profile:?}", firmware.version);
    let firmware: Box<[u8]> = firmware.bytes[..].into();
    let discs = match disc {
        None => DiscSet::default(),
        Some(path) => {
            let disc = stream_disc(
                Path::new(&path),
                &ImportOptions::new(),
                &StreamOptions::default(),
            )?;
            let evidence = identify_disc(Some(&disc))?;
            println!("{:?} {:?}", evidence.identification, evidence.diagnostics);
            let lead_in = playstation_lead_in(disc.toc())?;
            println!("{lead_in:?}");
            DiscSet::new([disc.toc().clone().with_lead_in(lead_in)].into()).ok_or("disc set")?
        }
    };
    if trace {
        return traced(Machine::new(profile, firmware, discs)?, fields, out);
    }
    let mut session = PsxSession::boot(
        profile,
        firmware,
        discs,
        [None, None],
        1.try_into().unwrap(),
    )
    .map_err(|error| format!("{error:?}"))?;
    let mut last = Vec::new();
    for field in 0..fields {
        if let Some(&mask) = presses.get(&field) {
            press(&mut session, mask)?;
        }
        let mut audio = Peak(0);
        let mut outputs = FrameOutputs {
            video: VideoOut::None,
            audio: &mut audio,
            effects: &mut NoEffects,
        };
        let outcome = session.run_frame(RUN, &mut outputs);
        let video = outputs.video;
        let shown = match &video {
            VideoOut::Software(frame) => {
                Some((frame.width as usize, frame.height as usize, colours(frame)))
            }
            _ => None,
        };
        let peak = audio.0;
        let outcome = format!("{outcome:?}");
        if field % every == every - 1 || field + 1 == fields || outcome != "FrameDone" {
            let machine = session.system().machine();
            let sum: u64 = shown
                .iter()
                .flat_map(|(_, _, rgb)| rgb.iter())
                .map(|&b| u64::from(b))
                .sum();
            println!(
                "field {field} {outcome} pc {:08x} clock {} light {sum} sound {peak}",
                machine.cpu().pc(),
                machine.board().clock(),
            );
            if let Some((width, height, rgb)) = shown
                && rgb != last
            {
                ppm(&out.join(format!("f{field:05}.ppm")), width, height, &rgb)?;
                last = rgb;
            }
        }
        if outcome != "FrameDone" {
            break;
        }
    }
    vram(session.system().machine(), &out.join("vram.ppm"))
}

fn press(session: &mut PsxSession, mask: u32) -> Result<()> {
    let kind = HostEventKind::Device {
        path: DevicePath::port(0),
        input: DeviceInput {
            actions: mask,
            ..DeviceInput::default()
        },
    };
    session
        .push_event(HostEvent { at: None, kind })
        .map_err(|error| format!("{error:?}").into())
}

/// Runs the bare machine and prints calls of the firmware's `putchar`.
fn traced(mut machine: Machine, fields: u64, out: &Path) -> Result<()> {
    let end = fields * 33_868_800 / 60;
    let mut hot: BTreeMap<u32, u64> = BTreeMap::new();
    let mut line = String::new();
    let mut calls: BTreeMap<(u32, u32), u64> = BTreeMap::new();
    let mut faults: BTreeMap<String, u64> = BTreeMap::new();
    let mut count = 0_u64;
    let mut nodes = VecDeque::new();
    while machine.board().clock() < end {
        let step = match machine.step() {
            Ok(step) => step,
            Err(halt) => {
                println!("halt: {halt}");
                break;
            }
        };
        count += 1;
        let channel = machine.board().dma().channel(Device::Gpu);
        let place = (channel.madr(), channel.chcr());
        if nodes.back().is_none_or(|&(_, last, _)| last != place) {
            let ram = machine.board().ram();
            let at = (place.0 & 0x1f_fffc) as usize;
            let words = (0..16)
                .filter_map(|i| ram.get(at + i * 4..at + i * 4 + 4))
                .map(|b| u32::from_le_bytes(b.try_into().unwrap()))
                .collect::<Vec<_>>();
            nodes.push_back((machine.board().clock(), place, words));
            if nodes.len() > 40 {
                nodes.pop_front();
            }
        }
        if count % 64 == 0 {
            *hot.entry(step.pc & !0x3f).or_default() += 1;
        }
        if let Some(exception) = step.exception {
            let name = format!("{exception:?}");
            let seen = faults.entry(name.chars().take(60).collect()).or_default();
            *seen += 1;
            if *seen < 4 {
                println!(
                    "[{}] {:08x} {exception:?}",
                    machine.board().clock(),
                    step.pc
                );
            }
        }
        let entry = step.pc & 0x1fff_ffff;
        if matches!(entry, 0xa0 | 0xb0 | 0xc0) {
            let registers = machine.cpu().registers();
            let call = registers[9] & 0xff;
            let args = [registers[4], registers[5], registers[6]];
            if matches!((entry, call), (0xa0, 0x3c) | (0xb0, 0x3d)) {
                match char::from(args[0] as u8) {
                    '\n' => println!(
                        "[{}] tty: {}",
                        machine.board().clock(),
                        std::mem::take(&mut line)
                    ),
                    c => line.push(c),
                }
            }
            let seen = calls.entry((entry, call)).or_default();
            *seen += 1;
            if *seen < 3 {
                println!(
                    "[{}] call {entry:x}:{call:02x} {:08x} {:08x} {:08x} from {:08x}",
                    machine.board().clock(),
                    args[0],
                    args[1],
                    args[2],
                    registers[31]
                );
            }
        }
    }
    for (clock, (madr, chcr), words) in &nodes {
        print!("[{clock}] list {madr:06x} {chcr:08x}:");
        for word in words {
            print!(" {word:08x}");
        }
        println!();
    }
    let gpu = machine.board().gpu();
    println!("status {:08x} {:#?}", gpu.read_status(), gpu.state());
    println!(
        "tty: {line}\npc {:08x} after {count} steps",
        machine.cpu().pc()
    );
    let mut hot: Vec<_> = hot.into_iter().collect();
    hot.sort_by_key(|&(_, n)| std::cmp::Reverse(n));
    for (pc, n) in hot.iter().take(16) {
        println!("hot {pc:08x} {n}");
    }
    for ((entry, call), n) in calls {
        print!("{entry:x}:{call:02x}x{n} ");
    }
    println!("\n{faults:?}");
    vram(&machine, &out.join("vram.ppm"))
}
