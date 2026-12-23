// SPDX-License-Identifier: MPL-2.0
//! Ricoh RP2C02 / RP2C07 / Dendy PPU variants.
//!
//! # Used in
//!
//! RP2C02G in NTSC NES and later Famicom systems, including Famicom Disk
//! System with its host PPU. RP2C07 in PAL NES. Dendy denotes the PAL
//! Famiclone timing profile associated with the 6538-class PPU. Earlier
//! RP2C02 revisions differ in CPU readback and are outside the RP2C02G
//! baseline (consensus \[1]\[5]\[8]\[9]\[10]\[20]).
//!
//! # Overview
//!
//! The board feeds a common master clock to the CPU and PPU. A `TopEmu` tick
//! is half a master period. The PPU fetches background and sprite data on
//! the cartridge bus, resolves their pixels through internal palette RAM,
//! drives composite video on VOUT and pulls the CPU's /NMI line low when
//! enabled during `VBlank`. `TopEmu` exposes the digital dot stream in §10.
//! Clock dividers and raster dimensions are consensus \[1]\[5]\[12]\[20].
//!
//! ```text
//! Profile   Master clock  Dot divider  CPU divider  Ticks/dot  Ticks/CPU cycle
//! RP2C02G   21.4772727 MHz      4            12             8          24
//! RP2C07    26.6017125 MHz    5            16            10          32
//! Dendy     26.6017125 MHz    5            15            10          30
//! ```
//!
//! # Register / port map
//!
//! ```text
//! Address      Port       Write / fields                           Read
//! $2000        PPUCTRL    7 NMI, 6 EXT direction, 5 sprite size,    I/O latch
//!                         4 BG CHR bank, 3 8x8 sprite CHR bank,
//!                         2 increment (+1/+32), 1:0 nametable
//! $2001        PPUMASK    7:5 emphasis, 4 sprites, 3 BG,            I/O latch
//!                         2 sprites left 8, 1 BG left 8, 0 gray
//! $2002        PPUSTATUS  I/O latch only                           7 VBlank, 6 sprite 0,
//!                                                                  5 overflow, 4:0 latch
//! $2003        OAMADDR    Primary OAM byte pointer                 I/O latch
//! $2004        OAMDATA    OAM byte, advance pointer                OAM byte or internal
//!                                                                  OAM bus, see §7
//! $2005        PPUSCROLL  Shared write pair, X then Y               I/O latch
//! $2006        PPUADDR    Shared write pair, high then low         I/O latch
//! $2007        PPUDATA    Data at current VRAM bus address         Buffered VRAM or palette
//! $4014        OAMDMA     SoC DMA source page (top-core::nes)      SoC bus behavior
//! $3F00-$3FFF  Palette    PPU space, low 6 bits stored via $2007     6 bits + I/O latch high 2
//! internal     v / t      Live / staged 15-bit scroll address
//! internal     x / w      3-bit fine X / shared 1-bit write toggle
//! ```
//!
//! CPU addresses $2008–$3FFF mirror $2000–$2007 every eight bytes. The
//! PPU addresses its own 14-bit bus. Its A13..0 correspond to v[13:0] on
//! ordinary idle/CPU accesses. The board owns CHR and nametable decode.
//! With PPUCTRL.6 clear, EXT is an input grounded on stock systems. With
//! bit 6 set it drives palette-select information for multi-PPU hardware.
//! OAM DMA feeds 256 writes through $2004 starting at OAMADDR. Bus takeover
//! and DMA timing belong to S-NES-SYS (consensus \[1]\[2]\[5]\[8]\[12]\[19]).
//!
//! # Behaviour and quirks
//!
//! ## 1. Raster and rendering enable
//!
//! Coordinates below use zero-based lines and dots. Visible lines are
//! 0–239, line 240 starts post-render, and the final line is pre-render.
//! Both layers share the memory-fetch and scroll machinery. Either
//! PPUMASK.3 or .4 enables that machinery on visible and pre-render lines.
//! Each layer's opacity and left-edge mask are independent of fetch
//! enable. With both bits clear, forced blanking stops scheduled tile
//! reads while the raster and video carrier continue (consensus \[1]\[5]\[7]\[8]\[13]).
//!
//! ```text
//! Profile   Dots x lines   VBlank set        VBlank clear    Short frame
//! RP2C02G   341 x 262      line 241 dot 1    line 261 dot 1  Odd, if enabled at skip
//! RP2C07    341 x 312      line 241 dot 1    line 311 dot 1  Never
//! Dendy     341 x 312      line 291 dot 1    line 311 dot 1  Never
//! ```
//!
//! Dendy extends the post-render interval through line 290. RP2C07 has
//! an independent OAM refresh window (§7). NTSC parity toggles every
//! frame. On an odd pre-render line, rendering at the skip takes the
//! counter directly from (261, 339) to (0, 0). That dot 0 completes the
//! last dummy nametable read. The frame takes 89,341 dots instead of
//! 89,342. Turning rendering off before the decision can retain the
//! extra dot, even if it is enabled later on line 0. PAL and Dendy
//! always take 106,392 dots. The NTSC skip and flag timing are
//! hw-measured \[1]\[5]\[7]\[11]\[13]\[20]. Mesen2 applies the PPUMASK
//! enable through a delayed dot update. Exact pin ordering during a
//! transition is unknown (U-1115, single-source (Mesen2) \[1]).
//!
//! ## 2. `VBlank`, status and NMI
//!
//! The PPU sinks /NMI while both the `VBlank` flag and PPUCTRL.7 are set.
//! Reading $2002 clears `VBlank` and w after sampling the status bits.
//! Writing it drives the I/O latch alone. Pre-render dot 1 clears the
//! `VBlank`, sprite-zero hit and overflow flags. Mesen2 clears the sprite
//! flags on entry to pre-render and ares places internal status events on
//! different dots. Use the documented RP2C02 timing (hw-measured
//! \[1]\[2]\[5]\[8]\[11]\[12]\[13]).
//!
//! On NTSC, a $2002 read at `VBlank` line dot 0 returns bit 7 clear and
//! inhibits the pending set and NMI for the frame. A read at dot 1 or 2
//! returns bit 7 set, clears it and shortens /NMI enough to suppress CPU
//! recognition in the documented alignment. Further from the edge the
//! read samples and clears normally. Turning NMI enable off near the
//! assertion can likewise end the low pulse before CPU sampling. An
//! enable transition from 0 to 1 with the flag still set pulls /NMI
//! low again, including late in `VBlank`. Writing enable=1 again while
//! the line stays low produces no new edge. An edge already captured by
//! the CPU survives a subsequent PPU deassertion. At the closing edge,
//! an enable can assert only for the time the `VBlank` flag is still set.
//! Keep the PPU line and CPU sampling separate on the shared tick grid.
//! The NTSC race is hw-measured. Use the same flag rules at each
//! profile's `VBlank` line pending regional sampling measurements
//! (U-1111, single-source (Mesen2) \[1]\[2]\[5]\[8]\[11]\[12]\[21]).
//!
//! ## 3. Power-up and reset
//!
//! On PPU reset, control, mask, t, x, w and the memory read buffer clear.
//! Reset restarts raster, divider, parity and video phase. v and the
//! palette retain their contents on reset. Cold v and OAMADDR start
//! at zero, while initial `VBlank`, palette, OAM and external RAM
//! contents have unspecified portions. The NES-001 reset button resets
//! the PPU and CPU. The NES-101 and Famicom buttons reset the CPU while
//! the PPU continues. See S-NES-SYS for board wiring. Use deterministic
//! power-on values for unspecified state (hw-measured reset observations
//! \[1]\[5]\[10]\[12]).
//!
//! Clear OAMADDR to zero on a PPU reset in the emulation contract
//! (the pinned Mesen2 and ares reset paths agree \[1]\[5]).
//! Blargg's NTSC reset measurements report OAMADDR retention across
//! PPU reset, with normal rendering free to change the pointer
//! afterward (hw-measured \[10], revision and reset timing in U-1112).
//!
//! The warm-up gate ignores $2000/$2001/$2005/$2006 writes, including
//! the toggle effects of the latter two, until first pre-render. Port
//! writes can still load the I/O latch. Published CPU-side windows
//! after joint reset are about 29,658 NTSC CPU cycles (711,792 half-master
//! ticks at that cycle count) and 33,132 PAL cycles (1,060,224 ticks).
//! These observations use a CPU reset/first-code reference and are
//! alignment-sensitive. Release on first pre-render dot 0 in the
//! deterministic model, as in Mesen2's optional first-frame gate.
//! Mesen2 also holds early $2007 reads at zero with that gate enabled.
//! ares resets state without a corresponding warm-up gate. The exact
//! sub-dot release and Dendy warm-up are unknown (U-1110, hw-measured
//! windows \[10], single-source (Mesen2) model \[1]\[2]\[5]\[6]).
//!
//! ## 4. I/O latch and PPUDATA
//!
//! The PPU's CPU-facing bus latch is separate from the CPU open bus and
//! the PPUDATA memory buffer. Refresh all eight bits on every PPU-port
//! write, including $2002 and inhibited writes. A $2002 read refreshes
//! bits 7:5, a readable $2004 or ordinary $2007 read refreshes all bits,
//! and a palette read refreshes bits 5:0. A write-only port read merely
//! samples the latch. Bits outside the respective refresh mask keep
//! their previous values and ages. At least one bit has been observed
//! to decay over about 3–30 ms, with temperature dependence. Use
//! Mesen2's per-bit frame ages as the deterministic baseline: on sampling
//! an undriven bit, clear it if the frame count is more than three
//! ahead of its last refresh. ares clears its latch at frame wrap.
//! Exact decay curves are unknown (U-1112, hw-measured range \[8],
//! single-source (Mesen2) expiry \[2]\[5]).
//!
//! An ordinary $2007 read returns the previous buffer, then replaces
//! it with the externally supplied byte at the current address.
//! A readable palette address returns the palette code immediately,
//! with bits 7:6 from the I/O latch. The external read still sees the
//! original $3Fxx address and refills the buffer from the data supplied
//! by the board. Ordinary CIRAM wiring maps that read to the same
//! nametable location as $2Fxx. Keep the original address visible to
//! the mapper. Writes leave the read buffer alone. Internal palette
//! writes store six bits and omit the external /WR. Palette readback
//! is present on the RP2C02G and H, with a reported corrupt alignment
//! (U-1113, consensus functional readback \[2]\[3]\[6]\[8]\[12]\[19]\[22]).
//!
//! Off the rendering lines or during forced blanking, a completed
//! $2007 access adds 1 or 32 to v modulo $8000, selected by PPUCTRL.2,
//! and updates the bus address. During rendering, the same access
//! clocks the coarse-X and fine-/coarse-Y increments in §5 regardless
//! of PPUCTRL.2. The external transfer can collide with active fetches
//! and use their address. Follow Mesen2's one-dot deferred increment.
//! Its rendering write model drives the low address byte as write
//! data, while ares writes CPU data. Both references approximate
//! close read strobes with a six-dot inhibition window in which a
//! repeated read returns open bus without a second refill/increment.
//! Exact strobe collisions, including CPU/DMA-induced extra reads, are
//! unknown (U-1113, consensus increment modes \[2]\[6]\[9], single-source
//! (Mesen2) write data and increment delay \[1]\[2]\[22]\[23]).
//!
//! ## 5. Scroll state and races
//!
//! v and t use bits 14:12 for fine Y, bit 11 for vertical nametable,
//! bit 10 for horizontal nametable, bits 9:5 for coarse Y and bits
//! 4:0 for coarse X. x is fine X and w=0 selects a first write.
//! PPUCTRL writes data[1:0] to t[11:10] without toggling w. $2002 reads
//! clear w. The write pair is shared, so $2005 and $2006 may be mixed.
//! Unlisted bits keep their value (consensus \[2]\[6]\[9]).
//!
//! ```text
//! Port   w before     Effects
//! $2005    0          t[4:0] = data[7:3], x = data[2:0], w = 1
//! $2005    1          t[9:5] = data[7:3], t[14:12] = data[2:0], w = 0
//! $2006    0          t[13:8] = data[5:0], clear t bit 14, w = 1
//! $2006    1          t[7:0] = data[7:0], w = 0, copy t to v after 3 dots
//! $2007    either     Increment v as in §4, t/x/w retain their values
//! ```
//!
//! At the end of each BG fetch group (dots 8, 16, …, 256, 328 and 336)
//! advance coarse X, wrapping 31 to 0 and toggling bit 10. Dot 256 also
//! increments fine Y. On fine-Y wrap from 7 to 0, advance coarse Y:
//! 29 wraps to 0 and toggles bit 11, 31 wraps to 0 without toggling,
//! and all other values advance by 1. Dot 257 copies t's horizontal
//! fields to v (mask $041F). Pre-render dots 280–304 inclusive copy
//! its vertical fields (mask $7BE0). These scheduled transfers and
//! increments require rendering to be enabled (consensus \[3]\[6]\[9]).
//!
//! A $2000 write spanning dots 257–258 can expose the CPU-side bus
//! value to the horizontal reload for the next line. Mesen2's optional
//! scroll-glitch model also lets coincident first $2005/$2006 writes
//! take affected X/nametable bits from the CPU bus on dot 257. When the
//! delayed second $2006 write collides with scroll events, the affected
//! bits can be `ANDed` with the competing v value. Mesen2's optional
//! approximation ANDs all bits on dot 257 and the horizontal mask
//! on an eight-dot increment, then reflects the result in t. ares
//! also models the AND on the vertical field at its increment.
//! Delayed transfer is consensus. The conflict is documented on
//! RP2C02, and the full latch/phase table remains unknown (U-1114,
//! hw-measured $2000 race \[8]\[22], single-source (Mesen2) collision
//! fallback \[1]\[2]\[6]\[9]).
//!
//! ## 6. Background fetch and shift pipeline
//!
//! On visible and pre-render lines with rendering enabled, dots 1–256
//! fetch 32 tiles. Each eight-dot group has four address/read pairs
//! at offsets 0/1, 2/3, 4/5 and 6/7. In order they fetch a nametable
//! tile at $2000 plus v[11:0], an attribute byte at $23C0 plus the
//! nametable bits and the byte's 4-by-4-tile cell index, then the low
//! and high CHR planes. The attribute cell index is
//! 8 × floor(coarse Y / 4) + floor(coarse X / 4). Attribute pairs
//! are ordered top-left, top-right, bottom-left, bottom-right in
//! increasing bit order. Low CHR address is the BG bank from
//! PPUCTRL.4 plus 16 × tile number plus fine Y. High CHR is eight
//! bytes later (consensus \[3]\[6]\[9]\[13]).
//!
//! Latch the fetched bytes and replenish the background shifters each
//! tile. The two pattern shifters carry the current and upcoming
//! eight-pixel planes, with the most significant pixel bit first.
//! The attribute bits are staged in parallel, held across their
//! tile's eight pixels. Fine X selects the tap in the shifting
//! stream. Dots 257–320 use the bus for sprite fetches (§7), 321–336
//! prefetch the next line's first two BG tiles, and 337–338 and
//! 339–340 execute two otherwise unused nametable reads. Treat them
//! as real board reads, including the shortened frame handoff.
//! Logical pixel x=0 corresponds to fetch schedule dot 1. On RP2C02,
//! sprite-zero hit can first latch on dot 2 (x=0), and die-derived
//! pixel-path timing places the first analog pixel at dot 4 in
//! the fetch-counter convention. The encoder tables use a timing
//! reference aligned to the output and account for pipeline delay
//! separately (consensus fetch and shift behavior \[3]\[6]\[13],
//! hw-measured edge timing \[13]\[16]\[17]).
//!
//! ## 7. Sprite evaluation, fetch and OAM ports
//!
//! Primary OAM is 64 entries of Y, tile, attributes and X. Y is the
//! line above the sprite's first visible row. Evaluate on visible
//! line L for L+1 using 0 ≤ L − Y < height without an 8-bit wrap.
//! During dots 1–64 odd reads supply $FF and even cycles clear the
//! 32-byte secondary OAM. Dots 65–256 alternate primary reads on
//! odd dots with evaluation/copy on even dots. Evaluation starts
//! from OAMADDR, normally zero. Copy the first eight in-range
//! sprites in order, preserving sprite-zero identity in the ordinary
//! aligned case. Out-of-range candidates advance to the next Y.
//! Pre-render skips normal clear/evaluation and still performs fetches.
//! Normal evaluation contributes no sprites on visible line 0
//! (consensus \[3]\[4]\[6]\[14]\[15]).
//!
//! Once eight slots fill, disable secondary writes. Starting at
//! byte m=0 of the next sprite n, test OAM[n][m] as a Y. A miss
//! increments n modulo 64 and m modulo 4 independently, with no
//! carry from m. This walks diagonally through tile, attributes and
//! X as though they were Ys and can falsely set overflow or skip a
//! real ninth sprite. A match sets overflow and advances the byte
//! pointer for four total byte visits including the match, carrying
//! m into n on wrap. Then realign m to zero and scan remaining Y
//! positions without copying. A wrap of n during the search ends
//! the search and leaves only repeated reads/failed copies through
//! dot 256. Secondary write attempts become reads. Ordinary
//! diagonal behavior is hw-measured \[4]\[6]\[14]. Abrupt rendering
//! changes and misaligned OAMADDR can also disturb the identity and
//! copy state (§7 below, U-1116 \[4]\[15]\[22]).
//!
//! Each of eight sprite fetch slots starts at dot 257 + 8 × slot.
//! It reads two garbage nametable addresses followed by pattern low
//! and high. Use the two NT read pairs established by RP2C02 die
//! analysis, including the first mixed address in §9. Both pinned
//! emulators simplify the second garbage read as an AT read. Secondary
//! OAM delivers Y, tile, attributes and X on the first four dots and
//! repeats X on the last four. The first unused slot may contain a
//! leftover Y byte accompanied by three $FF bytes. Later empty slots
//! supply $FF. Empty slots still perform CHR reads for tile $FF and
//! produce transparent pixels. Use the selected bank and row fields
//! from the slot for the hardware pattern address. Mesen2 forces
//! row zero for dummy CHR reads, so use that as the fallback where
//! an empty-slot waveform is unresolved (hw-measured RP2C02 fetch
//! schedule \[13]\[14]\[24], consensus slot width \[3]\[6],
//! single-source (Mesen2) dummy-row fallback \[3], U-1115).
//!
//! For an 8×8 sprite, PPUCTRL.3 selects bank $0000/$1000 and the tile
//! byte selects one of its 16-byte tiles. For an 8×16 sprite, tile
//! bit 0 selects that bank, the even tile is the top half and the
//! next tile is the bottom half. Vertical flip reverses the row
//! within the sprite's full height before choosing tile and row.
//! Horizontal flip reverses the bit order. The high plane is eight
//! bytes after the low. Attribute bits 1:0 select the sprite palette,
//! bit 5 places the sprite behind opaque BG, and bits 6 and 7 flip
//! X and Y. Attribute bits 4:2 are physically absent and read zero
//! from an attribute byte (consensus \[2]\[3]\[6]\[15]).
//!
//! Outside rendering/refresh, $2004 reads primary OAM at OAMADDR
//! without increment. Writes store at the pointer then add one modulo
//! 256. During RP2C02 rendering, reads expose the internal OAM byte
//! currently in use, including $FF during clear and the secondary
//! bytes during fetches. From dot 321 through the line boundary
//! the internal read points back to the first secondary byte.
//! Writes leave OAM data alone and add four
//! modulo 256, preserving the low two pointer bits. During rendering
//! dots 257–320 the PPU holds OAMADDR at zero. These documented
//! effects are the hardware baseline. Mesen2's read path omits the
//! PAL refresh and ares clears the low pointer bits on the glitch
//! increment (hw-measured \[2]\[3]\[6]\[14]\[15]).
//!
//! NTSC OAM is dynamic storage refreshed by rendering and ordinary
//! OAM accesses. A sufficiently long forced blank permits decay.
//! RP2C07 forces refresh on lines 265–310 even with PPUMASK.3/.4
//! clear. Reads and DMA can collide with that refresh, so the clean
//! `VBlank` write window ends before line 265. Prolonged forced blank leaves a potential
//! decay window outside those lines. PAL retention in that window
//! remains a measurement question (U-1112). Mesen2
//! starts refresh at 265 and approximates it with the evaluation
//! sequencer. Its write gate still allows a plain write if rendering
//! is disabled, while ares starts at 264 and gates refresh on
//! rendering. Follow the published RP2C07 window. For deterministic
//! decay where needed, Mesen2's optional model keeps last-access
//! time per eight-byte row and, after more than 3,000 CPU cycles
//! without service, replaces stale bytes with their addresses with
//! attribute bits 4:2 masked. Physical bit patterns and thresholds
//! are unknown (U-1112, hw-measured refresh window \[1]\[5]\[6]\[15],
//! single-source (Mesen2) decay model \[4]).
//!
//! On RP2C02G, starting rendering at pre-render with OAMADDR in
//! a nonzero eight-byte row can overwrite the first eight bytes
//! with that row. Mesen2 applies the aligned row copy in pre-render
//! dots 1–8. Mid-line disable can leave OAMADDR incremented by
//! one during evaluation. Switching OAM address sources at a
//! rendering enable/disable edge, or changing $2003 during an
//! active OAM access, can copy or corrupt a row in either OAM.
//! Use the documented aligned copy and Mesen2's scheduled corruption
//! model as the starting behavior. Full row/phase and revision
//! mapping is unknown (U-1116, hw-measured RP2C02 row copy
//! \[14]\[15]\[22], single-source (Mesen2) transition model \[1]\[3]\[4]).
//!
//! ## 8. Pixel priority and palette
//!
//! Mux the first opaque sprite pixel in secondary-OAM order. A sprite
//! behind opaque BG still prevents later sprites from winning that
//! pixel. Pixel value zero in either pattern stream is transparent.
//! With both sprite zero and BG opaque and both layers enabled for
//! that pixel, assert the sprite-zero hit flag even when BG wins
//! priority. For x<8 the independent left masks must both allow the
//! overlap. x=255 never hits. A disabled or clipped layer cannot
//! contribute to a hit. Overlap is tested before palette lookup, so
//! the visible colour code has no bearing on the hit. The flag
//! persists to pre-render as in §2 (consensus \[3]\[6]\[8]\[13]\[18]).
//!
//! Palette addressing repeats every $20 bytes throughout $3F00–$3FFF.
//! $3F10/$3F14/$3F18/$3F1C alias $3F00/$3F04/$3F08/$3F0C in
//! both directions. The normal transparent backdrop is $3F00 on
//! stock EXT wiring. In forced blank within the picture aperture,
//! v in $3F00–$3FFF (using its external 14-bit address) selects that
//! palette entry as the driven colour. Otherwise drive backdrop.
//! PPUMASK.0 applies a bitwise AND with $30 to the emitted colour
//! and to palette readback without changing stored RAM (consensus
//! \[2]\[3]\[6]\[8]). PPUMASK bits 5, 6, 7 select the carrier
//! attenuation phases for R, G, B on RP2C02G and G, R, B on
//! RP2C07 and the UA6538 Dendy baseline (hw-measured \[16]\[17]).
//! Mesen2 applies this regional mapping (single-source (Mesen2)
//! \[2]). The pinned ares PPU carries the bits in register order
//! through a shared colour decoder (comparison \[6]).
//! Rendering-disable palette corruption at certain fetch phases is
//! reported, with full alignments tracked in U-1113 (hw-measured
//! RP2C02 observations \[22]).
//!
//! ## 9. Cartridge-visible PPU bus
//!
//! Timestamp latched A0–A7, live A8–A13, external /RD and /WR
//! assertions/releases, data and direction in PPU ticks, retaining
//! master-half phase where observable. At the PPU pins, AD0–AD7
//! serve first as address and then as data. ALE enables the board's
//! low-address latch for the address dot. During the data dot the
//! cartridge sees the latched low address plus live high address
//! on dedicated edge pins, and the shared data pins carry the
//! transfer. During /RD the selected memory drives data. During
//! /WR the PPU drives the write byte. ALE is local to the PPU
//! and board latch on stock NES/Famicom wiring. On the first
//! sprite garbage read, the low
//! byte can still reflect dot 256's increments while the live
//! high byte has already changed with the horizontal reload.
//! Preserve the resolved address on both phases. Rendering reads
//! are separate strobes even when consecutive addresses are equal.
//! This fetch phasing follows RP2C02 die evidence \[12]\[13]\[24].
//! Neither emulator models all low-latch and strobe events
//! \[3]\[5]\[6] (U-1115).
//!
//! Ordinary visible dot 0 has no read strobe, but exposes an
//! address consistent with the first BG low-plane fetch. The
//! short NTSC frame uses that dot for the pending dummy read.
//! On entry to post-render, and when rendering shuts off mid-line,
//! the PPU returns the bus to v. During forced blank or `VBlank`,
//! CPU $2007 transfers are the only ordinary external strobes.
//! Publish address-only changes when the delayed second $2006
//! write takes effect and after a $2007 increment while rendering
//! is inactive. Preserve pin transitions even if no transfer
//! occurs, especially A12. Keep that window distinct from a
//! read or a write. Palette writes never assert the
//! external /WR, while palette reads issue the external refill
//! read. The ordinary post-render address takeover is documented
//! on line 240 dot 1 in die evidence. Mesen2 approximates it one
//! dot early and ares schedules it relative to its `VBlank` line.
//! Use the documented ordering for RP2C02G and track inactive
//! ALE/edge details across revisions in U-1115 (consensus address
//! visibility \[1]\[2]\[3]\[5]\[6]\[12]\[13], exact edge exceptions
//! \[13]\[24]\[25]).
//!
//! The board can route CIRAM enable/A10, own or replace
//! nametable/attribute storage and drive data for CHR reads.
//! Read data must feed the actual fetch or buffer on the proper
//! strobe. MMC3 observes the length of A12-low intervals and
//! qualified rising edges, including edges from CPU-driven
//! address changes. MMC5 can detect scanline boundaries from
//! three matching nametable reads and substitute attribute and
//! CHR data. MMC2/MMC4 use particular pattern reads to change
//! the CHR bank for subsequent reads. Preserve read order and
//! keep a distinct write path for board RAM. Deriving these
//! events from an abstract scanline counter loses information
//! the board observes (consensus bus roles \[2]\[3]\[6]\[19]\[26]).
//!
//! ## 10. Canonical digital output
//!
//! The `TopEmu` dot contract carries either a driven 6-bit palette
//! code after grayscale plus three logical R/G/B emphasis bits,
//! or an explicit blanking interval. A driven backdrop or forced
//! black in the video picture/border is a colour sample. Encoder
//! sync, porch and burst periods are timed blanking regions and
//! derive their waveforms from the raster profile. The full
//! stream is 341 dot positions per line (with the NTSC deletion
//! in §1) over 262 or 312 lines. Its logical tile/sprite aperture
//! is 256×240. NTSC has a driven backdrop border. RP2C07 has a
//! fixed black border that also covers visible line 0 and the
//! outer two picture pixels on each side. Represent that encoder
//! gate as blanking, with the RP2C07 black voltage. Apply the gate
//! at scanout independently of fetch and hit evaluation. Dendy-family
//! variants need separate border captures (U-1117). Use the RP2C07
//! encoder geometry as a provisional PAL profile (hw-measured
//! output timing \[13]\[16]\[17], emulator comparison \[1]\[6]).
//! This choice applies only to composite scanout. Dendy raster,
//! register and mapper timing follow their own rules in §§1–9.
//!
//! In the encoder timing reference of \[16] and \[17], RP2C02
//! picture lines drive visible data on dots 1–256, backdrop on
//! 257–267, and the following line's left border from dot 327
//! through its dot 0. Dot 326 drives a one-dot grayscale backdrop
//! pulse. Lines 240–241 continue the backdrop even though the
//! fetch engine is idle and the `VBlank` flag sets on line 241.
//! Vertical sync occupies lines 245–247. RP2C07's active span is
//! dots 5–256 on lines 1–239, with vertical sync on lines 270–272.
//! On ordinary lines, both profiles use horizontal sync at
//! dots 277–301 and burst at dots 306–320. Use the profile timing
//! through blanking and the separate VSYNC pulse/serration schedule
//! (hw-measured basis \[16]\[17]).
//!
//! To recover carrier phase, use elapsed half-master ticks
//! since the PPU's saved phase origin, modulo 12. Each emitted
//! NTSC dot advances phase by 8 and each PAL/Dendy dot by 10.
//! A complete line advances by 4 ticks on NTSC and 2 on PAL/Dendy.
//! An omitted NTSC dot contributes zero ticks. If the skip is
//! inhibited, count the full line. A mid-line mask write changes
//! the driven colour/fetch state but leaves the carrier running.
//! PAL additionally reverses the V component on successive
//! scanlines, including across the frame boundary, with the
//! burst phase tied to that line polarity. The published RP2C07
//! phase convention adds a temporary −3 carrier ticks on alternating
//! lines, giving a six-line pattern with a fixed phase from one
//! 312-line frame to the next. Raster parity decides
//! whether a skip is eligible. Current parity and coordinates
//! alone cannot reconstruct past inhibited skips. Retain the
//! master phase origin/elapsed ticks or the equivalent modulo-12
//! frame-start phase with raster state, then derive each line
//! locally. A per-line phase array is unnecessary. Mesen2 derives
//! NTSC phase from elapsed time and uses a simpler PAL approximation.
//! The `TopEmu` phase rule follows the published oscillator ratios
//! and line timing (hw-measured basis \[12]\[16]\[17], Mesen2
//! comparison \[1]).
//!
//! ## 11. Later RGB PPUs and verification media
//!
//! RP2C03/RP2C04/RP2C05 RGB PPUs, including VS palette permutations
//! and RP2C05 port/ID differences, are later work in #315/#316.
//! Their RGB and sync output requires a different video profile
//! (consensus \[2]\[8]\[12]\[20]).
//!
//! Verification targets from the pinned corpus manifest \[23].
//! These are media identifiers for later runs, with no results
//! claimed here.
//!
//! - `ppu_vbl_nmi/ppu_vbl_nmi.nes` (`VBlank`, NMI and frame parity)
//!   `8dbab1be785585c399cf055ef02147b788ab75fd80e81cf9568a2feafc03fb7d`.
//! - `ppu_open_bus/ppu_open_bus.nes` (I/O latch)
//!   `d4208a3ff6340532dd0fced7f9d408d5b6585853a0ddc9c1f64ee1722ef08e67`.
//! - `ppu_read_buffer/test_ppu_read_buffer.nes` (PPUDATA and palette refill)
//!   `230a52fc557c098eba163801d1b6bbf9f57fe8c5ff79a3f968c804dedb1290ba`.
//! - `dmc_dma_during_read4/double_2007_read.nes` (DMA-induced PPUDATA reads)
//!   `779e6e7db863a7405a3dda8723b8517a23d271e78ce4802970fb0a7d3039ce6b`.
//! - `oam_stress/oam_stress.nes` (OAM port and dynamic storage)
//!   `95882d72a7acabe928fd277e3b3e0372f21ef3d41e36d7d8fb17fc017a356f70`.
//! - `sprite_overflow_tests/2.Details.nes` (overflow evaluation)
//!   `6405a7ff1042fe7a50d9bfe521e43460a3251799425bd3e1863b29b67e7cd587`.
//! - `sprite_hit_tests_2005.10.05/05.left_clip.nes` (sprite-zero left-edge mask)
//!   `69b329658c17b953f149c2f0de77eb272089df22c815bd2fd3d6f43206791c13`.
//! - `sprite_hit_tests_2005.10.05/06.right_edge.nes` (sprite-zero right edge)
//!   `8e6653fcb869e06873e29e5e4423122ea72ba0bf38f3ba9e39f471420db759a4`.
//! - `mmc3_irq_tests/3.A12_clocking.nes` (cartridge-visible address changes)
//!   `3b936e1079f12bdc5e55aa82def017ddc76fd79e3879ff0478d41ca718302e7c`.
//!
//! # Known unknowns
//!
//! - U-1110 — Warm-up release phase and Dendy reset behavior.
//! - U-1111 — PAL/Dendy status and NMI sampling races.
//! - U-1112 — I/O latch and OAM retention, including OAMADDR at reset.
//! - U-1113 — PPUDATA collisions, palette read alignment and corruption.
//! - U-1114 — Scroll-transfer collisions at specific CPU/PPU phases.
//! - U-1115 — Sub-dot bus timing and clone/dummy-fetch traces.
//! - U-1116 — OAM row corruption and misaligned evaluation.
//! - U-1117 — Dendy-family composite border and phase details.
//!
//! # References
//!
//! \[1] Mesen2, Sour and contributors, regional clocks, reset, NMI, scanout
//! and deferred events, pinned
//! [`b9fa69ddc6d0a331fb103fdb5eef6904305703c2`](https://github.com/SourMesen/Mesen2/commit/b9fa69ddc6d0a331fb103fdb5eef6904305703c2).
//! `Core/NES/NesPpu.cpp:30–129,163–199,1178–1198,1249–1258,1335–1511`
//! (OAMADDR clear at line 103), `Core/NES/NesCpu.cpp:550–568`,
//! `Core/NES/NesConstants.h:6–12`.
//!
//! \[2] Mesen2, Sour and contributors, CPU-visible ports, buffered data,
//! scroll writes and latch age, pinned
//! [`b9fa69ddc6d0a331fb103fdb5eef6904305703c2`](https://github.com/SourMesen/Mesen2/commit/b9fa69ddc6d0a331fb103fdb5eef6904305703c2).
//! `Core/NES/NesPpu.cpp:201–259,332–552,553–580,585–594`,
//! `Core/Shared/SettingTypes.h:645–660`.
//!
//! \[3] Mesen2, Sour and contributors, scroll increments, fetch schedule,
//! palette and pixel priority, pinned
//! [`b9fa69ddc6d0a331fb103fdb5eef6904305703c2`](https://github.com/SourMesen/Mesen2/commit/b9fa69ddc6d0a331fb103fdb5eef6904305703c2).
//! `Core/NES/NesPpu.cpp:597–763,805–956`,
//! `Core/NES/BaseNesPpu.cpp:63–103`; `Core/NES/BaseMapper.cpp:790–804`.
//!
//! \[4] Mesen2, Sour and contributors, OAM sequencer, row aging and
//! corruption, pinned
//! [`b9fa69ddc6d0a331fb103fdb5eef6904305703c2`](https://github.com/SourMesen/Mesen2/commit/b9fa69ddc6d0a331fb103fdb5eef6904305703c2).
//! `Core/NES/NesPpu.cpp:959–1163,1288–1330`,
//! `Core/NES/NesPpu.h:35–36`.
//!
//! \[5] ares, ares contributors, regional raster, interrupt sequence and
//! reset, comparison
//! [`f14ca4059b788e1f8e57ccafa98d70b0bdfcb558`](https://github.com/ares-emulator/ares/commit/f14ca4059b788e1f8e57ccafa98d70b0bdfcb558).
//! `ares/fc/ppu/ppu.hpp:22–25,175–186`, `ares/fc/ppu/ppu.cpp:48–90,118–134`.
//!
//! \[6] ares, ares contributors, video memory, ports, scroll, sprite and
//! dot scheduling, comparison
//! [`f14ca4059b788e1f8e57ccafa98d70b0bdfcb558`](https://github.com/ares-emulator/ares/commit/f14ca4059b788e1f8e57ccafa98d70b0bdfcb558).
//! `ares/fc/ppu/memory.cpp:1–190`, `ares/fc/ppu/render.cpp:1–202`,
//! `ares/fc/ppu/color.cpp:1–39`,
//! `ares/fc/ppu/sprite.cpp:1–93`, `ares/fc/ppu/scroll.cpp:1–79`.
//!
//! \[7] [Cycle reference chart](https://www.nesdev.org/wiki/Cycle_reference_chart),
//! `NESdev` Wiki contributors, oscillator ratios and regional timings.
//!
//! \[8] [PPU registers](https://www.nesdev.org/wiki/PPU_registers),
//! `NESdev` Wiki contributors, port fields, readback and register races.
//!
//! \[9] [PPU scrolling](https://www.nesdev.org/wiki/PPU_scrolling),
//! `NESdev` Wiki contributors, live/staged address and scroll clock rules.
//!
//! \[10] [PPU power up state](https://www.nesdev.org/wiki/PPU_power_up_state),
//! `NESdev` Wiki contributors, initial register values table and OAMADDR
//! note 1, NTSC measurements by blargg and PAL follow-up by nocash and
//! contributors.
//!
//! \[11] [PPU frame timing](https://www.nesdev.org/wiki/PPU_frame_timing),
//! `NESdev` Wiki contributors, RP2C02 frame shortening and status-read tests.
//!
//! \[12] [PPU pinout](https://www.nesdev.org/wiki/PPU_pinout),
//! `NESdev` Wiki contributors, video, reset, interrupt and memory bus signals.
//!
//! \[13] [PPU rendering](https://www.nesdev.org/wiki/PPU_rendering) and
//! [PPU signals](https://www.nesdev.org/wiki/PPU_signals), `NESdev` Wiki
//! contributors, RP2C02 fetch pipeline and die-derived signal timing.
//!
//! \[14] [PPU sprite evaluation](https://www.nesdev.org/wiki/PPU_sprite_evaluation),
//! `NESdev` Wiki contributors, timed OAM reads corroborated with Visual 2C02.
//!
//! \[15] [PPU OAM](https://www.nesdev.org/wiki/PPU_OAM) and
//! [PPU programmer reference](https://www.nesdev.org/wiki/PPU_programmer_reference),
//! `NESdev` Wiki contributors, OAM port restrictions and PAL refresh measurements.
//!
//! \[16] [NTSC video](https://www.nesdev.org/wiki/NTSC_video) and
//! [Colour emphasis](https://www.nesdev.org/wiki/Colour_emphasis),
//! `NESdev` Wiki contributors, RP2C02 waveform, border, phase and
//! PAL/Dendy emphasis measurements.
//!
//! \[17] [PAL video](https://www.nesdev.org/wiki/PAL_video),
//! `NESdev` Wiki contributors, RP2C07-0 decoder analysis and 6538 capture.
//!
//! \[18] [PPU sprite priority](https://www.nesdev.org/wiki/PPU_sprite_priority),
//! `NESdev` Wiki contributors, sprite selection before BG priority.
//!
//! \[19] [PPU memory map](https://www.nesdev.org/wiki/PPU_memory_map) and
//! [Cartridge connector](https://www.nesdev.org/wiki/Cartridge_connector),
//! `NESdev` Wiki contributors, address ownership, CIRAM wiring and edge signals.
//!
//! \[20] [PPU variants](https://www.nesdev.org/wiki/PPU_variants),
//! `NESdev` Wiki contributors, system and part identification.
//!
//! \[21] [NMI](https://www.nesdev.org/wiki/NMI), `NESdev` Wiki contributors,
//! line drive, re-enabling and CPU edge recognition.
//!
//! \[22] [Errata](https://www.nesdev.org/wiki/Errata), `NESdev` Wiki
//! contributors, palette, scroll, OAM and reset edge cases.
//!
//! \[23] [NES verification media](https://github.com/Tower-of-Power/topemu/blob/37bed993244512ccabd7f208609a46b44b74d361/corpus/testroms/nes.sha256),
//! `TopEmu` manifest, `corpus/testroms/nes.sha256:69,100,111,114–116,137–138,145`,
//! pinned `37bed993244512ccabd7f208609a46b44b74d361`.
//!
//! \[24] [Visual 2C02](https://www.nesdev.org/wiki/Visual_2C02), Quietust and
//! `NESdev` contributors, RP2C02 die analysis, and
//! [mapper fetch discussion](https://forums.nesdev.org/viewtopic.php?p=120636),
//! ulfalizer and lidnariq, two NT reads in the sprite fetch sequence.
//!
//! \[25] [NES CPU PPU Internal/External questions](https://forums.nesdev.org/viewtopic.php?t=25289),
//! Fiskbit and `NESdev` contributors, idle address visibility and ALE caveat.
//! [NTSC and sprite 0 hit](https://forums.nesdev.org/viewtopic.php?p=145811),
//! Anes and `NESdev` contributors, pipeline timing convention.
//!
//! \[26] [MMC3](https://www.nesdev.org/wiki/MMC3),
//! [MMC5](https://www.nesdev.org/wiki/MMC5),
//! [MMC2](https://www.nesdev.org/wiki/MMC2) and
//! [MMC4](https://www.nesdev.org/wiki/MMC4), `NESdev` Wiki contributors,
//! board-visible fetch and address semantics.
//!
//! # Provenance
//!
//! Stage 1 research by `gpt-6.2-sol` for issue #499, part of M-NES #353.
//! Vendor source exposure was zero. Anyone who researched this PPU is
//! excluded from its Stage 2 implementation. Implement from the
//! specification and independent verification media.
#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic)]

pub mod bus;
pub mod evidence;
pub mod extra_sprites;
pub mod pipeline;
pub mod regs;
pub mod sprites;
pub mod state;

#[cfg(test)]
mod tests;

pub use bus::{ArrayPpuBus, DotEvent, PpuBus, PpuRevision};
pub use evidence::{
    DotClass, NESV_MAGIC, NESV_VERSION, NesVideoEvidence, NesVideoMetadata, carrier_phase_at_dot,
    decode_dot_code, encode_dot_code, encode_pixel_code, nesv_digest, normalize_emphasis,
    write_nesv,
};
pub use extra_sprites::ExtraSprites;
pub use pipeline::Ppu;
pub use regs::{current_dot_position, dots_until_next_frame_cut, palette_index};
pub use state::{
    FLAG_NMI_LOW, FLAG_OVERFLOW, FLAG_SPRITE0, FLAG_SUPPRESS_VBL, FLAG_VBLANK, FLAG_W,
    FLAG_WARM_UP, PpuState,
};
