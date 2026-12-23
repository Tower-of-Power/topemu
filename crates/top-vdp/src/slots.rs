// SPDX-License-Identifier: MPL-2.0
//! Mode 5 stable-width slot schedules (`Width`, `Access`, `Line`).
//! Slot zero fetches horizontal scroll. Full detail below; crate-level
//! behaviour notes, the claim index and references are in
//! `crates/top-vdp/src/lib.rs`.
//!
//! ### Slot schedule
//!
//! A line is a fixed sequence of memory slots. The sequence below is Kabuto's, for an active line with the display enabled and the horizontal mode stable for the whole line. It is not the schedule of every line. Deep vertical blank, the borders, and any line with the display disabled use the inactive pattern in the third column. The line at internal V `0x1FF` (the line before the first active line) keeps the active pattern when the display is enabled, because line 0's sprites are fetched there. The first line of vertical blank is a partial exception, described after the tables.
//!
//! Symbols:
//!
//! | symbol | meaning |
//! |---|---|
//! | `H` | Horizontal scroll. One 32-bit read: plane A word, then plane B word. |
//! | `s` | Sprite pattern, phase 3. One 8-pixel tile row. |
//! | `S` | Sprite attributes, phase 2. Tile word and X word. |
//! | `A` | Plane A or window nametable word. |
//! | `B` | Plane B nametable word. |
//! | `a` | Plane A or window pattern, one 8-pixel row. |
//! | `b` | Plane B pattern, one 8-pixel row. |
//! | `~` | External slot. The FIFO may pop here. A DMA source read is not special to this symbol; see DMA. |
//! | `r` | VRAM refresh. Not an external slot. The following slot is not a DMA source read. |
//!
//! Each access is 32 bits wide. That is one tile row, or two nametable words, or a sprite's tile word plus its X word, or both planes' scroll words. `A` then later `a` are separate slots; the 32-bit width is why a nametable fetch can carry a second word that Mode 4 and the debug-border logic observe, but Mode 5 nametable rendering uses the addressed word.
//!
//! The pattern, in Kabuto's notation:
//!
//! ```text
//! H40: H ssss A s aa B s bb  ((A ~ aa B S bb) × 3   A r aa B S bb) × 5   ~ ~   s × 23   ~   s × 11
//! H32: H ssss A s aa B s bb  ((A ~ aa B S bb) × 3   A r aa B S bb) × 4   ~ ~   s × 13   ~   s × 13   ~
//! ```
//!
//! The H32 string is Kabuto's. The die model and `BlastEm` put the external slot inside the H32 sprite burst one slot later: `~ ~ s × 14 ~ s × 12 ~`. The H32 table below follows the die model and `BlastEm` (E14 at slot 157) since the implementation round of 2026-11-30 (reference 169). Kabuto's slot 156 is noted on that row. See H32 X column and U-0301.
//!
//! Active-line counts: H40 is 210 slots, 18 external, 5 refresh, 40 sprite-pattern, 20 sprite-mapping. H32 is 171 slots, 16 external, 4 refresh, 32 sprite-pattern, 16 sprite-mapping. The sprite-pattern counts are the per-line pixel budgets (40×8 = 320, 32×8 = 256). Inactive-line counts are in the paragraphs after each table. They are not these numbers.
//!
//! Slot 0 of the tables is the `H` fetch. It is not pixel 0. Walk two pixels per slot. Kabuto's anchor for H40: of the 15 external slots inside the repeated tile pattern, the first falls in horizontal blank, and the next falls at display X = −3. The derived X column uses that anchor and 2 pixels per slot. It is arithmetic on a measured pattern, not a second measurement. CRAM dots land on these external slots; the visible ones are called out.
//!
//! | E | slot | display X (derived) | visibility |
//! |---:|---:|---:|---|
//! | 0 | 14 | -19 | In horizontal blank. Invisible for CRAM dots. |
//! | 1 | 22 | -3 | Anchor: display X = −3. Kabuto, oscilloscope/capture. |
//! | 2 | 30 | 13 | Active. Visible. |
//! | 3 | 46 | 45 | Active. Gap is 32 px because a refresh block was skipped. |
//! | 4 | 54 | 61 | Active. Visible. |
//! | 5 | 62 | 77 | Active. Visible. |
//! | 6 | 78 | 109 | Active. Refresh block skipped. |
//! | 7 | 86 | 125 | Active. Visible. |
//! | 8 | 94 | 141 | Active. Visible. |
//! | 9 | 110 | 173 | Active. Refresh block skipped. |
//! | 10 | 118 | 189 | Active. Visible. |
//! | 11 | 126 | 205 | Active. Visible. |
//! | 12 | 142 | 237 | Active. Refresh block skipped. |
//! | 13 | 150 | 253 | Active. Visible. |
//! | 14 | 158 | 269 | Active. Visible. Last of the 13 well-visible mid-tile slots. |
//! | 15 | 173 | 299 | Active. First of the two adjacent end-of-tiles slots. |
//! | 16 | 174 | 301 | Active. Second of those two. Well visible. |
//! | 17 | 198 | 349 | Horizontal blank, after the sprite-pattern burst. Invisible. |
//!
//! The die model reproduces this H40 column exactly. A CPU loop streaming CRAM writes into entry 0 during active display changes the backdrop at display X = −3, 13, 45, 61, 77, 109, 125, 141, 173, 189, 205, 237, 253, 269, 299 and 301, and at no other X (Nuked-MD sim, decoded DAC output). E0 and E17 fall in blanking. In internal-H terms: slot `k` of the table starts at internal H `0x1E9 + 2k` (mod `0x200`; the VRAM RAS of the `H` fetch falls at `0x1E9`), and the CRAM write it makes reaches the DAC two pixels later. E1 starts at `0x015`, so its dot leaves the DAC at `0x017`, which is X = `0x017` − `0x01A` = −3. Hence dot X = (internal H of the slot) − `0x018`. The `0x018` in that formula is the slot start plus the two-pixel write-to-DAC delay, measured from an active start at `0x01A`. It is not the active start, and a model that starts the picture at `0x018` and draws the dot at the slot's own count gets the same dot X but puts the whole picture, both borders and every pixel-timed raster effect two pixels early against HSYNC, the H blank flag and the HV counter (re-checked 2026-11-30, VDP-H40, below).
//!
//! #### H32 X column (die model)
//!
//! H32 follows the same rule: two pixels per slot, slot 22 at display X = −3, dot X = internal H of the slot − `0x018`. As in H40, the die model shows the dot at the DAC two pixels after the slot starts, with X = 0 at internal H `0x01A`; the H32 picture position this needs is the die model's, not Exodus's (see Horizontal sections). Measured the same way on the die model, H32 dots land at X = −3, 13, 45, 61, 77, 109, 125, 141, 173, 189, 205, 235, 237 and 267. The last one is in the right border, which shows the backdrop up to X = 269, so it is visible.
//!
//! | E | slot | internal H | display X | visibility |
//! |---:|---:|---:|---:|---|
//! | 0 | 14 | `0x005` | −19 | In blanking. Invisible. |
//! | 1 | 22 | `0x015` | −3 | Left border. Visible. |
//! | 2 | 30 | `0x025` | 13 | Active. |
//! | 3 | 46 | `0x045` | 45 | Active, after a refresh block. |
//! | 4 | 54 | `0x055` | 61 | Active. |
//! | 5 | 62 | `0x065` | 77 | Active. |
//! | 6 | 78 | `0x085` | 109 | Active, after a refresh block. |
//! | 7 | 86 | `0x095` | 125 | Active. |
//! | 8 | 94 | `0x0A5` | 141 | Active. |
//! | 9 | 110 | `0x0C5` | 173 | Active, after a refresh block. |
//! | 10 | 118 | `0x0D5` | 189 | Active. |
//! | 11 | 126 | `0x0E5` | 205 | Active. |
//! | 12 | 141 | `0x103` | 235 | Active. First of the two end-of-tiles slots. |
//! | 13 | 142 | `0x105` | 237 | Active. |
//! | 14 | 157 (die, `BlastEm`, current table) / 156 (Kabuto) | `0x123` / `0x121` | 267 / 265 | Right border. Visible either way. |
//! | 15 | 170 | `0x1E7` | — | Blanking. Invisible. |
//!
//! Confidence: `hw-measured` by die analysis (Nuked-MD sim, VRAM-bus trace for the slot positions and DAC output for X). `BlastEm`'s H32 line has its mid-burst external slot at its `hslot` 145, which is internal H `0x122`–`0x123`, so `BlastEm` agrees with the die on E14 (`consensus` of the die model and `BlastEm` against Kabuto's string). E0 to E13 and E15 also follow from Kabuto's string plus the H40 anchor rule, so only E14 depends on which string is right. A console capture of H32 CRAM dots settles it (U-0301).
//!
//! **Which lines use which column.** Four rows:
//!
//! 1. Active picture rows with the display on. Second column. External slots are only the `~` cells. Refresh slots are the five (H40) or four (H32) `r` cells. FIFO pops only on `~`.
//! 2. Internal V = `0x1FF` with the display on. Same active column, from internal H `0x14F` (H40) or `0x10F` (H32) onward; see *Where the schedule switches* below. Exodus treats this line as active for access limits and reads sprite mapping on it, which is what line 0's sprites need. ares clears its vblank flag on this line at the vertical-increment point, not at the start of the line, so the fetches before that point still see vblank.
//! 3. Deep blank, the borders (other than that `0x1FF` line), and any row with the display disabled. Third column. Every former rendering slot is external, except slot 6, which is a refresh. H40: 6 refresh, 204 external. H32: 5 refresh, 166 external. DMA source reads are the external slots minus the slot after each refresh: 198 (H40) and 161 (H32). Software does not have to turn the display off to get this bandwidth during deep vertical blank. The previous text, which kept the active `~` count through vertical blank, understated that bandwidth by about eleven times.
//! 4. The first line of vertical blank. It is the inactive column except for two sprite-pattern fetches at its start; see *Where the schedule switches*. Kabuto measured only four pattern fetches on the line after the last active line, before the prefetch for line 511 resets the sprite index. These are those four: two before the V-counter increment and two after it.
//!
//! **Where the schedule switches.** The choice between the active and the inactive column is made per line, but it does not change at slot 0. It changes at internal H `0x14F` (H40) or `0x10F` (H32), the third slot after the V-counter increment (`0x149`→`0x14A`, `0x109`→`0x10A`). In the slot numbering of the tables (slot 0 is the `H` fetch, internal H `0x1E9` in both modes), that is slot 179 (H40) or slot 147 (H32). The slot-schedule change therefore lands inside the sprite-pattern burst:
//!
//! | transition | H40 | H32 |
//! |---|---|---|
//! | Last active line → first blank line (V `0x0DF`→`0x0E0` in V28, `0x0EF`→`0x0F0` in V30) | Slots 0–178 of the last active line's row are the active column. Slots 175 and 176 fetch sprite patterns before the V increment, and 177 and 178 fetch them after it. From slot 179 the inactive column applies, and it stays for every slot until the next switch. | Same, with slots 143–146 as the four fetches and the inactive column from slot 147. |
//! | Line `0x1FE` → line `0x1FF` (display on) | Slots 0–178 of the `0x1FE` row are the inactive column. Slots 175–178 are external, because the line is still inactive. The active column applies from slot 179: 19 sprite-pattern fetches, E17 at 198, 11 sprite-pattern fetches, then the whole `0x1FF` row. | Inactive through slot 146; active from slot 147 (the rest of the burst with its mid-burst external E14, and the end external at 170). |
//!
//! The burst that starts on line `0x1FF` is phase 3 for line 511. There was no phase 2 on line `0x1FE`, so it fetches with whatever phase 2 last left in its buffer (the die model refetched the tile rows phase 2 had prepared for the first blank line). Its pixels are never shown. Line 0's own phase 2 runs on the `0x1FF` row and its phase 3 starts at slot 175 of that row.
//!
//! DMA and FIFO budget, H40: on the last active row, the active `~` slots E0–E16, then every slot from 179 to 209 (the inactive column has no refresh there); on the `0x1FE` row, every inactive external slot up to slot 178 (slots 175–178 included), then E17 at 198. H32 is the same with 147 for 179, 143–146 for 175–178, and E14/E15 for E17. Every inactive refresh slot (6, 38, … 166) is before the switch, so the last active row keeps the active line's five (H40) or four (H32) refreshes, and the `0x1FE` row has all six or five.
//!
//! Confidence: `hw-measured` by die analysis. Our simulation of Nuked-MD, NTSC V28, display enabled, H40 and H32, traced RAS/CAS/OE/WE on the VRAM bus with the internal H and V counters, and classified every access by address. The four fetches agree with Kabuto's `hw-measured` count. Other line counts (V30, PAL) use the same V-counter comparison and are expected to switch the same way. Only NTSC V28 was simulated.
//!
//! The third column is the inactive pattern, not "display disabled" alone. Exodus selects it when the display is off or the row is outside the active scan, and its comment records one extra refresh on non-active lines. ares replaces exactly one sprite-pattern fetch (the fetch it numbers 38 in H40 and 30 in H32, which is slot 6 of these tables) with a refresh when its display-enable latch is clear, and that latch is clear for the whole of vblank as well as when the register bit is off. `BlastEm`'s inactive line runs an external operation on every slot that is not a refresh, and its H40 refresh list has six indices (26, 59, 90, 122, 154, 250 in its own numbering). The sixth is this inactive slot, not a sixth refresh on the active line. Its H32 inactive list is commented as a guess. Genesis Plus GX's blank DMA rate is 204 external slots (H40) or 166 (H32), then one source slot removed per refresh, and the refresh counts it subtracts are 6 and 5, giving 198 and 161 source words on a fast destination. The blank test is "status bit 3 set, or register `$01` bit 6 clear", so vertical blank and display-off share that rate.
//!
//! **The sixth refresh, die-model result (2026-11-30).** In the simulated die model, a deep-blank line and a display-disabled active line both have six refreshes in H40 (internal H `0x1F5`, which is slot 6, then `0x035`, `0x075`, `0x0B5`, `0x0F5`, `0x135`) and 204 external slots, and five refreshes and 166 external slots in H32. That makes the sixth refresh `hw-measured` by die analysis. What the die-model trace does not show is the 68000-side DMA source block after each refresh, so 198 versus Kabuto's 200 source words is still open (U-0114). The paragraph that follows is the earlier reasoning, kept for the DMA count.
//!
//! **Earlier note: the sixth refresh was not `hw-measured`.** Kabuto's fast-DMA measurement is that the VDP skips two internal cycles, five times per line, and that a fast transfer therefore loses 10 slots a line. The 2.4-clocks-per-word fit only closes when almost every slot is free, so this is a measurement of the fast path (blank or display-off), not of the active line. His other sentence, that a disabled display "still does those refresh cycles and uses all other cycles as access slots", names the active-line refreshes and does not mention a sixth. Both can be read as "five refreshes, and the slot after each is blocked". The four cores add a sixth refresh at slot 6. Default for an implementer: the four-core inactive map (slot 6 = `r`), tagged `consensus` of implementations, not `hw-measured`. Kabuto's 10 lost slots is the measurement that would overturn it. The difference is two source slots a line, about one percent, which is much smaller than the vertical-blank bandwidth error above. The test ROM counts lost slots on a display-off line and on a deep-blank line separately. H40: 12 lost (198 source words) versus 10 lost (200 source words). They might differ from each other.
//!
//! Switching H32/H40, or disabling the display, in the middle of a line does not blend the two patterns in any documented way. Kabuto's observed effects of toggling register `$0C` bit 7 mid-line include a line counter that skips, a line counter that double-steps, sprites dropping out, and garbage cells. There is no complete pattern for those partial lines. `U-0002`. Display enable is sampled per slot for the fetch pattern. How soon status bit 3 follows a mid-line change of the same bit is a different question; see Status register.
//!
//! ### H40 active line, normal clock select (register $0C bits 7 and 0 both 1)
//!
//! | slot | symbol | inactive line | what the slot does |
//! |---:|:---:|:---:|---|
//! | 0 | `H` | `~` | Horizontal scroll. One 32-bit read: plane A scroll word then plane B scroll word. |
//! | 1 | `s` | `~` | Sprite pattern. Phase 3. One 32-bit read: one 8-pixel row of one sprite tile. |
//! | 2 | `s` | `~` | Sprite pattern. Phase 3. One 32-bit read: one 8-pixel row of one sprite tile. |
//! | 3 | `s` | `~` | Sprite pattern. Phase 3. One 32-bit read: one 8-pixel row of one sprite tile. |
//! | 4 | `s` | `~` | Sprite pattern. Phase 3. One 32-bit read: one 8-pixel row of one sprite tile. |
//! | 5 | `A` | `~` | Plane A / window nametable. One word (the other 16 bits of the 32-bit read are the paired fetch). |
//! | 6 | `s` | `r` | Active: sprite pattern, phase 3, one 8-pixel row of one sprite tile. Inactive: VRAM refresh. The following slot is not a DMA source read. |
//! | 7 | `a` | `~` | Plane A / window pattern. 32-bit read, one 8-pixel row. |
//! | 8 | `a` | `~` | Plane A / window pattern. 32-bit read, one 8-pixel row. |
//! | 9 | `B` | `~` | Plane B nametable. |
//! | 10 | `s` | `~` | Sprite pattern. Phase 3. One 32-bit read: one 8-pixel row of one sprite tile. |
//! | 11 | `b` | `~` | Plane B pattern. 32-bit read, one 8-pixel row. |
//! | 12 | `b` | `~` | Plane B pattern. 32-bit read, one 8-pixel row. |
//! | 13 | `A` | `~` | Plane A / window nametable. One word (the other 16 bits of the 32-bit read are the paired fetch). |
//! | 14 | `~` | `~` | External slot E0. External slot. FIFO pop, or a CPU data-port access. A DMA source read is not special to this slot; see DMA. |
//! | 15 | `a` | `~` | Plane A / window pattern. 32-bit read, one 8-pixel row. |
//! | 16 | `a` | `~` | Plane A / window pattern. 32-bit read, one 8-pixel row. |
//! | 17 | `B` | `~` | Plane B nametable. |
//! | 18 | `S` | `~` | Sprite mapping. Phase 2. One 32-bit read: tile word and X word of one on-line sprite. |
//! | 19 | `b` | `~` | Plane B pattern. 32-bit read, one 8-pixel row. |
//! | 20 | `b` | `~` | Plane B pattern. 32-bit read, one 8-pixel row. |
//! | 21 | `A` | `~` | Plane A / window nametable. One word (the other 16 bits of the 32-bit read are the paired fetch). |
//! | 22 | `~` | `~` | External slot E1. External slot. FIFO pop, or a CPU data-port access. A DMA source read is not special to this slot; see DMA. |
//! | 23 | `a` | `~` | Plane A / window pattern. 32-bit read, one 8-pixel row. |
//! | 24 | `a` | `~` | Plane A / window pattern. 32-bit read, one 8-pixel row. |
//! | 25 | `B` | `~` | Plane B nametable. |
//! | 26 | `S` | `~` | Sprite mapping. Phase 2. One 32-bit read: tile word and X word of one on-line sprite. |
//! | 27 | `b` | `~` | Plane B pattern. 32-bit read, one 8-pixel row. |
//! | 28 | `b` | `~` | Plane B pattern. 32-bit read, one 8-pixel row. |
//! | 29 | `A` | `~` | Plane A / window nametable. One word (the other 16 bits of the 32-bit read are the paired fetch). |
//! | 30 | `~` | `~` | External slot E2. External slot. FIFO pop, or a CPU data-port access. A DMA source read is not special to this slot; see DMA. |
//! | 31 | `a` | `~` | Plane A / window pattern. 32-bit read, one 8-pixel row. |
//! | 32 | `a` | `~` | Plane A / window pattern. 32-bit read, one 8-pixel row. |
//! | 33 | `B` | `~` | Plane B nametable. |
//! | 34 | `S` | `~` | Sprite mapping. Phase 2. One 32-bit read: tile word and X word of one on-line sprite. |
//! | 35 | `b` | `~` | Plane B pattern. 32-bit read, one 8-pixel row. |
//! | 36 | `b` | `~` | Plane B pattern. 32-bit read, one 8-pixel row. |
//! | 37 | `A` | `~` | Plane A / window nametable. One word (the other 16 bits of the 32-bit read are the paired fetch). |
//! | 38 | `r` | `r` | VRAM refresh. Not an external slot. The following slot is not a DMA source read. |
//! | 39 | `a` | `~` | Plane A / window pattern. 32-bit read, one 8-pixel row. |
//! | 40 | `a` | `~` | Plane A / window pattern. 32-bit read, one 8-pixel row. |
//! | 41 | `B` | `~` | Plane B nametable. |
//! | 42 | `S` | `~` | Sprite mapping. Phase 2. One 32-bit read: tile word and X word of one on-line sprite. |
//! | 43 | `b` | `~` | Plane B pattern. 32-bit read, one 8-pixel row. |
//! | 44 | `b` | `~` | Plane B pattern. 32-bit read, one 8-pixel row. |
//! | 45 | `A` | `~` | Plane A / window nametable. One word (the other 16 bits of the 32-bit read are the paired fetch). |
//! | 46 | `~` | `~` | External slot E3. External slot. FIFO pop, or a CPU data-port access. A DMA source read is not special to this slot; see DMA. |
//! | 47 | `a` | `~` | Plane A / window pattern. 32-bit read, one 8-pixel row. |
//! | 48 | `a` | `~` | Plane A / window pattern. 32-bit read, one 8-pixel row. |
//! | 49 | `B` | `~` | Plane B nametable. |
//! | 50 | `S` | `~` | Sprite mapping. Phase 2. One 32-bit read: tile word and X word of one on-line sprite. |
//! | 51 | `b` | `~` | Plane B pattern. 32-bit read, one 8-pixel row. |
//! | 52 | `b` | `~` | Plane B pattern. 32-bit read, one 8-pixel row. |
//! | 53 | `A` | `~` | Plane A / window nametable. One word (the other 16 bits of the 32-bit read are the paired fetch). |
//! | 54 | `~` | `~` | External slot E4. External slot. FIFO pop, or a CPU data-port access. A DMA source read is not special to this slot; see DMA. |
//! | 55 | `a` | `~` | Plane A / window pattern. 32-bit read, one 8-pixel row. |
//! | 56 | `a` | `~` | Plane A / window pattern. 32-bit read, one 8-pixel row. |
//! | 57 | `B` | `~` | Plane B nametable. |
//! | 58 | `S` | `~` | Sprite mapping. Phase 2. One 32-bit read: tile word and X word of one on-line sprite. |
//! | 59 | `b` | `~` | Plane B pattern. 32-bit read, one 8-pixel row. |
//! | 60 | `b` | `~` | Plane B pattern. 32-bit read, one 8-pixel row. |
//! | 61 | `A` | `~` | Plane A / window nametable. One word (the other 16 bits of the 32-bit read are the paired fetch). |
//! | 62 | `~` | `~` | External slot E5. External slot. FIFO pop, or a CPU data-port access. A DMA source read is not special to this slot; see DMA. |
//! | 63 | `a` | `~` | Plane A / window pattern. 32-bit read, one 8-pixel row. |
//! | 64 | `a` | `~` | Plane A / window pattern. 32-bit read, one 8-pixel row. |
//! | 65 | `B` | `~` | Plane B nametable. |
//! | 66 | `S` | `~` | Sprite mapping. Phase 2. One 32-bit read: tile word and X word of one on-line sprite. |
//! | 67 | `b` | `~` | Plane B pattern. 32-bit read, one 8-pixel row. |
//! | 68 | `b` | `~` | Plane B pattern. 32-bit read, one 8-pixel row. |
//! | 69 | `A` | `~` | Plane A / window nametable. One word (the other 16 bits of the 32-bit read are the paired fetch). |
//! | 70 | `r` | `r` | VRAM refresh. Not an external slot. The following slot is not a DMA source read. |
//! | 71 | `a` | `~` | Plane A / window pattern. 32-bit read, one 8-pixel row. |
//! | 72 | `a` | `~` | Plane A / window pattern. 32-bit read, one 8-pixel row. |
//! | 73 | `B` | `~` | Plane B nametable. |
//! | 74 | `S` | `~` | Sprite mapping. Phase 2. One 32-bit read: tile word and X word of one on-line sprite. |
//! | 75 | `b` | `~` | Plane B pattern. 32-bit read, one 8-pixel row. |
//! | 76 | `b` | `~` | Plane B pattern. 32-bit read, one 8-pixel row. |
//! | 77 | `A` | `~` | Plane A / window nametable. One word (the other 16 bits of the 32-bit read are the paired fetch). |
//! | 78 | `~` | `~` | External slot E6. External slot. FIFO pop, or a CPU data-port access. A DMA source read is not special to this slot; see DMA. |
//! | 79 | `a` | `~` | Plane A / window pattern. 32-bit read, one 8-pixel row. |
//! | 80 | `a` | `~` | Plane A / window pattern. 32-bit read, one 8-pixel row. |
//! | 81 | `B` | `~` | Plane B nametable. |
//! | 82 | `S` | `~` | Sprite mapping. Phase 2. One 32-bit read: tile word and X word of one on-line sprite. |
//! | 83 | `b` | `~` | Plane B pattern. 32-bit read, one 8-pixel row. |
//! | 84 | `b` | `~` | Plane B pattern. 32-bit read, one 8-pixel row. |
//! | 85 | `A` | `~` | Plane A / window nametable. One word (the other 16 bits of the 32-bit read are the paired fetch). |
//! | 86 | `~` | `~` | External slot E7. External slot. FIFO pop, or a CPU data-port access. A DMA source read is not special to this slot; see DMA. |
//! | 87 | `a` | `~` | Plane A / window pattern. 32-bit read, one 8-pixel row. |
//! | 88 | `a` | `~` | Plane A / window pattern. 32-bit read, one 8-pixel row. |
//! | 89 | `B` | `~` | Plane B nametable. |
//! | 90 | `S` | `~` | Sprite mapping. Phase 2. One 32-bit read: tile word and X word of one on-line sprite. |
//! | 91 | `b` | `~` | Plane B pattern. 32-bit read, one 8-pixel row. |
//! | 92 | `b` | `~` | Plane B pattern. 32-bit read, one 8-pixel row. |
//! | 93 | `A` | `~` | Plane A / window nametable. One word (the other 16 bits of the 32-bit read are the paired fetch). |
//! | 94 | `~` | `~` | External slot E8. External slot. FIFO pop, or a CPU data-port access. A DMA source read is not special to this slot; see DMA. |
//! | 95 | `a` | `~` | Plane A / window pattern. 32-bit read, one 8-pixel row. |
//! | 96 | `a` | `~` | Plane A / window pattern. 32-bit read, one 8-pixel row. |
//! | 97 | `B` | `~` | Plane B nametable. |
//! | 98 | `S` | `~` | Sprite mapping. Phase 2. One 32-bit read: tile word and X word of one on-line sprite. |
//! | 99 | `b` | `~` | Plane B pattern. 32-bit read, one 8-pixel row. |
//! | 100 | `b` | `~` | Plane B pattern. 32-bit read, one 8-pixel row. |
//! | 101 | `A` | `~` | Plane A / window nametable. One word (the other 16 bits of the 32-bit read are the paired fetch). |
//! | 102 | `r` | `r` | VRAM refresh. Not an external slot. The following slot is not a DMA source read. |
//! | 103 | `a` | `~` | Plane A / window pattern. 32-bit read, one 8-pixel row. |
//! | 104 | `a` | `~` | Plane A / window pattern. 32-bit read, one 8-pixel row. |
//! | 105 | `B` | `~` | Plane B nametable. |
//! | 106 | `S` | `~` | Sprite mapping. Phase 2. One 32-bit read: tile word and X word of one on-line sprite. |
//! | 107 | `b` | `~` | Plane B pattern. 32-bit read, one 8-pixel row. |
//! | 108 | `b` | `~` | Plane B pattern. 32-bit read, one 8-pixel row. |
//! | 109 | `A` | `~` | Plane A / window nametable. One word (the other 16 bits of the 32-bit read are the paired fetch). |
//! | 110 | `~` | `~` | External slot E9. External slot. FIFO pop, or a CPU data-port access. A DMA source read is not special to this slot; see DMA. |
//! | 111 | `a` | `~` | Plane A / window pattern. 32-bit read, one 8-pixel row. |
//! | 112 | `a` | `~` | Plane A / window pattern. 32-bit read, one 8-pixel row. |
//! | 113 | `B` | `~` | Plane B nametable. |
//! | 114 | `S` | `~` | Sprite mapping. Phase 2. One 32-bit read: tile word and X word of one on-line sprite. |
//! | 115 | `b` | `~` | Plane B pattern. 32-bit read, one 8-pixel row. |
//! | 116 | `b` | `~` | Plane B pattern. 32-bit read, one 8-pixel row. |
//! | 117 | `A` | `~` | Plane A / window nametable. One word (the other 16 bits of the 32-bit read are the paired fetch). |
//! | 118 | `~` | `~` | External slot E10. External slot. FIFO pop, or a CPU data-port access. A DMA source read is not special to this slot; see DMA. |
//! | 119 | `a` | `~` | Plane A / window pattern. 32-bit read, one 8-pixel row. |
//! | 120 | `a` | `~` | Plane A / window pattern. 32-bit read, one 8-pixel row. |
//! | 121 | `B` | `~` | Plane B nametable. |
//! | 122 | `S` | `~` | Sprite mapping. Phase 2. One 32-bit read: tile word and X word of one on-line sprite. |
//! | 123 | `b` | `~` | Plane B pattern. 32-bit read, one 8-pixel row. |
//! | 124 | `b` | `~` | Plane B pattern. 32-bit read, one 8-pixel row. |
//! | 125 | `A` | `~` | Plane A / window nametable. One word (the other 16 bits of the 32-bit read are the paired fetch). |
//! | 126 | `~` | `~` | External slot E11. External slot. FIFO pop, or a CPU data-port access. A DMA source read is not special to this slot; see DMA. |
//! | 127 | `a` | `~` | Plane A / window pattern. 32-bit read, one 8-pixel row. |
//! | 128 | `a` | `~` | Plane A / window pattern. 32-bit read, one 8-pixel row. |
//! | 129 | `B` | `~` | Plane B nametable. |
//! | 130 | `S` | `~` | Sprite mapping. Phase 2. One 32-bit read: tile word and X word of one on-line sprite. |
//! | 131 | `b` | `~` | Plane B pattern. 32-bit read, one 8-pixel row. |
//! | 132 | `b` | `~` | Plane B pattern. 32-bit read, one 8-pixel row. |
//! | 133 | `A` | `~` | Plane A / window nametable. One word (the other 16 bits of the 32-bit read are the paired fetch). |
//! | 134 | `r` | `r` | VRAM refresh. Not an external slot. The following slot is not a DMA source read. |
//! | 135 | `a` | `~` | Plane A / window pattern. 32-bit read, one 8-pixel row. |
//! | 136 | `a` | `~` | Plane A / window pattern. 32-bit read, one 8-pixel row. |
//! | 137 | `B` | `~` | Plane B nametable. |
//! | 138 | `S` | `~` | Sprite mapping. Phase 2. One 32-bit read: tile word and X word of one on-line sprite. |
//! | 139 | `b` | `~` | Plane B pattern. 32-bit read, one 8-pixel row. |
//! | 140 | `b` | `~` | Plane B pattern. 32-bit read, one 8-pixel row. |
//! | 141 | `A` | `~` | Plane A / window nametable. One word (the other 16 bits of the 32-bit read are the paired fetch). |
//! | 142 | `~` | `~` | External slot E12. External slot. FIFO pop, or a CPU data-port access. A DMA source read is not special to this slot; see DMA. |
//! | 143 | `a` | `~` | Plane A / window pattern. 32-bit read, one 8-pixel row. |
//! | 144 | `a` | `~` | Plane A / window pattern. 32-bit read, one 8-pixel row. |
//! | 145 | `B` | `~` | Plane B nametable. |
//! | 146 | `S` | `~` | Sprite mapping. Phase 2. One 32-bit read: tile word and X word of one on-line sprite. |
//! | 147 | `b` | `~` | Plane B pattern. 32-bit read, one 8-pixel row. |
//! | 148 | `b` | `~` | Plane B pattern. 32-bit read, one 8-pixel row. |
//! | 149 | `A` | `~` | Plane A / window nametable. One word (the other 16 bits of the 32-bit read are the paired fetch). |
//! | 150 | `~` | `~` | External slot E13. External slot. FIFO pop, or a CPU data-port access. A DMA source read is not special to this slot; see DMA. |
//! | 151 | `a` | `~` | Plane A / window pattern. 32-bit read, one 8-pixel row. |
//! | 152 | `a` | `~` | Plane A / window pattern. 32-bit read, one 8-pixel row. |
//! | 153 | `B` | `~` | Plane B nametable. |
//! | 154 | `S` | `~` | Sprite mapping. Phase 2. One 32-bit read: tile word and X word of one on-line sprite. |
//! | 155 | `b` | `~` | Plane B pattern. 32-bit read, one 8-pixel row. |
//! | 156 | `b` | `~` | Plane B pattern. 32-bit read, one 8-pixel row. |
//! | 157 | `A` | `~` | Plane A / window nametable. One word (the other 16 bits of the 32-bit read are the paired fetch). |
//! | 158 | `~` | `~` | External slot E14. External slot. FIFO pop, or a CPU data-port access. A DMA source read is not special to this slot; see DMA. |
//! | 159 | `a` | `~` | Plane A / window pattern. 32-bit read, one 8-pixel row. |
//! | 160 | `a` | `~` | Plane A / window pattern. 32-bit read, one 8-pixel row. |
//! | 161 | `B` | `~` | Plane B nametable. |
//! | 162 | `S` | `~` | Sprite mapping. Phase 2. One 32-bit read: tile word and X word of one on-line sprite. |
//! | 163 | `b` | `~` | Plane B pattern. 32-bit read, one 8-pixel row. |
//! | 164 | `b` | `~` | Plane B pattern. 32-bit read, one 8-pixel row. |
//! | 165 | `A` | `~` | Plane A / window nametable. One word (the other 16 bits of the 32-bit read are the paired fetch). |
//! | 166 | `r` | `r` | VRAM refresh. Not an external slot. The following slot is not a DMA source read. |
//! | 167 | `a` | `~` | Plane A / window pattern. 32-bit read, one 8-pixel row. |
//! | 168 | `a` | `~` | Plane A / window pattern. 32-bit read, one 8-pixel row. |
//! | 169 | `B` | `~` | Plane B nametable. |
//! | 170 | `S` | `~` | Sprite mapping. Phase 2. One 32-bit read: tile word and X word of one on-line sprite. |
//! | 171 | `b` | `~` | Plane B pattern. 32-bit read, one 8-pixel row. |
//! | 172 | `b` | `~` | Plane B pattern. 32-bit read, one 8-pixel row. |
//! | 173 | `~` | `~` | External slot E15. External slot. FIFO pop, or a CPU data-port access. A DMA source read is not special to this slot; see DMA. |
//! | 174 | `~` | `~` | External slot E16. External slot. FIFO pop, or a CPU data-port access. A DMA source read is not special to this slot; see DMA. |
//! | 175 | `s` | `~` | Sprite pattern. Phase 3. One 32-bit read: one 8-pixel row of one sprite tile. |
//! | 176 | `s` | `~` | Sprite pattern. Phase 3. One 32-bit read: one 8-pixel row of one sprite tile. |
//! | 177 | `s` | `~` | Sprite pattern. Phase 3. One 32-bit read: one 8-pixel row of one sprite tile. |
//! | 178 | `s` | `~` | Sprite pattern. Phase 3. One 32-bit read: one 8-pixel row of one sprite tile. |
//! | 179 | `s` | `~` | Sprite pattern. Phase 3. One 32-bit read: one 8-pixel row of one sprite tile. |
//! | 180 | `s` | `~` | Sprite pattern. Phase 3. One 32-bit read: one 8-pixel row of one sprite tile. |
//! | 181 | `s` | `~` | Sprite pattern. Phase 3. One 32-bit read: one 8-pixel row of one sprite tile. |
//! | 182 | `s` | `~` | Sprite pattern. Phase 3. One 32-bit read: one 8-pixel row of one sprite tile. |
//! | 183 | `s` | `~` | Sprite pattern. Phase 3. One 32-bit read: one 8-pixel row of one sprite tile. |
//! | 184 | `s` | `~` | Sprite pattern. Phase 3. One 32-bit read: one 8-pixel row of one sprite tile. |
//! | 185 | `s` | `~` | Sprite pattern. Phase 3. One 32-bit read: one 8-pixel row of one sprite tile. |
//! | 186 | `s` | `~` | Sprite pattern. Phase 3. One 32-bit read: one 8-pixel row of one sprite tile. |
//! | 187 | `s` | `~` | Sprite pattern. Phase 3. One 32-bit read: one 8-pixel row of one sprite tile. |
//! | 188 | `s` | `~` | Sprite pattern. Phase 3. One 32-bit read: one 8-pixel row of one sprite tile. |
//! | 189 | `s` | `~` | Sprite pattern. Phase 3. One 32-bit read: one 8-pixel row of one sprite tile. |
//! | 190 | `s` | `~` | Sprite pattern. Phase 3. One 32-bit read: one 8-pixel row of one sprite tile. |
//! | 191 | `s` | `~` | Sprite pattern. Phase 3. One 32-bit read: one 8-pixel row of one sprite tile. |
//! | 192 | `s` | `~` | Sprite pattern. Phase 3. One 32-bit read: one 8-pixel row of one sprite tile. |
//! | 193 | `s` | `~` | Sprite pattern. Phase 3. One 32-bit read: one 8-pixel row of one sprite tile. |
//! | 194 | `s` | `~` | Sprite pattern. Phase 3. One 32-bit read: one 8-pixel row of one sprite tile. |
//! | 195 | `s` | `~` | Sprite pattern. Phase 3. One 32-bit read: one 8-pixel row of one sprite tile. |
//! | 196 | `s` | `~` | Sprite pattern. Phase 3. One 32-bit read: one 8-pixel row of one sprite tile. |
//! | 197 | `s` | `~` | Sprite pattern. Phase 3. One 32-bit read: one 8-pixel row of one sprite tile. |
//! | 198 | `~` | `~` | External slot E17. External slot. FIFO pop, or a CPU data-port access. A DMA source read is not special to this slot; see DMA. |
//! | 199 | `s` | `~` | Sprite pattern. Phase 3. One 32-bit read: one 8-pixel row of one sprite tile. |
//! | 200 | `s` | `~` | Sprite pattern. Phase 3. One 32-bit read: one 8-pixel row of one sprite tile. |
//! | 201 | `s` | `~` | Sprite pattern. Phase 3. One 32-bit read: one 8-pixel row of one sprite tile. |
//! | 202 | `s` | `~` | Sprite pattern. Phase 3. One 32-bit read: one 8-pixel row of one sprite tile. |
//! | 203 | `s` | `~` | Sprite pattern. Phase 3. One 32-bit read: one 8-pixel row of one sprite tile. |
//! | 204 | `s` | `~` | Sprite pattern. Phase 3. One 32-bit read: one 8-pixel row of one sprite tile. |
//! | 205 | `s` | `~` | Sprite pattern. Phase 3. One 32-bit read: one 8-pixel row of one sprite tile. |
//! | 206 | `s` | `~` | Sprite pattern. Phase 3. One 32-bit read: one 8-pixel row of one sprite tile. |
//! | 207 | `s` | `~` | Sprite pattern. Phase 3. One 32-bit read: one 8-pixel row of one sprite tile. |
//! | 208 | `s` | `~` | Sprite pattern. Phase 3. One 32-bit read: one 8-pixel row of one sprite tile. |
//! | 209 | `s` | `~` | Sprite pattern. Phase 3. One 32-bit read: one 8-pixel row of one sprite tile. |
//!
//! Active line: external slots 18, refresh slots 5, sprite pattern slots (`s`) 40, sprite mapping slots (`S`) 20. Inactive line: external slots 204, refresh slots 6 (the five active refreshes plus slot 6), DMA source slots 198. The inactive source count is `consensus` of the four cores, not `hw-measured`; Kabuto's fast path loses 10 slots rather than 12. See the slot-schedule section.
//!
//! ### H32 active line, normal clock select (register $0C bits 7 and 0 both 0)
//!
//! | slot | symbol | inactive line | what the slot does |
//! |---:|:---:|:---:|---|
//! | 0 | `H` | `~` | Horizontal scroll. One 32-bit read: plane A scroll word then plane B scroll word. |
//! | 1 | `s` | `~` | Sprite pattern. Phase 3. One 32-bit read: one 8-pixel row of one sprite tile. |
//! | 2 | `s` | `~` | Sprite pattern. Phase 3. One 32-bit read: one 8-pixel row of one sprite tile. |
//! | 3 | `s` | `~` | Sprite pattern. Phase 3. One 32-bit read: one 8-pixel row of one sprite tile. |
//! | 4 | `s` | `~` | Sprite pattern. Phase 3. One 32-bit read: one 8-pixel row of one sprite tile. |
//! | 5 | `A` | `~` | Plane A / window nametable. One word (the other 16 bits of the 32-bit read are the paired fetch). |
//! | 6 | `s` | `r` | Active: sprite pattern, phase 3, one 8-pixel row of one sprite tile. Inactive: VRAM refresh. The following slot is not a DMA source read. |
//! | 7 | `a` | `~` | Plane A / window pattern. 32-bit read, one 8-pixel row. |
//! | 8 | `a` | `~` | Plane A / window pattern. 32-bit read, one 8-pixel row. |
//! | 9 | `B` | `~` | Plane B nametable. |
//! | 10 | `s` | `~` | Sprite pattern. Phase 3. One 32-bit read: one 8-pixel row of one sprite tile. |
//! | 11 | `b` | `~` | Plane B pattern. 32-bit read, one 8-pixel row. |
//! | 12 | `b` | `~` | Plane B pattern. 32-bit read, one 8-pixel row. |
//! | 13 | `A` | `~` | Plane A / window nametable. One word (the other 16 bits of the 32-bit read are the paired fetch). |
//! | 14 | `~` | `~` | External slot E0. External slot. FIFO pop, or a CPU data-port access. A DMA source read is not special to this slot; see DMA. |
//! | 15 | `a` | `~` | Plane A / window pattern. 32-bit read, one 8-pixel row. |
//! | 16 | `a` | `~` | Plane A / window pattern. 32-bit read, one 8-pixel row. |
//! | 17 | `B` | `~` | Plane B nametable. |
//! | 18 | `S` | `~` | Sprite mapping. Phase 2. One 32-bit read: tile word and X word of one on-line sprite. |
//! | 19 | `b` | `~` | Plane B pattern. 32-bit read, one 8-pixel row. |
//! | 20 | `b` | `~` | Plane B pattern. 32-bit read, one 8-pixel row. |
//! | 21 | `A` | `~` | Plane A / window nametable. One word (the other 16 bits of the 32-bit read are the paired fetch). |
//! | 22 | `~` | `~` | External slot E1. External slot. FIFO pop, or a CPU data-port access. A DMA source read is not special to this slot; see DMA. |
//! | 23 | `a` | `~` | Plane A / window pattern. 32-bit read, one 8-pixel row. |
//! | 24 | `a` | `~` | Plane A / window pattern. 32-bit read, one 8-pixel row. |
//! | 25 | `B` | `~` | Plane B nametable. |
//! | 26 | `S` | `~` | Sprite mapping. Phase 2. One 32-bit read: tile word and X word of one on-line sprite. |
//! | 27 | `b` | `~` | Plane B pattern. 32-bit read, one 8-pixel row. |
//! | 28 | `b` | `~` | Plane B pattern. 32-bit read, one 8-pixel row. |
//! | 29 | `A` | `~` | Plane A / window nametable. One word (the other 16 bits of the 32-bit read are the paired fetch). |
//! | 30 | `~` | `~` | External slot E2. External slot. FIFO pop, or a CPU data-port access. A DMA source read is not special to this slot; see DMA. |
//! | 31 | `a` | `~` | Plane A / window pattern. 32-bit read, one 8-pixel row. |
//! | 32 | `a` | `~` | Plane A / window pattern. 32-bit read, one 8-pixel row. |
//! | 33 | `B` | `~` | Plane B nametable. |
//! | 34 | `S` | `~` | Sprite mapping. Phase 2. One 32-bit read: tile word and X word of one on-line sprite. |
//! | 35 | `b` | `~` | Plane B pattern. 32-bit read, one 8-pixel row. |
//! | 36 | `b` | `~` | Plane B pattern. 32-bit read, one 8-pixel row. |
//! | 37 | `A` | `~` | Plane A / window nametable. One word (the other 16 bits of the 32-bit read are the paired fetch). |
//! | 38 | `r` | `r` | VRAM refresh. Not an external slot. The following slot is not a DMA source read. |
//! | 39 | `a` | `~` | Plane A / window pattern. 32-bit read, one 8-pixel row. |
//! | 40 | `a` | `~` | Plane A / window pattern. 32-bit read, one 8-pixel row. |
//! | 41 | `B` | `~` | Plane B nametable. |
//! | 42 | `S` | `~` | Sprite mapping. Phase 2. One 32-bit read: tile word and X word of one on-line sprite. |
//! | 43 | `b` | `~` | Plane B pattern. 32-bit read, one 8-pixel row. |
//! | 44 | `b` | `~` | Plane B pattern. 32-bit read, one 8-pixel row. |
//! | 45 | `A` | `~` | Plane A / window nametable. One word (the other 16 bits of the 32-bit read are the paired fetch). |
//! | 46 | `~` | `~` | External slot E3. External slot. FIFO pop, or a CPU data-port access. A DMA source read is not special to this slot; see DMA. |
//! | 47 | `a` | `~` | Plane A / window pattern. 32-bit read, one 8-pixel row. |
//! | 48 | `a` | `~` | Plane A / window pattern. 32-bit read, one 8-pixel row. |
//! | 49 | `B` | `~` | Plane B nametable. |
//! | 50 | `S` | `~` | Sprite mapping. Phase 2. One 32-bit read: tile word and X word of one on-line sprite. |
//! | 51 | `b` | `~` | Plane B pattern. 32-bit read, one 8-pixel row. |
//! | 52 | `b` | `~` | Plane B pattern. 32-bit read, one 8-pixel row. |
//! | 53 | `A` | `~` | Plane A / window nametable. One word (the other 16 bits of the 32-bit read are the paired fetch). |
//! | 54 | `~` | `~` | External slot E4. External slot. FIFO pop, or a CPU data-port access. A DMA source read is not special to this slot; see DMA. |
//! | 55 | `a` | `~` | Plane A / window pattern. 32-bit read, one 8-pixel row. |
//! | 56 | `a` | `~` | Plane A / window pattern. 32-bit read, one 8-pixel row. |
//! | 57 | `B` | `~` | Plane B nametable. |
//! | 58 | `S` | `~` | Sprite mapping. Phase 2. One 32-bit read: tile word and X word of one on-line sprite. |
//! | 59 | `b` | `~` | Plane B pattern. 32-bit read, one 8-pixel row. |
//! | 60 | `b` | `~` | Plane B pattern. 32-bit read, one 8-pixel row. |
//! | 61 | `A` | `~` | Plane A / window nametable. One word (the other 16 bits of the 32-bit read are the paired fetch). |
//! | 62 | `~` | `~` | External slot E5. External slot. FIFO pop, or a CPU data-port access. A DMA source read is not special to this slot; see DMA. |
//! | 63 | `a` | `~` | Plane A / window pattern. 32-bit read, one 8-pixel row. |
//! | 64 | `a` | `~` | Plane A / window pattern. 32-bit read, one 8-pixel row. |
//! | 65 | `B` | `~` | Plane B nametable. |
//! | 66 | `S` | `~` | Sprite mapping. Phase 2. One 32-bit read: tile word and X word of one on-line sprite. |
//! | 67 | `b` | `~` | Plane B pattern. 32-bit read, one 8-pixel row. |
//! | 68 | `b` | `~` | Plane B pattern. 32-bit read, one 8-pixel row. |
//! | 69 | `A` | `~` | Plane A / window nametable. One word (the other 16 bits of the 32-bit read are the paired fetch). |
//! | 70 | `r` | `r` | VRAM refresh. Not an external slot. The following slot is not a DMA source read. |
//! | 71 | `a` | `~` | Plane A / window pattern. 32-bit read, one 8-pixel row. |
//! | 72 | `a` | `~` | Plane A / window pattern. 32-bit read, one 8-pixel row. |
//! | 73 | `B` | `~` | Plane B nametable. |
//! | 74 | `S` | `~` | Sprite mapping. Phase 2. One 32-bit read: tile word and X word of one on-line sprite. |
//! | 75 | `b` | `~` | Plane B pattern. 32-bit read, one 8-pixel row. |
//! | 76 | `b` | `~` | Plane B pattern. 32-bit read, one 8-pixel row. |
//! | 77 | `A` | `~` | Plane A / window nametable. One word (the other 16 bits of the 32-bit read are the paired fetch). |
//! | 78 | `~` | `~` | External slot E6. External slot. FIFO pop, or a CPU data-port access. A DMA source read is not special to this slot; see DMA. |
//! | 79 | `a` | `~` | Plane A / window pattern. 32-bit read, one 8-pixel row. |
//! | 80 | `a` | `~` | Plane A / window pattern. 32-bit read, one 8-pixel row. |
//! | 81 | `B` | `~` | Plane B nametable. |
//! | 82 | `S` | `~` | Sprite mapping. Phase 2. One 32-bit read: tile word and X word of one on-line sprite. |
//! | 83 | `b` | `~` | Plane B pattern. 32-bit read, one 8-pixel row. |
//! | 84 | `b` | `~` | Plane B pattern. 32-bit read, one 8-pixel row. |
//! | 85 | `A` | `~` | Plane A / window nametable. One word (the other 16 bits of the 32-bit read are the paired fetch). |
//! | 86 | `~` | `~` | External slot E7. External slot. FIFO pop, or a CPU data-port access. A DMA source read is not special to this slot; see DMA. |
//! | 87 | `a` | `~` | Plane A / window pattern. 32-bit read, one 8-pixel row. |
//! | 88 | `a` | `~` | Plane A / window pattern. 32-bit read, one 8-pixel row. |
//! | 89 | `B` | `~` | Plane B nametable. |
//! | 90 | `S` | `~` | Sprite mapping. Phase 2. One 32-bit read: tile word and X word of one on-line sprite. |
//! | 91 | `b` | `~` | Plane B pattern. 32-bit read, one 8-pixel row. |
//! | 92 | `b` | `~` | Plane B pattern. 32-bit read, one 8-pixel row. |
//! | 93 | `A` | `~` | Plane A / window nametable. One word (the other 16 bits of the 32-bit read are the paired fetch). |
//! | 94 | `~` | `~` | External slot E8. External slot. FIFO pop, or a CPU data-port access. A DMA source read is not special to this slot; see DMA. |
//! | 95 | `a` | `~` | Plane A / window pattern. 32-bit read, one 8-pixel row. |
//! | 96 | `a` | `~` | Plane A / window pattern. 32-bit read, one 8-pixel row. |
//! | 97 | `B` | `~` | Plane B nametable. |
//! | 98 | `S` | `~` | Sprite mapping. Phase 2. One 32-bit read: tile word and X word of one on-line sprite. |
//! | 99 | `b` | `~` | Plane B pattern. 32-bit read, one 8-pixel row. |
//! | 100 | `b` | `~` | Plane B pattern. 32-bit read, one 8-pixel row. |
//! | 101 | `A` | `~` | Plane A / window nametable. One word (the other 16 bits of the 32-bit read are the paired fetch). |
//! | 102 | `r` | `r` | VRAM refresh. Not an external slot. The following slot is not a DMA source read. |
//! | 103 | `a` | `~` | Plane A / window pattern. 32-bit read, one 8-pixel row. |
//! | 104 | `a` | `~` | Plane A / window pattern. 32-bit read, one 8-pixel row. |
//! | 105 | `B` | `~` | Plane B nametable. |
//! | 106 | `S` | `~` | Sprite mapping. Phase 2. One 32-bit read: tile word and X word of one on-line sprite. |
//! | 107 | `b` | `~` | Plane B pattern. 32-bit read, one 8-pixel row. |
//! | 108 | `b` | `~` | Plane B pattern. 32-bit read, one 8-pixel row. |
//! | 109 | `A` | `~` | Plane A / window nametable. One word (the other 16 bits of the 32-bit read are the paired fetch). |
//! | 110 | `~` | `~` | External slot E9. External slot. FIFO pop, or a CPU data-port access. A DMA source read is not special to this slot; see DMA. |
//! | 111 | `a` | `~` | Plane A / window pattern. 32-bit read, one 8-pixel row. |
//! | 112 | `a` | `~` | Plane A / window pattern. 32-bit read, one 8-pixel row. |
//! | 113 | `B` | `~` | Plane B nametable. |
//! | 114 | `S` | `~` | Sprite mapping. Phase 2. One 32-bit read: tile word and X word of one on-line sprite. |
//! | 115 | `b` | `~` | Plane B pattern. 32-bit read, one 8-pixel row. |
//! | 116 | `b` | `~` | Plane B pattern. 32-bit read, one 8-pixel row. |
//! | 117 | `A` | `~` | Plane A / window nametable. One word (the other 16 bits of the 32-bit read are the paired fetch). |
//! | 118 | `~` | `~` | External slot E10. External slot. FIFO pop, or a CPU data-port access. A DMA source read is not special to this slot; see DMA. |
//! | 119 | `a` | `~` | Plane A / window pattern. 32-bit read, one 8-pixel row. |
//! | 120 | `a` | `~` | Plane A / window pattern. 32-bit read, one 8-pixel row. |
//! | 121 | `B` | `~` | Plane B nametable. |
//! | 122 | `S` | `~` | Sprite mapping. Phase 2. One 32-bit read: tile word and X word of one on-line sprite. |
//! | 123 | `b` | `~` | Plane B pattern. 32-bit read, one 8-pixel row. |
//! | 124 | `b` | `~` | Plane B pattern. 32-bit read, one 8-pixel row. |
//! | 125 | `A` | `~` | Plane A / window nametable. One word (the other 16 bits of the 32-bit read are the paired fetch). |
//! | 126 | `~` | `~` | External slot E11. External slot. FIFO pop, or a CPU data-port access. A DMA source read is not special to this slot; see DMA. |
//! | 127 | `a` | `~` | Plane A / window pattern. 32-bit read, one 8-pixel row. |
//! | 128 | `a` | `~` | Plane A / window pattern. 32-bit read, one 8-pixel row. |
//! | 129 | `B` | `~` | Plane B nametable. |
//! | 130 | `S` | `~` | Sprite mapping. Phase 2. One 32-bit read: tile word and X word of one on-line sprite. |
//! | 131 | `b` | `~` | Plane B pattern. 32-bit read, one 8-pixel row. |
//! | 132 | `b` | `~` | Plane B pattern. 32-bit read, one 8-pixel row. |
//! | 133 | `A` | `~` | Plane A / window nametable. One word (the other 16 bits of the 32-bit read are the paired fetch). |
//! | 134 | `r` | `r` | VRAM refresh. Not an external slot. The following slot is not a DMA source read. |
//! | 135 | `a` | `~` | Plane A / window pattern. 32-bit read, one 8-pixel row. |
//! | 136 | `a` | `~` | Plane A / window pattern. 32-bit read, one 8-pixel row. |
//! | 137 | `B` | `~` | Plane B nametable. |
//! | 138 | `S` | `~` | Sprite mapping. Phase 2. One 32-bit read: tile word and X word of one on-line sprite. |
//! | 139 | `b` | `~` | Plane B pattern. 32-bit read, one 8-pixel row. |
//! | 140 | `b` | `~` | Plane B pattern. 32-bit read, one 8-pixel row. |
//! | 141 | `~` | `~` | External slot E12. External slot. FIFO pop, or a CPU data-port access. A DMA source read is not special to this slot; see DMA. |
//! | 142 | `~` | `~` | External slot E13. External slot. FIFO pop, or a CPU data-port access. A DMA source read is not special to this slot; see DMA. |
//! | 143 | `s` | `~` | Sprite pattern. Phase 3. One 32-bit read: one 8-pixel row of one sprite tile. |
//! | 144 | `s` | `~` | Sprite pattern. Phase 3. One 32-bit read: one 8-pixel row of one sprite tile. |
//! | 145 | `s` | `~` | Sprite pattern. Phase 3. One 32-bit read: one 8-pixel row of one sprite tile. |
//! | 146 | `s` | `~` | Sprite pattern. Phase 3. One 32-bit read: one 8-pixel row of one sprite tile. |
//! | 147 | `s` | `~` | Sprite pattern. Phase 3. One 32-bit read: one 8-pixel row of one sprite tile. |
//! | 148 | `s` | `~` | Sprite pattern. Phase 3. One 32-bit read: one 8-pixel row of one sprite tile. |
//! | 149 | `s` | `~` | Sprite pattern. Phase 3. One 32-bit read: one 8-pixel row of one sprite tile. |
//! | 150 | `s` | `~` | Sprite pattern. Phase 3. One 32-bit read: one 8-pixel row of one sprite tile. |
//! | 151 | `s` | `~` | Sprite pattern. Phase 3. One 32-bit read: one 8-pixel row of one sprite tile. |
//! | 152 | `s` | `~` | Sprite pattern. Phase 3. One 32-bit read: one 8-pixel row of one sprite tile. |
//! | 153 | `s` | `~` | Sprite pattern. Phase 3. One 32-bit read: one 8-pixel row of one sprite tile. |
//! | 154 | `s` | `~` | Sprite pattern. Phase 3. One 32-bit read: one 8-pixel row of one sprite tile. |
//! | 155 | `s` | `~` | Sprite pattern. Phase 3. One 32-bit read: one 8-pixel row of one sprite tile. |
//! | 156 | `s` | `~` | Sprite pattern, phase 3. Kabuto places E14 here. |
//! | 157 | `~` | `~` | External slot E14, internal H `0x123`, X = 267 (die model and `BlastEm`; U-0301). |
//! | 158 | `s` | `~` | Sprite pattern. Phase 3. One 32-bit read: one 8-pixel row of one sprite tile. |
//! | 159 | `s` | `~` | Sprite pattern. Phase 3. One 32-bit read: one 8-pixel row of one sprite tile. |
//! | 160 | `s` | `~` | Sprite pattern. Phase 3. One 32-bit read: one 8-pixel row of one sprite tile. |
//! | 161 | `s` | `~` | Sprite pattern. Phase 3. One 32-bit read: one 8-pixel row of one sprite tile. |
//! | 162 | `s` | `~` | Sprite pattern. Phase 3. One 32-bit read: one 8-pixel row of one sprite tile. |
//! | 163 | `s` | `~` | Sprite pattern. Phase 3. One 32-bit read: one 8-pixel row of one sprite tile. |
//! | 164 | `s` | `~` | Sprite pattern. Phase 3. One 32-bit read: one 8-pixel row of one sprite tile. |
//! | 165 | `s` | `~` | Sprite pattern. Phase 3. One 32-bit read: one 8-pixel row of one sprite tile. |
//! | 166 | `s` | `~` | Sprite pattern. Phase 3. One 32-bit read: one 8-pixel row of one sprite tile. |
//! | 167 | `s` | `~` | Sprite pattern. Phase 3. One 32-bit read: one 8-pixel row of one sprite tile. |
//! | 168 | `s` | `~` | Sprite pattern. Phase 3. One 32-bit read: one 8-pixel row of one sprite tile. |
//! | 169 | `s` | `~` | Sprite pattern. Phase 3. One 32-bit read: one 8-pixel row of one sprite tile. |
//! | 170 | `~` | `~` | External slot E15. External slot. FIFO pop, or a CPU data-port access. A DMA source read is not special to this slot; see DMA. |
//!
//! Active line: external slots 16, refresh slots 4, sprite pattern slots (`s`) 32, sprite mapping slots (`S`) 16. Inactive line: external slots 166, refresh slots 5 (the four active refreshes plus slot 6), DMA source slots 161. Same confidence note as the H40 inactive count. `BlastEm`'s H32 refresh list is commented as a guess; the 161 still matches Genesis Plus GX's blank rate.
//!

#[derive(Debug, Clone, Copy, Eq, PartialEq)]
pub enum Width {
    H32,
    H40,
}

#[derive(Debug, Clone, Copy, Eq, PartialEq)]
pub enum Line {
    Active,
    Inactive,
    FirstBlank,
    LastActive,
    BeforePrefetch,
}

#[derive(Debug, Clone, Copy, Eq, PartialEq)]
pub enum Access {
    HScroll,
    SpritePattern,
    SpriteAttributes,
    NameA,
    PatternA,
    NameB,
    PatternB,
    External,
    Refresh,
}

impl Width {
    #[must_use]
    pub const fn slot_count(self) -> u16 {
        match self {
            Self::H32 => 171,
            Self::H40 => 210,
        }
    }

    /// Active pixels per line.
    #[must_use]
    pub const fn pixels(self) -> u16 {
        match self {
            Self::H32 => 256,
            Self::H40 => 320,
        }
    }

    pub(crate) const fn schedule_column(self, slot: u16, line: Line) -> Line {
        let switch = match self {
            Self::H40 => 179,
            Self::H32 => 147,
        };
        match line {
            Line::LastActive if slot < switch => Line::Active,
            Line::BeforePrefetch if slot >= switch => Line::Active,
            Line::Active => Line::Active,
            _ => Line::Inactive,
        }
    }
    pub(crate) const fn program(self, line: Line) -> &'static [Slot] {
        let column = match line {
            Line::Inactive | Line::FirstBlank => 0,
            Line::Active => 1,
            Line::LastActive => 2,
            Line::BeforePrefetch => 3,
        };
        match self {
            Self::H32 => &H32_PROGRAM[column],
            Self::H40 => &H40_PROGRAM[column],
        }
    }

    /// Slot ownership for the table row beginning at the horizontal-scroll fetch.
    #[inline]
    #[must_use]
    pub fn access(self, slot: u16, line: Line) -> Option<Access> {
        let active = self.schedule_column(slot, line) == Line::Active;
        let table: &[Access] = match (self, active) {
            (Self::H32, true) => &H32_ACTIVE,
            (Self::H32, false) => &H32_INACTIVE,
            (Self::H40, true) => &H40_ACTIVE,
            (Self::H40, false) => &H40_INACTIVE,
        };
        table.get(usize::from(slot)).copied()
    }

    /// The source bus can prefetch during rendering. Refresh also blocks its successor.
    #[inline]
    #[must_use]
    pub fn dma_source_slot(self, slot: u16, line: Line) -> Option<bool> {
        let current = self.access(slot, line)?;
        // The final slot of either stable schedule is never a refresh.
        Some(
            current != Access::Refresh
                && (slot == 0 || self.access(slot - 1, line)? != Access::Refresh),
        )
    }
}

/// Built once at compile time from the stable-width pattern; slot 0 is `H`.
pub(crate) const fn schedule(width: Width, slot: u16, inactive: bool) -> Access {
    use Access::{
        External, HScroll, NameA, NameB, PatternA, PatternB, Refresh, SpriteAttributes,
        SpritePattern,
    };
    let tail = match width {
        Width::H32 => 141,
        Width::H40 => 173,
    };
    let refresh = slot >= 38 && slot < tail && (slot - 38) % 32 == 0;
    if inactive {
        return if refresh || slot == 6 {
            Refresh
        } else {
            External
        };
    }
    if slot >= tail {
        match (width, slot - tail) {
            (_, 0 | 1) | (Width::H32, 16 | 29) | (Width::H40, 25) => External,
            _ => SpritePattern,
        }
    } else if slot < 5 {
        if slot == 0 { HScroll } else { SpritePattern }
    } else {
        match (slot - 5) % 8 {
            0 => NameA,
            1 if refresh => Refresh,
            1 | 5 if slot < 13 => SpritePattern,
            1 => External,
            2 | 3 => PatternA,
            4 => NameB,
            5 => SpriteAttributes,
            _ => PatternB,
        }
    }
}

const fn table<const N: usize>(width: Width, inactive: bool) -> [Access; N] {
    let mut out = [Access::External; N];
    let mut slot: u16 = 0;
    while slot < width.slot_count() {
        out[slot as usize] = schedule(width, slot, inactive);
        slot += 1;
    }
    out
}

const H32_ACTIVE: [Access; 171] = table(Width::H32, false);
const H32_INACTIVE: [Access; 171] = table(Width::H32, true);
const H40_ACTIVE: [Access; 210] = table(Width::H40, false);
const H40_INACTIVE: [Access; 210] = table(Width::H40, true);

/// A compiled column keeps its tail switch, latch and sprite scan on their
/// original slots. Slot zero itself selects the new line on the scalar path.
#[derive(Clone, Copy)]
pub(crate) struct Slot {
    pub access: Access,
    pub latch: bool,
    pub scan: bool,
    pub column: Line,
}

const fn program<const N: usize>(w: Width) -> [[Slot; N]; 4] {
    let empty = Slot {
        access: Access::External,
        latch: false,
        scan: false,
        column: Line::Inactive,
    };
    let mut result = [[empty; N]; 4];
    let (tail, cap, hole) = match w {
        Width::H32 => (143, 11, 157),
        Width::H40 => (175, 12, 198),
    };
    let mut index = 0;
    while index < 4 {
        let line = [
            Line::Inactive,
            Line::Active,
            Line::LastActive,
            Line::BeforePrefetch,
        ][index];
        let mut slot = 0u16;
        while slot < w.slot_count() {
            let column = w.schedule_column(slot, line);
            let active = matches!(column, Line::Active);
            result[index][slot as usize] = Slot {
                access: schedule(w, slot, !active),
                latch: slot == 0 || slot == 13 || slot == tail || slot == tail + 6,
                scan: active && slot != hole && (slot < cap || slot >= tail + 6),
                column,
            };
            slot += 1;
        }
        index += 1;
    }
    result
}
static H32_PROGRAM: [[Slot; 171]; 4] = program(Width::H32);
static H40_PROGRAM: [[Slot; 210]; 4] = program(Width::H40);
