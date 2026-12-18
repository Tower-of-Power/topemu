// SPDX-License-Identifier: MPL-2.0
//! ELF cartridges: a relocatable Arm object that drives the 6507 bus (issue #1146, the spec half
//! of #425). The Cortex-M core it runs on is specified in the header of the `top-cortexm` crate.
//!
//! **Status.** Implemented by #425 from this header, the `top-cortexm` header, ADR-0020 and
//! tests; no emulator's source was opened. The specification was written by another agent,
//! which implements neither #425 nor #1147. The module holds the loader (`load`), the host
//! functions (`host`), the transaction queue (`queue`) and the running cartridge (`run`); the
//! board glue is in `tier1/elfboard.rs`. The "Implementation notes" section before the known
//! unknowns records every place where this header left a choice.
//!
//! # Used in
//!
//! Homebrew written in C and built for the `PlusCart`, the `UnoCart-2600` and the Chameleon: a
//! Cortex-M4F microcontroller (STM32F407, 168 MHz) sits on the cartridge connector and plays
//! the cartridge for the console \[6]. No retail title uses the format. Stella and Gopher2600
//! load it \[1]\[4]; MAME was not checked. The scheme already exists as `Scheme::Elf` in `top-cart`
//! and the detector in `cart/mod.rs` note 15 recognises the header.
//!
//! # Overview
//!
//! There is no ROM image and no bank layout. The file is a partially linked Arm object (ELF
//! type `ET_REL`). The cartridge loads it into a private address space, resolves the
//! undefined symbols against a table of **host functions**, then runs it on a Cortex-M core.
//! The program is a C function that never returns. Each host function it calls stands for one
//! 6507 instruction (or a few) and tells the cartridge which bytes to put on the data bus when
//! the console asks for given addresses. The 6507 therefore executes a program that the Arm
//! writes on the fly, one instruction at a time:
//!
//! ```text
//!   Cortex-M program (C)            queue of bus transactions             6507 + TIA + RIOT
//!   elf_main(args)  --host call-->  [drive $A9 @ $1000] [drive $05 @ $1001]  --> cycle at address
//!   vcsLda2(5)                      [drive $85 @ $1002] [drive $09 @ $1003]       ... $1000: byte $A9
//!   vcsSta3(COLUBK)                 [release   @ $0009]                           ... $0009: write
//! ```
//!
//! Three mechanisms exist and nothing else is observable:
//!
//! - **Drive.** From the cycle whose address matches the oldest queued transaction, the
//!   cartridge drives a byte onto D7..D0 and keeps driving it, every cycle, until a release.
//! - **Release.** A release transaction stops the drive from its matching cycle onwards.
//! - **Snoop.** A host function can block the Arm until the 6507 has performed a read and
//!   hand the byte on the bus to the program (`vcsRead4`, `vcsRead6`).
//!
//! Real time enters in one way: the bytes cannot appear before the Arm has computed them. A
//! transaction carries the Arm time at which the program produced it and a 6507 cycle may
//! only consume it once the Arm's clock says it is ready. A program that computes too long
//! therefore loses the bus, as on hardware.
//!
//! # Sources, provenance and confidence
//!
//! Citation numbers are in the reference list. Confidence uses the levels of
//! `docs/process/CLEAN-ROOM.md`. Three kinds of source were read for behaviour only and
//! nothing was copied: Stella \[1]\[2]\[3], Gopher2600 \[4]\[5], and the open firmware of the
//! cartridge hardware itself \[6]. The firmware is treated as vendor source under the "Original
//! vendor source" rules of the clean-room policy: its facts are `official (vendor source)` for
//! what the hardware's code does, no text, identifier table or binary of it is reproduced, and
//! the function names and symbol names below are the public ABI that ELF images link against.
//! The agent that wrote this header has read all three and implements neither #425 nor #1147.
//! No ELF image, ROM or firmware binary was fetched or written to the repository. The 6502
//! opcode bytes used below are facts of the NMOS 6502 instruction set.
//!
//! Where hardware and the emulators disagree, the hardware firmware decides what a title can
//! rely on, Stella is the family reference for what we copy as policy, and every divergence is
//! recorded with its unknown. The emulators disagree with each other in many places because
//! they model different things: Stella runs a Cortex-M0 interpreter at an abstract 300 MIPS
//! with the bytes of each host call queued ahead; Gopher2600 runs an Armv7-M interpreter at
//! 70 MHz and acts out each host call as a small state machine on the real address bus \[1]\[4].
//!
//! # 1. Image format and detection
//!
//! 1. **Header.** The image is an ELF32 file: bytes `7F 45 4C 46`, class 1 (32-bit), data 1
//!    (little endian), ident version 1, `e_type` 1 (`ET_REL`), `e_machine` 40 (`EM_ARM`),
//!    `e_version` 1 \[6 elfLib.c:107-129] (official, vendor source; high). Stella checks the
//!    magic, class, versions and byte order but not the type or machine, and Gopher2600 checks
//!    class, machine and byte order but has its type test commented out \[2 ElfParser.cxx:45-52;
//!    4 elf.go:134-152] (consensus on the loose reading). **Contract:** accept exactly the
//!    hardware's header. Any other image is `NotElf`. Big-endian images are rejected.
//! 2. **Section table only.** The loader walks the section header table (`e_shoff`, `e_shnum`,
//!    `e_shentsize`, `e_shstrndx`). It ignores program headers and `e_entry`. Every offset and
//!    size is checked against the file length in 64-bit arithmetic \[2 ElfParser.cxx:167-190,
//!    260-282]. The hardware checks section extents before it relocates anything
//!    \[6 cartridge_emulation_ELF.c:138-151]. A violation is `Truncated`. A string table that is
//!    not NUL terminated inside its section is `Truncated`.
//! 3. **Symbols.** The symbol table is the single `SHT_SYMTAB` section and its string table is
//!    its `sh_link` section. A file without a symbol table is `NoSymbolTable` \[6 elfLib.c:
//!    155-157]. Stella additionally refuses a file with two non-section-name string tables
//!    \[2 ElfParser.cxx:293-306]; the contract follows `sh_link` and accepts them.
//! 4. **Container.** Gopher2600 also reads an ELF embedded in an "ACE" file by finding it at
//!    the offset stored in two bytes at file offset `$28` \[4 elf.go:116-125] (single-source,
//!    low). ACE is out of scope (U-3118). `top-cart`'s detector must keep classifying such a
//!    file as unsupported rather than as ELF.
//! 5. **Debug data.** Sections that are not `SHF_ALLOC` (`.debug_*`, `.comment`, `.symtab`
//!    string data) are never loaded. The vendor build recipe strips `.comment` and
//!    `.ARM.attributes` and bundles library code with `-lgcc` \[6 `ElfTests` makefiles] (official).
//!
//! # 2. The loader
//!
//! The loader works on the pristine image on every power cycle: relocation results live in the
//! cartridge's private memory and the file is never modified, so a reset or a restored state
//! can relink from scratch \[1 CartELF.cxx:735-782].
//!
//! ## 2.1 Section classes and layout
//!
//! Stella places every loaded section in one of three segments by section **name** (`.text*`,
//! `.rodata*`, everything else) \[2 ElfLinker.cxx:29-43]; the hardware uses every `SHT_PROGBITS`
//! section in place and never classifies \[6 elfLib.c:33-60]. **Contract (our reading,
//! behaviour-compatible with both for ordinary toolchain output):** classify by flags.
//!
//! ```text
//! flags                      segment   notes
//! SHF_ALLOC|SHF_EXECINSTR    text      read-only, executable
//! SHF_ALLOC|SHF_WRITE        data      read-write; SHT_NOBITS (.bss) is zero filled at the end
//! SHF_ALLOC only             rodata    read-only
//! not SHF_ALLOC              -         ignored
//! ```
//!
//! 1. A section type other than `SHT_PROGBITS`, `SHT_NOBITS`, `SHT_INIT_ARRAY` and
//!    `SHT_PREINIT_ARRAY` is ignored, including `SHT_ARM_EXIDX` (`$70000001`),
//!    `SHT_ARM_ATTRIBUTES` (`$70000003`), group and note sections, and the relocation sections
//!    that apply to them. A compiler run without `-fno-unwind-tables` leaves `.ARM.exidx`
//!    behind with `R_ARM_PREL31` relocations; both references and the hardware ignore it or
//!    choke only on a defined target \[4 memory.go:653-659; 6 elfLib.c:63-76] (consensus, high).
//!    **Contract:** ignore it silently.
//! 2. Sections keep file order inside their segment. Each section starts at the next multiple
//!    of its `sh_addralign` (0 and 1 mean no constraint; the segment base is 4 KiB aligned)
//!    and the `NOBITS` sections follow the last `PROGBITS` section of the data segment, each
//!    aligned the same way \[2 ElfLinker.cxx:246-283] (single-source, medium). The hardware puts
//!    `.bss` into the 64 KiB core-coupled RAM, word aligned, and refuses the file when it does
//!    not fit \[6 elfLib.c:49-58] (official).
//! 3. Capacity per segment is checked after layout and an overflow is `SegmentTooLarge`
//!    (section 3 gives the sizes). Segment sizes use checked 32-bit addition; wrap is
//!    `SegmentTooLarge` too \[2 ElfLinker.cxx:53-58] (single-source, medium).
//! 4. Segments must not overlap (Stella checks \[2 ElfLinker.cxx:286-290], single-source, high); the fixed map
//!    of section 3 makes this impossible once the capacities hold.
//!
//! ## 2.2 Symbols
//!
//! The value of a symbol is the address of its segment placement plus `st_value`. For a symbol
//! defined in a section it is the section's address plus `st_value` (a `STT_SECTION` symbol
//! has `st_value` 0). `SHN_ABS` keeps its value. **`SHN_COMMON` and any other reserved index
//! is `UnsupportedSymbol`.** A Thumb function symbol arrives from the toolchain with bit 0 of
//! `st_value` already set; the loader never adds it a second time. The host table sets bit 0
//! of every function address \[2 ElfEnvironment.cxx:118-163; 6 elfLib.c:220-244] (official, high).
//!
//! An undefined symbol (`SHN_UNDEF`) resolves in the host table (section 4.3). When it is not
//! there:
//!
//! - hardware: the relocation fails and the cartridge exits to its menu \[6 elfLib.c:239-241,
//!   266-296; cartridge_emulation_ELF.c:204-209] (official);
//! - Stella: resolves to address 0, logs, runs on \[1 CartELF.cxx:489-496] (single-source);
//! - Gopher2600: binds a stub that raises a memory fault when called and raises a user
//!   notification \[4 memory.go:449-470] (single-source).
//!
//! **Contract:** a weak undefined symbol resolves to 0. Any other undefined symbol that a
//! relocation names is `UnresolvedSymbol(name)` and the cartridge refuses to start. Unreferenced
//! undefined symbols are ignored. This is the hardware's behaviour, so every image that works
//! there loads here, and it avoids the Stella outcome of an image limping on with calls to 0
//! (U-3117).
//!
//! ## 2.3 Relocations
//!
//! Only `SHT_REL` sections (implicit addend in place) occur in Arm EABI output and are all the
//! hardware reads. Stella also parses `SHT_RELA` (explicit addend) \[2 ElfParser.cxx:94, 229-258]; the
//! contract accepts it with the gABI meaning and stores nothing back into the addend. A
//! relocation section applies to the section named by its `sh_info`. Relocations for sections
//! that are not loaded are skipped. `S` is the symbol value (section 2.2), `A` the addend, `P`
//! the address of the place, `T` is 1 when the symbol is a Thumb function (`STT_FUNC`, `S` odd).
//! Type numbers were confirmed against LLVM output and Stella \[2 ElfFile.hxx:102-106]
//! (consensus, high).
//!
//! ```text
//! type  number  field        result                                         tier   references
//! R_ARM_ABS32          2    32-bit word  S + A  (bit 0 comes with S)              T0    hw, Stella, G
//! R_ARM_TARGET1       38    32-bit word  same as ABS32 for this ABI (init_array)  T0    hw, Stella, G
//! R_ARM_REL32          3    32-bit word  (S + A) - P, T ORed into S               T0    Stella, G
//! R_ARM_THM_CALL      10    BL           (S&~1) + A - P, A = decoded field        T0    hw, Stella, G
//! R_ARM_THM_JUMP24    30    B.W          same displacement, B.W re-encoded       T0    hw, Stella, G
//! R_ARM_THM_MOVW_ABS_NC 47  MOVW imm16   (S + A) | T, bits 15..0                  T1    G only
//! R_ARM_THM_MOVT_ABS  48    MOVT imm16   S + A, bits 31..16                       T1    G only
//! ```
//!
//! 1. **ABS32/TARGET1.** Word := `S + A`. Gopher2600 adds the in-place word as well (`A` is the
//!    word's old content) and keeps the bit 0 of the symbol; Stella ORs bit 0 into function
//!    symbols \[2 ElfLinker.cxx:481-490; 4 memory.go:430-531] (consensus, high).
//! 2. **BL and B.W (`THM_CALL`, `THM_JUMP24`).** The place holds a 32-bit Thumb branch (two
//!    halfwords, little endian each). `A` is the sign-extended 25-bit field of that
//!    instruction in bytes, normally -4 for an external symbol. The result is
//!    `X = (S & ~1) + A - P`; it must be even and fit a signed 25-bit value (+-16 MiB), else
//!    `RelocationRange`. Re-encode with the T1 `BL` / T4 `B` field split (ARMv7-M ARM A7.7.18 and
//!    A7.7.12 \[8], recalled from the manual; medium) keeping the instruction's own opcode bits.
//!    The hardware accepts only BL and B.W in the place and fails on anything else, which in
//!    practice means `BLX` was requested \[6 elfLib.c:246-296] (official, high). Mirror that
//!    with `UnsupportedRelocation`.
//! 3. **MOVW/MOVT.** Only Armv7-M objects contain them (`-mcpu=cortex-m4`). Gopher2600
//!    supports them but ignores the in-place immediate; the hardware does not support them at
//!    all, so no hardware title contains them \[4 memory.go:660-731; 6 elfLib.c:213-302]
//!    (single-source, low). **Contract:** implement them for tier T1 with `A` = the decoded
//!    16-bit immediate and keep them behind the same gate as the T1 instruction set (U-3118).
//! 4. **Everything else** (`THM_JUMP19`, `THM_JUMP11`, `THM_PC8`, `ABS16`, `PREL31` on a loaded
//!    section, GOT or TLS types) is `UnsupportedRelocation(type)`, as on Stella and the hardware
//!    \[2 ElfLinker.cxx:521-523; 6 elfLib.c:297-298].
//! 5. A relocation whose offset plus four exceeds its target section is `RelocationRange`
//!    (Stella checks in 64 bits \[2 ElfLinker.cxx:465-470]).
//!
//! ## 2.4 Initialisation arrays and the entry
//!
//! 1. Each `SHT_PREINIT_ARRAY` and `SHT_INIT_ARRAY` section is a list of 4-byte function
//!    pointers (a size that is not a multiple of 4 is `Truncated`). Their relocations are
//!    ABS32 or TARGET1 only and are applied before they are read \[2 ElfLinker.cxx:329-373,
//!    525-563] (consensus). Entries from several sections are concatenated in
//!    section order.
//! 2. **Entry symbol.** `elf_main`, else `main`. It must be defined in an executable
//!    `SHT_PROGBITS` section \[6 elfLib.c:165-178]; Gopher2600 accepts both names as well; Stella
//!    only `elf_main` \[1 CartELF.cxx:498; 4 memory.go:790-799]. A missing entry is `NoEntry`.
//!    The entry address is the symbol value, which must have bit 0 set (Thumb); a clear bit
//!    is `NoEntry` as well. The program is Thumb code only (Cortex-M has no Arm state).
//! 3. **Order.** At power-on the cartridge runs every pre-init pointer, then every init
//!    pointer, then `elf_main`, each as a call of a `void f(void)` function with the stack of
//!    section 3 and the return sentinel of section 4.1 \[1 CartELF.cxx:557-621]. A zero entry
//!    is skipped (Gopher2600 stops at a zero \[4 memory.go:771-787]; Stella would call 0 and
//!    fault; the hardware calls whatever is there \[6 elfLib.c:304-318]; U-3115). The hardware
//!    runs them while the 6507 is still in the overblank loop before the bus-stuffing set-up
//!    \[6 cartridge_emulation_ELF.c:212-223], Stella after queuing the whole start-up sequence of
//!    section 7. Both are single-source order choices that matter only to programs whose
//!    initialisers call host functions (U-3115); the contract follows Stella.
//!
//! # 3. Address space of the program
//!
//! The Arm sees its own 32-bit space. Where each segment sits is not observable by a correct
//! program (the image is relocated at load time) and the hardware's addresses depend on where
//! the launcher happened to put it \[6 elfLib.c:33-60]. **Contract (the Stella map, single-source,
//! medium):** the cartridge uses these fixed regions; every region has 4 KiB granularity.
//!
//! ```text
//! $0000_1000  $1000  host function stubs, 4-byte slots, executable, read-only (section 4.3)
//! $0000_4000  32 KiB stack, grows down; the argument block lives at its top (section 4.1)
//! $0010_0000  1 MiB  text
//! $0020_0000  512 KiB data and bss
//! $0030_0000  512 KiB rodata
//! $0040_0000  4 KiB  host tables: ColorLookup (NTSC or PAL map for the system type) at +$000,
//!                    ReverseByte at +$200 (the ELF symbols resolve to these addresses)
//! $F000_0000  4 KiB  peripheral window (GPIO symbols resolve here; accesses are unsupported)
//! anything else       unmapped
//! ```
//!
//! \[2 ElfEnvironment.hxx:29-56; 1 CartELF.cxx:535-554]. Hardware: 128 KiB of SRAM, 64 KiB of
//! core-coupled RAM and a 1 MiB flash on the STM32F407, with the ELF either read in place from
//! the load buffer or copied to RAM \[6 STM32F407VGTX_FLASH.ld:65-70, elfLib.c:33-100]
//! (official). Gopher2600 uses a 64 KiB SRAM at `$2000_0000` with the stack top at `$2000_FFDC`
//! and puts the sections at `$1000_0000` upwards \[4 memory.go:226-229, 768-769, architecture.go:
//! 205-235] (single-source). The Stella capacities are generous against both; a stack overflow
//! runs into unmapped memory and faults rather than corrupting data (U-3120).
//!
//! 1. **Alignment and width.** Loads and stores follow the core's rules (core header, "Memory
//!    system"). A word access to a host stub page or a table is an ordinary read.
//! 2. **Read-only regions.** A store into text, rodata, the stub page or the tables is
//!    ignored and counted in the debug record; it does not fault. Stella makes text writable
//!    outside its strict setting and faults in strict mode \[1 CartELF.cxx:535-554]; what the
//!    hardware does was not checked (single-source; U-3120).
//! 3. **Unmapped access.** A load, store or instruction fetch outside every region is a
//!    **program fault** (section 8). Stella logs and continues unless its developer "trap
//!    fatal" setting is on; the hardware raises a bus fault \[1 CartELF.cxx:712-723].
//! 4. **Power-on contents.** Every RAM byte starts at zero and `.data` holds its initial image.
//!    Real RAM is undefined at power-on (hardware seeds its random source from it \[6 vcsLib.c:
//!    18-19, 119]); the contract keeps zero, with the seeded option of ADR-0020 D10 left for the
//!    debug randomiser, which fills data and stack bytes only (U-3120).
//!
//! # 4. Call interface
//!
//! ## 4.1 Calling a function and the argument block
//!
//! Functions follow the Arm procedure call standard: arguments in R0..R3, result in R0, R4..R11
//! preserved, stack 8-byte aligned at calls. The cartridge starts any function (pre-init,
//! init, `elf_main`) by setting `SP` to the value below, `LR` to the **return sentinel** with
//! bit 0 set, and `PC` to the function address, with the Thumb state bit set. R0 is set as
//! listed. R1..R12 keep whatever the previous call left (zero at power-on) and a correct
//! program never reads them before writing \[1 CartELF.cxx:591-621; 4 elf.go:327-334]
//! (consensus).
//!
//! ```text
//! SP at a pre-init or init call : top of the stack region ($0000_C000)
//! SP at the call of elf_main    : top of the stack minus 24; the argument block occupies the
//!                                 24 bytes from SP up to the top (8-byte aligned)
//! R0 at elf_main                : address of the argument block (equal to SP)
//! block word 0  system type     0 NTSC 2600, 1 PAL 2600, 2 PAL60 2600
//! block word 1  clock           Arm clock in Hz (section 6)
//! block word 2  feature flags   0 (section 7 and U-3123)
//! block word 3  reserved        0   (hardware names it "elapsed"; debug use only)
//! block word 4  reserved        0   (hardware names it "threshold"; debug use only)
//! block word 5  padding         0   (keeps SP 8-byte aligned)
//! ```
//!
//! The hardware passes a five-word array whose three first words are the type, the Arm clock
//! and the feature flags and leaves the last two for debug use \[6 vcsLib.h:12-26,
//! cartridge_emulation_ELF.c:155-160] (official). Stella writes three words onto the stack and
//! points R0 at them; Gopher2600 uses a block at `$FFFF_FF00` of five words \[1 CartELF.cxx:601-621;
//! 4 memory_args.go:16-47] (consensus on the first three). The TV standard comes from the
//! display format in force at power-on: `NTSC` is 0, `PAL` and `SECAM` are 1, `PAL60` is 2,
//! any other value is 0 \[1 CartELF.cxx:180-205]. Hardware ids 3 and 4 name 7800 modes and are
//! never produced. The block is read once; a later change of display format does not rewrite
//! it (Gopher2600 refreshes the clock word on a timing change \[4 elf.go:505-520]; U-3123).
//!
//! **Return.** A call ends when the function returns to the sentinel (a branch whose target is
//! the sentinel with bit 0 set: the fetch of that address is the end marker). A pre-init or
//! init function that returns starts the next one. `elf_main` returning is a program fault
//! `ReturnedFromMain`, because the feature flag that allows leaving to a menu is clear.
//! Stella uses the sentinel `$FFFF_DEAD` and raises a fatal error on the return from main;
//! hardware returns into the launcher when the multicart flag is set \[1 CartELF.cxx:640-657,
//! 659-665; 6 cartridge_emulation_ELF.c:223-228] (consensus).
//!
//! ## 4.2 What a host call is
//!
//! Every host function is a 16-bit slot in the stub page. The program reaches it with `BL`,
//! `BLX Rn` or any branch (the loader resolved the symbol to the slot, odd). When the core
//! **fetches** an instruction from a slot, the cartridge performs the call and supplies the
//! encoding of `BX LR` (`$4770`) as the fetched instruction, so the core returns to the caller
//! with ordinary timing \[2 VcsLib.cxx:236-243, VcsLib.hxx:66-72] (single-source; the mechanism is ours to
//! choose and any equivalent is allowed). Arguments are read from R0..R3 at that moment and a
//! result is written to R0. A host call may also answer **blocked**: the fetch does not
//! complete, no state changes and the core is stepped again later at the same `PC` (used by
//! reads, section 4.4, and by the queue back-pressure of section 5.6). A host call costs no
//! Arm cycles of its own beyond the branch into the slot and the `BX LR` (U-3112).
//!
//! ## 4.3 Host symbol table
//!
//! The symbols below are the names ELF images link against. **Tier H** is exported by the
//! hardware firmware \[6 cartridge_emulation_ELF.c:28-97] (official, high). **Tier S** is also
//! exported by Stella \[2 ElfEnvironment.cxx:118-163]. **Tier G** only by Gopher2600
//! \[4 strongarm_definitions.go:19-286]. All Tier H symbols must be linkable (the GPIO pointers resolve but fault when used). Symbols exported only by
//! the emulators are optional extensions (U-3117) and are marked `(ext)`.
//!
//! ```text
//! bus access     ADDR_IDR  DATA_IDR  DATA_ODR  DATA_MODER      pointers to GPIO registers, odd values
//!                                                              in Stella; unsupported here (U-3119)
//! libc           memset  memcpy  randint
//! tables         ReverseByte (H)   ColorLookup (S, G, ext)
//! bus stuffing   vcsLdaForBusStuff2  vcsLdxForBusStuff2  vcsLdyForBusStuff2  vcsWrite3  vcsWrite4
//! instructions   vcsJmp3  vcsNop2  vcsNop2n  vcsWrite5  vcsWrite6  vcsLda2  vcsLdx2  vcsLdy2
//!                vcsSax3  vcsSta3  vcsStx3  vcsSty3  vcsSta4  vcsStx4  vcsSty4
//! overblank      vcsCopyOverblankToRiotRam  vcsStartOverblank  vcsEndOverblank
//! reads          vcsRead6 (H, absent in Stella)  vcsRead4 (H, legacy)
//! stack          vcsTxs2  vcsJsr6  vcsPha3  vcsPhp3  vcsPla4  vcsPlp4  vcsPla4Ex  vcsPlp4Ex
//! other          vcsJmpToRam3  vcsWaitForAddress  injectDmaData
//! storage        vcsInitNvStore  vcsWriteNvChunk  vcsProcessNvStoreEvents  vcsIsNvBusy
//! Gopher2600 only (ext, not implemented): vcsNop3  vcsPokeRomByte  vcsSetNextAddress
//!                SnoopDataBus  __aeabi_memset  __aeabi_memcpy
//! ```
//!
//! ## 4.4 The host functions
//!
//! The 6507 side of each function is a list of bytes and releases in the vocabulary of section
//! 5: `put(b)` queues a **drive** of byte `b` at the next sequential address, `put_at(b, a)` the
//! same at address `a`, `skip(n)` advances the next-address counter, `stuff(b, a)` queues a
//! drive of `b` that matches address `a` without moving the counter, and `release(a[, m])`
//! queues a release matching `address & m == a`. Cycle counts are the 6507's own. All forms
//! agree with the hardware and both emulators \[6 vcsLib.c:83-665; 2 VcsLib.cxx:171-505; 4
//! strongarm_vcslib.go:23-817] unless noted. 6502 opcode values are listed so that the unit
//! tests can state exact byte streams.
//!
//! ```text
//! function                 6507 bytes (opcode, operands)               cycles  then
//! vcsLda2(v)               put($A9) put(v)                             2
//! vcsLdx2(v)               put($A2) put(v)                             2
//! vcsLdy2(v)               put($A0) put(v)                             2
//! vcsLdaForBusStuff2()     put($A9) put(0)   (no argument; X: $A2, Y: $A0)  2   mask 0, note 2
//! vcsSta3(zp)              put($85) put(zp)                            3       release(zp)
//! vcsStx3(zp)              put($86) put(zp)                            3       release(zp)
//! vcsSty3(zp)              put($84) put(zp)                            3       release(zp)
//! vcsSax3(zp)              put($87) put(zp)                            3       release(zp)
//! vcsSta4(ad)              put($8D) put(ad lo) put(ad hi)              4       release(ad)
//! vcsStx4(ad)              put($8E) put(ad lo) put(ad hi)              4       release(ad)
//! vcsSty4(ad)              put($8C) put(ad lo) put(ad hi)              4       release(ad)
//! vcsWrite5(zp, v)         put($A9) put(v) put($85) put(zp)            5       release(zp)
//! vcsWrite6(ad, v)         put($A9) put(v) put($8D) put(lo) put(hi)    6       release(ad)
//! vcsWrite3(zp, v)         put($85) put(zp) stuff(v, zp)               3       none, bus stays driven
//! vcsWrite4(ad, v)         put($8D) put(lo) put(hi) stuff(v, ad)       4       none
//! vcsJmp3()                put($4C) put($00) put($10); next := $1000   3
//! vcsNop2()                put($EA)                                    2
//! vcsNop2n(n)              n = 0: nothing; else put($EA) skip(n - 1)   2n      the drive of $EA persists
//! vcsTxs2()                put($9A)                                    2
//! vcsJsr6(t)               put($20) put(t lo) release(0, $1000)        6       put(t hi) next := t & $1FFF
//! vcsPha3() vcsPhp3()      put($48) / put($08) release(0, $1000)       3
//! vcsPla4() vcsPlp4()      put($68) / put($28) release(0, $1000)       4
//! vcsJmpToRam3(t)          put($4C) put(t lo) put(t hi)                3       release(t)
//! vcsCopyOverblankToRiotRam()   vcsWrite5($80 + i, byte i) for each of the 49 bytes of the overblank routine   5 per byte
//! vcsStartOverblank()      put($4C) put($80) put($00)                  3       release($0080)
//! vcsEndOverblank()        put_at($00, $1FFF)  release($00AC)          -       next := $1000
//!                          (the polling read of $FFFF finds the $00; $00AC is the next fetch)
//! vcsRead6(ad)             put($AD) put(lo) put(hi); block until the 6507's read of ad; put($EA)  6
//! vcsRead4(ad)             as vcsRead6 without the final NOP           4
//! ```
//!
//! 1. **Release timing.** A release matching address `a` takes effect on the cycle whose address
//!    is `a`, **before** that cycle's data is formed: the cartridge no longer drives it. That is
//!    what lets `vcsSta3` leave the write cycle to the 6507's own register \[2
//!    BusTransactionQueue.cxx:192-213; 6 vcsLib.c:94-101] (consensus, high). A release with a
//!    mask matches when `(address & $1FFF & mask)` equals the stored 13-bit address, so
//!    `release(0, $1000)` fires on the first access with A12 low, which is the stack or zero-page
//!    access that follows a push, pull or the stack cycles of `JSR`.
//! 2. **Write stuffing.** `vcsWrite3` and `vcsWrite4` are the only functions that make the
//!    cartridge supply the data of a **write**; they are valid only after A, X and Y were
//!    loaded by the three `ForBusStuff2` functions. The hardware picks `STA`, `STX`, `STY` or
//!    `SAX` per value so the register contents supply the bits the cartridge cannot force.
//!    Stella always queues `STA` with masks of zero; the result on the bus is the stuffed byte
//!    either way when the preconditions hold. **Contract:** follow Stella (opcode `$85`, or
//!    `$8D` for `vcsWrite4`, and masks 0). The value written is the stuffed byte; if a program
//!    ignores the precondition, the written value is the stuffed byte OR-ed with the register
//!    (U-3113).
//! 3. **`vcsNop2n`.** The first `NOP` is queued at the next address; the counter then skips
//!    `n - 1` positions. The 6507 walks forward through `n` consecutive addresses, none of which
//!    matches the queue, so it keeps reading the same driven `$EA` for `2n` cycles. The loop
//!    uses the sequential walk of the 6507 and the persistent drive, and it ends when the next
//!    queued transaction matches. Address arithmetic is modulo `$2000`. A sled that walks past
//!    the window end is the program's error (see U-1496 for the analogue on the Harmony).
//! 4. **`vcsEndOverblank`.** The overblank routine (section 7) polls location `$FFFF`; a read
//!    of it (13-bit `$1FFF`) answers non-zero until this function queued a `$00` for that
//!    address. The release matches the fetch of the branch that follows the polling load, at
//!    RAM `$00AC` (the load itself is at `$00A9`), which ends the cartridge's drive before the
//!    6507 reads further RAM bytes; the next address is `$1000` again and the `JMP` that follows
//!    the branch lands there. Gopher2600 first waits for the 6507 to be in the polling loop by
//!    releasing at `$00A9`; the queue model gets the same effect from time stamps and address
//!    matching \[4 strongarm_vcslib.go:319-337; 6 vcsLib.c:
//!    408-416] (consensus, high).
//! 5. **Reads.** `vcsRead6`/`vcsRead4` queue the three bytes of `LDA abs` and a release at the
//!    target, then **block** the Arm until that read has happened, with an empty queue and the
//!    address matching. Its result in R0 is the byte on the bus at the end of that cycle,
//!    after every device and the cartridge's own drive were combined (Stella reads the byte
//!    in `overdrivePeek`; the hardware samples the pins after the address changes \[2
//!    VcsLib.cxx:429-452; 6 vcsLib.c:363-397]). `vcsRead6` is `vcsRead4` followed by one `NOP`
//!    so the cartridge has two more cycles to react \[6 vcsLib.c:388-397] (official, high).
//!    Stella lacks the symbol; the contract exports both. Release matching of a read
//!    follows the same address rule as every other release.
//! 6. **Stack functions.** `vcsJsr6` queues the opcode and the low target byte, releases for
//!    the two stack pushes, then drives the high byte at the next sequential address and
//!    jumps the counter to the target. The push, pull and `JSR` functions release on A12 low so
//!    the stack bytes come from RIOT RAM (the hardware waits for A12 to A9 all low, which is
//!    page 0 or page 1 only; the first A12-low access of these sequences is the stack access
//!    in every legal program, so the two masks agree). `vcsPla4Ex` and `vcsPlp4Ex` serve kernels that
//!    aim the stack pointer at TIA registers: the hardware queues `PHP` and `PLP` and then drives
//!    only the low six bits, because the TIA drives the top two. Gopher2600 implements them and
//!    Stella stops with a fatal error \[6 vcsLib.c:596-617]. **Contract:** unsupported (`UnsupportedHostFunction`, a program fault) until a
//!    hardware capture exists (U-3121).
//! 7. **`vcsWaitForAddress(a)`** blocks the Arm until a 6507 cycle has address `a` (13-bit),
//!    hardware semantics; Stella stops with a fatal error. **`injectDmaData`** is an empty
//!    function on the hardware, a fatal error in Stella: unsupported \[6 vcsLib.c:619-624, 637-640; 2
//!    VcsLib.cxx:502-509] (U-3121).
//! 8. **Library helpers.** `memset(dst, value, n)` and `memcpy(dst, src, n)` return `dst` in R0,
//!    work in any alignment, and fault on an unmapped range; overlapping `memcpy` is as
//!    undefined as in C \[2 VcsLib.cxx:29-104]. `randint()` returns a non-negative 31-bit
//!    pseudo-random number (the hardware calls C `rand`, seeded from RAM at start-up \[6 vcsLib.c:
//!    18-19, 119, 642-646] (official, high); Stella and Gopher2600 return a full 32-bit word, single-source).
//!    **Contract:** a deterministic generator whose state is saved and whose seed derives from
//!    the session seed (ADR-0020 D10); output range `0..=$7FFF_FFFF` (U-3117).
//! 9. **Storage.** `vcsInitNvStore`, `vcsWriteNvChunk` and `vcsProcessNvStoreEvents` do
//!    nothing (the buffers keep the program's own contents); `vcsIsNvBusy` returns 0. This
//!    is exactly what the hardware does today \[6 vcsLib.c:649-665]. Gopher2600 gives them a
//!    real file \[4 strongarm_support_nv.go:42-160]; not supported (U-3123).
//! 10. **Tables.** `ReverseByte` is the 256-byte table that reverses the bit order of its
//!     index (identical in every source). `ColorLookup` is a 256-byte table indexed by a colour
//!     byte whose high nibble selects a hue row. The result keeps the low nibble and maps the
//!     hue nibble through a fixed 16-entry row map:
//!
//!     ```text
//!     NTSC  hue row 0..15 -> 0 2 2 3 4 5 6 7 8 9 A B C D 2 2
//!     PAL   hue row 0..15 -> 0 2 2 4 6 8 A C D B 9 7 5 3 2 2
//!     ```
//!
//!     Stella and Gopher2600 agree on both tables and on selecting the PAL table for type 1; type 2
//!     (PAL60) differs, Stella choosing PAL and Gopher2600 NTSC. The hardware firmware exports
//!     neither `ColorLookup` nor a name for the tables \[2 ElfEnvironment.cxx:59-114; 4
//!     `strongarm_tables.go`:16-109, `strongarm_definitions.go`:278-286; 6
//!     `cartridge_emulation_ELF.c`:28-97] (consensus on content; single-source that titles use it). The row maps are two hardware facts (a hue permutation), given here as the generating rule
//!     and not as the transcribed 256-byte tables; a unit test builds each table from its row map.
//!     **Contract:** export it as
//!     an extension; PAL60 selects the NTSC row map because the console draws it with NTSC
//!     colour (U-3117).
//!
//! # 5. The bus transaction queue
//!
//! The queue is the whole interface between the Arm and the console. It lives in the cartridge;
//! its state is part of the savestate.
//!
//! 1. **Transaction.** `(address: 13 bits, mask: 16 bits, value: u8, stamp, release: bool)`; only mask bits 0..12
//!    matter. A
//!    `put` and a `stuff` become drives. Addresses are reduced modulo `$2000` when queued.
//!    The queue holds 16,384 entries; a push into a full queue is the program fault
//!    `QueueOverflow` \[2 BusTransactionQueue.cxx:215-229, CartELF.cxx:39].
//! 2. **Coalescing.** A new transaction whose address equals the address of the **last** entry
//!    **replaces** it (address, mask, value, release flag and stamp all come from the new entry;
//!    only the address takes part in the match); the queue does not grow. This models the hardware overwriting its data
//!    register before the 6507 got to the address \[2 BusTransactionQueue.cxx:215-224] (single-source,
//!    medium; U-3114).
//! 3. **The sequential counter.** `put` uses the next-address counter and increments it.
//!    The counter is part of the queue state; `vcsJmp3` sets it to `$1000` and `vcsJsr6` to the
//!    target \[2 BusTransactionQueue.cxx:140-165].
//! 4. **Consuming.** On every 6507 cycle the cartridge looks at the **oldest** entry only. It
//!    consumes it when `(cycle address & $1FFF & entry.mask) == entry.address` and the entry is
//!    due (section 6.2). Consuming a drive sets `driving = true` and `drive_byte = value`;
//!    consuming a release sets `driving = false`. At most one entry is consumed per cycle. A
//!    cycle that matches nothing leaves the drive state as it was \[2 BusTransactionQueue.cxx:
//!    192-213, CartELF.cxx:446-466] (consensus, high).
//! 5. **Effect on the bus.** While `driving`, the cartridge ORs `drive_byte` into the byte of
//!    **every** cycle (reads and writes, at any address) after the consumption of this cycle.
//!    For a read with A12 high, where the cartridge is the only source, the byte is `drive_byte`
//!    when driving and the previous bus value (open bus) when not. For every other cycle the
//!    bitwise OR is Stella's; Gopher2600 replaces the whole byte on writes and reads
//!    \[1 CartELF.cxx:378-390; 4 memory.go:195-198, 216-219] (divergence; U-3113). **Contract:**
//!    OR. The board needs one new hook for it (section 9).
//! 6. **Queue back-pressure.** While the queue holds 10 or more entries the Arm is not run, and
//!    a host call that would add entries answers "blocked" so the program waits instead of
//!    growing the queue \[2 ElfEnvironment.hxx:119, VcsLib.cxx:236-247; 1 CartELF.cxx:624-631]
//!    (single-source, medium). The limit and the capacity of note 1 are deterministic
//!    constants of the schedule and not hardware facts (U-3114).
//!
//! # 6. Time
//!
//! ## 6.1 Clocks and the exact accounting
//!
//! Follow ADR-0020: one colour clock is 45 scheduler ticks, one 6507 cycle is 135 ticks, H is
//! the ticks per second of the console. The Arm clock is `ARM_HZ` cycles per second (an exact
//! integer). Count time in **units** in which one scheduler tick is `ARM_HZ` units and one Arm
//! cycle is H units, so one 6507 cycle is `135 x ARM_HZ` units and there is no rounding for any
//! access or field. Intermediate values need 128-bit integers or relative bookkeeping so that a
//! day of play cannot overflow. The Harmony cartridge uses the same device: see the "Accounting
//! arithmetic" section of the `top_arm::harmony` header and note 2 of `tier1/arm.rs` (the latter is a
//! private module; mirror its scheme, do not import it). Stella truncates the ratio
//! `mips x 10^6 / cpu_hz` to an integer (251 for NTSC at 300 MIPS) and Gopher2600 uses a
//! 32-bit float per cycle \[1 CartELF.cxx:372-376; 4 elf.go:505-520]; both are exact enough
//! for deadlines but neither is acceptable under the ADR.
//!
//! **`ARM_HZ` default 168,000,000**, the clock of the hardware (`SYSCLK` of the STM32F407 as
//! configured) \[6 PlusCart.ioc:215-230] (official, high). Stella's non-developer default is an
//! abstract 300 MIPS (one cycle per instruction, `MIPS_MAX`), its developer setting 50..300,
//! Gopher2600's is 70 MHz inherited from its Harmony model \[1 CartELF.hxx:63-66, CartELF.cxx:
//! 725-731; 4 `arm_preferences.go`:140] (single-source). The cartridge exposes `ARM_HZ` in the
//! argument block. A user option may select the "fast" profile of the core header (unit
//! cycles at 300 MHz); both are deterministic (U-3111, U-3112).
//!
//! ## 6.2 Arm time, due time and waiting
//!
//! Keep `core_time`, the monotonic count of units spent **computing** (the sum over executed
//! instructions of the core's cycle cost times H), and `offset`, a signed unit count, so that
//! `arm_time = core_time + offset`. Let `bus_time` be the strobe time `e` of the current 6507
//! cycle in units.
//!
//! 1. A host call stamps each transaction it queues with the current `core_time`.
//! 2. A transaction is **due** at a cycle when `stamp + offset <= e`. Until then the oldest entry
//!    is not consumable and the cartridge keeps its drive state: the Arm is "late".
//! 3. **Waiting.** On consuming a transaction set `offset := e - stamp`. The Arm's clock now
//!    reads exactly the bus time at that instant; the time it spent waiting is dropped. When a
//!    blocked read completes, set `offset := e - core_time` in the same way.
//! 4. At power-on `offset := 0`. After a change of console timing (a 50 Hz to 60 Hz switch)
//!    keep `arm_time` continuous across the change: a unit is a duration that depends on H, so
//!    multiply `core_time`, `offset` and every queued stamp by `H' / H` (new over old), with the
//!    division remainder carried in the saved state, so each denotes the same duration
//!    \[1 CartELF.cxx:360-370].
//!
//! This is Stella's model with the rounding removed. It matches the hardware's spin loops: the
//! program waits at a host call until the console reaches the awaited address, then runs on from
//! that moment. The deadline is the strobe of the cycle; Stella compares at whole-cycle
//! granularity so its window is up to a cycle wider (U-3114).
//!
//! ## 6.3 When the Arm runs
//!
//! Before it examines a cycle's address, the cartridge runs the core so that every transaction
//! that is due by `e` exists: if the Arm is not blocked, not faulted and the queue holds fewer
//! than 10 entries, run it in slices until `arm_time` has reached `e` plus 6 6507 cycles
//! (stop at once when blocked or the queue reaches 10). Skip the run entirely when `arm_time`
//! is already 3 cycles or more ahead of `e` \[1 CartELF.cxx:624-657] (single-source). The lead
//! constants and the back-pressure limit only choose how far ahead the host computes; the
//! queue, the stamps and the `offset` rule make the observable result independent of any
//! other choice, **provided the constants are fixed**, because a stub call refused by
//! back-pressure is retried later without any time passing on the Arm. Fix them as above so
//! every run is reproducible (ADR-0020 determinism). After a stretch without accesses (a long
//! `WSYNC` hold) the next cycle catches up first.
//!
//! # 7. Power-on and reset
//!
//! The reset sequence below is the Stella sequence \[1 CartELF.cxx:735-782] with the hardware's
//! additions noted. It **assumes the first thing a program sees is a 6507 started from the reset
//! vector**:
//!
//! 1. Relink the image from scratch (section 2) and clear the stack and RAM.
//! 2. Reset the core and the queue; reset the host function state (stuffing masks, wait flags).
//! 3. `put_at($00, $1FFC)` and `put($10)` make the reset vector `$1000` (the two vector bytes are
//!    read at the 13-bit addresses `$1FFC` and `$1FFD`). The counter then continues at `$1000`.
//!    The hardware also writes `$D8` (CLD) at `$1000` and a byte at `$1FEF` before it starts \[6 vcsLib.c:
//!    115-131] (official; U-3115).
//! 4. Queue `vcsCopyOverblankToRiotRam()`, `vcsStartOverblank()`, `vcsEndOverblank()` and
//!    `vcsNop2n(1024)`. These are the console-side start-up: the 6507 copies a small routine into
//!    RIOT RAM at `$80`, runs it for one blanking interval and arrives at `$1000` with a long
//!    sled of NOPs (2,048 cycles, about 27 lines) during which the Arm starts.
//! 5. Run every pre-init and init pointer, then `elf_main` (section 2.4), under the ordinary
//!    stepping rules of sections 5.6 and 6.3. Steps 3 and 4 are queued by the cartridge itself and
//!    bypass the back-pressure limit and the host-call path (they put about 250 entries in the
//!    queue at once; the capacity of 16,384 holds them). The Arm therefore starts to run only when
//!    the 6507 has consumed the queue down to fewer than 10 entries, which happens during the
//!    overblank routine, long before the NOP sled ends. The first pre-init, init or `elf_main`
//!    call is entered at that point with `offset = 0` still in force.
//!
//! **The overblank routine** lives at RIOT RAM `$80`, 49 bytes long, and runs while the program
//! is busy on the Arm. Both emulators and the hardware carry the same byte string, which this
//! header does not reproduce (U-3116). **Contract (behaviour):** the routine (a) sets Y to 0
//! and loads A from RAM `$E0`; (b) loops 63 times, each time starting with a write to `WSYNC`,
//! so each pass is exactly one scan line; (c) in each pass stores A to TIA address `$2D`, a
//! location with no function (so nothing is heard; the vendor comment says the audio path is
//! deliberately disabled until it is finished), then derives the next A from Y: Y selects a
//! byte of the table that starts at RAM `$E0` (Y divided by two) and, for odd Y, its high
//! nibble; it increments Y and compares it; (d) turns `VSYNC` on in the pass where Y becomes
//! `$1D` (a write of 2 to `VSYNC`) and off where it becomes `$20` (a write of 0), giving three
//! lines of sync; (e) leaves the loop when Y reaches `$3F` and then repeatedly loads from
//! `$FFFF` until the value is zero (section 4.4, note 4) before it jumps to `$1000`. Each pass
//! must fit in one line (at most 76 cycles after `WSYNC`). Any routine with these effects
//! and the same cycles per instruction is acceptable; the 6507 is the one executing it, so
//! its timing is the instruction timing of the 6507. The 49 bytes cost 245 cycles to copy.
//! Hardware and references agree on the contents and length \[6 vcsLib.c:28-61; 2
//! ElfEnvironment.cxx:21-57; 4 strongarm_tables.go:77-80] (consensus, high).
//!
//! The first lines of the hardware's launcher also run **bus-stuffing calibration** when the
//! program uses stuffing: about a dozen frames of test patterns find which data lines the cartridge can
//! force low or high and derive the masks of section 4.4 \[6 vcsLib.c:133-282]. Neither emulator
//! runs it; both use ideal stuffing. **Contract:** none (U-3113).
//!
//! # 8. Faults and limits
//!
//! A **program fault** is an event the program cannot recover from: an unmapped access, an
//! undefined or unsupported instruction, an invalid state change (a branch to an even
//! address), a `BKPT` or `SVC` (no handler exists), `ReturnedFromMain`, `QueueOverflow`, an
//! unsupported host function (`UnsupportedHostFunction`) and an unsupported peripheral access
//! (`UnsupportedPeripheral`). On a fault the Arm stops for
//! good, the drive is released, the queue is emptied, and the 6507 continues on open bus. The
//! cartridge records a `Fault` with the program counter, the cause and the register file for
//! the debugger, in the manner of `ArmExit::Fault` of the Harmony cartridge. Stella raises a
//! fatal emulation error that stops the session; Gopher2600 yields to its debugger \[1
//! CartELF.cxx:640-657; 4 elf.go:382-441]. What the hardware does after a fault was not
//! checked (no handler is installed; U-3122, U-3124), so releasing the bus is our choice.
//!
//! **Load errors** are typed values of the cartridge constructor and carry no partial image:
//! `NotElf`, `Truncated`, `NoSymbolTable`, `NoEntry`, `UnsupportedSymbol`, `UnresolvedSymbol(name)`,
//! `UnsupportedRelocation(type)`, `RelocationRange`, `SegmentTooLarge(segment)`.
//!
//! # 9. Integration with the cartridge trait
//!
//! 1. **Type.** One `Elf` value implements [`super::Cartridge`]. It is not a [`super::Mapper`]
//!    (no banks); `banks()` returns none, `ram()` returns an empty slice and `peek` does not
//!    advance anything.
//! 2. **Cycle protocol.** `clock(at, ticks_per_second)` supplies `e`'s timebase and the console's
//!    H before each cycle (the tick rate selects the video standard for section 4.1).
//!    `address(cycle)` runs the Arm per section 6.3, examines the queue per section 5.4 and
//!    completes a blocked read when its conditions hold. `read(address, residue)` returns the
//!    drive byte, or `residue` when not driving. `data(cycle, byte)` records the resolved byte
//!    for a pending read.
//! 3. **New hook.** The trait gets one defaulted method, `fn drive(&self) -> Option<u8>`,
//!    returning `drive_byte` while the cartridge is driving. The board ORs it into **every**
//!    cycle except reads with A12 high (where `read` is used): CPU writes (A12 low or high),
//!    and reads of TIA, RIOT and RAM. This is the only change to the existing contract and it is
//!    additive. The board calls it once per cycle after `address` and before it latches the
//!    resolved byte for the open-bus history. A debugger peek calls neither (ADR-0020: a peek
//!    does not advance bus history).
//! 4. **Savestate.** The block holds: the Arm register file and flags, the cycle counters
//!    (`core_time`, `offset`), stack, data and bss bytes, the queue contents, the
//!    next-address counter, the drive state, the stuffing masks, the pending-read state, the
//!    random generator state, the init-stage index, the fault record and the debug counters.
//!    Text, rodata and tables are rebuilt from the image and never saved. Identity is
//!    append-only per the repository rules (schema lock, `standalone_ids.rs`, a new
//!    epoch only if an existing identity changes).
//! 5. **Debug.** Expose the register file, the stage (pre-init, init, main), the fault record,
//!    the queue length and head, the drive state, the ignored-write counter, and the late
//!    deadline count (the number of cycles at which the head existed but was not due).
//!
//! # 10. Test strategy
//!
//! Everything below uses sources we write. No retail image is needed and none is committed.
//!
//! - **Toolchain.** LLVM 23 is installed on the build machine (`clang`, `llvm-mc`,
//!   `llvm-objdump`, `llvm-readelf`; no GNU `arm-none-eabi` and no `lld`). It builds a
//!   relocatable object directly, confirmed with a test object that contained `R_ARM_THM_CALL`,
//!   `R_ARM_THM_JUMP24`, `R_ARM_ABS32`, `R_ARM_REL32`, `R_ARM_TARGET1` in `.init_array`,
//!   `R_ARM_THM_MOVW_ABS_NC` and `R_ARM_THM_MOVT_ABS`. Commands:
//!   `llvm-mc -triple=thumbv6m-none-eabi -filetype=obj x.s -o x.o` (Tier 0),
//!   `llvm-mc -triple=thumbv7m-none-eabi ...` (Tier 1) and
//!   `clang --target=thumbv6m-none-eabi -mcpu=cortex-m0plus -Os -ffreestanding -fno-exceptions
//!   -fno-unwind-tables -fno-asynchronous-unwind-tables -mlong-calls -c x.c -o x.o` for C.
//!   One object per program covers the tests; a program that needs a partial link of several
//!   objects needs `ld.lld -r`, which is not installed (install `lld` into `~/.local` if a test
//!   needs it). The vendor recipe is `-r -mlong-calls -fno-exceptions -march=armv6-m -lgcc` \[6
//!   ElfTests/region/makefile].
//! - **Layout.** Sources, the built objects and a `SHA256SUMS` of them under
//!   `testroms/a2600/elf/`, as the CORE1 ROMs do, with a `build.sh` that records the exact LLVM
//!   version. Tests read the committed objects, so they need no toolchain. Objects contain no
//!   third-party bytes.
//! - **Loader tests (cartridge crate).** One small object per rule: each relocation type with
//!   a known place and symbol (expected words computed by hand from section 2.3, not by the
//!   implementation), bss alignment, init and pre-init order, entry lookup (`elf_main` and
//!   `main`), a weak undefined symbol, every typed error (a truncated file, no symbol table, an
//!   even entry, a `SHN_COMMON` symbol, an unresolved name, `THM_JUMP19`, an oversized `.bss`, a
//!   relocation off the end of its section), and an `.ARM.exidx` section that must be ignored.
//! - **Host call tests.** A hand-driven 6507 harness (a bus-cycle stepper with a fixed address
//!   script, not a real 6502 core) runs small own-source programs that call each function once
//!   and compares the **drive, release and consumption trace per cycle** with the byte lists of
//!   section 4.4: the queue coalescing rule, release before data, mask 0 matching, `vcsNop2n`
//!   persistence and its `n = 0` case, `vcsJsr6` ordering, the `vcsRead4`/`vcsRead6` blocking
//!   protocol including the cycle count, and the late-Arm case (a program that computes longer
//!   than the 6507 waits, seen as an unconsumed head and an unchanged drive). Each
//!   timing assertion states `bus_time`, `stamp`, `offset` and expected `arm_time` using the exact
//!   units of section 6.1 at both video standards and at two `ARM_HZ` values.
//! - **Integration tests.** A full `System` run of two own-source programs. One is a
//!   TIA-visible kernel written with `vcsWrite5` and `vcsSta3` that draws a known pattern for a
//!   few frames (frame hash against a pattern produced by a ca65 ROM that does the same
//!   writes: a self-reference inside the repository). The other exercises `vcsRead6` of a TIA
//!   collision or input register. Run straight, split at arbitrary cycles and restored from a
//!   savestate; digests must agree (ADR-0020 acceptance form).
//! - **Core tests** are in the `top-cortexm` header. Qualifying a real-world title uses an
//!   `#[ignore]`d media-gated test: fetch one file by SHA-1 from the catalogue only if the
//!   catalogue has an ELF row (none today); never commit it and run no sweeps.
//! - **Not covered here.** Hardware measurements (a capture of the real address and data
//!   lines during a call, a stuffing calibration log, an ELF with direct GPIO) are tracked by
//!   U-3110, U-3113, U-3114 and U-3119 and queued in `HARDWARE-LAB-QUEUE.md` terms.
//!
//! # Implementation notes (#425)
//!
//! Choices the header left open. Each is covered by a test in `elf/tests`.
//!
//! 1. **Board.** The board holds a concrete `Mapper`, so the ELF cartridge is not a separate
//!    `Cartridge` value: `Mapper` carries a `Runtime` and the ARM boards' dispatch (`Family::Elf`)
//!    hands it the cycles. A mapper without an Arm gains no test on its bus path. The one new
//!    trait method, `Cartridge::drive`, defaults to `None`; `Mapper` returns a plain byte field
//!    that stays zero, and `top_core::a2600::transfer` ORs it into writes and into reads of
//!    TIA, RIOT and RAM, never into a read with A12 high.
//! 2. **Savestate.** No new chunk. The state of the cartridge is four `MemBlock`s that exist
//!    only for ELF cartridges (keys 3 state, 4 data and bss, 5 stack, 6 queue). The framework
//!    restores blocks before scalars, so `Mapper::restore` decodes the live state from the state
//!    block; `Runtime::sync` rewrites it after every change. The identity and the bytes of every
//!    other Atari 2600 savestate are unchanged. Text and rodata are never written and stay as linked; the
//!    tables are rebuilt from the tick rate. A restored block that fails its checks stops the Arm with `CorruptState`.
//! 3. **Time.** `core_time`, `offset` and every stamp are `i128` units, saved as 16 bytes. A queue
//!    entry takes 24 bytes, so the ring block is 384 KiB.
//! 4. **Regions.** A loaded segment is mapped for its used length rounded up to 4 KiB; the data
//!    region is at least one page. Instruction fetch is allowed from the stub page, text, data and
//!    rodata. The stub page reads as `BX LR`. `ADDR_IDR`, `DATA_IDR`, `DATA_ODR` and
//!    `DATA_MODER` resolve to four distinct words of the peripheral window.
//! 5. **Entry and symbols.** A symbol in a reserved or an unloaded section is an error only when a
//!    relocation or the entry names it. An unsuitable `elf_main` is `NoEntry`; `main` is used only
//!    when no `elf_main` exists. Pre-init and init pointers are read after relocation; an even
//!    pointer is the fault `InvalidState`.
//! 6. **Queue.** `put_at(b, a)` leaves the counter at `a + 1` (U-3125). A host call that finds ten
//!    or more entries answers "blocked" before it changes anything; the stepping loop already
//!    refuses to run the Arm at ten, so the answer is a guard. The console-side start-up bypasses
//!    the back-pressure and fills the queue directly. A fault empties the queue.
//! 7. **Reads.** `vcsRead4` and `vcsRead6` queue `LDA abs` and a release at the address, then
//!    block. The read completes on the data read of that address with an empty queue, sets
//!    `offset := e - core_time` and unblocks; `vcsRead6` queues its `NOP` when the call resumes.
//! 8. **Late cycles.** The debug counter counts cycles at which the head matched the address but
//!    was not due.
//! 9. **Start-up.** The argument block is written when `elf_main` is first entered, so the video
//!    type and the clock word come from the tick rate of the first cycle (NTSC 0, PAL and SECAM
//!    1; PAL60 is never produced). `ColorLookup` follows the same rate.
//! 10. **Options.** `ElfOptions { fast, tier1 }`. `fast` selects the unit-cycle profile at
//!     300 MHz and is the session option `a2600_elf_fast` (`Config::elf_fast`), read at
//!     power-on, recorded in the identity only when on, and refused under Hardcore, Ranked
//!     and Verify. `tier1` stays on. The core implements T0 and T1 together (cortex-m header,
//!     "Scope and tiers") and U-3110 leaves that choice in place while it asks about the DSP
//!     extension and the FPU, so the session always passes `tier1: true`. It is not a player
//!     switch. Both are applied by `Mapper::with_elf_options` at power-on.
//! 11. **Overblank routine.** The 49 bytes are our own: `testroms/a2600/elf/overblank.s` assembles
//!     to them with ca65. The polling load is at `$A9` and the branch at `$AC`, as section 4.4 note 4
//!     needs; one pass is at most 40 cycles after `WSYNC`.
//! 12. **Random numbers.** `randint` is xorshift64* seeded from the session seed through the power-on
//!     fill, `>> 33`, so it is a 31-bit value.
//!
//! # Known unknowns
//!
//! - U-3110: which instruction set released ELF programs actually use.
//! - U-3111: the Arm clock and the clock the program is told.
//! - U-3112: Arm cycle costs of host calls, helpers and the flash.
//! - U-3113: bus stuffing, the opcode choice and OR against replace.
//! - U-3114: a late Arm, deadlines, run-ahead and queue limits.
//! - U-3115: start-up order of the hardware and of the references.
//! - U-3116: the exact contents of the overblank routine.
//! - U-3117: host symbol coverage, `ColorLookup` and `randint`.
//! - U-3118: relocation coverage, `MOVW` and `MOVT`, the ACE container.
//! - U-3119: direct GPIO and peripheral access.
//! - U-3120: capacities, stack size, power-on contents, read-only stores.
//! - U-3121: stack-register functions, `vcsWaitForAddress`, DMA injection.
//! - U-3122: Cortex-M system behaviour of ELF programs (exceptions, system registers).
//! - U-3123: feature flags, multicart return, non-volatile storage.
//! - U-3124: the lack of a hardware validation corpus for ELF timing.
//! - U-3125: `put_at`, the completion of a blocked read and the queue after a fault.
//!
//! # References
//!
//! 1. Stella team, `src/emucore/CartELF.hxx` and `CartELF.cxx`, commit
//!    `6c074b814c5f02e87dcd4f77f2df0c3c023a4e60` (default branch head on 2026-12-18)
//!    <https://github.com/stella-emu/stella>. Family reference emulator. Earlier headers in this
//!    crate cite the older pin `d3b63f664e7a9ea77f19bd7d568ac2fef88d0137` for the same files.
//! 2. Same commit, `src/emucore/elf/` (`ElfParser`, `ElfLinker`, `ElfEnvironment`,
//!    `BusTransactionQueue`, `VcsLib`, `ElfFile.hxx`).
//! 3. Same commit, `src/emucore/CortexM0.hxx` and `.cxx` (see the `top-cortexm` header).
//! 4. Gopher2600, `hardware/memory/cartridge/elf/` at
//!    `ad4c8d52bc797dff10d2a2c8e95a0de679235fa2` (the repository pin)
//!    <https://github.com/JetSetIlly/Gopher2600>.
//! 5. Same commit, `hardware/memory/cartridge/arm/` (see the `top-cortexm` header).
//! 6. United-Carts-of-Atari firmware, commit `5ddbc8b1b60dd1fc0b581aeb5f9f980df8c26795`
//!    <https://github.com/Al-Nafuur/United-Carts-of-Atari>: `source/STM32firmware/PlusCart/Src/`
//!    `cartridge_emulation_ELF.c`, `elfLib.c`, `vcsLib.c`; `Inc/vcsLib.h`; `PlusCart.ioc`;
//!    `STM32F407VGTX_FLASH.ld`; `source/ElfTests/` (own-source test programs and their
//!    makefiles). Vendor source of the hardware; read for behaviour only.
//! 7. *ELF for the Arm Architecture* (Arm IHI 0044) for relocation numbers and the T1/T4 branch
//!    fields; the System V gABI and TIS ELF 1.2 for the file format. Type numbers 2, 3, 10,
//!    30, 38, 47 and 48 were confirmed against objects built with LLVM and Stella \[2
//!    ElfFile.hxx:102-106]. The manuals were not opened in this session; their section numbers
//!    are recalled.
//! 8. *Armv7-M Architecture Reference Manual* (Arm DDI 0403) and *Armv6-M Architecture Reference
//!    Manual* (Arm DDI 0419), instruction pages A7.7 and A6.7.

#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_possible_wrap,
    clippy::missing_panics_doc,
    clippy::module_name_repetitions,
    reason = "register words, addresses and times are reduced to their stored width on purpose"
)]

mod host;
mod load;
mod queue;
mod run;
#[cfg(test)]
mod tests;

pub use load::{ElfError, Linked, LoadOptions, Segment, header_ok, link};
pub use queue::{CAPACITY, Entry, Overflow, Queue};
pub use run::{ElfDebug, ElfOptions, Fault, FaultCause, Runtime, Stage};
