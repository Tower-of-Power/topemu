// SPDX-License-Identifier: MPL-2.0
//! # PC Engine board, `HuCards`, and controller port
//!
//! This contract covers `HuCard` and CD-capable boards. The base console, expansion,
//! slot occupant, boot firmware, region strap, and CPU/PSG revision are independent
//! inputs to board resolution. CD transport and LD-ROM² semantics belong to their
//! respective device specs. Ranges below are inclusive and hexadecimal unless
//! marked otherwise. Page numbers refer to the physical bus.
//!
//! ## Board parts
//!
//! 1. **Base console.** All rows have one controller socket, a `HuC6280`-family
//!    CPU with PSG/timer/IRQ logic, and one `HuC6260` VCE. Each `HuC6270` VDC owns
//!    64 KiB of VRAM. RAM and video topology are consensus (M1, H1). Expansion
//!    compatibility and representative chip markings are single-source where
//!    only one model reference was inspected (H2, H3, H4). A chip revision
//!    describes the fitted part, so a board model does not override an explicit
//!    revision. Both CPU variants use this digital board decode and clock tree.
//!    Revision-specific PSG output belongs to the PSG spec.
//!
//!    | Base | Strap | Work RAM | Video topology | CD connection | CPU revision evidence |
//!    | --- | --- | ---: | --- | --- | --- |
//!    | PC Engine | JP | 8 KiB | One VDC | CD interface unit or Super CD add-on | `HuC6280` |
//!    | `CoreGrafx` / `CoreGrafx` II | JP | 8 KiB | One VDC | CD interface unit or Super CD add-on | `HuC6280A` on documented `CoreGrafx` boards |
//!    | `TurboGrafx`-16 | US | 8 KiB | One VDC | `TurboGrafx`-CD dock | `HuC6280` on original boards |
//!    | Shuttle | JP | 8 KiB | One VDC | No CD path | `HuC6280`-family, exact fit U-1650 |
//!    | GT / `TurboExpress` | JP / US | 8 KiB | One VDC | No CD path | `HuC6280A` on documented boards (H9) |
//!    | LT | JP | 8 KiB | One VDC | Original interface unit directly or Super CD via PI-AD18 | `HuC6280`-family, exact fit U-1650 |
//!    | `SuperGrafx` | JP | 32 KiB | Two VDCs + `HuC6202` VPC | Original interface unit via RAU-30 or Super CD add-on | `HuC6280A` |
//!    | Duo / Duo-R / Duo-RX / `TurboDuo` | JP / US for `TurboDuo` | 8 KiB | One VDC | Internal Super CD-class unit | `HuC6280`-family, exact fit U-1650 |
//!
//! 2. **CD unit and slot composition.** This is the `TopEmu` part selection
//!    contract. Capacities and board distinctions are supported by (M1, H1,
//!    H2, H5, M5). Every installed CD unit provides 64 KiB at pages 80–87 and
//!    a 2 KiB backup device at F7. A stand-alone backup expansion provides F7
//!    and its gate only. Presence is a board signal and stays asserted while
//!    BRAM is locked, with an empty drive, or when a game `HuCard` is booted.
//!
//!    | CD / backup part | Slot occupant during boot | Boot source | Provider at 68–7F | Arcade DRAM |
//!    | --- | --- | --- | --- | --- |
//!    | None | Game or Tennokoe Bank | Card ROM | None | None |
//!    | Tennokoe 2, Backup Booster, or `TurboBooster` Plus | Game or Tennokoe Bank | Card ROM | None | None |
//!    | CD-ROM² interface unit / `TurboGrafx`-CD | System Card 1.x or 2.x | Slot | None | None |
//!    | CD-ROM² interface unit / `TurboGrafx`-CD | Super System Card | Slot | Super System Card | None |
//!    | CD-ROM² interface unit / `TurboGrafx`-CD | Arcade Card Pro | Slot, Super System firmware | Arcade Card Pro | 2 MiB on card |
//!    | External Super CD-ROM² | Empty or Arcade Card Duo | Unit firmware | Unit | 2 MiB only with Duo card |
//!    | Internal Super CD (Duo family) | Empty or Arcade Card Duo | Internal firmware | Unit | 2 MiB only with Duo card |
//!    | Super CD-class unit | Arcade Card Pro | Slot, Super System firmware | Resolve one provider, the slot | 2 MiB on card |
//!    | Japanese IFU-30, Super CD-ROM² add-on or Duo | Games Express blue or green card | Slot | Super CD or Duo unit only | None |
//!    | Any CD unit | Game or Tennokoe Bank | Slot | Installed unit only | None |
//!
//!    A Japanese original unit has no built-in boot ROM. A ROM-bearing `HuCard`
//!    replaces the internal boot ROM where one exists. Arcade Card Duo adds
//!    ports and DRAM and uses the Super CD unit's firmware and 192 KiB. Arcade
//!    Card Pro provides the missing 192 KiB on an original unit. Games Express
//!    is its own boot firmware, with no RAM supplied by that card. The
//!    Games Express profile requires a Japanese PC Engine base and region
//!    strap and a linear slot mapper (CD board note 12). Super CD's
//!    192 KiB and the original CD unit's 64 KiB occupy separate ranges even
//!    when they share a physical chip. Never add duplicate capacity by
//!    summing providers for the same aperture. `LaserActive` PACs select their
//!    own firmware and transport. A normal System Card identity alone cannot
//!    identify an LD-ROM² board.
//!
//! ## Physical map
//!
//! 3. **Translation and decode.** Each of the eight 8 KiB logical windows
//!    selects an 8 KiB physical page through its MPR. For logical address
//!    `a`, the page `p` is MPR[`a / 0x2000`] and the offset `o` is
//!    `a % 0x2000`. The physical byte address is `0x2000 * p + o`.
//!    Stack and zero page use MPR1, vectors use MPR7. Default unmapped reads
//!    return FF and writes have no device effect. This fixed fill is
//!    single-source (Mesen2 policy) where the physical open bus is
//!    undriven. The separate on-chip I/O latch is described below (M1, H1).
//!
//!    | Page(s) | Physical bytes | Device and aliases |
//!    | --- | --- | --- |
//!    | 00–3F | 000000–07FFFF | Card or selected boot ROM. SF2 fixed half. |
//!    | 40–43 | 080000–087FFF | ROM, SF2 window, Populous RAM, Tennokoe Bank aliases, or four Arcade data apertures, as selected by the slot. |
//!    | 44–47 | 088000–08FFFF | ROM, SF2, Populous RAM, or remaining Tennokoe Bank aliases. |
//!    | 48–5F | 090000–0BFFFF | ROM, SF2, or remaining Populous aliases. Open on Tennokoe Bank. |
//!    | 60–67 | 0C0000–0CFFFF | ROM or SF2 window. Open on Tennokoe Bank. |
//!    | 68–7F | 0D0000–0FFFFF | 192 KiB provider if selected (one continuous range), otherwise ROM or SF2. Open on Tennokoe Bank except its write strobe. |
//!    | 80–87 | 100000–10FFFF | CD work RAM if unit present, otherwise open. Page 80 is first 8 KiB. No mirrors into 88. |
//!    | 88–F6 | 110000–1EDFFF | Open on the specified boards. |
//!    | F7 | 1EE000–1EFFFF | Unlocked backup RAM at offsets 0000–07FF only. Remaining 6 KiB is open at all times. Without a backup provider or while locked, the whole page is open. |
//!    | F8–FB | 1F0000–1F7FFF | Standard boards repeat the same 8 KiB RAM in all four pages. `SuperGrafx` has four distinct pages in ascending order. |
//!    | FC–FE | 1F8000–1FDFFF | Open. |
//!    | FF | 1FE000–1FFFFF | I/O, below. |
//!
//!    Arcade data apertures alias every offset within each page to that
//!    port's data register. Every read or write is a port access, including
//!    the configured address increment. There is no direct CPU mapping of
//!    the 2 MiB array. Base ROM, expansion work RAM and cart SRAM writes
//!    resolve through the same page decode as reads, except for device
//!    strobes. Writes to plain ROM are ignored (M1, M5).
//!
//! 4. **I/O sub-decode.** Each row is an offset in page FF. Sub-register
//!    behavior follows Mesen2 (M1, M3, M4, M5). The broad decode agrees
//!    with (H1). Video accesses each add one CPU cycle at the current CPU
//!    speed. Reads delay before sampling, writes delay after dispatch.
//!
//!    | FF offset | Sub-decode and bus result |
//!    | --- | --- |
//!    | 0000–03FF | Single VDC repeats every 4 bytes. At indices 0/1/2/3: status read or register select write, unused 00/ignored, low and high data. On SGX repeat every 32 bytes. 00–07 is VDC1 repeating every 4 bytes, 08/09 priority, 0A/0B window 1 low/high, 0C/0D window 2 low/high, 0E ST target (write bit 0, read 00), 0F unused (read 00), 10–17 VDC2 repeating every 4 bytes, 18–1F FF/ignored. Window high byte has only two bits. ST0/ST1/ST2 go directly to VDC ports 0/2/3 and follow SGX ST target. |
//!    | 0400–07FF | VCE repeats every 8 bytes. 0 control, 2/3 palette index low/high, 4/5 palette data low/high. Reads of 4 and 5 expose palette data, high read forces bits 7–1 high and advances index. Other reads FF. High palette-data writes also advance index. Writes to 1, 6, 7 ignored. |
//!    | 0800–0BFF | PSG repeats every 16 bytes. Write indices 0 channel, 1 global balance, 2/3 frequency, 4 channel control, 5 channel balance, 6 waveform or direct data, 7 noise, 8/9 LFO frequency/control. A–F have no PSG effect. Reads return I/O latch throughout. |
//!    | 0C00–0FFF | Timer repeats every 2 bytes. Write even reload (bits 6–0), odd enable (bit 0). Either read merges live counter into latch bits 6–0. |
//!    | 1000–13FF | Controller port repeats every byte. Write bit 0 SEL and bit 1 CLR. Read controller D3–D0, bits 5–4 high, bit 6 high for JP and low for US, bit 7 low for attached CD or backup and high otherwise. |
//!    | 1400–17FF | IRQ repeats every 4 bytes. Read 0/1 returns latch, 2 merges the mask into low three bits, 3 merges raw pending bits. Write 2 sets mask, write 3 acknowledges timer only, write 0/1 has no IRQ effect. Bit 0 external (IRQ2), 1 VDC (IRQ1), 2 timer. A set mask bit disables the corresponding source. |
//!    | 1800–180F | Installed CD unit decode. 1800–1804 SCSI status/select, data, IRQ enable/ACK, IRQ status/reset-related BRAM effects, drive reset. 1805–1808 CD audio latch, subcode and automatic-ACK data. 1809–180E ADPCM aperture, 180F fader. See CD spec for directions and side effects. A backup-only expansion exposes the BRAM controls at 1803 read and 1807 write. |
//!    | 1810–19FF | FF/ignored except 18C0–18C3, which read 00 AA 55 03 with a Super CD-class profile (active 192 KiB provider), FF otherwise. |
//!    | 1A00–1BFF | Arcade only. 1A00–1A7F is four 16-byte port blocks mirrored once at 1A40. Within each block 0/1 data, 2–4 base, 5/6 offset, 7/8 increment, 9 control, A offset commit. A reads 00, B–F read FF. 1AE0–1AE3 arithmetic value, 1AE4 shift, 1AE5 rotate, 1AFE–1AFF read 10 51. Other offsets FF/ignored (including 1AFD per Mesen2). |
//!    | 1C00–1FFF | FF/ignored for `HuCard` and CD programs. |
//!
//!    There are no additional CD register aliases within page FF in the
//!    Mesen2 decode. ares instead exposes card ID at 18C4–18C7,
//!    with region-dependent values, and Arcade version low byte 00 at 1AFD
//!    (A1, U-1651). Write 1807 bit 7 to enable F7 when set and disable it
//!    when clear. Reading 1803 disables F7. An absent unit cannot create
//!    an F7 mapping through these accesses. The I/O latch is replaced on
//!    every write in 0800–17FF, even if the device ignores the write. Controller
//!    reads replace it, timer or IRQ reads replace only the bits they drive.
//!    Video, CD and absent-device reads do not replace this latch.
//!
//! ## `HuCard` normalization and mappers
//!
//! 5. **Image identity.** This loading policy is prescribed by #486. Strip
//!    a 512-byte copier header when the input is at least one full 8 KiB
//!    page plus 512 bytes and length modulo 8192 is 512. Header removal
//!    precedes alias lookup. Reverse the eight bits of each byte in a
//!    reversed image: wire D0 exchanges with D7, D1 with D6, D2 with D5, D3
//!    with D4. Byte addresses stay in the same order. The first of these
//!    rules that applies decides the bit order, and the loader reports which:
//!
//!    1. an explicit user override;
//!    2. a known SHA-1 and length of the headerless bytes;
//!    3. the reset vector, bytes 1FFE/1FFF of the first 8 KiB page, little
//!       endian, when exactly one bit order puts it in E000–FFEF. ROM page 0
//!       is at logical page 7 at reset and the table starts at FFF6 (#519;
//!       30 sampled retail dumps, 17 US and 13 Japanese, are all plausible
//!       in CPU order and none reversed);
//!    4. otherwise, both orders or neither, the user must choose.
//!
//!    Apply the selected patch to CPU-order, headerless content and hash that
//!    final boot image before constructing address aliases. Region strap and
//!    dump encoding are independent. A normalized image resolves to CPU
//!    order again, so it is not reversed twice. Region, title and filename
//!    never select bit reversal (M2, M6, A1).
//!
//! 6. **Linear `HuCard`.** Let `a = 8192 * p + o` in 000000–0FFFFF.
//!    Select the source byte by this table, using the normalized length
//!    before mapping. The 512 KiB split decode is the reference default.
//!    A board explicitly known to have one 512 KiB ROM uses the flat decode.
//!
//!    | ROM size | Source byte index | Confidence |
//!    | --- | --- | --- |
//!    | 256 KiB | `a % 0x40000` | consensus (M1, H1) |
//!    | 384 KiB | Below 080000 use `a % 0x40000`. At and above 080000 use `0x40000 + a % 0x20000`. | consensus decode (M1, N1, A1) |
//!    | 512 KiB split | Below 080000 use `a`. At and above 080000 use `0x40000 + a % 0x40000`. | consensus reference default (M1, N1) |
//!    | 512 KiB flat | `a % 0x80000` | single-source board option (H1) |
//!    | 768 KiB | Below 080000 use `a`. At and above 080000 use `0x80000 + a % 0x40000`. | single-source decode (Mesen2) (M1) |
//!
//!    Other supported linear sizes made up of full 8 KiB pages repeat modulo
//!    length. Reject empty images and unrecognized incomplete pages. Do not
//!    round 384 or 768 KiB up to a power of two. Mesen2 has the split decode
//!    but its general `HuCard` loader can pad the dump before reaching it.
//!    This spec adopts the mapper decode on the actual input length (M1, M2).
//!
//! 7. **Street Fighter II′.** The 2560 KiB image contains five 512 KiB
//!    chunks. The first is fixed at 00–3F. Pages 40–7F are one window:
//!    source index `0x80000 * (1 + bank) + (p - 0x40) * 0x2000 + o`
//!    for canonical banks 0–3. Power and board reset select bank 0. A write
//!    at 00:1FF0–1FF3 selects bank by address, whatever the data. A read
//!    there reads fixed ROM, and identical offsets in other physical pages
//!    do not select a bank. Mesen2 also decodes 00:1FF4–1FFF and uses four
//!    low address bits. For the canonical 320-page ROM, use the source page
//!    modulo 320 throughout the window: 4 reads the fixed chunk, 5 repeats
//!    selection 0, and the five chunks repeat through selection 15. Keep
//!    the raw four-bit latch in state. Ordinary behavior is consensus,
//!    extended aliases are single-source (Mesen2) (M1, M2, M6, U-1646).
//!
//! 8. **Populous.** Use 32 KiB volatile card RAM with offset
//!    `((p - 0x40) % 4) * 0x2000 + o` for every page 40–5F, including reads
//!    and writes. Thus 40 and 44 alias, while 40 and 41 are independent.
//!    MAME and Mednafen use only 40–43. A physical teardown identifies an
//!    8 KiB chip and no battery. The implemented aperture and capacity are
//!    single-source (Mesen2), pending a real address-line test. Battery
//!    saves, if used by the game, go to the board F7 device (M1, M2, M6,
//!    N1, H6, U-1645).
//!
//! ## Firmware identities
//!
//! 9. **Measured pool rows (F1).** SHA-1 refers to the raw boot member
//!    bytes, with archive containers excluded. All rows are headerless
//!    CPU-order inputs. Firmware identity selects the boot ROM. Board
//!    hardware comes from the chosen parts, so a stock v3 image can also
//!    serve as the compatibility firmware for an internal Super CD or an
//!    Arcade profile. That policy supplies no dump identity for the actual
//!    soldered ROM or the Arcade Card Pro ROM (U-1676).
//!
//!    | Boot firmware | Length (bytes) | SHA-1 |
//!    | --- | ---: | --- |
//!    | JP CD-ROM System v1.0 | 262144 | a39a66da7de6ba94ab84d04eef7afeec7d4ee66a |
//!    | JP CD-ROM System v2.0 | 262144 | f92ea593c8a935f58f8e1c3b2fc730951ec4fa71 |
//!    | JP CD-ROM System v2.1 | 262144 | 88da02e2503f7c32810f5d93a34849d470742b6d |
//!    | US `TurboGrafx` CD System Card v2.0 | 262144 | 2bea3dac98f84b2f2f469fa77ea720b8770d598d |
//!    | JP Super CD-ROM System v3.0 | 262144 | 79f5ff55dd10187c7fd7b8daab0b3ffbd1f56a2c |
//!    | US Super System Card v3.0 | 262144 | d02611d99921986147c753df14c7349b31d71950 |
//!    | Games Express blue | 32768 | 014881a959e045e00f4db8f52955200865d40280 |
//!    | Games Express green | 16384 | 2deab749901d41072fb8bd7380c61a161aaf8ec0 |
//!
//!    The pool's short-name v2 JP file is v2.1 by hash. Both short-name
//!    Games Express files are blue by hash. Both revisions are identified
//!    by normalized size and SHA-1 after header and bit-order resolution.
//!    Separate internal Duo, external Super CD, Arcade Pro and `LaserActive`
//!    boot dumps have no independently
//!    identified rows in this pool. An Arcade Duo card has no standalone
//!    boot image in this composition. For firmware below 256 KiB use the
//!    linear power-of-two mirror. The 192 KiB provider overlays only 68–7F.
//!
//! ## Controller and storage protocols
//!
//! 10. **Pad lines** (consensus except as marked (M7, H7, M6)). Store SEL
//!     and CLR as output levels. A port read samples D3–D0 and advances no
//!     device. Button outputs are active low. An open socket reads F.
//!     At CLR=0, read SEL=1 for Up, Right, Down, Left in D0 through D3.
//!     Read SEL=0 for I, II, Select, Run in D0 through D3. At CLR=1, a
//!     standard pad drives 0. For a full scan write 01, 03, 01 and read
//!     directions, then write 00 and read buttons. Hardware software
//!     typically allows about 1.25 microseconds after each selection.
//!
//!     **Turbo switches.** Two independent three-position switches gate the
//!     physical I and II buttons. In normal mode held means pressed every
//!     scan. In fast/slow modes, increment a shared three-bit counter on
//!     each CLR rising edge at that pad, including when routed behind a
//!     tap. A held button is released while counter bit 1 (fast) or bit 2
//!     (slow) is set. This yields alternating 2-on/2-off or 4-on/4-off
//!     phases, in scan pulses. A released button stays released. Initialize
//!     phase to zero. This uses the MAME hardware counter model
//!     (single-source); Mesen2's host frame autofire is a separate feature.
//!
//! 11. **`TurboTap`.** Connect the tap to the one socket and assign five
//!     children in fixed order. Mesen2 starts with no selected port and
//!     previous outputs 00. A CLR rising edge with SEL=1 selects child 1.
//!     For CLR=0, each rising SEL advances one child, including child 5 to
//!     the exhausted state. Further SEL edges stay exhausted until another
//!     qualifying CLR rise. Writing 01 immediately after 03 preserves the
//!     selected child because SEL stayed high. Forward the current levels
//!     to the selected child on each write, and drive 03 to every other
//!     child. Read the selected child, or F for empty/exhausted. In
//!     particular, 01 → 03 → 01, read, 00, read gives child 1, then each
//!     additional 01/read/00/read gives the next child. Stop at five.
//!     Edge qualification and idle read use Mesen2. The documented physical
//!     tap withholds child selection while CLR stays high (M7, H7).
//!
//! 12. **Avenue Pad 3 and Pad 6.** Pad 3 is always the two-button wire
//!     protocol. Its switch wires III in parallel with Select or Run, so a
//!     press clears the same bit as the chosen button even if both are
//!     pressed. Pad 6 has a two-button compatibility setting, using the
//!     normal scan on every pulse, and a six-button setting. In six-button
//!     mode start in the normal phase and toggle phase on each CLR rise
//!     delivered to the pad. While CLR high read F in six-button mode
//!     (Mesen2). After dropping CLR, the alternate phase yields 0 at SEL=1
//!     and III, IV, V, VI in D0–D3 at SEL=0, active low. The next pulse
//!     restores the normal phase. Consequently the first complete pulse
//!     after power gives the extra phase under the Mesen2 initial state.
//!     Identify it by the direction signature, not by its index within a
//!     pair of scans. The normal/extra data format is consensus, phase
//!     edge and masked read are single-source (Mesen2) (M7, H7, H8).
//!
//! 13. **Mouse.** Mesen2 lacks the mouse. Use the Geargrafx/Mednafen
//!     relative-motion and shift contract (G1, N2, H7). Represent host
//!     right/down movement as positive accumulated X/Y. On a CLR rising
//!     edge that begins a packet, negate each pending axis, clamp to
//!     −127…127, encode as signed eight-bit two's complement, and consume
//!     only the represented input (add the wire delta to the accumulator).
//!     Keep overflow movement for a later packet. The first rising CLR
//!     after attach/reset latches immediately (Geargrafx). A later rising
//!     CLR starts a new packet if more than 30,000 master ticks elapsed
//!     since the last packet latch. Otherwise advance by one nibble, with
//!     zero fill once exhausted. For SEL=1 the order is X high, X low,
//!     Y high, Y low, with motion bits in wire order and no inversion. For
//!     SEL=0 at any stage return live active-low left/right buttons in
//!     D0/D1 and high D2/D3. SEL changes and repeated reads never advance
//!     the packet. CLR high does not force the output to the pad inhibit
//!     value. Nominal hardware timeouts differ from this reference delay
//!     and are tracked in U-1648.
//!
//! 14. **Tennokoe.** Tennokoe 2 is a rear expansion with 2 KiB battery
//!     RAM in the system BRAM aperture. Board power starts its gate closed
//!     (teardown (H6)); use the F7 latch operations above as the modeled
//!     interface. It has no card ROM and supplies no CD work RAM.
//!     Tennokoe Bank is a bootable slot card with 8 KiB battery SRAM. Its
//!     guest ROM copies 2 KiB blocks between F7 and four card slots at
//!     offsets 0000, 0800, 1000, and 1800. The board emulates parallel
//!     accesses and leaves the copy, swap and initialization logic to the
//!     ROM. Do not copy data automatically at the board level. The board
//!     fallback is MAME's single-source model: fixed mirrored ROM at
//!     pages 00–3F, one 8 KiB SRAM at 40–47 (every page mirrors it), and
//!     a write at offset 0000 of pages 78–7F that opens SRAM on nonzero
//!     data and closes it on zero. Closed reads are FF, closed writes
//!     are discarded. Reset closes the card gate without erasing saves.
//!     The gate decode is a compatibility choice (U-1647). For a blank
//!     card the MAME initialization fills FF and seeds box 4 from
//!     bytes 8800–8FFF of the user's Tennokoe Bank ROM. Load existing
//!     card persistence in preference to that initial image (M6, H6).
//!
//! 15. **Memory Base 128.** The NEC device and Koei Save-Kun sit between
//!     the console and its controller or tap. Use the same 128 KiB serial
//!     memory contract. While inactive, pass through controller signals
//!     and data, monitoring CLR rises for SEL sequence 0,0,0,1,0,1,0,1
//!     (A8 sent low bit first). Detect this as a sliding window, including
//!     during ordinary pad polling. After the eighth match, override the
//!     returned low nibble. Geargrafx continues to forward output levels
//!     to the downstream controller during the transfer. Port status bits
//!     7–4 stay under board control. Only CLR low-to-high transitions clock
//!     the serial transfer. On each, sample the newly written SEL.
//!
//!     1. Echo the next two incoming bits on D2, one per clock, with
//!        D0 low. At other stages D2 is low. D1 and D3 read low in the
//!        compatibility model.
//!     2. Clock one command bit, 0 to write and 1 to read. Send the next
//!        10 bits LSB first as a starting block number. Byte address is
//!        block number × 128. Then send a 20-bit bit-count, LSB first.
//!        The header, apart from the two echoes, drives zero.
//!     3. Clock exactly the declared bit-count. Read returns a bit on D0
//!        after each rise. Write replaces the addressed bit with SEL and
//!        drives D0 low. Start at the least significant bit of the addressed
//!        byte. Advance one bit per clock and advance a byte after bit 7.
//!        Wrap byte address modulo 131072. Partial writes preserve other
//!        bits. Zero length skips payload. Return data is stable between
//!        clocks, including across reads.
//!     4. In the Geargrafx baseline count four post-payload rises for read,
//!        or seven for write (three write-tail rises, then the four common
//!        rises). The read's last bit stays visible through common tail
//!        rise 1 and clears on rise 2. After common rise 4 pass through
//!        again, immediately. Ignore tail input. During a command do not
//!        update the idle detector, then resume monitoring with its stored
//!        history. The documentation counts fewer tail bits. The extra
//!        edge(s), NEC identification behavior and wrapping need hardware
//!        confirmation (U-1649). Data framing and bit order are consensus
//!        (G1, H7). Tail counts and exact state defaults are single-source
//!        (Geargrafx).
//!
//! ## Reset, persistence and clocks
//!
//! 16. **Deterministic reset baseline.** The normal board reset is a
//!     power-cycle equivalent (Mesen2). Region strap, installed parts and
//!     user-configured physical switches survive. Durable memories retain
//!     the loaded/current bytes across board reset. Use zeroed volatile
//!     RAM and flip-flops unless listed below. This is the deterministic
//!     reference configuration, with silicon cold patterns tracked in
//!     U-1650 (M1–M5, M7, G1, N2). A guest CD drive reset does not invoke
//!     board reset or clear storage.
//!
//!     | Component | Boot and board reset |
//!     | --- | --- |
//!     | CPU and bus | Slow speed, MPR0–7 zero, I/O latch and MPR read latch zero. CPU A/X/Y/S zero, I set, D and T clear, other flags zero. PC from little-endian vector at FFFE/FFFF in logical space (physical 001FFE/001FFF). |
//!     | IRQ and timer | Pending and mask bits zero, timer disabled, counter and reload zero, prescaler starts at 3072 master ticks. On timer enable transition reload the counter and restart the divider. Each enabled divider expiry decrements the counter, or raises timer IRQ and reloads if the counter was zero. |
//!     | Work and card RAM | Zero console RAM, Populous RAM, CD work and 192 KiB expansion RAM. Reset SF2 latch to 0. Preserve Tennokoe card data with gate closed. Zero Arcade DRAM, port latches and ALU registers. |
//!     | VCE | Divider 4, 262 lines, monochrome clear, palette address and all palette words zero. |
//!     | Each VDC | Zero VRAM and sprite attribute RAM, IRQ/request flags and address latches clear. Geometry defaults in Mesen2 are 32×32 tile map, increment 1, horizontal display width field 31, vertical display width field 239. Latch copies of those geometry fields match. |
//!     | VPC | Priority bytes both 11, windows zero, ST target VDC1. |
//!     | PSG | Channel select, master and channel balances, channel enables, waveform RAM, waveform indices and LFO controls start zero. Noise shift register starts at 1 per channel. |
//!     | CD / BRAM | CD work RAM zero. SCSI bus idle, IRQ/mask and reset bytes zero, CD audio stopped, ADPCM stopped and volatile sample RAM zero. Mesen2 CD BRAM gate opens at board power. Stand-alone backup gate starts closed. Fresh 2 KiB backup-only BRAM has bytes `48 55 42 4D 00 A0 10 80` at offset zero, remainder zero. The CD model uses `88` at offset 5 (CD board note 10, U-1671). Existing persistent bytes take precedence. |
//!     | Pads / tap / mouse | SEL/CLR low, normal six-button phase, turbo counter zero, tap unselected, mouse relative accumulators and packet zero, no packet latched. Guest starts seeing the present physical button levels. |
//!     | Memory Base 128 | Passthrough, prior SEL/CLR low, detector FF, command/counters/address/response clear. Zero-filled fresh RAM or existing persistent data. Reset aborts command without rolling back bits written before reset. |
//!
//!     Savestate must preserve previous line levels, the tap port, turbo
//!     counter, pad phase, mouse accumulated deltas, mouse packet position
//!     and timestamp, Memory Base detector, payload progress and last output,
//!     BRAM locks, SF2 latch, I/O latch and all RAM needed for continuation.
//!     Reads solely for debugger display cannot toggle SRAM gates, advance
//!     data ports or acknowledge IRQ. Reconstruct physical mappings from the
//!     board parts and saved latches on restore.
//!
//! 17. **Exact clocks.** Use integer event time in master ticks. The nominal
//!     NTSC subcarrier is 39,375,000/11 Hz (equivalently 315/88 MHz).
//!     Six times that gives 236,250,000/11 master Hz. Fast CPU is master/3
//!     (78,750,000/11 Hz), slow CPU master/12 (19,687,500/11 Hz).
//!     PSG clock is master/6. Timer divider is 1024 fast CPU cycles
//!     regardless of CPU speed. VCE dot divisors are 4, 3, 2, 2 for
//!     control bits 1–0 equal to 0, 1, 2, 3 respectively. Master scanline
//!     length is 1365 ticks. VCE control bit 2 clear selects 262 lines and
//!     set selects 263. Totals are 357,630 and 358,995 ticks per field,
//!     giving 1,125,000/18,733 Hz (about 60.054449) and 2,250,000/37,609 Hz
//!     (about 59.826105). Both region straps use the same timing. The
//!     divider and line behavior follow (M1, M3, M8). The rational clock
//!     is the issue's nominal timing policy. Mesen2 uses an integer master rate of
//!     21,477,270 Hz and MAME uses 21,477,272 Hz (M6, M8).
//!
//! ## Known unknowns
//!
//! - [U-1645](../../../../docs/unknowns/U-1645-pce-populous-ram.md) tracks
//!   Populous chip size and physical RAM mirrors.
//! - U-1646 tracks Street Fighter II′ selector strobe aliases.
//! - U-1647 tracks the Tennokoe Bank gate and alias decode.
//! - U-1648 tracks the mouse timeout and initial packet.
//! - U-1649 tracks Memory Base 128 serial tail timing.
//! - U-1650 tracks board revisions and cold-state behavior.
//! - U-1651 tracks expansion signature, BRAM gate and firmware differences.
//! - U-1653 tracks the minimum controller select settling interval.
//!
//! ## References and provenance
//!
//! Stage 1 exposed the author to Mesen2, Mednafen pce, Geargrafx, MAME and
//! ares source for these components. The spec uses observed behavior and
//! independently stated mapping rules. Implementation is a separate clean-room
//! stage. No runtime oracle or hardware probe was run.
//!
//! Mesen2 at `20ba206cef5ba207c21203176d02cb9f43dda9fb`, under `Core/PCE/`.
//!
//! - **M1:** `PceMemoryManager.cpp:15–102,119–205,208–315,352–383` and
//!   `PceMemoryManager.h:37,102–143` for maps, mirroring, speed and I/O latch.
//! - **M2:** `PceConsole.cpp:34–135,151–169,278–286` and
//!   `PceSf2RomMapper.cpp:7–42`, `PceSf2RomMapper.h:8–12` for loading and mapper.
//! - **M3:** `PceVce.cpp:10–91`, `PceVdc.cpp:13–42,1105–1158`,
//!   `PceVpc.cpp:39–166` for video.
//! - **M4:** `PceCpu.cpp:55–96`, `PceTimer.cpp:6–51`,
//!   `PcePsg.cpp:11–34,64–121`, `PcePsgChannel.cpp:4–11`, `PcePsg.h:19`,
//!   `PceTypes.h:5–10` for integrated devices.
//! - **M5:** `CdRom/PceCdRom.cpp:20–95,143–294`, `PceTypes.h:324–335`,
//!   `CdRom/PceArcadeCard.cpp:9–21,29–105,107–246` for CD and Arcade apertures.
//! - **M7:** `Input/PceController.h:9–14,90–115`,
//!   `Input/PceAvenuePad6.h:9–15,92–133`, `Input/PceTurboTap.cpp:4–34`,
//!   `Input/PceTurboTap.h:8–14` and `PceControlManager.cpp:10–74` for controllers.
//! - **M8:** `PceConstants.h:6–16` for nominal master rounding and line length.
//!
//! Other emulator references.
//!
//! - **M6:** MAME `83e7f7b5b91124bb5ce351468b944e8415277726`,
//!   `src/mame/nec/pce.cpp:71–121`, `src/devices/bus/pce/pce_slot.cpp:224–253`,
//!   `src/devices/bus/pce/pce_rom.cpp:61–112,121–180`, and
//!   `src/devices/bus/pce_ctrl/joypad2.cpp:233–306`.
//! - **N1:** Mednafen pce (beetle-pce) `974fe085a9842be2069afc95beaf469a90e9ae44`,
//!   `mednafen/pce/huc.cpp:280–327,329–376`.
//! - **N2:** Same revision, `mednafen/pce/input/mouse.cpp:45–112`.
//! - **G1:** Geargrafx `9e871983493275a77c56829a33d432d940e18f39`,
//!   `src/input_inline.h:73–108,129–185`, `src/mb128.cpp:23–200` and
//!   `src/mb128_inline.h:45–94`.
//! - **A1:** ares `99a40a48677075c4b6b120ef69c656fe48fbed98`,
//!   `mia/medium/pc-engine.cpp:54–79`, `ares/pce/cartridge/board/split.cpp:5–27`,
//!   `super-system-card.cpp:32–48`, `arcade-card-pro.cpp:35–55` and
//!   `arcade-card-duo.cpp:32–54` in the same board directory.
//!
//! Board research and firmware provenance.
//!
//! - **H1:** [`PCEdev` CPU memory map](https://pce.nesdev.org/wiki/CPU_memory_map)
//!   and [`HuC` memory map notes](https://github.com/pce-devel/huc/wiki/Memory-Map).
//! - **H2:** [NEC compatibility guide](https://www.pcengine-fx.com/main/nec_compatibility_guide.html),
//!   especially LT and `SuperGrafx` adapter notes.
//! - **H3:** [`ConsoleMods` model differences](https://consolemods.org/wiki/TG16:TurboGrafx-16_Model_Differences).
//! - **H4:** [`HuC6280` revision observations](https://nicole.express/2023/im-gonna-open-the-doom-gate-now.html).
//! - **H5:** [Arcade Card teardown and RAM organization](https://nicole.express/2020/why-do-you-need-an-arcade-card.html).
//! - **H6:** [Tennokoe and Populous hardware inspection](https://nicole.express/2022/the-voice-of-the-heavens-is-only-2kb.html).
//! - **H7:** [PCE controller signals and transaction sequences](https://github.com/pce-devel/PCE_Controller_Info/blob/1d9c76c3ec041d20f959c7a7aaae38aaffe0fdcd/README.md),
//!   `README.md:85–199,232–262,313–341`.
//! - **H8:** [Avenue Pad 3 switch](https://www.classicplastic.net/trt/issue039/).
//! - **H9:** [GT / `TurboExpress` board photograph and chip marking](https://kytor.com/store/wp-content/uploads/2022/06/TE-Board-Installation-Instructions.pdf#page=2).
//! - **F1:** Owner-provided PC Engine BIOS pool. Byte count and SHA-1 were
//!   computed directly for seven loose files and eight ZIP members read in
//!   memory. Duplicate payload hashes are collapsed. No bytes were exported.

/// Nominal NTSC-derived master frequency in hertz, as numerator and denominator.
pub const MASTER_CLOCK_HZ: (u64, u64) = (236_250_000, 11);
/// Master ticks per scanline.
pub const MASTER_TICKS_PER_LINE: u32 = 1_365;
/// VCE field lengths with control bit 2 clear and set, respectively.
pub const FIELD_LINES: [u16; 2] = [262, 263];

use alloc::boxed::Box;
use core::num::NonZeroU64;

use top_huc6280::{Cpu, Lines};
use top_state::{MemBlock, MemClass, MemId, StateError, Synced};
use top_time::{PceTimeError, PceTimebase as Grid, Time};

use super::{
    cd::{self, CdBoot, CdView, CommandRecord, TrayEvent},
    expansion::Expansion,
    input::{
        Input, PceButtons, PceDeviceInput,
        memory_base::{MemoryBase, MemoryBaseState},
        port::PortEvent,
    },
    mapper::{self, SlotCard, arcade::PceArcadeView},
    profile::{PceMapper, PceProfile},
    sound::Sound,
    state::{BoardState, Parameters, StampedInput},
    video::{Raster, Video},
};
use crate::{
    System,
    exec::{Resource, ResourceTable, register_masters},
};
use top_bus::arbitration::DmaChannel;

register_masters!(PceMaster { Cpu, Video, Cd });

pub(super) const CPU: u8 = PceMaster::Cpu as u8;
pub(super) const VIDEO: u8 = PceMaster::Video as u8;
pub(super) const CD: u8 = PceMaster::Cd as u8;
pub(super) const CD_DMA: DmaChannel<super::cd::Channel> = DmaChannel {
    key: super::cd::Channel::Adpcm,
    master: CD,
};

pub(super) const PATH: [u8; 4] = *b"PCE0";
pub(super) const WRAM: MemId = MemId { path: PATH, key: 1 };
pub(super) const POLICY: &[u8] =
    b"PCE CORE1 synthetic; master lattice; tie order 1; VCE tap 1; mixer 1";
pub(super) const QUEUE: u16 = 64;
pub(super) const MASTER: NonZeroU64 = NonZeroU64::new(Grid::MASTER).unwrap();
pub(super) static TABLE: ResourceTable = ResourceTable::exact::<
    { PceMaster::COUNT },
    { Resource::Global as usize + 1 },
>(|seed| top_state::xxh64(seed, POLICY));
const _: () = assert!(TABLE.closed(PceMaster::COUNT));

pub struct Pce;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PceError {
    RomSize,
    SaveImage,
    ExpansionConflict,
    State(StateError),
    Time(PceTimeError),
    Past,
    QueueFull,
    OrdinalExhausted,
    /// The installed topology has no device in that slot that takes the input.
    Device,
    CdMedia,
    CdUnavailable,
    LdFirmwareMissing,
    LdFirmwareInvalid,
    LdMediaMissing,
    LdMediaInvalid,
    /// The Arcade Card Duo adds no 192 KiB, so it needs Super CD-ROM² or
    /// Duo hardware. Original units take the Arcade Card Pro.
    ArcadeDuoNeedsSuperCd,
    /// The Arcade Card is the slot occupant: no banked `HuCard` mapper can
    /// share it.
    ArcadeSlotOccupied,
    GamesExpressHardware(cd::GamesExpressHardwareError),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PceHostInput {
    /// Buttons of the pad in the socket, or in the tap's first socket.
    Pad(PceButtons),
    /// A change to the device in a tap slot. A single socket is slot 0.
    Device {
        slot: u8,
        input: PceDeviceInput,
    },
    Reset,
}

/// Cold-plugged save devices.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PceAccessories {
    pub tennokoe2: bool,
    pub memory_base: bool,
}

/// Independent physical save stores. These IDs do not identify a game.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PceSaveStore {
    Bram,
    TennokoeBank,
    MemoryBase,
}

impl PceSaveStore {
    pub const ALL: [Self; 3] = [Self::Bram, Self::TennokoeBank, Self::MemoryBase];

    #[must_use]
    pub const fn byte_len(self) -> usize {
        match self {
            Self::Bram => cd::board::BRAM_LEN,
            Self::TennokoeBank => mapper::PAGE,
            Self::MemoryBase => super::input::memory_base::LEN,
        }
    }
}

pub struct Machine {
    pub(super) params: Parameters,
    pub(super) cpu: Cpu,
    pub(super) devices: Devices,
    pub(super) board: BoardState,
}

pub(super) struct Devices {
    pub japanese: bool,
    pub wram: MemBlock,
    pub card: SlotCard,
    pub input: Input,
    pub memory_base: Option<MemoryBase>,
    pub expansion: Expansion,
    pub video: Video,
    pub sound: Sound,
}

impl Devices {
    pub fn lines(&self) -> Lines {
        Lines {
            irq1: self.video.irq_level(),
            irq2: self.expansion.irq_level(),
            nmi: false,
        }
    }

    pub fn reset(&mut self, at: u64) -> Option<u8> {
        assert!(
            self.wram.fill(0, self.wram.bytes().len(), 0),
            "reset covers the fixed WRAM block"
        );
        self.card.reset();
        self.expansion.reset(at);
        self.video.reset(at);
        if let Some(base) = &mut self.memory_base {
            base.state = MemoryBaseState::default();
        }
        self.input.reset()
    }
}

impl System<Pce> {
    /// Build a PC Engine family board from a normalized HuCard image using the selected mapper.
    /// CPU bootstrap and vector observations are due at the initial cut.
    ///
    /// # Errors
    /// Rejects an image the mapper cannot hold or an invalid state layout.
    pub fn new_pce(
        profile: PceProfile,
        rom: &[u8],
        instance: NonZeroU64,
    ) -> Result<Self, PceError> {
        Self::new_pce_with_accessories(profile, rom, PceAccessories::default(), instance)
    }

    /// Build a `HuCard` console with optional backup and controller-port storage.
    ///
    /// # Errors
    /// Rejects incompatible ROMs and invalid state layouts.
    pub fn new_pce_with_accessories(
        profile: PceProfile,
        rom: &[u8],
        accessories: PceAccessories,
        instance: NonZeroU64,
    ) -> Result<Self, PceError> {
        Self::new_pce_board(profile, rom, instance, None, accessories, true, None)
    }

    /// Build a CD-capable board with normalized firmware and a fixed disc manifest.
    ///
    /// # Errors
    /// Rejects incompatible firmware sizes or Games Express hardware, invalid
    /// disc descriptors or invalid state layout.
    pub fn new_pce_cd(
        profile: PceProfile,
        boot: CdBoot<'_>,
        instance: NonZeroU64,
    ) -> Result<Self, PceError> {
        Self::new_pce_cd_with_accessories(profile, boot, PceAccessories::default(), instance)
    }

    /// Build a CD console with optional controller-port storage.
    ///
    /// # Errors
    /// Rejects incompatible media, a competing rear expansion or invalid state layout.
    pub fn new_pce_cd_with_accessories(
        profile: PceProfile,
        boot: CdBoot<'_>,
        accessories: PceAccessories,
        instance: NonZeroU64,
    ) -> Result<Self, PceError> {
        if accessories.tennokoe2 {
            return Err(PceError::ExpansionConflict);
        }
        if boot.board.firmware == cd::FirmwareRole::NecPac {
            return Err(PceError::LdFirmwareInvalid);
        }
        Self::new_pce_board(
            profile,
            boot.firmware,
            instance,
            Some(boot),
            accessories,
            true,
            None,
        )
    }

    /// Boot a LaserActive NEC PAC with LD-ROM² or CD media.
    ///
    /// # Errors
    /// Refuses missing or unidentified firmware, absent or invalid media,
    /// or an incompatible controller/rear-port attachment.
    pub fn new_pce_ld(
        boot: super::ld::LdBoot<'_>,
        accessories: PceAccessories,
        instance: NonZeroU64,
    ) -> Result<Self, PceError> {
        let firmware = boot
            .firmware
            .filter(|rom| !rom.is_empty())
            .ok_or(PceError::LdFirmwareMissing)?;
        let pac = super::ld::identify_nec_pac(firmware).ok_or(PceError::LdFirmwareInvalid)?;
        Self::new_pce_ld_checked(firmware, pac.region, boot.media, accessories, instance)
    }

    pub(super) fn new_pce_ld_checked(
        firmware: &[u8],
        region: crate::CdRegion,
        media: super::ld::LdBootMedia,
        accessories: PceAccessories,
        instance: NonZeroU64,
    ) -> Result<Self, PceError> {
        use super::ld::{LdBootMedia, Pac};
        if accessories.tennokoe2 {
            return Err(PceError::ExpansionConflict);
        }
        let profile = if region == crate::CdRegion::Usa {
            PceProfile {
                base: super::profile::PceBase::TurboGrafx16,
                region: super::profile::PceRegion::UnitedStates,
                revision: super::profile::PceRevision::Huc6280A,
                ..PceProfile::default()
            }
        } else {
            PceProfile::default()
        };
        let (discs, sides) = match media {
            LdBootMedia::LaserDisc(sides) => {
                if sides.iter().any(|side| !side.valid())
                    || !sides
                        .windows(2)
                        .all(|pair| pair[0].sequence < pair[1].sequence)
                {
                    return Err(PceError::LdMediaInvalid);
                }
                (
                    sides.iter().map(|side| (*side.digital).clone()).collect(),
                    sides,
                )
            }
            LdBootMedia::Cd(discs) => (discs, Box::<[crate::LdSide]>::default()),
        };
        if discs.is_empty() {
            return Err(PceError::LdMediaMissing);
        }
        let boot = CdBoot {
            board: cd::CdBoard {
                unit: cd::CdUnit::Duo,
                firmware: cd::FirmwareRole::NecPac,
            },
            firmware,
            discs,
            bram: None,
        };
        Self::new_pce_board(
            profile,
            firmware,
            instance,
            Some(boot),
            accessories,
            true,
            Some(Pac::new(sides)),
        )
        .map_err(|error| {
            if error == PceError::CdMedia {
                PceError::LdMediaInvalid
            } else {
                error
            }
        })
    }

    /// Build the CORE1 fixture with a blank raster and the board mixer.
    ///
    /// # Errors
    /// Rejects an image the mapper cannot hold or an invalid machine state layout.
    pub fn new_pce_core1(
        profile: PceProfile,
        rom: &[u8],
        instance: NonZeroU64,
    ) -> Result<Self, PceError> {
        Self::new_pce_board(
            profile,
            rom,
            instance,
            None,
            PceAccessories::default(),
            false,
            None,
        )
    }

    /// Build the original CD1 fixture with a blank raster.
    ///
    /// # Errors
    /// Rejects incompatible firmware sizes or Games Express hardware, invalid
    /// disc descriptors or invalid state layout.
    pub fn new_pce_cd_core1(
        profile: PceProfile,
        boot: CdBoot<'_>,
        instance: NonZeroU64,
    ) -> Result<Self, PceError> {
        if boot.board.firmware == cd::FirmwareRole::NecPac {
            return Err(PceError::LdFirmwareInvalid);
        }
        Self::new_pce_board(
            profile,
            boot.firmware,
            instance,
            Some(boot),
            PceAccessories::default(),
            false,
            None,
        )
    }

    fn new_pce_board(
        profile: PceProfile,
        rom: &[u8],
        instance: NonZeroU64,
        boot: Option<CdBoot<'_>>,
        accessories: PceAccessories,
        single_video: bool,
        pac: Option<super::ld::Pac>,
    ) -> Result<Self, PceError> {
        if let Some(boot) = &boot {
            boot.board.admit(profile.mapper)?;
        }
        let dual_video = profile.dual_video();
        if dual_video && !single_video {
            return Err(PceError::State(top_state::StateError::InvalidScalar));
        }
        if let Some(boot) = boot
            .as_ref()
            .filter(|boot| boot.board.firmware.is_games_express())
        {
            boot.board
                .unit
                .validate_games_express(profile)
                .map_err(PceError::GamesExpressHardware)?;
        }
        let card = SlotCard::new(rom, profile.mapper)?;
        let mut params = Parameters::new(profile, card.bytes(), accessories, single_video);
        let expansion = if let Some(boot) = boot {
            if !boot.board.accepts_firmware(rom.len()) {
                return Err(PceError::RomSize);
            }
            params.install_cd(boot.board, &boot.discs)?;
            let mut expansion = Expansion::cd(boot);
            if let Some(pac) = pac {
                params.install_ld(&pac.sides);
                if let Expansion::Cd(cd) = &mut expansion {
                    cd.drive.pac = Some(Box::new(pac));
                }
            }
            expansion
        } else if accessories.tennokoe2 {
            Expansion::tennokoe2()
        } else {
            Expansion::Absent
        };
        let sound = Sound::new(profile, params.mixer());
        let fingerprint = params.machine_identity();
        let sys = Machine {
            params,
            cpu: Cpu::default(),
            board: BoardState::default(),
            devices: Devices {
                japanese: profile.japanese(),
                wram: MemBlock::new(
                    WRAM,
                    MemClass::Volatile,
                    mapper::PAGE * if dual_video { 4 } else { 1 },
                ),
                card,
                input: Input::new(profile.controller),
                memory_base: accessories.memory_base.then(MemoryBase::new),
                expansion,
                video: if single_video {
                    Video::fitted(dual_video)
                } else {
                    Video::Blank(Raster::default())
                },
                sound,
            },
        };
        let mut machine = Synced::new(sys, instance, &fingerprint).map_err(PceError::State)?;
        machine.set_cut(Time::pce(0));
        Ok(Self::new(machine))
    }

    /// Enqueue a host input on the PCE grid. An omitted time means the cut.
    ///
    /// # Errors
    /// Rejects a foreign, past or out-of-range time, an input the installed
    /// controller does not take, a full queue or an exhausted acceptance
    /// ordinal before changing the board.
    pub fn pce_input(&mut self, at: Option<Time>, input: PceHostInput) -> Result<u64, PceError> {
        let cut = self.cut();
        let tick = Grid::edge(at.unwrap_or(cut)).map_err(PceError::Time)?;
        if tick < cut.edge {
            return Err(PceError::Past);
        }
        if !Machine::live_cut(tick) || !Machine::live_cut(tick + 1) {
            return Err(PceError::Time(PceTimeError::Horizon));
        }
        // The CORE1 pad and every reset use the board queue. Port topologies
        // keep their device events with the port.
        let controller = self.machine.sys.params.profile.controller;
        let (slot, device) = match input {
            PceHostInput::Reset => (0, None),
            PceHostInput::Pad(pressed) => (0, Some(PceDeviceInput::Buttons(pressed))),
            PceHostInput::Device { slot, input } => (slot, Some(input)),
        };
        if let Some(device) = device {
            let fitted = controller.slots().get(usize::from(slot)).copied();
            let digital_only =
                controller.is_digital() && !matches!(device, PceDeviceInput::Buttons(_));
            if digital_only || !fitted.is_some_and(|fitted| fitted.accepts(device)) {
                return Err(PceError::Device);
            }
        }
        let sys = &mut self.machine.sys;
        let tray_queued = sys.devices.expansion.queued_tray();
        let board = &mut sys.board;
        let ordinal = board.ordinal;
        let next = ordinal.checked_add(1).ok_or(PceError::OrdinalExhausted)?;
        let port = sys.devices.input.port_mut();
        let len = board.queued();
        let port_queued = port.as_ref().map_or(0, |port| port.queued());
        if len + tray_queued + port_queued >= usize::from(QUEUE) {
            return Err(PceError::QueueFull);
        }
        match (port, device) {
            (Some(port), Some(device)) => {
                port.push(PortEvent::new(tick, ordinal, slot, device));
            }
            (_, device) => {
                let pad = match device {
                    Some(PceDeviceInput::Buttons(pressed)) => Some(pressed),
                    _ => None,
                };
                let index = board.queue[..len].partition_point(|event| event.tick <= tick);
                board.queue.copy_within(index..len, index + 1);
                board.queue[index] = StampedInput::new(tick, ordinal, pad);
                board.queue_len += 1;
            }
        }
        board.ordinal = next;
        self.debug_admissions = self.debug_admissions.wrapping_add(1);
        Ok(ordinal)
    }

    /// Queue a tray transition using a slot from the immutable boot manifest.
    /// An omitted time means the current exclusive cut. `None` selects an empty tray.
    ///
    /// # Errors
    /// Rejects absent CD hardware, invalid slots, inadmissible times and a full queue.
    pub fn pce_set_cd_tray(
        &mut self,
        at: Option<Time>,
        open: bool,
        disc: Option<u8>,
    ) -> Result<u64, PceError> {
        let cut = self.cut();
        let tick = Grid::edge(at.unwrap_or(cut)).map_err(PceError::Time)?;
        if tick < cut.edge {
            return Err(PceError::Past);
        }
        if !Machine::live_cut(tick) || !Machine::live_cut(tick + 1) {
            return Err(PceError::Time(PceTimeError::Horizon));
        }
        let machine = &mut self.machine.sys;
        let Expansion::Cd(cd) = &mut machine.devices.expansion else {
            return Err(PceError::CdUnavailable);
        };
        if disc.is_some_and(|slot| usize::from(slot) >= machine.params.disc_count()) {
            return Err(PceError::CdMedia);
        }
        let port_queued = machine
            .devices
            .input
            .port()
            .map_or(0, super::input::port::PortState::queued);
        let board = &mut machine.board;
        if board.queued() + cd.queued() + port_queued >= usize::from(QUEUE) {
            return Err(PceError::QueueFull);
        }
        let ordinal = board.ordinal;
        board.ordinal = ordinal.checked_add(1).ok_or(PceError::OrdinalExhausted)?;
        cd.enqueue(TrayEvent {
            at: tick,
            ordinal,
            open,
            disc,
        });
        self.debug_admissions = self.debug_admissions.wrapping_add(1);
        Ok(ordinal)
    }

    #[must_use]
    pub fn pce_cd_view(&self) -> Option<CdView> {
        self.machine
            .sys
            .devices
            .expansion
            .installed_cd()
            .map(super::expansion::CdExpansion::view)
    }

    #[must_use]
    pub fn pce_cd_board(&self) -> Option<cd::CdBoard> {
        self.machine.sys.params.cd
    }

    /// Oldest first, up to 16 accepted commands. Restoring a cut clears the log.
    pub fn pce_cd_commands(&self) -> impl Iterator<Item = &CommandRecord> {
        self.machine
            .sys
            .devices
            .expansion
            .installed_cd()
            .into_iter()
            .flat_map(|cd| cd.drive.commands())
    }

    /// Queued response bytes after the current bus latch.
    #[must_use]
    pub fn pce_cd_fifo(&self) -> Option<&[u8]> {
        self.machine
            .sys
            .devices
            .expansion
            .installed_cd()
            .map(|cd| cd.drive.pending_data())
    }

    /// Inspect a normalized disc frame by zero-based LBA without touching the bus.
    pub fn pce_cd_peek_sector(&self, lba: u32, frame: &mut crate::Frame) -> bool {
        self.machine
            .sys
            .devices
            .expansion
            .installed_cd()
            .is_some_and(|cd| cd.drive.frame(lba, frame))
    }

    /// Working backup image, independent of the guest's BRAM gate.
    #[must_use]
    pub fn pce_bram(&self) -> Option<&[u8]> {
        self.pce_save_image(PceSaveStore::Bram)
    }

    /// Raw working image, independent of the guest's access gate.
    #[must_use]
    pub fn pce_save_image(&self, store: PceSaveStore) -> Option<&[u8]> {
        let devices = &self.machine.sys.devices;
        let ram = match store {
            PceSaveStore::Bram => devices.expansion.bram()?.0,
            PceSaveStore::TennokoeBank if self.pce_profile().mapper == PceMapper::TennokoeBank => {
                devices.card.ram()?
            }
            PceSaveStore::MemoryBase => &devices.memory_base.as_ref()?.ram,
            PceSaveStore::TennokoeBank => return None,
        };
        Some(ram.bytes())
    }

    /// Replace the raw working image, leaving serial progress and gates intact.
    ///
    /// # Errors
    /// Rejects absent devices and incorrect lengths before changing any bytes.
    pub fn pce_import_save(&mut self, store: PceSaveStore, bytes: &[u8]) -> Result<(), PceError> {
        if bytes.len() != store.byte_len() || self.pce_save_image(store).is_none() {
            return Err(PceError::SaveImage);
        }
        let devices = &mut self.machine.sys.devices;
        let ram = match store {
            PceSaveStore::Bram => devices.expansion.bram_mut().map(|(ram, _)| ram),
            PceSaveStore::TennokoeBank => devices.card.ram_mut(),
            PceSaveStore::MemoryBase => devices.memory_base.as_mut().map(|base| &mut base.ram),
        }
        .ok_or(PceError::SaveImage)?;
        ram.write(0, bytes).then_some(()).ok_or(PceError::SaveImage)
    }

    #[must_use]
    pub const fn pce_accessories(&self) -> PceAccessories {
        self.machine.sys.params.accessories
    }

    /// Inspect the installed CD work RAM by linear offset.
    #[must_use]
    pub fn pce_cd_work_ram(&self) -> Option<&[u8]> {
        self.machine
            .sys
            .devices
            .expansion
            .installed_cd()
            .map(|cd| cd.work.bytes())
    }

    /// Snapshot of the ADPCM registers, decoder and pending transfers.
    #[must_use]
    pub fn pce_adpcm_view(&self) -> Option<cd::AdpcmView> {
        self.machine
            .sys
            .devices
            .expansion
            .installed_cd()
            .map(|cd| cd.adpcm.state)
    }

    /// Inspect sample RAM without using the guest's delayed read port.
    #[must_use]
    pub fn pce_adpcm_ram(&self) -> Option<&[u8]> {
        self.machine
            .sys
            .devices
            .expansion
            .installed_cd()
            .map(|cd| cd.adpcm.ram.bytes())
    }

    /// Port and arithmetic registers of an installed Arcade Card.
    #[must_use]
    pub fn pce_arcade(&self) -> Option<PceArcadeView> {
        self.machine
            .sys
            .devices
            .expansion
            .installed_cd()?
            .arcade
            .as_ref()
            .map(|card| card.state)
    }

    /// Inspect the Arcade Card DRAM by linear offset, without a port access.
    #[must_use]
    pub fn pce_arcade_ram(&self) -> Option<&[u8]> {
        self.machine
            .sys
            .devices
            .expansion
            .installed_cd()?
            .arcade
            .as_ref()
            .map(|card| card.ram.bytes())
    }

    /// Inspect the installed Super RAM even when its CPU window is disabled.
    #[must_use]
    pub fn pce_super_ram(&self) -> Option<&[u8]> {
        self.machine
            .sys
            .devices
            .expansion
            .installed_cd()?
            .super_ram
            .as_ref()
            .map(|ram| ram.ram.bytes())
    }

    #[must_use]
    pub const fn pce_profile(&self) -> PceProfile {
        self.machine.sys.params.profile
    }
}

impl Machine {
    pub(super) fn live_cut(tick: u64) -> bool {
        tick < Grid::HORIZON
            && Grid::align(tick, MASTER, 0).is_some()
            && Grid::align(tick, NonZeroU64::new(Grid::FIELD).unwrap(), 0).is_some()
            && Grid::align(tick.max(Grid::PCM), NonZeroU64::new(Grid::PCM).unwrap(), 0).is_some()
    }

    pub(super) fn reference_bounds(from: Time, to: Time) -> Option<(u64, u64)> {
        Grid.reference_bounds(from, to)
            .filter(|&(_, end)| Self::live_cut(end))
    }
}
