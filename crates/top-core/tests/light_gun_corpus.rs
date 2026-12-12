// SPDX-License-Identifier: MPL-2.0
//! Optional headless compatibility probe. Only hashes and I/O observations
//! belong here; the owner supplies the image outside the repository.
use std::{collections::BTreeSet, num::NonZeroU64, path::PathBuf};

use sha2::{Digest, Sha256};
use top_core::{
    Accessory, Apply, Attachment, Board, Event, Flow, GunInput, InputEvent, Inspect, Md, Observer,
    PortId, ProbeEvent, Rewind, RunOutcome, System, TableKind, Time,
};

const LETHAL_ENFORCERS: &str = "7ac1a9deb0d95cc2cffb0f7a47ddd831d4c3cc8f7013969a27665271bd2e9e0d";
const FIELD_TICKS: u64 = 3420 * 262 * 3;

#[derive(Clone, Default)]
struct GunTraffic {
    frame: u64,
    control: BTreeSet<u32>,
    commands: BTreeSet<u32>,
    trigger_reads: usize,
    hv: Vec<(u64, u16)>,
    mode: u32,
}

impl Rewind for GunTraffic {
    type Mark = Self;
    fn mark(&mut self) -> Self {
        self.clone()
    }
    fn rewind(&mut self, to: &Self) {
        self.clone_from(to);
    }
}
impl Observer for GunTraffic {
    type Reason = ();
    const ENABLED: bool = true;
    fn event(&mut self, master: u8, event: &Event) {
        let Event::Cycle {
            addr, data, kind, ..
        } = *event
        else {
            return;
        };
        if master != 0 {
            return;
        }
        if kind.is_write() {
            match addr {
                0xa1_000b => {
                    self.control.insert(data);
                }
                0xa1_0005 => {
                    self.commands.insert(data);
                }
                0xc0_0004 if data & 0xff00 == 0x8000 => self.mode = data & 0xff,
                _ => (),
            }
        } else if (300..330).contains(&self.frame) {
            if addr == 0xa1_0005 && data & 3 == 2 {
                self.trigger_reads += 1;
            }
            if addr == 0xc0_0008 {
                self.hv.push((self.frame, u16::try_from(data).unwrap()));
            }
        }
    }
    fn apply(&mut self, _: u16, _: &Apply) {}
    fn probe(&mut self, _: &ProbeEvent, _: bool) -> Flow<()> {
        Flow::Continue
    }
}

fn lethal_enforcers_probe(rom: &[u8], offscreen: bool) -> GunTraffic {
    let mut md: System<Md> =
        System::power_on(Board::EARLY_NTSC, rom.into(), Box::new([]), NonZeroU64::MIN).unwrap();
    md.submit_input(
        Time::md(1),
        PortId::Two,
        InputEvent::Attach(Attachment::single(Accessory::Justifier, 0)),
    )
    .unwrap();
    let mut exec = Inspect::trace(GunTraffic::default(), TableKind::Fast);
    let mut slot = md.slot();
    for frame in 0..360 {
        exec.obs.frame = frame;
        let buttons = if (120..125).contains(&frame)
            || (160..165).contains(&frame)
            || (200..205).contains(&frame)
        {
            2
        } else {
            u8::from((300..330).contains(&frame))
        };
        md.submit_input(
            Time::md(frame * FIELD_TICKS + 2),
            PortId::Two,
            InputEvent::Gun {
                secondary: false,
                input: GunInput {
                    x: 128,
                    y: 112,
                    offscreen,
                    buttons,
                },
            },
        )
        .unwrap();
        let cut = Time::md((frame + 1) * FIELD_TICKS);
        assert_eq!(
            md.run_until(&mut exec, cut, &mut slot),
            RunOutcome::Reached(cut)
        );
    }
    exec.obs
}

/// Place the owner's image at `$TOP_CORPUS_DIR/games/sha256/<hash>.md`.
/// Run with `--release --test light_gun_corpus -- --ignored --nocapture`.
/// This verifies protocol and position delivery, not a visual hit on an enemy.
#[test]
#[ignore = "requires owner-supplied image by SHA-256 outside the repository"]
fn lethal_enforcers_held_trigger_receives_position_only_when_onscreen() {
    let root = PathBuf::from(std::env::var_os("TOP_CORPUS_DIR").expect("TOP_CORPUS_DIR"));
    let rom = std::fs::read(
        root.join("games/sha256")
            .join(format!("{LETHAL_ENFORCERS}.md")),
    )
    .expect("owner-supplied hash-addressed image");
    assert_eq!(format!("{:x}", Sha256::digest(&rom)), LETHAL_ENFORCERS);
    let onscreen = lethal_enforcers_probe(&rom, false);
    let offscreen = lethal_enforcers_probe(&rom, true);
    assert!(onscreen.control.contains(&0xb0));
    for arm in [0x00, 0x10, 0x20, 0x30] {
        assert!(onscreen.commands.contains(&arm));
    }
    assert_eq!(onscreen.trigger_reads, 60);
    assert_eq!(offscreen.trigger_reads, 60);
    // This title leaves M3 clear and reads live HV in its external IRQ handler.
    assert_eq!(onscreen.mode & 2, 0);
    assert_eq!(onscreen.hv.len(), 30, "blue-gun IRQ sample count");
    assert!(onscreen.hv.iter().all(|(_, hv)| hv >> 8 == 113));
    assert!(
        offscreen.hv.is_empty(),
        "offscreen aim produced an optical IRQ"
    );
    println!(
        "on-screen frames/HV: {:04x?}; trigger reads {}",
        onscreen.hv, onscreen.trigger_reads
    );
    println!(
        "offscreen frames/HV: {:?}; trigger reads {}",
        offscreen.hv, offscreen.trigger_reads
    );
}
