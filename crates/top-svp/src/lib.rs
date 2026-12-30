// SPDX-License-Identifier: MPL-2.0
//! Sega Virtua Processor (SVP) — Samsung SSP1601 DSP core and cartridge
//! gate array \[1\] (`official` for the core).
//!
//! # Used in
//!
//! Mega Drive SVP cartridge (*Virtua Racing*, the sole official SVP title).
//! IROM is supplied separately when available; board selection and the DSP
//! boot check are independent operations — a physical SVP board exists
//! before any header marker is checked \[7\] (`hw-measured` boot analysis).
//! Loader autodetection conventions (the `SV` bytes at `$1C8` in G \[14\],
//! title/signature matches in A/P/M \[11\]\[12\]\[13\]) are loader policy,
//! `single-source` each, not hardware behaviour. Agreement among
//! `PicoDrive`, MAME's SVP board and Genesis Plus GX often traces to the
//! same research and does not count as independent corroboration.
//!
//! # Overview
//!
//! An SSP address counts 16-bit words; host addresses count bytes, high
//! byte at the even address. The program port uses a 16-bit address; the
//! gate-array external port uses a separate 21-bit word address. Internal
//! data RAM has two independent 256-word banks; IRAM is a separate
//! 1,024-word program store. The cartridge has 128 KiB shared DRAM and
//! 2 MiB game ROM in the retail profile \[1\] pp. 1–3 (`official` for DSP
//! resources), \[3\] §§1–3 and \[9\] (`hw-measured` for capacities).
//!
//! Program space (word addresses): `$0000–$03FF` IRAM (fetch and
//! program-data read, one internal slot per normal fetch, written through
//! the gate array); `$0400–$FBFF` cartridge ROM (program word n reads
//! cartridge bytes 2n/2n+1, first mapped byte `$800`, external fetch cost
//! in note 9); `$FC00–$FFFF` IROM, 1,024 internal words with boot, vectors,
//! data movement, fixed-point maths and geometry routines \[4\]\[7\]
//! (`hw-measured` IRAM/ROM ranges; exact IROM cycle counts `unknown`).
//! SSP instructions have no documented direct program-memory store on this
//! board \[3\] §3, \[4\] (`single-source`), although the datasheet calls
//! the core's program memory readable/writable \[1\] pp. 1, 3 (`official`
//! for the core) — treat a program store as absent (U-0190). The candidate
//! internal image in `corpus/firmware/svp-irom.toml` (provenance unknown,
//! SHA-1 matching the hardware recovery \[7\] and M board \[13\]) preserves
//! the hardware mapping; without an image, HACK-0010 in
//! `docs/hacks/HACK-0010-svp-cartridge-boot.md` applies the documented
//! bootstrap result below.
//!
//! Clocking summary: keep physical DSP clocks, instruction slots and MD
//! bus beats as distinct units. On the measured PAL cartridge the
//! clock-circuit node was 45.6 MHz and IRAM throughput approached
//! 43.75 ns per MPYA, consistent with a DSP machine clock around
//! 22.8–23 MHz following cartridge VCLK; a plausible nominal model
//! divides the node by two and takes three DSP clocks per VCLK (VCLK =
//! MD MCLK/7), i.e. DSP clocks at MCLK×3/7, one DSP clock per seven
//! reference ticks \[4\]\[9\] (`hw-measured` measurements; ratio/phase
//! `single-source` inference). A DSP half-period is then 3.5 ticks, off
//! the tick grid (U-0122). Full timing evidence is in note 9.
//!
//! # Register / port map
//!
//! Programmer's model selectors (`LD d,s` reads the source, including side
//! effects, before writing the destination; registers other than A and P
//! use a 16-bit transfer unless noted; LD has no implicit ALU flag update;
//! an explicit ST write sets writable status fields) \[3\] §§2.1–2.4,
//! model `consensus` for normal transfers:
//!
//! ```text
//! Sel  Register  Access and state
//! 0    -         Reads $FFFF, discards writes. An external-port transfer with -
//!                is a blind access. LD -,- is NOP. consensus
//! 1,2  X, Y      16-bit read/write multiplier operands, signed for the product
//! 3    A (AH)    32-bit accumulator; ordinary access selects bits 31:16 and
//!                preserves 15:0 on ordinary writes; LD A,P copies all 32 bits;
//!                ALU source A supplies all 32 bits. consensus
//! 4    ST        Status/control, table below
//! 5    STACK     Six 16-bit frames; write pushes, read pops, CALL pushes the
//!                following PC on success, RET pops into PC
//! 6    PC        16-bit word address; fetch advances modulo 65536, a write
//!                redirects; ordinary PC read returns the advanced PC
//!                (consensus as a model, silicon validation open)
//! 7    P         Signed X x signed Y modulo 2^32, one-bit left shift when
//!                MACS=0; ALU/LD A,P consume 32 bits, ordinary reads the high
//!                word; writes treated as discarded in the documented model
//!                (multiplier official [1]; shift hw-measured [6])
//! 8-E  EXT0-6    Board-defined 16-bit ports, EXT table below
//! F    AL/EXT7   A[15:0] read/write; a read also strobes EXT7; blind read
//!                terminates/resets PMC sequencing (consensus for transfer/
//!                strobe, custom displacement single-source)
//! ```
//!
//! ```text
//! ST bits  Name   Behaviour (confidence)
//! 2:0      RPL    Modulo pointer window 2^RPL words per bank; 0 = plain 8-bit
//!                wrap. consensus; HF's step-of-8 reading for 011 is recorded
//!                in U-0190 (retail code runs under the window model)
//! 4:3      RB     With RB<>0, r3/r7 short addressing extends to 16 selectable
//!                words; the bit permutation is unknown (modifier table in
//!                dsp.rs applies at RB=0). unknown, U-0190
//! 5, 6     ST5/6  User outputs UP0/UP1 driving board port selection: baseline
//!                ST5 -> EXT0/1, ST6 -> EXT2/3 (see EXT table). official pins
//!                [1]; split mapping single-source; U-0192
//! 7        IE     Global interrupt enable; ST read reports 0; an accepted
//!                interrupt clears IE. hw-measured [6][8]
//! 8        OP     Overflow protection; saturation vs suppression open (AL
//!                readback distinguishes; U-0191). hw-measured for high word/OV
//! 9        MACS   0 = product doubled when consumed, 1 = unshifted. hw-measured [6]
//! 10, 11   USR0/1 Input pins GPI0/1 (also condition selectors 2/3); USR0 readback
//!                alternated, USR1 never observed high; cause/phase open.
//!                official pins [1], observations hw-measured [6]
//! 12       L      Carry-related flag (upper-word addition past $FFFF);
//!                edge equations/subtraction polarity/opcode coverage open.
//!                hw-measured [6] for the example
//! 13       Z      32-bit result zero. consensus
//! 14       OV     Signed overflow, incl. the tested protected add. hw-measured [6]
//! 15       N      Result bit 31. consensus
//! ```
//!
//! Gate-array EXT ports (16-bit EXT bus, 3-bit selector, direction, strobe;
//! UP0 = ST5, UP1 = ST6; each programmable port has independent read/write
//! configuration and a blind access selects its direction's configuration).
//! Baseline pin map: ST5 puts EXT0/EXT1 in memory mode, ST6 EXT2/EXT3,
//! EXT4 always memory mode — Tasco final guides \[2\] +
//! `MegaDrive_MiSTer` decode \[16\], two separately derived sources, both
//! still `single-source` evidence; A/P/M accept either pin for all four
//! (identical under retail `$0020`/`$0060` use) \[9\] (U-0192):
//!
//! ```text
//! Port        Memory mode (baseline)        Other mode / limitation
//! EXT0/8 PM0  ST5                             Mailbox: read status then clear bit 1.
//!                                            Raw DSP status write replaces the latch
//!                                            (A/P model; F ignores, T calls it a control
//!                                            register, bits 12:10 as per-interrupt
//!                                            enables unconfirmed, U-0196)
//! EXT1/9 PM1  ST5                             Both UP clear: reads still work as PM,
//!                                            writes do not update external memory
//!                                            (hw-measured both-clear cases only)
//! EXT2/A PM2  ST6                             Both UP clear: variable reads, no ext write
//!                                            (hw-measured both-clear only; pin unknown)
//! EXT3/B PM3  ST6                             Pin clear: XST + mailbox status (EXT3/XST)
//! EXT4/C PM4  Always (independent of ST5/6)   Both directions incl. boot header, IRAM writes
//! EXT5/D      External-memory writes with UP0 No working programmable read observed;
//!                                            boot routine reads EXT5 (hw-measured)
//! EXT6/E PMC  Programs direction descriptors, Two half-word phases (note 4)
//!             exposes last active address
//! EXT7/F AL   Normal AL value with strobe     Blind read ends PMC sequence; A/P/M reset
//!                                            PMC phase on any AL read (consensus/
//!                                            single-source per model)
//! ```
//!
//! External word decode through PM ports (full mode-word fields in
//! `board.rs`): `$000000–$0FFFFF` cartridge ROM read (canonical mode
//! `$0800–$080F` reads and increments by one; program overlay has no effect
//! here — a read at `$00FC00` is cartridge ROM while a program read at
//! `$FC00` is IROM); `$180000–$18FFFF` shared DRAM read/write (canonical
//! base mode `$0018` plus direction/step/raster/overwrite bits; low 16
//! cursor bits select the word, e.g. `$0818` = +1, `$9018` = −2, `$4018`
//! ascending raster, `$4418` raster + nibble merge) (`consensus` base
//! mapping); `$1C8000–$1C83FF` IRAM through the external port (write base
//! `$001C`, e.g. boot mode `$081C`; offset = cursor − `$1C8000`;
//! `hw-measured` writes, programmable reads `unknown`); other addresses
//! have no complete decode (`unknown`, U-0192) \[3\] §3, \[5\], \[7\], \[16\].
//!
//! Host map (68000 byte addresses; visible DRAM shares backing words with
//! the DSP; word beats access both lanes, bytes map to the big-endian
//! lane) \[11\]\[15\], `board.rs` `HostTarget::decode`:
//!
//! ```text
//! Host bytes        Decode
//! $000000-$1FFFFF   Cartridge ROM, read/fetch; ROM writes leave array unchanged
//! $200000-$2FFFFF   Hole (N residue attributed to DSP bus; drive mask unknown)
//! $300000-$31FFFF   Linear DRAM, word index = (addr & $1FFFF) >> 1
//! $320000-$37FFFF   Three 128 KiB DRAM mirrors, same mask/backing
//! $380000-$38FFFF   Hole (same caveat as $200000 hole)
//! $390000-$39FFFF   Cell arrange 1: read alias into first 64 KiB of DRAM
//! $3A0000-$3AFFFF   Cell arrange 2: second read permutation, same DRAM
//! $3B0000-$3FFFFF   Unused, reads $FFFF, writes discarded (single-source)
//! $A15000-$A1500F   Control/status (word offsets in the table below)
//! Other              Delegate to MD decode; no SVP responder established
//! ```
//!
//! Cell permutations (single-source, one lineage from the retail
//! memory-test routine; F differs, U-0193): with `w` the 15-bit word offset
//! in the window, DRAM word bits 14:0 are `w[14:12],w[5:1],w[11:6],w[0]`
//! (cell 1; checks `w=$0002→$0080`, `$0040→$0002`) and
//! `w[14:11],w[4:1],w[10:5],w[0]` (cell 2; `$0002→$0080`, `$0020→$0002`).
//! Word bit 0 is unchanged; byte reads use the requested byte of the
//! translated word; no translated store is provided by A/G/P/M (actual
//! write acknowledgement/effect open).
//!
//! ```text
//! Host word            Read                                Write
//! $A15000/01, $02/03   Same XST latch                      Store XST, set PM0/status bit 1
//! $A15004/05           Sample status, then clear bit 0     No established host write effect
//! $A15006/07           Value/lanes unknown                 Retail $000A before DRAM DMA,
//!                                                          0 after; halt semantics U-0016
//! $A15008/09           Unknown (N: 0,1,0 sequence, maybe    Unknown (HT conjectured SS/halt)
//!                      interrupt)
//! $A1500A/0B           Unknown (P/M/F zero, A bus-as-is,    No demonstrated effect
//!                      J $FFFF)
//! $A1500C/0D           Unknown (P/M/F zero, A bus-as-is,    No demonstrated effect
//!                      J $FFFF)
//! $A1500E/0F           Unknown (P/M/F zero, A bus-as-is,    No demonstrated effect
//!                      J $FFFF)
//! ```
//!
//! For `$A1500A/0B`, `$A1500C/0D` and `$A1500E/0F`: read unknown — P/M/F
//! \[12\]\[13\]\[16\] return zero, A \[11\] leaves bus data as-is, J \[15\]
//! returns `$FFFF`; N \[3\] lists `$FFFF` as the reset value of
//! `$A15006–$A1500E`. No demonstrated write effect at any of the three.
//! (`single-source` per model; N §3 and the cited board files.)
//!
//! Interrupt vectors (IROM word addresses) \[7\]\[8\]: RESET `$FFFC` →
//! `$FC08`; INT0 `$FFFD` → `$03FA` (trigger unknown); INT1 `$FFFE` →
//! `$03FC` (synchronized with cartridge HSYNC B14 per \[8\]); INT2 `$FFFF`
//! → `$03FE` (timing-related, clock connection conjectural).
//!
//! Boot header (cartridge byte addresses, in order) \[7\]: `$1C8` must be
//! big-endian `$5356` (`SV`); `$1CA` low ten bits must be 0 or 1, then write
//! `$E000 | (word & $1C00)` through raw EXT0 (host visibility of all bits
//! open; \[2\] suggests bits 12:10 enable the three interrupts,
//! unconfirmed, U-0196); `$1CC` read and discard; `$1CE` entry-point PC as
//! a word address (retail `$0400`). Either check failing leaves the DSP in
//! the IROM failure loop. On success it clears X, Y, ST, r0, r1, r2, r4, r5,
//! sets r6 = `$FC`, and enters at the header address, with A zero, P
//! following X/Y, and PM4's two cursors advanced independently (post-
//! bootstrap observations; power-on RAM/stack/port retention and warm-reset
//! preservation unmeasured). PM4's write cursor is left just past the third
//! interrupt stub (`$1C8400`) and its read cursor just past the entry word
//! (`$0000E8`), both stepping by one. Each stub at IRAM `$03FA`, `$03FC` and
//! `$03FE` loads PC with `$FC04`, the shared default handler: two idle
//! slots, set IE, return. The failure loop is at `$FC00` \[7\]
//! (`hw-measured` recovered code; the resulting state was read from that
//! code, not captured, U-0197).
//!
//! Without an IROM image the crate applies this result on the reset edge
//! and answers the failure loop, the default handler and the vectors as
//! internal memory. It does not model the bootstrap's duration, its cartridge
//! reads or the library in the rest of the region (HACK-0010).
//!
//! # Behaviour and quirks
//!
//! 1. **Data RAM pointers.** r0–r3 select RAM0, r4–r7 RAM1; r0–r2/r4–r6
//!    store 8-bit offsets (direct loads discard the high byte, reads
//!    zero-extend); r3/r7 are short-address selectors under indirection
//!    even in models permitting direct loads (direct r3/r7 access open:
//!    J returns zero/discards, A permits storage) \[1\] (`official` bank
//!    split), \[3\] §2.3, \[15\] (divergence recorded). Modifier `mm`:
//!    0 = current offset/bank offset 0; 1 = current then +1 mod 256 /
//!    bank+1; 2 = current then −1 with RPL wrap / bank+2; 3 = current then
//!    +1 with RPL wrap / bank+3 (r3/r7 at RB=0; full table in `dsp.rs`
//!    `indirect`). With nonzero RPL only the low RPL bits change (e.g.
//!    `$A7`, RPL=3, `+` → `$A0`) for reads (`consensus`); A uses plain wrap
//!    for stores while J/F use RPL (`unknown` on silicon). Mnemonic clash:
//!    `mm`=1 is `+!` in N/assembler but `++` in T, `mm`=3 is `+` in N but
//!    `+!` (described as the modulo increment) in T; T also calls r3/r7
//!    `dp` — the numeric modifiers here are normative \[2\]\[3\]\[10\].
//!    `((ri))` first selects a RAM cell, then reads a program-port word at
//!    the cell's 16-bit address, incrementing the cell modulo 65,536
//!    (modifier 0 for ordinary pointers; for r3/r7 the modifier selects
//!    the cell): `consensus` for common forms, nonzero ordinary modifiers
//!    unresolved (J applies the first-indirect update, A returns zero, N
//!    suggests invalid) \[11\]\[15\]\[4\].
//! 2. **Stack.** Six frames; for valid depths the top is the most recently
//!    pushed live frame. A/M begin at depth zero, wrap a push at depth six
//!    to slot zero and an empty pop to slot five; hardware overflow/
//!    underflow and reset retention are open (U-0190) (`single-source` as
//!    hardware evidence) \[11\]\[13\]\[1\].
//! 3. **Instruction encoding, costs, ALU/MAC/conditions.** Canonical
//!    encodings, words/slots (H = measured/specified class, E =
//!    model-based `single-source` exact counts), ALU operand forms, MAC
//!    order, condition selectors and MOD operations are in `dsp.rs`
//!    (`Op::decode` and friends) \[3\] §2.4, \[1\], \[10\], \[11\] (`consensus`
//!    for canonical shared forms). Unallocated encodings/fixed-field values
//!    have no established silicon meaning: decode as unresolved rather than
//!    inventing aliases or an illegal-instruction vector. P/M charge a PC
//!    write through LD one extra slot (including RET); A assigns none and
//!    decodes no `MOD F` form (`94`/`95` fall through as no-ops), so A is
//!    not a `MOD F` oracle \[11\]\[12\]\[13\]. Subopcodes `36`/`96`/`B6`
//!    (bit 8 clear) have unverified MAC meaning (`unknown`, U-0190).
//!    Measured and inferred timings can differ when fetches cross program
//!    regions or the destination is PC/EXT.
//! 4. **Gate array, PMC and mode word.** Programming sequence, partial
//!    reprogramming lead, PMC read permutations (A/P/M
//!    `(addr<<4)|((addr>>4)&15)` truncated, e.g. `$1234→$2343`; J rotate-
//!    left-4 `$2341`; F per-byte nibble swap `$2143`; T's "apparently a
//!    4-bit rotation" matches J), blind-operand rules and the full mode
//!    word (direction, raster +1/+31 / −31/−1, ordinary steps
//!    0,1,2,4,8,16,32 and selector-7 128/programmable displacement,
//!    nibble-overwrite merge, bits 9:5 reserved-preserve, address bits
//!    20:16) are in `board.rs` (`pm_access`, `pmc_read`, `step`)
//!    \[2\]\[3\]\[11\] (`consensus` normal sequence; `single-source` per
//!    model, `unknown` disputed cases, U-0192). Use the current cursor,
//!    then step once; keep mode and cursor distinct in state so bank-
//!    crossing and raster-vs-step precedence (both open) can be tested.
//!    N's 21-bit cursor vs F wrapping low 20 bits preserving the bus bit
//!    vs A/P/M packed-mode carry is a model choice (`Config`).
//! 5. **Reset and interrupts.** RESET starts the boot routine with
//!    interrupts disabled (routine clears ST, touches EXT5/EXT7,
//!    initializes external status and A, sets up separate PM4 descriptors
//!    for the three default IRAM handlers and the header read; stubs
//!    dispatch to a shared IROM handler that re-enables interrupts and
//!    returns, and IRAM stubs can be replaced by software) \[7\]\[8\]
//!    (`hw-measured` boot/handler behaviour). IE disables on acceptance
//!    and needs software re-enable; regular entry saves the return PC on
//!    the stack and vectors at a boundary (`single-source` precise stack
//!    model). RESET is separate from the IE gate in this model (inference
//!    from the separate RESB pin \[1\] p. 3); A instead routes reset
//!    through its interrupt path with IE forced on at power \[11\].
//!    Simultaneous priority, sampling, interrupt/SS interaction and entry
//!    latency are unknown; \[8\] also reports the SVP resetting itself
//!    after a few seconds of continuous interrupt handling, cause unknown
//!    (U-0196).
//! 6. **Retail IROM access traces** (`single-source` emulator evidence,
//!    headless Tower traces from base `0f6a5feef330`, instrumenting the
//!    program port including speculative fetches, stopping on any IROM
//!    access after the first cartridge fetch; external-port ROM reads were
//!    outside that trigger). The candidate image matched the hardware
//!    SHA-1, all four vectors and the reset/failure landmarks: with the US
//!    cartridge it read RESET at `$FFFC` at tick 7, fetched 63 words from
//!    `$FC08–$FC33`/`$FC38–$FC4A` at ticks 14–1099 and first fetched
//!    cartridge word `$0400` at tick 1141 (direct entry: tick 42), passing
//!    the header check. After the attract demo (Start at fields 900, 960,
//!    1040, 1310; C at 1100, 1160, 1230, each held 12 fields; from field
//!    1800 B held, steering left at field indices 100–127 mod 210 and
//!    right at 160–187 mod 210; fields counted from zero), headless
//!    captures of the beginner-race HUD confirmed driving in all four
//!    direct-entry runs. US NTSC (SHA-1
//!    `ff969ae53120cc4e7cb1a8a7e47458f2eb8a2165`), Japan NTSC domestic
//!    (`0ad38a3ab1cc99edac72184f8ae420e13df5cac6`), Europe PAL
//!    (`2c3812f8a010571e51269a33a989598787d27c2d`) and Europe beta PAL
//!    (`7b20041c3c808125bdd35076932d4ce085286710`): 4,000 fields direct
//!    entry each; candidate-IROM runs 4,000 (US) / 120 (others) fields;
//!    post-entry IROM accesses 0 in both; each pair matched on every
//!    field interval, VID2 and AUD1 digest. The candidate produced the
//!    same reset access count and entry tick in each run. No retail
//!    program in the measured paths used IROM after bootstrap. The direct
//!    entry in these runs predates the header-checking boot result (untraced
//!    paths and silicon timing open, U-0197). PMU counts over the 66.73349
//!    s US runs were 25,756,805,114 (direct) vs 25,756,810,599 (candidate)
//!    host user instructions per emulated second, including digest work.
//! 7. **Host mailbox.** A DSP XST write in mailbox mode sets bit 0 and
//!    replaces XST; a DSP PM0 mailbox read returns pre-clear status and
//!    clears bit 1; host XST writes set bit 1; a host status read samples
//!    then clears bit 0; XST reads alone preserve both flags — a one-word
//!    shared mailbox with directional notification bits, no queue
//!    (`consensus` normal polling/read side effects) \[3\] §§2.2.1–4, \[11\].
//!    Do not apply status side effects to debugger peeks or PM0
//!    external-memory reads. Byte accesses, same-tick set/clear priority
//!    and other PM0 bits need capture: P applies the word read side effect
//!    even for byte reads and bypasses the SVP handler for byte writes; F
//!    models simultaneous DSP-set/host-clear as set-wins. HP's pin table
//!    lists /LWR but no /UWR \[9\] (`single-source` lead): if complete, the
//!    board cannot tell an upper-byte store from none, so host byte writes
//!    to even DRAM addresses may not land — against the A/J lane merge
//!    (U-0193). The SVP drives cartridge /DTACK from its control decode
//!    \[9\] (`hw-measured` wiring); routing /DTACK through a 32X adapter
//!    makes the game run \[17\] (`single-source`).
//! 8. **VDP DMA from the cartridge.** For external-source DMA the VDP is
//!    main-bus master; route each source word through the cartridge
//!    responder, with the SVP delay at the external source response —
//!    one **DMA source beat** (same class as Mega CD Word RAM DMA),
//!    independent of VDP FIFO delay or a 68000 cycle. N §4's source `+2`
//!    observation is repeated only by SM \[17\] (`single-source` game
//!    observation; `consensus` one-beat latency as a model) \[11\]\[14\]\[12\].
//!    Streaming model: `sample = previous_source_word`,
//!    `next_latch = resolved_word_at_current_source` per qualified beat:
//!    with first source S and three beats the VDP receives
//!    `[initial_latch, data(S), data(S+2)]` and the latch ends holding
//!    `data(S+4)` (no wrap); a post-transfer flush would add a spurious
//!    beat. Initial latch (this model: zero), persistence across transfers
//!    and exact source qualification are open (U-0195): A swaps on any
//!    selected cart read while DMA-active and zeroes only at power; G
//!    applies its approximation across `$000000–$3FFFFF`, skips the first
//!    destination write and reduces length by one; P/F rewind the source
//!    by a word for ROM/linear DRAM (`single-source` per model).
//! 9. **Clocking, bus ordering and polling.** Measured (`hw-measured`,
//!    manual reading precision) \[4\]: steady external ROM MPYA with host
//!    stopped 216 ns/instruction (~five DSP clocks per ROM fetch slot,
//!    nominal inference); IRAM MPYA runs of 3/16/64 at 53/45/43.75 ns
//!    (long runs approach one DSP clock per slot); mixed 250-frame PAL
//!    workload: external ROM 426,864 runs, IRAM and IROM 626,265 each
//!    (relative throughput only); external BRA two slots either path;
//!    program-as-data `((ri))` read executing from ROM charges three slots
//!    (opcode fetch, discarded speculative fetch, data read — the next
//!    opcode is then fetched again as the next instruction's normal
//!    fetch); with an IRAM data target the external next-opcode fetch
//!    still repeats (~30 ns gap, ~70 ns address burst), so charge fetches
//!    per actual region and track fetch/data sources separately — do not
//!    scale mixed-region operations by one blanket ROM cycle. A charges
//!    4 clocks to an external program read and 1 internally without the
//!    explicit discarded fetch; P uses 850 slots/scanline and J three
//!    instructions per 68000 cycle (`single-source` throughput models, no
//!    per-transfer latency). Phase, PM waits, ROM interleave, DRAM
//!    refresh and region-change penalties still require measurement
//!    (U-0194). Scheduling contract: commit bytes, mailbox flags, PMC
//!    updates and the DMA word once per completed beat/resolved port
//!    access; do not reapply a read-clear while a beat waits; main-bus
//!    ownership during DMA blocks new 68000 beats but a shared-DRAM stall
//!    halts only the cartridge — do not stall all DSP work for VDP bus
//!    ownership. Preserve DSP clock phase, pending requests/effects,
//!    pipeline phase, RAM, registers/stack, mailbox/interrupt state, PM
//!    descriptors, PMC phase and the DMA latch in save state (bus timing
//!    unresolved: U-0005, U-0120; halt: U-0016). Polling/idle shortcuts in
//!    other emulators (P/G sleep on raw PM0 at DSP word PCs `$0400`,
//!    `$C28F` with bit 1 clear, wake on host XST write; PM4 DRAM
//!    `$30FE08` at `$042A` and `$30FE06` at `$2789` on zero, wake on
//!    nonzero host write; J checks loop PCs `$0425`/`$2789` and gates
//!    entry until host XST; P's compiler cuts run budget on zero reads;
//!    P's ARM build runs the DSP every 16th line) are emulator speed
//!    hacks, not hardware: they skip bus transactions and may change
//!    phase or lose wakeups, and none may be default behaviour or a test
//!    oracle. Adopting one requires a `HACK-NNNN` registration per
//!    `docs/process/HACKS.md` (content-hash key, `HackId` gate, runtime
//!    visibility, disable switch, `tech-debt:hack` issue); this crate
//!    executes every polling instruction and transaction.
//! 10. **Divergences (dispositions).** IROM/reset: HB's final vector list
//!     wins over T RG A.06/N §3's open boot and HB's own inconsistent
//!     introductory list; T's candidate ROM word `$00E7` is byte `$1CE`,
//!     the header entry HB loads; P/G/M start at `$0400` (M maps cart ROM
//!     over IROM despite declaring an image), A models separate IROM.
//!     This crate without an image takes HB's bootstrap result instead of
//!     the P/G/M fixed entry, and keeps an overlay like M's for the library
//!     only.
//!     A vs AL resolved for selector 3 = high word, F = low word (only
//!     superseded T2007 disagrees). ST/arithmetic: HF establishes MACS,
//!     six conditional flag/input selectors and some OP/L/OV; complete
//!     silicon equations open (U-0191). Memory-port control: T-final/F
//!     split pins vs A/P/M either-pin; HE's ST6-alone failure (registers
//!     unnamed) fits the split model if the register was EXT0/1; descriptor
//!     sequencing, PMC permutation and custom-step readings differ per
//!     model, and T's single-half reprogramming is implemented by none
//!     (U-0192). Host halt/interrupt: N associates `$A15006` with
//!     pre/post-DMA control; J halts on exact `$000A`, F on low nibble A,
//!     A/P/M omit; N/HT disagree on `$A15008`'s suspected role; neither
//!     control has a pin-level trace (U-0016, U-0196). DRAM/DMA: A/J/F
//!     include linear mirrors, P/G/M mainly the first window (M returns
//!     `$FFFF` for mirrors); A/G/P/M share one cell permutation (retail
//!     test-code lineage, not independent agreement) and omit cell writes,
//!     F applies a different read/write permutation, J has no cell windows.
//!     Timing: HT measures region/class costs; A's 4/1 costs, M's ~23 MHz
//!     counts, P's scanline budget and J's per-host-cycle budget are model
//!     choices establishing no exact DSP/host phase relation.
//!
//! # Known unknowns
//!
//! - [U-0005] — MD bus arbiter waits/refresh/DMA interaction.
//! - [U-0016] — `$A15006` halt register: stop, resume and readback semantics.
//! - [U-0102] — VDP FIFO and DMA startup delay.
//! - [U-0120] — Bus effect edge for transaction ordering.
//! - [U-0122] — Tick half-period (div7/div15 DSP clock edges off-grid).
//! - [U-0190] — ISA edge cases: direct r3/r7, RB indexing, RPL window vs
//!   HF's step reading, store-side RPL, double-indirect modifiers, PC
//!   read/write phase, stack over/underflow, P writes, program-memory
//!   store, invalid bits/opcodes, optional MAC bit, unimplemented MOD
//!   variants. Probe with one-instruction seeded-state tests.
//! - [U-0191] — Flag/condition truth tables: carry/borrow and OV boundary
//!   equations, OP saturation vs suppression (AL readback), MACS
//!   interactions, MOD flags, condition 0 with F=1, USR0 phase, unknown
//!   selectors, ST input write/read masking.
//! - [U-0192] — EXT matrix and PM cursor: all pin combinations by port/
//!   direction, EXT5 init/read, non-blind/interrupted/single-half PMC
//!   programming, unequal-byte PMC permutation, custom displacement,
//!   cursor wrap, invalid bits, raster precedence and raster reads, PM
//!   IRAM reads.
//! - [U-0193] — Host decode and mailbox: byte lanes and /UWR wiring, holes,
//!   unused offsets, disconnected bits, cell permutation lineage vs F and
//!   cell stores, PM0 upper bits, zero-command behaviour, simultaneous
//!   set/clear priority.
//! - [U-0194] — Clock/domain and shared access: PAL/NTSC ratios and phases,
//!   program-crossing costs, per-mode PM delays, DRAM refresh, arbitration
//!   vs CPU/Z80/VDP.
//! - [U-0195] — DMA source pipeline: initial/persistent delayed word, ROM
//!   vs linear/mirrored/cell windows, source wrap, one-word and
//!   interrupted/back-to-back transfers, host bus residue.
//! - [U-0196] — Reset and interrupts: cold/warm retention, `$A15008`,
//!   INT0/INT2 triggers and INT1 edge, raw EXT0 bits 12:10 as interrupt
//!   enables, priority/stack/sampling/timing, self-reset under continuous
//!   interrupts, host gating, SS relation.
//! - [U-0197] — Retail IROM coverage: untraced retail paths after boot,
//!   bootstrap duration and a hardware capture of the post-boot state.
//!
//! # References
//!
//! 1. Samsung, [SSP1601 DSP Core Datasheet](https://notaz.gp2x.de/docs/SSP1601.pdf),
//!    pp. 1–5 (`official`).
//! 2. Tasco Deluxe, *SVP Reference Guide* and *SVP Register Guide*, final
//!    revision 2008-02-06, reverse-engineered from US *Virtua Racing* code
//!    (`single-source`). notaz's SVP page links these at their original host,
//!    which is offline; archived copies:
//!    [register guide](http://web.archive.org/web/20090402221740/http://www.sharemation.com:80/TascoDLX/SVP%20Register%20Guide%202008.02.06.txt),
//!    [reference guide](http://web.archive.org/web/20090402221733/http://www.sharemation.com:80/TascoDLX/SVP%20Reference%20Guide%202008.02.06.txt).
//!    RG = register guide (final-revision sections). T2007 is the superseded
//!    2007-02-11 register guide, cited only for history:
//!    [archived copy](http://web.archive.org/web/20080209112856/http://www.sharemation.com:80/TascoDLX/SVP%20Register%20Guide%202007.02.11.txt).
//! 3. notaz, [SVP documentation](https://notaz.gp2x.de/docs/svpdoc.txt),
//!    rev. 2014 (`single-source` unless independently corroborated).
//! 4. svpdev, [timing experiments](https://github.com/jdesiloniz/svpdev/wiki/Timings)
//!    (`hw-measured` for reported scope/throughput).
//! 5. svpdev, [external-register experiments](https://github.com/jdesiloniz/svpdev/wiki/External-registers-behaviour)
//!    (`hw-measured` for stated experiments).
//! 6. svpdev, [flag experiments](https://github.com/jdesiloniz/svpdev/wiki/Condition-flags)
//!    (`hw-measured` for tested cases).
//! 7. svpdev, [internal-ROM behaviour](https://github.com/jdesiloniz/svpdev/wiki/Internal-ROM)
//!    (`hw-measured` final vector list and boot analysis).
//! 8. svpdev, [interrupt experiments](https://github.com/jdesiloniz/svpdev/wiki/Interrupts)
//!    (`hw-measured` observations).
//! 9. svpdev, [board wiring](https://github.com/jdesiloniz/svpdev/wiki/Virtua-Racing-catridge-pinouts-and-layout)
//!    and [die analysis](https://github.com/jdesiloniz/svpdev/wiki/SVP-decap-and-details)
//!    (`hw-measured` wiring/die, `single-source` inferred function). The pin
//!    table shows the SVP driving cartridge /DTACK (pin 28 to B20) and
//!    receiving A1–A23, /AS, /ASEL, /CE0, /CAS0, /LWR, /VRES, HSYNC and an
//!    inverted, delayed 68000 clock (B19). No /UWR input is listed.
//! 10. svpdev assembler at `043ea7211d2dc416eaf6d826b448f06802f8158a`:
//!     `tools/ssp16asm/src/assembler/instructions.rs`:275–975 (encoders),
//!     992–1915 (encoding tests); `tools/ssp16asm/src/asm/operators.rs`:111–149.
//!     Assembler evidence, `single-source`.
//! 11. ares authors, [ares at 1875ec6ec4942e162b1ac84ed482dc8d960ed69f](https://github.com/ares-emulator/ares/tree/1875ec6ec4942e162b1ac84ed482dc8d960ed69f).
//!     DSP files under `ares/component/processor/ssp1601/`, board
//!     `ares/md/cartridge/board/svp.cpp`.
//! 12. `PicoDrive` authors, [PicoDrive at 91a378c503e3ae7fa1966b19b55b18f234b98f60](https://github.com/libretro/picodrive).
//!     DSP and board files under `pico/carthw/svp/`, selection `pico/carthw.cfg`.
//! 13. MAME contributors, [MAME at 812ca3447c89fea656da0767368123609b712b0d](https://github.com/mamedev/mame/tree/812ca3447c89fea656da0767368123609b712b0d).
//!     DSP/disassembler `src/devices/cpu/ssp1601/ssp1601.cpp` and
//!     `ssp1601d.cpp`, board `src/devices/bus/megadrive/svp.cpp`.
//! 14. Eke-Eke, [Genesis Plus GX at 2499cd3e3d1d8b7d0130d8b2825adb4cc608b2c0](https://github.com/ekeeke/Genesis-Plus-GX/tree/2499cd3e3d1d8b7d0130d8b2825adb4cc608b2c0).
//!     DSP/board files under `core/cart_hw/svp/`, detection in
//!     `core/cart_hw/md_cart.c`, DMA in `core/vdp_ctrl.c`.
//! 15. jgenesis authors, [jgenesis at c00da91eaf406d7bef8775a498646b2e2db51d6c](https://github.com/jgenesis-revs/jgenesis).
//!     Board `backend/genesis-components/src/svp.rs`, decoder
//!     `backend/genesis-components/src/svp/ssp1601.rs`.
//! 16. `MegaDrive_MiSTer` authors, [MegaDrive_MiSTer at 1b3f21f4dc958a3e133c40e1828ba531b87a56f9](https://github.com/MiSTer-devel/MegaDrive_MiSTer).
//!     `rtl/SVP/SSP160x.vhd` and `rtl/SVP/SVP.vhd`. FPGA model, `single-source`
//!     where it differs.
//! 17. `SpritesMind` contributors, [SVP research thread](https://gendev.spritesmind.net/forum/viewtopic.php?t=2570)
//!     (game command protocol, DRAM handshake words) and notaz,
//!     [SVP /DTACK discussion](https://gendev.spritesmind.net/forum/viewtopic.php?p=35460)
//!     (routing /DTACK through a 32X adapter makes *Virtua Racing* run),
//!     `single-source`. The DMA latency remark in the second thread only
//!     cites \[3\], so it is not independent evidence.
//!
//! [U-0005]: archived source
//! [U-0016]: archived source
//! [U-0102]: archived source
//! [U-0120]: archived source
//! [U-0122]: archived source
//! [U-0190]: archived source
//! [U-0191]: archived source
//! [U-0192]: archived source
//! [U-0193]: archived source
//! [U-0194]: archived source
//! [U-0195]: archived source
//! [U-0196]: archived source
//! [U-0197]: archived source
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

use alloc::borrow::Cow;

mod board;
mod dsp;

/// Pure first-word decoder shared by the execution engine and static listings.
pub mod isa {
    pub use crate::dsp::{Alu, Destination, Mac, Modify, Op, Operand};
}
mod state;

#[cfg(test)]
mod spec_rows;
#[cfg(test)]
mod tests;

use top_bus::CycleKind;
use top_state::{MemBlock, MemClass, MemId};
use top_time::Time;

pub use board::HostResponse;
pub use state::Scalars;
use state::{Phase, Pipeline};

/// Nominal PAL-derived clock hypothesis, one DSP clock per seven MD ticks.
pub const DSP_TICKS: u64 = 7;
pub const IROM_BYTES: usize = 2048;

/// HACK-0021: deterministic SSP clock enhancement, relative to `DSP_TICKS`.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
#[repr(u8)]
pub enum ClockMultiplier {
    #[default]
    Hardware = 2,
    OneAndHalf = 3,
    Double = 4,
    Triple = 6,
    Quadruple = 8,
}

impl ClockMultiplier {
    /// Clock edges are `ceil(k * 14 / multiplier_in_halves)` MD ticks.
    /// The absolute tick encodes the fractional phase, including on restore.
    /// Hardware retains the original origin-relative seven-tick cadence.
    pub(crate) const fn after(self, at: u64) -> u64 {
        if matches!(self, Self::Hardware) {
            return at.saturating_add(DSP_TICKS);
        }
        let halves = self as u64;
        let remaining = 14 - (at % 14 * halves) % 14;
        at.saturating_add(remaining.div_ceil(halves))
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Halt {
    ExactWord,
    LowNibble,
    Ignore,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PmcReadback {
    RotateWord,
    DuplicateMiddleNibble,
    SwapByteNibbles,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ConditionZero {
    Never,
    Always,
    Unresolved,
}

/// Explicit choices for unresolved hardware behavior. Record these choices
/// and both media identities in the composition's machine identity.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[allow(clippy::struct_excessive_bools)] // Independent hardware hypotheses.
pub struct Config {
    pub clock_multiplier: ClockMultiplier,
    pub halt: Halt,
    pub pmc_readback: PmcReadback,
    /// Condition selector 0 when F=1. F=0 always passes. The baseline
    /// follows HF's tentative hardware reading and F (always); ares uses
    /// never (U-0191).
    pub condition_zero: ConditionZero,
    /// Permit direct storage in r3/r7 (short indirection is unaffected).
    pub direct_short_storage: bool,
    /// Use RB=0 short addressing even when RB is nonzero. Otherwise surface
    /// an unresolved instruction for those addressing forms.
    pub ignore_rb: bool,
    /// Apply the RPL window on first-indirect stores.
    pub store_rpl: bool,
    /// Interpret upper-only stores as wired into the host DRAM interface.
    pub host_upper_dram_write: bool,
    /// Preserve the bus-side bit when a PM cursor crosses a 20-bit boundary.
    pub preserve_pm_bus_bit: bool,
    /// Expose IRAM to programmable reads as well as writes.
    pub pm_iram_reads: bool,
    /// Apply raster stepping to DRAM reads as well as writes.
    pub pm_raster_reads: bool,

    /// Use either ST output for EXT0–3 instead of the split-pin baseline.
    pub either_pm_pin: bool,
    /// Use suppression instead of saturation on protected ADD/SUB overflow.
    pub suppress_overflow: bool,
    /// Programmable ordinary step 7 instead of the fixed 128-word model.
    pub custom_step: bool,
    /// Apply the delayed DMA source response to the cell aliases.
    pub dma_cells: bool,
    /// Retain board state and RAM on RESET. Cold construction always zeros RAM.
    pub retain_on_reset: bool,
    /// Set from the supplied media by the constructor. Determines the
    /// valid pipeline durations for the HACK-0010 program mapping.
    pub cartridge_boot: bool,
}

impl Config {
    pub const BASELINE: Self = Self {
        clock_multiplier: ClockMultiplier::Hardware,
        halt: Halt::ExactWord,
        pmc_readback: PmcReadback::RotateWord,
        condition_zero: ConditionZero::Always,
        direct_short_storage: false,
        ignore_rb: false,
        store_rpl: true,
        host_upper_dram_write: true,
        preserve_pm_bus_bit: false,
        pm_iram_reads: true,
        pm_raster_reads: false,

        either_pm_pin: false,
        suppress_overflow: true,
        custom_step: false,
        dma_cells: false,
        retain_on_reset: true,
        cartridge_boot: false,
    };
}

/// Physical cartridge resource presented to the composition for arbitration.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Resource {
    Rom,
    /// A cartridge program read in the missing internal ROM overlay.
    RomOverlay,
    Dram,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Request {
    pub resource: Resource,
    pub kind: CycleKind,
    pub word: u32,
    pub data: u16,
    pub at: Time,
}

/// Result of servicing one nominal DSP edge.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Event {
    /// The next edge was outside the exclusive bound or time is exhausted.
    Outside,
    /// Clock or pipeline progress without instruction retirement.
    Running,
    Halted,
    Waiting(Request),
    Reset,
    Interrupt(u8),
    MissingIrom {
        address: u16,
        kind: CycleKind,
    },
    Instruction {
        opcode: u16,
        slots: u8,
    },
    /// Canonically unallocated opcode or operand with unresolved semantics.
    Unresolved(u16),
}

/// What the composition needs to know about a [`Svp::run`] batch.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Batch {
    /// Edges serviced, one per equivalent `clock` call.
    pub edges: u64,
    /// A RESET edge completed.
    pub reset: bool,
    /// Stopped at `next_edge` on an IROM word nobody supplies.
    pub missing_irom: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct InvalidIrom;

pub struct Svp<'a> {
    config: Config,
    rom: Cow<'a, [u8]>,
    irom: Option<Cow<'a, [u8; IROM_BYTES]>>,
    s: Scalars,
    data: MemBlock,
    iram: MemBlock,
    dram: MemBlock,
}

/// Passive view of the actual stores and latches. Reading it cannot issue an
/// EXT strobe, pop a stack frame or advance the DSP.
pub struct Inspection<'a> {
    pub registers: Scalars,
    pub product: u32,
    /// The fetch cursor can already point at the extension or the next instruction.
    pub instruction_pc: Option<u16>,
    pub pipeline: &'static str,
    pub opcode: u16,
    /// PM0–4 and EXT5 descriptors as (21-bit word cursor, mode).
    pub reads: [(u32, u16); 6],
    pub writes: [(u32, u16); 6],
    pub pmc_phase: &'static str,
    pub pmc_address: u16,
    pub pmc_mode: u16,
    pub displacement: i16,
    pub xst: u16,
    pub status: u16,
    pub halted: bool,
    pub inputs: u8,
    pub pending: u8,
    pub data: &'a [u8],
    pub iram: &'a [u8],
    pub dram: &'a [u8],
    pub irom: Option<&'a [u8]>,
    pub cart: &'a [u8],
}

impl Svp<'_> {
    #[must_use]
    pub fn inspect(&self) -> Inspection<'_> {
        use state::PmcPhase;
        let s = &self.s;
        Inspection {
            registers: *s,
            product: self.product(),
            instruction_pc: match s.pipe.phase {
                Phase::Reset | Phase::Delay => None,
                Phase::Boundary | Phase::Opcode => Some(s.pc),
                Phase::Extension | Phase::Speculate | Phase::ProgramData => {
                    Some(s.pc.wrapping_sub(1))
                }
                Phase::Execute | Phase::Write => {
                    Some(s.pc.wrapping_sub(
                        1 + u16::from(dsp::Op::decode(s.pipe.opcode).has_extension()),
                    ))
                }
            },
            pipeline: match s.pipe.phase {
                Phase::Reset => "reset",
                Phase::Boundary => "boundary",
                Phase::Opcode => "opcode",
                Phase::Extension => "extension",
                Phase::Speculate => "speculate",
                Phase::ProgramData => "program_data",
                Phase::Execute => "execute",
                Phase::Write => "write",
                Phase::Delay => "delay",
            },
            opcode: s.pipe.opcode,
            reads: s.reads.map(|d| (d.cursor, d.mode)),
            writes: s.writes.map(|d| (d.cursor, d.mode)),
            pmc_phase: match s.pmc.phase {
                PmcPhase::Address => "address",
                PmcPhase::Mode => "mode",
                PmcPhase::Armed => "armed",
            },
            pmc_address: s.pmc.address,
            pmc_mode: s.pmc.mode,
            displacement: s.pmc.displacement,
            xst: s.xst,
            status: s.status,
            halted: s.halted,
            inputs: s.inputs,
            pending: s.pending,
            data: self.data.bytes(),
            iram: self.iram.bytes(),
            dram: self.dram.bytes(),
            irom: self.irom.as_deref().map(<[_; IROM_BYTES]>::as_slice),
            // The external ROM window is one megaword, even on larger images.
            cart: &self.rom[..self.rom.len().min(0x20_0000)],
        }
    }
}

impl<'a> Svp<'a> {
    /// Origin is an MD reference tick. The first DSP effect can occur one
    /// clock later (at hardware speed), or at the next accelerated grid
    /// edge. Both media images use big-endian words.
    ///
    /// # Errors
    /// Returns an error if the IROM image length is incorrect.
    pub fn new(
        config: Config,
        rom: &'a [u8],
        irom: &'a [u8],
        path: [u8; 4],
        origin: u64,
    ) -> Result<Self, InvalidIrom> {
        let irom: &[u8; IROM_BYTES] = irom.try_into().map_err(|_| InvalidIrom)?;
        Ok(Self::with_media(
            config,
            Cow::Borrowed(rom),
            Some(Cow::Borrowed(irom)),
            path,
            origin,
        ))
    }

    /// Supplies owned immutable media to a machine which owns its devices.
    #[must_use]
    pub fn owned(
        config: Config,
        rom: alloc::vec::Vec<u8>,
        irom: [u8; IROM_BYTES],
        path: [u8; 4],
        origin: u64,
    ) -> Svp<'static> {
        Svp::with_media(
            config,
            Cow::Owned(rom),
            Some(Cow::Owned(irom)),
            path,
            origin,
        )
    }

    /// Selects the HACK-0010 reset path without supplying internal ROM data:
    /// RESET applies the documented bootstrap result (crate header, note 5).
    #[must_use]
    pub fn without_irom(
        config: Config,
        rom: alloc::vec::Vec<u8>,
        path: [u8; 4],
        origin: u64,
    ) -> Svp<'static> {
        Svp::with_media(config, Cow::Owned(rom), None, path, origin)
    }

    #[must_use]
    pub const fn using_cartridge_boot(&self) -> bool {
        self.irom.is_none()
    }

    fn with_media(
        config: Config,
        rom: Cow<'a, [u8]>,
        irom: Option<Cow<'a, [u8; IROM_BYTES]>>,
        path: [u8; 4],
        origin: u64,
    ) -> Self {
        let ram = |key, bytes| MemBlock::new(MemId { path, key }, MemClass::Volatile, bytes);
        Self {
            config: Config {
                cartridge_boot: irom.is_none(),
                ..config
            },
            rom,
            irom,
            s: Scalars::power(config.clock_multiplier.after(origin)),
            data: ram(1, 1024),
            iram: ram(2, 2048),
            dram: ram(3, 131_072),
        }
    }

    #[must_use]
    pub const fn next_edge(&self) -> Time {
        Time::md(self.s.next)
    }

    #[must_use]
    pub const fn scalar_seed(origin: u64) -> Scalars {
        Scalars::power(origin.saturating_add(DSP_TICKS))
    }

    #[must_use]
    pub const fn scalars(&self) -> Scalars {
        self.s
    }

    /// Assert RESET before the next DSP edge. The supplied IROM performs
    /// the boot routine after the vector fetch; without one, that edge applies
    /// the routine's result again (HACK-0010).
    pub fn reset(&mut self) {
        if self.config.retain_on_reset {
            self.s.st &= !dsp::IE;
            self.s.pending = 0;
            self.s.halted = false;
            self.s.halt_word = 0;
            self.s.pipe = Pipeline::at(Phase::Reset);
        } else {
            self.s = Scalars::power(self.s.next);
            for block in [&mut self.data, &mut self.iram, &mut self.dram] {
                let _ = block.fill(0, block.len(), 0);
            }
        }
    }

    /// Latch already-qualified interrupt edges (bits 0–2). The board
    /// source wiring and synchronization are a composition responsibility.
    pub fn interrupt(&mut self, lines: u8) {
        self.s.pending |= lines & 7;
    }

    /// Set the sampled levels used for ST readback and conditions.
    pub fn set_user_inputs(&mut self, pins: u8) {
        self.s.inputs = pins & 3;
    }
}

fn word(bytes: &[u8], index: usize) -> u16 {
    let i = index * 2;
    match bytes.get(i..i + 2) {
        Some([hi, lo]) => u16::from_be_bytes([*hi, *lo]),
        _ => 0xffff,
    }
}
