// SPDX-License-Identifier: MPL-2.0
//! The host computer's side of the Skunkboard's console services.
//!
//! Notes 11 and 15 of the [board](super) give the two buffers and the format
//! of a block. The host polls the controller's RAM over USB, so nothing on the
//! console tells it that a block is ready.
//!
//! # Behaviour
//!
//! 1. **Opening.** A program that started finds 0 in both states and waits.
//!    The host tool writes `$FFFF` to both when it attaches. Later it also
//!    takes a state of 0 for a leftover of the start and frees the buffer.
//!    `official` \[1\].
//! 2. **Taking a block.** Any other state is a block. The host reads it, frees
//!    the buffer at once and acts on the block afterwards. More than 4064
//!    bytes count as 4064. `official` \[1\].
//! 3. **Text** ends at its first 0, although the length counts it.
//!    `official` \[1\]\[2\].
//! 4. **Asking for file data.** The state of command 6 is not the length of the
//!    block but the number of bytes the program wants. Even a one-byte
//!    request has the full four-byte command in controller RAM. `official` \[1\]\[2\].
//! 5. **Replying.** The reply goes into the other buffer, with its length as
//!    the state. The program takes it and writes 0. Only then does the host
//!    write `$FFFF` and look for blocks again. `official` \[1\]\[2\]. The board's
//!    notes say that the program writes `$FFFF` itself \[3\], so that is taken
//!    too.
//! 6. **A line of input** has no line end and counts a 0 behind it, so an
//!    empty line has length 1. Without a file, a reply to command 6 has length
//!    0. `official` \[1\].
//!
//! # References
//!
//! \[1\] `tursilion/skunk_jcp@eeded0ed2aee2fac3a3c19090539fe06c025d6cf`,
//! `jcp/jcp.c:1036-1175`, `:1401-1758`.
//!
//! \[2\] Same commit, `jcp/skunk.s:195-540`.
//!
//! \[3\] `tursilion/skunk_bios@8c132eacdd85f400ff7e5a74dd73e8d98702893e`,
//! `how it works.txt:63-90`.

use alloc::{vec, vec::Vec};
use top_state::Pod;

use super::{Mode, Skunkboard, ticks};
use crate::host_files::{
    HostFileError, MAX_INPUT_LINES, MAX_LINE_LEN, normalize_file_path, normalize_input_line,
};

/// The largest block.
pub const BLOCK_LEN: usize = 0xfe0;

/// Time between two polls: a USB frame. A program waits far longer.
pub(super) const POLL_MICROS: u64 = 1000;
/// Sentinel indicating no file is currently open.
pub(super) const NO_FILE: u8 = u8::MAX;
const INPUT_SLOT_LEN: usize = MAX_LINE_LEN + 1;

const BUFFERS: [usize; 2] = [0x1800, 0x2800];
const STATUS: usize = 0xfea;
const FREE: u16 = 0xffff;
const ESCAPE: [u8; 2] = [0xff; 2];

/// What the host remembers between polls.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod)]
#[repr(u8)]
pub enum Session {
    /// No request is open.
    #[default]
    Idle = 0,
    /// A request came in the buffer at `$1800` and has no reply yet.
    AskedFirst = 1,
    /// The same for the buffer at `$2800`.
    AskedSecond = 2,
    /// A reply waits in the buffer at `$1800`.
    ReplyFirst = 3,
    /// The same for the buffer at `$2800`.
    ReplySecond = 4,
}

/// A block from the program.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Block {
    /// Text, in the program's own character set. Empty for a command that does
    /// nothing.
    Text(Vec<u8>),
    /// The program ends the session.
    End,
    /// Wants a line of text and a 0 behind it in [`Skunkboard::reply`].
    ReadLine,
    /// Open a file to write. The name has no path.
    Create(Vec<u8>),
    /// Open a file to read. The name has no path.
    Open(Vec<u8>),
    Write(Vec<u8>),
    /// Wants at most this many bytes of the open file in
    /// [`Skunkboard::reply`]. An empty reply is the end or an error.
    Read(usize),
    Close,
    /// A command with no known meaning, which gets no reply.
    Unknown(u16),
}

impl Block {
    fn parse(bytes: &[u8]) -> Self {
        let Some((command, payload)) = bytes
            .strip_prefix(&ESCAPE)
            .and_then(|rest| rest.split_first_chunk())
        else {
            return Self::Text(until_zero(bytes).to_vec());
        };
        match u16::from_be_bytes(*command) {
            0 => Self::Text(Vec::new()),
            1 => Self::End,
            2 => Self::ReadLine,
            3 => Self::Create(file_name(payload)),
            4 => Self::Open(file_name(payload)),
            5 => Self::Write(payload.to_vec()),
            6 => Self::Read(bytes.len()),
            7 => Self::Close,
            other => Self::Unknown(other),
        }
    }

    const fn wants_reply(&self) -> bool {
        matches!(self, Self::ReadLine | Self::Read(_))
    }
}

fn until_zero(bytes: &[u8]) -> &[u8] {
    bytes.split(|&byte| byte == 0).next().unwrap_or_default()
}

/// The last part of a name that ends in 0.
fn file_name(payload: &[u8]) -> Vec<u8> {
    until_zero(payload)
        .rsplit(|byte| b"/\\:".contains(byte))
        .next()
        .unwrap_or_default()
        .to_vec()
}

pub(super) fn queue_input_line(board: &mut Skunkboard, raw: &[u8]) -> Result<(), HostFileError> {
    let Some(store) = board.files.as_mut() else {
        return Err(HostFileError::NotAttached);
    };
    if usize::from(board.state.input_count) >= MAX_INPUT_LINES {
        return Err(HostFileError::TooManyInputLines);
    }
    let line = normalize_input_line(raw).ok_or(HostFileError::InvalidInputLine)?;
    let slot = (usize::from(board.state.input_head) + usize::from(board.state.input_count))
        % MAX_INPUT_LINES;
    let mut record = [0u8; INPUT_SLOT_LEN];
    record[0] = u8::try_from(line.len()).expect("validated against MAX_LINE_LEN");
    record[1..=line.len()].copy_from_slice(&line);
    let wrote = store.write_aux(slot * INPUT_SLOT_LEN, &record);
    debug_assert!(wrote);
    board.state.input_count += 1;
    Ok(())
}

impl Skunkboard {
    /// Put a host with a console on the USB side. It shows text, answers a
    /// request for a line with a queued line (or an empty one), and serves
    /// files when [`Self::attach_host_files`] has been called.
    pub fn attach_host(&mut self) {
        if self.state.poll.is_none() {
            self.state.poll = Some(ticks(self.rate, POLL_MICROS));
        }
    }

    /// Text since the last call, each byte with the edge of its poll.
    pub fn take_text(&mut self) -> Vec<(u64, u8)> {
        self.text.take()
    }

    fn close_open_file(&mut self) {
        self.state.open_slot = NO_FILE;
        self.state.open_write = false;
        self.state.open_pos = 0;
    }

    fn pop_input_line(&mut self) -> Vec<u8> {
        let mut out = Vec::new();
        if self.state.input_count > 0
            && let Some(store) = self.files.as_ref()
        {
            let slot = usize::from(self.state.input_head);
            if let Some(record) = store.aux_bytes(slot * INPUT_SLOT_LEN, INPUT_SLOT_LEN) {
                let len = usize::from(record[0]).min(MAX_LINE_LEN);
                out.extend_from_slice(&record[1..=len]);
            }
            self.state.input_head =
                u8::try_from((slot + 1) % MAX_INPUT_LINES).expect("slot fits in u8");
            self.state.input_count -= 1;
        }
        out.push(0);
        out
    }

    pub(super) fn poll_until(&mut self, at: u64) {
        let Some(due) = self.state.poll.filter(|&due| due <= at) else {
            return;
        };
        let period = ticks(self.rate, POLL_MICROS);
        self.state.poll =
            Some(due.saturating_add(((at - due) / period + 1).saturating_mul(period)));
        let mut session = self.state.session;
        while let Some(block) = self.poll_host(&mut session) {
            let reply: Vec<u8> = match block {
                Block::Text(text) => {
                    self.text.extend(due, &text);
                    continue;
                }
                Block::ReadLine => self.pop_input_line(),
                Block::Create(name) => {
                    self.close_open_file();
                    if let (Some(store), Some(path)) =
                        (self.files.as_mut(), normalize_file_path(&name))
                        && let Some(slot) = store.create_or_truncate(&mut self.state.files, &path)
                    {
                        self.state.open_slot = slot;
                        self.state.open_write = true;
                        self.state.open_pos = 0;
                    }
                    continue;
                }
                Block::Open(name) => {
                    self.close_open_file();
                    if let (Some(store), Some(path)) =
                        (self.files.as_ref(), normalize_file_path(&name))
                        && let Some(slot) = store.find(&self.state.files, &path)
                    {
                        self.state.open_slot = slot;
                        self.state.open_write = false;
                        self.state.open_pos = 0;
                    }
                    continue;
                }
                Block::Write(data) => {
                    if self.state.open_slot != NO_FILE
                        && self.state.open_write
                        && let Some(store) = self.files.as_mut()
                        && store.write_at(
                            &mut self.state.files,
                            self.state.open_slot,
                            self.state.open_pos,
                            &data,
                        )
                    {
                        self.state.open_pos = self
                            .state
                            .open_pos
                            .saturating_add(u32::try_from(data.len()).unwrap_or(u32::MAX));
                    }
                    continue;
                }
                Block::Read(wanted) => {
                    if self.state.open_slot != NO_FILE
                        && !self.state.open_write
                        && let Some(store) = self.files.as_ref()
                    {
                        let mut buf = vec![0u8; wanted.min(BLOCK_LEN)];
                        let read =
                            store.read_at(self.state.open_slot, self.state.open_pos, &mut buf);
                        buf.truncate(read);
                        self.state.open_pos = self
                            .state
                            .open_pos
                            .saturating_add(u32::try_from(read).unwrap_or(u32::MAX));
                        buf
                    } else {
                        Vec::new()
                    }
                }
                Block::Close | Block::End => {
                    self.close_open_file();
                    continue;
                }
                Block::Unknown(_) => continue,
            };
            // The next poll looks at the reply, not this one: a length of 0
            // has to stay in place for the program.
            self.reply(&mut session, &reply);
            break;
        }
        self.state.session = session;
    }

    fn status(&self, buffer: usize) -> u16 {
        self.ram
            .bytes()
            .get(BUFFERS[buffer] + STATUS..)
            .and_then(|tail| tail.first_chunk())
            .map_or(FREE, |word| u16::from_be_bytes(*word))
    }

    fn set_status(&mut self, buffer: usize, value: u16) {
        let written = self.ram.set16(BUFFERS[buffer] + STATUS, value);
        debug_assert!(written);
    }

    /// One poll by the host. Returns a block the program sent. After
    /// [`Block::ReadLine`] and [`Block::Read`] nothing more arrives until
    /// [`Skunkboard::reply`].
    pub fn poll_host(&mut self, session: &mut Session) -> Option<Block> {
        // The USB side is dead while the controller is held or being started.
        if self.state.reset || self.state.mode == Mode::Boot {
            return None;
        }
        let waiting = match *session {
            Session::AskedFirst | Session::AskedSecond => return None,
            Session::ReplyFirst => Some(0),
            Session::ReplySecond => Some(1),
            Session::Idle => None,
        };
        if let Some(buffer) = waiting {
            if !matches!(self.status(buffer), 0 | FREE) {
                return None;
            }
            *session = Session::Idle;
        }
        for buffer in [0, 1] {
            if self.status(buffer) == 0 {
                self.set_status(buffer, FREE);
            }
        }
        let buffer = [0, 1]
            .into_iter()
            .find(|&buffer| self.status(buffer) != FREE)?;
        let len = usize::from(self.status(buffer)).min(BLOCK_LEN);
        let start = BUFFERS[buffer];
        let data = &self.ram.bytes()[start..start + BLOCK_LEN];
        let block = if len < 4 && data.starts_with(&[0xff, 0xff, 0, 6]) {
            Block::Read(len)
        } else {
            Block::parse(&data[..len])
        };
        if block.wants_reply() {
            *session = [Session::AskedFirst, Session::AskedSecond][buffer];
        }
        self.set_status(buffer, FREE);
        Some(block)
    }

    /// Answer the open request with at most [`BLOCK_LEN`] bytes. Returns
    /// whether there was a request and the answer fits.
    pub fn reply(&mut self, session: &mut Session, bytes: &[u8]) -> bool {
        let (buffer, next) = match *session {
            Session::AskedFirst => (1, Session::ReplySecond),
            Session::AskedSecond => (0, Session::ReplyFirst),
            _ => return false,
        };
        let Some(len) = u16::try_from(bytes.len())
            .ok()
            .filter(|_| bytes.len() <= BLOCK_LEN)
        else {
            return false;
        };
        let written = self.ram.write(BUFFERS[buffer], bytes);
        debug_assert!(written);
        self.set_status(buffer, len);
        *session = next;
        true
    }
}

#[cfg(test)]
mod tests {
    use alloc::vec;

    use top_state::MemId;

    use crate::host_files::HostFileImage;

    use super::*;

    /// A board whose program has started, with the host attached.
    fn started() -> (Skunkboard, Session) {
        let id = |key| MemId {
            path: [6, 0, 0, 0],
            key,
        };
        let mut board = Skunkboard::new(&[], 1_000_000, id(16), id(17)).unwrap();
        let mut session = Session::Idle;
        assert_eq!(board.poll_host(&mut session), None);
        assert_eq!(board.status(0), 0, "held in reset");
        board.write(0x40_0000, 0x7bad, 0);
        board.write(0x40_0000, 0x4004, 0);
        assert_eq!(board.poll_host(&mut session), None);
        assert_eq!([board.status(0), board.status(1)], [FREE; 2]);
        (board, session)
    }

    fn send(board: &mut Skunkboard, buffer: usize, bytes: &[u8]) {
        assert!(board.ram.write(BUFFERS[buffer], bytes));
        board.set_status(buffer, u16::try_from(bytes.len()).unwrap());
    }

    #[test]
    fn text_arrives_once_from_either_buffer() {
        let (mut board, mut session) = started();
        for buffer in [0, 1, 1] {
            // The library counts the 0, and sends one more byte to fill a word.
            send(&mut board, buffer, b"hello\n\0");
            let text = Some(Block::Text(b"hello\n".to_vec()));
            assert_eq!(board.poll_host(&mut session), text);
            assert_eq!(board.status(buffer), FREE);
            assert_eq!(board.poll_host(&mut session), None);
        }
        // A program that ends clears one state; it is no block.
        board.set_status(1, 0);
        assert_eq!(board.poll_host(&mut session), None);
        assert_eq!(board.status(1), FREE);
        // A length past the end of the data is cut.
        assert!(board.ram.fill(BUFFERS[0], BLOCK_LEN + 2, b'x'));
        board.set_status(0, 0x0fff);
        let text = Some(Block::Text(vec![b'x'; BLOCK_LEN]));
        assert_eq!(board.poll_host(&mut session), text);
    }

    #[test]
    fn an_attached_host_polls_on_time_and_answers() {
        let (mut board, _) = started();
        assert_eq!(board.deadline(), None);
        board.attach_host();
        assert_eq!(board.deadline(), Some(1000));
        // Both buffers in one poll, the older one first.
        send(&mut board, 0, b"one\0");
        send(&mut board, 1, b"two\0");
        board.advance(999);
        assert_eq!(board.take_text(), []);
        board.advance(1000);
        let text: Vec<u8> = board.take_text().iter().map(|&(_, byte)| byte).collect();
        assert_eq!(text, b"onetwo");
        assert_eq!(board.deadline(), Some(2000));

        // An empty file block stays until the poll after it.
        send(&mut board, 0, &[0xff, 0xff, 0, 6]);
        board.advance(2000);
        assert_eq!([board.status(0), board.status(1)], [FREE, 0]);
        let state = board.state();
        assert!(state.valid_at(2000, 1_000_000));
        assert!(!state.valid_at(1999, 1_000_000));
        board.advance(5500);
        assert_eq!(board.status(1), FREE);
        assert_eq!(board.deadline(), Some(6000));

        send(&mut board, 0, &[0xff, 0xff, 0, 2]);
        board.advance(6000);
        assert_eq!(board.status(1), 1);
        assert_eq!(board.ram.bytes()[BUFFERS[1]], 0);
        assert_eq!(board.take_text(), []);
    }

    #[test]
    fn commands_are_named_by_their_second_word() {
        let name = b"demo.txt".to_vec();
        for (command, payload, block) in [
            (0, &b""[..], Block::Text(Vec::new())),
            (1, b"", Block::End),
            (3, b"C:\\out/demo.txt\0rest", Block::Create(name.clone())),
            (4, b"demo.txt\0", Block::Open(name)),
            (5, b"\0\x01", Block::Write(vec![0, 1])),
            (7, b"", Block::Close),
            (8, b"", Block::Unknown(8)),
        ] {
            let (mut board, mut session) = started();
            let mut bytes = vec![0xff, 0xff, 0, command];
            bytes.extend_from_slice(payload);
            send(&mut board, 0, &bytes);
            assert_eq!(board.poll_host(&mut session), Some(block));
            assert_eq!(session, Session::Idle);
            assert!(!board.reply(&mut session, b"unasked"));
        }
    }

    #[test]
    fn a_reply_waits_in_the_other_buffer_until_the_console_frees_it() {
        for (buffer, other) in [(0, 1), (1, 0)] {
            for (command, block) in [(2, Block::ReadLine), (6, Block::Read(0x200))] {
                let (mut board, mut session) = started();
                send(&mut board, buffer, &[0xff, 0xff, 0, command]);
                if command == 6 {
                    board.set_status(buffer, 0x200);
                }
                assert_eq!(board.poll_host(&mut session), Some(block));
                assert_eq!(board.poll_host(&mut session), None);
                assert!(!board.reply(&mut session, &[0; BLOCK_LEN + 1]));
                assert!(board.reply(&mut session, b"line"));
                assert_eq!([board.status(buffer), board.status(other)], [FREE, 4]);
                let start = BUFFERS[other];
                assert_eq!(&board.ram.bytes()[start..start + 4], b"line");
                // The reply is no block of the program.
                assert_eq!(board.poll_host(&mut session), None);
                assert_eq!(board.status(other), 4);

                board.set_status(other, 0);
                assert_eq!(board.poll_host(&mut session), None);
                assert_eq!((session, board.status(other)), (Session::Idle, FREE));
                send(&mut board, other, b"next");
                let text = Some(Block::Text(b"next".to_vec()));
                assert_eq!(board.poll_host(&mut session), text);
            }
        }
    }

    #[test]
    fn attached_host_files_serve_queued_input_lines() {
        let (mut board, _) = started();
        let files_id = MemId {
            path: [6, 1, 0, 0],
            key: 18,
        };
        assert_eq!(
            board.queue_input_line(b"unattached"),
            Err(HostFileError::NotAttached)
        );
        board.attach_host_files(files_id, &HostFileImage::empty());
        assert!(board.state().host_files_attached());
        board.queue_input_line(b"first").unwrap();
        board.queue_input_line(b"second").unwrap();
        assert_eq!(
            board.queue_input_line(b"bad\nline"),
            Err(HostFileError::InvalidInputLine)
        );

        for (step, expected) in [
            (1000, b"first\0".as_slice()),
            (3000, b"second\0".as_slice()),
            (5000, b"\0".as_slice()),
        ] {
            send(&mut board, 0, &[0xff, 0xff, 0, 2]);
            board.advance(step);
            assert_eq!(usize::from(board.status(1)), expected.len());
            assert_eq!(
                &board.ram.bytes()[BUFFERS[1]..BUFFERS[1] + expected.len()],
                expected
            );
            board.set_status(1, 0);
            board.advance(step + 1000);
        }
    }

    #[test]
    fn skunkboard_short_reads_use_the_full_command_and_replace_the_open_file() {
        let (mut board, _) = started();
        let initial = HostFileImage::from_entries(&[("a", b"first"), ("b", b"other")]).unwrap();
        board.attach_host_files(
            MemId {
                path: [6, 1, 0, 0],
                key: 18,
            },
            &initial,
        );
        for (step, name) in [(1000, b'a'), (2000, b'b')] {
            send(&mut board, 1, &[0xff, 0xff, 0, 4, name, 0]);
            board.advance(step);
        }
        for (step, want, expected) in [
            (3000, 1, b"o".as_slice()),
            (5000, 2, b"th"),
            (7000, 3, b"er"),
            (9000, 1, b""),
        ] {
            send(&mut board, 1, &[0xff, 0xff, 0, 6]);
            board.set_status(1, want);
            board.advance(step);
            assert_eq!(board.status(1), FREE);
            assert_eq!(usize::from(board.status(0)), expected.len());
            assert_eq!(&board.ram.bytes()[BUFFERS[0]..][..expected.len()], expected);
            board.set_status(0, 0);
            board.advance(step + 1000);
            assert_eq!([board.status(0), board.status(1)], [FREE; 2]);
        }
    }

    #[test]
    fn attached_host_files_serve_sequential_files() {
        let (mut board, _) = started();
        let files_id = MemId {
            path: [6, 1, 0, 0],
            key: 18,
        };
        let initial = HostFileImage::from_entries(&[("seed.txt", b"hello skunk".as_slice())])
            .expect("valid seed");
        board.attach_host_files(files_id, &initial);

        // Open preloaded file (path prefix stripped per Skunkboard spec) and read sequentially.
        let mut open = vec![0xff, 0xff, 0, 4];
        open.extend_from_slice(b"C:\\tmp/seed.txt\0");
        send(&mut board, 0, &open);
        board.advance(1000);

        for (step, want, expected) in [
            (2000, 5_u16, b"hello".as_slice()),
            (4000, 16_u16, b" skunk".as_slice()),
        ] {
            send(&mut board, 0, &[0xff, 0xff, 0, 6]);
            board.set_status(0, want);
            board.advance(step);
            assert_eq!(usize::from(board.status(1)), expected.len());
            assert_eq!(
                &board.ram.bytes()[BUFFERS[1]..BUFFERS[1] + expected.len()],
                expected
            );
            board.set_status(1, 0);
            board.advance(step + 1000);
        }

        // Create and write a new file, then close and export.
        let mut create = vec![0xff, 0xff, 0, 3];
        create.extend_from_slice(b"out.bin\0");
        send(&mut board, 0, &create);
        board.advance(6000);

        for (step, chunk) in [(7000, b"abc".as_slice()), (8000, b"123".as_slice())] {
            let mut write = vec![0xff, 0xff, 0, 5];
            write.extend_from_slice(chunk);
            send(&mut board, 0, &write);
            board.advance(step);
        }

        send(&mut board, 0, &[0xff, 0xff, 0, 7]);
        board.advance(9000);

        assert!(board.state().file_generation() >= 3);
        assert_eq!(
            board.export_files().unwrap(),
            vec![
                (alloc::string::String::from("out.bin"), b"abc123".to_vec()),
                (
                    alloc::string::String::from("seed.txt"),
                    b"hello skunk".to_vec()
                ),
            ]
        );
        assert!(board.state().valid_at(9000, 1_000_000));

        // Traversal/dot name is rejected and leaves no file open.
        let mut bad = vec![0xff, 0xff, 0, 3];
        bad.extend_from_slice(b"..\0");
        send(&mut board, 0, &bad);
        board.advance(10_000);
        assert_eq!(board.export_files().unwrap().len(), 2);
    }
}
