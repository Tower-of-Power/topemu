// SPDX-License-Identifier: MPL-2.0
//! Emulator debug-log ports: the mGBA log registers and the no$gba ports.
//!
//! Real hardware has none of this. It is a developer device (ADR-0034),
//! absent unless `GbaIdentity::extensions_sha256` equals
//! [`gba_log_ports_extensions`]. Without it the addresses below behave as the
//! undecoded I/O they are on hardware. The integrity gate refuses every claim
//! on a machine that carries it. Messages leave through
//! [`FrameSink::debug_log`], so discarded and predicted runs print nothing.
//!
//! | Address | Access | Function |
//! |---------|--------|----------|
//! | `04FFF600..6FF` | W | mGBA message buffer, 256 bytes, NUL-terminated \[1]\[2] |
//! | `04FFF700` | W | mGBA flags: level in bits 0..2, bit 8 sends \[1]\[2] |
//! | `04FFF780` | R/W | mGBA enable: write `C0DE`, then read `1DEA` \[1]\[2] |
//! | `04FFFA00..A0F` | R | no$gba emulation ID, 16 bytes padded with spaces \[3] |
//! | `04FFFA10` | W | no$gba string out, raw \[3] |
//! | `04FFFA14` | W | no$gba string out with parameters \[3] |
//! | `04FFFA18` | W | the same, followed by a linefeed \[3] |
//! | `04FFFA1C` | W | no$gba character out \[3] |
//! | `04FFFA20..A27` | R | clock cycles, 64 bits \[3] |
//!
//! ## Quirks
//!
//! 1. mGBA levels are 0 fatal, 1 error, 2 warning, 3 info, 4 debug. Buffer and
//!    flags writes are ignored until the enable value is written. Writing any
//!    other value to the enable register disables the port. High confidence.
//! 2. A send takes the buffer up to its first NUL and clears it. Medium
//!    confidence: libraries write a terminator before every send, so a guest
//!    that follows them cannot observe the clearing.
//! 3. A string-out write of a full word is the address of a NUL-terminated
//!    string, read at that bus effect without side effects and capped at
//!    4096 bytes. Narrower writes are ignored. Medium confidence: the port
//!    list gives no operand, and the libnds header types it as a 32-bit
//!    register \[3]\[4].
//! 4. Raw and parameter strings and single characters accumulate into one
//!    line, which ends at LF, at 256 bytes, or at the `A18` linefeed.
//!    Project choice.
//! 5. The ID reads `no$gba (TopEmu)`, so that software probing for the
//!    `no$gba` prefix prints, while the string names the real host.
//!    Project choice.
//! 6. The cycle counter is the board's oscillator cycle count since power-on.
//!    Medium confidence.
//! 7. Linked machines do not take the device.
//!
//! ## Known unknowns
//!
//! These describe emulator conventions rather than the console, and the M-GBA
//! U-number block is full, so they are listed here without U-ids.
//!
//! - The `%param` substitutions of `A14` and `A18` are not listed by the
//!   reference; the text is printed as written.
//! - The no$gba in-code message (a marker embedded after a `mov r12,r12`
//!   instruction) is absent from the reference and is not decoded.
//!
//! ## References
//!
//! 1. libtonc and Butano logging documentation (the mGBA log registers).
//! 2. libgba-based homebrew `mgba.h` public register names
//!    (`REG_DEBUG_ENABLE`, `REG_DEBUG_FLAGS`, `REG_DEBUG_STRING`).
//! 3. GBATEK, "No$gba Emulator Pseudo I/O Ports (no$gba) (GBA,NDS9,NDS7)".
//! 4. libnds `nds/debug.h` (`REG_NOCASH_STR_PARAM`),
//!    <https://blocksds.skylyrac.net/libnds/debug_8h.html>.

use alloc::vec::Vec;

use sha2::{Digest, Sha256};
use top_bus::Size;
use top_bus::av::FrameSink;
use top_state::Pod;

const BUFFER: u16 = 0xf600;
const BUFFER_END: u16 = 0xf6ff;
const FLAGS: u16 = 0xf700;
const SEND: u16 = 0xf701;
const ENABLE: u16 = 0xf780;
const ID: u16 = 0xfa00;
const ID_END: u16 = 0xfa0f;
const STRING_RAW: u16 = 0xfa10;
const STRING_PARAM: u16 = 0xfa14;
const STRING_LINE: u16 = 0xfa18;
const CHAR_OUT: u16 = 0xfa1c;
const CLOCKS: u16 = 0xfa20;
const CLOCKS_END: u16 = 0xfa27;

const ENABLE_KEY: u16 = 0xc0de;
const ENABLE_REPLY: [u8; 2] = 0x1dea_u16.to_le_bytes();
const EMULATION_ID: &[u8; 16] = b"no$gba (TopEmu) ";
const LEN: usize = 256;
/// Longest string a string-out pointer can name.
pub(super) const MAX_STRING: u32 = 4096;

/// The `extensions_sha256` of a machine that carries the log ports.
#[must_use]
pub fn gba_log_ports_extensions() -> [u8; 32] {
    Sha256::digest(b"topemu.gba.log-ports.v1").into()
}

/// Guest-visible and pending-line state.
#[derive(Clone, Copy, Pod)]
pub(super) struct LogPortsState {
    #[id(1)]
    enabled: bool,
    #[id(2)]
    level: u8,
    #[id(3)]
    key: u16,
    #[id(4)]
    buffer: [u8; LEN],
    #[id(5)]
    line: [u8; LEN],
    #[id(6)]
    len: u16,
}

impl Default for LogPortsState {
    fn default() -> Self {
        Self {
            enabled: false,
            level: 0,
            key: 0,
            buffer: [0; LEN],
            line: [0; LEN],
            len: 0,
        }
    }
}

impl LogPortsState {
    pub(super) fn valid(self) -> bool {
        usize::from(self.len) < LEN
    }
}

/// A message produced by the current edge, delivered before the edge ends.
struct Message {
    level: Option<u8>,
    text: Vec<u8>,
}

/// A string-out write. The board reads the string from guest memory.
#[derive(Clone, Copy)]
pub(super) struct StringOut {
    pub(super) address: u32,
    pub(super) linefeed: bool,
}

#[derive(Default)]
pub(super) struct LogPorts {
    pub(super) state: LogPortsState,
    ready: Vec<Message>,
}

impl LogPorts {
    pub(super) fn reset(&mut self) {
        self.state = LogPortsState::default();
        self.ready.clear();
    }

    /// One readable byte lane, or `None` where the port drives nothing.
    pub(super) fn read(&self, offset: u16, cycles: u64) -> Option<u8> {
        match offset {
            ENABLE | 0xf781 if self.state.enabled => {
                Some(ENABLE_REPLY[usize::from(offset - ENABLE)])
            }
            ID..=ID_END => Some(EMULATION_ID[usize::from(offset - ID)]),
            CLOCKS..=CLOCKS_END => Some(cycles.to_le_bytes()[usize::from(offset - CLOCKS)]),
            _ => None,
        }
    }

    pub(super) fn write(&mut self, offset: u16, size: Size, value: u32) -> Option<StringOut> {
        match offset {
            STRING_RAW | STRING_PARAM | STRING_LINE if size == Size::Long => {
                return Some(StringOut {
                    address: value,
                    linefeed: offset == STRING_LINE,
                });
            }
            _ => {
                let mut keyed = false;
                for (lane, byte) in (0..size as u16).zip(value.to_le_bytes()) {
                    let at = offset.wrapping_add(lane);
                    match at {
                        BUFFER..=BUFFER_END if self.state.enabled => {
                            self.state.buffer[usize::from(at - BUFFER)] = byte;
                        }
                        FLAGS if self.state.enabled => self.state.level = byte & 7,
                        SEND if self.state.enabled && byte & 1 != 0 => self.send(),
                        CHAR_OUT => self.push(byte),
                        ENABLE | 0xf781 => {
                            let mut key = self.state.key.to_le_bytes();
                            key[usize::from(at - ENABLE)] = byte;
                            self.state.key = u16::from_le_bytes(key);
                            keyed = true;
                        }
                        _ => {}
                    }
                }
                if keyed {
                    self.state.enabled = self.state.key == ENABLE_KEY;
                    if !self.state.enabled {
                        self.state.buffer = [0; LEN];
                        self.state.level = 0;
                    }
                }
            }
        }
        None
    }

    fn send(&mut self) {
        let text = self.state.buffer.split(|&byte| byte == 0).next();
        self.ready.push(Message {
            level: Some(self.state.level),
            text: text.unwrap_or_default().into(),
        });
        self.state.buffer = [0; LEN];
    }

    /// Append one character of no$gba output.
    pub(super) fn push(&mut self, byte: u8) {
        match byte {
            0 => {}
            b'\n' => self.flush(),
            _ => {
                self.state.line[usize::from(self.state.len)] = byte;
                self.state.len += 1;
                if usize::from(self.state.len) == LEN {
                    self.flush();
                }
            }
        }
    }

    fn flush(&mut self) {
        let len = usize::from(self.state.len).min(LEN);
        self.ready.push(Message {
            level: None,
            text: self.state.line[..len].into(),
        });
        self.state.line = [0; LEN];
        self.state.len = 0;
    }

    /// Hand this edge's messages to the run's sink.
    pub(super) fn drain(&mut self, edge: u64, out: &mut dyn FrameSink) {
        for message in self.ready.drain(..) {
            out.debug_log(edge, message.level, &message.text);
        }
    }

    pub(super) fn discard(&mut self) {
        self.ready.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Default)]
    struct Lines(Vec<(u64, Option<u8>, Vec<u8>)>);

    impl FrameSink for Lines {
        fn span(&mut self, _: top_bus::av::Span, _: &[top_bus::av::PixelCode]) {}
        fn debug_log(&mut self, edge: u64, level: Option<u8>, text: &[u8]) {
            self.0.push((edge, level, text.into()));
        }
    }

    fn drain(ports: &mut LogPorts) -> Vec<(u64, Option<u8>, Vec<u8>)> {
        let mut lines = Lines::default();
        ports.drain(7, &mut lines);
        lines.0
    }

    fn put(ports: &mut LogPorts, text: &[u8]) {
        for (offset, &byte) in (BUFFER..).zip(text) {
            ports.write(offset, Size::Byte, u32::from(byte));
        }
    }

    #[test]
    fn mgba_port_answers_only_after_the_enable_key_and_clears_after_a_send() {
        let mut ports = LogPorts::default();
        put(&mut ports, b"lost");
        ports.write(FLAGS, Size::Word, 0x103);
        assert!(drain(&mut ports).is_empty());
        assert_eq!(ports.read(ENABLE, 0), None);

        ports.write(ENABLE, Size::Word, 0xc0de);
        assert_eq!(ports.read(ENABLE, 0), Some(0xea));
        assert_eq!(ports.read(ENABLE + 1, 0), Some(0x1d));
        put(&mut ports, b"hello\0tail");
        ports.write(FLAGS, Size::Word, 0x102);
        ports.write(FLAGS, Size::Word, 0x104);
        assert_eq!(
            drain(&mut ports),
            [(7, Some(2), b"hello".to_vec()), (7, Some(4), Vec::new())]
        );

        ports.write(ENABLE, Size::Word, 0);
        assert_eq!(ports.read(ENABLE, 0), None);
    }

    #[test]
    fn nocash_characters_form_lines_and_string_writes_ask_the_board() {
        let mut ports = LogPorts::default();
        for byte in *b"a\0b\n" {
            assert!(ports.write(CHAR_OUT, Size::Byte, u32::from(byte)).is_none());
        }
        assert_eq!(drain(&mut ports), [(7, None, b"ab".to_vec())]);
        let out = ports.write(STRING_LINE, Size::Long, 0x0200_0000).unwrap();
        assert_eq!((out.address, out.linefeed), (0x0200_0000, true));
        assert!(ports.write(STRING_RAW, Size::Word, 0).is_none());

        for _ in 0..=LEN {
            ports.push(b'x');
        }
        assert_eq!(drain(&mut ports), [(7, None, [b'x'; LEN].to_vec())]);
        assert!(ports.state.valid());
    }

    #[test]
    fn id_and_cycle_counter_read_back() {
        let ports = LogPorts::default();
        let id: Vec<u8> = (ID..=ID_END).filter_map(|at| ports.read(at, 0)).collect();
        assert_eq!(id, b"no$gba (TopEmu) ");
        let cycles: Vec<u8> = (CLOCKS..=CLOCKS_END)
            .filter_map(|at| ports.read(at, 0x0102_0304_0506_0708))
            .collect();
        assert_eq!(cycles, [8, 7, 6, 5, 4, 3, 2, 1]);
    }
}
