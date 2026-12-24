// SPDX-License-Identifier: MPL-2.0
//! Alice's audio and disk DMA pointers and the requests from Paula.
//!
//! Paula determines when words are ready. Alice keeps the addresses and
//! supplies the request masks to [`crate::slot::Allocator`]. The machine
//! samples Paula once per line and carries the data on a granted slot.
//!
//! # Register map
//!
//! ```text
//! $020/$022        DSKPTH/DSKPTL   live disk pointer
//! $0A0+$10*n       AUDnLCH         reload address, high half
//! $0A2+$10*n       AUDnLCL         reload address, low half
//! $0AA+$10*n       AUDnDAT         destination of the audio fetch
//! ```
//!
//! # Behaviour and quirks
//!
//! 1. Paula's `DMAL` frame follows the line strobe. The machine supplies
//!    decoded masks through [`Dma::latch_line`], with bit 0 for the first
//!    disk slot or audio channel. The disk slots are `$07/$09/$0B` and
//!    the audio slots `$0D/$0F/$11/$13`. The masks leave the DMA enable
//!    gates in the allocator. (Official \[1] for the slots and audio
//!    request; consensus \[9]\[10] for line sampling. The disk read frame
//!    and its positional mask have been measured on a PAL Amiga 500 \[12].)
//! 2. Audio location writes set the reload address. Each granted audio
//!    request reads the current pointer, then advances it by two bytes,
//!    or reloads it if Paula supplied a restart bit. The first request
//!    also carries a restart, so its discarded word uses the old pointer.
//!    (Official \[1]; consensus \[9]\[10] for the update order.)
//! 3. Either direction of disk transfer uses the same pointer and advances
//!    it by two bytes after a word moves. The pointer has no reload latch.
//!    For a disk read with one ready word, Paula's mask selects the last
//!    slot; two ready words select the last two. Alice uses the supplied
//!    positional mask. (Official \[1] for pointer and direction;
//!    hardware measurements \[12] for disk reads, consensus \[9]\[10]
//!    for pointer advance.)
//! 4. All addresses are even and wrap in 2 MiB of Chip RAM (official
//!    \[2]). For `AUDxLC`, a write updates the location seen by the next
//!    reload (consensus \[9]\[10]). For `DSKPT`, the CD32 model likewise
//!    uses the new value (single source \[9]). vAmiga drops the late disk
//!    pointer write when its pointer-drop option is enabled, including
//!    in AGA mode (\[10], `U-4980`).
//!
//! # References
//!
//! - \[1] Commodore-Amiga, *Amiga Hardware Reference Manual*, 3rd ed.,
//!   chapter 5, "The Audio State Machine"; chapter 6, "DMA Time Slot
//!   Allocation"; appendices A and B, disk registers.
//! - \[2] Commodore, [*Amiga AA Chipset Specification*](https://shanson.com/spencer/Amiga-AA-Chipset.pdf),
//!   register list and DMA pointer width.
//! - \[9] `WinUAE` at `07491870b61a20a4b6febf977dacbc2bec25437e`,
//!   [`custom.cpp`](https://github.com/tonioni/WinUAE/blob/07491870b61a20a4b6febf977dacbc2bec25437e/custom.cpp),
//!   lines 9998-10090, 12176-12232 and 12383-12413;
//!   `audio.cpp:1560-1574, 2651-2705`; `disk.cpp:5205-5261`.
//! - \[10] vAmiga at `6691bdd8687f3762bad7cab25feca662964dfb01`,
//!   `Core/Components/Agnus/AgnusDma.cpp:85-112, 291-301`,
//!   `AgnusRegs.cpp:668-726, 826-838`, `AgnusEvents.cpp:732-780` and
//!   `Core/Infrastructure/Defaults.cpp:55`.
//! - \[12] Keith, [*From Flux to Filenames: 335ms Inside Paula*](https://www.techtravels.org/2026/08/from-flux-to-filenames-335ms-inside-paula/),
//!   steps 11 and 12, logic analyzer capture of the Paula 8364R7.

use crate::beam::{FixedSlot, Slot, fixed_slot};
use crate::blit::ADDRESS_MASK;
use crate::late::{with_high, with_low};
use crate::regs::{AudioField, Reg};
use crate::slot::Requests;
use top_state::pod_struct;

const AUDIO_MASK: u8 = 0x0F;
const DISK_MASK: u8 = 0x07;

/// Audio and disk DMA state on Alice's side of the register bus.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Dma {
    /// The four `AUDxLC` reload addresses.
    pub audio_location: [u32; 4],
    /// The four live audio pointers.
    pub audio_pointer: [u32; 4],
    /// The live `DSKPT` pointer.
    pub disk_pointer: u32,
    /// Audio words still requested in this line.
    pub audio_words: u8,
    /// Audio pointers to reload after the requested word.
    pub audio_restarts: u8,
    /// Disk slots still requested in this line, bit 0 first.
    pub disk_slots: u8,
}

pod_struct!(Dma {
    1 => audio_location: [u32; 4],
    2 => audio_pointer: [u32; 4],
    3 => disk_pointer: u32 => 0..0x0020_0000,
    4 => audio_words: u8 => 0..16,
    5 => audio_restarts: u8 => 0..16,
    6 => disk_slots: u8 => 0..8,
});

impl Default for Dma {
    fn default() -> Self {
        Self::RESET
    }
}

impl Dma {
    /// Reset clears the pointers, reload addresses and request masks.
    pub const RESET: Self = Self {
        audio_location: [0; 4],
        audio_pointer: [0; 4],
        disk_pointer: 0,
        audio_words: 0,
        audio_restarts: 0,
        disk_slots: 0,
    };

    /// Latches Paula's decoded request masks at the start of the line.
    /// A restart bit belongs to a word request on the same channel.
    pub const fn latch_line(&mut self, audio_words: u8, audio_restarts: u8, disk_slots: u8) {
        self.audio_words = audio_words & AUDIO_MASK;
        self.audio_restarts = audio_restarts & self.audio_words;
        self.disk_slots = disk_slots & DISK_MASK;
    }

    /// Adds the latched requests to those of the other bus users.
    #[must_use]
    pub const fn requests(&self, others: Requests) -> Requests {
        Requests {
            audio: self.audio_words,
            disk: self.disk_slots,
            ..others
        }
    }

    /// Applies a pointer or location register write. Returns false for an
    /// address other than `DSKPTx` or `AUDnLCx`.
    pub fn write(&mut self, reg: Reg, value: u16) -> bool {
        match reg {
            Reg::DSKPTH => self.disk_pointer = with_high(self.disk_pointer, value) & ADDRESS_MASK,
            Reg::DSKPTL => self.disk_pointer = with_low(self.disk_pointer, value) & ADDRESS_MASK,
            _ => {
                let offset = reg.offset().wrapping_sub(Reg::AUD0LCH.offset());
                if offset >= 0x40 {
                    return false;
                }
                let location = &mut self.audio_location[usize::from(offset >> 4)];
                *location = match offset & 0x0F {
                    0 => with_high(*location, value),
                    2 => with_low(*location, value),
                    _ => return false,
                } & ADDRESS_MASK;
            }
        }
        true
    }

    /// Takes the address and destination of a granted audio word. Call
    /// only for [`crate::slot::Owner::Audio`] in the granted slot.
    pub fn fetch_audio(&mut self, channel: u8) -> Option<(u32, Reg)> {
        if channel >= 4 {
            return None;
        }
        let bit = 1 << channel;
        if self.audio_words & bit == 0 {
            return None;
        }
        let index = usize::from(channel & 3);
        let address = self.audio_pointer[index] & ADDRESS_MASK;
        self.audio_pointer[index] = if self.audio_restarts & bit != 0 {
            self.audio_location[index] & ADDRESS_MASK
        } else {
            (address + 2) & ADDRESS_MASK
        };
        self.audio_words &= !bit;
        self.audio_restarts &= !bit;
        Some((address, Reg::audio(channel, AudioField::Data)))
    }

    /// Takes the Chip RAM address of a granted disk word. Call only for
    /// [`crate::slot::Owner::Disk`] after Paula has supplied a word or
    /// accepted a memory read for that slot.
    pub fn disk_address(&mut self, slot: Slot) -> Option<u32> {
        let Some(FixedSlot::Disk(index)) = fixed_slot(slot) else {
            return None;
        };
        let bit = 1 << index;
        if self.disk_slots & bit == 0 {
            return None;
        }
        self.disk_slots &= !bit;
        let address = self.disk_pointer & ADDRESS_MASK;
        self.disk_pointer = (address + 2) & ADDRESS_MASK;
        Some(address)
    }
}

#[cfg(test)]
mod tests;
