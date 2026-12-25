// SPDX-License-Identifier: MPL-2.0
//! # Intel 80386SX
//!
//! Used in: Fujitsu FM Towns Marty (80386SX at 16 MHz, no coprocessor).
//!
//! **State.** The crate holds the data model, the decoder, the executor, and
//! the processor around it ([`Cpu`]) with interrupts and exceptions. In
//! protected mode it loads segments and the system registers, runs far jumps,
//! calls and returns between privilege levels, enters interrupt and trap gates,
//! switches tasks, and translates addresses through page tables. It runs virtual
//! 8086 mode and asks the port permission bitmap. The breakpoint registers and
//! the test registers of the translation cache work. Instructions take the
//! clocks of the data sheet and share the bus with a prefetch queue. The
//! optional `census` feature records processor use through [`Port::counted`].
//!
//! # Overview
//!
//! The 80386 is a 32-bit processor with segmentation, four privilege levels,
//! hardware tasks and two-level paging. The SX form is the same processor
//! behind a 16-bit data bus and a 24-bit physical address bus \[2],
//! pp. 79–80. The SX has its own reset identifier and instruction timings.
//! The board supplies memory, ports, interrupts and wait states
//! through [`Bus`]. The 16-bit address forms and the flag arithmetic come from
//! `top-x86`, which every 8086-family processor of the project shares.
//!
//! # Modules
//!
//! | Module | Content |
//! |---|---|
//! | [`regs`] | registers, hidden segment parts, flags, reset state |
//! | [`access`] | segment checks, linear addresses, operands on the bus |
//! | [`descriptor`] | selectors, descriptors, gates, limit check |
//! | [`paging`] | table addresses, permissions, page fault codes |
//! | [`mod@translate`] | page table walk and translation cache |
//! | [`exception`] | vectors, error codes, double-fault rule |
//! | [`table`] | form of every opcode, register field and `LOCK` rules |
//! | [`mod@fetch`] | instruction fetch through the code segment |
//! | `longest` | the most bus calls of one step |
//! | `prefetch` | prefetch queue, time of the decoder |
//! | [`mod@decode`] | instruction decoder |
//! | [`Cpu`] | interrupts, exceptions, single step, halt, shutdown |
//! | `execute` | execution of one instruction |
//! | [`disasm`] | text of one instruction |
//! | [timing] | instruction clocks |
//!
//! # Register map
//!
//! | Register | Content |
//! |---|---|
//! | `EAX ECX EDX EBX ESP EBP ESI EDI` | general, in encoding order; the low four also as `AL`-`BL` and `AH`-`BH` |
//! | `EIP`, `EFLAGS` | instruction pointer; flags in bits 0, 2, 4, 6-14, 16, 17; bit 1 reads one |
//! | `ES CS SS DS FS GS` | selectors, each with a hidden base, limit and access byte |
//! | `GDTR IDTR LDTR TR` | descriptor tables and current task |
//! | `CR0` | bit 0 PE, 1 MP, 2 EM, 3 TS, 4 ET, 31 PG |
//! | `CR2`, `CR3` | page fault address; page directory address |
//! | `DR0`-`DR3`, `DR6`, `DR7` | breakpoint addresses, status, control |
//! | `TR6`, `TR7` | translation cache test |
//!
//! # Behaviour and quirks
//!
//! Page citations use the numbers printed in the Intel manuals. The
//! confidence label covers the rule unless it marks a specific clause.
//!
//! 1. **Reset** (official, \[1], pp. 10-1–10-3; \[2], pp. 20, 63):
//!    `EFLAGS` low bits are 2, `EIP` is `FFF0h`, and the data selectors
//!    and bases are zero. DS and ES have limits of `FFFFh`. The SX has `CS=F000h`, hidden base `FFFF0000h`
//!    and limit `FFFFh`. The first physical fetch is at `FFFFF0h`. A far
//!    jump or call replaces the reset CS base. The PRM gives IDTR base 0
//!    and limit `3FFh`, and misprints the CS selector as `000h`. The SX
//!    table fixes CR0's low byte at `10h` and leaves higher reserved bits
//!    undefined. DH identifies the SX as `23h` and DL gives the revision.
//! 2. **Hidden segment parts** (official, \[1], pp. 5-6–5-7, 14-3–14-4):
//!    a loaded segment supplies its cached base, limit and access rights.
//!    A change of PE leaves the cached values in place until the register
//!    is reloaded.
//! 3. **Limits** (official, \[1], pp. 6-5–6-6): the full operand must fit.
//!    In an expand-up segment the limit is inclusive. In an expand-down
//!    segment it is exclusive, with upper bound `FFFFh` if B=0 or
//!    `FFFFFFFFh` if B=1.
//! 4. **Page rights** (official, \[1], pp. 6-20–6-22): a user access needs
//!    U/S set at both levels and a user write also needs R/W at both.
//!    Supervisor levels 0–2 ignore U/S and R/W, including for writes.
//! 5. **Double fault** (official, \[1], p. 9-13; \[2], pp. 20, 58): the
//!    contributory class is 0, 9 and 10–13. Two contributory faults, or a
//!    page fault followed by a contributory or page fault during delivery,
//!    give #DF(0). A contributory fault followed by a page fault is serial,
//!    as are pairs involving a benign exception. The SX summary uses broader
//!    wording. Follow the PRM matrix pending a silicon check. A failure
//!    delivering #DF shuts down the CPU. The SX signals shutdown on the
//!    bus and can leave it on NMI or RESET. Real-mode vector-limit failure
//!    or an odd stack push that crosses the limit can also shut it down
//!    (\[2], p. 23).
//! 6. **Undefined opcodes** (official, \[1], pp. 9-12, 17-100–17-101,
//!    A-2–A-8; \[2], pp. 23, 30, 93–94): reserved opcode/group slots, register forms of
//!    memory-only instructions and illegal `LOCK` forms raise #UD. The SX
//!    lists memory bit set/reset/complement for LOCK, and omits plain `BT`;
//!    the PRM includes `BT`. The 386EX vectors report #UD for locked BT
//!    (single-source (`SingleStepTests`), \[3]). The SX LOCK section
//!    explicitly allows legal forms at any IOPL, but its protection
//!    chapter and timing table mark LOCK IOPL-sensitive. The PRM also
//!    calls it sensitive. The SX privilege result is unknown.
//! 7. **Length** (official, \[1], p. 9-17; \[2], p. 19): exceeding 15
//!    instruction bytes including prefixes raises #GP(0).
//! 8. **`MOV` with control, debug and test registers** (official, \[1],
//!    pp. 17-111, A-4): the operand is a 32-bit general register, with
//!    ModR/M.mod documented as 11b. The decoder treats other mod values
//!    identically (inferred, U-4720). `DR4` and `DR5` name `DR6` and `DR7`
//!    (official, \[7], for the 386 and 486).
//! 9. **Default segment** (official, \[1], pp. 2-16–2-19, 17-6–17-7):
//!    BP, EBP or ESP as the base selects SS. EBP used as an index leaves
//!    the default determined by the base.
//! 10. **`POPF` privilege** (official, \[1], pp. 15-8, 17-130): in
//!     protected mode privileged bits keep their old values. In virtual
//!     8086 mode IOPL below 3 gives #GP(0).
//! 11. **Bus** (official, \[2], pp. 43, 45, 80): a word or doubleword at
//!     an odd address takes one more transfer than at an even address.
//! 12. **Blank encodings and SIB** (single-source (`SingleStepTests`), \[3];
//!     compare \[1], pp. A-2–A-8, 17-7; \[2], p. 100): on the 386EX, `82h` aliases
//!     `80h`, `D6h` sets AL from carry, `F1h` raises #DB, shift /6
//!     aliases /4, F6/F7 /1 is TEST and `0F07h` loads state from memory.
//!     The vectors also show a SIB with no index scaling its base, whereas
//!     the PRM SIB table specifies a base-only address. The SX table
//!     leaves the nonzero-scale/no-index case undefined (U-4720).
//! 13. **Interrupt acknowledge** (official, \[2], p. 56): INTR uses two
//!     locked bus cycles with four idle clocks between them. The vector
//!     comes from the low data byte of the second cycle.
//! 14. **Flag restore masks** (official, \[1], pp. 7-8–7-10, 12-7,
//!     15-5–15-9, 17-74–17-79, 17-130; \[2], p. 94). For the ordinary
//!     flags use `4DD5h` (CF/PF/AF/ZF/SF/TF/DF/OF/NT). POPF/D adds
//!     `0200h` (IF) when CPL ≤ old IOPL and `3000h` (IOPL) at CPL 0.
//!     Real mode supplies both permissions. Virtual 8086 with IOPL=3
//!     supplies IF permission only. Neither operand size writes RF or VM
//!     via POPF. IRET uses the same low-word permissions based on the
//!     returning context before changing CPL. IRETD can also restore RF
//!     (bit 16); 16-bit IRET leaves the upper word alone. VM (bit 17) can
//!     select virtual 8086 entry on ring-0 IRETD in protected mode. A
//!     virtual 8086 return at IOPL=3 keeps VM set and IOPL fixed. A
//!     386 TSS load replaces the defined flag fields from its image
//!     without CPL/IOPL filtering. CALL and interrupt/exception task
//!     switches force NT=1 and set the backlink. JMP clears incoming NT.
//!     Nested IRET clears NT in the outgoing saved image. A
//!     286 TSS supplies only the low FLAGS word and cannot enter virtual 8086 (\[2], p. 38).
//! 15. **Segment-register loads** (official, \[1], pp. 5-5–5-7,
//!     6-7–6-9, 17-96–17-97, 17-109–17-110, 17-125–17-127).
//!     Validate the source memory operand, if any, before interpreting
//!     the selector. Null DS/ES/FS/GS loads mark the cache unusable;
//!     use through that cache gives #GP(0). Null SS gives #GP(0).
//!     For non-null selectors check table bounds, type and privilege
//!     before presence. SS requires writable data with RPL=DPL=CPL;
//!     other data registers permit data or readable code. For data and
//!     nonconforming code require max(CPL,RPL) ≤ DPL. Invalid selectors
//!     give #GP(selector), absent SS gives #SS(selector), and other
//!     absent segments give #NP(selector). Successful loads cache the
//!     descriptor and set its accessed bit.
//! 16. **Far CALL/JMP** (official, \[1], pp. 6-9–6-16, 17-37–17-43,
//!     17-83–17-87). Validate the pointer operand, selector, descriptor
//!     bounds, type and privilege, then presence and destination limit.
//!     Direct nonconforming code requires DPL=CPL and RPL≤CPL. Conforming
//!     code requires DPL≤CPL and keeps CPL. For a call gate, first check
//!     max(CPL,RPL)≤gate DPL and gate presence, then validate the gate's
//!     target selector, code type, DPL and presence. JMP through a gate
//!     cannot enter a more privileged nonconforming segment. CALL into
//!     such a segment obtains SS:SP/ESP from the current TSS, checks the
//!     stack selector, type, privilege and presence, and checks room for
//!     the frame and access to the old parameters before committing the
//!     transfer. The gate supplies the offset, frame width and parameter
//!     count. Bad target offsets give #GP(0).
//! 17. **Interrupt and trap gates** (official, \[1], pp. 9-4–9-10,
//!     17-69–17-73). Check the IDT limit and gate type, then gate DPL
//!     for a software interrupt and gate presence. Check the target code
//!     selector, type, privilege and presence; for an inner transfer,
//!     validate the TSS stack selector and stack descriptor before
//!     checking frame space and the target offset. Gate width sets the
//!     frame width. Push old SS:SP/ESP on a stack change and save flags,
//!     CS and IP/EIP, followed by any error code. Both gate types clear
//!     TF and NT; an interrupt gate also clears IF. A task gate uses the
//!     task-switch path. IDT-related faults identify the gate in the
//!     selector-style error code.
//! 18. **Far RET and IRET** (official, \[1], pp. 6-16–6-17,
//!     17-74–17-79, 17-142–17-145). First check the stack fields needed
//!     to read the return pointer. Reject a return CS RPL more privileged
//!     than CPL. Check the frame extent for same/outer level and validate
//!     CS (non-null, table, code type, DPL, present). For an outer return
//!     also validate the popped SS (non-null writable data, RPL and DPL
//!     matching the return level, present). Check the target limit
//!     before installing the new state. An outer return invalidates
//!     DS/ES/FS/GS caches inaccessible at the new CPL. RET imm skips the
//!     arguments on both stacks when changing levels. IRET with NT=1
//!     in protected mode follows the TSS backlink instead of the frame.
//! 19. **Task switch** (official, \[1], pp. 7-3–7-10, 9-18,
//!     17-76; \[2], pp. 19, 31–32). Check access to the TSS or task
//!     gate and validate the incoming GDT selector, TSS type, busy
//!     state, presence and minimum limit (`67h` for 386 TSS, `2Bh` for
//!     286). A new CALL/JMP/interrupt task must be
//!     available, whereas a backlink return requires busy. Early faults
//!     are in the old task. Save the outgoing state in its TSS, update
//!     busy/backlink state, load TR, set CR0.TS and load incoming state
//!     including CR3 for a 386 TSS
//!     with paging on. JMP and IRET release the old busy
//!     bit; nested entries keep it set. Validate incoming LDTR, then
//!     CS, SS and data selectors and finally the entry offset in the
//!     new context. INT/exception delivery and nested IRET do not use
//!     the target task gate or TSS DPL as an access gate. Software INT
//!     still checks the DPL of its IDT entry (rule 17). A partially
//!     present TSS can prevent normal restart.
//! 20. **Memory checks and priority** (official, \[2], p. 19; \[1],
//!     pp. 6-21–6-22, 9-4). The SX sequence is previous-instruction
//!     debug traps, NMI then enabled INTR, execution breakpoints, fetch
//!     segment then fetch page faults, decode/privilege faults, then
//!     coprocessor checks. For each data operand, validate the entire
//!     segment access before page permissions/presence for the whole
//!     quantity. A crossing operand can require two translations.
//!     Implicit descriptor/TSS accesses and inner-stack accesses on a
//!     privilege-changing call or interrupt use supervisor page rights.
//!     The generic PRM priority table ranks next-instruction debug
//!     faults above external interrupts, unlike the SX sequence.
//! 21. **Exception frames** (official, \[1], pp. 9-2, 9-10–9-20,
//!     14-3–14-4; \[2], pp. 17–19, 23). Faults save the beginning of
//!     the faulting instruction including prefixes (0, 5, 6, 7,
//!     10–14, 16 and execution/debug-register #DB). Traps save the next
//!     instruction boundary (INT/INT3/INTO and post-execution #DB);
//!     task-switch #DB points at the new task's first instruction.
//!     Faults found after committing a task switch refer to the new
//!     context. #DF and coprocessor overrun (8, 9) are nonrestartable
//!     aborts; their saved EIP is unsuitable for retry. Protected-mode
//!     exceptions 8 and 10–14 push error codes, including delivery from
//!     virtual 8086; real mode does not. #DF pushes zero. For 10–13 the
//!     code is zero or identifies the selector/gate: index at bit 3,
//!     TI at bit 2 for selector references, IDT at bit 1 and EXT at
//!     bit 0 for an external event. #PF has its own layout (rule 26).
//!     Explicit software INT to these vector numbers supplies no code.
//! 22. **Interrupt inhibition** (official, \[1], pp. 9-3–9-4,
//!     17-163). MOV SS and POP SS inhibit NMI, INTR, debug exceptions
//!     and single step at the immediately following boundary. #PF and
//!     #GP remain possible. Using STI to enable IF delays INTR
//!     recognition until after the following instruction if IF remains
//!     set. NMI service inhibits further NMI until IRET.
//! 23. **String restart** (official, \[1], pp. 3-25–3-27, 9-2,
//!     17-139–17-141). Address size chooses CX/ECX and SI/ESI, DI/EDI.
//!     A zero count skips the operand access. Each completed iteration
//!     advances the relevant indices according to DF, decrements the
//!     count and, for CMPS/SCAS, tests the new ZF against the prefix.
//!     Interrupts and faults can stop between iterations. The saved
//!     IP/EIP addresses the prefixed instruction with count and indices
//!     describing the remaining work. On fault during REPE/REPNE
//!     CMPS/SCAS the flags on the SX are unknown from these editions; on the
//!     386EX they are those of the last complete element (U-4728).
//! 24. **Debug** (official, \[1], pp. 12-2–12-9; \[2], pp. 18–19, 21).
//!     DR0–3 match linear addresses. DR7 has local/global enables in
//!     bits 0–7, exact data reporting LE/GE at 8/9, and per-breakpoint
//!     R/W and LEN fields at 16–31. Execution is R/W=00, writes 01 and
//!     read/write data 11. LEN 00/01/11 means 1/2/4 bytes with natural
//!     alignment, and execution requires LEN=00. Task switch clears
//!     the local enables and LE. Execution breakpoints fault before
//!     execution; data breakpoints trap after the access (at that
//!     instruction boundary with LE or GE). TF is sampled at instruction
//!     start for single step; the TSS T bit traps on arrival in the new
//!     task. DR6 reports B0–B3 address matches, BD (debug-register access
//!     under general detect), BS (single step) and BT (task trap).
//!     Once an enabled condition causes #DB, B0–B3 can also record
//!     matches whose DR7 enables are off. Status is sticky until software
//!     clears it. A saved fault image
//!     sets RF to suppress the retried execution breakpoint, and RF
//!     ordinarily clears on successful completion, with exceptions for flag restores and task
//!     switches. General detect is bit 13 of DR7 (GD, official, \[8],
//!     2.12.3.2, for the DX): when set, MOV with a debug register faults,
//!     even in real mode, and entry into the handler of #DB clears it. The
//!     same on the SX is inferred (U-4736).
//! 25. **Port permission and virtual 8086** (official, \[1], pp. 8-4–8-6,
//!     15-1–15-9, 17-73; \[2], pp. 36–38). Real mode bypasses the
//!     bitmap; protected mode consults it for port instructions when
//!     CPL>IOPL, and virtual 8086 consults it regardless of IOPL. The
//!     386 TSS word at `66h` is the bitmap offset. Check one bit per byte
//!     port in the access: set bits and bits beyond the TSS limit deny
//!     access with #GP(0). The map has an all-ones terminating byte.
//!     VM entry is by a 386 task switch or a ring-0 IRETD with VM set
//!     in its saved flags image. Virtual 8086 uses CPL 3, 16-bit defaults
//!     and segment bases of selector×16 with `FFFFh` offset limits.
//!     Interrupts/exceptions use the protected IDT; a 386 interrupt/trap
//!     gate must enter nonconforming ring-0 code or raise #GP(CS selector).
//!     Its 32-bit frame pushes
//!     GS, FS, DS, ES, SS, ESP, EFLAGS, CS, EIP, and any error code,
//!     in that order. The handler runs with VM cleared and ES/DS/FS/GS
//!     null. Trap gates preserve IF on virtual 8086 exit (inferred from
//!     \[1], p. 17-71). The SX sequence clears IF for both gate types
//!     (\[2], p. 38). Ring-0 IRETD restores the frame. A task
//!     gate may switch tasks instead. CLI, STI,
//!     PUSHF/D, POPF/D, IRET/D, INT imm are IOPL-sensitive
//!     (#GP(0) if IOPL<3). The SX exempts INT3, INTO and BOUND.
//!     For conflicting LOCK privilege descriptions, see rule 6.
//! 26. **Paging and the TLB** (official, \[1], pp. 5-7–5-11,
//!     9-17–9-19, 10-13–10-16; \[2], pp. 34–36). With CR0.PG set,
//!     CR3 names a 4 KiB directory. Linear bits 31–22 index the PDE,
//!     21–12 index the PTE and 11–0 select the byte in the frame.
//!     Setting PG with PE clear gives #GP(0) (\[1], p. 9-17). Both
//!     entries must be present. The CPU sets A in both and D in
//!     the PTE on a write. #PF sets CR2 to the failing linear address
//!     and encodes protection/not-present, write/read and user/supervisor
//!     in bits 0, 1 and 2. Reloading CR3, even with its current value,
//!     flushes the 32-entry, four-way TLB. TR6 takes a linear tag and
//!     attribute pairs and launches a write (C=0) or lookup (C=1).
//!     For a write preload TR7 with frame, HT=1 and way (with HT=0 the
//!     processor picks the way, official, \[8], 2.11.2); on lookup TR7.HT
//!     reports a hit, with frame and way meaningful on hits.
//! 27. **HLT and absent coprocessor** (official, \[1], pp. 11-1–11-4,
//!     17-60, 17-171; \[2], pp. 19, 23, 43, 56). HLT is privileged
//!     in protected mode (#GP(0) above CPL 0). It suspends execution
//!     after the halt indication until eligible INTR, NMI or reset (FLT# also forces exit from halt);
//!     an interrupt saves the address after HLT. ESC raises #NM when
//!     EM or TS is set; WAIT raises #NM only for MP and TS both set,
//!     before operand or coprocessor bus activity. With inactive BUSY#
//!     and ERROR# an untrapped WAIT completes with no coprocessor work.
//!     A missing coprocessor does not itself generate #NM. Untrapped ESC
//!     still performs its CPU-side checks and external protocol. The
//!     automatic interface uses ports `8000F8h` (opcode) and
//!     `8000FCh/8000FEh` (operand) outside programmed I/O space
//!     (\[2], pp. 63–64). Board response determines progress.
//! 28. **Descriptor layout** (official, \[1], pp. 5-2–5-6, 6-2–6-6,
//!     6-11–6-12, 7-3–7-6, 9-5–9-6). The selector's bits 15–3
//!     select an eight-byte entry, bit 2 chooses GDT/LDT and bits 1–0
//!     are RPL. In a segment descriptor the base comes from bits 16–39
//!     and 56–63, and the 20-bit limit from bits 0–15 and 48–51.
//!     Bit 55 selects a byte limit or `(limit << 12) | FFFh`. Bit 54
//!     selects default operand/address size in code, stack pointer
//!     size for SS and the upper bound for expand-down data. Bits
//!     40–47 are type, S, DPL and P in increasing bit order, with
//!     bit 40 the accessed bit for code/data. System types 1/3 and
//!     9/B are available/busy 286 and 386 TSS, type 2 is LDT, type 5
//!     is a task gate, and 4/6/7 and C/E/F are 286 and 386 call,
//!     interrupt and trap gates. A gate's selector is at bits 16–31,
//!     offset low at bits 0–15, offset high for 386 gates at bits
//!     48–63, and the call-gate parameter count at bits 32–36.
//!
//! 29. **Real-mode addresses and events** (official, \[1], pp. 14-1,
//!     14-3, 14-5–14-7, 17-69–17-70; \[2], pp. 18, 22–23, 94).
//!     Once the normal real-mode bases are loaded, segment×16 plus
//!     offset can reach `10FFEFh`. The SX sheet describes a 20-bit sum
//!     on p. 22. Use the PRM's untruncated sum (inferred for the SX).
//!     Any external A20 mask belongs to the board. The 16-bit address
//!     size wraps offset calculation, but an operand spanning the
//!     `FFFFh` limit faults instead of wrapping its bytes. Stack limit
//!     violations raise vector 12 and other operand or fetch limit
//!     violations vector 13. See rule 5 for the odd-stack shutdown case.
//!     Each vector occupies four bytes at IDTR.base + 4×vector. If
//!     the entry crosses the table limit the CPU attempts vector 8,
//!     with shutdown if delivery cannot complete. Push FLAGS as a word,
//!     clear IF and TF, push CS and IP as words, and load IP and CS
//!     from the vector entry. There is no error word.
//! 30. **Mode and privilege checks** (official, \[1], pp. 6-17–6-18,
//!     8-5, 9-3, 14-2; \[2], pp. 30, 36–37, 92–94). LLDT, LTR,
//!     SLDT, STR, LAR, LSL, ARPL, VERR and VERW give #UD in real or
//!     virtual 8086 mode. Real mode has ring-0 privileges. In protected
//!     mode, HLT, LGDT, LIDT, LLDT,
//!     LTR, LMSW, CLTS and MOV to/from CR, DR or TR give #GP(0) above
//!     CPL 0. CLI and STI give #GP(0) if CPL>IOPL. LMSW can set PE;
//!     clearing it requires MOV to CR0.
//! 31. **Defined arithmetic and stack results** (official, \[1],
//!     pp. 14-6–14-7, 17-61–17-64, 17-116, 17-131, 17-136–17-138,
//!     17-147–17-149, 17-155–17-158). Reduce shifts and rotates to
//!     the low five count bits in all modes. A zero masked count
//!     leaves the operand and flags alone. For a nonzero shift or
//!     rotate, CF receives the last bit moved out, within the defined
//!     range below. RCL/RCR include the old CF as an extra bit. For
//!     a one-bit shift or rotate, OF is result MSB xor new CF for
//!     SHL/SAL, ROL and RCL, old MSB for SHR, zero for SAR, and the
//!     xor of the top two result bits for ROR/RCR. MUL sets CF and
//!     OF together iff the upper half is nonzero. IMUL sets both iff
//!     the full signed product cannot be represented in the low half
//!     (including the truncated-result forms). PUSH SP saves the
//!     original SP. IDIV permits the minimum signed quotient, such as
//!     `80h` or `8000h`.
//!
//! # Protected transfer fault order
//!
//! Read each path left to right and stop at its first failing check.
//! An indirect pointer and implicit memory accesses also take segment
//! and page faults (rule 20). In error codes, CS, SS, TSS and gate mean
//! the encoded selector with its RPL replaced by error-code bits.
//! For interrupts and exceptions, `+EXT` denotes the external-event bit;
//! `IDT` means `8*vector + 2 + EXT`. A stack-space check covers the
//! entire frame, including an error code if supplied.
//!
//! | Path | Checks in order and failure | Source |
//! |---|---|---|
//! | Far CALL/JMP, common | Validate indirect operand, if used (#SS(0), #GP(0) or #PF). Null destination → #GP(0). Out of table or illegal type → #GP(selector). Dispatch by descriptor. | \[1], pp. 17-39, 17-84–17-85 (official) |
//! | Direct code CALL/JMP | Wrong DPL/RPL for selected code type → #GP(CS). Absent code → #NP(CS). CALL without room for return pointer → #SS(0). Offset past limit → #GP(0). | \[1], pp. 17-39, 17-85 (official) |
//! | CALL/JMP through call gate | Gate privilege → #GP(gate). Gate absent → #NP(gate). Null target → #GP(0). Bad target table/type/privilege → #GP(CS). Absent code → #NP(CS). | \[1], pp. 6-12–6-13, 17-39–17-40, 17-85–17-86 (official, with CALL target presence inferred from JMP and p. 9-15 because the CALL listing omits it) |
//! | Call gate, same level | CALL with insufficient stack space → #SS(0). Offset past limit → #GP(0). JMP can only take the same-level path. | \[1], pp. 17-40–17-41, 17-85–17-86 (official) |
//! | Call gate, inner level | Null new SS → #TS(0). Bad SS bounds/RPL/DPL/type → #TS(SS). Absent SS → #SS(SS). No room for frame and copied parameters → #SS(0). Offset past limit → #GP(0). Old stack parameter reads also require a valid segment range and paging. | \[1], pp. 17-40, 9-16 (inferred for overflow code, using the instruction page over p. 9-16's #SS(SS)) |
//! | INT, external interrupt or exception | Bad IDT bounds or gate type, or failed software DPL check → #GP(IDT). Absent gate → #NP(IDT). Task gates take the task path. | \[1], pp. 17-70, 17-72 (official) |
//! | Interrupt/trap gate target | Null code selector → #GP(EXT). Bad code bounds/type → #GP(CS+EXT). Absent code → #NP(CS+EXT). Disallowed target level → #GP(CS+EXT). | \[1], p. 17-70 (official) |
//! | Interrupt/trap gate, same level | Insufficient frame space → #SS(0). Offset past limit → #GP(0). | \[1], p. 17-72 (official) |
//! | Interrupt/trap gate, inner level | Null new SS → #GP(EXT). Bad SS bounds/RPL/DPL/type → #TS(SS+EXT). Absent SS → #SS(SS+EXT). Insufficient frame space → #SS(0). Offset past limit → #GP(0). | \[1], pp. 17-70–17-71 (official). Null inner SS differs from CALL (p. 17-40). |
//! | Far RET/IRET, common | Missing initial return fields → #SS(0). CS.RPL<CPL → #GP(CS). IRET with NT follows the backlink path first. | \[1], pp. 17-74–17-76, 17-142 (official) |
//! | Far RET/IRET, same level | Check needed frame space (#SS(0)), null CS (#GP(0)), code bounds/type/DPL (#GP(CS)), and presence (#NP(CS)). For RET the listing checks the offset slot's stack limit after code presence (#SS(0)). Finally check target offset (#GP(0)). | \[1], pp. 17-76–17-77, 17-142–17-143 (official) |
//! | Far RET/IRET, outer level | Frame extent → #SS(0), including RET immediate where applicable. Null CS → #GP(0). Bad code bounds/type/DPL → #GP(CS). Absent code → #NP(CS). Null SS → #GP(0). Bad stack bounds/type/RPL/DPL → #GP(SS). Absent SS → #NP(SS). Offset past limit → #GP(0). | \[1], pp. 17-77–17-78, 17-143–17-144, 9-16 (inferred for absent SS, using the instruction pages over p. 9-16's #SS(SS)) |
//! | CALL/JMP task entry | For a task gate check privilege, then presence. Validate the incoming TSS selector in the GDT, then TSS type/availability and presence. For direct TSS use check DPL too. Failed privilege, bounds or type/availability → #TS(selector) for CALL or #GP(selector) for JMP. Absent gate/TSS → #NP(selector). | \[1], pp. 17-41, 17-86, 7-9, 9-17; \[2], p. 33 (inferred where CALL differs from the general #GP busy rule) |
//! | INT task entry | After IDT checks, bad TSS GDT selection, bounds or type/availability → #TS(TSS+EXT). Absent TSS → #NP(TSS+EXT). | \[1], pp. 17-70, 17-72, 7-9, 9-17; \[2], p. 33 (inferred where INT differs from the general #GP busy rule) |
//! | IRET task entry | Read the backlink. Wrong table, bounds, TSS type or non-busy TSS → #TS(TSS). Absent TSS → #NP(TSS). | \[1], p. 17-76 (official) |
//! | Task commit and incoming state | Too-short incoming limit → #TS(TSS+EXT). Save outgoing state and commit. Bad or absent LDT → #TS(LDT+EXT). Bad CS → #TS(CS+EXT); absent → #NP(CS+EXT). Bad SS → #TS(SS+EXT); absent → #SS(SS+EXT). Bad non-null data selector → #TS(selector+EXT); absent → #NP(selector+EXT). A VM task uses virtual 8086 loads. For an exception delivered to a task, test stack space for its error code (#SS(0)). Bad entry offset → #TS(0) for CALL, #GP(0) for JMP/INT/IRET. | \[1], pp. 7-8–7-9, 9-14–9-16, 17-41, 17-72, 17-76, 17-86 (inferred where tables differ, using the instruction pages and the specific #TS cases on pp. 9-14–9-16) |
//!
//! The PRM's task-switch table (p. 7-9) gives #GP for several bad SS
//! and data selectors and uses the incoming TSS as the LDT fault's
//! error selector. Its exception table (p. 9-14) gives #TS with the
//! offending selector. Rule 19 uses the PRM's 386 minimum TSS limit of
//! `67h`; the SX summary says greater than `64h` (\[2], p. 33).
//!
//! # 386 TSS layout
//!
//! Offsets are hexadecimal and relative to the TSS base (official,
//! \[1], pp. 7-1–7-3 and \[2], pp. 33, 37–38). Selector slots store
//! the selector in the low word. The processor saves the outgoing
//! instruction pointer, flags, general registers and segment selectors.
//! CR3, LDTR and the ring stacks come from fields maintained by software.
//!
//! | Offset | Field |
//! |---|---|
//! | `00` | Previous-task selector (backlink) |
//! | `04/08, 0C/10, 14/18` | ESP/SS for levels 0, 1, 2 |
//! | `1C, 20, 24` | CR3, EIP, EFLAGS |
//! | `28, 2C, 30, 34, 38, 3C, 40, 44` | EAX, ECX, EDX, EBX, ESP, EBP, ESI, EDI |
//! | `48, 4C, 50, 54, 58, 5C, 60` | ES, CS, SS, DS, FS, GS, LDTR |
//! | `64` bit 0 | T bit, traps after task switch |
//! | `66` | I/O bitmap byte offset (word) |
//!
//! # Undefined results
//!
//! The undefined fields below are documented by Intel (official). The
//! corresponding SX silicon values are unknown unless measured. A value of the
//! 386EX is `single-source (SingleStepTests)` \[3] and is what this crate does.
//!
//! | Instruction or condition | Undefined field or result | Source | Measured result |
//! |---|---|---|---|
//! | SHL/SAL, SHR, SAR, nonzero masked count | AF; OF for counts above one | \[1], pp. 17-147–17-149, B-2 | 386EX: AF set; OF of the last single step |
//! | SHL/SHR, masked count at or above operand width | CF at the width boundary and beyond lacks an explicit SX guarantee; the PRM describes repeated single shifts | \[1], pp. 3-11–3-13, 17-147–17-149 (unknown on SX) | 386EX: CF 0 past the width, but a byte shifted by 16 or 24 gives CF as by 8 |
//! | ROL/ROR/RCL/RCR, multiple rotates | OF | \[1], pp. 17-136–17-138 | 386EX: OF of the last single step |
//! | SHLD/SHRD, nonzero count | AF and OF in the instruction descriptions; at or above width the destination and all six arithmetic flags in the PRM pseudocode | \[1], pp. 17-155–17-158 | 386EX: AF set; OF of the last single step; a word count above 16 shifts the source in twice |
//! | MUL / IMUL | SF, ZF, AF, PF | \[1], pp. 17-63–17-64, 17-116–17-117, B-1–B-2 | 386EX: those of the last step of a multiplication bit by bit (`execute::multiply`, rule 6) |
//! | DIV / IDIV, successful | OF, SF, ZF, AF, PF, CF | \[1], pp. 17-57, 17-61–17-62 | 386EX: those of one of the last steps of a division bit by bit, also before a fault (`execute::multiply`, rule 7) |
//! | AAA / AAS | OF, SF, ZF, PF | \[1], pp. 17-18, 17-21, B-1 | 386EX: those of the byte addition or subtraction of 0 or 6 |
//! | AAD / AAM | OF, AF, CF | \[1], pp. 17-19–17-20, B-1 | 386EX: AAD as the byte addition; AAM clears them |
//! | DAA / DAS | OF | \[1], pp. 17-54–17-55, B-1 | 386EX: that of one byte addition or subtraction of the whole correction |
//! | AND/OR/XOR/TEST | AF | \[1], pp. B-1–B-2 | 386EX: cleared |
//! | BT/BTC/BTR/BTS | OF, SF, ZF, AF, PF | \[1], pp. 17-29–17-36, B-1 | 386EX: OF is the exclusive or of the two top bits of the operand rotated right by the bit number; the others stay |
//! | BSF/BSR | OF, SF, AF, PF, CF; destination if source is zero (ZF=1) | \[1], pp. 17-27–17-28, B-1 | 386EX: with a zero source the destination stays and the flags are those of a zero result; otherwise `execute::bits`, rule 5 |
//! | MOV to/from CR, DR or TR | OF, SF, ZF, AF, PF, CF | \[1], p. 17-111, B-2 | unknown |
//! | LAR | bits 16 to 19 of the result | \[1], `LAR` | unknown; zero here (U-4729) |
//! | SIB with index=100b and scale≠00b | effective address | \[2], p. 100 | unknown (386EX scales base, single-source (`SingleStepTests`), \[3]) |
//! | DR7 | R/W=10, LEN=10, execution with LEN≠00 | \[1], pp. 12-3–12-6 | unknown; see `debug` (U-4736) |
//! | TR6/TR7 | equal attribute pairs in a write, duplicate tags, and lookup frame/way on miss | \[1], pp. 10-15–10-16; \[8], 2.11.2 | unknown; see `translate` (U-4736) |
//! | PDE dirty bit; reset reserved CR0/EFLAGS fields | value | \[1], p. 5-10; \[2], p. 20 | unknown |
//!
//! # Known unknowns
//!
//! - U-4700 covers which features the console's software uses.
//! - U-4719 covers the undefined bits of CR0 after reset.
//! - U-4720 covers SX agreement with the 386EX on undocumented encodings.
//! - U-4721 covers the sequence of split transfers.
//! - U-4723 covers the disputed faults of protected transfers.
//! - U-4724 covers trap gates from virtual 8086 mode and address bit 20.
//! - U-4725, U-4726 and U-4727 cover multiply clocks, exception entry
//!   clocks and the counts missing from the data sheet.
//! - U-4729 covers the open bits of the system register instructions.
//! - U-4730 covers coprocessor escapes with no coprocessor.
//! - U-4731 covers the stack pointer and a short task state segment in a
//!   change of level.
//! - U-4732 covers the external bit, the return address of exception 8 and the
//!   level check of `F1h`, and two points of `IRET`.
//! - U-4733 covers the replacement in the translation cache and the updates of
//!   page table bits.
//! - U-4734 covers 16-bit gates out of virtual 8086 mode and the end of the port
//!   permission bitmap.
//! - U-4735 covers the edges of a task switch.
//! - U-4736 covers data breakpoints outside the plain case, general detect and
//!   the undefined settings of the debug and test registers.
//! - U-4737 covers the prefetch queue, the decoder and posted writes, whose
//!   clocks come from a 386EX.
//! - SX-only results for undefined fields, simultaneous fault precedence
//!   where the manuals disagree, and board response to untrapped ESC
//!   remain unmeasured. The conflicting virtual 8086 trap IF result
//!   and protected transfer fault vectors/codes are also unmeasured.
//!   See [timing] for gaps in Intel's clock table.
//!
//! # References
//!
//! 1. Intel, *80386 Programmer's Reference Manual*, 1986, order 230985-001.
//!    Printed pages from the [Internet Archive scan](https://archive.org/details/bitsavers_intel80386ammersReferenceManual1986_27457025).
//!    The [MIT HTML edition](https://pdos.csail.mit.edu/6.828/2018/readings/i386/toc.htm)
//!    provides section navigation.
//! 2. Intel, *Intel386 SX Microprocessor*, 240187-008.
//!    <https://www.ardent-tool.com/CPU/docs/Intel/386/datasheets/240187-008.pdf>.
//! 3. [SingleStepTests/80386](https://github.com/SingleStepTests/80386/tree/96d4dca7dca4111928391204e0bec7b15ebae757),
//!    opcode table and instruction vectors from a 386EX. No SX measurements.
//! 4. Geartowns, commit `c2fcd462`, reset value of EDX (prior crate reference).
//! 5. Intel, *80386 Hardware Reference Manual*, 1986, order 231732-001.
//!    [DOS Days scan](https://www.dosdays.co.uk/media/intel/1986_80386_Hardware_Reference_Manual.pdf).
//! 6. Intel, *Returning to real mode on the 80386*, memo, 8 January 1986.
//!    [PCjs scan](https://docs.pcjs.org/manuals/intel/80386/80386_Returning_To_Real_Mode-1986-01-08.pdf).
//! 7. Intel, *Software Developer's Manual*, volume 2, `MOV` with debug
//!    registers. [HTML copy](https://www.felixcloutier.com/x86/mov-2).
//! 8. Intel, *Intel386 DX Microprocessor*, 231630-011, with the debug and test
//!    registers in more detail than \[1] and \[2].
//!
//! See `docs/research/marty/README.md` for system context.

#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic)]
#![allow(
    clippy::cast_lossless,
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_sign_loss,
    clippy::match_same_arms,
    clippy::struct_excessive_bools,
    clippy::too_many_lines,
    reason = "register and descriptor fields are fixed bit patterns, and the decoder is one pass"
)]

pub mod access;
mod bus;
pub mod census;
mod cpu;
mod debug;
pub mod decode;
pub mod descriptor;
pub mod disasm;
pub mod exception;
mod execute;
pub mod fetch;
mod longest;
pub mod paging;
mod prefetch;
pub mod regs;
pub mod table;
pub mod timing;
pub mod translate;

pub use access::{Fault, Intent, Port, Span};
pub use bus::{Bus, Cycle, Purpose, Reply, cycles};
#[cfg(feature = "census")]
pub use census::Census;
pub use census::Feature;
pub use cpu::{Cpu, Event};
pub use decode::{Instruction, Source, Stop, decode};
pub use disasm::{Line, disassemble};
pub use exception::Exception;
pub use fetch::fetch;
pub use longest::LONGEST_STEP;
pub use regs::{Mode, Registers, Seg, Segment};
