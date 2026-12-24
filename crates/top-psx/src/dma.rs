// SPDX-License-Identifier: MPL-2.0
//! PlayStation DMA controller: seven channels, control and interrupt
//! registers.
//!
//! # Used in
//!
//! - Every console model, inside the CPU package.
//!
//! # Overview
//!
//! Seven channels move 32-bit words between main RAM and a device. The CPU
//! is modelled as stopped meanwhile (`consensus`, U-4587). Each channel has a base address, a block control and a
//! channel control register; two shared registers hold priorities, enables
//! and the interrupt state \[1] (`doc (psx-spx)`).
//!
//! | Channel | Device |
//! |---:|---|
//! | 0 | motion decoder, input |
//! | 1 | motion decoder, output |
//! | 2 | graphics (data and linked command lists) |
//! | 3 | CD-ROM |
//! | 4 | sound |
//! | 5 | expansion port |
//! | 6 | ordering-table clear (no device) |
//!
//! # Register / port map
//!
//! Offsets from `0x1f80_1080`; channel `n` uses `0x10 × n`.
//!
//! | Offset | Name | Contents |
//! |---|---|---|
//! | `0x10n + 0` | `MADR` | bits 23..0 base address; bits 31..24 zero |
//! | `0x10n + 4` | `BCR` | burst: bits 15..0 word count, 0 means `0x1_0000`. Request mode: bits 15..0 words per block, bits 31..16 block count. Unused for linked lists |
//! | `0x10n + 8` | `CHCR` | see below |
//! | `0x70` | `DPCR` | per channel `n`, bits `4n+2..4n` priority and bit `4n+3` enable; reset `0x0765_4321` |
//! | `0x74` | `DICR` | see below |
//!
//! `CHCR`:
//!
//! | Bits | Field |
//! |---|---|
//! | 0 | direction: 0 = device to RAM, 1 = RAM to device |
//! | 1 | address step: 0 = +4, 1 = −4 |
//! | 8 | chopping (burst mode; quirk 10) |
//! | 10..9 | sync mode: 0 burst, 1 on device request by blocks, 2 linked list, 3 reserved |
//! | 18..16 | chopping DMA window: 1 << value words |
//! | 22..20 | chopping CPU window: 1 << value clocks |
//! | 24 | start / busy |
//! | 28 | start without a device request |
//! | 29 | pause (quirk 2) |
//! | 30 | bus snooping; no known effect |
//!
//! `DICR`:
//!
//! | Bits | Field |
//! |---|---|
//! | 6..0 | per channel: interrupt per block instead of at completion (quirk 8) |
//! | 15 | bus error; forces the master flag (quirk 8) |
//! | 22..16 | per channel interrupt enable |
//! | 23 | master enable |
//! | 30..24 | per channel flag; writing 1 clears |
//! | 31 | master flag, read only |
//!
//! # Behaviour and quirks
//!
//! 1. A channel runs when its `DPCR` enable bit and `CHCR` bit 24 are set
//!    and its device requests a transfer. Bit 28 starts it without a
//!    request; channel 6 has no device and needs bit 28 \[1].
//! 2. Bit 28 is cleared when the transfer begins and bit 24 when it
//!    completes. Bit 29 holds back a burst started by bit 28; in the other
//!    modes it keeps bit 28 set \[1].
//! 3. In burst mode `MADR` and `BCR` keep their written values, unless
//!    chopping is on: then both follow the transfer. In request mode
//!    `MADR` advances and the block count runs down to zero. In linked
//!    list mode `MADR` follows the list. An updated address has bits 1..0
//!    clear \[1].
//! 4. Linked list (channel 2, RAM to device): each node starts with a word
//!    holding the next node's address in bits 23..0 and the number of
//!    following words in bits 31..24. The list ends at `0x00ff_ffff`. Any
//!    other address outside the RAM window stops the transfer with a bus
//!    error, which some programs use as an end marker \[1]. The board knows
//!    the window; it calls [`Dma::bus_error`].
//! 5. Channel 6 writes a list backwards: each word points at the word four
//!    bytes below, and the last word written is `0x00ff_ffff`. Its `CHCR`
//!    keeps only bits 24, 28 and 30; bit 1 always reads one \[1].
//! 6. Master flag = bit 15, or bit 23 and any channel flag. A channel flag
//!    is set only while its enable bit and bit 23 are both set; once set it
//!    stays until acknowledged. The DMA interrupt request rises when the
//!    master flag goes from 0 to 1 \[1].
//! 7. Priority: a lower `DPCR` field wins; equal fields go to the higher
//!    channel number \[1]. Bits 30..28 hold the priority of the CPU.
//! 8. `DICR` bits 6..0 select interrupts after every block or list node
//!    instead of at completion. Bit 15 is set by a bus error and by
//!    software \[1].
//! 9. **Time.** One word takes 1 clock to or from the motion decoder, the
//!    graphics chip and channel 6, 4 clocks for sound and 20 for the
//!    expansion port. CD-ROM takes 24 clocks with the bus settings of the
//!    firmware and 40 with those most programs choose. RAM adds one clock
//!    per 16 words, and one per 8 words for sound \[1]. \[1] doubts its
//!    figure for sound, and a list header costs 10 clocks, or 15 if words
//!    follow (`single-source (Mednafen)` \[3]). U-4580.
//! 10. A zero size or count means `0x1_0000` in every mode. Chopping in
//!     request mode hangs the channel \[1]. Sync mode 3 is reserved
//!     (U-4585).
//! 11. `CHCR` appears a second time at offset `0x10n + 0xc` \[2].
//! 12. Offsets `0x78` and `0x7c` read values nobody has explained \[1].
//!     They are not modelled.
//!
//! # Known unknowns
//!
//! - U-4580: clocks per word on each channel.
//! - U-4584: what a bus error does to the channel that caused it.
//! - U-4585: sync mode 3, and bit 8 in linked-list mode.
//! - U-4587: how far the CPU runs during a transfer.
//!
//! # References
//!
//! 1. `psx-spx`, "DMA Channels", <https://psx-spx.consoledev.net/dmachannels/>.
//!    Community specification.
//! 2. `psx-spx`, "Memory Map", section "Memory Mirrors",
//!    <https://psx-spx.consoledev.net/memorymap/>.
//! 3. Mednafen `psx`:
//!    `ref: beetle-psx-libretro@afb665d0b73fe47baac70106baf85802ac0f57a2:mednafen/psx/dma.c:605-616`.
//!    Read for behaviour.

use top_state::pod_struct;

/// Number of channels.
pub const CHANNELS: usize = 7;
/// The address bits `MADR` keeps \[1].
pub const MADR_MASK: u32 = 0x00ff_ffff;
/// The `CHCR` bits channels 0 to 5 keep (register table).
pub const CHCR_WRITE_MASK: u32 = 0x7177_0703;
/// The `CHCR` bits channel 6 keeps (quirk 5).
pub const CHCR_OTC_WRITE_MASK: u32 = 0x5100_0000;
/// The `CHCR` bits channel 6 always reads as set (quirk 5).
pub const CHCR_OTC_FIXED: u32 = 0x0000_0002;
/// `CHCR` start / busy.
pub const CHCR_BUSY: u32 = 1 << 24;
/// `CHCR` start without a device request.
pub const CHCR_TRIGGER: u32 = 1 << 28;
/// `CHCR` pause (quirk 2).
pub const CHCR_PAUSE: u32 = 1 << 29;
/// `DPCR` after reset \[1].
pub const DPCR_RESET: u32 = 0x0765_4321;
/// `DICR` bus error flag; forces the master flag (quirk 8).
pub const DICR_FORCE: u32 = 1 << 15;
/// `DICR` master enable.
pub const DICR_MASTER_ENABLE: u32 = 1 << 23;
/// `DICR` master flag, read only.
pub const DICR_MASTER_FLAG: u32 = 1 << 31;
/// The address that ends a linked list (quirk 4).
pub const LIST_END: u32 = 0x00ff_ffff;

/// `DICR` bits stored as written.
const DICR_STORED: u32 = 0x00ff_807f;
/// `DICR` channel flags.
const DICR_FLAGS: u32 = 0x7f00_0000;

/// The device behind a channel; the discriminant is the channel number.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum Device {
    MdecIn = 0,
    MdecOut = 1,
    Gpu = 2,
    Cdrom = 3,
    Spu = 4,
    Expansion = 5,
    OrderingTable = 6,
}

impl Device {
    /// Every channel in number order.
    pub const ALL: [Self; CHANNELS] = [
        Self::MdecIn,
        Self::MdecOut,
        Self::Gpu,
        Self::Cdrom,
        Self::Spu,
        Self::Expansion,
        Self::OrderingTable,
    ];

    /// The channel number.
    #[must_use]
    pub const fn index(self) -> usize {
        self as usize
    }

    /// The channel with this number, if it exists.
    #[must_use]
    pub fn from_index(index: usize) -> Option<Self> {
        Self::ALL.get(index).copied()
    }
}

/// Transfer direction, `CHCR` bit 0.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Direction {
    ToRam,
    FromRam,
}

/// Sync mode, `CHCR` bits 10..9.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SyncMode {
    Burst,
    Request,
    LinkedList,
    Reserved,
}

/// Chopping windows of a burst (register table).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Chop {
    /// Words moved before the bus goes back to the CPU.
    pub dma_words: u32,
    /// System clocks the CPU then runs.
    pub cpu_clocks: u32,
}

/// What a started channel is going to move.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Plan {
    /// One run of `words` words, optionally chopped.
    Burst { words: u32, chop: Option<Chop> },
    /// `blocks` blocks of `words_per_block` words, one per device request.
    Blocks { words_per_block: u32, blocks: u32 },
    /// Nodes of a linked list until the end marker (quirk 4).
    LinkedList,
    /// Channel 6: `words` list entries written downwards (quirk 5).
    OrderingTable { words: u32 },
    /// Sync mode 3, or chopping in request mode: the channel never
    /// completes (quirk 10, U-4585).
    Hang,
}

/// The three registers of one channel.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Channel {
    madr: u32,
    bcr: u32,
    chcr: u32,
}

pod_struct!(Channel {
    1 => madr: u32 => 0..0x0100_0000,
    2 => bcr: u32,
    3 => chcr: u32,
});

/// A zero count field means `0x1_0000` (register table, quirk 10).
const fn count(field: u32) -> u32 {
    match field as u16 {
        0 => 0x1_0000,
        value => value as u32,
    }
}

impl Channel {
    /// The base address register.
    #[must_use]
    pub const fn madr(&self) -> u32 {
        self.madr
    }

    /// The block control register.
    #[must_use]
    pub const fn bcr(&self) -> u32 {
        self.bcr
    }

    /// The channel control register. Channel 6 always holds its fixed bit
    /// (quirk 5).
    #[must_use]
    pub const fn chcr(&self) -> u32 {
        self.chcr
    }

    /// Transfer direction.
    #[must_use]
    pub const fn direction(&self) -> Direction {
        if self.chcr & 1 == 0 {
            Direction::ToRam
        } else {
            Direction::FromRam
        }
    }

    /// Address change per word: +4 or −4.
    #[must_use]
    pub const fn step(&self) -> i32 {
        if self.chcr & 2 == 0 { 4 } else { -4 }
    }

    /// Sync mode.
    #[must_use]
    pub const fn sync_mode(&self) -> SyncMode {
        match (self.chcr >> 9) & 3 {
            0 => SyncMode::Burst,
            1 => SyncMode::Request,
            2 => SyncMode::LinkedList,
            _ => SyncMode::Reserved,
        }
    }

    /// Chopping windows, when chopping is enabled.
    #[must_use]
    pub const fn chop(&self) -> Option<Chop> {
        if self.chcr & (1 << 8) == 0 {
            None
        } else {
            Some(Chop {
                dma_words: 1 << ((self.chcr >> 16) & 7),
                cpu_clocks: 1 << ((self.chcr >> 20) & 7),
            })
        }
    }

    /// Whether start / busy is set.
    #[must_use]
    pub const fn busy(&self) -> bool {
        self.chcr & CHCR_BUSY != 0
    }

    /// Moves `MADR` by a number of words (quirk 3).
    const fn advance(&mut self, words: u32) {
        let bytes = words.wrapping_mul(4);
        let moved = if self.step() > 0 {
            self.madr.wrapping_add(bytes)
        } else {
            self.madr.wrapping_sub(bytes)
        };
        self.madr = moved & MADR_MASK & !3;
    }

    /// Whether the start without a request is set.
    #[must_use]
    pub const fn triggered(&self) -> bool {
        self.chcr & CHCR_TRIGGER != 0
    }

    /// What the channel moves if it starts now. `ordering_table` selects
    /// the fixed behaviour of channel 6 (quirk 5).
    #[must_use]
    pub const fn plan(&self, ordering_table: bool) -> Plan {
        if ordering_table {
            return Plan::OrderingTable {
                words: count(self.bcr),
            };
        }
        match self.sync_mode() {
            SyncMode::Burst => Plan::Burst {
                words: count(self.bcr),
                chop: self.chop(),
            },
            SyncMode::Request if self.chop().is_some() => Plan::Hang,
            SyncMode::Request => Plan::Blocks {
                words_per_block: count(self.bcr),
                blocks: count(self.bcr >> 16),
            },
            SyncMode::LinkedList => Plan::LinkedList,
            SyncMode::Reserved => Plan::Hang,
        }
    }
}

/// Splits a linked-list header word into the next node's address and the
/// number of words that follow the header (quirk 4).
#[must_use]
pub const fn list_header(word: u32) -> (u32, u32) {
    (word & MADR_MASK, word >> 24)
}

/// Whether a next-node address is the end marker (quirk 4).
#[must_use]
pub const fn list_ends(next: u32) -> bool {
    next & MADR_MASK == LIST_END
}

/// Clocks of a CD-ROM word with the bus settings of the firmware (quirk 9).
pub const CD_WORD_CLOCKS_FIRMWARE: u32 = 24;
/// Clocks of a CD-ROM word with the bus settings most programs choose.
pub const CD_WORD_CLOCKS_USUAL: u32 = 40;

/// System clocks a run of `words` words takes on a channel, without the
/// time its device needs (quirk 9). `cd_word` is the time of a CD-ROM word.
#[must_use]
pub const fn transfer_clocks(device: Device, words: u32, cd_word: u32) -> u32 {
    match device {
        Device::MdecIn | Device::MdecOut | Device::Gpu | Device::OrderingTable => {
            words + words.div_ceil(16)
        }
        Device::Spu => words * 4 + words.div_ceil(8),
        Device::Cdrom => words * cd_word,
        Device::Expansion => words * 20,
    }
}

/// System clocks to read a list header that announces `words` words
/// (quirk 9).
#[must_use]
pub const fn list_header_clocks(words: u32) -> u32 {
    if words == 0 { 10 } else { 15 }
}

/// The word channel 6 writes at `address`: a pointer to the word below, or
/// the end marker for the last one (quirk 5). The pointer is masked to the
/// width of `MADR`, which is `inferred`.
#[must_use]
pub const fn ordering_table_word(address: u32, last: bool) -> u32 {
    if last {
        LIST_END
    } else {
        address.wrapping_sub(4) & MADR_MASK
    }
}

/// The DMA controller registers.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Dma {
    channels: [Channel; CHANNELS],
    dpcr: u32,
    dicr: u32,
}

pod_struct!(Dma {
    1 => channels: [Channel; CHANNELS],
    2 => dpcr: u32,
    3 => dicr: u32 => 0..0x8000_0000,
});

impl Default for Dma {
    fn default() -> Self {
        Self::new()
    }
}

impl Dma {
    /// The state after reset \[1].
    #[must_use]
    pub const fn new() -> Self {
        let mut channels = [Channel {
            madr: 0,
            bcr: 0,
            chcr: 0,
        }; CHANNELS];
        channels[Device::OrderingTable as usize].chcr = CHCR_OTC_FIXED;
        Self {
            channels,
            dpcr: DPCR_RESET,
            dicr: 0,
        }
    }

    /// The registers of one channel.
    #[must_use]
    pub const fn channel(&self, device: Device) -> &Channel {
        &self.channels[device.index()]
    }

    /// The priority field of a channel, 0 (highest) to 7 (quirk 7).
    #[must_use]
    pub const fn priority(&self, device: Device) -> u8 {
        ((self.dpcr >> (4 * device.index())) & 7) as u8
    }

    /// Whether a channel is enabled in `DPCR`.
    #[must_use]
    pub const fn enabled(&self, device: Device) -> bool {
        self.dpcr & (8 << (4 * device.index())) != 0
    }

    /// Whether a channel interrupts per block (quirk 8, U-4584).
    #[must_use]
    pub const fn block_interrupts(&self, device: Device) -> bool {
        self.dicr & (1 << device.index()) != 0
    }

    /// The master flag (quirk 6).
    #[must_use]
    pub const fn master_flag(&self) -> bool {
        self.dicr & DICR_FORCE != 0
            || (self.dicr & DICR_MASTER_ENABLE != 0 && self.dicr & DICR_FLAGS != 0)
    }

    /// Whether a channel can move data now. `request` is the level of the
    /// device's request line (quirk 1).
    #[must_use]
    pub const fn runnable(&self, device: Device, request: bool) -> bool {
        let channel = &self.channels[device.index()];
        if !self.enabled(device) || !channel.busy() {
            return false;
        }
        if matches!(device, Device::OrderingTable) {
            return channel.triggered();
        }
        match channel.sync_mode() {
            SyncMode::Burst => request || (channel.triggered() && channel.chcr & CHCR_PAUSE == 0),
            SyncMode::Request | SyncMode::LinkedList => request || channel.triggered(),
            SyncMode::Reserved => false,
        }
    }

    /// The channel that gets the bus among those that can run (quirk 7).
    #[must_use]
    pub fn winner(&self, requests: [bool; CHANNELS]) -> Option<Device> {
        let mut best: Option<Device> = None;
        for device in Device::ALL {
            if !self.runnable(device, requests[device.index()]) {
                continue;
            }
            // Later channels replace earlier ones on a tie.
            if best.is_none_or(|current| self.priority(device) <= self.priority(current)) {
                best = Some(device);
            }
        }
        best
    }

    /// Marks the start of a transfer: clears the trigger bit and returns
    /// what to move (quirk 2).
    pub fn begin(&mut self, device: Device) -> Plan {
        let channel = &mut self.channels[device.index()];
        if channel.chcr & CHCR_PAUSE == 0 || matches!(channel.sync_mode(), SyncMode::Burst) {
            channel.chcr &= !CHCR_TRIGGER;
        }
        channel.plan(matches!(device, Device::OrderingTable))
    }

    /// Accounts for one finished block in request mode: advances `MADR` and
    /// decrements the block count. Returns the blocks left (quirk 3).
    pub fn finish_block(&mut self, device: Device) -> u32 {
        let channel = &mut self.channels[device.index()];
        let words = count(channel.bcr);
        channel.advance(words);
        let blocks = (channel.bcr >> 16).wrapping_sub(1) & 0xffff;
        channel.bcr = (channel.bcr & 0xffff) | (blocks << 16);
        blocks
    }

    /// Accounts for `words` words of a chopped burst: advances `MADR` and
    /// counts `BCR` down. Returns the words left (quirk 3).
    pub fn finish_window(&mut self, device: Device, words: u32) -> u32 {
        let channel = &mut self.channels[device.index()];
        channel.advance(words);
        let left = count(channel.bcr).saturating_sub(words);
        channel.bcr = (channel.bcr & 0xffff_0000) | (left & 0xffff);
        left
    }

    /// Sets `MADR` while a linked list is followed (quirk 3).
    pub fn set_address(&mut self, device: Device, address: u32) {
        self.channels[device.index()].madr = address & MADR_MASK;
    }

    /// Stops a channel that reached an address outside RAM: clears start /
    /// busy and sets the bus error flag. Returns `true` when the DMA
    /// interrupt request rises (quirks 4 and 8, U-4584).
    pub fn bus_error(&mut self, device: Device) -> bool {
        let before = self.master_flag();
        self.channels[device.index()].chcr &= !CHCR_BUSY;
        self.dicr |= DICR_FORCE;
        !before
    }

    /// Requests a per-block interrupt for a channel, if `DICR` allows it.
    /// Returns `true` when the DMA interrupt request rises (quirks 6, 8).
    pub fn raise(&mut self, device: Device) -> bool {
        let before = self.master_flag();
        let needed = DICR_MASTER_ENABLE | (1 << (16 + device.index()));
        if self.dicr & needed == needed {
            self.dicr |= 1 << (24 + device.index());
        }
        !before && self.master_flag()
    }

    /// Marks a transfer complete: clears start / busy and raises the
    /// channel's flag. Returns `true` when the DMA interrupt request rises
    /// (quirks 2, 6).
    pub fn complete(&mut self, device: Device) -> bool {
        self.channels[device.index()].chcr &= !CHCR_BUSY;
        self.raise(device)
    }

    /// Reads the word at a byte offset from `0x1f80_1080`. `None` means the
    /// offset holds no described register.
    #[must_use]
    pub fn read(&self, offset: u32) -> Option<u32> {
        match offset & !3 {
            0x70 => Some(self.dpcr),
            0x74 => {
                let master = if self.master_flag() {
                    DICR_MASTER_FLAG
                } else {
                    0
                };
                Some(self.dicr | master)
            }
            aligned => {
                let device = Device::from_index(usize::try_from(aligned >> 4).ok()?)?;
                let channel = &self.channels[device.index()];
                match aligned & 0xc {
                    0x0 => Some(channel.madr),
                    0x4 => Some(channel.bcr),
                    _ => Some(channel.chcr),
                }
            }
        }
    }

    /// Writes the word at a byte offset from `0x1f80_1080`. Returns `true`
    /// when the DMA interrupt request rises because of the write (quirk 6).
    /// A write to an offset without a described register is ignored.
    pub fn write(&mut self, offset: u32, value: u32) -> bool {
        match offset & !3 {
            0x70 => {
                self.dpcr = value;
                false
            }
            0x74 => {
                let before = self.master_flag();
                let flags = self.dicr & DICR_FLAGS & !value;
                self.dicr = (value & DICR_STORED) | flags;
                !before && self.master_flag()
            }
            aligned => {
                let Some(device) = usize::try_from(aligned >> 4)
                    .ok()
                    .and_then(Device::from_index)
                else {
                    return false;
                };
                let channel = &mut self.channels[device.index()];
                match aligned & 0xc {
                    0x0 => channel.madr = value & MADR_MASK,
                    0x4 => channel.bcr = value,
                    _ if matches!(device, Device::OrderingTable) => {
                        channel.chcr = (value & CHCR_OTC_WRITE_MASK) | CHCR_OTC_FIXED;
                    }
                    _ => channel.chcr = value & CHCR_WRITE_MASK,
                }
                false
            }
        }
    }
}
