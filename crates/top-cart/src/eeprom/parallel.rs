// SPDX-License-Identifier: MPL-2.0
//! Mega Drive parallel EEPROM cartridge save — Samsung KM28C16-15 / KM28C16-20, 2 KiB × 8.
//!
//! # Used in
//!
//! Accolade cartridges on the `ACSGEE1191 REV A` board and its siblings: the
//! four `parallel_eeprom` rows of `docs/specs/md/board-profiles.csv`.
//!
//! # Overview
//!
//! A battery-less byte-wide memory that reads like SRAM. A write is latched and
//! programmed by a timer inside the chip. The part has no clock input, and its
//! ready/busy pin exists only on the sibling KM28C17, so software finds the end
//! of a write by reading the chip.
//!
//! # Register / port map
//!
//! ```text
//! CPU address           | Lane        | Access | Chip
//! $200001-$200FFF, odd  | D7-D0       | R/W    | A10-A0 = (address - $200001) / 2
//! $200000-$200FFE, even | D15-D8      | -      | not wired to the EEPROM
//!
//! Chip read while a write is pending | D7 = inverse of D7 of the last byte loaded, D6-D0 not driven
//! Chip read otherwise                | the addressed byte
//! ```
//!
//! # Behaviour and quirks
//!
//! 1. **Wiring.** Two physical inspections list only a mask ROM, the 2K × 8
//!    EEPROM and a 7400 NAND gate, with a 4096-byte bus span
//!    \[3] (`hw-measured`). There is no latch on such a board that could hold the
//!    `$A130F1` RAM enable or write protect bits, so the save is always selected
//!    in its window and `ParallelSave::gate` is `SaveGate::Always`. This last
//!    step is our inference from the parts list. The Summer Challenge board and
//!    the first Winter Challenge revision are known only by their EEPROM \[4],
//!    and get the same wiring (`single-source`).
//! 2. **Page load.** A write latches its address and data. From 1 to 32 bytes
//!    can be loaded in any order into one 32-byte page (A4-A0), and a byte loaded
//!    twice keeps the later value. Each write restarts a load timer, and a gap
//!    longer than 100 µs closes the page \[1]\[2] (`official`).
//! 3. **Page address.** The programmed page is A10-A5 of the last write \[1]\[2]
//!    (`official`). A load that strays into another page takes all its bytes there.
//! 4. **Programming.** The chip erases and programs only the loaded bytes. The
//!    write cycle takes at most 2 ms on commercial parts and 5 ms on industrial
//!    ones \[2] (`official`). The books give the whole-chip time as 128 ms for 64
//!    pages, so the 2 ms include the load timeout.
//! 5. **DATA polling.** During the whole operation, load period included, a read
//!    at any address returns the inverse of the last loaded D7. The other seven
//!    pins float \[1]\[2] (`official`).
//! 6. **Writes during programming** have no effect: the page is closed and the
//!    chip latches a new one only in its next cycle. The books describe the
//!    self-timed cycle but do not state this case (`single-source`, our reading).
//! 7. **Reset.** The chip has no reset pin, so a console reset does not disturb a
//!    pending write.
//!
//! The model uses the documented maxima, as the serial EEPROM profiles do:
//! 100 µs for the load window and 2 ms from the last byte to the end of the
//! cycle. [U-3630] holds what a real cartridge takes.
//!
//! The pending page lives in the serial EEPROM latches of the `CART` chunk,
//! which a board of this kind leaves unused. No state layout changes.
//!
//! # Known unknowns
//!
//! - [U-3630] — real write time, factory contents and the save decode of the
//!   boards nobody has traced.
//!
//! # References
//!
//! 1. Samsung Semiconductor, *MOS Memory Data Book* (1988), "KM28C16", pp. 179-186 | <https://bitsavers.trailing-edge.com/components/samsung/_Databooks/1988_Samsung_MOS_Memory_Data_Book.pdf> | `official`
//! 2. Samsung Electronics, *MOS Memory: EEPROM, Mask ROM* (1993), "KM28C16/KM28C17", from p. 132 | <https://bitsavers.trailing-edge.com/components/samsung/_Databooks/1993_Samsung_MOS_Memory_EEPROM_Mask_ROM.pdf> | `official`
//! 3. `RetroShock`, *Mega Drive / Genesis PCB Preservation Project*, entries `nicklaus` and `wintchal` | <http://retroshock.bplaced.net/downloads/megadriv.xml> | `hw-measured`
//! 4. Black Falcon Games, save chip teardown of 2019-04-30 | <https://blackfalcongames.net/?p=1231> | `hw-measured` for the chip markings
//!
//! [U-3630]: https://github.com/Tower-of-Power/topemu/blob/main/docs/unknowns/U-3630-md-parallel-eeprom-write-cycle.md

use top_state::MemBlock;

use super::Serial;

/// Bytes in the only part modelled.
pub(crate) const CAPACITY: u32 = 2048;
const PAGE: u16 = 32;

/// From the last byte loaded to the end of the write cycle.
fn write_ticks(ticks_per_ms: u32) -> u64 {
    u64::from(ticks_per_ms) * 2
}

/// Longest gap between two bytes of one page load.
fn load_ticks(ticks_per_ms: u32) -> u64 {
    u64::from(ticks_per_ms) / 10
}

impl Serial {
    /// Whether these latches describe an idle part or one pending page.
    pub(crate) fn valid_page(&self, ticks_per_ms: u32) -> bool {
        let Some(edge) = self.deadline else {
            return *self == Self::cold();
        };
        let unused = Self {
            shift: 0,
            base: 0,
            staged: [0; 64],
            dirty: 0,
            deadline: None,
            ..*self
        };
        unused == Self::cold()
            && edge >= write_ticks(ticks_per_ms)
            && self.dirty != 0
            && self.dirty >> PAGE == 0
            && u32::from(self.base) < CAPACITY
            && self.base % PAGE == 0
            && self
                .staged
                .iter()
                .enumerate()
                .all(|(slot, &value)| value == 0 || self.dirty & (1 << slot) != 0)
            // The last byte loaded is still one of the staged bytes.
            && self
                .staged
                .iter()
                .enumerate()
                .any(|(slot, &value)| value == self.shift && self.dirty & (1 << slot) != 0)
    }

    /// D7 of a read while a write is pending, or `None` when the array drives.
    pub(crate) fn data_poll(&self) -> Option<bool> {
        self.deadline.map(|_| self.shift & 0x80 == 0)
    }

    /// Finish a write whose cycle ends at or before `to`.
    pub(crate) fn finish_page(&mut self, to: u64, mem: &mut MemBlock) {
        if self.deadline.is_none_or(|edge| edge > to) {
            return;
        }
        for (slot, &value) in self.staged.iter().enumerate() {
            if self.dirty & (1 << slot) != 0 {
                let _ = mem.set(usize::from(self.base) + slot, value);
            }
        }
        *self = Self::cold();
    }

    /// Latch one byte. Returns false if the part is already programming.
    pub(crate) fn load_byte(
        &mut self,
        offset: usize,
        value: u8,
        now: u64,
        ticks_per_ms: u32,
        mem: &mut MemBlock,
    ) -> bool {
        self.finish_page(now, mem);
        let write = write_ticks(ticks_per_ms);
        if let Some(edge) = self.deadline {
            // A last byte in the future is possible only in a forged state.
            let gap = now.checked_sub(edge.saturating_sub(write));
            if gap.is_none_or(|gap| gap > load_ticks(ticks_per_ms)) {
                return false;
            }
        }
        let Ok(offset) = u16::try_from(offset) else {
            return false;
        };
        let slot = offset % PAGE;
        self.base = offset - slot;
        self.staged[usize::from(slot)] = value;
        self.dirty |= 1 << slot;
        self.shift = value;
        self.deadline = Some(now.saturating_add(write));
        true
    }
}

#[cfg(test)]
mod tests {
    use top_state::{MemClass, MemId};

    use super::*;

    type Forgery = (&'static str, fn(&mut Serial));

    #[test]
    fn validation_takes_reachable_pages_only() {
        let mut mem = MemBlock::new(
            MemId {
                path: [0; 4],
                key: 0,
            },
            MemClass::Durable,
            2048,
        );
        let mut page = Serial::cold();
        assert!(page.valid_page(1000));
        assert!(page.load_byte(0x25, 0x81, 0, 1000, &mut mem));
        assert!(page.valid_page(1000));
        assert!(page.load_byte(0x26, 0, 100, 1000, &mut mem));
        assert!(page.valid_page(1000));
        let forgeries: [Forgery; 9] = [
            ("idle", |p| p.deadline = None),
            ("early", |p| p.deadline = Some(1999)),
            ("empty", |p| p.dirty = 0),
            ("slot", |p| p.dirty |= 1 << 32),
            ("unaligned", |p| p.base += 1),
            ("range", |p| p.base = 2048),
            ("clean", |p| p.staged[0] = 1),
            ("last", |p| p.shift = 0x80),
            ("serial", |p| p.scl = false),
        ];
        for (name, forge) in forgeries {
            let mut forged = page;
            forge(&mut forged);
            assert!(!forged.valid_page(1000), "{name}");
        }
    }
}
