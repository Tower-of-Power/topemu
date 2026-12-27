// SPDX-License-Identifier: MPL-2.0
//! Discrete TI video on SG-1000 and SC-3000 — TMS9918A (NTSC composite), TMS9928A (60 Hz component) and TMS9929A (50 Hz component), the A family. Component means Y, R-Y and B-Y before the encoder; the 9929A is identified on the PAL SC-3000 (official).
//!
//! # Used in
//!
//! SG-1000, early SG-1000 II (board 171-5141 class) and SC-3000/SC-3000H board profiles in `crates/top-core/src/sms/mod.rs`. Later 9118 and integrated 315-5066 SG revisions are not this chip. The board supplies the tick grid and already-decoded port strobes.
//!
//! # Overview
//!
//! At nominal 10.738635 MHz the dot clock is 5.3693175 MHz. Each line is 342 dots or 684 input clocks (63.70 us). The 9918A/9928A frame is 262 lines, about 59.923 Hz; the 9929A frame is 313 lines, about 50.159 Hz. Both draw 192 lines, noninterlaced. For a 9918A CPU clocked by its divide-by-3 output this is exactly 228 T-states/line. Keep a separate oscillator for the PAL SC CPU (official, rates derived). Pattern-plane and sprite-evaluation detail is in `crates/top-vdp/src/ti/picture.rs`; Sega compatibility-mode differences from this chip are summarised under Behaviour below.
//!
//! # Register / port map
//!
//! ```text
//! Register | Interpretation | Evidence
//! R0 | D1 selects Graphics II when the other mode bits are clear. D0 enables external video/keying. On the 9918A transparent planes can expose an external input. 9928A/29A provide external keying signals for external circuitry. | \[1] §§2.1.7, 2.2.1, 3.5 (`official`)
//! R1 | D7 DRAM organisation (0 = 4 KiB chips, 1 = 8/16 KiB per TI), D6 display enable, D5 frame IRQ enable, D4 Text, D3 Multicolour, D2 reserved, D1 large sprites, D0 magnification. Clearing display enable shows backdrop. | \[1] §§2.1.5, 2.2.2 (`official`)
//! R2 | D3:0 provide A13:10 of the name table, 1 KiB alignment. | \[1] §2.2.3 (`official`)
//! R3 | In Graphics I all bits provide A13:6 of the colour table. In Graphics II D7 supplies A13, D6:0 affect addressing. | \[1] §§2.2.4, 2.4.2 (`official` for documented layout), \[3] §3.3 (`single-source` for masks)
//! R4 | D2:0 provide A13:11 of pattern table except Graphics II, where D2 supplies A13. | \[1] §§2.2.5, 2.4.2 (`official`)
//! R5, R6 | R5 D6:0 provide sprite attribute table A13:7. R6 D2:0 provide sprite pattern table A13:11. | \[1] §§2.2.6–7 (`official`)
//! R7 | D7:4 text foreground. D3:0 backdrop/border and text background. Colour zero passes to the next visible plane. With every plane transparent and external video disabled, output black. | \[1] §§2.2.8–9, 2.4 and table 2-3 (`official`)
//! ```
//!
//! # Behaviour and quirks
//!
//! At decoded $BE, read or write VRAM data. At $BF, read status or write a two-byte command, low byte first. For an address, byte two supplies A13:8 in bits 5:0. Top bits 00 set up reading, 01 writing. For a register, byte one is the value and byte two is $80 OR register index. Only three index bits are required. The SC-3000H 9929 ignored the other bits 6:3 for register selection. A completed command, status read or data access makes the next control write start a new pair. \[1] §§2.1.1–5 (`official` for standard transactions), \[4] §6 (`hw-measured` for index alias), \[3] §§2.1–3 (`single-source` for aborted pairs).
//!
//! There is one 14-bit auto-increment address and a one-byte read buffer. Read setup schedules the addressed byte and advances once. Once the transfer completes, the first data read returns that byte and schedules the next refill. Write setup leaves the address at the requested byte. Each data write stores, increments and copies the CPU byte to the buffer. After $3FFF comes zero. A status read samples the flags before acknowledging them. In one reference model the first control write already changes the low address, and even a register command updates the address. \[1] §§2.1.3–5 (`official` for sequential transfer), \[3] §§2.1–3, \[5] lines 165–211, 322–350 (`single-source` for address side effects), \[4] §6 (`hw-measured` for write echo).
//!
//! | Register | Interpretation | Evidence |
//! |---|---|---|
//! | R0 | D1 selects Graphics II when the other mode bits are clear. D0 enables external video/keying. On the 9918A transparent planes can expose an external input. 9928A/29A provide external keying signals for external circuitry. | \[1] §§2.1.7, 2.2.1, 3.5 (`official`) |
//! | R1 | D7 DRAM organisation (0 = 4 KiB chips, 1 = 8/16 KiB per TI), D6 display enable, D5 frame IRQ enable, D4 Text, D3 Multicolour, D2 reserved, D1 large sprites, D0 magnification. Clearing display enable shows backdrop. | \[1] §§2.1.5, 2.2.2 (`official`) |
//! | R2 | D3:0 provide A13:10 of the name table, 1 KiB alignment. | \[1] §2.2.3 (`official`) |
//! | R3 | In Graphics I all bits provide A13:6 of the colour table. In Graphics II D7 supplies A13, D6:0 affect addressing. | \[1] §§2.2.4, 2.4.2 (`official` for documented layout), \[3] §3.3 (`single-source` for masks) |
//! | R4 | D2:0 provide A13:11 of pattern table except Graphics II, where D2 supplies A13. | \[1] §§2.2.5, 2.4.2 (`official`) |
//! | R5, R6 | R5 D6:0 provide sprite attribute table A13:7. R6 D2:0 provide sprite pattern table A13:11. | \[1] §§2.2.6–7 (`official`) |
//! | R7 | D7:4 text foreground. D3:0 backdrop/border and text background. Colour zero passes to the next visible plane. With every plane transparent and external video disabled, output black. | \[1] §§2.2.8–9, 2.4 and table 2-3 (`official`) |
//! The DRAM organisation bit controls row/column multiplexing. With 16 KiB physically fitted, selecting 4 KiB organisation need not mirror addresses every 4 KiB. On `MacDonald`'s SC-3000H, reading with the opposite setting permuted addresses. The reported column AD0…6 carry VA0…5,VA12 in 4 KiB mode and VA0…6 in 16 KiB mode. Row AD0…6 carry VA6…11,VA13 and VA7…13 respectively. Apply the same mapping at read and write. \[3] §2.1 (MacDonald’s 9929A pin mapping, `hw-measured` on that machine), \[1] §2.2.2 (`official` for register meaning).
//! ### Sprites, status and interrupt
//!
//! * 32 four-byte records in priority order (lowest index in front). Bytes give Y, X, pattern, and colour/control. Y stores the first visible line minus one ($FF starts at line 0). $D0 ends processing before that record. Attribute D7 subtracts 32 from X. D3:0 supply one colour for set bits. Transparent colour and clear pattern bits pass the pixel underneath. \[1] §§2.4, 2.4.5 (`official`).
//! * Size selects 8×8 or 16×16 source pixels. The latter clears the low two pattern-index bits and uses four consecutive 8×8 patterns in top-left, bottom-left, top-right, bottom-right order. Magnification repeats each source pixel twice on both axes at unchanged origin. A large magnified sprite spans 32 lines and dots. \[1] §2.4.5 (`official`).
//! * On a line select the first four vertically eligible records. Later records cannot draw or cause coincidence on that line. Transparent colour, blank pattern and horizontal clipping still consume a slot. If a fifth is encountered with frame flag clear, latch D6 and the first excluded index (zero-based) in D4:0. D6 alone never requests an interrupt. \[1] §§2.3.2–3, 2.4.5 (`official`), \[3] §4.3 (`single-source` for eligibility edge cases).
//! * With D6 clear, D4:0 has no documented overflow meaning (\[1] §2.3.3, `official`). For deterministic reads follow the \[5] lines 195–203, 543–565, 640–646 and 771–772 (`single-source`). Its reset status byte is zero and its separate sprite index starts at 31. Evaluation records the last entry examined, including a $D0 terminator (31 after a full scan). While D6 is clear, the completed sprite scan publishes that index in D4:0. A status read returns the old byte and leaves the current index in D4:0 for the next read.
//! * D5 latches when set pattern pixels of two active sprites coincide. TI includes transparent-colour sprites and sprites partially or wholly offscreen. Overlap with the background or an excluded fifth sprite does not qualify. Render priority cannot hide a valid coincidence from status. \[1] §§2.3.2, 2.4, 2.4.5 (`official`).
//! * D7 latches at the end of the last active line independently of enable. /INT is low while D7 and R1.D5 are both set. Changing enable while a flag is pending changes the level. CPU interrupt acceptance leaves the flag pending. Reading status returns it then clears D7/D6/D5 and releases the interrupt. A later eligible event can set a flag again. A status read near the frame edge can miss F, see “Frame flag and status reads” below. \[1] §§2.1.6, 2.3 (`official`).
//!
//! ### Raster and access windows
//!
//! At nominal 10.738635 MHz the dot clock is 5.3693175 MHz. Each line is 342 dots or 684 input clocks (63.70 µs). The 9918A/9928A frame is 262 lines, about 59.923 Hz. The 9929A frame is 313 lines, about 50.159 Hz. Both draw 192 lines, noninterlaced. For a 9918A CPU clocked by its ÷3 output this is exactly 228 T-states/line. Keep a separate oscillator for the PAL SC CPU. \[1] §§3.2, 3.6, table 3-3, \[2] §4-1 (`official`, rates derived).
//!
//! CPU port strobes and completion of the underlying VRAM access are distinct events. TI budgets approximately 2 µs preparation plus a wait for a free memory cycle (about 372 ns per memory cycle). Treat the numbers as access bounds for software. A uniform eight-microsecond delay would discard the mode and phase dependence. \[1] §2.1.5, table 2-2 (`official`).
//!
//! | Raster condition | Longest quoted wait for a CPU opportunity | Total transfer budget |
//! |---|---|---|
//! | Active Graphics I or II with sprites | 16 memory cycles, 5.95 µs | 2–8 µs |
//! | Active Text | 3 memory cycles, 1.1 µs | 2–3.1 µs |
//! | Active Multicolour | 4 memory cycles, 1.5 µs | 2–3.5 µs |
//! | Display disabled in R1 | Effectively zero | About 2 µs |
//! | Vertical refresh | Effectively zero in TI's specified 4.3 ms interval following the frame interrupt | About 2 µs |
//!
//! Table authority is \[1] §2.1.5 (`official`). The 4.3 ms interval is a published fast-transfer budget. Horizontal blank still includes sprite/refresh work. The model below gives the dot-by-dot opportunities. \[7] “TMS9918”, \[8] (`single-source` for extrapolation to SG boards).
//!
//! External /RESET low for at least 3 µs synchronizes counters/clocks and clears R0/R1 and status flags. VRAM refresh stops while reset is asserted and resumes with the display blank after release. Software initializes table bases, palette indices and VRAM. A hardware all-zero image of VRAM, R2–R7, address or prefetch buffer has not been established. \[1] §§2.1.7, 2.3 (`official`), [U-0524].
//!
//! ### VRAM access slots
//!
//! One memory cycle takes two dots. The chip runs a fixed schedule of memory cycles per line, and a waiting CPU request is served in the first free cycle (slot) that is far enough after the request. The positions below come from a TI timing diagram of 1978, as reconstructed in \[7] and separately in \[10]. After conversion to the dot numbering of this module (dot 0 is the first dot of the left border, dot 13 the first graphics dot) both give the same Graphics and Multicolour positions. Nobody has published a /RAS trace of these parts, so the absolute position is `single-source`. The spacing agrees with the TI bounds in the table above.
//!
//! | Grid | CPU slots (dot at which the cycle starts) |
//! |---|---|
//! | Graphics I and II | 5 + 32n for n = 0…7, then 259, 261, 291, 293, 295, 297, 299, 321, 323, 325, 327 |
//! | Multicolour | The Graphics slots plus 7 + 8n for n = 0…31 (the unused colour fetch) |
//! | Text | 1, 3, 5, 7, then 11 + 6n for n = 0…39, then every odd dot 249…341 |
//! | Refresh | 1, then 5 + 4n for n = 0…63, then every odd dot 259…341 |
//!
//! The Refresh grid applies while R1.D6 is clear and on lines without display fetches. The fetch line advances at dot 299, before the end of the raster line: dots 299…341 of line L already belong to the fetches of line L + 1. Display fetches run for fetch lines 0…191 and for the last line of the field, which prepares line 0. The fast interval therefore ends about 69 lines (4.4 ms) after the frame flag on a 262-line field, in agreement with TI's 4.3 ms. \[10] (`single-source`), \[1] §2.1.5 (`official` for 4.3 ms). In \[10] the text and refresh grids are sparser during horizontal blanking. The denser positions of \[7] are used because the gap of 22 dots in the sparser text grid contradicts both TI's bound of three memory cycles and the error-free 12-T-state spacing measured in \[9].
//!
//! The Multicolour grid keeps TI's bound of four memory cycles only between dots 5 and 261. The gap of 30 dots in horizontal blanking agrees with \[9], where Multicolour needs the same spacing as Graphics.
//!
//! For unsupported mixed modes the grid follows Text if R1.D4 is set, otherwise Multicolour if R1.D3 is set. This is a project convention ([U-0526]).
//!
//! ### CPU requests and overspeed accesses
//!
//! Times in this section count quarter dots (q) from the end of the four-T-state Z80 I/O cycle, the tick at which the board performs the port access. The published values count from the start of T2. The difference is three T-states, 4.5 dots or 18 q at the NTSC clock ratio. The same 18 q are used on the PAL SC-3000, whose separate 3.58 MHz CPU oscillator runs at almost the same rate.
//!
//! Other buses supply the quarter dots from select to sample and from sample
//! to release in `PortTiming`. The access tick is release. Express the fitted
//! boundaries relative to select by subtracting 18 q from each age above
//! the last service, and adding 18 q to each delay until a future service.
//! Convert back with the actual select width, counting the interval from
//! sample to release once. A read cannot see a service after its sample.
//! For a sample earlier than select + 9 q this shortens the normal read
//! window. A still pending slot before select + 20 q advances the address
//! but returns the old buffer. The raster never moves past the access.
//! This translation is a model assumption for
//! the TMS9995 (U-5829, `docs/research/pyuta/README.md:205–215,371–380`).
//!
//! * A data write loads the one-byte buffer at the access, so a data read right after it returns the written byte. \[4] §6 (`hw-measured` for the echo).
//! * A write request can use a slot that starts at least 10 q after the access, a read request one that starts at least 19 q after it. The write value separates 26 T-states (errors) from 27 (none) between Graphics II writes. It agrees with \[9]: no error at 27 T-states in 1.6 million bytes on 17 MSX1 machines. The read value was fitted to a TMS9918A that fails at 25 T-states and not at 26. \[11], \[12] (`hw-measured` on the named MSX machines).
//! * Each accepted request takes the current address and advances it by one.
//! * A write that finds a write waiting replaces its data. The waiting write keeps its address and slot, and the address advances once more: one byte holds the next value, the following address is left unwritten and all later bytes are in place. The same happens if the waiting write was served less than 18 q before the access. \[11] (`hw-measured` on a TMS9928A).
//! * A write 18 q or more but less than 26 q after the previous write was served also stores its data at that previous address. It is then done normally at its own address. \[11] (`hw-measured` pattern, fitted width).
//! * A read that finds a read waiting returns the current buffer. If the slot of the waiting read starts 2 q or more after the access, the new request is lost: the waiting read is served as it was and the address does not advance again. If it starts less than 2 q after the access, the waiting read is done one address further and the address advances once more. If the previous read was served less than 9 q before the access, the CPU still gets the buffer from before that service, and the rest is as in the 2 q case. From 9 q on the read is normal. \[11] (`hw-measured` patterns on a TMS9918A, fitted widths).
//! * A read that finds a write waiting, or a write that finds a read waiting, replaces the kind and data of the waiting request, which keeps its address and slot. The address does not advance again. A read-address setup replaces the waiting request, including its address, and keeps its slot. No measurement covers these cases (`single-source` for the kind, project convention for the address, [U-0525]).
//! * Control writes change the address at once and do not change the address of a waiting request (project convention, [U-0525]). The grid and the DRAM organization bit are sampled when the slot starts. A control write also ends the effect of the previous service on the next access (project convention, [U-0525]).
//!
//! A write is free of the overspeed cases if it comes at least the longest slot gap plus 9 dots after the previous one: 10 q until the slot can be used and 26 q after the service. That is 13 dots in the Refresh grid and 15 in Text, both less than the 16.5 dots (11 T-states) of the shortest Z80 output instruction. It is 41 dots (7.6 µs) in Graphics, within TI's 8 µs. In Multicolour it is 17 dots (3.2 µs) between dots 5 and 261, within TI's 3.5 µs, but 39 dots (7.3 µs) across the gap in horizontal blanking. Software that writes at TI's Multicolour budget can therefore lose bytes there, as \[9] found. Reads need less.
//!
//! ### Frame flag and status reads
//!
//! F is set at dot 0 of line 192. The CPU samples the status before the end of its I/O cycle, so a read that ends just after the edge does not see F. In a narrow window the read also loses F for that frame. The width of the window was measured with a polling program: about 6 q on a TMS9918A and 11 q on a TMS9928A. Its position was not measured. The split below scales the one measured on a V9938. The TMS9929A is assumed to equal the TMS9928A. \[13] (`hw-measured` width on MSX machines, `single-source` position).
//!
//! | Access after F was set | TMS9918A | TMS9928A, TMS9929A |
//! |---|---|---|
//! | Reads F = 0, F stays pending | 0…15 q | 0…13 q |
//! | Reads F = 0, F is cleared | more than 15 q, less than 21 q | more than 13 q, less than 24 q |
//! | Reads F = 1, F is cleared | from 21 q | from 24 q |
//!
//! The rule applies only to a flag that goes from clear to set. A flag still pending from an earlier frame reads as set. D6, D5 and D4:0 are sampled at the access and acknowledged in all three cases.
//!
//! ### Palette and signal levels
//!
//! The palette is fixed. TI's normalized levels below are relative to the black-to-white swing. For the 9918A columns give luma and chroma amplitude (hue also depends on phase). For 9928A/29A the three columns describe output levels with colour-difference neutral at 0.47. These are nominal chip outputs. \[1] table 2-3 (`official`).
//!
//! | Index | Colour | 9918A Y / chroma | 9928A/29A Y / R−Y / B−Y |
//! |---|---|---|---|
//! | 0 | Transparent | underlying plane | underlying plane |
//! | 1 | Black | 0 / 0 | 0 / .47 / .47 |
//! | 2 | Medium green | .53 / .53 | .53 / .07 / .20 |
//! | 3 | Light green | .67 / .40 | .67 / .17 / .27 |
//! | 4 | Dark blue | .40 / .60 | .40 / .40 / 1.00 |
//! | 5 | Light blue | .53 / .53 | .53 / .43 / .93 |
//! | 6 | Dark red | .47 / .47 | .47 / .83 / .30 |
//! | 7 | Cyan | .67 / .60 | .73 / 0 / .70 |
//! | 8 | Medium red | .53 / .60 | .53 / .93 / .27 |
//! | 9 | Light red | .67 / .60 | .67 / .93 / .27 |
//! | A | Dark yellow | .73 / .47 | .73 / .57 / .07 |
//! | B | Light yellow | .80 / .33 | .80 / .57 / .17 |
//! | C | Dark green | .46 / .47 | .47 / .13 / .23 |
//! | D | Magenta | .53 / .40 | .53 / .73 / .67 |
//! | E | Grey | .80 / 0 | .80 / .47 / .47 |
//! | F | White | 1 / 0 | 1 / .47 / .47 |
//!
//! Rich Drushel’s R80 ADAM/TMS9928A colour-bar framegrab found modal RGB (207,79,15) for index 8 and (191,207,175) for F. These are measured after that machine’s encoder and capture path. Use the indices as the digital oracle and record the board, connector and capture chain for analog comparisons. \[6] p. 162 (`hw-measured` on the named ADAM, [U-0527] for SG output calibration).
//!
//! ### Differences from Sega VDP compatibility modes
//!
//! | Feature | Discrete TI | SMS / GG with M4 clear | Evidence |
//! |---|---|---|---|
//! | Picture generator | Four standard modes above, per-sprite early clock. | Shares basic name/pattern and sprite formats. R0.D3 can add a global eight-pixel sprite shift. | \[1] §§2.2–4 (`official`), `crates/top-vdp/src/sms/mod.rs` (`single-source` for shift). |
//! | Colour | Fifteen analog colours plus transparent. No CRAM. | SMS substitutes fixed SMS RGB codes. GG reportedly takes indices from programmable CRAM $10–1F. | \[1] table 2-3 (`official`), `crates/top-vdp/src/sms/mod.rs` (`consensus` SMS, `single-source` GG). |
//! | Command and registers | D7 selects a register, only R0–7. R1.D7 changes physical DRAM addressing. | Command 11 targets CRAM, command 10 uses a four-bit register index. Sega adds mode control, scroll registers and line-counter reload. | \[4] §6 (`hw-measured` on 9929A), `crates/top-vdp/src/sms/mod.rs` and register table (`official` for documented commands). |
//! | Interrupts and counters | Frame pending gates /INT. No line-counter interrupt or CPU H/V counter ports. | Line and frame requests share IRQ. $7E reads V and $7F reads latched H on SMS. | \[1] §§2.1–3 (`official`), `crates/top-vdp/src/sms/mod.rs` “Interrupts”, “Counters” (`official`/ `single-source` per target). |
//! | Overflow and collision | D6 qualifies a five-bit index. Transparent colour can collide. | Four-sprite legacy capacity is retained. The low five bits and offscreen/transparent coincidence require Sega-specific evidence. | \[1] §2.3 (`official`), `crates/top-vdp/src/sms/mod.rs` and [U-0406] (`unknown` for Sega edge cases). |
//! | Access timing | Use TI mode-specific windows above. | Sega counter/slot and VRAM/CRAM access rules vary by ASIC and mode. Mode 4 timings cannot establish TI legacy access slots. | \[1] table 2-2 (`official`), `crates/top-vdp/src/sms/mod.rs` “VRAM access” (individual source grades there). |
//!
//! ### Test expectations
//!
//! All SG/SC expectations in this table are `single-source`. Manual citations identify the basis for each probe.
//!
//! | Stimulus | Observable and confidence |
//! |---|---|
//! | Public [240p Test Suite, SG build](https://github.com/nanochess/240pTestSuite_colecovision) | Use the SG cartridge build for geometry, colour bars and motion patterns. The project README illustrates MSX runs. Expected SG output is `single-source` unless matched to a named SG capture. |
//! | Public [Mode 3 test](https://www.smspower.org/forums/14551-CallForTestTms9918Mode3OnGgSmsSg) | Inspect 4×4 block order and row selection. Author expectations are `single-source` without a matching board capture. |
//! | Public [TMS9918 Color Test Program](https://www.smspower.org/forums/8224-TMS9918ColorsForSMSVDP) | Compare legacy index ordering across implementations. SMS/GG results in that thread apply to the stated console. No discrete SG electrical-level golden found there. `single-source` for an SG expectation. |
//! | Public VATT, MSX build | Transfer-spacing sweep on related silicon. Published MSX measurements include successful 27-T-state spacing on tested machines. This is cross-platform timing evidence, not an SG cartridge. \[8], \[9] (`single-source` for use on SG). |
//! | Synthetic sprite/status probe | Place five records on one line, transparent first sprite overlapping a second set pixel, then terminate the list. With F cleared expect C=1, 5S=1, index 4. Read twice outside evaluation and verify D7:5 clear on the second read. Repeat with the fifth sprite alone overlapping another to test exclusion. \[1] §2.3 (`single-source` expectation). |
//! | Synthetic port/raster probe | Read two known bytes straddling $3FFF with safe spacing, interrupt a control pair with a status read, compare fast writes during display-off and Graphics II. Count 342 dots and 262/313 lines per frame. Overspeed values follow “CPU requests and overspeed accesses”. \[1] §§2.1, 3.6 and \[3] §2.3 (`single-source` expectation). |
//!
//! ### I-SG1b presentation and phase conventions
//!
//! The nominal RGB v1 presentation tables use TI table 2-3 as their input.
//! Subtract 0.47 from each component difference level, then add the resulting
//! differences to Y for R and B. Solve Y = 0.299 R + 0.587 G + 0.114 B for G.
//! For composite v1, take Y from the 9918A column and use the component
//! difference levels as an approximation of decoded chroma. Index zero is mapped
//! to black if it reaches presentation. Clamp each channel to [0, 1] and round
//! to the nearest 8-bit value. There is no additional gamma or capture-chain
//! correction. The coefficients and approximation are presentation policy.
//! Actual SG/SC output calibration remains unknown ([U-0527]). The selected DAC
//! profile and the line source determine the table, independently of pixel tags.
//!
//! Sprites are evaluated at the first graphics dot of their line. Coincidence is
//! sampled at each sprite dot, with the positions left of the picture folded
//! into the first graphics dot. The chip compares the vertical positions during
//! the preceding line (\[10], `single-source`), so only software that rewrites the
//! sprite tables or reads the status within a line can observe the
//! difference ([U-0525]).
//!
//! TI §2.3.2 includes partially and wholly offscreen sprites in coincidence
//! (`official`). The per-dot model therefore continues testing coincidence to
//! the right of graphics x=255, including dots beyond the captured right border.
//!
//! # Known unknowns
//!
//! - [U-0406] — Status D4–0 versus sprite evaluation
//! - [U-0524] — U-0524 · Which RAM bytes and PSG internal states are reproducible at power-on?
//! - [U-0525] — U-0525 · Do the published slot, overspeed and status-read timings hold on Sega's boards?
//! - [U-0526] — U-0526 · How do nonstandard mode selections and Graphics II masks differ across Sega-fitted TI parts?
//! - [U-0527] — U-0527 · What are the measured palette levels at each stock Sega video output?
//!
//! # References
//!
//! 1. TI: <https://peacockmedia.software/tms/TMS9918datasheet.pdf>
//! 2. SC service: <https://manuals.plus/m/4b9d3d135ea75460aa97ebe3b9a98b7b377636a762f8f276589c4dc070de717d.pdf>
//! 3. Young: <https://github.com/cbmeeks/TMS9918/blob/master/tms9918a.txt>
//! 4. SC notes: <https://github.com/franckverrot/EmulationResources/blob/master/consoles/sms-gg/Sega%20SC-3000%20hardware%20notes.txt>
//! 5. VDP model: <https://github.com/mamedev/mame/blob/14a711c3e117/src/devices/video/tms9928a.cpp>
//! 6. ADAM measurements: <https://www.colecoadam.net/newsletters/This%20Week%20with%20My%20Coleco%20ADAM%20-%20Collection%20by%20Rich%20Drushel%20%28incomplete%29.pdf#page=162>
//! 7. Timing reconstruction: <https://map.grauw.nl/articles/vdp-vram-timing/vdp-timing-2.html>
//! 8. VATT: <https://www.msx.org/forum/msx-talk/development/vatt-vram-access-timing-tester?page=12>
//! 9. MSX results: <https://aoineko.org/msxgl/index.php?title=VRAM_access_timing>
//! 10. Slot schedule in Cega: <https://gitlab.com/jgemu/cega/-/blob/6748abcc5b5692eb538bc2610536577f196d63ce/src/tms9918.c> lines 38–110, 190–270, 440–450
//! 11. Overspeed measurements (Toshiba HX-21 with TMS9928A, Toshiba HX-10D with TMS9918A): <https://github.com/openMSX/openMSX/blob/eb9a806e65/doc/internal/tms99x8-too-fast-writes/README.md>
//! 12. Request delay in openMSX: <https://github.com/openMSX/openMSX/blob/eb9a806e65/src/video/VDP.cc> `scheduleTMS99x8VramAccess`
//! 13. Status-read window on MSX1: <https://github.com/openMSX/openMSX/blob/70d92a8155/doc/internal/vdp-status-race/msx1/README.md>
//!
//!
//! [U-0406]: archived source
//! [U-0524]: archived source
//! [U-0525]: archived source
//! [U-0526]: archived source
//! [U-0527]: archived source

mod picture;
#[cfg(test)]
mod tests;

use core::cmp::Ordering;
use core::num::NonZeroU32;
use top_state::{MemBlock, MemClass, MemId, StateError, Stateful, file, pod_enum, pod_struct};

use crate::VideoHacks;
use crate::sms::VideoSample;
pub use picture::PICTURE_DOTS;
use picture::SpriteLine;

pub const DOTS_PER_LINE: u16 = 342;
pub const ACTIVE_LINES: u16 = 192;
const VRAM_MASK: u16 = 0x3fff;
const FRAME: u8 = 0x80;
const OVERFLOW: u8 = 0x40;
const COLLISION: u8 = 0x20;
/// First dot that belongs to the fetches of the next line.
const FETCH_LINE_DOT: u16 = 299;
/// Quarter dots from select to the first eligible slot (18 + 10 or 19).
const WRITE_DELAY: u64 = 28;
const READ_DELAY: u64 = 37;

/// Port edges in quarter dots. The default timestamps the Z80 I/O
/// completion. A board can set a different reference without changing
/// the persisted chip state or advancing the dot clock to a future edge.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PortTiming {
    pub select_to_sample: u8,
    pub sample_to_release: u8,
}

impl PortTiming {
    const Z80: Self = Self {
        select_to_sample: 18,
        sample_to_release: 0,
    };

    const fn width(self) -> u64 {
        self.select_to_sample as u64 + self.sample_to_release as u64
    }

    const fn delay(self, from_select: u64) -> u64 {
        from_select.saturating_sub(self.width())
    }

    const fn read_age(self, reference: u64) -> u64 {
        // Clamp at the sample before converting to an age at release.
        (reference + self.select_to_sample as u64).saturating_sub(18)
            + self.sample_to_release as u64
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum TiPart {
    Tms9918a,
    Tms9928a,
    Tms9929a,
}

pod_enum!(TiPart: u8 { Tms9918a = 0, Tms9928a = 1, Tms9929a = 2 });

impl TiPart {
    #[must_use]
    pub const fn lines_per_field(self) -> u16 {
        match self {
            Self::Tms9918a | Self::Tms9928a => 262,
            Self::Tms9929a => 313,
        }
    }

    #[must_use]
    pub const fn output(self) -> TiOutput {
        match self {
            Self::Tms9918a => TiOutput::Composite,
            Self::Tms9928a | Self::Tms9929a => TiOutput::Component,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TiOutput {
    Composite,
    Component,
}

/// One period of the nominal 10.738635 MHz VDP input, in board ticks.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Config {
    pub part: TiPart,
    pub input_ticks: NonZeroU32,
    pub hacks: VideoHacks,
    pub port: PortTiming,
}

impl Config {
    #[must_use]
    pub const fn new(part: TiPart, input_ticks: NonZeroU32) -> Self {
        Self {
            part,
            input_ticks,
            hacks: VideoHacks::STRICT,
            port: PortTiming::Z80,
        }
    }

    #[must_use]
    pub const fn dot_ticks(self) -> u64 {
        self.input_ticks.get() as u64 * 2
    }

    /// Compare a tick interval with a number of quarter dots, exactly.
    fn cmp_quarters(self, ticks: u64, quarters: u64) -> Ordering {
        ticks.saturating_mul(4).cmp(&(quarters * self.dot_ticks()))
    }

    /// Smallest whole tick interval of at least this many quarter dots.
    const fn quarters_ceil(self, quarters: u64) -> u64 {
        (quarters * self.dot_ticks()).div_ceil(4)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PortAccess {
    ReadData,
    WriteData(u8),
    ReadStatus,
    WriteControl(u8),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Event {
    Video(VideoSample),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Error {
    Past,
    DeadlineOverflow,
}

pub struct TiVdp {
    config: Config,
    state: Scalars,
    vram: MemBlock,
}

/// Schedule of free memory cycles, see "VRAM access slots".
#[derive(Clone, Copy)]
enum Grid {
    Graphics,
    Multicolor,
    Text,
    Refresh,
}

impl Grid {
    const fn is_slot(self, dot: u16) -> bool {
        match self {
            Self::Graphics => {
                dot <= 229 && dot % 32 == 5
                    || matches!(
                        dot,
                        259 | 261 | 291 | 293 | 295 | 297 | 299 | 321 | 323 | 325 | 327
                    )
            }
            Self::Multicolor => Self::Graphics.is_slot(dot) || dot <= 255 && dot % 8 == 7,
            Self::Text => {
                matches!(dot, 1 | 3 | 5 | 7)
                    || dot >= 11 && dot <= 245 && (dot - 11) % 6 == 0
                    || dot >= 249 && dot % 2 == 1
            }
            Self::Refresh => {
                dot == 1 || dot >= 5 && dot <= 257 && dot % 4 == 1 || dot >= 259 && dot % 2 == 1
            }
        }
    }
}

const fn next_address(address: u16) -> u16 {
    (address + 1) & VRAM_MASK
}

/// A CPU request that waits for the first slot at or after `ready`.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
struct Transfer {
    address: u16,
    write: Option<u8>,
    ready: u64,
}

pod_struct!(Transfer {
    2 => address: u16 => 0..0x4000, 3 => write: Option<u8>, 4 => ready: u64,
});

/// The last served request. An access soon after it can still change it.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
struct Service {
    tick: u64,
    address: u16,
    write: bool,
    /// Read buffer from before this service.
    buffer: u8,
}

pod_struct!(Service {
    1 => tick: u64, 2 => address: u16 => 0..0x4000, 3 => write: bool, 4 => buffer: u8,
});

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Scalars {
    part: TiPart,
    input_ticks: u32,
    registers: [u8; 8],
    address: u16,
    second: bool,
    buffer: u8,
    transfer: Option<Transfer>,
    status: u8,
    last_sprite: u8,
    sprites: SpriteLine,
    next_dot: u64,
    cursor: u64,
    consumed_cursor: bool,
    last_service: Option<Service>,
    /// When F went from clear to set, while it stays set.
    frame_edge: Option<u64>,
}

pod_struct!(Scalars {
    1 => part: TiPart, 2 => input_ticks: u32,
    4 => registers: [u8; 8], 5 => address: u16 => 0..0x4000,
    6 => second: bool, 7 => buffer: u8, 8 => transfer: Option<Transfer>,
    9 => status: u8, 10 => last_sprite: u8 => 0..32, 11 => sprites: SpriteLine,
    12 => next_dot: u64, 13 => cursor: u64, 14 => consumed_cursor: bool,
    15 => last_service: Option<Service>, 16 => frame_edge: Option<u64>,
});

impl TiVdp {
    /// Deterministic zero-filled power-on preset for the undefined storage.
    #[must_use]
    pub fn new(config: Config) -> Self {
        Self::with_block_path(config, Self::CHUNK)
    }

    #[must_use]
    pub fn with_block_path(config: Config, path: [u8; 4]) -> Self {
        Self {
            config,
            state: Self::cold_state(config),
            vram: MemBlock::new(MemId { path, key: 1 }, MemClass::Volatile, 0x4000),
        }
    }

    fn cold_state(config: Config) -> Scalars {
        Scalars {
            part: config.part,
            input_ticks: config.input_ticks.get(),
            registers: [0; 8],
            address: 0,
            second: false,
            buffer: 0,
            transfer: None,
            status: 0,
            last_sprite: 31,
            sprites: SpriteLine::EMPTY,
            next_dot: 0,
            cursor: 0,
            consumed_cursor: false,
            last_service: None,
            frame_edge: None,
        }
    }

    /// Reapply the cold preset, preserving this instance's tracked RAM block.
    pub fn cold_reset(&mut self) {
        self.state = Self::cold_state(self.config);
        let _ = self.vram.fill(0, self.vram.len(), 0);
    }

    #[must_use]
    pub fn vram(&self) -> &[u8] {
        self.vram.bytes()
    }

    #[must_use]
    pub const fn scalars(&self) -> Scalars {
        self.state
    }

    /// Current data latch, without a port strobe, address increment or refill.
    #[must_use]
    pub const fn peek_buffer(&self) -> u8 {
        self.state.buffer
    }

    #[must_use]
    pub const fn peek_status(&self) -> u8 {
        self.state.status
    }

    /// Logical assertion of the active-low INT output. CPU acknowledge has
    /// no effect on the VDP. Only the status port clears a pending frame.
    #[must_use]
    pub const fn irq_asserted(&self) -> bool {
        self.state.irq_asserted()
    }

    /// Tick and (line, dot) of the next raster event.
    #[must_use]
    pub fn next_dot(&self) -> (u64, u16, u16) {
        let tick = self.state.next_dot;
        let dots = tick / self.config.dot_ticks();
        let line =
            (dots / u64::from(DOTS_PER_LINE)) % u64::from(self.config.part.lines_per_field());
        let dot = dots % u64::from(DOTS_PER_LINE);
        (
            tick,
            u16::try_from(line).unwrap_or_default(),
            u16::try_from(dot).unwrap_or_default(),
        )
    }

    /// Earliest pending device deadline for a board driving INT independently
    /// of the CPU accesses. A CPU slot also starts on a dot and runs before
    /// the video work of that dot.
    #[must_use]
    pub const fn next_event(&self) -> u64 {
        self.state.next_dot
    }

    /// Advance to an exclusive cut, leaving events at the cut pending.
    ///
    /// # Errors
    /// Rejects a tick already passed or an unrepresentable deadline.
    pub fn advance_until(&mut self, cut: u64, mut emit: impl FnMut(Event)) -> Result<(), Error> {
        self.advance(cut, false, &mut emit)
    }

    /// Advance through the specified timestamp before a board samples INT.
    ///
    /// # Errors
    /// Rejects a tick already passed or an unrepresentable deadline.
    pub fn advance_through(&mut self, tick: u64, mut emit: impl FnMut(Event)) -> Result<(), Error> {
        self.advance(tick, true, &mut emit)
    }

    /// Perform one decoded strobe after processing device events at its tick.
    /// The caller orders multiple strobes at the same tick.
    ///
    /// # Errors
    /// Rejects a tick already passed or an unrepresentable deadline.
    pub fn access(
        &mut self,
        tick: u64,
        access: PortAccess,
        mut emit: impl FnMut(Event),
    ) -> Result<Option<u8>, Error> {
        self.advance(tick, true, &mut emit)?;
        let value = match access {
            PortAccess::ReadStatus => Some(self.read_status(tick)),
            PortAccess::ReadData => Some(self.read_data(tick)?),
            PortAccess::WriteData(value) => {
                self.write_data(tick, value)?;
                None
            }
            PortAccess::WriteControl(value) => {
                self.control(tick, value)?;
                return Ok(None);
            }
        };
        self.state.second = false;
        Ok(value)
    }

    fn read_status(&mut self, tick: u64) -> u8 {
        let mut value = self.state.status;
        let mut left = self.state.last_sprite;
        if let Some(edge) = self.state.frame_edge {
            // Quarter dots after the edge: last read that leaves F pending,
            // first read that sees F.
            let (kept, seen) = match self.config.part {
                TiPart::Tms9918a => (15, 21),
                TiPart::Tms9928a | TiPart::Tms9929a => (13, 24),
            };
            let age = tick - edge;
            let port = self.config.port;
            if self.config.cmp_quarters(age, port.read_age(seen)).is_lt() {
                value &= !FRAME;
            }
            if kept + port.width() >= 18
                && self
                    .config
                    .cmp_quarters(age, kept + port.width() - 18)
                    .is_le()
            {
                left |= FRAME;
            } else {
                self.state.frame_edge = None;
            }
        }
        self.state.status = left;
        value
    }

    // A shorter select can put several forthcoming dots in the overlap
    // window. Inspect the slot grid without consuming any of those dots.
    fn imminent_read(&self, tick: u64, ready: u64) -> bool {
        let window = self.config.port.delay(20);
        let (mut next, mut line, mut dot) = self.next_dot();
        while self.config.cmp_quarters(next - tick, window).is_lt() {
            if next >= ready && self.is_cpu_slot(line, dot) {
                return true;
            }
            let Some(later) = next.checked_add(self.config.dot_ticks()) else {
                break;
            };
            next = later;
            dot += 1;
            if dot == DOTS_PER_LINE {
                dot = 0;
                line = (line + 1) % self.config.part.lines_per_field();
            }
        }
        false
    }

    fn read_data(&mut self, tick: u64) -> Result<u8, Error> {
        let value = self.state.buffer;
        if let Some(mut pending) = self.state.transfer {
            if pending.write.is_some() {
                pending.write = None;
                self.state.transfer = Some(pending);
                return Ok(value);
            }
            if !self.imminent_read(tick, pending.ready) {
                return Ok(value); // This request is lost.
            }
            pending.address = next_address(pending.address);
            self.state.transfer = Some(pending);
            self.state.address = next_address(self.state.address);
            return Ok(value);
        }
        if let Some(mut last) = self.state.last_service
            && !last.write
            && self
                .config
                .cmp_quarters(tick - last.tick, self.config.port.read_age(9))
                .is_lt()
        {
            let width = self.config.port.width();
            if width >= 20
                && self
                    .config
                    .cmp_quarters(tick - last.tick, width - 20)
                    .is_le()
            {
                return Ok(last.buffer);
            }
            last.address = next_address(last.address);
            self.state.buffer = self.read_vram(usize::from(last.address));
            self.state.address = next_address(self.state.address);
            self.state.last_service = Some(last);
            return Ok(last.buffer);
        }
        self.request(tick, self.state.address, None)?;
        Ok(value)
    }

    fn write_data(&mut self, tick: u64, value: u8) -> Result<(), Error> {
        if let Some(pending) = &mut self.state.transfer {
            // Only a second write advances the address once more.
            if pending.write.replace(value).is_some() {
                self.state.address = next_address(self.state.address);
            }
        } else {
            // The previous write still drives its address for a short time.
            let overlap = self.state.last_service.filter(|last| {
                last.write
                    && self
                        .config
                        .cmp_quarters(tick - last.tick, self.config.port.width() + 8)
                        .is_lt()
            });
            if overlap.is_some_and(|last| {
                self.config
                    .cmp_quarters(tick - last.tick, self.config.port.width())
                    .is_lt()
            }) {
                self.state.address = next_address(self.state.address);
            } else {
                self.request(tick, self.state.address, Some(value))?;
            }
            if let Some(last) = overlap {
                self.write_vram(last.address, value);
            }
        }
        self.state.buffer = value;
        Ok(())
    }

    fn control(&mut self, tick: u64, value: u8) -> Result<(), Error> {
        self.state.last_service = None;
        // Low-address updates on the first byte and register commands follow
        // the spec's single-source host address side effects.
        let low = self.state.address & 0xff;
        if !self.state.second {
            self.state.address = (self.state.address & 0x3f00) | u16::from(value);
            self.state.second = true;
            return Ok(());
        }
        let address = (u16::from(value & 0x3f) << 8) | low;
        match value >> 6 {
            0 => {
                if let Some(pending) = &mut self.state.transfer {
                    pending.address = address;
                    pending.write = None;
                    self.state.address = next_address(address);
                } else {
                    self.request(tick, address, None)?;
                }
            }
            1 => self.state.address = address,
            2 | 3 => {
                self.state.address = address;
                self.state.registers[usize::from(value & 7)] = low.to_le_bytes()[0];
            }
            _ => unreachable!(),
        }
        self.state.second = false;
        Ok(())
    }

    /// Queue a request while no other one waits.
    fn request(&mut self, tick: u64, address: u16, write: Option<u8>) -> Result<(), Error> {
        let delay = if write.is_some() {
            WRITE_DELAY
        } else {
            READ_DELAY
        };
        let ready = tick
            .checked_add(self.config.quarters_ceil(self.config.port.delay(delay)))
            .ok_or(Error::DeadlineOverflow)?;
        self.state.transfer = Some(Transfer {
            address,
            write,
            ready,
        });
        self.state.address = next_address(address);
        Ok(())
    }

    /// Whether a CPU memory cycle starts at this dot in the grid in force.
    fn is_cpu_slot(&self, line: u16, dot: u16) -> bool {
        let last_line = self.config.part.lines_per_field() - 1;
        let fetch_line = if dot < FETCH_LINE_DOT {
            line
        } else if line == last_line {
            0
        } else {
            line + 1
        };
        let fetching = fetch_line < ACTIVE_LINES || fetch_line == last_line;
        let r1 = self.state.registers[1];
        let grid = if !self.display_enabled() || !fetching {
            Grid::Refresh
        } else if r1 & 0x10 != 0 {
            Grid::Text
        } else if r1 & 8 != 0 {
            Grid::Multicolor
        } else {
            Grid::Graphics
        };
        grid.is_slot(dot)
    }

    fn advance(
        &mut self,
        tick: u64,
        inclusive: bool,
        emit: &mut impl FnMut(Event),
    ) -> Result<(), Error> {
        if tick < self.state.cursor
            || tick == self.state.cursor && !inclusive && self.state.consumed_cursor
        {
            return Err(Error::Past);
        }
        loop {
            let at = self.state.next_dot;
            if at > tick || (at == tick && !inclusive) {
                break;
            }
            let next = at
                .checked_add(self.config.dot_ticks())
                .ok_or(Error::DeadlineOverflow)?;
            self.step_dot(next, emit);
            self.set_cursor(at, true);
        }
        self.set_cursor(tick, inclusive);
        Ok(())
    }

    fn set_cursor(&mut self, tick: u64, inclusive: bool) {
        self.state.consumed_cursor = inclusive;
        self.state.cursor = tick;
    }

    /// Perform the waiting request in the slot that starts at this dot.
    fn service_transfer(&mut self, tick: u64, line: u16, dot: u16) {
        let Some(pending) = self.state.transfer else {
            return;
        };
        if tick < pending.ready || !self.is_cpu_slot(line, dot) {
            return;
        }
        self.state.transfer = None;
        self.state.last_service = Some(Service {
            tick,
            address: pending.address,
            write: pending.write.is_some(),
            buffer: self.state.buffer,
        });
        if let Some(value) = pending.write {
            self.write_vram(pending.address, value);
        } else {
            self.state.buffer = self.read_vram(usize::from(pending.address));
        }
    }

    fn write_vram(&mut self, address: u16, value: u8) {
        let physical = self.physical_address(usize::from(address));
        let _ = self.vram.write(physical, &[value]);
    }

    fn read_vram(&self, address: usize) -> u8 {
        self.vram.bytes()[self.physical_address(address)]
    }

    fn physical_address(&self, address: usize) -> usize {
        let address = address & usize::from(VRAM_MASK);
        if self.state.registers[1] & 0x80 != 0 {
            address
        } else {
            // Column: VA0..5, VA12. Row: VA6..11, VA13.
            (address & 0x203f) | ((address & 0x1000) >> 6) | ((address & 0x0fc0) << 1)
        }
    }

    const fn display_enabled(&self) -> bool {
        self.state.registers[1] & 0x40 != 0
    }
}

impl Stateful for TiVdp {
    type Scalars = Scalars;
    type Config = Config;
    const CHUNK: [u8; 4] = *b"TIVD";
    const VERSION: u16 = 2;

    fn config(&self) -> &Config {
        &self.config
    }

    fn save_scalars(&self, out: &mut Scalars) {
        *out = self.state;
    }

    fn load_scalars(&mut self, src: &Scalars) {
        self.state = *src;
    }

    fn validate(s: &Scalars, config: &Config) -> Result<(), StateError> {
        if (s.part, s.input_ticks) != (config.part, config.input_ticks.get()) {
            return Err(StateError::IncompatibleOption("TI VDP configuration"));
        }
        let pending = |tick| tick > s.cursor || tick == s.cursor && !s.consumed_cursor;
        let line = config.dot_ticks() * u64::from(DOTS_PER_LINE);
        let field = line * u64::from(config.part.lines_per_field());
        if s.address > VRAM_MASK
            || s.last_sprite >= 32
            || !s.sprites.valid()
            || !pending(s.next_dot)
            || s.next_dot - s.cursor > config.dot_ticks()
            || s.next_dot % config.dot_ticks() != 0
            || s.transfer.is_some_and(|transfer| {
                // Every grid has a slot at dot 259, so no request waits a line.
                transfer.address > VRAM_MASK
                    || transfer.ready
                        > s.cursor
                            .saturating_add(config.quarters_ceil(config.port.delay(READ_DELAY)))
                    || s.cursor.saturating_sub(transfer.ready) >= line
            })
            || s.last_service.is_some_and(|last| {
                last.address > VRAM_MASK
                    || pending(last.tick)
                    || last.tick % config.dot_ticks() != 0
            })
            || s.frame_edge.is_some() != (s.status & FRAME != 0)
            || s.frame_edge
                .is_some_and(|edge| pending(edge) || edge % field != line * u64::from(ACTIVE_LINES))
        {
            return Err(StateError::InvalidScalar);
        }
        Ok(())
    }

    fn blocks<F: FnMut(&MemBlock)>(&self, mut f: F) {
        f(&self.vram);
    }

    fn blocks_mut<F: FnMut(&mut MemBlock)>(&mut self, mut f: F) {
        f(&mut self.vram);
    }
}

impl file::FileMachine for TiVdp {
    fn visit<V: file::Visitor>(state: &mut Scalars, visitor: &mut V) -> Result<(), file::Error> {
        state.visit_file(visitor)
    }
}

impl Scalars {
    #[must_use]
    pub const fn irq_asserted(&self) -> bool {
        self.status & FRAME != 0 && self.registers[1] & 0x20 != 0
    }

    /// The raster must belong to this exclusive cut.
    #[must_use]
    pub fn valid_at_cut(&self, cut: u64, config: Config) -> bool {
        let period = config.dot_ticks();
        self.next_dot == cut.div_ceil(period).saturating_mul(period)
            && (self.cursor < cut || self.cursor == cut && !self.consumed_cursor)
    }

    /// Visit the TI instance in a File state, standalone or in a composition.
    ///
    /// # Errors
    /// Rejects incompatible chunk versions and invalid encodings.
    pub fn visit_file<V: file::Visitor>(&mut self, visitor: &mut V) -> Result<(), file::Error> {
        visitor.instance(
            TiVdp::CHUNK,
            &file::Schema {
                tag: TiVdp::CHUNK,
                version: TiVdp::VERSION,
                previous: None,
            },
            self,
        )
    }
}
