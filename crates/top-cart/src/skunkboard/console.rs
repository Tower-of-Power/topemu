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
//!    The host answers with `$FFFF` in both.
//! 2. **Taking a block.** A state from 1 to 4064 is a block of that many
//!    bytes. The host reads it and frees its buffer.
//! 3. **Replying.** The reply goes into the other buffer, with its length as
//!    the state. Until the console frees that buffer the host does not take it
//!    for a block of the program.
//!
//! # Known unknowns
//!
//! - `U-3501` — the order in which a host frees a request and writes its reply.

use alloc::vec::Vec;
use top_state::Pod;

use super::{Mode, Skunkboard};

/// The largest block.
pub const BLOCK_LEN: usize = 0xfe0;
/// The largest text or file block of a command.
pub const PAYLOAD_LEN: usize = BLOCK_LEN - 4;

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
    /// Text, in the program's own character set.
    Text(Vec<u8>),
    /// The program ends the session.
    End,
    /// Wants a line of text in [`Skunkboard::reply`].
    ReadLine,
    /// Open a file to write. The name has no path.
    Create(Vec<u8>),
    /// Open a file to read. The name has no path.
    Open(Vec<u8>),
    Write(Vec<u8>),
    /// Wants the next block of the open file in [`Skunkboard::reply`]. An
    /// empty one reports an error.
    Read,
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
            return Self::Text(bytes.to_vec());
        };
        match u16::from_be_bytes(*command) {
            0 => Self::Text(Vec::new()),
            1 => Self::End,
            2 => Self::ReadLine,
            3 => Self::Create(file_name(payload)),
            4 => Self::Open(file_name(payload)),
            5 => Self::Write(payload.to_vec()),
            6 => Self::Read,
            7 => Self::Close,
            other => Self::Unknown(other),
        }
    }

    const fn wants_reply(&self) -> bool {
        matches!(self, Self::ReadLine | Self::Read)
    }
}

/// The last part of a name that ends in 0.
fn file_name(payload: &[u8]) -> Vec<u8> {
    let name = payload.split(|&byte| byte == 0).next().unwrap_or_default();
    name.rsplit(|byte| b"/\\:".contains(byte))
        .next()
        .unwrap_or_default()
        .to_vec()
}

impl Skunkboard {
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
        if waiting.is_some_and(|buffer| self.status(buffer) >> 8 == 0xff) {
            *session = Session::Idle;
        } else if waiting.is_some() {
            return None;
        }
        if [0, 1].map(|buffer| self.status(buffer)) == [0, 0] {
            self.set_status(0, FREE);
            self.set_status(1, FREE);
            return None;
        }
        let (buffer, len) = [0, 1].into_iter().find_map(|buffer| {
            let len = usize::from(self.status(buffer));
            (1..=BLOCK_LEN).contains(&len).then_some((buffer, len))
        })?;
        let start = BUFFERS[buffer];
        let block = Block::parse(&self.ram.bytes()[start..start + len]);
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
            send(&mut board, buffer, b"hello\n");
            let text = Some(Block::Text(b"hello\n".to_vec()));
            assert_eq!(board.poll_host(&mut session), text);
            assert_eq!(board.status(buffer), FREE);
            assert_eq!(board.poll_host(&mut session), None);
        }
        // Too long for a block, and the mark of a refused start.
        for status in [0x0fe1, 0x8888] {
            board.set_status(0, status);
            assert_eq!(board.poll_host(&mut session), None);
            assert_eq!(board.status(0), status);
        }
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
            for (command, block) in [(2, Block::ReadLine), (6, Block::Read)] {
                let (mut board, mut session) = started();
                send(&mut board, buffer, &[0xff, 0xff, 0, command]);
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

                board.set_status(other, FREE);
                assert_eq!(board.poll_host(&mut session), None);
                assert_eq!(session, Session::Idle);
                send(&mut board, other, b"next");
                let text = Some(Block::Text(b"next".to_vec()));
                assert_eq!(board.poll_host(&mut session), text);
            }
        }
    }
}
