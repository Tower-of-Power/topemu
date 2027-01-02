// SPDX-License-Identifier: MPL-2.0
//! PlayStation firmware console output at the retail kernel vectors.
//!
//! # Used in
//!
//! Retail consoles, including boards with no debug serial chip.
//!
//! # Overview
//!
//! Observe the bytes requested at the firmware interface. The default TTY
//! driver discards output. Attaching a serial device or redirecting the driver
//! would change the program under observation \[1]\[2].
//!
//! # Register / port map
//!
//! | A0 / B0 selector in t1 | Arguments at entry |
//! |---|---|
//! | 03 / 35 write | a0 = descriptor, a1 = source, a2 = byte count |
//! | 09 / 3b putc | a0 = character, a1 = descriptor |
//! | 3c / 3d putchar | a0 = character |
//! | 3e / 3f puts | a0 = pointer to a zero-terminated string |
//!
//! # Behaviour and quirks
//!
//! 1. Descriptor 1 is standard output. Counted writes preserve zero bytes.
//!    A null string pointer denotes the six bytes of `<NULL>`. C0 selectors
//!    from 80h alias B0. High confidence for the documented ABI \[1].
//! 2. Capture each executed vector separately, including nested calls, before
//!    newline or tab expansion. Leave formatting to the guest. A printf
//!    format string is not output. Its bytes are visible if the firmware
//!    dispatches them through a traced vector \[1]\[3] (debugger convention).
//! 3. Read storage before the vector can overwrite it. Stop at device or
//!    unmapped addresses and cap each request at 4096 bytes. Publish only
//!    after successful fetch, on the same condition as the register sample
//!    (debugger policy, high confidence for this machine \[4]).
//!
//! # Known unknowns
//!
//! - U-4590: which internal output paths cross a vector on each revision.
//!
//! # References
//!
//! 1. psx-spx, "Kernel (BIOS)", "BIOS TTY Console (std_io)", file
//!    functions and C-functions, <https://psx-spx.consoledev.net/kernelbios/>.
//! 2. `top-psx/src/expansion.rs:12-18,134-152`, `top-machine-psx/src/console.rs:464-471`.
//! 3. DuckStation, vector selection only,
//!    `ref: duckstation@224e2867eb1b8c936b643050f3a00ec72d432bc7:src/core/cpu_core.cpp:744-806`.
//! 4. `top-psx/src/inspect.rs`, `peek`, and `top-machine-psx/src/debug.rs`, `probed_instruction`.

use alloc::vec::Vec;
use top_time::Time;

use super::{Board, storage_address};

const LIMIT: usize = 4096;

/// One firmware console request, before terminal processing.
pub struct TtyWrite {
    pub at: Time,
    pub pc: u32,
    pub selector: u32,
    pub bytes: Vec<u8>,
    pub truncated: bool,
}

impl TtyWrite {
    pub(super) fn capture(board: &Board, pc: u32, registers: [u32; 6]) -> Option<Self> {
        let [a0, a1, a2, _, _, selector] = registers;
        let mut output = Self {
            at: Time::psx(board.edge()),
            pc,
            selector,
            bytes: Vec::new(),
            truncated: false,
        };
        let vector = storage_address(pc)?;
        let dispatch = match vector {
            0xc0 => (0xb0, selector.checked_sub(0x80)?),
            _ => (vector, selector),
        };
        match dispatch {
            (0xa0, 0x03) | (0xb0, 0x35) if a0 == 1 => output.read(board, a1, Some(a2)),
            (0xa0, 0x09) | (0xb0, 0x3b) if a1 == 1 => output.bytes.push(a0 as u8),
            (0xa0, 0x3c) | (0xb0, 0x3d) => output.bytes.push(a0 as u8),
            (0xa0, 0x3e) | (0xb0, 0x3f) => {
                if a0 == 0 {
                    output.bytes.extend_from_slice(b"<NULL>");
                } else {
                    output.read(board, a0, None);
                }
            }
            _ => return None,
        }
        Some(output)
    }

    fn read(&mut self, board: &Board, mut address: u32, count: Option<u32>) {
        // At the limit a string needs one more peek to distinguish an
        // exact fit from a clipped prefix. Counted buffers never look ahead.
        let length = count.map_or(LIMIT, |n| n as usize);
        for _ in 0..length.min(LIMIT) {
            let Some(byte) = board.peek(address) else {
                self.truncated = true;
                return;
            };
            if count.is_none() && byte == 0 {
                return;
            }
            self.bytes.push(byte);
            address = address.wrapping_add(1);
        }
        self.truncated = length > LIMIT || (count.is_none() && board.peek(address) != Some(0));
    }
}
