// SPDX-License-Identifier: MPL-2.0
//! OAM scan line buffer (mode 2) and DMG/MGB OAM corruption engine (R-PPU §§1, 8).

use top_state::Pod;

/// Maximum objects selected per visible scanline (R-PPU §1).
pub const MAX_LINE_OBJS: usize = 10;
/// Total OAM entries (`$FE00–$FE9F`, 4 bytes each).
pub const OAM_ENTRY_COUNT: u8 = 40;
/// Total 8-byte OAM rows (20 rows of four little-endian 16-bit words).
pub const OAM_ROWS: u8 = 20;
/// Total byte length of OAM storage.
pub const OAM_BYTES: usize = 160;

/// One object retained during mode-2 OAM search (`Y`, `X`, and OAM index only;
/// tile index and flags are sampled live during mode 3 per R-PPU §§1–2).
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub struct SelectedObj {
    #[id(1)]
    pub y: u8,
    #[id(2)]
    pub x: u8,
    #[id(3)]
    pub oam_index: u8,
    #[id(4)]
    pub served: bool,
}

impl SelectedObj {
    /// Sentinel vacant slot.
    pub const EMPTY: Self = Self {
        y: 0,
        x: 0,
        oam_index: 0,
        served: true,
    };
}

/// Up to 10 objects selected on the current visible scanline, maintained in
/// ascending `(x, oam_index)` service order (R-PPU §§1–2).
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub struct OamLineBuffer {
    #[id(1)]
    pub entries: [SelectedObj; MAX_LINE_OBJS],
    #[id(2)]
    pub count: u8,
}

impl OamLineBuffer {
    /// Empty scanline selection buffer.
    #[must_use]
    pub const fn empty() -> Self {
        Self {
            entries: [SelectedObj::EMPTY; MAX_LINE_OBJS],
            count: 0,
        }
    }

    /// Clear all selected entries at the start of a new OAM scan or first line.
    pub const fn clear(&mut self) {
        self.entries = [SelectedObj::EMPTY; MAX_LINE_OBJS];
        self.count = 0;
    }

    /// Insert one selected OAM entry, preserving ascending `(x, oam_index)` order.
    ///
    /// Ignores the entry once 10 slots are occupied (R-PPU §1).
    pub fn insert_sorted(&mut self, y: u8, x: u8, oam_index: u8) {
        let len = usize::from(self.count);
        if len >= MAX_LINE_OBJS {
            return;
        }
        let mut pos = len;
        while pos > 0 {
            let prev = self.entries[pos - 1];
            if prev.x > x || (prev.x == x && prev.oam_index > oam_index) {
                self.entries[pos] = prev;
                pos -= 1;
            } else {
                break;
            }
        }
        self.entries[pos] = SelectedObj {
            y,
            x,
            oam_index,
            served: false,
        };
        self.count += 1;
    }

    /// Retire any unserved objects whose comparator X position has already passed.
    pub fn retire_passed(&mut self, target_x: u8) {
        let len = usize::from(self.count).min(MAX_LINE_OBJS);
        for entry in &mut self.entries[..len] {
            if !entry.served && entry.x < target_x {
                entry.served = true;
            }
        }
    }

    /// Index of the next unserved object eligible at `target_x`, in ascending `(x, oam_index)` order.
    #[must_use]
    pub fn next_eligible(&self, target_x: u8) -> Option<usize> {
        let len = usize::from(self.count).min(MAX_LINE_OBJS);
        self.entries[..len]
            .iter()
            .position(|entry| !entry.served && entry.x == target_x)
    }

    /// Reset `served` flags while retaining the prior line's selection (overlong line abort, R-PPU §2).
    pub fn reset_served(&mut self) {
        let len = usize::from(self.count).min(MAX_LINE_OBJS);
        for entry in &mut self.entries[..len] {
            entry.served = false;
        }
    }

    /// Validate line buffer invariants for savestate restore.
    #[must_use]
    pub fn valid(&self) -> bool {
        let len = usize::from(self.count);
        if len > MAX_LINE_OBJS {
            return false;
        }
        for entry in &self.entries[..len] {
            if entry.oam_index >= OAM_ENTRY_COUNT {
                return false;
            }
        }
        true
    }
}

/// DMG/MGB OAM corruption pattern class (R-PPU §8).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum OamCorruptionKind {
    /// CPU write or driven internal IDU cycle in `$FE00–$FEFF`.
    Write,
    /// CPU read or opcode fetch in `$FE00–$FEFF`.
    Read,
    /// Combined read + IDU increment/decrement pattern (Pan Docs prepass + read, R-PPU §8).
    ReadWrite,
}

/// Mode-2 OAM scan row phase for interior vs edge DMG corruption (R-PPU §8).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum OamScanEdge {
    /// Outside OAM search.
    None,
    /// Opening scan boundary (row 0 latch).
    Initial,
    /// Interior OAM row `1..20`.
    Interior(u8),
    /// Terminal scan boundary past row 19.
    Terminal,
}

#[inline]
const fn majority16(a: u16, b: u16, c: u16) -> u16 {
    (a & b) | (a & c) | (b & c)
}

#[inline]
const fn majority8(a: u8, b: u8, c: u8) -> u8 {
    (a & b) | (a & c) | (b & c)
}

#[inline]
fn read_word(oam: &[u8], row: u8, word: usize) -> u16 {
    let base = usize::from(row) * 8 + word * 2;
    let lo = oam.get(base).copied().unwrap_or(0);
    let hi = oam.get(base + 1).copied().unwrap_or(0);
    u16::from_le_bytes([lo, hi])
}

#[inline]
fn write_word(oam: &mut [u8], row: u8, word: usize, value: u16) {
    let base = usize::from(row) * 8 + word * 2;
    if base + 1 < oam.len() {
        let [lo, hi] = value.to_le_bytes();
        oam[base] = lo;
        oam[base + 1] = hi;
    }
}

#[inline]
fn copy_row(oam: &mut [u8], src: u8, dst: u8) {
    let s = usize::from(src) * 8;
    let d = usize::from(dst) * 8;
    if s + 8 <= oam.len() && d + 8 <= oam.len() {
        let mut tmp = [0u8; 8];
        tmp.copy_from_slice(&oam[s..s + 8]);
        oam[d..d + 8].copy_from_slice(&tmp);
    }
}

#[inline]
fn copy_tail_words(oam: &mut [u8], src: u8, dst: u8) {
    for word in 1..4 {
        let value = read_word(oam, src, word);
        write_word(oam, dst, word, value);
    }
}

/// Apply the DMG/MGB interior write corruption pattern to `row` (`1..20`) (R-PPU §8).
///
/// Replaces `R[0]` with `majority(R[0], P[0], P[2])` and copies `P[1..=3]` to `R[1..=3]`.
/// Leaves row 0 untouched as an interior target.
pub fn corrupt_write(oam: &mut [u8], row: u8) {
    if row == 0 || row >= OAM_ROWS || oam.len() < OAM_BYTES {
        return;
    }
    let p = row - 1;
    let r0 = read_word(oam, row, 0);
    let p0 = read_word(oam, p, 0);
    let p2 = read_word(oam, p, 2);
    write_word(oam, row, 0, majority16(r0, p0, p2));
    copy_tail_words(oam, p, row);
}

/// Apply the reference DMG/MGB interior read corruption pattern to `row` (`1..20`) (R-PPU §8).
///
/// Implements every row class (`r` odd, `r = 2 mod 4`, `r = 4/8/12/16` DMG vs `0 mod 4` MGB),
/// backward row copies to `Q`/`T`, and row-0 mirroring at `r = 16` (and `r = 8` on MGB).
#[allow(
    clippy::many_single_char_names,
    reason = "OAM row notation (p, q, t, u, v) matches R-PPU §8"
)]
pub fn corrupt_read(oam: &mut [u8], row: u8, is_mgb: bool) {
    if row == 0 || row >= OAM_ROWS || oam.len() < OAM_BYTES {
        return;
    }
    let p = row - 1;
    let r0 = read_word(oam, row, 0);
    let p0 = read_word(oam, p, 0);
    let p2 = read_word(oam, p, 2);

    if (row & 1) != 0 {
        let new_p0 = p0 | (r0 & p2);
        write_word(oam, p, 0, new_p0);
        copy_row(oam, p, row);
        return;
    }

    let q = row - 2;
    let q0 = read_word(oam, q, 0);
    if (row & 3) == 2 {
        let new_p0 = (p0 & (q0 | r0 | p2)) | (q0 & r0 & p2);
        write_word(oam, p, 0, new_p0);
        copy_row(oam, p, row);
        copy_row(oam, p, q);
        return;
    }

    let t = row - 4;
    let t0 = read_word(oam, t, 0);
    let new_p0 = if is_mgb || row == 12 {
        (p0 & (r0 | p2 | q0 | t0)) | (p2 & q0 & t0)
    } else if row == 4 {
        (p0 & (r0 | p2 | q0 | t0)) | (r0 & p2 & q0 & t0)
    } else if row == 8 {
        let u = read_word(oam, p, 1);
        let v = read_word(oam, q, 1);
        (p0 & (t0 | q0 | (!u & v) | p2 | r0)) | (p2 & q0 & t0)
    } else {
        // row == 16 on DMG
        p0 | (r0 & p2 & q0 & t0)
    };
    write_word(oam, p, 0, new_p0);
    copy_row(oam, p, row);
    copy_row(oam, p, q);
    copy_row(oam, p, t);
    if row == 16 || (is_mgb && row == 8) {
        copy_row(oam, row, 0);
    }
}

/// Apply the combined read + IDU write corruption pattern (Pan Docs prepass + read, R-PPU §8).
///
/// For rows `4..=18`, applies the `r = 2 mod 4` formula to `P[0]` and copies updated `P`
/// to `Q` and `R`, then applies the normal read pattern `R[0] = P[0] | (R[0] & P[2])`
/// with `P[1..=3]` copied to `R[1..=3]`. Rows `1..=3` and `19` skip the prepass.
#[allow(
    clippy::many_single_char_names,
    reason = "OAM word notation (a, b, c, d, p, q) matches R-PPU §8"
)]
pub fn corrupt_read_write(oam: &mut [u8], row: u8, _is_mgb: bool) {
    if row == 0 || row >= OAM_ROWS || oam.len() < OAM_BYTES {
        return;
    }
    let p = row - 1;
    if (4..=18).contains(&row) {
        let q = row - 2;
        let a = read_word(oam, q, 0);
        let b = read_word(oam, p, 0);
        let c = read_word(oam, row, 0);
        let d = read_word(oam, p, 2);
        let new_p0 = (b & (a | c | d)) | (a & c & d);
        write_word(oam, p, 0, new_p0);
        copy_row(oam, p, q);
        copy_row(oam, p, row);
    }
    let r0 = read_word(oam, row, 0);
    let p0 = read_word(oam, p, 0);
    let p2 = read_word(oam, p, 2);
    write_word(oam, row, 0, p0 | (r0 & p2));
    copy_tail_words(oam, p, row);
}

/// Apply the initial-edge write corruption to row 0 after an allowed CPU write lands (R-PPU §8).
pub fn corrupt_initial_edge_write(oam: &mut [u8], addr: u16) {
    if oam.len() < OAM_BYTES || !matches!(addr, 0xfe00..=0xfe9f) {
        return;
    }
    let offset = usize::from(addr - 0xfe00);
    let target_row = u8::try_from(offset / 8).unwrap_or(0);
    let word_idx = (offset % 8) / 2;
    let r0 = read_word(oam, 0, 0);
    let t0 = read_word(oam, target_row, 0);
    let tw = read_word(oam, target_row, word_idx);
    write_word(oam, 0, 0, majority16(r0, t0, tw));
    copy_tail_words(oam, target_row, 0);
}

/// Apply the initial-edge blocked read corruption to row 0 and the addressed row (R-PPU §8).
pub fn corrupt_initial_edge_read(oam: &mut [u8], addr: u16) {
    if oam.len() < OAM_BYTES || !matches!(addr, 0xfe00..=0xfe9f) {
        return;
    }
    let offset = usize::from(addr - 0xfe00);
    let target_row = u8::try_from(offset / 8).unwrap_or(0);
    let word_idx = (offset % 8) / 2;
    let r0 = read_word(oam, 0, 0);
    let t0 = read_word(oam, target_row, 0);
    let tw = read_word(oam, target_row, word_idx);
    let mixed = t0 | (r0 & tw);
    write_word(oam, 0, 0, mixed);
    write_word(oam, target_row, 0, mixed);
    copy_tail_words(oam, target_row, 0);
}

/// Apply the terminal-edge unlocked write corruption before writing the CPU byte (R-PPU §8).
pub fn corrupt_terminal_edge_write(oam: &mut [u8], addr: u16) {
    if oam.len() < OAM_BYTES || !matches!(addr, 0xfe00..=0xfe9f) {
        return;
    }
    let offset = usize::from(addr - 0xfe00);
    let target_row = u8::try_from(offset / 8).unwrap_or(0);
    let word_idx = (offset % 8) / 2;
    let last_row = OAM_ROWS - 1;
    let last_base = usize::from(last_row) * 8;
    let dst_base = usize::from(target_row) * 8;
    for w in 0..4 {
        if w == word_idx {
            let b0 = dst_base + w * 2;
            let lb0 = last_base + w * 2;
            let m0 = majority8(oam[b0], oam[last_base + 4], oam[lb0]);
            let m1 = majority8(oam[b0 + 1], oam[last_base + 5], oam[lb0 + 1]);
            oam[b0] = m0;
            oam[b0 + 1] = m1;
        } else {
            let value = read_word(oam, last_row, w);
            write_word(oam, target_row, w, value);
        }
    }
}

/// Apply the terminal-edge blocked read corruption feeding the last row into the addressed row (R-PPU §8).
pub fn corrupt_terminal_edge_read(oam: &mut [u8], addr: u16) {
    if oam.len() < OAM_BYTES || !matches!(addr, 0xfe00..=0xfe9f) {
        return;
    }
    let offset = usize::from(addr - 0xfe00);
    let target_row = u8::try_from(offset / 8).unwrap_or(0);
    let word_idx = (offset % 8) / 2;
    let last_row = OAM_ROWS - 1;
    let dst_w = read_word(oam, target_row, word_idx);
    let last_w = read_word(oam, last_row, word_idx);
    let last_w2 = read_word(oam, last_row, 2);
    let mixed = last_w | (dst_w & last_w2);
    copy_row(oam, last_row, target_row);
    write_word(oam, target_row, word_idx, mixed);
}

/// Dispatch an interior DMG/MGB OAM corruption event on `row` (`1..20`).
pub fn apply_corruption(oam: &mut [u8], row: u8, kind: OamCorruptionKind, is_mgb: bool) {
    match kind {
        OamCorruptionKind::Write => corrupt_write(oam, row),
        OamCorruptionKind::Read => corrupt_read(oam, row, is_mgb),
        OamCorruptionKind::ReadWrite => corrupt_read_write(oam, row, is_mgb),
    }
}
