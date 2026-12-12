<!-- SPDX-License-Identifier: MPL-2.0 -->
# S-MCD-CD — Mega CD optical drive, CDC and CD audio

- System / chip: `mcd` / Mega CD drive: LC8951 CDC, CDD MCU, LC7883 DAC/fader, subcode path
- Status: reviewed (R-MCD-CD, 2026-11-30; see review and the revision history at the end)

Stage 1 behaviour spec. Implementation belongs to a different agent. The baseline is a single-speed drive with an LC8951 and LC7883. Keep mechanism and board revision in machine identity. [Gate array](gate-array.md) owns register addresses, lanes, interrupt masks, memory ownership and arbitration. The names below identify transactions at that boundary.

## Evidence key

A citation and confidence preceding a table apply to all its rows unless a row gives an exception. Section numbers for Sanyo refer to the *LC8950 Real-Time Error Correction & Host Interface Processor Design Manual*, **as amended by Appendix E for LC8951** (S). Appendix material describing LC89510 is a different part. H = Sega *Mega-CD Hardware Manual*, ver. 1.0, printed pages. F = Sanyo *LC7883*, serial-control mode and attenuation table. SDM = Sega *Mega-CD Software Development Manual*, register chapter; its register drawings are less damaged in the desk OCR than H's and are used to read bit positions. MM = Sega *Mega-CD Maintenance Manual* (export rev. A), CD-board/host interface section (Japanese text, damaged OCR; only the legible fragments are cited). TB = Sega-CD Technical Bulletins. All of these are indexed under `segaretro-mega-cd-official` in archived project notes references. Note that SDM tells programmers to “refer to the LC89510 (Sanyo) manual” for the CDC registers; the desk documents do not themselves name the CDC part fitted to each board, so the LC8951 baseline is a project assumption backed by G's model table (G cdc.c:72–85) and is part of [U-0210](../../unknowns/U-0210-mcd-cdc-pipeline-reset-revision.md).

| Key | Pinned research reference (paths below are relative to the listed directory) |
|---|---|
| G | [Genesis Plus GX, core/cd_hw](https://github.com/ekeeke/Genesis-Plus-GX/tree/2499cd3e3d1d8b7d0130d8b2825adb4cc608b2c0/core/cd_hw) |
| B | [BlastEm](https://github.com/libretro/blastem/tree/1935a96634f89ff43ee43bcdbeb1d7257c70afdb) |
| A | [ares, ares/md/mcd](https://github.com/ares-emulator/ares/tree/1875ec6ec4942e162b1ac84ed482dc8d960ed69f/ares/md/mcd) |
| K | [Krikzz mcd-verificator, src, pre-migration revision](https://github.com/krikzz/MEGA-PRO/tree/20c883bc043da2cfed0a5c3a1c93275140283504/mcd-verificator/src). Values below are the author's test expectations, not fresh console runs. |
| D | archived project notes, `knowledge/platforms/sega-cd.md`, “One laser”, “Prior art: d32xr” and “Failure modes” sections. |
| E | [ECMA-130, second edition, recording format and error coding](https://ecma-international.org/publications-and-standards/standards/ecma-130/) |

## CDC indexed port

The sub CPU selects AR at CDC mode/address, then accesses the **low data byte** at CDC register data. Each completed data access to 1–F advances the selector once, F wrapping to 0 on the baseline. Address 0 stays selected on reads and writes. A read-modify-write instruction has multiple effects and Sega prohibits using it here. Main host data is a separate port. S §§10–11.2, H pp.26–27, **official**. G cdc.c:72–85 models a five-bit selector on CDX and Wondermega M2, B lc8951.c:90–105 defaults to five bits, **single-source** per model assignment. Extended registers require a revision-specific spec. The gate exposes only CA3–CA0 (SDM, `$FF8004`), so a five-bit selector would be visible to software only through its wrap behaviour; [U-0210](../../unknowns/U-0210-mcd-cdc-pipeline-reset-revision.md).

| AR (hex) | Read | Write / effect |
|---|---|---|
| 0 | COMIN, pop oldest byte of eight-byte command FIFO, FF if empty. Emptying deasserts CMDI. | SBOUT, one status byte toward the host. These chip-level channels serve a different interface from CDD packets. |
| 1 | IFSTAT, bit order 7→0: /CMDI, /DTEI, /DECI, one, /DTBSY, /STBSY, /DTEN, /STEN. Zero indicates asserted. | IFCTRL: CMDIEN, DTEIEN, DECIEN, CMDBK, DTWAI, STWAI, DOUTEN, SOUTEN. First three gate the shared active-low interrupt; pending sources survive masking. Zero in bits 4,3,2 respectively enables command break, waiting for pending status before data, waiting for pending data before status. |
| 2,3 | DBCL, DBCH, remaining count minus one. End indication replicated in high nibble of DBCH at terminal borrow. | Load bits 7:0 then 11:8 of byte count minus one. High nibble of write to 3 ignored. |
| 4,5 | HEAD0,1: BCD minute, second or file, channel | DACL,H: 16-bit transfer source byte address, little-endian register order. |
| 6 | HEAD2: BCD frame or submode | DTTRG: any value starts enabled idle data output. Busy retrigger prohibited by chip protocol. |
| 7 | HEAD3: mode or coding information | DTACK: any value acknowledges DTEI only. |
| 8,9 | PTL,H: current decode block pointer | WAL,H: incoming byte write address. |
| A,B | WAL,H | CTRL0, CTRL1 (below). |
| C,D | STAT0, STAT1 | PTL,H: choose the block for correction. |
| E | STAT2 | Unassigned in baseline register table. Do not infer CTRL2 from the later LC89510 table. |
| F | STAT3; acknowledge DECI on read | RESET: any byte performs internal reset. |

Table evidence: S §§10–11, Appendix E, **official**. The physical wiring of external COMIN/SBOUT handshakes on each Sega board is **unknown** ([U-0210](../../unknowns/U-0210-mcd-cdc-pipeline-reset-revision.md)). G cdc.c:88–118, 745–879 models empty COMIN, zero controls, idle FF IFSTAT, invalid 80 STAT3, HEAD = 00 00 00 01. Treat the last quartet as a **single-source** reset convenience. S §§11.8–11.12 specifies undefined header and write-address contents, controls clear, decoder disabled (**official**). Reset ends active transmission, cancels requests; SRAM data has no established power-on fill ([U-0210](../../unknowns/U-0210-mcd-cdc-pipeline-reset-revision.md)). Distinguish internal reset from writing gate destination, which resets the gate's DMA address; Sega warns destination survives non-power-on reset and directs software to reselect it (H pp.26–27, **official**).

At gate power-on Sega lists CDC mode/address = 0000, the sub interrupt mask = 0000 and CDD control = 0100 (data/mute selected, HOCK/DTS/DRS clear). The CDC data low byte and host latch have unspecified initial data. Keep the reset value of a gate register distinct from the analog volume or physical head position. H, “Initial values of registers after Power ON”, **official**.

### Decoder controls, storage and status

S §§11.8–11.16, 12.5–12.6 and Appendix E pp.104–108, **official**:

| Register | Bits from 7 to 0 and their effect |
|---|---|
| CTRL0 | DECEN master enable; bit 6 unused on LC8951 (EDC is automatic with WRRQ, QRQ or PRQ); E01RQ enables correction of detected errors; AUTORQ selects form from Mode 2 submode; ERAMRQ enables erasure flag reads; WRRQ writes incoming blocks; QRQ and PRQ enable the respective Reed–Solomon passes. |
| CTRL1 | SYIEN inserts periodic block sync; SYDEN accepts input sync; DSCREN descrambles the stream; COWREN permits corrected bytes to be written back; MODRQ selects Mode 1 (0) or Mode 2 (1); FORMRQ selects Form 1 (0) or Form 2 (1) when manual; MBCKRQ inhibits EDAC on raw mode mismatch; SHDREN switches HEAD reads to subheader. |
| STAT0 | Bits 7..0: EDC passed, illegal sync, missing sync, long block, short input word, short block, erasure present, uncorrectable block. A successful check describes the decoded block during valid status. |
| STAT1 | Bits 7..4 flag erroneous minute, second, frame and mode bytes; 3..0 flag erroneous file, channel, submode and coding bytes respectively. |
| STAT2 | Bits 7..4 preview the **next** raw mode: low three raw bits plus a high bit for any raw bit 3..7; an erasure forces the preview to F. Bit 3 is decode mode; bit 2 NOCOR indicates correction inhibited, e.g. Form 2, illegal sync or failed mode check; 1..0 preview next submode byte's erasure and form bit. NOCOR has no useful interpretation with both correction passes disabled. |
| STAT3 | Bit 7 /VALST is low in the valid window; bit 6 WLONG is an input word-clock length indication; bit 5 CBLK means a correction occurred. Read clears the interrupt request. /VALST itself times out at internal sync independently of that read. |

With DECEN clear, stop decoder IRQ production. With DECEN set, WRRQ and both correction requests clear, monitor the incoming header with no RAM write or EDAC. With only WRRQ set, capture and check the block. Combining WRRQ and P/Q requests enables streaming correction. Clearing WRRQ while keeping P/Q enabled repeats correction on the block selected by PT; PT holds. Select either pass independently. Use the valid interval for switching to repeat mode. The monitor header is raw; streaming headers can reflect correction. During startup or a switch from disabled, the input/write/correction pipeline must fill before software can rely on all fields (S §§12.5–12.6 and Appendix E, **official**). Appendix E p.107 (LC8951 decoder-mode table) gives explicit counts under the table: after a transition out of WRRQ=0 or DECEN=0, ignore the first block, and for the second listed transition ignore the first two blocks. The desk OCR is damaged at exactly the words naming the transitions, so the pairing of “one” and “two” with the target modes is **official but not legible**. Treat it as a minimum discard and do not model it as the full answer. First reliable field per transition on the console is [U-0210](../../unknowns/U-0210-mcd-cdc-pipeline-reset-revision.md).

The playable profile publishes monitor status before the next block sync,
using the nominal 2750 µs validity window. This leaves time to arm
WRRQ before the following header. Capture-only status describes the
block just written. In streaming P/Q mode, it captures the incoming
block while completing the preceding full block from CDC RAM. The valid
HEAD, PT and decoder result all describe that preceding block. STAT2 bits
7..4 and bit 0 preview the incoming block's raw mode and submode form bit.
At publication, STAT2 bit 2 (NOCOR) is recomputed from the preceding block's
form and mode mismatch. No corrected-block result is published until a
complete capture is available. The buffering and pointer
meanings follow S §§11.8–11.16, 12.5–12.6 and Appendix E (**official**).
The one-block lag and startup choice are **single-source guest evidence**
from the USA Rev B BIOS trace
with a Mode 1 boot disc. Exact block and interrupt phase for each silicon
and control transition remain [U-0210](../../unknowns/U-0210-mcd-cdc-pipeline-reset-revision.md).

Clearing DECEN releases a pending /DECI immediately: K test_cdc.c:274–278 expects IFSTAT DECI to read inactive right after CTRL0 is written with DECEN clear, and test_cdc_new.c:1270–1274 checks the same after turning the decoder off (**single-source**, author's expectations).

The 16 KiB SRAM is a wrapping byte array, independent of PRG/Word RAM. Physical address is the low 14 bits of a byte pointer. Retain 16-bit register state. WA advances as bytes arrive when writing is enabled. Software must stop writing before relying on WA readback. PT identifies the minute byte at raw offset 12. In the playable profile, the block-end report sets PT to the reported capture's SRAM start plus 12. It uses the block just written in capture-only mode and the preceding capture in streaming P/Q mode, as described above. In a continuous stream the interval from PT to PT+2351 contains bytes 12..2351 of the reported sector then sync bytes 0..11 **of the following sector**. Seven whole blocks would require 16464 bytes. If the consumer falls behind, data is overwritten without FIFO backpressure. For ordinary Mode 1 payload transfer start DAC at PT+4, for XA at PT+12. S §§11.8–11.10, **official** for register and pointer meanings. Installed capacity G cdc.c:514–571 and A cdc.cpp:29–41, **consensus**. PT and WA are separately programmable. Do not derive the live WA from PT at CPU read time. Software must clear DECEN or WRRQ before writing WA, and WA readback is meaningful only after one of them is cleared (S §11.10, **official**).

The four header bytes occupy raw offsets 12..15; duplicated XA subheaders occupy 16..19 and 20..23. Select the first copy independently per byte unless its erasure flag is set, then select the second. If both are flagged select the second and flag the corresponding STAT1 bit. Distinct values alone do not identify a flagged copy. Mode 1 has 2048 user bytes, 4 EDC, 8 reserved and 276 parity after the header. XA Form 1 has 2048 payload, 4 EDC and 276 parity after its two subheaders. Form 2 has 2324 payload and four trailing bytes, without P/Q ECC. Plain Mode 2 can have 2336 bytes without XA structure. Distinguish sector format, programmed decoder mode and physical error indications. S figs.1–3,7–8, Appendix E; E recording format, **official**.

## Host transfers and interrupts

Program the gate destination first, then the destination address for DMA, DAC and DBC. Set DOUTEN and write DTTRG. For N bytes, 1 ≤ N ≤ 4096, load N−1. DBC counts bytes passed to the host: one decrement per byte handed over. DAC is a different counter. It advances as the chip loads bytes into its internal two-byte transfer FIFO. Loading and host transfer are asynchronous, so DAC can run up to the FIFO depth ahead of the bytes the host has taken, and its increment count need not match the host reads (S §§11.4–11.5, **official**). DAC is write-only (R4/R5 read as HEAD0/1), so the lead is visible only through which bytes a later transfer delivers when DAC is not reloaded; [U-0211](../../unknowns/U-0211-mcd-cdc-byte-handshake-dma-arbitration.md). Borrow ends CDC transfer and asserts /DTEI; idle data handshake returns high. Clearing DOUTEN terminates data output. Acknowledge prior DTEI with DTACK before waiting for another falling edge. Distinguish final byte leaving CDC, final word staged by gate, and CPU consumption. S §§11.3–11.7, 12.2, H pp.26–27, **official**.

| Gate destination | Observable contract |
|---|---|
| 0,1,6 | Sega designates these settings unusable. No defined memory destination. |
| 2 main / 3 sub | Assemble two consecutive bytes, high then low, into host data. UBR describes the first byte; DSR advertises a complete word. Reading on the selected CPU consumes it and permits refill. The other CPU can see the latch without consuming it (G cdc.c:885–891 only, **single-source**, not stated in H). DMA destination address holds. With the last word staged EDT and DSR are both 1; its read clears DSR and leaves EDT set. For main, destination/status high byte progresses 02 → 42 → C2 → 82. For sub replace low digit with 3. |
| 4 PCM | Gate address register in units of eight bus bytes: initial wave offset = (register × 4) modulo 4096 in selected PCM bank. One wave byte consumes two bus address positions. Nine-byte transfer at register 1 writes exactly nine bytes starting at wave offset 4. |
| 5 PRG | Initial byte address = register × 8 modulo 512 KiB. Writes complete words. 2349 and 2351 requested bytes update 2348 and 2350 RAM bytes respectively in K's sentinel tests. Main bus ownership can suspend transfer. |
| 7 Word RAM | Initial address = register × 8 modulo 256 KiB in 2M mode or 128 KiB in the sub-owned 1M bank. Word width and odd-length results as for PRG. In 2M mode the main owner blocks DMA. Re-evaluate ownership on handoff. |

H pp.26–27, **official** for routing and word staging; K test_cdc_new.c:411–565,566–772,788–970, **single-source** for exact test expectations; G cdc.c:250–380 and scd.c:117–150, **single-source** for ownership waits. DMA address readback advances in eight-bus-byte units. Programmed destination selects/resets the gate transfer circuit; host reads do not advance that register. K test_cdc_new.c:700–772, H p.27. Mid-transfer ownership and unaligned residual address bits need [U-0211](../../unknowns/U-0211-mcd-cdc-byte-handshake-dma-arbitration.md).

The playable profile uses DAC as a byte address for all destinations.
The RAM gate pairs consecutive source bytes and writes complete destination
words. It preserves DAC bit 0. S §§11.4–11.5 describes the byte-addressed
FIFO (**official**). In Tower's
Adventures of Batman & Robin trace,
the boot software programmed an odd DAC for a Mode 1 payload. Rounding
the source down prepended the raw header's mode byte and shifted the
directory entries (**single-source guest evidence**). G cdc.c:250–380
rounds its RAM source down (**single-source**). Odd-source timing on
physical hardware remains open under [U-0211](../../unknowns/U-0211-mcd-cdc-byte-handshake-dma-arbitration.md).

The CDC combines enabled pending sources onto one active-low line. A second source becoming active while the first holds it low does not create a second falling edge. The IFCTRL enables mask only the line: masking does not clear the IFSTAT request, and setting an enable bit while its source is already pending drives /INT low **immediately** (S §11.3.2, **official**). That is a falling edge the gate can capture if its IRQ5 mask is already set. Model the enable write as a line change at the write's effect time. Read STAT3 to release DECI, write DTACK to release DTEI. Poll IFSTAT to distinguish them. Gate interrupt 5 delivers the CDC event, level 4 reports CDD reception and level 6 subcode reception. Each has a separate gate enable. Interrupt acknowledge at the sub CPU and acknowledgment at the CDC are separate effects. S §11.3, H interrupt mask and CDD registers pp.30–33, **official**; G cdc.c:286–315,482–513 **single-source** for falling-edge capture only while the gate mask is set.

| Timing evidence | Interval and limits |
|---|---|
| S Appendix E p.108, **official** | Approximate uninterrupted /DECI active width: 2750 µs in monitor mode; 1800 µs with any write/correction request for Mode 1 or Mode 2 Form 1; 1500 µs for Mode 2 Form 2. Distinguish pulse width from sector period and from time to first valid data. |
| K test_cdc_new.c:1236–1266, **single-source** | FLAGS 40/41 expect 49±1 low polls and 72±1 high polls in that exact program. These are loop counts. G cdc.c:482–493 fits a 267000 CD-clock window (~5340 µs at nominal 50 MHz); its fixed width disagrees with the chip table. Actual board/mode/clock dependency is [U-0210](../../unknowns/U-0210-mcd-cdc-pipeline-reset-revision.md). |
| K test_cdc.c:326–387, **single-source** | 2048 bytes, trigger to observed IRQ5: expected main-side loop counts 158 (Word), 194 (PRG), 717 (PCM), with absolute error strictly below 10. They include software overhead. |
| G cdc.c:66–69,388–471; B lc8951.c:90–111, **single-source** each | G uses a minimum 16 CD oscillator cycles per byte (320 ns at nominal 50 MHz). B starts at 24 and supports changing the multiple. Neither supplies a board-independent refill or bus grant schedule. K's counts constrain destination-dependent total latency; first-byte, UBR→DSR and contested access delays remain [U-0211](../../unknowns/U-0211-mcd-cdc-byte-handshake-dma-arbitration.md). |


**Bus captures (hw-measured).** In the published traces, measure the horizontal distance between adjacent like edges on CDC_HRD and divide by one full S68K_CLK period in the same image. In the Word RAM capture, recurring byte strobes are 4 sub clocks apart (about 199/49.8 pixels), with longer gaps. PRG shows repeated intervals of 4 and 7 sub clocks (~199 and ~348 pixels). PCM has a sustained run of 20 sub clocks (~995 pixels); the sub-host burst shows 4 (~208/52 pixels). At nominal 12.5 MHz those intervals are 320, 560 and 1600 ns. These traces measure the CDC side of the gate; each byte strobe need not coincide with a RAM write or a CPU read. Use the individual traces to compare startup, stalls and burst shape. [Logic captures, dma_wordram.jpg, dma_prgram.jpg, dma_pcm.jpg, dma_sub_read.jpg](https://github.com/MiSTer-devel/MegaCD_MiSTer/tree/a3a3da81d04b22533def34f26eb9d748be9d2d0c/docs/mcd%20logs)

## CDD mailbox and movement

CDD is a separate processor. One exchange contains ten command and ten status nibbles. Number them 0..9 in address order, one nibble per byte, even-numbered nibble in the high byte of a 68000 word. TC0 selects command, TC1 normally zero, TC2..8 arguments. RS0 is drive state, RS1 the report format, RS2..8 its data. Nibble 9 in each direction is the ones' complement of the low four bits of the sum of nibbles 0..8. Thus all ten sum to F modulo 16. Example valid command to play 00:02:00: **3 0 0 0 0 2 0 0 0 A**. G cdd.c:1962–1984,2046–2368; A cdd.cpp:331–536; B cdd_mcu.h and cdd_mcu.c:391–449, **consensus** for the checksum and field meanings. The ten-nibble shape and register layout are **official**: SDM and H give `$FF8038–$FF8042` as receive status 0–9 and `$FF8042–$FF804A` as transfer command 0–9, one nibble in bits 11–8 or 3–0 of each word. MM's interface section describes a 5-byte (10-nibble) exchange between CDD and host over a four-bit bus (DB0–DB3), using IRQ, HSCK (host clock) and CDCK (CD clock) handshake lines, once every 13.3 ms. The per-nibble edge order in MM is not legible in the desk OCR and stays in [U-0019](../../unknowns/U-0019-mcd-cdd-protocol-status-timing.md).

HOCK enables the exchange; DTS and DRS report transmission and reception in progress. A write completing TC9 requests transmission; writing 0 to DTS or DRS forces termination. On a communication error the hardware itself aborts the current transfer, which SDM/H describe as within (OCR: “suspended for”) 240 µs. DTS/DRS accept only 0 when written; HOCK is the only bit that can be set (H pp.32–33, SDM `$FF8036`, **official**). Sega associates reception of RS7 with the communication interrupt, so a CPU may still observe later nibbles arriving. H pp.32–33, **official**; B cdd_mcu.c:626–700 **single-source** for nibble visibility. The nominal exchange opportunity is 1/75 s (13⅓ ms). TB: “The basic timing on the MEGA-CD side is 1/75 second”, not affected by PAL/NTSC; the BIOS manual places drive/CD-DA command handling in a 13.3 ms level-4 cycle; MM gives 13.3 ms between exchanges. The cadence is **official**; its phase is not. B cdd_mcu.c:13–21,626–700 models 616 drive clocks per nibble at 16.9344 MHz (~36.38 µs) and first status nibble 121600 clocks (~7.18 ms) after sector boundary, inferred from an MCD2 pause test, and allows skipped reports during coarse seek. These are **single-source** phase estimates. A cdd.cpp:12–53 delivers pending response IRQ at a cadence boundary; G scd.c:1534–1547 processes final command write immediately. See [U-0019](../../unknowns/U-0019-mcd-cdd-protocol-status-timing.md) for handshake, abort, cold reset, busy writes and first-report latency.

### Command and status space

Each column decodes its own nibble independently. Names and normal transitions shared by B cdd_mcu.h:8–55, A mcd.hpp (CDD Command/Status) and G cdd.h, cdd.c:2046–2368 are **consensus**. A name alone is weaker evidence than a measured transition. Unknown rows belong to U-0019.

| Hex | TC0 command and effect | RS0 state |
|---|---|---|
| 0 | Poll/idle. Continue current operation and obtain report. | Stopped |
| 1 | Stop transport, mute. Wait for stopped report. | Playing/reading |
| 2 | Select report with TC3, optional track in TC4,5. | Seeking |
| 3 | Seek to absolute BCD MSF in TC2..7, then play/read. | Scanning |
| 4 | Seek to absolute BCD MSF in TC2..7, then pause at destination. | Paused |
| 5 | Invalid in B; valid operation **unknown**. | Tray open |
| 6 | Pause playback, retain resume position. | Bad checksum |
| 7 | Resume from current position. | Bad command |
| 8 | Scan forward. G moves 30 sectors per update, **single-source**. | Execution/function error |
| 9 | Scan backward. Same speed assumption in G. | Reading TOC |
| A | Radial track jump. Direction in TC3 (nonzero inward), TC4..7 unsigned hex magnitude: B cdd_mcu.c:558–584, A cdd.cpp:484–500 (TC2..3), G cdd.c:2295–2300 (comment: 00 forward, FF reverse) agree, **consensus** on the field layout. Unit and timing: B treats one unit as ~15 sectors (one revolution near mid-disc), A and G do not move the head; **single-source**. | Tracking |
| B | Track cue (named by A and B); argument interpretation, completion and effect **unknown**. | No disc / failed focus |
| C | Close tray. G reports stopped once before TOC/no-disc, **single-source**. | Lead-out |
| D | Open tray; stop reading and mute. | Lead-in (A and B) |
| E | Function **unknown**. | Tray moving |
| F | Function **unknown**. | Test mode, G and A name it; entry sequence **unknown**. |

With media present, obtain TOC from lead-in before trusting track answers. Distinguish a closed empty tray, reading TOC, paused, lead-out and physically open. Play advances one sector per frame once acquired. Pausing preserves a logical resume point; whether Q continues to advance is observable. B cdd_mcu.c:191–244 models drift ahead and a backward revolution, whereas A cdd.cpp:25–57 holds position. G cdd.c:210–232 resets to TOC with media and no-disc otherwise; A cdd.cpp (power/insert) starts with HOCK clear. First visible packet and exact tray mechanics by revision are **unknown**, U-0019/U-0020. A damaged checksum produces RS0=6 in A/B; B rejects nonzero TC1 and seek before valid TOC as bad command. G ignores the transmitted checksum. Distinct firmware error payloads and recovery timing remain **unknown**.

A loaded transport that is already seeking to a paused destination (TC0
= 4) accepts TC0 = 6 during acquisition. The second command leaves the
target, countdown and paused completion intact. Tower's USA Rev B trace
during retail boot shows this sequence and a software wait that fails
when the second command replaces seeking with a persistent RS0 = 8.
The command interaction is a playable choice based on **single-source
guest evidence**. The mechanism response and other busy command pairs
remain open under [U-0019](../../unknowns/U-0019-mcd-cdd-protocol-status-timing.md).
See the retail boot follow-up.

K test_cdc.c:262–281 expects enabling the gate mask after a falling CDC line to leave IRQ5 quiet; a subsequent falling edge can trigger. K test_cdd.c:107–182 supplies a preroll discriminator: seek 00:01:70, play 00:01:73, wait for valid playing status, sample PT via DMA at successive reports. For sample indices 2..7 it compares Mode 1 headers at 00:01:72, :73, :74, 00:02:00, :01 and :02. It leaves the first two samples unchecked. These are **single-source** software expectations.

### Report formats

G cdd.c:2122–2225, A cdd.cpp:355–435, B cdd_mcu.c:258–380, **consensus** for common fields, **single-source** where attributed individually. A decimal digit occupies a whole nibble. MM:SS:FF has 60 seconds/minute and 75 frames/second. Absolute frame 150 = 00:02:00 = logical block 0. Keep lead-in and lead-out distinct from file offsets.

| RS1 / TC3 | RS2..8 interpretation |
|---|---|
| 0 | Absolute MSF in 2..7. RS8 flags: G identifies bit 2 data, bit 1 pre-emphasis, bit 0 mute but only supplies data; B supplies mute. Full flag truth table **unknown**. |
| 1 | Track-relative MSF and same flags. INDEX 01 origin; G reports magnitude before origin. Verify pregap countdown with raw Q. |
| 2 | Track number in 2,3; 00 lead-in, AA lead-out in A. B supplies CONTROL and ADR in 6,7; G/A leave zeros. An index number is available in position Q data; no verified RS field returns that index. |
| 3 | Absolute lead-out MSF in 2..7; G/A give zero in 8. |
| 4 | First and last track in 2,3 and 4,5 respectively. G/A give zeros in 6..8; version/lead-in flags by mechanism **unknown**. |
| 5 | For requested BCD track TC4,5 return INDEX 01 start absolute MSF in 2..7. RS6 also sets bit 3 for data. RS8 repeats the track units digit. G returns format F for out-of-range track. |
| 6 | Latest error. G/A report zeros for a clean result; actual error layout **unknown**. |
| 7..D | No verified use in inspected references, **unknown**. |
| E | Subcode error report name in A mcd.hpp, **single-source**; payload **unknown**. |
| F | Position/report unavailable, notably while seeking. Ignore payload until a valid format. |

**Seek divergence.** G cdd.c:1962–2002,2048–2100 models a pending seek, minimum delay and a term linear in sector distance; the playing report can precede advancing sector numbers. A cdd.cpp:435–479 uses an 11-frame base plus radial-distance term and a three-sector preroll; B cdd_mcu.c:97–164,415–451 moves in coarse then fine jumps with preroll. K test_cdd.c:264–372 displays reference counts of 408 seek, 5 play, 4 pause, 7 resume and 2 stop updates **for its scripted sequence**. These are **single-source**, without a mechanism identified by that function. No physical latency law for MCD1/MCD2/CDX/X'Eye was found. [U-0020](../../unknowns/U-0020-mcd-seek-latency-per-mechanism.md)

**Contention.** D describes one optical pickup. Sequential Mode 1 payload ceiling is 75 × 2048 = 153600 bytes/s; Red Book music occupies that same transport. PCM already in wave RAM can continue during a data seek. On *full-throttle-32xcd*, per-sector music refills competing with room data crossed the 10 s loader timeout and yielded 11 VPS **on ares**; D gives ~0.5–1.5 s as a rough seek range without mechanism or measurement protocol. D also reports lost streaming sectors when decoding held up the CDC pump; a re-seek recovered sequence at the cost of A/V delay. Treat these as integration workloads (**single-source** D), with one head shared even when the 32X consumes the result. The timeout and VPS are workload outcomes.

## CD-DA and subcode

One raw audio sector holds 588 stereo pairs of signed 16-bit samples (2352 bytes); 75 such sectors/s yields 44100 pairs/s. Advance one physical head across data/audio boundaries. Feed only playing, unmuted audio into the CD-DA mixer input; data, seeking and pause are muted. A sample already playing on the RF5C164 has its own voice clock. E recording format, F **official**. H/SDM D/M bit (`$FF8036` bit 8): 1 = ROM data, which includes STOP and PAUSE, and 0 = music, **official**. Muting during seek is not stated there: A cdd.cpp:171–194, G cdd.c:1810–1882 **consensus** for routing. Whether decoder sync continues through audio/pause depends on CDC controls: G continues decoder updates including while seeking, B supplies a timed byte stream, A clocks its data decoder only on data plays. K test_cdc.c:166–224 exercises internally generated sync without playing data. Treat the CDD report and decoder IRQ as independent.

Gate register `$FF8034` (SDM, H p.31, **official**): bit 15 EFDT reads 1 while the fader word is being shifted out to the DAC, 0 when a new word may be written; bits 14..4 FD10..FD0 are the 11-bit attenuation (0..400h legal, 400h = 0 dB); bits 3..2 DEF1..0 select de-emphasis (0 off, 1 44.1 kHz, 2 32 kHz, 3 48 kHz); bit 1 SSF is the spindle-speed flag (0 normal, 1 double). On read, only EFDT is defined. Bit 15 is not attenuation. The LC7883 serial word is a different, wider format: A15..A4 are 12 attenuation bits, A3..A2 de-emphasis, A1 speed, A0 unused (F, serial mode). The gate presumably drives A15 from a constant, which [U-0212](../../unknowns/U-0212-mcd-cdda-control-path-per-board.md) covers. G scd.c:1492–1527 treats written bits 15..4 as a 12-bit volume, a **divergence** from SDM/H for writes with bit 15 set. EFDT denotes the serial control transfer, distinct from reaching target volume. Software must not write the register directly; the BIOS owns it (H p.31). F specifies first-order digital de-emphasis and a full 400h→000h soft mute in 1024 sample periods (~23.22 ms). H p.31 gives about 22 µs per attenuation step. Preserve target, current gain, filter history and sample phase. For legal target codes 0..400h, scale both channels by current code/1024 after truncating the low two gain bits for codes ≥4; codes 0..3 retain unit precision. Increment/decrement one code per sample until target. F serial mode and attenuation table, H pp.31–32 **official**; G cdd.c:1539–1591 **single-source** for sample-edge ordering. G resets to full volume. A cdd-dac.cpp:14–39 uses different internal scaling and approximates the filter. Q pre-emphasis flags describe disc content; the control word selects the filter. Automatic board control, EFDT duration, gain into the analog mix and response above unity need [U-0212](../../unknowns/U-0212-mcd-cdda-control-path-per-board.md). G scd.c:1492–1528 describes distinct Wondermega/X'Eye filter chips (**single-source**); apply this baseline by board ID.

P–W contribute one bit each per subcode symbol. Per sector, two sync symbols precede 96 payload symbols; P provides pause indication, position-format Q includes CONTROL/ADR, BCD track and index, relative MSF, a separator, absolute MSF and CRC. In lead-in, Q describes the TOC. R–W can carry CD+G graphics; transport these bits intact. Rendering CD+G is outside the drive. E subcoding, H p.55, **official** for the transport. In the gate's 64-word circular buffer, two successive symbols pack high byte then low byte; P occupies bit 7 and W bit 0 in each. Start address advances 98 bytes modulo 128 per frame. STA gives an even top address (STA6..STA1). SAOR is an overrun flag cleared by sync; the H p.55 wording for when it sets reads “set to 1 when writing in 32 bytes” in a damaged scan, so the trigger condition is **official but not legible** ([U-0213](../../unknowns/U-0213-mcd-subcode-publication-timing.md)). H also states that the BIOS controls subcode and applications cannot access it. G cdd.c:1759–1802 and A cdd.cpp:302–330 agree on payload packing and 49-word stride, **consensus**; H p.55 **official** for size/address and overrun. B cdd_mcu.c:719–754 models progressive updates, sync bytes 9F,FD and level 6 near block boundary. G/A publish 48 words together. Exact readable sync values, publication point and IRQ6-to-write phase are [U-0213](../../unknowns/U-0213-mcd-subcode-publication-timing.md).

## Disc input contract

M2 implementation contract for CHD, streaming, tray and the BIOS CD player path: [disc-media.md](disc-media.md).

The initial loose-pack production adapter is specified by
[disc-content.md](disc-content.md): bounded CUE grammar, decoded-audio timeline,
versioned trim/integer normalization, P/Q, canonical fingerprint and a 256 MiB
accounted resident-media cap. The broader formats below remain the destination
contract; their mention does not promise implementation in C1/C2. Cartridge
attachment and the labelled non-strict MSU-MD profile are specified separately
in [mode1-attachment.md](mode1-attachment.md).

Normalize every supported open disc format into one ordered timeline of tracks, indices, control flags, lead-out, sector type, raw bytes or cooked payload, and optional subcode/error evidence. Give the drive signed logical sector addresses, keeping file offsets and compressed hunk boundaries in the loader. Preserve provenance of supplied and reconstructed fields. These are model requirements, grounded in E, Sega *Mega-CD Disc Format Specifications*, G cdd.c (disc loading/data reads) and [MAME chdman, createcd and extractcd](https://docs.mamedev.org/tools/chdman.html#createcd).

| Input | What the adapter must retain or construct |
|---|---|
| BIN/CUE, single or multiple files | Respect per-file INDEX times, track encoding and byte order. A stored INDEX 00 interval occupies actual file sectors; an explicit synthetic PREGAP occupies disc time without consuming those bytes. Preserve later indices and POSTGAP. Map INDEX 01 of track 1 to the conventional program origin when appropriate. Apply the absolute 150-frame offset exactly once. |
| ISO with optional separate audio | Cooked Mode 1 supplies 2048 payload bytes. Construct normal sync, MSF/mode, EDC, zero reserve and parity deterministically for raw reads. A lone ISO describes one data track. Additional audio needs layout information (descriptor/manifest specifying track order, lengths, indices and gaps). Decode to canonical stereo sample pairs before feeding the drive. |
| Raw Mode 2, XA and subchannel-bearing images | Accept declared 2352 raw or 2336 post-header bytes with mode information; preserve duplicated subheaders, parity and supplied anomalous bytes. Distinguish 2448 (2352+96) from 2352 alone. Normalize channel-major and packed P–W representations before gate delivery. Retain explicit subcode even when it disagrees with synthesized TOC. |
| CHD and other open layouts, e.g. cdrdao TOC or CCD/IMG/SUB | Decode track metadata, stored versus virtual gaps, subchannel encoding and parent dependencies. Remove container padding. Map images with equivalent evidence to the same timeline; keep missing subcode explicit. Reject ambiguous encodings rather than interpreting byte count as a TOC. |

When only layout is available, synthesize ordinary position Q with track/index, relative and absolute time, valid CRC, and P pause state for represented gaps. Missing R–W can be represented as zero with provenance. Software cannot recover original CD+G or C2 erasure evidence from an ISO. Validate that loader I/O completion time has no effect on the emulated head. Input adapter rules are project design; they do not imply the physical drive accepted a particular filesystem.

## Scheduling contract

Apply [ADR-0002 §§2.1–2.4, 3.2–3.6, 4, 6–8](../../adr/0002-timebase-and-scheduling.md). Schedule nominal sample n and sector k relative to the drive epoch at n/44100 and k/75 seconds, maintaining integer indices and exact rational phase against the configured domains. After 588 frames of audio the next sector begins. Keep CDD nibble edges, decoded-block availability, CDC byte handshakes, DMA RAM effects, and received IRQ edges separately observable. The 2026-12-04 amendment to ADR-0002 creates the independent drive domain. B derives every drive rate from a 16.9344 MHz block clock, 384 × 44100 Hz, which matches the LC7883 384 Fs input setting (B cdd_mcu.c:13–21 **single-source**; F input-source table **official** for the 384 Fs option only). A physical clock source, its phase against the CD oscillator and sub-CPU divider remain [U-0025](../../unknowns/U-0025-mcd-cdda-clock-domain.md) and [U-0121](../../unknowns/U-0121-mcd-oscillator-and-subcpu-divider.md), **unknown**. Nominal rates alone cannot establish an ordering between IRQ4 and IRQ5.

Model CDC DMA as a bus requester at each independently visible destination write. Decode the current ownership at the gate, await grant, perform exactly one effect, and invalidate affected bounds when the owner changes. Publish the combined CDC line and separate CDD/subcode lines to the gate; let the sub CPU sample the received IPL using the ADR filter and instant law. A same-time sample sees the pre-change received value (§3.2); arbitration of simultaneous writes belongs to the resource. Bound the next externally visible change, including handshakes while the CPU is halted. Mount/eject are timestamped host events. Save the seek target and phase, partial command/status, report format, subcode cursor and RAM, media identity, partially consumed sector, CDC SRAM/registers/handshakes, staged byte/word, DMA and IRQ receiving records and fader/filter state. These are scheduler requirements, not measured board timing.

## Test plan

The test-ROM census identifies mcd-verificator and the gaps in CD-DA and physical-seek coverage. Preserve the K revision above, recording harness/media hashes and board/mechanism per run. No binary or disc data belongs in the repository. Expectations below are test proposals unless explicitly attributed to K.

| Behaviour | Existing comparison or new measurement |
|---|---|
| Reset, selector and shadow registers | K testCDC_init and CDC FLAGS; add a sub-side byte/word selector sweep including R0 repeated, F→0/10, E writes, cold vs warm vs internal reset. Compare defined bits separately from undefined bytes. |
| Decoder, PT/WA, EDAC | Author synthetic Mode 1 and XA Form 1/2 sectors, differing subheader copies and known EDC/ECC; time HEAD/STAT reads before, during and after DECI. Inject flagged erasures at the chip-input test boundary. Log PT/WA progression through 4000h wrap, change WRRQ in the valid interval, then repeat P-only and Q-only on a held block. Verify error payload as well as flags. |
| DTEI/DECI/IRQ5 | K testCDC_flags and cdcTestDecoderIRQ. Overlap DECI and terminal borrow in both orders, enable/mask each source before and after assertion, read STAT3 twice, DTACK, then record /INT and gate IRQ counts. Test approximate window per mode against S and K independently. |
| Host and DMA | K testCDC_dma1/2/3 and cdcTestDmaTimings. Sentinel-check all five destinations, odd source/length, final host word and wrong CPU, length 1 and 4096, bank boundary, PRG BUSREQ and 1M/2M changes. Overlay DRQ, HRD, S68K_CLK and RAM writes against the four published captures above. |
| Packet/report/seek/tray | K testBootSeq1/2, testTimings, testCddSync and test_cdd2.c pause/resume and latency probes. Script all opcodes and report subtypes on an authored mixed-mode disc; include bad checksum, invalid BCD, unavailable track, head in pregap/lead-out, lid opened while busy and reclose empty. Record every nibble, HOCK, DRS/DTS, timer and IRQ4/5 as well as first usable sector. Repeat same-sector, adjacent, inner↔outer in each mechanism. |
| Subcode, index and CD+G transport | Generate a known walking bit in each channel with two indexed tracks. Compare all 64 words, STA and SAOR at IRQ6 and successive timer offsets over multiple wraps. Include real and synthesized pregaps, compare raw Q index against CDD track reports. |
| Audio, mute and contention | Authored stereo steps and sweeps, with/without Q pre-emphasis and explicit DEF combinations; record line-out and gate control writes on identified boards. Measure fade 400h→0, 0→3 and reversal mid-ramp. Interrupt CD-DA with data seeks while resident PCM continues. In CD32X repeat D's alternating refills; compare delivery timeline instead of treating 11 VPS as a golden. |
| Input/scheduler invariants | Equivalent authored BIN/CUE, ISO+audio and CHD layouts must match TOC, sector headers, Q and output samples where source information is equivalent. Compare traces with arbitrary run splits, save/load halfway through packet, DMA word and fade, NTSC/PAL and exact/fast arbitration. Log first differing timestamp and ownership. |

## Open questions / unknowns

Filed by the R-MCD-CD review on 2026-11-30 as U-0210 to U-0213. The paragraphs below keep the research agent's wording, with the filed id added.

Existing U-0019 covers packet/error truth tables, HOCK first report, response during pause, track cue and tray; U-0020 covers preroll, acquisition and movement timings; U-0025 covers oscillator and relative phase. No mechanism-complete timing dataset or complete MCU protocol manual was found in the indexed Sega/Sanyo documents, K, G, B, A or desk notes.

- **N1 → [U-0210](../../unknowns/U-0210-mcd-cdc-pipeline-reset-revision.md) — CDC pipeline and reset by silicon revision.** Measure first valid HEAD/PT/STAT and /DECI width for each control combination, reset retention, PT-write correction trigger, external status/command connectivity and extended selector decode. B lc8951.c:174–191 reports inconclusive PT-trigger tests; S §11.9 associates writing PT with processing a stored block. S Appendix E and K FLAGS give differing active intervals.
- **N2 → [U-0211](../../unknowns/U-0211-mcd-cdc-byte-handshake-dma-arbitration.md) — Byte handshake and DMA arbitration.** Determine startup/terminal strobe, UBR and DSR visibility, odd-source effects, residual destination bits, refresh/ownership stall and resume by destination. Includes disagreement between G's host prefetch with final DSR+EDT and A cdc-transfer.cpp:31–62 which completes on consumption.
- **N3 → [U-0212](../../unknowns/U-0212-mcd-cdda-control-path-per-board.md) — CD-DA control path per board.** Measure EFDT, de-emphasis impulse response and possible automatic control, data/pause mute edge, power-on and warm-reset attenuation, out-of-range gain codes, analog level relative to PCM.
- **N4 → [U-0213](../../unknowns/U-0213-mcd-subcode-publication-timing.md) — Subcode publication.** Establish sync-slot contents, incremental read/write collisions, address update, SAOR and IRQ6 phase, plus behavior on missing/bad Q.

## Revision history

- **2026-11-30 — R-MCD-CD review corrections (opus-5.5 review sub-agent).** The fader register layout now follows SDM/H: EFDT is bit 15, FD10–FD0 are bits 14–4 and SSF is bit 1. The LC7883 serial word is kept separate, and the G divergence is recorded. Added three official LC8951 rules: IFCTRL enables drive /INT low at once when the source is pending; DAC prefetches into the two-byte FIFO while DBC counts host bytes; WA write/readback needs DECEN or WRRQ clear. Added K's DECEN-clear DECI release and the Appendix E block-discard note, with its OCR caveat. Packet shape and 1/75 s cadence raised to official (SDM/H register map, MM interface section, TB, BIOS manual), and the 240 µs DTS/DRS error abort added. Track-jump field layout raised to consensus, with its unit kept single-source. The host-latch cross-CPU visibility and seek muting are now attributed to emulators only. SAOR's trigger is marked illegible, and the CDC part-number caveat added. The template metadata block was added, and U-0210 to U-0213 were filed and linked. Details: review.
