// SPDX-License-Identifier: MPL-2.0
//! Our authored gun diagnostic. Expectations describe the current optical model
//! (single-source, U-0014), not calibrated measurements of a physical gun.
use std::{fs, num::NonZeroU64, path::PathBuf, process::Command};
use top_core::av::{FrameSink, PixelCode, Span};
use top_core::{
    Accessory, Attachment, Board, GunInput, InputEvent, MasterSlot, Md, Play, PortId, RunOutcome,
    System, Time, buttons,
};

struct Scratch(PathBuf);
impl Drop for Scratch {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

fn assemble() -> (Vec<u8>, Scratch) {
    let path = std::env::temp_dir().join(format!("top-gun-test-{}", std::process::id()));
    fs::create_dir(&path).unwrap();
    let scratch = Scratch(path);
    let script = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../testroms/gun/build.sh");
    let output = Command::new("bash")
        .arg(script)
        .arg(&scratch.0)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "assemble authored ROM with pinned m68k-elf Binutils 2.44 (TOP_X32_SDK): {}",
        String::from_utf8_lossy(&output.stderr)
    );
    (
        fs::read(scratch.0.join("light-gun-test.md")).unwrap(),
        scratch,
    )
}

struct Fixture {
    md: System<Md>,
    ticks: u64,
    field: u64,
    secondary: bool,
}
impl Fixture {
    fn new(rom: &[u8], accessory: Accessory, pal: bool) -> Self {
        let board = Board {
            pal,
            ..Board::EARLY_NTSC
        };
        let mut md = System::power_on(board, rom.into(), Box::new([]), NonZeroU64::MIN).unwrap();
        for (port, kind) in [(PortId::One, Accessory::Pad3), (PortId::Two, accessory)] {
            md.submit_input(
                Time::md(1),
                port,
                InputEvent::Attach(Attachment::single(kind, 0)),
            )
            .unwrap();
        }
        let mut fixture = Self {
            md,
            ticks: 3420 * if pal { 313 } else { 262 } * 3,
            field: 0,
            secondary: false,
        };
        fixture.frames(12);
        assert_eq!(
            fixture.read(0, 4),
            0x4755_4e31,
            "PC={:06x}",
            fixture.md.main_debug_pc()
        );
        fixture
    }
    fn read(&self, offset: u32, len: u32) -> u32 {
        (offset..offset + len).fold(0, |value, offset| {
            value << 8
                | u32::from(
                    self.md
                        .debug_byte(MasterSlot::M68000, 0xff_0000 + offset)
                        .unwrap(),
                )
        })
    }
    fn frames(&mut self, count: u64) {
        self.field += count;
        let cut = Time::md(self.field * self.ticks);
        assert_eq!(
            self.md.run_until(&mut Play, cut, &mut self.md.slot()),
            RunOutcome::Reached(cut)
        );
    }
    fn gun(&mut self, x: u16, y: u16, offscreen: bool, buttons: u8) {
        self.md
            .submit_input(
                Time::md(self.field * self.ticks + 1),
                PortId::Two,
                InputEvent::Gun {
                    secondary: self.secondary,
                    input: GunInput {
                        x,
                        y,
                        offscreen,
                        buttons,
                    },
                },
            )
            .unwrap();
    }
    fn pad(&mut self, button: u16) {
        self.md
            .submit_input(
                Time::md(self.field * self.ticks + 1),
                PortId::One,
                InputEvent::Pad(button),
            )
            .unwrap();
        self.frames(2);
        self.md
            .submit_input(
                Time::md(self.field * self.ticks + 1),
                PortId::One,
                InputEvent::Pad(0),
            )
            .unwrap();
        self.frames(2);
    }
    fn big_counter(&self, column: u32, value: u32) {
        for (i, digit) in format!("{value:08X}").bytes().enumerate() {
            let tile = 60 + (u32::from(digit) - 32) * 4;
            let offset = 0x1000 + (16 * 64 + column + u32::try_from(i).unwrap() * 2) * 2;
            assert_eq!(self.read(offset, 2), tile);
            assert_eq!(self.read(offset + 2, 2), tile + 1);
            assert_eq!(self.read(offset + 128, 2), tile + 2);
            assert_eq!(self.read(offset + 130, 2), tile + 3);
        }
    }
    fn text(&self, row: u32, column: u32, len: u32) -> String {
        (column..column + len)
            .map(|column| {
                let tile = self.read(0x1000 + (row * 64 + column) * 2, 2);
                char::from(u8::try_from(tile + 31).unwrap())
            })
            .collect()
    }
}

struct Capture {
    rows: Vec<Vec<u32>>,
    current: Option<usize>,
    origin: u64,
    pending: Vec<u32>,
    active: std::ops::Range<u64>,
}
impl FrameSink for Capture {
    fn span(&mut self, span: Span, codes: &[PixelCode]) {
        let line = usize::from(span.raster);
        if self.current != Some(line) {
            if let Some(previous) = self.current
                && previous < self.rows.len()
                && self.pending.len() == 320
            {
                self.rows[previous].clone_from(&self.pending);
            }
            self.current = Some(line);
            self.origin = span.start;
            self.pending.clear();
        }
        if line >= self.rows.len() {
            return;
        }
        for (i, code) in codes.iter().enumerate() {
            let offset = span.start + i as u64 * u64::from(span.period) - self.origin;
            if self.active.contains(&offset) {
                self.pending.push(code.0);
            }
        }
    }
}

fn capture(f: &mut Fixture) {
    let Some(directory) = std::env::var_os("TOP_GUN_CAPTURE_DIR") else {
        return;
    };
    let (active, height) = f.md.video_active_area();
    let mut image = Capture {
        rows: vec![Vec::new(); usize::from(height)],
        current: None,
        origin: 0,
        pending: Vec::new(),
        active: u64::from(active.start)..u64::from(active.end),
    };
    // Two fields let every active row complete even when the opening cut
    // splits the final active line. Commit rows only at the next line.
    let cut = Time::md((f.field + 2) * f.ticks);
    assert_eq!(
        f.md.run_with_sinks(&mut Play, cut, &mut f.md.slot(), &mut image, &mut ()),
        RunOutcome::Reached(cut)
    );
    f.field += 2;
    let mut ppm = format!("P6\n320 {height}\n255\n").into_bytes();
    for row in &image.rows {
        assert_eq!(row.len(), 320, "complete active H40 row");
        for code in row {
            for shift in [1, 5, 9] {
                ppm.push(u8::try_from((code >> shift & 7) * 255 / 7).unwrap());
            }
        }
    }
    let directory = PathBuf::from(directory);
    fs::create_dir_all(&directory).unwrap();
    let ppm_path = directory.join("shot.ppm");
    fs::write(&ppm_path, ppm).unwrap();
    let script = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../testroms/gun/screenshot.py");
    assert!(
        Command::new("python3")
            .arg(script)
            .arg(&ppm_path)
            .status()
            .unwrap()
            .success()
    );
    fs::remove_file(ppm_path).unwrap();
}

#[test]
#[allow(clippy::too_many_lines)] // One assembly; exercise the same ROM on both standards and guns.
fn authored_gun_rom_counts_edges_latches_and_offscreen_reload() {
    let (rom, _scratch) = assemble();
    for offset in [0x120, 0x150] {
        assert_eq!(
            &rom[offset..offset + 48],
            format!("{:<48}", "LIGHT GUN TEST").as_bytes()
        );
    }
    for pal in [false, true] {
        for accessory in [Accessory::Justifier, Accessory::Menacer] {
            let mut f = Fixture::new(&rom, accessory, pal);
            let trigger = if accessory == Accessory::Menacer {
                2
            } else {
                1
            };
            assert_eq!(f.read(28, 1), u32::from(accessory == Accessory::Justifier));
            for (row, column, expected) in [
                (1, 10, "LIGHT GUN TEST"),
                (3, 2, "PAD1  START MODE   A LATCH M3"),
                (5, 2, "MODE  "),
                (7, 2, "PORT 2 TH1"),
                (7, 17, "TH0"),
                (7, 25, "DATA "),
                (10, 2, "TRG"),
                (12, 8, "PULSE"),
                (13, 22, "NOW  "),
                (15, 2, "SHOTS"),
                (15, 22, "RELOADS"),
                (19, 2, "AIM  X"),
                (22, 2, "FRAME "),
                (22, 19, "EVENT "),
                (24, 2, "LAST 8 SHOTS TRAIL"),
                (25, 2, "UNCALIBRATED HV   U0014"),
                (26, 2, "HEXADECIMAL VALUES"),
                (21, 2, "WAITING FOR SHOT"),
            ] {
                assert_eq!(
                    f.text(row, column, expected.len().try_into().unwrap()),
                    expected
                );
            }
            // Aim without firing must produce position evidence, never a shot.
            f.gun(128, 112, false, 0);
            f.frames(3);
            assert_eq!(f.read(8, 4), 0);
            assert_eq!(f.read(30, 1), 1, "pulse: {accessory:?} PAL={pal}");
            assert_eq!(f.read(20, 2), 0x704d);
            assert_eq!(f.read(22, 2), 0x704d);
            assert_eq!(f.text(13, 6, 4), "704D");
            assert_eq!(f.text(13, 16, 4), "704D");
            // Held trigger counts exactly once, with the position latched by the VDP.
            f.gun(128, 112, false, trigger);
            f.frames(4);
            assert_eq!(f.read(8, 4), 1);
            assert_eq!(f.read(12, 4), 0);
            f.big_counter(2, 1);
            f.big_counter(22, 0);
            assert_eq!(f.read(24, 2), 128);
            assert_eq!(f.read(26, 2), 112);
            assert_eq!(f.read(37, 1), 1);
            assert_eq!(f.text(21, 2, 17), "SHOT AT 0080,0070");
            if !pal && accessory == Accessory::Justifier {
                capture(&mut f);
            }
            f.gun(128, 112, false, 0);
            f.frames(2);
            // Offscreen never reuses the previous valid latch as shot evidence.
            f.gun(0, 0, true, trigger);
            f.frames(15);
            assert_eq!(f.read(8, 4), 1);
            assert_eq!(
                f.read(12, 4),
                1,
                "held off-screen press counts one RELOADS edge"
            );
            f.big_counter(22, 1);
            assert_eq!(f.read(30, 1), 0);
            assert_eq!(f.read(20, 2), 0x704d, "last optical sample retained");
            assert_eq!(f.text(21, 2, 10), "OFF SCREEN");
            f.gun(0, 0, true, 0);
            f.frames(2);
            // A one-field tap, then a released field, is a distinct shot.
            f.gun(80, 50, false, trigger);
            f.frames(1);
            f.gun(80, 50, false, 0);
            f.frames(2);
            assert_eq!(f.read(8, 4), 2);
            assert_eq!(f.read(38, 1), 2);
            assert_eq!(f.read(64, 2), 128);
            assert_eq!(f.read(66, 2), 112);
            assert_eq!(f.read(68, 2), 80);
            assert_eq!(f.read(70, 2), 50);
            assert_eq!(f.read(20, 2), 0x3235);
            // M3 off: external IRQ still arrives, but successive HV reads advance.
            f.pad(buttons::A);
            assert_eq!(f.read(29, 1), 0);
            f.frames(3);
            assert_eq!(f.read(30, 1), 1);
            assert_ne!(f.read(20, 2), f.read(22, 2));
            assert!(f.read(20, 2) & 255 > 0x35);
            assert_eq!(f.read(8, 4), 2);
            f.gun(80, 50, false, if trigger == 2 { 8 } else { 2 });
            f.frames(2);
            assert_eq!(f.read(37, 1), 3);
            assert_eq!(f.text(21, 2, 5), "START");
            assert_eq!(f.read(8, 4), 2);
            assert_eq!(f.read(31, 1), if trigger == 2 { 8 } else { 2 });
            // Return to latched mode and wrap the eight-entry hit trail.
            f.pad(buttons::A);
            for x in 0..7 {
                f.gun(100 + x * 2, 100, false, trigger);
                f.frames(1);
                f.gun(100 + x * 2, 100, false, 0);
                f.frames(1);
            }
            assert_eq!(f.read(8, 4), 9);
            assert_eq!(f.read(38, 1), 8);
            assert_eq!(f.read(39, 1), 1);
            assert_eq!(f.read(64, 2), 112);
            // Selection is exercised with pad input, including a distinct pink aim.
            if accessory == Accessory::Justifier {
                f.pad(buttons::START);
                assert_eq!(f.read(28, 1), 2);
                assert_eq!(f.text(5, 8, 24), "JUSTIFIER PINK          ");
                f.secondary = true;
                f.gun(200, 80, false, 1);
                f.frames(3);
                assert_eq!(f.read(8, 4), 10);
                f.big_counter(2, 10);
                assert_eq!(f.read(20, 2), 0x5071);
                assert_eq!(f.read(24, 2), 200);
                f.pad(buttons::START);
                assert_eq!(f.read(28, 1), 3);
                f.frames(2);
                assert_eq!(f.read(8, 4), 10);
                assert_eq!(f.read(31, 1), 0);
                assert_eq!(f.text(5, 8, 24), "RAW    NO PROTOCOL      ");
                f.pad(buttons::START);
                assert_eq!(f.read(28, 1), 0);
            }
            println!(
                "{accessory:?} PAL={pal}: shots={}, reloads={}, live={:04x}/{:04x}",
                f.read(8, 4),
                f.read(12, 4),
                f.read(20, 2),
                f.read(22, 2)
            );
        }
    }
}
