// SPDX-License-Identifier: MPL-2.0
//! Mega CD Engine gate array (315-5548 family). Hexadecimal addresses are byte
//! addresses. Main is the Mega Drive 68000, Sub is the Mega CD 68000; "2M" and
//! "1M" denote megabits.
//!
//! # Used in
//!
//! Mega Drive / Genesis with a Mega CD (Sega CD) attachment, Model 1 and
//! Model 2, and the CD side of 32X CD compositions. CDC, CDD, PCM and the
//! stamp engine are covered here at their address and interrupt boundaries;
//! their device behaviour lives in `crate::mcd::cdc`, `crate::mcd::cdd`,
//! `crate::mcd::pcm` and `crate::mcd::graphics`. Word RAM storage mapping is
//! in `crate::mcd::word`; internal backup RAM is in `crate::mcd::bram`.
//!
//! # Overview
//!
//! The gate array owns the Main and Sub address spaces above, the register
//! windows at `$A12000` (Main) and `$FF8000` (Sub), PRG-RAM banking and write
//! protection, the Sub bus grant, Word RAM ownership mode bits, the mailbox
//! and communications flags, timer/stopwatch and Sub interrupts, font
//! conversion, and the backup-cartridge decode. Behaviour notes below keep
//! the confidence of the original evidence per row; where the disc-boot
//! contract amended a gate-array rule (RES0, strict Sub-control writes,
//! CFM/CFS lanes, timer/stopwatch bytes), the amended rule is stated in its
//! own numbered note and wins.
//!
//! # Register / port map
//!
//! Register offsets are in the next two notes (Main `$A12000`, Sub
//! `$FF8000`). Word values are big-endian; a normal byte access selects
//! D15-8 on an even address and D7-0 on an odd address, with the lane
//! exceptions the tables call out.
//!
//! ### 1. Clock and CPU address spaces
//!
//! Model 1 and documented Model 2 boards print a nominal 50 MHz digital
//! oscillator and a 12.5 MHz Sub CPU. S2's additional information states
//! “XTAL OSC 50MHz”. The Sega CD II general specifications state
//! “CPU 68000 (12.5MHz)”. At that printed oscillator one CD edge is 20 ns.
//! Four CD edges per Sub clock (80 ns) are the arithmetic consequence of
//! those two printed rates. No cited sheet traces the divider, and the
//! maintenance-manual clock lines are not legible. The Sub clock belongs to
//! the CD domain of ADR-0002.
//! For the ADR's example NTSC MD rate of 590,625,000/11 Hz, one CD edge is
//! 567/176 MD ticks. With the ADR's nominal PAL MD rate of 53,203,424 Hz it
//! is 4,987,821/1,562,500 MD ticks. Main clocks are 21 MD ticks. Those
//! ratios follow from the nominals plus the ADR's placeholder divider.
//! Crystal tolerance, the divider on each board, and phase at reset remain
//! measurement questions.
//! (S2 additional information and General Specifications `official` for the
//! two printed frequencies; the ÷4 step and the tick ratios are
//! `placeholder`, U-0121,
//! U-0059.)
//!
//! Main's expansion base **B** is `$000000` when the CD boots (Mode 2) and
//! `$400000` when a cartridge boots with CD attached (Mode 1). The gate-array
//! I/O base remains `$A12000`. These are base MD chip selects, subject to
//! composition with the 32X in §9. (H pp. 5–8, 55–58; P Mode 1, `official` for
//! the MD/CD mapping.)
//!
//! ```text
//! | Main window | Behaviour | Evidence |
//! | B + `$000000–$01FFFF` | Read-only 128 KiB boot ROM aperture. The longword at B + `$70` is a gate-array vector override. | S1 block diagram, H p. 58 `official`; K 927–942 `single-source` |
//! | B + `$020000–$03FFFF` | With Sub bus granted, 128 KiB of 512 KiB PRG-RAM, offset `bank × $20000 + (address mod $20000)`. All four banks are writable. With grant absent, access does not provide normal PRG-RAM data or valid writes. See §3 for observed contention and divergence on read response. | H pp. 7–8, 57 `official`; K 270–348 and B `single-source` |
//! | B + `$040000–$1FFFFF` | The ROM/PRG decode pair repeats every `$40000`. | G `scd.c:1596–1641`, A `bus-external.cpp:1–15`, J `bus.rs:161–185`, `consensus` |
//! | B + `$200000–$3FFFFF` | Word RAM aperture repeats every `$40000`. Use §4 to decode the offset. | H pp. 16–18 `official` for canonical aperture; G `scd.c:1644–1668` and J `bus.rs:213–220`, `wordram.rs:184–242`, `consensus` for repeats |
//! | `$A12000–$A120FF` | Register word offsets below, repeated every `$40`. | H pp. 55–59 `official` for canonical addresses; G `mem68k.c:361–369` and A `io-external.cpp:1–4` `consensus` for repeats |
//! ```
//!
//! Sub's reset vectors and program fetches use PRG-RAM. Decode with address
//! bits A19–A1. A0 selects the byte lane. Do not reduce modulo `$100000`
//! and then match the `$FExxxx` / `$FFxxxx` spellings: after that reduction
//! those spellings are gone, and `$FE0000` would miss the backup row. The
//! printed addresses are the same 1 MiB image with A20–A23 set.
//!
//! ```text
//! | Sub window, A19–A1 | Behaviour | Evidence |
//! | `$00000–$7FFFF` | Linear 512 KiB PRG-RAM. WP protects the low portion from Sub writes (§3). Canonical `$000000–$07FFFF`. | H pp. 13–14 `official`; K 308–336 `single-source` for the prefix length |
//! | `$80000–$BFFFF` | 2M linear Word RAM when owned by Sub. In 1M this is Sub's expanded dot view. Canonical `$080000–$0BFFFF`. | H p. 14 `official`; K 351–465 `single-source` |
//! | `$C0000–$DFFFF` | 1M packed linear Sub bank. Reserved in 2M. Canonical `$0C0000–$0DFFFF`. | H p. 14 `official`; K 383–442 `single-source` in 1M |
//! | `$E0000–$EFFFF` | Internal backup RAM on the low lane. The 8 KiB store's 16 KiB CPU aperture repeats four times (§8). H prints `$FE0000–$FE3FFF` as the battery range and calls `$FE4000–$FEFFFF` reserved while saying the image may be displayed. | H p. 15 `official` for the battery range and the displayed image; K 1278–1304 `single-source` for the four aliases |
//! | `$F0000–$F7FFF` | PCM on the low lane. H prints `$FF0000–$FF3FFF` and says the image is displayed through `$FF4000–$FF7FFF`, which software is told not to use. | H p. 15 `official` for the range and the displayed image; G `scd.c:526–538`, J `bus.rs:731–739` agree. Ma stops at `$FF3FFF`, so this is not consensus |
//! | `$F8000–$FFFFF` | Register window. Sega documents `$FF8000–$FF81FF` and reserves the rest. G, J and A repeat the documented block every `$200`. M, Pi and Ma decode the narrower canonical window. | H pp. 15, 20–22 `official`; G `scd.c:544–546`, J `bus.rs:740–743`, A `io-internal.cpp:1–2`, M `ASIC.vhd:768–769` `single-source` each where disputed |
//! ```
//!
//! G `scd.c:1671–1769` and J `bus.rs:701–743` apply this low-20-bit image.
//! A `bus-internal.cpp:1–47` returns the incoming bus value outside the
//! canonical ranges. The repeat past the printed ranges is not consensus.
//! (H pp. 13–15 `official`.)
//!
//!
//! ### 2. Register map and lanes
//!
//! Word values are big-endian. A normal byte read or write selects D15–8
//! on an even address and D7–0 on an odd address. A word covers both lanes
//! in one transaction. Some 8-bit latches ignore the lane strobes on writes:
//! for those rows a byte store to **either** address of the word writes the
//! same 8-bit latch. A byte read still selects the addressed half. The
//! timer's odd address is not one of those measured exceptions (§2). (H
//! pp. 20–30, 55–59 `official` for ordinary accesses; K 231–240, 752–790,
//! 959–967, 1306–1322 `single-source` for the lane exceptions K actually
//! writes. K 959–967 is the even timer address only.)
//!
//! #### Main, `$A12000 + offset`
//!
//! ```text
//! | Offset | Read | Write | Evidence |
//! | `00` | Bit 15 IEN2, bit 8 IFL2 pending, bit 1 bus granted, bit 0 SRES. | Upper: bit 8 requests INT2 when enabled; zero has no effect. Lower: bit 1 SBRQ, bit 0 SRES. | H p. 56 `official`; B and K 819–865, 1168–1226 `single-source` |
//! | `02` | WP 15–8, PRG bank 7–6, zero 5–3, MODE 2, DMNA 1, RET 0. | Upper writes WP. Lower writes bank and issues DMNA command. | H pp. 23–25, 57 `official`; K 574–790 `single-source` |
//! | `04` | CDC mode/status. | CDC window. | H p. 58 `official` |
//! | `06` | Low word of Main level-4 vector. | Update vector. Word writes are established. Byte-write decoding is disputed. | H p. 58 `official`; K 927–942 `single-source`; §10 |
//! | `08` | CDC Main host data. | CDC window. | H p. 58 `official` |
//! | `0A` | Reserved. | Reserved. | H pp. 55–59 `official` |
//! | `0C` | Stopwatch, 11–0; upper four bits zero in the documented word access. A byte read returns the addressed byte of the same current value (`$A1200C` = D15–8, `$A1200D` = D7–0). | Ignored. | H pp. 28, 55–59 `official`; K 882–915 `single-source`; byte reads per `crates/top-core/src/mcd/gate.rs` |
//! | `0E` | CFM in D15–8, CFS in D7–0. | Word: **amended** to D7–0 for CFM (G, `crates/top-core/src/mcd/gate.rs` §4.3). Either byte address writes CFM. | H pp. 28, 59 `official` for ownership; K 1306–1322 `single-source` for lane rule |
//! | `10–1E` | Command 0–7, stride 2. | Main can write normal byte lanes or a word. | H pp. 29, 59 `official`; G `mem68k.c:950–975,1090–1140`, M `ASIC.vhd:573–628` `consensus` |
//! | `20–2E` | Status 0–7, stride 2. | Ignored. | H pp. 29, 59 `official` |
//! | `30–3E` | Unassigned. | Unassigned. | H pp. 55–59 `official` for register allocation; bus response unknown, §10 |
//! ```
//!
//! #### Sub, `$FF8000 + offset`
//!
//! ```text
//! | Offset | Read | Write | Evidence |
//! | `00` | Bit 9 green/Ready LED, bit 8 red/Access LED, bits 7–4 version, bit 0 RES0 (peripheral ready). | Upper sets LEDs. Lower bit 0 clear requests peripheral reset. | H pp. 20–22 `official`; K 819–830 and P LED guide `single-source` for LED latch |
//! | `02` | WP 15–8, zero 7–5, priority 4–3, MODE 2, DMNA 1, RET 0. | Word uses D7–0. Either byte address writes that low latch. Write bits 4–3, 2 and 0. | H pp. 22–25 `official`; K 752–790 `single-source` |
//! | `04` | CDC mode and address. | CDC window. | H pp. 25–28 `official` |
//! | `06` | CDC register data. | CDC window. | H pp. 25–28 `official` |
//! | `08` | CDC Sub host data. | CDC window. | H pp. 25–28 `official` |
//! | `0A` | CDC DMA address. | CDC window. | H pp. 25–28 `official` |
//! | `0C` | Shared stopwatch D11–0. A byte read returns the addressed byte of the current value. | Any write clears it: a word of any value or a byte to either address. The 384-clock divider keeps its phase. | H p. 28 `official`; K 882–915 `single-source` for `$FFFF`; `crates/top-core/src/mcd/gate.rs` for bytes, other values and phase (`consensus`) |
//! | `0E` | CFM in D15–8, CFS in D7–0. | Word uses D7–0 for CFS. Either byte address writes CFS. | H p. 28 `official`; K 1306–1322 `single-source` |
//! | `10–1E` | Command 0–7, stride 2. | Ignored. | H p. 29 `official` |
//! | `20–2E` | Status 0–7, stride 2. | Sub can write normal byte lanes or a word. | H p. 29 `official`; G `scd.c:1127–1139,1558–1571`, J `bus.rs:614–624` `consensus` |
//! | `30` | Timer reload in D7–0; D15–8 zero. | Word uses D7–0. A word write or a byte write to **either** address reloads with that byte and starts a new interval (§6). The odd address is not in K; its value is `consensus` and its phase follows the even byte (`crates/top-core/src/mcd/gate.rs`). | H p. 30 `official`; K 953–1018 `single-source` for the word and the even byte; G `scd.c:1082–1101`, J `bus.rs:626–629` for the odd address; U-0221 |
//! | `32` | IEN1–6 in bits 1–6; other bits read zero as documented. | Word or low byte writes enables. | H p. 30 `official`; M `ASIC.vhd:965–971`, J `bus.rs:631–645` `consensus` for write lanes |
//! | `34,36` | CD fader and CDD control. | CDD window. | H pp. 31–33 `official` |
//! | `38–40` | CDD status, stride 2. | CDD window. | H pp. 31–33 `official` |
//! | `42–4A` | CDD command, stride 2. | CDD window. | H pp. 31–33 `official` |
//! | `4C` | Font colours in D7–0. | Word uses D7–0. Either byte address writes colour latch. | H p. 34 `official`; K 191–240 `single-source` for word/even-byte case; G `scd.c:1120–1125`, J `bus.rs:675–678` `consensus` for odd byte |
//! | `4E` | Font input pattern. | Normal byte lanes or word. | H pp. 34–35 `official`; K 191–240 `single-source` |
//! | `50–56` | Four font outputs, stride 2. | Read-only. | H pp. 34–35 `official`; K 191–240 `single-source` |
//! | `58,5A,5C,5E,60,62,64,66` | Rotation/scaling ASIC registers (stamp control/map, image vertical cells/base/offset/horizontal size/vertical size, trace-vector base). | Graphics window. | H pp. 35–42 `official` |
//! | `68` | Subcode address status. | Subcode window. | H pp. 20–21, 51–52 `official`; A `io-internal.cpp:179–188` |
//! | `6A–FE` | Unassigned in documented gate-array map. | Unassigned. | H pp. 20–21 `official` for allocation; bus response unknown, §10 |
//! | `100–17E` | Subcode buffer window, stride 2. | Subcode window. | H pp. 20–21, 51–52 `official` |
//! | `180–1FE` | Subcode buffer mirror. | Subcode window. | G `scd.c:627–631`, A `io-internal.cpp:185–188`, M `ASIC.vhd:1231–1238` `consensus` |
//! ```
//!
//!
//!
//! # Behaviour and quirks
//!
//!
//! ### 3. Sub bus control, PRG-RAM and reset
//!
//! SRES is active low. With SRES at one, SBRQ=1 requests that Sub finish
//! its current access and stop driving its memory bus. SBRQ=0 releases the
//! request. With ordinary Sub code running, asserting reset also requests
//! the bus even if the write supplies SBRQ=0. Main reads the bus status in
//! bit 1 and waits for the grant before using PRG-RAM. The documented boards
//! route the gate array to Sub `/HALT` and `/RESET`. The observed handoff
//! need not follow a Motorola `/BR`/`/BG` exchange, and a write and status
//! read are distinct operations. (H pp. 1, 7–8, 56–57, S1 Sub CPU sheet
//! `official`; B `hw-measured`.)
//!
//! On Sony and Funai Model 2, a Sub held by the `STOP` instruction can keep
//! the Main grant bit clear with a bus request, a reset request, or both.
//! The same probe running an instruction loop grants. Ungranted Main
//! PRG reads in the STOP probe returned contention data. The report gives
//! `$14810300` for one longword probe on both units. This is a trace value
//! for that access sequence. Grant completion latency and which pins
//! qualify the status remain unknown. (B, reported data value <https://github.com/ekeeke/Genesis-Plus-GX/issues/520#issuecomment-1694118604>,
//! `hw-measured`; U-0023.)
//!
//! The PRG-RAM protected prefix is `WP × $200` bytes. WP=0 protects nothing
//! and WP=$FF protects `$000000–$01FDFF` inclusive. A Sub CPU write whose RAM
//! offset is below that boundary is discarded. Reads are allowed. The manual
//! assigns this protection to Sub writes, so a Main write after a grant is
//! outside that rule. K's Main-side check toggles the first program byte and
//! then compares the pre-toggle value with a different byte, so a pass does
//! not show that the addressed byte changed. Do not use that check as a
//! measurement of the bypass. CDC write-protection interaction belongs
//! to its own spec. (K 308–336 `single-source` for the Sub prefix; H pp. 14,
//! 24, 57 `official` for the unit, the address range, and Sub as the
//! protected writer.)
//!
//! ```text
//! | Reset path | Effect and preservation | Evidence |
//! | Cold gate-array initialization | Sub in reset with Main access to PRG bank zero. Word RAM starts in 2M with Main ownership (`RET=1, DMNA=0`). Timer reload and IRQ enables zero. Sega lists WP, CFM/CFS, commands/status, font input/colours and LED latches cleared at power-on. The stopwatch starts near the time Main starts. Its initial phase is unspecified. | H pp. 20–25, 30, 55–57 `official` for documented initial states; G `scd.c:1789–1856` for its cold and hard-reset model |
//! | Ordinary Main SRES reset/release | Sub starts from PRG-RAM vector words at `$000000–$000007` on CPU reset. A held SBRQ can keep it off the bus through release. P reports that omitting a second reset after program upload can fail, even with Sub held during upload. | H pp. 7–8, 56 `official`; A `mcd.cpp:147–153,215–218`, G `mem68k.c:710–745` `consensus` for vector path; P Mode 1 `hw-measured` for startup sequence |
//! | Main forced gate-array reset | Word write `$FF00` to `$A12002`, then byte writes `$03, $02, $00` to `$A12001` in order. Sega specifies this address/size sequence and says it initializes Sub-side functions, including refresh, timer, stopwatch and interrupt logic. The H-INT vector latch survives the diagnostic initialization sequence. | H pp. 56–57 `official`; P Mode 1 `single-source`; K 927–942 `single-source` for vector retention across its init routine |
//! | Sub peripheral reset (RES0) | Write zero to bit 0 of `$FF8001`. Official ready indication returns to one after approximately 100 ms (about 1,250,000 Sub clocks nominal). The exact reset fanout and readiness transition vary across reference models (§10). | H pp. 20–22 `official`; A `mcd.cpp:221–226`, G `scd.c:1858–1899`, J `bus.rs:554–569` `single-source` each; U-0220. **Implementation contract after M1e:** `crates/top-core/src/mcd/gate.rs`. The ready bit reads 1 immediately and G's fan-out applies, because no reference reproduces the 100 ms busy for a write of 0 and the BIOS fails under it. |
//! ```
//!
//! On the board K tested, a word read of the boot window at B+`$70` returns
//! `$FFFF` in the high word and the `$A12006` latch in the low word. The
//! same read survives the diagnostic reinitialization. K does not substitute
//! a boot ROM whose stored word at `$70` is other than `$FFFF`, so that read
//! does not separate a forced gate-array constant from ROM data. J returns a
//! constant high word. A resets a 32-bit latch to all ones and register
//! writes update only the low half. G and Pi store the latch into the
//! boot image and leave the high word as image data. Sega documents the
//! latch reset as all ones and says the CPU forms the vector from the high
//! half at `$70` and the latch at `$72`. Preserve the latch across the
//! diagnostic reinitialization tested in K. Byte writes are open.
//! Sik's LED guide identifies green Ready and red Access. Model 2 has the
//! physical Access lamp only in that guide. The latches are directed by Sub
//! software, with no automatic blink timer required by the interface.
//! (H p. 58 and pp. 20–22 `official` for the documented vector composition
//! and the all-ones latch reset; K 819–830, 927–942 `single-source` for the
//! observed read and the LED byte latch; P LED guide `single-source` for
//! Model 2 lamp fitment;
//! U-0222.)
//!
//!
//! ### 5. Communication
//!
//! Both CPUs can read both flag bytes and all sixteen mailbox words. Only
//! Main writes CFM and commands, only Sub writes CFS and status. Writing a
//! non-owned mailbox word does nothing. A same-cycle read racing a flag
//! write can see the old data while the writer succeeds. Sega extends its
//! warning to command/status traffic in the technical bulletin's software
//! precautions. Neither text specifies a setup/hold interval or which data
//! bits can cross during a write. Treat two successive word cycles of a
//! longword as separately visible. Use the pre-instant sample rule of
//! ADR-0002 §3.2 for exact coincident model events, with any verified
//! port latency represented explicitly. The model rule is a project
//! ordering choice. (H pp. 28–29, 59 and Sega
//! Technical Bulletins, Software Supplement §1 <https://segaretro.org/images/2/2e/Sega-CD_Technical_Bulletins.pdf>
//! `official`; K 1306–1322 `single-source` for flag lanes; D “Main/Sub
//! gateway” `single-source` software-failure report from the
//! full-throttle-32xcd bring-up, not a console capture. The official write
//! columns already make a non-owned mailbox write a non-target. §10 and
//! U-0224 for the
//! stale-read window.)
//!
//!
//! ### 6. Timer, stopwatch and interrupts
//!
//! The timer register reads back the programmed 8-bit value `n`. Zero
//! stops new timer requests. For nonzero `n`, the IRQ3 event repeats every
//! `(n + 1) × 384` Sub clocks, or `(n + 1) × 1536` CD edges. One count is
//! 30.72 µs. The period ranges from 61.44 µs (`n=1`) to 7.86432 ms
//! (`n=$FF`, 98,304 Sub clocks). The write restarts the interval even
//! if the programmed byte is unchanged. Use the write effect to anchor
//! the interval model. The exact write-to-first-IRQ pipeline delay beyond
//! the interval and collision with an already pending IRQ3 require
//! capture. (H pp. 30, 55 `official` for the recurring formula and readback;
//! K 953–1018 `single-source` for timing tolerance, zero and phase restart;
//! G `scd.c:1082–1101,1959–1979`, `scd.h:67`; §10.)
//!
//! The stopwatch is one advancing 12-bit counter, visible from both CPUs.
//! It advances every 384 Sub clocks (1,536 CD edges, 30.72 µs) and wraps
//! `$FFF → $000` after a nominal 125.82912 ms for a full revolution.
//! A Sub word write clears it independent of the value. The manual specifies
//! word access and the hardware test verifies clearing on `$FFFF`. Main
//! has read access. The write-to-clear phase relative to the next increment
//! and arbitrary byte accesses are open. (H pp. 28, 58 `official`;
//! K 882–915 `single-source`; §10.)
//!
//! Sub's gate-array enables are in `$FF8032`, with bit `n` enabling
//! level `n`. The CPU's own SR interrupt mask is a separate stage. For
//! concurrent enabled pending sources, select the highest level, then
//! autovector on the Sub IACK (vector number `24 + n`, byte address
//! `4 × (24 + n)`). Acknowledge that level alone in the arbiter, using
//! the individual source's acknowledgement rule. The pending state
//! of another level stays with its source. The 68000's receiving rule is
//! ADR-0002 and the
//! 68000 spec (`m68000.md`). (H p. 30 `official` for enables;
//! G `scd.c:1104–1117,2363–2382`, M `ASIC.vhd:2431–2464` for
//! the priority/acknowledge model, with an A divergence in §10; L `int{1,2,3}_ack.PNG` `hw-measured` for
//! the captured acknowledge sequences, §7 for what the traces resolve.)
//!
//! ```text
//! | Level | Source | Enable | Evidence |
//! | 1 | Rotation/scaling completion in 2M | `$02` | H pp. 15, 30 `official` |
//! | 2 | Main software request | `$04` | H pp. 30, 56 `official`; K 819–865, 1030–1226 `single-source` |
//! | 3 | Timer expiry | `$08` | H p. 30 `official`; K 970–1018 `single-source` |
//! | 4 | CDD status receive event | `$10` | H pp. 15, 30–33 `official` |
//! | 5 | CDC decoder interrupt | `$20` | H pp. 15, 30 `official` |
//! | 6 | Subcode buffer completion | `$40` | H pp. 15, 30, 51–52 `official` |
//! ```
//!
//! For INT2, Main upper-byte bit 0 of `$A12000` (word bit 8) requests
//! an interrupt by writing one with IEN2 enabled. Writing zero has no
//! effect. The corresponding read bit is IFL2, set while the accepted
//! request awaits acknowledgement, and read bit 7 of the upper byte
//! (word bit 15) mirrors IEN2 even while no request is pending. The hardware
//! test observes coalescing: three closely spaced writes yield two
//! handler entries, while polling for IFL2 clear before every request
//! can deliver all writes. This supports one pending request latch, with
//! clear on Sub's acknowledge rather than handler return. Sega does
//! not require `VBlank` to generate this source. The latency still needs
//! a trace with Main write, Sub IPL and Sub IACK in the same capture.
//! (H pp. 30, 56 `official`; K 819–865, 1168–1226 `single-source`;
//! M `ASIC.vhd:523–552` and G `mem68k.c:684–707` `consensus` for
//! setting a pending flag only while enabled; U-0023.)
//!
//! For the other gate-array sources, keep per-level pending state at the
//! source boundary. Sega reserved IRQ5 for the CD BIOS on licensed software, even though the underlying CDC interrupt remains wired to Sub. A timer request made during an already pending interval
//! does not require a queue in G or M. G and J drop pending graphics IRQ1
//! when its enable is cleared. The detailed mask/clear rules for peripheral
//! lines are owned by the corresponding device specs. Priority, exact
//! timing of mask changes, and shutdown of already pending requests are
//! separate test cases. (Sega-CD Technical Bulletin #19 <https://drive.google.com/file/d/1nzKX16RJTaEPKoClNX7lqoMI_teiK6sS/view> `official` for BIOS usage; G `scd.c:1104–1117,1959–1979`, J `bus.rs:631–645`,
//! M `ASIC.vhd:1241–1282` for the stated emulator behaviours;
//! §10 for unresolved hardware cases.)
//!
//!
//! ### 7. Arbitration on the ADR-0002 timeline
//!
//! Word RAM in 2M has exclusive CPU ownership. A Main/Sub access pair
//! cannot be granted simultaneously to that store in 2M. The blocked
//! Sub write in §4 has a potential ownership wait with no finite duration
//! until Main acts. In 1M both sides can use their distinct banks
//! concurrently while their mapping is stable. The architecture still
//! allows local contention with refresh and CD-side devices. PRG-RAM in
//! Main ownership is exposed through the selected Main bank window.
//! When Sub owns it, Sega's bus diagram permits refresh or DMA to use
//! it when Sub is not accessing it. Sega likewise depicts refresh and
//! other CD-side users sharing Word RAM. (H pp. 5–8, 23–25, 53 `official`;
//! K 456–465 `single-source` for Sub's ownership wait/release.)
//!
//! ```text
//! | Datum | What the evidence establishes | Confidence and source |
//! | Sub base 68000 asynchronous cycle | Four Sub clocks, or 16 CD edges (320 ns), is the zero-wait CPU cycle. This is a base CPU transaction duration, before any target wait. | `official`, 68000 spec §6 (`m68000.md`) and S1/S2 clock data |
//! | Main base 68000 asynchronous cycle | Four Main clocks, or 84 MD ticks, is the analogous zero-wait CPU cycle. Keep it on Main's grid. | `official`, 68000 spec §6 (`m68000.md`) and ADR-0002 §2.2 |
//! | 2M Word RAM during graphics activity | Sega's printed p. 53 budget includes refresh at three clocks per 192-clock term and a three-clock cost per DMA access in that graphics budget. This is a graphics budget and does not give the grant policy or the CPU's wait for any arbitrary access. | `official`, H p. 53; U-0024 for the real interval and phase |
//! | Sub access with Word RAM busy | In the archived `wr_sub_read_when_busy.PNG`, one read waits from trigger 0 until about 230 capture samples for `/DTACK`, while the following short strobe spans about 16 samples. The archive image does not identify the capture sample rate or board. `pr_refresh_when_ga.PNG` and `wr_refresh_when_wordram.PNG` also show refresh overlapping activity on a different resource. | `hw-measured`, L for the observed signal ordering and sample counts. Conversion to an exact wait in CD edges is `unknown`, U-0023, U-0024. |
//! | 2M transfer and 1M swap | Both ports can poll ownership/status to observe the stable results in §4. The docs describe transfer in progress, and K checks stable states and a released write. They do not time the individual ports or a concurrent in-flight access. | `official`, H pp. 23–25, 57; `hw-measured`, K 456–465, 574–750; edge delays `unknown`, U-0021 |
//! | Bus-request and interrupt bridge | No numeric cross-domain latency follows from the documented CPU frequency or polling diagnostics. | `unknown`, H p. 56, B, K 819–865, L `int2_ack.PNG`; U-0023 |
//! ```
//!
//! For the implementation, use ADR-0002 §§3–6 to represent Main/Sub
//! register writes, RAM requests and handovers as separate timestamped
//! actions, with per-resource frontiers for the gate latches, PRG-RAM,
//! and the physical Word RAM banks. Retain a blocked cycle's address,
//! lanes and data until it can be granted or a defined reset event aborts
//! it. Represent ownership transfer and bank selection as state changes.
//! At an exact coincidence, in-flight samples see the prior state and
//! new cycles see the resulting state. A known foreign-domain release
//! allows the next eligible cycle start at or after it on the requester's
//! own clock grid. An input sample must be strictly after the release in
//! the ADR model. Keep arbiter ties, sampled grant and target effect edges
//! explicit. This is the scheduler contract, with physical timing
//! still tracked in U-0059,
//! U-0120, and
//! U-0123.
//!
//! Main VDP DMA has an additional Word RAM source-path quirk. Sega's
//! VDP DMA precautions describe special transfer handling and ares models
//! one word of response delay. Keep a Word RAM source latch in the
//! Main-bus integration model when DMA requires it, with ownership checked
//! on the source access. The first-word provenance, final latch state
//! and whether the same rule holds in every combination are open.
//! (H p. 61 `official` for the documented DMA precautions; A
//! `bus-external.cpp:38–45` `single-source` for that latch implementation;
//! U-0021
//! and known bugs CD-018/019.)
//!
//!
//! ### 8. Font conversion and persistent RAM
//!
//! Font colour latch D3–0 is the colour selected by a zero source bit;
//! D7–4 is selected by a one bit. On each read of `$FF8050 + 2k`
//! (`k=0..3`), expand four source bits starting at
//! `15 − 4k` in descending order into the four output nibbles, most
//! significant nibble first. The input stays intact across reads. The
//! output reflects the current colours and input bits. For example,
//! colour `$F5` and source `$A5A5` give `$F5F5, $5F5F, $F5F5, $5F5F`.
//! (H pp. 34–35 `official`; K 191–240 `single-source`.)
//!
//! Internal backup RAM is a battery-backed 8 KiB store. In the Sub window,
//! the low lane reads or writes index `(address mod $4000) div 2`;
//! even-byte writes leave the store intact. The main gate-array register
//! block has no direct BRAM aperture. Reset preserves a supplied
//! persistent image. Keep storage bytes distinct from any software
//! filesystem format. K excludes the upper read lane from its required results. G fills it
//! with ones and J fills it with zeroes. Exact readback is open. (H p. 15 and S1 block diagram
//! `official`; K 1278–1304 `single-source` for capacity, writes and aliases;
//! G `scd.c:399–425,1751–1759`, J `bus.rs:721–729,767–775`;
//! U-0223.)
//!
//! The optional backup cartridge uses the Main cartridge-side decode
//! when the CD is booting. At the canonical addresses below, only the low
//! lane participates. `ID=0..6` denotes `8192 × 2^ID` bytes. The cartridge
//! data repeats by capacity in the byte index. Internal BRAM and cartridge
//! RAM are separate persistent stores. (K 89–149 `single-source` for the
//! capacity convention, canonical addresses and write protection; G
//! `cd_cart.c:42–174,179–220`, J `bus.rs:223–280` for range details.)
//!
//! ```text
//! | Main address | Operation | Evidence |
//! | `$400001` | Read capacity ID. K accepts IDs 0–6. | K 89–106 `single-source` |
//! | `$600001`, onward on odd addresses | Read cartridge byte, or write it with write-enable set. Index is `floor((address − $600000)/2) mod capacity`. A word store uses its lower byte. | K 104–149 `single-source` |
//! | `$700001` | Write bit 0 set to enable cartridge writes. Clear it to protect. Reads of the control are modelled by both G and J. | K 104–118 `single-source`; G `cd_cart.c:100–174`, J `bus.rs:247–249` |
//! | Surrounding decode | Both G and J map data through `$6FFFFF` and protection through `$7FFFFF`. G mirrors the ID through `$5FFFFF`; J only through `$4FFFFF`. Unused lanes, absent-cart value and power-on protection are unresolved. | G `cd_cart.c:44–174,195–245`, J `bus.rs:223–280` `single-source` each for disputed behaviour |
//! ```
//!
//!
//! ### 9. Main's CD view in a 32X CD composition
//!
//! In the documented operating arrangement, Main operates the CD gate
//! array over its MD-side ports. In a disc boot the CD BIOS drives
//! startup. A Mode 1 cartridge can start on the 32X side and use CD for
//! data or audio. Sub has its local gate-array/memory map. It cannot
//! address the 32X directly. The desk's demonstrated software path is
//! Sub writes Word RAM, Main takes ownership or receives a bank, Main
//! reads that bank and writes the 32X FIFO at `$A15112`, and the SH-2
//! side consumes via 32X DMA. Each step has its own bus transaction and
//! the Main broker can be delayed by MD-side bus contention. CPU code
//! should see the normal CD register semantics when the MD/CD select
//! is active. (D “32X CD (CD32X) combo notes”, `single-source` for
//! the documented software path and interface composition;
//! Sega MAR-32, CD-ROM boot and DMA sections <https://manualzz.com/doc/1887991/sega-32x-hardware-manual>,
//! `official` for the CD boot and 32X DMA interface.)
//!
//! - 32X Word RAM-to-VRAM **capture DMA** has an invalid fetch timing and
//!   can produce undefined data when used with CD. This is the path
//!   covered by Sega's 32X bulletin. The MD VDP Word RAM source path in §7
//!   has its own behaviour. (Sega 32X Technical Bulletin #13 <https://drive.google.com/file/d/1z8JABipS0ibNQlEle68WB0sg6emqkavF/view>,
//!   `official`.)
//! - The CD boot ROM can access the backup cartridge with RV=1. At RV=0
//!   the ROM routine cannot access it. Sega also requires RV=1 before
//!   returning to the CD Control Panel, including with ADEN=1. Other
//!   active-32X aperture priorities and combined timing remain open.
//!   (Sega 32X Technical Bulletin #33 <https://drive.google.com/file/d/1QCZoLXwDU6gc0bS8I5OptI2UOu_ceLux/view>,
//!   `official`; U-0058.)
//!
//!
//! ## 10. Divergences and open questions
//!
//! archived project notes question 1593 found no desk waveform with board and
//! timebase identified for BUSREQ, 1M swap, blocked 2M DTACK, simultaneous
//! COMM or IRQ/refresh latency. Its findings corroborate the limits of the
//! functional tests in B and the 2M graphics contention probe <https://github.com/ekeeke/Genesis-Plus-GX/issues/461#issuecomment-1268231406>.
//!
//! ```text
//! | Question | Reference behaviour | Resolution / confidence |
//! | 1M side assignment | H p. 24 has ambiguous/corrupt scan text for the polarity. H p. 57 gives Main bank = RET, verified by K's data comparison. | Use Main bank = RET (`hw-measured`, K 383–442). |
//! | Word RAM read while unavailable | G stalls Sub reads and writes, and uses open bus for non-owner Main reads. M holds Sub 2M access until ownership. A returns saved bus data for Sub reads and waits on writes. J uses a blocked-access flag for reads with data already sampled and defers writes. Main non-owner reads return zero in J. | K establishes the Sub write stall/release. Exact read sampling and idle bus drive are `unknown`. G `scd.c:76–112`, `mem68k.c:855–885`; M `ASIC.vhd:1746–1766,1893–1913`; A `bus-internal.cpp:6–16,58–63`; J `wordram.rs:245–329`; U-0021. |
//! | 1M transition edge and latent state | J delays the Sub control write until its next instruction to avoid a race. G changes decode within the register handler and clears 1M DMNA on a MODE/RET modification. A and M clear 1M request on a RET change. Several unusual mode-crossing checks are commented out in K. | Stable assertions in K 695–750 are `single-source`. Exact transition and readback with pending or racing access are `unknown`. J `bus.rs:783–819`; G `scd.c:844–984`; A `io-internal.cpp:206–214`; M `ASIC.vhd:336–375`; U-0021. |
//! | PM=`11` | H prohibits it. A drops the write. G keeps the previous packed byte. J treats it as an ordinary nibble write. | `unknown` on hardware. A `bus-internal.cpp:71–89`, G `gfx.c:370`, J `wordram.rs:361–365`; U-0021. |
//! | BUSREQ status and disabled PRG reads | B observes grant refusal in STOP and board-specific contention data in that sequence. G tracks STOP, gives bus data on denied reads and ignores denied writes, and sets the grant bit when reset is written unless Sub is in STOP. A forces the request while reset is asserted. J stores SRES and SBRQ independently and reads PRG data regardless of grant. Pi `memory.c:186–188` does not force the grant bit. K has an optional check for BIOS appearing in ungranted PRG slices, without a published pass for that configuration. | The reset-forces-request claim follows B, not J or PicoDrive. K's optional code is a lead. Grant latency and full read driver decode are `unknown`. B `hw-measured`; G `mem68k.c:710–805`; A `io-external.cpp:103`, `bus-external.cpp:11–15,55–59`; J `bus.rs:161–205,370–376`; K 1325–1359; U-0023. |
//! | Timer phase and stopwatch | G restarts timer interval at write and clears stopwatch without restarting its divider. J loads timer against its running divider and writes stopwatch data into the counter. A clears stopwatch immediately and clocks the timer with the shared divider. M uses a deferred stopwatch clear and a shared divider whose programmed count differs from 384. | K `hw-measured` favours timer phase restart on a word or even-byte write, and stopwatch clearing on `$FFFF`. The manual says a write resets the stopwatch. Other word values, stopwatch byte lanes, and the timer's odd address stayed open until `crates/top-core/src/mcd/gate.rs` adopted the reference behaviour after the F8 trace (2026-12-10). G `scd.c:1429–1470`; J `bus.rs:139–159,604–607,626–629`; A `mcd.cpp:161–169`, `timer.cpp:1–12`, `io-internal.cpp:240–241`; M `ASIC.vhd:1241–1269`; U-0221. |
//! | IRQ races and masks | A dispatch scans levels in ascending order and latches requests only when enabled. M encodes the highest pending enabled source, clears timer pending when masked, and latches CDC on its pin edge. G sets IRQ2 on a one write while enabled, J stores the Main request bit directly, including zero. | K verifies the normal INT2 protocol. Mask-write visibility, clear versus simultaneous new request, and all-priority IACK boundary cases need capture. A `irq.cpp:1–12`, `mcd.cpp:120–145`; M `ASIC.vhd:1241–1282,2431–2464`; G `mem68k.c:684–707`; J `bus.rs:353–367`; U-0023. |
//! | Peripheral readiness and soft resets | H specifies an approximate 100 ms RES0 busy indication. G, J and A return ready immediately in their register paths. B models a 100 ms busy window, but starts it on a write of **1** (`segacd.c:799–804`), so a write of 0 also reads ready at once in B. The M1e trace shows the retail BIOS failing under a 100 ms busy after its write of 0 (`crates/top-core/src/mcd/gate.rs` §4.1). G clears several CD-side registers while preserving mailboxes. J and A primarily reset the drive on a Sub RES0 write. K's Main-side reinit leaves H-INT vector intact. | H `official` for documented RES0 interval. Exact fanout and retention across reset types is missing. G `scd.c:590–595,1858–1899`; J `bus.rs:427–435,554–569`; A `io-internal.cpp:4–11,196–204`, `mcd.cpp:194–226`; K 927–942 `single-source`. |
//! | H-INT vector byte writes | J duplicates the byte into both halves, A and M use individual lane updates. | Word path is established, byte result is `unknown`. J `bus.rs:392–396`; A `io-external.cpp:127–130`; M `ASIC.vhd:561–567`; K 927–942 word only. |
//! | Font colour high-lane write | M requires the low strobe, G handles either byte, and K's even-address byte test succeeds. | Adopt the K case (`hw-measured`); M `ASIC.vhd:1020–1024`, G `scd.c:1120–1125`, K 231–236. |
//! | Sub aliases, ignored bits and idle bus | G/J repeat the low-20-bit map and the `$200` subregister block. A repeats IO but uses canonical Sub memory windows. M mirrors low 20 bits and uses a narrower register select. K's internal BRAM high-byte check is disabled and notes a possible Model 1 difference. | K proves the BRAM 16 KiB CPU span alias within `$FE0000–$FEFFFF`. Remaining reserved reads, high byte and board-specific aliases need capture. Sources in §§1–2 and K 1278–1304. |
//! | Simultaneous mailbox activity | H allows stale read data with a successful overlapping write. There is no published simultaneous command/status or different-lane trace in the inspected sources. | `unknown` width and duration of stale observations. H pp. 28–29, Sega Software Supplement §1, U-0120. |
//! ```
//!
//!
//! ### 4.1 Peripheral reset (RES0) and its ready bit (adopted after M1e)
//!
//! The M1e trace shows all three
//! regional BIOSes writing `$00` to `$FF8001` and then polling bit 0. Today's
//! core holds the bit at 0 for 5,000,000 CD edges (the manual's ~100 ms).
//! The BIOS never got a 1 in time and repeated the reset. The references
//! agree on what the BIOS sees:
//!
//! ```text
//! | Item | Contract (both non-strict profiles) | Evidence |
//! | Trigger | A Sub write that drives the low lane of `$FF8000` with bit 0 = 0 (byte write to `$FF8001`, or a word write). A write with bit 0 = 1 has no reset effect. | G `scd.c:833–841,1185–1196`, A `io-internal.cpp:196–199`, `consensus`. B starts its timer on a write of **1** (`segacd.c:799–804`), divergent. |
//! | Ready readback | Bit 0 of `$FF8001` reads **1** at every read, including the first read after a RES0 write. Bits 7–4 (version) read 0. | G `scd.c:590–595` ("always return 1") and `:1879`; A `io-internal.cpp:4–7`; `consensus`. B reads 1 except within 5,000,000 CD clocks after writing bit 0 = 1 (`segacd.c:19–20,703–708`). A BIOS RES0 write (`$00`) never opens B's window, so B also returns 1 to this BIOS. The manual's ~100 ms busy (H pp. 20–22, `official`) is not reproduced by any reference for a write of 0. |
//! | Reset fan-out | At the write's effect, reset: CDC mode/address register (`$FF8004` → 0); stopwatch (→ 0, restart its divider); timer reload and expiry (stopped); IRQ mask `$FF8032` (→ 0) and every pending Sub interrupt request; CDD control `$FF8036` (→ `$0100`: HOCK, DRS, DTS clear, D/M = 1); CDD status nibbles RS0–RS8 → 0 and RS9 → `$F`; CDD command nibbles → `$F`; CDC host data and DMA address readback → `$FFFF`; the CDD (drive state per §7, fader to full scale), the CDC (as its RESET register), the stamp ASIC (idle, registers cleared) and the PCM (`crates/top-core/src/mcd/pcm.rs` C4); the font and graphics registers `$FF804C–$FF8066` (→ 0); the subcode buffer and address. | G `scd.c:1858–1900` (`scd_reset(0)`), `single-source`. A resets only the drive (`mcd.cpp:221–226`). U-0220 |
//! | Kept | LED latch, memory mode `$FF8002` (WP, bank, MODE, DMNA, RET), communication flags and all sixteen mailbox words, PRG-RAM, Word RAM, BRAM, wave RAM (except through the PCM reset above), the H-INT vector latch, the Main-visible IFL2 bit, and the Sub CPU itself. | G clears none of these on RES0 (comment cites msu-md-sample for the mailboxes), `single-source`. |
//! | Main-visible IFL2 | Not cleared by RES0. A RES0 clears the Sub's pending level-2 request but leaves IFL2 at `$A12000` bit 8 as it was. Only a later level-2 IACK clears it. Keep the two as separate bits. | G keeps IFL2 in `regs[0].byte.h` (`scd_68k_irq_ack`, `scd.c:2363–2383`) apart from `scd.pending`, `single-source`. |
//! ```
//!
//! **Strict mode** keeps its existing RES0 stop (`Unknown::ResetFanout`,
//! U-0220) at the write. The ready-bit read is not a separate stop.
//!
//!
//! ### 4.2 Main Sub-control writes in strict mode (U-0023 boundary)
//!
//! The strict trace stops at field 4–5 on the BIOS's `bset` of SBRQ at
//! `$A12001`. At that point the Sub is held in reset and has run no
//! instruction. Strict currently stops on **any** change of the raw SRES or
//! SBRQ latch (`gate.rs::control_edge`). The references agree on the
//! observable result of this write:
//!
//! - **Power-on SBRQ is 1.** G powers on with `$A12000` low byte `$02`
//!   (`scd.c:1805–1807`), B with `busreq = 1` (`segacd.c:1679–1680`),
//!   `consensus`. Today's `Gate::POWER` has `requested = false`, which
//!   turns the BIOS's no-op `bset` into a "change".
//! - **While SRES = 0 the Sub does not run, and Main has the PRG bus.** The
//!   grant bit reads 1 whatever SBRQ is written. G forces the status to
//!   `$02` on any write with bit 0 = 0 (`mem68k.c:738–744`, comment
//!   "verified on real hardware"). A Sub in STOP keeps the grant bit at 0
//!   (`mem68k.c:746–750`). B grants access while `reset` is
//!   asserted (`can_main_access_prog`, `segacd.c:1089`). GA §3 (B
//!   `hw-measured`) also says asserting reset requests the bus.
//! - **Both apply the write at its effect.** Neither models a grant
//!   latency (G `mem68k.c:710–752`, B `segacd.c:1394–1410`).
//!
//! Contract for strict mode:
//!
//! 1. Compare **effective** state, not raw latches. Effective request =
//!    `SBRQ || !SRES`. Effective run = `SRES && !SBRQ`.
//! 2. No stop when the effective state does not change. This covers the
//!    BIOS's SBRQ write while SRES = 0 and repeated identical writes.
//! 3. No stop for a transition **into** "held" from "held" (SBRQ toggled
//!    while SRES = 0) or for **release** from held to run. Release timing is
//!    already exact: `exit_reset` and the Sub's next-edge sampling (5a,
//!    `sub_samples_a_coincident_sres_release_on_its_next_edge`).
//! 4. **Keep the stop** (U-0023) when a write asks a **running** Sub for its
//!    bus or asserts SRES on it. Then the grant depends on the Sub's
//!    in-flight cycle and on STOP (B's STOP refusal is `hw-measured`, GA
//!    §3), and no reference models that latency.
//! 5. INT2: a Main request with IEN2 set takes effect at the write, as G
//!    (`mem68k.c:684–707`) and B (`segacd.c:1396–1405`) do. The Sub samples
//!    the level through its IPL receiver. Strict stops only when the
//!    request coincides with a level-2 IACK (`SimultaneousWrite`, U-0124).
//!    Otherwise the BIOS's per-frame INT2 would stop strict at the next
//!    field.
//!
//! Non-strict behaviour does not change. It already applies these writes at
//! their effect.
//!
//!
//! ### 4.3 CFM/CFS handshake
//!
//! The M1e stall shows Main writing CFM `$05` and polling CFS bit 6. These
//! flags are plain software latches. The existing contract (GA §§2, 5)
//! holds, with one lane correction for Main word writes:
//!
//! ```text
//! | Access | Effect | Evidence |
//! | Main byte write to `$A1200E` **or** `$A1200F` | Writes CFM with the data byte. CFS is unaffected. | G `mem68k.c:929–934`, GA §2 (K `single-source`), `consensus` |
//! | Main **word** write to `$A1200E` | Writes CFM with **D7–0**. D15–8 are ignored. CFS is unaffected. | G `mem68k.c:1280–1286`, `single-source`. G's comment names a retail title (Mortal Kombat) that depends on it. **Amends** GA §2, which says D15–8 on the strength of K's lane expectations (`single-source`). H is `official` only for ownership. Per CLEAN-ROOM, the reference wins. A word-write probe goes on the hardware queue under U-0224. Not on the M1 boot path: the BIOS uses byte writes. Probe: word `$12AB` → CFM `$AB`; byte writes unchanged. |
//! | Sub byte write to `$FF800E` **or** `$FF800F`, or a word write | Writes CFS (D7–0 of a word). CFM is unaffected. | G `scd.c:1074–1079,1440–1446` |
//! | Either CPU reads | `$xx0E` = CFM, `$xx0F` = CFS. No side effect. | G `mem68k.c:390–396`, GA §2 |
//! | Reset | RES0 keeps both (§4.1). Power-on clears both. | G `scd.c:1858–1865`, H pp. 20–25 |
//! ```
//!
//! Main waits for CFS bit 6, which the Sub BIOS sets after its own
//! initialization completes. In M1e the Sub never reaches that point
//! (§13), so the bit stays 0. The flag logic itself is not the fault.
//! In the M1e diagnostic, on the first INT2 the Sub accepts, its
//! level-2 handler (entered at Sub `$0005F2` through the PRG-RAM vector)
//! runs back into initialization within about 600 Sub clocks, so CFS
//! bit 6 is never set; the trace's `$0003D4–$0003DA` is the Sub's idle
//! loop when INT2 arrives, not a RES0 wait.
//!
//!
//! ## 14. Timer and stopwatch byte access (adopted after F8)
//!
//! The F8 re-run (implementation prior discussion, appended to the
//! M1e report) boots the USA BIOS to
//! the logo music, control panel and memory manager. The Europe and Japan
//! images stop at fields 83 and 80, in non-strict mode, on a Sub **byte
//! write to odd `$FF8031`**. Today's `gate.rs` stops on any timer write
//! without the upper strobe (`Unknown::TimerPhase`, U-0221). The written
//! value was not captured and is not needed: the rule below is
//! value-independent.
//!
//! ### 14.1 Timer `$FF8030`/`$FF8031` (Sub only)
//!
//! ```text
//! | Access | Contract | Evidence |
//! | Word write | Reload = D7–0. A nonzero reload *N* schedules IRQ3 (if IEN3) at the write's effect + (*N*+1) × 384 Sub clocks (1,536 CD edges each), then every (*N*+1) × 384. Zero stops the timer. This is today's code. | H p. 30 `official`; K 953–1018 `hw-measured` for restart at the write |
//! | Byte write to even `$FF8030` | Same, with reload = the written byte. Today's code. | K 953–1018 `hw-measured` |
//! | Byte write to **odd `$FF8031`** | **Same as the even byte**: reload = the written byte, interval restarts at the write, zero stops. | Value: G `scd.c:1082–1101` (cases `$30` and `$31` together, comment "verified on real hardware … mcd-verificator"); B `segacd.c:1040–1058` (timer writes treated word-wide), `:945–950`; A `io-internal.cpp:260–264` (low byte, any lane); J and M per GA §10. All five store the byte: `consensus`. Phase: G restarts at the write, which matches K's measured even-byte behaviour. B, A, J and M clock on a shared divider. Non-strict adopts G, the reference. |
//! | Read (word or odd byte) | Reload in D7–0. D15–8 read 0, and an even-byte read returns 0. | G register copy (`scd_read_word`/`scd_read_byte` default paths, `scd.c:630–643`), `single-source` for D15–8 = 0. A returns the reload in D7–0 (`io-internal.cpp:69–72`), `consensus`, but leaves D15–8 unmapped. Today's code returns 0 there. |
//! ```
//!
//! **Strict mode** keeps `Unknown::TimerPhase` (U-0221) on an odd-byte
//! timer write only. Its value is consensus, but its interval phase rests on
//! one reference plus the measured even byte. Word and even-byte writes
//! never stop.
//!
//! ### 14.2 Stopwatch `$FF800C` (Sub) and `$A1200C` (Main)
//!
//! ```text
//! | Access | Contract | Evidence |
//! | Sub word write, any value | Clears the 12-bit count. The 384-clock divider keeps its phase, so the next increment lands on the old divider boundary, not 1,536 CD edges after the write. | Clear on any value: G `scd.c:1429–1437`, B `segacd.c:924–929`, A `io-internal.cpp:240–242`, `consensus`, with K `hw-measured` for `$FFFF`. J loads the data instead (divergent). Phase kept: G (re-syncs its divider, no restart), B (`timers_run` first, `segacd.c:549–557`), A (shared timer clock), M (clear deferred to the divider edge), `consensus`. **Changes today's code**, which restarts the divider at the clear (`stopwatch_origin = edge`). |
//! | Sub byte write to `$FF800C` or `$FF800D` | Same as a word write (clear, phase kept). | G treats `$08–$0D` as word-only and routes byte writes to the word handler (`scd.c:1144–1149`); B treats stopwatch writes word-wide (`segacd.c:1051`); A clears on any write (`io-internal.cpp:240–242`). `consensus` |
//! | Read, word (either CPU) | Current count in D11–0, D15–12 = 0. Today's code. | GA §2 |
//! | Read, byte (either CPU) | The addressed byte of the current word: `$xx0C` = D15–8 (bits 11–8), `$xx0D` = D7–0. | B `segacd.c:778–782` (byte = half of the current word), A (per-word read, then lane), `consensus`. G's byte path returns a register copy refreshed only at frame end (`scd.c:630–643`, word path `:683–688`), which is an artifact of its frame-sync model. Not adopted. |
//! | Main write `$A1200C/D` | Ignored (unchanged). | GA §2 |
//! ```
//!
//! Stopwatch byte reads and writes no longer stop in either profile.
//! Timer and stopwatch keep one shared 1,536-CD-edge divider phase for the
//! stopwatch. The timer's own interval is anchored at its write (14.1).
//!
//! ### 14.3 What the diagnostic build shows
//!
//! A throwaway diagnostic build (never committed, now deleted) applied only
//! 14.1's odd-byte rule and 14.2's byte and phase rules on top of the reference 656
//! head (`81978bb9`). It ran the Europe (`f891e0ea…`) and Japan (`4846f448…`)
//! images non-strict, 1,800 fields each, with START, DOWN and A pressed
//! after field 1,200:
//!
//! - **Both complete 1,800 fields with no stop.**
//! - **Europe** shows the intro over Earth/Moon (`© 1993 SEGA Ver. 1.00`) with
//!   "Press RESET to open the CD tray". **Japan** shows the cloud intro
//!   (`© SEGA 1991 Ver1.00`) with its "press the start button" prompt.
//! - After the pad sequence **both open the memory manager**: built-in
//!   memory "please format", cartridge memory "not present".
//! - Logo music was not separately checked.
//! - Both BIOSes wrote their 8,192-byte BRAM file before any format was
//!   requested.
//!
//! One application defect also showed: with a fresh data root and no
//! `Saves` folder, Europe's stock `--headless-mega-cd … --region europe`
//! run failed on the BRAM write-back (`…/Saves/mega-cd-europe.brm: No such
//! file or directory`). The session or app must create the saves folder
//! before the first BRAM write, as it does for cartridge saves. This is
//! not a hardware behaviour. It goes to the implementer as change T5.
//!
//! ### 14.4 Change list for the implementation PR (F8 follow-up)
//!
//! Implementing agent must differ from this research agent.
//!
//! ```text
//! | # | Change | File(s) | Test |
//! | T1 | Timer odd byte (§14.1): a byte write to `$FF8031` reloads exactly like `$FF8030`. Strict keeps `TimerPhase` for the odd byte only. | `crates/top-core/src/mcd/gate.rs` (`(Port::Sub, 0x30)`) | Odd-byte write of *N* = 3: IRQ3 pending at effect + 4 × 1,536 CD edges, then periodically. Odd-byte 0 stops. Strict: odd-byte write stops before effect and replays from the cut. Even/word unchanged. |
//! | T2 | Stopwatch clear keeps divider phase (§14.2): on any Sub write, set the origin to the last divider boundary at or before the write instead of the write edge. | `gate.rs` (`(_, 0x0c)`) | Clear 600 CD edges after a boundary: the count reads 1 at the next boundary (936 edges later), not 1,536 after the clear. Word `$0000`, `$1234` and `$FFFF` all clear. |
//! | T3 | Stopwatch byte access (§14.2): byte reads return the addressed byte of the current count on both ports. Byte writes to either Sub address clear. Remove the non-word `TimerPhase` stop. | `gate.rs` | Byte reads of `$A1200C/D` and `$FF800C/D` match the word read's halves at the same edge. A Sub byte write to `$FF800D` clears. Main byte writes are ignored. |
//! | T4 | Profile strings `-v3` for both profiles (§9), identity/epoch bump, old states refused. | `bios.rs`, `mod.rs`, identity tests | Old `-v2` state refused with the identity message. |
//! | T5 | Create the saves folder before the first BRAM write-back (app/session). | `apps/top-app` save path / `top-runtime` writer | Fresh `TOP_DATA_DIR`: a BRAM write creates `Saves/` and the file. |
//! | T6 | Re-run F8 for Europe and Japan (and USA as regression), non-strict and strict, 1,800 fields, same pad sequence. Report the first stop or the screens reached and any new stall to research. | trace report | Owner acceptance per §10 for each region that reaches the memory manager. |
//! ```
//!
//! T1–T3 use authored firmware only. T6 uses the corpus BIOS by hash,
//! outside git.
//!
//!
//! ### 14.3 What the diagnostic build shows
//!
//! A throwaway diagnostic build (never committed, now deleted) applied only
//! 14.1's odd-byte rule and 14.2's byte and phase rules on top of the reference 656
//! head (`81978bb9`). It ran the Europe (`f891e0ea…`) and Japan (`4846f448…`)
//! images non-strict, 1,800 fields each, with START, DOWN and A pressed
//! after field 1,200:
//!
//! - **Both complete 1,800 fields with no stop.**
//! - **Europe** shows the intro over Earth/Moon (`© 1993 SEGA Ver. 1.00`) with
//!   "Press RESET to open the CD tray". **Japan** shows the cloud intro
//!   (`© SEGA 1991 Ver1.00`) with its "press the start button" prompt.
//! - After the pad sequence **both open the memory manager**: built-in
//!   memory "please format", cartridge memory "not present".
//! - Logo music was not separately checked.
//! - Both BIOSes wrote their 8,192-byte BRAM file before any format was
//!   requested.
//!
//! One application defect also showed: with a fresh data root and no
//! `Saves` folder, Europe's stock `--headless-mega-cd … --region europe`
//! run failed on the BRAM write-back (`…/Saves/mega-cd-europe.brm: No such
//! file or directory`). The session or app must create the saves folder
//! before the first BRAM write, as it does for cartridge saves. This is
//! not a hardware behaviour. It goes to the implementer as change T5.
//!
//!
//! ## Test plan
//!
//! Use test-ROM census §2.5 to identify
//! test artefacts. K's timing bands are NTSC-specific. Its backup tests
//! overwrite storage. Use dedicated test save media or emulator fixtures.
//!
//! ```text
//! | Behaviour under test | Existing diagnostic / proposed experiment | Acceptance |
//! | Boot decode, mirrors, H-INT override and reset | K **REG 2006**; **VAR TESTS** optional mirror cases (recheck disabled assertions). Add a Mode 1 self-test sampling every expansion alias before/after grant and checking distinct high/low-byte vector writes. | Word vector and retention match K. Unverified alias/byte values require console evidence. |
//! | PRG banks, write protect and BUSREQ | K **PROG RAM**, **REG X000** and **REG X002**; 240p Test Suite cart-side CD diagnostics; OrionNavattan **MCD BRQ Test**. Add loop/STOP phase sweep with `/AS`, `/HALT`, `/RESET` and first valid Main access. | Four banks and all WP boundaries match K. Model 2 STOP grant and held reads match B's sequence. Capture the latency in CD edges and MD ticks. |
//! | Word RAM mode, handoffs and lane mapping | K **WORD RAM**, **WRAM PMOD**, **REG X002**. Sweep RET/DMNA/MODE combinations, all five cell regions and both banks. Add a phase sweep of Sub read/write with Main handoff, sampling data, ownership bits and DTACK across the transition. | Stable maps, PM 0–2 and the held write match K. Collect PM 3, read release, abort and swap boundary observations as hardware goldens. |
//! | Shared-memory bus costs | K **VAR TESTS** approximate loop timing. New Mode 1 harness with calibrated instruction streams for PRG and Word RAM, isolated traffic followed by competing banks, CDC DMA and refresh. Include Main VDP DMA first/last source words. | Report raw grant/effect/data strobes, separate measured CD edges and MD ticks, capture clock phase, board and data signatures. Avoid treating loop averages as a slot table. |
//! | Communication | K **VAR TESTS** flag lanes and 240p Test Suite Main/Sub register diagnostics. Add simultaneous flag/word/longword readers and writers, byte-lane walk and wrong-direction writes. | Owner-only updates and observed flag lane results match K; phase trace settles stale versus mixed reads. |
//! | Timer, stopwatch and IRQs | K **REG 8030**, **REG X00C**, **REG X000**, **IRQ TEST**. Add mask-overlap tests for levels 1–6 via minimal source triggers, first/steady IRQ3, and timer/stopwatch write phase sweeps. | Use K's NTSC iteration bands for its binaries. Compare physical IACK/IRQ order and CD-edge timestamps in new probes, with simultaneous conditions called out. |
//! | LED, reset and font | K **REG X000** and **COLOR CALC**. Add pin/readback check for LED latches and record all reset classes with sentinel values across latch/RAM groups. | LED and colour vectors match K; per-board RES0 duration, register retention and version are recorded. |
//! | Internal and cartridge backup | K **VAR TESTS**, **RAM CART**. Add lane-drive capture, initial write-enable check, ID alias sweep and persistence across all reset paths. | Match measured 8 KiB and cartridge capacity/mirroring/write-enable assertions. Record optional hardware configurations separately. |
//! | 32X CD composition | New self-measuring disc and Mode 1 probes, with known generated data from Sub through Main to both SH-2 consumers, and sentinels during adapter/ROM map changes. | Compare checksums, window decode and timestamps on physical hardware. Check the documented RV=0/1 backup-cartridge cases and characterize undefined capture DMA separately. U-0058. |
//! ```
//!
//! For implementation verification, run the deterministic model in exact
//! and batched modes, then compare transaction streams and state at the
//! ADR-defined cuts. Include cuts during an ownership wait, in-flight
//! handoff and pending IRQ delivery. Exact-vs-batched equality tests the
//! scheduler contract. It does not establish an unresolved hardware edge.
//!
//!
//! # Known unknowns
//!
//! Numbers start at U-0220 because other spec branches are filing in
//! parallel; U-0137 through U-0219 are not on this branch.
//!
//! - U-0220 — reset fanout, RES0 busy time, and whether reset aborts a stalled access.
//! - U-0221 — stopwatch byte lanes, clear-to-next-increment, and the timer odd byte (adopted rules in the notes above; hardware confirmation open).
//! - U-0222 — H-INT vector byte writes and whether `$70` is forced `$FFFF` or ROM data.
//! - U-0223 — backup high byte, cartridge ID mirrors, absent cart, and power-on protection.
//! - U-0224 — communication collision window (the Mega CD measurement of U-0120).
//! - U-0225 — reserved register decode and driven data/timing on reserved selects.
//! - U-0021 — Word RAM / gate-array ASIC timing: PM=`11`, blocked-read sampling, 1M swap edge.
//! - U-0023 — Sub-CPU contention and interrupt latency, including BUSREQ grant latency.
//! - U-0024 — Word RAM refresh interval and phase.
//! - U-0121 — oscillator divider per board and phase at reset; U-0059 same-edge grant/reset phase; U-0123 reset between grant and effect.
//! - U-0058 — 32X CD combined interaction and regional boot (section 9).
//!
//! # References
//!
//! 1. **H** — Sega [Mega-CD Hardware Manual v1.0, 1991-10-14](https://segaretro.org/images/5/51/Mega-CD_Hardware_Manual.pdf), printed pages; `official` where a row says so.
//! 2. **S1** — Sega [Mega-CD Maintenance Manual, Export Rev A](https://gamesx.com/wiki/lib/exe/fetch.php?media=schematics%3Amega-cd_maintenance_manual_export_august_1992_rev_a.pdf), block diagram and Main Board IC2 sheets.
//! 3. **S2** — Sega CD II / Mega CD II Service Manual 002, General Specifications; and Additional Information, digital oscillator and model differences.
//! 4. **K** — [mcd-verificator](https://github.com/krikzz/MEGA-PRO/tree/b1a419411663b32a8f118205fbf1838804b96f66/mcd-verificator) at `b1a4194`, `readme.txt:1-11`, `src/test_std.c` (line ranges in the notes); published hardware-derived assertions, retagged `single-source` absent a run log.
//! 5. **B** — `OrionNavattan` BUSREQ/STOP tests and schematic interpretation, Genesis Plus GX issue 520 comments (URLs in the notes); `hw-measured` for the reported runs.
//! 6. **G** — Genesis Plus GX at `2499cd3e3d1d8b7d0130d8b2825adb4cc608b2c0`, `core/cd_hw/{scd.c,scd.h,gfx.c,cd_cart.c}` and `core/mem68k.c`.
//! 7. **J** — jgenesis at `c00da91eaf406d7bef8775a498646b2e2db51d6c`, `backend/segacd-core/src/{bus,memory,wordram,font}.rs`.
//! 8. **A** — ares at `1875ec6ec4942e162b1ac84ed482dc8d960ed69f`, `ares/md/mcd/{bus-external,bus-internal,io-external,io-internal,mcd,timer,irq}.cpp`.
//! 9. **M/L** — `MegaCD_MiSTer` at `a3a3da81d04b22533def34f26eb9d748be9d2d0c`, `rtl/MCD/ASIC.vhd`; and its [logic-analyser capture archive](https://github.com/MiSTer-devel/MegaCD_MiSTer/tree/a3a3da81d04b22533def34f26eb9d748be9d2d0c/docs/mcd%20logs).
//! 10. **P** — Sik, [Mode 1 Sub-CPU guide](https://plutiedev.com/subcpu-in-mode1) and [LED guide](https://plutiedev.com/megacd-leds).
//! 11. **D** — archived project notes, Sega CD platform notes ("32X CD (CD32X) combo notes", "Main/Sub gateway").
//! 12. **Pi** — `PicoDrive` at `91a378c503e3ae7fa1966b19b55b18f234b98f60`, `pico/cd/{memory.c,cell_map.c}`.
//! 13. **Ma** — MAME at `812ca3447c89fea656da0767368123609b712b0d`, `src/mame/sega/megacd.cpp`.
//! 14. Sega [Technical Bulletins and Software Supplement](https://segaretro.org/images/2/2e/Sega-CD_Technical_Bulletins.pdf); 32X Technical Bulletins #13 and #33 (section 9).
//! 15. ADR-0002 timebase and scheduling (`docs/adr/0002-timebase-and-scheduling.md`), referenced as ADR-0002 in the notes.
use top_bus::{CycleReq, Size};
use top_state::{MemBlock, pod_struct};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Port {
    Main,
    Sub,
}

/// An access whose response needs a measurement. Paths are relative to the repository.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unknown {
    Cdd,
    Seek,
    Fader,
    Subcode,
    CdcDecode,
    CdcDma,
    PcmWave,
    PrgContention,
    ResetFanout,
    TimerPhase,
    VectorLane,
    WordRam,
    GraphicsLatches,
    StampSample,
    Refresh,
    BusEffect,
    InterruptLatency,
    ResetDuringGrant,
    SimultaneousWrite,
    MailboxRace,
    Reserved,
    BackupRam,
}

impl Unknown {
    #[must_use]
    pub const fn evidence(self) -> &'static str {
        match self {
            Self::BackupRam => "docs/unknowns/U-0223-mcd-backup-ram-high-lane-and-cart.md",
            Self::CdcDecode => "docs/unknowns/U-0210-mcd-cdc-pipeline-reset-revision.md",
            Self::PcmWave => "docs/unknowns/U-0230-mcd-pcm-bus-retention-reset.md",
            Self::CdcDma => "docs/unknowns/U-0211-mcd-cdc-byte-handshake-dma-arbitration.md",
            Self::Seek => "docs/unknowns/U-0020-mcd-seek-latency-per-mechanism.md",
            Self::Cdd => "docs/unknowns/U-0019-mcd-cdd-protocol-status-timing.md",
            Self::Subcode => "docs/unknowns/U-0213-mcd-subcode-publication-timing.md",
            Self::Fader => "docs/unknowns/U-0212-mcd-cdda-control-path-per-board.md",
            Self::PrgContention | Self::InterruptLatency => {
                "docs/unknowns/U-0023-mcd-subcpu-contention-interrupt-latency.md"
            }
            Self::ResetDuringGrant => "docs/unknowns/U-0123-all-reset-between-grant-and-effect.md",
            Self::SimultaneousWrite => "docs/unknowns/U-0124-all-same-instant-write-winner.md",
            Self::ResetFanout => "docs/unknowns/U-0220-mcd-reset-fanout-and-res0-ready.md",
            Self::TimerPhase => "docs/unknowns/U-0221-mcd-stopwatch-and-timer-byte-phase.md",
            Self::VectorLane => "docs/unknowns/U-0222-mcd-hint-vector-bytes-and-high-word.md",
            Self::Refresh => "docs/unknowns/U-0024-mcd-refresh-interval-japan-bios-race.md",
            Self::GraphicsLatches => "docs/unknowns/U-0233-mcd-graphics-register-latches.md",
            Self::StampSample => "docs/unknowns/U-0234-mcd-stamp-sampling-edges.md",
            Self::WordRam => "docs/unknowns/U-0021-mcd-gate-array-wordram-asic-timing.md",
            Self::BusEffect => "docs/unknowns/U-0120-all-bus-effect-edge.md",
            Self::Reserved => "docs/unknowns/U-0225-mcd-reserved-register-decode.md",
            Self::MailboxRace => "docs/unknowns/U-0224-mcd-comm-collision-window.md",
        }
    }
}

#[derive(Clone, Copy)]
#[allow(clippy::struct_excessive_bools)] // Independent gate-array pins.
pub(super) struct Gate {
    pub released: bool,
    pub drive_irq: u8,
    subcode: [u16; 64],
    subcode_start: u8,
    pub requested: bool,
    pub granted: bool,
    pub word: super::word::Mode,
    pub graphics: super::graphics::Graphics,
    bank: u8,
    wp: u8,
    vector: u16,
    flags: [u8; 2],
    commands: [u16; 8],
    status: [u16; 8],
    leds: u8,
    colours: u8,
    pattern: u16,
    enables: u8,
    pending: u8,
    reload: u8,
    expiry: Option<u64>,
    stopwatch_origin: u64,
    force_sequence: u8,
    pub ifl2: bool,
}

pod_struct!(Gate {
    1 => released: bool, 2 => requested: bool, 3 => granted: bool,
    4 => bank: u8 => 0..4, 5 => wp: u8, 6 => vector: u16,
    7 => flags: [u8;2], 8 => commands: [u16;8], 9 => status: [u16;8],
    10 => leds: u8 => 0..4, 11 => colours: u8, 12 => pattern: u16,
    13 => enables: u8, 14 => pending: u8, 15 => reload: u8,
    16 => expiry: Option<u64>, 17 => stopwatch_origin: u64, 18 => force_sequence: u8 => 0..4, 20 => word: super::word::Mode, 21 => graphics: super::graphics::Graphics, 22 => drive_irq: u8, 23 => subcode: [u16;64], 24 => subcode_start:u8, 25 => ifl2:bool,
});

impl Gate {
    pub const POWER: Self = Self {
        drive_irq: 0,
        subcode: [0; 64],
        subcode_start: 0,
        released: false,
        requested: true,
        granted: true,
        word: super::word::Mode::POWER,
        graphics: super::graphics::Graphics::POWER,
        bank: 0,
        wp: 0,
        vector: u16::MAX,
        flags: [0; 2],
        commands: [0; 8],
        status: [0; 8],
        leds: 0,
        colours: 0,
        pattern: 0,
        enables: 0,
        pending: 0,
        reload: 0,
        expiry: None,
        stopwatch_origin: 0,
        force_sequence: 0,
        ifl2: false,
    };

    pub fn control_edge(&self, req: &CycleReq, sub_granted: bool, iack: bool) -> Option<Unknown> {
        let (upper, lower) = req.strobes();
        let data = req.data.to_be_bytes();
        let irq = upper
            && (if req.size == Size::Word {
                data[2]
            } else {
                data[3]
            }) & 1
                != 0
            && self.enables & 4 != 0;
        if irq && iack {
            Some(Unknown::SimultaneousWrite)
        } else if lower && self.released && !self.requested && data[3] & 1 == 0 && sub_granted {
            Some(Unknown::ResetDuringGrant)
        } else if lower
            && self.released
            && !self.requested
            && (data[3] & 1 == 0 || data[3] & 2 != 0)
        {
            Some(Unknown::InterruptLatency)
        } else {
            None
        }
    }

    /// PAC bridge spec §5, using the gate state before the incoming cycle.
    #[allow(clippy::verbose_bit_mask)] // Test the two control pins together.
    pub fn pac_reset_selected(&self, req: &CycleReq) -> bool {
        self.requested
            && !self.released
            && self.wp == 0xff
            && self.bank == 0
            && req.strobes().1
            && req.data & 3 == 0
    }

    /// Hardware manual pp. 56–57. A word with the same low bits as a
    /// control byte is a different bus operation and breaks the sequence.
    pub fn main_write(&mut self, req: &CycleReq, edge: u64) {
        self.force_sequence = match (self.force_sequence, req.addr, req.size, req.data) {
            (_, 0xa1_2002, Size::Word, 0xff00) => 1,
            (1, 0xa1_2001, Size::Byte, 3) => 2,
            (2, 0xa1_2001, Size::Byte, 2) => 3,
            (3, 0xa1_2001, Size::Byte, 0) => {
                self.graphics = super::graphics::Graphics::POWER;
                self.enables = 0;
                self.pending = 0;
                self.ifl2 = false;
                self.reload = 0;
                self.expiry = None;
                self.stopwatch_origin = edge;
                0
            }
            _ => 0,
        };
    }

    /// RES0 fan-out, `crates/top-core/src/mcd/gate.rs` §4.1 (single-source G). Main latches survive.
    fn peripheral_reset(&mut self, edge: u64) {
        self.graphics = super::graphics::Graphics::POWER;
        self.colours = 0;
        self.pattern = 0;
        self.enables = 0;
        self.pending = 0;
        self.drive_irq = 0;
        self.reload = 0;
        self.expiry = None;
        self.stopwatch_origin = edge;
        self.subcode = [0; 64];
        self.subcode_start = 0;
    }

    pub const fn deadline(&self) -> Option<u64> {
        self.expiry
    }

    pub fn valid(&self, next: u64) -> bool {
        self.bank < 4
            && self.leds < 4
            && self.force_sequence < 4
            && self.graphics.valid()
            && self.pending & !0x7e == 0
            && self.drive_irq & !0x70 == 0
            && self.subcode_start & 0x81 == 0
            && self.enables & !0x7e == 0
            && self.stopwatch_origin <= next
            && self
                .expiry
                .is_none_or(|e| self.reload != 0 && e % 4 == 0 && e >= next)
    }

    /// Atomic publication profile from U-0213. Leave the sync slot untouched.
    pub fn publish_subcode(&mut self, symbols: &[u8; 96]) {
        self.subcode_start = (self.subcode_start + 98) & 127;
        let start = usize::from(self.subcode_start / 2);
        for (i, pair) in symbols.chunks_exact(2).enumerate() {
            self.subcode[(start + 1 + i) % 64] = u16::from_be_bytes([pair[0], pair[1]]);
        }
        self.drive_irq |= 0x40;
    }
    pub fn read_subcode(&self, offset: u32, strict: bool) -> Result<u16, Unknown> {
        let word = (offset as usize & 127) / 2;
        if strict && (offset == 0x68 || word == usize::from(self.subcode_start / 2)) {
            return Err(Unknown::Subcode);
        }
        Ok(if offset == 0x68 {
            u16::from(self.subcode_start)
        } else {
            self.subcode[word]
        })
    }
    pub fn tick(&mut self, edge: u64) {
        self.pending |= self.enables & self.drive_irq;
        self.drive_irq = 0;
        if self.expiry == Some(edge) {
            self.pending |= self.enables & 8;
            self.expiry = edge.checked_add((u64::from(self.reload) + 1) * 1536);
        }
    }

    pub const fn level(&self) -> u8 {
        match self.pending & self.enables {
            64.. => 6,
            32.. => 5,
            16.. => 4,
            8.. => 3,
            4.. => 2,
            2.. => 1,
            _ => 0,
        }
    }

    pub const fn enables_cdc_irq(&self) -> bool {
        self.enables & 32 != 0
    }

    pub fn stamp_done(&mut self) {
        self.pending |= self.enables & 2;
    }

    pub fn latch_cdc_irq(&mut self) {
        self.pending |= self.enables & 32;
    }

    pub fn iack(&mut self, level: u8) -> u32 {
        self.pending &= !(1 << level);
        if level == 2 {
            self.ifl2 = false;
        }
        24 + u32::from(level)
    }

    pub(super) const fn h_vector(&self) -> u16 {
        self.vector
    }

    pub(super) fn debug_main_prg(&self, address: u32, ram: &MemBlock) -> Option<u8> {
        self.granted
            .then(|| ram.bytes()[self.main_prg_offset(address)])
    }

    fn main_prg_offset(&self, address: u32) -> usize {
        usize::from(self.bank) * 0x20000 + (address as usize & 0x1ffff)
    }

    pub fn prg(&self, port: Port, req: &CycleReq, ram: &mut MemBlock) -> Result<u16, Unknown> {
        let address = match port {
            Port::Main if !self.granted => return Err(Unknown::PrgContention),
            Port::Main => self.main_prg_offset(req.addr),
            Port::Sub => req.addr as usize & 0x7ffff,
        };
        let offset = address & !1;
        let old = u16::from_be_bytes([ram.bytes()[offset], ram.bytes()[offset + 1]]);
        if req.kind.is_write() && (port == Port::Main || address >= usize::from(self.wp) * 512) {
            assert!(ram.set16(offset, merge(old, req)));
        }
        Ok(old)
    }

    pub(super) fn note_control(&self, diagnostics: &mut crate::diagnostics::Ring) {
        diagnostics.changed(
            crate::diagnostics::Signal::SubCpu,
            crate::DiagnosticEvent::SubCpu {
                reset: !self.released,
                busreq: self.requested,
                granted: self.granted,
            },
        );
    }

    pub(super) fn note_word_ram(&self, diagnostics: &mut crate::diagnostics::Ring) {
        diagnostics.changed(
            crate::diagnostics::Signal::WordRam,
            crate::DiagnosticEvent::WordRam {
                mode: self.word.status(Port::Sub),
            },
        );
    }

    #[allow(clippy::inline_always)] // Keep the ordinary Sub register path free of a PAC call.
    #[inline(always)]
    pub fn register_sub<const PAC: bool>(
        &mut self,
        offset: u32,
        req: &CycleReq,
        edge: u64,
        pac: &mut Option<crate::mld::Bridge>,
    ) -> Result<u16, Unknown> {
        if PAC
            && offset == 2
            && req.kind.is_write()
            && self.word.sub_bank_select() != (req.data & 1 != 0)
        {
            pac.as_mut().unwrap().word_switch = false;
        }
        self.register(Port::Sub, offset, req, edge)
    }

    /// The caller selects the port and word offset. Read data remains in physical lanes.
    #[allow(clippy::too_many_lines)] // One row per gate-array register, in manual order.
    pub fn register(
        &mut self,
        port: Port,
        offset: u32,
        req: &CycleReq,
        cd_edge: u64,
    ) -> Result<u16, Unknown> {
        let bytes = req.data.to_be_bytes();
        let low = bytes[3];
        let high = if req.size == Size::Byte {
            low
        } else {
            bytes[2]
        };
        let (upper, lower) = req.strobes();
        let write = req.kind.is_write();
        match (port, offset) {
            (Port::Main, 0) => {
                if write && upper && high & 1 != 0 {
                    self.pending |= self.enables & 4;
                    self.ifl2 |= self.enables & 4 != 0;
                }
                if write && lower {
                    self.released = low & 1 != 0;
                    self.requested = low & 2 != 0;
                }
                Ok(u16::from(self.enables & 4) << 13
                    | u16::from(self.ifl2) << 8
                    | u16::from(self.granted) << 1
                    | u16::from(self.released))
            }
            (Port::Sub, 0) => {
                if write && lower && low & 1 == 0 {
                    self.peripheral_reset(cd_edge);
                }
                if write && upper {
                    self.leds = high & 3;
                }
                Ok(u16::from(self.leds) << 8 | 1)
            }
            (_, 2) => {
                if write {
                    if port == Port::Main {
                        if upper {
                            self.wp = high;
                        }
                        if lower {
                            self.bank = low >> 6;
                            self.word.command(port, low);
                        }
                    } else {
                        self.word.command(port, low);
                    }
                }
                let bank = if port == Port::Main {
                    self.bank << 6
                } else {
                    0
                };
                Ok(u16::from_be_bytes([self.wp, bank | self.word.status(port)]))
            }
            (Port::Main, 6) => {
                if write {
                    if req.size != Size::Word {
                        return Err(Unknown::VectorLane);
                    }
                    self.vector = merge(self.vector, req);
                }
                Ok(self.vector)
            }
            (_, 0x0c) => {
                if port == Port::Sub && write {
                    // `crates/top-core/src/mcd/gate.rs` §14.2 (consensus): clear the count while
                    // retaining the divider boundary established by reset.
                    self.stopwatch_origin += (cd_edge - self.stopwatch_origin) / 1536 * 1536;
                }
                Ok(u16::try_from(((cd_edge - self.stopwatch_origin) / 1536) & 0xfff).unwrap())
            }
            (_, 0x0e) => {
                if write {
                    match port {
                        Port::Main => self.flags[0] = low,
                        Port::Sub => self.flags[1] = low,
                    }
                }
                Ok(u16::from_be_bytes(self.flags))
            }
            (_, 0x10..=0x2e) => {
                let idx = ((offset >> 1) & 7) as usize;
                let command = offset < 0x20;
                let word = if command {
                    &mut self.commands[idx]
                } else {
                    &mut self.status[idx]
                };
                if write && command == (port == Port::Main) {
                    *word = merge(*word, req);
                }
                Ok(*word)
            }
            (Port::Sub, 0x30) => {
                if write {
                    // `crates/top-core/src/mcd/gate.rs` §14.1: both byte lanes program the latch.
                    self.reload = low;
                    self.expiry = if low == 0 {
                        None
                    } else {
                        cd_edge.checked_add((u64::from(low) + 1) * 1536)
                    };
                }
                Ok(self.reload.into())
            }
            (Port::Sub, 0x32) => {
                if write && lower {
                    self.enables = low & 0x7e;
                    self.pending &= self.enables | !2;
                }
                Ok(self.enables.into())
            }
            (Port::Sub, 0x4c) => {
                if write {
                    self.colours = low;
                }
                Ok(self.colours.into())
            }
            (Port::Sub, 0x4e) => {
                if write {
                    self.pattern = merge(self.pattern, req);
                }
                Ok(self.pattern)
            }
            (Port::Sub, 0x50..=0x56) => {
                let bits = self.pattern >> (12 - 2 * (offset - 0x50));
                Ok((0..4).rev().fold(0, |word, bit| {
                    let shift = (bits >> bit & 1) * 4;
                    word << 4 | u16::from(self.colours >> shift & 15)
                }))
            }
            _ => Err(Unknown::Reserved),
        }
    }
}

pub(super) fn merge(old: u16, req: &CycleReq) -> u16 {
    let bytes = req.data.to_be_bytes();
    match req.strobes() {
        (true, true) => u16::from_be_bytes([bytes[2], bytes[3]]),
        (true, false) => (old & 0xff) | u16::from(bytes[3]) << 8,
        (false, true) => (old & 0xff00) | u16::from(bytes[3]),
        (false, false) => old,
    }
}
