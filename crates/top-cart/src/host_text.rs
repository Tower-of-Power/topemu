// SPDX-License-Identifier: MPL-2.0
//! Text a development cartridge sends to the computer it is connected to.
//! The program cannot see what happens to it, so it is no machine state.

use alloc::vec::Vec;

/// More than a program can send between two collections.
const LIMIT: usize = 0x1_0000;

/// Bytes with the edge at which each left the cartridge.
#[derive(Default)]
pub(crate) struct HostText(Vec<(u64, u8)>);

impl HostText {
    /// Drops what goes past the limit, when nobody collects.
    pub fn extend(&mut self, at: u64, bytes: &[u8]) {
        let room = LIMIT - self.0.len();
        self.0
            .extend(bytes.iter().take(room).map(|&byte| (at, byte)));
    }

    pub fn take(&mut self) -> Vec<(u64, u8)> {
        core::mem::take(&mut self.0)
    }
}
