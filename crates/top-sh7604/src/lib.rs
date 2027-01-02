// SPDX-License-Identifier: MPL-2.0
//! Hitachi SH7604 (SH-2) — folded processor and on-chip peripherals.
//!
//! # Used in
//!
//! Sega 32X (cartridge and Mega CD compositions) and Saturn, one processor
//! per role. This crate is the folded implementation. The stage-level
//! reference in `crates/top-sh2-reference` implements the same contract from
//! the pipeline tables in its `pipeline` sibling module here.
//!
//! # Overview
//!
//! One processor clock spans seven local ticks. CPU and DMAC requests use
//! [`ProcessorTime`] on that same grid as pin edges, deadlines and probes.
//! The 32X and the 175 MHz Arcade grid for a 25 MHz SH-2 \[14] count one
//! board tick per local tick. The Saturn changes the conversion at clock
//! switches \[15]. Only the board maps a request to its time domain.
//!
//! **Edge inputs** (\[2] §§5.2.1, 5.7 fig. 5.10, ADR-0004 §2.3). The
//! receiver counts transitions into the NMI level selected by ICR.NMIE
//! and assertions of external break. NMI stops DMA on receipt. A second
//! edge before acceptance shares the pending request and its original
//! deadline. At acceptance the core saves the count, independently of
//! later bus grants. Reset consumes the current counts.
//!
//! Evidence convention: \[1] is the Hitachi SH-1/SH-2 Programming Manual (P),
//! \[2] the SH7604 Hardware Manual (H), \[3] the Sega 32X Hardware Manual
//! MAR-32-R4 (S). Section citations headed by those keys carry their
//! confidence. Instruction encodings live in the `decode` module header,
//! pipeline and lockstep rulings in `pipeline`, cache in `cache`, DMA in
//! `dma`, and the on-chip peripherals (including the DIVU window) in
//! `peripherals`.
//!
//! # Register / port map
//!
//! ```text
//! FFFFFE00–05  SCI (SMR, BRR, SCR, TDR, SSR, RDR)    FFFFFE10–19  FRT
//! FFFFFE71+c   DRCR                                  FFFFFE80–83  WDT
//! FFFFFE91     SBYCR                                 FFFFFE92     CCR
//! FFFFFE60–68  IPRB, VCRA–D                          FFFFFEE0     ICR
//! FFFFFEE2     IPRA                                  FFFFFEE4     VCRWDT
//! FFFFFF00–3F  DIVU window                           FFFFFF40–78  UBC
//! FFFFFF80+16c DMAC channel c (SAR, DAR, TCR, CHCR)  FFFFFFA0+8c  VCRDMA
//! FFFFFFB0     DMAOR                                 FFFFFFE0–EC  BSC (BCR1, BCR2, WCR, MCR)
//! FFFFFFF0/F4/F8 RTCSR / RTCNT / RTCOR
//! ```
//!
//! # Behaviour and quirks
//!
//!
//!
//! **Official · \[1] §§2–4, table 2.1, \[2] §§4.1–4.2, \[3] SH2 precautions.** Each processor has sixteen 32-bit integer registers. R15 is SP and R0 is the implicit accumulator/index for several compact formats. PC addresses a 16-bit opcode, PR holds the subroutine link, GBR the global-data base and VBR the exception-table base. MACH and MACL concatenate high then low. SR contains T at bit 0, saturation enable S at 1, interrupt mask I at 7:4, division Q at 8 and M at 9. SR reads and loads expose mask 0x3F3. Memory on the 32X is big-endian.
//!
//! | Reset input at release of RES | First two long reads, in order | Architectural state |
//! |---|---|---|
//! | NMI high, power-on | PC from 0, SP from 4 | VBR=0, I=15, SR reserved bits zero. R0–14, GBR, PR, MACH, MACL and remaining defined SR bits unspecified |
//! | NMI low, manual | PC from 8, SP from 12 | Same architectural initialization. In-flight external cycle runs to completion. BSC, UBC and frequency modification register escape the peripheral reset |
//!
//! RES requires oscillator/PLL settling or 20 clocks with PLL running for power-on, 20 clocks for manual reset. Sega ties NMI high and prohibits application watchdog reset. Distinguish reset at the pins from the later state at entry to application code.
//!
//! #### Exceptions and INTC
//!
//! **Official · \[2] §§4–5, \[1] §6 TRAPA/RTE, \[3] SH2 interrupt precautions.** On entry decrement SP by four, store old SR, decrement again, store saved PC, then fetch handler longword at VBR+4×vector. Reset instead uses the absolute PC/SP pair. Highest class first: reset, address error, interrupt, instruction exception. NMI and user break precede maskable requests. Accept maskable levels strictly greater than I, select highest first and set I to accepted level. NMI sets I=15. Opcode exceptions preserve I.
//!
//! | Source | Vector | Saved PC (\[2] table 4.11) |
//! |---|---|---|
//! | General illegal | 4 | Offending instruction |
//! | Illegal slot | 6 | **Destination of delayed branch** |
//! | CPU/DMA address error | 9/10 | Next instruction after executed instruction |
//! | NMI / user break | 11/12 | Next instruction at boundary (UBC break timing depends on match mode) |
//! | TRAPA | Immediate byte, 32–63 allocated to software traps | Instruction following TRAPA |
//! | VRES / vertical / horizontal / command / PWM | Levels 14/12/10/8/6, autovectors 71/70/69/68/67 | Next instruction at accepted boundary |
//! | On-chip | Seven-bit programmed vector per source | Same boundary rule |
//!
//! Address checks include odd instruction addresses, instruction fetch in on-chip I/O, misaligned word/long data, PC-relative data reads in purge/address-array/on-chip I/O and TAS in those spaces or data array. In upper on-chip page FFFFFF00–FFFFFFFF byte accesses fault, in FFFFFE00–FFFFFEFF long accesses fault. \[2] table 4.6 defines address errors separately from device register access sizes.
//!
//! | Sample | Required action |
//! |---|---|
//! | Slot ID | Defer pending interrupt and address error until eligible decode. \[2] §4.6.1 explicitly settles U-0028. Illegal opcode in slot is a distinct synchronous exception |
//! | Successor ID after LDC/STC/LDS/STS, including .L forms | Defer interrupt, allow address error (\[2] table 4.10) |
//! | External IRL | Active-low encoded level through noise canceler. Fig. 5.9 shows idle 1111, rejects a one-clock 1011 pulse, and qualifies sustained 1101 then 1001. Sample qualified output between instructions. Keep the pin asserted through acceptance. Exact edge/count remains U-0048 |
//! | Response | \[2] table 5.8: NMI 7+m1+m2+m3+X clocks, IRL 10+m1+m2+m3+X. m1/m2/m3 are SR store, PC store and vector load times, X waits for current work. Minimum 10/13 clocks. Count stack/vector transactions once. External vector mode also performs vector acknowledge |
//! | 32X simultaneous sources | Sega warns of external/on-chip vector confusion. Common handler checks SR and source flags. Wait ≥2 clocks after writing clear before RTE, execute ≥2 instructions after RTE. Bulletin 27 reports repeated acknowledge, mechanism unresolved |
//!
//! IPRA at FFFFFEE2 holds DIVU, DMAC, WDT/BSC priority nibbles high to low (low nibble reserved). IPRB at FFFFFE60 sets SCI and FRT in top two nibbles. Both reset zero. VCRA/B/C/D at FFFFFE62/64/66/68 cover SCI error/RX/TX/end and FRT capture/compare/overflow. VCRWDT at FFFFFEE4 selects WDT and BSC vectors. ICR at FFFFFEE0 selects NMI edge and external vs internal IRL vectors. External mode outputs the accepted level and samples vector on the data bus. In automatic mode the prose assigns IRL15–IRL0 vector numbers 71–64, which is vector = 64 + floor(level/2) for levels 1–15 (\[2] tables 4.3, 5.3). The text extract of table 5.3 prints those numbers on the odd-level rows and leaves the even-level rows blank. The formula still reproduces the even levels Sega uses (71/70/69/68/67). Do not drop an even-level vector because its cell is blank in the extract. Odd levels remain U-0029. See the hypothesis register for board wiring.
//!
//! At equal programmable levels \[2] table 5.4 orders external IRL before DIVU, DMA0, DMA1, WDT, refresh compare, SCI (error, receive, transmit-empty, transmit-end), and FRT (capture, compare, overflow). User break is level 15, NMI level 16. Break-before and break-after modes select the instruction boundary.
//!
//! **Official · \[2] §14.3.2, p. 389.** An enabled peripheral interrupt above the
//! SR mask cancels ordinary sleep. For synchronous SCI reception \[2] §13.3.4,
//! fig. 13.19 ties RXI to RDRF, but gives no CPU sampling phase. The external
//! clock's same-edge versus next-clock wake is U-0331
//! (`unknown`).
//!
//! #### Board bus and BSC
//!
//! **Official · \[3] pp. 75–78 and SH2 precautions, \[2] §7.** SH-2 bus minimum is two clocks. S quotes added waits for registers, framebuffer and ROM, total clocks for SDRAM. Values below apply per physical access before external ownership delays. On a 16-bit port, the bus controller splits a long access into word transfers unless the target defines a burst. The 32X maps cart at 02000000, screen RAM at 04000000 (overwrite alias 04020000), 256 KiB SDRAM at 06000000. Add 20000000 for cache-through. Boot maps at 0, SYS at 4000, VDP registers at 4100 and word-only palette at 4200 (\[3] fig. 3.2). An SH-2 cartridge access issued while RV=1 is not denied: it waits until the 68000 clears RV to 0 (\[3] pp. 15, 18, 22, `official`). Board bus behaviour under RV and FM — including what a denied-ownership access returns and the exact completion edge — is owned by the 32X system spec (§ Address decoding and boot, § RV and the live cartridge bus, and the RV divergence row); this spec only consumes its wait outcome and does not restate it.
//!
//! | Target | SH-2 clocks and constraints |
//! |---|---|
//! | SDRAM read | 12 clocks per eight 16-bit words, also for one uncached word. Account for one line transfer at the controller, without adding four independent 12-clock penalties. First external word relative to the chip's internal rotated-longword fill is U-0037 |
//! | SDRAM write | 2 per 16-bit word, no write burst |
//! | Framebuffer | 7–14 per read, 3 per write with FIFO space, 5 when full. FIFO holds four words. Idle cycles reduce next write cost to floor 3. Byte write of zero ignored, overwrite window suppresses transparent zero bytes |
//! | Cart ROM | 8–17 per access (6–15 waits) once the access proceeds. While RV=1 a new SH-2 cartridge access waits for RV=0 instead of completing (see the 32X system spec); that wait is not part of the 8–17 total |
//! | Boot ROM | 3 per read |
//! | Palette / VDP registers | Palette minimum 7, collision can take up to a line (64 µs). VDP register 7 |
//! | System / COMM | 3 per system register access. COMM0–7 at 20004020 + 2×index form eight shared word registers. Reads return last visible write, including the peer's. Same-edge collisions require composition arbitration |
//!
//! BSC writes require a longword with key A55A in its upper half. BSC power-on register words (\[2] table 7.2): BCR1=03F0, BCR2=00FC, WCR=AAFF, MCR=0000 at FFFFFFE0/E4/E8/EC (low-word read at +2). Refresh RTCSR/RTCNT/RTCOR at FFFFFFF0/F4/F8 reset zero. Mode pin MD5 selects total-slave/master, and BCR1.PSHR can restrict sharing to CS2. BCR1 controls sharing and memory types, BCR2 area widths, WCR waits and idle insertion, MCR SDRAM/DRAM timing. Area 0 width depends on mode pins. On the 32X, both SH-2s connect to a 16-bit ASIC port. An aligned longword to an area 0 register uses the upper word at A and the lower at A+2 (\[2] §7.3.1 fig. 7.3, `official`; board wiring and target timings in System registers). S specifies external WAIT after boot and forbids application BSC writes. Actual BSC readback per board and waits before that point remain open. Separate ownership from target latency. A stopped bus requester can coexist with peer cache hits.
//!
//! **Single-source · 32XDK “SH2 on the 32X”, Technical Bulletin 32 transcription, research §7.3.** On-chip BSC/DMAC/DIVU/UBC accesses cost at least 3 clocks, INTC/CCR/SBYCR 4, FRT/WDT/SCI 11. The reported cost can include waiting for the peer to release the bus. These are register access times.
//!
//! 1. **Test expectations.**
//! #### Test plan
//!
//! The test ROM census §1.5 found no public SH-2 single-step set. P and H below establish **official** expected results. Cross-emulator comparisons remain **single-source** per implementation. Measurements proposed here have no hardware results yet.
//!
//! | Harness | Inputs and assertions |
//! |---|---|
//! | Decode and arithmetic hand vectors | Enumerate all 65,536 words against the families above, including undefined words in both contexts. A review expansion of those families matched 53,752 words to exactly one format and left 11,784 illegal, with no overlap. ADDC FFFFFFFF+0+1 gives 0,T=1. SUBC 0−0−1 gives FFFFFFFF,T=1. ADDV 7FFFFFFF+1 sets T. Signed CMP/GT and unsigned CMP/HI disagree on 80000000 vs 1. Start DIV0U then DIV1 with Rn=0,Rm=1: Rn=FFFFFFFF,Q=1,T=0. Cover all eight sign/Q/M combinations and aliased operands, including DIV1 with m=n so the divisor is read after the shift. MAC.L with S=1 clamps to FFFF800000000000 and 00007FFFFFFFFFFF, not to the operation listing's MACH=00008000. Separate MAC.W saturation, including the open MACH bit 0, from ordinary 64-bit carry. Record DIVU quotient and remainder signs. Do not assert a rounding direction until U-0184 is closed |
//! | Addressing and exceptions | MOV.B @Rm+,Rm reading 80 yields FFFFFF80. Predecrement alias stores old register. Exercise both PC alignments and dynamic slot target overwrite. Slot-illegal stacks target and old SR; ordinary illegal stacks own address; TRAPA stacks successor. RTE restores only defined SR bits. Probe address error with misaligned word/long and odd instruction target |
//! | Filtered SH-4 vectors | Follow research §10.2 and `PicoDrive` 91a378c tools/sh2-test. Reject SH-4-only encodings, RTE, LDC and LDC.L to SR, and TRAPA. Compare common architectural bits and valid unified memory images with independent interpreters (MAME interpreter, Ymir, Mednafen). Flag odd branch targets, conflicting PC-relative vectors with displacement zero and reserved SR bits separately. Reicast-derived answers provide functional checks only |
//! | Independent timing model | Different author implements stage-by-stage issue from this spec. Compare architectural state, cache data/tags/LRU, acceptance edges, ordered external requests and per-resource contention at every instruction boundary against the folded core (ADR-0004 §6.3). Suspend/resume between both MAC reads, each fill beat and each stack access. Run both CPUs with independent cache histories |
//! | Homebrew pipeline/IRQ ROM | In cached RAM repeat independent, source-only, destination and flag-dependency pairs at both alignments. Vary multiply spacing by 0–5 NOPs and STS destination, include warm and cold operands. A peer counts repeated loops between COMM strobes. Subtract matched empty-loop overhead, repeat with roles reversed. Sweep H interrupt phase over branch, slot, LDC and RTE and log stacked PC, SR and side-effect sentinel. Add logic capture for pin filter and discarded bus cycles |
//! | Homebrew cache/bus ROM | Use five lines mapping to one set, read LRU/tag after each operation. Test CP, associative hit/miss/read, TAS on a cached line that is not the most recent way (reference 325: the derived rule predicts the line becomes most recent), a cache-through store and a cache-through TAS on such a line (U-0336), TW and CE=0 direct RAM, stale peer and DMA writes. Miss at each of four offsets; capture address, byte enables, WAIT, RD/WR and bus owner. Time SDRAM read/write, ROM, VDP, eight COMM ports and framebuffer at each FIFO occupancy with idle/active peer. Report region, video phase and board revision |
//! | Homebrew peripherals ROM | Time DIVU at increasing read delays with independent work and matched non-DIVU control. Test divide by zero and `INT_MIN/−1` with OVFIE both ways. Record early access stall, OVF, vector and partial. DMA0 transfer known word sequences through FIFO under backpressure, DMA1 into PWM, compare cacheable and through destinations. Run timer read/compare/capture and watchdog interval tests on each CPU. Send serial patterns in both directions using asynchronous then synchronous clock; log receive flags. UBC match scratch-memory accesses and log vector 12. Exercise masked sleep wake versus enabled IRQ in a controlled diagnostic |
//! | Fetch-overrun ROM (U-0180, U-0181) | Cached SDRAM, CCR.CE set, four-way. For each branch class place the branch at A = 16k+12 (A ≡ 0) and at A = 16k+10 (A ≡ 2), with the target, the readback code and the stack in other sets. Purge the cache (CCR.CP), run the branch once, then read all four ways of the set holding line 16k+16 through the address array (\[2] §8.4.9, CCR W1/W0). The table above predicts that line valid only for taken BT/BF and BT/S/BF/S at A ≡ 0. *RTE overrun one* adds RTE at A ≡ 0. *No branch overrun* predicts no row valid. The current fold also fills it at A ≡ 2. Controls: untaken BT/S at A ≡ 0, which must fill the line by sequential execution, and a branch at 16k+8, which can never reach it. If the line fills for every class, BRA included, the fetch ran ahead while the branch was in ID. That is U-0180's stalled-EX question, not an overrun. Then time 1,000 iterations of each case with FRT, with the overrun line forced to miss each iteration, against a copy whose overrun line hits. Extra time equal to an SDRAM line fill means the discarded fill completed before the target fetch. Repeat in cache-through ROM (0x22000000) for the one-longword case. For U-0186, put an undefined opcode at 16k+12 and a BRA with a slot-illegal slot at 16k+8, and read line 16k+16 in the handler. Both CPUs; results to SDRAM, then save RAM |
//! | Measurement output | Keep synthetic source and expected observations separate from captured data. Record input hash, CPU role, cache and BSC configuration, clock region, sample counts and scope channel definitions. Use a calibrated external clock or peer loop with measured overhead until FRT behaviour is established. Only promote individual claims after a board result |
//!
//! # Known unknowns
//!
//! The hypothesis register below gives each candidate behaviour; the
//! unknown files named there hold the settling tests. U-0026–U-0049,
//! U-0054–U-0059, U-0120, U-0123, U-0124, U-0180–U-0186, U-0330, U-0331,
//! U-0336, U-0536 and U-0760 are tracked in `docs/unknowns/`.

//! #### Hypothesis register and divergences
//!
//! Each open row is **unknown** and lists competing behaviours for a selectable hypothesis or board profile. Entries marked official have a documentary answer. Numbers link to the project's evidence and proposed measurements.
//!
//! | Existing entry | Candidate behaviours or documentary resolution |
//! |---|---|
//! | U-0026 | Split on destination match only, or any dependent read including source. Run matched source-only, destination and independent sequences. |
//! | U-0027 | RTE delays slot ID by an extra slot, or its stack-read sequence already accounts for the delay. |
//! | U-0028 | Taken delay slot indivisible, official \[2] §4.6.1. Compare split acceptance only as a negative control. Untaken /S is addressed below. |
//! | U-0029 | Adjacent odd/even levels share autovectors (\[2] tables 4.3, 5.3), versus odd-level decode differing on board. Sega sources use only even levels. |
//! | U-0030 | 1111 means idle in \[2] fig. 5.9 (official). An interrupt on idle contradicts this trace. |
//! | U-0031 | External-vector cycle is connected, or board always supplies automatic vectors. |
//! | U-0032 | Encoder changes winning source during acknowledge, or on-chip selection races IRL. Compare same-level and staggered clears. |
//! | U-0033 | Purge-space read returns fixed diagnostic value, bus residue or other undefined data. Ymir-only 0x2312 is a candidate. |
//! | U-0034 | Associative purge preserves LRU, or resets/updates affected relations. |
//! | U-0336 | A cache-through write (TAS write included) whose tag matches a valid line leaves LRU unchanged, or rewrites it as a write hit. Interim: unchanged. |
//! | U-0035 | 100/101 reserved, or mirror direct array/cache-through as reported for Ymir. |
//! | U-0036 | \[2] §8.4.8 explicitly allows 4 KiB read/write RAM with CE clear (official). Disabled-access model fails this test. |
//! | U-0037 | Controller wraps from next longword, starts at requested word, or internally reorders a base-first burst. Observe pins separately from CPU fill order. |
//! | U-0038 | Boot setup leaves reset BSC fields, or writes board-specific widths/waits. Record readback at homebrew entry. |
//! | U-0039 | Reset waits add to board WAIT, or board alone determines boot-window duration. |
//! | U-0040 | TOCR=E2 with normal internal FRC, or changed TCR/external clock. Verify TOCR readback, FRC slope and FTI net. |
//! | U-0041 | Watchdog output affects another board component, or internal reset only. |
//! | U-0330 | Whether an overflow during a live WDTOVF pulse restarts its 128 clocks, the exact clock of the WTCNT/WTCSR self-reset, and whether a RES-pin reset cuts a pulse in flight. Filed by the 2026-12-01 WDT/SCI ruling |
//! | U-0042 | External break pins routed or unconnected. Software comparator exists in both profiles. |
//! | U-0043 | Total-slave arbitration or partial sharing with different ownership-turnaround delays. |
//! | U-0044 | Board permits only power-on external reset or can generate manual reset through a separate path. |
//! | U-0045 | Logical Rn-first reads appear on bus in that order, or fetch/cache scheduling changes observed order. Compare full multiplier interlock with early result forwarding. |
//! | U-0046 | Early-aborted divider exposes internal partial, or implementation substitutes final/saturated values. Record H and L for both OVFIE settings. |
//! | U-0047 | SH7095 marking shares all tested SH7604 behaviour, or requires a stepping profile. |
//! | U-0048 | The total is settled: 5 states from a clean IRL change to the ID sample (\[2] table 5.8, fig. 5.7; "Rulings from the final lockstep"). Still open is how those 5 states divide between the filter and the priority compare, which decides how long a glitch is rejected: two consecutive equal samples, a longer qualification, or a phase-dependent aperture. Every candidate must reject the illustrated one-clock glitch. |
//! | U-0049 | Ownership changes cost fixed turnaround or depend on prior access, phase, and refresh. |
//! | U-0050 | Framebuffer busy stalls, ignores access, or returns unreliable data in a mode-dependent interval. |
//! | U-0054 | PWM DREQ follows timer expiration or FIFO threshold/phase. Measure request edges and DMA completion together. |
//! | U-0055 | FIFO occupancy alone sets write cost or VDP scan/autofill changes availability. |
//! | U-0056 | FIFO pressure stalls vs loses a transfer under differing widths/CPU ownership. Exercise the Sega word recipe first. |
//! | U-0057 | Official S link includes serial clock. Competing disconnected or data-only board profile needs board evidence. |
//! | U-0059 | Fixed tie priority or clock-phase-dependent bus grant. |
//! | U-0120 | Target effect at strobe versus completion, especially COMM polling during a peer write. |
//! | U-0123 | Reset cancels or completes a granted pre-effect transfer. |
//! | U-0124 | Fixed writer wins at a shared timestamp, or target-specific arbitration. |
//! | U-0180 | Redirects are settled in Fetch past a redirect (pipeline module header): BRA family by consensus, BT/BF and BT/S/BF/S by the official drawing. Still open: RTE (drawn with no overrun, Mednafen adds one), and whether only the latest IF pair is kept or a further sequential fetch is already underway while EX is stalled. |
//! | U-0181 | Branch part derived from official sources: a listed overrun IF is a full fetch, a miss fills its line, and it finishes before the target IF. Still open for exceptions and MA splits: a granted speculative fetch completes before the redirect target, or an ungranted fall-through request is squashed. |
//! | U-0182 | Saturated MAC.W leaves MACH unchanged, or sets MACH bit 0 as the §6.31 prose says. |
//! | U-0183 | Untaken BT/S or BF/S still forms a delay slot, or the slot checks apply only on the taken path. |
//! | U-0184 | Normal quotient truncates toward zero with remainder sign following the dividend, or another signed convention. The 6-cycle partial stays U-0046. |
//! | U-0185 | FRT register access is a fixed 11 states (Technical Bulletin 32), or 3–12 depending on the φ/4 timer-drive phase (\[2] §11.7 item 1). The phase also sets when FRC counts and when a read samples. |
//! | U-0186 | An illegal instruction fetches only the next instruction (default; Mednafen, srg320), or the third as well (\[1] fig. 7.97's parenthesised IF). |
//!
//! #### Differences seen in reference models
//!
//! These are **single-source** observations per audited revision, as recorded in research §§3.7, 5.6, 6.3–6.4 and 7.5. They are comparison targets for stage 1, with no silicon confidence implied.
//!
//! | Reference | Difference that changes an observable result |
//! |---|---|
//! | ares f14ca4059 | Linear line fills and a generic 12-clock miss charge diverge from \[2] fig. 8.4 and S's region-specific burst. A rotated fill and a cartridge miss distinguish the choices |
//! | jgenesis c00da91 vs ares f14ca4059 | One stores FRT state without advancing the counter, the other advances it. jgenesis simplifies instruction timing to an opcode charge plus memory delay |
//! | Ymir 1526ade / jgenesis c00da91 vs Kronos e21fe2f | Immediate DIVU calculation versus a 39-clock delay. Neither policy alone implements both normal and six-clock overflow timing and the partial-result contract |
//! | MAME interpreter vs DRC | The audit linked in research §3.7 reports wrong dynamic-delay-slot PC base and reserved SR bits in DRC. Interpreter agreement on integer results leaves MA/IF and MAC bus timing untested |
//! | Sega vs Hitachi | FRT initialization names TOCR with the description of TCR. Instruction-level cache fill order and ASIC word-burst order describe different interfaces. Measuring one does not determine the other |
//! #### New unknowns
//!
//! Filed on this branch as U-0180 through U-0184, U-0185 from the final lockstep and U-0186 from round 2. Parallel branches own U-0130 through U-0179, so these numbers start at U-0180. Discriminators are in the unknown files and in HARDWARE-LAB-QUEUE.md.
//!
//! | Id | Question left open |
//! |---|---|
//! | U-0180 | How far ahead fetch runs under waits and on entry at P mod 4 = 2. \[1] §§7.4 and 7.7 show individual timelines only. The redirect part is settled for branches (C4, Fetch past a redirect (pipeline module header)). RTE stays open |
//! | U-0181 | Whether a discarded fetch that was already granted still reaches the bus across a miss, an MA split or an exception. Branch redirects are derived in C4 and await confirmation |
//! | U-0182 | Whether saturated MAC.W on SH-2 sets MACH bit 0. Prose says yes. The operation marks that write SH-1 only |
//! | U-0183 | Whether an untaken BT/S or BF/S is a delay slot for slot-illegal and interrupt checks. A taken slot is settled by \[2] §4.6.1 (U-0028) |
//! | U-0184 | Rounding direction and remainder sign of a normal DIVU operation. \[2] §10 names the registers and says the operation is signed. It does not say toward zero |
//! | U-0185 | The cost of an FRT register access and the φ/4 timer-drive phase. That phase also sets when FRC counts and when a read samples. Filed by the final lockstep |
//! | U-0186 | How many overrun IFs an illegal-instruction exception performs. Fig. 7.97 makes the third conditional on "the instruction". Filed by the round-2 lockstep |
//!
//! # References
//!
//! 1. Hitachi, SH-1/SH-2 Programming Manual (P), §§2–7, tables 5.3–5.8 and figures 7.4–7.97.
//! 2. Hitachi, [SH7604 Hardware Manual, ADE-602-085C Rev. 4.0](https://antime.kapsi.fi/sega/files/sh7604.pdf)
//!    (H), §§4–15, especially §§4.6, 5.2–5.4, 6.3, 7.2–7.3, 8.2–8.5, 9.2–9.3, 10.2–10.4
//!    (printed pp. 289–294), 11.3–11.7, 12.2–12.4 (pp. 321–326), 13.2–13.4, 14.2–14.5.
//! 3. Sega, [32X Hardware Manual MAR-32-R4, 22 July 1994](https://consolemods.org/wiki/images/e/e9/32X_Hardware_Manual_1994_Sega_text.pdf)
//!    (S), pp. 54, 62–63, 75–78, 81–87 and SH2 precautions on pp. 85–87.
//! 4. Tower of Power, ADR-0004 §6 (CPU core form and the §6.3 lockstep) and ADR-0002 §§4–7
//!    (timebase and scheduling), in `docs/adr/`.
//! 5. ares contributors, ares at `99a40a48677075c4b6b120ef69c656fe48fbed98`:
//!    `ares/component/processor/sh2/sh7604/io.cpp:245–255,802–835` (DIVU aliases).
//! 6. Ymir contributors, Ymir at `1526ade4ca3970002a1b6668fbd1d7f4674f62a5`:
//!    `libs/ymir-core/src/ymir/hw/sh2/sh2.cpp:1213–1236,1653–1692`,
//!    `libs/ymir-core/include/ymir/hw/sh2/sh2_divu.hpp:86–120,158–168,230–242`, register
//!    declarations in `sh2.hpp:629` (window decode and late OVFIE enable).
//! 7. `PicoDrive` contributors, `PicoDrive` at `91a378c503e3ae7fa1966b19b55b18f234b98f60`:
//!    `pico/32x/sh2soc.c:350–367,499–535` (DIVU window), and at `26ecb2b6358fefba24e3d68b9eb2efba7f10d5ee`
//!    `cpu/sh2/mame` (no fetch model).
//! 8. Mednafen SH7095 in beetle-saturn-libretro at `7126d65`: `mednafen/ss/sh7095.inc` and
//!    `sh7095_ops.inc` (`BEGIN_OP_DLYIDIF`, `DelayBranch`, `Branch`, `ILLEGAL`/`SLOT_ILLEGAL`).
//! 9. srg320, `srg320/SH` at `e5edb8a`: `core/SH_core.sv` (`IFID_STALL` fetch masking), used by
//!    `S32X_MiSTer` and `Saturn_MiSTer` through `../SH`.
//! 10. MAME at `a914b3e` (`sh2.cpp`) and Kronos at `e21fe2f` (`sh2_kronos`): executed-opcode
//!     models with no fetch model; Kronos also diverges on immediate DIVU timing.
//! 11. jgenesis at `c00da91eaf406d7bef8775a498646b2e2db51d6c`: simplified instruction timing
//!     (opcode charge plus memory delay) and FRT state that does not advance the counter.
//! 12. Sega Technical Bulletin #32, as transcribed in the 32XDK "SH2 on the 32X" notes:
//!     board-bus register-access minimums (BSC/DMAC/DIVU/UBC 3, INTC/CCR/SBYCR 4, FRT/WDT/SCI 11).
//! 13. Tower of Power test-ROM census §1.5 (no public SH-2 single-step set found) and the
//!     ADR-0004 §6.3 lockstep reports against the stage reference and this fold.
//! 14. `docs/research/cps3/plan.md:67–83`, CPU domain and board grid (proposal).
//! 15. `crates/top-machine-saturn/src/processor.rs:50–56`, local clock adapter.

#![no_std]
#![forbid(unsafe_code)]
extern crate alloc;
pub mod cache;
mod calendar;
pub mod decode;
pub mod dma;
pub mod isa;
mod master;
pub mod counts;
pub use master::*;
#[cfg(test)]
mod peripheral_tests;
pub mod peripherals;
pub mod pipeline;
mod revision;

/// Revisions of saved SH-2 behaviour, instruction, transfer and DMA continuations.
pub const CONTINUATION_REVISIONS: [u16; 4] = [
    revision::BEHAVIOUR_REV,
    revision::INSTRUCTION_REV,
    revision::TRANSFER_REV,
    revision::DMA_REV,
];
pub mod serial;
pub mod ubc;
