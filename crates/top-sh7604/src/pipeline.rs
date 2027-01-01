// SPDX-License-Identifier: MPL-2.0
//! Observable pipeline, scheduler contract and lockstep rulings.
//!
//! Slot clocks, fetch past a redirect, interrupt sampling and the FRT
//! rulings below settle the ADR-0004 §6.3 lockstep between this fold and
//! the stage reference (`crates/top-sh2-reference`). Alternative readings
//! are defined so both models implement the same selectable hypothesis.
//!
//! #### Observable pipeline and scheduler contract
//!
//! **Official · \[1] §§7.1–7.7, \[2] tables 4.2, 4.10, 5.8.** Single issue. Fetch (IF), decode (ID), execute (EX), memory access (MA) and register writeback (WB) can belong to different instructions simultaneously. Pure register operations need the first three. Load WB follows its MA and can occupy the same slot. Charge throughput by occupied slots, not pipeline length. One SH-2 clock is 7/3 MD master periods (\[3] p.54).
//!
//! | Concurrent demand | Slot cost and externally visible sequence |
//! |---|---|
//! | Paired instruction fetch from cache/on-chip RAM | At a longword boundary IF obtains both words. Queue each with address, word and whether it consumed a fetch. In the unstalled aligned stream of \[1] fig. 7.7, when P is in EX the IF at P+4 fetches P+4 and P+6, so words as far as P+6 are available by the end of that slot. This bound describes that trace. Sequential upper-address half uses silent IF. Entering at that half without a queued word requires a fetch |
//! | MA and real IF | Split slot. Older MA (and WB) first, then younger EX/ID/IF. Slot duration is access time of MA plus access time of IF. A younger external request starts no earlier than the older access end |
//! | MA and silent IF | No IF access or second memory charge. Advance the younger stages in the common slot |
//! | Load followed by dependent ALU or SR consumer | WB can split next EX, costing one extra internal slot. Same-destination load/load and noted load/MAC pairing are exempt. \[1] §7.5 prose says destination, fig. 7.9 shows a source. Select by U-0026 |
//! | Multiplier pipeline | MUL.W uses six stages, long multiplies nine, MAC.W seven and MAC.L nine. Track multiplier occupancy separately from issue. Both MAC operand accesses compete with real IF. Apply the issue ranges above once, including any multiply overlap |
//! | Taken branch | Queue the slot if delayed. Overrun fetches are exactly those in Fetch past a redirect (below) below, per instruction class and alignment. Discard their opcodes at redirect while retaining bus effects. \[1] fig. 7.82 inserts an ID stall for JMP/JSR/BRA/BSR/BRAF/BSRF/RTS |
//! | Exception | Interrupt and address-error stage order IF ID EX EX MA MA EX MA EX EX. Illegal/slot-illegal order IF ID EX EX MA MA MA EX EX. Overrun IF can occur. First handler fetch overlaps final EX (\[1] figs. 7.95–97) |
//!
//! **Official · \[1] figs. 7.23–44, 7.53–72.** The multiplier advances in clocks, including clocks inside stretched slots. Reserve it at the last MA. The following table distinguishes operand traffic from internal use of the MA stage.
//!
//! | Producer | MA stages before multiplier run | Multiplier clocks after final MA | Next ID |
//! |---|---|---|---|
//! | MULS.W/MULU.W | One internal multiplier access | 2 | Normal |
//! | MAC.W | Two operand reads, second also starts multiply | 2 | Stall one slot |
//! | MUL.L/DMULS.L/DMULU.L | Two MA stages, internal multiplier access | 4 | Stall one slot |
//! | MAC.L | Two operand reads, second also starts multiply | 4 | Stall one slot |
//!
//! When a younger operation needs the multiplier during an older run, extend the conflicting MA until the run finishes. A long multiply's earlier MA can overlap the older run when its multiplier-access stage is still in the future. STS/LDS of MACH/MACL also need the unit. Real IF can split those slots. Thus consecutive multiply instructions need different stalls depending on operand reads, alignment and preceding waits. Do not schedule a fictitious external data transaction for an internal multiplier access.
//!
//! **Core contract · ADR-0004 §§6–7, ADR-0002 §§4–7.** Sample at Idle corresponding to decode of the instruction about to issue. Save queue, pending slot target, hazards, multiplier availability, sampled lines, clock phase, transaction step, operand latches and pending WB. Mark each requested beat ready or done, including both MAC reads, stack accesses, fills and discarded fetches. Preserve each effect and each postincrement across a save at the grant/effect boundary. External waits are paid by the composition through end. Charge internal slots once after removing slots already covered by a grant. Peripheral deadlines bound every batch. P2's host benchmarks give no silicon timing oracle.
//!
//! | State | Time advance and wake condition (\[2] §§14.2–14.5, official) |
//! |---|---|
//! | Running or waiting on bus | No dormant skip. Commit a granted access at its defined effect edge |
//! | SLEEP with SBYCR.SBY clear | CPU stops. Clocked peripherals and DMA continue. Wake on an acceptable interrupt, DMA address error or reset |
//! | SLEEP with SBY set | Standby stops CPU and peripheral clocks. Resume on NMI after stabilization or reset. Sega forbids application use of standby control/SLEEP |
//! | Module stop | SBYCR bits gate individual modules independently of CPU sleep. Preserve module-stop state and timer phase |
//! | DIVU busy | Timed peripheral completion. CPU can execute independent instructions. A conflicting access waits |
//!
//! #### Fetch past a redirect
//!
//! This settles lockstep class C4 (how far fetch runs past a delayed branch) for branches and RTE. Exceptions are not covered here. A is the address of the branch. Slot 1 is the branch's IF, slot 2 its ID, slot 3 its EX. A fetch at an address ≡ 0 (mod 4) is a real IF: one cache lookup, or one longword read in cache-through space or with CCR.ID set (\[2] §8.4.1). A fetch at ≡ 2 that follows the fetch of its longword is a silent `if` (\[1] §7.4.2, fig. 7.7).
//!
//! | Taken path of | IF stages after the branch's own IF | Last word fetched, A ≡ 0 | Last word fetched, A ≡ 2 | Confidence |
//! |---|---|---|---|---|
//! | BT, BF | A+2 in slot 2, A+4 in slot 3, both discarded. Target IF in slot 4 (\[1] fig. 7.78) | A+6. The IF of A+4 is real and brings A+4/A+6. This is the note under figs. 7.79/7.81: "2 instructions are overrun" at a 4n boundary | A+4. The IF of A+2 is real and brings A+2/A+4. The IF of A+4 is silent | official |
//! | BT/S, BF/S | A+2 (slot, executed) in slot 2, A+4 discarded in slot 3. Target IF in slot 4 (fig. 7.80, same note) | A+6, as for BT | A+4, as for BT | official |
//! | BRA, BSR, BRAF, BSRF, JMP, JSR, RTS | A+2 (slot) only. Slot 3 has no IF: the slot's ID stalls there and the target IF starts in slot 4 (fig. 7.82 and its text) | A+2. Nothing past the longword that holds the branch and its slot | A+4, the second half of the slot's longword. Nothing further | consensus |
//! | RTE | A+2 (slot) only. No IF in the EX, MA or MA slots. Target IF in the slot after the second MA (fig. 7.92) | A+2 | A+4 | official drawing. Implementations split, so the rest stays under U-0180 |
//!
//! Untaken BT, BF, BT/S and BF/S fetch sequentially and discard nothing (figs. 7.79, 7.81). No delayed branch fetches the longword at A+6 when A ≡ 2. No branch at all fetches anything beyond A+6.
//!
//! **Why an absent IF means no fetch.** Where \[1] chapter 7 means an overrun fetch, it draws one. Figs. 7.78 and 7.80 draw the discarded IFs. Fig. 7.93 (TRAPA) draws two. Fig. 7.97 draws the third instruction's IF in parentheses, and its text says the IF depends on the instruction. Figs. 7.82 and 7.92 draw a stalled slot and no IF in it. \[2] §6.3.2 item 3 calls the fetches "instructions fetched by overrun (instructions fetched at a branch or during an interrupt transition, but not to be executed)". It confirms that such fetches are real fetch cycles. It does not say how many there are.
//!
//! **Implementations (single-source each, revisions below).** Mednafen's SH7095 (`mednafen/ss/sh7095.inc` and `sh7095_ops.inc` in beetle-saturn-libretro `7126d65`, macros inherited from Mednafen and not diffed against an upstream release) fetches nothing after the slot for BRA, BSR, BRAF, BSRF, JMP, JSR and RTS (`BEGIN_OP_DLYIDIF` with `UCDelayBranch`). For BT/S and BF/S it fetches the word after the slot, then discards it (`DelayBranch`). For BT and BF it fetches two words and discards them (`Branch`). For RTE it fetches the word after the slot before the stack reads (`BEGIN_OP` with `DelayBranch`), which is one IF more than fig. 7.92 draws. Its discarded fetch is a full `MemReadInstr`: on a cacheable miss it fills the whole line and the CPU waits for the fill. srg320's SH core (`srg320/SH` `e5edb8a`, `core/SH_core.sv`, used by `S32X_MiSTer` and `Saturn_MiSTer` through `../SH`) masks the fetch request with `IFID_STALL` while a multi-state instruction holds ID. Every taken branch and RTE is multi-state there, so it never fetches past A+2 (A ≡ 0) or A+4 (A ≡ 2). That matches figs. 7.82 and 7.92 but not 7.78 or 7.80. MAME `a914b3e` (`sh2.cpp`), Kronos `e21fe2f` (`sh2_kronos`) and `PicoDrive` `26ecb2b` (`cpu/sh2/mame`) read only executed opcodes and have no fetch model, so they offer no evidence either way. For the BRA family the manual, Mednafen and srg320 all agree, which gives **consensus**. For RTE the manual and srg320 against Mednafen leaves it open. For BT/BF and BT/S/BF/S the manual and Mednafen against srg320 leaves the **official** drawing in force.
//!
//! **Bus effect of an overrun fetch (U-0181, branch part).** An overrun IF that the table lists is an ordinary instruction fetch. It does a cache lookup and updates LRU on a hit. On a cacheable miss it allocates by LRU and fills the whole 16-byte line, which can evict a valid line (\[2] §§8.4.1, 8.4.5, fig. 8.4). In cache-through space or with CCR.ID set it does one longword read without replacement (\[2] §8.4.5). It is in slot 3 and the target IF is in slot 4, so it finishes, fill included, before the target fetch starts (\[1] §7.2 slot model). Within slot 3 the MA/IF split rule applies as in any other slot. Each source above is official. No capture combines them, so that part is a derivation. Nothing is squashed, because no model of the redirect requests a fetch that the table does not list.
//!
//! **Defaults for the lockstep models.**
//!
//! | Model | Default | Change from today |
//! |---|---|---|
//! | Stage reference (prior discussion, `top-sh2-reference`) | U-0180 `LatestPairOnly` and U-0181 `Completes` stay. Overrun IFs exactly as in the table | Its overrun table carries "slot + one" from BT/S over to the BRA family and RTE. Drop the "+ one" for those eight instructions. At A ≡ 0 it currently issues a real IF of A+4/A+6 that should not exist |
//! | Fold (`top-sh7604`) | Same table. Request no fetch after the slot's longword for the BRA family and RTE. Issue the drawn overrun IF for taken BT/BF and BT/S/BF/S, and let it fill a line on a miss | It currently also fetches the pair at A+6 (lockstep report C4, seed 29: BRA at 0600000A fetches 06000010 and fills that line) |
//! | Both | `SquashUngranted` is a variant, not a default | — |
//!
//! Keep two alternatives selectable until the measurement below is in: *RTE overrun one* (Mednafen: RTE adds an IF of A+4, which is a real fetch of A+4/A+6 when A ≡ 0) and *no branch overrun* (srg320: taken BT/BF and BT/S/BF/S fetch nothing in slot 3). Each changes which line a branch at the end of a line fills, so the cache-tag readback below separates all three.
//!
//! #### Rulings from the final lockstep
//!
//! These rules settle the divergence classes of the final ADR-0004 §6.3 lockstep between the stage reference (prior discussion) and the fold (prior discussion at `70b1232`). The lockstep report gives each class's minimal program, which model the rule contradicts, and the fixes. No hardware was measured.
//!
//! #### Slot clocks
//!
//! | Rule | Evidence | Confidence |
//! |---|---|---|
//! | In a slot that does not split, every stage in it starts at the slot's first clock. The slot lasts as long as its longest stage, and the next slot starts when that stage ends. A younger EX shares the slot of an older MA, a delayed branch's EX included, and what follows the EX is timed from that start: a branch's target IF is in the next slot, right after the MA ends | \[1] §7.2.3 and fig. 7.4 (instruction 2's EX at the first clock of instruction 1's three-clock MA, the stall dashes after it); fig. 7.82 (target IF in the slot after the branch's EX); fig. 7.41 lower half (the next EX at the start of the extended M—A slot) | official drawing |
//! | A slot splits when an MA meets a real IF or a load-use dependency. MA and WB run first. EX, ID and IF start together when the MA ends. The slot lasts MA cycles plus IF cycles. A load-use split with a real IF is a single split: MA + IF, not MA + 1 + IF | \[1] §7.4.1 and fig. 7.6; §7.5 ("the number of MA cycles plus the number of IF (or if) cycles") and fig. 7.9 | official |
//! | Every MA stage contends with a real IF and splits against it. That includes the internal multiplier access of MULS.W/MULU.W, CLRMAC, LDS Rm,MACH/MACL and STS MACH/MACL,Rn, both MAs of MUL.L/DMULS.L/DMULU.L, and TST.B's second MA | \[1] figs. 7.53 ("The MA of the MULS.W instruction, when it contends with IF, splits the slot"), 7.63, 7.75 ("The MAs of these instructions contend with IF"), 7.88 and 7.90 ("The MA contends with the IF") | official |
//! | A next-ID stall holds the next instruction in the IF latch, and no IF runs while it waits (U-0180 `LatestPairOnly`). The next IF runs in the slot where the stalled ID proceeds. STC.L stalls the next ID one slot, and the third instruction's IF is in STC.L's MA slot (fig. 7.85). MUL.L/DMULS.L/DMULU.L put that IF in the first MA slot (fig. 7.63). Memory logic, TAS and LDC.L follow figs. 7.75, 7.76 and 7.84 | figs. as cited | official drawing |
//! | The multiplier's mm clocks count from the end of the MA that starts them, not from the end of its slot. In a split slot the MA ends before the IF part does. An MA that meets a running mm forms one slot. Its bus cycle starts with the slot and is extended until mm ends, so the slot ends at the later of the access end and the mm end. The wait and the access overlap, they are not added | \[1] §7.7.2: MULS.W text "two cycles after the MA ends, regardless of the slot"; MAC.W item 1 "the bus cycle of that MA is extended until the mm ends … and that extended MA occupies one slot"; figs. 7.15, 7.30, 7.35, 7.41, 7.42 | official text. The clock at which an external access inside the extension starts is a reading |
//! | The lockstep time of an instruction is the clock its first EX starts (\[1] §7.3), placed by the rules above. No two EX stages start in the same clock. An EX starts at least one slot after the instruction's own IF ends. After memory logic, TAS and LDC.L, the next instruction's EX is where figs. 7.75, 7.76 and 7.84 draw it, in the slot of the second MA or second EX | \[1] §§7.2.1–7.2.2, 7.3, figs. 7.4, 7.5, 7.75, 7.76, 7.84 | official |
//!
//! #### Interrupt acceptance
//!
//! | Rule | Evidence | Confidence |
//! |---|---|---|
//! | The interrupt is received at the ID stage of the instruction it replaces. ID always takes one cycle. In a slot that does not split, that cycle is the slot's first clock. In a split slot, it is the first clock of the latter half. A request that only becomes visible later in a stretched, unsplit slot waits for the next ID. The reference was wrong for split slots (seed 2394 of the earlier generator). The fold was wrong for stretched unsplit slots | \[1] §§7.2.3, 7.4.1, 7.7.7, figs. 7.4, 7.6, 7.95; \[2] §5.4.1 item 4 ("when it decodes the next instruction") | official drawing. The clock inside a stretched slot is derived from fig. 7.4 |
//! | A clean IRL level change at pin clock p is visible to an ID sample at p + 5. NMI and on-chip peripheral requests, the FRT included, are visible 2 states after they rise. The U-0048 noise-canceller samples count inside the IRL 5. Both models used about 1 state for IRL and 0 for the FRT | \[2] table 5.8, row "Compare identified interrupt priority with SR mask level": 2 in one cell spanning NMI and peripheral module, as in the total row; 5 for IRL. Fig. 5.7 shows five states from the IRL edge to "Interrupt accepted" at D, with total 10 + m1 + m2 + m3 and a minimum of 13 at one-state accesses | official |
//! | After acceptance, the exception sequence follows the ID slot like an instruction does. Its first EX is in the next slot and shares that slot with an older instruction's MA, for example the second MA of MAC or of memory logic. Then follow EX, MA (SR), MA (PC), EX, MA (vector), EX, EX | \[1] fig. 7.95 with §7.2.2 | official drawing |
//!
//! #### FRT
//!
//! | Question | Ruling | Evidence | Confidence |
//! |---|---|---|---|
//! | When does an FRC write take effect? | At the end of the write cycle, when the internal write strobe ends. A count edge inside an FRC lower-byte write cycle is lost because the write wins. A compare-match-A clear (CCLRA) inside that cycle wins, and the write is discarded. A compare match inside an OCRA or OCRB lower-byte write cycle is disabled. An upper-byte write only loads TEMP | \[2] §11.7 items 2–4, figs. 11.14–11.16; §11.3 (TEMP) | official |
//! | Does a write that makes FRC equal OCR count as a match? | Yes, at the next count update. The compare match signal comes in the last state in which FRC and OCR matched, at the update of that value. It sets OCFA or OCFB as FRC leaves N. With CCLRA that update loads H'0000 instead of N + 1, so FRC reads N for one full count period first. The comparison is of values, so a written match behaves like a counted one. Both models set the flag when FRC reached N, one count period early | \[2] §11.4.6, figs. 11.7, 11.11 | official. The written case is derived |
//! | How long from flag to INTC? | 2 states from the request rising to the first ID sample that can accept it. The request rises when the flag and its TIER enable are set and the IPRB level is not zero | \[2] table 5.8 (peripheral module) | official, reading the merged cell as above |
//! | What does a register access cost? | The defaults stay FRT 11 and INTC/CCR 4 (single-source, "Board bus and BSC"). \[2] §11.7 item 1 says the FRT runs on a φ/4 timer-drive clock and that an access takes 3–12 cycles depending on its phase. FRC count edges and the clock at which a read samples follow that phase. The fold uses 10 and 3 | \[2] §11.7 item 1, fig. 11.4; Technical Bulletin 32 | unknown, U-0185 |
//!
//! #### Peer write to a cached line
//!
//! No new rule. Both models return the stale longword through the cache and the peer's value through the cache-through alias (\[2] §8, no snooping; "Unified cache and aliases" above). In programs with only the peer item, every remaining divergence is slot timing: the item's literal loads sit in a BRA's EX slot, which is the first slot-clock rule.
//!
//! #### Lockstep rulings, round 2
//!
//! These rules settle the classes of the round-2 ADR-0004 §6.3 lockstep, between the stage reference (prior discussion at `3ada84a`) and the fold (prior discussion at `de67377`). The lockstep report, part "Round 2", gives each class's witness, which model each rule contradicts and the fixes (reference R6–R8, fold FX-16 to FX-27). No hardware was measured.
//!
//! #### Interrupt sampling and fetch around redirects
//!
//! | Rule | Evidence | Confidence |
//! |---|---|---|
//! | The IRL noise canceller samples the pins every clock from reset, whether or not an ID has used its output yet. A level asserted during the cold first fetch can therefore be qualified by the first ID. The reference was wrong | \[2] fig. 5.9 (the canceller runs on every clock, independent of decode); table 5.8 | official drawing |
//! | After exception processing (interrupt, address error, TRAPA, illegal, slot illegal), the destination IF is in the slot of the sequence's final EX. After a taken BT or BF, it is in the slot after the branch's EX. In both cases the destination's ID, and the interrupt sample, are at the first clock of the next slot. That holds even when no older instruction is in EX. The fold sampled one clock later | \[1] figs. 7.78, 7.93, 7.95–7.97 ("the IF starts from the slot that has the final EX"); §7.7.7; Slot clocks (below) | official drawing |
//! | A taken BT or BF gives the discarded next instruction no ID ("—" in slot 3). No interrupt is received there. The first sample after the branch's own ID is the destination's ID. The fold sampled in slot 3 | \[1] fig. 7.78 | official drawing |
//! | A redirect's destination IF is a real IF in its drawn slot. It follows the MA of the slot before it, and it is a cache lookup that updates LRU, even when an overrun IF already brought the same longword. The overrun opcodes are discarded at the redirect, and the IF unit does not reuse them | \[1] figs. 7.78, 7.80, 7.82; Fetch past a redirect (below) | official drawing; the LRU effect is derived from \[2] §8.4 |
//! | When an interrupt or address error is accepted, the next instruction's IF in the accepting ID's slot is an overrun fetch. At 4n it is a real fetch, and it fills its line on a miss, also at a redirect destination whose next longword has not been fetched yet. The fold issued no fetch there | \[1] figs. 7.95, 7.96 and text ("an overrun fetch (IF) occurs"); \[2] §6.3.2 item 3 | official |
//! | The drawn ID of a delay slot is one slot after the branch's EX for BT/S, BF/S and the BRA family. For RTE it is three slots after RTE's EX, four under U-0027 `ExtraIdStall`. A slot-illegal instruction is received there. No IF runs in the stalled slots, and the exception's next IF is in the slot of that ID. A model that decodes the slot earlier must still keep those slots free of IF. The reference ran the exception's IF one slot early and split an MA with it | \[1] figs. 7.80, 7.82 ("the ID slot of the delay slot instruction does stall for one cycle"), 7.92 ("stalled for 3 slots"), 7.97 | official drawing |
//! | STS MACH,Rn and STS MACL,Rn count as loads for §7.5's same-destination exemption, so `STS MACH,R3; STS MACL,R3` does not split. The reference split it | \[1] fig. 7.90 ("the same as ordinary load instructions"), §7.5 first exemption | official text; applying it to the exemption is derived |
//! | An illegal instruction performs the next instruction's IF. Whether it also fetches the third is open as U-0186. **Default: next only**, for both models. The fold also fetched the third | \[1] fig. 7.97 (third IF in parentheses, "depends on the instruction"); Mednafen `7126d65` `ILLEGAL`/`SLOT_ILLEGAL` as `BEGIN_OP_DLYIDIF`; srg320 `e5edb8a` `IFID_STALL` | unknown. The default is the reading of both implementations |
//!
//! #### Alternative readings
//!
//! ADR-0004 gate item 12 runs the lockstep under each hypothesis, so the two models must implement the same alternative. Round 2 found that they implement different ones. These definitions are what each selectable alternative means. Each changes only what it names. Everything else follows the default rules.
//!
//! | Set | Definition |
//! |---|---|
//! | U-0026 `AnyUse` | A load splits the slot of the next instruction's EX when that instruction reads or writes the load's destination as decoded, including a store's data register and address registers. The two §7.5 exemptions still apply |
//! | U-0027 `ExtraIdStall` | The delay slot's ID stalls one more slot after RTE's EX (four instead of three). RTE's EX and everything before it do not move. The destination IF moves one slot later |
//! | U-0028 `SplitNegativeControl` | Negative control only, contradicted by \[2] §4.6.1. No definition is maintained, and it is not a qualification channel |
//! | U-0045 `EarlyForwarding` | STS MACH/MACL, LDS to MACH/MACL and CLRMAC do not wait for a running mm. MUL, DMUL, MULS/MULU and MAC MAs wait exactly as in the default |
//! | U-0180 `OneFurther` | The IF latch holds two fetched, undecoded instructions. A sequential IF runs in any slot where the latch has room and no redirect limit applies, and it splits an MA there by the default rule |
//! | U-0180 `RteOverrunOne` | RTE issues one more IF, at A+4 (real at A ≡ 0), in RTE's EX slot, before its stack reads. That IF splits an MA in the slot by the default rule |
//! | U-0180 `NoBranchOverrun` | A taken BT, BF, BT/S or BF/S issues no IF in slot 3. With no IF there, an MA in slot 3 does not split, and the branch's EX starts with the slot |
//! | U-0181 `SquashUngranted` | An overrun IF that the redirect table or the exception figures list, and that would need the external bus (miss, cache-through, CCR.ID), is not issued. A hit still happens and updates LRU. The rule covers the slot-3 overrun of a taken BT/BF and exception overruns |
//! | U-0183 `Slot` | The successor of an untaken BT/S or BF/S is a delay slot for the slot-illegal check and for interrupt and address-error deferral only. Timing is the default's: the untaken branch issues in one state (\[1] table 5.7) |
//!
//! Manual citations: \[1] P (SH-1/SH-2 Programming Manual), \[2] H (SH7604 Hardware
//! Manual), \[3] S (Sega MAR-32-R4); the numbered reference list is in the crate
//! root header (`crates/top-sh7604/src/lib.rs`). Board-specific bus behaviour
//! owned by the 32X system is in `crates/top-core/src/x32/mod.rs` and its
//! sibling module headers.

use crate::decode::{Instruction as I, decode};
use top_state::pod_struct;
use top_time::SH2_TICKS;
#[derive(Clone, Copy, Debug)]
pub struct Interlocks {
    pub load: Option<u8>,
    pub multiplier_free: u64,
}
pod_struct!(Interlocks {
    1 => load: Option<u8>,
    2 => multiplier_free: u64,
});
impl Interlocks {
    pub const EMPTY: Self = Self {
        load: None,
        multiplier_free: 0,
    };
    /// Stretch of the MAC operand traffic can move its final MA past the
    /// projected reservation at issue. The multiply starts at that final MA.
    pub fn mac_operands_ready(&mut self, word: u16, at: u64) {
        let clocks = match decode(word) {
            I::Macw => 2,
            I::Macl => 4,
            _ => return,
        };
        self.multiplier_free = self
            .multiplier_free
            .max(at.saturating_add(clocks * u64::from(SH2_TICKS)));
    }
    #[allow(clippy::too_many_lines)] // One exhaustive row per operation.
    pub fn issue(
        &mut self,
        word: u16,
        at: u64,
        source_stalls: bool,
        early_mac: bool,
        rte_id: bool,
    ) -> u16 {
        let decoded = Decoded::new(word);
        let op = decoded.op;
        let depends = self.load_hazard(decoded, source_stalls);
        let (stages, run) = match op {
            I::Mulu | I::Muls => (1, 2),
            I::Mul | I::Dmulu | I::Dmuls | I::Macl => (2, 4),
            I::Macw => (2, 2),
            I::StsMach
            | I::StsMacl
            | I::PushMach
            | I::PushMacl
            | I::LdsMacl
            | I::LdsMach
            | I::PopMacl
            | I::PopMach => (1, 0),
            // RTE's extra ID stall is U-0027. No other operation here waits for
            // the multiplier.
            I::Rte => return u16::from(depends) + u16::from(rte_id),
            I::MovImm
            | I::Mov
            | I::StoreB
            | I::StoreW
            | I::StoreL
            | I::LoadB
            | I::LoadW
            | I::LoadL
            | I::PushB
            | I::PushW
            | I::PushL
            | I::PopB
            | I::PopW
            | I::PopL
            | I::StoreIndexB
            | I::StoreIndexW
            | I::StoreIndexL
            | I::LoadIndexB
            | I::LoadIndexW
            | I::LoadIndexL
            | I::StoreDispB
            | I::StoreDispW
            | I::LoadDispB
            | I::LoadDispW
            | I::StoreDispL
            | I::LoadDispL
            | I::StoreGlobalB
            | I::StoreGlobalW
            | I::StoreGlobalL
            | I::LoadGlobalB
            | I::LoadGlobalW
            | I::LoadGlobalL
            | I::LoadPcW
            | I::LoadPcL
            | I::Mova
            | I::Movt
            | I::SwapB
            | I::SwapW
            | I::Xtrct
            | I::Add
            | I::AddImm
            | I::Sub
            | I::Addc
            | I::Addv
            | I::Subc
            | I::Subv
            | I::Negc
            | I::Neg
            | I::Eq
            | I::EqImm
            | I::Hs
            | I::Ge
            | I::Div1
            | I::Hi
            | I::Gt
            | I::Pz
            | I::Pl
            | I::Str
            | I::Dt
            | I::Extub
            | I::Extuw
            | I::Extsb
            | I::Extsw
            | I::Div0u
            | I::Div0s
            | I::Tst
            | I::And
            | I::Xor
            | I::Or
            | I::Tsti
            | I::Andi
            | I::Xori
            | I::Ori
            | I::TstByte
            | I::AndByte
            | I::XorByte
            | I::OrByte
            | I::Not
            | I::Tas
            | I::Shll
            | I::Shlr
            | I::Shal
            | I::Shar
            | I::Rotl
            | I::Rotr
            | I::Rotcl
            | I::Rotcr
            | I::Shll2
            | I::Shlr2
            | I::Shll8
            | I::Shlr8
            | I::Shll16
            | I::Shlr16
            | I::Bt
            | I::Bf
            | I::Bts
            | I::Bfs
            | I::Bra
            | I::Bsr
            | I::Braf
            | I::Bsrf
            | I::Jmp
            | I::Jsr
            | I::Rts
            | I::Trapa
            | I::Clrt
            | I::Sett
            | I::Clrmac
            | I::Nop
            | I::Sleep
            | I::LdcSr
            | I::LdcGbr
            | I::LdcVbr
            | I::PopSr
            | I::PopGbr
            | I::PopVbr
            | I::StcSr
            | I::StcGbr
            | I::StcVbr
            | I::PushSr
            | I::PushGbr
            | I::PushVbr
            | I::LdsPr
            | I::PopPr
            | I::StsPr
            | I::PushPr
            | I::Illegal => return u16::from(depends),
        };
        let access = at.saturating_add((stages - 1) * u64::from(SH2_TICKS));
        let free =
            self.multiplier_free
                .saturating_sub(if early_mac { u64::from(SH2_TICKS) } else { 0 });
        let delay = free.saturating_sub(access).div_ceil(u64::from(SH2_TICKS));
        if run > 0 {
            self.multiplier_free = free.max(access).saturating_add(run * u64::from(SH2_TICKS));
        }
        u16::from(depends).saturating_add(u16::try_from(delay).unwrap_or(u16::MAX))
    }
    pub(crate) fn record_load(&mut self, decoded: Decoded) {
        // With destination-only interlocking, a plain load cannot stall:
        // its sole destination is exactly the exempt load-result register.
        self.load = decoded.load.checked_sub(1);
    }

    pub(crate) fn load_hazard(&mut self, decoded: Decoded, source_stalls: bool) -> bool {
        let depends = self.load.is_some_and(|reg| {
            let mask = decoded.dest | if source_stalls { decoded.src } else { 0 };
            // Saved load IDs are byte-sized, including when a state was
            // supplied externally. An absent dependency has no set bit.
            decoded.load.checked_sub(1) != Some(reg)
                && mask.checked_shr(u32::from(reg)).unwrap_or(0) & 1 != 0
        });
        self.load = decoded.load.checked_sub(1);
        depends
    }
}
/// Destination and source registers that can take part in a load-use stall
/// (U-0026). Bits 0–15 are R0–R15, 16 is SR, 17 PR, 18 MACH and 19 MACL.
///
/// Sources leave out MACH and MACL, which the multiplier rules cover, and GBR
/// and VBR, which no tracked load writes. MAC and TRAPA are empty for the
/// reasons given at their rows. Sources count only
/// with [`load_source_stalls`](crate::master::Config::load_source_stalls).
///
/// Destinations leave out two groups on purpose, because they would change
/// timing under the destination-only reading and no source settles them:
/// - the pointer that a post-increment or pre-decrement updates, except for
///   `MOV.x Rm,@-Rn`, and R15 for `RTE`;
/// - the system register that `LDS Rm,PR/MACH/MACL` writes.
#[allow(clippy::match_same_arms)] // Keep the instruction families grouped as in P tables 5.3–5.8.
#[allow(clippy::too_many_lines)] // One exhaustive row per operation.
#[deny(clippy::wildcard_enum_match_arm)] // A default hides an omission (#193).
const fn operands(op: I, n: u8, m: u8) -> (u32, u32) {
    let rn = 1 << n;
    let rm = 1 << m;
    let sr = 1 << 16;
    let pr = 1 << 17;
    match op {
        I::Add | I::Sub | I::And | I::Or | I::Xor | I::Xtrct => (rn, rn | rm),
        I::Addc | I::Subc | I::Div1 => (rn | sr, rn | rm | sr),
        I::Negc => (rn | sr, rm | sr),
        I::Addv | I::Subv => (rn | sr, rn | rm),
        I::Hs | I::Hi | I::Gt | I::Ge | I::Eq | I::Str | I::Tst | I::Div0s => (sr, rn | rm),
        I::Dt => (rn | sr, rn),
        I::Pz | I::Pl => (sr, rn),
        I::Shal | I::Shar | I::Shll | I::Shlr | I::Rotl | I::Rotr => (rn | sr, rn),
        I::Rotcl | I::Rotcr => (rn | sr, rn | sr),
        I::Shll2 | I::Shll8 | I::Shll16 | I::Shlr2 | I::Shlr8 | I::Shlr16 | I::AddImm => (rn, rn),
        I::Mov
        | I::Neg
        | I::SwapW
        | I::SwapB
        | I::Extsb
        | I::Extsw
        | I::Extub
        | I::Extuw
        | I::Not => (rn, rm),
        I::Movt => (rn, sr),
        I::MovImm | I::LoadPcL | I::LoadPcW | I::StsMacl | I::StsMach | I::StcVbr | I::StcGbr => {
            (rn, 0)
        }
        I::StsPr => (rn, pr),
        I::StcSr => (rn, sr),
        I::Bt | I::Bf | I::Bfs | I::Bts => (0, sr),
        // The n field of BSR is part of its displacement.
        I::Bsr => (pr, 0),
        I::Bsrf | I::Jsr => (pr, rn),
        I::Rts => (0, pr),
        I::Rte => (0, 1 << 15),
        I::Jmp | I::Braf | I::LdcVbr | I::LdcGbr | I::LdsMacl | I::LdsMach | I::LdsPr => (0, rn),
        I::LoadB | I::LoadW | I::LoadL | I::PopB | I::PopW | I::PopL | I::LoadDispL => (rn, rm),
        I::LoadIndexB | I::LoadIndexW | I::LoadIndexL => (rn, rm | 1),
        I::StoreB
        | I::StoreW
        | I::StoreL
        | I::StoreDispL
        | I::Mulu
        | I::Muls
        | I::Mul
        | I::Dmulu
        | I::Dmuls => (0, rn | rm),
        I::PushB | I::PushW | I::PushL => (rn, rn | rm),
        I::StoreIndexB | I::StoreIndexW | I::StoreIndexL => (0, rn | rm | 1),
        I::StoreDispB | I::StoreDispW => (0, rm | 1),
        I::LoadDispB | I::LoadDispW => (1, rm),
        I::EqImm | I::Tsti => (sr, 1),
        I::Andi | I::Xori | I::Ori => (1, 1),
        I::LdcSr => (sr, rn),
        I::Clrt | I::Sett | I::Div0u => (sr, 0),
        I::Mova | I::LoadGlobalB | I::LoadGlobalW | I::LoadGlobalL => (1, 0),
        // No general or tracked special register, except TRAPA's stack pointer,
        // which the exception sequence uses and not the instruction.
        I::Bra | I::Trapa | I::Clrmac | I::Nop | I::Sleep | I::Illegal => (0, 0),
        // `Decoded::form` exempts MAC from the interlock.
        I::Macw | I::Macl => (0, 0),
        I::StoreGlobalB | I::StoreGlobalW | I::StoreGlobalL => (0, 1),
        I::TstByte => (sr, 1),
        I::AndByte | I::XorByte | I::OrByte => (0, 1),
        I::Tas => (sr, rn),
        I::PopSr => (sr, rn),
        I::PopPr => (pr, rn),
        I::PopMach => (1 << 18, rn),
        I::PopMacl => (1 << 19, rn),
        I::PopGbr | I::PopVbr | I::PushGbr | I::PushVbr | I::PushMach | I::PushMacl => (0, rn),
        I::PushSr => (0, rn | sr),
        I::PushPr => (0, rn | pr),
    }
}
#[derive(Clone, Copy)]
#[allow(clippy::struct_excessive_bools)] // Independent predecoded properties.
pub(crate) struct Decoded {
    pub word: u16,
    pub op: I,
    // Zero means no load result. Bias the register by one so the result
    // and drain eligibility still fit in the two-byte predecode field.
    load: u8,
    pub can_drain: bool,
    dest: u32,
    src: u32,
    pub system_transfer: bool,
    pub product: bool,
    pub register_only: bool,
}

const FORM_COUNT: usize = I::Illegal as usize + 1;
const LOAD_RN: u8 = u8::MAX;
const FORM_REG_N: u8 = 1;
const FORM_REG_M: u8 = 2;

const fn forms() -> [Decoded; FORM_COUNT] {
    let mut forms = [Decoded::form(I::Illegal); FORM_COUNT];
    let mut word = 0;
    loop {
        let op = decode(word);
        if forms[op as usize].op as usize != op as usize {
            forms[op as usize] = Decoded::form(op);
        }
        if word == u16::MAX {
            break;
        }
        word += 1;
    }
    forms
}

// The 64 KiB opcode table indexes these form templates. The register
// fields are expanded from the word only when a Decoded value is needed.
static FORMS: [Decoded; FORM_COUNT] = forms();

impl Decoded {
    pub fn new(word: u16) -> Self {
        let form = FORMS[decode(word) as usize];
        let n = (word >> 8) & 15;
        let m = (word >> 4) & 15;
        let expand = |mask: u32| {
            let fixed = mask & !((1 << FORM_REG_N) | (1 << FORM_REG_M));
            let use_n = (mask >> FORM_REG_N) & 1;
            let use_m = (mask >> FORM_REG_M) & 1;
            fixed | (use_n << n) | (use_m << m)
        };
        Self {
            word,
            load: if form.load == LOAD_RN {
                n.to_le_bytes()[0] + 1
            } else {
                form.load
            },
            dest: expand(form.dest),
            src: expand(form.src),
            ..form
        }
    }

    // R1 and R2 stand for the opcode's n and m fields. All other
    // bits denote fixed operands (R0, SR and PR).
    #[allow(clippy::too_many_lines)] // One exhaustive row per operation.
    const fn form(op: I) -> Self {
        let load = match op {
            I::LoadB
            | I::LoadW
            | I::LoadL
            | I::PopB
            | I::PopW
            | I::PopL
            | I::LoadIndexB
            | I::LoadIndexW
            | I::LoadIndexL
            | I::LoadPcW
            | I::LoadPcL
            | I::LoadDispL
            | I::StsMach
            | I::StsMacl => LOAD_RN,
            I::LoadGlobalB | I::LoadGlobalW | I::LoadGlobalL | I::LoadDispB | I::LoadDispW => 1,
            I::PopPr => 18,
            I::PopMach => 19,
            I::PopMacl => 20,
            I::MovImm
            | I::Mov
            | I::StoreB
            | I::StoreW
            | I::StoreL
            | I::PushB
            | I::PushW
            | I::PushL
            | I::StoreIndexB
            | I::StoreIndexW
            | I::StoreIndexL
            | I::StoreDispB
            | I::StoreDispW
            | I::StoreDispL
            | I::StoreGlobalB
            | I::StoreGlobalW
            | I::StoreGlobalL
            | I::Mova
            | I::Movt
            | I::SwapB
            | I::SwapW
            | I::Xtrct
            | I::Add
            | I::AddImm
            | I::Sub
            | I::Addc
            | I::Addv
            | I::Subc
            | I::Subv
            | I::Negc
            | I::Neg
            | I::Eq
            | I::EqImm
            | I::Hs
            | I::Ge
            | I::Div1
            | I::Dmulu
            | I::Hi
            | I::Gt
            | I::Pz
            | I::Pl
            | I::Str
            | I::Dt
            | I::Extub
            | I::Extuw
            | I::Extsb
            | I::Extsw
            | I::Div0u
            | I::Div0s
            | I::Mulu
            | I::Muls
            | I::Mul
            | I::Dmuls
            | I::Macw
            | I::Macl
            | I::Tst
            | I::And
            | I::Xor
            | I::Or
            | I::Tsti
            | I::Andi
            | I::Xori
            | I::Ori
            | I::TstByte
            | I::AndByte
            | I::XorByte
            | I::OrByte
            | I::Not
            | I::Tas
            | I::Shll
            | I::Shlr
            | I::Shal
            | I::Shar
            | I::Rotl
            | I::Rotr
            | I::Rotcl
            | I::Rotcr
            | I::Shll2
            | I::Shlr2
            | I::Shll8
            | I::Shlr8
            | I::Shll16
            | I::Shlr16
            | I::Bt
            | I::Bf
            | I::Bts
            | I::Bfs
            | I::Bra
            | I::Bsr
            | I::Braf
            | I::Bsrf
            | I::Jmp
            | I::Jsr
            | I::Rts
            | I::Rte
            | I::Trapa
            | I::Clrt
            | I::Sett
            | I::Clrmac
            | I::Nop
            | I::Sleep
            | I::LdcSr
            | I::LdcGbr
            | I::LdcVbr
            | I::PopSr
            | I::PopGbr
            | I::PopVbr
            | I::StcSr
            | I::StcGbr
            | I::StcVbr
            | I::PushSr
            | I::PushGbr
            | I::PushVbr
            | I::LdsMach
            | I::LdsMacl
            | I::LdsPr
            | I::StsPr
            | I::PushMach
            | I::PushMacl
            | I::PushPr
            | I::Illegal => 0,
        };
        let (mut dest, mut src) = operands(op, FORM_REG_N, FORM_REG_M);
        // MAC does not interlock with a prior load in this model.
        if matches!(op, I::Macw | I::Macl) {
            (dest, src) = (0, 0);
        }
        let system_transfer = crate::decode::system_transfer(op);
        let register_only = crate::isa::register_only(op);
        Self {
            word: 0,
            op,
            load,
            // The interlock also tracks some special-register transfers.
            // Those are never a plain memory load.
            can_drain: register_only || load != 0 && !system_transfer,
            dest,
            src,
            system_transfer,
            product: crate::decode::product(op),
            register_only,
        }
    }
    pub fn pair(raw: u32) -> [Self; 2] {
        let [a, b, c, d] = raw.to_be_bytes();
        [
            Self::new(u16::from_be_bytes([a, b])),
            Self::new(u16::from_be_bytes([c, d])),
        ]
    }
    /// The register that a load leaves to the interlock, numbered as in
    /// [`operands`].
    #[inline]
    pub fn load_register(&self) -> Option<u8> {
        self.load.checked_sub(1)
    }
    /// The longword the pair was decoded from, as the decoder received it.
    #[inline]
    pub fn code(pair: &[Self; 2]) -> u32 {
        (u32::from(pair[0].word) << 16) | u32::from(pair[1].word)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::isa::Load;

    #[test]
    fn form_masks_match_direct_operands_for_every_opcode() {
        for word in 0..=u16::MAX {
            let decoded = Decoded::new(word);
            let op = decode(word);
            let n = ((word >> 8) & 15).to_le_bytes()[0];
            let m = ((word >> 4) & 15).to_le_bytes()[0];
            let expected = if matches!(op, I::Macw | I::Macl) {
                (0, 0)
            } else {
                operands(op, n, m)
            };
            assert_eq!(decoded.word, word);
            assert_eq!(decoded.op as u8, op as u8);
            assert_eq!((decoded.dest, decoded.src), expected, "{word:04x}");
            assert_eq!(decoded.system_transfer, crate::decode::system_transfer(op));
            assert_eq!(decoded.product, crate::decode::product(op));
            assert_eq!(decoded.register_only, crate::isa::register_only(op));
            assert_eq!(
                decoded.can_drain,
                decoded.register_only || Load::decode(op).is_some()
            );
        }
    }

    #[test]
    fn drained_loads_have_only_the_exempt_interlock_destination() {
        for word in 0..=u16::MAX {
            let decoded = Decoded::new(word);
            let is_load = Load::decode(decoded.op).is_some();
            assert_eq!(decoded.can_drain && !decoded.register_only, is_load);
            if is_load {
                assert_eq!(decoded.dest, 1 << (decoded.load - 1));
            }
        }
    }

    /// Whether `next` stalls behind `load`, for each reading of U-0026.
    fn stalls(load: u16, next: u16) -> [bool; 2] {
        [false, true].map(|source_stalls| {
            let mut interlocks = Interlocks::EMPTY;
            interlocks.record_load(Decoded::new(load));
            interlocks.load_hazard(Decoded::new(next), source_stalls)
        })
    }

    #[test]
    fn source_operands_stall_only_under_the_source_reading() {
        const R0: u16 = 0x6012; // MOV.L @R1,R0
        const R4: u16 = 0x6412; // MOV.L @R1,R4
        const R15: u16 = 0x6f12; // MOV.L @R1,R15
        const PR: u16 = 0x4126; // LDS.L @R1+,PR
        for (load, next) in [
            (R0, 0xc001),  // MOV.B R0,@(1,GBR)
            (R0, 0xc101),  // MOV.W R0,@(1,GBR)
            (R0, 0xc201),  // MOV.L R0,@(1,GBR)
            (R0, 0xcc01),  // TST.B #1,@(R0,GBR)
            (R0, 0xcd01),  // AND.B #1,@(R0,GBR)
            (R0, 0xce01),  // XOR.B #1,@(R0,GBR)
            (R0, 0xcf01),  // OR.B #1,@(R0,GBR)
            (R4, 0x441b),  // TAS.B @R4
            (R4, 0x4407),  // LDC.L @R4+,SR
            (R4, 0x4417),  // LDC.L @R4+,GBR
            (R4, 0x4427),  // LDC.L @R4+,VBR
            (R4, 0x4406),  // LDS.L @R4+,MACH
            (R4, 0x4416),  // LDS.L @R4+,MACL
            (R4, 0x4426),  // LDS.L @R4+,PR
            (R4, 0x4403),  // STC.L SR,@-R4
            (R4, 0x4413),  // STC.L GBR,@-R4
            (R4, 0x4423),  // STC.L VBR,@-R4
            (R4, 0x4402),  // STS.L MACH,@-R4
            (R4, 0x4412),  // STS.L MACL,@-R4
            (R4, 0x4422),  // STS.L PR,@-R4
            (R15, 0x002b), // RTE
            (PR, 0x042a),  // STS PR,R4
            (PR, 0x4422),  // STS.L PR,@-R4
            (PR, 0x000b),  // RTS
        ] {
            assert_eq!(stalls(load, next), [false, true], "{load:04x} {next:04x}");
        }
        // The displacement of BSR is not a register number.
        assert_eq!(stalls(R4, 0xb400), [false; 2]);
        // A pre-decrement store names its pointer as a destination.
        assert_eq!(stalls(R4, 0x2456), [true; 2]); // MOV.L R5,@-R4
    }

    #[test]
    fn special_register_loads_keep_their_interlock_ids() {
        let mut interlocks = Interlocks::EMPTY;
        for (opcode, result) in [
            (0x030a, Some(3)),  // STS MACH,R3
            (0x041a, Some(4)),  // STS MACL,R4
            (0x4326, Some(17)), // LDS.L @R3+,PR
            (0x4406, Some(18)), // LDS.L @R4+,MACH
            (0x4516, Some(19)), // LDS.L @R5+,MACL
            (0x0009, None),     // NOP
        ] {
            interlocks.record_load(Decoded::new(opcode));
            assert_eq!(interlocks.load, result);
        }
    }
}
