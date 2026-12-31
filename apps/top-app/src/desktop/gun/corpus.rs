// SPDX-License-Identifier: MPL-2.0
//! Owner-image compatibility checks through the production desktop sampler and
//! SDL field buffer. Software observations, not physical Justifier measurements.
use std::{num::NonZeroU64, path::PathBuf};

use sha2::{Digest, Sha256};
use top_core::{
    Accessory, Attachment, Board, GunInput, InputEvent, MasterSlot, Md, MdMachine, Play, PortId,
    RunOutcome, Slot, System, Time, buttons,
};
use top_gfx::{Rect, Rotation};
use top_host_api::GunGeometry;
use top_platform_sdl::SdlInput;
use top_runtime::input::InputProvider;
use top_ui::{Modifiers, PointerButton, UiBridge, UiEvent, UiInput};

use super::{PointerState, sample};

const FIELD: u64 = 3420 * 262 * 3;
const LE1: &str = "7ac1a9deb0d95cc2cffb0f7a47ddd831d4c3cc8f7013969a27665271bd2e9e0d";
const LE2: &str = "aab816a2f433713eb4fc5377ae265341bd2c72bef9bc7fc41026425944a70ad3";

#[derive(Default)]
struct DesktopInput {
    bridge: UiBridge,
    pointer: PointerState,
    reader: SdlInput,
}
impl DesktopInput {
    fn field(&mut self, field: u64, events: Vec<UiEvent>) -> GunInput {
        let mut frame = self.bridge.run(
            UiInput {
                size: [900, 600],
                scale: 2.,
                time: f64::from(u32::try_from(field).unwrap()) / 60.,
                focused: true,
            },
            events,
            |ui| {
                let (aim, _) = sample(
                    ui,
                    Some("justifier"),
                    Some((
                        Rect {
                            x: 100,
                            y: 80,
                            width: 640,
                            height: 480,
                        },
                        Rotation::R0,
                        GunGeometry {
                            source: [256, 224],
                            active: [0, 0, 256, 224],
                            beam: [256, 224],
                        },
                    )),
                    Some(Rect {
                        x: 0,
                        y: 60,
                        width: 900,
                        height: 500,
                    }),
                    true,
                    &mut self.pointer,
                    false,
                    [true; 2],
                    false,
                );
                self.reader.set_gun(aim);
            },
        );
        frame.textures.clear();
        let input = self.reader.gun().unwrap();
        GunInput {
            x: input.x,
            y: input.y,
            offscreen: input.offscreen,
            buttons: input.buttons,
        }
    }
}

fn click(offscreen: bool, pressed: bool) -> UiEvent {
    // UiBridge accepts physical pixels and converts them to egui points.
    UiEvent::PointerButton {
        pos: if offscreen { [80., 320.] } else { [420., 320.] },
        button: PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    }
}
fn key(pressed: bool) -> UiEvent {
    UiEvent::Key {
        key: top_ui::Key::Enter,
        physical_key: Some(top_ui::Key::Enter),
        pressed,
        repeat: false,
        modifiers: Modifiers::NONE,
    }
}
fn step(md: &mut System<Md>, slot: &mut Slot<MdMachine>, field: u64, gun: GunInput, pad: u16) {
    let at = Time::md(field * FIELD + 2);
    md.submit_input(
        at,
        PortId::Two,
        InputEvent::Gun {
            secondary: false,
            input: gun,
        },
    )
    .unwrap();
    md.submit_input(at, PortId::One, InputEvent::Pad(pad))
        .unwrap();
    let cut = Time::md((field + 1) * FIELD);
    assert_eq!(md.run_until(&mut Play, cut, slot), RunOutcome::Reached(cut));
}
fn read(md: &System<Md>, addr: u32, len: u32) -> u32 {
    (addr..addr + len).fold(0, |value, addr| {
        value << 8 | u32::from(md.debug_byte(MasterSlot::M68000, addr).unwrap())
    })
}
fn image(hash: &str) -> Vec<u8> {
    let root = PathBuf::from(std::env::var_os("TOP_CORPUS_DIR").expect("TOP_CORPUS_DIR"));
    let rom = std::fs::read(root.join("games/sha256").join(format!("{hash}.md")))
        .expect("owner-supplied hash-addressed image");
    assert_eq!(format!("{:x}", Sha256::digest(&rom)), hash);
    rom
}

// and le2-justifier-probe.md. No game code or assets are included here.
#[allow(clippy::too_many_lines)] // One shared setup/checkpoint and 32-case gameplay replay.
fn matrix(le2: bool) {
    let mut md: System<Md> = System::power_on(
        Board::EARLY_NTSC,
        image(if le2 { LE2 } else { LE1 }).into(),
        Box::new([]),
        NonZeroU64::MIN,
    )
    .unwrap();
    for (port, accessory) in [
        (PortId::One, Accessory::Pad3),
        (PortId::Two, Accessory::Justifier),
    ] {
        md.submit_input(
            Time::md(1),
            port,
            InputEvent::Attach(Attachment::single(accessory, 0)),
        )
        .unwrap();
    }
    let mut recovery = md.slot();
    let checkpoint = if le2 { 2052 } else { 4490 };
    let mut input = DesktopInput::default();
    for field in 0..checkpoint {
        let mut events = Vec::new();
        for start in if le2 {
            &[120, 160, 200][..]
        } else {
            &[120, 160, 200, 3600, 3800][..]
        } {
            if field == *start {
                events.push(key(true));
            }
            if field == start + 5 {
                events.push(key(false));
            }
        }
        for start in if le2 { &[2018][..] } else { &[4300, 4400][..] } {
            if field == *start {
                events.push(click(false, true));
            }
            if field == start + 5 {
                events.push(click(false, false));
            }
        }
        let pad = if le2 {
            if [800, 1000, 1200]
                .into_iter()
                .any(|start| (start..start + 5).contains(&field))
            {
                buttons::START
            } else {
                0
            }
        } else if (3700..3705).contains(&field) {
            buttons::START
        } else if (3900..3905).contains(&field) {
            buttons::A
        } else {
            0
        };
        let gun = input.field(field, events);
        step(&mut md, &mut recovery, field, gun, pad);
    }
    let ammo = if le2 { 0xff_b0be } else { 0xff_a0ae };
    assert_eq!(read(&md, ammo, 2), 5, "active gameplay checkpoint");
    if le2 {
        assert_eq!(read(&md, 0xff_b1b0, 2), 1, "setup shot was accepted");
    }
    let mut saved = md.slot();
    md.save(&mut saved).unwrap();
    let first = if le2 { 2060 } else { 4500 };
    for start in [first, first + 1] {
        for hold in [1, 3, 6, 15] {
            for offscreen in [false, true] {
                for gone in [false, true] {
                    md.load(&mut saved).unwrap();
                    let mut input = DesktopInput::default();
                    for field in checkpoint..first + 34 {
                        let mut events = Vec::new();
                        if field == start {
                            events.push(click(offscreen, true));
                        }
                        if field == start + hold {
                            events.push(click(offscreen, false));
                        }
                        if gone {
                            events.push(UiEvent::PointerGone);
                        }
                        let gun = input.field(field, events);
                        if field == start {
                            assert_eq!(gun.buttons, 1);
                            assert_eq!(gun.offscreen, offscreen);
                            if !offscreen {
                                assert_eq!((gun.x, gun.y), (128, 112));
                            }
                        }
                        step(&mut md, &mut recovery, field, gun, 0);
                    }
                    let expected = if offscreen { 6 } else { 4 };
                    assert_eq!(
                        read(&md, ammo, 2),
                        expected,
                        "LE2={le2} start={start} hold={hold} offscreen={offscreen} gone={gone}"
                    );
                    if le2 {
                        assert_eq!(read(&md, 0xff_b1b0, 2), if offscreen { 1 } else { 2 });
                    } else {
                        assert_eq!(read(&md, 0xff_a0a6, 2), expected, "displayed-ammo mirror");
                    }
                }
            }
        }
    }
    println!(
        "{} desktop matrix: 16 on-screen shots 5→4, 16 offscreen reloads 5→6",
        if le2 { "LE2" } else { "LE1" }
    );
}

/// `$TOP_CORPUS_DIR/games/sha256/<hash>.md`, run in release with `--ignored`.
#[test]
#[ignore = "requires owner-supplied LE1 image by SHA-256 outside the repository"]
fn le1_desktop_shot_and_reload_matrix() {
    matrix(false);
}

/// Also checks accepted-shot totals; checkpoint has one round spent so reload
/// must refill it, rather than merely leave an already-full revolver unchanged.
#[test]
#[ignore = "requires owner-supplied LE2 image by SHA-256 outside the repository"]
fn le2_desktop_shot_and_reload_matrix() {
    matrix(true);
}
