// SPDX-License-Identifier: MPL-2.0
//! # Game Boy Advance pixel processing unit (AGB family)
//!
//! ## Used in
//!
//! Game Boy Advance (AGB), Game Boy Advance SP (AGS-001 and AGS-101),
//! Game Boy Micro (OXY), and Game Boy Player (DOL-017). This specification
//! covers the Advance display modes. The separate GB/GBC display engine is
//! specified in `top-gb-ppu`. \[1]\[8]
//!
//! ## Overview
//!
//! The PPU runs on the 16,777,216 Hz system clock, with four system cycles
//! per dot, 308 dots (1,232 cycles) per line and 228 lines (280,896 cycles)
//! per frame, about 59.73 Hz. It composites up to four backgrounds, one
//! selected object (OBJ), and a backdrop into 240×160 RGB555 pixels. It also
//! supplies display status, interrupt requests and DMA triggers. All sampling
//! and arbitration below use system cycles, independently of host rendering.
//! Confidence: consensus. \[1]\[2]\[6]
//!
//! ## Register / port map
//!
//! Offsets are hexadecimal relative to `0x04000000`. Registers are
//! little-endian 16-bit unless marked 32-bit. Bit ranges are inclusive.
//! Unlisted bits are ignored on writes and read as zero on readable ports
//! except for the explicitly stored bits below. WO reads use system I/O open
//! bus. Registers outside this table are outside the PPU. Confidence:
//! consensus for normal fields, single-source (NanoBoyAdvance) for reserved
//! readback and unusual writes. \[1]\[2]\[6]
//!
//! ```text
//! Offset           Access Name           Fields
//! 000              R/W    DISPCNT        0..2 mode, 3 CGB mode (see below),
//!                                        4 bitmap page, 5 HBlank interval free,
//!                                        6 OBJ mapping (0=2D, 1=1D), 7 forced blank,
//!                                        8..11 BG0..3, 12 OBJ, 13 WIN0,
//!                                        14 WIN1, 15 OBJ-window enable
//! 002              R/W    GREENSWAP      0 exchange greens within each pixel pair
//! 004              R/W    DISPSTAT       0 VBlank, 1 HBlank, 2 VCOUNT match (all RO),
//!                                        3 VBlank, 4 HBlank, 5 match IRQ enables,
//!                                        8..15 compare line
//! 006              RO     VCOUNT         0..7 current line (0..227)
//! 008,00A,00C,00E  R/W    BG0..3CNT      0..1 priority (0 highest), 2..3 char block,
//!                                        4..5 stored, 6 mosaic, 7 text depth
//!                                        (0=4bpp, 1=8bpp), 8..12 screen block,
//!                                        13 affine wrap (BG2/3 only), 14..15 size
//! 010,014,018,01C  WO     BG0..3HOFS     0..8 horizontal scroll
//! 012,016,01A,01E  WO     BG0..3VOFS     0..8 vertical scroll
//! 020,022,024,026  WO     BG2PA/PB/PC/PD 0..15 signed fixed point, 8 fractional bits
//! 028,02C          WO32   BG2X/Y         0..27 signed fixed point, 8 fractional bits
//! 030,032,034,036  WO     BG3PA/PB/PC/PD Same format as BG2
//! 038,03C          WO32   BG3X/Y         Same format as BG2
//! 040,042          WO     WIN0/1H        0..7 right edge, 8..15 left edge
//! 044,046          WO     WIN0/1V        0..7 bottom edge, 8..15 top edge
//! 048              R/W    WININ         0..5 WIN0, 8..13 WIN1
//! 04A              R/W    WINOUT        0..5 outside, 8..13 OBJ window
//! 04C              WO     MOSAIC        0..3 BG width, 4..7 BG height,
//!                                        8..11 OBJ width, 12..15 OBJ height
//!                                        (each field stores dimension minus one)
//! 050              R/W    BLDCNT        0..5 first targets, 6..7 effect,
//!                                        8..13 second targets
//! 052              R/W    BLDALPHA      0..4 EVA, 8..12 EVB
//! 054              WO     BLDY          0..4 EVY
//! ```
//!
//! Window groups use BG0, BG1, BG2, BG3, OBJ, effects in ascending bit order.
//! Blend target groups use BG0, BG1, BG2, BG3, OBJ, backdrop. The blend
//! effect is 0 none, 1 alpha, 2 brighten, 3 darken. GBATEK describes
//! DISPCNT bit 3 as RO and set by the boot ROM for compatibility mode.
//! The Advance-mode reference stores it and the Advance renderer ignores
//! it. Use the reference readback for Advance-mode writes pending U-2625.
//! References X/Y use bit 27 as sign. Reload semantics are in note 5.
//! Window and blend bits have no effect on a PPU bus address. \[1]\[2]\[6]
//!
//! ## Behaviour and quirks
//!
//! ### 1. Line phase, status and interrupt requests
//!
//! Confidence: consensus for geometry and flags, single-source
//! (NanoBoyAdvance) for separated request and IF times. \[1]\[2]\[5]\[6]
//!
//! Cycle `c=0` is the transition to the new VCOUNT. Subsequent offsets
//! range through 1231. Visible lines are 0..159, so VBlank spans 68 lines
//! 160..227, even though its status bit is clear on line 227.
//!
//! ```text
//! Event                     c     Lines or condition
//! VCOUNT increments         0     All lines, wraps 227 -> 0
//! HBlank flag clears        0     All lines
//! VBlank flag sets          0     Line 160, also request VBlank DMA
//! VBlank flag clears        0     Line 227
//! Match flag updates        1     All lines, compare against new VCOUNT
//! VBlank IRQ request        1     Line 160, if enabled when flag sets
//! Match IRQ request         2     Rising match at c=1, if enabled then
//! HBlank flag sets       1007     All lines; HBlank DMA only on lines 0..159
//! HBlank IRQ request     1008     All lines, if enabled when flag sets
//! ```
//!
//! Writing either byte of DISPSTAT also reevaluates match at the write
//! effect. A false-to-true match with IRQ enabled requests IRQ one cycle
//! later. Changing the enable while an already true match stays true does
//! not create a request. Out-of-range compares 228..255 never match.
//! PPU IRQ requests set pending IF sources 0/1/2 for VBlank/HBlank/match,
//! respectively. They become visible in IF one cycle after request. If IE
//! and IME permit, the IRQ controller drives the CPU IRQ line two cycles
//! after IF is updated. CPU exception entry has its own instruction timing.
//!
//! ### 2. Memory layout and arbitration
//!
//! Confidence: consensus for memory organization and byte writes,
//! single-source (NanoBoyAdvance) for grant/effect phasing. \[1]\[3]\[5]\[6]
//!
//! ```text
//! CPU base   Physical bytes   Access width   Contents
//! 05000000     0x00400        16 bit         BG then OBJ palette, 0x200 bytes each
//! 06000000     0x18000        16 bit         BG and OBJ VRAM banks
//! 07000000     0x00400        32 bit         128 eight-byte OAM records
//! ```
//!
//! Palette and OAM mirror every 0x400 bytes. VRAM takes the low 17 address
//! bits. The BG bank runs from offset 0 up to the OBJ boundary (exclusive).
//! The OBJ boundary is 0x10000 for modes 0..2 and 0x14000 for modes 3..7.
//! Above 0x17FFF, subtract 0x8000. If that alias falls below the OBJ
//! boundary, the reference returns zero and discards writes. For example,
//! mode 3 offsets 0x18000..0x1BFFF are holes and 0x1C000..0x1FFFF mirror
//! the last 16 KiB. See U-2626 for the hole read value. Halfword and word
//! addresses align down to their natural width at this interface. Byte
//! stores duplicate the byte into both lanes of the containing palette or
//! BG VRAM halfword. OBJ VRAM and OAM discard byte stores, but still apply
//! the access timing.
//!
//! A grant attempt is one cycle after the bus operation starts or after the
//! previous attempt/beat. Advance the PPU before resolving it. CPU and DMA
//! both retry each denied grant one cycle later. Reservations are bank-wide
//! at the following offsets, even for a different address in that bank.
//! The fetch schedules below give the sample offsets `f`. The two columns
//! distinguish a PPU sample from the bus grant at which its busy state is
//! seen. Sprite offsets can cross a line boundary.
//!
//! ```text
//! Bank                      Sample f                       Deny grant
//! BG VRAM                   BG map/pattern/bitmap fetch    f
//! OBJ VRAM                  Valid OBJ tile fetch           f + 1
//! OAM                       Attribute/matrix fetch         f + 1
//! Palette                   Top or alpha-under color       f + 1
//! ```
//!
//! A granted beat takes effect at that boundary, after the PPU samples any
//! read already due there. A blocked write changes no memory until granted.
//! At an OBJ/OAM/palette sample labelled `f`, the reference advances those
//! engines through the interval starting at `f` when it reaches boundary
//! `f+1`. A bus effect at boundary `f` is therefore visible to that sample.
//! BG work with label `f` has already been processed at boundary `f`.
//! Apply the same ordering to MMIO with its one-cycle bus access and no
//! video-bank arbitration. Examples in vectors 11–14 distinguish these
//! boundaries. Halfwords need one granted beat. OAM words need one beat.
//! Palette/VRAM words need two. The reference samples a whole word read
//! after both grants and commits the two halfwords of a word write separately,
//! lower first. A VRAM read selects its bank and boundary at operation start.
//! A word write selects it separately at the start of each halfword.
//!
//! A valid BG read also captures its aligned halfword in the BG data latch,
//! even for a byte read. A BG fetch addressing the OBJ bank returns the
//! corresponding lane(s) of that latch without a VRAM reservation. An OBJ
//! tile fetch below the OBJ boundary yields index zero without reservation.
//! Forced blank suppresses BG and palette reservations. In the reference
//! the OBJ/OAM engine can still fetch if OBJ is enabled (U-2627).
//!
//! ### 3. Display enables and background formats
//!
//! Confidence: consensus for layer formats and steady-state composition,
//! single-source (NanoBoyAdvance) for enable lag and invalid modes. \[1]\[2]\[3]\[4]\[6]
//!
//! ```text
//! Mode BG0  BG1  BG2                    BG3    Bitmap stride, page bases
//! 0    text text text                   text   -
//! 1    text text affine                 off    -
//! 2    off  off  affine                 affine -
//! 3    off  off  240×160 RGB555 bitmap    off    480 bytes, 0
//! 4    off  off  240×160 indexed bitmap  off    240 bytes, 0 / 0xA000
//! 5    off  off  160×128 RGB555 bitmap    off    320 bytes, 0 / 0xA000
//! 6/7  off  off  off                    off    - (prohibited)
//!
//! Size field       0         1         2          3
//! Text, in pixels  256×256   512×256   256×512    512×512
//! Affine, pixels   128×128   256×256   512×512   1024×1024
//! ```
//!
//! Bitmap page is selected by DISPCNT bit 4 in modes 4/5. Every bitmap uses
//! the BG2 affine coordinate generator. Its rectangle clips to transparency,
//! regardless of the wrap bit in the reference. Direct color zero is opaque
//! black. Mode 4 index zero is transparent, including when BG palette entry
//! zero contains a visible backdrop. For all indexed layers a raw index
//! zero is transparent before any palette bank is added. A nonzero index can
//! select black and remains opaque. RGB555 stores R in 0..4, G in 5..9,
//! and B in 10..14. Bit 15 participates in color math (note 8).
//!
//! Sample DISPCNT at cycle 40 of lines 0..159 and 225..227. The first
//! late-blank sample follows the boundary out of VCOUNT 224. BG fetch enables
//! and BG/OBJ composition enables require their bit both live and in the
//! sample two latches older than the newest sample. For example, an enable
//! first sampled at line n cycle 40 makes the layer eligible at line n+2
//! cycle 40, with mode/line gates still applied. The OBJ fetch engine uses
//! live OBJ enable. Forced blank is live OR that older sample, so it
//! asserts immediately for new samples and can linger through clearing.
//! The merge samples it per pixel. Mode, page and OBJ mapping use their
//! live fields in the relevant stages. See U-2627 and U-2628.
//!
//! ### 4. Text BG map and its exact fetch slots
//!
//! Confidence: consensus for storage format, single-source (NanoBoyAdvance)
//! for slot placement and late fetch cutoff. \[1]\[3]\[6]
//!
//! Text maps contain 32×32-entry screen blocks of 2 KiB. For an input tile
//! coordinate `(tx,ty)` after wrapping to the chosen map size, select
//! block `screen_base + floor(tx/32) + blocks_per_row*floor(ty/32)`.
//! Within that block, the halfword offset in bytes is
//! `2*((ty mod 32)*32 + tx mod 32)`. The entry stores tile number in
//! bits 0..9, horizontal and vertical flip in 10 and 11, and 4bpp palette
//! bank in 12..15. An 8bpp layer ignores that bank. The character base is
//! `char_block*0x4000`. Each 8×8 tile takes 32 bytes (4bpp) or 64 bytes
//! (8bpp). In 4bpp, each byte holds the even texel in the low nibble and
//! the odd texel in the high nibble. A tile row is 4 or 8 bytes,
//! respectively. Reverse the appropriate coordinate for a flip.
//!
//! For BG `i` use cycles `c=4*q+i`, with `q=floor(c/4)`, `c>=1`.
//! At each such slot consume one texel in screen order. If a scheduled
//! halfword refill is due, it precedes the shift. Deposit the texel for
//! screen `x=q-9` when x is visible. If `q + (HOFS mod 8)` is a
//! positive multiple of 8 and `c<1007`, read a new map halfword after
//! the shift. The tile column is
//! `floor(HOFS/8) + (q + HOFS mod 8)/8 - 1`. The source row in
//! pixels is `VCOUNT + VOFS` minus the BG vertical mosaic phase when
//! enabled. Bits outside the selected map dimensions wrap.
//!
//! For a map fetch at `m<=1003`, replace any remaining old tile texels.
//! Fetch its row halfwords in screen order starting at `m+4`: 4bpp
//! at `m+4,m+20`, 8bpp at `m+4,m+12,m+20,m+28`. Horizontally flipped
//! rows read halfwords in reverse address order and reverse the texels
//! within each halfword. These slot formulas assume stable depth, scroll
//! and enables. With live writes, evaluate the map condition on its slot
//! and refill only when the current packet has exhausted its texels.
//! Map reads at c=1004..1006 still contend but start no new pattern reads.
//! Earlier packets can finish their pattern reads in HBlank (U-2629).
//!
//! ### 5. Affine BG references and affine/bitmap fetch slots
//!
//! Confidence: consensus for formats and affine math, single-source
//! (NanoBoyAdvance) for subcycle timing and ref-point reloads. \[1]\[2]\[3]\[6]
//!
//! At line 0 cycle 0, reload both coordinates of BG2 and BG3 from BGxX/Y.
//! A write to any byte of a reference register marks that axis for reload
//! at the start of the next visible line. Otherwise the line origin is
//! the accumulated previous origin. Each sample takes floor(X/256) and
//! floor(Y/256), then increments X by PA and Y by PC for the next pixel.
//! At the prior visible line's c=1232 boundary, eligible affine/bitmap
//! layers advance their origins by PB, PD unless vertical mosaic holds
//! them. Eligibility requires the current mode and the live/latched BG
//! enable. There is no origin stepping during the vertical blank lines.
//! See U-2630 for pinning write effects to silicon subcycles.
//!
//! Affine tile BG maps are linear arrays of bytes (one tile number each,
//! no flips/banks). For size `S` pixels and source `(u,v)`, the byte
//! offset is `screen_base*0x800 + floor(v/8)*(S/8) + floor(u/8)`.
//! The pattern byte offset is
//! `char_block*0x4000 + 64*tile + 8*(v mod 8) + (u mod 8)`.
//! Wrap each coordinate modulo S when wrap is enabled. Otherwise mark any
//! out-of-range pair transparent. The reference still attempts both
//! fetches for such a pair, with the map byte address truncated to 16 bits
//! (U-2631). Bitmap byte address is page plus row stride times v plus u
//! times bytes per pixel, truncated to 17 bits for the fetch. The reference
//! also attempts bitmap fetches for clipped coordinates (U-2632).
//!
//! ```text
//! BG type         Fetch samples for screen x (including the prefetch tail)
//! affine BG3      map at 32+4*x, pattern at 33+4*x; x=0..243
//! affine BG2      map at 34+4*x, pattern at 35+4*x; x=0..242,
//!                 plus map only at 1006 (x=243)
//! bitmap BG2      pixel at 35+4*x; x=0..242
//! ```
//!
//! Only x=0..239 deposits pixels. An affine tile BG samples and steps
//! PA/PC on the map cycle. A bitmap samples and steps PA/PC on its pixel
//! cycle. Map and pattern accesses are bytes. Bitmap accesses are
//! halfwords for modes 3/5 and bytes for mode 4. Use note 2 for occupancy.
//!
//! ### 6. OBJ formats, geometry and fetch engine
//!
//! Confidence: consensus for data format and baseline sizing, single-source
//! (NanoBoyAdvance) for the precisely scheduled pipeline. \[1]\[2]\[3]\[6]
//!
//! ```text
//! Field      Offset inside entry    Bits
//! ATTR0         +0                   0..7 Y; 8 affine; 9 disable if non-affine,
//!                                    double bounding box if affine;
//!                                    10..11 mode (0 normal, 1 semi-transparent,
//!                                    2 OBJ window, 3 prohibited);
//!                                    12 mosaic; 13 depth (0=4bpp, 1=8bpp);
//!                                    14..15 shape
//! ATTR1         +2                   0..8 X; affine: 9..13 matrix index;
//!                                    non-affine: 9..11 ignored, 12 H flip,
//!                                    13 V flip; 14..15 size
//! ATTR2         +4                   0..9 base tile in 32-byte units;
//!                                    10..11 BG-relative priority; 12..15 palette
//! Matrix cell   +6                   signed 16-bit with 8 fractional bits
//! ```
//!
//! Matrix `j` is PA/PB/PC/PD at `32*j + {6,14,22,30}` in OAM.
//! Shapes and sizes give texture width and height in pixels.
//!
//! ```text
//! Shape                 size 0   size 1   size 2   size 3
//! 0 square              8×8      16×16    32×32    64×64
//! 1 horizontal          16×8     32×8     32×16    64×32
//! 2 vertical            8×16     8×32     16×32    32×64
//! 3 prohibited          8×8      8×8      8×8      8×8  (reference)
//! ```
//!
//! X is signed by treating 240..511 as X minus 512. Let Y be the unsigned
//! stored byte, B the rectangle height after any doubling, and
//! `E=(Y+B) mod 256`. The reference selects a target line L when
//! `(L>=Y or E<Y) and L<E`. This specifically excludes the high part
//! of an overflowing Y range even if it intersects the screen (U-2633).
//! Local Y is `(L-Y) mod 256` before mosaic. Non-affine uses ordinary
//! texture coordinates with flips. Affine centers the displayed rectangle
//! at half its displayed width/height and the source at half its texture
//! width/height. For destination displacement (dx,dy) from the rectangle
//! center, source coordinates in 1/256-pixel units are
//! `(128*width + PA*dx + PB*dy, 128*height + PC*dx + PD*dy)`.
//! Floor each coordinate before testing bounds. Outside the source texture
//! there is no affine pattern fetch or plot. Doubling scales the bounding
//! box only. Skip a negative X displacement of `-X` pixels for affine
//! and round that skip down to an even count for non-affine. Entirely
//! left-clipped entries do not proceed past ATTR0/1. Fetches for pixels
//! beyond the right edge still use the remaining object budget.
//!
//! For tile coordinates (bx,by) in the texture and base tile b, let
//! `p=1` for 4bpp and `p=2` for 8bpp. In 1D mapping use
//! `(b + by*(width/8)*p + bx*p) mod 1024`. In 2D use row
//! `(floor(b/32)+by) mod 32` and column `(b0+bx*p) mod 32`, with
//! b0=b for 4bpp and b0=b with bit 0 cleared for 8bpp. Combine as
//! row*32+column. In particular 1D 8bpp keeps an odd base tile.
//! Add 32 times that number to offset 0x10000, then the intra-tile byte
//! offset as for text tiles. Use the OBJ half of palette RAM. 4bpp uses
//! ATTR2's palette bank, 8bpp ignores it. The bitmap-mode restriction is
//! an address check on the resulting tile fetch (tiles 0..511 are below
//! the OBJ boundary).
//!
//! Sprite preparation starts at c=40 of line 227 and lines 0..158,
//! preparing the next line. Present that buffer on the next line when
//! its merge begins. Let `s` be cycles since preparation started.
//! Even s are slots for a tile read and an independent OAM read, in that
//! order. A slot requires live OBJ enable. For uninterrupted enable,
//! use the following order. Times in this list are relative to the
//! initial ATTR0/1 read of an entry unless stated otherwise.
//!
//! - At +0, read the entry's aligned ATTR0/1 word. A rejected entry
//!   (disabled, prohibited mode, wrong line, wholly left-clipped) consumes
//!   this slot and the next entry can read ATTR0/1 at +2.
//! - At +2, read ATTR2. For normal objects this completes setup.
//!   For affine objects read one matrix halfword at each of +4, +6,
//!   +8 and +10, then setup is complete.
//! - A regular OBJ draws two pixels per two cycles, starting two cycles
//!   after setup. It makes one byte (4bpp) or halfword (8bpp) fetch per
//!   pair. An affine OBJ has an empty tile slot two cycles after setup,
//!   then takes one source texel per two cycles from setup+4, using a
//!   byte fetch when that texel is in bounds.
//! - On setup+2 the OAM port can already read the next ATTR0/1 word.
//!   Starting at setup+4, hold the OAM evaluator for W slots, leaving the
//!   tile engine running. W is `remaining_width/2 - 2` for a regular
//!   object (zero if negative), or `remaining_width - 1` for affine.
//!   Here remaining width includes the negative-X skip and any doubling.
//!   Resume with the next outstanding attribute at setup+4+2*W.
//!   No attribute reads follow entry 127.
//!
//! GBATEK summarizes a line as 1210 sprite cycles or 954 with HBlank
//! interval free, with width N costing N cycles for a normal object and
//! 10+2N for an affine object, doubled bounds included in N. Use the
//! actual pipeline above for skipped entries, overlap, and cutoffs. With
//! HBlank-free clear, stop at s=1232 exclusive (last possible sample at
//! next-line c=38, for a visible target line). With it set
//! at setup, stop at s=964 exclusive (last possible sample c=1002).
//! In NanoBoyAdvance continuation in the first 40 cycles is advanced only
//! on visible lines. Thus line 227's evaluation can continue into line 0,
//! and the line 158 evaluation into line 159. Line 159 starts no new
//! evaluation. Mesen2 reports a free-mode cutoff with last reservation
//! at c=999, so test the chosen reference cutoff separately (U-2634).
//!
//! At a visible x, an opaque OBJ-window texel sets the window bit
//! without updating the color. Other texels win the update test if the
//! entry's priority is numerically lower or the old color is transparent.
//! An opaque winner sets color and semi-transparent status. A transparent
//! winner can change the stored priority and mosaic flag without changing
//! the old color or alpha bit. Equal opaque priority goes to the earlier
//! OAM entry. An opaque OBJ drawn in front of another OBJ leaves only
//! the winner for compositing. See U-2635 and U-2636 for disputed edges.
//!
//! ### 7. Window flags and selection
//!
//! Confidence: consensus for mask order, single-source (NanoBoyAdvance)
//! for precisely sampled edges. \[1]\[3]\[4]\[6]
//!
//! At line start, for each rectangle, turn the vertical flag on if
//! VCOUNT equals top, then off if it equals bottom. For each x=0..255
//! at c=4*x do the equivalent horizontal comparisons (left sets, right
//! clears). Unmatched flags retain their previous state across lines.
//! For visible x, rectangle coverage is horizontal AND vertical. This
//! yields an inclusive start, exclusive end, wrap when the start exceeds
//! the end, and clear at equal endpoints. A vertical edge above line 227
//! has no matching line. Horizontal edges 240..255 affect flag history
//! although x is off the panel. This ordering also defines writes that
//! miss an edge before the next wrap (see U-2637).
//!
//! ```text
//! First matching condition                 Layer and effects enables
//! Enabled WIN0 covers pixel                WININ low group
//! Enabled WIN1 covers pixel                WININ high group
//! Enabled OBJ/window covers pixel          WINOUT high group
//! Any window enabled, no match             WINOUT low group
//! No window enabled                        All allowed
//! ```
//!
//! OBJ-window eligibility also needs the OBJ composition enable.
//! Its mask uses the sprite buffer at unmodified x, independent of the
//! OBJ mosaic color. The backdrop is always present. Effects enable
//! gates ordinary color math. Semi-transparent OBJ has the exception in
//! note 8.
//!
//! ### 8. Composition, palette and effects slots
//!
//! Confidence: consensus for ordering and target rules, single-source
//! (NanoBoyAdvance) for arithmetic and exact sampling. \[1]\[3]\[4]\[6]
//!
//! For x=0..239, at `f=46+4*x` pick the foremost two opaque eligible
//! layers and latch their identities and colors or indices. Lower
//! numerical priority wins. OBJ wins ties against BG, and lower-numbered
//! BG wins a BG tie. Treat backdrop (BG palette entry 0) as behind all
//! layers, and use it in a second slot too if needed. If the top is
//! indexed (including backdrop), fetch its palette halfword at f.
//! There is no palette access for a direct-color top or forced blank.
//! The palettes are addressed as `2*index` for BG and
//! `0x200+2*index` for OBJ. At f+2 apply the effect using live control
//! values and the selected window's live effects bit. Fetch the
//! second-layer palette halfword at f+2 only if alpha applies and that
//! layer is indexed. There is no search past the immediate second layer.
//! The following rules are ordered. T1 and T2 mean the latched top and
//! immediate underlayer are selected in the respective BLDCNT masks.
//!
//! ```text
//! Condition                                         Operation
//! Forced blank sampled at f                         White before green swap
//! Top is semi-transparent OBJ and T2                 Alpha
//! Window effects permission off                     Keep top
//! BLDCNT effect=1 and T1 and T2                       Alpha
//! BLDCNT effect=2 and T1                              Brighten
//! BLDCNT effect=3 and T1                              Darken
//! Otherwise                                         Keep top
//! ```
//!
//! Semi-transparent OBJ without T2 can still brighten/darken through
//! the ordinary rules. For alpha, only the immediate second layer may
//! serve as T2, even if a deeper target is enabled. Clamp each coefficient
//! to 16. For each component let A/B be that component of top/second,
//! with limit M=31 for red and blue. For green use the six-bit value
//! `2*green + bit15` and M=63, then discard the low green bit at output.
//!
//! ```text
//! Alpha     min(M, floor((A*EVA + B*EVB + 8)/16))
//! Brighten  A + floor(((M-A)*EVY + 8)/16)
//! Darken    A - floor((A*EVY + 7)/16)
//! ```
//!
//! Mesen2 and GBATEK use truncation and five-bit inputs for their
//! published/modelled blend. Follow the NanoBoyAdvance math, including
//! bit 15, with hardware confirmation tracked by U-2638. At f+2
//! latch the color for an even x. At f+2 of the following odd x,
//! sample GREENSWAP and commit the pair, swapping only the final five
//! green bits when enabled. Red and blue stay in place. The first and last
//! pair have labels c=52 and c=1004. As with the top and alpha-under palette
//! phases, the merge engine settles at the end of each labelled interval
//! (note 2), so pairs publish at boundaries c=53 and c=1005 (U-2639).
//!
//! ### 9. Mosaic counters and sampling rules
//!
//! Confidence: consensus for stable BG grouping, single-source
//! (NanoBoyAdvance) for counters, OBJ winner changes and edge cases.
//! \[1]\[2]\[3]\[4]\[6]
//!
//! BG and OBJ maintain independent horizontal and vertical phases.
//! Horizontal phases start at zero each visible line and advance after
//! each f+2 effect slot. Reset to zero upon reaching the configured
//! dimension. BG vertical phase starts at zero and advances at the
//! c=1232 boundary, resetting after line 159. For each OBJ evaluation,
//! latch the OBJ vertical phase at its start. The reference advances that
//! phase at s=1192 (next-line c=0), with reset when the prepared line is
//! 159 or higher. HBlank-free stops the engine before s=1192, so the
//! update there is skipped (U-2640). A vertical phase that misses its
//! size-match after a write wraps at 16. The reference restarts neither
//! axis merely on writing MOSAIC. Horizontal midline changes that miss
//! equality are unverified (U-2641). If the phase would address before
//! x=0, use a transparent BG sample pending measurement.
//!
//! ```text
//! Case                       Vertical sampling               Horizontal sampling
//! BG mosaic off               normal line/origin              current x
//! Text BG mosaic on           line - BG phase                 x - BG phase
//! Affine/bitmap mosaic on     hold origin within BG group     x - BG phase
//!                             step PB,PD by height on wrap
//! OBJ mosaic off              unadjusted local y              accept current OBJ
//! OBJ window                  unadjusted local y              unsmeared window bit
//! OBJ mosaic on               max(0, local y - OBJ phase)     use latch rule below
//! ```
//!
//! During composition replace the OBJ color latch if horizontal phase is
//! zero, if the current or latched sample lacks mosaic, or if the current
//! sample has numerically lower priority than the latched sample.
//! Otherwise retain the latch, including its palette index and alpha.
//! This operates on OBJ sample metadata even when an index is transparent.
//! Apply the window at the output position. Mosaic repeats indices and
//! attributes, so a palette write can alter color within the same block.
//!
//! ### 10. DMA3 video capture and presentation
//!
//! Confidence: consensus for capture line range and use of ordinary DMA
//! data movement, single-source (NanoBoyAdvance) for latch and request
//! phases. \[1]\[2]\[5]\[6]
//!
//! At line 162 c=0 stop the outgoing capture, clearing DMA3 enable
//! if that frame was armed and the channel is still enabled. At the
//! following boundary, the reference checks the outgoing VCOUNT of 162
//! before advancing it to 163. At this edge, latch DMA3 enable and
//! start timing 3 (`DMA3CNT_H` bit 15 and bits 12..13) for the next frame.
//! An armed frame requests DMA3 once per line on lines 2..161 at c=3.
//! Actual arbitration and the first DMA
//! beat follow the DMA controller. Use normal source, destination,
//! width, count and repeat rules, with unit count specifying the line
//! transfer. There is no implicit read of the final pixel stream.
//! Mesen2 samples at entry to line 162, requests at line start,
//! and marks the request of line 161 as last (U-2642).
//!
//! The following are presentation identities only. The reported pixel
//! words, memory schedule, IRQs and DMA edges are shared. Light settings,
//! color response and persistent pixels belong to the presentation path.
//! Neither a per-panel transfer curve nor a transition-time constant is
//! established by the sources used here (U-2643). Default presentation
//! can use the unfiltered RGB555 values on all models. \[8]
//!
//! ```text
//! Model            Presentation target
//! AGB              Reflective unlit LCD
//! AGS-001          Frontlit LCD
//! AGS-101          Backlit LCD
//! OXY              Backlit LCD
//! Game Boy Player  External video output through GameCube
//! ```
//!
//! ### 11. Reset and software-visible reference state
//!
//! Confidence: single-source (NanoBoyAdvance). \[2]
//!
//! The reference pre-BIOS reset zeroes palette/VRAM/OAM and implemented
//! PPU ports, except that PA/PD are 0x0100, and timing starts on line 225
//! with HBlank and VBlank status set and the first line boundary
//! 226 cycles later. This is a startup baseline (U-2644). A boot-skip
//! profile must account for the firmware effects separately.
//!
//! ### 12. Independent test vectors
//!
//! These are synthetic inputs and derived expectations. Each starts with
//! a fresh state, uses stable enables for at least three lines before
//! checking steady-state pixels, disables unused objects with ATTR0=0x0200,
//! and has effects, windows and mosaic off unless specified. Color results
//! are pre-presentation RGB555. Test the stated PPU sample boundary and
//! the bus grant boundary separately where both are relevant.
//!
//! 1. **Frame and flags.** Set LYC=227 and all three PPU IRQ enables.
//!    Observe each IF source from clear. From line 159 c=1006, HBlank
//!    changes at 1007, requests DMA at 1007
//!    and sets IF bit 1 at 1009. Line 160 c=0 sets the VBlank flag, clears
//!    HBlank and requests VBlank DMA. IF bit 0 becomes readable at c=2.
//!    Line 227 clears VBlank at c=0, sets match at c=1 and sets IF bit 2
//!    at c=3. Line 227 still sets HBlank at c=1007 with no HBlank DMA.
//!    The next line is 0. Derivation: scheduler and IRQ edges in \[2]\[5].
//! 2. **Compare write.** On line 42 c=400, with previous LYC=7 and match
//!    IRQ enabled, write LYC=42 with effect at c=400. Match becomes true
//!    at 400, request at 401, IF bit 2 at 402. Clear IF and rewrite 42
//!    while match stays true. Expect no new request. Derivation: \[2]\[5].
//! 3. **Text map blocks and flips.** Mode 0 BG0, size 3, 4bpp, char block
//!    0, screen block 8, scroll (256,256). At source (256,256), block 11
//!    entry 0 is 0x3C02 (tile 2, both flips, palette bank 3). Set byte
//!    VRAM[95]=0x90 and BG palette[0x39]=0x001F. At line 0, x=0 is red.
//!    x=1 is backdrop when the low nibble is zero. Derivation: \[1]\[3].
//! 4. **Text bus trace.** Mode 0, only BG0 enabled, HOFS=0. Expect map
//!    reads at 32,64,…,992. For the first tile, 4bpp pattern reads are
//!    at 36,52. Switch the fixture to stable 8bpp and they are at
//!    36,44,52,60. Repeat with HOFS=7 and expect first map at 4 and
//!    first pattern at 8. Derivation: \[3].
//! 5. **Last text packet.** Mode 0, only BG3 enabled, HOFS=6. Expect
//!    a map at c=1003, then the first pattern at 1007. Independently
//!    enable only BG2 at HOFS=5. Its last map is at c=1006 and starts
//!    no pattern packet. Derivation: \[3].
//! 6. **Mode 1.** Enable BG0/1/2/3 and give only BG3 opaque content.
//!    First pixel is backdrop. Set affine BG2 origin to (0,0), map byte
//!    2 at screen base, tile 2 texel (0,0) to index 7, and palette[7]
//!    to 0x03E0. BG2 now contributes green at x=0. BG2 map/pattern
//!    samples are 34/35 and BG3 has no sample at 32/33. Derivation: \[1]\[3].
//! 7. **Affine wrap, clip and reload.** Mode 2 BG2, size 0, X=-256
//!    (fixed point), Y=0, PA=256, PC=0. With wrap, x=0 samples source
//!    (127,0) and x=1 (0,0). With wrap clear x=0 is backdrop even
//!    though map/pattern slots occur, and x=1 samples (0,0). Separately,
//!    PB=256 gives first-sample X of -1 on line 0 and 0 on line 1.
//!    Writing only Y on line 1 reloads only Y on line 2. On the next
//!    line 0, X starts at -1 again. Derivation: \[2]\[3].
//! 8. **Bitmap pixel classes.** With identity affine transform, mode 3
//!    sample 0x0000 at x=0 and expect opaque black over red backdrop, no
//!    palette reservation, VRAM at 35. In mode 4 select page 1 and
//!    store bytes 0,1 at 0xA000 and 0xA001. Backdrop red and palette[1]
//!    green give red, green at x=0,1. In mode 5, page 1 with all blue
//!    direct pixels gives blue at (159,127), red backdrop at (160,127)
//!    and (159,128). Derivation: \[1]\[3]\[4].
//! 9. **Bitmap OBJ boundary.** Use 4bpp tile 511 and then tile 512
//!    for an 8×8 OBJ with an otherwise valid nonzero texel to plot.
//!    In mode 0 both tile numbers fetch and draw. In mode 3 tile 511
//!    reserves no OBJ VRAM and produces no color, and tile 512 draws.
//!    Derivation: OBJ addresses and bank tests in \[3].
//! 10. **Byte and alias writes.** Outside all fetches, write byte 0xA5
//!     to palette offset 1 and BG VRAM offset 1. Their aligned
//!     halfwords become 0xA5A5. The same byte write to OAM offset 1
//!     or mode 0 VRAM 0x10001 leaves prior words intact. In mode 3,
//!     write halfword 0x1234 to 0x1C000 and 0x5678 to 0x18000. A read
//!     at 0x14000 returns 0x1234, while 0x18000 reads zero and the
//!     physical BG word at 0x10000 is unchanged. Derivation: \[1]\[3]\[5].
//! 11. **BG VRAM contention and old data.** Only BG0, mode 0, HOFS=0.
//!     Map at c=32 points at tile 0. Give its first two bytes 0x11,
//!     then attempt to write halfword 0x2222 with first grant c=36,
//!     the first pattern fetch. Either CPU or DMA is denied at 36 and
//!     commits at 37. Pixels x=0..3 retain index 1. Repeat with first
//!     grant c=35 and expect index 2 at x=0..3. Derivation: \[3]\[5].
//! 12. **Palette phases.** Use one solid indexed BG0 with index 1
//!     and no effects. First palette samples are 46 and 50. A store
//!     of new palette[1] first attempting grant 47 commits at 48,
//!     leaving old color at x=0 and new at x=1. With first grant 46,
//!     it succeeds and x=0 is new. Separately enable alpha against
//!     the backdrop and expect second palette samples at 48 and 52,
//!     with denied grants 49 and 53. Derivation: \[3]\[4]\[5].
//! 13. **OAM before OBJ.** OBJ0 ordinary 8×8 at (0,1), tile 0.
//!     On line 0 expect ATTR0/1 at c=40, ATTR2 at 42, then tile
//!     reads at 44,46,48,50. At c=44 also read ATTR0/1 of OBJ1.
//!     Word writes to OAM first attempting grant 41 retry at 42. A
//!     write changing ATTR0/1 with grant 40 takes effect before
//!     that sample. An OBJ VRAM halfword first attempting grant
//!     45 retries at 46 and cannot change the first two texels
//!     already captured at 44. Derivation: \[3]\[5].
//! 14. **Word store split under contention.** In vector 11's setting
//!     start a BG VRAM word write at c=34 with data 0x22223333.
//!     The low half commits at 35, the high at 37 after denial at
//!     36. If storing at the tested tile row, x=0..3 take index 3
//!     and x=4..7 take index 2. A grant trace must still include the
//!     denied cycle. Derivation: \[3]\[5].
//! 15. **Affine OBJ timing and bounding box.** OBJ0 affine 8×8 at
//!     (0,1), identity matrix. On line 0 OAM reads are 40 (ATTR0/1),
//!     42 (ATTR2), 44/46/48/50 (PA/PB/PC/PD). Read the next ATTR0/1
//!     at 52 and first OBJ0 tile byte at 54, then every other cycle
//!     through 68. Double its bounding box and move the target to
//!     local y=4, with constant opaque texture. Expect x=0..3
//!     backdrop, x=4..11 opaque and x=12..15 backdrop. Derivation: \[3].
//! 16. **Sprite budget.** Place ten double-size affine 64×64 OBJs
//!     at X=Y=0 with all-zero matrices and make their source center
//!     opaque. All are active on target line 1. With free mode set,
//!     the last OBJ VRAM sample is line 0 c=1002, and grant 1003
//!     is denied. With free mode clear, the last possible sample
//!     is line 1 c=38 and grant 39 is denied. Derivation: \[2]\[3]\[5].
//! 17. **Window priority.** Put opaque red BG0 and green BG1 under a
//!     blue OBJ. WIN0 reaches x=1..3 and selects BG0, WIN1 x=2..5
//!     selects BG1, and an opaque OBJ window covers x=0..7 and
//!     selects neither. WINOUT outside selects OBJ. On a shared
//!     active window line, x=0 is backdrop, x=1..3 red, x=4..5
//!     green, x=6..7 backdrop and x=8 blue (make the blue OBJ
//!     16 pixels wide). Separately set WIN0 left=238,right=2 and
//!     check the second active line for WIN0 at x=238,239,0,1 but
//!     not x=2. Derivation: \[1]\[3]\[4].
//! 18. **Blending.** Set ordinary BG0 red=31 and immediate BG1 blue=31
//!     as the respective targets, EVA=EVB=8. Expect 0x4010, and a
//!     second fetch at c=48 for x=0. With BG1 still present but
//!     only the backdrop marked second target, expect 0x001F and
//!     no second fetch. Replace the top with a semi-transparent OBJ
//!     of the same red, mark BG1 as second target, and disable
//!     window effects and T1. Expect 0x4010. For a separate direct
//!     BG color 0x8000, brighten by EVY=8 with T1 and window effects
//!     enabled, and expect 0x4210. Derivation: \[4].
//! 19. **Mosaic and green swap.** For a text BG with alternate red and
//!     green entries, set BG horizontal mosaic size 2. With red at x=0,
//!     x=0..3 show four red pixels. For a distinct vertical OBJ case,
//!     use height 4 mosaic and OBJ Y=1, with different opaque colors in
//!     texture rows 0 and 1. On line 2, the reference clamps its
//!     negative mosaic-adjusted local y to row 0. For green swap,
//!     disable mosaic, let a final pair be (0x003F,0x07E0). A bit-0
//!     write taking effect at c=51 swaps the greens at c=52, so the
//!     pair becomes (0x03FF,0x0420). Derivation: \[2]\[3]\[4].
//! 20. **Video DMA3.** Start with capture unarmed. At line 162 c=1
//!     enable repeating special DMA3 with count one and ordinary valid
//!     source/destination. Keep it enabled through the 162-to-163 edge.
//!     On the next frame expect 160 request timestamps from (2,3) to
//!     (161,3), no request at (162,3), and DMA3 enable clearing at
//!     (162,0). If still disabled at the following 162-to-163 edge,
//!     expect zero requests during the frame after that. First data
//!     beat is scheduled by DMA.
//!     Derivation: \[2]\[5].
//!
//! ## Known unknowns
//!
//! - U-2625 — DISPCNT bit 3 write/readback and transition into GB compatibility.
//! - U-2626 — Bitmap-mode VRAM hole reads and OBJ pattern address overflow.
//! - U-2627 — Forced-blank assertions and releases during active OBJ fetching.
//! - U-2628 — Layer enable latency and pipeline residue when mode changes live.
//! - U-2629 — End-of-line text fetches across HBlank and live scroll changes.
//! - U-2630 — Subcycle affine register latching and cross-axis reload effects.
//! - U-2631 — Tiled affine out-of-bounds VRAM reservations and addresses.
//! - U-2632 — Bitmap clipped reads, address width and wrap-bit behavior.
//! - U-2633 — OBJ Y overflow where both ends of a wrapped interval are visible.
//! - U-2634 — OBJ final fetch and final drawable slot with HBlank-free.
//! - U-2635 — Prohibited OBJ mode 3 and shape 3 on hardware.
//! - U-2636 — Transparent OBJ metadata and OBJ priority/mosaic latch updates.
//! - U-2637 — Window edge flags across offscreen edges, VBlank and live writes.
//! - U-2638 — Six-bit green and color arithmetic rounding on retail hardware.
//! - U-2639 — Exact green-swap and live window/effect sample boundaries.
//! - U-2640 — OBJ vertical mosaic with HBlank-free and frame rollover.
//! - U-2641 — Live MOSAIC changes that skip the counter reset value.
//! - U-2642 — DMA3 capture arming edge, frame parity and disable edge.
//! - U-2643 — Panel transfer functions and temporal response by model.
//! - U-2644 — Retail cold-reset timing and video RAM contents.
//!
//! ## References
//!
//! 1. Martin Korth, [GBATEK](https://problemkaputt.de/gbatek.htm),
//!    local pinned HTML SHA-256
//!    `d22096bb7a35d5ada5f345c9d8e38d011d6e39d7e9292b76d09509579865ac4d`.
//!    `gbatek.htm:586-629,776-892,902-1288,1296-1741,1747-1771,2317-2344,2385-2395`.
//! 2. [NanoBoyAdvance](https://github.com/nba-emu/NanoBoyAdvance) pin
//!    `55b5cf0ae3d929582ac5bfd486558173502b8354`, root `src/nba/src/`.
//!    `hw/ppu/ppu.cc:37-253` reset, scheduler, latch and DMA.
//!    `hw/ppu/registers.cc:9-292` port storage and writes.
//!    `bus/io.cc:12-41,198,233-385` bus decoding.
//! 3. Same NanoBoyAdvance pin and root.
//!    `hw/ppu/background.cc:8-167`, `hw/ppu/background.inl:4-268`
//!    background stages. `hw/ppu/sprite.cc:10-434` OBJ stages.
//!    `hw/ppu/window.cc:8-63` edge comparators.
//!    `hw/ppu/ppu.hh:45-155,402-445` memories and fetch timestamps.
//! 4. Same NanoBoyAdvance pin and root.
//!    `hw/ppu/merge.cc:18-267` compositing, palette and green swap.
//!    `hw/ppu/merge.cc:269-317` color arithmetic.
//! 5. Same NanoBoyAdvance pin and root.
//!    `bus/bus.hh:128-239`, `bus/bus.cc:183-229` grant and effect.
//!    `hw/dma/dma.cc:116-149,152-235` request and transfer.
//!    `hw/irq/irq.cc:102-159` IF and CPU IRQ propagation.
//! 6. [Mesen2](https://github.com/SourMesen/Mesen2) pin
//!    `b9fa69ddc6d0a331fb103fdb5eef6904305703c2`.
//!    `Core/GBA/GbaPpu.cpp:74-153,228-386,389-446,467-758,766-1005,1050-1166,1240-1497`.
//! 7. [mGBA test suite](https://github.com/mgba-emu/suite) pin
//!    `e6942030d25ffe3ba76c72b73a86da073ec857cc`.
//!    `src/video.c:197-266,272-400,682-686` includes visual raster
//!    and OAM update-delay experiments. The expectations above are
//!    derived from the cited references. These programs were not run.
//! 8. [Nathan Altice, *Who Are You? Nintendo's Game Boy Advance Platform*](https://library.peridot.systems/download/1632/pdf/1632.pdf#page=112),
//!    Game Boy Advance hardware comparison table.
//!    [Game Boy Advance family model differences](https://consolemods.org/wiki/GBA:Model_Differences),
//!    LCD illumination and model identifiers (single-source descriptions,
//!    no calibrated panel data).

#![no_std]
#![forbid(unsafe_code)]

pub mod ports;

mod affine;
mod bitmap;
mod compose;
mod inspect;
mod memory;
mod obj;
mod span;
mod state;
mod text;
mod timing;

use top_state::MemBlock;

pub use memory::VideoReadMapping;
pub use obj::SpriteView;
pub use state::AgbPpuState;

const WIDTH: usize = 240;
const HEIGHT: u8 = 160;

/// Cycle-driven Advance video device. The board settles PPU edges before
/// applying a CPU or DMA beat at the same oscillator cycle.
pub struct AgbPpu {
    state: AgbPpuState,
    palette: MemBlock,
    vram: MemBlock,
    oam: MemBlock,
}
