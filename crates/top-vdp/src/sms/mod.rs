// SPDX-License-Identifier: MPL-2.0
//! Master System and Game Gear video display processor — 315-5124 (SMS1/Mark III), 315-5246 (SMS2), 315-5377 (GG IC2) with 315-5378A system control (IC3), and the VA1 one-chip GG integration.
//!
//! # Used in
//!
//! SMS1 here means 315-5124 (including Mark III). SMS2 means 315-5246, also installed in some later Master System model 1 consoles. On twin-ASIC Game Gear boards, IC2 315-5377 is the VDP and IC3 315-5378A is the system-control ASIC. The VA1 one-chip design integrates CPU, VDP and system control. A Game Gear running an SMS cartridge still uses its own video hardware. The twin-ASIC assignments follow the Sega maintenance manuals cited in the references (official); the SMS revision assignment is single-source.
//!
//! # Overview
//!
//! The system composition in `crates/top-core/src/sms/mod.rs` owns address decoding, mirrors, PSG routing and the external TH pin levels. This module starts at the decoded $BE/$BF accesses, $7E/$7F reads and TH input to the VDP latch. A counter read leaves the command pair alone (single-source).
//!
//! Detail by submodule: byte transfers and the read buffer in `crates/top-vdp/src/sms/ports.rs`; legacy TMS9918 modes in `crates/top-vdp/src/sms/legacy.rs`; raster counters, IRQ phases and VRAM/CRAM service slots in `crates/top-vdp/src/sms/raster.rs`; Mode 4 picture, sprites, colour RAM and the GG LCD in `crates/top-vdp/src/sms/render.rs`; Mega Drive Mode 4 through the Power Base Converter in `crates/top-vdp/src/ports/pbc.rs`. Numbered citations refer to the references at the end of this header.
//!
//! # Register / port map
//!
//! ```text
//! Port | Read | Write | Evidence
//! $BE | Return data buffer, then fetch next VRAM byte | Send data to VRAM or CRAM | \[1] pp. 12–14, \[2] pp. 16–20 (`official` for port assignments), \[6] §3 (`single-source` for buffering)
//! $BF | Sample status and acknowledge VDP interrupts | First or second command byte | \[1] pp. 12–14, \[2] pp. 16–17 (`official`)
//! $7E / $7F | Live V / latched H respectively | PSG data on either port | \[6] §§2, 11 (`single-source`), \[2] pp. 33–35 (`official` for GG)
//! ```
//!
//! ```text
//! Register | Mode 4 behaviour on SMS1, SMS2 and GG unless qualified | Source and confidence
//! R0 | D7 inhibits vertical scrolling in the right eight tile columns. D6 inhibits horizontal scrolling in the top 16 lines. D5 covers the left eight pixels with backdrop. D4 enables line IRQ. D3 shifts all sprites left eight dots. D2 selects Mode 4. D1 is M2. D0 is external sync, normally zero. MacDonald reports monochrome/lost sync with D0 set on SMS and no visible D0 or D5 effect on the GG LCD. D6's locked strip is outside the native GG window, and works in GG SMS mode. | \[1] p. 15, \[2] p. 21 (`official`), \[6] §7, \[12] (`single-source` for exceptions)
//! R1 | D7 unused on these Sega VDPs (TI uses it for RAM size). D6 enables display, zero outputs backdrop. D5 enables frame IRQ. D4 is M1 and D3 is M3. D2 unused. D1 selects tall sprites and D0 magnification. | \[1] p. 15, \[2] p. 21, \[5] §2.2.2 (`official` for documented controls), \[6] §§6–7, 10 (`single-source` for reserved bits and zoom)
//! R2 | D7–4 unused. At 192 lines D3–1 select A13–11 of the name table base. On SMS1, D0 gates A10 of the name fetch: clearing it makes rows 16–27 repeat rows 0–11. SMS2/GG ignore D0. At an extended height D3–2 select the 4 KiB page and the table begins at offset $0700. D1–0 are unused there. | \[1] p. 16 (`official` for ordinary base), \[6] §7, \[40], \[39] (`consensus` for the SMS1 fold and extended base)
//! R3 | The proposed SMS1 model uses D7–0 to mask tile-number bits 8–1 on the fetch for **planes 0 and 1**. A clear gate forces the corresponding bit to zero. SMS2/GG ignore the byte in Mode 4. | \[9], \[39] (`single-source`)
//! R4 | The proposed SMS1 model uses D2–0 to mask tile-number bits 8–6 for **planes 2 and 3**. D7–3 unused. SMS2/GG ignore the byte in Mode 4. | \[9], \[39] (`single-source`)
//! R5 | D6–1 select sprite attribute table (SAT) base A13–8. D7 unused. SMS1 D0 gates A7 of the X/pattern fetch, so clearing it fetches that pair from the lower half of the SAT. SMS2/GG ignore D0. | \[1] p. 16 (`official` for base), \[9] (`single-source` for masking)
//! R6 | D2 supplies bit 8 of the sprite pattern number. SMS1 D1–0 gate its bits 7–6, respectively. SMS2/GG ignore D1–0. D7–3 unused. | \[1] p. 17 (`official` for bank), \[9] (`single-source` for masking)
//! R7 | D3–0 choose the backdrop in the sprite palette, entry $10 + nibble. D7–4 unused in Mode 4. | \[1] p. 17, \[2] p. 23 (`official`)
//! R8 / R9 | All eight bits specify horizontal / vertical displacement in pixels. Each has its own sampling time below. | \[1] p. 17, \[2] p. 24 (`official`)
//! RA | All eight bits specify the line-counter reload value. | \[1] p. 18, \[2] p. 24 (`official`)
//! RB–RF | No documented register or visible register-write effect. The code-10 command still sets the port address. | \[2] p. 17 (`official` for register range), \[6] §3, \[18] “Unused regs” (`single-source` for side effects)
//!
//! Registers are write-only. In the table, "unused" means no documented video function in the specified mode. Sega's recommended initialization sets several such bits to one. The 315-5124 has real address-mask bits in some of those positions. \[1] pp. 12–18, appendix A (`official` for programming values), \[9], \[39] (`single-source` for individual gates).
//! ```
//!
//! Mode 4 height decode (M3 M2 M1):
//!
//! ```text
//! M3 M2 M1 | SMS1 | SMS2 | Game Gear
//! 000, 010, 100 | 192 | 192 | 192-line source
//! 001, 101 | Invalid text | Invalid text | Invalid text
//! 011 | Invalid text | 224 | Extended table/sprite rules, fixed LCD size
//! 110 | 192 | 240 on PAL. NTSC exception below | 240 selection has no usable LCD picture
//! 111 | Invalid text | 192 | 192-line source
//! ```
//!
//! \[10], *Franky* p. 20 (\[7]) (`single-source` for the decode), Bock's console runs \[15] (`hw-measured` for SMS1 retaining 192-line counter timing and NTSC SMS2 failing to display stable 240). The early \[6] §6 lists all SMS1 combinations as Mode 4. The later description gives a text-like CRAM picture with repeated glyphs and scroll confined to cells for the invalid selection. Exact mixed-mode fetches and sprite behaviour are [U-0408] (`unknown`). GG's extended table behaviour does not enlarge its physical LCD. \[6] §§6, 14, \[33] (`single-source`).
//!
//! # Behaviour and quirks
//!
//! ### Power-on state
//!
//! | Observation point | Evidence and extent |
//! |---|---|
//! | SMS software startup | Sega lists R0…RA in hex as **36 A0 FF FF FF FF FB 00 00 00 FF**. This describes the initialization visible in the programming environment. It does not isolate a bare 315-5124/5246 reset from startup software. \[1] p. 18 (`official`) |
//! | GG power switch | Sega says R0/R1 and R7/R8/R9 clear, R2–R6 are indeterminate, and describes RA as set to “1”. It does not give a hex byte for RA. Status flags clear and command logic expects its first byte. The CPU may leave reset before the VDP. Sega directs software to wait for V = $B0 before programming. \[2] pp. 3, 16–17, 21–24 (`official`) |
//! | Raw contents / first port access | No complete pre-firmware register, VRAM, CRAM, address/code, read-buffer, GG colour-latch and H-latch capture by die was found. MAME and ares initialize different subsets for deterministic startup. A deterministic seed for unspecified memory is a project policy, not a measured reset image. \[51], \[52], [U-0403] (`unknown`) |
//!
//!
//! ### Other demo implementation choices
//!
//! These are provisional project choices for the export NTSC 315-5246 and the twin-ASIC GG. Each linked unknown names a way to distinguish the alternatives on hardware. They apply when software exercises the disputed case.
//!
//! | Case | Demo choice |
//! |---|---|
//! | Contended port accesses [U-0400] | Keep one pending memory transfer with its issue-time destination and address. A later unserviced request replaces it. Advance the CPU-visible address per issued transfer and update the data-write echo at issue. |
//! | NTSC 240 selection [U-0402] | Keep a 262-line counter period, ending at $05. Suppress stable picture presentation in this mode. For SMS2 signal frame IRQ at wrap to $00. For native GG hold the last LCD picture. |
//! | Cold boot [U-0403] | With firmware, start unspecified RAM/register/latch values at zero, then run its writes. On GG seed RA=$01. For SMS direct boot use Sega’s software startup vector above. |
//! | Legacy GG palette [U-0404] | Use programmable entries $10–$1F and preserve palette words across mode selection. For GG SMS-mode writes expand component codes to 0,5,10,15. |
//! | GG aperture and scaling [U-0405] | Centre the native 224-line crop at Y=40…183. In SMS mode use the \[33] horizontal channel rule above. For 192 lines, map each three source rows to their first and third rows, yielding 128 rows centred in 144. For 224, centre-crop to 216 source rows and use the same ratio. |
//! | Status [U-0406] | For Mode 4 return the first excluded ninth sprite’s SAT index modulo 32 on overflow. Before overflow and after acknowledgment, use $1F on SMS2 and $10 on GG. On GG generate D5 only in the effective area and D6 only there with D7 clear. Use the SMS test’s border collision and overflow distinctions on SMS2. Suppress masked-column collisions on SMS2. |
//! | Fine-scroll seam [U-0407] | Use the SMS model’s tile $100 selector for the exposed background pixels (details in the ledger). The seam is outside the native GG LCD. |
//! | Mixed modes and address gates [U-0408] | Both demo chips use the later height decode and ignore SMS1 R3/R4 gates in Mode 4. Undocumented mixed legacy modes have no demo golden. |
//! | Odd GG CRAM commits [U-0409] | Retain a separate red/green latch across VRAM traffic and odd writes. Odd commits echo the last CPU byte in the read buffer. |
//!
//!
//! ### Divergences that affect tests
//!
//! - **Display-enable polarity and IRQ selection.** \[6] §7 in the April copy labels R1.D6 as blank-on-one and R1.D5 as line enable. Sega's bit tables and the interrupt section of the same document resolve both: one enables display, R1.D5 enables frame IRQ, and R0.D4 enables line IRQ. \[1] p. 15, \[2] p. 21 (`official`).
//! - **Sprite totals.** The GG manual overview says sixteen sprites, but its SAT diagrams and priority description explicitly number sprites 0–63 and discard the ninth eligible one per line. Use 64 SAT entries and eight per line. Likewise \[6] §10 calls collision “bit 6” once. The status diagrams put collision at D5 and overflow at D6. \[2] pp. 14, 16, 30–33, \[1] pp. 7–9 (`official`).
//! - **Legacy palette and GG ASIC identity.** The April document tentatively names 315-5378 as VDP. Sega identifies that part as the system controller. `MacDonald`'s later palette tests and the SMS Power! reports distinguish real GG legacy CRAM behaviour from the fixed-palette approximation in ares. \[13], \[14], \[44], [U-0404], and Sega *GG EU Maintenance Manual* §§7-2, 7-3 (`official` for part identity).
//! - **Line-counter endpoint.** Sega's SMS programming table calls RA values $C0–FF inactive for a 192-line picture. The SMS demo follows \[6] §12 and predicts a terminal underflow for $C0. Both give no underflow for $FF on ordinary steady-state 192-line output. Test $BF/$C0/$C1 across the boundary and distinguish the pin from the V value read later in an ISR. \[1] p. 18 (`official`), \[6] §12 (`single-source`), [U-0401] (`unknown` for contested edge).
//! - **Height and counter endpoints.** The switched-SMS2 PAL 240 sequence jumps to $D2. The pinned ares model subtracts 56 at the break, predicting $D3 and a final $00. For PAL the measured table above takes precedence. For NTSC 240 the published $06 endpoint and nominal 262 total cannot both describe one sample per line. \[6] §11 (`hw-measured` within its PAL test), \[47], [U-0402].
//! - **Programming margins and bus action.** The SMS manual discourages mixed reads/writes. The GG manual even describes a dummy read to advance between writes. `FluBBa` tests sharing of address and buffer directly. Observe the actual byte sequence at safe spacing first, then test overrun separately. \[1] pp. 12–13, \[2] pp. 18–19 (`official`), \[18] (`single-source`), [U-0400].
//!
//!
//! ### Test expectations and public golden candidates
//!
//! Use the named software/version and hardware observation together as the oracle. A passing emulator screenshot does not establish a hardware golden. No binary or firmware is required to review this spec.
//!
//! | Public test | Observable | Strength / limitation |
//! |---|---|---|
//! | `FluBBa`, SMS VDP Test \[18] (also SMS Power! release \[19]) | Control-pair abort, code 00/01/10/11, buffer echo, wrap, mirrors, counters, IRQ/status and sprite cases. Its two visual columns probe R8 latch and name-table base changes during a line. | `single-source` for README expectations. benryves's real GG run \[20] of the 2009-02-26 version is `hw-measured` for those recorded failures, including the scroll-column offset and native TH test. Do not expect every GG result to pass an SMS threshold. |
//! | Charles `MacDonald`, V counter test / Bock's vctestresults.txt \[15] | Request each height, compare V sequence, stable output and interrupt behaviour across region/VDP types. | `hw-measured` for Bock's named SMS1 NTSC/PAL, SMS2 PAL/modified NTSC and GG runs. The post explicitly confirms 192-line fallback on SMS1 and NTSC 240 failure. The disputed NTSC endpoint remains open. |
//! | sverx, SMS Test Suite \[21] | Revision detector reads D5 for two solid sprites separated first in Y and then in X. Only the X=0/15 case distinguishes partial from full zoom. Colour bars, grid and single-line stripes exercise DAC steps and the handheld's visible aperture. | `single-source` for detector and visual expectations. Compare each visual pattern to a capture from the board under test. |
//! | sverx, leftmost-pixels scroll test \[22] | Independently alter both palette-zero entries, backdrop and the tile at $2000, with column mask off. Inspect the first seven pixels. | `single-source` for the expected selection rule. Author notes overscan hid five pixels on his TV. |
//! | sverx, VDP timing test \[30] | Active-display VRAM transfers with differing waits and start phases, notably twin-ASIC GG at 26 clocks. Read back the pattern. | `single-source` for general thresholds. A mismatch on one cartridge/ASIC/phase does not determine the lost address or a universal safe minimum. |
//! | TMS9918 Color Test Program \[13] and Mode 3 tests \[36] | Fixed SMS legacy colour indices, programmable GG palette, and multicolour block selection on SMS/GG/SG. | `single-source` for exact expected pixels unless accompanied by a matching board capture. |
//! | `TmEE`, COLOR.SMS measurement post \[31] | Four constant component levels on SMS1, SMS2 and MD SMS mode. | `hw-measured` for the four published voltages at the stated probe points. The report alone does not calibrate every board or channel. |
//!
//! Useful synthetic cases derived from the spec (inherited confidence):
//!
//! 1. Store distinct VRAM bytes at $3FFF and $0000, then issue code 00 at $3FFF. Two data reads return those bytes in order. With code 01 instead, the first read returns the pre-existing buffer. \[6] §3, \[37], \[38] (`consensus`).
//! 2. In Mode 4 put nine identical Y entries on the same scanline with transparent patterns. Expect overflow but no collision. Give two of the **first eight** opaque pixels in the same position, behind a priority tile. Expect both flags. Read status twice in blanking: the second sample returns the top three bits clear if no new event intervenes. \[2] p. 16 (`official`), \[18] (`single-source` for combinations).
//! 3. Make every tile row/plane distinguishable. Clear R2.D0 or individual R3/R4 mask bits on SMS1 and SMS2. Verify row folding and plane-pair selection independently of flips, SAT base and CRAM. \[9], \[39] (`single-source`).
//! 4. Write two nonconsecutive even/odd GG colour addresses as in the $7A3 example. After the even write only the buffer should echo the byte, while the displayed entry stays unchanged. Test this echo in a separate run so the read cannot disturb the colour latch being measured. \[2] pp. 19–21 (`official` for commit), \[6] §§3, 5 (`single-source` for echo).
//!
//!
//! **SMS1 address-mask divergence.** \[6] §7 lists R3/R4 as inert in Mode 4 and lists the low bits of R5/R6 as unused. Its R2 description explicitly makes an exception for SMS1. The diagrams in \[9] assign them the gates shown above, and MacDonald’s later note there still calls for tests. The pinned models support the R2 fold. The wiki and \[39] specify the R3/R4 plane pairs here. Their SMS1 silicon behaviour remains [U-0408]. Both demo VDPs ignore these R3/R4 gates in Mode 4. \[9], \[39] (`single-source` for the plane masks).
//!
//! # Known unknowns
//!
//! - [U-0002] — Complete VDP access-slot schedule for every mode and edge case
//! - [U-0106] — Video DAC output levels and shadow/highlight analog gain
//! - [U-0400] — VRAM and CRAM writes that overlap a pending access
//! - [U-0401] — Raster-event order at the CPU and external pins
//! - [U-0402] — Counter period and sync in NTSC 240-line selection
//! - [U-0403] — Cold VDP state before startup software
//! - [U-0404] — GG compatibility colour mapping
//! - [U-0405] — GG LCD source-row selection in SMS mode
//! - [U-0406] — Status D4–0 versus sprite evaluation
//! - [U-0407] — Uncovered pixels at the left of a scrolled line
//! - [U-0408] — Undocumented mode combinations and legacy address masks
//! - [U-0409] — GG colour latch across intervening accesses
//! - [U-0410] — SMS1 horizontal sprite zoom by scanline occupancy
//! - [U-0411] — PBC data writes after a register command
//! - [U-0450] — TH capture and Light Phaser propagation
//! - [U-0503] — PBC bus waits and regional timing
//!
//! # References
//!
//! 1. SMS: <https://www.smspower.org/Development/SMSOfficialDocs>
//! 2. GG: <https://www.smspower.org/Development/GGOfficialDocs>
//! 3. GG parts: <https://www.ifixit.com/Document/HhPKrB4axecYsnAL/Sega-Game-Gear-Europe-Rev-A-Maintenance-Manual.pdf>
//! 4. GG VA1: <https://www.ifixit.com/Document/VQRSr36oDeI4kqNs/Sega-Game-Gear_va1-service_manual.pdf>
//! 5. TI: <https://peacockmedia.software/tms/TMS9918datasheet.pdf>
//! 6. CM: <https://github.com/franckverrot/EmulationResources/blob/master/consoles/sms-gg/Sega%20Master%20System%20VDP%20documentation.txt>
//! 7. Later CM: <https://supersoniqs.com/wp-content/uploads/2009/11/franky-9.pdf#page=20>
//! 8. Revisions: <https://www.smspower.org/Development/SMS1SMS2VDPs>
//! 9. Regs: <https://www.smspower.org/Development/VDPRegisters>
//! 10. Modes: <https://www.smspower.org/Development/Modes>
//! 11. Pal: <https://www.smspower.org/Development/Palette>
//! 12. GGVDP: <https://www.smspower.org/Development/GGVDP>
//! 13. `GGcol`: <https://www.smspower.org/forums/8224-TMS9918ColorsForSMSVDP>
//! 14. `GGnotes`: <https://www.smspower.org/forums/1716-GameGearStuff>
//! 15. Vtest: <https://www.smspower.org/forums/1489-VCounterStuff>
//! 16. Zoom: <https://www.smspower.org/forums/14795-NoEffectBitsOnVDPRegisters>
//! 17. Pins: <https://www.smspower.org/Development/PeripheralPorts>
//! 18. Test: <https://github.com/FluBBaOfWard/SmsVdpTest/blob/490c00b38c83012dee5a7a582097f080c210a3e7/README.md>
//! 19. `TestRelease`: <https://www.smspower.org/Homebrew/SMSVDPTest-SMS>
//! 20. `GGtest`: <https://www.smspower.org/forums/10695-SMSVDPTester>
//! 21. Suite: <https://github.com/sverx/SMSTestSuite>
//! 22. Seam: <https://www.smspower.org/forums/15653-CommunityEffortRequestHelpDiscoverHowTheVDPHandlesTheLeftmostPixelsWhenScrolling>
//! 23. Slots: <https://www.smspower.org/forums/16485-GenesisMode4VRAMTiming#95841>
//! 24. GG blank: <https://www.smspower.org/forums/10695-SMSVDPTester?start=50#133818>
//! 25. VRAM timing: <https://www.smspower.org/forums/11689-VRAMTiming>
//! 26. SMS2 blank: <https://www.smspower.org/forums/16485-GenesisMode4VRAMTiming#96219>
//! 27. SMS2 slots: <https://www.smspower.org/forums/16485-GenesisMode4VRAMTiming#96236>
//! 28. SMS trace: <https://www.smspower.org/forums/8161-SMSDisplayTiming#37142>
//! 29. IRQ test: <https://github.com/FluBBaOfWard/SmsVdpTest/blob/490c00b38c83012dee5a7a582097f080c210a3e7/testmain.asm#L3357-L3365>
//! 30. `GGwait`: <https://www.smspower.org/forums/15852-PhantasyStarOnEverdriveGlitches?start=50>
//! 31. DAC: <https://gendev.spritesmind.net/forum/viewtopic.php?t=2189#p27367>
//! 32. Blue: <https://www.smspower.org/forums/18235-NotesMeasuresNonlinearBlueOnSegaMasterSystem1OtherFindingsByBfbiii>
//! 33. LCD: <https://www.smspower.org/Development/GGLCD>
//! 34. Scale: <https://www.smspower.org/forums/9562-GameGearSMSModeVideoScaling>
//! 35. Aperture: <https://www.smspower.org/forums/17116-SMSTestSuite?start=200>
//! 36. Mode3test: <https://www.smspower.org/forums/14551-CallForTestTms9918Mode3OnGgSmsSg>
//! 37. Port-A: <https://github.com/ares-emulator/ares/blob/99a40a48677075c4b6b120ef69c656fe48fbed98/ares/ms/vdp/io.cpp#L35-L105>
//! 38. Port-M: <https://github.com/mamedev/mame/blob/14a711c3e117de935c521f6d4645c94fc03bbfc4/src/devices/video/315_5124.cpp#L707-L953>
//! 39. Masks: <https://github.com/mamedev/mame/blob/14a711c3e117de935c521f6d4645c94fc03bbfc4/src/devices/video/315_5124.cpp#L1012-L1149>
//! 40. Map-A: <https://github.com/ares-emulator/ares/blob/99a40a48677075c4b6b120ef69c656fe48fbed98/ares/ms/vdp/background.cpp#L80-L119>
//! 41. Legacy: <https://github.com/mamedev/mame/blob/14a711c3e117de935c521f6d4645c94fc03bbfc4/src/devices/video/315_5124.cpp#L1179-L1256>
//! 42. Sprites-A: <https://github.com/ares-emulator/ares/blob/99a40a48677075c4b6b120ef69c656fe48fbed98/ares/ms/vdp/sprite.cpp#L33-L60>
//! 43. Sprites-M: <https://github.com/mamedev/mame/blob/14a711c3e117de935c521f6d4645c94fc03bbfc4/src/devices/video/315_5124.cpp#L1261-L1326>
//! 44. Palette-A: <https://github.com/ares-emulator/ares/blob/99a40a48677075c4b6b120ef69c656fe48fbed98/ares/ms/vdp/dac.cpp#L29-L56>
//! 45. Palette-M: <https://github.com/mamedev/mame/blob/14a711c3e117de935c521f6d4645c94fc03bbfc4/src/devices/video/315_5124.cpp#L1852-L1895>
//! 46. `ZoomTest`: <https://github.com/sverx/SMSTestSuite/blob/985bc04fef6f3dc3c3450fbc84242676f241d316/main.c#L671-L698>
//! 47. Counter-A: <https://github.com/ares-emulator/ares/blob/99a40a48677075c4b6b120ef69c656fe48fbed98/ares/ms/vdp/io.cpp#L1-L29>
//! 48. Clock: <https://github.com/mamedev/mame/blob/14a711c3e117de935c521f6d4645c94fc03bbfc4/src/mame/sega/sms.cpp#L529-L603>
//! 49. IO-GX: <https://github.com/ekeeke/Genesis-Plus-GX/blob/2499cd3e3d1d8b7d0130d8b2825adb4cc608b2c0/core/io_ctrl.c#L497-L522>
//! 50. Collision-M: <https://github.com/mamedev/mame/blob/14a711c3e117de935c521f6d4645c94fc03bbfc4/src/devices/video/315_5124.cpp#L1366-L1387>
//! 51. Reset-M: <https://github.com/mamedev/mame/blob/14a711c3e117de935c521f6d4645c94fc03bbfc4/src/devices/video/315_5124.cpp#L2050-L2076>
//! 52. Reset-A: <https://github.com/ares-emulator/ares/blob/99a40a48677075c4b6b120ef69c656fe48fbed98/ares/ms/vdp/vdp.cpp#L199-L215>
//! 53. PBC-GX: <https://github.com/ekeeke/Genesis-Plus-GX/blob/2499cd3e3d1d8b7d0130d8b2825adb4cc608b2c0/core/vdp_ctrl.c#L919-L960>
//! 54. PBC-data: <https://github.com/ekeeke/Genesis-Plus-GX/blob/2499cd3e3d1d8b7d0130d8b2825adb4cc608b2c0/core/vdp_ctrl.c#L2634-L2685>
//!
//! [U-0002]: archived source
//! [U-0106]: archived source
//! [U-0400]: archived source
//! [U-0401]: archived source
//! [U-0402]: archived source
//! [U-0403]: archived source
//! [U-0404]: archived source
//! [U-0405]: archived source
//! [U-0406]: archived source
//! [U-0407]: archived source
//! [U-0408]: archived source
//! [U-0409]: archived source
//! [U-0410]: archived source
//! [U-0411]: archived source
//! [U-0450]: archived source
//! [U-0503]: archived source
//!
//! Pinned evidence index for the citations above.
//!
//! ### Evidence index
//!
//! Manuals are cited by printed page or section. \[1] is Sega's *Software Reference Manual for Sega Mark III / Master System*. \[2] is Sega's *Game Gear Hardware Reference Manual*, Rev. 1. \[5] is TI's *TMS9918A/9928A/9929A Video Display Processors Data Manual*. TI numbers describe the parent VDP. \[6] is Charles `MacDonald`'s April 2002 text. \[7] is the later account reproduced in the *Franky* manual. Test expectations are tied to the linked publication, particularly where a chip fails one of them.
//!
//! Pinned implementation evidence (each key used above identifies the listed source span):
//!
//! | Key | Pinned evidence |
//! |---|---|
//! | \[37] | `ref: ares-emulator/ares@99a40a486770:ares/ms/vdp/io.cpp:35-105` |
//! | \[38] | `ref: mamedev/mame@14a711c3e117:src/devices/video/315_5124.cpp:707-953` |
//! | \[39] | `ref: mamedev/mame@14a711c3e117:src/devices/video/315_5124.cpp:1012-1149` |
//! | \[40] | `ref: ares-emulator/ares@99a40a486770:ares/ms/vdp/background.cpp:80-119` |
//! | \[41] | `ref: mamedev/mame@14a711c3e117:src/devices/video/315_5124.cpp:1179-1256` |
//! | \[42] | `ref: ares-emulator/ares@99a40a486770:ares/ms/vdp/sprite.cpp:33-60` |
//! | \[43] | `ref: mamedev/mame@14a711c3e117:src/devices/video/315_5124.cpp:1261-1326` |
//! | \[44] | `ref: ares-emulator/ares@99a40a486770:ares/ms/vdp/dac.cpp:29-56` |
//! | \[45] | `ref: mamedev/mame@14a711c3e117:src/devices/video/315_5124.cpp:1852-1895` |
//! | \[46] | `ref: sverx/SMSTestSuite@985bc04fef6f:main.c:671-698` |
//! | \[47] | `ref: ares-emulator/ares@99a40a486770:ares/ms/vdp/io.cpp:1-29` |
//! | \[48] | `ref: mamedev/mame@14a711c3e117:src/mame/sega/sms.cpp:529-603` |
//! | \[49] | `ref: ekeeke/Genesis-Plus-GX@2499cd3e3d1d:core/io_ctrl.c:497-522` |
//! | \[50] | `ref: mamedev/mame@14a711c3e117:src/devices/video/315_5124.cpp:1366-1387` |
//! | \[51] | `ref: mamedev/mame@14a711c3e117:src/devices/video/315_5124.cpp:2050-2076` |
//! | \[52] | `ref: ares-emulator/ares@99a40a486770:ares/ms/vdp/vdp.cpp:199-215` |
//! | \[53] | `ref: ekeeke/Genesis-Plus-GX@2499cd3e3d1d:core/vdp_ctrl.c:919-960` |
//! | \[54] | `ref: ekeeke/Genesis-Plus-GX@2499cd3e3d1d:core/vdp_ctrl.c:2634-2685` |
//!

mod legacy;
mod ports;
mod raster;
pub(crate) mod render;
#[cfg(test)]
mod tests;

pub use raster::{
    DOT_TICKS, DOTS_PER_LINE, FIELD_TICKS, LINES_PER_FIELD, PAL_LINES_PER_FIELD, source_x,
};
pub use render::{
    SOURCE_WIDTH, VideoAperture, VideoFrame, VideoSample, VideoSignal, pixel_code, vertical_blank,
};
use top_state::{MemBlock, MemClass, MemId, StateError, Stateful, pod_enum, pod_struct};

use ports::Transfer;
use raster::Raster;
use render::Picture;

pub const SMS2_BOOT_REGISTERS: [u8; 11] = [0x36, 0xa0, 0xff, 0xff, 0xff, 0xff, 0xfb, 0, 0, 0, 0xff];
pub const GG_BOOT_REGISTERS: [u8; 11] = [0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1];

const VRAM_MASK: u16 = 0x3fff;
const FRAME: u8 = 0x80;
const OVERFLOW: u8 = 0x40;
const COLLISION: u8 = 0x20;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum Revision {
    Sms2,
    GameGear3155377,
    Sms1,
}

impl Revision {
    /// The bits of a CRAM byte that have storage: six on Master System, twelve
    /// in each little-endian word on Game Gear.
    const fn stored_cram(self, address: usize, value: u8) -> u8 {
        match self {
            Self::Sms1 | Self::Sms2 => value & 0x3f,
            Self::GameGear3155377 if address & 1 == 0 => value,
            Self::GameGear3155377 => value & 0x0f,
        }
    }

    #[must_use]
    pub const fn boot_registers(self) -> [u8; 11] {
        match self {
            Self::Sms1 | Self::Sms2 => SMS2_BOOT_REGISTERS,
            Self::GameGear3155377 => GG_BOOT_REGISTERS,
        }
    }

    #[must_use]
    pub const fn cram_bytes(self) -> usize {
        match self {
            Self::Sms1 | Self::Sms2 => 32,
            Self::GameGear3155377 => 64,
        }
    }

    // U-0406: revision-specific low bits when no overflow is pending.
    const fn idle_status(self) -> u8 {
        match self {
            Self::Sms1 | Self::Sms2 => 0x1f,
            Self::GameGear3155377 => 0x10,
        }
    }
}

/// Video chip and television timing selected at power-on.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Config {
    revision: Revision,
    pal: bool,
}

impl Config {
    #[must_use]
    pub const fn new(revision: Revision, pal: bool) -> Self {
        Self {
            revision,
            pal: pal && !matches!(revision, Revision::GameGear3155377),
        }
    }

    #[must_use]
    pub const fn lines_per_field(self) -> u16 {
        if self.pal {
            PAL_LINES_PER_FIELD
        } else {
            LINES_PER_FIELD
        }
    }
}

pub struct Vdp {
    config: Config,
    state: Scalars,
    vram: MemBlock,
    cram: MemBlock,
}

// Keep the first File schema available for migration. The field IDs of the
// existing state remain the same in the current schema.
macro_rules! scalar_schemas {
    ($( $id:literal => $field:ident : $ty:ty $(=> $lo:tt .. $hi:tt)? ),+ $(,)?) => {
        #[derive(Clone, Copy)]
        pub struct Scalars {
            $($field: $ty,)+
            legacy: legacy::Picture,
        }

        pod_struct!(Scalars {
            $($id => $field: $ty $(=> $lo .. $hi)?,)+
            14 => legacy: legacy::Picture,
        });

        #[derive(Clone, Copy, Default)]
        struct ScalarsV1 {
            $($field: $ty,)+
        }

        pod_struct!(ScalarsV1 { $($id => $field: $ty $(=> $lo .. $hi)?),+ });

        impl From<ScalarsV1> for Scalars {
            fn from(old: ScalarsV1) -> Self {
                Self {
                    $($field: old.$field,)+
                    legacy: legacy::Picture::from_v1(&old.registers),
                }
            }
        }
    };
}

scalar_schemas! {
    1 => registers: [u8; 11], 2 => raster: Raster, 3 => address: u16 => 0..0x4000,
    4 => code: u8 => 0..4, 5 => read_buffer: u8, 6 => second_command_byte: bool,
    7 => transfer: Option<Transfer>, 8 => h_latch: u8, 9 => sprite_status: u8 => 0..0x80,
    10 => frame_irq: FrameIrq, 11 => line_pending: bool, 12 => picture: Picture,
    13 => colour_latch: u8,
}

#[derive(Clone, Copy, Default)]
#[repr(u8)]
enum FrameIrq {
    #[default]
    Clear,
    Asserted,
    Visible,
}

pod_enum!(FrameIrq: u8 { Clear = 0, Asserted = 1, Visible = 2 });

/// An immutable view of native VDP storage and in-flight register state.
#[derive(Clone, Copy)]
pub struct Debug<'a> {
    pub revision: Revision,
    pub vram: &'a [u8],
    pub cram: &'a [u8],
    pub registers: [u8; 11],
    /// Physical dot and line of the next raster phase.
    pub raster: [u16; 2],
    pub height: u16,
    pub status: u8,
    pub irq: bool,
    pub address: u16,
    /// The operation of the last complete command. Code 3 writes CRAM.
    pub code: u8,
    pub read_buffer: u8,
    pub second_command_byte: bool,
    pub h_latch: u8,
    pub colour_latch: u8,
    pub sprite_line: Option<u16>,
    pub sprite_selected: [Option<u8>; 8],
}

impl Vdp {
    #[must_use]
    pub fn debug(&self) -> Debug<'_> {
        let (line, dot) =
            raster::position(self.state.raster.next_dot, self.config.lines_per_field());
        let (sprite_line, sprite_selected) = self.state.picture.debug_scan();
        Debug {
            revision: self.config.revision,
            vram: self.vram(),
            cram: self.cram(),
            registers: self.state.registers,
            raster: [dot, line],
            height: self.height(),
            status: self.peek_status(),
            irq: self.irq_asserted(),
            address: self.state.address,
            code: self.state.code,
            read_buffer: self.state.read_buffer,
            second_command_byte: self.second_command_byte(),
            h_latch: self.read_h_counter(),
            colour_latch: self.state.colour_latch,
            sprite_line,
            sprite_selected,
        }
    }

    /// Apply a timestamped debugger edit to physical CRAM, leaving the CPU
    /// command/data port state and pending transfers alone.
    ///
    /// # Panics
    /// Panics if the palette entry is outside CRAM.
    pub fn debug_set_colour(&mut self, index: u8, word: u16) {
        let index = usize::from(index);
        assert!(index < 32);
        let [lo, hi] = word.to_le_bytes();
        if self.config.revision == Revision::GameGear3155377 {
            let _ = self.cram.write(index * 2, &[lo, hi & 15]);
        } else {
            let _ = self.cram.set(index, lo & 0x3f);
        }
    }

    /// Store debugger bytes in physical VRAM, leaving the CPU command/data
    /// port state and the read buffer alone. Returns `false` and changes
    /// nothing when the range is outside VRAM.
    #[must_use]
    pub fn debug_write_vram(&mut self, at: usize, bytes: &[u8]) -> bool {
        self.vram.write(at, bytes)
    }

    /// The byte that physical CRAM keeps of `value` at `address`. Bits without
    /// storage read back as zero, as after a guest write.
    #[must_use]
    pub const fn debug_stored_cram(&self, address: usize, value: u8) -> u8 {
        self.config.revision.stored_cram(address, value)
    }

    /// Store debugger bytes in physical CRAM, each as
    /// [`Self::debug_stored_cram`] gives it. Returns `false` and changes
    /// nothing when the range is outside CRAM.
    #[must_use]
    pub fn debug_write_cram(&mut self, at: usize, bytes: &[u8]) -> bool {
        let revision = self.config.revision;
        self.cram.update(at, bytes.len(), |cram| {
            for ((address, cell), &byte) in (at..).zip(cram).zip(bytes) {
                *cell = revision.stored_cram(address, byte);
            }
        })
    }

    /// Apply the direct-boot SMS2 software-start preset (system spec §3.2).
    #[must_use]
    pub fn new() -> Self {
        Self::with_revision(Revision::Sms2)
    }

    /// Apply the selected direct-boot preset (system spec §3.2).
    #[must_use]
    pub fn with_revision(revision: Revision) -> Self {
        Self::with_config(Config::new(revision, false))
    }

    #[must_use]
    pub fn with_config(config: Config) -> Self {
        Self::with_block_path(config, *b"SVDP")
    }

    /// Build a VDP whose VRAM and CRAM belong to the supplied instance path.
    #[must_use]
    pub fn with_block_path(config: Config, path: [u8; 4]) -> Self {
        let revision = config.revision;
        let block = |key, len| MemBlock::new(MemId { path, key }, MemClass::Volatile, len);
        Self {
            config,
            state: Self::direct_boot_state(revision),
            vram: block(1, 0x4000),
            cram: block(2, revision.cram_bytes()),
        }
    }

    fn direct_boot_state(revision: Revision) -> Scalars {
        let registers = revision.boot_registers();
        Scalars::cold(
            registers,
            Raster::new(registers[10]),
            revision.idle_status(),
        )
    }

    /// Reapply the direct-boot preset through the existing stamped blocks.
    pub fn warm_reset(&mut self) {
        self.state = Self::direct_boot_state(self.config.revision);
        let _ = self.vram.fill(0, self.vram.len(), 0);
        let _ = self.cram.fill(0, self.cram.len(), 0);
    }

    /// Cold firmware startup convention from U-0403.
    pub fn firmware_reset(&mut self) {
        self.warm_reset();
        let seed = u8::from(self.config.revision == Revision::GameGear3155377);
        self.state.registers = [0; 11];
        self.state.registers[10] = seed;
        self.state.raster = Raster::new(seed);
    }

    #[must_use]
    pub const fn scalars(&self) -> Scalars {
        self.state
    }

    /// Logical assertion of the active-low Z80 /INT pin.
    #[must_use]
    pub const fn irq_asserted(&self) -> bool {
        self.state.irq_asserted()
    }

    #[must_use]
    pub const fn registers(&self) -> &[u8; 11] {
        &self.state.registers
    }

    #[must_use]
    pub fn vram(&self) -> &[u8] {
        self.vram.bytes()
    }

    #[must_use]
    pub fn cram(&self) -> &[u8] {
        self.cram.bytes()
    }
}

impl Default for Scalars {
    /// Blank target for a state decoder, which overwrites every field. Not a
    /// machine state: a chip starts from its revision's registers and status.
    fn default() -> Self {
        Self::cold([0; 11], Raster::new(0), 0)
    }
}

impl Default for Vdp {
    fn default() -> Self {
        Self::new()
    }
}

impl Scalars {
    /// Cold state around the values that depend on the revision. Sega's GG
    /// manual gives cleared status flags and a command port that expects its
    /// first byte (\[2] pp. 21-24, `official` for GG). No capture of the
    /// other latches exists, so they are zero-filled (U-0403).
    const fn cold(registers: [u8; 11], raster: Raster, sprite_status: u8) -> Self {
        Self {
            registers,
            raster,
            // Unspecified address, code, read buffer and colour latch: seeds.
            address: 0,
            code: 0,
            read_buffer: 0,
            colour_latch: 0,
            // The command port expects its first byte.
            second_command_byte: false,
            // No CPU access is waiting for a memory slot.
            transfer: None,
            // $7F reads $00 until a TH edge captures the counter: a seed.
            h_latch: 0,
            // Idle low bits. Overflow and collision are clear.
            sprite_status,
            // No interrupt request is pending.
            frame_irq: FrameIrq::Clear,
            line_pending: false,
            // Nothing has been fetched or evaluated.
            picture: Picture::POWER_ON,
            legacy: legacy::Picture::POWER_ON,
        }
    }

    /// Visit the SMS/GG VDP File chunk, migrating states without legacy latches.
    ///
    /// # Errors
    /// Rejects incompatible chunk versions and invalid encodings.
    pub fn visit_file<V: top_state::file::Visitor>(
        &mut self,
        visitor: &mut V,
    ) -> Result<(), top_state::file::Error> {
        use top_state::file::Schema;

        visitor.instance(
            *b"SVDP",
            &Schema {
                tag: Vdp::CHUNK,
                version: 2,
                previous: Some(|prior, current| {
                    let mut old = ScalarsV1::default();
                    prior.decode(
                        &Schema {
                            tag: Vdp::CHUNK,
                            version: 1,
                            previous: None,
                        },
                        &mut old,
                    )?;
                    *current = old.into();
                    Ok(())
                }),
            },
            self,
        )
    }

    /// Logical assertion of the active-low Z80 /INT pin.
    #[must_use]
    pub const fn irq_asserted(&self) -> bool {
        (!matches!(self.frame_irq, FrameIrq::Clear) && self.registers[1] & 0x20 != 0)
            || (self.line_pending && self.registers[0] & 0x10 != 0)
    }
}

impl Stateful for Vdp {
    type Scalars = Scalars;
    type Config = Config;
    const CHUNK: [u8; 4] = *b"SVDP";
    const VERSION: u16 = 4;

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
        let revision = config.revision;
        if s.address > VRAM_MASK
            || s.code > 3
            || !s.raster.valid()
            || matches!(s.h_latch, 0x94..=0xe8)
            || s.sprite_status & FRAME != 0
            || s.sprite_status & OVERFLOW == 0 && s.sprite_status & 0x1f != revision.idle_status()
            || match revision {
                Revision::Sms1 | Revision::Sms2 => s.colour_latch != 0,
                Revision::GameGear3155377 => matches!(s.frame_irq, FrameIrq::Asserted),
            }
            || s.transfer.is_some_and(|transfer| !transfer.valid())
            || !s.picture.valid(config.lines_per_field())
            || !s.legacy.valid()
        {
            return Err(StateError::InvalidScalar);
        }
        Ok(())
    }

    fn blocks<F: FnMut(&MemBlock)>(&self, mut f: F) {
        f(&self.vram);
        f(&self.cram);
    }

    fn blocks_mut<F: FnMut(&mut MemBlock)>(&mut self, mut f: F) {
        f(&mut self.vram);
        f(&mut self.cram);
    }
}
