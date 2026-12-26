// SPDX-License-Identifier: MPL-2.0
//! Every description and container here is built by the tests.

use alloc::{string::String, vec, vec::Vec};

use super::{
    JLP_FLASH_SECTOR_BYTES, JLP_MAX_FLASH_SECTORS, JlpConfig, JlpMode, MapDescription, MapError,
    RamRange, RomSegment, Width,
    cfg::{self, CfgError},
    image_words,
    rom::{
        BANKED, Banks, HOME_BANKS, Intellicart, NARROW, READ, RomError, WRITE, checksum,
        select_bank,
    },
};

/// A board around a container.
struct Memory {
    windows: Intellicart,
    store: Vec<u16>,
    banks: Banks,
}

impl Memory {
    fn load(file: &[u8]) -> Self {
        let windows = Intellicart::parse(file).unwrap();
        Self {
            store: windows.image().to_vec(),
            windows,
            banks: HOME_BANKS,
        }
    }

    fn read(&self, address: u16) -> Option<u16> {
        let slot = self.windows.read_slot(&self.banks, address)?;
        Some(self.store[usize::from(slot)])
    }

    fn write(&mut self, address: u16, data: u16) {
        select_bank(&mut self.banks, address, data);
        if let Some((slot, mask)) = self.windows.write_slot(&self.banks, address) {
            self.store[usize::from(slot)] = data & mask;
        }
    }
}

#[test]
fn plain_images_are_big_endian_words() {
    let words = image_words(&[0x12, 0x34, 0x00, 0xff]);
    assert_eq!(words.as_deref(), Some(&[0x1234, 0x00ff][..]));
    assert_eq!(image_words(&[1, 2, 3]), None);
}

#[test]
fn a_description_yields_its_map() {
    let text =
        b"; ours\r\n[mapping]\r\n$0000 - $1FFF = $5000\r\n 2000-2fff = F000 page 1 ; paged\n\
        [memattr]\n$D000 - $D3FF = RAM 8\n$9000 - $9FFF = ROM 16\n$8000 - $80FF = WOM 16\n\
        [vars]\nname = \"ours\"\n[disasm]\nanything goes here\n";
    let read = cfg::parse(text).unwrap();
    let run = |image_offset, start, end, page| RomSegment {
        image_offset,
        start,
        end,
        width: Width::Sixteen,
        page,
    };
    assert_eq!(
        read.map.rom,
        [
            run(0, 0x5000, 0x6fff, None),
            run(0x2000, 0xf000, 0xffff, Some(1))
        ]
    );
    assert_eq!(
        read.map.ram,
        [RamRange {
            start: 0xd000,
            end: 0xd3ff,
            width: Width::Eight
        }]
    );
    assert_eq!(read.vars, [(String::from("name"), String::from("ours"))]);
    assert_eq!(read.map.validate(0x3000), Ok(()));
    assert_eq!(read.map.validate(0x2fff), Err(MapError::PastImage));
    assert_eq!(cfg::parse(b"").unwrap().map, MapDescription::default());
}

#[test]
fn malformed_descriptions_are_refused() {
    let malformed = CfgError::Malformed { line: 2 };
    let bad_range = CfgError::BadRange { line: 2 };
    for (text, error) in [
        ("[mapping]\n$0 - $1", malformed),
        ("[mapping]\n$0 = $5000", malformed),
        ("[mapping]\n$0 - $1 =", malformed),
        ("[mapping]\n$0 - +1 = $5000", malformed),
        ("[mapping]\n$0 - $FFFFFFFFF = $5000", malformed),
        ("[mapping]\n$0 - $FFF = $5000 PAGE 10", malformed),
        ("[mapping]\n$0 - $FFF = $5000 PAGE", malformed),
        ("[mapping]\n$2 - $1 = $5000", bad_range),
        ("[mapping]\n$0 - $1 = $FFFF", bad_range),
        ("[mapping]\n$0 - $FFFFFFFF = $5000", bad_range),
        ("[memattr]\n$D000 - $D3FF = RAM", malformed),
        ("[memattr]\n$D000 - $D3FF = RAM 9", malformed),
        ("[memattr]\n$D000 - $D3FF = TAPE 8", malformed),
        ("[memattr]\n$FFFF - $10000 = RAM 8", bad_range),
        ("[vars]\nname", malformed),
        (
            "[preload]\n$0 - $1 = $5000",
            CfgError::Unsupported { line: 2 },
        ),
        (
            "[bankswitch]\n$5000 - $57FF",
            CfgError::Unsupported { line: 2 },
        ),
        ("; ours\n[mapping", malformed),
    ] {
        assert_eq!(cfg::parse(text.as_bytes()), Err(error), "{text}");
    }
    let many = format_lines(cfg::MAX_ENTRIES + 1);
    assert_eq!(cfg::parse(&many), Err(CfgError::TooLarge));
    let long = vec![b' '; cfg::MAX_BYTES + 1];
    assert_eq!(cfg::parse(&long), Err(CfgError::TooLarge));
    // Not text at all.
    assert_eq!(cfg::parse(&[0xff; 64]), Ok(cfg::Cfg::default()));
}

fn format_lines(count: usize) -> Vec<u8> {
    let mut text = b"[mapping]\n".to_vec();
    for _ in 0..count {
        text.extend_from_slice(b"0-1=5000\n");
    }
    text
}

/// One attribute and page range for one 2K range of the address space.
struct Window {
    range: usize,
    attribute: u8,
    pages: (u8, u8),
}

fn container(segments: &[(u8, Vec<u16>)], windows: &[Window]) -> Vec<u8> {
    let count = u8::try_from(segments.len()).unwrap();
    let mut file = vec![0xa8, count, !count];
    let seal = |file: &mut Vec<u8>, from: usize| {
        let sum = checksum(&file[from..]);
        file.extend_from_slice(&sum.to_be_bytes());
    };
    for (first, words) in segments {
        let from = file.len();
        let pages = u8::try_from(words.len() / 256).unwrap();
        file.extend_from_slice(&[*first, first + pages - 1]);
        for word in words {
            file.extend_from_slice(&word.to_be_bytes());
        }
        seal(&mut file, from);
    }
    let from = file.len();
    let mut tables = [0u8; 48];
    for window in windows {
        let pair = window.range / 2;
        let odd = window.range % 2;
        tables[pair] |= window.attribute << (4 * odd);
        tables[16 + 16 * odd + pair] = window.pages.0 << 4 | window.pages.1;
    }
    file.extend_from_slice(&tables);
    seal(&mut file, from);
    file
}

#[test]
fn checksum_matches_the_published_check_value() {
    // CRC-16 with this polynomial and start value over "123456789".
    assert_eq!(checksum(b"123456789"), 0x29b1);
}

#[test]
fn a_container_opens_its_windows() {
    let words: Vec<u16> = (0..512).collect();
    let windows = [
        Window {
            range: 10,
            attribute: READ,
            pages: (0, 0),
        },
        Window {
            range: 27,
            attribute: READ | WRITE | NARROW,
            pages: (2, 3),
        },
        Window {
            range: 30,
            attribute: WRITE,
            pages: (0, 7),
        },
    ];
    let mut memory = Memory::load(&container(&[(0x50, words)], &windows));
    assert_eq!(memory.read(0x50ff), Some(0xff));
    // The second page was loaded but its window is closed.
    assert_eq!(memory.read(0x5100), None);
    memory.write(0x5000, 0x1234);
    assert_eq!(memory.read(0x5000), Some(0));
    memory.write(0xda00, 0x1234);
    assert_eq!(memory.read(0xda00), Some(0x34));
    assert_eq!(memory.read(0xd9ff), None);
    assert_eq!(memory.read(0xdc00), None);
    memory.write(0xf000, 1);
    assert_eq!(memory.read(0xf000), None);
}

#[test]
fn bank_selects_move_a_window_over_the_store() {
    let page = |value: u16| vec![value; 256];
    let banked = |range| Window {
        range,
        attribute: READ | BANKED,
        pages: (0, 7),
    };
    let segments = [
        (0x50, page(1)),
        (0x58, page(2)),
        (0x20, page(3)),
        (0x00, page(4)),
    ];
    let file = container(&segments, &[banked(10), banked(11)]);
    let mut memory = Memory::load(&file);
    assert!(!memory.windows.writable());
    assert_eq!(memory.read(0x5000), Some(1));
    assert_eq!(memory.read(0x5800), Some(2));
    // $45: the range at $5000. Only the low byte counts.
    memory.write(0x0045, 0xab20);
    assert_eq!(memory.read(0x5000), Some(3));
    assert_eq!(memory.read(0x5800), Some(2));
    // $55: the range at $5800, here wrapping past the end of the store.
    memory.write(0x0055, 0x00ff);
    assert_eq!(memory.read(0x5900), Some(4));
}

#[test]
fn damaged_containers_are_refused() {
    let window = Window {
        range: 10,
        attribute: READ,
        pages: (0, 7),
    };
    let good = container(&[(0x50, vec![7; 256])], &[window]);
    assert!(Intellicart::parse(&good).is_ok());
    // Metadata after the tables is not read.
    let mut tagged = good.clone();
    tagged.extend_from_slice(&[1, 2, 3]);
    assert!(Intellicart::parse(&tagged).is_ok());
    // No prefix is accepted and none panics.
    for length in 0..good.len() {
        assert!(Intellicart::parse(&good[..length]).is_err(), "{length}");
    }
    let damaged = |at: usize| {
        let mut file = good.clone();
        file[at] ^= 1;
        Intellicart::parse(&file).unwrap_err()
    };
    assert_eq!(damaged(0), RomError::NotThisFormat);
    assert_eq!(damaged(1), RomError::NotThisFormat);
    assert_eq!(damaged(100), RomError::SegmentChecksum { segment: 0 });
    assert_eq!(damaged(good.len() - 1), RomError::TableChecksum);
    let mut reversed = good.clone();
    reversed[4] = 0x4f;
    assert_eq!(
        Intellicart::parse(&reversed),
        Err(RomError::BadSegment { segment: 0 })
    );
}

#[test]
fn jlp_vars_populate_board_config_and_reject_bad_values() {
    let read = cfg::parse(b"[vars]\njlp = 1\njlp_flash = 10\n").unwrap();
    assert_eq!(
        read.map.features.jlp,
        JlpConfig {
            mode: JlpMode::Enabled,
            flash_sectors: 10,
        }
    );
    assert!(read.map.features.jlp.enabled());
    assert_eq!(read.map.features.jlp.flash_rows(), 80);
    assert_eq!(
        read.map.features.jlp.flash_bytes(),
        10 * JLP_FLASH_SECTOR_BYTES
    );

    // Decimal vs hex prefix in `[vars]`, and `jlp_accel` alias.
    let read = cfg::parse(b"[vars]\njlp_accel = 2\njlp_flash = $10\n").unwrap();
    assert_eq!(
        read.map.features.jlp,
        JlpConfig {
            mode: JlpMode::SwitchableOff,
            flash_sectors: 16,
        }
    );

    // `jlp_flash` and IntyBASIC's `jlpflash` both allocate flash and imply switchable-on JLP.
    let read = cfg::parse(b"[vars]\njlp_flash = 0x04\n").unwrap();
    assert_eq!(
        read.map.features.jlp,
        JlpConfig {
            mode: JlpMode::SwitchableOn,
            flash_sectors: 4,
        }
    );
    let read = cfg::parse(b"[vars]\njlp = 3\njlpflash = 8\n").unwrap();
    assert_eq!(
        read.map.features.jlp,
        JlpConfig {
            mode: JlpMode::SwitchableOn,
            flash_sectors: 8,
        }
    );

    // Explicit `jlp = 0` disables RAM/accel when no flash is requested.
    let read = cfg::parse(b"[vars]\njlp = 0\n").unwrap();
    assert_eq!(read.map.features.jlp, JlpConfig::NONE);
    assert!(!read.map.features.jlp.enabled());

    assert_eq!(
        cfg::parse(b"[vars]\njlp = 4\n"),
        Err(CfgError::Malformed { line: 2 })
    );
    assert_eq!(
        cfg::parse(b"[vars]\njlp = yes\n"),
        Err(CfgError::Malformed { line: 2 })
    );
    assert_eq!(
        cfg::parse(b"[vars]\njlp_flash = 1025\n"),
        Err(CfgError::BadRange { line: 2 })
    );

    let mut invalid = MapDescription::default();
    invalid.features.jlp.flash_sectors = JLP_MAX_FLASH_SECTORS + 1;
    assert_eq!(invalid.validate(0), Err(MapError::BadJlpFlash));
}
