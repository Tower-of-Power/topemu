// SPDX-License-Identifier: MPL-2.0
//! Standalone music cartridge differential. See the driver contract.
use std::{
    cell::RefCell,
    num::{NonZeroU32, NonZeroU64},
};
use top_bus::observe::{Destination, Detail, ObservationFact, SLOT_Z80_INT};
use top_core::{
    Apply, Board, CycleKind, Event, Flow, Inspect, Md, Observer, ProbeEvent, Rewind, RunOutcome,
    System, TableKind, Time,
};
use top_music::{
    Effect, Id, Note, RenderProfile, Row, Song, compiler,
    driver::{DAC_TAIL, Tick, Write, timing::MCLK_PER_T},
    format::read_song,
    render::{Options, Renderer},
    rom,
};
use top_sound_rig::{EventLog, MdWrite, Opn2Part, SoundRig, TimedWrite};

#[derive(Default)]
struct Trace {
    strobes: RefCell<Vec<(u64, MdWrite)>>,
    irq: RefCell<Vec<u64>>,
    title: RefCell<Vec<u16>>,
    starts: Vec<u64>,
    done: Vec<u64>,
}

impl Rewind for Trace {
    type Mark = [usize; 5];

    fn mark(&mut self) -> Self::Mark {
        [
            self.strobes.get_mut().len(),
            self.irq.get_mut().len(),
            self.title.get_mut().len(),
            self.starts.len(),
            self.done.len(),
        ]
    }

    fn rewind(&mut self, to: &Self::Mark) {
        self.strobes.get_mut().truncate(to[0]);
        self.irq.get_mut().truncate(to[1]);
        self.title.get_mut().truncate(to[2]);
        self.starts.truncate(to[3]);
        self.done.truncate(to[4]);
    }
}

impl Observer for Trace {
    type Reason = ();
    const ENABLED: bool = true;
    const MD_EVENTS: bool = true;
    const MD_BYTES: bool = false;

    fn md_fact(&self, fact: ObservationFact) {
        let tick = fact.at.edge;
        let write = match fact.context.detail {
            Detail::Ym { port, byte } => {
                let part = if port & 2 == 0 {
                    Opn2Part::A
                } else {
                    Opn2Part::B
                };
                if port & 1 == 0 {
                    MdWrite::Opn2Address { part, reg: byte }
                } else {
                    MdWrite::Opn2Data { part, value: byte }
                }
            }
            Detail::Psg { byte, .. } => MdWrite::PsgWrite { value: byte },
            Detail::Interrupt { to: 1, .. } if fact.slot == SLOT_Z80_INT => {
                self.irq.borrow_mut().push(tick);
                return;
            }
            Detail::Data {
                word,
                command,
                destination: Destination::Vram,
            } if (0xc308..0xc318).contains(&command.address) => {
                self.title.borrow_mut().push(word);
                return;
            }
            _ => return,
        };
        self.strobes.borrow_mut().push((tick, write));
    }

    fn event(&mut self, master: u8, event: &Event) {
        if let Event::Cycle {
            addr,
            effect,
            kind: CycleKind::Write,
            ..
        } = *event
        {
            match (master, addr) {
                (1, 0x1ff0) => self.starts.push(effect),
                (1, 0x1ff1) => self.done.push(effect),
                _ => {}
            }
        }
    }

    fn apply(&mut self, _: u16, _: &Apply) {}

    fn probe(&mut self, _: &ProbeEvent, _: bool) -> Flow<()> {
        Flow::Continue
    }
}

#[test]
fn ntsc_trace_and_pcm() {
    check_region(RenderProfile::Ntsc);
}

#[test]
fn pal_trace_and_pcm() {
    check_region(RenderProfile::Pal);
}

fn check_region(profile: RenderProfile) {
    let groove = read_song(include_str!(
        "../../top-music/tests/fixtures/groove.topsong"
    ))
    .unwrap();
    let dac = read_song(include_str!("../../top-music/tests/fixtures/dac.topsong")).unwrap();
    let dense = dense_song(&dac);
    let plain = plain_banked_song(&groove);
    let mut looping_dac = dac.clone();
    looping_dac.subsongs[0].patterns[0].get_mut(&Id(0)).unwrap()[2].effects[0] = Some(Effect {
        command: 0xb,
        value: 0,
    });
    for (name, mut song) in [
        ("groove", groove),
        ("dac", dac),
        ("dense", dense),
        ("plain-banked", plain),
        ("looping-dac", looping_dac),
    ] {
        song.render_profile = profile;
        compare(name, &song);
    }
}

fn dense_song(template: &Song) -> Song {
    let mut song = template.clone();
    let sub = &mut song.subsongs[0];
    sub.speed = 1;
    for (channel, patterns) in sub.patterns.iter_mut().enumerate() {
        let pattern = patterns.get_mut(&Id(0)).unwrap();
        pattern.truncate(1);
        if channel < 5 || channel == 6 {
            pattern[0] = Row {
                note: Note::Pitch(48 + u8::try_from(channel).unwrap()),
                instrument: Some(Id(if channel < 5 { 1 } else { 2 })),
                ..Row::default()
            };
        }
    }
    // Keep the sample playing across the first 32 KiB bank transition.
    sub.patterns[5]
        .get_mut(&Id(0))
        .unwrap()
        .resize(96, Row::default());
    song
}

fn plain_banked_song(template: &Song) -> Song {
    let mut song = template.clone();
    let sub = &mut song.subsongs[0];
    sub.speed = 1;
    sub.orders.truncate(1);
    for patterns in &mut sub.patterns {
        patterns.retain(|id, _| *id == Id(0));
        *patterns.get_mut(&Id(0)).unwrap() = vec![Row::default()];
    }
    for patterns in &mut sub.patterns[..6] {
        let pattern = patterns.get_mut(&Id(0)).unwrap();
        *pattern = (0..70)
            .map(|row| Row {
                note: Note::Pitch(48 + row % 12),
                instrument: Some(Id(1)),
                ..Row::default()
            })
            .collect();
    }
    // Jump to a nonzero row in bank 1 after the stream has crossed to bank 2.
    sub.patterns[0].get_mut(&Id(0)).unwrap()[69].effects = vec![
        Some(Effect {
            command: 0xb,
            value: 0,
        }),
        Some(Effect {
            command: 0xd,
            value: 50,
        }),
        None,
        None,
    ];
    song
}

fn compare(name: &str, song: &Song) {
    let compiled = compiler::compile(song, 0, compiler::Options::default()).unwrap();
    let dac = compiled.driver.uses_dac();
    let field = song.render_profile.field_mclk() * 3;
    let first_pass = compiled.driver.ticks().len();
    let loop_tick = compiled.driver.loop_tick();
    let passes = if loop_tick.is_some() { 3 } else { 1 };
    if matches!(name, "groove" | "plain-banked" | "looping-dac") {
        assert!(loop_tick.is_some_and(|tick| tick > 0));
    }
    let mut ticks: Vec<_> = (0..first_pass).collect();
    if let Some(start) = loop_tick {
        for _ in 1..passes {
            ticks.extend(start..first_pass);
        }
    }
    let count = ticks.len();
    let end = count as u64 * field;
    let pal = song.render_profile == RenderProfile::Pal;
    let rom = rom::export(song, 0, None).unwrap();
    if name == "plain-banked" {
        assert!(!dac && rom.len() > 0x1_0000, "plain bank switch required");
        let record_end = rom.len() - usize::from(rom.last() == Some(&0));
        let [7, loop_bank, _, _] = rom[record_end - 4..record_end] else {
            panic!("expected a plain loop trailer");
        };
        assert!(usize::from(loop_bank) < (rom.len() - 1) / 0x8000);
    }
    if name == "dense" {
        let Tick::Dac(first) = &compiled.driver.ticks()[0] else {
            panic!("expected DAC slots")
        };
        let peak = first
            .iter()
            .filter(|slot| slot.companion != Write::Idle)
            .count();
        assert_eq!(peak, 173);
        if !pal {
            assert_eq!(peak, compiled.driver.slot_capacity() - DAC_TAIL);
        }
        assert!(rom.len() > 0x1_0000, "fixture must exercise bank switching");
    }

    // PAL deliberately boots directly on the locked TMSS bus. The
    // cartridge itself must unlock it before the title screen's VDP reads.
    let board = Board {
        pal,
        tmss: pal,
        version: u8::from(pal),
        ..Board::EARLY_NTSC
    };
    let mut md =
        System::<Md>::power_on(board, rom.into_boxed_slice(), Box::new([]), NonZeroU64::MIN)
            .unwrap();
    let mut session = Inspect::trace(Trace::default(), TableKind::Exact);
    let cut = Time::md(end + 2 * field);
    assert_eq!(
        md.run_until(&mut session, cut, &mut md.slot()),
        RunOutcome::Reached(cut)
    );
    // TOPSOUND as tile indices. The first eight writes clear the plane.
    assert_eq!(
        &*session.obs.title.borrow(),
        &[0, 0, 0, 0, 0, 0, 0, 0, 20, 15, 16, 19, 15, 21, 14, 4]
    );
    let (captured, max_jitter) = check_trace(
        &session.obs,
        &compiled.events,
        &ticks,
        field,
        dac,
        loop_tick.is_some(),
    );
    let mut pcm = Vec::new();
    SoundRig::new(&captured, pal).render_until(end, |_, frame| pcm.push(frame));
    let editor = Renderer::new(
        song,
        0,
        Options {
            loops: NonZeroU32::new(passes).unwrap(),
            ..Options::default()
        },
    )
    .unwrap()
    .render(None)
    .unwrap();
    let difference = pcm
        .iter()
        .zip(&editor)
        .position(|(actual, expected)| actual != expected);
    let equal = difference.is_none() && pcm.len() == editor.len();
    println!(
        "{name} {} passes={passes} ticks={count} strobes={} jitter={} MCLK PCM equal={equal}",
        if pal { "PAL" } else { "NTSC" },
        captured.as_slice().len() - usize::from(dac),
        max_jitter / 3,
    );
    assert!(editor.iter().any(|frame| *frame != [0; 2]));
    assert!(
        equal,
        "first PCM difference at {difference:?}, lengths {} and {}",
        pcm.len(),
        editor.len()
    );
}

fn check_trace(
    trace: &Trace,
    expected: &EventLog,
    ticks: &[usize],
    field: u64,
    dac: bool,
    looping: bool,
) -> (EventLog, u64) {
    let count = ticks.len();
    let irq = trace.irq.borrow();
    assert!(trace.starts.len() > count, "including the following marker");
    if !looping {
        assert_eq!(trace.starts.len(), count + 1);
        assert_eq!(trace.done.len(), count);
    }
    let epoch = trace.starts[0];
    let stop = trace.starts[count];
    assert_eq!(stop, epoch + count as u64 * field);
    let mut writes = trace.strobes.borrow().clone();
    assert!(writes.windows(2).all(|pair| pair[0].0 <= pair[1].0));
    let epilogue = writes.split_off(writes.partition_point(|(at, _)| *at < stop));
    if !looping {
        assert_eq!(
            epilogue
                .into_iter()
                .map(|(_, write)| write)
                .collect::<Vec<_>>(),
            stop_writes(dac)
        );
    }
    let setup = writes.partition_point(|(at, _)| *at < epoch);
    assert_eq!(setup, usize::from(dac));
    if dac {
        assert_eq!(
            writes[0].1,
            MdWrite::Opn2Address {
                part: Opn2Part::A,
                reg: 0x2a
            }
        );
        writes[0].0 = epoch;
    }
    let mut max_jitter = 0;
    let mut remaining = &writes[setup..];
    let max_halt_tail = (8 + if dac { 48 } else { 49 }) * MCLK_PER_T * 3;
    for (index, (window, &song_tick)) in trace.starts.windows(2).zip(ticks).enumerate() {
        let nominal = song_tick as u64 * field;
        assert_eq!(window[0], epoch + index as u64 * field);
        let next_irq = irq[irq.partition_point(|&at| at < window[1]) - 1];
        assert!(
            trace.done[index] + max_halt_tail < next_irq,
            "tick {index} missed VBlank"
        );
        let (actual, rest) =
            remaining.split_at(remaining.partition_point(|(at, _)| *at < window[1]));
        remaining = rest;
        let scheduled = expected.window(nominal..nominal + field);
        let scheduled = if song_tick == 0 {
            &scheduled[setup..]
        } else {
            scheduled
        };
        assert_eq!(actual.len(), scheduled.len(), "tick {index} strobe count");
        for ((at, write), event) in actual.iter().zip(scheduled) {
            assert_eq!(*write, event.write, "tick {index} at strobe {}", event.seq);
            assert_eq!(*at % 3, 0);
            let jitter = at.abs_diff(window[0] + event.tick - nominal);
            assert!(
                jitter <= if dac { 30 * 3 } else { 45 * 3 },
                "tick {index} jitter {} MCLK at strobe {}",
                jitter / 3,
                event.seq
            );
            max_jitter = max_jitter.max(jitter);
        }
    }
    assert!(remaining.is_empty());
    let log = EventLog::new(
        writes
            .into_iter()
            .enumerate()
            .map(|(seq, (at, write))| TimedWrite {
                tick: at - epoch,
                seq: seq as u64,
                write,
            })
            .collect(),
    )
    .unwrap();
    (log, max_jitter)
}

fn stop_writes(dac: bool) -> Vec<MdWrite> {
    let address = |reg| MdWrite::Opn2Address {
        part: Opn2Part::A,
        reg,
    };
    let data = |value| MdWrite::Opn2Data {
        part: Opn2Part::A,
        value,
    };
    let mut writes: Vec<_> = [0x9f, 0xbf, 0xdf, 0xff]
        .map(|value| MdWrite::PsgWrite { value })
        .into();
    if dac {
        writes.extend([address(0x2b), data(0)]);
    }
    writes.push(address(0x28));
    writes.extend([0, 1, 2, 4, 5, 6].map(data));
    writes
}

#[test]
#[ignore = "assembles the exported example with m68k-elf GNU Binutils"]
fn packaged_host_trace_and_pcm() {
    use std::{fs, path::PathBuf, process::Command};

    let sdk = std::env::var_os("TOP_X32_SDK").map_or_else(
        || {
            PathBuf::from(std::env::var_os("HOME").unwrap_or_default())
                .join(".local/opt/top-x32-binutils-2.44")
        },
        PathBuf::from,
    );
    let bin = sdk.join("bin");
    if ["as", "ld"]
        .iter()
        .any(|tool| !bin.join(format!("m68k-elf-{tool}")).is_file())
    {
        eprintln!(
            "Skipping packaged-host L2: m68k-elf SDK absent in {}",
            bin.display()
        );
        return;
    }
    let scratch = tempfile::TempDir::new().unwrap();
    let song = read_song(include_str!("../../top-music/tests/fixtures/dac.topsong")).unwrap();
    let options = compiler::Options { host_reserve: 3 };
    let compiled = compiler::compile(&song, 0, options).unwrap();
    for (name, bytes) in rom::package::export(&song, 0, None, options).unwrap() {
        fs::write(scratch.path().join(name), bytes).unwrap();
    }
    for (tool, args) in [
        ("as", &["-m68000", "-o", "example.o", "example.s"][..]),
        ("as", &["-m68000", "-o", "topsound.o", "topsound.s"][..]),
        (
            "ld",
            &[
                "-T",
                "example.ld",
                "--oformat=binary",
                "-o",
                "example.bin",
                "example.o",
                "topsound.o",
            ][..],
        ),
    ] {
        let output = Command::new(bin.join(format!("m68k-elf-{tool}")))
            .current_dir(scratch.path())
            .args(args)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
    let board = Board {
        pal: true,
        tmss: true,
        version: 1,
        ..Board::EARLY_NTSC
    };
    let cart = fs::read(scratch.path().join("example.bin"))
        .unwrap()
        .into_boxed_slice();
    let mut md = System::<Md>::power_on(board, cart, Box::new([]), NonZeroU64::MIN).unwrap();
    let mut session = Inspect::trace(Trace::default(), TableKind::Exact);
    let field = song.render_profile.field_mclk() * 3;
    let end = compiled.driver.end_time();
    let cut = Time::md(end + 2 * field);
    assert_eq!(
        md.run_until(&mut session, cut, &mut md.slot()),
        RunOutcome::Reached(cut)
    );
    assert_eq!(
        md.debug_storage_byte(top_core::MasterSlot::M68000, 0xff_0000),
        Ok(1)
    );
    assert_eq!(
        md.debug_storage_byte(top_core::MasterSlot::Z80, 0x1ff2),
        Ok(1)
    );
    // The host initializes and mutes the PSG before releasing the Z80.
    let epoch = session.obs.starts[0];
    session
        .obs
        .strobes
        .borrow_mut()
        .retain(|&(at, write)| at >= epoch || !matches!(write, MdWrite::PsgWrite { .. }));
    let ticks: Vec<_> = (0..compiled.driver.ticks().len()).collect();
    let (captured, jitter) =
        check_trace(&session.obs, &compiled.events, &ticks, field, true, false);
    let render = |log: &EventLog| {
        let mut frames = Vec::new();
        SoundRig::new(log, true).render_until(end, |_, pcm| frames.push(pcm));
        frames
    };
    assert_eq!(render(&captured), render(&compiled.events));
    println!(
        "package DAC PAL passes=1 strobes={} jitter={} MCLK PCM equal=true",
        captured.as_slice().len() - 1,
        jitter / 3
    );
}
