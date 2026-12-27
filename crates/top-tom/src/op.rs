//! # Tom Object Processor, video time base and colour
//!
//! **Used in:** Atari Jaguar NTSC and PAL, with or without Jaguar CD. (official \[1])
//!
//! ## Overview
//!
//! A video display-start event exchanges two 360 × 32-bit line buffers, starts
//! pixel output from the completed buffer and initializes a new OP pass from
//! OLP into the other buffer. The OP fetches 64-bit phrases on the system bus.
//! Each reachable bitmap contributes at most one destination row per pass.
//! The program can mix bitmaps with flow control and interrupts. Draw order is
//! traversal order. The accumulated native pixels go to the video colour path.
//! (official \[1])
//!
//! ## Register map
//!
//! CPU byte addresses below are offsets from `F00000`. Timing register access
//! is as documented, with reference readback exceptions in notes 9 and 11.
//!
//! | Offset | Access | Fields or effect (official \[1]) |
//! |---|---|---|
//! | `04` HC | R/W (test writes) | 9:0 video tick within halfline, 10 second-half tag |
//! | `06` VC | R/W (test writes) | 10:0 halfline count, 11 field tag |
//! | `08,0A` LPH, LPV | R | Light-pen horizontal and vertical latches |
//! | `10,12,14,16` OB0–3 | R | Four words of latched object |
//! | `20,22` OLP | W | Start address, low word first (reference \[2]) |
//! | `26` OBF | W | Bit 0 branch flag. Write releases suspended OP |
//! | `28` VMODE | W | 0 VIDEN, 2:1 MODE, 3 GENLOCK, 4 INCEN, 5 BINC, 6 CSYNC, 7 BGEN, 8 VARMOD, 11:9 PWIDTH |
//! | `2A,2C` BORD1/2 | W | Border, bytes G:R and low byte B |
//! | `2E` HP | W | 10-bit horizontal half-period |
//! | `30,32,34,36` HBB/HBE/HS/HVS | W | Horizontal blank begin/end, sync start and vertical sync pulse end |
//! | `38,3A,3C` HDB1/HDB2/HDE | W | Two display-start compares, display end |
//! | `3E,40,42,44` VP/VBB/VBE/VS | W | Vertical period, blank begin/end, sync begin |
//! | `46,48,4A,4C,4E` VDB/VDE/VEB/VEE/VI | W | OP vertical enable begin/end, vertical equalization begin/end, interrupt compare |
//! | `50,52` PIT0/1 | W | 16-bit prescaler and divider reload (reference readback below) |
//! | `54,58` HEQ/BG | W | Horizontal equalization pulse end, native 16-bit background |
//! | `E0,E2` INT1/2 | R/W, W | CPU interrupt control and resume |
//! | `400–5FE,600–7FE` CLUT A/B | R/W | 256 big-endian 16-bit entries each. Writes update both, reads select a bank |
//! | `800–D9E,1000–159E,1800–1D9E` | R/W | 16-bit buffer A, B and current write buffer. Add `8000` for 32-bit writes |
//!
//! ## Behaviour and quirks
//!
//! 1. **Fetch and writeback.** Latch the vertical count for the pass and start
//!    at phrase-aligned OLP. Within a phrase the first longword is most
//!    significant. Decode the first phrase before fetching extensions. An
//!    active bitmap (VC low 11 bits ≥ YPOS, HEIGHT nonzero) needs
//!    attributes next and, if scaled, the scale phrase. Then stream image
//!    phrases, write back changed object fields in shared RAM, and follow LINK.
//!    An inactive bitmap just follows LINK. Valid fixed and scaled headers
//!    align to 16 and 32 bytes respectively. The manual replaces current
//!    address bits 21:3 from LINK, retaining upper bits. Virtual Jaguar
//!    instead constructs a low address from LINK, mirrors fixed/scaled
//!    links in the 2–8 MiB region into the first 2 MiB, and reads an extra
//!    phrase for active fixed headers that it does not use. See U-2835 and
//!    U-2836. (official \[1], single-source (Virtual Jaguar) \[2])
//! 2. **Object phrase formats.** Number bits from the least significant end.
//!    The first phrase of a bitmap is TYPE 2:0 (0 fixed, 1 scaled), YPOS 13:3
//!    in halflines, HEIGHT 23:14 in source rows, LINK 42:24 in phrases, DATA
//!    63:43 in phrases. Attribute fields are signed XPOS 11:0, DEPTH 14:12,
//!    PITCH 17:15, DWIDTH 27:18, IWIDTH 37:28, INDEX 44:38, REFLECT 45,
//!    RMW 46, TRANS 47, RELEASE 48, FIRSTPIX 54:49. DATA points to the
//!    current row. Source phrases are spaced by 8 × PITCH bytes (zero repeats
//!    a phrase) and IWIDTH limits their count. A fixed pass decrements HEIGHT
//!    and advances DATA by DWIDTH phrases. The manual decrements HEIGHT by
//!    two with saturation in interlace. The reference always decrements
//!    by one and advances by one DWIDTH per processed line. (official \[1],
//!    single-source (Virtual Jaguar) \[2])
//! 3. **Pixel selection and compositing.** Depths 0–5 yield 64, 32, 16, 8,
//!    4 and 2 pixels per phrase, taken most significant first. For indexed
//!    depths, use the logical pixel for the low 1, 2, 4 or 8 CLUT index bits.
//!    For 1–4 bpp fill the upper bits from the palette base (INDEX shifted
//!    left one with the logical-pixel bits cleared). Direct 16- and 24-bit
//!    pixels bypass CLUT. XPOS is a signed start in 16-bit line-buffer words
//!    in the reference, with a two-word stride for 24-bit data. Reflection
//!    reverses destination motion from XPOS and preserves source order.
//!    The reference's fixed FIRSTPIX skip in bits is masked by `3E,3C,38,30,30,20`
//!    (hex, in depth order) and applies only to the initial phrase. In
//!    indexed modes TRANS tests the logical pixel before lookup. For
//!    16-bit direct colour it tests the whole word for zero. For 24-bit
//!    objects the reference tests all four stored bytes for zero, including
//!    the spare byte. A transparent pixel consumes a destination position and
//!    preserves its previous contents. Apply RMW after transparency and
//!    lookup: add the source's signed 4-bit C, signed 4-bit R and signed
//!    8-bit intensity to the matching unsigned destination fields, clamping
//!    each independently to 0–15, 0–15 and 0–255. The reference bypasses RMW
//!    for 24-bit objects. (official \[1], single-source (Virtual Jaguar) \[2])
//! 4. **Scaling.** Phrase 2 carries HSCALE 7:0, VSCALE 15:8, REMAINDER
//!    23:16. These are unsigned 3.5 fixed point, with `0x20` equal to one.
//!    For depths 0–4 the reference starts horizontal phase at zero. After
//!    each destination sample add 32 to the phase, then advance one source
//!    pixel per subtraction of HSCALE until the phase is below HSCALE.
//!    Keep phase through phrase boundaries and clipped destination positions.
//!    Use the same FIRSTPIX masks as fixed for those depths in the reference.
//!    On each active row subtract 32 from REMAINDER. While negative, add
//!    VSCALE, advance DATA by DWIDTH and decrement HEIGHT to a floor of zero.
//!    Store updated REMAINDER even when no source row advances. Reference
//!    HSCALE zero suppresses plotting and still allows vertical writeback.
//!    VSCALE zero uses 32 for the vertical step. Its 24-bit path writes
//!    unscaled pairs after its eligibility and clipping setup, with no
//!    horizontal resampling. For the unresolved edges, this implementation
//!    skips image reads at HSCALE zero, applies the fixed FIRSTPIX mask to
//!    RGB24, and commits any changed header before the remainder phrase.
//!    See U-2837. (official \[1], single-source
//!    (Virtual Jaguar) \[2]; MAME differs on vertical zero and lacks a scaled
//!    24-bit path \[4])
//! 5. **GPU interrupt, branch and stop.** A type-2 object latches the phrase
//!    in OB and raises GPU IRQ3. Suspend until any OBF write, then continue
//!    at the next sequential phrase. Both references trigger on visit for
//!    any YPOS, in divergence from the manual's VC match (or YPOS=7FF).
//!    OB0 holds the least significant 16 bits, OB3 the most significant,
//!    with each bus word big-endian. Type 3 uses CC 16:14. Values 0–4 test
//!    respectively VC=YPOS (or YPOS=7FF), VC<YPOS, VC>YPOS,
//!    OBF bit 0, and HC bit 10. Values 5–7 fall through in the reference.
//!    A taken branch jumps to LINK, otherwise continue at the next phrase.
//!    Type 4 latches OB and stops the pass. Bit 3 requests the host OP
//!    interrupt, subject to INT1 bit 2 in Virtual Jaguar. Its synchronous
//!    model stops the pass if the GPU does not release it within its bounded
//!    wait. MAME saves the continuation and resumes on OBF later. For
//!    scheduler integration, let the GPU run on its normal clock until
//!    release or the pass expires. See U-2835. (official \[1], consensus for
//!    IRQ3 on visit and stop bit \[2]\[4], single-source (Virtual Jaguar) \[2])
//! 6. **Bus and deadline.** Pipeline pixel work with phrase reads. Peak
//!    writes are two pixels per system cycle for unscaled depths 0–4
//!    and one for scaled or 24-bit output. RMW halves that throughput.
//!    DRAM page-mode phrase transfers take two system ticks with an
//!    additional 3–7 ticks for a row change per Atari's timing example.
//!    RELEASE permits lower-priority bus masters between image fetches;
//!    higher-priority requests can still intervene without RELEASE. Use
//!    the shared bus arbiter for contention and consume finite raster time
//!    for each pass. The reference's optional DRAM timing is approximate.
//!    U-2835 tracks exact stalls, end-of-pass and interrupted writeback.
//!    (official \[1], single-source (Virtual Jaguar) \[2]\[6])
//! 7. **Malformed input.** Bound each transfer and clip writes to the
//!    selected buffer. Skipping clipped destinations must preserve phase
//!    and row writeback. The reference treats IWIDTH zero as one phrase,
//!    a null list cursor as termination, and types 5–7 as fall-through.
//!    MAME stops on those types. Virtual Jaguar caps a pass at 30,000
//!    objects and MAME at 200. This is a deterministic reference fallback
//!    for runaway lists when a timed scheduler cannot cut off the pass.
//!    An unmapped fetch uses the bus mapping for that address. See U-2836
//!    for illegal depths, malformed alignment and the physical stopping
//!    conditions. (official \[1], single-source (Virtual Jaguar) \[2]\[4]\[6])
//! 8. **Buffer packing and swap.** Two physical buffers each hold 720 words.
//!    Leftmost words are at low addresses. CRY16 stores C in 15:12, R in
//!    11:8 and intensity in 7:0. RGB16 stores R in 15:11, B in 10:6 and G
//!    in 5:0. RGB24 holds 360 pixels per segment, each in address order
//!    G, R, spare, B. The scanout ignores the spare byte. VARMOD acts
//!    only with MODE 0 (CRY16), where bit 0 is the tag: 0 selects CRY and
//!    1 selects RGB with G in 5:1. A released game sets it with RGB16 and
//!    shows plain RGB16 (consensus with \[3]). HDB1/2 may start two distinct segments in one line.
//!    Equal compares produce one swap. BGEN fills the consumed buffer with
//!    BG after scanout in 16-bit colour modes. Virtual Jaguar clears its
//!    working buffer before the OP pass and uses that same buffer for
//!    scanout. See U-2838 for alias/clear overlap. (official \[1],
//!    single-source (Virtual Jaguar) \[3])
//! 9. **Raster.** The HC low count runs 0 through HP inclusive each halfline
//!    when VIDEN is set. HC10 identifies which half of the line contains the
//!    beam. For horizontal compares, linearize the second half by adding
//!    HP+1 to the low count. VC counts halflines 0 through VP. An odd
//!    VP+1 gives interlace. VDB enables OP passes and VDE ends them. HDB1/2
//!    start output and HDE ends it. HBB/HBE and VBB/VBE delimit wrapped
//!    blanking windows. Emit black while blanked, border between blanking
//!    and active video, and native buffer pixels in the active interval.
//!    HS with HP controls horizontal sync; VS through VP selects vertical
//!    sync with pulse end HVS, and VEB/VEE select equalization with pulse
//!    end HEQ. Normal pixels span PWIDTH+1 video ticks, so keep timebase
//!    comparisons in ticks and sample whole pixels. VI compares the low
//!    VC count at a halfline boundary and latches INT1 bit 0. Atari specifies
//!    odd VI for non-interlaced timing. Virtual Jaguar suppresses VI at
//!    zero, uses HDB1/even halflines for its OP pass, and on VDE beyond VP
//!    begins at halfline zero with a visible-window clamp plus a late
//!    non-bitmap pass. Its NTSC defaults are HP=844, VP=523 and its PAL
//!    defaults HP=850, VP=623. These are reference startup values for a
//!    programmable raster. See U-2839. (official \[1], single-source
//!    (Virtual Jaguar) \[3]\[6]; MAME schedules a horizontal display start \[5])
//! 10. **Colour decoding.** CRY uses three 256-entry coefficient tables
//!     indexed by the high byte (C:R), followed by an intensity multiply
//!     per channel. The reference computes floor(coefficient × Y / 256).
//!     MAME uses 255 as the divisor and some coefficients differ. The
//!     reference RGB16 maps components to the high bits of the output
//!     bytes by zero-fill, in agreement with the manual. MAME replicates
//!     low bits. In mixed mode the reference uses the same RGB16 conversion
//!     on the tagged word, so the RGB tag contributes 4 to green. MAME
//!     expands the five-bit green field and rescales mixed CRY intensity.
//!     Preserve the raw tagged word in native output. MODE 2 is a distinct
//!     two-word direct output mode for external hardware. See U-2840.
//!     (official \[1], single-source (Virtual Jaguar) \[3]\[5])
//! 11. **Tom PIT.** Two 16-bit registers form one periodic timer. PIT0 zero
//!     disables it. Otherwise expire after (PIT0+1) × (PIT1+1) system
//!     ticks, latch INT1 bit 3, signal GPU IRQ2 and reload. Use at least
//!     33 bits for the full tick count. Reference writes to either reload
//!     register restart the timer. When enabled with N ticks remaining,
//!     reference reads expose (N−1) modulo PIT0+1 at PIT0 and the integer
//!     quotient at PIT1. Disabled reads return zero. The manual lists
//!     both as write-only. See U-2841. (official \[1], consensus on period
//!     and GPU line \[3]\[5], single-source (Virtual Jaguar) for readback \[3])
//! 12. **Native digest input (project policy, ADR-0035).** Emit the full
//!     programmed raster as native samples with explicit blanking, driven
//!     RGB border and field parity. Keep the 16-bit word for CRY16, RGB16 and
//!     mixed, including VARMOD bit 0. Encode the G, R, spare, B hardware slot
//!     as RGB888 in the shared ABI, discarding the spare byte. VMODE 2
//!     retains its separate register semantics and makes a field incomplete
//!     if sampled. VID2 or VID3 hashes the complete tagged words and spans
//!     before host colour conversion, cropping, scaling and overlays.
//!
//! ### CRY reference samples
//!
//! These are the hexadecimal RRGGBB outputs at Y=255 derived from the
//! pinned reference spectrum and its integer multiply. Rows select C and
//! columns select R, both in hex order. To produce another intensity,
//! reconstruct each effective coefficient by adding one to each nonzero
//! channel below. A zero sample can use coefficient zero, since coefficients
//! zero and one both give zero at every possible intensity. Scale by Y and
//! take the upper byte of the product as in note 10. These are reference
//! outputs pending the real-hardware sweep in U-2840. (single-source \[3])
//!
//! ```text
//! 0  0000FE 0010FE 0021FE 0032FE 0043FE 0054FE 0065FE 0076FE 0087FE 0098FE 00A9FE 00BAFE 00CBFE 00DCFE 00EDFE 00FEFE
//! 1  2100FE 2112FE 2125FE 2138FE 214CFE 215FFE 2172FE 2185FE 2199FE 21ACFE 21BFFE 21D2FE 21E6FE 21F9FE 12FEEF 00FEDC
//! 2  4300FE 4314FE 432AFE 433FFE 4355FE 436AFE 4380FE 4395FE 43ABFE 43C0FE 43D6FE 43EBFE 3FFEFB 2AFEE5 14FECF 00FEBA
//! 3  6500FE 6516FE 652EFE 6546FE 655EFE 6576FE 658DFE 65A5FE 65BDFE 65D5FE 65EDFE 5EFEF7 46FEDF 2EFEC7 16FEB0 00FE98
//! 4  8600FE 8619FE 8633FE 864DFE 8667FE 8681FE 869BFE 86B5FE 86CFFE 86E9FE 81FEF8 67FEDE 4DFEC4 33FEAA 19FE90 00FE76
//! 5  A800FE A81BFE A837FE A854FE A870FE A88CFE A8A9FE A8C5FE A8E1FE A9FEFE 8CFEE2 70FEC5 54FEA9 37FE8C 1BFE70 00FE54
//! 6  CA00FE CA1DFE CA3CFE CA5AFE CA79FE CA98FE CAB6FE CAD5FE CAF3FE B6FEEA 98FECB 79FEAC 5AFE8E 3CFE6F 1DFE50 00FE32
//! 7  EC00FE EC1FFE EC40FE EC61FE EC82FE ECA3FE ECC4FE ECE5FE E5FEF6 C4FED5 A3FEB4 82FE93 61FE72 40FE51 1FFE30 00FE10
//! 8  FE00EC FE1FEC FE40EC FE61EC FE82EC FEA3EC FEC4EC FEE5EC F6FEE5 D5FEC4 B4FEA3 93FE82 0EFE61 51FE40 30FE1F 06FE00
//! 9  FE00CA FE1DCA FE3CCA FE5ACA FE79CA FE98CA FEB6CA FED5CA FEF3CA EAFEB6 CBFE98 ACFE79 8EFE5A 6FFE3C 50FE1D 32FE00
//! A  FE00A8 FE1BA8 FE37A8 FE54A8 FE70A8 FE8CA8 FEA9A8 FEC5A8 FEE1A8 FEFEA9 E2FE8C C5FE70 A9FE54 8CFE37 70FE1B 54FE00
//! B  FE0086 FE1986 FE3386 FE4D86 FE6786 FE8186 FE9B86 FEB586 FECF86 FEE986 F8FE81 DEFE67 C4FE4D AAFE33 90FE19 76FE00
//! C  FE0065 FE1665 FE2E65 FE4665 FE5E65 FE7665 FE8D65 FEA565 FEBD65 FED565 FEED65 F7FE5E DFFE46 C7FE2E B0FE16 98FE00
//! D  FE0043 FE1443 FE2A43 FE3F43 FE5543 FE6A43 FE8043 FE9543 FEAB43 FEC043 FED643 FEEB43 FBFE3F E5FE2A CFFE14 BAFE00
//! E  FE0021 FE1221 FE2521 FE3821 FE4C21 FE5F21 FE7221 FE8521 FE9921 FEAC21 FEBF21 FED221 FEE621 FEF921 EFFE12 DCFE00
//! F  FE0000 FE1000 FE2100 FE3200 FE4300 FE5400 FE6500 FE7600 FE8700 FE9800 FEA900 FEBA00 FECB00 FEDC00 FEED00 FEFE00
//! ```
//!
//! ## Known unknowns
//!
//! - U-2835: OP bus stalls, deadline and pending GPU continuation.
//! - U-2836: Malformed list decoding, address/alignment and invalid depth.
//! - [U-2837](../../../docs/unknowns/U-2837-jag-op-scaling-edges.md):
//!   Scaler phase, zero-scale behavior and scaled RGB24.
//! - U-2838: Buffer alias and clear ordering at a swap.
//! - U-2839: Interlace, HDB2 split and VDE/VI edge cases.
//! - U-2840: Exact CRY coefficient and mixed-mode output bits.
//! - U-2841: PIT readback and reload phase.
//! - U-3700: OLP, OBF, OB, HC and VC reset values.
//!
//! ## References
//!
//! 1. Atari Corp., *Jaguar Technical Reference Manual*, revision 8,
//!    28 February 2001, pp. 6–8, 11–23. Copy hosted by
//!    [Mark Fixes Stuff](https://markfixesstuff.com/wp-content/uploads/2026/11/Atari-Jaguar-Technical-Reference-Manual-Rev-8.pdf).
//! 2. Virtual Jaguar libretro v3.16.0, `128e158ea460cdf0ff76b1341b7ff12f1bc6c78e`,
//!    [`src/tom/op.c:67–74, 98–109, 394–435, 529–620, 793–1100, 1105–1632, 1637–2330`](https://github.com/libretro/virtualjaguar-libretro/blob/128e158ea460cdf0ff76b1341b7ff12f1bc6c78e/src/tom/op.c).
//! 3. Same revision,
//!    [`src/tom/tom.c:285–350, 665–690, 835–879, 1340–1412, 1693–1938, 2019–2080, 2153–2170, 2385–2415, 2522–2584`](https://github.com/libretro/virtualjaguar-libretro/blob/128e158ea460cdf0ff76b1341b7ff12f1bc6c78e/src/tom/tom.c).
//! 4. MAME, `492ba87b59b1c76884736f05c209c36cf4d59270`,
//!    [`src/mame/atari/jagobj.ipp:370–616, 618–667, 684–831`](https://github.com/mamedev/mame/blob/492ba87b59b1c76884736f05c209c36cf4d59270/src/mame/atari/jagobj.ipp).
//! 5. Same MAME revision,
//!    [`src/mame/atari/jaguar_v.cpp:246–270, 328–444, 682–698, 782–814, 823–902`](https://github.com/mamedev/mame/blob/492ba87b59b1c76884736f05c209c36cf4d59270/src/mame/atari/jaguar_v.cpp).
//! 6. Same Virtual Jaguar revision,
//!    [`src/core/jaguar.c:1351–1354, 1386–1437`](https://github.com/libretro/virtualjaguar-libretro/blob/128e158ea460cdf0ff76b1341b7ff12f1bc6c78e/src/core/jaguar.c#L1351-L1437).

use core::cmp::Ordering;

use top_state::Pod;

use crate::raster::{Pass, Raster};

mod play;
pub use play::LineBus;

const ADDRESS_MASK: u32 = 0xff_ffff;
const OBJECT_LIMIT: u16 = 30_000;
const HEIGHT_MASK: u64 = 0x3ff << 14;
const FLAG_REFLECT: u64 = 1 << 45;
const FLAG_RMW: u64 = 1 << 46;
const FLAG_TRANS: u64 = 1 << 47;
const FLAG_RELEASE: u64 = 1 << 48;
const FIRSTPIX_MASKS: [u8; 6] = [0x3e, 0x3c, 0x38, 0x30, 0x30, 0x20];
const SCALE_ONE: u16 = 32;

/// The most recent active bitmap skipped for undefined depth or alignment.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod)]
pub struct Unsupported {
    #[id(1)]
    pub address: u32,
    #[id(2)]
    pub object_type: u8,
    /// Bitmap attributes, when they were fetched.
    #[id(3)]
    pub attributes: Option<u64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Transfer {
    pub address: u32,
    pub write: Option<u64>,
}

/// The phrase an active pass is transferring, for read-only observation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    Header,
    Attributes,
    Scale,
    Pixels,
    Writeback,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Interrupt {
    Gpu,
    Host,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod)]
#[repr(u8)]
enum Phase {
    #[default]
    Idle = 0,
    Header = 1,
    Attributes = 2,
    Pixels = 3,
    Writeback = 4,
    Suspended = 5,
    Scale = 6,
    ScaleWriteback = 7,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
struct Row {
    #[id(1)]
    attributes: u64,
    #[id(2)]
    fetched: u16,
    #[id(3)]
    x: i32,
    #[id(4)]
    plot: Option<u64>,
    #[id(5)]
    ahead: Option<u64>,
    /// Absolute bit position within the logical row, independent of PITCH.
    #[id(6)]
    bit: u32,
    #[id(7)]
    scale: Option<u64>,
    #[id(8)]
    hphase: u8,
    #[id(9)]
    cooldown: bool,
}

impl Row {
    /// No bitmap row in progress. The attribute phrase fills it.
    const EMPTY: Self = Self {
        attributes: 0,
        fetched: 0,
        x: 0,
        plot: None,
        ahead: None,
        bit: 0,
        scale: None,
        // Horizontal phase starts at zero (note 4).
        hphase: 0,
        cooldown: false,
    };

    fn new(attributes: u64) -> Self {
        let x = (attributes & 0x0fff) as i16;
        let depth = ((attributes >> 12) & 7) as usize;
        Self {
            attributes,
            x: i32::from((x << 4) >> 4),
            bit: u32::from(
                (attributes >> 49).to_le_bytes()[0]
                    & FIRSTPIX_MASKS.as_slice().get(depth).copied().unwrap_or(0),
            ),
            ..Self::EMPTY
        }
    }

    fn depth(self) -> u8 {
        ((self.attributes >> 12) & 7) as u8
    }

    fn width(self) -> u16 {
        (((self.attributes >> 28) & 0x3ff) as u16).max(1)
    }

    fn pitch(self) -> u32 {
        ((self.attributes >> 15) & 7) as u32
    }

    fn row_stride(self) -> u64 {
        (self.attributes >> 18) & 0x3ff
    }

    fn rmw(self) -> bool {
        self.depth() < 5 && self.attributes & FLAG_RMW != 0
    }

    fn hscale(self) -> u16 {
        u16::from(self.scale.map_or(32, |scale| scale.to_le_bytes()[0]))
    }

    fn vertical(self) -> (u64, u8) {
        let Some(scale) = self.scale else {
            return (1, 0);
        };
        let [_, step, remainder, ..] = scale.to_le_bytes();
        let step = if step == 0 {
            SCALE_ONE
        } else {
            u16::from(step)
        };
        if u16::from(remainder) >= SCALE_ONE {
            return (0, remainder - 32);
        }
        let deficit = SCALE_ONE - u16::from(remainder);
        let rows = deficit.div_ceil(step);
        (u64::from(rows), (rows * step - deficit).to_le_bytes()[0])
    }

    fn fetch(&mut self, phrase: u64) {
        if self.plot.is_some() {
            self.ahead = Some(phrase);
        } else if self.bit / 64 == u32::from(self.fetched) {
            self.plot = Some(phrase);
        }
        self.fetched += 1;
    }

    fn draw(
        &mut self,
        raster: &mut Raster,
        pass: Pass,
        at: u64,
        written: &mut impl FnMut(usize, &[u16]),
    ) {
        if core::mem::take(&mut self.cooldown) {
            return;
        }
        let Some(phrase) = self.plot else {
            return;
        };
        let depth = self.depth();
        let bits = 1 << depth;
        let scaled = self.scale.is_some();
        let rmw = self.rmw();
        let samples = if scaled || depth == 5 || rmw { 1 } else { 2 };
        let stride = if depth == 5 { 2 } else { 1 };
        for _ in 0..samples {
            let pixel = (phrase >> (64 - bits - self.bit % 64)) & ((1 << bits) - 1);
            self.composite(raster, pass, at, pixel, bits, written);
            self.x += if self.attributes & FLAG_REFLECT == 0 {
                stride
            } else {
                -stride
            };
            self.cooldown = scaled && rmw;

            let advance = if scaled && depth < 5 {
                let accumulated = u16::from(self.hphase) + SCALE_ONE;
                let hscale = self.hscale();
                self.hphase = (accumulated % hscale).to_le_bytes()[0];
                u32::from(accumulated / hscale)
            } else {
                1
            };
            let previous_phrase = self.bit / 64;
            self.bit += advance * bits;
            if self.bit / 64 != previous_phrase {
                // Shrinking can skip even the prefetched phrase. The bus
                // still reads every source phrase up to IWIDTH.
                let ahead = self.ahead.take();
                self.plot = if self.bit / 64 == previous_phrase + 1 {
                    ahead
                } else {
                    None
                };
                return;
            }
        }
    }

    fn composite(
        &self,
        raster: &mut Raster,
        pass: Pass,
        at: u64,
        pixel: u64,
        bits: u32,
        written: &mut impl FnMut(usize, &[u16]),
    ) {
        if pixel == 0 && self.attributes & FLAG_TRANS != 0 {
            return;
        }
        if let Ok(word) = usize::try_from(self.x) {
            let [_, _, _, _, a, b, c, d] = pixel.to_be_bytes();
            if bits == 32 {
                let pair = [u16::from_be_bytes([a, b]), u16::from_be_bytes([c, d])];
                if raster.write_pass(pass, at, word, &pair) {
                    written(word, &pair);
                }
            } else {
                let mut native = if bits <= 8 {
                    let mask = u8::MAX >> (8 - bits);
                    let base = ((self.attributes >> 38).to_le_bytes()[0] << 1) & !mask;
                    raster.clut(base | d)
                } else {
                    u16::from_be_bytes([c, d])
                };
                if self.rmw() {
                    let Some(dst) = raster.read_pass(pass, at, word) else {
                        return;
                    };
                    native = add_cry(dst, native);
                }
                if raster.write_pass(pass, at, word, &[native]) {
                    written(word, &[native]);
                }
            }
        }
    }

    fn finished(self) -> bool {
        self.hscale() == 0 || (self.fetched == self.width() && self.plot.is_none())
    }

    fn valid(self) -> bool {
        let depth = self.depth();
        let fetched = u32::from(self.fetched);
        let source = self.bit / 64;
        let max_motion = 1023 * 64 * 8;
        depth < 6
            && self.fetched <= self.width()
            && (-2048 - max_motion..=2047 + max_motion).contains(&self.x)
            && self.bit % (1 << depth) == 0
            && self.bit < u32::from(self.width()) * 64 + 32 * 16
            && if self.plot.is_some() {
                source + 1 + u32::from(self.ahead.is_some()) == fetched
            } else {
                self.ahead.is_none() && source >= fetched
            }
            && if self.scale.is_some() && depth < 5 && self.hscale() != 0 {
                u16::from(self.hphase) < self.hscale() && (!self.cooldown || self.rmw())
            } else {
                self.hphase == 0 && !self.cooldown
            }
    }
}

fn add_cry(dst: u16, src: u16) -> u16 {
    let [cr, y] = dst.to_be_bytes();
    let [dcr, dy] = src.to_be_bytes();
    let dcr = i8::from_ne_bytes([dcr]);
    let c = (cr >> 4).saturating_add_signed(dcr >> 4).min(15);
    let r = (cr & 15).saturating_add_signed((dcr << 4) >> 4).min(15);
    let y = y.saturating_add_signed(i8::from_ne_bytes([dy]));
    u16::from_be_bytes([c << 4 | r, y])
}

/// Passive view of one bitmap (notes 2–4). Addresses and strides are bytes,
/// width is phrases and skip is in texels. `next` includes clipped and
/// transparent positions consumed before a pass lost its bank.
#[derive(Clone, Copy, Debug)]
pub struct Bitmap {
    pub address: u32,
    pub width: u16,
    pub pitch: u32,
    pub stride: u32,
    pub depth: u8,
    pub skip: u16,
    pub x: i16,
    pub next: i32,
    pub step: u8,
    pub vertical: u8,
    pub advance: u8,
    pub height: u16,
    pub reflect: bool,
    pub transparent: bool,
    pub additive: bool,
    pub palette: u8,
}

/// One display-start pass. The board supplies arbiter receipts and system
/// ticks. A buffered phrase lets plotting overlap the next image fetch.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
pub struct ObjectProcessor {
    #[id(1)]
    olp: u32,
    #[id(2)]
    ob: u64,
    #[id(3)]
    obf: bool,
    #[id(4)]
    pass: Option<Pass>,
    #[id(5)]
    vc: u16,
    #[id(6)]
    cursor: u32,
    #[id(7)]
    phase: Phase,
    #[id(8)]
    header: u64,
    #[id(9)]
    row: Row,
    #[id(10)]
    unsupported: Option<Unsupported>,
    #[id(11)]
    remaining: u16,
}

impl Default for ObjectProcessor {
    fn default() -> Self {
        Self::RESET
    }
}

impl ObjectProcessor {
    pub const RESET: Self = Self {
        // Provisional: the specification has no reset values for OLP, OBF and
        // the readable OB latch (U-3700).
        olp: 0,
        ob: 0,
        obf: false,
        // Idle until the first display start begins a pass, which latches VC
        // and reloads the cursor and the object limit.
        pass: None,
        vc: 0,
        cursor: 0,
        phase: Phase::Idle,
        header: 0,
        row: Row::EMPTY,
        remaining: 0,
        unsupported: None,
    };

    /// Vertical count latched for the active pass (note 1).
    #[must_use]
    pub const fn latched_vc(&self) -> u16 {
        self.vc
    }

    #[must_use]
    pub const fn pass(&self) -> Option<Pass> {
        self.pass
    }

    /// The active bitmap's latched geometry, independent of fetch progress.
    #[must_use]
    pub fn bitmap(&self) -> Option<Bitmap> {
        if !matches!(
            self.phase,
            Phase::Pixels | Phase::Writeback | Phase::ScaleWriteback
        ) {
            return None;
        }
        let row = self.row;
        let initial = Row::new(row.attributes);
        let [step, vertical, ..] = row.scale.unwrap_or(0x2020).to_le_bytes();
        let height = ((self.header >> 14) & 0x3ff) as u16;
        Some(Bitmap {
            address: ((self.header >> 40) as u32) & !7,
            width: ((row.attributes >> 28) & 0x3ff) as u16,
            pitch: row.pitch() * 8,
            stride: ((row.attributes >> 18) & 0x3ff) as u32 * 8,
            depth: row.depth(),
            skip: u16::from(initial.bit.to_le_bytes()[0]) >> row.depth(),
            x: i16::try_from(initial.x).unwrap_or_default(),
            next: row.x,
            step,
            vertical,
            advance: row.vertical().0.to_le_bytes()[0],
            height,
            reflect: row.attributes & FLAG_REFLECT != 0,
            transparent: row.attributes & FLAG_TRANS != 0,
            additive: row.rmw(),
            palette: (row.attributes >> 38).to_le_bytes()[0] << 1,
        })
    }

    /// The programmed list start.
    #[must_use]
    pub const fn olp(&self) -> u32 {
        self.olp
    }

    /// The OBF branch flag.
    #[must_use]
    pub const fn object_flag(&self) -> bool {
        self.obf
    }

    #[must_use]
    pub const fn stage(&self) -> Option<Stage> {
        match self.phase {
            Phase::Idle | Phase::Suspended => None,
            Phase::Header => Some(Stage::Header),
            Phase::Attributes => Some(Stage::Attributes),
            Phase::Scale => Some(Stage::Scale),
            Phase::Pixels => Some(Stage::Pixels),
            Phase::Writeback | Phase::ScaleWriteback => Some(Stage::Writeback),
        }
    }

    /// Select a draw-list notification before completing this phrase. A
    /// malformed header needs a notification of its own because it never
    /// reaches the attribute latch. Inactive bitmaps simply follow LINK.
    #[must_use]
    pub fn draw_latch(&self, phrase: u64) -> Option<Stage> {
        match self.phase {
            Phase::Attributes => Some(Stage::Attributes),
            Phase::Scale => Some(Stage::Scale),
            Phase::Header => {
                let kind = (phrase & 7) as u8;
                let invalid = kind > 4
                    || (kind <= 1 && self.active_bitmap(phrase) && !self.aligned_bitmap(kind));
                invalid.then_some(Stage::Header)
            }
            _ => None,
        }
    }

    #[must_use]
    pub const fn unsupported(&self) -> Option<Unsupported> {
        self.unsupported
    }

    #[must_use]
    pub fn read(&self, word: u16) -> Option<u16> {
        let bytes = self.ob.to_le_bytes();
        let i = usize::from(word.checked_sub(0x10)?);
        if i >= bytes.len() || i & 1 != 0 {
            return None;
        }
        Some(u16::from_le_bytes([bytes[i], bytes[i + 1]]))
    }

    pub fn write(&mut self, word: u16, data: u16, mask: u16) {
        if mask == 0 {
            return;
        }
        match word {
            0x20 | 0x22 => {
                let shift = (word - 0x20) * 8;
                self.olp = (self.olp & !(u32::from(mask) << shift)
                    | u32::from(data & mask) << shift)
                    & ADDRESS_MASK;
            }
            0x26 => {
                if mask & 1 != 0 {
                    self.obf = data & 1 != 0;
                }
                if self.phase == Phase::Suspended {
                    self.next(self.sequential());
                }
            }
            _ => {}
        }
    }

    pub fn begin(&mut self, pass: Pass, vc: u16) {
        self.pass = Some(pass);
        self.vc = vc & 0x7ff;
        self.remaining = OBJECT_LIMIT;
        self.next(self.olp & !7);
    }

    pub fn stop(&mut self) {
        self.next(0);
    }

    fn next(&mut self, cursor: u32) {
        self.header = 0;
        self.row = Row::EMPTY;
        self.phase = if cursor == 0 || self.remaining == 0 {
            self.cursor = 0;
            self.remaining = 0;
            self.pass = None;
            self.vc = 0;
            Phase::Idle
        } else {
            self.cursor = cursor;
            Phase::Header
        };
    }

    #[must_use]
    pub fn idle(&self) -> bool {
        matches!(self.phase, Phase::Idle | Phase::Suspended)
    }

    #[must_use]
    pub fn holds_bus(&self) -> bool {
        matches!(
            self.phase,
            Phase::Pixels | Phase::Writeback | Phase::ScaleWriteback
        ) && self.row.attributes & FLAG_RELEASE == 0
    }

    #[must_use]
    pub fn transfer(&self) -> Option<Transfer> {
        let address = match self.phase {
            Phase::Header | Phase::Writeback => self.cursor,
            Phase::Attributes => self.sequential(),
            Phase::Scale | Phase::ScaleWriteback => (self.cursor + 16) & ADDRESS_MASK,
            Phase::Pixels if self.row.fetched < self.row.width() && self.row.ahead.is_none() => {
                let data = (self.header >> 43) as u32;
                ((data + u32::from(self.row.fetched) * self.row.pitch()) << 3) & ADDRESS_MASK
            }
            _ => return None,
        };
        let write = match self.phase {
            Phase::Writeback => {
                let (rows, _) = self.row.vertical();
                let height = ((self.header & HEIGHT_MASK) >> 14).saturating_sub(rows);
                let data = (self.header >> 43) + rows * self.row.row_stride();
                Some(
                    (self.header & !(HEIGHT_MASK | (u64::MAX << 43)))
                        | (height << 14)
                        | (data << 43),
                )
            }
            Phase::ScaleWriteback => {
                let (_, remainder) = self.row.vertical();
                Some(
                    (self.row.scale.unwrap_or_default() & !(0xff << 16))
                        | u64::from(remainder) << 16,
                )
            }
            _ => None,
        };
        Some(Transfer { address, write })
    }

    pub fn complete(&mut self, phrase: u64, hc: u16) -> Option<Interrupt> {
        match self.phase {
            Phase::Header => {
                self.remaining -= 1;
                return self.decode(phrase, hc);
            }
            Phase::Attributes => {
                let row = Row::new(phrase);
                if row.depth() >= 6 {
                    self.skip(Some(phrase));
                } else {
                    self.row = row;
                    self.phase = if self.header & 1 == 0 {
                        Phase::Pixels
                    } else {
                        Phase::Scale
                    };
                }
            }
            Phase::Scale => {
                self.row.scale = Some(phrase);
                if self.row.hscale() == 0 {
                    self.begin_writeback();
                } else {
                    self.phase = Phase::Pixels;
                }
            }
            Phase::Pixels if self.transfer().is_some() => self.row.fetch(phrase),
            Phase::Writeback if self.row.scale.is_some() => self.phase = Phase::ScaleWriteback,
            Phase::Writeback | Phase::ScaleWriteback => self.next(self.link(self.header)),
            Phase::Idle | Phase::Pixels | Phase::Suspended => {}
        }
        None
    }

    /// A pixel edge can consume a cooldown, plot a phrase or start writeback.
    /// While waiting for the first or next phrase none of these can happen.
    #[must_use]
    pub fn pixels_due(&self) -> bool {
        self.phase == Phase::Pixels
            && (self.row.cooldown || self.row.plot.is_some() || self.row.finished())
    }

    pub fn tick_pixels(&mut self, raster: &mut Raster, at: u64) {
        self.tick_pixels_observed(raster, at, &mut |_, _| {});
    }

    /// [`Self::tick_pixels`], also reporting each accepted line-buffer write
    /// as its first word index and native words. Reporting changes nothing.
    pub fn tick_pixels_observed(
        &mut self,
        raster: &mut Raster,
        at: u64,
        written: &mut impl FnMut(usize, &[u16]),
    ) {
        if let Some(pass) = self.pass.filter(|_| self.phase == Phase::Pixels) {
            self.row.draw(raster, pass, at, written);
            if self.row.finished() && !self.row.cooldown {
                self.begin_writeback();
            }
        }
    }

    fn begin_writeback(&mut self) {
        self.phase = if self.row.vertical().0 == 0 {
            Phase::ScaleWriteback
        } else {
            Phase::Writeback
        };
    }

    fn sequential(&self) -> u32 {
        (self.cursor + 8) & ADDRESS_MASK
    }

    fn link(&self, phrase: u64) -> u32 {
        (self.cursor & 0xc0_0000) | (((phrase >> 24) & 0x7ffff) as u32) << 3
    }

    fn skip(&mut self, attributes: Option<u64>) {
        self.unsupported = Some(Unsupported {
            address: self.cursor,
            object_type: (self.header & 7) as u8,
            attributes,
        });
        self.next(self.link(self.header));
    }

    /// Whether the type-3 header `phrase` jumps, at this point of the pass.
    #[must_use]
    pub fn branch_taken(&self, phrase: u64, hc: u16) -> bool {
        let y = ((phrase >> 3) & 0x7ff) as u16;
        let compare = self.vc.cmp(&y);
        match (phrase >> 14) & 7 {
            0 => compare == Ordering::Equal || y == 0x7ff,
            1 => compare == Ordering::Less,
            2 => compare == Ordering::Greater,
            3 => self.obf,
            4 => hc & 0x400 != 0,
            _ => false,
        }
    }

    fn active_bitmap(&self, phrase: u64) -> bool {
        self.vc >= ((phrase >> 3) & 0x7ff) as u16 && phrase & HEIGHT_MASK != 0
    }

    fn aligned_bitmap(&self, kind: u8) -> bool {
        self.cursor.trailing_zeros() >= 4 + u32::from(kind)
    }

    fn decode(&mut self, phrase: u64, hc: u16) -> Option<Interrupt> {
        match (phrase & 7) as u8 {
            kind @ (0 | 1) => {
                self.header = phrase;
                if !self.active_bitmap(phrase) {
                    self.next(self.link(phrase));
                } else if !self.aligned_bitmap(kind) {
                    self.skip(None);
                } else {
                    self.phase = Phase::Attributes;
                }
            }
            2 => {
                self.ob = phrase;
                self.phase = Phase::Suspended;
                return Some(Interrupt::Gpu);
            }
            3 => {
                self.next(if self.branch_taken(phrase, hc) {
                    self.link(phrase)
                } else {
                    self.sequential()
                });
            }
            4 => {
                self.ob = phrase;
                self.stop();
                return (phrase & 8 != 0).then_some(Interrupt::Host);
            }
            _ => self.next(self.sequential()),
        }
        None
    }

    #[must_use]
    pub fn valid(&self) -> bool {
        let kind = (self.header & 7) as u32;
        let bitmap = kind <= 1
            && self.cursor.trailing_zeros() >= 4 + kind
            && self.header & HEIGHT_MASK != 0
            && self.vc >= ((self.header >> 3) & 0x7ff) as u16;
        self.olp <= ADDRESS_MASK
            && self.cursor <= ADDRESS_MASK
            && self.cursor.trailing_zeros() >= 3
            && self.vc <= 0x7ff
            && self.remaining <= OBJECT_LIMIT
            && (self.phase != Phase::Header || self.remaining != 0)
            && if self.phase == Phase::Idle {
                self.pass.is_none() && self.cursor == 0 && self.remaining == 0
            } else {
                self.pass.is_some() && self.cursor != 0
            }
            && match self.phase {
                Phase::Pixels | Phase::Writeback | Phase::ScaleWriteback => {
                    let row = self.row;
                    bitmap
                        && row.scale.is_some() == (kind == 1)
                        && row.valid()
                        && (row.hscale() != 0 || row.fetched == 0)
                        && match self.phase {
                            Phase::Pixels => row.hscale() != 0 && (kind == 1 || !row.finished()),
                            Phase::Writeback => {
                                row.finished() && !row.cooldown && row.vertical().0 != 0
                            }
                            Phase::ScaleWriteback => row.finished() && !row.cooldown && kind == 1,
                            _ => false,
                        }
                }
                Phase::Attributes => bitmap && self.row == Row::EMPTY,
                Phase::Scale => {
                    bitmap
                        && kind == 1
                        && self.row.depth() < 6
                        && self.row == Row::new(self.row.attributes)
                }
                _ => self.header == 0 && self.row == Row::EMPTY,
            }
    }
}
