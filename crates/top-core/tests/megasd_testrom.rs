// SPDX-License-Identifier: MPL-2.0
//! Authored ROM integration from `crates/top-cart/src/megasd.rs` (official contract).
//! Timing and range corrections follow its reference-emulator contract
//! (behaviour notes 3 and 7), not hardware measurements.
use std::{fs, num::NonZeroU64, path::PathBuf, process::Command};
use top_cart::megasd::{Config, Track};
use top_core::av::{FrameSink, PixelCode, Span};
use top_core::{Board, MasterSlot, Md, MdOptions, Play, RunOutcome, System, Time};
use top_state::Stateful;
struct Scratch(PathBuf);
impl Drop for Scratch {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}
fn assemble() -> (Vec<u8>, Scratch) {
    let path = std::env::temp_dir().join(format!("top-megasd-test-{}", std::process::id()));
    fs::create_dir(&path).unwrap();
    let scratch = Scratch(path);
    let script = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../testroms/megasd/build.sh");
    let result = Command::new("bash")
        .arg(script)
        .arg(&scratch.0)
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    (fs::read(scratch.0.join("megasd-test.md")).unwrap(), scratch)
}
fn read(md: &System<Md>, address: u32, length: u32) -> u32 {
    (address..address + length).fold(0, |v, a| {
        v << 8 | u32::from(md.debug_byte(MasterSlot::M68000, a).unwrap())
    })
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
            let offset = span.start + i as u64 * span.period - self.origin;
            if self.active.contains(&offset) {
                self.pending.push(code.0);
            }
        }
    }
}
fn assert_screen(md: &System<Md>, capture: &Capture) {
    let font = include_str!("../../../testroms/font.inc");
    let glyphs: Vec<Vec<u8>> = font
        .lines()
        .filter_map(|line| line.trim().strip_prefix("glyph "))
        .map(|line| {
            line.split('|')
                .next()
                .unwrap()
                .trim()
                .split(',')
                .map(|v| v.parse().unwrap())
                .collect()
        })
        .collect();
    let labels = [
        "CLOSED ROM",
        "BYTE UNLOCK REFUSED",
        "WORD UNLOCK",
        "SECOND ID",
        "CLOSE",
        "REOPEN",
        "VERSION NAME",
        "VERSION 1.04",
        "PLAY ONCE",
        "PAUSE STATUS",
        "READY IS STILL PLAYING",
        "SHARED PRESERVED",
        "RANGE PLAYING",
    ];
    for (row, label) in labels.iter().enumerate() {
        for (column, text) in [(2, *label), (29, "PASS")] {
            for (i, ch) in text.bytes().enumerate() {
                let tile = read(
                    md,
                    0xff_1000
                        + ((u32::try_from(row).unwrap() + 3) * 64
                            + column
                            + u32::try_from(i).unwrap())
                            * 2,
                    2,
                );
                assert_eq!(tile, u32::from(ch - 31), "screen mirror {label}");
                // Verify actual rendered glyph pixels, not just the ROM's RAM mirror.
                for y in 0..8 {
                    let bits = if y == 0 {
                        0
                    } else {
                        glyphs[usize::from(ch - 32)][y - 1] << 2
                    };
                    for x in 0..8 {
                        let pixel = capture.rows[(row + 3) * 8 + y][(column as usize + i) * 8 + x];
                        assert_eq!(
                            pixel & 0xeee == 0xeee,
                            bits & (0x80 >> x) != 0,
                            "rendered {label}, glyph {ch}, pixel {x},{y}"
                        );
                    }
                }
            }
        }
    }
}
#[test]
#[allow(clippy::too_many_lines)] // One ROM with matching device, video and File checks on both standards.
fn authored_megasd_rom_ntsc_and_pal() {
    let (rom, _scratch) = assemble();
    for pal in [false, true] {
        let tracks = [Track {
            start_sector: 150,
            length_sectors: 100,
            ..Track::default()
        }];
        let config = Config {
            pack_fingerprint: [42; 32],
            ..Config::default()
        }
        .with_tracks(&tracks);
        let board = Board {
            pal,
            ..Board::EARLY_NTSC
        };
        let options = MdOptions {
            cartridge_board: Some(top_cart::Board {
                megasd: Some(config),
                ..top_cart::Board::linear(top_core::cartridge_ticks_per_ms(pal))
            }),
            ..MdOptions::default()
        };
        let mut md = System::<Md>::load_image(
            board,
            &rom,
            top_cart::Format::Raw,
            Box::new([]),
            &[],
            options,
            NonZeroU64::MIN,
        )
        .unwrap();
        md.install_megasd_tracks(&tracks).unwrap();
        let ticks = 3420 * if pal { 313 } else { 262 } * 3;
        let cut = Time::md(ticks * 12);
        assert_eq!(
            md.run_until(&mut Play, cut, &mut md.slot()),
            RunOutcome::Reached(cut)
        );
        assert_eq!(
            read(&md, 0xff_0000, 4),
            0x4d44_5032,
            "PC {:x}",
            md.main_debug_pc()
        );
        assert_eq!(read(&md, 0xff_0004, 2), 0, "ROM mismatch count");
        let commands = [
            0x1000, 0x1101, 0x1600, 0x1201, 0x1300, 0x1600, 0x1400, 0x155a, 0x1600, 0x1396, 0x1a01,
            0x1b01, 0x1600,
        ];
        assert_eq!(
            read(&md, 0xff_0008, 2),
            u32::try_from(commands.len()).unwrap()
        );
        for (i, word) in commands.iter().enumerate() {
            assert_eq!(
                read(&md, 0xff_0100 + u32::try_from(i).unwrap() * 2, 2),
                *word
            );
        }
        let state = md.megasd_state().unwrap();
        assert_eq!(
            (
                state.source,
                state.track,
                state.start_sector,
                state.end_sector,
                state.loop_sector
            ),
            (2, 0, 150, 240, 160)
        );
        assert!(state.looping && !state.loop_from_cue && state.overlay && !state.pending);
        assert_eq!(
            (state.volume, state.fade_sectors, state.play, state.response),
            (0x5a, 0, 1, 1)
        );
        assert_eq!((state.rejected_busy, state.invalid_requests), (0, 0));
        assert_eq!(state.unsupported, [0; 32]);
        let (active, height) = md.video_active_area();
        let mut capture = Capture {
            rows: vec![vec![]; height as usize],
            current: None,
            origin: 0,
            pending: vec![],
            active: u64::from(active.start)..u64::from(active.end),
        };
        let cut = Time::md(ticks * 14);
        assert_eq!(
            md.run_with_sinks(&mut Play, cut, &mut md.slot(), &mut capture, &mut ()),
            RunOutcome::Reached(cut)
        );
        assert_screen(&md, &capture);
        // File state identity includes ROM plus pack/profile. Verify a live
        // selection round trip into another instance in addition to cart's
        // focused pending-command round trip.
        let mut tools = md.file_tools(0).unwrap();
        let mut file = vec![0; tools.size_bound()];
        let n = md.save_file(&mut file, &mut tools).unwrap();
        file.truncate(n);
        let before = *md.megasd_state().unwrap();
        md.load_file(&file, &mut tools).unwrap();
        assert_eq!(*md.megasd_state().unwrap(), before);
        // A fresh matching machine has the bound identity but no projection.
        // Loading saved intent must not hide that missing attachment.
        let mut fresh = System::<Md>::load_image(
            board,
            &rom,
            top_cart::Format::Raw,
            Box::new([]),
            &[],
            options,
            NonZeroU64::MIN,
        )
        .unwrap();
        assert!(fresh.megasd_state().unwrap().tracks_not_installed);
        let mut fresh_tools = fresh.file_tools(0).unwrap();
        fresh.load_file(&file, &mut fresh_tools).unwrap();
        assert!(fresh.megasd_state().unwrap().tracks_not_installed);
        fresh.install_megasd_tracks(&tracks).unwrap();
        assert_eq!(*fresh.megasd_state().unwrap(), before);
        let mut changed = options;
        changed
            .cartridge_board
            .as_mut()
            .unwrap()
            .megasd
            .as_mut()
            .unwrap()
            .pack_fingerprint[0] ^= 1;
        let mut other = System::<Md>::load_image(
            board,
            &rom,
            top_cart::Format::Raw,
            Box::new([]),
            &[],
            changed,
            NonZeroU64::MIN,
        )
        .unwrap();
        let mut tools = other.file_tools(0).unwrap();
        assert!(
            other.load_file(&file, &mut tools).is_err(),
            "pack identity must bind state"
        );
    }
}
#[test]
fn cartridge_schema_version_is_locked() {
    type Cart = top_cart::Cartridge;
    let rows = [(
        Cart::CHUNK,
        Cart::VERSION,
        top_state::file::layout::<<Cart as Stateful>::Scalars>(),
    )];
    let missing: Vec<_> = rows
        .into_iter()
        .filter(|&(tag, version, digest)| {
            top_state::file::locked_layout(tag, version) != Some(digest)
        })
        .map(|(tag, version, digest)| {
            format!("{:08x} {version} {digest:016x}", u32::from_be_bytes(tag))
        })
        .collect();
    assert!(missing.is_empty(), "missing schema rows: {missing:?}");
}

#[test]
fn cart_v2_and_v3_file_fixtures_migrate_without_enabling_mdplus() {
    // Synthetic reset-state scalar payload, no ROM or memory dump.
    for (version, layout, hex) in [
        (
            2u16,
            0x41cd_8079_5e83_ebffu64,
            include_str!("../../top-cart/tests/fixtures/cart-v2-reset.hex"),
        ),
        (
            3u16,
            0x9cee_fc5d_ac95_15d1u64,
            include_str!("../../top-cart/tests/fixtures/cart-v3-reset.hex"),
        ),
    ] {
        let payload: Vec<u8> = hex
            .trim()
            .as_bytes()
            .chunks_exact(2)
            .map(|pair| u8::from_str_radix(std::str::from_utf8(pair).unwrap(), 16).unwrap())
            .collect();
        let mut md = System::<Md>::power_on(
            Board::EARLY_NTSC,
            vec![0; 1024].into_boxed_slice(),
            Box::new([]),
            NonZeroU64::MIN,
        )
        .unwrap();
        let mut tools = md.file_tools(0).unwrap();
        let mut current = vec![0; tools.size_bound()];
        let n = md.save_file(&mut current, &mut tools).unwrap();
        current.truncate(n);
        // Independently frame the frozen predecessor, per STATE-FILE-FORMAT §2.
        let mut old = current[..22].to_vec();
        let mut offset = 22;
        while offset < current.len() {
            let length =
                u32::from_be_bytes(current[offset + 19..offset + 23].try_into().unwrap()) as usize;
            let end = offset + 23 + length + 8;
            if &current[offset..offset + 4] == b"CART" {
                let start = old.len();
                old.extend_from_slice(&current[offset..offset + 9]);
                old.extend_from_slice(&version.to_be_bytes());
                old.extend_from_slice(&layout.to_be_bytes());
                old.extend_from_slice(&(u32::try_from(payload.len()).unwrap()).to_be_bytes());
                old.extend_from_slice(&payload);
                let sum = top_state::xxh64(0, &old[start..]);
                old.extend_from_slice(&sum.to_be_bytes());
            } else {
                old.extend_from_slice(&current[offset..end]);
            }
            offset = end;
        }
        let report = md.load_file(&old, &mut tools).unwrap();
        assert_eq!(report.compatibility, top_core::Compatibility::Migrated);
        assert!(md.megasd_state().is_none());
    }
}
