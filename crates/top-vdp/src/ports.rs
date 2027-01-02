// SPDX-License-Identifier: MPL-2.0
//! MD CPU word ports, FIFO, DMA slot service, 128 KiB mode and the
//! debug register (`Ports`, `DmaPhase`). Slot schedules are in
//! `crates/top-vdp/src/slots.rs`; rendering is in
//! `crates/top-vdp/src/ports/render.rs`; crate-level behaviour notes, the
//! claim index and references are in `crates/top-vdp/src/lib.rs`.
//!
//! ### Command port
//!
//! The control port feeds a 17-bit address and a code, in two words, plus a 1-bit latch that says which half is expected.
//!
//! **Latch clear, word bits 15–14 = `10`:** register write, as above. Latch stays clear.
//!
//! **Latch clear, word bits 15–14 ≠ `10`:** first half of a command.
//!
//! ```text
//! bit 15 14 | 13 12 11 10 9 8 7 6 5 4 3 2 1 0
//!    CD1 CD0 | A13 …………………………… A0
//! ```
//!
//! CD1, CD0 are stored. Address bits A13–A0 are stored. The latch is set. Address bits A16–A14 and code bits CD5–CD2 are not changed by this write.
//!
//! **Latch set:** this word is the second half, even if bits 15–14 look like a register write.
//!
//! ```text
//! bit 15–8 ignored in practice (write 0)
//! bit 7     CD5   DMA arm
//! bit 6     CD4
//! bit 5–4   CD3 CD2
//! bit 3     write 0
//! bit 2–0   A16 A15 A14
//! ```
//!
//! The latch is cleared. The address register now holds A16–A0. The code is CD3–CD0, with one extra constraint on reads: a read is decoded from the low five bits, so CD4 must be 0. A write is decoded from the low four bits, so CD4 does not select the write target.
//!
//! CD1 CD0 = `10` on the first word is the register-write prefix above, and that word never becomes the first half of a command. A command code whose CD1 CD0 are `10` (including `0010`) cannot be issued. `0010` is not CRAM read.
//!
//! | CD4 CD3 CD2 CD1 CD0 | target | longword, address 0, DMA clear |
//! |---|---|---|
//! | 0 0000 | VRAM read. The prefetch returns the whole word. | `$00000000` |
//! | 0 0001 | VRAM write. | `$40000000` |
//! | 0 0011 | CRAM write. | `$C0000000` |
//! | 0 0100 | VSRAM read. | `$00000010` |
//! | 0 0101 | VSRAM write. | `$40000010` |
//! | 0 1000 | CRAM read. Nine stored bits, returned in the Genesis CRAM bus layout; the unused bits come from FIFO residue. | `$00000020` |
//! | 0 1100 | Undocumented 8-bit VRAM read. One byte, from the byte at address XOR 1. The other eight bits of the word come from FIFO residue. | bit pattern only: second-word bits 5 and 4 set (`$00000030`). Not a longword Plutiedev lists. |
//! | 1 0000, 1 0100, 1 1000, 1 1100 | Not a write. CD4 set on a read code is an invalid read. | — |
//! | other write (low four bits not 0001, 0011 or 0101) | No store. Do not invent a destination. CD4 still does not redirect it. | — |
//!
//! The longwords are Plutiedev's command page (`https://plutiedev.com/vdp-commands`, fetched 2026-11-29) and they match this bit layout: read CRAM is `$00000020`, which is CD3 = 1 and CD1 CD0 = `00`, code `1000` (0x08), not `0010`. Genesis Plus GX decodes a data-port read with `code & 0x1F` and has cases for 0x00 (VRAM), 0x04 (VSRAM), 0x08 (CRAM) and 0x0C (the 8-bit VRAM read). Its writes use `code & 0x0F`, so bit 4 (CD4) is ignored for the destination. ares sets an internal "command ready" flag from CD4 OR CD0; that flag is not a destination select. What else CD4 does, beyond "a read with CD4 set is invalid, and a write ignores CD4", is `unknown` (Nemesis's FIFO ROM).
//!
//! **Invalid read.** A data-port read whose code is not one of the four read rows does not complete. Exodus's author reports hardware tests: the CPU waits on that read, and a reset does not recover it; only a power cycle does. `BlastEm` freezes the CPU into the debugger on the same codes. Genesis Plus GX's comment says the same ("normally locks VDP, hard reset required") but the code only logs and returns. ares logs and completes the read. Implement the lock-up. Confidence: `hw-measured` as reported by the Exodus author, not re-run for this spec; `consensus` of Exodus, `BlastEm` and the Genesis Plus GX comment. ares is the outlier, not the rule.
//!
//! **Invalid write.** No RAM is updated. Genesis Plus GX still charges a FIFO entry two slots when CD2 and CD1 are both 0, and one slot otherwise, even though the entry stores nothing. That slot cost is `single-source`. Do not treat an invalid write as a free no-op, and do not treat it as a VRAM write.
//!
//! CD5 can arm a new DMA when register `$01` bit 4 is set. A 68k→VDP transfer or a copy starts from this second write. A newly armed fill starts after a data-port write drains from the FIFO. See Fill for the M1 and CD5 rules during a running fill.
//!
//! **What clears the latch (the "pending flag" of the two-word command):**
//!
//! | event | latch |
//! |---|---|
//! | Second control word | cleared, command accepted |
//! | Data-port read | cleared |
//! | Data-port write | cleared |
//! | Status read (control-port read) | cleared |
//!
//! Status read clears the latch in ares, `BlastEm`, Genesis Plus GX and Exodus. `consensus`. `BlastEm`'s control-port read clears the two-word command latch together with the sprite overflow and collision flags.
//!
//! The address does not increment on a control write. It increments when a data-port read or write is accepted, and when a DMA beat completes.
//!
//! Setting up a read causes the VDP to fetch the addressed word into the read buffer at the next opportunity (a free slot, and a VRAM read takes two byte fetches in 64 KiB mode). The CPU's read of the data port returns the buffer and then arms the fetch of the next word at address+increment. If the buffer is empty, the CPU is stalled until the fetch completes.
//!
//! Kabuto measured a collision: if the 68000 writes the control port in the window after a VRAM data read but before the VDP has finished the *next* prefetch and the increment, a register-shaped write is combined (AND) with the address, either before or after the increment, and that mangled value is what gets written as the register number and data. The register write still happens, because the top two bits already selected it. `hw-measured`. The exact cycle window is a new unknown; the FIFO test ROM is the oracle.
//!
//! CRAM and VSRAM are word devices. Their address is the byte address shifted right by 1, and only the low bits are decoded (CRAM: 6 bits, 64 entries; VSRAM: enough bits for the populated words, nominally 40). A CRAM or VSRAM read returns the stored word in the low bits and fills the unused high bits from bus residue (`BlastEm` keeps the previous FIFO word's unused bits). `single-source` for the residue source; the fact that unused bits are not driven by the RAM is `consensus`.
//!
//! ### FIFO
//!
//! Four entries. Each entry holds:
//!
//! - the 16-bit data word
//! - the address to write (the address register's value at the moment the word was pushed)
//! - the code (target)
//! - a delay before the entry may be popped
//! - for 64 KiB VRAM, a phase: low byte still to do, or high byte still to do
//!
//! A data-port write, and a 68k→VDP DMA beat, push one entry and **then** add the auto-increment to the address register. The increment is not delayed until the VRAM write. A full FIFO stalls the writer (68000 DTACK held, or the DMA beat withheld) until a pop frees an entry.
//!
//! Pop rules, 64 KiB VRAM write (code 0001):
//!
//! 1. One slot writes the byte at address XOR 1, which is the high byte of the word on the 68000 bus (the VDP's internal byte lane is swapped relative to the 68000; Kabuto).
//! 2. A later slot writes the other byte at the original address.
//! 3. The entry is freed only after the second byte.
//!
//! So one VRAM word costs two slots. CRAM, VSRAM, and VRAM while the 128 KiB map is selected, cost one slot per word: the whole word is written in that slot. Kabuto measured the resulting throughput; see DMA.
//!
//! The entry is not eligible on the slot in which it was pushed. `BlastEm` waits 3 slots (`FIFO_LATENCY` 3). ares loads a latency of 2 and can pop on the second later slot. Both are tuned to Nemesis's FIFO test ROM. **Divergence.** The test ROM is the authority; until it is run, implement the `BlastEm` delay of 3 slots and tag the test `single-source`.
//!
//! Refresh slots do not pop the FIFO. A refresh slot also blocks a 68k→VDP DMA *source* read on the immediately following slot. ares does this on every line: the refresh tick sets a flag that is still set when the next tick decides whether to fetch. `BlastEm`'s inactive-line path passes the real slot into that test, so the slot after a refresh is skipped there too. `BlastEm`'s active-line path passes a sentinel of −1, and the test treats −1 as "not after a refresh", so the active line does not apply the block. Kabuto measured the fast path skipping two internal cycles, five times a line, at each refresh. The block stands (`consensus` of ares, `BlastEm`'s inactive path, and Kabuto). The −1 sentinel is a `BlastEm` active-path quirk, not a second rule. The source read itself is not limited to `~` slots; see DMA.
//!
//! Empty and full, as seen in the status register, track this queue. Empty means no entry is waiting. Full means a push would stall. The flags update when the push or the pop happens, not at the end of the line.
//!
//! VRAM byte order is why a fill and a copy look byte-swapped. In the 64 KiB map the DRAM stores bytes in the opposite order from the 68000, and the VDP swaps them back on the port. Internal copies and fills that write a single byte go through the swapped lane, so the byte lands at address XOR 1. Kabuto, `hw-measured`.
//!
//! ### FIFO stalls and the CPU
//!
//! A 68000 data-port write while the FIFO is full inserts wait states until a pop frees an entry. The wait is an integer number of slots, hence 16 master clocks per waited slot in normal H40 and 20 in normal H32, with the stretched-sync slots costing whatever that slot's master-clock length is (Exodus's per-section budget, not a flat 16). A data-port read while the prefetch buffer is not ready stalls the same way. Control-port and HV and status reads are not FIFO operations and do not take a VRAM slot. PSG writes do not take a VRAM slot.
//!
//! The stall is on the 68000 bus. What a Z80 banked read of 68000 space does while a DMA is holding that bus is `U-0006`. The 68000 work-RAM refresh the arbiter steals, and how it lines up with these slots, is `U-0005`. This spec's `r` slots are the VDP's own VRAM refresh, which is a different mechanism.
//!
//! ### DMA
//!
//! Three operations, selected by register `$17` bits 7–6. All three use the length in `$13`/`$14` and the address/code set by the command. Length 0 means 65 536 beats.
//!
//! #### 68k → VDP
//!
//! Armed by CD5 on the second command word, when DMA is enabled and the type is 00 or 01. The VDP requests the 68000 bus immediately (bus request), and the 68000 grants it at the end of its current bus cycle. The 68000 is held off the bus until the length count reaches 0. It is not held for the FIFO to finish draining: the last words can still be in the FIFO after the bus is released. Kabuto (the transfer "ends" while the FIFO still has data, which is why his slow-transfer formula has a negative constant term). `hw-measured`.
//!
//! While the bus is held, the VDP reads one source word into a holding latch on each slot that is not a refresh and not the slot after a refresh, provided the FIFO has room for it (after the startup delay below). That read is a 68000-bus read. It is not a VRAM slot, and it is not limited to the `~` cells. The FIFO pop that writes the destination is a separate step and stays on external slots, subject to the pop latency above. ares fetches on the non-refresh tick and pushes the latched word into the FIFO when the FIFO is not full. Phase matters for a direct-colour DMA: the source word is prefetched, and the CRAM write happens when the FIFO pops, 2 or 3 slots later depending on the latency divergence. Averages already match either way. The slot-after-refresh block is the rule in the FIFO section; `BlastEm`'s active-line sentinel that skips the block is the quirk noted there, not a reason to drop the block.
//!
//! Source byte address = (SA23–SA1 as defined above) × 2. Only SA16–SA1 increment; they wrap inside 16 bits. SA23–SA17 stay put. The read is a normal 68000-space word read (ROM, RAM, or anything else decoded there). Kabuto measured the same rate for ROM and for RAM on the boards he tried; he was not sure he had tried the fast clock-select modes.
//!
//! The FIFO then writes the word with the ordinary pop rules. Destination behaviour:
//!
//! | destination | slots per word | notes |
//! |---|---|---|
//! | VRAM, 64 KiB map | 2 | Two byte writes. The FIFO fills, and the source read stalls on a full FIFO. |
//! | VRAM, 128 KiB map | 1 | Word write. Bit 0 of the address is ignored. |
//! | CRAM | 1 | One palette entry per beat. A beat during active display is a CRAM dot. |
//! | VSRAM | 1 | One scroll word per beat. Addresses past the populated VSRAM do not wrap into VRAM. |
//!
//! Startup: the bus is taken at once, but the first source read waits a few slots. `BlastEm` waits 3 slot-times and comments that a logic-analyser capture of a direct-colour demo looked like 4, while 4 failed Nemesis's FIFO wait-state test. ares loads a preload of 7 on the second command word, commented as tuned to the same demos. **Divergence.** The FIFO test ROM plus a direct-colour DMA capture decide. Until then, 3 slots is the value that has been checked against the wait-state test (`single-source`).
//!
//! Kabuto's measured cost, on top of the 68000 instructions around the transfer, in 68000 clocks (`hw-measured`):
//!
//! | kind | extra 68000 clocks |
//! |---|---|
//! | Fast (CRAM, VSRAM, 128 KiB VRAM) | `words × 2.4 + 5.6` |
//! | Slow (64 KiB VRAM) | `max(words × 2.4 + 5.6, words × 4.7 − 6)` |
//!
//! A normal H40 slot is 16 master clocks = 16/7 ≈ 2.29 68000 clocks, close to the 2.4. The 2.4 is an empirical fit, not a slot count: it folds the startup and the refresh-pair skips into one coefficient. The slow path approaches two slots per word, close to the 4.7, because 64 KiB VRAM is FIFO-bound (the DMA ends while the FIFO still holds data, which is why the slow fit can go negative). The constants are the startup and the early release. Use the slot rules to implement the transfer. Use the formulas as the acceptance check. Do not also add a startup of 5.6 on top of a slot model that already waits out its own startup, and do not add the 2.4 again as a per-word tax.
//!
//! The "five skips" in the fast formula is Kabuto's count: five refresh pairs, 10 slots lost. The inactive-line default in this spec has six refreshes, so a blank-line check that adopts the sixth refresh should expect six pairs, not five. That is the same 198-versus-200 test as the slot-schedule section. Active-line fast DMA is still five pairs, because slot 6 is a sprite-pattern fetch there, and the destination is usually the limiter only on the slow path. On an inactive line a fast destination (one slot per word) is limited by the source block: 198 words (H40) or 161 (H32) under the six/five-refresh default. A 64 KiB VRAM destination needs two pops per word and those pops use external slots, which refresh does not provide: 204/2 = 102 words (H40) or 166/2 = 83 words (H32). The source opportunities (198, 161) are more than that, so the destination limits. Active-line throughput is unchanged: 18 or 16 external slots, so 9 or 8 words of 64 KiB VRAM, and a fill is one less than the external count because the data-port word consumes the first pop.
//!
//! #### Fill
//!
//! The Mode 5 contract for 64 KiB VRAM, CRAM and VSRAM fills follows `BlastEm`
//! under the 2026-12-09
//! CLEAN-ROOM rule (`docs/process/CLEAN-ROOM.md`). Each rule is
//! `single-source (BlastEm)` at
//! `libretro/blastem@1935a96634f89ff43ee43bcdbeb1d7257c70afdb`.
//!
//! **Initial write and generated beats.** A type-10 fill armed by CD5 starts
//! with a normal CPU data-port write. Enqueue the original 16-bit word with the
//! current byte address and write code, then add register `$0F` to the address.
//! This entry has ordinary FIFO latency and consumes no DMA length. CRAM and
//! VSRAM retire it as one full-word write, and 64 KiB VRAM retires it in two byte
//! slots as described under FIFO. Draining the FIFO with CD5 set and
//! fill selected sets the running flag. The first generated beat can occur on
//! the next external write slot. Evidence — `vdp.c` `vdp_data_port_write`
//! [L6044–L6080](https://github.com/libretro/blastem/blob/1935a96634f89ff43ee43bcdbeb1d7257c70afdb/vdp.c#L6044-L6080)
//! and `external_slot`
//! [L1176–L1208](https://github.com/libretro/blastem/blob/1935a96634f89ff43ee43bcdbeb1d7257c70afdb/vdp.c#L1176-L1208),
//! [L1209–L1268](https://github.com/libretro/blastem/blob/1935a96634f89ff43ee43bcdbeb1d7257c70afdb/vdp.c#L1209-L1268).
//!
//! On an external write slot with a running fill and an empty FIFO, reuse the
//! write code of the last FIFO push (the ring slot immediately before the
//! next-push index, modulo four). Apply the following rules from the **first**
//! generated beat onward.
//!
//! | Stored write code | Value written at the current byte address |
//! |---|---|
//! | 64 KiB VRAM | High byte of the last pushed word, at address XOR 1. |
//! | CRAM | Full 16-bit residual word in the ring slot at the **next-push index**. The word index is A6–A1. |
//! | VSRAM | The same full residual word and word index. An index beyond the board's populated words suppresses the store. |
//!
//! CRAM and VSRAM replace the word in one slot. Both byte lanes come from that
//! word, and A0 has no effect. The next-push slot can contain a retired word,
//! or zero if it has never been written since initialization. Generated beats
//! leave the push index and slot words in place, so consecutive beats use the
//! same residual word until ordinary FIFO activity changes the index. For example, if the CPU
//! trigger word occupies slot 2, the trigger writes its own word and generated
//! CRAM/VSRAM beats use the old word in slot 3. On each beat, use the pre-increment address for the store and add the current
//! register `$0F` once to the live address. An odd increment affects only
//! address progression, and an increment of zero repeats the address. Also
//! increment the low 16 source bits and decrement the 16-bit length once per
//! beat, even when VSRAM suppresses the store. Length reaching zero clears
//! the running flag and CD5. Evidence — `vdp.c` `init_vdp_context_int`
//! [L182–L189](https://github.com/libretro/blastem/blob/1935a96634f89ff43ee43bcdbeb1d7257c70afdb/vdp.c#L182-L189),
//! `write_cram_internal` / `write_cram`
//! [L430–L447](https://github.com/libretro/blastem/blob/1935a96634f89ff43ee43bcdbeb1d7257c70afdb/vdp.c#L430-L447),
//! `vdp_advance_dma` / `external_slot`
//! [L1157–L1268](https://github.com/libretro/blastem/blob/1935a96634f89ff43ee43bcdbeb1d7257c70afdb/vdp.c#L1157-L1268),
//! and `vdp.h`
//! [L17–L22](https://github.com/libretro/blastem/blob/1935a96634f89ff43ee43bcdbeb1d7257c70afdb/vdp.h#L17-L22),
//! [L164](https://github.com/libretro/blastem/blob/1935a96634f89ff43ee43bcdbeb1d7257c70afdb/vdp.h#L164).
//!
//! **Control writes during a running fill.** The 68000 can write the control
//! port while the fill runs. The first command half sets the low address and
//! code bits and restores the latched high address bits. The second half replaces
//! the high address bits and completes the live code. In `BlastEm`, a register
//! write with the command latch clear also updates the low address and code
//! bits before applying the register value. Register `$0F` supplies the
//! increment on each subsequent beat. A generated beat takes its address
//! from the live command and its target from the last pushed FIFO entry.
//! Thus a running VRAM fill can write VRAM bytes at the newly commanded
//! CRAM/VSRAM byte address until a push with the new code drains. Control
//! writes alone leave the retained FIFO target intact. Evidence — `vdp.c`
//! `vdp_control_port_write`
//! [L5954–L5967](https://github.com/libretro/blastem/blob/1935a96634f89ff43ee43bcdbeb1d7257c70afdb/vdp.c#L5954-L5967),
//! [L6004–L6025](https://github.com/libretro/blastem/blob/1935a96634f89ff43ee43bcdbeb1d7257c70afdb/vdp.c#L6004-L6025),
//! and `vdp_advance_dma` / `external_slot`
//! [L1157–L1208](https://github.com/libretro/blastem/blob/1935a96634f89ff43ee43bcdbeb1d7257c70afdb/vdp.c#L1157-L1208).
//!
//! **CPU data-port write during a fill.** With CD5 set and fill selected, the
//! write clears the running flag before checking for FIFO room. With CD5 clear,
//! the running flag stays set and the queued entries take priority over fill
//! beats until the FIFO is empty. In both cases the CPU can enqueue as soon as
//! there is room. For a full FIFO, `BlastEm` advances the VDP in 16-master-clock
//! (H40) or 20-master-clock (H32) steps until a slot frees up. The CPU port handler
//! accounts for that wait to the next 68000 clock boundary. The CPU need only wait
//! for enqueue, and the memory write follows at ordinary FIFO latency. The push
//! captures the live address and code and advances the address by the current
//! increment. When that FIFO drains with CD5 still set and fill selected, fill
//! resumes with the remaining length at the live address, using the last push's
//! target and the corresponding FIFO value rule. Evidence — `vdp.c`
//! `vdp_data_port_write`
//! [L6044–L6080](https://github.com/libretro/blastem/blob/1935a96634f89ff43ee43bcdbeb1d7257c70afdb/vdp.c#L6044-L6080),
//! `external_slot`
//! [L1176–L1188](https://github.com/libretro/blastem/blob/1935a96634f89ff43ee43bcdbeb1d7257c70afdb/vdp.c#L1176-L1188),
//! [L1259–L1268](https://github.com/libretro/blastem/blob/1935a96634f89ff43ee43bcdbeb1d7257c70afdb/vdp.c#L1259-L1268),
//! and `genesis.c` `vdp_port_write`
//! [L1056–L1074](https://github.com/libretro/blastem/blob/1935a96634f89ff43ee43bcdbeb1d7257c70afdb/genesis.c#L1056-L1074),
//! [L1115–L1129](https://github.com/libretro/blastem/blob/1935a96634f89ff43ee43bcdbeb1d7257c70afdb/genesis.c#L1115-L1129).
//!
//! **Clearing DMA enable.** Clearing register `$01` bit 4 (M1) leaves the
//! running flag and CD5 intact. A second command word with M1 clear preserves
//! CD5 while updating the other command bits. With M1 set, the second word
//! replaces CD5, and clearing CD5 that way leaves an already-running fill
//! running. The running fill is gated by the running flag, fill type and FIFO
//! emptiness. The status DMA bit reflects CD5. Consequently, in the sequence
//! from reference 685, software clears M1, sets the increment to two and selects CRAM.
//! If the fill still has beats left when the CPU writes the data port, the write
//! pauses it, enqueues the CRAM word, and increments the address. On FIFO drain
//! the remaining fill beats target CRAM, starting at the post-push address if
//! there are no intervening writes. If the old fill finished before the push,
//! CD5 has already cleared and the CRAM word is an ordinary write. Evidence —
//! `vdp.c` `vdp_reg_write`
//! [L5887–L5909](https://github.com/libretro/blastem/blob/1935a96634f89ff43ee43bcdbeb1d7257c70afdb/vdp.c#L5887-L5909),
//! `vdp_control_port_write`
//! [L5954–L6003](https://github.com/libretro/blastem/blob/1935a96634f89ff43ee43bcdbeb1d7257c70afdb/vdp.c#L5954-L6003),
//! `vdp_advance_dma` / `external_slot`
//! [L1157–L1185](https://github.com/libretro/blastem/blob/1935a96634f89ff43ee43bcdbeb1d7257c70afdb/vdp.c#L1157-L1185),
//! and `vdp_status`
//! [L6168–L6170](https://github.com/libretro/blastem/blob/1935a96634f89ff43ee43bcdbeb1d7257c70afdb/vdp.c#L6168-L6170).
//! Hardware confirmation of M1 and exact /DTACK timing remains in
//! U-0602.
//!
//! **ares comparison.** Upstream ares latches the data from the next FIFO
//! position when a CRAM/VSRAM entry retires, and uses that latch for generated
//! beats. It uses the live command target for those beats. `BlastEm` samples the
//! next-push slot on each generated CRAM/VSRAM beat and uses the last push's
//! target. The two FIFO positions can coincide when the retiring entry is the
//! only one queued. In ares, clearing M1 also leaves a pending fill intact, and
//! the second command word can set the pending bit but always preserves an
//! existing set bit. Evidence — `ares-emulator/ares@1875ec6ec4942e162b1ac84ed482dc8d960ed69f`
//! `FIFO::advance`
//! ([fifo.cpp L7–L20](https://github.com/ares-emulator/ares/blob/1875ec6ec4942e162b1ac84ed482dc8d960ed69f/ares/md/vdp/fifo.cpp#L7-L20)),
//! `DMA::run` and `DMA::fill`
//! ([dma.cpp L20–L30](https://github.com/ares-emulator/ares/blob/1875ec6ec4942e162b1ac84ed482dc8d960ed69f/ares/md/vdp/dma.cpp#L20-L30),
//! [L48–L64](https://github.com/ares-emulator/ares/blob/1875ec6ec4942e162b1ac84ed482dc8d960ed69f/ares/md/vdp/dma.cpp#L48-L64)),
//! and `writeControlPort`
//! ([io.cpp L171–L193](https://github.com/ares-emulator/ares/blob/1875ec6ec4942e162b1ac84ed482dc8d960ed69f/ares/md/vdp/io.cpp#L171-L193),
//! [L226–L240](https://github.com/ares-emulator/ares/blob/1875ec6ec4942e162b1ac84ed482dc8d960ed69f/ares/md/vdp/io.cpp#L226-L240)).
//! Console confirmation of the word source remains in
//! U-0101.
//!
//! #### Copy
//!
//! **Which command starts it.** Register `$17` = `11` (bits 7–6) selects copy. The copy starts on the second control word when that word has CD5 = 1 (with register `$01` bit 4 set, as for every DMA) **and CD4 = 1**. CD3–CD0 are not used: the destination is always VRAM. Sega documents exactly one form: first word CD1 CD0 = `00` plus destination A13–A0, second word `1 1 0 0 0 0 A15 A14` in bits 7–0. That is code `110000`, longword `$000000C0` for destination 0. Sega Technical Overview 1.00, "VRAM COPY" register page (p. 45): second `$C00004` word `1 1 0 0 0 0 DA15 DA14`. The Mega Drive/32X Address Checker Spec in the Genesis Technical Bulletins lists the same lower word for copy (`CD5 CD4 CD3 CD2` = `1 1 0 0`, hex `C`). The Genesis Software Manual's copy page has the same layout, but its OCR has lost the bits. Confidence: `official` for code `110000`.
//!
//! Do not gate the copy on the VRAM-write code. A copy issued with the documented longword has CD1 CD0 = `00` (the read prefix), and a VRAM-write code (`100001`) has CD4 = 0. Code `110001` (CD4 set, write bits set) also copies. Evidence: Nuked-MD sim, three copies of four bytes. Code `110000` made four VRAM writes. Code `100001` made none. Code `110001` made four. Exodus (`exodus-linux@07fe89d:Devices/315-5313/S315-5313_General.cpp:2673–2682`) states that hardware tests showed CD0–CD3 ignored and the target always VRAM. Genesis Plus GX (`vdp_ctrl.c:3166–3171`) copies only when CD4 is set and ignores CD0–CD3. Confidence: `hw-measured` (Exodus's report, and die analysis) for "CD4 must be set; CD3–CD0 ignored". `BlastEm` (TODO at `vdp.c:1337`), ares (`DMA::copy`) and jgenesis (`progress_vram_copy_dma`) copy whatever the code is; they are the outliers.
//!
//! **CD4 = 0 with type copy.** Exodus and the Genesis Plus GX comment say the VDP locks up hard and needs a power cycle. In the die model the copy wrote nothing, and the next copy and the next data-port write worked normally. **Divergence**, U-0300. Implement "no VRAM write". Record the event as a hardware-lint observation (as for the `$17` hazard in prior discussion F3). Do not model a lock-up until a console settles it.
//!
//! Type 11. Does not use the 68000 bus. Does not use the FIFO. Each length beat is one byte: a slot reads the byte at (source low 16 bits) XOR 1, and a later slot writes it at (destination) XOR 1. Source low 16 bits and destination advance by 1 and by the auto-increment respectively. Length counts bytes. Two slots per byte, so a copy is slower than a fill of the same length.
//!
//! Copy is a VRAM operation. Because CD3–CD0 are ignored, there is no "copy aimed at CRAM or VSRAM": such a code still copies VRAM to VRAM (Exodus hardware-test comment; die model for the codes tried). CD4 clear is U-0300. A 68k→VDP or fill DMA whose code is not a write stays U-0111.
//!
//! #### Other DMA hazards
//!
//! - A VRAM *read* code with CD5 set can start a DMA. Kabuto: it sometimes crashes and sometimes does not, depending on timing. Do not define a successful read-DMA. `unknown`.
//! - A 128 KiB ROM page-wrap abort of CRAM DMA, claimed in some older notes, is false. Kabuto tested it. `hw-measured`.
//! - Filling or copying while the CPU also writes the data port merges into the same FIFO and address. The manual forbids it because the address register is shared, not because the bus is held.
//! - Switching the 128 KiB bit while the FIFO still holds a word (easy: a register write immediately after a DMA, even in blanking) produced, on Kabuto's board, DMAs that did nothing or writes that landed in VSRAM. `hw-measured`, single setup. Treat as undefined FIFO state; the safe software rule is to wait until empty.
//!
//! ### 128 KiB mode
//!
//! Register `$01` bit 7 selects a different DRAM address scramble, intended for two 64 KiB chips. A retail Mega Drive has one 64 KiB chip, except the Teradrive, which has 128 KiB (`SEGAChips` revision table). With one chip:
//!
//! - A word write stores only the low byte. The high byte goes to the missing chip.
//! - A word read returns the low byte in both lanes.
//! - Address bit 0 of a CPU/DMA word write is ignored. That is the address-pin behaviour. The sprite cache ignores address bit 0 in 64 KiB mode too, although 64 KiB VRAM does not; see Sprites, phase 1 (U-0109).
//! - Address bit 16 is decoded for nametables, scroll, sprites and the DMA destination. For the horizontal scroll table, ares takes that bit from `$0D` bit 6. `BlastEm` and Genesis Plus GX mask `$0D` to six bits, so in those cores scroll A16 stays 0. `single-source` for bit 6 as the source of scroll A16. The other base registers already name their own high bit as A16 in the register map.
//! - Throughput of VRAM writes matches CRAM (one slot per word).
//!
//! Kabuto's remap, from a 128 KiB-mode write address `a` to the 64 KiB byte that actually changes on a Model 1:
//!
//! ```text
//! (((a & 2) >> 1) XOR 1) | ((a & 0x400) >> 9) | (a & 0x3FC) | ((a & 0x1F800) >> 1)
//! ```
//!
//! Increment by 4 walks every fourth byte, and each 1 KiB page must be written separately because bit 10 of `a` flips bit 1 of the stored address. Genesis 3 does not use this scramble: the same trick works with target address `a XOR 1`, increments that are multiples of 2, and no 1 KiB page break. Kabuto, `hw-measured` on both.
//!
//! The address-pin scramble for the three maps (64 KiB Mode 5, 128 KiB Mode 5, SMS), as Kabuto traced it, is the table in his "Address mapping" section. Mode 5 fetches are always 32 bits. SMS mode forces address bits 14 and 15 to 0 and still reads 32 bits, discarding the high 16, which come from the address plus 512 and do not wrap at 16 KiB.
//!
//! ### Debug register
//!
//! The following bit table is **debug register 0**, written through `$C0001C`.
//! `Debug-doc` describes register selection through `$C00018` bits 11–8 and
//! registers 0–7 writable, 15 readable (`single-source`). Selector-15 readback
//! is a documentation lead, not an adopted read contract; it remains U-0003
//! and is not established or ruled out by the residue observations above.
//! This amendment covers only selector 0; do not apply this table to another
//! selector. Selector reset/readback and the other debug registers remain U-0003.
//!
//! Not latched cleanly: the VDP samples the data bus early and briefly sees
//! whatever was left there, so even rewriting the same value can glitch.
//! Kabuto's MD1 observations establish the hazard (`hw-measured` for that
//! hardware class); exact transient values/timing and other revisions remain
//! `unknown`. The deterministic steady-state approximation continues to use
//! HACK-0009 (`docs/hacks/HACK-0009-md1-debug-layer-forcing.md`).
//!
//! | bits | effect on the boards he measured |
//! |---|---|
//! | 0 | None he could use. |
//! | 1 | No immediate picture effect. Overdrive 1 fails to boot; a Mega `EverDrive` enters a CRAM DMA loop at startup. |
//! | 2 | None he could use. |
//! | 3 | DMA crashes. A debug build hung after about four word writes to VSRAM. Separately reported, by a wiki note he cites, as vertical streaks that look like a stuck 68k→CRAM DMA. |
//! | 4 | None he could use. |
//! | 5 | Address scramble collapses. The VDP sees a 256-byte repeating set. He was not confident of the set years later. |
//! | 6 | Planes forced off, border stage on. Does **not** free the slots the way register `$01` bit 6 does. |
//! | 8–7 | `00` normal. `01` sprite forced. `10` plane A forced. `11` plane B forced. Combined with bit 6: that plane alone, including the border. Without bit 6: that plane is forced on *in addition* to the normal winner, and the two colours are AND-ed before the palette lookup. The backdrop does not take part in the AND; see *Forced layer over the backdrop*. |
//! | 11–9 | PSG debug. Bit 9 replaces the PSG DAC with the volume of the channel selected by bits 11–10 (`00` tone 1, `01` tone 2, `10` tone 3, `11` noise). Found by other authors; Kabuto reports it. |
//! | 12 | Freezes the phase-2 sprite-attribute buffer. |
//! | 13 | Freezes the sprite line buffer. |
//! | 14 | Freezes the phase-1 sprite-index shift register. |
//! | 15 | None he could use. |
//!
//! The AND in the "forced plane, bit 6 clear" mode is clean on later ASICs and metastable on many early 315-5313 / YM7101 parts, Hitachi-made ones in particular. Metastability writes garbage back into CRAM (the palette RAM writes on read). Kabuto's survey: about 30% of Model 1 boards, very few Model 2 boards. Per-chip behaviour is `U-0003` and `U-0004`. The bit meanings above are `hw-measured` for the MD1 class he developed on, and `unknown` for every other die.
//!
//! **Forced layer over the backdrop.** With bits 8–7 non-zero the backdrop colour is not selected at all. Where the normal winner is a plane or sprite pixel, the result is winner AND forced layer. Where the normal winner is the backdrop, the result is the forced layer's 6-bit index alone, including a transparent index such as `$00`, `$10`, `$20` or `$30`. "The normal winner is the backdrop" covers a pixel where every layer is transparent, a shadow/highlight operator sprite with only the backdrop behind it, all four borders while the display is on, and the column hidden by register `$00` bit 5. The shadow/highlight gain is chosen as without forcing. ares, `BlastEm` and the netlist (*Nuked-MD static*) agree on the all-transparent pixel and on the operator sprite, and `BlastEm` and the netlist on the border and the hidden column (`BlastEm` marks the hidden column for confirmation): `consensus`. Not covered: a display disabled by register `$01` bit 6. The netlist would show the forced layer there as well, ares shows the backdrop, and we keep the plain backdrop (U-0003).
//!
//! Bits 12–14 are how Overdrive 2 holds a sprite row or a line-buffer pattern. They are the effects he documented, not a general-purpose API. A game that does not write `$C0001C` must not see them.
//!
//! ##### Debug subset and strict-mode boundary (reference 364)
//!
//! `Debug-doc`, §§"Bits 8-6", "Bits 11-9", "Bits 14-12", independently
//! documents the useful subset. The modelled mask is `$7FC0` (bits 6–14).
//! This is **not** an ignore mask. Preserve all 16 raw bits for diagnostics.
//! For bit 9 clear, bits 11–10 have no steady-state effect on rendering or
//! PSG output; the exact four neutral values are `$0000`, `$0400`, `$0800`,
//! `$0C00` with every other bit clear (`single-source`, `Debug-doc`).
//! Neutral means the latched setting; it does not assert glitch-free writes.
//!
//! Bit 9 set is an **audio effect**, not a rendering mode error or a safe
//! no-op. Bits 11–10 select tone 1, tone 2, tone 3, noise in that order;
//! the PSG output uses that channel's volume level instead of normal waveform
//! mixing (`single-source`, `Debug-doc`; Kabuto attributes discovery to other
//! authors). The 2012 "PSG disabled" result on MD1 VA5 NTSC (`Debug-VA5`)
//! does not establish that all four selector settings mute. Route this state
//! to the PSG integration; do not silently drop it just because the renderer
//! does not consume it. Exact DAC scaling/transitions remain U-0003.
//!
//! No retrieved source establishes bits 0, 2, 4, or 15 as safe no-ops.
//! Kabuto's dash means no useful result, not a tested absence of effects;
//! bits 1, 3 and 5 have known hazards but incomplete mechanisms. The
//! unresolved mask is therefore `$803F` (`unknown`, U-0003). In strict mode,
//! stop on any set bit in that mask before the first affected operation,
//! reporting raw value, selector, writer PC and U-0003. Known bits are not
//! stops solely because they are debug bits; HACK-0009 may independently stop
//! an operation whose electrical/border behaviour still needs its hypothesis.
//!
//! Normal-play policy for unresolved register-0 bits is explicitly
//! HACK-0011 (`docs/hacks/HACK-0011-md-vdp-debug-unresolved-bits.md`): retain
//! the raw value, model `$7FC0`, omit `$803F` effects with a visible hypothesis
//! activation. This is an inaccurate compatibility fallback for some hardware
//! sequences, **not** evidence that the bits are harmless. It is disabled in
//! strict mode. Do not apply it to a nonzero debug selector, Mode 4, or a
//! different revision profile without extending U-0003 and the hack's scope.
//!
//! Distinguish the current silent `$8015` acceptance (bits 0, 2, 4 and 15
//! set) from the proposed full-mask strict boundary above; HACK-0011 stays
//! `proposed` until the implementer gates those bits.
//!
//! ##### Debug implementer checklist and vectors
//!
//! - Separate selector state, raw register-0 state, rendering effects and PSG
//!   override. Save them deterministically; do not turn selector writes into
//!   register-0 data writes. Nonzero selectors are outside this subset.
//! - Permit the inactive PSG selectors without requiring a new hack. Integrate
//!   active PSG override before claiming bit 9 support; its quantitative audio
//!   unknown must remain visible and strict must stop if that unknown is needed.
//! - Keep sprite phase freezes distinct. Setting bit 13 is not a permanent
//!   "hide sprites" flag; use the phase-qualified behaviour in Kabuto v1.5,
//!   "Debug register bits", and retain uncertainty for unmodelled phases.
//! - Neither layer forcing nor sprite freezes create extra VRAM slots
//!   (`Debug-doc`, general remarks; Kabuto). Keep ordinary display-enable and
//!   debug display suppression separate.
//! - HACK-0011 is active. The early-profile register-0 write path requires it
//!   for every bit in `$803F`, including bits 0/2/4/15. The retained hypothesis
//!   bitset and session options expose it alongside the other video hypotheses.
//! - The focused reference 364 replay captured selector 0, word `$3B3B`, Z80 writer
//!   PC `$3B04` for `ec69c4bfbaf3325d9bbdaac0e5da7d470c31bdb2`.
//!   It completed 1102 fields in normal mode. This is a software observation.
//!
//! Vectors assume selector 0, Mode 5, and a steady-state clean digital model.
//! The layer/freeze rows inherit Kabuto's MD1-class confidence; PSG and neutral
//! selector rows are `single-source` (`Debug-doc`). Hypothesis rows are
//! `unknown`. Strict-mode results are in addition to the HACK-0009 boundary
//! above. Index mixing happens **before** CRAM lookup, not on RGB values.
//!
//! | Debug word | Normal-play expectation | Strict expectation |
//! |---|---|---|
//! | `$0000`, `$0400`, `$0800`, `$0C00` | Normal video and PSG | No mode stop for the latched value |
//! | `$0040` | Backdrop; ordinary VRAM schedule | Known bit; preserve HACK-0009 boundary |
//! | `$0080`, `$0100`, `$0180` | Normal winner AND sprite / A / B index; the forced index alone where the normal winner is the backdrop | HACK-0009 required for clean-AND approximation |
//! | `$00C0`, `$0140`, `$01C0` | Sprite / A / B only, including border data | HACK-0009 required where its border hypothesis applies |
//! | `$1000` | Freeze phase-2 attribute buffer | Known bit; unmodelled phase detail remains U-0003 |
//! | `$2000` | Freeze sprite line buffer (phase-qualified) | Same qualification |
//! | `$4000` | Freeze phase-1 sprite-index shift register | Same qualification |
//! | `$0200`, `$0600`, `$0A00`, `$0E00` | Video unchanged; PSG volume source 1 / 2 / 3 / noise | No renderer mode stop; stop at first override sample until U-0003 audio scaling is specified |
//! | `$0001`, `$0004`, `$0010`, `$8000` | HACK-0011; no modelled bit effects | Stop U-0003 / HACK-0011 |
//! | `$0002`, `$0008`, `$0020` | HACK-0011 omits known boot/DMA/address hazards | Stop U-0003 / HACK-0011 |
//! | `$8040` | HACK-0011 plus backdrop from bit 6 | Stop for unresolved bit 15 before affected operation |
//!
//! For a clean-AND vector, normal index `$35` and forced A index `$2A`
//! with `$0100` give `$20`; with `$0140`, A alone gives `$2A`.
//! With every layer transparent, backdrop `$07` and forced A index `$20`,
//! `$0100` gives `$20`, not `$07` AND `$20`.
//! For each freeze, seed different entries, activate during its producer and
//! consumer phases separately, and check which old entry is reused; do not
//! accept an all-black frame as proof. Exact pixel transients are not goldens
//! until U-0003 is measured. These vectors do not promise that the reference 364 title
//! works with the fallback; replay and inspect the captured value after implementation.
//!
pub(crate) mod pbc;
mod render;
use crate::sms::render::MdMode4Picture;
use crate::{Access, Config, Control, Raster, Scalars};
use render::Pipeline;
pub use render::{DotSink, HackId, RenderError, VideoDot, VideoHackDefaults, VideoHacks};
use top_state::{MemBlock, MemClass, MemId, StateError, Stateful, pod_struct};

/// Colour bits that the Mode 5 word view of an entry holds.
const COLOUR_MASK: u16 = 0xeee;

/// Unresolved DMA operations stop advancing and remain observable to the caller.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum DmaPhase {
    Idle,
    Bus,
    AwaitFillWord,
    Fill,
    CopyRead,
    CopyWrite,
    Unsupported,
}
top_state::pod_enum!(DmaPhase: u8 {
    Idle = 0, Bus = 1, AwaitFillWord = 2, Fill = 3, CopyRead = 4, CopyWrite = 5, Unsupported = 6
});
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct Dma {
    phase: DmaPhase,
    startup: u8,
    byte: u8,
    after_refresh: bool,
    source_high_written: bool,
}
pod_struct!(Dma {
    1 => phase: DmaPhase,
    2 => startup: u8 => 0..4,
    3 => byte: u8,
    4 => after_refresh: bool,
    5 => source_high_written: bool,
});
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct Entry {
    address: u32,
    code: u8,
    data: u16,
    delay: u8,
    second_byte: bool,
}
pod_struct!(Entry {
    1 => address: u32 => 0..131_072,
    2 => code: u8 => 0..64,
    3 => data: u16,
    4 => delay: u8 => 0..4,
    5 => second_byte: bool,
});
const EMPTY: Entry = Entry {
    address: 0,
    code: 0,
    data: 0,
    delay: 0,
    second_byte: false,
};

// Keep the native File layouts for v3 (before Mode 4) and v4 (before fill retargeting).
macro_rules! port_scalars {
    ($($id:literal => $field:ident: $ty:ty $(=> $lo:tt .. $hi:tt)?),+ $(,)?) => {
        #[derive(Clone, Copy)]
        struct PortScalarsV3 { $($field: $ty),+ }
        pod_struct!(PortScalarsV3 { $($id => $field: $ty $(=> $lo..$hi)?),+ });
        #[derive(Clone, Copy)]
        struct PortScalarsV4 { $($field: $ty),+, mode4: MdMode4Picture }
        pod_struct!(PortScalarsV4 {
            $($id => $field: $ty $(=> $lo..$hi)?),+,
            13 => mode4: MdMode4Picture,
        });
        #[derive(Clone, Copy, Debug, Eq, PartialEq)]
        pub struct PortScalars { $($field: $ty),+, mode4: MdMode4Picture, address_high: u8 }
        pod_struct!(PortScalars {
            $($id => $field: $ty $(=> $lo..$hi)?),+,
            13 => mode4: MdMode4Picture,
            14 => address_high: u8 => 0..8,
        });
        impl From<PortScalarsV4> for PortScalarsV3 {
            fn from(s: PortScalarsV4) -> Self { Self { $($field: s.$field),+ } }
        }
        impl From<PortScalarsV3> for PortScalarsV4 {
            fn from(s: PortScalarsV3) -> Self { Self { $($field: s.$field),+, mode4: MdMode4Picture::default() } }
        }
        impl From<PortScalars> for PortScalarsV4 {
            fn from(s: PortScalars) -> Self { Self { $($field: s.$field),+, mode4: s.mode4 } }
        }
        impl From<PortScalarsV4> for PortScalars {
            fn from(s: PortScalarsV4) -> Self {
                let mut out = Self {
                    $($field: s.$field),+,
                    mode4: s.mode4,
                    address_high: (s.raster.address >> 14).to_le_bytes()[0],
                };
                out.restore_v4_fill();
                out
            }
        }
    };
}

port_scalars! {
    1 => raster: Scalars,
    2 => fifo: [Entry;4],
    3 => count: u8 => 0..5,
    4 => residue: u16,
    5 => prefetch: bool,
    6 => first_byte: Option<u8>,
    7 => buffer: Option<u16>,
    8 => locked: bool,
    9 => dma: Dma,
    10 => fetch_address: u32 => 0..131_072,
    11 => fetch_code: u8 => 0..32,
    12 => picture: Pipeline,
}
#[derive(Debug, Clone, Copy, Eq, PartialEq)]
pub enum PortRead {
    Wait,
    Locked,
    Word(u16),
    UnsupportedDma,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PortView {
    pub registers: [u8; 24],
    pub address: u32,
    pub code: u8,
    pub second_word: bool,
    pub pending: u8,
    pub status: u16,
}

/// One raw FIFO ring slot as stored (M4-1 telemetry snapshot).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FifoEntryView {
    pub address: u32,
    pub code: u8,
    pub data: u16,
    pub second_byte: bool,
}

/// Side-effect-free FIFO/DMA snapshot (M4-1). `entries` are the raw ring
/// slots; slots at or after `count` are retired residue the fill reads.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FifoView {
    pub entries: [FifoEntryView; 4],
    pub count: u8,
    pub address: u32,
    pub code: u8,
    pub dma_phase: DmaPhase,
    /// Raw length register; zero encodes 65,536 beats.
    pub dma_length: u16,
    /// Bus byte address for bus DMA, raw low register pair for fill/copy.
    pub source_address: u32,
    pub wide: bool,
    pub registers: [u8; 24],
}

/// One physical commit a pop/internal slot would perform (M4-1 preview).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CommitPreview {
    pub space: Option<top_bus::VdpSpace>,
    pub offset: u32,
    pub lanes: u8,
    pub value: u16,
    /// Whether this slot retires the FIFO entry (always false for
    /// internal fill/copy beats and first-byte VRAM pops).
    pub completes_entry: bool,
    /// A VSRAM store past the populated words: the beat still counts.
    pub suppressed: bool,
}

/// Borrowed storage and sprite pipeline state. See host-api's `VdpDebug`.
pub struct DebugView<'a> {
    pub vram: &'a [u8],
    pub cram: &'a [u8],
    pub vsram: &'a [u8],
    pub registers: [u8; 24],
    pub sat_cache: &'a [[u8; 4]; 80],
    pub raster: [u16; 2],
    pub sprite_line: u16,
    pub sprite_selected: &'a [u8],
    pub sprite_masked: bool,
    pub sprite_flags: u8,
}

pub struct Ports {
    raster: Raster,
    address_high: u8,
    fifo: [Entry; 4],
    count: u8,
    residue: u16,
    prefetch: bool,
    fetch_address: u32,
    fetch_code: u8,
    first_byte: Option<u8>,
    buffer: Option<u16>,
    locked: bool,
    dma: Dma,
    picture: Pipeline,
    mode4_picture: MdMode4Picture,
    // Derived from the register file and debug word. Rebuilt on restore.
    sample_plan: Result<render::DotPlan, RenderError>,
    line_schedule: crate::Line,
    line_program: &'static [crate::slots::Slot],
    line_active: bool,
    plane_size: Option<(u16, u16)>, // stride and cell-row mask, derived from R01/R10
    vram: MemBlock,
    cram: MemBlock,
    palette: [u16; 64],
    vsram: MemBlock,
    pbc: Option<alloc::boxed::Box<pbc::BytePorts>>,
}

impl Ports {
    /// Model 1 board. Undefined power-on RAM is supplied as a repeatable fixture.
    #[must_use]
    pub fn new(config: Config, seed: u32) -> Self {
        let mut pattern = seed;
        let mut block = |key, len| {
            let mut b = MemBlock::new(
                MemId {
                    path: *b"VDP ",
                    key,
                },
                MemClass::Volatile,
                len,
            );
            for i in 0..len {
                pattern = pattern.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                let _ = b.set(i, pattern.to_be_bytes()[0]);
            }
            b
        };
        let mut ports = Self {
            sample_plan: Err(RenderError::LegacySchedule),
            line_schedule: crate::Line::Inactive,
            line_program: crate::Width::H32.program(crate::Line::Inactive),
            line_active: false,
            plane_size: None,
            raster: Raster::new(config),
            address_high: 0,
            fifo: [EMPTY; 4],
            count: 0,
            residue: 0,
            prefetch: false,
            fetch_address: 0,
            fetch_code: 0,
            first_byte: None,
            buffer: None,
            locked: false,
            picture: Pipeline::new(seed),
            mode4_picture: MdMode4Picture::default(),
            dma: Dma {
                phase: DmaPhase::Idle,
                startup: 0,
                byte: 0,
                after_refresh: false,
                source_high_written: false,
            },
            vram: block(1, 65_536),
            cram: block(2, 128),
            palette: [0; 64],
            pbc: None,
            vsram: block(3, 80),
        };
        ports.refresh_palette();
        ports.refresh_line();
        ports.refresh_plane_size();
        ports.refresh_sample_plan();
        ports
    }
    fn refresh_palette(&mut self) {
        for (code, bytes) in self
            .palette
            .iter_mut()
            .zip(self.cram.bytes().chunks_exact(2))
        {
            *code = u16::from_be_bytes([bytes[0], bytes[1]]) & 0xeee;
        }
    }
    #[must_use]
    pub fn raster(&self) -> &Raster {
        &self.raster
    }
    #[inline]
    fn tick_dac(&mut self) {
        self.picture.dot_pixels = self.picture.dot_pixels.saturating_sub(1);
        if self.picture.dot_delay != 0 {
            self.picture.dot_delay -= 1;
            if self.picture.dot_delay == 0 {
                self.picture.dot = self.picture.pending_dot;
                self.picture.dot_pixels = self.picture.pending_pixels;
            }
        }
    }
    #[inline]
    pub fn tick_pixel(&mut self) {
        self.tick_pixel_latches();
    }

    #[inline]
    fn tick_pixel_latches(&mut self) -> bool {
        self.tick_dac();
        // Both horizontal orbits simply count up between the first-blank
        // IRQ/field edges and the earliest possible window latch (H32).
        if (2..0x107).contains(&self.raster.state.h) {
            self.raster.state.h += 1;
            return false;
        }
        let border = self.raster.state.border;
        self.raster.tick_pixel();
        if self.raster.state.border != border {
            self.refresh_line();
        }
        let latch = if self.raster.width() == crate::Width::H40 {
            0x148
        } else {
            0x108
        };
        if self.raster.state.h == latch {
            self.picture.window[0] = self.raster.state.reg[17];
            if self.raster.state.reg[1] & 4 != 0 {
                self.picture.window[1] = self.raster.state.reg[18];
            }
        }
        self.raster.state.h == latch
    }
    #[inline]
    pub fn hl_falling(&mut self) {
        self.raster.hl_falling();
    }
    #[inline]
    pub fn acknowledge(&mut self, level: u8) {
        self.raster.acknowledge(level);
    }
    /// Whether this control word can start DMA under the current command latch.
    #[must_use]
    pub fn control_starts_dma(&self, word: u16) -> bool {
        self.raster.state.second && self.dma_command(word.to_le_bytes()[0] >> 2)
    }
    fn dma_command(&self, code: u8) -> bool {
        // CD5 cannot be written with M5 clear.
        self.raster.mode5()
            && self.dma.phase == DmaPhase::Idle
            && code & 32 != 0
            && self.raster.state.reg[1] & 16 != 0
    }
    pub fn write_control(&mut self, word: u16) -> Control {
        // SPEC-QUESTION: 13 (U-0112), register/address AND collision window
        // during VRAM read-ahead is unmeasured. Keep the pending fetch intact.
        let was_mode4 = self.raster.mode4();
        let previous = [self.raster.state.reg[1], self.raster.state.reg[12]];
        let mode5 = self.raster.mode5();
        if mode5 && self.raster.state.second {
            self.address_high = (word & 7) as u8;
        } else if mode5 && matches!(self.dma.phase, DmaPhase::Fill | DmaPhase::AwaitFillWord) {
            // Even register-shaped first halves drive the live fill address.
            let s = &mut self.raster.state;
            s.address = (u32::from(self.address_high) << 14) | u32::from(word & 0x3fff);
            s.code = (s.code & !3) | (word >> 14) as u8;
        }
        let event = self.raster.write_control(word);
        if !self.raster.mode5() {
            self.address_high = 0;
        }
        if event == Control::Register && matches!((word >> 8) & 31, 1 | 16) {
            self.refresh_plane_size();
        }
        if was_mode4 != self.raster.mode4() {
            self.mode4_picture = MdMode4Picture::default();
            self.picture.line = self.raster.state.v;
        }
        if event == Control::Register && matches!((word >> 8) & 31, 0 | 1 | 12) {
            self.refresh_line();
            self.refresh_sample_plan();
        }
        if event == Control::Register
            && self.picture.running
            && ((previous[0] ^ self.raster.state.reg[1]) & 64 != 0
                || (previous[1] ^ self.raster.state.reg[12]) & 0x81 != 0)
        {
            self.picture.transition = true;
        }
        if event == Control::Register && (word >> 8) & 31 == 23 && word & 128 == 0 {
            self.dma.source_high_written = true;
        }
        if let Control::Command { code, .. } = event {
            self.buffer = None;
            self.first_byte = None;
            self.arm_prefetch();
            if self.dma.phase == DmaPhase::AwaitFillWord && code & 32 == 0 {
                self.dma.phase = DmaPhase::Idle;
            }
            if self.dma_command(code) {
                self.dma.phase = match (self.raster.state.reg[23] >> 6, code & 15) {
                    (0 | 1, 1 | 3 | 5) => {
                        self.dma.startup = 3;
                        DmaPhase::Bus
                    }
                    (2, 1) if !self.wide() => DmaPhase::AwaitFillWord,
                    (2, 3 | 5) => DmaPhase::AwaitFillWord,
                    (3, _) if code & 16 == 0 => {
                        self.prefetch = false;
                        // No copy starts (U-0300 models no lock-up), so the
                        // armed CD5 must not leave DMA busy set.
                        self.raster.state.code &= !32;
                        return Control::CopyWithoutCd4;
                    }
                    (3, _) if !self.wide() => DmaPhase::CopyRead,
                    // SPEC-QUESTION: 11 (U-0111): unresolved destination or read DMA.
                    _ => DmaPhase::Unsupported,
                };
            }
            // SPEC-QUESTION: 12 (U-0104), no reset other than a running DMA is known.
            if self.dma.phase == DmaPhase::Idle
                && self.dma.source_high_written
                && matches!(code & 15, 0 | 1 | 12)
            {
                return Control::DmaSourceHazard;
            }
        }
        event
    }
    fn arm_prefetch(&mut self) {
        self.fetch_address = self.raster.state.address;
        self.fetch_code = self.raster.state.code & 31;
        self.prefetch = matches!(self.fetch_code, 0 | 4 | 8 | 12);
        self.first_byte = None;
    }
    fn increment(&mut self) {
        let s = &mut self.raster.state;
        s.address = if s.reg[1] & 4 == 0 {
            (s.address + u32::from(s.reg[15]) + 1) & 0x3fff
        } else {
            (s.address + u32::from(s.reg[15])) & 0x1ffff
        };
    }
    /// False holds DTACK. The caller retries the same word after another slot.
    pub fn write_data(&mut self, data: u16) -> bool {
        self.raster.cancel_command();
        if self.dma.phase == DmaPhase::Fill && self.fill_selected() {
            self.dma.phase = DmaPhase::AwaitFillWord;
        }
        if !accepts_write(self.count, self.locked) {
            return false;
        }
        self.enqueue(data);
        true
    }
    fn fill_selected(&self) -> bool {
        self.raster.state.code & 32 != 0 && self.raster.state.reg[23] >> 6 == 2
    }
    fn enqueue(&mut self, data: u16) {
        let s = &self.raster.state;
        // SPEC-QUESTION: 7 (U-0102), adopted three-slot latency.
        self.fifo[usize::from(self.count)] = Entry {
            address: s.address,
            code: s.code,
            data,
            delay: 3,
            second_byte: false,
        };
        self.count += 1;
        self.increment();
    }
    /// How far the composition may defer this chip: the number of dots from
    /// the current raster position to the next dot that can move an
    /// interrupt, and a lower bound of a dot's length in master clocks.
    ///
    /// `Raster::tick_pixel` changes a pending interrupt only on the dot that
    /// brings H to 1 (VINT, and the interim Z80 INT edge) or to the V step
    /// (HINT, and the end of the Z80 INT pulse). Every dot before that one
    /// moves only state a CPU reaches through a port, so it may be rendered
    /// late, in order, before the next access, cut or deadline.
    ///
    /// `None` asks for the next dot. That is the case while the chip can
    /// change something the composition reads without an access: internal DMA,
    /// an unsupported phase, a pending read-ahead
    /// (`data_ready` for a read) and a full FIFO (`data_ready` for a write).
    /// With fewer than four entries queued a stale count only overstates
    /// the true one, so a write is admitted either way. During bus DMA the
    /// distance also bounds the next slot able to take a source word.
    #[must_use]
    pub fn quiet_interrupt_distance(&self) -> Option<(u64, u64)> {
        if self.raster.mode4() {
            return None;
        }
        if self.bus_request() {
            return self.bus_dma_distance();
        }
        if self.count == 4 || self.prefetch || self.dma.phase != DmaPhase::Idle {
            return None;
        }
        self.interrupt_distance()
    }

    /// The raster part of [`Self::quiet_interrupt_distance`] alone, whatever
    /// the FIFO and the DMA do. A composition that can supply the source
    /// words of a bus DMA without an edge of its own may defer to this dot.
    #[must_use]
    pub fn interrupt_distance(&self) -> Option<(u64, u64)> {
        let r = &self.raster.state;
        if self.raster.mode4() {
            return None;
        }
        // The same H sequence as `Raster::tick_pixel`.
        let (jump_from, jump_to, v_step, clocks) = match r.reg[12] & 0x81 {
            0 => (0x127, 0x1d2, 0x10a, 10),
            // Fast H32 has no known dot clock (U-0118): the renderer stops.
            0x80 => return None,
            // H40 dots take 8 to 10 clocks under EDCLK and 8 without it.
            _ => (0x16c, 0x1c9, 0x14a, 8),
        };
        let h = r.h;
        let next = if h == 0 {
            1
        } else if h < v_step {
            v_step - h
        } else if h <= jump_from {
            jump_from - h + 0x202 - jump_to
        } else if h >= jump_to {
            0x201 - h
        } else {
            // Inside the counter hole after a width change mid-line.
            return None;
        };
        Some((u64::from(next), clocks))
    }

    #[must_use]
    pub fn data_ready(&self, write: bool) -> bool {
        data_ready(
            write,
            self.locked,
            self.dma.phase,
            self.count,
            self.buffer,
            self.raster.state.code,
        )
    }

    /// An asserted read strobe can schedule a fetch before DTACK.
    pub fn start_data_read(&mut self) {
        self.raster.cancel_command();
        if !matches!(self.raster.state.code & 31, 0 | 4 | 8 | 12) {
            self.locked = true;
        } else if !self.locked && self.buffer.is_none() && !self.prefetch {
            self.arm_prefetch();
        }
    }

    pub fn read_data(&mut self) -> PortRead {
        self.raster.cancel_command();
        if self.dma.phase == DmaPhase::Unsupported {
            return PortRead::UnsupportedDma;
        }
        if self.locked || !matches!(self.raster.state.code & 31, 0 | 4 | 8 | 12) {
            self.locked = true;
            return PortRead::Locked;
        }
        if let Some(word) = self.buffer.take() {
            self.increment();
            self.arm_prefetch();
            PortRead::Word(word)
        } else {
            if !self.prefetch {
                self.arm_prefetch();
            }
            PortRead::Wait
        }
    }
    /// Borrow the storage directly. Never services a slot or reads a port.
    #[must_use]
    pub fn debug_view(&self) -> DebugView<'_> {
        DebugView {
            vram: self.vram.bytes(),
            cram: self.cram.bytes(),
            vsram: self.vsram.bytes(),
            registers: self.raster.state.reg,
            sat_cache: &self.picture.sat,
            raster: [self.raster.state.h, self.raster.state.v],
            sprite_line: self.picture.target,
            sprite_selected: &self.picture.selected[..usize::from(self.picture.count)],
            sprite_masked: self.picture.masked,
            sprite_flags: self.picture.flags,
        }
    }

    /// Debug storage mutation, admitted by the session between fields. No port
    /// transaction or raster event is synthesized. The RAM dirty stamp and
    /// derived palette both change, so state snapshots include the edit.
    pub fn debug_set_cram(&mut self, index: u8, word: u16) -> bool {
        if index >= 64 {
            return false;
        }
        let word = word & 0x0eee;
        let i = usize::from(index);
        let stored = u16::from_be_bytes([self.cram.bytes()[i * 2], self.cram.bytes()[i * 2 + 1]]);
        if stored == word && self.palette[i] == word {
            return false;
        }
        let _ = self.cram.set16(i * 2, word);
        self.palette[i] = word;
        true
    }

    /// The derived palette mirror word for `index`, when it exists.
    #[must_use]
    pub const fn debug_palette_word(&self, index: u8) -> Option<u16> {
        if index >= 64 {
            None
        } else {
            Some(self.palette[index as usize])
        }
    }

    /// Debug VRAM byte write through the write barrier. `None` when the
    /// offset is outside the 64 KiB block; `Some(false)` on a no-op.
    pub fn debug_set_vram_byte(&mut self, offset: usize, value: u8) -> Option<bool> {
        if offset >= 0x1_0000 {
            return None;
        }
        if self.vram.bytes()[offset] == value {
            return Some(false);
        }
        let _ = self.vram.set(offset, value);
        Some(true)
    }

    /// Debug VSRAM word write (masked `& 0x03ff`, big-endian) through the
    /// write barrier. `None` when the index is outside the 40 words;
    /// `Some(false)` on a no-op.
    pub fn debug_set_vsram(&mut self, index: u8, word: u16) -> Option<bool> {
        if index >= 40 {
            return None;
        }
        let word = word & 0x03ff;
        let i = usize::from(index);
        let stored = u16::from_be_bytes([self.vsram.bytes()[i * 2], self.vsram.bytes()[i * 2 + 1]]);
        if stored == word {
            return Some(false);
        }
        let _ = self.vsram.set16(i * 2, word);
        Some(true)
    }

    /// Side-effect-free view of the CPU-facing port registers and status.
    /// The two-word latch and the sticky sprite flags stay live on the device.
    #[must_use]
    pub fn inspect_ports(&self) -> PortView {
        let raster = self.raster.state;
        let mut copy = self.raster;
        PortView {
            registers: raster.reg,
            address: raster.address,
            code: raster.code,
            second_word: raster.second,
            pending: raster.pending,
            status: copy.read_raster_status(false) | self.port_status(),
        }
    }

    fn port_status(&self) -> u16 {
        u16::from(self.picture.flags)
            | (u16::from(self.raster.state.code & 32) >> 4)
            | (u16::from(self.count == 0) << 9)
            | (u16::from(self.count == 4) << 8)
    }

    /// Side-effect-free FIFO/DMA snapshot for host telemetry (M4-1). No
    /// field of `Ports` is added; this borrows the serialized scalars.
    #[must_use]
    pub fn fifo_view(&self) -> FifoView {
        let s = &self.raster.state;
        FifoView {
            entries: core::array::from_fn(|i| {
                let e = self.fifo[i];
                FifoEntryView {
                    address: e.address,
                    code: e.code,
                    data: e.data,
                    second_byte: e.second_byte,
                }
            }),
            count: self.count,
            address: s.address,
            code: s.code,
            dma_phase: self.dma.phase,
            dma_length: self.dma_length(),
            source_address: match self.dma.phase {
                DmaPhase::AwaitFillWord
                | DmaPhase::Fill
                | DmaPhase::CopyRead
                | DmaPhase::CopyWrite => u32::from(u16::from_le_bytes([s.reg[21], s.reg[22]])),
                _ => self.source_address(),
            },
            wide: self.wide(),
            registers: s.reg,
        }
    }

    /// What popping the current head entry would commit on its next slot,
    /// mirroring `pop_byte_or_word` without mutating. `space` is `None`
    /// for an invalid write or a suppressed VSRAM store (`suppressed`).
    ///
    /// # Panics
    /// Never in practice: the remap/index conversions are bounded by the
    /// 64 KiB VRAM and 80-byte VSRAM blocks.
    #[must_use]
    pub fn head_commit(&self) -> Option<CommitPreview> {
        if self.count == 0 {
            return None;
        }
        let entry = self.fifo[0];
        let [high, low] = entry.data.to_be_bytes();
        let vram = |a: u32| self.vram_address(a) & 0xffff;
        match self.destination(entry.code) {
            1 if self.wide() => Some(CommitPreview {
                space: Some(top_bus::VdpSpace::Vram),
                offset: u32::try_from(Self::remap(entry.address)).expect("remap within VRAM"),
                lanes: 1,
                value: u16::from(low),
                completes_entry: true,
                suppressed: false,
            }),
            1 if !entry.second_byte => Some(CommitPreview {
                space: Some(top_bus::VdpSpace::Vram),
                offset: vram(entry.address) ^ 1,
                lanes: 1,
                value: u16::from(high),
                completes_entry: false,
                suppressed: false,
            }),
            1 => Some(CommitPreview {
                space: Some(top_bus::VdpSpace::Vram),
                offset: vram(entry.address),
                lanes: 1,
                value: u16::from(low),
                completes_entry: true,
                suppressed: false,
            }),
            3 => Some(CommitPreview {
                space: Some(top_bus::VdpSpace::Cram),
                offset: self.cram_offset(entry.address),
                lanes: 3,
                value: self.cram_word(entry.data),
                completes_entry: true,
                suppressed: false,
            }),
            5 => {
                let index = entry.address as usize & 0x7e;
                Some(CommitPreview {
                    space: Some(top_bus::VdpSpace::Vsram),
                    offset: u32::try_from(index).expect("VSRAM index"),
                    lanes: 3,
                    value: entry.data & 0x03ff,
                    completes_entry: true,
                    suppressed: index >= self.vsram.bytes().len(),
                })
            }
            _ if entry.code & 6 == 0 && !entry.second_byte => Some(CommitPreview {
                space: None,
                offset: 0,
                lanes: 0,
                value: 0,
                completes_entry: false,
                suppressed: false,
            }),
            _ => Some(CommitPreview {
                space: None,
                offset: 0,
                lanes: 0,
                value: 0,
                completes_entry: true,
                suppressed: false,
            }),
        }
    }

    /// What one internal fill/copy slot would commit now, mirroring
    /// `internal_dma_slot` without mutating (`None` outside Fill/CopyWrite
    /// on an empty FIFO).
    ///
    /// # Panics
    /// Never in practice: the VSRAM index conversion is bounded by the
    /// 80-byte VSRAM block.
    #[must_use]
    pub fn internal_commit(&self) -> Option<CommitPreview> {
        if self.count != 0 {
            return None;
        }
        let address = self.raster.state.address;
        let vram = (self.vram_address(address) & 0xffff) ^ 1;
        let destination = self.destination(self.fifo[3].code);
        match self.dma.phase {
            DmaPhase::Fill if self.raster.state.reg[23] >> 6 == 2 && destination == 1 => {
                if self.wide() {
                    return None;
                }
                Some(CommitPreview {
                    space: Some(top_bus::VdpSpace::Vram),
                    offset: vram,
                    lanes: 1,
                    value: u16::from(self.fifo[3].data.to_be_bytes()[0]),
                    completes_entry: false,
                    suppressed: false,
                })
            }
            DmaPhase::Fill if self.raster.state.reg[23] >> 6 == 2 && destination == 3 => {
                Some(CommitPreview {
                    space: Some(top_bus::VdpSpace::Cram),
                    offset: self.cram_offset(address),
                    lanes: 3,
                    value: self.cram_word(self.fifo[0].data),
                    completes_entry: false,
                    suppressed: false,
                })
            }
            DmaPhase::Fill if self.raster.state.reg[23] >> 6 == 2 && destination == 5 => {
                let index = address as usize & 0x7e;
                Some(CommitPreview {
                    space: Some(top_bus::VdpSpace::Vsram),
                    offset: u32::try_from(index).expect("VSRAM index"),
                    lanes: 3,
                    value: self.fifo[0].data & 0x03ff,
                    completes_entry: false,
                    suppressed: index >= self.vsram.bytes().len(),
                })
            }
            DmaPhase::CopyWrite if !self.wide() => Some(CommitPreview {
                space: Some(top_bus::VdpSpace::Vram),
                offset: vram,
                lanes: 1,
                value: u16::from(self.dma.byte),
                completes_entry: false,
                suppressed: false,
            }),
            _ => None,
        }
    }

    /// Samples and clears COL/SOVR together with the command latch.
    pub fn read_status(&mut self, residue: u16, second_half_pixel: bool) -> u16 {
        let ports = self.port_status();
        self.picture.flags = 0;
        ports | self.raster.read_raster_status(second_half_pixel) | (residue & 0xfc00)
    }
    /// The Mode 5 word view that a colour write stores.
    fn cram_word(&self, data: u16) -> u16 {
        if self.raster.mode5() {
            data & COLOUR_MASK
        } else {
            crate::mode4::native_colour(data)
        }
    }
    fn cram_offset(&self, address: u32) -> u32 {
        if self.raster.mode5() {
            address & 0x7e
        } else {
            (address & 31) << 1
        }
    }
    fn vram_address(&self, address: u32) -> u32 {
        if self.raster.mode5() {
            address
        } else {
            crate::mode4::native_vram(address)
        }
    }
    /// Write code that the slot committing an entry sees: 1 for VRAM, 3 for
    /// CRAM, 5 for VSRAM. Other codes are invalid, and only exist with M5 set.
    fn destination(&self, code: u8) -> u8 {
        match code & 15 {
            code if self.raster.mode5() => code,
            5 => 5,
            code if code & 2 != 0 => 3,
            _ => 1,
        }
    }
    fn wide(&self) -> bool {
        self.raster.state.reg[1] & 0x84 == 0x84
    }
    fn remap(a: u32) -> usize {
        ((((a & 2) >> 1) ^ 1) | ((a & 0x400) >> 9) | (a & 0x3fc) | ((a & 0x1f800) >> 1)) as usize
    }
    fn pop_byte_or_word(&mut self) {
        let entry = self.fifo[0];
        let [high, low] = entry.data.to_be_bytes();
        match self.destination(entry.code) {
            1 if self.wide() => {
                let _ = self.vram.set(Self::remap(entry.address), low);
                // The cache snoops the port word before the external DRAM lanes.
                self.cache_byte(entry.address & !1, low);
                self.cache_byte(entry.address | 1, high);
            }
            1 if !entry.second_byte => {
                self.store_word_half(entry.address, 1, high);
                self.fifo[0].second_byte = true;
                return;
            }
            1 => {
                self.store_word_half(entry.address, 0, low);
            }
            3 => self.store_colour(
                entry.address,
                entry.data,
                self.count > 1 && self.destination(self.fifo[1].code) == 3,
            ),
            5 => self.store_scroll(entry.address, entry.data),
            // Invalid writes consume FIFO bandwidth (single-source).
            _ if entry.code & 6 == 0 && !entry.second_byte => {
                self.fifo[0].second_byte = true;
                return;
            }
            _ => (),
        }
        self.residue = entry.data;
        self.fifo.rotate_left(1);
        // Rotate the ring so the read head stays at zero. Retain the two
        // fields sampled by fill; count is now the relative next-push index.
        self.fifo[3] = Entry {
            data: entry.data,
            code: entry.code,
            ..EMPTY
        };
        self.count -= 1;
        if self.count == 0 && self.dma.phase == DmaPhase::AwaitFillWord && self.fill_selected() {
            self.dma.phase = DmaPhase::Fill;
        }
    }
    fn store_colour(&mut self, address: u32, data: u16, next_cram: bool) {
        // The palette write commits now. Its dot reaches the DAC two pixels later.
        let address = self.cram_offset(address) as usize;
        self.picture.pending_address = address.to_le_bytes()[0];
        let old = &self.cram.bytes()[address..address + 2];
        self.picture.previous_colour = u16::from_be_bytes([old[0], old[1]]);
        self.picture.dot_delay = 2;
        self.picture.pending_dot = self.cram_word(data);
        self.picture.pending_pixels = if next_cram { 2 } else { 1 };
        let _ = self.cram.set16(address, self.picture.pending_dot);
        self.palette[address / 2] = self.picture.pending_dot;
    }
    fn store_scroll(&mut self, address: u32, data: u16) {
        let index = address as usize & 0x7e;
        if index < self.vsram.bytes().len() {
            let _ = self.vsram.set16(index, data & 0x03ff);
        }
    }
    fn read_slot(&mut self) {
        let a = self.vram_address(self.fetch_address) as usize & 0xffff;
        let word = match self.fetch_code {
            0 if self.wide() => {
                let byte = self.vram.bytes()[Self::remap(self.fetch_address)];
                u16::from_be_bytes([byte, byte])
            }
            0 => {
                if let Some(high) = self.first_byte.take() {
                    u16::from_be_bytes([high, self.vram.bytes()[a]])
                } else {
                    self.first_byte = Some(self.vram.bytes()[a ^ 1]);
                    return;
                }
            }
            12 => (self.residue & 0xff00) | u16::from(self.vram.bytes()[a ^ 1]),
            code @ (4 | 8) => {
                let address = self.fetch_address;
                let (ram, mask, index) = if code == 4 {
                    (&self.vsram, 0x03ff, address & 0x7e)
                } else {
                    (&self.cram, COLOUR_MASK, self.cram_offset(address))
                };
                let index = index as usize;
                // SPEC-QUESTION: 8 (U-0012), use FIFO residue for absent VSRAM.
                let stored = match (ram.get(index), ram.get(index + 1)) {
                    (Some(hi), Some(lo)) => u16::from_be_bytes([hi, lo]),
                    _ => self.residue,
                };
                (self.residue & !mask) | (stored & mask)
            }
            _ => return,
        };
        self.first_byte = None;
        self.buffer = Some(word);
        self.prefetch = false;
    }
    #[must_use]
    pub fn address(&self) -> u32 {
        self.raster.state.address
    }
    /// Raw length register. Zero at startup encodes 65,536 beats.
    #[must_use]
    pub fn dma_length(&self) -> u16 {
        let r = &self.raster.state.reg;
        u16::from_le_bytes([r[19], r[20]])
    }
    #[must_use]
    pub fn dma_phase(&self) -> DmaPhase {
        self.dma.phase
    }

    /// Bus request is asserted immediately and released on the final accepted source word.
    #[must_use]
    pub fn bus_request(&self) -> bool {
        self.dma.phase == DmaPhase::Bus
    }

    /// Logical and physical byte addresses latched by a VRAM copy read.
    #[must_use]
    pub fn copy_source(&self) -> (u32, u32) {
        let r = &self.raster.state.reg;
        let address = u32::from(u16::from_le_bytes([r[21], r[22]]));
        (address, self.vram_address(address) ^ 1)
    }

    /// Current 68000 byte address of the programmed DMA source.
    #[must_use]
    pub fn source_address(&self) -> u32 {
        let r = &self.raster.state.reg;
        u32::from_le_bytes([r[21], r[22], r[23] & 127, 0]) << 1
    }

    /// After accepting a source word, a one-slot destination can sustain
    /// another read immediately if there is space left in the FIFO.
    #[must_use]
    pub fn next_fast_dma_source(&self) -> Option<u32> {
        let code = self.destination(self.raster.state.code);
        let fast = matches!(code, 3 | 5) || (code == 1 && self.wide());
        (self.bus_request() && self.count < 4 && fast).then(|| self.source_address())
    }

    fn finish_beat(&mut self) {
        self.dma.source_high_written = false;
        let r = &mut self.raster.state.reg;
        let next = u16::from_le_bytes([r[21], r[22]]).wrapping_add(1);
        [r[21], r[22]] = next.to_le_bytes();
        let length = u16::from_le_bytes([r[19], r[20]]).wrapping_sub(1);
        [r[19], r[20]] = length.to_le_bytes();
        if length == 0 {
            self.raster.state.code &= !32;
            self.dma.phase = DmaPhase::Idle;
        }
    }

    fn internal_dma_slot(&mut self) {
        let address = self.raster.state.address;
        match self.dma.phase {
            DmaPhase::Fill => {
                if self.raster.state.reg[23] >> 6 != 2 {
                    return;
                }
                // Empty ring: slot 0 is next to push, slot 3 was last pushed.
                match self.destination(self.fifo[3].code) {
                    1 if !self.wide() => {
                        let data = self.fifo[3].data.to_be_bytes()[0];
                        self.store_byte(self.vram_address(address) ^ 1, data);
                    }
                    3 => self.store_colour(address, self.fifo[0].data, false),
                    5 => self.store_scroll(address, self.fifo[0].data),
                    _ => {
                        self.dma.phase = DmaPhase::Unsupported;
                        return;
                    }
                }
            }
            DmaPhase::CopyRead if !self.wide() => {
                let (_, source) = self.copy_source();
                self.dma.byte = self.vram.bytes()[source as usize];
                self.dma.phase = DmaPhase::CopyWrite;
                return;
            }
            DmaPhase::CopyWrite if !self.wide() => {
                self.store_byte(self.vram_address(address) ^ 1, self.dma.byte);
                self.dma.phase = DmaPhase::CopyRead;
            }
            _ => {
                self.dma.phase = DmaPhase::Unsupported;
                return;
            }
        }
        self.increment();
        self.finish_beat();
    }
    /// Advance a slot with the system bus unavailable.
    #[inline]
    pub fn service_slot(&mut self, access: Access) {
        self.service_bus_slot(access, |_| None);
    }

    /// Call once per slot. The callback attempts one aligned source word and
    /// returns None while bus grant or read completion is outstanding.
    #[inline]
    pub fn service_bus_slot(&mut self, access: Access, read: impl FnOnce(u32) -> Option<u16>) {
        let source_allowed = access != Access::Refresh && !self.dma.after_refresh;
        self.dma.after_refresh = access == Access::Refresh;
        self.dma.startup = self.dma.startup.saturating_sub(1);
        self.destination_slot(access);
        if self.bus_request()
            && self.dma.startup == 0
            && source_allowed
            && self.count < 4
            && let Some(data) = read(self.source_address())
        {
            self.enqueue(data);
            self.finish_beat();
        }
    }

    #[inline]
    fn destination_slot(&mut self, access: Access) {
        // Only queued entries age.
        for entry in &mut self.fifo[..usize::from(self.count)] {
            entry.delay = entry.delay.saturating_sub(1);
        }
        if access != Access::External {
            return;
        }
        // SPEC-QUESTION: 9, prioritize queued writes over read-ahead.
        if self.count != 0 {
            if self.fifo[0].delay == 0 {
                self.pop_byte_or_word();
            }
        } else if matches!(
            self.dma.phase,
            DmaPhase::Fill | DmaPhase::CopyRead | DmaPhase::CopyWrite
        ) {
            self.internal_dma_slot();
        } else if self.prefetch {
            self.read_slot();
        }
    }
    #[must_use]
    pub fn scalars(&self) -> PortScalars {
        PortScalars {
            mode4: self.mode4_picture,
            raster: self.raster.scalars(),
            address_high: self.address_high,
            fifo: self.fifo,
            count: self.count,
            residue: self.residue,
            prefetch: self.prefetch,
            fetch_address: self.fetch_address,
            fetch_code: self.fetch_code,
            first_byte: self.first_byte,
            buffer: self.buffer,
            locked: self.locked,
            dma: self.dma,
            picture: self.picture,
        }
    }
}
/// Whether a data-port write finds a free FIFO entry (`Ports::write_data`).
/// The DMA phase does not matter here, only to whether the write is readied.
const fn accepts_write(count: u8, locked: bool) -> bool {
    count < 4 && !locked
}

/// Whether a data-port access can complete: a write needs a free FIFO
/// entry, a read a buffered word under a read code.
fn data_ready(
    write: bool,
    locked: bool,
    phase: DmaPhase,
    count: u8,
    buffer: Option<u16>,
    code: u8,
) -> bool {
    if locked || phase == DmaPhase::Unsupported {
        return false;
    }
    if write {
        accepts_write(count, locked)
    } else {
        buffer.is_some() && matches!(code & 31, 0 | 4 | 8 | 12)
    }
}

impl PortScalars {
    fn restore_v4_fill(&mut self) {
        // Old files kept the VRAM fill byte but discarded retired slots.
        if self.dma.phase == DmaPhase::Fill && self.count == 0 {
            self.fifo[3].data = u16::from(self.dma.byte) << 8;
            self.fifo[3].code = 1;
        }
        if self.dma.phase == DmaPhase::Idle {
            self.raster.code &= !32;
        }
    }

    /// Visit the native VDP chunk, upgrading older Mode 4 and DMA fill state.
    /// # Errors
    /// Reports incompatible layouts and malformed scalar values.
    pub fn visit_file(
        &mut self,
        path: [u8; 4],
        visitor: &mut impl top_state::file::Visitor,
    ) -> Result<(), top_state::file::Error> {
        use top_state::file::Schema;
        visitor.instance(
            path,
            &Schema {
                tag: Ports::CHUNK,
                version: Ports::VERSION,
                previous: Some(|prior, current: &mut Self| {
                    let mut old = PortScalarsV4::from(*current);
                    prior.decode(
                        &Schema {
                            tag: Ports::CHUNK,
                            version: 4,
                            previous: Some(|prior, current| {
                                let mut old = PortScalarsV3::from(*current);
                                prior.decode(
                                    &Schema {
                                        tag: Ports::CHUNK,
                                        version: 3,
                                        previous: None,
                                    },
                                    &mut old,
                                )?;
                                *current = old.into();
                                Ok(())
                            }),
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

    /// Whether these scalars let a data-port access complete
    /// (`Ports::data_ready`).
    #[must_use]
    pub fn data_ready(&self, write: bool) -> bool {
        data_ready(
            write,
            self.locked,
            self.dma.phase,
            self.count,
            self.buffer,
            self.raster.code,
        )
    }

    /// Whether a data-port write's effect finds a free FIFO entry
    /// (`Ports::write_data`). A write is readied only when `data_ready`,
    /// but a DMA slot between its grant and its effect can make the DMA
    /// unsupported, which does not stop the write.
    #[must_use]
    pub const fn accepts_data_write(&self) -> bool {
        accepts_write(self.count, self.locked)
    }

    /// The 68000 interrupt level these scalars drive (`Raster::ipl`).
    #[must_use]
    pub fn ipl(&self) -> u8 {
        self.raster.ipl()
    }

    /// Whether the Z80 INT line can stand asserted at this raster position
    /// (`Scalars::z80_int_may_stand`).
    #[must_use]
    pub const fn z80_int_may_stand(&self) -> bool {
        self.raster.z80_int_may_stand()
    }

    /// Whether these scalars hold the 68000 bus request (`Ports::bus_request`).
    #[must_use]
    pub fn bus_request(&self) -> bool {
        self.dma.phase == DmaPhase::Bus
    }
}

impl Stateful for Ports {
    type Config = Config;
    type Scalars = PortScalars;
    const CHUNK: [u8; 4] = *b"VDP ";
    const VERSION: u16 = 5;
    fn config(&self) -> &Config {
        self.raster.config()
    }
    fn save_scalars(&self, s: &mut PortScalars) {
        *s = self.scalars();
    }
    fn load_scalars(&mut self, s: &PortScalars) {
        self.mode4_picture = s.mode4;
        self.raster.load_scalars(&s.raster);
        self.address_high = s.address_high;
        self.fifo = s.fifo;
        self.count = s.count;
        self.residue = s.residue;
        self.prefetch = s.prefetch;
        self.fetch_address = s.fetch_address;
        self.fetch_code = s.fetch_code;
        self.first_byte = s.first_byte;
        self.buffer = s.buffer;
        self.locked = s.locked;
        self.dma = s.dma;
        self.picture = s.picture;
        self.upgrade_pbc();
        self.refresh_plane_size();
        self.refresh_line();
        self.refresh_sample_plan();
    }
    fn validate(s: &PortScalars, c: &Config) -> Result<(), StateError> {
        if !s.mode4.valid() {
            return Err(StateError::InvalidScalar);
        }
        if s.count > 4
            || s.fifo[usize::from(s.count.min(4))..]
                .iter()
                .any(|e| e.address != 0 || e.delay != 0 || e.second_byte)
            || (s.prefetch && s.buffer.is_some())
            || (s.first_byte.is_some() && !s.prefetch)
        {
            return Err(StateError::InvalidScalar);
        }
        Raster::validate(&s.raster, c)
    }
    fn blocks<F: FnMut(&MemBlock)>(&self, mut f: F) {
        f(&self.vram);
        f(&self.cram);
        f(&self.vsram);
        if let Some(pbc) = &self.pbc {
            f(pbc.block());
        }
    }
    fn blocks_mut<F: FnMut(&mut MemBlock)>(&mut self, mut f: F) {
        f(&mut self.vram);
        f(&mut self.cram);
        self.refresh_palette();
        f(&mut self.vsram);
        if let Some(pbc) = &mut self.pbc {
            f(pbc.block_mut());
        }
    }
}

impl Ports {
    /// Mode 4 pattern slot, given the two word addresses generated by the SMS
    /// sequencer. Four bitplane bytes cover eight output pixels. The full slot
    /// string and nametable layout are missing from crates/top-vdp/src/lib.rs (U-0002).
    #[must_use]
    pub fn mode4_pattern_row(&self, words: [u16; 2]) -> [u8; 8] {
        let mut planes = [0; 4];
        for (pair, word) in planes.chunks_exact_mut(2).zip(words) {
            let (data, _extra) = self.mode4_fetch(word);
            pair.copy_from_slice(&data.to_be_bytes());
        }
        crate::mode4_planes::unpack(planes)
    }
    /// Driven and discarded words of one SMS fetch. On the native bus they are
    /// the two halves of one 32-bit cell, whose logical addresses differ in
    /// bit 9. The converter profile keeps its unpermuted map, where the extra
    /// address crosses the 16 KiB boundary without wrapping.
    #[must_use]
    pub fn mode4_fetch(&self, byte_address: u16) -> (u16, u16) {
        let a = usize::from(byte_address & 0x3ffe);
        let ram = self.vram.bytes();
        let word = |i: usize| u16::from_le_bytes([ram[i], ram[i + 1]]);
        if self.pbc.is_some() {
            return (word(a), word(a + 512));
        }
        let a = crate::mode4::native_vram(u32::from(byte_address & 0x3ffe)) as usize;
        (word(a), word(a ^ 2))
    }
}

#[cfg(test)]
mod fill_migration_tests {
    use super::*;
    use crate::{Level4Ack, PalInterlace, Region};

    #[test]
    fn v4_running_vram_fill_keeps_its_byte_and_live_address() {
        let config = Config {
            region: Region::Ntsc,
            pal_interlace: PalInterlace::Fixed313,
            level4_ack: Level4Ack::Horizontal,
        };
        let mut ports = Ports::new(config, 42);
        let mut old = PortScalarsV4::from(ports.scalars());
        assert_eq!(
            top_state::file::layout::<PortScalarsV4>(),
            0xadbe_7b89_ac69_578b
        );
        old.raster.reg[1] = 0x14;
        old.raster.reg[19] = 1;
        old.raster.reg[23] = 0x80;
        old.raster.code = 33;
        old.raster.address = 0x4120;
        old.dma.phase = DmaPhase::Fill;
        old.dma.byte = 0x5a;
        let migrated = old.into();
        Ports::validate(&migrated, &config).unwrap();
        ports.load_scalars(&migrated);
        ports.write_control(0x4010);
        ports.service_slot(Access::External);
        assert_eq!(ports.debug_view().vram[0x4011], 0x5a);
        assert_eq!(ports.dma_phase(), DmaPhase::Idle);
    }
}
