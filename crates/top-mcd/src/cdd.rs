// SPDX-License-Identifier: MPL-2.0
//! CDD packet and position state, CD-DA fader, subcode publication supply and
//! the tray: the Mega CD optical drive's host-facing mailbox. The baseline
//! is a single-speed drive with an LC8951 CDC (`crate::cdc`) and LC7883
//! DAC/fader; mechanism and board revision stay in machine identity. The
//! gate array owns register addresses, lanes, interrupt masks, memory
//! ownership and arbitration (`crate::gate`).
//!
//! # Used in
//!
//! Mega Drive / Genesis with a Mega CD attachment, in disc boot (Mode 2,
//! including the BIOS CD player) and cartridge boot (Mode 1, MSU-MD packs).
//! Sector bytes themselves come from the frame source in
//! `crates/top-content/src/disc/stream.rs` through the `FrameSource` trait
//! of `top-disc`; the CDC delivery pipeline is `crate::cdc`.
//!
//! # Overview
//!
//! One exchange is ten command and ten status nibbles (TC0-9 / RS0-9), one
//! nibble per gate-array byte, with a ones'-complement checksum nibble.
//! TC0 selects the command (poll, stop, report, seek, pause, resume, scan,
//! track jump, tray); RS0 is drive state and RS1 the report format. Play
//! advances one sector per frame once acquired; CD-DA is 588 signed 16-bit
//! stereo pairs per sector at 75 sectors/s. The non-strict profile adopts
//! the reference replies summarised under sections 6-7 below (pre-command
//! all-zero packet, no-disc replies, command 0xA no-move, DEF stored with
//! no filter on the default board, instant tray travel, seek latency in
//! report periods); strict mode keeps the corresponding stops. Host timing
//! never moves guest time: a slow frame read blocks the host thread at the
//! drive edge that needs the frame (media contract in
//! `crates/top-content/src/disc/stream.rs`).
//!
//! # Register / port map
//!
//! ```text
//! Sub registers (gate window)
//!   $FF8034  CD fader: EFDT(15), FD10-FD0(14-4), DEF1-DEF0(3-2), SSF(1)
//!   $FF8036  CDD control: HOCK, D/M, DTS, DRS (write side)
//!   $FF8038-$FF8042  CDD status RS0-RS9, stride 2
//!   $FF8042-$FF804A  CDD command TC0-TC9, stride 2
//! Packets   10 nibbles each way; nibble 9 = ones' complement of the low
//!           four bits of the sum of nibbles 0-8 (all ten sum to F mod 16)
//! States    RS0: 0 stopped, 1 playing, 2 seeking, 3 scanning, 4 paused,
//!           5 tray open, 6 bad checksum, 7 bad command, 8 function error,
//!           9 reading TOC, A tracking, B no disc, C lead-out, D lead-in,
//!           E tray moving, F test
//! Reports   RS1/TC3 formats 0-F (table in the notes below)
//! Seek      latency = 12 + floor(|target-current| * 120 / 270000) reports
//!           (1/75 s each), single-source G; see the seek-latency note
//! ```
//!
//! # Behaviour and quirks
//!
//! ## CDD mailbox and movement
//!
//! CDD is a separate processor. One exchange contains ten command and ten status nibbles. Number them 0..9 in address order, one nibble per byte, even-numbered nibble in the high byte of a 68000 word. TC0 selects command, TC1 normally zero, TC2..8 arguments. RS0 is drive state, RS1 the report format, RS2..8 its data. Nibble 9 in each direction is the ones' complement of the low four bits of the sum of nibbles 0..8. Thus all ten sum to F modulo 16. Example valid command to play 00:02:00: **3 0 0 0 0 2 0 0 0 A**. G cdd.c:1962–1984,2046–2368; A cdd.cpp:331–536; B `cdd_mcu.h` and `cdd_mcu.c:391–449`, **consensus** for the checksum and field meanings. The ten-nibble shape and register layout are **official**: SDM and H give `$FF8038–$FF8042` as receive status 0–9 and `$FF8042–$FF804A` as transfer command 0–9, one nibble in bits 11–8 or 3–0 of each word. MM's interface section describes a 5-byte (10-nibble) exchange between CDD and host over a four-bit bus (DB0–DB3), using IRQ, HSCK (host clock) and CDCK (CD clock) handshake lines, once every 13.3 ms. The per-nibble edge order in MM is not legible in the desk OCR and stays in U-0019.
//!
//! HOCK enables the exchange; DTS and DRS report transmission and reception in progress. A write completing TC9 requests transmission; writing 0 to DTS or DRS forces termination. On a communication error the hardware itself aborts the current transfer, which SDM/H describe as within (OCR: “suspended for”) 240 µs. DTS/DRS accept only 0 when written; HOCK is the only bit that can be set (H pp.32–33, SDM `$FF8036`, **official**). Sega associates reception of RS7 with the communication interrupt, so a CPU may still observe later nibbles arriving. H pp.32–33, **official**; B `cdd_mcu.c:626–700` **single-source** for nibble visibility. The nominal exchange opportunity is 1/75 s (13⅓ ms). TB: “The basic timing on the MEGA-CD side is 1/75 second”, not affected by PAL/NTSC; the BIOS manual places drive/CD-DA command handling in a 13.3 ms level-4 cycle; MM gives 13.3 ms between exchanges. The cadence is **official**; its phase is not. B `cdd_mcu.c:13–21,626–700` models 616 drive clocks per nibble at 16.9344 MHz (~36.38 µs) and first status nibble 121600 clocks (~7.18 ms) after sector boundary, inferred from an MCD2 pause test, and allows skipped reports during coarse seek. These are **single-source** phase estimates. A cdd.cpp:12–53 delivers pending response IRQ at a cadence boundary; G scd.c:1534–1547 processes final command write immediately. See U-0019 for handshake, abort, cold reset, busy writes and first-report latency.
//!
//! ### Command and status space
//!
//! Each column decodes its own nibble independently. Names and normal transitions shared by B `cdd_mcu.h:8–55`, A mcd.hpp (CDD Command/Status) and G cdd.h, cdd.c:2046–2368 are **consensus**. A name alone is weaker evidence than a measured transition. Unknown rows belong to U-0019.
//!
//! ```text
//! | Hex | TC0 command and effect | RS0 state |
//! | 0 | Poll/idle. Continue current operation and obtain report. | Stopped |
//! | 1 | Stop transport, mute. Wait for stopped report. | Playing/reading |
//! | 2 | Select report with TC3, optional track in TC4,5. | Seeking |
//! | 3 | Seek to absolute BCD MSF in TC2..7, then play/read. | Scanning |
//! | 4 | Seek to absolute BCD MSF in TC2..7, then pause at destination. | Paused |
//! | 5 | Invalid in B; valid operation **unknown**. | Tray open |
//! | 6 | Pause playback, retain resume position. | Bad checksum |
//! | 7 | Resume from current position. | Bad command |
//! | 8 | Scan forward. G moves 30 sectors per update, **single-source**. | Execution/function error |
//! | 9 | Scan backward. Same speed assumption in G. | Reading TOC |
//! | A | Radial track jump. Direction in TC3 (nonzero inward), TC4..7 unsigned hex magnitude: B cdd_mcu.c:558–584, A cdd.cpp:484–500 (TC2..3), G cdd.c:2295–2300 (comment: 00 forward, FF reverse) agree, **consensus** on the field layout. Unit and timing: B treats one unit as ~15 sectors (one revolution near mid-disc), A and G do not move the head; **single-source**. | Tracking |
//! | B | Track cue (named by A and B); argument interpretation, completion and effect **unknown**. | No disc / failed focus |
//! | C | Close tray. G reports stopped once before TOC/no-disc, **single-source**. | Lead-out |
//! | D | Open tray; stop reading and mute. | Lead-in (A and B) |
//! | E | Function **unknown**. | Tray moving |
//! | F | Function **unknown**. | Test mode, G and A name it; entry sequence **unknown**. |
//! ```
//!
//! With media present, obtain TOC from lead-in before trusting track answers. Distinguish a closed empty tray, reading TOC, paused, lead-out and physically open. Play advances one sector per frame once acquired. Pausing preserves a logical resume point; whether Q continues to advance is observable. B `cdd_mcu.c:191–244` models drift ahead and a backward revolution, whereas A cdd.cpp:25–57 holds position. G cdd.c:210–232 resets to TOC with media and no-disc otherwise; A cdd.cpp (power/insert) starts with HOCK clear. First visible packet and exact tray mechanics by revision are **unknown**, U-0019/U-0020. A damaged checksum produces RS0=6 in A/B; B rejects nonzero TC1 and seek before valid TOC as bad command. G ignores the transmitted checksum. Distinct firmware error payloads and recovery timing remain **unknown**.
//!
//! A loaded transport that is already seeking to a paused destination (TC0
//! = 4) accepts TC0 = 6 during acquisition. The second command leaves the
//! target, countdown and paused completion intact. Tower's USA Rev B trace
//! during retail boot shows this sequence and a software wait that fails
//! when the second command replaces seeking with a persistent RS0 = 8.
//! The command interaction is a playable choice based on **single-source
//! guest evidence**. The mechanism response and other busy command pairs
//! remain open under U-0019.
//! See the retail boot follow-up.
//!
//! ### Pause, resume and scan
//!
//! A closed drive with a disc accepts TC0 = 6 and 7 in every state. None of
//! G, A and B refuses them after a stop, so the rule below is `consensus`
//! for acceptance. The rows give the resulting RS0 in hexadecimal. A resume
//! with the head at or past the lead-out gives C in every row.
//!
//! ```text
//! | State before | Pause (6) | Resume (7) | Evidence |
//! | 0, 9 after a stop | 4 at once, head at 00:02:00 | 1 at once, first sector on the next frame from 00:02:00 | Acceptance: G, A, B `consensus`. At once, and the head at logical block 0: G, `single-source`; B seeks to the start of track 1 first. K `test_cdd2.c:243-253` pauses after a stopped report and waits for RS0 = 4 (disabled test, no recorded result). |
//! | 1, 4 | 4, head kept | 1, head kept | G, A `consensus` |
//! | 2 seeking | 2 until arrival, then 4 | 2 until arrival, then 1 | End state: G, A, B `consensus`. Report during travel: A, B; G shows the new state at once. |
//! | 3 scanning | 4 in place | 1 in place | G, `single-source` |
//! | C lead-out | 4, head kept | C at once | G, A for pause. For resume G reports playing once and then C; this model leaves out that one report. |
//! | 6, 7, 8 error | 4 | 1 | A leaves the error on both commands; B acts on the state under the error. |
//! | 5 tray open | 5 | 5 | Project rule: an open tray ignores transport commands. |
//! | B no disc | B, payload kept | B, payload kept | Project rule: the no-disc reply of §7.1. G accepts both without checking for a disc, B reports a command error once. Physical reply `unknown`. |
//! ```
//!
//! A scan (8, 9) starts from the same head position in states 0 and 9 (G,
//! `single-source`) and gives the no-disc reply without a disc. No source
//! answers any of these commands with RS0 = 8, and this model no longer
//! produces it. The Mega-CD BIOS Manual v2.00, pp. 16 and 22, `official`,
//! describes the software side: a long pause makes the BIOS put the drive in
//! standby, and leaving the pause is legal from there. Double Switch (USA)
//! depends on it: it pauses a drive that the standby rule had stopped, and
//! shows its own drive error screen when the reply is an error. Spin-up time
//! after a stop is not modelled (U-0019). The head position after a stop is
//! observable in the pause report, in the first sector of a resume or scan
//! and in the latency of the next seek, and stays open in U-0555.
//!
//! K `test_cdc.c:262–281` expects enabling the gate mask after a falling CDC line to leave IRQ5 quiet; a subsequent falling edge can trigger. K `test_cdd.c:107–182` supplies a preroll discriminator: seek 00:01:70, play 00:01:73, wait for valid playing status, sample PT via DMA at successive reports. For sample indices 2..7 it compares Mode 1 headers at 00:01:72, :73, :74, 00:02:00, :01 and :02. It leaves the first two samples unchecked. These are **single-source** software expectations.
//!
//! ### Report formats
//!
//! G cdd.c:2122–2225, A cdd.cpp:355–435, B `cdd_mcu.c:258–380`, **consensus** for common fields, **single-source** where attributed individually. A decimal digit occupies a whole nibble. MM:SS:FF has 60 seconds/minute and 75 frames/second. Absolute frame 150 = 00:02:00 = logical block 0. Keep lead-in and lead-out distinct from file offsets.
//!
//! ```text
//! | RS1 / TC3 | RS2..8 interpretation |
//! | 0 | Absolute MSF in 2..7. RS8 flags: G identifies bit 2 data, bit 1 pre-emphasis, bit 0 mute but only supplies data; B supplies mute. Full flag truth table **unknown**. |
//! | 1 | Track-relative MSF and same flags. INDEX 01 origin; G reports magnitude before origin. Verify pregap countdown with raw Q. |
//! | 2 | Track number in 2,3; 00 lead-in, AA lead-out in A. B supplies CONTROL and ADR in 6,7; G/A leave zeros. An index number is available in position Q data; no verified RS field returns that index. |
//! | 3 | Absolute lead-out MSF in 2..7; G/A give zero in 8. |
//! | 4 | First and last track in 2,3 and 4,5 respectively. G/A give zeros in 6..8; version/lead-in flags by mechanism **unknown**. |
//! | 5 | For requested BCD track TC4,5 return INDEX 01 start absolute MSF in 2..7. RS6 also sets bit 3 for data. RS8 repeats the track units digit. G returns format F for out-of-range track. |
//! | 6 | Latest error. G/A report zeros for a clean result; actual error layout **unknown**. |
//! | 7..D | No verified use in inspected references, **unknown**. |
//! | E | Subcode error report name in A mcd.hpp, **single-source**; payload **unknown**. |
//! | F | Position/report unavailable, notably while seeking. Ignore payload until a valid format. |
//! ```
//!
//! **Seek divergence.** G cdd.c:1962–2002,2048–2100 models a pending seek, minimum delay and a term linear in sector distance; the playing report can precede advancing sector numbers. A cdd.cpp:435–479 uses an 11-frame base plus radial-distance term and a three-sector preroll; B `cdd_mcu.c:97–164,415–451` moves in coarse then fine jumps with preroll. K `test_cdd.c:264–372` displays reference counts of 408 seek, 5 play, 4 pause, 7 resume and 2 stop updates **for its scripted sequence**. These are **single-source**, without a mechanism identified by that function. No physical latency law for MCD1/MCD2/CDX/X'Eye was found. U-0020
//!
//! **Contention.** D describes one optical pickup. Sequential Mode 1 payload ceiling is 75 × 2048 = 153600 bytes/s; Red Book music occupies that same transport. PCM already in wave RAM can continue during a data seek. On *full-throttle-32xcd*, per-sector music refills competing with room data crossed the 10 s loader timeout and yielded 11 VPS **on ares**; D gives ~0.5–1.5 s as a rough seek range without mechanism or measurement protocol. D also reports lost streaming sectors when decoding held up the CDC pump; a re-seek recovered sequence at the cost of A/V delay. Treat these as integration workloads (**single-source** D), with one head shared even when the 32X consumes the result. The timeout and VPS are workload outcomes.
//!
//!
//! ## CD-DA and subcode
//!
//! One raw audio sector holds 588 stereo pairs of signed 16-bit samples (2352 bytes); 75 such sectors/s yields 44100 pairs/s. Advance one physical head across data/audio boundaries. Feed only playing, unmuted audio into the CD-DA mixer input; data, seeking and pause are muted. A sample already playing on the RF5C164 has its own voice clock. E recording format, F **official**. H/SDM D/M bit (`$FF8036` bit 8): 1 = ROM data, which includes STOP and PAUSE, and 0 = music, **official**. Muting during seek is not stated there: A cdd.cpp:171–194, G cdd.c:1810–1882 **consensus** for routing. Whether decoder sync continues through audio/pause depends on CDC controls: G continues decoder updates including while seeking, B supplies a timed byte stream, A clocks its data decoder only on data plays. K `test_cdc.c:166–224` exercises internally generated sync without playing data. Treat the CDD report and decoder IRQ as independent.
//!
//! Gate register `$FF8034` (SDM, H p.31, **official**): bit 15 EFDT reads 1 while the fader word is being shifted out to the DAC, 0 when a new word may be written; bits 14..4 FD10..FD0 are the 11-bit attenuation (0..400h legal, 400h = 0 dB); bits 3..2 DEF1..0 select de-emphasis (0 off, 1 44.1 kHz, 2 32 kHz, 3 48 kHz); bit 1 SSF is the spindle-speed flag (0 normal, 1 double). On read, only EFDT is defined. Bit 15 is not attenuation. The LC7883 serial word is a different, wider format: A15..A4 are 12 attenuation bits, A3..A2 de-emphasis, A1 speed, A0 unused (F, serial mode). The gate presumably drives A15 from a constant, which U-0212 covers. G scd.c:1492–1527 treats written bits 15..4 as a 12-bit volume, a **divergence** from SDM/H for writes with bit 15 set. EFDT denotes the serial control transfer, distinct from reaching target volume. Software must not write the register directly; the BIOS owns it (H p.31). F specifies first-order digital de-emphasis and a full 400h→000h soft mute in 1024 sample periods (~23.22 ms). H p.31 gives about 22 µs per attenuation step. Preserve target, current gain, filter history and sample phase. For legal target codes 0..400h, scale both channels by current code/1024 after truncating the low two gain bits for codes ≥4; codes 0..3 retain unit precision. Increment/decrement one code per sample until target. F serial mode and attenuation table, H pp.31–32 **official**; G cdd.c:1539–1591 **single-source** for sample-edge ordering. G resets to full volume. A cdd-dac.cpp:14–39 uses different internal scaling and approximates the filter. Q pre-emphasis flags describe disc content; the control word selects the filter. Automatic board control, EFDT duration, gain into the analog mix and response above unity need U-0212. G scd.c:1492–1528 describes distinct Wondermega/X'Eye filter chips (**single-source**); apply this baseline by board ID.
//!
//! P–W contribute one bit each per subcode symbol. Per sector, two sync symbols precede 96 payload symbols; P provides pause indication, position-format Q includes CONTROL/ADR, BCD track and index, relative MSF, a separator, absolute MSF and CRC. In lead-in, Q describes the TOC. R–W can carry CD+G graphics; transport these bits intact. Rendering CD+G is outside the drive. E subcoding, H p.55, **official** for the transport. In the gate's 64-word circular buffer, two successive symbols pack high byte then low byte; P occupies bit 7 and W bit 0 in each. Start address advances 98 bytes modulo 128 per frame. STA gives an even top address (STA6..STA1). SAOR is an overrun flag cleared by sync; the H p.55 wording for when it sets reads “set to 1 when writing in 32 bytes” in a damaged scan, so the trigger condition is **official but not legible** (U-0213). H also states that the BIOS controls subcode and applications cannot access it. G cdd.c:1759–1802 and A cdd.cpp:302–330 agree on payload packing and 49-word stride, **consensus**; H p.55 **official** for size/address and overrun. B `cdd_mcu.c:719–754` models progressive updates, sync bytes 9F,FD and level 6 near block boundary. G/A publish 48 words together. Exact readable sync values, publication point and IRQ6-to-write phase are U-0213.
//!
//!
//! ## Scheduling contract
//!
//! Apply ADR-0002. Schedule nominal sample n and sector k relative to the drive epoch at n/44100 and k/75 seconds, maintaining integer indices and exact rational phase against the configured domains. After 588 frames of audio the next sector begins. Keep CDD nibble edges, decoded-block availability, CDC byte handshakes, DMA RAM effects, and received IRQ edges separately observable. The 2026-12-04 amendment to ADR-0002 creates the independent drive domain. B derives every drive rate from a 16.9344 MHz block clock, 384 × 44100 Hz, which matches the LC7883 384 Fs input setting (B `cdd_mcu.c:13–21` **single-source**; F input-source table **official** for the 384 Fs option only). A physical clock source, its phase against the CD oscillator and sub-CPU divider remain U-0025 and U-0121, **unknown**. Nominal rates alone cannot establish an ordering between IRQ4 and IRQ5.
//!
//! Model CDC DMA as a bus requester at each independently visible destination write. Decode the current ownership at the gate, await grant, perform exactly one effect, and invalidate affected bounds when the owner changes. Publish the combined CDC line and separate CDD/subcode lines to the gate; let the sub CPU sample the received IPL using the ADR filter and instant law. A same-time sample sees the pre-change received value (§3.2); arbitration of simultaneous writes belongs to the resource. Bound the next externally visible change, including handshakes while the CPU is halted. Mount/eject are timestamped host events. Save the seek target and phase, partial command/status, report format, subcode cursor and RAM, media identity, partially consumed sector, CDC SRAM/registers/handshakes, staged byte/word, DMA and IRQ receiving records and fader/filter state. These are scheduler requirements, not measured board timing.
//!
//!
//! ## 6. Expected first stops on the BIOS path
//!
//! The real BIOS has never run on this core (audit). The table names the
//! existing stops a disc-less BIOS boot can plausibly hit. For each one it
//! gives the reference behaviour that the non-strict M1 profile adopts if
//! the trace actually reaches it. **Adopt a row only when the trace hits
//! it.** Record the hit (BIOS hash, first time, address, width, data) in the
//! M1 PR. A stop not in this table goes back to research. Strict mode keeps
//! every stop.
//!
//! ```text
//! | Stop today (both profiles unless noted) | Reference behaviour to adopt on a hit | Evidence |
//! | CDC write to AR0 (SBOUT), `CdcDecode` | No effect on any modelled state. The selector stays at 0 (CD "CDC indexed port"). | G `cdc.c:574–747` (no case for AR0), `single-source`. B latches the byte and clears STBSY when SOUTEN is set (`lc8951.c:118–123`). A pushes it into a status FIFO (`cdc.cpp:202–210`). Wiring of the SBOUT channel stays U-0210. |
//! | CDC write to AR14, `CdcDecode` | No effect. The selector advances as for any other register 1–F. | G `cdc.c:740–748` (`default`), `single-source`. A treats it as LC89510 CTRL2 (`cdc.cpp:306–310`). CD says do not infer CTRL2. U-0210. |
//! | CDD command 0xA (track jump), `Cdd` | With a disc and the tray closed: report Paused, head unchanged, audio muted (D/M = 1). With the tray open: refuse it and keep state 5. With no disc and the tray closed: return the §7.1 no-disc reply, preserving RS1–RS8. The open/no-disc guards are adopted in M2e prior discussion. | G `cdd.c:2295–2307`, A `cdd.cpp:484–500` (no head movement), `consensus` for "no move". B moves the head (CD "Command and status space"). |
//! | CDD commands 5, B, E, F, `Cdd` | Leave the drive state unchanged and report it with the normal checksum. | G `cdd.c:2356–2361`, B `cdd_mcu.c:584–586`, `consensus`. A reports a command error (`cdd.cpp:515–516`). U-0552 |
//! | CDD write while a command is sending, `Cdd` | No change. Keep the stop. This is a driver-protocol bug, not a BIOS path. Report it with the trace. | U-0019 |
//! | Fader write with DEF bits set, `Fader` | Store DEF. Apply no de-emphasis filter on the default LC7883 board. Gain is unaffected. | G `scd.c:1522–1527` (default board keeps bits 15..4 only), `single-source`. Filter response stays U-0212. |
//! | Fader write with gain above `$400`, `Fader` | Keep the stop. G treats bits 15..4 as a 12-bit volume, so a gain above unity is a G divergence from CD (SDM/H `official`). Report it if the BIOS does it. | CD "CD-DA and subcode" |
//! | Sub high-lane BRAM read (strict only) | §5.1. | U-0223 |
//! ```
//!
//! **M2e adoption.** prior discussion
//! adopts the 0xA row, including its open-tray and no-disc guards. Those guards
//! are an adopted model policy (`unknown` for hardware confirmation), following
//! the seek/scan admission boundaries and the §7.1 reply model. They do not
//! claim a new mechanism measurement. Strict mode keeps its CDD stop.
//!
//! **Adopted after M1e** (trace mcd-m1e-bios-trace.md,
//! USA `f4f315ad…`, Europe `f891e0ea…`, Japan `4846f448…`). None of the
//! conditional rows above was hit. The trace, the diagnostic follow-up in §13.1 and the F8 re-run hit four
//! places that were not in this table:
//!
//! ```text
//! | Hit (first time, BIOS) | Adopted | Section |
//! | Sub RES0 write `$FF8001 = $00`, then ready polled and read as 0 (non-strict, all three regions, first fields) | Ready reads 1 immediately; G fan-out. | §4.1 |
//! | Strict `InterruptLatency` on Main `bset` SBRQ at `$A12001` with Sub held in reset (USA/Europe MD tick 11,072,082, Japan 11,072,838) | Power-on SBRQ = 1; compare effective state; stop only on running-Sub transitions. | §4.2 |
//! | After the RES0 fix, the Sub re-initializes on its first accepted INT2, every two fields (diagnostic build, USA, §13.1) | Status packets before the first command after reset are all zero; the no-disc report and stop rules of §7.1. | §7.1 |
//! | F8 (implementation reference 656): Europe and Japan stop on U-0221, a Sub byte write to odd `$FF8031` (Europe field 83, Japan field 80) | The odd timer byte reloads like the even byte. Stopwatch byte reads and writes and the divider phase follow §14. | §14 |
//! ```
//!
//! Two Mode 2 behaviours need no new rule. The BIOS raises Sub IRQ2 from
//! its Main V-INT handler through `$A12000` (GA §6). Disc-less drive
//! polling runs through HOCK and IRQ4 every 1/75 s (CD "CDD mailbox").
//!
//!
//! ## 7. Drive with no disc
//!
//! M1 boots with an empty, closed tray. The power-on drive state is
//! "no disc" (RS0 = `$B`), as `cdd.rs` already models for an empty TOC
//! (CD "Command and status space"; G `cdd.c:224`, A `cdd.cpp:540`, B
//! `cdd_mcu.c:236`, `consensus`). With no disc:
//!
//! - Commands that need media (3, 4, 6, 7, 8, 9, A) keep the no-disc state
//!   and report it. This matches the existing CD table and G's rule that stop and
//!   close-tray return to "no disc" (`cdd.c:2102–2118,2310–2332`).
//! - Close tray (C) reports Stopped once, then no disc (G `single-source`,
//!   CD row C).
//! - Open tray (D) reports Tray open until a close.
//! - Tray state and media insertion are host events with a timestamp
//!   (composition plan, "Disc inputs"). M1 needs only "no disc, closed". The
//!   open/insert/close sequence is milestone M2.
//!
//! ### 7.1 CDD status packets the BIOS sees (adopted after M1e)
//!
//! The status packet carries the **reply to the last command**. Later
//! exchanges can update its drive state. §13.1 shows how the pre-command
//! packet ends the BIOS re-initialization loop.
//!
//! ```text
//! | Rule | Contract | Evidence |
//! | Before the first command | After power-on and after RES0, until the Sub completes a command (TC9 write), every exchange delivers RS0–RS8 = 0 and RS9 = `$F`. This is a valid checksum, and RS0 = 0 reads as "stopped". | G: status registers reset to 0/`$F` (`scd.c:1867–1876`) and changed only in `cdd_process` on the TC9 write (`scd.c:1539–1543`); B: "did not receive our first command so just send zeroes" (`cdd_mcu.c:379–381`); A: zeroed `status[]` plus `checksum()` at power (`cdd.cpp:714–724`), updated in `process()`. `consensus` |
//! | Status poll (TC0 = 0) with no disc | RS0 = `$B`. RS1–RS8 keep their previous values, which are zero after reset. Checksum recomputed. | G `cdd.c:2046–2060` (RS1–RS8 not updated when the drive is stopped or above Pause), A (`Idle` leaves `status[1..8]`), `consensus`. B reports its requested format (`$F` until a report request). |
//! | Stop (TC0 = 1) with no disc | Reply RS0 = 0 (stopped) with RS1–RS8 = 0 once. The next reply is no disc (RS0 = `$B`). | G `cdd.c:2102–2118` (stop reply, then the drive state is no-disc), `single-source`. |
//! | Report request (TC0 = 2) with no disc | RS0 = `$B`. RS1–RS8 keep their previous values. No TOC is fabricated. | G (status above Pause), B "a drive with no disc answers a TOC request with no disc" (`cdd_mcu.c:360–363`), `consensus` |
//! ```
//!
//! For a loaded disc in a closed tray, use the following non-strict rules.
//! The format numbers and field layout are defined in
//! `crates/top-mcd/src/cdd.rs`.
//! Report cadence and physical acquisition time remain
//! U-0019 and
//! U-0570.
//!
//! ```text
//! | Rule | Contract | Evidence |
//! | Stop (TC0 = 1) with a disc | Return one stopped packet with RS0–RS8 = 0 and RS9 = `$F`. Mute playback and return the drive to reading TOC (state 9) with the head at 00:02:00 (U-0555). A subsequent idle reply reports state 9. | G `cdd_process`, STOP <https://github.com/ekeeke/Genesis-Plus-GX/blob/2499cd3e/core/cd_hw/cdd.c#L2102-L2118>, as described in the admission finding, `single-source`. |
//! | Poll (TC0 = 0) in reading TOC | RS0 = 9. Retain the previous RS1–RS8 payload and recompute RS9. | G and A idle payload rules above. Retaining the payload is `consensus`. |
//! | Report request (TC0 = 2) in reading TOC | RS0 = 9. RS1 echoes format 3 for lead-out, 4 for first and last track, or 5 for a valid requested track start. Other supported selectors and out-of-range track starts report RS1 = `$F`. | Format fields and invalid track handling follow the CDD report table (`crates/top-mcd/src/cdd.rs`), `consensus` for the common fields and `single-source` G for out-of-range track. Answering formats 3–5 in state 9 is a compatibility rule based on USA, Europe and Japan BIOS observations in Tower. In the stalled trace the BIOSes read 4 and 3 with RS0 = 0 and kept polling. The corrected USA trace proceeded through 5 with RS0 = 9. Physical confirmation is `unknown` (U-0019). |
//! | Power-on or close the tray with a disc, including after a swap | The drive stays in state 9 until a command changes it. The normalized TOC is immediately available. There is no sector deadline for TOC acquisition. Keep the pre-command packet at power-on and return RS0 = 0 once on a guest close (TC0 = C). | G power/reset <https://github.com/ekeeke/Genesis-Plus-GX/blob/2499cd3e/core/cd_hw/cdd.c#L210-L232> and guest close <https://github.com/ekeeke/Genesis-Plus-GX/blob/2499cd3e/core/cd_hw/cdd.c#L2310-L2332>, and the host close/swap contract (`crates/top-content/src/disc/stream.rs`), `single-source`. Immediate availability and the absent acquisition deadline describe the instant baseline. Physical timing is `unknown` (U-0570). |
//! ```
//!
//!
//! ### 3.2 Contract
//!
//! ```text
//! | Event | Effect | Evidence |
//! | Host "open tray" (Model 1 eject button / Model 2 lid), a timestamped host event at a cut | Drive state → tray open. CD-DA muted (D/M = 1). The head stops. The next status reply reports RS0 = 5 under the CB §7.1 reply model. Guest command D does the same. | G libretro `disk_set_eject_state` (`libretro.c:2698–2714`): status open, `$FF8036` D/M = 1; G cmd D (`cdd.c:2334–2352`) |
//! | Host "select disc *i*" | Allowed only while the tray is open, or before power-on. Changes the inserted disc to entry *i* of the session's **disc set** (§3.3), or to none. No guest-visible effect until close. | G `disk_set_image_index` loads the image while open (`libretro.c:2732–2754`) |
//! | Host "close tray", or guest command C | Tray closed. With a disc: the drive enters "reading TOC" and the TOC becomes available as for a power-on with that disc (CD row 9). Without a disc: no-disc (RS0 = `$B`). Report stopped once on a guest close (CB §7). | G close (`cdd.c:2310–2332`), host close → `CD_TOC`/`NO_DISC` (`libretro.c:2709–2712`) |
//! | Guest command while open | Seek/play/read commands are refused with the existing bad-command handling. Report RS0 = 5. | CD "Command and status space" (B refuses with `DS_DOOR_OPEN`, `cdd_mcu.c:418,499,537`) |
//! | Main front-panel reset | Not a tray event. The BIOS may react to it by commanding D ("Press RESET to open the CD tray", Europe BIOS, observed in CB §14.3). That is guest software. | CB §4 |
//! | Tray mechanics timing | Instant in the baseline, matching G. Physical tray travel time is unknown and recorded in U-0570. | G (no tray delay) |
//! ```
//!
//!
//! ## 4. The BIOS CD player path, end to end
//!
//! Inventory against the current code (`crates/top-mcd/src/cdd.rs`,
//! `mod.rs`) and the CD/CB contracts:
//!
//! ```text
//! | Function the player uses | Today | M2 action |
//! | TOC: first/last track (fmt 4), lead-out (fmt 3), track start (fmt 5) | Implemented | Check against the CHD timeline incl. virtual pregaps (§6) |
//! | Play from MSF (cmd 3), seek-and-pause (cmd 4) | Implemented, fixed **11-sector** seek (U-0020 profile) | Adopt G's seek latency (§4.1) |
//! | Pause / resume (6 / 7) | Implemented in every closed-tray state | none |
//! | Scan forward / back (8 / 9) | Implemented, 30 frames per report (G) | none |
//! | Track skip | The BIOS seeks to the next track's INDEX 01 with cmd 3/4. Cmd **0xA** (track jump) still stops `Unknown::Cdd` | Adopt CB §6 row "0xA": report paused, head unchanged, mute (G/A `consensus`) |
//! | Stop (1), tray C/D | Implemented. No-disc reply rules from CB §7.1 | Tray contract §3 |
//! | Time display: abs (fmt 0), rel (fmt 1, magnitude before INDEX 01), track (fmt 2) | Implemented | Pregap countdown with stored (VAUDIO) and virtual gaps (§6) |
//! | Subcode P/Q per sector, IRQ6 | Implemented (atomic publication baseline, U-0213) | Synthesized Q for CHD with `SUBTYPE:NONE`, same as CUE |
//! | CD+G (R–W) | Transported if present. Redump CHDs have none | none in M2 |
//! | CD-DA samples | From resident `CdSector.raw` | From the frame source (§2.2) |
//! | CD-DA into the 48 kHz grid | Point-sampled hold of the 44.1 kHz level | Use the box-mean rule of `crates/top-core/src/mcd/pcm.rs` C7 with the 44.1 kHz period (point sampling folds images into the audio band) |
//! | Fader (`$FF8034`) | One-step-per-sample ramp. **DEF bits stop** (`Unknown::Fader`) | Adopt CB §6 row "DEF bits": store DEF, no filter on the default board (G) |
//! | Fader gain above `$400` | Stop | Keep the stop |
//! | Unassigned commands 5/B/E/F | Stop | Adopt CB §6 / U-0552 (G/B `consensus`) only if a trace hits them |
//! | Lead-out reached during play | State 12 (lead-out) | none |
//! | Tray open/close from the player UI | Guest C/D implemented. Host events not wired | §3 |
//! ```
//!
//! ### 4.1 Seek latency
//!
//! G models the drive's access time in CDD report periods (1/75 s).
//!
//! For a seek or play to absolute frame *lba* from current frame *cur*:
//! latency = 12 + ⌊|*lba* − *cur*| × 120 / 270,000⌋ reports. Status stays
//! "seeking" until it elapses. With G's default `cd_latency = 1`, this is
//! `2 + 10` plus the distance term (`cdd.c:1960–2002`, comments cite Wolf
//! Team titles, Sonic CD and Switch). It is `single-source` (G). It replaces
//! the fixed 11-sector profile (U-0020
//! stays open for hardware). Because the MSU-MD profile shares the drive,
//! both profiles bump (§5). The physical seek curve per mechanism remains
//! unknown.
//!
//! The track-jump command 0xA has these admission rules, adopted in
//! prior discussion:
//!
//! ```text
//! | Media / tray | Contract | Evidence / confidence |
//! | Disc present, tray closed | Paused, head unchanged, D/M = 1. | CB §6: G/A `consensus` for no movement; G for paused/mute. |
//! | Tray open, with or without a disc | Refuse the command and keep state 5; no movement or audio. | Owner-adopted model policy, following the seek/scan admission guard. Hardware confirmation `unknown`. |
//! | No disc, tray closed | Return the CB §7.1 no-disc reply, preserving RS1–RS8 and recomputing the checksum; no movement or audio. | Owner-adopted model policy using CB §7.1. Hardware confirmation `unknown`. |
//! ```
//!
//!
//! ### 4.1 Seek latency
//!
//! G models the drive's access time in CDD report periods (1/75 s).
//!
//! For a seek or play to absolute frame *lba* from current frame *cur*:
//! latency = 12 + ⌊|*lba* − *cur*| × 120 / 270,000⌋ reports. Status stays
//! "seeking" until it elapses. With G's default `cd_latency = 1`, this is
//! `2 + 10` plus the distance term (`cdd.c:1960–2002`, comments cite Wolf
//! Team titles, Sonic CD and Switch). It is `single-source` (G). It replaces
//! the fixed 11-sector profile (U-0020
//! stays open for hardware). Because the MSU-MD profile shares the drive,
//! both profiles bump (§5). The physical seek curve per mechanism remains
//! unknown.
//!
//! The track-jump command 0xA has these admission rules, adopted in
//! prior discussion:
//!
//! ```text
//! | Media / tray | Contract | Evidence / confidence |
//! | Disc present, tray closed | Paused, head unchanged, D/M = 1. | CB §6: G/A `consensus` for no movement; G for paused/mute. |
//! | Tray open, with or without a disc | Refuse the command and keep state 5; no movement or audio. | Owner-adopted model policy, following the seek/scan admission guard. Hardware confirmation `unknown`. |
//! | No disc, tray closed | Return the CB §7.1 no-disc reply, preserving RS1–RS8 and recomputing the checksum; no movement or audio. | Owner-adopted model policy using CB §7.1. Hardware confirmation `unknown`. |
//! ```
//!
//!
//! ## Test plan
//!
//! The test-ROM census identifies mcd-verificator and the gaps in CD-DA and physical-seek coverage. Preserve the K revision above, recording harness/media hashes and board/mechanism per run. No binary or disc data belongs in the repository. Expectations below are test proposals unless explicitly attributed to K.
//!
//! ```text
//! | Behaviour | Existing comparison or new measurement |
//! | Reset, selector and shadow registers | K testCDC_init and CDC FLAGS; add a sub-side byte/word selector sweep including R0 repeated, F→0/10, E writes, cold vs warm vs internal reset. Compare defined bits separately from undefined bytes. |
//! | Decoder, PT/WA, EDAC | Author synthetic Mode 1 and XA Form 1/2 sectors, differing subheader copies and known EDC/ECC; time HEAD/STAT reads before, during and after DECI. Inject flagged erasures at the chip-input test boundary. Log PT/WA progression through 4000h wrap, change WRRQ in the valid interval, then repeat P-only and Q-only on a held block. Verify error payload as well as flags. |
//! | DTEI/DECI/IRQ5 | K testCDC_flags and cdcTestDecoderIRQ. Overlap DECI and terminal borrow in both orders, enable/mask each source before and after assertion, read STAT3 twice, DTACK, then record /INT and gate IRQ counts. Test approximate window per mode against S and K independently. |
//! | Host and DMA | K testCDC_dma1/2/3 and cdcTestDmaTimings. Sentinel-check all five destinations, odd source/length, final host word and wrong CPU, length 1 and 4096, bank boundary, PRG BUSREQ and 1M/2M changes. Overlay DRQ, HRD, S68K_CLK and RAM writes against the four published captures above. |
//! | Packet/report/seek/tray | K testBootSeq1/2, testTimings, testCddSync and test_cdd2.c pause/resume and latency probes. Script all opcodes and report subtypes on an authored mixed-mode disc; include bad checksum, invalid BCD, unavailable track, head in pregap/lead-out, lid opened while busy and reclose empty. Record every nibble, HOCK, DRS/DTS, timer and IRQ4/5 as well as first usable sector. Repeat same-sector, adjacent, inner↔outer in each mechanism. |
//! | Subcode, index and CD+G transport | Generate a known walking bit in each channel with two indexed tracks. Compare all 64 words, STA and SAOR at IRQ6 and successive timer offsets over multiple wraps. Include real and synthesized pregaps, compare raw Q index against CDD track reports. |
//! | Audio, mute and contention | Authored stereo steps and sweeps, with/without Q pre-emphasis and explicit DEF combinations; record line-out and gate control writes on identified boards. Measure fade 400h→0, 0→3 and reversal mid-ramp. Interrupt CD-DA with data seeks while resident PCM continues. In CD32X repeat D's alternating refills; compare delivery timeline instead of treating 11 VPS as a golden. |
//! | Input/scheduler invariants | Equivalent authored BIN/CUE, ISO+audio and CHD layouts must match TOC, sector headers, Q and output samples where source information is equivalent. Compare traces with arbitrary run splits, save/load halfway through packet, DMA word and fade, NTSC/PAL and exact/fast arbitration. Log first differing timestamp and ownership. |
//! ```
//!
//!
//! # Known unknowns
//!
//! - U-0019 — CDD protocol and status timing: handshake edge order, 240 us abort, cold reset, busy writes, first-report latency, packet/error truth tables, response during pause.
//! - U-0020 — seek latency per mechanism (the adopted curve is single-source G).
//! - U-0212 — CD-DA control path per board: EFDT duration, de-emphasis response, automatic control, gain above unity, analog level relative to PCM.
//! - U-0213 — subcode publication timing: sync-slot contents, incremental vs atomic publication, STA/SAOR, IRQ6 phase.
//! - U-0552 — drive response to CDD commands 5, B, E and F (`unknown` functions; adopted non-strict rule is state-unchanged).
//! - U-0555 — head position after a stop (adopted: 00:02:00, single-source G).
//! - U-0570 — tray travel and TOC read time after close (baseline is instant).
//! - U-0025 — CD-DA clock domain phase; U-0121 — oscillator/sub-CPU divider phase.
//!
//! # References
//!
//! 1. **S** — Sanyo LC8950 manual as amended by Appendix E for LC8951; **H** — Sega Mega-CD Hardware Manual v1.0; **F** — Sanyo LC7883 serial-control mode and attenuation table; **SDM** — Sega Mega-CD Software Development Manual, register chapter; **MM** — Mega-CD Maintenance Manual (export rev. A); **TB** — Sega-CD Technical Bulletins; **E** — [ECMA-130, second edition](https://ecma-international.org/publications-and-standards/standards/ecma-130/), recording format and error coding (`official` for formats).
//! 2. **G** — [Genesis Plus GX `core/cd_hw`](https://github.com/ekeeke/Genesis-Plus-GX/tree/2499cd3e3d1d8b7d0130d8b2825adb4cc608b2c0/core/cd_hw) at `2499cd3e3d`; **B** — `BlastEm` at `1935a96634f8` (`cdd_mcu.{c,h}`, `lc8951.c`, `segacd.c`); **A** — [ares `ares/md/mcd`](https://github.com/ares-emulator/ares/tree/1875ec6ec4942e162b1ac84ed482dc8d960ed69f/ares/md/mcd) at `1875ec6ec4` (archived fork `f14ca405` for the CD-boot rows).
//! 3. **K** — [mcd-verificator](https://github.com/krikzz/MEGA-PRO/tree/20c883bc043da2cfed0a5c3a1c93275140283504/mcd-verificator/src) at `20c883bc`; `single-source` author expectations.
//! 4. **D** — archived project notes, Sega CD platform notes (one pickup, prior art, failure modes).
use super::gate::{Unknown, merge};
use top_bus::{
    CycleReq,
    telemetry::{self, DiagnosticEvent, Drive, DriveState, DriveStatus},
};
use top_disc::CdToc;
use top_state::pod_struct;
use top_time::DriveClock;

fn seek_frame(command: &[u8; 10]) -> Option<u32> {
    let pair = |i: usize| command[i] * 10 + command[i + 1];
    let (minutes, seconds, frames) = (pair(2), pair(4), pair(6));
    (command[2..8].iter().all(|n| *n <= 9) && seconds < 60 && frames < 75)
        .then(|| u32::from(minutes) * 4500 + u32::from(seconds) * 75 + u32::from(frames))
}

pub fn checksum(packet: &[u8; 10]) -> u8 {
    !packet[..9].iter().sum::<u8>() & 15
}
fn digits(n: u32) -> [u8; 2] {
    [u8::try_from(n / 10).unwrap(), (n % 10) as u8]
}
pub fn msf(out: &mut [u8], frames: u32) {
    for (field, n) in out
        .chunks_exact_mut(2)
        .zip([frames / 4500, frames / 75 % 60, frames % 75])
    {
        field.copy_from_slice(&digits(n));
    }
}
#[derive(Clone, Copy)]
#[allow(clippy::struct_excessive_bools)] // Independent mailbox and DAC pins.
pub struct Cdd {
    tx: [u8; 10],
    rx: [u8; 10],
    packet: [u8; 10],
    hock: bool,
    sending: bool,
    receiving: bool,
    pub ssf: bool,
    pub deemphasis: u8,
    pub gain_target: u16,
    pub audio: bool,
    nibble: u8,
    pub state: u8,
    format: u8,
    track_query: u8,
    pub pos: u32,
    target: u32,
    seek_left: u8,
    after_seek: u8,
    next: Option<u64>,
    sector: Option<u64>,
    commanded: bool,
}
pod_struct!(Cdd {1=>tx:[u8;10],2=>rx:[u8;10],3=>packet:[u8;10],4=>hock:bool,5=>sending:bool,
    6=>receiving:bool,7=>ssf:bool,8=>nibble:u8=>0..10,9=>state:u8=>0..16,10=>format:u8=>0..16,
    11=>track_query:u8,12=>pos:u32,13=>target:u32,14=>seek_left:u8,15=>after_seek:u8,
    16=>audio:bool,17=>next:Option<u64>,18=>sector:Option<u64>,19=>gain_target:u16,20=>commanded:bool,21=>deemphasis:u8=>0..4});

/// Drive edge of the first RS0 (U-0019 profile phase).
pub const FIRST: u64 = 121_600;
/// Drive edges between two reply nibbles (U-0019 profile phase).
pub const STEP: u64 = 616;
/// Drive edges between two exchanges, one per disc frame.
pub const PERIOD: u64 = DriveClock::SECTOR_EDGES;
impl Cdd {
    pub fn valid_without_disc(&self) -> bool {
        !matches!(self.state, 1..=4 | 8 | 9 | 12)
            && !self.audio
            && self.sector.is_none()
            && self.seek_left == 0
    }
    pub fn valid(&self) -> bool {
        self.tx
            .iter()
            .chain(&self.rx)
            .chain(&self.packet)
            .all(|n| *n < 16)
            && self.gain_target <= 1024
            && self.deemphasis < 4
            && self.nibble < 10
            && self.next.is_some() == self.hock
            && self.pos < 450_000
            && self.target < 450_000
            && matches!(self.after_seek, 0 | 1 | 4 | 8 | 9)
    }
    pub fn register(
        &mut self,
        offset: u32,
        req: &CycleReq,
        first_drive: u64,
        strict: bool,
    ) -> Result<u16, Unknown> {
        let write = req.kind.is_write();
        let (_, lower) = req.strobes();
        match offset {
            0x34 => {
                if strict {
                    return Err(Unknown::Fader);
                }
                if write {
                    let old = self.gain_target << 4
                        | u16::from(self.deemphasis) << 2
                        | u16::from(self.ssf) << 1;
                    let data = merge(old, req);
                    let gain = (data >> 4) & 0x7ff;
                    if gain > 1024 {
                        return Err(Unknown::Fader);
                    }
                    // `crates/top-mcd/src/cdd.rs` §4: retain DEF without filtering on the default board.
                    self.deemphasis = ((data >> 2) & 3) as u8;
                    self.gain_target = gain;
                    self.ssf = data & 2 != 0;
                }
                Ok(0)
            }
            0x36 => {
                if write && lower {
                    let enable = req.data & 4 != 0;
                    if strict && enable != self.hock {
                        return Err(Unknown::Cdd);
                    }
                    if enable && !self.hock {
                        self.next = Self::first_exchange(first_drive);
                    } else if !enable {
                        self.next = None;
                        self.nibble = 0;
                    }
                    self.hock = enable;
                    self.sending &= enable && req.data & 1 != 0;
                    self.receiving &= enable && req.data & 2 != 0;
                }
                Ok(u16::from(!self.audio) << 8
                    | u16::from(self.hock) << 2
                    | u16::from(self.receiving) << 1
                    | u16::from(self.sending))
            }
            0x38..=0x40 | 0x42..=0x4a => {
                let cmd = offset >= 0x42;
                let i = (offset - if cmd { 0x42 } else { 0x38 }) as usize;
                let bank = if cmd { &mut self.tx } else { &mut self.rx };
                let old = u16::from_be_bytes([bank[i], bank[i + 1]]);
                if cmd && write {
                    if strict && i == 8 && lower && matches!(bank[0], 3 | 4) {
                        return Err(Unknown::Seek);
                    }
                    if self.sending {
                        return Err(Unknown::Cdd);
                    }
                    if i == 8
                        && lower
                        && ((!matches!(bank[0],0..=4|6..=10|12|13) || strict && bank[0] == 10)
                            || (bank[0] == 2 && !matches!(bank[3], 0..=6 | 15)))
                    {
                        return Err(Unknown::Cdd);
                    }
                    let data = (merge(old, req) & 0x0f0f).to_be_bytes();
                    bank[i..i + 2].copy_from_slice(&data);
                    if i == 8 && lower {
                        self.sending = true;
                    }
                }
                Ok(old)
            }
            _ => Err(Unknown::Reserved),
        }
    }

    pub fn reset(&mut self, toc: &CdToc) {
        let open = self.state == 5;
        *self = Self::power(toc);
        if open {
            self.state = 5;
        }
    }

    /// Instant baseline mechanism (`crates/top-mcd/src/cdd.rs` §3.2; U-0570).
    pub fn tray(&mut self, toc: &CdToc, open: bool) {
        self.state = if open {
            5
        } else if toc.tracks().is_empty() {
            11
        } else {
            9
        };
        self.audio = false;
        self.seek_left = 0;
        self.sector = None;
        if !open {
            self.pos = 150;
        }
        self.commanded = true;
        // The next RS0 starts a fresh reply. Never rewrite a packet whose
        // earlier nibbles may already have reached the Sub CPU.
    }

    fn command(&mut self, toc: &CdToc) -> Result<(), Unknown> {
        let c = self.tx;
        if c[9] != checksum(&c) {
            if self.state != 5 {
                self.state = 6;
            }
            return Ok(());
        }
        if c[1] != 0 {
            if self.state != 5 {
                self.state = 7;
            }
            return Ok(());
        }
        if self.state == 5 && !matches!(c[0], 0 | 2 | 0xc | 0xd) {
            return Ok(());
        }
        match c[0] {
            0 => {}
            1 => {
                // `crates/top-mcd/src/cdd.rs` §7.1, disc-present replies (single-source G).
                // Stop replies once with RS0=0, then parks a loaded drive in TOC.
                self.state = if toc.tracks().is_empty() { 11 } else { 9 };
                self.pos = 150;
                self.seek_left = 0;
            }
            2 => {
                self.format = c[3];
                self.track_query = c[4] * 10 + c[5];
            }
            3 | 4 => {
                if let Some(pos) = seek_frame(&c).filter(|pos| *pos < toc.lead_out()) {
                    self.target = pos;
                    self.state = 2;
                    self.after_seek = if c[0] == 3 { 1 } else { 4 };
                    // `crates/top-mcd/src/cdd.rs` §4.1, single-source (G); U-0020 stays open.
                    self.seek_left = u8::try_from(12 + self.pos.abs_diff(pos) * 120 / 270_000)
                        .expect("disc extent bounds seek latency");
                } else {
                    self.state = 7;
                }
            }
            // "Pause, resume and scan" above. The open tray left earlier.
            6..=0xa if toc.tracks().is_empty() => self.state = 11,
            6 | 7 if self.state == 2 => self.after_seek = if c[0] == 6 { 4 } else { 1 },
            6 => self.state = 4,
            7 => self.state = if self.pos < toc.lead_out() { 1 } else { 12 },
            8 | 9 => {
                self.state = 3;
                self.after_seek = c[0];
            }
            0xa => {
                self.state = 4;
                self.seek_left = 0;
            }
            0xc => {
                self.state = if toc.tracks().is_empty() { 11 } else { 9 };
                self.pos = 150;
                self.seek_left = 0;
            }
            0xd => {
                self.state = 5;
                self.seek_left = 0;
            }
            _ => return Err(Unknown::Cdd),
        }
        Ok(())
    }

    fn report(&mut self, toc: &CdToc) -> Result<(), Unknown> {
        let index = toc.track(self.pos);
        let track = index.checked_sub(1).and_then(|i| toc.tracks().get(i));
        self.audio = self.state == 1 && track.is_some_and(|t| !t.data);
        let mut r = [0; 10];
        r[0] = self.state;
        r[1] = if matches!(self.state, 2 | 5 | 11)
            || self.state == 9 && !matches!(self.format, 3..=5)
        {
            15
        } else {
            self.format
        };
        match r[1] {
            0 | 1 => {
                msf(
                    &mut r[2..8],
                    if self.format == 0 {
                        self.pos
                    } else {
                        track.map_or(0, |t| t.index_one.abs_diff(self.pos))
                    },
                );
                r[8] = u8::from(track.is_some_and(|t| t.data)) * 4;
            }
            2 => r[2..4].copy_from_slice(&if self.state == 12 {
                [10, 10]
            } else {
                digits(u32::try_from(index).unwrap())
            }),
            3 => msf(&mut r[2..8], toc.lead_out()),
            4 => {
                r[3] = 1;
                r[4..6].copy_from_slice(&digits(u32::try_from(toc.tracks().len()).unwrap()));
            }
            5 => {
                if let Some(t) = usize::from(self.track_query)
                    .checked_sub(1)
                    .and_then(|i| toc.tracks().get(i))
                {
                    msf(&mut r[2..8], t.index_one);
                    r[6] |= u8::from(t.data) * 8;
                    r[8] = self.track_query % 10;
                } else {
                    r[1] = 15;
                }
            }
            6 | 15 => {}
            _ => return Err(Unknown::Cdd),
        }
        r[9] = checksum(&r);
        self.packet = r;
        Ok(())
    }

    fn refresh_reply(&mut self, toc: &CdToc) -> Result<(), Unknown> {
        if self.state == 9 || toc.tracks().is_empty() && self.state != 5 {
            // Idle TOC and no-disc replies retain the last report payload.
            self.packet[0] = self.state;
            self.packet[9] = checksum(&self.packet);
            Ok(())
        } else {
            self.report(toc)
        }
    }

    /// The profile phases are the single-source MCD2 estimates in U-0019.
    pub fn diagnostic_status(&self, toc: &CdToc) -> DriveStatus {
        let state = match self.state {
            0 => DriveState::Stopped,
            1 => DriveState::Playing,
            2 => DriveState::Seeking,
            3 => DriveState::Scanning,
            4 => DriveState::Paused,
            5 => DriveState::TrayOpen,
            6 => DriveState::ChecksumError,
            7 | 8 => DriveState::CommandError,
            9 => DriveState::Toc,
            11 => DriveState::NoDisc,
            12 => DriveState::End,
            n => DriveState::Other(n),
        };
        let frame = if self.state == 2 {
            self.target
        } else {
            self.pos
        };
        DriveStatus {
            drive: Drive::Cdd,
            state,
            track: u8::try_from(toc.track(frame)).ok().filter(|n| *n > 0),
            lba: telemetry::lba(frame),
            audio: self.audio,
        }
    }

    pub fn tick_diagnostic(
        &mut self,
        toc: &CdToc,
        diagnostics: &mut telemetry::Ring,
    ) -> Result<bool, Unknown> {
        if !diagnostics.enabled() {
            return self.tick(toc);
        }
        let command =
            (self.sector != self.deadline() && self.nibble == 0 && self.sending).then_some(self.tx);
        let result = self.tick(toc);
        if let Some(packet) = command {
            let op = packet[0];
            let valid_packet = packet[1] == 0 && checksum(&packet) == packet[9];
            let seek = matches!(op, 3 | 4);
            let frame = seek.then(|| seek_frame(&packet)).flatten();
            let target = frame.filter(|f| *f < toc.lead_out());
            let track = if op == 2 && packet[3] == 5 {
                Some(packet[4] * 10 + packet[5])
            } else {
                target
                    .and_then(|f| u8::try_from(toc.track(f)).ok())
                    .filter(|n| *n > 0)
            };
            let reply = result.is_ok().then_some(self.packet);
            diagnostics.drive_command(
                DiagnosticEvent::DriveCommand {
                    drive: Drive::Cdd,
                    op,
                    query: (op == 2).then_some(packet[3]),
                    track,
                    lba: frame.map(telemetry::lba),
                    valid_packet,
                    invalid_target: seek && target.is_none(),
                    reply_status: reply.filter(|_| matches!(op, 0 | 2)).map(|r| [r[0], r[1]]),
                },
                packet,
                reply,
            );
        }
        let irq = result?;
        self.note_drive(toc, diagnostics);
        Ok(irq)
    }

    pub fn note_drive(&self, toc: &CdToc, diagnostics: &mut telemetry::Ring) {
        let status = self.diagnostic_status(toc);
        diagnostics.drive_changed(status);
        diagnostics.changed(
            telemetry::Signal::Mute,
            DiagnosticEvent::CddaMute {
                drive: Drive::Cdd,
                muted: !status.audio || self.gain_target == 0,
            },
        );
    }

    pub fn note_fader(&self, diagnostics: &mut telemetry::Ring) {
        diagnostics.changed(
            telemetry::Signal::Fader,
            DiagnosticEvent::Fader {
                gain: self.gain_target,
                deemphasis: self.deemphasis,
                soft: self.ssf,
            },
        );
    }

    pub fn tick(&mut self, toc: &CdToc) -> Result<bool, Unknown> {
        let edge = self.deadline().expect("scheduled drive event");
        if self.sector == Some(edge) {
            match self.state {
                1 => {
                    self.pos += 1;
                    if self.pos >= toc.lead_out() {
                        self.state = 12;
                    }
                }
                2 if self.seek_left > 0 => {
                    self.seek_left -= 1;
                    if self.seek_left == 0 {
                        self.pos = self.target;
                        self.state = self.after_seek;
                    }
                }
                3 if self.after_seek == 8 => {
                    self.pos = self.pos.saturating_add(30).min(toc.lead_out());
                    if self.pos == toc.lead_out() {
                        self.state = 12;
                    }
                }
                3 => self.pos = self.pos.saturating_sub(30),
                _ => {}
            }
            self.sector = if matches!(self.state, 1..=3) {
                edge.checked_add(PERIOD)
            } else {
                None
            };
            self.audio = self.state == 1
                && toc
                    .track(self.pos)
                    .checked_sub(1)
                    .is_some_and(|i| !toc.tracks()[i].data);
            return Ok(false);
        }
        if self.nibble == 0 {
            if self.sending {
                self.command(toc)?;
                self.commanded = true;
                let op = self.tx[0];
                let valid = self.tx[1] == 0 && self.tx[9] == checksum(&self.tx);
                if valid && op == 1 && self.state != 5 {
                    self.packet = [0; 10];
                    self.packet[9] = 15;
                    self.audio = false;
                } else if valid
                    && toc.tracks().is_empty()
                    && (matches!(op, 0..=2) || matches!(op, 6..=0xa) && self.state != 5)
                {
                    if self.state != 5 {
                        self.state = 11;
                    }
                    if op == 1 {
                        self.packet = [0; 10];
                    }
                    self.packet[0] = self.state;
                    self.packet[9] = checksum(&self.packet);
                    self.audio = false;
                } else if valid && op == 0 {
                    self.refresh_reply(toc)?;
                } else {
                    self.report(toc)?;
                }
                let close = valid && op == 0xc;
                self.sector = if matches!(self.state, 1..=3) {
                    (edge / PERIOD + 1).checked_mul(PERIOD)
                } else {
                    None
                };
                if close {
                    self.packet[0] = 0; // CB §7: stopped once on a guest close.
                    self.packet[9] = checksum(&self.packet);
                }
                self.sending = false;
            } else if self.commanded {
                self.refresh_reply(toc)?;
            }
            self.receiving = true;
        }
        let i = usize::from(self.nibble);
        if self.receiving {
            self.rx[i] = self.packet[i];
        }
        let irq = self.receiving && i == 7;
        self.nibble = (self.nibble + 1) % 10;
        let spacing = if self.nibble == 0 {
            self.receiving = false;
            if self.commanded && toc.tracks().is_empty() && self.packet[0] == 0 {
                self.packet[0] = 11;
                self.packet[9] = checksum(&self.packet);
            }
            PERIOD - 9 * STEP
        } else {
            STEP
        };
        self.next = edge.checked_add(spacing);
        Ok(irq)
    }
    pub fn delivery(&self, toc: &CdToc) -> Option<u32> {
        if self.sector.is_none() || self.sector != self.deadline() {
            return None;
        }
        let pos = match self.state {
            1 => self.pos + 1,
            2 if self.seek_left == 1 && self.after_seek == 1 => self.target,
            _ => return None,
        };
        (pos < toc.lead_out()).then_some(pos)
    }
    pub fn deadline(&self) -> Option<u64> {
        match (self.sector, self.next) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        }
    }
    fn first_exchange(first_drive: u64) -> Option<u64> {
        let frame = first_drive.saturating_sub(FIRST).div_ceil(PERIOD);
        frame.checked_mul(PERIOD).and_then(|v| v.checked_add(FIRST))
    }

    pub const fn pac_clock(&self) -> bool {
        self.hock
    }

    pub const fn pac_reply_pending(&self) -> bool {
        self.hock && self.sending
    }

    // The PAC bridge owns movement. The mailbox consumes a pending request
    // and publishes its reply on the independently clocked service edge.
    pub fn pac_reply(&mut self, toc: &CdToc, state: u8, aba: i32) -> Result<bool, Unknown> {
        if !self.pac_reply_pending() {
            return Ok(false);
        }
        self.state = state;
        self.pos = u32::try_from(aba.max(0)).unwrap();
        let packet = self.tx;
        if packet[9] != checksum(&packet) {
            self.state = 6;
        } else if packet[1] != 0 {
            self.state = 7;
        } else if packet[0] == 2 {
            self.format = packet[3];
            self.track_query = packet[4] * 10 + packet[5];
        }
        self.report(toc)?;
        self.rx = self.packet;
        self.sending = false;
        self.commanded = true;
        Ok(true)
    }

    pub fn power_pac(first_drive: u64) -> Self {
        let mut cdd = Self::power(&CdToc::default());
        cdd.next = Self::first_exchange(first_drive);
        cdd.hock = cdd.next.is_some();
        cdd
    }

    pub fn power(toc: &CdToc) -> Self {
        Self {
            tx: [15; 10],
            rx: [0, 0, 0, 0, 0, 0, 0, 0, 0, 15],
            packet: [0, 0, 0, 0, 0, 0, 0, 0, 0, 15],
            hock: false,
            sending: false,
            receiving: false,
            ssf: false,
            deemphasis: 0,
            gain_target: 1024,
            nibble: 0,
            state: if toc.tracks().is_empty() { 11 } else { 9 },
            format: 0,
            track_query: 0,
            pos: 150,
            target: 0,
            seek_left: 0,
            after_seek: 0,
            audio: false,
            next: None,
            commanded: false,
            sector: None,
        }
    }
}

/// State seeding for the assembly tests in `top-core`, which cut a machine at
/// drive edges a guest program would take long to reach. Not device
/// operations: no production code may call these.
#[doc(hidden)]
impl Cdd {
    /// The next drive edge at `edge` acquires `pos` and plays.
    pub fn acquiring(&mut self, pos: u32, edge: u64) {
        self.target = pos;
        self.state = 2;
        self.seek_left = 1;
        self.after_seek = 1;
        self.sector = Some(edge);
    }
    /// Enables the mailbox with its next RS0 at `edge`, optionally with a
    /// complete packet waiting to be taken there.
    pub fn seed_exchange(&mut self, edge: u64, packet: Option<[u8; 10]>) {
        (self.hock, self.next) = (true, Some(edge));
        if let Some(packet) = packet {
            (self.tx, self.sending) = (packet, true);
        }
    }
    /// Takes `packet` at once, then schedules the next sector edge.
    pub fn seed_command(
        &mut self,
        toc: &CdToc,
        packet: [u8; 10],
        sector: Option<u64>,
    ) -> Result<(), Unknown> {
        self.tx = packet;
        self.command(toc)?;
        self.sector = sector;
        Ok(())
    }
    /// Sector edges left before a seek completes.
    pub fn seek_left(&self) -> u8 {
        self.seek_left
    }
    /// Index of the next status nibble.
    pub fn reply_nibble(&self) -> u8 {
        self.nibble
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use top_bus::{CycleKind, Size};
    use top_disc::CdTrack;

    fn send(drive: &mut Cdd, mut packet: [u8; 10], strict: bool) -> Result<(), Unknown> {
        packet[9] = checksum(&packet);
        for (i, pair) in packet.chunks_exact(2).enumerate() {
            let req = CycleReq {
                kind: CycleKind::Write,
                size: Size::Word,
                data: u32::from(pair[0]) * 256 + u32::from(pair[1]),
                ..CycleReq::default()
            };
            drive.register(0x42 + 2 * u32::try_from(i).unwrap(), &req, 0, strict)?;
        }
        Ok(())
    }

    /// Pins the U-0019 profile phases in absolute drive edges: the
    /// Play/Exact gate cannot see a phase change both modes share.
    #[test]
    fn exchange_phase_nibble_spacing_and_irq_nibble_are_absolute() {
        let toc = CdToc::new(
            alloc::vec![CdTrack {
                start: 0,
                index_one: 150,
                data: true
            }]
            .into_boxed_slice(),
            200,
        )
        .unwrap();
        let hock = CycleReq {
            kind: CycleKind::Write,
            size: Size::Word,
            data: 4,
            ..CycleReq::default()
        };
        for (enable_at, rs0) in [(0, 121_600), (121_600, 121_600), (121_601, 347_392)] {
            let mut drive = Cdd::power(&toc);
            assert_eq!(drive.deadline(), None); // The loaded TOC needs no sector tick.
            drive.register(0x36, &hock, enable_at, false).unwrap();
            for frame in 0..2 {
                for k in 0..10 {
                    let edge = rs0 + frame * 225_792 + k * 616;
                    assert_eq!(drive.deadline(), Some(edge), "RS{k}, frame {frame}");
                    assert_eq!(drive.tick(&toc), Ok(k == 7), "RS{k}, frame {frame}");
                }
            }
        }
    }

    #[test]
    fn seek_acquires_the_audio_track_with_host_clock_disabled() {
        let toc = CdToc::new(
            alloc::vec![
                CdTrack {
                    start: 0,
                    index_one: 150,
                    data: true
                },
                CdTrack {
                    start: 166,
                    index_one: 169,
                    data: false
                }
            ]
            .into_boxed_slice(),
            177,
        )
        .unwrap();
        let mut drive = Cdd::power(&toc);
        let control = |data| CycleReq {
            kind: CycleKind::Write,
            size: Size::Word,
            data,
            ..CycleReq::default()
        };
        drive.register(0x36, &control(4), 0, false).unwrap();
        let seek = [3, 0, 0, 0, 0, 2, 1, 9, 0, 0];
        assert_eq!(send(&mut drive, seek, true), Err(Unknown::Seek));
        send(&mut drive, seek, false).unwrap();
        drive.tick(&toc).unwrap(); // TC9 accepted at first exchange
        assert_eq!((drive.state, drive.packet[1]), (2, 15));
        drive.register(0x36, &control(0), 0, false).unwrap();
        drive.register(0x34, &control(2), 0, false).unwrap();
        for n in 1..=12 {
            assert_eq!(drive.deadline(), Some(n * PERIOD));
            drive.tick(&toc).unwrap();
            assert_eq!(drive.audio, n == 12);
        }
        assert_eq!((drive.pos, drive.state), (169, 1));
        drive.tick(&toc).unwrap();
        assert_eq!(drive.pos, 170);
    }

    /// `crates/top-mcd/src/cdd.rs` §7.1: consensus initial/poll/report packets; stop is single-source G.
    #[test]
    fn no_disc_exchanges_are_command_replies_and_reset_zeroes_them() {
        let toc = CdToc::default();
        let control = CycleReq {
            kind: CycleKind::Write,
            size: Size::Word,
            data: 4,
            ..CycleReq::default()
        };
        let exchange = |drive: &mut Cdd| {
            for _ in 0..10 {
                drive.tick(&toc).unwrap();
            }
            drive.rx
        };
        let zero = [0, 0, 0, 0, 0, 0, 0, 0, 0, 15];
        let empty = [11, 0, 0, 0, 0, 0, 0, 0, 0, 4];
        let mut drive = Cdd::power(&toc);
        drive.register(0x36, &control, 0, false).unwrap();
        assert_eq!(exchange(&mut drive), zero);
        assert_eq!(exchange(&mut drive), zero);
        send(&mut drive, [0; 10], false).unwrap();
        assert_eq!(exchange(&mut drive), empty);
        assert_eq!(exchange(&mut drive), empty);
        let mut report = [0; 10];
        report[0] = 2;
        report[3] = 4;
        send(&mut drive, report, false).unwrap();
        assert_eq!(exchange(&mut drive), empty);
        // Poll/report preserve the prior payload rather than fabricate a TOC.
        drive.packet = [11, 3, 1, 2, 3, 4, 5, 6, 7, 0];
        drive.packet[9] = checksum(&drive.packet);
        let previous = drive.packet;
        send(&mut drive, report, false).unwrap();
        assert_eq!(exchange(&mut drive), previous);
        send(&mut drive, [0; 10], false).unwrap();
        assert_eq!(exchange(&mut drive), previous);
        let mut stop = [0; 10];
        stop[0] = 1;
        send(&mut drive, stop, false).unwrap();
        assert_eq!(exchange(&mut drive), zero);
        assert_eq!(exchange(&mut drive), empty);
        drive.reset(&toc);
        drive.register(0x36, &control, 10 * PERIOD, false).unwrap();
        assert_eq!(exchange(&mut drive), zero);
    }

    fn fixture_toc() -> CdToc {
        let t = |start, index_one, data| CdTrack {
            start,
            index_one,
            data,
        };
        let tracks = alloc::vec![t(0, 150, true), t(158, 160, true), t(166, 169, false)];
        CdToc::new(tracks.into_boxed_slice(), 177).unwrap()
    }

    /// `crates/top-mcd/src/cdd.rs` §7.1: reset packets, loaded STOP and TOC replies.
    #[test]
    fn loaded_disc_reports_toc_after_first_command_and_after_stop() {
        let toc = fixture_toc();
        let mut drive = Cdd::power(&toc);
        let control = CycleReq {
            kind: CycleKind::Write,
            size: Size::Word,
            data: 4,
            ..CycleReq::default()
        };
        let exchange = |drive: &mut Cdd| {
            for _ in 0..10 {
                assert_eq!(drive.deadline(), drive.next);
                drive.tick(&toc).unwrap();
            }
            drive.rx
        };
        for first in [0, 10 * PERIOD] {
            if first != 0 {
                drive.reset(&toc);
            }
            drive.register(0x36, &control, first, false).unwrap();
            let zero = [0, 0, 0, 0, 0, 0, 0, 0, 0, 15];
            assert_eq!(exchange(&mut drive), zero);
            assert_eq!(exchange(&mut drive), zero);
            send(&mut drive, [0; 10], false).unwrap();
            let reading_toc = [9, 0, 0, 0, 0, 0, 0, 0, 0, 6];
            assert_eq!(exchange(&mut drive), reading_toc);
            assert_eq!(exchange(&mut drive), reading_toc);

            // The BIOS asks for count, lead-out and track start in this order.
            for (format, track, expected) in [
                (4, 0, [9, 4, 0, 1, 0, 3, 0, 0, 0, 14]),
                (3, 0, [9, 3, 0, 0, 0, 2, 2, 7, 0, 8]),
                (5, 1, [9, 5, 0, 0, 0, 2, 8, 0, 1, 6]),
            ] {
                send(&mut drive, [2, 0, 0, format, 0, track, 0, 0, 0, 0], false).unwrap();
                assert_eq!(exchange(&mut drive), expected);
                send(&mut drive, [0; 10], false).unwrap();
                assert_eq!(exchange(&mut drive), expected);
            }

            send(&mut drive, [1, 0, 0, 0, 0, 0, 0, 0, 0, 0], false).unwrap();
            assert_eq!(exchange(&mut drive), zero);
            assert_eq!(exchange(&mut drive), reading_toc);
        }
    }

    /// One data track whose lead-out lies beyond every BCD bound under test.
    fn long_toc() -> CdToc {
        let track = CdTrack {
            start: 0,
            index_one: 150,
            data: true,
        };
        CdToc::new(alloc::vec![track].into_boxed_slice(), 400_000).unwrap()
    }

    /// `crates/top-mcd/src/cdd.rs` "Report formats" (consensus rows) and the rule that all
    /// ten nibbles sum to F modulo 16.
    #[test]
    fn report_payloads_follow_the_spec_table() {
        let toc = fixture_toc();
        let mut drive = Cdd::power(&toc);
        let mut report = |state, pos, format, track| {
            (drive.state, drive.pos, drive.format, drive.track_query) = (state, pos, format, track);
            drive.report(&toc).unwrap();
            let sum: u32 = drive.packet.iter().map(|&n| u32::from(n)).sum();
            assert_eq!(sum % 16, 15, "checksum of {:?}", drive.packet);
            (drive.packet, drive.audio)
        };
        // Absolute MSF; RS8 bit 2 marks data. D/M follows playing audio.
        assert_eq!(report(1, 169, 0, 0), ([1, 0, 0, 0, 0, 2, 1, 9, 0, 2], true));
        assert_eq!(report(1, 160, 0, 0).0[..9], [1, 0, 0, 0, 0, 2, 1, 0, 4]);
        assert!(!report(4, 169, 0, 0).1);
        // Track-relative magnitude from INDEX 01, counting down in the pregap.
        assert_eq!(report(4, 167, 1, 0).0[..9], [4, 1, 0, 0, 0, 0, 0, 2, 0]);
        assert_eq!(report(1, 176, 1, 0).0[..9], [1, 1, 0, 0, 0, 0, 0, 7, 0]);
        // The materialized initial gap belongs to track 1; later tracks
        // start at INDEX 00, and lead-out reports AA.
        assert_eq!(report(0, 100, 2, 0).0[..4], [0, 2, 0, 1]);
        assert_eq!(report(0, 158, 2, 0).0[..4], [0, 2, 0, 2]);
        assert_eq!(report(12, 177, 2, 0).0[..4], [12, 2, 10, 10]);
        // Lead-out MSF, then first and last track.
        assert_eq!(report(0, 150, 3, 0).0[..9], [0, 3, 0, 0, 0, 2, 2, 7, 0]);
        assert_eq!(report(0, 150, 4, 0).0[..9], [0, 4, 0, 1, 0, 3, 0, 0, 0]);
        // INDEX 01 of a requested track; RS6 bit 3 marks data, RS8 repeats
        // the units digit, and an absent track reports format F.
        assert_eq!(report(0, 150, 5, 2).0[..9], [0, 5, 0, 0, 0, 2, 9, 0, 2]);
        assert_eq!(report(0, 150, 5, 3).0[..9], [0, 5, 0, 0, 0, 2, 1, 9, 3]);
        assert_eq!(report(0, 150, 5, 4).0[1], 15);
        assert_eq!(report(0, 150, 6, 0).0[..9], [0, 6, 0, 0, 0, 0, 0, 0, 0]);
        // Position unavailable while seeking, open, reading TOC or empty.
        for state in [2, 5, 9, 11] {
            assert_eq!(report(state, 150, 0, 0).0[1], 15, "state {state}");
        }
    }

    fn exec(toc: &CdToc, state: u8, pos: u32, mut tx: [u8; 10]) -> Cdd {
        let mut drive = Cdd::power(toc);
        (drive.state, drive.pos, drive.seek_left) = (state, pos, 5);
        tx[9] = checksum(&tx);
        drive.tx = tx;
        drive.command(toc).unwrap();
        drive
    }

    #[test]
    fn host_tray_events_publish_at_rs0_without_tearing_an_in_flight_reply() {
        let toc = fixture_toc();
        let mut drive = Cdd::power(&toc);
        drive
            .register(
                0x36,
                &CycleReq {
                    kind: CycleKind::Write,
                    size: Size::Word,
                    data: 4,
                    ..CycleReq::default()
                },
                0,
                false,
            )
            .unwrap();
        drive.commanded = true;
        for _ in 0..5 {
            drive.tick(&toc).unwrap();
        }
        let prior = drive.packet;
        drive.tray(&toc, true);
        for _ in 5..10 {
            drive.tick(&toc).unwrap();
        }
        assert_eq!(drive.rx, prior);
        for _ in 0..10 {
            drive.tick(&toc).unwrap();
        }
        assert_eq!(drive.rx[0], 5);
        assert_eq!(drive.rx[9], checksum(&drive.rx));
        let open = drive.packet;
        for _ in 0..5 {
            drive.tick(&toc).unwrap();
        }
        let empty = CdToc::default();
        drive.tray(&empty, false);
        for _ in 5..10 {
            drive.tick(&empty).unwrap();
        }
        assert_eq!(drive.rx, open);
        for _ in 0..10 {
            drive.tick(&empty).unwrap();
        }
        assert_eq!(drive.rx[0], 11);
        assert_eq!(&drive.rx[1..9], &open[1..9]);
        assert_eq!(drive.rx[9], checksum(&drive.rx));
    }

    /// `crates/top-mcd/src/cdd.rs` "Command and status space"; the error states are the
    /// U-0019 placeholder recovery.
    /// `crates/top-mcd/src/cdd.rs` §3.2: instant host mechanism, fresh TOC on close (single-source G).
    #[test]
    fn host_tray_mutes_stops_and_reads_the_selected_toc_again() {
        let first = fixture_toc();
        let second = long_toc();
        let mut drive = Cdd::power(&first);
        drive.state = 1;
        drive.audio = true;
        drive.pos = 169;
        drive.tray(&first, true);
        assert!(!drive.audio);
        assert!(drive.sector.is_none());
        drive.reset(&first);
        assert_eq!(drive.state, 5);
        assert!(!drive.commanded);
        assert_eq!(drive.packet, [0, 0, 0, 0, 0, 0, 0, 0, 0, 15]);
        drive.report(&first).unwrap();
        assert_eq!(drive.packet[0], 5);
        let head = drive.pos;
        for op in [0, 1, 2, 3, 4, 6, 7, 8, 9, 10] {
            let mut command = [0; 10];
            command[0] = op;
            send(&mut drive, command, false).unwrap();
            drive.tx[9] = checksum(&drive.tx);
            drive.command(&first).unwrap();
            assert_eq!((drive.state, drive.pos), (5, head));
            drive.sending = false;
        }
        drive.tx = [15; 10]; // malformed packets cannot close a physical open tray
        drive.command(&first).unwrap();
        assert_eq!(drive.state, 5);
        drive.tray(&second, false);
        assert_eq!(drive.state, 9);
        assert_eq!(drive.deadline(), None);
        drive.format = 3;
        drive.report(&second).unwrap();
        let mut expected = [0; 6];
        msf(&mut expected, second.lead_out());
        assert_eq!(drive.packet[2..8], expected);
        drive.tray(&second, true);
        drive.tray(&CdToc::default(), false);
        assert_eq!((drive.state, drive.sector, drive.audio), (11, None, false));
    }

    #[test]
    fn commands_follow_the_spec_table() {
        let toc = fixture_toc();
        let long = long_toc();
        let state =
            |toc: &CdToc, state: u8, pos: u32, tx: [u8; 10]| exec(toc, state, pos, tx).state;
        let mut damaged = exec(&toc, 1, 160, [0; 10]);
        damaged.tx[9] ^= 1;
        damaged.command(&toc).unwrap();
        assert_eq!(damaged.state, 6);
        assert_eq!(state(&toc, 1, 160, [0, 1, 0, 0, 0, 0, 0, 0, 0, 0]), 7);
        let stop = exec(&toc, 2, 160, [1, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
        assert_eq!((stop.state, stop.seek_left), (9, 0));
        let select = exec(&toc, 0, 150, [2, 0, 0, 5, 1, 2, 0, 0, 0, 0]);
        assert_eq!((select.format, select.track_query), (5, 12));
        for (op, after) in [(3, 1), (4, 4)] {
            let seek = exec(&toc, 0, 150, [op, 0, 0, 0, 0, 2, 1, 9, 0, 0]);
            let got = (seek.state, seek.target, seek.after_seek, seek.seek_left);
            assert_eq!(got, (2, 169, after, 12));
        }
        // Invalid BCD, seconds, frames, lead-out and an open tray are rejected.
        for tx in [
            [3, 0, 0, 0, 0, 2, 1, 10, 0, 0],
            [3, 0, 0, 0, 6, 0, 0, 0, 0, 0],
            [3, 0, 0, 0, 0, 0, 7, 5, 0, 0],
        ] {
            assert_eq!(state(&long, 0, 150, tx), 7, "{tx:?}");
        }
        assert_eq!(state(&toc, 0, 150, [3, 0, 0, 0, 0, 2, 2, 7, 0, 0]), 7);
        assert_eq!(state(&toc, 5, 150, [3, 0, 0, 0, 0, 2, 1, 9, 0, 0]), 5);
        // Reaffirm a seek-to-pause without losing its destination or countdown.
        let mut seeking = exec(&toc, 1, 200, [4, 0, 0, 0, 0, 1, 7, 0, 0, 0]);
        seeking.tx = [6, 0, 0, 0, 0, 0, 0, 0, 0, 9];
        seeking.command(&toc).unwrap();
        assert_eq!(
            (
                seeking.state,
                seeking.target,
                seeking.after_seek,
                seeking.seek_left
            ),
            (2, 145, 4, 12)
        );
        seeking.sector = Some(0);
        for _ in 0..12 {
            seeking.tick(&toc).unwrap();
        }
        assert_eq!((seeking.state, seeking.pos, seeking.sector), (4, 145, None));

        // The usual play/pause commands still apply in settled states.
        assert_eq!(state(&toc, 1, 160, [6, 0, 0, 0, 0, 0, 0, 0, 0, 0]), 4);
        assert_eq!(state(&toc, 4, 160, [7, 0, 0, 0, 0, 0, 0, 0, 0, 0]), 1);
        let scan = exec(&toc, 0, 160, [9, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
        assert_eq!((scan.state, scan.after_seek), (3, 9));
        assert_eq!(state(&toc, 5, 160, [8, 0, 0, 0, 0, 0, 0, 0, 0, 0]), 5);
        assert_eq!(state(&toc, 5, 160, [12, 0, 0, 0, 0, 0, 0, 0, 0, 0]), 9);
        let empty = CdToc::default();
        assert_eq!(state(&empty, 5, 150, [12, 0, 0, 0, 0, 0, 0, 0, 0, 0]), 11);
        let open = exec(&toc, 2, 160, [13, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
        assert_eq!((open.state, open.seek_left), (5, 0));
    }

    /// One sector per frame while playing, lead-out on the last frame, the
    /// single-source G scan step of 30 sectors, and idle TOC timing.
    #[test]
    fn sector_clock_moves_the_head() {
        let toc = fixture_toc();
        let long = long_toc();
        let at = |toc: &CdToc, state: u8, after_seek: u8, pos: u32| {
            let mut drive = Cdd::power(toc);
            (drive.state, drive.after_seek, drive.pos) = (state, after_seek, pos);
            drive.sector = Some(0);
            drive.tick(toc).unwrap();
            drive
        };
        let play = at(&toc, 1, 0, 175);
        assert_eq!(
            (play.pos, play.state, play.sector, play.audio),
            (176, 1, Some(PERIOD), true)
        );
        let end = at(&toc, 1, 0, 176);
        assert_eq!((end.pos, end.state, end.sector), (177, 12, None));
        assert_eq!(at(&long, 3, 8, 150).pos, 180);
        assert_eq!(at(&long, 3, 9, 300).pos, 270);
        let scan_end = at(&toc, 3, 8, 160);
        assert_eq!(
            (scan_end.pos, scan_end.state, scan_end.audio),
            (177, 12, false)
        );
        // The guest close acknowledges once, without starting the sector clock.
        let mut close = Cdd::power(&toc);
        (close.state, close.hock, close.next, close.sending) = (5, true, Some(FIRST), true);
        close.tx = [12, 0, 0, 0, 0, 0, 0, 0, 0, 0];
        close.tx[9] = checksum(&close.tx);
        assert_eq!(close.tick(&toc), Ok(false));
        assert_eq!((close.state, close.sector, close.packet[0]), (9, None, 0));
        // DRS falls after RS9 until the next exchange.
        for _ in 1..10 {
            assert!(close.receiving);
            close.tick(&toc).unwrap();
        }
        assert!(!close.receiving);
        assert_eq!(close.deadline(), Some(FIRST + PERIOD));
        close.tick(&toc).unwrap();
        assert_eq!(close.packet[0], 9);
    }

    /// `$FF8036` and the command words (H pp. 32-33, SDM, official).
    #[test]
    fn mailbox_control_and_command_registers() {
        let toc = fixture_toc();
        let req = |kind, size, addr, data| CycleReq {
            kind,
            size,
            addr,
            data,
            ..CycleReq::default()
        };
        let write = |data| req(CycleKind::Write, Size::Word, 0, data);
        let read = req(CycleKind::Read, Size::Word, 0, 0);
        let mut drive = Cdd::power(&toc);
        (drive.audio, drive.sending, drive.receiving) = (true, true, true);
        assert_eq!(drive.register(0x36, &read, 0, false), Ok(3));
        drive.register(0x36, &write(4), 0, false).unwrap();
        assert!(
            !drive.sending && !drive.receiving,
            "writing 0 terminates DTS and DRS"
        );
        drive.receiving = true;
        assert_eq!(drive.register(0x36, &write(6), 0, false), Ok(6));
        assert!(drive.receiving);
        drive.audio = false;
        assert_eq!(drive.register(0x36, &read, 0, false), Ok(0x106));
        drive.nibble = 5;
        assert_eq!(drive.register(0x36, &write(0), 0, true), Err(Unknown::Cdd));
        drive.register(0x36, &write(0), 0, false).unwrap();
        assert_eq!(
            (drive.nibble, drive.next, drive.receiving),
            (0, None, false)
        );
        // SSF is bit 1 of the fader word.
        drive.register(0x34, &write(2), 0, false).unwrap();
        assert!(drive.ssf);
        drive.register(0x34, &write(1), 0, false).unwrap();
        assert!(!drive.ssf);
        // One nibble per byte lane; only a low-byte TC9 write sends.
        drive.register(0x42, &write(0xffff), 0, false).unwrap();
        assert_eq!(drive.tx[..2], [15, 15]);
        drive.register(0x42, &write(0), 0, false).unwrap();
        let upper = req(CycleKind::Write, Size::Byte, 0xff_804a, 0);
        drive.register(0x4a, &upper, 0, false).unwrap();
        assert!(!drive.sending);
        for (tc0, tc3) in [(5, 0), (2, 7)] {
            drive.tx[0] = tc0;
            drive.tx[3] = tc3;
            assert_eq!(drive.register(0x4a, &write(0), 0, false), Err(Unknown::Cdd));
        }
        drive.tx[0] = 4;
        assert_eq!(drive.register(0x4a, &write(0), 0, true), Err(Unknown::Seek));
        drive.register(0x4a, &write(0), 0, false).unwrap();
        assert!(drive.sending);
        assert_eq!(drive.register(0x42, &write(0), 0, false), Err(Unknown::Cdd));
    }

    fn write(data: u16) -> CycleReq {
        CycleReq {
            kind: CycleKind::Write,
            size: Size::Word,
            data: u32::from(data),
            ..CycleReq::default()
        }
    }
    fn packet(op: u8, pos: u32) -> [u8; 10] {
        let mut tx = [0; 10];
        tx[0] = op;
        msf(&mut tx[2..8], pos);
        tx[9] = checksum(&tx);
        tx
    }
    /// One audio track with three program frames.
    fn audio_toc() -> CdToc {
        let track = CdTrack {
            start: 0,
            index_one: 150,
            data: false,
        };
        CdToc::new(alloc::vec![track].into_boxed_slice(), 153).unwrap()
    }

    /// HOCK and a scheduled exchange go together; the seek continuation is
    /// play, pause or scan.
    #[test]
    fn validation_rejects_an_unscheduled_mailbox_and_an_unknown_seek_continuation() {
        let mut drive = Cdd::power(&fixture_toc());
        drive.seed_exchange(80, None);
        assert!(drive.valid());
        for forge in [|d: &mut Cdd| d.next = None, |d: &mut Cdd| d.after_seek = 2] {
            let mut image = drive;
            forge(&mut image);
            assert!(!image.valid());
        }
    }

    /// No-move is consensus G/A; paused/mute follows G (§6).
    #[test]
    fn track_jump_pauses_without_moving_and_strict_keeps_its_stop() {
        let toc = audio_toc();
        for state in [0, 1, 2, 3, 4] {
            let mut d = Cdd::power(&toc);
            (d.state, d.pos, d.audio, d.seek_left) = (state, 151, true, 7);
            d.tx = packet(10, 0);
            d.register(0x4a, &write(u16::from(d.tx[9])), 0, false)
                .unwrap();
            (d.hock, d.next) = (true, Some(80));
            d.sector = None;
            d.tick(&toc).unwrap();
            assert_eq!((d.state, d.pos, d.audio, d.seek_left), (4, 151, false, 0));
            assert_eq!((d.packet[0], d.packet[9]), (4, checksum(&d.packet)));
            let mut strict = Cdd::power(&toc);
            strict.tx = packet(10, 0);
            assert_eq!(strict.register(0x4a, &write(0), 0, true), Err(Unknown::Cdd));
        }
    }

    /// prior discussion: adopted admission policy, not a measured mechanism boundary.
    #[test]
    fn track_jump_keeps_an_open_tray_and_preserves_no_disc_reply_payload() {
        let disc = audio_toc();
        let empty = CdToc::default();
        for (toc, state, expected) in [
            (&disc, 5, 5),
            (&empty, 5, 5),
            (&empty, 11, 11),
            (&empty, 0, 11),
        ] {
            let mut d = Cdd::power(toc);
            (d.state, d.pos, d.seek_left) = (state, 151, 0);
            d.packet = [11, 3, 1, 2, 3, 4, 5, 6, 7, 0];
            let payload = d.packet[1..9].to_vec();
            d.tx = packet(0xa, 0);
            d.register(0x4a, &write(u16::from(d.tx[9])), 0, false)
                .unwrap();
            (d.hock, d.next, d.sector) = (true, Some(80), None);
            d.tick(toc).unwrap();
            assert_eq!(
                (d.state, d.pos, d.packet[0], d.audio),
                (expected, 151, expected, false)
            );
            assert_eq!(d.packet[9], checksum(&d.packet));
            if expected == 11 {
                assert_eq!(d.packet[1..9], payload);
            }
            let read = CycleReq::default();
            assert_ne!(d.register(0x36, &read, 0, false).unwrap() & 0x100, 0);
        }
    }

    /// The latency curve is single-source G (`crates/top-mcd/src/cdd.rs` §4.1), shared by MSU-MD.
    #[test]
    fn seek_latency_vectors_count_report_periods_in_both_directions() {
        let toc = CdToc::new(
            alloc::vec![CdTrack {
                start: 0,
                index_one: 150,
                data: true
            }]
            .into_boxed_slice(),
            449_999,
        )
        .unwrap();
        for (from, to, reports) in [
            (150, 150, 12),
            (150, 151, 12),
            (150, 2400, 13),
            (150, 270_150, 132),
            (270_150, 150, 132),
            (150, 449_998, 211),
        ] {
            for (op, after) in [(3, 1), (4, 4)] {
                let mut d = Cdd::power(&toc);
                d.pos = from;
                d.tx = packet(op, to);
                d.command(&toc).unwrap();
                assert_eq!(d.seek_left, reports);
                for i in 1..=reports {
                    d.sector = Some(u64::from(i) * PERIOD);
                    d.tick(&toc).unwrap();
                    assert_eq!(d.state, if i == reports { after } else { 2 });
                    assert_eq!(d.pos, if i == reports { to } else { from });
                }
            }
        }
    }

    #[test]
    fn pregap_relative_countdown_uses_timeline_for_stored_and_virtual_gaps() {
        // Storage provenance is irrelevant to the normalized timeline: two
        // INDEX 00 intervals, one per storage case from `crates/top-content/src/disc/stream.rs` S7.
        let toc = CdToc::new(
            alloc::vec![
                CdTrack {
                    start: 0,
                    index_one: 150,
                    data: true
                },
                CdTrack {
                    start: 200,
                    index_one: 350,
                    data: false
                },
                CdTrack {
                    start: 400,
                    index_one: 550,
                    data: false
                },
            ]
            .into_boxed_slice(),
            600,
        )
        .unwrap();
        for start in [200, 400] {
            let mut d = Cdd::power(&toc);
            (d.state, d.format) = (4, 1);
            for (position, expected) in [
                (start, [0, 0, 0, 2, 0, 0]),
                (start + 149, [0, 0, 0, 0, 0, 1]),
                (start + 150, [0; 6]),
                (start + 151, [0, 0, 0, 0, 0, 1]),
            ] {
                d.pos = position;
                d.report(&toc).unwrap();
                assert_eq!(d.packet[2..8], expected);
            }
        }
    }

    /// Sends `command` to an idle mailbox and returns the ten reply nibbles.
    fn transact(drive: &mut Cdd, toc: &CdToc, command: [u8; 10]) -> [u8; 10] {
        send(drive, command, false).unwrap();
        loop {
            drive.tick(toc).unwrap();
            if drive.nibble == 0 && !drive.sending && !drive.receiving {
                return drive.rx;
            }
        }
    }

    /// Double Switch: the BIOS standby rule stops a paused drive, and the
    /// game later pauses the stopped drive before it reads again.
    #[test]
    fn a_stopped_drive_accepts_pause_resume_seek_scan_and_reports() {
        let toc = fixture_toc();
        let op = |n| [n, 0, 0, 0, 0, 0, 0, 0, 0, 0];
        let stopped = || {
            let mut drive = Cdd::power(&toc);
            drive.register(0x36, &write(4), 0, false).unwrap();
            (drive.state, drive.pos) = (4, 165);
            assert_eq!(transact(&mut drive, &toc, op(1))[0], 0);
            assert_eq!(transact(&mut drive, &toc, op(0))[0], 9);
            assert_eq!(drive.sector, None);
            drive
        };
        let mut pause = stopped();
        let paused = [4, 0, 0, 0, 0, 2, 0, 0, 4, 5];
        assert_eq!(transact(&mut pause, &toc, op(6)), paused);
        assert_eq!(transact(&mut pause, &toc, op(0)), paused);
        assert_eq!((pause.sector, pause.audio), (None, false));
        // The game reads again from there.
        let seek = transact(&mut pause, &toc, packet(3, 160));
        assert_eq!((seek[0], pause.after_seek), (2, 1));

        // Resume delivers the first program sector after the head position.
        let mut resume = stopped();
        assert_eq!(transact(&mut resume, &toc, op(7))[0], 1);
        assert!(resume.sector.is_some());
        while resume.sector != resume.deadline() {
            resume.tick(&toc).unwrap();
        }
        assert_eq!(resume.delivery(&toc), Some(151));

        for command in [3, 4] {
            let mut drive = stopped();
            assert_eq!(transact(&mut drive, &toc, packet(command, 160))[0], 2);
        }
        for command in [8, 9] {
            assert_eq!(transact(&mut stopped(), &toc, op(command))[0], 3);
        }
        assert_eq!(transact(&mut stopped(), &toc, op(0xa))[0], 4);
        for format in 3..=5 {
            let report = [2, 0, 0, format, 0, 1, 0, 0, 0, 0];
            let reply = transact(&mut stopped(), &toc, report);
            assert_eq!(reply[..2], [9, format]);
        }
    }

    /// The "Pause, resume and scan" table.
    #[test]
    fn pause_and_resume_follow_the_state_table() {
        let toc = fixture_toc();
        let empty = CdToc::default();
        let after = |toc: &CdToc, state, pos, op| {
            let drive = exec(toc, state, pos, [op, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
            assert_eq!(drive.pos, pos);
            (drive.state, drive.after_seek)
        };
        for (state, pause, resume) in [
            (0, 4, 1),
            (1, 4, 1),
            (3, 4, 1),
            (4, 4, 1),
            (5, 5, 5),
            (6, 4, 1),
            (7, 4, 1),
            (8, 4, 1),
            (9, 4, 1),
        ] {
            assert_eq!(after(&toc, state, 160, 6).0, pause, "pause in {state}");
            assert_eq!(after(&toc, state, 160, 7).0, resume, "resume in {state}");
        }
        assert_eq!(after(&toc, 2, 160, 6), (2, 4));
        assert_eq!(after(&toc, 2, 160, 7), (2, 1));
        assert_eq!(after(&toc, 12, toc.lead_out(), 6).0, 4);
        // Paused or not, there is nothing to play past the lead-out.
        for state in [4, 12] {
            assert_eq!(after(&toc, state, toc.lead_out(), 7).0, 12);
        }
        for op in 6..=10 {
            assert_eq!(after(&empty, 11, 150, op).0, 11);
            assert_eq!(after(&empty, 5, 150, op).0, 5);
        }
        let mut drive = Cdd::power(&empty);
        drive.register(0x36, &write(4), 0, false).unwrap();
        for op in 6..=10 {
            let reply = transact(&mut drive, &empty, [op, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
            assert_eq!(reply, [11, 0, 0, 0, 0, 0, 0, 0, 0, 4]);
            assert!(drive.valid_without_disc());
        }
    }
}
