// SPDX-License-Identifier: MPL-2.0
//! Game Boy and Game Boy Color system board — DMG-CPU, CPU MGB, CPU CGB and the AGB compatibility host.
//!
//! # Used in
//!
//! DMG 0/A/B/C and Game Boy Pocket (MGB) are monochrome profiles. CGB 0/A/B/C/D/E
//! are color profiles with a separately latched cartridge mode. SGB/SGB2 use a
//! monochrome Game Boy `SoC` on an SNES cartridge and require the host composition.
//! AGB is a later host profile for Game Boy software. Board model, `SoC` revision,
//! boot image revision and cartridge mode are separate inputs. \[1]\[2]\[3]\[5]
//!
//! # Overview
//!
//! The board owns the address decoder, overlay and banking latches, interrupt
//! flags, clocks and DMA grants. The SM83 proposes each M-cycle. The board
//! advances devices to the access strobe, resolves the access and provides the
//! interrupt sample at the agreed CPU boundary. A CPU M-cycle has four CPU
//! T-cycles, at nominal 4,194,304 T/s or twice that in double speed. SGB uses
//! the SNES clock divided by five (region dependent), and SGB2 uses its own
//! 20.971520 MHz source divided by five. PPU and APU keep their base rate in
//! CGB double speed. \[1]\[2]\[6]
//!
//! # Register / port map
//!
//! ```text
//! Address     CPU decode                 DMG/MGB/SGB(2)          CGB 0–E / AGB
//! 0000–3FFF   Cartridge lower ROM        Mapper lower window    Same, boot overlay while enabled
//! 4000–7FFF   Cartridge upper ROM        Mapper upper window    Same
//! 8000–9FFF   VRAM                      8 KiB, bank 0          8 KiB window, VBK selects 0/1
//! A000–BFFF   Cartridge external area    Mapper RAM/RTC/I/O     Same
//! C000–CFFF   WRAM low                   4 KiB fixed            4 KiB bank 0
//! D000–DFFF   WRAM high                  4 KiB fixed            4 KiB window, SVBK selects 1–7
//! E000–EFFF   Echo                      Alias C000–CFFF        Alias C000–CFFF
//! F000–FDFF   Echo                      Alias D000–DDFF        Alias selected-bank D000–DDFF
//! FE00–FE9F   OAM                       160 bytes              160 bytes
//! FEA0–FEFF   Prohibited                $00 when unblocked     Revision decode in note 1
//! FF00–FF7F   I/O                       See below              See below
//! FF80–FFFE   HRAM                      127 bytes              127 bytes
//! FFFF        IE                        All 8 bits R/W         All 8 bits R/W
//! ```
//!
//! The monochrome overlay covers $0000–$00FF. Color compatibility uses the
//! monochrome-size CPU memory windows with the color silicon's bus and
//! peripheral rules. Mapper writes normally decode in the ROM windows.
//! The $A000–$BFFF aperture follows the cartridge's mapper. \[1]\[2]\[3]
//!
//! Read rules below are for unblocked accesses. For ordinary latches, write
//! only the listed fields and OR the read data with the fixed-one mask.
//! For synthesized fields use the owning device's current signal. A dash in
//! the write column means ignored. All unspecified I/O addresses read $FF
//! and ignore writes. C = color silicon, N = native color mode. \[1]\[3]
//!
//! ```text
//! Address  Register      Fixed ones / read result      Write or access rule
//! FF00     P1            C0                            5:4 select; 3:0 sensed
//! FF01     SB            00                            7:0
//! FF02     SC            7E mono/compat, 7C N          7,0 and N bit 1; handover note 5
//! FF03     Unmapped      FF                            —
//! FF04     DIV           00, divider bits 15:8        Any write resets
//! FF05–06  TIMA/TMA      00                            7:0, see timer
//! FF07     TAC           F8                            2:0
//! FF08–0E  Unmapped      FF                            —
//! FF0F     IF            E0                            4:0
//! FF10     NR10          80                            6:0
//! FF11     NR11          3F                            7:0
//! FF12     NR12          00                            7:0
//! FF13     NR13          FF                            7:0
//! FF14     NR14          BF                            7,6,2:0
//! FF15     Unmapped      FF                            —
//! FF16     NR21          3F                            7:0
//! FF17     NR22          00                            7:0
//! FF18     NR23          FF                            7:0
//! FF19     NR24          BF                            7,6,2:0
//! FF1A     NR30          7F                            7
//! FF1B     NR31          FF                            7:0
//! FF1C     NR32          9F                            6:5
//! FF1D     NR33          FF                            7:0
//! FF1E     NR34          BF                            7,6,2:0
//! FF1F     Unmapped      FF                            —
//! FF20     NR41          FF                            5:0
//! FF21–22  NR42–43       00                            7:0
//! FF23     NR44          BF                            7,6
//! FF24–25  NR50–51       00                            7:0
//! FF26     NR52          70, power/status             7 only; 3:0 channel status
//! FF27–2F  Unmapped      FF                            —
//! FF30–3F  Wave RAM      00 or blocked FF             APU owns active-channel access
//! FF40     LCDC          00                            7:0
//! FF41     STAT          80                            6:3; 2 coincidence, 1:0 mode
//! FF42–43  SCY/SCX       00                            7:0
//! FF44     LY            00                            —
//! FF45     LYC           00                            7:0
//! FF46     DMA           00, last source page          7:0, start/restart OAM DMA
//! FF47–49  BGP/OBP0/1    00                            7:0, DMG palette controls
//! FF4A–4B  WY/WX         00                            7:0
//! FF4C     KEY0/SYS      FF                            C, overlay on only (note 3)
//! FF4D     KEY1/SPD      N: 7E; otherwise FF           N: 0 arm; 7 reflects speed
//! FF4E     Unmapped      FF                            —
//! FF4F     VBK           C: FE | bank; otherwise FF    N: bit 0
//! FF50     BOOT          FE | overlay-disabled        Bit 0 sets disable latch
//! FF51–54  HDMA1–4       FF                            N: source H,L and dest H,L
//! FF55     HDMA5         N: status; otherwise FF       N: 7 mode, 6:0 blocks-1
//! FF56     RP            N: note 3; otherwise FF       C: 7:6 enable, 0 LED
//! FF57–67  Unmapped      FF                            —
//! FF68/6A  BGPI/OBPI     C: 40; otherwise FF           C: 7 autoincrement, 5:0 index
//! FF69/6B  BGPD/OBPD     N or C during boot: data      Same visibility; PPU access gate
//! FF6C     OPRI          C: FE; otherwise FF           C: bit 0 per note 3
//! FF6D–6F  Unmapped      FF                            —
//! FF70     SVBK/WBK      N: F8; otherwise FF           N or C during boot: 2:0
//! FF71     Unmapped      FF                            —
//! FF72–73  Scratch I/O   C: 00; otherwise FF           C: 7:0
//! FF74     Scratch I/O   N: 00; otherwise FF           C: byte latch; only N reads it
//! FF75     Scratch I/O   C: 8F; otherwise FF           C: 6:4
//! FF76–77  PCM12/34      C: APU samples; otherwise FF  —
//! FF78–7F  Unmapped      FF                            —
//! ```
//!
//! # Behaviour and quirks
//!
//! 1. **Memory decoding.** Echo accesses share backing storage and bank
//!    selection with WRAM. Echo stops at $FDFF and never aliases $DE00–$DFFF
//!    beyond that boundary (consensus \[1]\[3]). For ordinary CPU accesses to
//!    $FEA0–$FEFF, apply the OAM gate first. On monochrome profiles, unblocked
//!    reads are $00 and writes generally have no storage. A write coincident
//!    with the first scan row can still affect that row in `SameBoy`. Forward
//!    DMG-family driven addresses through $FEFF to the R-PPU corruption logic.
//!    For CGB 0–C, decode the low byte with its bits 3 and 4 cleared and use
//!    the resulting address in separate RAM. For CGB D, $A0–$BF are direct,
//!    and $C0–$FF alias onto $F0–$FF by low nibble. CGB E and AGB read the
//!    high nibble of the low address byte in both nibbles ($`FEAx` gives $AA)
//!    and discard writes. The early CGB aliases and scan exception are
//!    single-source (`SameBoy`), U-2041. \[1]\[3]\[6]
//!
//! 2. **Interrupts.** IF writes replace the five request bits, and reads
//!    force bits 7:5 high. Device assertions set request bits independently
//!    of IE and IME. IE retains all eight written bits and returns them
//!    unchanged on reads. The CPU sample is `IE & IF & $1F`. Priority from
//!    highest to lowest is `VBlank`, STAT, timer, serial, joypad (bits 0–4,
//!    vectors $0040/$0048/$0050/$0058/$0060). CPU acknowledge clears the
//!    chosen IF bit at the dispatch strobe. The CPU contract covers the
//!    stack-write-to-IE and later IF re-sample cases (§§6, 11). Register
//!    write/request collisions must follow their strobe ordering (U-2004,
//!    U-2007). Consensus. \[1]\[3]\[6]
//!
//! 3. **CGB system controls.**
//!    - KEY1 bit 0 arms the next eligible STOP. A switch clears the arm,
//!      resets DIV and reflects the new speed in bit 7. The board runs the
//!      W/P/K sequence and pause from `top-sm83` §§8–9. The baseline uses
//!      `SameBoy`'s 131,080 CPU T-cycle pause with no pending IRQ, and none
//!      with a pending IRQ. Pan Docs reports 8,200 T-cycles. Keep U-2001
//!      open. KEY1's latch bit is independent of CPU speed. \[1]\[3]\[6]
//!    - VBK selects the VRAM bank for CPU and DMA. SVBK latches bits 2:0:
//!      written zero reads as zero in the field but maps bank 1 in the high
//!      WRAM and echo apertures. For a normal compatibility boot, VRAM and
//!      switchable WRAM stay at 0 and 1 respectively. Color compatibility
//!      keeps the VBK read (normally $FE). Consensus for native banking,
//!      single-source (`SameBoy`) for the read/write visibility in the table
//!      where Pan Docs differs. \[1]\[3]
//!    - KEY0 is write-only while the overlay is enabled. The native boot path
//!      sends the cartridge's color header byte. The monochrome path writes
//!      $04. Bit 2 selects DMG compatibility, and the `SameBoy` baseline also
//!      disables native mode for bit 3. FF50 locks the choice until reset.
//!      OPRI bit 0 selects OAM index priority (0) or X-coordinate priority
//!      (1). During boot or with KEY0 bit 3 set, OPRI updates PPU priority.
//!      After ordinary native boot it changes the readable latch only.
//!      R-PPU owns the resulting sprite ordering. U-2041. \[1]\[3]
//!    - RP's stable stub returns `(latch & $C1) | $2E`, with bit 4 forced
//!      high except on CGB E (single-source (`SameBoy`)). Only with bits 7:6
//!      both high and effective light present on CGB does bit 1 read zero.
//!      An unconnected endpoint supplies no external light. Forward LED
//!      transitions and accept a timestamped effective receiver level.
//!      Local LED coupling and receiver settling belong to #769. AGB retains
//!      the register baseline with bit 1 high and has no infrared hardware.
//!      RP reads $FF in compatibility mode. \[1]\[3]
//!    - BGPI/OBPI select one of 64 bytes in each color palette store. A
//!      BGPD/OBPD write with autoincrement enabled advances the index modulo
//!      64 even when the PPU blocks the palette store. A read does not
//!      advance it. During mode 3 a gated data read returns $FF. \[1]\[3]
//!    - FF72/73 and FF75 are visible in both color modes. FF74 reads only in
//!      native mode. Initial scratch fields are zero. FF76 reads channel 2
//!      in the high nibble and channel 1 in the low nibble. FF77 similarly
//!      reads channels 4 and 3. Inactive channels contribute zero. APU owns
//!      the instantaneous values and early CGB transient PCM masks. No
//!      meaning for FF72–75 beyond their register behavior is required for
//!      normal cartridge operation. Single-source (`SameBoy`) for PCM and
//!      compatibility details, U-2041 for undocumented semantics. \[1]\[3]
//!
//! 4. **Boot overlay and profile selection.** Reset starts at PC $0000 with
//!    boot mapped, normal speed, IE clear and native mode on color silicon.
//!    The overlay intercepts CPU reads in $0000–$00FF (all profiles), plus
//!    $0200–$08FF on color silicon. $0100–$01FF continues to read the
//!    cartridge. Monochrome images are 256 bytes. A $900-byte color image
//!    indexed by address includes the $100-byte hole, leaving $800 bytes
//!    mapped. Writes to selected boot addresses do not reach the cartridge
//!    (hw-measured for monochrome \[2], color extension is the board contract).
//!    FF50 bit 0 is sticky and any write with bit 0 set switches the next
//!    fetch to the cartridge. Writing zero before that leaves the overlay
//!    enabled and writing it later cannot remap. A successful official boot
//!    hands off at PC $0100. \[1]\[2]\[3]
//!
//!    ```text
//!    SoC/host         Boot image    Profile and qualification
//!    DMG 0            DMG0          Launch revision, distinct DIV/PPU handoff
//!    DMG A/B/C        DMG           Common boot, distinct silicon profiles
//!    MGB              MGB           Own power/reset data, AF and boot acceptance
//!    SGB              SGB           Host-driven clock, SGB packet boot
//!    SGB2             SGB2          Own clock and boot identity, later host cut
//!    CGB 0            CGB0          Early boot and early forbidden-window decode
//!    CGB A/B/C/D/E    CGB           Common boot, revision-specific bus and PPU
//!    AGB host         AGB0 / AGB    Later compatibility profile, distinguish boot revisions
//!    ```
//!
//!    Boot names identify ROM versions rather than mainboard markings.
//!    DMG 0/A/C extend the `SameBoy` DMG-family baseline where measurements
//!    are absent, since this reference implements DMG B. MGB has its own
//!    image and power-on profile even for tests shared with DMG A/B/C.
//!    AGB-A is the later host baseline in `SameBoy`. AGB0 carries a separate
//!    boot identity, with early-host timing still open. \[1]\[2]\[3]\[5]
//!
//! 5. **Official boot handover.** Take the snapshot just before the first
//!    cartridge opcode fetch at $0100. Open boot ROMs (#766, #793, #804)
//!    inherit these targets. Set IME to 0, with no pending EI. All successful
//!    rows have SP=$FFFE and PC=$0100. Hex bytes below are register values.
//!    The CPU rows use official ROM analysis as reported by Pan Docs and
//!    Mooneye author checks. Whichboot reports the CGB0 native CPU row on
//!    hardware. Pan Docs gives F=$00 for native AGB, but Whichboot reports
//!    F=$80 for its native AGB fixture without isolating AGB0 from AGB.
//!    Use the Pan Docs row as the general target and retain that discrepancy
//!    in U-2040. The AGB0 compatibility row is provisional. \[1]\[5]\[6]\[15]
//!
//!    ```text
//!    Boot / mode          A   F    B    C   D   E   H:L    SP    PC
//!    DMG0                 01  00   FF   13  00  C1  84:03  FFFE  0100
//!    DMG                  01  f    00   13  00  D8  01:4D  FFFE  0100
//!    MGB                  FF  f    00   13  00  D8  01:4D  FFFE  0100
//!    SGB                  01  00   00   14  00  00  C0:60  FFFE  0100
//!    SGB2                 FF  00   00   14  00  00  C0:60  FFFE  0100
//!    CGB0 native          11  80   00   00  FF  56  00:0D  FFFE  0100
//!    CGB native           11  80   00   00  FF  56  00:0D  FFFE  0100
//!    CGB0 / CGB compat    11  80   b    00  00  08  h:l    FFFE  0100
//!    AGB0 / AGB native    11  00   01   00  FF  56  00:0D  FFFE  0100
//!    AGB0 / AGB compat    11  g    b+1  00  00  08  h:l    FFFE  0100
//!    ```
//!
//!    For DMG/MGB, f=$80 if the header checksum byte is zero and $B0 otherwise.
//!    For compatibility, b is the wrapped sum of the 16 title bytes for old
//!    licensee $01 or old $33 plus new ASCII licensee "01". Otherwise b=0.
//!    The increment for AGB wraps, with g having Z for a zero result and H
//!    for low-nibble carry. h:l is $991A for b=$43 or $58, otherwise $007C,
//!    per the Pan Docs CPU table. Header-dependent palette selection and
//!    logo map writes follow the boot spec. \[1]
//!
//!    The I/O handover table is additive: apply the common bytes, then the
//!    profile column. Any unmapped or read-only constant from the register
//!    map still applies. These are CPU-visible reads, with no keys held and
//!    no external endpoint. “live” means the state produced by executing
//!    the corresponding boot path, including any cartridge/header or
//!    controller dependency. It needs a named fixture for a byte comparison.
//!    U-2040 covers unresolved phases and values. \[1]\[3]\[5]
//!
//!    ```text
//!    Common addresses         Readback at handoff
//!    FF01, FF05, FF06          00
//!    FF07, FF0F, FF50, FFFF    F8, E1, FF, 00
//!    FF10–14                  80 BF F3 FF BF
//!    FF16–19                  3F 00 FF BF
//!    FF1A–1E                  7F FF 9F FF BF
//!    FF20–25                  FF 00 00 BF 77 F3
//!    FF40                     91 (Pan Docs); SGB/color exact phase is live
//!    FF42,43,45,4A,4B         00
//!    FF47                     FC
//!    ```
//!
//!    ```text
//!    Address    DMG0    DMG/MGB        SGB/SGB2       CGB0/CGB/AGB0/AGB
//!    FF00       CF      CF             host/live      CF or C7 (fixture)
//!    FF02       7E      7E             7E             native 7F per Pan Docs;
//!                                                     compat fixture 7E (Mooneye)
//!    FF04       18      AB             live           live
//!    FF26       F1      F1             F0             F1
//!    FF30–3F    Seeded  Seeded         Seeded         CGB0 seed/reset wave data;
//!                                                     later images: 00/FF alternation
//!    FF41       81      85             live           live
//!    FF44       91      00             live           live
//!    FF46       FF      FF             FF             00
//!    FF48–49    Seeded  Seeded         Seeded         Seeded; 00 in Mooneye fixture
//!    FF4C/4D    FF/FF   FF/FF          FF/FF          FF / native 7E, compat FF
//!    FF4F       FF      FF             FF             FE
//!    FF51–55    FF      FF             FF             FF
//!    FF56       FF      FF             FF             native 3E (E: 2E), compat FF
//!    FF68/6A    FF      FF             FF             live; compat fixture C8/D0
//!    FF69/6B    FF      FF             FF             native live, compat FF
//!    FF6C       FF      FF             FF             native FE, compat FF (boot set 1)
//!    FF70       FF      FF             FF             native F8, compat FF
//!    FF72/73    FF      FF             FF             00/00
//!    FF74/75    FF      FF             FF             native 00, compat FF / 8F
//!    FF76/77    FF      FF             FF             live PCM; compat fixture 00/00
//!    ```
//!
//!    DIV phase qualification uses the pinned Mooneye probes below. With
//!    their fixture header and no input, the first DIV rollover falls in
//!    the read M-cycle of a three-M-cycle LDH after the following number
//!    of entry NOPs. This constrains bits 7:2 of the internal phase at the
//!    M-cycle level with the board's read strobe. The sequence of six
//!    reads also distinguishes offsets by one M-cycle. A single universal
//!    counter preload for SGB or color would lose header or input timing.
//!    These probes do not resolve phase below an M-cycle. \[1]\[5]
//!
//!    ```text
//!    Boot witness       NOPs  DIV before edge  Six sampled DIV bytes
//!    DMG0                 45        18         19 1A 1A 1B 1C 1E
//!    DMG / MGB             6        AB         AC AD AD AE AF B1
//!    SGB / SGB2           33        D8         D9 DA DA DB DC DE
//!    SGB / SGB2 (alt)     37        D8         D9 DA DA DB DC DE
//!    CGB0                 24        28         29 2A 2A 2B 2C 2E
//!    CGB A–E              27        26         27 28 28 29 2A 2C
//!    AGB/AGS test         26        26         27 28 28 29 2A 2C
//!    ```
//!
//!    A second phase witness is Whichboot v1.1. Its displayed high byte and
//!    six-bit fine count describe the divider in M-cycle units. The fine
//!    count is bits 7:2 of the 16-bit phase. Its contribution in T-cycles
//!    is the fine count times four. The
//!    fixture extrapolates the count to entry and samples LY after its
//!    initial register saves. Its named results constrain this separate
//!    header and mode combination (hw-measured where accompanied by the
//!    device capture). \[15]
//!
//!    ```text
//!    Boot/model        Whichboot DIV.fine   LY sampled by Whichboot
//!    DMG0                    18.0D              91
//!    DMG / MGB               AB.34              00
//!    SGB / SGB2       D8.12–D8.19 (range)       00
//!    CGB0 native             20.2B              90
//!    CGB native              1E.28              90
//!    AGB native              1E.29              90
//!    ```
//!
//!    The PPU is LCD-enabled with the boot-produced LY, STAT and dot phase.
//!    DMG0 is in `VBlank` and DMG/MGB have coincidence at line zero in the
//!    Pan Docs snapshot. Later reads in the Mooneye boot I/O probes see
//!    different modes and lines. Preserve live PPU phase across the FF50
//!    strobe. NR52 indicates APU power on, pulse 1 active on the non-SGB
//!    rows, channels 2–4 inactive. Carry oscillator, envelope and DIV-APU
//!    phase through the strobe. Those internal phases are U-2040. Boot
//!    populates VRAM with the unfolded logo/tiles and clears unwritten
//!    boot-initialized VRAM. Color boot initializes OAM and prepares palette
//!    RAM, leaving BG white on the native path and selected palettes on the
//!    compatibility path. Native OBJ palettes retain initial data except
//!    the first byte of OBJ palette 0. CGB0 leaves wave RAM at reset state.
//!    Mainline CGB boot writes zero at even wave RAM offsets and $FF at
//!    odd offsets, a single-source disassembly result. Apply that to the
//!    later color family baseline pending separate AGB capture. \[1]\[16]
//!    WRAM and HRAM retain seeded bytes except actual
//!    boot writes (including stack, the color logo buffer in HRAM and
//!    CGB0's extra WRAM writes). Monochrome OAM inherits its seeded state
//!    except for boot-time bus side effects. \[1]\[3]\[5]
//!
//! 6. **Power-on memory.** Provide a versioned, deterministic byte stream
//!    keyed by session seed, hardware profile, region, physical offset and
//!    draw number. Different draws at the same offset must be independently
//!    distributed. An alias reads the same physical cell. Identical inputs
//!    yield identical bytes and reset must not consult host time or entropy.
//!    This defines distribution targets, with the stream algorithm to be
//!    frozen by implementation before savestate/test fixtures rely on it.
//!    The distribution is single-source (`SameBoy`) where available. (p)
//!    below is the probability of a set bit, before boot writes. \[1]\[3]
//!
//!    ```text
//!    Region         Model                 Distribution at physical byte index i
//!    WRAM           DMG (DMG B baseline)   p=3/4 if i bit 8 clear, else 1/4
//!                   SGB                    Same provisional profile as DMG
//!                   MGB, CGB E, AGB        Uniform byte (AGB provisional)
//!                   SGB2                   $55 with each bit flipped with p=1/8
//!                   CGB 0–C                $00 if i bits 3 and 11 differ, else p=31/32
//!                   CGB D                  p=3/4 if i bit 11 clear, else 1/4
//!    HRAM           DMG/MGB/SGB(2)         Even i p=1/8, odd i p=7/8
//!                   CGB/AGB                Uniform byte
//!    OAM            DMG/MGB/SGB(2)         i bit 1 clear p=7/8, set p=1/8
//!                   CGB/AGB                Baseline zero; boot clears it
//!    Extra OAM      CGB 0–D                Uniform byte per decoded cell
//!    VRAM           All                    Zero baseline at reset
//!    Wave RAM       DMG/SGB(2)             Even i p=7/8, odd i p=1/8
//!                   MGB                    Even i p=3/4, odd i p=1/4
//!                   CGB/AGB                Zero baseline before boot
//!    Cart RAM       All                    Fresh allocation $FF per mapper baseline
//!    ```
//!
//!    Pan Docs reports varying cold patterns and power retention in volatile
//!    RAM and indeterminate newly powered SRAM. `SameBoy` and Gambatte agree
//!    on the fresh cart RAM $FF fallback, a constant function of the seed. Always restore
//!    loaded durable bytes verbatim. Board reset must never apply a cold fill
//!    over them. Seed early CGB extra OAM and initial color palette RAM;
//!    palette initialization during boot may overwrite it. For the DMA
//!    latch and OBP0/1 use the reference's reset fallback ($FF monochrome,
//!    $00 color); retain prior values on the reference's quick reset.
//!    Cold/warm behavior and memory profiles without measurements are U-2042.
//!    \[1]\[3]
//!
//! 7. **Bus ownership per M-cycle.** At each proposed CPU strobe, use PPU
//!    read and write gates at that phase, the active DMA source phase, and any
//!    CPU hold. Instruction fetch uses the same grants as a read. Below, C
//!    means color silicon, even in compatibility mode. CART is ROM and
//!    external cart, W is WRAM including echo, V is VRAM. OAM and I/O/HRAM/IE
//!    are decoded separately. R-PPU #755 supplies per-model gate edges,
//!    including transitional phases that differ from steady-state STAT.
//!    \[1]\[3]\[6]
//!
//!    ```text
//!    Owner       Condition at the device strobe          Buses / affected grant
//!    PPU         LCD on, scan (mode 2)                   OAM read by PPU
//!    PPU         LCD on, draw (mode 3)                   VRAM/OAM reserved against CPU
//!    OAM DMA     Copy byte in progress                   Owns source and OAM write slot
//!    VRAM DMA    GDMA or running HBlank burst (N)        Owns source and VRAM write slot, CPU held
//!    CPU         No hold, OAM address                   Per-direction PPU OAM gate and OAM DMA gate
//!    CPU         No hold, VRAM address                  Per-direction PPU VRAM gate and source conflict
//!    CPU         No hold, CART/W address                Source conflict only
//!    CPU         No hold, I/O/HRAM/IE                  Local I/O decode in SameBoy fallback
//!    ```
//!
//!    Ordinary gated reads supply $FF and gated writes drop their ordinary
//!    store. A DMG-family OAM corruption event can still occur. During the
//!    steady-state OAM DMA copy, apply these source-specific predicates
//!    (single-source (`SameBoy`) \[3]). Apply the read/write substitution below
//!    on top of them. A CPU cycle with an OAM DMA conflict still completes;
//!    a GDMA or HDMA hold retains the CPU proposal and later retries the
//!    same strobe without duplicate effects. \[6]
//!
//!    ```text
//!    Source                        Mono CPU conflicts     Color CPU conflicts
//!    0000–7FFF / A000–BFFF         CART,W                 CART,W (W redirected)
//!    8000–9FFF                    V                      V
//!    C000–DFFF                    CART,W                 W
//!    E000–FFFF                    CART,W                 CART,W (invalid DMA source)
//!    ```
//!
//!    The $FF46 write starts a one-M-cycle warm-up before the first copy
//!    at M=2 relative to the write. A restart preserves the OAM block
//!    during warm-up. After warm-up there are 160 byte slots at four CPU
//!    T-cycles each. `SameBoy` pauses byte copying during HALT/STOP, retaining
//!    the transfer state (U-2041). Monochrome DMA above $DFFF clears source
//!    bit 13 and reads WRAM. Color copies $FF for that range. Color conflicting CART
//!    reads during an invalid DMA source yield $FF and writes are ignored.
//!    For color W conflicts with CART or invalid high source, keep the CPU's
//!    low 12 address bits, using source bit 12 to choose fixed or switchable
//!    WRAM. Other conflicted reads see the current DMA source byte at the
//!    strobe, including that source's banking.
//!    Conflicted writes typically lose the requested store. On color a
//!    conflict resolved to a source address below $A000 can clear the
//!    current DMA destination byte in OAM.
//!    For sources at or above $A000, the substituted byte is `ANDed` with
//!    the current OAM byte on mono and CGB B, replaced on CGB 0/A and AGB,
//!    and left alone on CGB C/D/E (except W redirection above). On CGB E/AGB,
//!    a conflicting write resolved below $A000 can also reach the selected
//!    source address. The electrical behavior remains open in U-2041. \[3]\[5]
//!
//!    VRAM DMA uses a 16-byte aligned source and destination and native
//!    VBK for the destination. Source is CART ROM, CART external or
//!    $C000–$DFFF. `SameBoy` uses the bus latch for invalid source regions.
//!    FF51/52 supply source high byte and low nibble-aligned byte.
//!    FF53/54 supply destination low 13 bits, aligned to 16. FF55 starts
//!    GDMA (all blocks) or arms HDMA (one block per visible `HBlank`, including
//!    immediate first burst when already in eligible `HBlank`). With LCD off
//!    there can be one initial HDMA block with later bursts waiting for
//!    `HBlank`. While armed between bursts there is no CPU hold. FF55 bit 7
//!    reads low while armed/active, high when idle. Bits 6:0 are remaining
//!    blocks minus one and completion returns $FF. Writing bit 7 clear
//!    during HDMA cancels it. Pan Docs reports actual remaining count on
//!    cancel, while `SameBoy` derives it from the cancellation write. Keep
//!    the D1 fallback for this collision/protocol detail pending U-2041.
//!    One block has 32 base T-cycles of data movement (8 normal or 16 double
//!    CPU M-cycles), with the reference's one byte-slot startup overhead
//!    of two base T-cycles before a run. \[1]\[3]
//!
//!    A PPU VRAM fetch during VRAM DMA reads zero in `SameBoy` and signals
//!    its address to the DMA destination conflict resolver. With no PPU
//!    fetch the VRAM DMA write proceeds, also reaching the other bank if
//!    the PPU write gate is closed. With a fetch, CGB E or double speed
//!    uses the AND of the two VRAM offsets; other single-speed profiles
//!    suppress that write. OAM DMA from VRAM can perturb both PPU address
//!    and copied byte, and OAM scanning during DMA sees bus contention.
//!    For mono combine the fetch and DMA offsets by OR. On color the
//!    reference alternates DMA offset and masked fetch offset, holding
//!    the conflict offset for the slot. Refer to R-PPU for the
//!    read/scan subphases and shared address events. With both DMAs
//!    active, VRAM DMA takes priority and OAM DMA advances slots with
//!    potential OAM corruption rather than safely deferring its copy.
//!    Mixed DMA, HALT/STOP interactions and exact conflict phases are
//!    U-2041, U-2000 and U-2008. Single-source (`SameBoy`). \[3]\[6]
//!
//! 8. **Community ROM catalogue and acceptance scope.** ROM SHA-1s below are
//!    from `corpus/testroms/gb.sha1` (bundle v7.0). Each path is relative to
//!    the suite directory listed in `corpus/README.md`. The suite prefixes
//!    in the two tables identify the upstream revisions in references 5
//!    and 7–12. Run boot probes with the selected boot ROM and the original
//!    test header, starting from reset, with a fixed seed and released keys.
//!    Time limits here are emulated time from reset, including the boot,
//!    and are harness ceilings rather than silicon timings. \[5]\[7]\[8]\[9]\[10]\[11]\[12]
//!
//!    Model groups: G = DMG 0/A/B/C and MGB, S = SGB and SGB2,
//!    C = CGB 0/A/B/C/D/E and AGB/AGS, ALL = G+S+C. A narrower row names
//!    its profiles. Mooneye lists failing families for model-specific ROMs.
//!    F means the register signature B/C/D/E/H/L=$03/$05/$08/$0D/$15/$22
//!    at the terminal `LD B,B`. Mooneye also transmits the signature as
//!    binary serial. Its ordinary failing signature has $42 in each
//!    register, with some diagnostics using a custom failure path. For
//!    Mooneye all unspecified models of a row marked “fail elsewhere”
//!    are expected to fail. Other suites' unlisted profiles are unqualified.
//!    A model-specific mismatch is distinct from a timeout.
//!
//!    H = named hardware capture with an expected artefact, V = published
//!    author verification on hardware with no per-run capture here,
//!    R = reference-emulator comparison target or upstream assertion without
//!    a verified hardware matrix. V and R remain single-source unless
//!    independently confirmed. R rows need a reference run before claiming
//!    agreement. \[5]\[7]\[8]\[9]\[10]\[11]\[12]
//!
//!    ```text
//!    Mooneye (mooneye-test-suite)         SHA-1                                     Pass group
//!    Protocol F, 30 emulated seconds; V, fail elsewhere on restricted rows
//!    acceptance/boot_regs-dmg0.gb                b012003e889b1481550921f971dc37f29a41a6cc  DMG 0
//!    acceptance/boot_regs-dmgABC.gb              7f28c0c999387ed2dedf64ea6ee9adaf8207829f  DMG A/B/C
//!    acceptance/boot_regs-mgb.gb                 dd3556edcbcdaec89f82262e884a484a96db8b4c  MGB
//!    acceptance/boot_regs-sgb.gb                 18b80c4113a9f4b3a93d14a9dfc10086c7eab7f5  SGB
//!    acceptance/boot_regs-sgb2.gb                aedc0a4815b190ba09d1ef4f6d15e0015cba3898  SGB2
//!    misc/boot_regs-cgb.gb                       1f5206d60e069a7efbb5c4a65ab01972c1ecf768  CGB 0–E
//!    misc/boot_regs-A.gb                         a3d1c15dfa3d13e7df188c215397607949b70ce8  AGB/AGS
//!    acceptance/boot_hwio-dmg0.gb                163beecdcf697db90ce30574dfef61450c98fbcd  DMG 0
//!    acceptance/boot_hwio-dmgABCmgb.gb           b06fd724af6e6e367799f2bbb3f373b333e8ee24  DMG A/B/C, MGB
//!    acceptance/boot_hwio-S.gb                   fe98bb4fbc44040a4221216c16c223e23dd81657  S
//!    misc/boot_hwio-C.gb                         38fcc3871fcfee6ee8be6f751dde2abc214bb454  C (compat fixture)
//!    acceptance/boot_div-dmg0.gb                 55bd242ddcbc0696e87046de8a272c65d414dc36  DMG 0
//!    acceptance/boot_div-dmgABCmgb.gb            feefc4c3f09c6319bc5449d402df78492e210530  DMG A/B/C, MGB
//!    acceptance/boot_div-S.gb                    5d49f8a1fdc4b986798d6641d6413d65729e4e72  S
//!    acceptance/boot_div2-S.gb                   5fcb06e7a8c25294b1f40cd159bc3e23bd7ba7a1  S
//!    misc/boot_div-cgb0.gb                       a1c5ba0d31fde55cea0bbcce332335a8c626b920  CGB 0
//!    misc/boot_div-cgbABCDE.gb                   58ba032830d152f1ad39decac44db2aa95bd29df  CGB A–E
//!    misc/boot_div-A.gb                          ae6937b70591047f8f152b64059bd89f3a2d7851  AGB/AGS
//!    acceptance/bits/unused_hwio-GS.gb           3d07a2740ad94f3f43eb63eeb277d0473f017cdf  G/S
//!    misc/bits/unused_hwio-C.gb                  37b711a979dec847a36ca2df7ab33c7b89e8fcb0  C
//!    acceptance/bits/mem_oam.gb                  6ea6b125b0a814fec5f0df0a63364abfe4cd7852  ALL
//!    acceptance/if_ie_registers.gb               9ac7208dd403d75e4555730ee3f357dac52a2524  ALL
//!    acceptance/interrupts/ie_push.gb            323f71f7899cc97fc8630820c5e157bdab58ec4d  ALL
//!    acceptance/oam_dma/basic.gb                 2af2087fc7c8848fa2b477d0f6420759378aa8b5  ALL
//!    acceptance/oam_dma/reg_read.gb              4a46992bf52344698556d6a13973399277094c70  ALL
//!    acceptance/oam_dma/sources-GS.gb            1b9b75a9ad184a691ad9a5cac162f746d3320406  G/S
//!    acceptance/oam_dma_start.gb                 096e9405975efe21b36a9c30ae04bea452ec225f  ALL
//!    acceptance/oam_dma_restart.gb               f6cb48ee0477cf9c16a5d78fdf62530d89ecb86f  ALL
//!    acceptance/oam_dma_timing.gb                729c6739f22c40340eaab7a9957b248bde61c2b0  ALL
//!    acceptance/serial/boot_sclk_align-dmgABCmgb.gb f2a210757691743bbe38882063aefa3c4f95a639  DMG A/B/C, MGB
//!    acceptance/timer/div_write.gb               127ee3b2a3b4edaa4b46a8ef6b5ebbeccf8847d3  ALL
//!    acceptance/timer/rapid_toggle.gb            ad900ea1c99bca556db5a90d6469365541fa2bdc  ALL
//!    acceptance/timer/tim00.gb                   37b7a82eb7b4f4413734af9a9142bf9019e2dd62  ALL
//!    acceptance/timer/tim00_div_trigger.gb       3600345b830dcf3ded7f6bb43a0bdac0455d3ea4  ALL
//!    acceptance/timer/tim01.gb                   e86283737884fccc52335a6dae57a2e2ce425f42  ALL
//!    acceptance/timer/tim01_div_trigger.gb       318594ef4cac61d5bc02a18bb98ccd27eabc1cc9  ALL
//!    acceptance/timer/tim10.gb                   865d70843cefeed1af3c25dea0bc7e55fe451862  ALL
//!    acceptance/timer/tim10_div_trigger.gb       29d603fc2974782b17d96f092a8e0e5b395320d8  ALL
//!    acceptance/timer/tim11.gb                   2bc57881fcb4fdbbeafb5b9d2281fd4bbd78161d  ALL
//!    acceptance/timer/tim11_div_trigger.gb       047b755707a3a4ed3fad690c75ea8165817b1e6c  ALL
//!    acceptance/timer/tima_reload.gb             e9a7bc9bac13ca2bf394798f32786fa2063679b6  ALL
//!    acceptance/timer/tima_write_reloading.gb    41fc4039f7567a41e255c6173efa45b977cf1941  ALL
//!    acceptance/timer/tma_write_reloading.gb     aaf56a661a0b2357478d0f6bd5f562c2ff6a7d97  ALL
//!    ```
//!
//!    Additional witnesses. F is the register signature above. G15 compares the
//!    displayed hexadecimal result after 15 LCD frames of the test (1,053,360
//!    nominal base T-cycles, plus boot). A collects serial ASCII through the
//!    terminal pass line. M checks $A001–$A003 for $DE/$B0/$61 and $A000 for
//!    status ($80 running, $00 pass, other terminal bytes fail). S compares
//!    the terminal frame at the breakpoint, or at the bounded end for Blargg.
//!    DMG-CPU-08 identifies the Gambatte fixture by mainboard marking.
//!
//!    ```text
//!    same-suite/dma/gbc_dma_cont.gb
//!      58ef6a671ef8c8e9f3d36090f8db6c7a5af0dd4c  R  F/30 s    Native CGB target, provisional
//!    same-suite/dma/gdma_addr_mask.gb
//!      c2ab78df31e55fc48fd47f4c2875cd8cb6e62bc4  R  F/30 s    Native CGB target, provisional
//!    same-suite/dma/hdma_lcd_off.gb
//!      2fbcc18831c6a3830ecd43dfc215903cc99a4418  R  F/30 s    Native CGB target, provisional
//!    same-suite/dma/hdma_mode0.gb
//!      fee862203eca3a1dcd305520a1f610449ae4cd6a  R  F/30 s    Native CGB target, provisional
//!    gambatte/dma/hdma_cycles_1_cgb04c_out3.gbc
//!      ff0852056f9e1f266e54be5519c2ef2df935b5a2  R  G15       CGB C: 3
//!    gambatte/oamdma/oamdma_srcD000_wrambankchange_1_cgb04c_out0.gbc
//!      c4469a69fa60da70da49c386c2b2f20713441ef3  R  G15       CGB C: 0
//!    gambatte/oamdma/oamdma_src8000_vrambankchange_2_cgb04c_out4.gbc
//!      fbccdbabd0b0052077cd1db0633fcad2e8fb85b8  R  G15       CGB C: 4
//!    gambatte/serial/start_wait_read_sc_1_dmg08_outFF_cgb04c_outFD.gbc
//!      9994579c8eba537d51800882a8a1134fee00d697  R  G15       DMG-CPU-08: FF, CGB C: FD
//!    gambatte/serial/start_wait_read_sc_2_dmg08_out7F_cgb04c_out7D.gbc
//!      af4e0cb3f21e30512d5f0c63b3432d82fc16db14  R  G15       DMG-CPU-08: 7F, CGB C: 7D
//!    gambatte/serial/start_wait_read_sb_2_dmg08_cgb04c_outFF.gbc
//!      5c05acb8e7969b178aa2369024331fcd0a722675  R  G15       DMG-CPU-08 and CGB C: FF
//!    gambatte/serial/nopx1_start83_wait_read_if_2_dmg08_outE0_cgb04c_outE8.gbc
//!      80ebb07c0a05576169e5016f460a3bde2da62059  R  G15       DMG-CPU-08: E0, CGB C: E8
//!    gambatte/serial/start_wait_read_if_ds_2_cgb04c_outE8.gbc
//!      f688828dc7f9eb3650135346789e3883e3c06fb1  R  G15       CGB C double speed: E8
//!    gambatte/serial/div_write_start_wait_read_if_2_dmg08_cgb04c_outE8.gbc
//!      9fcc7fe57d893c2564e770538c82f4b85f6955d1  R  G15       DMG-CPU-08 and CGB C: E8
//!    gambatte/tima/tc00_late_div_write_if_1b_dmg08_cgb04c_outE4.gbc
//!      f54779f67028012387ba28bb2d8c8a634f199e9d  R  G15       DMG-CPU-08 and CGB C: E4
//!    age-test-roms/speed-switch/spsw-div-cgbBCE.gb
//!      183ad9521a2aab1bb376b0e271fad5f8acb43643  V  F/30 s    CGB B/C/E: pass
//!    age-test-roms/oam/oam-read-dmgC-cgbBC.gb
//!      47198c7739d21d9603aa94be556b8cc4fea2778d  V  F/30 s    DMG C, native CGB B/C: pass
//!    age-test-roms/oam/oam-read-cgbE.gb
//!      117f8c051bc6a6700f5de9a29283fa2a26a76ca6  V  F/30 s    Native CGB E: pass
//!    age-test-roms/oam/oam-read-ncmE.gb
//!      d8f26aa60f169336fc5ec4b1681f2b1249b31a81  V  F/30 s    Compat CGB E: pass
//!    age-test-roms/vram/vram-read-dmgC.gb
//!      29f509349c4acb5cbeda7b340af36341c7eabb48  V  F/30 s    DMG C: pass
//!    age-test-roms/vram/vram-read-cgbBCE.gb
//!      7c594dbdb6e6a83fd12913351ab1d6befda02d16  V  F/30 s    Native CGB B/C/E: pass
//!    age-test-roms/vram/vram-read-ncmBCE.gb
//!      15add0d62ff9a4ca3c3feae68fcc6610ae135e80  V  F/30 s    Compat CGB B/C/E: pass
//!    blargg/cpu_instrs/cpu_instrs.gb
//!      a979a7321b63b8e744d75d6aa7866b1e00d43da8  V  A/60 s    DMG C, CGB B/C/E: Passed
//!    blargg/oam_bug/oam_bug.gb
//!      3d993cccadba1838283cefab671ba17fb7bf5f5a  V  M/30 s    DMG C: 0; CGB: known failure
//!    blargg/interrupt_time/interrupt_time.gb
//!      bb081fc1448262eecda3a965d899361fcf984fad  V  S/12 s    CGB B/C/E: pass, DMG C: fails 7F8F4AAF
//!    mealybug-tearoom-tests/ppu/m3_lcdc_bg_en_change.gb
//!      bbdfba981360518b9cfd04cbafa0ecb6fc546e7a  H/R S/30 s  DMG B/C, CGB C/D: per image below
//!    ```
//!
//!    Screenshot targets for Mealybug's `ppu/m3_lcdc_bg_en_change` are
//!    `_dmg_b.png` SHA-1 `461cd693ffa8bf71d87a44ca55493953d41ec433`,
//!    `_dmg_blob.png` `c588c56d17e489e4618d0d6df0b1df34926c9173`,
//!    `_cgb_c.png` `06b5a35cb7a9bab8341b2c5c242ffd0ae5096fbc`, and
//!    `_cgb_d.png` `761778f58eaf8ce8f9bcd2e826b704b22d2f8c24`.
//!    Expected images are emulator renders. The upstream hardware photos
//!    substantiate the corresponding device results where present. The
//!    Blargg `interrupt_time` CGB image is `bab5d6c6c7e6c4487b1f1f847b79b1f50446d601`
//!    (`interrupt_time/interrupt_time-cgb.png`). \[7]\[9]\[11]
//!
//!    External supplements use SHA-1s calculated from the published binaries and pinned source
//!    in \[15] and \[17]. These are outside the current bundle.
//!
//!    ```text
//!    whichboot.gb             bd4bfa8a2256033a6b789dec51c5d4aed4596aba
//!      H  S/30 s  Match the model-specific CPU and DIV.fine values above.
//!                Use the named DMG0, DMG, MGB, SGB, SGB2, CGB0, CGB and AGB captures.
//!    key0_lock_after_boot.gbc 5b060aa25790d880dee58e130856e3395740e85f
//!      R  S/12 s  Native CGB target: all-green screen after a KEY0 write.
//!    hblank_vram_dma.gbc      15b045fad2f435d0406ab3075d42fc43755707ea
//!      H  S/12 s  Native CGB specimen: five green and three half-green/blue
//!                squares with no red scanlines. Exact SoC revision unreported.
//!    ```
//!
//!    Coverage gaps (unknown): the catalogue offers indirect checks through
//!    startup, I/O masks, mapper and DMA results for HRAM, echo, bank
//!    selection and FF50 handover. Full echo boundaries on every bank,
//!    prohibited-range write aliases on every revision, KEY0/FF50 lock
//!    strobes, RP, uninitialized memory distributions, P1 settling and
//!    STOP wake, and external SIO have no hash-pinned direct witness found
//!    in the manifest. Use deterministic board fixtures and later hardware
//!    probes from U-2040–U-2045. Do not treat indirect coverage as evidence
//!    of a matching hardware result for those behaviors.
//!
//! 9. **Divergences.** The consumers can qualify these separately from
//!    agreed functional behavior. Confidence is single-source (`SameBoy`)
//!    for the D1 fallbacks, except for the hardware-based TIMA cancellation
//!    rule and boot probes. \[1]\[3]\[4]\[5]\[8]\[13]
//!
//!    ```text
//!    Topic              Contract                              Other evidence
//!    TAC disable        SameBoy edge for all families         Pan Docs CGB suppresses it
//!    TIMA cancellation  Pending write cancels reload + IRQ    SameBoy keeps pending IRQ
//!    Serial phase       DIV-derived toggling                  mGBA schedules from SC write
//!    JOYP interrupt     Individual falling bits, DMG settling ares polls active level
//!    KEY1 pause         SM83 uses SameBoy 131080 T             Pan Docs 8200 T
//!    Color compat I/O   VBK/BGPI/OBPI/OPRI visible             Pan Docs limits color features;
//!                                                             Mooneye boot HWIO samples FF6C=FF
//!    FF74 compat        Reads FF                              ares exposes FF74 on color silicon
//!    RP                 CGB E bit 4 low, other CGB high      Pan Docs describes LED and receiver fields
//!    OAM DMA CPU bus    Per-source conflict and substitution Pan Docs summarizes mono HRAM-only
//!    HDMA cancel        SameBoy retains written block field   Pan Docs retains actual remaining count
//!    Native AGB AF      Pan Docs target F=00                  Whichboot hardware fixture F=80
//!    Bootless state     Official handoff constraints          mGBA and Gambatte fixed snapshots
//!    ```
//!
//! # Known unknowns
//!
//! - U-2040 — Complete boot handover phases, unmeasured latches and fixture-dependent state.
//! - U-2041 — Revision-specific bus conflicts and undocumented color register behavior.
//! - U-2042 — Power-on distributions, residual state and fresh cartridge RAM.
//! - U-2043 — Color TAC edges, timer reload and write strobes.
//! - U-2044 — JOYP electrical settling and STOP input races.
//! - U-2045 — Serial clocks at DIV/SC collisions and external-edge limits.
//! - U-2000/U-2001/U-2004/U-2007/U-2008 — CPU STOP, interrupt and bus phase contracts.
//!
//! # References
//!
//! 1. gbdev, [Pan Docs](https://github.com/gbdev/pandocs/tree/728441ad545534989550d3f6c39782af43800b3b)
//!    at `728441ad545534989550d3f6c39782af43800b3b`. `src/Memory_Map.md:3–45,137–166`,
//!    `src/Power_Up_Sequence.md:3–105,107–145,197–345`, `src/CGB_Registers.md:31–227`,
//!    `src/Interrupts.md:19–86`, `src/OAM_DMA_Transfer.md:4–57`,
//!    `src/VDMA.md:6–97`, `src/Palettes.md:35–38,96–102`,
//!    `src/Timer_Obscure_Behaviour.md:53–107`.
//! 2. Joonas Javanainen, [Game Boy: Complete Technical Reference](https://github.com/Gekkio/gb-ctr/tree/8a7a0128e6cf3ca59cdfdf802d08cf9c53c01d21)
//!    at `8a7a0128e6cf3ca59cdfdf802d08cf9c53c01d21`. `chapter/console/intro.typ:25–45`,
//!    `chapter/console/clocks.typ:14–24`, `chapter/peripherals/boot-rom.typ:3–59,62–84`.
//! 3. Lior Halphon, [SameBoy](https://github.com/LIJI32/SameBoy/tree/ea667ad79aa28409f034b1fd6da7304e1844750d)
//!    at `ea667ad79aa28409f034b1fd6da7304e1844750d`. `Core/model.h:11–39`,
//!    `Core/gb.c:462–469,1454–1641,1719–1783`, `Core/memory.c:9–27,253–285,294–309,502–751,785–817,1325–1420,1435–1457,1583–1775,1838–1975`,
//!    `Core/display.c:824–859,1674–1711,1775–1834,2093–2117`,
//!    `Core/apu.c:1179–1220`, `Core/timing.c:194–213,238–323,472–520,563–583`.
//! 4. mGBA authors, [mGBA](https://github.com/mgba-emu/mgba/tree/568c431e0dbd32c1a1ef24230a423d6414178195)
//!    at `568c431e0dbd32c1a1ef24230a423d6414178195`. `src/gb/gb.c:715–793`,
//!    `src/gb/sio.c:14–28,62–105`, `src/gb/io.c:392–420,514–533`.
//! 5. Joonas Javanainen, [Mooneye Test Suite](https://github.com/Gekkio/mooneye-test-suite/tree/8d742b9d55055f6878a2f3017e0ccf2234cd692c)
//!    at `8d742b9d55055f6878a2f3017e0ccf2234cd692c`, `README.markdown:21–119`.
//!    For named ROMs above see the same path with `.s` suffix, source headers
//!    from line 21 (model expectations), `boot_div-*.s:29–85` (phase probes,
//!    with SGB variants shifted by their test setup), and `boot_hwio-*.s:90–115`
//!    (I/O probes and masks). These files report verified results on named
//!    hardware families with unit identities in the README.
//! 6. `TopEmu` at `c6937599426ce93e17dc3c64116220601f5ec503`,
//!    `crates/top-sm83/src/lib.rs:355–421,455–604,617–623`, M-GB #742,
//!    R-SYS #761, R-PPU #755, the boot cuts #766/#793/#804 and R-LINK #769.
//! 7. c-sp, [Game Boy Test ROMs bundle](https://github.com/c-sp/gameboy-test-roms/tree/8e1f6d7f3a1d8683f11fdf23008d1b1b26e51b52)
//!    at `8e1f6d7f3a1d8683f11fdf23008d1b1b26e51b52`. `src/howto/gambatte.md:6–36`,
//!    `src/howto/blargg.md:6–66`, `src/howto/same-suite.md:6–20`,
//!    `src/howto/age-test-roms.md:6–32`, `src/howto/mealybug-tearoom-tests.md:6–29`.
//!    `TopEmu` at the revision in \[6], `corpus/README.md:31–82`,
//!    `corpus/testroms/gb.sha1:1–82,83–130,365–540,1941–2114,2718–2763,3628–3629,4625–4694,4862–4976,5062–5066`.
//! 8. Gambatte authors, [Gambatte hardware tests](https://github.com/pokemon-speedrunning/gambatte-core/tree/d819bad196942db6bc31fd4196b911584c415594)
//!    at `d819bad196942db6bc31fd4196b911584c415594`,
//!    `test/testrunner.cpp:65–114,278–310,370–410` and `test/hwtests/`
//!    with `dma/`, `oamdma/`, `serial/` and `tima/` paths as in the table.
//! 9. Shay Green, [Blargg Game Boy tests](https://github.com/retrio/gb-test-roms/tree/c240dd7d700e5c0b00a7bbba52b53e4ee67b5f15)
//!    at `c240dd7d700e5c0b00a7bbba52b53e4ee67b5f15`,
//!    `cpu_instrs/readme.txt:33–50,65–76`, `oam_bug/readme.txt:31–39,70–84,98–105`.
//! 10. Lior Halphon, [SameSuite](https://github.com/LIJI32/SameSuite/tree/f71b4b3c3773b771f94955f5081dd2b36aabe54d)
//!     at `f71b4b3c3773b771f94955f5081dd2b36aabe54d`,
//!     `dma/gbc_dma_cont.asm:10–22`, `dma/gdma_addr_mask.asm:10–24`,
//!     `dma/hdma_lcd_off.asm:10–24`, `dma/hdma_mode0.asm:10–24`.
//! 11. Matt Currie, [Mealybug Tearoom Tests](https://github.com/mattcurrie/mealybug-tearoom-tests/tree/70e88fb90b59d19dfbb9c3ac36c64105202bb1f4)
//!     at `70e88fb90b59d19dfbb9c3ac36c64105202bb1f4`, `README.md:10–21,55–69`,
//!     `expected/` and `photos/` for the tested PPU case.
//! 12. c-sp, [AGE tests](https://github.com/c-sp/age-test-roms/tree/cd3f654d13bf7137fa4f7fb7e5dd041d10f7098e)
//!     at `cd3f654d13bf7137fa4f7fb7e5dd041d10f7098e`,
//!     `src/speed-switch/spsw-div-cgbBCE.asm:1–95`, `src/oam/oam-read.inc:1–37`,
//!     `src/vram/vram-read.inc:1–37`.
//! 13. ares authors, [ares](https://github.com/ares-emulator/ares/tree/f14ca4059b788e1f8e57ccafa98d70b0bdfcb558)
//!     at local revision `f14ca4059b788e1f8e57ccafa98d70b0bdfcb558`,
//!     `ares/gb/cpu/io.cpp:11–47,116–145`.
//!
//! 14. Gambatte authors, [Gambatte libretro](https://github.com/libretro/gambatte-libretro/tree/c29be25df4e65241cb91830f138e2ef93a4cbdbd)
//!     at `c29be25df4e65241cb91830f138e2ef93a4cbdbd`,
//!     `libgambatte/src/initstate.cpp:1170–1209`.
//! 15. nitro2k01, [Whichboot v1.1](https://github.com/nitro2k01/whichboot.gb/tree/d565e8b91ef4f54a9cc640e54e3a10f80673e577)
//!     at `d565e8b91ef4f54a9cc640e54e3a10f80673e577`, `README.md:106–252`
//!     and linked model captures, `src/whichboot.asm:70–119,642–745`.
//! 16. drhelius, [CGB boot disassembly](https://gist.github.com/drhelius/6063265/91fa482d71c93a4c5d8bca7f3ceaf209f1885323)
//!     at `91fa482d71c93a4c5d8bca7f3ceaf209f1885323`, `GameBoy Color Boot ROM Disassembly:639–650`
//!     (wave initialization routine; behavior only).
//! 17. alloncm, [MagenTests 0.5.0](https://github.com/alloncm/MagenTests/tree/3f9c090f16e5a721db776febb9ba7d773e1c819c)
//!     at `3f9c090f16e5a721db776febb9ba7d773e1c819c`, `README.md:7–25,61–69`,
//!     `src/key0_lock_after_boot/main.asm:41–60`, `images/hardware_screenshot.jpg`.

use top_sm83::{BusEvent, Kind, Model as Sm83Model};
use top_state::{MemBlock, Pod, StateError, Stateful};
use top_time::GbTimebase;

use crate::boot::BootRole;

/// Fixed capacity of the board's deterministic host-input event queue.
pub const HOST_EVENT_SLOTS: usize = 32;

/// Open-bus decay duration on the external main bus (12 half-T at 8 MHz = 24 Gb ticks).
pub const DATA_BUS_DECAY_TICKS: u64 = 24;

/// Fixed-one readback OR masks for `$FF10–$FF26` (provisional APU register bank
/// until `#788` APU1 replaces it).
pub const APU_READ_OR_MASK: [u8; 23] = [
    0x80, 0x3f, 0x00, 0xff, 0xbf, // FF10..FF14 (NR10..NR14)
    0xff, // FF15 unmapped
    0x3f, 0x00, 0xff, 0xbf, // FF16..FF19 (NR21..NR24)
    0x7f, 0xff, 0x9f, 0xff, 0xbf, // FF1A..FF1E (NR30..NR34)
    0xff, // FF1F unmapped
    0xff, 0x00, 0x00, 0xbf, // FF20..FF23 (NR41..NR44)
    0x00, 0x00, 0x70, // FF24..FF26 (NR50..NR52)
];

/// Frozen Game Boy family silicon/host profile discriminants (ADR-0025 §1).
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
#[repr(u8)]
pub enum GbProfile {
    Dmg0 = 0,
    DmgA = 1,
    DmgB = 2,
    DmgC = 3,
    Mgb = 4,
    Cgb0 = 5,
    CgbA = 6,
    CgbB = 7,
    CgbC = 8,
    CgbD = 9,
    CgbE = 10,
    Agb = 11,
    Sgb = 12,
    Sgb2 = 13,
}

impl GbProfile {
    /// Default DMG silicon revision (ADR-0025 §1).
    pub const DEFAULT_DMG: Self = Self::DmgB;
    /// Default CGB silicon revision (ADR-0025 §1).
    pub const DEFAULT_CGB: Self = Self::CgbE;

    /// Monochrome shared-main-bus silicon (DMG 0/A/B/C, MGB, SGB, SGB2).
    #[must_use]
    pub const fn is_monochrome(self) -> bool {
        matches!(
            self,
            Self::Dmg0 | Self::DmgA | Self::DmgB | Self::DmgC | Self::Mgb | Self::Sgb | Self::Sgb2
        )
    }

    /// Colour split-bus silicon (CGB 0–E and AGB compatibility host).
    #[must_use]
    pub const fn is_color(self) -> bool {
        !self.is_monochrome()
    }

    /// DMG-family silicon exhibiting DMG `STAT`-write and OAM corruption rules.
    #[must_use]
    pub const fn is_dmg_family(self) -> bool {
        self.is_monochrome()
    }

    /// Whether this profile is Game Boy Pocket (`CPU MGB`).
    #[must_use]
    pub const fn is_mgb(self) -> bool {
        matches!(self, Self::Mgb)
    }

    /// Profiles executable in `#782` CORE1 (CGB/AGB land in `#795`, SGB in `#951`).
    #[must_use]
    pub const fn supported_core1(self) -> bool {
        matches!(
            self,
            Self::Dmg0 | Self::DmgA | Self::DmgB | Self::DmgC | Self::Mgb
        )
    }

    /// Profiles executable in standalone `System<Gb>` (SGB/SGB2 require `#951` ICD2 host).
    #[must_use]
    pub const fn supported_standalone(self) -> bool {
        !matches!(self, Self::Sgb | Self::Sgb2)
    }

    /// Corresponding `top-sm83` CPU silicon family.
    #[must_use]
    pub const fn sm83_model(self) -> Sm83Model {
        match self {
            Self::Dmg0 | Self::DmgA | Self::DmgB | Self::DmgC => Sm83Model::Dmg,
            Self::Mgb => Sm83Model::Mgb,
            Self::Sgb => Sm83Model::Sgb,
            Self::Sgb2 => Sm83Model::Sgb2,
            Self::Cgb0 | Self::CgbA | Self::CgbB | Self::CgbC | Self::CgbD | Self::CgbE => {
                Sm83Model::Cgb
            }
            Self::Agb => Sm83Model::Agb,
        }
    }

    /// Default boot-ROM firmware role for this profile (ADR-0025 §1).
    #[must_use]
    pub const fn default_boot_role(self) -> BootRole {
        match self {
            Self::Dmg0 => BootRole::Dmg0,
            Self::DmgA | Self::DmgB | Self::DmgC => BootRole::Dmg,
            Self::Mgb => BootRole::Mgb,
            Self::Cgb0 => BootRole::Cgb0,
            Self::CgbA | Self::CgbB | Self::CgbC | Self::CgbD | Self::CgbE => BootRole::Cgb,
            Self::Agb => BootRole::Agb,
            Self::Sgb => BootRole::Sgb,
            Self::Sgb2 => BootRole::Sgb2,
        }
    }
}

/// Physical volatile memory regions for deterministic power-on seeding (R-SYS §6).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum RamRegion {
    Wram = 1,
    Hram = 2,
    Oam = 3,
    Vram = 4,
    WaveRam = 5,
    ExtraOam = 6,
}

const fn mix64(x: u64) -> u64 {
    let z = x.wrapping_add(0x9e37_79b9_7f4a_7c15);
    let z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    let z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^ (z >> 31)
}

const fn seeded_draw(
    seed: u64,
    profile: GbProfile,
    region: RamRegion,
    offset: u64,
    draw: u8,
) -> u8 {
    // Version tag 1 for the frozen R-SYS §6 power-on byte stream.
    let key = u64::from_be_bytes([b'G', b'B', 1, profile as u8, region as u8, draw, 0, 0]);
    mix64(mix64(mix64(seed) ^ key) ^ offset).to_be_bytes()[0]
}

/// Deterministic power-on memory byte per R-SYS §6 distributions.
///
/// Keyed by `(seed, profile, region, physical_offset, draw)` with zero host
/// randomness or wall-clock input. Aliased CPU addresses share the same physical cell.
#[must_use]
pub fn power_on_byte(seed: u64, profile: GbProfile, region: RamRegion, offset: usize) -> u8 {
    let i = u64::try_from(offset).unwrap_or(u64::MAX);
    let d = |draw| seeded_draw(seed, profile, region, i, draw);
    match region {
        RamRegion::Vram => 0x00,
        RamRegion::ExtraOam => d(0),
        RamRegion::Wram => match profile {
            GbProfile::Dmg0
            | GbProfile::DmgA
            | GbProfile::DmgB
            | GbProfile::DmgC
            | GbProfile::Sgb => {
                if (offset & 0x100) == 0 {
                    d(0) | d(1) // p = 3/4
                } else {
                    d(0) & d(1) // p = 1/4
                }
            }
            GbProfile::Mgb | GbProfile::CgbE | GbProfile::Agb => d(0),
            GbProfile::Sgb2 => 0x55 ^ (d(0) & d(1) & d(2)), // flip each bit with p = 1/8
            GbProfile::Cgb0 | GbProfile::CgbA | GbProfile::CgbB | GbProfile::CgbC => {
                let bit3 = (offset >> 3) & 1;
                let bit11 = (offset >> 11) & 1;
                if bit3 == bit11 {
                    d(0) | d(1) | d(2) | d(3) | d(4) // p = 31/32
                } else {
                    0x00
                }
            }
            GbProfile::CgbD => {
                if (offset & 0x800) == 0 {
                    d(0) | d(1)
                } else {
                    d(0) & d(1)
                }
            }
        },
        RamRegion::Hram => {
            if profile.is_monochrome() {
                if (offset & 1) == 0 {
                    d(0) & d(1) & d(2) // p = 1/8
                } else {
                    d(0) | d(1) | d(2) // p = 7/8
                }
            } else {
                d(0)
            }
        }
        RamRegion::Oam => {
            if profile.is_monochrome() {
                if (offset & 2) == 0 {
                    d(0) | d(1) | d(2) // p = 7/8
                } else {
                    d(0) & d(1) & d(2) // p = 1/8
                }
            } else {
                0x00
            }
        }
        RamRegion::WaveRam => match profile {
            GbProfile::Dmg0
            | GbProfile::DmgA
            | GbProfile::DmgB
            | GbProfile::DmgC
            | GbProfile::Sgb
            | GbProfile::Sgb2 => {
                if (offset & 1) == 0 {
                    d(0) | d(1) | d(2) // p = 7/8
                } else {
                    d(0) & d(1) & d(2) // p = 1/8
                }
            }
            GbProfile::Mgb => {
                if (offset & 1) == 0 {
                    d(0) | d(1) // p = 3/4
                } else {
                    d(0) & d(1) // p = 1/4
                }
            }
            GbProfile::Cgb0
            | GbProfile::CgbA
            | GbProfile::CgbB
            | GbProfile::CgbC
            | GbProfile::CgbD
            | GbProfile::CgbE
            | GbProfile::Agb => 0x00,
        },
    }
}

/// Fill a volatile `MemBlock` with its deterministic power-on distribution.
pub fn seed_mem_block(seed: u64, profile: GbProfile, region: RamRegion, block: &mut MemBlock) {
    for offset in 0..block.len() {
        let byte = power_on_byte(seed, profile, region, offset);
        let written = block.set(offset, byte);
        debug_assert!(written, "seeded offset in bounds");
    }
}

// ---------------------------------------------------------------------------
// Explicit pure bus-ownership predicates (ADR-0025 §3.1, R-PPU §10)
// Reusable by `#786` PPU1 and `#838` guest-fault detectors.
// ---------------------------------------------------------------------------

/// Physical Game Boy bus decoded from `(GbProfile, addr)`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Bus {
    Cartridge,
    Wram,
    Main,
    Vram,
    Oam,
    Internal,
}

/// Active owner of a physical bus at a sampled strobe.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BusOwner {
    Cpu,
    Ppu,
    OamDma,
    VramDma,
    Contended,
}

/// Secondary OAM byte perturbation produced by a conflicting CPU write during OAM DMA.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum OamWriteEffect {
    None,
    Zero,
    AndWithCpu,
    ReplaceWithCpu,
}

/// Pure board arbitration decision for a CPU bus cycle (R-PPU §10).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CpuAccessDecision {
    Grant,
    Hold,
    ReadFf,
    Drop,
    ReadAt(u16),
    WriteAt(u16),
    DmaConflict {
        source_addr: u16,
        oam_effect: OamWriteEffect,
        also_write_at: Option<u16>,
    },
}

/// Pure board arbitration decision for a PPU VRAM/OAM fetch (R-PPU §10).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PpuAccessDecision {
    Grant,
    Constant(u8),
    ReadAt(u16),
}

/// Qualified DMG OAM corruption event derived from a CPU `BusEvent` (R-PPU §§8, 10).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum OamCorruptionEvent {
    None,
    Write(u8),
    Read(u8),
}

/// Immutable board/PPU/DMA snapshot sampled at one bus strobe.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "independent physical bus gate and DMA phase predicates"
)]
pub struct ArbitrationStrobe {
    pub profile: GbProfile,
    pub double_speed: bool,
    pub ppu_mode: u8,
    pub ppu_vram_read_open: bool,
    pub ppu_vram_write_open: bool,
    pub ppu_oam_read_open: bool,
    pub ppu_oam_write_open: bool,
    pub ppu_oam_row: Option<u8>,
    pub oam_dma_transferring: bool,
    pub oam_dma_warmup_oam_write_blocked: bool,
    pub oam_dma_source_bus_addr: u16,
    pub oam_dma_next_source: u16,
    pub vram_dma_holding_cpu: bool,
    pub vram_dma_source_addr: u16,
    pub ppu_fetching_vram: bool,
    pub ppu_fetching_oam: bool,
}

/// Decode the physical bus for `addr` on `profile` (R-PPU §10).
#[must_use]
pub const fn bus_of(profile: GbProfile, addr: u16) -> Bus {
    if addr >= 0xff00 {
        Bus::Internal
    } else if addr >= 0xfe00 {
        Bus::Oam
    } else if matches!(addr, 0x8000..=0x9fff) {
        Bus::Vram
    } else if profile.is_monochrome() {
        Bus::Main
    } else if matches!(addr, 0xc000..=0xfdff) {
        Bus::Wram
    } else {
        Bus::Cartridge
    }
}

/// Whether a granted VRAM DMA burst currently holds the CPU globally.
#[must_use]
pub const fn cpu_held(strobe: &ArbitrationStrobe) -> bool {
    strobe.vram_dma_holding_cpu
}

/// Whether `addr` collides with the active OAM DMA source bus (R-PPU §10).
#[must_use]
pub const fn same_source_bus(strobe: &ArbitrationStrobe, addr: u16) -> bool {
    if !strobe.oam_dma_transferring || strobe.vram_dma_holding_cpu {
        return false;
    }
    let cpu_bus = bus_of(strobe.profile, addr);
    if matches!(cpu_bus, Bus::Oam | Bus::Internal) {
        return false;
    }
    let next = strobe.oam_dma_next_source;
    if addr == next {
        return false;
    }
    if strobe.profile.is_monochrome() {
        if next >= 0xe000 && addr == (next & !0x2000) {
            return false;
        }
        let dma_eff = if next >= 0xe000 { next & !0x2000 } else { next };
        bus_eq(bus_of(strobe.profile, dma_eff), cpu_bus)
    } else {
        let dma_is_vram = matches!(next, 0x8000..=0x9fff);
        if matches!(cpu_bus, Bus::Wram) {
            return !dma_is_vram;
        }
        if next >= 0xe000 && matches!(cpu_bus, Bus::Cartridge) {
            return true;
        }
        bus_eq(bus_of(strobe.profile, next), cpu_bus)
    }
}

/// Active owner of `bus` at `strobe` (ADR-0025 §3.1, R-PPU §10).
#[must_use]
pub const fn owner(strobe: &ArbitrationStrobe, bus: Bus) -> BusOwner {
    if matches!(bus, Bus::Internal) {
        return BusOwner::Cpu;
    }
    let vram_dma_owns_src = strobe.vram_dma_holding_cpu
        && bus_eq(bus_of(strobe.profile, strobe.vram_dma_source_addr), bus);
    let oam_dma_owns_src = strobe.oam_dma_transferring
        && !matches!(bus, Bus::Oam)
        && oam_dma_uses_source_bus(strobe, bus);

    match bus {
        Bus::Oam => {
            if strobe.oam_dma_transferring && strobe.ppu_fetching_oam {
                BusOwner::Contended
            } else if strobe.oam_dma_transferring {
                BusOwner::OamDma
            } else if !strobe.ppu_oam_read_open || !strobe.ppu_oam_write_open {
                BusOwner::Ppu
            } else {
                BusOwner::Cpu
            }
        }
        Bus::Vram => {
            let ppu_vram = strobe.ppu_fetching_vram || !strobe.ppu_vram_read_open;
            if strobe.vram_dma_holding_cpu && ppu_vram {
                BusOwner::Contended
            } else if strobe.vram_dma_holding_cpu {
                BusOwner::VramDma
            } else if oam_dma_owns_src && ppu_vram {
                BusOwner::Contended
            } else if oam_dma_owns_src {
                BusOwner::OamDma
            } else if ppu_vram {
                BusOwner::Ppu
            } else {
                BusOwner::Cpu
            }
        }
        Bus::Cartridge | Bus::Wram | Bus::Main => {
            if vram_dma_owns_src {
                BusOwner::VramDma
            } else if oam_dma_owns_src {
                BusOwner::OamDma
            } else {
                BusOwner::Cpu
            }
        }
        Bus::Internal => BusOwner::Cpu,
    }
}

// These gates are shared by the CPU decoder and the fault observer.
#[must_use]
pub const fn ppu_blocks_vram(strobe: &ArbitrationStrobe, kind: Kind) -> bool {
    if matches!(kind, Kind::Write) {
        !strobe.ppu_vram_write_open
    } else {
        !strobe.ppu_vram_read_open
    }
}

#[must_use]
pub const fn dma_blocks_oam(strobe: &ArbitrationStrobe, kind: Kind) -> bool {
    strobe.oam_dma_transferring
        || (matches!(kind, Kind::Write) && strobe.oam_dma_warmup_oam_write_blocked)
}

/// Pure CPU access arbitration decision at `strobe` (ADR-0025 §3.1, R-PPU §10).
#[must_use]
pub const fn cpu_access(strobe: &ArbitrationStrobe, kind: Kind, addr: u16) -> CpuAccessDecision {
    if strobe.vram_dma_holding_cpu {
        return CpuAccessDecision::Hold;
    }
    let is_write = matches!(kind, Kind::Write);
    let bus = bus_of(strobe.profile, addr);
    match bus {
        Bus::Internal => CpuAccessDecision::Grant,
        Bus::Oam => {
            if is_write {
                if dma_blocks_oam(strobe, kind) || !strobe.ppu_oam_write_open {
                    CpuAccessDecision::Drop
                } else {
                    CpuAccessDecision::Grant
                }
            } else if dma_blocks_oam(strobe, kind) || !strobe.ppu_oam_read_open {
                CpuAccessDecision::ReadFf
            } else {
                CpuAccessDecision::Grant
            }
        }
        Bus::Vram => {
            if ppu_blocks_vram(strobe, kind) {
                return if is_write {
                    CpuAccessDecision::Drop
                } else {
                    CpuAccessDecision::ReadFf
                };
            }
            if same_source_bus(strobe, addr) {
                resolve_oam_dma_conflict(strobe, is_write, addr)
            } else {
                CpuAccessDecision::Grant
            }
        }
        Bus::Cartridge | Bus::Wram | Bus::Main => {
            if same_source_bus(strobe, addr) {
                resolve_oam_dma_conflict(strobe, is_write, addr)
            } else {
                CpuAccessDecision::Grant
            }
        }
    }
}

/// Pure PPU access arbitration decision for VRAM/OAM fetches (R-PPU §10).
#[must_use]
pub const fn ppu_access(strobe: &ArbitrationStrobe, bus: Bus, addr: u16) -> PpuAccessDecision {
    match bus {
        Bus::Vram => {
            if strobe.vram_dma_holding_cpu {
                PpuAccessDecision::Constant(0x00)
            } else if strobe.oam_dma_transferring
                && matches!(strobe.oam_dma_source_bus_addr, 0x8000..=0x9fff)
            {
                let low13 = if strobe.profile.is_monochrome() {
                    (addr | strobe.oam_dma_source_bus_addr) & 0x1fff
                } else {
                    (addr & strobe.oam_dma_source_bus_addr) & 0x1fff
                };
                PpuAccessDecision::ReadAt(0x8000 | low13)
            } else {
                PpuAccessDecision::Grant
            }
        }
        Bus::Oam => {
            if strobe.oam_dma_transferring {
                PpuAccessDecision::Constant(0xff)
            } else {
                PpuAccessDecision::Grant
            }
        }
        _ => PpuAccessDecision::Grant,
    }
}

/// Pure DMG OAM corruption classifier for a CPU `BusEvent` (R-PPU §§8, 10).
#[must_use]
pub const fn oam_corruption(strobe: &ArbitrationStrobe, event: BusEvent) -> OamCorruptionEvent {
    if !strobe.profile.is_dmg_family()
        || strobe.oam_dma_transferring
        || !matches!(event.addr, 0xfe00..=0xfeff)
    {
        return OamCorruptionEvent::None;
    }
    let Some(row) = strobe.ppu_oam_row else {
        return OamCorruptionEvent::None;
    };
    match event.kind {
        Kind::Write | Kind::Internal => OamCorruptionEvent::Write(row),
        Kind::Read | Kind::Fetch => OamCorruptionEvent::Read(row),
    }
}

const fn bus_eq(a: Bus, b: Bus) -> bool {
    a as u8 == b as u8
}

const fn oam_dma_uses_source_bus(strobe: &ArbitrationStrobe, bus: Bus) -> bool {
    let next = strobe.oam_dma_next_source;
    if strobe.profile.is_monochrome() {
        let eff = if next >= 0xe000 { next & !0x2000 } else { next };
        bus_eq(bus_of(strobe.profile, eff), bus)
    } else if next >= 0xe000 {
        matches!(bus, Bus::Cartridge | Bus::Wram)
    } else if matches!(bus, Bus::Wram) {
        !matches!(next, 0x8000..=0x9fff)
    } else {
        bus_eq(bus_of(strobe.profile, next), bus)
    }
}

const fn resolve_oam_dma_conflict(
    strobe: &ArbitrationStrobe,
    is_write: bool,
    addr: u16,
) -> CpuAccessDecision {
    let cpu_bus = bus_of(strobe.profile, addr);
    if strobe.profile.is_color() {
        if strobe.oam_dma_next_source >= 0xe000 && matches!(cpu_bus, Bus::Cartridge) {
            return if is_write {
                CpuAccessDecision::Drop
            } else {
                CpuAccessDecision::ReadFf
            };
        }
        if matches!(cpu_bus, Bus::Wram) && !matches!(strobe.oam_dma_next_source, 0xc000..=0xdfff) {
            let alias =
                0xc000 | (strobe.oam_dma_next_source.wrapping_sub(1) & 0x1000) | (addr & 0x0fff);
            return if is_write {
                CpuAccessDecision::WriteAt(alias)
            } else {
                CpuAccessDecision::ReadAt(alias)
            };
        }
    }

    let src = strobe.oam_dma_source_bus_addr;
    if !is_write {
        return CpuAccessDecision::ReadAt(src);
    }

    if strobe.profile.is_monochrome() {
        if src < 0xa000 {
            CpuAccessDecision::WriteAt(src)
        } else {
            CpuAccessDecision::DmaConflict {
                source_addr: src,
                oam_effect: OamWriteEffect::AndWithCpu,
                also_write_at: None,
            }
        }
    } else if src < 0xa000 {
        let also_write_at = if matches!(strobe.profile, GbProfile::CgbE | GbProfile::Agb) {
            Some(src)
        } else {
            None
        };
        CpuAccessDecision::DmaConflict {
            source_addr: src,
            oam_effect: OamWriteEffect::Zero,
            also_write_at,
        }
    } else {
        let oam_effect = match strobe.profile {
            GbProfile::CgbB => OamWriteEffect::AndWithCpu,
            GbProfile::Cgb0 | GbProfile::CgbA | GbProfile::Agb => OamWriteEffect::ReplaceWithCpu,
            _ => OamWriteEffect::None,
        };
        CpuAccessDecision::DmaConflict {
            source_addr: src,
            oam_effect,
            also_write_at: None,
        }
    }
}

// ---------------------------------------------------------------------------
// OAM DMA and CGB VRAM DMA (GDMA / HDMA) engines (`GBDM` v2)
// ---------------------------------------------------------------------------

/// Execution phase of a CGB VRAM DMA (`$FF51–$FF55`) burst (R-PPU §9).
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
#[repr(u8)]
pub enum VramDmaPhase {
    Idle = 0,
    /// Burst requested; will seize the CPU at the next M-cycle boundary.
    PendingStart = 1,
    /// Two-dot (8-tick) lead-in holding the CPU before the first payload byte.
    LeadIn = 2,
    /// Active payload transfer at one byte per two dots (8 Gb ticks).
    Payload = 3,
    /// Two-dot (8-tick) normal-speed tail holding the CPU before release.
    Tail = 4,
}

/// Deterministic CGB General-Purpose and `HBlank` VRAM DMA engine state (`$FF51–$FF55`).
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "independent HDMA/GDMA arming, HALT and line latches"
)]
pub struct GbVramDmaState {
    /// 16-bit source address counter (low nibble cleared on `HDMA2` write).
    #[id(1)]
    pub src: u16,
    /// 16-bit destination counter (low nibble cleared on `HDMA4` write; low 13 bits address VRAM).
    #[id(2)]
    pub dst: u16,
    /// Low 7 bits reported by `$FF55` (`remaining_blocks - 1`, `$7F` when done, or cancel value).
    #[id(3)]
    pub reg_ff55_low: u8,
    /// Total remaining 16-byte blocks (`0..=128`).
    #[id(4)]
    pub blocks_remaining: u16,
    /// Remaining 16-byte blocks in the current burst (`0..=128`).
    #[id(5)]
    pub burst_blocks_left: u16,
    /// Bytes transferred so far within the current 16-byte block (`0..16`).
    #[id(6)]
    pub byte_in_block: u8,
    /// True while `HBlank` DMA is armed across scanlines.
    #[id(7)]
    pub hdma_armed: bool,
    /// True while a continuous GDMA burst is pending or active.
    #[id(8)]
    pub gdma_mode: bool,
    /// Current burst execution phase.
    #[id(9)]
    pub phase: VramDmaPhase,
    /// Destination VRAM bank (`VBK.0`) sampled when the current burst started (R-PPU §9).
    #[id(10)]
    pub latched_vbk: u8,
    /// Scheduled `DomainId::Gb` tick for the next burst step (`u64::MAX` when not holding CPU).
    #[id(11)]
    pub next_tick_at: u64,
    /// Whether the CPU entered `HALT` while PPU was already in eligible mode-0 `HBlank` (R-PPU §9).
    #[id(12)]
    pub halt_entered_in_mode0: bool,
    /// Whether an HDMA block has already been granted on the current visible scanline.
    #[id(13)]
    pub hblank_used_on_line: bool,
}

impl GbVramDmaState {
    /// Idle power-on VRAM DMA state (`$FF55` reads `$FF`).
    #[must_use]
    pub const fn cold() -> Self {
        Self {
            src: 0,
            dst: 0,
            reg_ff55_low: 0x7f,
            blocks_remaining: 0,
            burst_blocks_left: 0,
            byte_in_block: 0,
            hdma_armed: false,
            gdma_mode: false,
            phase: VramDmaPhase::Idle,
            latched_vbk: 0,
            next_tick_at: u64::MAX,
            halt_entered_in_mode0: false,
            hblank_used_on_line: false,
        }
    }

    /// True while a GDMA or HDMA burst is actively holding the CPU across lead-in/payload/tail.
    #[must_use]
    pub const fn holding_cpu(&self) -> bool {
        matches!(
            self.phase,
            VramDmaPhase::LeadIn | VramDmaPhase::Payload | VramDmaPhase::Tail
        )
    }

    /// True while HDMA is armed or any VRAM DMA burst is pending/running.
    #[must_use]
    pub const fn is_active(&self) -> bool {
        self.hdma_armed || self.gdma_mode || !matches!(self.phase, VramDmaPhase::Idle)
    }

    /// Read `$FF55` (`HDMA5`): bit 7 = `0` while armed/running, `1` when idle; bits 6:0 = remaining - 1.
    #[must_use]
    pub const fn read_ff55(&self) -> u8 {
        let inactive = if self.is_active() { 0x00 } else { 0x80 };
        inactive | (self.reg_ff55_low & 0x7f)
    }

    /// Write `$FF51` (`HDMA1`). High writes of `$E*` are treated like `$F*` per R-PPU §9.
    #[allow(clippy::cast_lossless, reason = "const fn integer widening")]
    pub const fn write_hdma1(&mut self, value: u8) {
        let hi = if (value & 0xf0) == 0xe0 {
            value | 0x10
        } else {
            value
        };
        self.src = ((hi as u16) << 8) | (self.src & 0x00f0);
    }

    /// Write `$FF52` (`HDMA2`), aligning source down to 16 bytes.
    #[allow(clippy::cast_lossless, reason = "const fn integer widening")]
    pub const fn write_hdma2(&mut self, value: u8) {
        self.src = (self.src & 0xff00) | ((value & 0xf0) as u16);
    }

    /// Write `$FF53` (`HDMA3`), preserving upper counter bits for 16-bit wrap detection (R-PPU §9).
    #[allow(clippy::cast_lossless, reason = "const fn integer widening")]
    pub const fn write_hdma3(&mut self, value: u8) {
        self.dst = ((value as u16) << 8) | (self.dst & 0x00f0);
    }

    /// Write `$FF54` (`HDMA4`), aligning destination down to 16 bytes.
    #[allow(clippy::cast_lossless, reason = "const fn integer widening")]
    pub const fn write_hdma4(&mut self, value: u8) {
        self.dst = (self.dst & 0xff00) | ((value & 0xf0) as u16);
    }

    /// Write `$FF55` (`HDMA5`): start GDMA, arm/reload HDMA, or cancel armed HDMA (R-PPU §9).
    pub fn write_hdma5(&mut self, value: u8, lcd_enabled: bool, in_hdma_hblank: bool) {
        let hblank_mode = (value & 0x80) != 0;
        let count_m1 = value & 0x7f;
        let blocks = u16::from(count_m1) + 1;

        if self.hdma_armed && !hblank_mode {
            // Cancel armed HDMA without starting GDMA; retain written low 7 bits (R-PPU §9).
            self.hdma_armed = false;
            self.gdma_mode = false;
            self.blocks_remaining = 0;
            self.burst_blocks_left = 0;
            self.byte_in_block = 0;
            self.reg_ff55_low = count_m1;
            if matches!(self.phase, VramDmaPhase::PendingStart) {
                self.phase = VramDmaPhase::Idle;
            }
            return;
        }

        if hblank_mode {
            // Arm or reload HBlank DMA; grant an immediate block if LCD is off or already in HBlank.
            self.gdma_mode = false;
            self.hdma_armed = true;
            self.blocks_remaining = blocks;
            self.reg_ff55_low = count_m1;
            if !lcd_enabled || in_hdma_hblank {
                self.burst_blocks_left = 1;
                self.byte_in_block = 0;
                self.phase = VramDmaPhase::PendingStart;
                if in_hdma_hblank {
                    self.hblank_used_on_line = true;
                }
            }
        } else {
            // Start continuous GDMA burst of `blocks` 16-byte blocks.
            self.hdma_armed = false;
            self.gdma_mode = true;
            self.blocks_remaining = blocks;
            self.burst_blocks_left = blocks;
            self.byte_in_block = 0;
            self.reg_ff55_low = count_m1;
            self.phase = VramDmaPhase::PendingStart;
        }
    }

    /// Queue a single 16-byte HDMA block burst (from `HBlank` edge, LCD-off, or HALT wake).
    pub const fn request_hblank_block(&mut self) {
        if self.hdma_armed && matches!(self.phase, VramDmaPhase::Idle) && self.blocks_remaining > 0
        {
            self.burst_blocks_left = 1;
            self.byte_in_block = 0;
            self.phase = VramDmaPhase::PendingStart;
        }
    }

    /// Begin the queued burst at CPU boundary `at`, latching `vbk` and scheduling the 2-dot lead-in.
    pub const fn begin_burst(&mut self, at: u64, vbk: u8) {
        self.latched_vbk = vbk & 1;
        self.phase = VramDmaPhase::LeadIn;
        self.next_tick_at = at.saturating_add(GbTimebase::DOT * 2);
    }

    /// Advance source and destination counters after transferring one byte.
    ///
    /// Ends the transfer immediately on 16-bit destination counter wrap (`$FFFF -> $0000`).
    /// Returns `true` when no further bytes remain in the current burst.
    pub fn advance_byte(&mut self) -> bool {
        self.src = self.src.wrapping_add(1);
        let (next_dst, wrapped) = self.dst.overflowing_add(1);
        self.dst = next_dst;
        self.byte_in_block += 1;

        if wrapped {
            self.byte_in_block = 0;
            self.blocks_remaining = 0;
            self.burst_blocks_left = 0;
            self.hdma_armed = false;
            self.gdma_mode = false;
            self.reg_ff55_low = 0x7f;
            return true;
        }

        if self.byte_in_block >= 16 {
            self.byte_in_block = 0;
            self.blocks_remaining = self.blocks_remaining.saturating_sub(1);
            self.burst_blocks_left = self.burst_blocks_left.saturating_sub(1);
            if self.blocks_remaining == 0 {
                self.hdma_armed = false;
                self.gdma_mode = false;
                self.reg_ff55_low = 0x7f;
            } else {
                self.reg_ff55_low = u8::try_from(self.blocks_remaining - 1).unwrap_or(0);
            }
            return self.burst_blocks_left == 0;
        }
        false
    }

    /// Validate all VRAM DMA invariants for savestate restore.
    #[must_use]
    pub const fn valid(&self) -> bool {
        if self.reg_ff55_low > 0x7f
            || self.blocks_remaining > 128
            || self.burst_blocks_left > self.blocks_remaining
            || self.byte_in_block >= 16
            || self.latched_vbk > 1
            || (self.hdma_armed && self.gdma_mode)
            || (self.hdma_armed && self.blocks_remaining == 0)
        {
            return false;
        }
        if self.holding_cpu() {
            self.next_tick_at < GbTimebase::HORIZON
        } else if matches!(self.phase, VramDmaPhase::Idle) {
            self.next_tick_at == u64::MAX
                && self.burst_blocks_left == 0
                && self.byte_in_block == 0
                && !self.gdma_mode
        } else {
            self.next_tick_at == u64::MAX && self.burst_blocks_left > 0
        }
    }
}

/// Deterministic OAM DMA (`$FF46`) and CGB VRAM DMA (`$FF51–$FF55`) state (chunk `GBDM` v2).
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub struct GbDmaState {
    /// Last page written to `$FF46` (readable back from `$FF46`).
    #[id(1)]
    pub reg_ff46: u8,
    /// Active transfer's source high byte (`page << 8`).
    #[id(2)]
    pub active_page: u8,
    /// True during the 160 active transfer M-cycles (M2..=M161).
    #[id(3)]
    pub transferring: bool,
    /// Byte index (`0..160`) being copied in the current transfer M-cycle.
    #[id(4)]
    pub byte_index: u8,
    /// Whether step 1 already copied `byte_index` for the current M-cycle.
    #[id(5)]
    pub byte_copied_in_slot: bool,
    /// Staged source page from a recent `$FF46` write awaiting M2 handover.
    #[id(6)]
    pub pending_page: Option<u8>,
    /// Remaining M-cycle boundaries before `pending_page` takes over (`2` in M0, `1` in M1).
    #[id(7)]
    pub pending_delay: u8,
    /// Effective source address driven by DMA in the current byte slot.
    #[id(8)]
    pub last_driven_source: u16,
    /// Next DMA source address (`raw_source + 1`) used by conflict/alias predicates.
    #[id(9)]
    pub next_source: u16,
    /// CGB General-Purpose and `HBlank` VRAM DMA engine (`$FF51–$FF55`).
    #[id(10)]
    pub vram: GbVramDmaState,
}

impl GbDmaState {
    /// Cold power-on / handover DMA state (`$FF` monochrome, `$00` colour, idle).
    #[must_use]
    pub const fn cold(profile: GbProfile) -> Self {
        let reg = if profile.is_monochrome() { 0xff } else { 0x00 };
        Self {
            reg_ff46: reg,
            active_page: 0,
            transferring: false,
            byte_index: 0,
            byte_copied_in_slot: false,
            pending_page: None,
            pending_delay: 0,
            last_driven_source: 0,
            next_source: 0,
            vram: GbVramDmaState::cold(),
        }
    }

    /// Advance a concurrent OAM DMA slot during a VRAM DMA byte transfer (R-PPU §10).
    /// Returns the OAM byte index to overwrite with the competing VRAM-DMA byte, if active.
    pub const fn advance_during_vram_dma(&mut self) -> Option<u8> {
        if !self.transferring {
            return None;
        }
        let idx = self.byte_index;
        self.byte_copied_in_slot = false;
        if self.byte_index >= 159 {
            self.transferring = false;
            self.byte_index = 0;
        } else {
            self.byte_index += 1;
        }
        Some(idx)
    }

    /// Read `$FF46` (`DMA`).
    #[must_use]
    pub const fn read_ff46(&self) -> u8 {
        self.reg_ff46
    }

    /// Write `$FF46` (`DMA`): stages a new transfer taking over at M2 (preserving
    /// any active transfer during M0 and M1).
    pub const fn write_ff46(&mut self, page: u8) {
        self.reg_ff46 = page;
        self.pending_page = Some(page);
        self.pending_delay = 2;
    }

    /// True during M1 warm-up of a fresh DMA when OAM writes are denied while OAM reads remain open.
    #[must_use]
    pub const fn warmup_oam_write_blocked(&self) -> bool {
        self.pending_delay == 1 && !self.transferring
    }

    /// Resolve the physical source address for `(page, index)`.
    /// Monochrome mirrors `$E000–$FFFF` down by `$2000`; colour returns `None` (`$FF` fill).
    #[must_use]
    pub fn effective_source_addr(profile: GbProfile, page: u8, index: u8) -> Option<u16> {
        let raw = (u16::from(page) << 8) | u16::from(index);
        if raw >= 0xe000 {
            if profile.is_monochrome() {
                Some(raw & !0x2000)
            } else {
                None
            }
        } else {
            Some(raw)
        }
    }

    /// Step 1 of an active transfer M-cycle: latch source addresses and return
    /// `(effective_source_addr, oam_dest_index)` for the byte copy.
    pub fn begin_slot_copy(&mut self, profile: GbProfile) -> Option<(Option<u16>, u8)> {
        if !self.transferring || self.byte_copied_in_slot {
            return None;
        }
        let raw = (u16::from(self.active_page) << 8) | u16::from(self.byte_index);
        let eff = Self::effective_source_addr(profile, self.active_page, self.byte_index);
        self.last_driven_source = eff.unwrap_or(raw);
        self.next_source = raw.wrapping_add(1);
        self.byte_copied_in_slot = true;
        Some((eff, self.byte_index))
    }

    /// Release the half-open slot at M-cycle end and advance pending start/restart delay.
    ///
    /// Pauses active byte transfer during `HALT`/`STOP` per R-SYS §7 and R-PPU §9.
    pub fn end_m_cycle(&mut self, cpu_dormant: bool) {
        if cpu_dormant {
            return;
        }
        if self.transferring && self.byte_copied_in_slot {
            self.byte_copied_in_slot = false;
            if self.byte_index >= 159 {
                self.transferring = false;
                self.byte_index = 0;
            } else {
                self.byte_index += 1;
            }
        }
        if self.pending_delay > 0 {
            self.pending_delay -= 1;
            if self.pending_delay == 0 {
                if let Some(page) = self.pending_page.take() {
                    self.active_page = page;
                    self.transferring = true;
                    self.byte_index = 0;
                    self.byte_copied_in_slot = false;
                    self.last_driven_source = u16::from(page) << 8;
                    self.next_source = self.last_driven_source;
                }
            }
        }
    }
}

impl Stateful for GbDmaState {
    type Scalars = GbDmaState;
    type Config = ();
    const CHUNK: [u8; 4] = *b"GBDM";
    const VERSION: u16 = 2;

    fn config(&self) -> &() {
        &()
    }

    fn save_scalars(&self, out: &mut Self) {
        *out = *self;
    }

    fn load_scalars(&mut self, src: &Self) {
        *self = *src;
    }

    fn blocks<F: FnMut(&MemBlock)>(&self, _f: F) {}
    fn blocks_mut<F: FnMut(&mut MemBlock)>(&mut self, _f: F) {}

    fn validate(s: &Self, (): &()) -> Result<(), StateError> {
        let pending_ok = match s.pending_page {
            Some(_) => matches!(s.pending_delay, 1 | 2),
            None => s.pending_delay == 0,
        };
        if s.byte_index >= 160
            || (!s.transferring && (s.byte_index != 0 || s.byte_copied_in_slot))
            || !pending_ok
            || !s.vram.valid()
        {
            return Err(StateError::InvalidScalar);
        }
        Ok(())
    }
}

// ---------------------------------------------------------------------------
// Frame-cut detector and board scalars (`GBBD` v1)
// ---------------------------------------------------------------------------

/// Reason a bounded Game Boy logical frame ended (ADR-0025 §4).
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Pod)]
#[repr(u8)]
pub enum GbCutReason {
    /// Physical entry to line 144 with the LCD running (normal drawn picture).
    #[default]
    RealVBlank = 0,
    /// Physical entry to line 144 on the suppressed first frame after LCD-on (`LcdBlanked`).
    RealVBlankSuppressed = 1,
    /// Synthetic blank cut at `off_at + k * 280_896` while the LCD is disabled.
    SyntheticBlank = 2,
    /// Hard `F + 280_896` ceiling reached before any real or synthetic cut.
    Ceiling = 3,
}

impl GbCutReason {
    #[must_use]
    pub const fn is_real(self) -> bool {
        matches!(self, Self::RealVBlank | Self::RealVBlankSuppressed)
    }
}

/// Recorded metadata of the most recently recognized logical frame boundary.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Pod)]
pub struct GbFrameBoundary {
    #[id(1)]
    pub at: u64,
    #[id(2)]
    pub sequence: u64,
    #[id(3)]
    pub reason: GbCutReason,
    #[id(4)]
    pub blanked: bool,
    #[id(5)]
    pub aligned: bool,
}

/// Kind of queued host input event stamped on `DomainId::Gb`.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
#[repr(u8)]
pub enum GbHostInputKind {
    Vacant = 0,
    Buttons = 1,
    Reset = 2,
}

/// One slot in the deterministic board host-input queue.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub struct GbHostEvent {
    #[id(1)]
    pub at: Option<u64>,
    #[id(2)]
    pub kind: GbHostInputKind,
    #[id(3)]
    pub value: u8,
}

impl GbHostEvent {
    pub const VACANT: Self = Self {
        at: None,
        kind: GbHostInputKind::Vacant,
        value: 0,
    };
}

/// Board-owned scalars serialized under chunk `GBBD` v2 (ADR-0025 §6).
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "independent hardware board control and IR latches"
)]
pub struct GbBoardState {
    /// Interrupt request latch (`$FF0F`, low five bits; upper three read as ones).
    #[id(1)]
    pub if_reg: u8,
    /// Interrupt enable register (`$FFFF`, all eight bits R/W).
    #[id(2)]
    pub ie_reg: u8,
    /// Boot ROM overlay enabled latch (`$FF50` bit 0 clears once until reset).
    #[id(3)]
    pub boot_overlay: bool,
    /// CGB double-speed active flag (`KEY1.7`; always false on DMG/MGB).
    #[id(4)]
    pub double_speed: bool,
    /// CGB speed-switch armed flag (`KEY1.0`; always false on DMG/MGB).
    #[id(5)]
    pub key1_arm: bool,
    /// Main external bus capacitor latch for open-bus reads.
    #[id(6)]
    pub data_bus: u8,
    /// Tick at which `data_bus` decays to `$FF` (`u64::MAX` when already decayed).
    #[id(7)]
    pub data_bus_decay_at: u64,
    /// Next M-cycle boundary for CPU grant or HALT polling.
    #[id(8)]
    pub cpu_next_at: u64,
    /// Mid-cycle HALT sample edge on DMG/MGB (`u64::MAX` when none pending).
    #[id(9)]
    pub halt_sample_at: u64,
    /// Next CPU T-cycle divider tick.
    #[id(10)]
    pub next_div_tick_at: u64,
    /// Next base T-cycle joypad settling tick (`u64::MAX` when idle).
    #[id(11)]
    pub joypad_settle_at: u64,
    /// Accumulated `DIV-APU` falling edges (seam for `#788` APU1).
    #[id(12)]
    pub div_apu_edges: u64,
    /// Accepted start cut `F` of the current logical frame (ADR-0025 §4).
    #[id(13)]
    pub frame_start: u64,
    /// Hard deadline `D = F + 280_896` for the current logical frame.
    #[id(14)]
    pub frame_deadline: u64,
    /// Timestamp of the last effective LCD-off strobe for synthetic blank cuts.
    #[id(15)]
    pub lcd_off_at: Option<u64>,
    /// Most recent recognized frame boundary (prevents duplicate cuts at `at`).
    #[id(16)]
    pub last_boundary: Option<GbFrameBoundary>,
    /// Provisional `$FF10–$FF26` APU register latches until `#788` APU1.
    #[id(17)]
    pub apu_regs: [u8; 23],
    /// Provisional `$FF30–$FF3F` wave RAM bytes until `#788` APU1.
    #[id(18)]
    pub wave_ram: [u8; 16],
    /// Queued host inputs sorted in ascending timestamp and admission order.
    #[id(19)]
    pub events: [GbHostEvent; HOST_EVENT_SLOTS],
    /// CGB WRAM bank select (`$FF70` low 3 bits; 0 maps to bank 1).
    #[id(20)]
    pub svbk: u8,
    /// CGB infrared port latch (`$FF56`, bits 7:6 enable, bit 0 LED).
    #[id(21)]
    pub rp_reg: u8,
    /// Effective external IR light level at receiver (unconnected `false` standalone; seam for `#818`).
    #[id(22)]
    pub ir_rx_light: bool,
    /// Undocumented CGB scratch register `$FF72`.
    #[id(23)]
    pub ff72: u8,
    /// Undocumented CGB scratch register `$FF73`.
    #[id(24)]
    pub ff73: u8,
    /// Undocumented CGB scratch register `$FF74` (readable in native CGB mode only).
    #[id(25)]
    pub ff74: u8,
    /// Undocumented CGB scratch register `$FF75` (bits 6:4 only).
    #[id(26)]
    pub ff75: u8,
    /// CGB-0 through CGB-D prohibited `$FEA0–$FEFF` extra RAM backing cells (R-SYS §1).
    #[id(27)]
    pub extra_oam: [u8; 48],
    /// Resume tick for an in-progress CGB speed-switch pause (`0` when idle).
    #[id(28)]
    pub speed_switch_until: u64,
}

impl GbBoardState {
    /// Initial board scalars for cold boot (`boot_overlay = true`, LCD off at `0`).
    #[must_use]
    pub fn cold(seed: u64, profile: GbProfile) -> Self {
        let mut wave_ram = [0u8; 16];
        for (i, slot) in wave_ram.iter_mut().enumerate() {
            *slot = power_on_byte(seed, profile, RamRegion::WaveRam, i);
        }
        let mut extra_oam = [0u8; 48];
        if matches!(
            profile,
            GbProfile::Cgb0 | GbProfile::CgbA | GbProfile::CgbB | GbProfile::CgbC | GbProfile::CgbD
        ) {
            for (i, slot) in extra_oam.iter_mut().enumerate() {
                *slot = power_on_byte(seed, profile, RamRegion::ExtraOam, i);
            }
        }
        Self {
            if_reg: 0x00,
            ie_reg: 0x00,
            boot_overlay: true,
            double_speed: false,
            key1_arm: false,
            data_bus: 0xff,
            data_bus_decay_at: u64::MAX,
            cpu_next_at: 0,
            halt_sample_at: u64::MAX,
            next_div_tick_at: 0,
            joypad_settle_at: u64::MAX,
            div_apu_edges: 0,
            frame_start: 0,
            frame_deadline: GbTimebase::FIELD,
            lcd_off_at: Some(0),
            last_boundary: None,
            apu_regs: [0; 23],
            wave_ram,
            events: [GbHostEvent::VACANT; HOST_EVENT_SLOTS],
            svbk: 0,
            rp_reg: 0,
            ir_rx_light: false,
            ff72: 0,
            ff73: 0,
            ff74: 0,
            ff75: 0,
            extra_oam,
            speed_switch_until: 0,
        }
    }

    /// Initial board scalars for deterministic post-boot handover at tick `0`.
    #[allow(
        clippy::similar_names,
        reason = "hardware register names IF (if_reg) and IE (ie_reg)"
    )]
    #[must_use]
    pub fn handover(
        seed: u64,
        profile: GbProfile,
        if_reg: u8,
        ie_reg: u8,
        apu_regs: [u8; 23],
    ) -> Self {
        let mut state = Self::cold(seed, profile);
        state.if_reg = if_reg & 0x1f;
        state.ie_reg = ie_reg;
        state.boot_overlay = false;
        state.lcd_off_at = None;
        state.apu_regs = apu_regs;
        state
    }

    /// CPU T-cycle length in `DomainId::Gb` ticks (4 normal, 2 double).
    #[must_use]
    pub const fn cpu_t_ticks(&self) -> u64 {
        if self.double_speed {
            GbTimebase::DOUBLE_T_CYCLE
        } else {
            GbTimebase::T_CYCLE
        }
    }

    /// CPU M-cycle length in `DomainId::Gb` ticks (16 normal, 8 double).
    #[must_use]
    pub const fn cpu_m_ticks(&self) -> u64 {
        self.cpu_t_ticks() * 4
    }

    /// Read `$FF0F` (`IF`, upper three bits forced high).
    #[must_use]
    pub const fn read_if(&self) -> u8 {
        0xe0 | (self.if_reg & 0x1f)
    }

    /// Read `$FF50` (`BOOT`, bits 7:1 forced high, bit 0 reflects overlay disabled).
    #[must_use]
    pub const fn read_ff50(&self) -> u8 {
        if self.boot_overlay { 0xfe } else { 0xff }
    }

    /// Effective high-WRAM bank (`1..=7`) for `$D000–$DFFF` and echo `$F000–$FDFF` (R-SYS §3).
    #[must_use]
    pub const fn effective_wram_bank(&self) -> u8 {
        let bank = self.svbk & 0x07;
        if bank == 0 { 1 } else { bank }
    }

    /// Read `$FF4D` (`KEY1`/`SPD`): native CGB returns `(speed << 7) | $7E | arm`, else `$FF`.
    #[must_use]
    pub const fn read_key1(&self, profile: GbProfile, native_cgb: bool) -> u8 {
        if !profile.is_color() || !native_cgb {
            return 0xff;
        }
        let speed_bit = if self.double_speed { 0x80 } else { 0x00 };
        let arm_bit = if self.key1_arm { 0x01 } else { 0x00 };
        speed_bit | 0x7e | arm_bit
    }

    /// Write `$FF4D` (`KEY1`/`SPD`): native CGB sets bit 0 speed-switch arm latch.
    pub const fn write_key1(&mut self, profile: GbProfile, native_cgb: bool, value: u8) {
        if profile.is_color() && native_cgb {
            self.key1_arm = (value & 0x01) != 0;
        }
    }

    /// Read `$FF70` (`SVBK`/`WBK`): native CGB returns `$F8 | svbk`, else `$FF`.
    #[must_use]
    pub const fn read_svbk(&self, profile: GbProfile, native_cgb: bool) -> u8 {
        if profile.is_color() && native_cgb {
            0xf8 | (self.svbk & 0x07)
        } else {
            0xff
        }
    }

    /// Write `$FF70` (`SVBK`/`WBK`): writable in native CGB mode or on colour silicon during boot.
    pub const fn write_svbk(&mut self, profile: GbProfile, native_cgb: bool, value: u8) {
        if profile.is_color() && (native_cgb || self.boot_overlay) {
            self.svbk = value & 0x07;
        }
    }

    /// Read `$FF56` (`RP` infrared port): native CGB returns `(latch & $C1) | $2E` with
    /// bit 4 high except on `CgbE` and bit 1 low only on CGB with bits 7:6 set and light present.
    #[must_use]
    pub const fn read_rp(&self, profile: GbProfile, native_cgb: bool) -> u8 {
        if !profile.is_color() || !native_cgb {
            return 0xff;
        }
        let mut val = (self.rp_reg & 0xc1) | 0x2e;
        if !matches!(profile, GbProfile::CgbE) {
            val |= 0x10;
        }
        if !matches!(profile, GbProfile::Agb) && (self.rp_reg & 0xc0) == 0xc0 && self.ir_rx_light {
            val &= !0x02;
        }
        val
    }

    /// Write `$FF56` (`RP` infrared port): colour silicon latches bits 7:6 and bit 0.
    pub const fn write_rp(&mut self, profile: GbProfile, value: u8) {
        if profile.is_color() {
            self.rp_reg = value & 0xc1;
        }
    }

    /// Read unblocked prohibited range `$FEA0–$FEFF` per revision rules (R-SYS §1).
    #[must_use]
    pub fn read_extra_oam(&self, profile: GbProfile, addr: u16) -> u8 {
        let low = addr.to_le_bytes()[0];
        match profile {
            GbProfile::Cgb0 | GbProfile::CgbA | GbProfile::CgbB | GbProfile::CgbC => {
                let masked = low & !0x18;
                let idx = usize::from(((masked.saturating_sub(0xa0)) >> 5) * 8 + (masked & 7));
                self.extra_oam.as_slice().get(idx).copied().unwrap_or(0x00)
            }
            GbProfile::CgbD => {
                let idx = if low < 0xc0 {
                    usize::from(low.saturating_sub(0xa0))
                } else {
                    32 + usize::from(low & 0x0f)
                };
                self.extra_oam.as_slice().get(idx).copied().unwrap_or(0x00)
            }
            GbProfile::CgbE | GbProfile::Agb => {
                let hi = low & 0xf0;
                hi | (hi >> 4)
            }
            _ => 0x00,
        }
    }

    /// Write unblocked prohibited range `$FEA0–$FEFF` per revision rules (R-SYS §1).
    pub fn write_extra_oam(&mut self, profile: GbProfile, addr: u16, value: u8) {
        let low = addr.to_le_bytes()[0];
        match profile {
            GbProfile::Cgb0 | GbProfile::CgbA | GbProfile::CgbB | GbProfile::CgbC => {
                let masked = low & !0x18;
                let idx = usize::from(((masked.saturating_sub(0xa0)) >> 5) * 8 + (masked & 7));
                if let Some(slot) = self.extra_oam.get_mut(idx) {
                    *slot = value;
                }
            }
            GbProfile::CgbD => {
                let idx = if low < 0xc0 {
                    usize::from(low.saturating_sub(0xa0))
                } else {
                    32 + usize::from(low & 0x0f)
                };
                if let Some(slot) = self.extra_oam.get_mut(idx) {
                    *slot = value;
                }
            }
            _ => {}
        }
    }

    /// Drive a byte onto the external main bus and refresh the open-bus decay deadline.
    pub const fn drive_data_bus(&mut self, value: u8, at: u64) {
        self.data_bus = value;
        self.data_bus_decay_at = at.saturating_add(DATA_BUS_DECAY_TICKS);
    }

    /// Sample the external main bus value at `at` (returns `$FF` once decayed).
    #[must_use]
    pub const fn sample_open_bus(&self, at: u64) -> u8 {
        if at >= self.data_bus_decay_at {
            0xff
        } else {
            self.data_bus
        }
    }

    /// Read a provisional APU register at `$FF10–$FF26`.
    #[must_use]
    pub fn read_apu_reg(&self, addr: u16) -> u8 {
        let idx = usize::from(addr - 0xff10);
        if idx == 22 {
            // NR52: bit 7 power, bits 6:4 fixed 1, bits 3:0 status.
            0x70 | (self.apu_regs[22] & 0x8f)
        } else {
            self.apu_regs[idx] | APU_READ_OR_MASK[idx]
        }
    }

    /// Write a provisional APU register at `$FF10–$FF26`.
    pub fn write_apu_reg(&mut self, addr: u16, value: u8) {
        let idx = usize::from(addr - 0xff10);
        if idx == 22 {
            let power_on = (value & 0x80) != 0;
            if power_on {
                self.apu_regs[22] = (self.apu_regs[22] & 0x0f) | 0x80;
            } else {
                self.apu_regs = [0; 23];
            }
        } else if (self.apu_regs[22] & 0x80) != 0 {
            self.apu_regs[idx] = value;
        }
    }

    /// Next synthetic blank cut `off_at + k * 280_896` (`k >= 1`) strictly greater than `frame_start`.
    #[must_use]
    pub const fn next_synthetic_cut(&self) -> Option<u64> {
        let Some(off_at) = self.lcd_off_at else {
            return None;
        };
        let k = if self.frame_start < off_at {
            1
        } else {
            (self.frame_start - off_at) / GbTimebase::FIELD + 1
        };
        let candidate = off_at.saturating_add(k.saturating_mul(GbTimebase::FIELD));
        if candidate == GbTimebase::HORIZON {
            None
        } else {
            Some(candidate)
        }
    }

    /// Validate board scalar invariants for savestate restore.
    ///
    /// # Errors
    /// Rejects out-of-range registers, non-monotone input queues, or invalid deadlines.
    pub fn validate_board(&self, profile: GbProfile) -> Result<(), StateError> {
        if (self.if_reg & !0x1f) != 0
            || (self.svbk & !0x07) != 0
            || (self.rp_reg & !0xc1) != 0
            || (self.ff75 & !0x70) != 0
            || self.speed_switch_until == GbTimebase::HORIZON
            || (profile.is_monochrome()
                && (self.double_speed
                    || self.key1_arm
                    || self.svbk != 0
                    || self.rp_reg != 0
                    || self.ir_rx_light
                    || self.ff72 != 0
                    || self.ff73 != 0
                    || self.ff74 != 0
                    || self.ff75 != 0
                    || self.speed_switch_until != 0))
            || self.frame_start == GbTimebase::HORIZON
            || self.frame_deadline
                != self
                    .frame_start
                    .saturating_add(GbTimebase::FIELD)
                    .min(GbTimebase::HORIZON - 1)
        {
            return Err(StateError::InvalidScalar);
        }
        if let Some(off_at) = self.lcd_off_at {
            if off_at == GbTimebase::HORIZON {
                return Err(StateError::InvalidScalar);
            }
        }
        if let Some(boundary) = self.last_boundary {
            if boundary.at > self.frame_start || boundary.at == GbTimebase::HORIZON {
                return Err(StateError::InvalidScalar);
            }
        }
        let mut prev: Option<u64> = Some(0);
        for event in self.events {
            let ok = match event.at {
                Some(tick) => {
                    prev.is_some_and(|p| tick >= p)
                        && tick < GbTimebase::HORIZON
                        && !matches!(event.kind, GbHostInputKind::Vacant)
                }
                None => matches!(event.kind, GbHostInputKind::Vacant) && event.value == 0,
            };
            if !ok {
                return Err(StateError::InvalidScalar);
            }
            prev = event.at;
        }
        Ok(())
    }
}
