// SPDX-License-Identifier: MPL-2.0
//! What the FM chip and the PCM chip share on the board \[1, section 8]: the
//! interrupt line 13 and the port `04E9h` that tells its cause.

use crate::{fm::Fm, pcm::Pcm};

/// Cause of the interrupt: a timer flag of the FM chip.
const FM: u8 = 0x01;
/// Cause of the interrupt: a flag of the PCM chip.
const PCM: u8 = 0x08;

/// Value of port `04E9h`. The read changes nothing, and nor does a write.
#[must_use]
pub const fn cause(fm: &Fm, pcm: &Pcm) -> u8 {
    let mut cause = 0;
    if fm.interrupt() {
        cause |= FM;
    }
    if pcm.interrupt() {
        cause |= PCM;
    }
    cause
}

/// Level of the interrupt line: high until both causes are clear.
#[must_use]
pub const fn interrupt(fm: &Fm, pcm: &Pcm) -> bool {
    cause(fm, pcm) != 0
}

#[cfg(test)]
mod tests;
