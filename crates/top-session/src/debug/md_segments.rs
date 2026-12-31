// SPDX-License-Identifier: MPL-2.0
//! Address space maps of the Mega Drive family for external disassemblers.
//! One map has one processor. It names storage only, never a device port.
//!
//! 1. Default segments are the mapping at the cut. They come from the same
//!    passive decoders as the symbol windows (`md_symbols.rs`), lane by lane,
//!    so banks, save lanes, vector overlays and bus grants need no second
//!    model.
//! 2. An aperture that repeats a store gives one segment. Another aperture
//!    of the same store is a different address and keeps its own.
//! 3. Overlays list the views software can select, whether or not a view is
//!    the live one. Cartridge windows of 512 KiB, the four 32X banks, PRG RAM
//!    banks, Word RAM views, frame buffer pages, the 32 KiB window of the Z80,
//!    and sound RAM while the main CPU holds the Z80 bus. Only a bank wholly described by its number appears: mappers with
//!    outer registers or save banks are represented by the live mapping.
//! 4. The 1M views of Word RAM and byte-lane save RAM do not advance
//!    linearly. Those segments carry the physical offset of every address.
//!    Both addresses of a dot pair name the byte that holds the two pixels.
//! 5. Permission bits describe the storage. A program image is writable only
//!    on a board that can unlock it. Sound RAM and frame buffers never run
//!    code for a CPU other than the Z80.
//!
//! Known unknowns: none of its own. On-chip SH-2 RAM, the overwrite image of
//! the frame buffer, SDRAM mirrors and the Sub CPU's backup RAM have no
//! passive decoder here and stay out of the map.
//!
//! References (model contracts): `crates/top-cart/src/mapper.rs:903-935,
//! 1005-1050`, `crates/top-cart/src/origin.rs:151-172`,
//! `crates/top-mcd/src/word.rs:88-135`, `crates/top-mcd/src/gate.rs:1022-1030`,
//! `crates/top-core/src/x32/debugger.rs:175-251`.

use super::{
    md_evidence::writable_program,
    md_symbols::{CACHE_THROUGH, descriptor, storage},
};
use alloc::{format, string::String, vec, vec::Vec};
use core::ops::Range;
use top_core::{
    S32xCd,
    cartridge::Mapper,
    observe::{MdCartByte as Byte, StoreId, mars, mcd},
    word_view_byte,
};
use top_host_api::{DebugError, MAX_MD_SEGMENTS, MdProbeExt, MdSegment, MdSegments, SourceId};
use top_probe::md::{Board, Processor};

const PAGE: u32 = 0x1000;
const WINDOW: u32 = 0x8_0000;
const BANK_32X: u32 = 0x10_0000;
const FRAME: u32 = 0x2_0000;
const PRG_BANK: u32 = 0x2_0000;
const SOUND_BANK: u32 = 0x8000;
const HOLE: u32 = u32::MAX;
/// Longest linear run inside a nonlinear view: a cell row or one longword.
const SHORT: u32 = 4;

#[derive(Clone, Copy, Debug)]
struct Run {
    store: StoreId,
    address: u32,
    offset: u32,
    len: u32,
}

impl Run {
    fn end(self) -> u32 {
        self.address + self.len
    }

    fn continues(self, next: Self) -> bool {
        self.store == next.store
            && self.end() == next.address
            && self.offset + self.len == next.offset
    }
}

/// Offsets one aperture has already shown.
#[derive(Default)]
struct Seen(Vec<(StoreId, Range<u32>)>);

impl Seen {
    fn has(&self, store: StoreId, offset: u32) -> bool {
        self.0
            .iter()
            .any(|(id, range)| *id == store && range.contains(&offset))
    }

    fn insert(&mut self, run: Run) {
        let (start, end) = (run.offset, run.offset + run.len);
        if let Some((_, last)) = self
            .0
            .last_mut()
            .filter(|(store, last)| *store == run.store && last.start <= start && start <= last.end)
        {
            last.end = last.end.max(end);
        } else {
            self.0.push((run.store, start..end));
        }
    }
}

/// Linear runs of one aperture, without its mirrors.
fn walk(aperture: Range<u32>, lane: &impl Fn(u32) -> Option<(StoreId, u32)>, runs: &mut Vec<Run>) {
    let mut seen = Seen::default();
    for page in aperture.step_by(PAGE as usize) {
        // Save RAM can drive only one of two lanes.
        let ends = [0, 1, PAGE - 2, PAGE - 1].map(|at| lane(page + at));
        let mirror = |end: &(StoreId, u32)| seen.has(end.0, end.1);
        if ends.iter().flatten().all(mirror) {
            continue;
        }
        let first = runs.len();
        for address in page..page + PAGE {
            let Some((store, offset)) = lane(address) else {
                continue;
            };
            let next = Run {
                store,
                address,
                offset,
                len: 1,
            };
            match runs[first..].last_mut() {
                Some(run) if run.continues(next) => run.len += 1,
                _ => runs.push(next),
            }
        }
        let fresh = runs.split_off(first);
        for run in fresh {
            let mirrored = run.len > SHORT
                && seen.has(run.store, run.offset)
                && seen.has(run.store, run.offset + run.len - 1);
            if !mirrored {
                // No aperture repeats a Word RAM view, and the split ones
                // would only fragment the list.
                if run.store != mcd::WORD {
                    seen.insert(run);
                }
                runs.push(run);
            }
        }
    }
}

struct Map {
    segments: Vec<MdSegment>,
    omitted: u32,
    board: Board,
    cpu: Processor,
    writable: bool,
}

impl Map {
    fn id(&self, store: StoreId) -> StoreId {
        if self.board.cd {
            S32xCd::adapter_store(store)
        } else {
            store
        }
    }

    /// Name and permissions. The CD and adapter dictionaries reuse numbers.
    fn describe(&self, store: StoreId) -> (&'static str, bool, bool) {
        let adapter = [
            (mars::SDRAM, "SDRAM", true, true),
            (mars::PAGE[0], "FRAME", true, false),
            (mars::PAGE[1], "FRAME", true, false),
            (mars::PALETTE, "PALETTE", true, false),
            (mars::VECTOR, "VECTORS", false, true),
            (mars::BOOT[0], "BOOT", false, true),
            (mars::BOOT[1], "BOOT", false, true),
        ];
        let cd = [
            (mcd::BIOS, "BIOS", false, true),
            (mcd::PRG, "PRG_RAM", true, true),
            (mcd::WORD, "WORD_RAM", true, true),
            (mcd::BACKUP, "BACKUP", true, false),
        ];
        let shared = [
            (mars::PROGRAM, "ROM", self.writable, true),
            (mars::WORK, "WORK_RAM", true, true),
            (mars::SOUND, "SOUND_RAM", true, self.cpu == Processor::Sound),
            (mars::SRAM, "SRAM", true, false),
        ];
        let adapter = adapter
            .into_iter()
            .filter(|_| self.board.mars)
            .map(|(id, name, write, run)| (self.id(id), name, write, run));
        shared
            .into_iter()
            .chain(cd.into_iter().filter(|_| self.board.cd))
            .chain(adapter)
            .find(|row| row.0 == store)
            .map_or(("STORAGE", true, false), |(_, name, write, run)| {
                (name, write, run)
            })
    }

    fn push(&mut self, run: Run, view: Option<(String, Option<u16>)>, lanes: Vec<u32>) {
        if self.segments.len() == MAX_MD_SEGMENTS {
            self.omitted += 1;
            return;
        }
        let (prefix, write, execute) = self.describe(run.store);
        let digits = match self.cpu {
            Processor::Sound => 4,
            Processor::Master | Processor::Slave => 8,
            _ => 6,
        };
        let base = format!("{prefix}_{:0digits$X}", run.address);
        let overlay = view.is_some();
        let (name, bank) = match view {
            Some((view, bank)) => (format!("{base}_{view}"), bank),
            None => (base, None),
        };
        self.segments.push(MdSegment {
            name,
            store: run.store,
            address: run.address,
            offset: run.offset,
            len: run.len,
            write,
            execute,
            bank,
            overlay,
            lanes,
        });
    }

    /// Join neighbours across pages and apertures, and turn a run of short
    /// pieces into one segment with explicit lanes.
    fn defaults(&mut self, runs: &[Run]) {
        let mut at = 0;
        while let Some(&first) = runs.get(at) {
            at += 1;
            let mut run = first;
            while let Some(&next) = runs.get(at).filter(|next| run.continues(**next)) {
                run.len += next.len;
                at += 1;
            }
            if run.len > SHORT {
                self.push(run, None, Vec::new());
                continue;
            }
            let mut lanes: Vec<u32> = (run.offset..run.offset + run.len).collect();
            while let Some(&next) = runs.get(at).filter(|next| {
                next.store == run.store && next.len <= SHORT && next.address - run.end() <= 1
            }) {
                if next.address != run.end() {
                    lanes.push(HOLE);
                }
                lanes.extend(next.offset..next.offset + next.len);
                run.len = next.end() - run.address;
                at += 1;
            }
            if lanes.len() <= SHORT as usize {
                lanes.clear();
            }
            self.push(run, None, lanes);
        }
    }

    fn bank(&mut self, store: StoreId, address: u32, bank: u32, size: u32, stored: u32) {
        let offset = bank * size;
        if offset >= stored {
            return;
        }
        let run = Run {
            store,
            address,
            offset,
            len: size.min(stored - offset),
        };
        let number = u16::try_from(bank).ok();
        self.push(run, Some((format!("B{bank:02X}"), number)), Vec::new());
    }

    fn word(&mut self, sub: bool, address: u32, len: u32, view: &str, bank: Option<bool>) {
        let lanes: Vec<_> = (address..address + len)
            .map(|at| word_view_byte(sub, bank, at).unwrap_or(HOLE))
            .collect();
        let run = Run {
            store: mcd::WORD,
            address,
            offset: lanes[0],
            len,
        };
        let name = bank.map_or_else(
            || String::from(view),
            |bank| format!("{view}{}", u8::from(bank)),
        );
        let linear = bank.is_none();
        let lanes = if linear { Vec::new() } else { lanes };
        self.push(run, Some((name, bank.map(u16::from))), lanes);
    }

    fn frames(&mut self, address: u32) {
        for (page, store) in mars::PAGE.into_iter().enumerate() {
            let run = Run {
                store: self.id(store),
                address,
                offset: 0,
                len: FRAME,
            };
            let number = u16::from(page == 1);
            self.push(run, Some((format!("P{number}"), Some(number))), Vec::new());
        }
    }
}

/// First and last selectable window, and the last plain program bank.
fn windows(mapper: Mapper) -> Option<(u32, u32, u32)> {
    match mapper {
        Mapper::Ssf => Some((1, 7, 63)),
        Mapper::SsfWide8 => Some((1, 7, 255)),
        Mapper::EverDriveX | Mapper::EverDrivePro => Some((0, 7, 30)),
        Mapper::EverDriveV2 => Some((0, 7, 27)),
        Mapper::MegaSdSsf2 => Some((0, 7, 15)),
        Mapper::PierSolar { .. } => Some((5, 7, 15)),
        _ => None,
    }
}

/// Default segments and selectable views of one processor.
pub(crate) fn map(
    md: &dyn MdProbeExt,
    board: Board,
    source: SourceId,
    mapper: Option<Mapper>,
    decode: impl Fn(u8, u32) -> Option<Byte>,
) -> Result<MdSegments, DebugError> {
    let (producer, cpu, master) = descriptor(md, board, source)?;
    if cpu == Processor::Svp {
        return Err(DebugError::Unsupported);
    }
    let lane = |at: u32| decode(master, at).and_then(storage);
    let size = |store| {
        md.md_store_len(store)
            .and_then(|len| u32::try_from(len).ok())
            .unwrap_or(0)
    };
    let program = size(mars::PROGRAM);
    let banks = mapper.and_then(windows);
    // A plain cartridge answers its own address.
    let plain = mapper == Some(Mapper::Linear);
    // The BIOS answers at zero from a disc and above the cartridge in Mode 1.
    let expansion = board.cd.then(|| {
        let disc = matches!(lane(0x100), Some((mcd::BIOS, _)));
        if disc { 0 } else { 0x40_0000 }
    });
    let mut result = Map {
        segments: Vec::new(),
        omitted: 0,
        board,
        cpu,
        writable: mapper.is_some_and(writable_program),
    };
    let mut runs = Vec::new();
    for aperture in apertures(board, cpu, expansion, banks.is_some()) {
        walk(aperture, &lane, &mut runs);
    }
    if matches!(cpu, Processor::Master | Processor::Slave) {
        let chip = usize::from(cpu == Processor::Slave);
        let maps = md.md_sh2_maps()?;
        runs.extend(maps[chip].windows.iter().map(|window| Run {
            store: window.store,
            address: window.address,
            offset: window.offset,
            len: window.len,
        }));
        runs.sort_unstable_by_key(|run| run.address);
    }
    result.defaults(&runs);
    match cpu {
        Processor::Main => {
            let sound = Run {
                store: mars::SOUND,
                address: 0xa0_0000,
                offset: 0,
                len: size(mars::SOUND).min(0x2000),
            };
            result.push(sound, Some((String::from("BUS"), None)), Vec::new());
            if let Some(base) = expansion {
                for bank in 0..4 {
                    let stored = size(mcd::PRG);
                    result.bank(mcd::PRG, base + 0x2_0000, bank, PRG_BANK, stored);
                }
                let word = base + 0x20_0000;
                result.word(false, word, 0x4_0000, "2M", None);
                for bank in [false, true] {
                    result.word(false, word, 0x2_0000, "1M", Some(bank));
                    result.word(false, word + 0x2_0000, 0x2_0000, "CELL", Some(bank));
                }
            }
            if board.mars {
                result.frames(0x84_0000);
                for bank in (0..4).filter(|_| plain) {
                    result.bank(mars::PROGRAM, 0x90_0000, bank, BANK_32X, program);
                }
            }
            // Last, so a very large image never displaces another view.
            if let Some((first, last, max)) = banks {
                for bank in 0..=max {
                    for window in first..=last {
                        result.bank(mars::PROGRAM, window * WINDOW, bank, WINDOW, program);
                    }
                }
            }
        }
        Processor::Sound if plain || banks.is_some() => {
            for bank in 0..program.div_ceil(SOUND_BANK) {
                result.bank(mars::PROGRAM, 0x8000, bank, SOUND_BANK, program);
            }
        }
        Processor::Sub => {
            result.word(true, 0x8_0000, 0x4_0000, "2M", None);
            for bank in [false, true] {
                result.word(true, 0x8_0000, 0x4_0000, "DOT", Some(bank));
                result.word(true, 0xc_0000, 0x2_0000, "1M", Some(bank));
            }
        }
        Processor::Master | Processor::Slave => {
            result.frames(0x0400_0000);
            result.frames(0x0400_0000 | CACHE_THROUGH);
        }
        _ => {}
    }
    Ok(MdSegments {
        producer: producer.id,
        segments: result.segments,
        omitted: result.omitted,
    })
}

/// Address ranges with one selector each. Mirrors inside one are dropped.
fn apertures(
    board: Board,
    cpu: Processor,
    expansion: Option<u32>,
    banked: bool,
) -> Vec<Range<u32>> {
    match cpu {
        Processor::Main => {
            let mut ranges = Vec::new();
            for base in [0, 0x40_0000] {
                if expansion == Some(base) {
                    ranges.extend([
                        base..base + 0x2_0000,
                        base + 0x2_0000..base + 0x4_0000,
                        base + 0x20_0000..base + 0x22_0000,
                        base + 0x22_0000..base + 0x24_0000,
                    ]);
                } else if banked && base == 0 {
                    ranges.extend((0..8).map(|window| window * WINDOW..(window + 1) * WINDOW));
                } else {
                    ranges.push(base..base + 0x40_0000);
                }
            }
            if board.mars {
                ranges.extend([
                    0x84_0000..0x86_0000,
                    0x88_0000..0x90_0000,
                    0x90_0000..0xa0_0000,
                ]);
            }
            ranges.extend([0xa0_0000..0xa0_2000, 0xff_0000..0x100_0000]);
            ranges
        }
        Processor::Sound => vec![0..0x2000, 0x8000..0x1_0000],
        Processor::Sub => vec![0..0x8_0000, 0x8_0000..0xc_0000, 0xc_0000..0xe_0000],
        Processor::Master | Processor::Slave => vec![
            0x0400_0000..0x0400_0000 + FRAME,
            0x2400_0000..0x2400_0000 + FRAME,
        ],
        Processor::Svp => Vec::new(),
    }
}
