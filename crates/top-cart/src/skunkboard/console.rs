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
//!    block but the number of bytes the program wants. `official` \[1\]\[2\].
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

use alloc::vec::Vec;
use top_state::Pod;

use super::{Mode, Skunkboard, ticks};

/// The largest block.
pub const BLOCK_LEN: usize = 0xfe0;

/// Time between two polls: a USB frame. A program waits far longer.
pub(super) const POLL_MICROS: u64 = 1000;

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

impl Skunkboard {
    /// Put a host with a console on the USB side. It shows text, answers a
    /// request for a line with an empty one, and has no files: a file it is
    /// asked to write is lost and one it is asked to read is empty.
    pub fn attach_host(&mut self) {
        self.state.poll = Some(ticks(self.rate, POLL_MICROS));
    }

    /// Text since the last call, each byte with the edge of its poll.
    pub fn take_text(&mut self) -> Vec<(u64, u8)> {
        self.text.take()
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
            let reply: &[u8] = match block {
                Block::Text(text) => {
                    self.text.extend(due, &text);
                    continue;
                }
                Block::ReadLine => &[0],
                Block::Read(_) => &[],
                _ => continue,
            };
            // The next poll looks at the reply, not this one: a length of 0
            // has to stay in place for the program.
            self.reply(&mut session, reply);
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
}
