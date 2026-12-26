// SPDX-License-Identifier: MPL-2.0
//! A GDBIOS block written for TopEmu.
//!
//! The block of the real cartridge comes from its firmware and is not
//! published. This one offers the same functions to a program and does their
//! work through a service port that only this board model has. It stands in for
//! firmware the user cannot supply and is no evidence about the hardware.
//!
//! ```text
//! $F16008  Long: D0 argument before a call, D0 result after it
//! $F1600C  Word: the number of the function to run
//! $F1600E  Word: a character for the connected computer, in the low byte
//! $F16010  Long: D1 argument before a call, or byte count for a stream
//! $F16014  Word: next byte of a path argument, in the low byte
//! $F16016  Word: next byte of an active read/write/info stream, in the low byte
//! ```
//!
//! 1. Functions 3 to 6 work as published. When no virtual card is attached,
//!    function 9 returns 0 and the serial numbers and every file function fail
//!    with -1. When a virtual card is attached, function 9 returns 1 and
//!    functions 10–17 and 20–23 operate against the deterministic in-core file
//!    store. Function 26 hands its string over byte by byte. The others do
//!    nothing and return 0: the GPU read handler, the console reset and the LED.
//! 2. An entry of the table is code, here a branch to the function. `official`,
//!    \[1\] in [`super`].
//! 3. A caller that passes a 16-bit argument leaves the high half of D0
//!    undefined, so function 4 looks at the low half only. `official`, same.

use alloc::{boxed::Box, vec::Vec};
use top_state::Pod;

use super::GameDrive;
use crate::host_files::{DATA_LEN, MAX_NAME_LEN, normalize_dir_path, normalize_file_path};

pub(super) const ARGUMENT_HIGH: u32 = 0xf1_6008;
pub(super) const ARGUMENT_LOW: u32 = 0xf1_600a;
pub(super) const CALL: u32 = 0xf1_600c;
pub(super) const TEXT: u32 = 0xf1_600e;
pub(super) const ARG1_HIGH: u32 = 0xf1_6010;
pub(super) const ARG1_LOW: u32 = 0xf1_6012;
pub(super) const NAME_BYTE: u32 = 0xf1_6014;
pub(super) const DATA_BYTE: u32 = 0xf1_6016;

pub(super) const MAX_HANDLES: usize = 4;
pub(super) const SHORT_INFO_LEN: usize = 22;
pub(super) const LONG_INFO_LEN: usize = SHORT_INFO_LEN + 256;
pub(super) const XFER_NONE: u8 = 0;
pub(super) const XFER_FILE_READ: u8 = 1;
pub(super) const XFER_FILE_WRITE: u8 = 2;
pub(super) const XFER_INFO_READ: u8 = 3;

const NAME_AUX_OFFSET: usize = 0;
const INFO_AUX_OFFSET: usize = MAX_NAME_LEN;
const DIR_AUX_OFFSET: usize = INFO_AUX_OFFSET + LONG_INFO_LEN;

const VERSION: u16 = 0x0100;
const FUNCTIONS: u16 = 26;
const OPEN: u16 = 10;
const SEEK: u16 = 12;
const READ: u16 = 13;
const WRITE: u16 = 14;
const FILE_INFO: u16 = 20;
const DIR_OPEN: u16 = 21;
const DIR_READ: u16 = 22;
const PRINT: u16 = 26;
const TABLE_END: u16 = 4 * (FUNCTIONS + 1);

const HANDLE_FREE: u8 = 0;
const HANDLE_FILE: u8 = 1;
const HANDLE_DIR: u8 = 2;

const MODE_READ: u8 = 1;
const MODE_WRITE: u8 = 2;

/// One open file or directory handle inside [`super::State`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod)]
pub struct Handle {
    /// 0 = free, 1 = file, 2 = directory.
    #[id(1)]
    pub kind: u8,
    /// File slot index (for files) or prefix byte length (for directories).
    #[id(2)]
    pub slot: u8,
    /// Access flags (bit 0 = read, bit 1 = write).
    #[id(3)]
    pub mode: u8,
    /// Current byte offset (for files) or next entry index (for directories).
    #[id(4)]
    pub pos: u32,
}

impl Handle {
    pub const FREE: Self = Self {
        kind: HANDLE_FREE,
        slot: 0,
        mode: 0,
        pos: 0,
    };
}

fn emit_stub(function: u16) -> Vec<u16> {
    let mut w = Vec::new();
    match function {
        PRINT => {
            w.extend([0x1018, 0x6708]); // MOVE.B (A0)+,D0; BEQ +8 (RTS)
            w.extend([0x33c0, 0x00f1, 0x600e]); // MOVE.W D0,$F1600E
            w.extend([0x60f4, 0x4e75]); // BRA -12; RTS
        }
        OPEN | DIR_OPEN => {
            w.extend([0x23c0, 0x00f1, 0x6008]); // MOVE.L D0,$F16008
            w.extend([0x1018, 0x6708]); // MOVE.B (A0)+,D0; BEQ +8
            w.extend([0x33c0, 0x00f1, 0x6014]); // MOVE.W D0,$F16014
            w.push(0x60f4); // BRA -12
            w.extend([0x33fc, function, 0x00f1, 0x600c]); // MOVE.W #fn,$F1600C
            w.extend([0x2039, 0x00f1, 0x6008]); // MOVE.L $F16008,D0
            w.push(0x4e75); // RTS
        }
        SEEK => {
            w.extend([0x23c0, 0x00f1, 0x6008]); // MOVE.L D0,$F16008
            w.extend([0x23c1, 0x00f1, 0x6010]); // MOVE.L D1,$F16010
            w.extend([0x33fc, SEEK, 0x00f1, 0x600c]); // MOVE.W #12,$F1600C
            w.extend([0x2039, 0x00f1, 0x6008]); // MOVE.L $F16008,D0
            w.push(0x4e75); // RTS
        }
        READ => {
            w.extend([0x23c0, 0x00f1, 0x6008]); // MOVE.L D0,$F16008
            w.extend([0x23c1, 0x00f1, 0x6010]); // MOVE.L D1,$F16010
            w.extend([0x33fc, READ, 0x00f1, 0x600c]); // MOVE.W #13,$F1600C
            w.extend([0x2039, 0x00f1, 0x6008]); // MOVE.L $F16008,D0
            w.push(0x6b16); // BMI.S +22 -> RTS
            w.extend([0x2239, 0x00f1, 0x6010]); // MOVE.L $F16010,D1
            w.push(0x670c); // BEQ.S +12 -> MOVEQ #0,D0
            w.extend([0x3039, 0x00f1, 0x6016]); // MOVE.W $F16016,D0
            w.push(0x10c0); // MOVE.B D0,(A0)+
            w.push(0x5381); // SUBQ.L #1,D1
            w.push(0x66f4); // BNE.S -12
            w.extend([0x7000, 0x4e75]); // MOVEQ #0,D0; RTS
        }
        WRITE => {
            w.extend([0x23c0, 0x00f1, 0x6008]); // MOVE.L D0,$F16008
            w.extend([0x23c1, 0x00f1, 0x6010]); // MOVE.L D1,$F16010
            w.extend([0x33fc, WRITE, 0x00f1, 0x600c]); // MOVE.W #14,$F1600C
            w.extend([0x2039, 0x00f1, 0x6008]); // MOVE.L $F16008,D0
            w.push(0x6b16); // BMI.S +22 -> RTS
            w.extend([0x2239, 0x00f1, 0x6010]); // MOVE.L $F16010,D1
            w.push(0x670c); // BEQ.S +12 -> MOVEQ #0,D0
            w.push(0x1018); // MOVE.B (A0)+,D0
            w.extend([0x33c0, 0x00f1, 0x6016]); // MOVE.W D0,$F16016
            w.push(0x5381); // SUBQ.L #1,D1
            w.push(0x66f4); // BNE.S -12
            w.extend([0x7000, 0x4e75]); // MOVEQ #0,D0; RTS
        }
        FILE_INFO => {
            w.extend([0x23c0, 0x00f1, 0x6008]); // MOVE.L D0,$F16008
            w.extend([0x1018, 0x6708]); // MOVE.B (A0)+,D0; BEQ +8
            w.extend([0x33c0, 0x00f1, 0x6014]); // MOVE.W D0,$F16014
            w.push(0x60f4); // BRA -12
            w.extend([0x33fc, FILE_INFO, 0x00f1, 0x600c]); // MOVE.W #20,$F1600C
            w.extend([0x2039, 0x00f1, 0x6008]); // MOVE.L $F16008,D0
            w.push(0x6b16); // BMI.S +22 -> RTS
            w.extend([0x2239, 0x00f1, 0x6010]); // MOVE.L $F16010,D1
            w.push(0x670c); // BEQ.S +12 -> MOVEQ #0,D0
            w.extend([0x3039, 0x00f1, 0x6016]); // MOVE.W $F16016,D0
            w.push(0x12c0); // MOVE.B D0,(A1)+
            w.push(0x5381); // SUBQ.L #1,D1
            w.push(0x66f4); // BNE.S -12
            w.extend([0x7000, 0x4e75]); // MOVEQ #0,D0; RTS
        }
        DIR_READ => {
            w.extend([0x23c0, 0x00f1, 0x6008]); // MOVE.L D0,$F16008
            w.extend([0x33fc, DIR_READ, 0x00f1, 0x600c]); // MOVE.W #22,$F1600C
            w.extend([0x2039, 0x00f1, 0x6008]); // MOVE.L $F16008,D0
            w.push(0x6b16); // BMI.S +22 -> RTS
            w.extend([0x2239, 0x00f1, 0x6010]); // MOVE.L $F16010,D1
            w.push(0x670c); // BEQ.S +12 -> MOVEQ #0,D0
            w.extend([0x3039, 0x00f1, 0x6016]); // MOVE.W $F16016,D0
            w.push(0x10c0); // MOVE.B D0,(A0)+
            w.push(0x5381); // SUBQ.L #1,D1
            w.push(0x66f4); // BNE.S -12
            w.extend([0x7000, 0x4e75]); // MOVEQ #0,D0; RTS
        }
        _ => {
            w.extend([0x23c0, 0x00f1, 0x6008]); // MOVE.L D0,$F16008
            w.extend([0x33fc, function, 0x00f1, 0x600c]); // MOVE.W #n,$F1600C
            w.extend([0x2039, 0x00f1, 0x6008]); // MOVE.L $F16008,D0
            w.push(0x4e75); // RTS
        }
    }
    w
}

/// The block that command `$80` returns.
///
/// # Panics
/// Never panics; the fixed GDBIOS function table and stubs fit within the
/// 68000 16-bit branch displacement range.
#[must_use]
pub fn block() -> Box<[u8]> {
    let stubs: Vec<Vec<u16>> = (1..=FUNCTIONS).map(emit_stub).collect();
    let mut words = Vec::from([VERSION, FUNCTIONS]);
    let mut cursor = TABLE_END;
    for (index, stub) in stubs.iter().enumerate() {
        let function = u16::try_from(index + 1).expect("FUNCTIONS fits in u16");
        let disp = cursor - (4 * function + 2);
        words.extend([0x6000, disp]);
        let bytes = u16::try_from(stub.len() * 2).expect("stub size fits in u16");
        cursor = cursor.checked_add(bytes).expect("block fits in u16");
    }
    for stub in stubs {
        words.extend(stub);
    }
    words.into_iter().flat_map(u16::to_be_bytes).collect()
}

fn fill_info(name: &str, size: u32, long: bool) -> Vec<u8> {
    let total = if long { LONG_INFO_LEN } else { SHORT_INFO_LEN };
    let mut buf = alloc::vec![0u8; total];
    buf[0..4].copy_from_slice(&size.to_be_bytes());
    let base = name.rsplit('/').next().unwrap_or(name);
    let short_bytes = base.as_bytes();
    let short_len = short_bytes.len().min(12);
    buf[9..9 + short_len].copy_from_slice(&short_bytes[..short_len]);
    if long {
        let long_bytes = base.as_bytes();
        let long_len = long_bytes.len().min(255);
        buf[SHORT_INFO_LEN..SHORT_INFO_LEN + long_len].copy_from_slice(&long_bytes[..long_len]);
    }
    buf
}

impl GameDrive {
    pub(super) fn push_name_byte(&mut self, byte: u8) {
        let Some(store) = self.files.as_mut() else {
            return;
        };
        if self.state.name_len == u8::MAX {
            return;
        }
        let len = usize::from(self.state.name_len);
        if len >= MAX_NAME_LEN {
            self.state.name_len = u8::MAX;
            return;
        }
        let wrote = store.write_aux(NAME_AUX_OFFSET + len, &[byte]);
        debug_assert!(wrote);
        self.state.name_len = u8::try_from(len + 1).unwrap_or(u8::MAX);
    }

    fn take_name(&mut self) -> Option<Vec<u8>> {
        let len = core::mem::take(&mut self.state.name_len);
        if len == u8::MAX {
            return None;
        }
        let store = self.files.as_ref()?;
        store
            .aux_bytes(NAME_AUX_OFFSET, usize::from(len))
            .map(<[u8]>::to_vec)
    }

    pub(super) fn peek_data_byte(&self) -> u8 {
        let Some(store) = self.files.as_ref() else {
            return 0;
        };
        match self.state.xfer_kind {
            XFER_FILE_READ if self.state.xfer_rem > 0 => self
                .state
                .handles
                .as_slice()
                .get(usize::from(self.state.xfer_handle))
                .and_then(|handle| store.read_byte(handle.slot, handle.pos))
                .unwrap_or(0),
            XFER_INFO_READ if self.state.info_pos < self.state.info_len => store
                .aux_bytes(INFO_AUX_OFFSET + usize::from(self.state.info_pos), 1)
                .map_or(0, |b| b[0]),
            _ => 0,
        }
    }

    pub(super) fn read_data_byte(&mut self) -> u8 {
        let byte = self.peek_data_byte();
        match self.state.xfer_kind {
            XFER_FILE_READ if self.state.xfer_rem > 0 => {
                if let Some(handle) = self
                    .state
                    .handles
                    .as_mut_slice()
                    .get_mut(usize::from(self.state.xfer_handle))
                {
                    handle.pos = handle.pos.saturating_add(1);
                }
                self.state.xfer_rem -= 1;
                if self.state.xfer_rem == 0 {
                    self.state.xfer_kind = XFER_NONE;
                }
            }
            XFER_INFO_READ if self.state.info_pos < self.state.info_len => {
                self.state.info_pos += 1;
                self.state.xfer_rem = self.state.xfer_rem.saturating_sub(1);
                if self.state.info_pos == self.state.info_len {
                    self.state.xfer_kind = XFER_NONE;
                }
            }
            _ => {}
        }
        byte
    }

    pub(super) fn write_data_byte(&mut self, byte: u8) {
        if self.state.xfer_kind != XFER_FILE_WRITE || self.state.xfer_rem == 0 {
            return;
        }
        let Some(handle) = self
            .state
            .handles
            .as_mut_slice()
            .get_mut(usize::from(self.state.xfer_handle))
        else {
            self.state.xfer_kind = XFER_NONE;
            self.state.xfer_rem = 0;
            return;
        };
        if handle.kind != HANDLE_FILE || handle.mode & MODE_WRITE == 0 {
            self.state.xfer_kind = XFER_NONE;
            self.state.xfer_rem = 0;
            return;
        }
        if let Some(store) = self.files.as_mut()
            && store.write_at(&mut self.state.files, handle.slot, handle.pos, &[byte])
        {
            handle.pos = handle.pos.saturating_add(1);
        }
        self.state.xfer_rem -= 1;
        if self.state.xfer_rem == 0 {
            self.state.xfer_kind = XFER_NONE;
        }
    }

    fn alloc_handle(&self) -> Option<usize> {
        self.state
            .handles
            .iter()
            .position(|h| h.kind == HANDLE_FREE)
    }

    fn stage_info(&mut self, name: &str, size: u32, long: bool) -> u32 {
        let Some(store) = self.files.as_mut() else {
            return u32::MAX;
        };
        let bytes = fill_info(name, size, long);
        let wrote = store.write_aux(INFO_AUX_OFFSET, &bytes);
        debug_assert!(wrote);
        let len = u16::try_from(bytes.len()).expect("info buffer fits in u16");
        self.state.info_pos = 0;
        self.state.info_len = len;
        self.state.xfer_kind = XFER_INFO_READ;
        self.state.xfer_rem = u32::from(len);
        self.state.service_arg1 = u32::from(len);
        0
    }

    fn open_file(&mut self, mode: u32) -> u32 {
        let Some(raw) = self.take_name() else {
            return u32::MAX;
        };
        let Some(path) = normalize_file_path(&raw) else {
            return u32::MAX;
        };
        let Some(handle_idx) = self.alloc_handle() else {
            return u32::MAX;
        };
        let Some(store) = self.files.as_mut() else {
            return u32::MAX;
        };
        let access = u8::try_from(mode & 3).unwrap_or(0);
        if access == 0 {
            return u32::MAX;
        }
        let create_flags = mode & 0x3c;
        let existing = store.find(&self.state.files, &path);
        let (slot, start_pos) = match create_flags {
            0x00 => {
                let Some(slot) = existing else {
                    return u32::MAX;
                };
                (slot, 0)
            }
            0x04 => {
                if existing.is_some() {
                    return u32::MAX;
                }
                let Some(slot) = store.create_new(&mut self.state.files, &path) else {
                    return u32::MAX;
                };
                (slot, 0)
            }
            0x08 => {
                let Some(slot) = store.create_or_truncate(&mut self.state.files, &path) else {
                    return u32::MAX;
                };
                (slot, 0)
            }
            0x10 => {
                let slot = match existing {
                    Some(slot) => slot,
                    None => match store.create_new(&mut self.state.files, &path) {
                        Some(slot) => slot,
                        None => return u32::MAX,
                    },
                };
                (slot, 0)
            }
            0x30 => {
                let slot = match existing {
                    Some(slot) => slot,
                    None => match store.create_new(&mut self.state.files, &path) {
                        Some(slot) => slot,
                        None => return u32::MAX,
                    },
                };
                let pos = store.entry(slot).map_or(0, |e| e.len);
                (slot, pos)
            }
            _ => return u32::MAX,
        };
        self.state.handles[handle_idx] = Handle {
            kind: HANDLE_FILE,
            slot,
            mode: access,
            pos: start_pos,
        };
        u32::try_from(handle_idx).expect("handle fits in u32")
    }

    fn close_handle(&mut self, handle: u32, expected_kind: u8) -> u32 {
        let Ok(idx) = usize::try_from(handle) else {
            return u32::MAX;
        };
        let Some(slot) = self.state.handles.get_mut(idx) else {
            return u32::MAX;
        };
        if slot.kind != expected_kind {
            return u32::MAX;
        }
        *slot = Handle::FREE;
        if usize::from(self.state.xfer_handle) == idx
            && matches!(self.state.xfer_kind, XFER_FILE_READ | XFER_FILE_WRITE)
        {
            self.state.xfer_kind = XFER_NONE;
            self.state.xfer_rem = 0;
        }
        0
    }

    fn seek_file(&mut self, origin: u16, handle: u16, offset: i32) -> u32 {
        let idx = usize::from(handle);
        let Some(entry_handle) = self.state.handles.as_slice().get(idx).copied() else {
            return u32::MAX;
        };
        if entry_handle.kind != HANDLE_FILE {
            return u32::MAX;
        }
        let Some(file_len) = self
            .files
            .as_ref()
            .and_then(|s| s.entry(entry_handle.slot))
            .map(|e| e.len)
        else {
            return u32::MAX;
        };
        let base = match origin {
            0 => 0_i64,
            1 => i64::from(entry_handle.pos),
            2 => i64::from(file_len),
            _ => return u32::MAX,
        };
        let target = base + i64::from(offset);
        if target < 0 || target > i64::from(file_len) {
            return u32::MAX;
        }
        self.state.handles[idx].pos = u32::try_from(target).expect("checked within file_len");
        0
    }

    fn start_read(&mut self, method: u16, handle: u16, size: u32) -> u32 {
        if method != 0 {
            return u32::MAX;
        }
        let idx = usize::from(handle);
        let Some(entry_handle) = self.state.handles.as_slice().get(idx).copied() else {
            return u32::MAX;
        };
        if entry_handle.kind != HANDLE_FILE || entry_handle.mode & MODE_READ == 0 {
            return u32::MAX;
        }
        let Some(file_len) = self
            .files
            .as_ref()
            .and_then(|s| s.entry(entry_handle.slot))
            .map(|e| e.len)
        else {
            return u32::MAX;
        };
        let avail = file_len.saturating_sub(entry_handle.pos);
        let count = size.min(avail);
        self.state.xfer_handle = u8::try_from(idx).expect("idx < MAX_HANDLES");
        self.state.xfer_rem = count;
        self.state.xfer_kind = if count > 0 { XFER_FILE_READ } else { XFER_NONE };
        self.state.service_arg1 = count;
        0
    }

    fn start_write(&mut self, handle: u32, size: u32) -> u32 {
        let Ok(idx) = usize::try_from(handle) else {
            return u32::MAX;
        };
        let Some(entry_handle) = self.state.handles.as_slice().get(idx).copied() else {
            return u32::MAX;
        };
        if entry_handle.kind != HANDLE_FILE || entry_handle.mode & MODE_WRITE == 0 {
            return u32::MAX;
        }
        let Some(end_pos) = entry_handle.pos.checked_add(size) else {
            return u32::MAX;
        };
        if (end_pos as usize) > DATA_LEN {
            return u32::MAX;
        }
        // Pre-verify capacity against remaining total store space.
        let Some(store) = self.files.as_ref() else {
            return u32::MAX;
        };
        let Some(entry) = store.entry(entry_handle.slot) else {
            return u32::MAX;
        };
        let other_bytes: usize = (0..self.state.files.file_count)
            .filter(|&s| s != entry_handle.slot)
            .filter_map(|s| store.entry(s))
            .map(|e| e.len as usize)
            .sum();
        let new_len = (entry.len.max(end_pos)) as usize;
        if other_bytes + new_len > DATA_LEN {
            return u32::MAX;
        }
        self.state.xfer_handle = u8::try_from(idx).expect("idx < MAX_HANDLES");
        self.state.xfer_rem = size;
        self.state.xfer_kind = if size > 0 { XFER_FILE_WRITE } else { XFER_NONE };
        self.state.service_arg1 = size;
        0
    }

    fn file_info(&mut self, long: bool) -> u32 {
        let Some(raw) = self.take_name() else {
            return u32::MAX;
        };
        let Some(path) = normalize_file_path(&raw) else {
            return u32::MAX;
        };
        let Some((name, len)) = self.files.as_ref().and_then(|store| {
            let slot = store.find(&self.state.files, &path)?;
            let entry = store.entry(slot)?;
            Some((entry.name, entry.len))
        }) else {
            return u32::MAX;
        };
        self.stage_info(&name, len, long)
    }

    fn open_dir(&mut self) -> u32 {
        let Some(raw) = self.take_name() else {
            return u32::MAX;
        };
        let Some(prefix) = normalize_dir_path(&raw) else {
            return u32::MAX;
        };
        let Some(handle_idx) = self.alloc_handle() else {
            return u32::MAX;
        };
        let Some(store) = self.files.as_mut() else {
            return u32::MAX;
        };
        let mut buf = [0u8; MAX_NAME_LEN];
        let bytes = prefix.as_bytes();
        buf[..bytes.len()].copy_from_slice(bytes);
        let wrote = store.write_aux(DIR_AUX_OFFSET + handle_idx * MAX_NAME_LEN, &buf);
        debug_assert!(wrote);
        self.state.handles[handle_idx] = Handle {
            kind: HANDLE_DIR,
            slot: u8::try_from(bytes.len()).expect("prefix fits in MAX_NAME_LEN"),
            mode: 0,
            pos: 0,
        };
        u32::try_from(handle_idx).expect("handle fits in u32")
    }

    fn read_dir(&mut self, long: bool, handle: u16) -> u32 {
        let idx = usize::from(handle);
        let Some(dir_handle) = self.state.handles.as_slice().get(idx).copied() else {
            return u32::MAX;
        };
        if dir_handle.kind != HANDLE_DIR {
            return u32::MAX;
        }
        let Some((name, len)) = self.files.as_ref().and_then(|store| {
            let prefix_bytes = store.aux_bytes(
                DIR_AUX_OFFSET + idx * MAX_NAME_LEN,
                usize::from(dir_handle.slot),
            )?;
            let prefix = core::str::from_utf8(prefix_bytes).ok()?;
            let list = store.list_dir(&self.state.files, prefix);
            list.into_iter().nth(dir_handle.pos as usize)
        }) else {
            return u32::MAX;
        };
        self.state.handles[idx].pos = dir_handle.pos.saturating_add(1);
        self.stage_info(&name, len, long)
    }

    /// Run a function with its argument in the service port.
    pub(super) fn call(&mut self, function: u16) {
        let argument = self.state.service;
        let arg1 = self.state.service_arg1;
        let [high, low] =
            [argument >> 16, argument & 0xffff].map(|half| u16::try_from(half).unwrap_or_default());
        let attached = self.files.is_some();
        self.state.service = match function {
            3 => u32::from(VERSION),
            4 => {
                self.enable_writes(low != 0);
                0
            }
            5 => {
                self.set_page(high, low);
                0
            }
            6 => {
                for page in 0..6 {
                    let bank = (argument >> (4 * u32::from(page))) & 15;
                    self.set_page(page, u16::try_from(bank).unwrap_or_default());
                }
                0
            }
            9 => u32::from(attached),
            10 if attached => self.open_file(argument),
            11 if attached => self.close_handle(argument, HANDLE_FILE),
            12 if attached => self.seek_file(high, low, i32::from_ne_bytes(arg1.to_ne_bytes())),
            13 if attached => self.start_read(high, low, arg1),
            14 if attached => self.start_write(argument, arg1),
            15 if attached => usize::try_from(argument)
                .ok()
                .and_then(|idx| self.state.handles.as_slice().get(idx))
                .filter(|h| h.kind == HANDLE_FILE)
                .map_or(u32::MAX, |h| h.pos),
            16 if attached => usize::try_from(argument)
                .ok()
                .and_then(|idx| self.state.handles.as_slice().get(idx))
                .filter(|h| h.kind == HANDLE_FILE)
                .and_then(|h| self.files.as_ref()?.entry(h.slot))
                .map_or(u32::MAX, |e| e.len),
            17 if attached => 0,
            20 if attached => self.file_info(argument & 1 != 0),
            21 if attached => self.open_dir(),
            22 if attached => self.read_dir(high & 1 != 0, low),
            23 if attached => self.close_handle(argument, HANDLE_DIR),
            7 | 8 | 10..=17 | 20..=23 => {
                self.state.name_len = 0;
                u32::MAX
            }
            _ => 0,
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::host_files::HostFileImage;
    use alloc::string::String;
    use top_state::MemId;

    fn board_with_files(entries: &[(&str, &[u8])]) -> GameDrive {
        let mut drive = GameDrive::new(
            &[],
            &block(),
            [0x0112, 0x0103],
            1_000_000,
            MemId {
                path: [6, 2, 0, 0],
                key: 16,
            },
        )
        .unwrap();
        let image = HostFileImage::from_entries(entries).unwrap();
        drive.attach_host_files(
            MemId {
                path: [6, 2, 0, 0],
                key: 17,
            },
            &image,
        );
        drive
    }

    fn call_fn(drive: &mut GameDrive, func: u16, d0: u32, d1: u32, name: Option<&[u8]>) -> u32 {
        if let Some(bytes) = name {
            for &b in bytes {
                drive.write_register(NAME_BYTE, u16::from(b), 0);
            }
        }
        drive.write_register(ARGUMENT_HIGH, u16::try_from(d0 >> 16).unwrap(), 0);
        drive.write_register(ARGUMENT_LOW, u16::try_from(d0 & 0xffff).unwrap(), 0);
        drive.write_register(ARG1_HIGH, u16::try_from(d1 >> 16).unwrap(), 0);
        drive.write_register(ARG1_LOW, u16::try_from(d1 & 0xffff).unwrap(), 0);
        drive.write_register(CALL, func, 0);
        let hi = drive.read_register(ARGUMENT_HIGH, 0).unwrap();
        let lo = drive.read_register(ARGUMENT_LOW, 0).unwrap();
        u32::from(hi) << 16 | u32::from(lo)
    }

    #[test]
    fn gamedrive_append_can_fill_the_card_without_losing_accepted_bytes() {
        let large = alloc::vec![0x42; DATA_LEN - 4];
        let mut drive = board_with_files(&[("a", &large), ("b", b"!")]);
        let handle = call_fn(&mut drive, 10, 0x32, 0, Some(b"a"));
        assert_eq!(handle, 0);
        assert_eq!(call_fn(&mut drive, 14, handle, 4, None), u32::MAX);
        assert_eq!(call_fn(&mut drive, 14, handle, 3, None), 0);
        for &byte in b"END" {
            drive.write_register(DATA_BYTE, u16::from(byte), 0);
        }
        assert_eq!(
            call_fn(&mut drive, 15, handle, 0, None) as usize,
            DATA_LEN - 1
        );
        let files = drive.export_files().unwrap();
        assert_eq!(&files[0].1[..large.len()], &large);
        assert_eq!(&files[0].1[large.len()..], b"END");
        assert_eq!(files[1].1, b"!");
    }

    #[test]
    fn every_entry_branches_to_its_own_function() {
        let block = block();
        let word = |at: usize| u16::from_be_bytes([block[at], block[at + 1]]);
        assert!(block.len() <= 4096, "GDBIOS must fit in 4 KiB DRAM buffer");
        assert_eq!([word(0), word(2)], [0x0100, 26]);
        for function in 1..=26 {
            let entry = usize::from(4 * function);
            assert_eq!(word(entry), 0x6000);
            let stub = entry + 2 + usize::from(word(entry + 2));
            assert!(stub < block.len());
            if function == PRINT {
                assert_eq!([word(stub + 2), word(stub + 10)], [0x6708, 0x60f4]);
                assert_eq!(word(stub + 12), 0x4e75);
            }
        }
    }

    #[test]
    fn files_and_directories_work_when_attached_and_fail_when_detached() {
        let mut detached = GameDrive::new(
            &[],
            &block(),
            [0x0112, 0x0103],
            1_000_000,
            MemId {
                path: [6, 2, 0, 0],
                key: 16,
            },
        )
        .unwrap();
        assert_eq!(call_fn(&mut detached, 9, 0, 0, None), 0);
        assert_eq!(call_fn(&mut detached, 10, 1, 0, Some(b"a.bin")), u32::MAX);

        let mut drive = board_with_files(&[("b.bin", b"hello"), ("a.bin", b"top")]);
        assert_eq!(call_fn(&mut drive, 9, 0, 0, None), 1);

        // Path jail rejects traversal.
        assert_eq!(call_fn(&mut drive, 10, 1, 0, Some(b"../a.bin")), u32::MAX);
        assert_eq!(call_fn(&mut drive, 10, 1, 0, Some(b"/a.bin")), u32::MAX);

        // Open, size, seek, read, close existing file.
        let h = call_fn(&mut drive, 10, 1, 0, Some(b"b.bin"));
        assert_eq!(h, 0);
        assert_eq!(call_fn(&mut drive, 16, h, 0, None), 5);
        assert_eq!(call_fn(&mut drive, 12, h, 2, None), 0);
        assert_eq!(call_fn(&mut drive, 15, h, 0, None), 2);
        assert_eq!(call_fn(&mut drive, 13, h, 10, None), 0);
        let count = u32::from(drive.read_register(ARG1_HIGH, 0).unwrap()) << 16
            | u32::from(drive.read_register(ARG1_LOW, 0).unwrap());
        assert_eq!(count, 3);
        let read: Vec<u8> = (0..count)
            .map(|_| drive.read_register(DATA_BYTE, 0).unwrap().to_be_bytes()[1])
            .collect();
        assert_eq!(read, b"llo");
        assert_eq!(call_fn(&mut drive, 11, h, 0, None), 0);

        // Create and write a new file.
        let wh = call_fn(&mut drive, 10, 0x08 | 0x02, 0, Some(b"out.dat"));
        assert_eq!(wh, 0);
        assert_eq!(call_fn(&mut drive, 14, wh, 4, None), 0);
        for &b in b"JAG!" {
            drive.write_register(DATA_BYTE, u16::from(b), 0);
        }
        assert_eq!(call_fn(&mut drive, 11, wh, 0, None), 0);

        // Directory listing is sorted deterministically: a.bin, b.bin, out.dat.
        let dh = call_fn(&mut drive, 21, 0, 0, Some(b""));
        assert_eq!(dh, 0);
        let mut names = Vec::new();
        while call_fn(&mut drive, 22, dh, 0, None) == 0 {
            let mut info = [0u8; SHORT_INFO_LEN];
            for byte in &mut info {
                *byte = drive.read_register(DATA_BYTE, 0).unwrap().to_be_bytes()[1];
            }
            let end = info[9..].iter().position(|&b| b == 0).unwrap_or(13);
            names.push(String::from_utf8(info[9..9 + end].to_vec()).unwrap());
        }
        assert_eq!(names, ["a.bin", "b.bin", "out.dat"]);
        assert_eq!(call_fn(&mut drive, 23, dh, 0, None), 0);

        // Export matches expected sorted contents.
        assert_eq!(
            drive.export_files().unwrap(),
            alloc::vec![
                (String::from("a.bin"), b"top".to_vec()),
                (String::from("b.bin"), b"hello".to_vec()),
                (String::from("out.dat"), b"JAG!".to_vec()),
            ]
        );
    }
}
