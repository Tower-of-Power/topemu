// SPDX-License-Identifier: MPL-2.0
//! Right-jack SaveKey/AtariVox EEPROM. The hardware contract is the 2600
//! I/O specification §11, with the 7800 profile clock and store identity
//! specified in the 7800 I/O header and ADR-0038.

use top_state::{MemBlock, MemClass, MemId};
use top_time::A7800Timebase;

pub use top_a2600::eeprom::EEPROM_LEN;
pub(super) use top_a2600::eeprom::Serial;

pub(super) const PATH: [u8; 4] = [7, 1, 0, 0];

pub(super) fn image(
    fitted: bool,
    initial: Option<&[u8]>,
) -> Result<Option<MemBlock>, super::PowerOnError> {
    let expected = fitted.then_some(EEPROM_LEN);
    if let Some(bytes) = initial
        && Some(bytes.len()) != expected
    {
        return Err(super::PowerOnError::EepromSize {
            expected,
            actual: bytes.len(),
        });
    }
    Ok(expected.map(|len| {
        let mut image = MemBlock::new(MemId { path: PATH, key: 1 }, MemClass::Volatile, len);
        if let Some(bytes) = initial {
            assert!(image.write(0, bytes));
        } else {
            assert!(image.fill(0, len, 0xff));
        }
        image
    }))
}

/// The 7800's variable CPU-cycle length does not clock the internal write
/// timer. Round the 5 ms delay up to the next tick of the board oscillator.
pub(super) const fn busy_ticks(timebase: A7800Timebase) -> u64 {
    timebase.ticks_per_second().div_ceil(200)
}
