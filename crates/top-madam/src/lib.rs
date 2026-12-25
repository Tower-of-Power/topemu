// SPDX-License-Identifier: MPL-2.0
//! 3DO MADAM / Green (MN7A020UDA) and Anvil (MN7B003ABK) memory, CEL, matrix and DMA ASIC
//!
//! # Used in
//!
//! Panasonic FZ-1 IC120 with discrete CLIO at IC140. The Green map is the
//! baseline here, with earlier Red and later Preen differences identified
//! where the manuals distinguish them. The European Panasonic FZ-10
//! uses Anvil, integrating MADAM, CLIO and the digital color encoder.
//! Apply the same logical boundary on integrated boards, with
//! revision-specific decode and timing under U-1025. \[1]\[2]\[3]\[12]\[17]
//!
//! # Overview
//!
//! MADAM generates addresses, arbitrates main RAM, stretches ARM60 MCLK,
//! transforms and draws CELs to RAM, performs integer matrix arithmetic,
//! and drives the memory side of DMA and the serial VRAM transfers.
//! On the FZ-1 a 50 MHz crystal supplies a 25 MHz system tick and nominal
//! 12.5 MHz ARM60 MCLK. CLIO supplies video timing requests in a separate
//! clock domain and turns the fetched video into the encoder's RGB888
//! input. \[1]\[2]
//!
//! # Register / port map
//!
//! The official Green MADAM window starts at `0x0330_0000`. All offsets are byte
//! offsets, and bit ranges are inclusive. CPU register accesses are word
//! transfers. R/W describes the documented interface. Holes, diagnostic
//! effects and revision-specific exceptions are tracked in U-1025. \[2]\[3]
//!
//! ```text
//! Offset       R/W   Purpose
//! 000          R     MADAMREV: ASIC ID (Green 0102_0000). Supervisor writes
//!                    are allowed diagnostic/logic-analyzer strobes and MUST
//!                    NOT modify MADAMREV (official \[3] pp. 6, 8; consensus
//!                    \[7]\[8]).
//! 004          R/W   MSYSBits: VRAM size [2:0] (1/2 = 1/2 MiB, 0 = illegal),
//!                    second DRAM set [4:3] (set3/SET1: 0/1/2/3 = 0/1/4/16 MiB),
//!                    first DRAM set [6:5] (set2/SET0: 0/1/2 = 0/1/4 MiB,
//!                    3 disallowed on Green), BIST [11:9], PBUS test \[12],
//!                    Anvil DRAM x8 \[13], software revision [31:16].
//!                    Full 32-bit R/W; preserved across soft/DIPIR reset;
//!                    [6:0] dynamically drives board RAM decode (see note 1).
//! 008          R/W   MCTL: CLUT DMA gate \[13], video transfer gate \[14],
//!                    PBUS DMA gate \[15], fence enable \[16], SlipStream
//!                    gate \[17], fence layout \[19], video standard \[20]
//!                    on Preen, horizontal counter write enable \[21]
//! 00C          R/W   SLTIME: [4:0] ROM byte, [9:5] long SlowBus,
//!                    [14:10] short SlowBus, \[15] setup/hold control,
//!                    [22:16] CLIO ready timeout. Timed fields add 2.
//! 010..01C      ?    Multi-chip space in vendor map
//! 020          R/W   ABORT: first fault until clear write (write-once;
//!                    official Green asserts ARM60 Data/Prefetch Abort and
//!                    prevents the cycle; see note 14 for per-bit audit).
//!                    \[0] ROMF (Video DMA during ROM read), \[1] ROMW (ROM
//!                    write), \[2] CLIOT (CLIO/XBUS timeout), \[3] HARDU
//!                    (user MMIO), \[4] SYSRAMU (obsolete), \[5] FENCEV
//!                    (user write to fenced RAM), \[6] VPR (virtual page,
//!                    unimplemented on Green), \[7] R26E (out of 26-bit/RAM
//!                    range), \[8] SPSC (Function 0 SPORT transfer during
//!                    serial clocks), \[9] BITE (MMIO byte write),
//!                    \[10] BADDEC (bad decode), \[11] ARPS (live CEL
//!                    shape/PIP access), \[12] BWACC (word at byte address).
//! 024          R/W   PRIV: DMA/SVF/REGIS privilege fault latch (write-once,
//!                    clear by write; raises CLIO BADBITS\[20] PRIVINT ->
//!                    INT1\[8] nFIQ instead of ARM60 Data Abort; see note 14).
//!                    \[3] DMA range, \[4] SPORT/SVF range above VRAMSIZE,
//!                    \[5] CEL range, \[6] CEL address arithmetic.
//!                    [2:0] legacy SYSRAM (obsolete on Red/Green).
//! 028          R/W   Status: \[0] DIAGRESBIT (write-0-to-clear, cleared by
//!                    hard/soft reset, set by diag restart), [3:2] BIST (R),
//!                    \[4] CEL on (R), \[5] paused (R), \[6] end of CEL (R),
//!                    \[7] pause request latched (R)
//! 02C           -    Proposed priority encoder omitted in vendor map
//! 040          R/W   MADAM H count [12:0], diagnostic view
//! 044           ?    Anvil-specific according to MAME
//! 100          W     SPRSTRT starts from first CCB in DMA stack
//! 104          W     SPRSTOP discards in-flight CEL work and pointers
//! 108          W     SPRCNTU clears pause and resumes
//! 10C          W     SPRPAUS requests pause at CEL boundary
//! 110          R/W   CCOBCTL0, global CEL controls (below)
//! 120          R/W   PPMPC, current pair of PIXC controls
//! 130          R/W   REGCTL0: read width [7:0], write width [15:8]
//! 134          R/W   REGCTL1: CLIPX [10:0], CLIPY [26:16] in address
//!                    map. Behaviour manual describes 10-bit compares.
//! 138/13C      R/W   REGCTL2/3: separate framebuffer read/write bases
//! 140/144      R/W   XYPOS (Q16.16): [X_hi16 | Y_hi16] / [X_lo16 | Y_lo16]
//! 148/14C      R/W   LINEDXY (Q16.16): [VDX_hi16 | VDY_hi16] / [VDX_lo16 | VDY_lo16]
//! 150/154      R/W   DXY (Q12.20): [HDX_hi16 | HDY_hi16] / [HDX_lo16 | HDY_lo16]
//! 158/15C      R/W   DDXY (Q12.20): [HDDX_hi16 | HDDY_hi16] / [HDDX_lo16 | HDDY_lo16]
//! 180..1FC    R/W*   PIP/PLUT, read one 16-bit pen per word address,
//!                    write pairs at 180..1BC
//! 218/21C      W     Fence words 0 and 1
//! 230..23C     R     Fence words 0 and 1, two halfword reads each
//! 238/23C      W     Fence words 2 and 3
//! 270..27C     R     Fence words 2 and 3, two halfword reads each
//! 300..3FC     R/W   64 address-translation slots, see U-1025
//! 400..5FC     R/W   DMA stack (below)
//! 600..69C     R/W   Multiplier stack (below)
//! 7F0          R/W   Read matrix control or set bits by mask
//! 7F4          R/W   Read control or clear bits by mask per vendor map
//! 7F8          R     Matrix status
//! 7FC          W     Matrix operation trigger
//! ```
//!
//! REGCTL0 is a two-group sum for each width byte. Bits 0 through 3
//! contribute 32, 512, 256, 1024 pixels respectively. Bits 4 through 7
//! contribute 64, 128, unspecified, 1024. Select up to one term per
//! group. 0x14 denotes 320 pixels. Opera assigns 256 to bit 6 and
//! sums every selected term. MAME accepts bit 6 for 256 but rejects bits
//! 1 and 7 and multiple terms in a group. CCOBCTL0 \[31:30] selects output bit 15
//! (0, 1, reserved, position), \[29:28] selects output bit 0 (0, 1, math,
//! position), \[27] swaps H/V, \[26] gates super-clipping, \[24] selects
//! framebuffer position bits when the framebuffer feeds PIXC, \[23:22]
//! selects framebuffer blue bit 0 and \[21:20] source blue bit 0.
//! Each blue selector encodes zero, bit 0, bit 4 or bit 5, in that order.
//! \[2]\[3]\[7]\[8]
//!
//! CCB (called `CCoB` in the hardware manuals) layout. Optional words are
//! densely appended in the order shown. Field names follow the SDK. \[2]\[4]
//!
//! ```text
//! Word(s)             Field                 Presence and representation
//! 0                   FLAGS                 Always
//! 1                   NEXTPTR               Always, next CCB
//! 2                   SOURCEPTR             Always, source pixels/preamble
//! 3                   PLUTPTR               Always, palette source
//! 4,5                 XPOS, YPOS            Always, signed 16.16
//! next four           HDX, HDY, VDX, VDY    LDSIZE, signed 12.20 / 16.16
//! next two            HDDX, HDDY            LDPRS, signed 12.20
//! next one            PIXC                  LDPIXC, two 16-bit controls
//! next one            PRE0                  CCBPRE, all source formats
//! next one            PRE1                  CCBPRE and unpacked format
//!
//! FLAGS     Meaning
//! 31/30     SKIP projection / LAST list element
//! 29/28/27  NPABS/SPABS/PPABS (1 absolute, 0 field-relative)
//! 26/25/24  LDSIZE / LDPRS / LDPIXC (also called LDPPMP)
//! 23/22/21  LDPLUT / CCBPRE / YOXY position write enable
//! 20/19     ACSC entire CEL / ALSC source line super-clipping
//! 18/17/16  ACW / ACCW / TWD (enable each winding / terminate wrong winding)
//! 15/14     LCE couples corner engines / ACE enables second corner engine
//! 13/12     Reserved / MARIA point fill
//! 11/10/9   PXOR math mode / USEAV math control / PACKED data stream
//! 8:7       POVER: 00 per pixel, 01 reserved, 10 force 0, 11 force 1
//! 6/5/4     PLUTPOS use decoded H/V / BGND pass zero / NOBLK keep black
//! 3:0       PLUTA high address bits for small palette indices
//!
//! PRE0      31:28 software bits (including LITERAL and BGND), 27:24 SKIPX,
//!           23:16 reserved, 15:6 row count minus 1, 5 reserved,
//!           4 LINEAR (uncoded), 3 REP8, 2:0 BPP.
//! BPP       001 1bpp, 010 2bpp, 011 4bpp, 100 6bpp, 101 8bpp, 110 16bpp.
//!           000 decodes as 1bpp (note 6). 111 reserved. LINEAR is defined for 8 and 16.
//! PRE1      31:24 word stride minus 2 for 1/2/4/6bpp, or 25:16 for 8/16.
//!           Zero unused stride bits. 15 reserved, 14 NOSWAP, 13:12 TLLSB
//!           (same encoding as IPNLSB), 11 LRFORM, 10:0 width minus 1.
//!
//! PIXC      low half for p=0, high half for p=1
//! 15        1S source: 0 decoded CEL, 1 framebuffer
//! 14:13     MS multiply source: 0 MF, 1 AMV, 2 decoded MF and DF,
//!           3 decoded MF with PIXC DF
//! 12:10     MF: code + 1 gives multiplier
//! 9:8       DF: 00 /16, 01 /2, 10 /4, 11 /8
//! 7:6       2S: 00 zero, 01 AV, 10 framebuffer, 11 decoded CEL
//! 5:1       AV immediate, or [4:3] secondary divider code, \[2] wrap,
//!           \[1] sign extend secondary, \[0] subtract when USEAV is set
//! 0         2D: final divide 0 /1 or 1 /2
//! ```
//!
//! Matrix stack on Green. The 16 shared coefficients at `0x0600..=0x063C` are
//! unbanked and ordered by output row (`OUT[r] = sum_c M[r][c] * V[c]`). The
//! remaining 24 words form two physical 12-word banks (`phys[0]` and `phys[1]`)
//! dynamically mapped by `BANK` (`0x07F0`/`0x07F4` bit 4; `0` after cold reset
//! or `MathInit`, immediately remapping `B0`/`B1` when set or cleared): CPU-side
//! `B0` (`0x0640..0x064C`, `0x0660..0x066C`, `0x0680..0x068C`) always addresses
//! `phys[BANK]`, while math-side `B1` (`0x0650..0x065C`, `0x0670..0x067C`,
//! `0x0690..0x069C`) always addresses `phys[BANK ^ 1]`. Every write to `0x07FC`
//! flips `BANK` (`BANK ^= 1`); implemented math ops (`1..5`, `8`, `9`, `C`) then
//! execute on the newly swapped-in math bank `B1`, while `0` (`SWAP`), `D`
//! (unimplemented on stock silicon), and reserved nibbles `6/7/A/B/E/F` launch
//! no math (see note 11). \[2]\[3]\[18]
//!
//! ```text
//! Offset(s) (B0 / B1)        MAC (ops 1..5)        CCoB-in (ops 8/9)     CCoB-out (ops 8/9)
//! 600 + 0x10*r + 4*c         Signed Q16.16 matrix coefficient (r,c in 0..3), unbanked
//! 640 / 650 (+0x00)          X (also op C divisor) WIDTH (Q16.16)        1/HW (Q16.16)
//! 644 / 654 (+0x04)          Y                     HEIGHT (Q16.16)       (unchanged)
//! 648 / 658 (+0x08)          Z                     X01                   HDX
//! 64C / 65C (+0x0C)          W                     Y01                   HDY
//! 660 / 670 (+0x20)          OUTX (Q16.16)         X03                   VDX
//! 664 / 674 (+0x24)          OUTY (Q16.16)         Y03                   VDY
//! 668 / 678 (+0x28)          OUTZ (Q16.16)         X0123                 DDX
//! 66C / 67C (+0x2C)          OUTW (Q16.16)         Y0123                 DDY
//! 680 / 690 (+0x40)          OUTX* / N(MSB)        N(MSB) (op 8)         N(MSB) (unchanged)
//! 684 / 694 (+0x44)          OUTY* / N(LSB)        N(LSB) (op 8)         N(LSB) (unchanged)
//! 688 / 698 (+0x48)          OUTZ* / N/Z (op 3/C)  1/W (op 9 in)         1/W (op 8 out)
//! 68C / 69C (+0x4C)          OUTW*                 1/H (op 9 in)         1/H (op 8 out)
//! 7F0/7F4 control            [1:0] accumulator delay (01 on Green),
//!                            [2] early-busy selection, [3] math ownership,
//!                            [4] bank (R/W, immediate B0/B1 remap, 0 at reset),
//!                            [5] signed divide (ops 3/8/C), [6] BIGNUM enable
//! 7F8 status                 [0] selected busy, [1] actual busy,
//!                            [2] overflow, [3] divide by zero, [7:4] op
//! 7FC write value            Every write toggles BANK ^= 1: 0 swap only,
//!                            1 4x4 MAC, 2 3x3 MAC, 3 3x3 with N/Z,
//!                            4 4x1 MAC, 5 four 1x1 products, 8 CCB conversion,
//!                            9 pre-divided CCB conversion, C short divide;
//!                            D (long divide, absent on stock silicon) and
//!                            reserved 6/7/A/B/E/F toggle BANK and launch no math
//! ```
//!
//! DMA group = four words at base + 0, +4, +8, +C. By default these are
//! current address and length, then reload address and length. The
//! vendor map describes a 22-bit store accessed in bus bits \[23:2].
//! Special groups override the normal slot meanings. \[2]\[3]
//!
//! ```text
//! Group offset(s)   Direction or special slot meanings in increasing order
//! 400..4C0 by 10h   RAM -> DSPP input FIFOs 0..12
//! 4D0 / 4E0         RAM -> UNCLE / external
//! 4F0               RAM -> DSPP N stack / input-memory path
//! 500..530 by 10h   DSPP output FIFOs 0..3 -> RAM
//! 540               Expansion FIFO (XBUS) <-> RAM
//! 550 / 560         UNCLE / external -> RAM
//! 570               PBUS receive address, count, send address, refresh address
//! 580               VDL header address, video control, mid-line, unspecified
//! 590               Previous/current framebuffer, previous/current mid-line
//! 5A0               Current CCB cursor, next CCB, PLUT and source address
//! 5B0               CEL fetch A address/count, CEL fetch B address/count
//! 5C0 / 5D0         SlipStream command grabber / frame grabber
//! 5E0 / 5F0         Unused / unassigned
//! ```
//!
//! SPORT/SVF uses `0x0320_0000 + (function << 13) + (set << 11) + (page << 2)`.
//! The decoder ignores bit 12 and bits `[19:16]`. Bits `[10:2]` select a page
//! within its 1 MiB set. \[2]\[3]
//!
//! ```text
//! Function    Access    Effect
//! 0           R         Load selected 2 KiB page into VRAM serial register (SC-gated)
//! 0           W         Copy serial register to selected page with data mask (SC-gated)
//! 1           W         Set 32-bit flash color, use page 0 (RAM-port, exempt from SC)
//! 2           W         Fill selected page with latched color and data mask (RAM-port, exempt from SC)
//! 3           R/W       CAS-before-RAS reset of VRAM feature state (RAM-port, exempt from SC;
//!                       non-faulting on either VRAM set; boot ROM issues reads/writes)
//! 4..7        R/W       Outside documented transfer functions (non-faulting Done, U-1039)
//! ```
//!
//! VDL entry, loaded from VRAM in word order. The first four words are
//! mandatory. Color and display commands follow them. \[2]\[5]\[6]
//!
//! ```text
//! Header word    Meaning
//! 0              CLUT/bitmap DMA control
//! 1              Current framebuffer line address, bit 1 selects half
//! 2              Previous framebuffer line address, bit 1 selects half
//! 3              Next VDL pointer or displacement
//!
//! Control bits   Meaning
//! 31:27          Reserved
//! 26             Double VRAM serial clock mode (privileged)
//! 25:23          Modulo in words per row pair: 320/384/512/640/1024,
//!                codes 5..7 reserved
//! 22/21/20       SlipStream capture / bitmap DMA / command vs frame capture
//! 19/18/17       High vertical resolution / relative link / advance previous
//!                pointer independently (0 makes it inherit old current)
//! 16/15          Load current / previous pointer from header
//! 14:9           Number of commands after header
//! 8:0            Scanline persistence (zero is special, U-1040)
//!
//! Command tag    Remaining bits
//! bit 31 = 0     [30:29] channel mask (all, B, G, R), [28:24] index,
//!                [23:0] R[23:16], G[15:8], B[7:0]
//! bits 31:30=10  Encoder control [9:0], other payload bits zero
//! bits 31:29=110 Display control (below)
//! high byte E0   Background R[23:16], G[15:8], B[7:0]
//! high byte E1   No operation
//!
//! Display control bits
//! 28/27/26       Force encoder null / PAL select / special 640 select
//! 25/24/23/22    Bypass enable / SlipStream over CVBS / force transparent /
//!                enable transparent background
//! 21/20:19/18:17 Window H/V swap / window V and H overrides
//! 16:15/14/13    Window blue LSB source / window V and H interpolation
//! 12/11          Bypass low-bit PRNG / bypass MSB replication
//! 10/9:8/7:6     Normal H/V swap / normal V and H overrides
//! 5:4/3/2        Normal blue LSB source / normal V and H interpolation
//! 1/0            Colors only / turn V interpolation off for one line
//! ```
//!
//! # Behaviour and quirks
//!
//! 1. **Memory topology and `MSYSBits` / register-decode contract
//!    (official baseline, MAME transient decode).** Retail 3 MiB Green
//!    fits two 1 MiB DRAM sets and one 1 MiB VRAM set (VRAM set 1 is
//!    unpopulated). At stock `MSYSBits = 0x29`, MADAM decodes
//!    `0x0000_0000..0x001F_FFFF` as the two 1 MiB DRAM sets and
//!    `0x0020_0000..0x002F_FFFF` as VRAM set 0. During cold-boot memory
//!    discovery, firmware writes candidate `MSYSBits[6:0]` values to
//!    reconfigure the contiguous DRAM-set-0 (`[6:5]`), DRAM-set-1
//!    (`[4:3]`), and VRAM (`[2:0]`) decode within the 16 MiB Green RAM
//!    ceiling, mirroring oversized DRAM sets onto each fitted 1 MiB set
//!    and leaving unpopulated VRAM set 1 unclaimed (see `board.rs` note 1
//!    and U-1001 for the full address-mapping table and why Opera's
//!    read-only `MSYSBits` shortcut differs from hardware/MAME).
//!    The two 16-bit halves within a VRAM
//!    set have separate address/control wiring. Both RAM types accept
//!    CPU code and data and CEL reads/writes. The display serial port is
//!    wired only to VRAM (reading the live `MSYSBits` fitted VRAM window
//!    `[dram_end .. dram_end + min(vram_declared, 1 MiB))`, empty when
//!    `vram_declared == 0`). A word at framebuffer base +
//!    4*(x + width*floor(y/2)) has even Y in the high half and odd Y in
//!    the low half.
//!    Logical halfword byte addresses add 0 for even Y and 2 for odd Y.
//!    CPU byte lanes 0..3 select bus bits 31..24, 23..16, 15..8, 7..0.
//!    The ARM60 has native byte and word cycles. Software halfword
//!    accesses decompose into supported CPU operations. CEL/DMA internal
//!    lanes do support halfword data. Green fence bits (`MCTL` bit 16 +
//!    fence words `0..3`) protect CPU user writes when clear, with 64 bits
//!    each for DRAM (words `0..1`) and VRAM (words `2..3`), scaled by the
//!    live `MSYSBits` `DRAMSIZE`/`VRAMSIZE` split (official \[3] pp. 14–15):
//!    power-of-two DRAM totals 1/2/4/8 MiB map linearly to `dram_end / 64`
//!    per bit (16/32/64/128 KiB), whereas 5 MiB selects via `MCTL` bit 19
//!    (`FENCOP`) between 40×128 KiB and 1 MiB sys + 64×64 KiB, and
//!    14/15/16 MiB use 256 KiB per bit; VRAM maps linearly to
//!    `vram_declared / 64` per bit (16 KiB for 1 MiB, 32 KiB for 2 MiB;
//!    stock `0x29` gives 32 KiB/DRAM bit and 16 KiB/VRAM bit). DMA address
//!    faults are a separate layer.
//!    Supervisor writes to `MADAMREV` (`0x0000`) are diagnostic strobes
//!    that MUST leave the ASIC revision word unchanged (stock BIOS writes
//!    `CSTATBITS` to `0x0330_0000` immediately at cold boot; official
//!    \[2] p. 113, \[3] pp. 6, 8, consensus \[7]\[8]). Writes to `STATUS`
//!    (`0x0028`) clear bit 0 (`DIAGRESBIT`) only when bit 0 is written as
//!    `0` and do not overwrite live read-only CEL status bits `[7:4]`
//!    (official \[3] pp. 11–12, Opera \[7] `opera_madam.c:884–896`).
//!    \[1]\[2]\[3]\[7]\[8]\[12]\[18]
//!
//! 2. **CPU waits (official baseline).** In 40 ns system ticks without
//!    contention, a nonsequential RAM fetch, load or store is 5, and
//!    a sequential RAM fetch, load or store in an open page is 2.
//!    The timing table groups byte and word RAM accesses together.
//!    A short nonsequential access after the appropriate internal phase
//!    takes 3 access ticks (with a preceding 2-tick internal cycle).
//!    Nonsequential/sequential MADAM MMIO are at least 5/2, CLIO MMIO at
//!    least 5/3. ROM word access is nominally 35. SPORT read/write are
//!    7/6. CPU MMIO is forced to break at 64-word boundaries. RAS selects
//!    the page and CAS selects the column during page hits. A bus grant
//!    to another requester can invalidate the CPU page and stretch
//!    MCLK with the CPU's data drivers disabled. ARM SEQ alone cannot
//!    guarantee a page hit. Finished-board row decode, direction-change
//!    exceptions and grant phase are U-1026. \[1]\[2]\[3]
//!
//! 3. **Refresh and SAM (official baseline).** The design issues four
//!    refresh cycles per horizontal period, with forced row cycles.
//!    The design budget is 5 ticks per refresh, 20 per group with
//!    possible entry overhead. The proposed trigger is H count 640,
//!    and the worked NTSC example refreshes 512 rows in about 8.135 ms.
//!    Different DRAM densities require different numbers of row hits.
//!    VRAM serial output shifts a latched page independently of the
//!    CPU random port. A random-port write after transfer affects a
//!    future serial fetch. A same-edge transfer/write requires a board
//!    trace. The manual retains obsolete mid-line transfer design
//!    material alongside the revised physical-set rules (U-1027/U-1034).
//!    \[1]\[2]
//!
//! 4. **CCB sequencing (official).** Start takes the programmed next
//!    CCB address from 0x5A4. Latch FLAGS and the links for every fetched
//!    CCB. A relative pointer is measured from the byte after that
//!    particular pointer word, in the hardware's aligned 24-bit address
//!    domain. LAST ends after this CEL. SKIP suppresses projection and
//!    the XY update, though the mandatory header is still read. A clear
//!    YOXY also preserves XY. The optional shape words, then PIXC, then
//!    preamble, then palette load follow the mandatory words. Missing
//!    optional state is inherited. When CCBPRE is clear, advance the
//!    source pointer past the preamble. The hardware references name
//!    SPRSTRT/NEXTCCB and LAST/SKIP for list head and termination.
//!    They identify no separate HEAD or MARKER flag. Opera also stops
//!    on a zero next pointer and can load optional state on skipped
//!    entries. **End-of-CEL Regis shape register write-back (settled Stage 2
//!    contract):** after processing a non-skipped CEL of `SPRHI` source rows
//!    (`VCNT + 1`, doubled for `LRFORM`), the Regis shape registers retain the
//!    stepped end-of-CEL position and horizontal deltas:
//!    - `XYPOSH`/`XYPOSL` (`0x0140`/`0x0144`) hold
//!      `(XPOS + SPRHI * VDX, YPOS + SPRHI * VDY)` so a subsequent chained CCB
//!      with `YOXY = 0` starts seamlessly at the preceding CEL's bottom-left
//!      edge (`official` \[2] §3.6.2.1 p. 47, §3.6.4.1 p. 51, \[4] `5gpgc.html`;
//!      `single-source (Opera)` \[7]
//!      `opera_madam.c:1156–1186,2087–2090,2324,2408–2426,2536–2537,2588,2832–2833,2868`).
//!    - `DXYH`/`DXYL` (`0x0150`/`0x0154`) hold
//!      `(HDX + SPRHI * HDDX, HDY + SPRHI * HDDY)` so a subsequent chained CCB
//!      with `LDSIZE = 0` inherits the perspective-evolved horizontal deltas
//!      (hardware/SDK `LDSIZE = 0` inheritance contract: `official` \[2]
//!      §3.6.2.1 p. 47, §3.6.4.1 p. 51, \[4] `5gpgc.html`; Opera updates local
//!      `HDX`/`HDY` during rendering without storing back to `DXYH`/`DXYL`).
//!    - `LINEDXYH`/`LINEDXYL` (`0x0148`/`0x014C`, `VDX`/`VDY`) and
//!      `DDXYH`/`DDXYL` (`0x0158`/`0x015C`, `HDDX`/`HDDY`) remain unchanged.
//!
//!    When `SKIP = 1`, `XYPOS` and `DXY` are not stepped. All four Regis shape
//!    register pairs (`0x0140..=0x015C`) pack `[X_hi16 | Y_hi16]` in the even
//!    word and `[X_lo16 | Y_lo16]` in the odd word (`official` \[3] p. 13).
//!    Malformed lists, mid-CEL abort write-back, and exact skip side effects
//!    remain U-1028. \[2]\[3]\[4]\[7]\[13]
//!
//! 5. **Rows and packets (official unless noted).** For unpacked rows
//!    consume PRE1 width + 1 samples, with the first SKIPX samples
//!    discarded, and step the row base by 4*(WOFFSET + 2). The first
//!    retained sample projects at the original left edge (Opera baseline).
//!    Packed has one preamble word and each row starts with a big-endian
//!    stride-minus-two field. It occupies one byte at <=6 bpp, or the
//!    low 10 bits of two bytes at 8/16 bpp. The next row starts that
//!    many words plus two after the current row start. Read packet
//!    codes MSB first, with no alignment requirement between packets.
//!    00 ends the row. For 01/10/11 the following six bits plus one
//!    give the output count. 01 takes that many source samples, 10
//!    emits a transparent run with no sample bits, 11 takes one
//!    sample and repeats it. A row is also bounded by its DMA length.
//!    Discarded/transparent samples advance the stream and transparent
//!    run positions advance through the destination geometry. LRFORM
//!    uses paired source rows (VCNT + 1 row pairs), high/low half on
//!    16 bpp, with forced engine coupling. Opera additionally accepts
//!    sub-16-bpp row pairs for packed-bit masks in unpacked mode,
//!    reading two bytes per word from the selected halfword lane
//!    before advancing to the same lane of the next word (U-1029).
//!    \[2]\[4]\[7]\[13]
//!
//! 6. **Palette and linear decode (official).** Coded sources address
//!    up to 32 entries of RGB555 plus P at bit 15. For <=4 bpp append
//!    high bits from PLUTA to form the five-bit index. For >=6 bpp
//!    use source bits \[4:0] alone. The PLUTA index prefix masks are
//!    0xF, 0xE and 0x8 at 1, 2 and 4 bpp respectively, then shifted
//!    left one bit before combining with the source index. P comes
//!    from the PLUT for 1/2/4 and coded 8 bpp, from source bit 5
//!    for 6 bpp, and source bit 15
//!    for 16 bpp. Coded 8 uses source \[7:5] as a common AMV code.
//!    Coded 16 gives R/G/B separate AMVs at \[13:11]/\[10:8]/\[7:5],
//!    with bit 14 unused. Uncoded 16 passes RGB555 and P directly.
//!    Uncoded 8 uses R\[7:5], G\[4:2], B\[1:0] as upper bits of 5-bit
//!    channels. REP8 fills low bits from the high bits (R/G abcab,
//!    B ababa) or zero fills (abc00 / ab000). The decoded zero test
//!    follows palette lookup, separate from the transparent packet
//!    signal. The hardware manual specifies 4/4/8/16 palette words read
//!    for 1/2/4/6-or-more bpp. Opera loads 2/4/16/32 halfwords at
//!    palette index zero, always replicates linear 8 components and
//!    uses AMV code 1 for formats without AMV. Confirm the low-depth
//!    load span and reserved encodings under U-1030.
//!    Depth code 0 is not a no-op (`medium`). The manual lists it as
//!    reserved, but the patent loads the same four palette words for
//!    codes 0, 1 and 2 \[19], and Opera decodes it as 1 bpp. A retail
//!    title (track SHA-1 `4ed5d08eada0daed27c631fb75227eaf1918444d`)
//!    clears its screens with one code 0 sample stretched to 320 x 240. MAME calls the code illegal and draws nothing
//!    (`3do_madam.cpp:1202,1810–1811`), so that title keeps leftovers
//!    under that reading. Do not restore the no-op. \[2]\[4]\[7]\[8]
//!
//! 7. **PIXC math (official normal modes).** POVER selects the control
//!    half using the rules in the table. Each color channel uses 1S and
//!    2S independently of the other channels' numeric values. Multiply
//!    the primary input by PMV and truncate the division by PDV. If
//!    either selector chooses the framebuffer, fetch that destination's
//!    input pixel from the read surface before evaluating the write
//!    to the write surface. AMV and MF codes express factors 1..8.
//!    For MS=2/3 Opera takes the upper three decoded component bits as
//!    MF and, for MS=2, the low two as DF. The SDK describes the opposite
//!    split. Use Opera for this unmeasured combination (U-1031).
//!    With USEAV clear, AV is an unsigned immediate when 2S=01.
//!    With USEAV set, the secondary can be divided by 1, 2, 4 or
//!    the decoded component's low-bit-derived factor, sign extended
//!    from five bits and subtracted. Ordinary modes add the terms,
//!    optionally halve, and clamp to 0..31, or retain low five bits
//!    when wrap is enabled. The vendor gives a seven-bit primary scaled
//!    result and a five-bit second input to the arithmetic stage.
//!    PXOR replaces the ordinary sum. The exact
//!    combined PXOR/USEAV path, rail overflow and selector 11 are
//!    U-1031. Half of (source + framebuffer) produces a translucent
//!    blend. Selecting and scaling just the framebuffer produces a
//!    shadow without a separate blend mode. \[2]\[4]\[7]
//!
//! 8. **Corner metadata and black (official).** BGND admits
//!    decoded RGB zero to PIXC. Run-coded transparency bypasses the math
//!    regardless of BGND. With NOBLK clear, black at the output is
//!    promoted via red bit 0 (RGB555 0x0400) so the video background
//!    test will leave it visible; per official \[2] §3.6.2 p. 46, the blue
//!    LSB participates in the output black test only when `CCOBCTL0.B0POS == 2`
//!    (PPMP math output). CCOBCTL0 and PRE1 govern blue-LSB substitution and
//!    the two output subposition bits: for **unpacked (`PACKED = 0`) CELs**
//!    (both coded and uncoded), `PRE1.TLLSB` (`[13:12]`) replaces
//!    `CCOBCTL0.IPNLSB` (`[21:20]`) as the source blue-LSB selector, whereas
//!    `PACKED = 1` uses `CCOBCTL0.IPNLSB` (`official` \[2] §3.6.3.1 p. 48,
//!    `single-source (Opera)` \[7] `opera_madam.c:1640–1648`). Decoded RGB
//!    zero transparency (`BGND = 0`) is tested **before** blue-LSB
//!    substitution so forcing blue LSB to 0 does not turn RGB555 `0x0001`
//!    transparent (`single-source (Opera)` \[7] `opera_madam.c:1640–1648`).
//!    The V/H pair normally comes from bit 15 of the CEL's Q16.16 `XPOS`/
//!    `YPOS` origin (`PLUTPOS = 0`, `official` \[2] §3.7.8.1 p. 63, \[4]
//!    `3gpge.html`; Opera erroneously reads bit 0 at `opera_madam.c:1296`)
//!    or from the decoded pixel/PLUT (`PLUTPOS = 1`).
//!    SWAPHV exchanges the pair unless unpacked and NOSWAP is set.
//!    When framebuffer data is selected, CFBDSUB can select its V/H
//!    instead. Opera disables CFBDSUB and performs its black test
//!    before final position substitution. Exact conflicting cases,
//!    including which XY fraction bits remain observable, are U-1031.
//!    \[2]\[4]\[7]
//!
//! 9. **Projection and ordering (official geometry, single-source edge
//!    fallback).** Treat X/Y and the vertical step as signed
//!    Q16.16. The horizontal step and change to that step per source row are
//!    signed Q12.20. For source row j, the origin is O+j*V and the
//!    horizontal step is D+j*DD. The four corners of source sample
//!    (i,j) are its position and its right neighbour on row j and on
//!    row j+1 (matching Portfolio `MapCel` / `FastMapCel` corner deltas
//!    `HD = (P1 - P0) / W`, `VD = (P3 - P0) / H`,
//!    `HDD = (P2 - P3 - P1 + P0) / (W * H)`, `official (vendor source)` \[18]
//!    `intgraf.c:903–922`, `fastmapcel.s:126–297`). Keep the 20 fraction
//!    bits through edge accumulation pending the internal width probe. Opera
//!    discards four low slope bits before stepping (`opera_madam.c:1298–1323`).
//!    CLIPX/CLIPY (`REGCTL1` `[10:0]` / `[26:16]`, `official` \[3] p. 13,
//!    \[18] `madam.h:347–350`) form an inclusive zero-based clipping window
//!    (referred to in this spec as the clip window, with no separately
//!    documented port). ACSC and ALSC require `CCOBCTL0.ASCALL = 1`. A
//!    corner outside a bound and the relevant slopes all pointing farther
//!    away can terminate a CEL at row start (`ACSC`) or skip the rest of a
//!    source row (`ALSC`). In screen space (`+X` right, `+Y` down), a
//!    sample's signed cross product `(HD x VD) > 0` — equivalently
//!    `((C - A) x (D - B)) > 0` — is clockwise (`ACW`), and `< 0` is
//!    counter-clockwise (`ACCW`); when `HDDX`/`HDDY` twists a quad so
//!    winding flips across rows or within a bow-tie, `ACW`/`ACCW` gates each
//!    pixel/lobe individually (`official` \[4] `3gpge.html`, `single-source
//!    (Opera)` \[7] `opera_madam.c:2892–2931,3608–3658`, where Opera
//!    classifies zero-area samples as `ACCW`). `TWD` applies only to the
//!    first renderable region that actually enters the line filler (not
//!    transparent, zero-area, or off-screen samples; `official` \[2] §3.8.2
//!    p. 66, §3.9.1.3 p. 68, \[4] `5gpgc.html`). The vendor warns of a
//!    silicon hang with super-clipping on LRFORM (`official` \[2] §3.8.2.1
//!    p. 67) and Portfolio SDK notes `ACSC` is disabled on retail titles
//!    (\[4] `3gpge.html`). MARIA disables regional fill so each sample
//!    projects one speed-fill point; Opera still drops a CEL when both `ACW`
//!    and `ACCW` are clear regardless of `MARIA` (`opera_madam.c:2934,3647–3658`).
//!    The documented scan converter fills horizontal runs from the left edge
//!    through the pixel before the right edge (`[X(l), X(r))`), with the
//!    clip maximum writable and equal endpoints producing no run (`official`
//!    \[2] §3.8.2 p. 67; Opera draws inclusive `xpoints[1] + 1` after
//!    truncating corners to integer coordinates at `opera_madam.c:3390–3585`).
//!    Opera clips with ten-bit bounds, MAME loads sixteen for each axis.
//!    Dual corner engines can feed the writer in pairs. A later write
//!    to a covered address is a new write and a framebuffer-dependent
//!    mode can observe the preceding write. Preserve Opera's source
//!    traversal for unmeasured overlaps. Slope truncation, coincident
//!    vertices, shared-edge ties, double draw and engine issue order
//!    are U-1032. \[2]\[3]\[4]\[7]\[13]\[18]
//!
//! 10. **CEL time, control/pause status, and no-IRQ contract (official
//!     budgets and control FSM, settled Stage 2 contract).** The
//!     hardware reference gives 44 ticks as normal CCB setup in its
//!     performance example, with 2 ticks of alignment penalty in that
//!     example. The mandatory six words, variable optional burst (up to
//!     seven words), one/two preamble words and optional PLUT burst are
//!     distinct reads. A same-page RAM word is 2 ticks and a new-page MADAM
//!     read/write is 5/7 respectively. The documented ideal paired write
//!     throughput is one 16-bit pixel per tick. Source starvation, short
//!     paired writes, framebuffer read/modify/write, clipping and grants
//!     reduce it. Explicit transparent packets can bypass work, while a
//!     decoded transparent pixel can spend up to two pipeline ticks. A CEL
//!     completes after its trailing pixels and FIFO writes drain.
//!
//!     **Control commands, `STATBITS` (`0x0028`) pause state, and NO CLIO
//!     IRQ (settled Stage 2 contract):**
//!     - **Green MADAM raises NO CLIO interrupt on CEL list completion or
//!       pause (`official` \[2] §3.6.4 p. 50, §3.11.1 pp. 70–71, \[3] p. 24;
//!       `official (vendor source)` \[18] `clio.h:346–362`, `intgraf.c:854–896`;
//!       `consensus` \[7]\[8]).** CLIO `INT0` bit 9 (`0x0000_0200`) is
//!       `TIMINT3` (Timer 3 underflow); CEL completion/pause MUST NOT assert
//!       `INT0` bit 9 or any other CLIO interrupt bit. (A dedicated corner-
//!       engine interrupt appeared only as an optional Anvil `AnvilFeature`
//!       bit 7, \[18] `madam.h:291`.) Software observes completion and pause
//!       strictly by polling `STATBITS` (`0x0028`).
//!     - **Pause keeps `SPRON` (bit 4) set (`official` \[2] §3.6.4 p. 50,
//!       \[3] p. 12 `STATBITS[6]` `SPREND`; `official (vendor source)` \[18]
//!       `intgraf.c:866–894`; `single-source (Opera)` \[7]
//!       `opera_madam.c:891–894`).** When the CEL engine pauses at a CCB
//!       boundary — whether due to `SPRPAUS` or a CLIO `nFIQ` interrupting
//!       an active list — MADAM MUST leave `SPRON` (bit 4) SET alongside
//!       `SPRPAU` (bit 5); setting `SPREND` (bit 6, "CEL engine at end of
//!       CEL", \[3] p. 12) alongside `SPRON | SPRPAU` at the pause boundary
//!       is the chosen Stage 2 pause contract, clearing `SPRPRQ` (bit 7)
//!       only when `SPRPAUS` triggered the pause (not on an external
//!       interrupt pause). Portfolio's `SWIDrawCels` polls
//!       `while (*STATBits & SPRON)` and issues `*SPRCNTU = 0` inside that
//!       loop whenever `SPRPAU` is set (`intgraf.c:866–894`); clearing `SPRON`
//!       on pause causes `SWIDrawCels` to exit prematurely mid-list!
//!     - **`SPRSTRT` / `SPRPAUS` / `SPRCNTU` / `SPRSTOP`:** `SPRSTRT` is
//!       ignored while `SPRON = 1` (subject to the end-of-list race; Opera
//!       allows a new start to replace its pending busy period). `SPRPAUS`
//!       sets `SPRPRQ` (bit 7) even while `SPRON = 0`, and `SPRSTOP` clears
//!       `SPRON`/`SPRPAU` and discards pointers while preserving `SPRPRQ`
//!       (`official` \[2] §3.6.4 p. 50). `SPRCNTU` clears `SPRPAU`/`SPREND`
//!       and resumes from `NEXTCCB` when `SPRON && SPRPAU` (or clears `SPRON`
//!       if no CELs remain).
//!
//!     Opera draws a list at its next CPU instruction boundary, then reports
//!     busy using 44 ticks per CCB and a 9 Mpixel/s estimate based on work.
//!     D1 gives precedence to the vendor model here. CPU and DMA may
//!     observe a write at its RAM commit. CLIO samples via the scheduled
//!     SAM transfer and pixel shift. A batch is equivalent only if it
//!     preserves data and times at every intervening bus grant, register
//!     observation, read of source/CCB/PLUT/target, serial transfer,
//!     pause/stop, interrupt, and save cut. Preserve FIFO state and
//!     outstanding operations across cuts. Exact setup, overlap and
//!     commit edges are U-1033/U-1034. \[1]\[2]\[3]\[7]\[8]\[14]\[18]
//!
//! 11. **Matrix operations (official formats and settled Stage 2 contract,
//!     U-1035 / U-1036).** The multiplier uses signed 32×32 products and a
//!     64-bit accumulator. The 16 shared matrix coefficients at
//!     `0x0600 + 0x10*r + 4*c` are unbanked and row-major by output
//!     component (`OUT[r] = sum_c M[r][c] * V[c]`; Portfolio's `vec * mat`
//!     convention transposes matrices on load in `hardmath_asm.s:453–458,1007–1025`,
//!     `official` \[2] §3.16.1 p. 90, \[3] p. 18; `official (vendor source)`
//!     \[18]).
//!
//!     **Double-buffered logical banking, `MATRIX_CTRL[4]` (`BANK`), and
//!     `0x07FC` trigger swap (`official` \[2] §3.16.1 p. 90, \[3] pp. 18–20;
//!     `official (vendor source)` \[18]
//!     `hardmath_asm.s:90–135,193–235,310–355,433–642,828–895,976–1330`,
//!     `mathfolio.c:318–322`):**
//!     - MADAM holds two physical 12-word banks (`phys[0]` and `phys[1]`,
//!       each containing 4 input/aux words at `+0x00..+0x0C`, 4 output/aux
//!       words at `+0x20..+0x2C`, and 4 extended/aux words at `+0x40..+0x4C`).
//!     - CPU accesses to `B0` (`0x0640..0x064C`, `0x0660..0x066C`,
//!       `0x0680..0x068C`) ALWAYS address **`phys[BANK]`**, and CPU accesses
//!       to `B1` (`0x0650..0x065C`, `0x0670..0x067C`, `0x0690..0x069C`)
//!       ALWAYS address **`phys[BANK ^ 1]`**, where `BANK` is `MATRIX_CTRL`
//!       bit 4 (`0x07F0`/`0x07F4`). Reading `0x07F0` or `0x07F4` returns the
//!       live `MATRIX_CTRL` register including bit 4 (`BANK`); setting bit 4
//!       via `0x07F0` or clearing bit 4 via `0x07F4` immediately updates
//!       `BANK` and immediately remaps `B0` (`phys[BANK]`) and `B1`
//!       (`phys[BANK ^ 1]`). Cold reset leaves `BANK = 0`; Portfolio's
//!       `MathInit()` (`mathfolio.c:318–322`) clears `0x07F4` with
//!       `0xFFFF_FFFF` and sets `0x07F0` with `0x0000_0065` (`DELAY = 01`,
//!       `EARLY_BUSY = 1`, `SIGNED_DIV = 1`, `BIGNUM_EN = 1`, `BANK = 0`).
//!     - **Every write to `0x07FC` (`StartProcess`) — `op 0`, ops `1..5`,
//!       `8`, `9`, `C`, unimplemented `D`, and reserved nibbles `6/7/A/B/E/F`
//!       — commits any finishing operation into the previous math bank and
//!       flips `BANK ^= 1`.** For implemented math ops (`1..5`, `8`, `9`,
//!       `C`), the math engine then executes on the newly swapped-in math
//!       bank `B1 = phys[BANK ^ 1]` (the bank the CPU just populated through
//!       `B0`), while the previous math bank's finished outputs immediately
//!       become readable by the CPU through `B0` (`0x0660..0x066C`). For
//!       `op 0` (`SWAP`), `op D` (long divide, absent on stock silicon), and
//!       reserved nibbles `6/7/A/B/E/F`, `BANK` flips and **no math operation
//!       is launched**: all math-bank registers remain unchanged,
//!       `Status[7:4]` records the written low nibble, and `Status[3:0]`
//!       (`DIV_ZERO`, `OVERFLOW`, `ACTUAL_BUSY`, `SELECTED_BUSY`) are clear.
//!       A single-vector caller (such as Portfolio's `gMulVec3Mat33_F16` or
//!       `gMulVec3Mat33DivZ_F16`) issues `op 0` (`SWAP`) to read results from
//!       `B0`; a caller polling `Status[1]` (`ACTUAL_BUSY`) may also read
//!       `B1` directly without swapping (per `official` \[3] pp. 18–19; also
//!       shown in uncompiled `IF {FALSE}` routines at `hardmath_asm.s:1233–1325`).
//!     - *Emulator divergences on banking and `N`:* Opera
//!       (`opera_madam.c:927–1105`) models a single vector buffer plus a
//!       `tmpMO` staging copy and treats `0x0680:0x0684` (`N`) as unbanked;
//!       MAME (`3do_madam.cpp:2362–2476`) copies outputs through fixed
//!       `m_mult[24..31]` slots without full 12-word `B0`/`B1` remapping and
//!       treats `N` as unbanked. Official Green silicon banks all 12 words
//!       (`0x640/660/680` vs `0x650/670/690`), and Green Portfolio
//!       `gMulManyVec3Mat33DivZ_F16` (`hardmath_asm.s:523–558`) pairs every
//!       `op 3` with `op 0` (`SWAP`) so `B0` returns to the bank holding `N`
//!       (avoiding Green's divide-overlap erratum tracked in
//!       `OperamathRelease.doc` and `sysinfo.c:86`). Stage 2 implements full
//!       Green 12-word logical banking; Anvil unbanked-`N` overlap remains
//!       tracked under U-1035.
//!
//!     **Unified divider rule (`MATRIX_CTRL[5]` `Signdiv`, `MATRIX_CTRL[6]`
//!     `BIGNUM_EN`, and divide-by-zero across `op 3`, `op 8`, and `op C`;
//!     `official` \[2] §3.16.1 p. 90, \[3] pp. 18–19; `official (vendor
//!     source)` \[18] `mathfolio.c:318–322`, `testmat.c:109–194,283–315`):**
//!     Every hardware divide (`op 3` `N/Z`, `op 8` `1/W` and `1/H`, and
//!     `op C` `N/d`) reads 64-bit `N_64 = (N(MSB) << 32) | N(LSB)` from
//!     math-bank `+0x40:+0x44`, **leaves `+0x40` and `+0x44` unchanged**, and
//!     divides by a 32-bit divisor `d` (`Z'` for `op 3`, `WIDTH`/`HEIGHT` for
//!     `op 8`, word `+0x00` for `op C`) shifted left by 16 bits under
//!     `MATRIX_CTRL[5]` (`Signdiv`) and `MATRIX_CTRL[6]` (`BIGNUM_EN`):
//!     - **`Signdiv = 1` (signed, Portfolio default via `MathInit` `0x65`):**
//!       Interpret `N_64` as signed two's-complement `i64` and `d` as signed
//!       `i32`, forming signed denominator `denom = (d as i128) << 16`.
//!       - When `d != 0`: compute truncated-toward-zero quotient
//!         `q = (N_64 as i128) / denom`. If `q < -0x7FFF_FFFF` or
//!         `q > 0x7FFF_FFFF`, set `Status[2]` (`OVERFLOW`) and clamp to
//!         `-0x7FFF_FFFF` (`0x8000_0001`) or `+0x7FFF_FFFF` (`0x7FFF_FFFF`)
//!         when `BIGNUM_EN = 1`, or truncate to low 32 bits `(q as i32) as u32`
//!         when `BIGNUM_EN = 0`.
//!       - When `d == 0`: set `Status[3]` (`DIV_ZERO = 1`). When
//!         `BIGNUM_EN = 1`, emit `0x8000_0001` (`-BIGNUM`) if
//!         `(N_64 as i64) < 0` and `0x7FFF_FFFF` (`+BIGNUM`) if
//!         `(N_64 as i64) >= 0` (including `N_64 == 0 -> +0x7FFF_FFFF`); when
//!         `BIGNUM_EN = 0`, emit `0x0000_0000`.
//!     - **`Signdiv = 0` (unsigned):** Interpret `N_64` as unsigned `u64` and
//!       `d` as unsigned `u32`, forming unsigned denominator
//!       `denom = (d as u128) << 16`.
//!       - When `d != 0`: compute unsigned quotient
//!         `q = (N_64 as u128) / denom`. If `q > 0xFFFF_FFFF`, set `Status[2]`
//!         (`OVERFLOW`) and clamp to `0xFFFF_FFFF` when `BIGNUM_EN = 1`, or
//!         truncate to low 32 bits `q as u32` when `BIGNUM_EN = 0`.
//!       - When `d == 0`: set `Status[3]` (`DIV_ZERO = 1`). Emit `0xFFFF_FFFF`
//!         when `BIGNUM_EN = 1`, or `0x0000_0000` when `BIGNUM_EN = 0`.
//!     - Downstream multiplications after a divide (`X' * scale`, `Y' * scale`,
//!       `inv_w * inv_h`, `inv_* * delta`) always use the multiplier's signed
//!       32×32 → 64-bit Q16.16 path with signed `BIGNUM` clamping
//!       (`+0x7FFF_FFFF` / `0x8000_0001`) when `BIGNUM_EN = 1` (or low-32
//!       truncation when `BIGNUM_EN = 0`), setting `Status[2]` (`OVERFLOW`) on
//!       signed overflow.
//!
//!     **Exact MAC (`ops 1, 2, 4, 5`) and `op 3` (`3x3 MAC + N/Z`) scaling
//!     (`official` \[2] §3.16.1 p. 90, \[3] p. 18; `official (vendor source)`
//!     \[18] `hardmath_asm.s:502–585`, `hardmath.c:89–109`,
//!     `testmat.c:212–345`, `operamath.h:96–100`):**
//!     - **`op 1` (`4x4`), `op 2` (`3x3`), `op 4` (`4x1`), `op 5` (`1x1×4`):**
//!       Accumulate signed 32×32 products in 64 bits (Q32.32) and export
//!       Q16.16 `(acc >> 16)` (with signed `BIGNUM` clamp when `BIGNUM_EN = 1`)
//!       to math-bank `OUTX..W` (`+0x20..+0x2C`, with `op 2` leaving `OUTW`
//!       at `+0x2C` unchanged), matching Portfolio `testmat.c:212–280`
//!       (`ConvertF32_F16`). Official \[2] §3.16.1 p. 90 additionally notes
//!       32.32 extended outputs in `OUTX*..W*` (`+0x40..+0x4C`) for ops `1`,
//!       `4`, and `5` (exact extended-word split remains U-1035). Affine
//!       translate uses `4x4` with `W = 1` (`0x0001_0000`) or a software add
//!       after `3x3`.
//!     - **`op 3` (`3x3` with `N/Z` perspective scaling):** First compute the
//!       3×3 Q16.16 row products `(X', Y', Z')`. Read `N_64 = (N(MSB) << 32) | N(LSB)`
//!       from math-bank `+0x40:+0x44` (where a Q16.16 focal constant `n` in
//!       `N(MSB)` with `N(LSB) = 0` represents `n_q16 << 32`, i.e. **Q16.48**)
//!       and **leave `+0x40` (`N(MSB)`), `+0x44` (`N(LSB)`), `+0x4C`, and
//!       `+0x2C` unchanged** — `op 3` writes only `+0x48` (`N/Z`) in the
//!       extended group and MUST NOT overwrite `N` with extended products.
//!       Compute `scale_q16` via the unified divider rule above with `d = Z'`
//!       and write `scale_q16` to math-bank `+0x48` (`N/Z`), then compute
//!       `OUT_X = (X' * scale_q16) >> 16` (`+0x20`),
//!       `OUT_Y = (Y' * scale_q16) >> 16` (`+0x24`), and write `OUT_Z = Z'`
//!       (`+0x28`) (`official (vendor source)` \[18] `testmat.c:283–315`,
//!       `hardmath.c:89–109`, `operamath.h:96–100`).
//!       On **`Z' == 0`**, `Status[3]` (`DIV_ZERO = 1`) is set, `scale_q16`
//!       takes the exact unified zero-divisor result above (`0x8000_0001` for
//!       signed `N_64 < 0`, `0x7FFF_FFFF` for signed `N_64 >= 0` including
//!       `N_64 == 0`, `0xFFFF_FFFF` for unsigned, or `0x0000_0000` when
//!       `BIGNUM_EN = 0`) and is written to `+0x48`, `OUT_X` and `OUT_Y` are
//!       computed from that exact `scale_q16` (with normal `BIGNUM_EN` /
//!       `OVERFLOW` handling), `OUT_Z = 0` is written to `+0x28`, and
//!       `+0x40:+0x44` (`N`) remain unchanged.
//!       *Emulator divergences:* MAME (`3do_madam.cpp:2434–2459`) divides
//!       `N_64` by the unshifted Q32.32 accumulator `acc_z` (yielding Q16.16
//!       `n_z`), multiplies `(acc_x * n_z) >> 16` then `>> 16` on output, and
//!       sets `n_z = 0` on `acc_z == 0`; Opera (`opera_madam.c:981–1006`)
//!       divides `N_64` by Q16.16 `Z'` (yielding **Q32.32** `M`), shifts
//!       `(X' * M) >> 32`, and leaves `M = N_64` unscaled on `Z' == 0`. All
//!       three agree on the non-zero Q16.16 projection scale `(X' * n) / Z'`;
//!       dividing `N_64` by `Z'` and then shifting `(X' * quot) >> 16` is
//!       wrong by a factor of `2^16` (65,536×) and saturates projections to
//!       `BIGNUM`. Green silicon also exhibited an `op 3` divider glitch for
//!       `|Z'| >= 0x4000_0000` that Portfolio works around in software
//!       (`hardmath_asm.s:550–584`, `testmat.c:117,154`); Stage 2 does not
//!       emulate the broken silicon glitch.
//!
//!     **Exact `op 8` (`CCB_CONV`), `op 9` (`CCB_CONV_PREDIV`), and `op C`
//!     (`SHORT_DIV`) slots and formulas (`official` \[3] pp. 18–20 for
//!     opcodes `8`/`9`/`C` and register slots; `official (vendor source)`
//!     \[18] `testmat.c:109–194` `testdiv`/`testccb` formulas,
//!     `mathfolio.c:64–77`; uncompiled `IF {FALSE}` routines at
//!     `hardmath_asm.s:1233–1325` provide corroborating slot layout only, as
//!     `qdiv` triggers `#&3` rather than `#&C`):**
//!     - **`op 8` / `op 9` (CCB conversion):** Read `WIDTH`, `HEIGHT`,
//!       `X01`, `Y01` from `+0x00..+0x0C` and `X03`, `Y03`, `X0123`, `Y0123`
//!       from `+0x20..+0x2C`. For `op 8`, read `N_64` from `+0x40:+0x44`
//!       (leaving `+0x40:+0x44` unchanged) and compute `inv_w` (`d = WIDTH`)
//!       and `inv_h` (`d = HEIGHT`) via the unified divider rule above,
//!       writing `inv_w` to `+0x48` and `inv_h` to `+0x4C`; for `op 9`, read
//!       pre-loaded `inv_w` and `inv_h` from `+0x48/+0x4C` (leaving
//!       `+0x40..+0x4C` unchanged). Using those settled `inv_w` and `inv_h`
//!       values, compute `inv_hw = (inv_w * inv_h) >> 16`,
//!       `HDX = (inv_w * X01) >> 16`, `HDY = (inv_w * Y01) >> 16`,
//!       `VDX = (inv_h * X03) >> 16`, `VDY = (inv_h * Y03) >> 16`,
//!       `DDX = (inv_hw * X0123) >> 16`, `DDY = (inv_hw * Y0123) >> 16`
//!       (pure signed Q16.16 multiplies with normal `BIGNUM_EN`/`OVERFLOW`
//!       handling and no implicit `<< 4` / `<< 20` shifts; callers pre-shift
//!       Q12.20 operands or scale `N`). Write outputs into the math bank:
//!       `1/HW` at `+0x00`, `HDX`/`HDY` at `+0x08/+0x0C`, and
//!       `VDX`/`VDY`/`DDX`/`DDY` at `+0x20..+0x2C`, leaving `+0x04`
//!       (`HEIGHT`) unchanged. On `op 8` **`WIDTH == 0` and/or
//!       `HEIGHT == 0`**, set `Status[3]` (`DIV_ZERO = 1`), publish the exact
//!       unified zero-divisor quotient rule to `inv_w` (`+0x48`) when
//!       `WIDTH == 0` and/or `inv_h` (`+0x4C`) when `HEIGHT == 0` (computing
//!       any non-zero reciprocal normally), and compute all dependent outputs
//!       (`1/HW`, `HDX`, `HDY`, `VDX`, `VDY`, `DDX`, `DDY`) from those
//!       settled `inv_w`/`inv_h` values.
//!     - **`op C` (`SHORT_DIV`):** Read 64-bit numerator `N_64` from
//!       `+0x40:+0x44` and 32-bit divisor `d` from `+0x00` (`B0-X`). Compute
//!       the Q16.16 quotient via the unified divider rule above (`Signdiv`
//!       selects signed vs unsigned; on `d == 0`, set `Status[3]`
//!       `DIV_ZERO = 1` and publish the exact unified zero-divisor quotient),
//!       write it to math-bank `+0x48` (`N/Z`), and leave `+0x40:+0x44` (`N`)
//!       and all other slots unchanged.
//!     - **Completion and remaining unknowns:** Completion is polled via
//!       `0x07F8` (`Status[0]` selected busy / `Status[1]` actual busy), with
//!       no matrix interrupt line. Exact hardware tick counts, `4x4`/`4x1`/
//!       `1x1×4` extended-word split, rounding/zero-divisor silicon
//!       confirmation, and Anvil unbanked-`N` overlap remain U-1035/U-1036.
//!       \[2]\[3]\[7]\[8]\[18]
//!
//! 12. **DMA handoff (official).** A standard requester advances its
//!     current word address and decrements a count-minus-one length.
//!     On the final beat, a nonzero reload address installs the reload
//!     pair. A write to a current member clears its corresponding
//!     reload member on the following tick in the design. Negative
//!     length signifies exhaustion and a subsequent request faults.
//!     `SlipStream` capture counts scanlines instead of words. CEL fetch,
//!     video and PBUS have dedicated requesters and slot semantics.
//!     CLIO supplies direction and requests for its channels and owns
//!     interrupt pending/mask state. CLIO primary bits 12..15 report
//!     DSPP-to-RAM completions, 16..28 RAM-to-DSPP and 29 XBUS DMA.
//!     Secondary bit 0 is PBUS completion. DSPP input and expansion
//!     can select interrupt at DMA end or FIFO empty. XBUS arms via
//!     CLIO `0x0340_0304` bit 20 with MADAM 0x540/544 supplying the
//!     address/count. Opera drains inline and MAME schedules a burst
//!     over multiple callbacks. Extension/FMV channel completion bits
//!     and per-channel register masks remain U-1037. \[2]\[3]\[8]\[9]\[12]
//!
//! 13. **Arbitration and PBUS (official ownership, design priority, and
//!     settled Stage 2 channel-8 contract, U-1070).** MADAM handles
//!     player-port serial DMA on channel 8 (`0x0570` `PBUS_DST`, `0x0574`
//!     `PBUS_LEN` bytes-minus-4, `0x0578` `PBUS_SRC`; `0x057C` is DRAM
//!     refresh, not reload) gated by `MCTL[15]` (`PLAYXEN`), and reports
//!     completion to CLIO `INT1[0]` (`INT1_PLYINT`). The design
//!     prioritizes an already granted CEL writer until yield, then
//!     mid-line video where present, `SlipStream`/CLUT/start-video, refresh,
//!     control port, CLIO requests, the CEL fetcher, a new CEL writer
//!     request and the CPU. Interrupts can make the writer yield and allow
//!     the CPU between CLIO and CEL activity. CLIO's internal order and
//!     ties across clocks are U-1038.
//!
//!     **Official PBUS serial rate and Stage 2 pacing (`U-1070`):** Per
//!     the official Opera specification (\[2] §3.19 pp. 96–98, Errata
//!     DMA #2 p. 120), `PBCLK` issues a 16-scanline `VBlank` framing window
//!     (8 lines high / `~0.5 ms` latching `Load` at line 12, 8 lines low
//!     to line 19; `~1 ms` total, matching FZ-1's `~1000 us` slow clock)
//!     and shifts at **8 bits per horizontal scan line** (`7.94 us` NTSC /
//!     `8.00 us` PAL, **4 scan lines per 32-bit word**), shifting both
//!     incoming and outgoing 32-bit words **MSB-first (bit 31 first, bit 0
//!     last)**. The FZ-1 guide's `~12.7 us` print figure (\[1] §3-2
//!     p. 3-6) is an erratum that would push Portfolio's 200-byte (`0xC4`,
//!     50-word) transfer to `21.3 ms`, exceeding both NTSC (`16.65 ms`)
//!     and PAL (`20.0 ms`) fields. On the 25 MHz `B`-tick grid, Stage 2
//!     paces `Load` at **`12_500` clocks (`500 us`)** and serial bits at
//!     **`200` clocks (`8.0 us/bit`, `125 kHz`, `6_400` clocks / `256 us`
//!     ≈ 4 scan lines per word)** so a 50-word (`0xC4`) transfer commits
//!     Beat 49 (clearing `PLAYXEN`, storing `0xFFFF_FFFC` in `PBUS_LEN`,
//!     closing `frame_open`, and asserting `INT1[0]`) in `13.044 ms` and
//!     finishes shifting the trailing 32-bit outgoing word `0.256 ms` (~4
//!     scan lines) later at `13.300 ms`, well inside one NTSC field (and
//!     even 60 words / `240 B` completes in `15.860 ms`).
//!
//!     **Descriptor rewrites and `PLAYXEN` edges (`U-1070`):** Portfolio's
//!     `ControlPort` driver (`ControlPort.c:177-187,196-337` \[18]) writes
//!     `0x0570`, `0x0578`, `0x0574`, and `MCTL |= PLAYXEN` every `VBlank`
//!     (`INT_V1`, line 5–7, guarded by `(VCNT & 0xFF) <= 20`) without
//!     clearing `PLAYXEN` first, relying on hardware completion to have
//!     cleared `PLAYXEN` and set `PBUS_LEN = 0xFFFF_FFFC`. Clearing
//!     `PLAYXEN` or writing a negative `PBUS_LEN` (bit 31 set) cancels
//!     pending grants and closes `frame_open` so the next re-arm issues a
//!     fresh `Load`. Active-frame rewrites (`PLAYXEN == 1`, `PBUS_LEN >=
//!     0`, `frame_open == true`, prohibited by Errata DMA #6 p. 120)
//!     update aligned descriptors for subsequent beats without a mid-frame
//!     `Load`; re-arming during the 4-scanline tail waits for the wire to
//!     finish before opening a fresh `Load`. See `top-machine-tdo/src/pbus.rs`
//!     §§1–2 for the full Event Broker login/debounce audit and Opera/MAME
//!     divergences. \[1]\[2]\[3]\[7]\[8]\[18]
//!
//! 14. **SPORT / SVF windows, serial-clock gate, `ABORT` and `PRIV` contracts
//!     (official + vendor source, settled Stage 2 contract, U-1039).**
//!     CPU SVF (Special VRAM Function) access occupies `0x0320_0000..=0x032F_FFFF`.
//!     Decode `function = (offset >> 13) & 7`, 1-bit `set = (offset >> 11) & 1`
//!     (ignoring unused bit 12 and bits `[19:16]`), and 9-bit
//!     `page = (offset >> 2) & 0x1FF` (official \[2] §2.3.1 p. 21, \[3] §2.3
//!     p. 21). `Function 0` (`SPORT` read/write transfer) moves a 2 KiB page
//!     between the VRAM array and the Serial Access Memory (SAM): a read loads
//!     the SAM, and a write copies the SAM to the target page under the 32-bit
//!     CPU data mask (one bit enables replacement, zero preserves the old
//!     value). `Function 1` (`0x0320_2000`, Write Color Register) latches the
//!     32-bit flash color via a VRAM RAM-port cycle (`DSF = 1` on `CAS\`).
//!     `Function 2` (`0x0320_4000`, Flash Write) fills the target page from the
//!     latched flash color under the 32-bit data mask via the VRAM RAM port.
//!     `Function 3` (`0x0320_6000`, CAS-before-RAS feature reset) resets VRAM
//!     mode state via the RAM port on either VRAM set for both reads and writes
//!     without faulting (stock BIOS resets both banks at cold boot, official
//!     \[2] pp. 113–114, MAME \[8] `3do_m.cpp:169–171,211–212`). Clearing is a
//!     flash fill with zero and an all-ones mask. Copy/clone can reuse the
//!     captured SAM page for several writes, followed by a trailing `Function 0`
//!     read transfer to clear the VRAM write-transfer lock before serial
//!     clocking resumes (official \[2] §3.1.1 p. 33; official vendor source
//!     \[18] `sportxfer.s:117,189`).
//!
//!     **Serial-clock (`SPSC`, `ABORT` bit 8) gate per function (settled Stage 2
//!     contract):**
//!     - **Only `Function 0` (`Transfer`, read and write) is gated by VRAM
//!       serial clocks (`SC`) (`official` + `official (vendor source)`).**
//!       Attempting a CPU `Function 0` read or write while any active SC
//!       condition holds prevents the VRAM/SAM transfer, latches MADAM `ABORT`
//!       bit 8 (`SPSC`, `0x0100`, write-once until cleared), and asserts ARM60
//!       Data Abort (`CycleStatus::BusError` -> vector `0x0000_0010`) (official
//!       \[2] §2.4.1 pp. 26–27, §3.1.1 pp. 32–33, errata ABORT #3 pp. 119–120,
//!       \[3] pp. 11, 21; official vendor source \[18] `sportdev.c:52–53`
//!       fallback `[10, 13)`, `114–138` `SPORTFirqC` `VBlank` bounds, `314–326`
//!       `Function 0` queueing, `sportxfer.s:108–119,178–192`,
//!       `exceptions.c:230–231` `dumpbits` `ABT_SPSC` decode, `289–309`
//!       `cdataabort` supervisor abort entry, `45–73` `SuperHardReboot`).
//!     - **`Function 1` (`SetColor`), `Function 2` (`FlashFill`), and
//!       `Function 3` (`CbrReset`) are EXEMPT from the serial-clock (`SPSC`)
//!       gate (`official (vendor source)`, corroborated by \[2] §3.1.1.1 p. 33)**
//!       and MUST NOT latch `ABORT::SPORT_SERIAL` or assert ARM60 Data Abort
//!       when VRAM serial clocks run. All three execute on the VRAM RAM port
//!       without touching the SAM/serial port (\[2] §§2.3.1, 3.1.1, 3.1.1.1
//!       pp. 21, 32–33 contrast unrestricted flash write against `VBlank`-only
//!       `SPORT` transfers; the broader §2.4.1 pp. 26–27 "any CPU initiated
//!       SPORT request" wording is tracked as an official ambiguity in U-1039).
//!       Portfolio's SPORT driver confirms this directly: `FLASHWRITE_CMD`
//!       writes `SVF_WCR` (`0x0320_2000`, `Function 1`) and loops over `SVF_FW`
//!       (`0x0320_4000`, `Function 2`) immediately on the calling task's thread
//!       during active display without queuing for `VBlank`, whereas
//!       `SPORTCMD_COPY`/`CLONE` (`Function 0`) queue onto `INT_V1`
//!       (`SPORTFirqC`) and enforce `VCNT` bounds inside `VBlank` (official
//!       vendor source \[18] `sportdev.c:60–61,114–138,288–326`).
//!     - **`Functions 4..=7` (`Undocumented`):** Return non-faulting `Done`
//!       without SC gating or `PRIV` checks (unknown on silicon; Opera \[11]
//!       `opera_sport.c:201–204` aliases unknown writes to `Function 0`, MAME
//!       \[8] `3do_m.cpp:154–213` ignores them; tracked in U-1039).
//!     - **Sample timing and unambiguous boolean `SPSC` predicate:** Hardware
//!       evaluates `ABORT` during the granted bus cycle before committing the
//!       VRAM strobe and pulses ARM60 `ABORT` ending with `MCLK` (official \[2]
//!       §2.4.1 p. 26). Under `TopEmu`'s `grant -> effect -> end` model,
//!       `Function 0` samples the SC gate at `effect_tick` (before mutating
//!       VRAM/SAM) and faults with `ABORT::SPORT_SERIAL` + ARM60 Data Abort
//!       **iff** `bitmap_sc || clut_sc || slipstream_sc` holds (see `top-clio`
//!       §3 note 11 for the exact terms):
//!       - `bitmap_sc`: `MCTL[14]` (`VSCTXEN`) `&& vdlp_line_active && VDL_ENVIDDMA && !line_blank && hcnt in [vdlp_h_start, vdlp_h_start + active_dots)`.
//!       - `clut_sc`: `MCTL[13]` (`CLUTXEN`) during an active `HBlank` CLUT/VDL
//!         transfer beat (independent of `VSCTXEN`; evaluates `false` at CPU
//!         `effect_tick` under `TopEmu`'s atomic line-start VDL/CLUT capture so
//!         `VBlank` `Function 0` inside `sportlines = [7, 17)` with
//!         `VDL_ENVIDDMA = 0` never spuriously faults).
//!       - `slipstream_sc`: `MCTL[17]` (`SLIPXEN`) `&&` VDL bit 22 during an
//!         active `SlipStream` capture (`false` while `SlipStream` is unmodeled).
//!
//!       Exact sub-cycle grant-vs-strobe edges, `HBlank` CLUT/SC-arming windows,
//!       and the errata #3 stuck-FF hazard on mid-window `VSCTXEN`/`CLUTXEN`
//!       disable remain open in U-1039.
//!
//!     **VRAM coherence, `set = 1`, and per-function `PRIV` bit 4 (`PRIVINT`
//!     vs Data Abort) contract (settled Stage 2 contract):** `set = 0` always
//!     targets physical VRAM set 0 at byte offset `page * 2048` (`page << 11`),
//!     coherent with CPU VRAM accesses at `dram_end + page * 2048` under every
//!     `MSYSBits` configuration (for example, FZ-1 USA BIOS SPORT diagnostic
//!     offsets `0x2b4` and `0x598` decode to `function = 0`, `set = 0`, pages
//!     `0xAD` and `0x166`, physical VRAM offsets `0x05_6800` and `0x0B_3000`).
//!     Per-function `PRIV` bit 4 (`PRIV_SPORT_RANGE`) rules and precedence:
//!     - **Precedence (`Function 0`):** Evaluate `SPSC` **before**
//!       `PRIV_SPORT_RANGE`; if both apply on a `Function 0` access, `SPSC`
//!       aborts the CPU cycle immediately (`ABORT::SPORT_SERIAL` + ARM60 Data
//!       Abort) without latching `PRIV` bit 4.
//!     - **`Function 1` (`SetColor`) and `Function 3` (`CbrReset` R/W):**
//!       Ignore `set` for `PRIV` (never raise `PRIV_SPORT_RANGE`).
//!     - **`Functions 4..=7` (`Undocumented`):** Return `Done` (`CycleStatus::Ok`,
//!       read data `0`) without raising `PRIV_SPORT_RANGE`.
//!     - **`Function 0` (`Transfer` R/W) and `Function 2` (`FlashFill`):**
//!       On a retail 1 MiB fitted VRAM board, when `set < (MSYSBits & 7)` and
//!       `set = 1` (`MSYSBits[2:0] >= 2`), the access targets the unpopulated
//!       second VRAM bank and completes silently as `Done` (`CycleStatus::Ok`,
//!       read data `0`) without faulting or touching VRAM set 0. When
//!       `set >= (MSYSBits & 7)` (`set = 1` with `VRAMSIZE <= 1`, or `set = 0`
//!       with `VRAMSIZE == 0`), the access exceeds declared `VRAMSIZE`: per
//!       official \[2] §2.4.2 (p. 27), §5.1 (p. 110) and \[3] (pp. 11, 25),
//!       MADAM suppresses the transfer (no VRAM write and no SAM/`sport_sam_page`/
//!       `sport_sam_valid` mutation), latches **`PRIV` bit 4
//!       (`PRIV_SPORT_RANGE`, write-once until cleared by a write to `0x0024`)**,
//!       signals **`PRIVINT`** (`CLIOCODE` info 4 -> CLIO `BADBITS` bit 20 ->
//!       `INT1` bit 8 -> `nFIQ` if enabled), and completes the CPU cycle with
//!       **`CycleStatus::Ok`** (returning **`0`** on a suppressed `Function 0`
//!       read) — **without** latching `ABORT` bit 7 (`R26E`) or asserting ARM60
//!       Data Abort (confirmed by Portfolio's `BadBitHandler` FIQ handler in
//!       \[18] `exceptions.c:412–441`). *Divergence:* Opera \[11]
//!       (`opera_sport.c:43,187–205`, `opera_arm.c:2048–2054,2094–2100`) and
//!       MAME \[8] (`3do_m.cpp:144–214`) neither enforce the `SPSC` serial-clock
//!       gate nor raise `PRIVINT`, silently masking out bit 11 so `set = 1`
//!       wraps onto set 0; Opera also stores a live source address instead of a
//!       512-word SAM buffer.
//!
//!     **Audit of MADAM `ABORT` (`0x0020`) vs `PRIV` (`0x0024`) fault routing
//!     (official \[2] §§2.4–2.4.3 pp. 25–28, \[3] p. 11; vendor source \[18]
//!     `exceptions.c:200–244,289–340,412–441`; Opera \[11], MAME \[8]):**
//!     On Green silicon, implemented `ABORT` (`0x0020`) bits are write-once
//!     (first fault latched until cleared by any CPU write to `0x0020`) and
//!     prevent the offending CPU cycle; in `TopEmu`'s Stage 2 contract below,
//!     MADAM latches the bit and asserts ARM60 Data Abort (`CycleStatus::BusError`)
//!     **only** for the bits marked `Latch + ARM Data Abort` (bits 1, 2, 3, 5,
//!     8 on `Function 0` only, and 9), while leaving bits 0, 7, 10, 11, and 12
//!     non-aborting per emulator consensus or open unknowns:
//!
//!     ```text
//!     Bit  Name     Official Green (CPU Abort)          Opera / MAME              TopEmu Stage 2 contract
//!     0    ROMF     Video DMA during ROM read (retry)   Not modeled               Not modeled (consensus)
//!     1    ROMW     CPU write to ROM aperture           Ignored (no abort)        Latch + ARM Data Abort
//!     2    CLIOT    CLIO / XBUS CREADY timeout          ARM Data Abort (both)     Latch + ARM Data Abort (consensus)
//!     3    HARDU    User-mode access to hardware        Not modeled               Latch + ARM Data Abort (MMIO/SVF)
//!     4    SYSRAMU  Obsolete (Blue only, GONE)          Not modeled               Unused
//!     5    FENCEV   User write to fenced RAM            Not modeled               Latch + ARM Data Abort
//!     6    VPR      Virtual page (unimpl. on Green)     Not modeled               Unused on Green
//!     7    R26E     Out of 26-bit / declared RAM range  0xBADACCE5 (no abort)     No abort on RAM probe (board.rs #1);
//!                                                                                 NEVER set for SVF PRIV_SPORT_RANGE
//!     8    SPSC     Function 0 SPORT during active SC   Not modeled               Latch + ARM Data Abort (Func 0 ONLY;
//!                                                                                 Func 1/2/3 exempt)
//!     9    BITE     CPU byte write to MADAM/CLIO/SVF    Ignored (no abort)        Latch + ARM Data Abort
//!     10   BADDEC   Bad hardware decode                 0xBADACCE5 (no abort)     0xBADACCE5 fallback (U-1003)
//!     11   ARPS     CPU Regis/PIP access while SPRON    Not modeled               Unenforced pending U-1025
//!     12   BWACC    Word access with A[1:0] != 0        ARM60 rotate (no abort)   ARM60 rotate (U-1002)
//!     ```
//!
//!     Conversely, all `PRIV` (`0x0024`) bits `[6:3]` (`PRIV_DMA_VRAMSIZE`,
//!     `PRIV_SPORT_VRAMSIZE`, `PRIV_REGIS_VRAMSIZE`, `PRIV_REGIS_MATH`)
//!     suppress the offending transfer, latch write-once in `PRIV`, and signal
//!     CLIO `BADBITS[20]` (`PRIVINT` -> `INT1[8]` `nFIQ`) without ever
//!     asserting ARM60 Data Abort. The timing table gives 7/6 ticks for
//!     `Function 0` SPORT read/write and 7 ticks per page with forced page
//!     break for `Function 2` flash fill. Exact SC-gate edges, SAM retention
//!     across commands, and `set = 1` silicon probing remain U-1039.
//!     \[2]\[3]\[8]\[10]\[11]\[18]
//!
//! 15. **VDL sequencing (official plus reference fallback).** The
//!     MADAM transfer side fetches a CLUT/bitmap control header and
//!     delivers ordered commands in `HBlank`. The forced transfer uses
//!     the head at 0x580. The vendor describes prefetch near the end
//!     of line 5 (NTSC fields 1/3) or line 4 (fields 2/4), with changed
//!     output first possible on line 6 in both cases. Opera
//!     models one effective load boundary on line 5 or line 8 after
//!     PAL selection latches. Relative links use bit 18 set and
//!     a base of entry start + 16 in Opera, matching the first
//!     optional word. The SDK bit polarity wording conflicts with
//!     the vendor and patent. Load pointers only when requested. Begin
//!     a low-resolution row-pair walk with increments of +2 then
//!     +4*modulo-2, alternating the two packed halves. In high-vertical
//!     mode add 4*modulo per field line and preserve the selected half.
//!     The previous path either increments independently or inherits the just-used
//!     current pointer. A control word can disable bitmap DMA while
//!     VDL state and the line counter still advance. MAME ignores
//!     relative links and previous pointers, limits commands to 34
//!     and chains zero-persistence entries without consuming a line.
//!     The vendor and Opera both hold at zero persistence until the
//!     next forced transfer. SDK zero-through-field can involve OS
//!     preprocessing. Keep entries within a physical VRAM set. Vendor
//!     errata report an empty command section failure and advise two
//!     E1 no-ops. They give a limit of 50 total words with a lower
//!     `SlipStream` capture limit, whereas Portfolio says up to 34
//!     command words. Opera groups E0 and E1 under background writes
//!     and omits the high-vertical address step. U-1040 covers revision
//!     differences and the exact fetch and latch bounds.
//!     \[2]\[5]\[6]\[8]\[9]
//!
//! 16. **CLIO color and interpolation (official pipeline).** Three
//!     independently addressed 32x8 LUTs and a separate RGB background
//!     register resolve framebuffer components. Current and previous
//!     lines use distinct banks. Copy the current palettes/background
//!     to the previous bank after a line, then apply new commands to
//!     current. Zero pen maps to background, testing blue bit 0 only
//!     when it is a color bit. With bypass enabled, framebuffer bit 15
//!     selects the window path, where each five-bit pen occupies the
//!     upper five bits of an eight-bit channel. Low bits are zero,
//!     replicated high bits, or video-clock PRNG bits. V/H are normally
//!     bits 15/0, optionally swapped. Subposition selector values are
//!     zero, one, framebuffer, retain. Blue LSB selector values are
//!     zero, framebuffer bit 5, bit 0, retain per the hardware manual.
//!     The community summary's patent column reverses the two live-bit
//!     choices. CLIO applies distance weighting to the resulting
//!     RGB888 values at the output grid, using horizontal neighbours
//!     and independently supplied current/previous lines. It inhibits H
//!     interpolation at the first and last pixel and admits a one-line
//!     vertical override. With two axes enabled, the documented NTSC
//!     320x240 source projects to 640x480 across two fields. Points
//!     use V/H positions within each source pixel cell. The internal
//!     weights, tie and rounding rules are U-1041. Opera's stock host
//!     renderer resolves one framebuffer line at a time without this
//!     interpolation, and its high-resolution planes are a rendering
//!     option. MAME routes data through an encoder helper without
//!     the full interpolation/latch behavior. \[1]\[2]\[5]\[6]\[8]\[9]
//!
//! 17. **Overlay and background (official modes).** Separate normal
//!     and bypass-window control fields allow independent interpolation.
//!     Background-detect and force-transparent control the video key.
//!     `SlipStream` supplies digital RGB888 before the interpolator.
//!     It supplies each current-field output slot to either input
//!     line when that input is transparent. With external composite
//!     selected, the encoder handles keying. The CLIO interpolation
//!     path can replicate the adjacent opaque color towards the
//!     transparent position. The signal, default seed and behavior
//!     with missing external inputs are U-1042. Incoming overlay data
//!     and video randomness must be deterministic external inputs or
//!     emulated clocked state. \[2]\[5]\[6]
//!
//! 18. **Raster counts (official clocks, nominal standard geometry).**
//!     NTSC FZ-1 uses 24.5454 MHz video clocks, 12.2727 MHz RGB dots,
//!     1560 video clocks = 780 dots per full line, with 640 image dots
//!     and 240 image lines per normal field (lines 22 through 261 in
//!     the vendor's 1-based numbering). The interlaced signal
//!     has 525 lines per two fields (262.5 lines per field, including
//!     each half-line phase), nominally 60000/1001 fields/s.
//!     PAL FZ-1 uses 29.5 MHz video clocks and 14.75 MHz RGB dots.
//!     At 15,625 lines/s this yields 1888 video clocks = 944 RGB dots
//!     per full line, 625 lines per two fields (312.5 per field) and
//!     50 fields/s. PAL profiles in Opera crop 288 lines with 320/384
//!     source samples (640/768 output dots at horizontal doubling).
//!     The earlier vendor discussion of 1592/1593 system ticks is
//!     about a superseded timing design, not the 780-dot RGB bus.
//!     MAME approximates whole fields with 263/313 lines and clocks
//!     its horizontal raster at twice the RGB dot rate. Opera uses
//!     263/312 whole lines. Use the actual parity-resolved raster in
//!     canonical output. Exact production PAL/NTSC apertures, counter
//!     origin, progressive variants, and latch edges are U-1043.
//!     \[1]\[2]\[8]\[9]\[15]
//!
//! 19. **Ownership verdict and native video code (official pins,
//!     `TopEmu` representation).** Put VDLP command interpretation,
//!     CLUTs, overlay selection, interpolation and pixel emission in
//!     the CLIO side (`top-clio`, with VDLP as an internal device).
//!     Keep CCBs, bitmap rendering, DMA stack, memory grants and
//!     VRAM SAM control in `top-madam`. The discrete FZ-1 schematic
//!     connects the serial VRAM bus to CLIO and CLIO's three 8-bit
//!     outputs to the encoder. MAME's MADAM-side VDL sequencer and
//!     AMY helper divide software responsibilities differently. For
//!     stock local scanout emit one `PixelCode` per encoder input dot,
//!     RGB888 in bits 23–0, CLIO tag 14 in bits 24–30 and blank in bit 31.
//!     Sample after CLUT/bypass, digital overlay and H/V
//!     interpolation, at the CLIO encoder interface. VID2 hashes the
//!     word big-endian (tag and blank, R, G, B) in the emitted span with native
//!     raster position, period and field parity. Include borders
//!     inside the aperture. CVBS, analog gamma, host presentation,
//!     artificial upscaling and deinterlacing come after this tap. On
//!     Anvil the equivalent tap is internal to the integrated part.
//!     Extension inputs or encoder key flags that alter the stock
//!     interface require U-1042/U-1044 evidence and a versioned
//!     extension to the representation. \[1]\[2]\[8]\[16]\[17]
//!
//! # Known unknowns
//!
//! - U-1025 — Revision-specific MADAM register, fence and MMU decode.
//! - U-1026 — CPU RAM row and wait timing across access types.
//! - U-1027 — Refresh phase and row/plane routing.
//! - U-1028 — CEL list edge cases and skipped state.
//! - U-1029 — Packed row boundaries and low-depth LRFORM.
//! - U-1030 — PLUT loads and decoder edge cases.
//! - U-1031 — PIXC arithmetic and V/H substitution edge cases.
//! - U-1032 — CEL corner precision, clipping and write ties.
//! - U-1033 — CEL fetch, render and pause latency.
//! - U-1034 — RAM write and SAM/CPU/DMA visibility edges.
//! - U-1035 — Matrix extended-word split (`4x4`/`4x1`/`1x1×4`), rounding and
//!   divide-by-zero silicon confirmation, and Anvil unbanked-`N` overlap
//!   (Green 12-word `BANK` remapping and `op 3`/`8`/`9`/`C` fixed-point,
//!   `Signdiv`, and `BIGNUM` contracts settled).
//! - U-1036 — Matrix hardware tick counts and busy/publish edges (`0x07FC`
//!   `BANK` flip, `op 8`/`9`/`C` slots and formulas, and `op D`/reserved
//!   no-ops settled).
//! - U-1037 — DMA register masks, reload and completion semantics.
//! - U-1038 — Grant ties and PBUS serial completion.
//! - U-1039 — SPORT gate timing, `SPSC`/`PRIVINT` routing, and SAM semantics.
//! - U-1040 — VDL zero persistence, fetch phase and control latches.
//! - U-1041 — Cornerweight interpolation coefficients and rounding.
//! - U-1042 — Bypass PRNG and SlipStream/key behavior.
//! - U-1043 — Raster apertures and parity boundaries.
//! - U-1044 — Integrated and external video routing and native tap.
//!
//! # References
//!
//! 1. Panasonic, [FZ-1 Technical Guide](https://3dodev.com/_media/documentation/manuals/panasonic_fz-1_-_technical_guide_us.pdf),
//!    pp. 1-1, 3-1–3-7 (§3-2 Control Pad) and Appendix A (§4-4). [FZ-1 Service Manual](https://3dodev.com/_media/documentation/manuals/panasonic_fz-1_-_service_manual.pdf),
//!    §§1-4–1-5, and [Main Logic Board supplement](https://3dodev.com/_media/documentation/manuals/panasonic_fz-1_-_service_manual_supplement_-_main_logic_board.pdf),
//!    schematic and parts list. Official retail board evidence.
//! 2. The 3DO Company, [Opera Hardware Specification](https://3dodev.com/_media/documentation/hardware/opera/opera_-_specification_1993-08-18_.pdf),
//!    scan with 1993-11-16 footer. §§2.2–2.5 (pp. 15–29), 3.1–3.3
//!    (pp. 30–38), 3.6–3.9 (pp. 44–69), 3.11 (pp. 69–73),
//!    3.15–3.21 (pp. 78–103, incl. §3.16 Hardware Math Assistance p. 90,
//!    §3.19 Control Port pp. 96–102),
//!    appendix performance and errata (pp. 117–120). Official design
//!    evidence, including provisional and superseded material.
//! 3. The 3DO Company, [Opera Hardware Addresses](https://3dodev.com/_media/documentation/hardware/opera/opera_-_hardware_addresses_1993-10-20_.pdf),
//!    scan with 1993-11-16 footer, §§2.1–2.3 pp. 7–21 (incl. Hardware
//!    Multiplier pp. 18–20) and CLIO interrupt (p. 24) and DSPP register
//!    chapters. Official revision-specific map.
//! 4. The 3DO Company, Portfolio 2.5 Graphics Programmer's Guide,
//!    [CEL pipeline](https://ext.3dodev.com/3DO/Portfolio_2.5/OnLineDoc/DevDocs/ppgfldr/ggsfldr/gpgfldr/3gpga.html),
//!    [The Projector](https://ext.3dodev.com/3DO/Portfolio_2.5/OnLineDoc/DevDocs/ppgfldr/ggsfldr/gpgfldr/3gpge.html),
//!    [CCB and PIXC](https://ext.3dodev.com/3DO/Portfolio_2.5/OnLineDoc/DevDocs/ppgfldr/ggsfldr/gpgfldr/5gpgc.html),
//!    and [Pixel decoder](https://ext.3dodev.com/3DO/Portfolio_2.5/OnLineDoc/DevDocs/ppgfldr/ggsfldr/gpgfldr/3gpgc.html).
//! 5. The 3DO Company, [US 5,502,462, Display list management](https://patents.google.com/patent/US5502462A/en),
//!    Fig. 1B and tables 5–8. Patent describes design intent.
//! 6. 3DO Development Repo, [VDLP](https://www.3dodev.com/documentation/hardware/opera/vdlp)
//!    and [NTSC vs PAL](https://www.3dodev.com/documentation/hardware/opera/ntsc_vs_pal).
//!    Crosswalk of patent, SDK and community observations.
//! 7. [Opera libretro at ad9d717a44076282f059830ddf52f716bbd844d2](https://github.com/libretro/opera-libretro/tree/ad9d717a44076282f059830ddf52f716bbd844d2),
//!    `libopera/opera_mem.c:98–159` (`MSYSBits` stock encoding),
//!    `libopera/opera_madam.c:61–247` (CEL fields),
//!    `libopera/opera_madam.c:399–563` (registers, busy estimate),
//!    `libopera/opera_madam.c:821–1186` (layout, `STATBITS` 884–896, matrix 899–1105, read-only `MADAMREV`/`MSYSBits` 1047–1053, XY register persistence 1156–1186),
//!    `libopera/opera_madam.c:1189–1486` (list and PBUS),
//!    `libopera/opera_madam.c:1489–2006` (init including `MSYSBits` 1506, decoder/TLLSB/black 1549–1648, PIXC 1756–2006),
//!    `libopera/opera_madam.c:2016–2887` (rows, LRFORM, Regis XYPOS write-back and local HDX/HDY stepping 2087–2090,2324,2408–2426,2536–2537,2588,2832–2833,2868, soft reset 2881–2887),
//!    and `libopera/opera_madam.c:2892–3687` (projection paths, `QuadCCWTest` 2892–2931, `TestInitVisual` 2940–3099, `_rasterize_arbitrary` 3371–3603, `TexelFacing`/`TexelDrawArbitrary` 3608–3687).
//! 8. [MAME at 043dda967f580d5d926124c2f866b9e5ce46f663](https://github.com/mamedev/mame/tree/043dda967f580d5d926124c2f866b9e5ce46f663/src/mame/misc),
//!    `src/mame/misc/3do.cpp:154–167,364–405,428–475,538–540,577–607`,
//!    `src/mame/misc/3do_m.cpp:144–214` (SVF/SPORT, CBR 169–171,211–212),
//!    `src/mame/misc/3do_madam.h:40–42,110–145`,
//!    `src/mame/misc/3do_madam.cpp:62–63,123–456,468–595,605–733,744–785,789–1369,1808–1826,2359–2477` (CEL 789–1369, format table 1808–1826, matrix 2362–2477),
//!    and `src/mame/misc/3do_amy.cpp:39–167`.
//! 9. Opera at the same pin, `libopera/opera_vdlp.c:27–201,254–400,646–795,826–895`,
//!    `libopera/opera_region.c:6–68`, `libopera/opera_timing.h:4–8`,
//!    and `libopera/opera_clio.c:376–459`.
//! 10. The 3DO Company, Portfolio 2.5,
//!     [SPORT transfer scheduling](https://3dodev.com/documentation/development/opera/pf25/ppgfldr/ggsfldr/gpgfldr/sport_transfers_to_the_frame_buffer)
//!     and [copy, clone and fill](https://3dodev.com/documentation/development/opera/pf25/ppgfldr/ggsfldr/gpgfldr/refreshing_backgrounds_with_sport_transfers).
//! 11. Opera at the same pin, `libopera/opera_sport.c:39–66,176–206`,
//!     `libopera/opera_arm.c:2034–2105`.
//! 12. 3DO Development Repo, [MADAM](https://3dodev.com/documentation/hardware/opera/madam),
//!     [memory mappings](https://www.3dodev.com/documentation/hardware/opera/memory_mappings),
//!     and [terminology](https://www.3dodev.com/documentation/terminology_and_specifications).
//! 13. The 3DO Company, [US 5,572,235, Method and apparatus for processing
//!     image data](https://patents.google.com/patent/US5572235A/en),
//!     Figs. 3–4 and the CCB load and image area processing descriptions.
//! 14. `TopEmu` [M-3DO decision D1](https://plans.paulo.dev/p/m-3do-3do-interactive-multiplayer-cf4ba76b)
//!     and [reference settings](../../../docs/process/CLEAN-ROOM.md).
//!     At the Opera pin `libretro_core_options.c` exposes no historical
//!     per-title toggles. Keep Crash 'n Burn, `DinoPark` Tycoon, Microcosm,
//!     Alone in the Dark and Samurai Shodown overrides off on revisions
//!     that expose them. Stock CPU/CEL speed, stock matrix and CLUT paths
//!     and a fixed seed apply to future comparison traces.
//! 15. Panasonic, [FZ-1 Service Manual, NTSC/PAL clock tree](https://markfixesstuff.com/wp-content/uploads/2026/11/Panasonic-3DO-FZ-1-Service-Manual.pdf#page=7),
//!     §1-5. PAL dot/line count is derived from the published pixel clock
//!     and standard line cadence.
//! 16. `TopEmu` [ADR-0005](../../../docs/adr/0005-presentation-enhancement-integrity.md),
//!     §§3.1, 6, and `crates/top-bus/src/av.rs:7`.
//! 17. Panasonic, [FZ-10 European Service Manual](https://3dodev.com/_media/documentation/manuals/panasonic_fz-10_-_service_manual_eu.pdf),
//!     IMD9504003C2, system block description and Anvil pinout.
//! 18. The 3DO Company, [Portfolio source, public mirror](https://github.com/trapexit/portfolio_os/tree/bee7b0c8e4287083c73cb5497b658880c9e7af8e),
//!     at `bee7b0c8e4287083c73cb5497b658880c9e7af8e`,
//!     `src/includes/madam.h:95–130,216–350,664`, `src/kernel/mem.c:314–386`,
//!     `src/kernel/includes/clio.h:346–362`,
//!     `src/kernel/sysinfo.c:85–87`,
//!     `src/kernel/exceptions.c:45–73,199–244,289–340,412–441`,
//!     `src/kernel/firq.c:71,262–280,370–385,489–535,1270–1375`,
//!     `src/app/oper/ControlPort.c:153–469`,
//!     `src/input/EventBroker.c:225–280,485–500,640–760,1249–1285,1574–2160`,
//!     `src/input/ControlPadDriver.c:100–266`,
//!     `src/app/oper/sportdev.c:52–61,114–138,288–326`,
//!     `src/app/oper/sportxfer.s:108–119,178–192`,
//!     `src/app/oper/ramdevice.c:248–275,417–466,585–599`,
//!     `src/kernel/main.c:353–383`,
//!     `src/graphics/intgraf.c:815–925` (`SWIDrawCels` 817–896, `MapCel` 903–922),
//!     `src/graphics/lib/fastmapcel.s:56–297`,
//!     `src/libs/operamath/hardmath_asm.s:90–135,193–235,310–355,433–642,828–895,976–1330`,
//!     `src/libs/operamath/hardmath.c:73–115,321–335`,
//!     `src/libs/operamath/mathfolio.c:64–77,245–265,318–323`,
//!     `src/libs/operamath/testmat.c:109–345`,
//!     `src/libs/operamath/OperamathRelease.doc`,
//!     `src/libs/operamath/includes/operamath.h:96–105`,
//!     and `src/dipir/dipirutils.c:43–83`. Official vendor source.
//! 19. The 3DO Company, [WO1994010642A1, spryte engine and its control
//!     blocks](https://patents.google.com/patent/WO1994010642A1/en), the
//!     description of the PIP load ("four PIP words will be loaded for
//!     BPP = 0, 1 or 2"). Patent describes design intent.
//!
//! **Provenance.** Research consulted public copies of
//! vendor manuals, SDK documentation, patents, Portfolio vendor sources,
//! and the pinned Opera and MAME source listed above. Source inspection
//! only, with no emulator runs or console measurements. FreeDO/4DO and
//! Phoenix were not used as independent evidence. The Stage 1 researchers
//! who authored and updated this specification (including the `U-1001` /
//! cold-boot POST update, the `U-1039` SPORT/SVF/`ABORT`/`PRIV` update,
//! the `U-1070` PBUS channel-8 timing/DMA update, and the Need for Speed
//! Matrix/CEL audit) read pinned Opera, MAME, and Portfolio
//! source. They may also implement the MADAM, board memory decode, PBUS DMA,
//! CEL, matrix, or VDLP behaviour covered here. Implementation proceeds
//! from this spec and project tests under the clean-room policy.

#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic)]

mod audio_dma;
pub mod cel;
pub mod matrix;
mod pbus_dma;
mod ram;
mod regs;
pub mod sport;
pub mod state;
pub mod vdl_dma;

#[cfg(test)]
mod tests;

pub use audio_dma::{
    AUDIO_BURST_WORDS, AUDIO_DMA_IDLE, AUDIO_INTER_BURST_B_TICKS, AudioDmaBeat, AudioDmaDirection,
    EI_CHANNEL_COUNT, EO_CHANNEL_COUNT, EO_CRC_BASE, is_audio_crc,
};
pub use cel::{
    CEL_BURST_MAX, CEL_CCB_FETCH_B_TICKS, CEL_CCB_SETUP_B_TICKS, CEL_CLIPPED_B_TICKS,
    CEL_PACKED_EOL_B_TICKS, CEL_PACKED_PKT_HDR_B_TICKS, CEL_PACKED_ROW_HDR_B_TICKS,
    CEL_PACKED_TRANSPARENT_PKT_B_TICKS, CEL_PIXEL_READ_B_TICKS, CEL_PIXEL_WRITE_B_TICKS,
    CEL_TRANSPARENT_B_TICKS, CelCommitOutcome, CelCornerEngineMode, CelDraw, CelEndRecord,
    CelFbRead, CelFetchRecord, CelFetchWord, CelPacketMode, CelPhase, CelPixelCommit, CelRmwState,
    CelRun, CelSnapshot, CelTimingPolicy, CelWindow, FAST_CEL_CCB_FETCH_B_TICKS,
    FAST_CEL_PIXEL_READ_B_TICKS, MAX_CEL_DELAY_B_TICKS, MAX_CEL_FETCH_WORDS, PRIV_CEL_ARITH,
    PRIV_CEL_RANGE, ccb_flags, cel_corner_engine_mode, cel_ctl0, cel_status, decode_regctl0_width,
};
pub use matrix::{
    MATRIX_BIGNUM_NEG, MATRIX_BIGNUM_POS, MAX_MATRIX_DELAY_B_TICKS, MatrixPhase, MatrixSnapshot,
    matrix_ctrl, matrix_op, matrix_status,
};
pub use pbus_dma::PbusBeat;
pub use ram::{RamAddress, RamLayout};
pub use regs::{MadamBusRegion, abort, mctl};
pub use sport::{
    PRIV_SPORT_RANGE, SAM_KEY, SAM_LINE_BYTES, SAM_LINE_PIXELS, SAM_MEM_LEN, SAM_PAGE_BYTES,
    SAM_PAGE_WORDS, SAM_SPORT_OFFSET, SAM_VDL_CURR_OFFSET, SAM_VDL_PREV_OFFSET, SportFunction,
    SportOutcome, SportRequest, VRAM_PAGE_COUNT,
};
pub use state::{COLD_MSYSBITS, COLD_PBUS_LEN, MadamRevision, MadamState};
pub use vdl_dma::{
    MAX_VDL_ENTRY_WORDS, VdlDmaSnapshot, VdlFetchRecord, VdlRowCapture, read_sam_row_pixel,
};

use top_state::StateError;

/// Savestate chunk tag.
pub const CHUNK: [u8; 4] = *b"MADA";
/// Savestate chunk version.
pub const VERSION: u16 = 9;
/// MADAM register window size in bytes (`0x0330_0000..=0x0330_07FF`).
pub const WINDOW_SIZE: u32 = 0x800;

/// MADAM chip-local state and register interface.
///
/// The board owns physical DRAM/VRAM storage, bus decode, and fault delivery
/// to the ARM60 core.
pub struct Madam {
    state: MadamState,
    cel_timing: CelTimingPolicy,
    /// Whether the CEL shape may have changed since the engine took up its
    /// current quad. Only saves work, so no state holds it: a loaded machine
    /// starts with `true`.
    shape_moved: bool,
}

impl Madam {
    /// Initializes a cold retail MADAM instance for `revision` with `Exact` CEL timing.
    #[must_use]
    pub const fn power_on(revision: MadamRevision) -> Self {
        Self::power_on_with_cel_timing(revision, CelTimingPolicy::Exact)
    }

    /// Initializes a cold retail MADAM instance for `revision` with `cel_timing`.
    #[must_use]
    pub const fn power_on_with_cel_timing(
        revision: MadamRevision,
        cel_timing: CelTimingPolicy,
    ) -> Self {
        Self {
            state: MadamState::power_on(revision),
            cel_timing,
            shape_moved: false,
        }
    }

    /// Returns the active CEL timing policy (`Exact` or `Fast`).
    #[must_use]
    pub const fn cel_timing(&self) -> CelTimingPolicy {
        self.cel_timing
    }

    /// Returns the complete scalar state.
    #[must_use]
    pub const fn state(&self) -> &MadamState {
        &self.state
    }

    /// Constructs a MADAM instance from a saved scalar block with `Exact` CEL timing.
    ///
    /// # Errors
    /// Returns [`StateError::InvalidScalar`] if a saved register or counter is
    /// out of range.
    pub fn from_state(state: MadamState) -> Result<Self, StateError> {
        Self::from_state_with_cel_timing(state, CelTimingPolicy::Exact)
    }

    /// Constructs a MADAM instance from a saved scalar block with `cel_timing`.
    ///
    /// # Errors
    /// Returns [`StateError::InvalidScalar`] if a saved register or counter is
    /// out of range.
    pub fn from_state_with_cel_timing(
        state: MadamState,
        cel_timing: CelTimingPolicy,
    ) -> Result<Self, StateError> {
        state.validate()?;
        Ok(Self {
            state,
            cel_timing,
            shape_moved: true,
        })
    }

    /// Replaces the chip state after validation.
    ///
    /// # Errors
    /// Returns [`StateError::InvalidScalar`] if a saved register or counter is
    /// out of range.
    pub fn load_state(&mut self, state: MadamState) -> Result<(), StateError> {
        state.validate()?;
        self.state = state;
        self.shape_moved = true;
        Ok(())
    }

    /// Validates the live chip state against its documented register bounds.
    ///
    /// # Errors
    /// Returns [`StateError::InvalidScalar`] if a register or counter is out
    /// of range.
    pub fn validate(&self) -> Result<(), StateError> {
        self.state.validate()
    }
}
