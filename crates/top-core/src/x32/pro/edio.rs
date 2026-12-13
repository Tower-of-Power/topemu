// SPDX-License-Identifier: MPL-2.0
//! Bounded virtual SD service (ram-carts.md §6, single-source F).
//! The host prepares bytes once. Neither port access nor restore opens a path.

use alloc::{boxed::Box, string::String, vec::Vec};
use sha2::{Digest, Sha256};
use top_state::{MemBlock, MemClass, MemId, pod_struct};

use super::ProLoadError;

pub const MAX_CARD_BYTES: usize = 16 * 1024 * 1024;
pub const MAX_FILES: usize = 64;
const PATH: usize = 255;
const REQUEST: usize = PATH + 7;
const BLOCK: u32 = 1024;
const NAMES_BYTES: usize = PATH * MAX_FILES;
const REPLIES: usize = 16;
const REPLY_SLACK: usize = 4096;

#[derive(Clone)]
pub struct SdFile {
    pub path: String,
    pub data: Box<[u8]>,
}

#[derive(Clone)]
pub struct VirtualSd {
    pub capacity: usize,
    pub rom_path: String,
    pub files: Vec<SdFile>,
}

#[derive(Clone, Copy)]
struct Entry {
    start: u32,
    len: u32,
    path_len: u8,
}

const EMPTY: Entry = Entry {
    start: 0,
    len: 0,
    path_len: 0,
};
pod_struct!(Entry { 1 => start: u32, 2 => len: u32, 3 => path_len: u8 });

fn name_offset(mem: &MemBlock, i: usize) -> usize {
    mem.len() - NAMES_BYTES + i * PATH
}

#[derive(Clone, Copy, Default)]
struct Handle {
    entry: u8,
    position: u32,
    writable: bool,
    append: bool,
}
pod_struct!(Handle { 1 => entry: u8, 2 => position: u32, 3 => writable: bool, 4 => append: bool });

#[derive(Clone, Copy, Default)]
struct Write {
    position: u32,
    remaining: u32,
    buffered: u16,
}
pod_struct!(Write { 1 => position: u32, 2 => remaining: u32, 3 => buffered: u16 });

#[derive(Clone, Copy, Default)]
struct Reply {
    bytes: u32,
    zeros: u32,
}
pod_struct!(Reply { 1 => bytes: u32, 2 => zeros: u32 });

#[derive(Clone, Copy)]
pub(super) struct State {
    timer: u16,
    status: u8,
    request: [u8; REQUEST],
    request_len: u16,
    discard: u16,
    entries: [Entry; MAX_FILES],
    handle: Option<Handle>,
    write: Option<Write>,
    replies: [Reply; REPLIES],
    reply_head: u8,
    reply_count: u8,
    reply_read: u32,
    reply_end: u32,
}
pod_struct!(State {
    1 => timer: u16, 2 => status: u8, 3 => request: [u8; REQUEST], 4 => request_len: u16,
    5 => discard: u16, 6 => entries: [Entry; MAX_FILES], 7 => handle: Option<Handle>,
    8 => write: Option<Write>, 9 => replies: [Reply; REPLIES], 10 => reply_head: u8,
    11 => reply_count: u8, 12 => reply_read: u32, 13 => reply_end: u32,
});

impl Default for State {
    fn default() -> Self {
        Self {
            timer: 0,
            status: 0,
            request: [0; REQUEST],
            request_len: 0,
            discard: 0,
            entries: [EMPTY; MAX_FILES],
            handle: None,
            write: None,
            replies: [Reply::default(); REPLIES],
            reply_head: 0,
            reply_count: 0,
            reply_read: 0,
            reply_end: 0,
        }
    }
}

#[derive(Clone)]
pub(super) struct Config {
    present: bool,
    capacity: usize,
    rom_path: String,
}

impl Config {
    pub(super) fn identity(&self, bytes: &MemBlock, hash: &mut Sha256) {
        hash.update([u8::from(self.present)]);
        hash.update((self.capacity as u64).to_le_bytes());
        hash.update((self.rom_path.len() as u64).to_le_bytes());
        hash.update(self.rom_path.as_bytes());
        hash.update(&bytes.bytes()[..self.capacity]);
    }

    fn reply_base(&self) -> usize {
        self.capacity + BLOCK as usize
    }
}

// Guest names stay inside the prepared card. Empty components and traversal
// are rejected identically for imported entries and guest requests.
fn path(bytes: &[u8]) -> Option<&[u8]> {
    let bytes = bytes.strip_prefix(b"/").unwrap_or(bytes);
    (!bytes.is_empty()
        && bytes.len() <= PATH
        && core::str::from_utf8(bytes).is_ok()
        && bytes.split(|&b| b == b'/').all(|c| {
            !c.is_empty()
                && c != b"."
                && c != b".."
                && !c.contains(&0)
                && !c.contains(&b'\\')
                && !c.contains(&b':')
        }))
    .then_some(bytes)
}

pub(super) fn prepare(sd: Option<VirtualSd>) -> Result<(Config, MemBlock, State), ProLoadError> {
    let present = sd.is_some();
    let mut sd = sd.unwrap_or_else(|| VirtualSd {
        capacity: 0,
        rom_path: "/SHFX.32X".into(),
        files: Vec::new(),
    });
    if sd.capacity > MAX_CARD_BYTES
        || sd.files.len() > MAX_FILES
        || path(sd.rom_path.as_bytes()).is_none()
    {
        return Err(ProLoadError::InvalidSdCard);
    }
    let config = Config {
        present,
        capacity: sd.capacity,
        rom_path: sd.rom_path,
    };
    let mut bytes = MemBlock::new(
        MemId {
            path: *b"xpro",
            key: 2,
        },
        MemClass::Volatile,
        2 * config.capacity + BLOCK as usize + REPLY_SLACK + NAMES_BYTES,
    );
    let mut state = State::default();
    sd.files.sort_unstable_by(|a, b| {
        a.path
            .trim_start_matches('/')
            .cmp(b.path.trim_start_matches('/'))
    });
    let mut used = 0;
    for (i, file) in sd.files.into_iter().enumerate() {
        let name = path(file.path.as_bytes()).ok_or(ProLoadError::InvalidSdCard)?;
        if state.find(name, &bytes).is_some() || file.data.len() > config.capacity - used {
            return Err(ProLoadError::InvalidSdCard);
        }
        state.entries[i] = Entry {
            start: u32::try_from(used).unwrap(),
            len: u32::try_from(file.data.len()).unwrap(),
            path_len: u8::try_from(name.len()).unwrap(),
        };
        assert!(bytes.write(name_offset(&bytes, i), name));
        assert!(bytes.write(used, &file.data));
        used += file.data.len();
    }
    Ok((config, bytes, state))
}

impl State {
    pub(super) fn identity(&self, mem: &MemBlock, hash: &mut Sha256) {
        for (i, entry) in self
            .entries
            .iter()
            .enumerate()
            .filter(|(_, e)| e.path_len != 0)
        {
            hash.update([entry.path_len]);
            hash.update(self.name(mem, i));
            hash.update(entry.len.to_le_bytes());
        }
    }

    fn name<'a>(&self, mem: &'a MemBlock, i: usize) -> &'a [u8] {
        let start = name_offset(mem, i);
        &mem.bytes()[start..start + usize::from(self.entries[i].path_len)]
    }

    pub(super) fn valid(&self, config: &Config) -> bool {
        if usize::from(self.request_len) >= REQUEST
            || usize::from(self.reply_count) > REPLIES
            || usize::from(self.reply_head) >= REPLIES
            || self.reply_read > self.reply_end
            || self.reply_end as usize > config.capacity + REPLY_SLACK
        {
            return false;
        }
        let mut used = 0_u64;
        for entry in &self.entries {
            if entry.path_len == 0 {
                if entry.len != 0 || entry.start != 0 {
                    return false;
                }
                continue;
            }
            if !config.present || u64::from(entry.start) != used {
                return false;
            }
            used += u64::from(entry.len);
        }
        if used > config.capacity as u64
            || self.replies().map(|r| u64::from(r.bytes)).sum::<u64>()
                != u64::from(self.reply_end - self.reply_read)
            || self.handle.is_some_and(|h| {
                self.entries
                    .get(usize::from(h.entry))
                    .is_none_or(|e| e.path_len == 0)
                    || h.append && !h.writable
            })
        {
            return false;
        }
        self.write.is_none_or(|w| {
            self.handle.is_some_and(|h| {
                let entry = self.entries[usize::from(h.entry)];
                let end = u64::from(w.position) + u64::from(w.remaining);
                w.remaining != 0
                    && u32::from(w.buffered) < w.remaining.min(BLOCK)
                    && if h.writable {
                        used + end.saturating_sub(u64::from(entry.len)) <= config.capacity as u64
                    } else {
                        w.position == h.position
                    }
            })
        })
    }

    fn used(&self) -> usize {
        self.entries.iter().map(|e| e.len as usize).sum()
    }

    fn find(&self, name: &[u8], mem: &MemBlock) -> Option<usize> {
        (0..self.entries.len()).find(|&i| self.name(mem, i) == name)
    }

    fn replies(&self) -> impl Iterator<Item = &Reply> {
        (0..usize::from(self.reply_count))
            .map(|n| &self.replies[(usize::from(self.reply_head) + n) % REPLIES])
    }

    pub(super) fn read(&mut self, addr: u32, mem: &MemBlock, config: &Config) -> Option<u16> {
        let word = match addr & !1 {
            0xa1_30d0 => {
                let mut byte = 0;
                if self.reply_count != 0 {
                    let head = usize::from(self.reply_head);
                    let front = &mut self.replies[head];
                    if front.bytes != 0 {
                        let base = config.reply_base();
                        byte = mem.bytes()[base + self.reply_read as usize];
                        self.reply_read += 1;
                        front.bytes -= 1;
                    } else {
                        front.zeros = front.zeros.saturating_sub(1);
                    }
                    if front.bytes == 0 && front.zeros == 0 {
                        self.reply_head = u8::try_from((head + 1) % REPLIES).unwrap();
                        self.reply_count -= 1;
                    }
                    if self.reply_count == 0 {
                        self.reply_read = 0;
                        self.reply_end = 0;
                    }
                }
                u16::from_be_bytes([byte; 2])
            }
            0xa1_30d2 => {
                let available: u64 = self
                    .replies()
                    .map(|r| u64::from(r.bytes) + u64::from(r.zeros))
                    .sum();
                if available == 0 {
                    0x8000
                } else {
                    u16::try_from(available.min(0x7ff)).unwrap()
                }
            }
            0xa1_30d4 => 0x55a1,
            0xa1_30d6 => {
                let timer = self.timer;
                self.timer = timer.wrapping_add(1);
                timer
            }
            _ => return None,
        };
        Some(word)
    }

    fn reply(&mut self, bytes: &[u8], zeros: u32, mem: &mut MemBlock, config: &Config) {
        let tail = (usize::from(self.reply_head) + usize::from(self.reply_count)) % REPLIES;
        let base = config.reply_base();
        if self.reply_end as usize + bytes.len() > mem.len() - NAMES_BYTES - base {
            let from = self.reply_read as usize;
            let stored = mem.bytes()[base + from..base + self.reply_end as usize].to_vec();
            assert!(mem.write(base, &stored));
            self.reply_end -= self.reply_read;
            self.reply_read = 0;
        }
        if usize::from(self.reply_count) == REPLIES
            || self.reply_end as usize + bytes.len() > mem.len() - NAMES_BYTES - base
        {
            return;
        }
        assert!(mem.write(base + self.reply_end as usize, bytes));
        let len = u32::try_from(bytes.len()).unwrap();
        self.reply_end += len;
        self.replies[tail] = Reply { bytes: len, zeros };
        self.reply_count += 1;
    }

    pub(super) fn send(&mut self, byte: u8, mem: &mut MemBlock, config: &Config) {
        if let Some(mut write) = self.write {
            let len = write.remaining.min(BLOCK);
            assert!(mem.set(config.capacity + usize::from(write.buffered), byte));
            write.buffered += 1;
            if u32::from(write.buffered) == len {
                let handle = self.handle.as_mut().unwrap();
                if handle.writable {
                    let i = usize::from(handle.entry);
                    let end = write.position + len;
                    handle.position = end;
                    let data =
                        mem.bytes()[config.capacity..config.capacity + len as usize].to_vec();
                    if end > self.entries[i].len {
                        self.resize(i, end, mem);
                    }
                    assert!(mem.write((self.entries[i].start + write.position) as usize, &data));
                    write.position = end;
                }
                // The fork consumes and grants each complete block even
                // when the open file rejects a host write.
                write.remaining -= len;
                write.buffered = 0;
                if write.remaining == 0 {
                    self.status = 0;
                    self.write = None;
                    return;
                }
                self.reply(&[0], 0, mem, config);
            }
            self.write = Some(write);
            return;
        }
        if self.discard != 0 {
            self.discard -= 1;
            return;
        }
        let len = usize::from(self.request_len);
        if len == 0 && byte != 0x2b {
            return;
        }
        if len == 1 && byte != 0xd4 || len == 3 && byte != !self.request[2] {
            self.request_len = u16::from(byte == 0x2b);
            return;
        }
        self.request[len] = byte;
        self.request_len += 1;
        if len < 3 {
            return;
        }
        let op = self.request[2];
        let path_at = match op {
            0xc5 | 0xc9 => 5,
            0xd0 | 0xd2 => 4,
            _ => 0,
        };
        let end = if path_at != 0 {
            if len < path_at + 1 {
                return;
            }
            let count = u16::from_be_bytes([self.request[path_at], self.request[path_at + 1]]);
            if usize::from(count) > PATH {
                self.discard = count;
                self.request_len = 0;
                self.status = 4;
                if op == 0xc9 {
                    self.handle = None;
                }
                if op == 0xd0 {
                    self.reply(&[4], 0, mem, config);
                }
                return;
            }
            path_at + 2 + usize::from(count)
        } else {
            match op {
                0x31 => 5,
                0xca | 0xcc | 0xcf => 8,
                _ => 4,
            }
        };
        if len + 1 < end {
            return;
        }
        let req = self.request;
        self.request_len = 0;
        let name = (path_at != 0)
            .then(|| path(&req[path_at + 2..end]))
            .flatten();
        let value = u32::from_be_bytes(req[4..8].try_into().unwrap());
        self.command(op, req[4], value, name, mem, config);
    }

    fn resize(&mut self, i: usize, len: u32, mem: &mut MemBlock) {
        let entry = self.entries[i];
        let from = (entry.start + entry.len) as usize;
        let dest = (entry.start + len) as usize;
        let used = self.used();
        let tail = mem.bytes()[from..used].to_vec();
        assert!(mem.write(dest, &tail));
        if dest > from {
            assert!(mem.fill(from, dest - from, 0));
        } else {
            assert!(mem.fill(dest + tail.len(), from - dest, 0));
        }
        self.entries[i].len = len;
        for entry in &mut self.entries[i + 1..] {
            if entry.path_len != 0 {
                entry.start =
                    entry.start - u32::try_from(from).unwrap() + u32::try_from(dest).unwrap();
            }
        }
    }

    fn open(&mut self, name: Option<&[u8]>, mode: u8, mem: &mut MemBlock) -> Option<Handle> {
        let name = name?;
        let writable = mode & 2 != 0;
        let truncate = writable && mode & 0x0c != 0;
        let append = writable && !truncate && mode & 0x10 != 0;
        let i = if let Some(i) = self.find(name, mem) {
            if truncate {
                self.resize(i, 0, mem);
            }
            i
        } else if truncate || append {
            let i = self.entries.iter().position(|e| e.path_len == 0)?;
            self.entries[i].start = u32::try_from(self.used()).unwrap();
            self.entries[i].path_len = u8::try_from(name.len()).unwrap();
            assert!(mem.write(name_offset(mem, i), name));
            i
        } else {
            return None;
        };
        Some(Handle {
            entry: u8::try_from(i).unwrap(),
            position: if append && mode & 0x30 != 0x10 {
                self.entries[i].len
            } else {
                0
            },
            writable,
            append,
        })
    }

    #[allow(clippy::too_many_lines)] // Keep the command table aligned with the spec.
    fn command(
        &mut self,
        op: u8,
        mode: u8,
        value: u32,
        name: Option<&[u8]>,
        mem: &mut MemBlock,
        cfg: &Config,
    ) {
        match op {
            0x10 => self.reply(&[0xa5, self.status], 0, mem, cfg),
            0xc5 => self.status = if cfg.present { 0 } else { 4 },
            0x31 => {
                let mut reply = Vec::from(u16::try_from(cfg.rom_path.len()).unwrap().to_be_bytes());
                reply.extend_from_slice(cfg.rom_path.as_bytes());
                self.reply(&reply, 0, mem, cfg);
                self.status = 0;
            }
            0xc9 => {
                self.handle = if cfg.present {
                    self.open(name, mode, mem)
                } else {
                    None
                };
                self.status = if self.handle.is_some() { 0 } else { 4 };
            }
            0xca => {
                if let Some(mut handle) = self.handle {
                    let entry = self.entries[usize::from(handle.entry)];
                    let count = value.min(entry.len.saturating_sub(handle.position));
                    let mut reply = Vec::with_capacity(count as usize + 1);
                    reply.push(0);
                    if count != 0 {
                        let from = (entry.start + handle.position) as usize;
                        reply.extend_from_slice(&mem.bytes()[from..from + count as usize]);
                        handle.position += count;
                        self.handle = Some(handle);
                    }
                    self.reply(&reply, value - count, mem, cfg);
                } else {
                    self.reply(&[4], 0, mem, cfg);
                }
            }
            0xcc => {
                if value == 0 {
                    self.status = 0;
                } else if let Some(h) = self.handle {
                    let entry = self.entries[usize::from(h.entry)];
                    let position = if h.append { entry.len } else { h.position };
                    let end = u64::from(position) + u64::from(value);
                    let growth = end.saturating_sub(u64::from(entry.len));
                    if !h.writable || growth <= (cfg.capacity - self.used()) as u64 {
                        self.write = Some(Write {
                            position,
                            remaining: value,
                            buffered: 0,
                        });
                        self.reply(&[0], 0, mem, cfg);
                    } else {
                        self.refuse_write(mem, cfg);
                    }
                } else {
                    self.refuse_write(mem, cfg);
                }
            }
            0xce => {
                self.handle = None;
                self.status = 0;
            }
            0xcf => {
                self.status = if let Some(handle) = &mut self.handle {
                    handle.position = value;
                    0
                } else {
                    4
                };
            }
            0xd0 => {
                let response = name.and_then(|n| self.find(n, mem)).map_or_else(
                    || alloc::vec![4],
                    |i| {
                        let entry = &self.entries[i];
                        let name = self.name(mem, i).rsplit(|&b| b == b'/').next().unwrap();
                        let mut reply = alloc::vec![0];
                        reply.extend_from_slice(&entry.len.to_be_bytes());
                        reply.extend_from_slice(&[0; 5]);
                        reply.extend_from_slice(&u16::try_from(name.len()).unwrap().to_be_bytes());
                        reply.extend_from_slice(name);
                        reply
                    },
                );
                self.reply(&response, 0, mem, cfg);
            }
            _ => self.status = 0,
        }
    }

    fn refuse_write(&mut self, mem: &mut MemBlock, cfg: &Config) {
        self.status = 4;
        self.reply(&[4], 0, mem, cfg);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;

    fn command(state: &mut State, mem: &mut MemBlock, cfg: &Config, op: u8, data: &[u8]) {
        for byte in [0x2b, 0xd4, op, !op]
            .into_iter()
            .chain(data.iter().copied())
        {
            state.send(byte, mem, cfg);
        }
    }

    fn rx(state: &mut State, mem: &MemBlock, cfg: &Config) -> u8 {
        state.read(0xa1_30d0, mem, cfg).unwrap().to_le_bytes()[0]
    }

    // Single-source F plus the Tower capacity policy in ram-carts.md §6.
    #[test]
    fn edio_grants_two_blocks_on_exact_fit_and_refuses_growth_atomically() {
        for free in [1024_usize, 1025] {
            let (cfg, mut mem, mut state) = prepare(Some(VirtualSd {
                capacity: 1 + free,
                rom_path: "/SHFX.32X".into(),
                files: vec![SdFile {
                    path: "save".into(),
                    data: vec![0x11].into(),
                }],
            }))
            .unwrap();
            command(&mut state, &mut mem, &cfg, 0xc9, b"\x12\0\x04save");
            command(&mut state, &mut mem, &cfg, 0xcc, &1025_u32.to_be_bytes());
            if free == 1024 {
                assert_eq!(rx(&mut state, &mem, &cfg), 4);
                assert!(state.write.is_none());
                assert_eq!(state.handle.unwrap().position, 0);
                assert_eq!(&mem.bytes()[..2], &[0x11, 0]);
                assert_eq!(state.entries[0].len, 1);
                command(&mut state, &mut mem, &cfg, 0x10, &[]);
                assert_eq!(rx(&mut state, &mem, &cfg), 0xa5);
                assert_eq!(rx(&mut state, &mem, &cfg), 4);
                continue;
            }

            assert_eq!(rx(&mut state, &mem, &cfg), 0);
            for _ in 0..1024 {
                state.send(0x22, &mut mem, &cfg);
            }
            assert_eq!(state.handle.unwrap().position, 1025);
            assert!(state.valid(&cfg));
            assert_eq!(rx(&mut state, &mem, &cfg), 0);
            state.send(0x33, &mut mem, &cfg);
            assert!(state.write.is_none());
            assert_eq!(state.entries[0].len, 1026);
            assert_eq!(mem.bytes()[1025], 0x33);
            command(&mut state, &mut mem, &cfg, 0xc9, b"\x02\0\x04save");
            command(&mut state, &mut mem, &cfg, 0xcc, &1_u32.to_be_bytes());
            assert_eq!(rx(&mut state, &mem, &cfg), 0);
            state.send(0x44, &mut mem, &cfg);
            assert_eq!(mem.bytes()[0], 0x44);
            command(&mut state, &mut mem, &cfg, 0xcf, &1025_u32.to_be_bytes());
            command(&mut state, &mut mem, &cfg, 0xca, &3_u32.to_be_bytes());
            assert_eq!(
                (0..4)
                    .map(|_| rx(&mut state, &mem, &cfg))
                    .collect::<Vec<_>>(),
                [0, 0x33, 0, 0]
            );
        }
    }
}
