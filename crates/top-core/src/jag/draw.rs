// SPDX-License-Identifier: MPL-2.0
//! Object Processor draw lists (ADR-0044). The two one-line targets are
//! Tom's physical banks. Each HDB first hands the previous line to scanout,
//! then selects the other target. A scan is provisional until the session
//! checks the words against the dots Tom actually displayed.
//!
//! The timed and inline adapters report the same latch and store edges.
//! Reads of skipped texels use the passive DRAM view only. Nothing here
//! posts a request, advances a clock or survives a scheduler pass.
//!
//! Geometry and composition follow top-tom/src/op.rs, notes 2–4 and 8.
//! U-3820 tracks which software uses these operations. U-3821 concerns
//! only the placement of the additional samples in top-enhance.

use top_bus::{
    CycleKind, Observer,
    av::draw::{BitmapSpan, Clear, Dot, DrawRecord, Scan, Target},
};
use top_tom::{
    op::{Bitmap, ObjectProcessor, Stage},
    raster::{Bank, Raster},
};

use super::{board::Board, bus::Target as Device, machine::OP};

const WORDS: u16 = 720;
const fn surface(bank: Bank) -> u32 {
    match bank {
        Bank::A => 0xf0_0800,
        Bank::B => 0xf0_1000,
    }
}

fn clear(obs: &mut impl Observer, bank: Bank, x: [u16; 2]) {
    obs.draw(DrawRecord::Clear(Clear {
        surface: surface(bank),
        x,
        y: [0, 1],
    }));
}

pub(super) fn sample(obs: &mut impl Observer, board: &Board, had_pass: bool, at: u64, period: u64) {
    let raster = &board.tom.raster;
    if raster.pass().is_some_and(|p| p.start == at) {
        exchange(obs, board);
    } else if had_pass && raster.pass().is_none() {
        // An invisible HDB consumes the previous pass without displaying
        // it. Never match that pass to a later use of the same bank.
        obs.scan(
            Scan {
                line: 0,
                address: surface(raster.scan_bank()),
                dots: 0,
                code_bytes: 2,
                big_endian: true,
            },
            &[],
        );
    }
    if raster
        .field_edges(at, super::bus::deadline(at, 1, period))
        .1
    {
        obs.draw(DrawRecord::FieldEnd);
    }
}

fn exchange(obs: &mut impl Observer, board: &Board) {
    let raster = &board.tom.raster;
    let Some(pass) = raster.pass() else { return };
    let scan = raster.scan_bank();
    // A cut-off object has consumed only the prefix up to 'next'. In
    // particular a transparent native pixel past the cut proves nothing.
    let engine = &board.op.engine;
    if engine.stage() == Some(Stage::Pixels)
        && let Some(bitmap) = engine.bitmap()
    {
        let clip = |x: i32| u16::try_from(x.clamp(0, i32::from(WORDS))).unwrap_or_default();
        let x = if bitmap.reflect {
            [0, clip(bitmap.next + 1)]
        } else {
            [clip(bitmap.next), WORDS]
        };
        clear(obs, scan, x);
    }
    let line = raster.single_segment();
    let mut codes = [0; WORDS as usize * 2];
    let dots = if line.is_some() {
        for (pair, word) in codes.chunks_exact_mut(2).zip(raster.line_buffer(scan)) {
            pair.copy_from_slice(&word.to_be_bytes());
        }
        WORDS
    } else {
        0
    };
    obs.scan(
        Scan {
            line: line.unwrap_or_default(),
            address: surface(scan),
            dots,
            code_bytes: 2,
            big_endian: true,
        },
        &codes[..usize::from(dots) * 2],
    );

    obs.draw(DrawRecord::Target(Target {
        surface: surface(pass.bank),
        width: WORDS,
        height: 1,
        clip: [WORDS - 1, 0],
        frac_bits: 5,
    }));
    let words = raster.line_buffer(pass.bank);
    if let Some(&bg) = words.first()
        && raster
            .register(0x28)
            .is_some_and(|mode| matches!(mode & 0x86, 0x80 | 0x86))
        && words.iter().all(|&code| code == bg)
    {
        obs.draw(DrawRecord::Background(bg));
    } else {
        clear(obs, pass.bank, [0, WORDS]);
    }
}

pub(super) fn written(obs: &mut impl Observer, first: usize, words: &[u16]) {
    for (x, &code) in (first..).zip(words) {
        if let Ok(x) = u16::try_from(x) {
            obs.draw(DrawRecord::Dot(Dot {
                x,
                y: 0,
                code: u32::from(code),
            }));
        }
    }
}

pub(super) fn latched(
    obs: &mut impl Observer,
    board: &Board,
    memcon: u16,
    engine: &ObjectProcessor,
    raster: &Raster,
    stage: Stage,
) {
    let Some(pass) = raster.pass() else { return };
    if stage == Stage::Attributes && engine.stage() == Some(Stage::Scale) {
        return;
    }
    if stage != Stage::Header
        && let Some(bitmap) = engine.bitmap()
        && bitmap.depth <= 4
        && bitmap.width > 0
        && bitmap.step > 0
        && bitmap.vertical > 0
        && capture(obs, board, memcon, raster, bitmap)
    {
        return;
    }
    clear(obs, pass.bank, [0, WORDS]);
}

// Bound passive work per latch independently of the field's arena limit.
// Long source rows remain native, even if they would eventually clip.
fn capture(
    obs: &mut impl Observer,
    board: &Board,
    memcon: u16,
    raster: &Raster,
    b: Bitmap,
) -> bool {
    let bits = 1_u32 << b.depth;
    let per = 64_u16 >> b.depth;
    let columns = b.width * per - b.skip;
    let rows = u16::from(b.advance.max(1)).min(b.height);
    if u32::from(columns) * u32::from(rows) > 32768 {
        return false;
    }
    let mask = u16::MAX >> (16 - bits);
    let palette = b.palette & !mask.to_le_bytes()[0];
    for row in 0..rows {
        let base = b.address + u32::from(row) * b.stride;
        let mut phrase = 0_u64;
        let mut span = BitmapSpan {
            x: b.x,
            first: 0,
            step: b.step,
            row: row.to_le_bytes()[0],
            advance: b.advance,
            reflect: b.reflect,
            additive: b.additive,
            opaque: 0,
            codes: [0; 16],
        };
        for i in 0..columns {
            let at = i + b.skip;
            if i == 0 || at % per == 0 {
                let address = (base + u32::from(at / per) * b.pitch) & 0xff_ffff;
                if !matches!(
                    board.decode(address, OP, CycleKind::Read, 0, memcon),
                    Device::Dram0 | Device::Dram1
                ) {
                    return false;
                }
                let index = (address & super::board::DRAM_MASK) as usize;
                let Some(bytes) = board.dram.bytes().get(index..index + 8) else {
                    return false;
                };
                let Ok(bytes) = bytes.try_into() else {
                    return false;
                };
                phrase = u64::from_be_bytes(bytes);
            }
            let shift = 64 - bits * (1 + u32::from(at % per));
            let [lo, hi, ..] = (phrase >> shift).to_le_bytes();
            let raw = u16::from_le_bytes([lo, hi]) & mask;
            if raw != 0 || !b.transparent {
                span.opaque |= 1 << (i % 16);
                span.codes[usize::from(i % 16)] = if bits == 16 {
                    raw
                } else {
                    raster.clut(palette | raw.to_le_bytes()[0])
                };
            }
            if i % 16 == 15 || i + 1 == columns {
                obs.draw(DrawRecord::Bitmap(span));
                span.first = i + 1;
                span.opaque = 0;
            }
        }
    }
    true
}

/// Invalidate even a same-value store. Palette changes during a bitmap and
/// display reprogramming make a line ambiguous, so keep it native.
pub(super) fn external(obs: &mut impl Observer, raster: &Raster, addr: u32, len: u8) {
    let Some(pass) = raster.pass() else { return };
    for at in (addr & !1..addr.saturating_add(u32::from(len))).step_by(2) {
        if at & 0x1f_0000 != 0x10_0000 {
            continue;
        }
        let word = (at & 0x7ffe) as u16;
        match word {
            0x04..=0x06 | 0x28..=0x4c | 0x400..=0x7fe => {
                clear(obs, pass.bank, [0, WORDS]);
                if word < 0x400 {
                    clear(obs, raster.scan_bank(), [0, WORDS]);
                }
            }
            0x800..=0xd9e | 0x1000..=0x159e | 0x1800..=0x1d9e => {
                let bank = match word >> 11 {
                    1 => Bank::A,
                    2 => Bank::B,
                    _ => pass.bank,
                };
                let first = (word & 0x7ff) / 2;
                clear(obs, bank, [first, first + 1]);
            }
            _ => {}
        }
    }
}
