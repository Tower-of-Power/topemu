// SPDX-License-Identifier: MPL-2.0
//! Neo Geo memory card: the 2 KiB JEIDA SRAM card of the AES and the MVS.
//!
//! This is the memory-card part of the S-NG-MVS specification (issue #845,
//! plan M-NG phase 1). The header and the cited constants are the
//! specification; [`MemoryCard`] and its helpers below implement the 2 KiB
//! JEIDA card slot that I-NG-CARD1 (issue #883) owns. The system latch bits
//! that lock and select the card (Q2, Q3, Q4) and the card wait states are
//! S-NG-SYS ([`super::board`], latch table and quirk 18); this header refers
//! to them and does not repeat them.
//!
//! # Used in
//!
//! The AES (front card slot) and the MVS boards with a card connector: MV-1,
//! MV-2B, MV-4 and MV-6 through a header, MV-2F with an onboard slot, MV-4F
//! through a header. The MV-1F, MV-1FZ and the later single-slot boards
//! (MV-1A, MV-1AX, MV-1B, MV-1C) have none (MAME board table). MAME fits a card
//! to its MV-1, MV-2F, MV-4F, MV-6F and AES machines and not to MV-1F or
//! MV-1FZ. Geolith always offers a card; `FBNeo` offers one on every cartridge
//! system. \[1]\[2]\[6]\[8]
//!
//! # Overview
//!
//! SNK sold one card, NEO-IC8: a 2 KiB × 8 static RAM with a soldered lithium
//! cell and no attribute memory (MAME device comment, which names two PCB
//! variants with Sharp SRAMs). The card follows the JEIDA 3.0 memory-card
//! interface (`FBNeo` comment; the wiki agrees). \[2]\[8]\[9]
//!
//! The card is 8 bits wide. Its data lines meet the **low** byte (D7–D0) of
//! the 68000 bus, but the board enables it with the **upper** data strobe
//! (/UDS). Card byte *n* therefore sits in the low byte of the 68000 word at
//! `800000 + 2n`. The 2 KiB card occupies 4 KiB of addresses and repeats
//! every 4 KiB through `BFFFFF` (MAME keeps the low 11 bits of the word offset,
//! Geolith keeps `(address >> 1) & 0x7FF`: consensus). \[1]\[2]\[6]
//!
//! # Register / port map
//!
//! ```text
//! Address           Dir     Function                                                  Source
//! 800000-BFFFFF     r/w     card window: card byte n in the low byte of word 800000+2n,  consensus (quirks 1–3)
//!                           mirrored every 1000h
//! 380000 (even)     read    status B: bit 4 CD1, bit 5 CD2 (0 = card inserted),        consensus; S-NG-SYS status table
//!                           bit 6 WP (1 = write protected)
//! 380011            write   card bank: data bits 2..0 → card address bits 23..21         MAME (quirk 6)
//! 3A0005 / 3A0015   write   latch Q2 clear / set: write lock 1 released / engaged       S-NG-SYS latch table
//! 3A0007 / 3A0017   write   latch Q3 clear / set: write lock 2 engaged / released       S-NG-SYS latch table
//! 3A0009 / 3A0019   write   latch Q4 clear / set: register (attribute) space / normal   S-NG-SYS latch table (quirk 5)
//! ```
//!
//! # Behaviour and quirks
//!
//! 1. **Word reads.** A word read returns `FF` in the high byte and the card
//!    byte in the low byte (consensus: MAME and Geolith). \[1]\[2]\[6]
//! 2. **Byte reads.** The card answers only when /UDS is active, and its data
//!    is on the low lane. In MAME a byte read of the even address enables the
//!    card but the CPU takes the high lane, which reads `FF`; a byte read of
//!    the odd address does not enable the card and reads `FF`. So no byte
//!    read returns card data. Geolith returns card data for odd-address byte
//!    reads and `FF` for even ones; `FBNeo` does the same for its 8-bit card.
//!    The wiki says access must be a word or an upper-byte access. Adopted:
//!    MAME (board reference, agrees with the device comment and the wiki).
//!    [U-2457] \[1]\[2]\[6]\[8]\[9]
//! 3. **Writes.** A word write stores its low byte. A byte write to the even
//!    address also stores the byte, because the 68000 drives a byte write on
//!    both halves of the data bus (MAME stores the low lane of the bus). A
//!    byte write to the odd address does not assert /UDS and is ignored in
//!    MAME; Geolith and `FBNeo` store it. Adopted: MAME. A write lands only
//!    when the card is present, both write locks are released (Q2 clear and
//!    Q3 set, S-NG-SYS) and the card's own write-protect switch is off
//!    (quirk 7). [U-2457] \[1]\[2]\[6]\[8]
//! 4. **Locks.** MAME and Geolith gate writes on the two latch locks;
//!    `FBNeo` ignores them and gates writes only on its write-protect option.
//!    Adopted: both locks (consensus of MAME and Geolith). \[2]\[6]\[8]
//! 5. **Register select (Q4).** With Q4 clear the card's attribute space is
//!    selected; SNK cards have none, and MAME then reads `FFFF` while writes
//!    still reach the data array when unlocked. Geolith tracks the bit and
//!    ignores it; `FBNeo` ignores it. Adopted: MAME. [U-2458] \[2]\[6]\[8]\[9]
//! 6. **Card bank (`380011`).** MAME puts data bits 2..0 on card address bits
//!    23..21; Geolith marks the register TODO; `FBNeo` ignores it. With the
//!    2 KiB card the bank changes nothing visible, because the card decodes
//!    only 11 address bits (MAME masks to 11 bits, consensus of effect). The
//!    register only matters for larger cards (quirk 10). [U-2458]
//!    \[1]\[6]\[8]\[9]
//! 7. **Detect and write-protect signals.** Status B bits 4 and 5 are the
//!    card-detect lines (both 0 with a card), bit 6 the write-protect line
//!    (1 = protected): consensus of MAME, Geolith, `FBNeo` and the wiki on the
//!    bits (`FBNeo`'s comment names bit 5 "READY", MAME and the wiki CD2).
//!    With no card, MAME and `FBNeo` read all three bits as 1; Geolith leaves
//!    bit 6 at 0. Adopted: all three 1 (two of three). MAME never reports
//!    write protection; Geolith reports it but still writes; `FBNeo` reports
//!    it and blocks writes. Adopted: a protected card reports bit 6 = 1 and
//!    ignores writes (`single-source (FBNeo)`; the reference does not model
//!    the switch). [U-2460] \[1]\[2]\[6]\[7]\[8]\[9]
//! 8. **No card.** With no card inserted the window reads all ones (MAME
//!    `FFFF`, `FBNeo` `FF`) and writes are ignored (consensus). On a board
//!    without a card connector the range follows the S-NG-SYS open-bus rule
//!    (MAME maps 800000–800FFF to its open-bus reader there; U-2401).
//!    \[1]\[2]\[8]
//! 9. **Insertion and ejection.** The card is a user object (plan D9) and its
//!    detect lines are level inputs. MAME inserts and removes cards without a
//!    reset; `FBNeo` has a run-time insert and eject action; Geolith fixes the
//!    choice at load. Contract (plan D8): insertion, ejection and the
//!    write-protect switch are timestamped input events; the selected card
//!    and its 2,048 bytes are mutable state; an access at or after the
//!    ejection instant sees no card. The contact order of CD1 and CD2 during
//!    insertion is not known. [U-2460] \[2]\[4]\[6]\[8]
//! 10. **Size and larger cards.** Only the 2 KiB 8-bit card is in the
//!     contract. MAME's device comment says the BIOS supports 8-bit and
//!     16-bit cards of 2 to 16 KiB, but MAME loads only 2 KiB images.
//!     `FBNeo` keeps a 128 KiB buffer addressed by byte address with no
//!     4 KiB mirror, offers a 16-bit card option, and sizes a saved card from
//!     its header. `FBNeo`'s comment says the BIOS finds the card size by
//!     writing the first byte of each 2 KiB block; on a 2 KiB card the mirror
//!     makes those writes land on the same byte. Larger and 16-bit geometries
//!     stay out until qualified. [U-2459] \[2]\[8]\[9]
//! 11. **Blank card.** MAME creates a new card filled with zeros and lets the
//!     BIOS format it; Geolith ships a pre-formatted image. Adopted: zero
//!     fill (MAME); `TopEmu` never ships a BIOS-formatted image. \[2]\[6]
//!
//! ## Card format (BIOS-defined, informational)
//!
//! The format belongs to the BIOS, not to the hardware; the core never reads
//! it. Debugger and storage tooling (plan D9) may use it. Source: the
//! neogeodev wiki, `single-source`. \[9]
//!
//! - 64-byte blocks. Block 0 is a header: the card's address-space size as a
//!   word at offset `0A` (`1000` for a 2 KiB 8-bit card), two FAT checksums
//!   at `0D` and `0E`, a user-name flag at `0F`, a 16-byte user name at
//!   `10`, a 16-byte magic field at `20` and a region byte at `30`
//!   (0 Japan, 1 USA, 2 Europe).
//! - A directory starts at offset `40`, four bytes per entry: save number
//!   (0–15, `FF` free), the game's NGH number (word), the first block.
//! - Two copies of a FAT, one byte per block: `00` free, `01` last block of a
//!   chain, `02` reserved by the system, otherwise the next block.
//! - Sizes from 2 to 16 KiB in 2 KiB steps.
//!
//! Offsets above count card bytes, not 68000 addresses.
//!
//! # Known unknowns
//!
//! - [U-2457] — Memory card byte-lane access
//! - [U-2458] — Memory card register select and bank register
//! - [U-2459] — Larger and 16-bit memory cards
//! - [U-2460] — Memory card detect, write-protect and hot insertion
//!
//! # References
//!
//! Pinned revisions are those in `docs/process/CLEAN-ROOM.md` (Neo Geo AES /
//! MVS cartridge row). Citations name behaviour; nothing is copied.
//!
//! 1. MAME `src/mame/snk/neogeo.cpp` — `ref: mame@7713cf7196a5f412c206117ce2c0d01320e5379f:src/mame/snk/neogeo.cpp`:
//!    board features table 150–170, card bank 940–942, card status and
//!    accesses 1063–1098, card window installed when a card is fitted
//!    1590–1595, open-bus range without a card 1733, AES window 1765, status
//!    port 1839–1843, card wiring to the latch 1976–1984, board machines
//!    2019–2108.
//! 2. MAME `src/mame/snk/ng_memcard.cpp` — `ref: mame@7713cf7196a5f412c206117ce2c0d01320e5379f:src/mame/snk/ng_memcard.cpp`:
//!    card description 5–20, 2 KiB image only 64–75, zero-filled new card
//!    83–92, read and write conditions 95–107, lock and select lines 110–123.
//! 3. S-NG-SYS, [`super::board`]: latch table (Q2–Q4), status inputs, quirk 18
//!    (two extra 68000 cycles per card access), quirk 19 and U-2401 (open bus).
//! 4. M-NG plan r2, decisions D8 and D9:
//!    <https://plans.paulo.dev/p/m-ng-neo-geo-aes-mvs-b5b38b21>.
//! 5. `docs/process/CLEAN-ROOM.md`, "Existing emulators are the baseline".
//! 6. Geolith `src/geo_m68k.c` — `ref: Geolith@b165a0dfbfcb3b048f6da3f61cbeab2cc57f9a43:src/geo_m68k.c`:
//!    byte read 888–896, word read 961–968, card bank TODO 1011–1014, locks
//!    and register select 1054–1068 and 1093–1106, byte write 1137–1142, word
//!    write 1237–1242, reset 1288–1290. `src/geo_memcard.c:37-300`
//!    (pre-formatted image, not reproduced).
//! 7. Geolith `libretro/libretro.c` — `ref: Geolith@b165a0dfbfcb3b048f6da3f61cbeab2cc57f9a43:libretro/libretro.c:330-345,805-824`
//!    (status bits, card and write-protect options).
//! 8. `FBNeo` `src/burn/drv/neogeo/neo_run.cpp` — `ref: FBNeo@c6e0c6995e71524e90757740645c857257cefd44:src/burn/drv/neogeo/neo_run.cpp`:
//!    card comment 16–24, insertion and size from the header 1354–1386, byte
//!    handlers 2537–2560, window mapping 4118–4122, start state 4332–4338,
//!    status bits 4849–4858.
//! 9. neogeodev wiki, page "Memory card" (revision of 2026-12-08),
//!    <https://wiki.neogeodev.org/index.php?title=Memory_card> — community
//!    documentation, `single-source`; read 2026-12-17 through a fetch summary.
//!
//! Provenance. Written 2026-12-17 by a research agent that read the references
//! above only as evidence. No reference-source file was copied. Scratch clones
//! were fetched at the pinned revisions and removed afterwards. No hardware
//! was measured; `hw-measured` appears nowhere.

/// First address of the card window. Consensus \[1]\[6]\[8].
pub const CARD_WINDOW_BASE: u32 = 0x80_0000;
/// Last address of the card window. Consensus \[1]\[6]\[8].
pub const CARD_WINDOW_LAST: u32 = 0xBF_FFFF;
/// 68000 address span of the 2 KiB card (one card byte per word); the window
/// repeats with this period. Consensus (MAME, Geolith) \[1]\[2]\[6].
pub const CARD_ADDRESS_SPAN: u32 = 0x1000;

/// 68000 byte address of the card bank register (odd byte). MAME \[1].
pub const CARD_BANK_PORT: u32 = 0x38_0011;
/// Data bits of the card bank register. MAME \[1].
pub const CARD_BANK_MASK: u8 = 0x07;
/// Card address bit that the lowest bank bit drives. MAME \[1].
pub const CARD_BANK_SHIFT: u32 = 21;

/// 68000 byte address of the status byte with the card lines (even byte of
/// status B). Consensus \[1]\[6]\[8].
pub const CARD_STATUS_PORT: u32 = 0x38_0000;
/// Status bit: card detect 1 (0 = inserted). Consensus \[1]\[7]\[8]\[9].
pub const CARD_DETECT_1: u8 = 0x10;
/// Status bit: card detect 2 (0 = inserted). Consensus \[1]\[7]\[8]\[9].
pub const CARD_DETECT_2: u8 = 0x20;
/// Status bit: write protect (1 = protected). Consensus \[7]\[8]\[9].
pub const CARD_WRITE_PROTECT: u8 = 0x40;
/// The three card status bits with no card inserted. Two of three (MAME, `FBNeo`) \[1]\[8].
pub const CARD_STATUS_ABSENT: u8 = CARD_DETECT_1 | CARD_DETECT_2 | CARD_WRITE_PROTECT;

/// Size of the BIOS card format's block, bytes (informational). Single-source (wiki) \[9].
pub const CARD_FORMAT_BLOCK_BYTES: usize = 64;

/// Byte value returned by any 68000 byte read in the card window: the card's
/// data lines sit on the low byte (D7–D0) while /UDS enables it, so an
/// even-address read samples the unattached high lane (`FF`) and an
/// odd-address read does not enable the card (`FF`) (quirk 2, U-2457).
pub const CARD_OPEN_BYTE: u8 = 0xff;
/// Word value returned by a 68000 word read when no card is inserted or when
/// latch Q4 selects attribute/register space (quirks 5 and 8).
pub const CARD_OPEN_WORD: u16 = 0xffff;

/// Byte index into the 2 KiB card image for a 68000 address in
/// `800000..=BFFFFF`.
///
/// One card byte sits in the low byte of each 68000 word and the 2 KiB card
/// decodes only the low 11 word-offset bits, so the image mirrors every 4 KiB
/// (`CARD_ADDRESS_SPAN`) and the 3-bit bank register (`380011`, bits 23..21)
/// has no visible effect on a 2 KiB card (quirks 6 and 10).
#[must_use]
pub const fn card_index(address: u32) -> usize {
    (address >> 1) as usize & (super::board::MEMCARD_BYTES - 1)
}

/// State of the 2 KiB JEIDA memory-card slot shared by AES and MVS boards
/// (quirks 1–11).
///
/// Tracks card presence, the card's physical write-protect switch and the
/// 3-bit bank register (`380011`). The 2,048 card bytes live in the machine's
/// durable card memory block (`NCMC` key 1) and are passed into
/// [`Self::read_word`] or updated at the index returned by
/// [`Self::write_index`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MemoryCard {
    inserted: bool,
    write_protected: bool,
    bank: u8,
}

top_state::pod_struct!(MemoryCard {
    1 => inserted: bool,
    2 => write_protected: bool,
    3 => bank: u8 => 0..8,
});

impl MemoryCard {
    /// Power-on state with the boot-input presence and write-protect switch
    /// (bank register zero).
    #[must_use]
    pub const fn power_on(inserted: bool, write_protected: bool) -> Self {
        Self {
            inserted,
            write_protected,
            bank: 0,
        }
    }

    /// Power-on state with no card inserted.
    #[must_use]
    pub const fn absent() -> Self {
        Self::power_on(false, false)
    }

    /// A board reset clears the 3-bit card bank output latch (`380011`) and
    /// preserves the physical card presence and write-protect switch (quirk 9).
    pub fn reset(&mut self) {
        self.bank = 0;
    }

    /// Whether a card is currently inserted in the slot.
    #[must_use]
    pub const fn inserted(self) -> bool {
        self.inserted
    }

    /// Whether the card's physical write-protect switch is on.
    #[must_use]
    pub const fn write_protected(self) -> bool {
        self.write_protected
    }

    /// The 3-bit bank register written at `380011` (quirk 6, U-2458).
    #[must_use]
    pub const fn bank(self) -> u8 {
        self.bank
    }

    /// Insert (`true`) or eject (`false`) the card at a host input instant
    /// (quirk 9, U-2460).
    pub fn set_inserted(&mut self, inserted: bool) {
        self.inserted = inserted;
    }

    /// Set the card's write-protect switch at a host input instant (quirks 7
    /// and 9, U-2460).
    pub fn set_write_protected(&mut self, write_protected: bool) {
        self.write_protected = write_protected;
    }

    /// Apply an odd-byte write to the card bank register `380011` (quirk 6,
    /// U-2458): latches bits 2..0.
    pub fn write_bank(&mut self, data: u8) {
        self.bank = data & CARD_BANK_MASK;
    }

    /// Status B (`380000`) card bits 6..4: CD1 (bit 4), CD2 (bit 5) and WP
    /// (bit 6) (quirk 7, U-2460).
    ///
    /// With no card inserted all three bits read 1 (`0x70`). With a card
    /// inserted CD1 and CD2 read 0 and bit 6 reflects the write-protect switch.
    #[must_use]
    pub const fn status_bits(self) -> u8 {
        match (self.inserted, self.write_protected) {
            (false, _) => CARD_STATUS_ABSENT,
            (true, true) => CARD_WRITE_PROTECT,
            (true, false) => 0,
        }
    }

    /// 68000 word read from the card window (quirks 1, 5 and 8).
    ///
    /// Returns `0xFF00 | byte` when a card is inserted and latch Q4 selects
    /// normal space (`normal_space == true`); returns `0xFFFF` when no card is
    /// inserted or when Q4 selects attribute/register space (U-2458).
    ///
    /// # Panics
    /// Panics if `bytes.len() < MEMCARD_BYTES` when a card is inserted in
    /// normal space.
    #[must_use]
    pub fn read_word(self, bytes: &[u8], address: u32, normal_space: bool) -> u16 {
        self.read_index(address, normal_space)
            .map_or(CARD_OPEN_WORD, |i| 0xff00 | u16::from(bytes[i]))
    }

    /// Card byte on the low lane of a word read, when driven.
    #[must_use]
    pub fn read_index(self, address: u32, normal_space: bool) -> Option<usize> {
        (self.inserted && normal_space).then(|| card_index(address))
    }

    /// Target byte index in the 2 KiB card image for a 68000 write, or `None`
    /// when the write is ignored (quirks 3–5, 7 and 8).
    ///
    /// A write lands only when /UDS is asserted (a word write or an even-byte
    /// write; odd-byte writes are ignored, U-2457), a card is inserted, the
    /// card's write-protect switch is off (`single-source (FBNeo)`, U-2460),
    /// and both latch locks are released (Q2 clear and Q3 set). Latch Q4
    /// (attribute/register select) does not block writes (U-2458).
    #[must_use]
    pub const fn write_index(
        self,
        address: u32,
        word: bool,
        latch_writable: bool,
    ) -> Option<usize> {
        if (!word && address & 1 != 0) || !self.inserted || self.write_protected || !latch_writable
        {
            return None;
        }
        Some(card_index(address))
    }

    /// Whether the scalar state is within the valid hardware range.
    #[must_use]
    pub const fn valid(self) -> bool {
        self.bank <= CARD_BANK_MASK
    }
}

const _: () = {
    // The card byte count is S-NG-SYS's constant; one card byte per 68000 word.
    assert!(CARD_ADDRESS_SPAN as usize == 2 * super::board::MEMCARD_BYTES);
    // The window is a whole number of card images.
    assert!((CARD_WINDOW_LAST - CARD_WINDOW_BASE + 1) % CARD_ADDRESS_SPAN == 0);
    // Three bank bits above the 21-bit word offset cover a 24-bit card address.
    assert!(CARD_BANK_SHIFT + CARD_BANK_MASK.count_ones() == 24);
    assert!(super::board::MEMCARD_BYTES % CARD_FORMAT_BLOCK_BYTES == 0);
};

#[cfg(test)]
mod tests {
    use super::*;

    /// The window holds 1,024 repeats of the 2 KiB card.
    #[test]
    fn window_repeats_the_card() {
        assert_eq!(
            (CARD_WINDOW_LAST - CARD_WINDOW_BASE + 1) / CARD_ADDRESS_SPAN,
            1_024
        );
    }

    /// A 2 KiB card is 32 BIOS blocks.
    #[test]
    fn two_kib_card_block_count() {
        assert_eq!(
            super::super::board::MEMCARD_BYTES / CARD_FORMAT_BLOCK_BYTES,
            32
        );
    }

    #[test]
    fn status_bits_report_absence_and_write_protect() {
        // Absent: CD1, CD2 and WP all read 1 regardless of the switch setting (quirk 7).
        assert_eq!(MemoryCard::absent().status_bits(), CARD_STATUS_ABSENT);
        assert_eq!(
            MemoryCard::power_on(false, true).status_bits(),
            CARD_STATUS_ABSENT
        );
        // Present and writable: all three bits read 0.
        assert_eq!(MemoryCard::power_on(true, false).status_bits(), 0);
        // Present and write-protected: CD1=0, CD2=0, WP=1 (single-source FBNeo, U-2460).
        assert_eq!(
            MemoryCard::power_on(true, true).status_bits(),
            CARD_WRITE_PROTECT
        );
    }

    #[test]
    fn word_reads_return_ff_in_high_byte_and_mirror_every_4_kib() {
        let mut bytes = [0u8; super::super::board::MEMCARD_BYTES];
        bytes[0] = 0x12;
        bytes[0x7ff] = 0xab;
        let card = MemoryCard::power_on(true, false);
        assert_eq!(card.read_word(&bytes, CARD_WINDOW_BASE, true), 0xff12);
        assert_eq!(
            card.read_word(&bytes, CARD_WINDOW_BASE + 0x0ffe, true),
            0xffab
        );
        // First 4 KiB mirror and last word of the 4 MiB window.
        assert_eq!(
            card.read_word(&bytes, CARD_WINDOW_BASE + CARD_ADDRESS_SPAN, true),
            0xff12
        );
        assert_eq!(card.read_word(&bytes, CARD_WINDOW_LAST - 1, true), 0xffab);
        // Attribute/register space (Q4 clear) reads all ones (quirk 5, U-2458).
        assert_eq!(card.read_word(&bytes, CARD_WINDOW_BASE, false), 0xffff);
        // Absent card reads all ones (quirk 8).
        assert_eq!(
            MemoryCard::absent().read_word(&bytes, CARD_WINDOW_BASE, true),
            0xffff
        );
    }

    #[test]
    fn card_index_mirrors_every_4_kib_across_the_window() {
        assert_eq!(card_index(CARD_WINDOW_BASE), 0);
        assert_eq!(card_index(CARD_WINDOW_BASE + 1), 0);
        assert_eq!(card_index(CARD_WINDOW_BASE + 0x0ffe), 0x7ff);
        assert_eq!(card_index(CARD_WINDOW_BASE + CARD_ADDRESS_SPAN), 0);
        assert_eq!(card_index(CARD_WINDOW_LAST - 1), 0x7ff);
        assert_eq!(CARD_OPEN_BYTE, 0xff);
    }

    /// Covers word/even-byte writes, ignored odd-byte writes (U-2457), latch
    /// lock gating (quirk 4), and write-protect blocking (`single-source
    /// (FBNeo)`, U-2460).
    #[test]
    fn writes_require_uds_presence_unlocked_latch_and_no_write_protect() {
        let writable = MemoryCard::power_on(true, false);
        // Word write and even-byte write assert /UDS and target the same card byte.
        assert_eq!(writable.write_index(0x80_0004, true, true), Some(2));
        assert_eq!(writable.write_index(0x80_0004, false, true), Some(2));
        assert_eq!(writable.write_index(0x80_1004, false, true), Some(2));
        // Odd-byte write does not assert /UDS and is ignored (U-2457).
        assert_eq!(writable.write_index(0x80_0005, false, true), None);
        // Latch locks engaged (Q2 set or Q3 clear) block writes (quirk 4).
        assert_eq!(writable.write_index(0x80_0004, true, false), None);
        assert_eq!(writable.write_index(0x80_0004, false, false), None);
        // Write-protect switch blocks writes (single-source FBNeo, U-2460).
        let protected = MemoryCard::power_on(true, true);
        assert_eq!(protected.write_index(0x80_0004, true, true), None);
        assert_eq!(protected.write_index(0x80_0004, false, true), None);
        // Absent card ignores writes (quirk 8).
        let absent = MemoryCard::absent();
        assert_eq!(absent.write_index(0x80_0004, true, true), None);
    }

    #[test]
    fn bank_register_masks_three_bits_clears_on_reset_and_keeps_2_kib_index() {
        let mut card = MemoryCard::power_on(true, true);
        assert_eq!(card.bank(), 0);
        card.write_bank(0xfd);
        assert_eq!(card.bank(), 5);
        assert!(card.valid());
        assert_eq!(card_index(0x80_0006), 3);
        card.reset();
        assert_eq!(card.bank(), 0);
        assert!(card.inserted() && card.write_protected());
    }
}
