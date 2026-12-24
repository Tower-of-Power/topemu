<!-- SPDX-License-Identifier: MPL-2.0 -->
# Spec — 3DO / Open firmware boot path

Behaviour specification written under the clean-room policy
([`docs/process/CLEAN-ROOM.md`](../process/CLEAN-ROOM.md)). It covers the path
from power-on to the first instruction of the operating system stored on a 3DO
disc, and the service that the console ROM must keep in memory afterwards. It
contains no pasted source code, no key, no decoded block and no patch offset
from retail firmware.

- System / component: `tdo` / console ROM, for issue `#905`, cut T1 of the
  [design note](../research/tdo-open-firmware.md), epic `#422`
- Status: draft (Stage 1 research complete)
- Future home: when `firmware/tdo-open` exists, this text moves to the header of
  the module that implements it, and this file is removed. No module implements
  the contract today.
- Research provenance: the author read the vendor source and the public
  documentation listed in §1. The author may also write the ROM and core code
  for this contract. The implementer works from this file and the specifications
  on main, may read the sources to learn, and copies nothing from them.
- Read or observed: most values were **read** in a source. Values marked
  **observed** come from the [disc survey](../research/tdo-boot-survey.md) of the
  maintainer's private set: static reading of the boot components, and runs of
  the disc kernels alone in a small ARM interpreter with stub devices. **No
  console ROM was run.**

> **Read this first: the entry form depends on the kernel version.** Kernels
> before version 24 are entered with R6 = `0x100` and the label in R7. Version 24
> needs `0x101` and boot data. A second split matters as much: kernels before
> version 23 are **not relocatable**. The rule is in §5.2 and §4.3. It covers every
> kernel in the survey. Versions outside it are
> [U-3885](../unknowns/U-3885-tdo-kernel-entry-form-by-version.md).

---

## 1. Sources, marks and scope

| Short name | Source |
| --- | --- |
| V | Archived Portfolio source, `trapexit/portfolio_os@bee7b0c8e4287083c73cb5497b658880c9e7af8e`. Paths are relative to `src/` unless they start with `/` |
| T | Public disc documentation, `trapexit/3dt@165693605f3c49af7ad44c05237b875bc7e11c57`, folder `docs/` |

`V dipir/rom.c:1-9` stands for `ref: portfolio_os@bee7b0c8…:src/dipir/rom.c:1-9`.

Confidence marks:

- **official (vendor source)**: read in V. This is the default for a citation
  of V, and is not repeated each time.
- **single-source**: only T says it.
- **V+T**: both say it. T was written with knowledge of V, so this is not
  `consensus`. T adds experience with retail discs.
- **observed**: seen in the survey, on real disc data but not on a console.
- **inferred**: follows from cited facts, with the reasoning given.
- **unknown**: linked to an unknown file.

Two limits apply to every statement from V:

1. V is one snapshot, from the period of kernel version 24 (V
   `/cdboot/rom_tags.s:22`). Which retail ROM and
   which disc kernel was built from which revision is not recorded in it.
2. V does **not** contain the cold-reset code of the console ROM. It contains
   DIPIR (the disc check and loader), the kernel, operator, filesystem and
   folios. What the ROM does before DIPIR is visible only where later code
   relies on it.

All multi-byte fields are big-endian. A *block* is 2,048 bytes.

## 2. Overview

| Step | Actor on a stock console | Actor with the open ROM |
| --- | --- | --- |
| 1. Reset, memory sizing, display, audio output word | ROM | ROM |
| 2. Copy the resident DIPIR part to low DRAM | ROM | ROM |
| 3. Start the drive, find the volume label and the boot record table | Resident DIPIR | Resident part |
| 4. Verify and decode the bootstrap on the disc, call it | Resident DIPIR | **Skipped** |
| 5. Check the disc, load the system components, place them | Disc bootstrap, or a copy of it built into the ROM | Resident part or ROM |
| 6. Enter the kernel | Same | ROM |
| 7. Serve the table at `0x200` and warm DIPIR for the whole session | Resident DIPIR | Resident part |

Step 4 can be skipped. Stock DIPIR itself does so: when its own loader is newer
than the one on the disc, it calls the built-in one and never runs the disc's
code (V `dipir/cdipir.c:1107-1281`). The loader needs nothing that exists only
in the disc bootstrap, except in the class described in §4.4.

## 3. Finding the system on the disc

### 3.1 Volume label

The label is 132 bytes at the start of a block. The
[OperaFS specification](../../crates/top-content/src/disc/operafs.rs) owns its
use as a filesystem. The boot path needs (V `/utils/discdata.h:24-68`,
T `disc-format.md:94-113`; V+T):

| Offset | Size | Field |
| --- | --- | --- |
| `0x00` | 1 | Record type, 1 |
| `0x01` | 5 | Synchronisation bytes, each `0x5A` |
| `0x06` | 1 | Volume structure version, 1 |
| `0x07` | 1 | Volume flags. See §3.4 for the data-disc flag |
| `0x08` | 32 | Comment |
| `0x28` | 32 | Volume identifier. The kernel uses it as the boot volume name |
| `0x48` | 4 | Volume unique identifier |
| `0x4C` | 4 | Volume block size |
| `0x50` | 4 | Volume block count |
| `0x54` | 4 | Root directory unique identifier |
| `0x58` | 4 | Root directory block count |
| `0x5C` | 4 | Root directory block size |
| `0x60` | 4 | Last root directory copy index |
| `0x64` | 32 | Eight root directory block numbers |

Search order (V `dipir/cdipir.c:1285-1349`, `:1416-1420`). *First* is the start of
track 1 in absolute frames, taken from the table of contents:

1. First
2. First + 225
3. First again
4. First + 225 + 32,786

Only a **read error** moves the search to the next position. A readable block
whose type or synchronisation bytes are wrong ends the search and the disc is
rejected. Stock checks only those six bytes. The open ROM should also require
structure version 1 and a block size of 2,048 (inferred: every later step
assumes them).

### 3.2 Boot record table

The table starts at the block after the one that holds the label
(V `dipir/cdipir.c:1427-1435`, T `romtags.md:135-156`; V+T). Records are 32 bytes
(V `includes/rom.h:22-48`):

| Offset | Size | Field |
| --- | --- | --- |
| `0x00` | 1 | Subsystem. `0x0F` for records of a disc. 0 ends the table |
| `0x01` | 1 | Component type, §3.3 |
| `0x02` | 1 | Version |
| `0x03` | 1 | Revision |
| `0x04` | 1 | Flags |
| `0x05` | 1 | Type-specific |
| `0x06` | 2 | Reserved |
| `0x08` | 4 | Offset of the component, in blocks **from the first block of the table** |
| `0x0C` | 4 | Size in bytes, including the 64-byte signature trailer |
| `0x10` | 16 | Four words. Meaning depends on the type, else reserved |

One passage of T gives a record size of 24 bytes, but its own field list adds up
to 32, as in V.

Table rules (V `dipir/cdipir.c:1027-1042`, `:1455-1474`):

- The table, its terminator and a 64-byte signature fit in one block. A table of
  1,952 bytes or more without a terminator is rejected.
- Fewer than two records before the terminator is rejected.
- A lookup returns the **first** record that matches subsystem and type.
- The signature follows the terminator. The open ROM ignores it.

### 3.3 Component types on a disc

V `includes/rom.h`. *Use* is what the open ROM does with it.

| Type | Content | Use |
| --- | --- | --- |
| `0x01`–`0x04` | Lists of blocks to verify: always, sometimes, at random | Ignore. On retail discs, `0x02` holds an absolute block number and a block count, not the common meaning of the two fields (T `romtags.md:70-83`, single-source) |
| `0x05` | Signed digests of the application area | Ignore |
| `0x06`, `0x09`–`0x0B` | Older bootstraps | Ignore |
| `0x07` | Operating system: kernel, operator, filesystem | **Required** |
| `0x08`, `0x0C` | Mastering information, unspecified data | Ignore |
| `0x0D` | Current bootstrap, protected | Ignore. Its presence is not needed by the open ROM |
| `0x0F` | Older form of the helper code | See §4.4 |
| `0x10` | Helper code used by the kernel | **Required** |
| `0x11` | Start of the application area | Ignore |
| `0x12`, `0x13` | Downloadable drivers and device code | Ignore |
| `0x14` | Application splash picture | Optional, §4.5 |
| `0x15`, `0x16` | Depot configuration, device information | Ignore |
| `0x17` | Device permissions, in the first of the four extra words | Read if present, §5.3 |
| `0x18` | Boot overlay | Ignore |

Records with subsystem `0x10` describe parts of a console ROM. They never appear
in this table on a normal disc and are not needed on it.

### 3.4 Disc classes before loading

Stock decisions, in order (V `dipir/cdipir.c:1361-1496`,
`dipir/cdromdipir.c:400-489`, `:529-707`):

| Condition | Stock result | Open ROM |
| --- | --- | --- |
| No disc, or door open | Code 3, no disc | Original "insert disc" screen |
| Disc type byte not 0, first track not 1, or track 1 not a data track | Code 4: disc for a ROM application | Refusal screen, "not a 3DO disc" |
| More than one track | Code 4 | Same |
| Multisession disc | Rejected | Same as stock is sufficient |
| Program area larger than the label's block count + 512 blocks (150 blocks are subtracted from the lead-out address first) | Rejected | Ignore, or warn. Disc images may differ in padding (inferred) |
| No label, or no valid table | Rejected | Error screen naming the step |
| No record `0x07`, or neither `0x10` nor `0x0F` | Rejected | Error screen naming the component |
| Recordable medium or pressing-plant check | Always passes with the drive type of the first target (V `dipir/meidev.c:244-250`) | Do not implement |

*Rejected* on stock means that the disc is ejected and code −1 is returned.

The volume flag that marks a disc as a **data disc** differs between sources: V
uses `0x01` (`/utils/discdata.h:42-47`), T calls that value deprecated and gives
`0x04` (`disc-format.md:80-88`)
([U-3888](../unknowns/U-3888-tdo-data-disc-flag-value.md)). It matters for warm
DIPIR only (§7.4).

## 4. Loading the components

### 4.1 Stored form

System components `0x07` and `0x10` are **plain**: a payload followed by a
64-byte signature trailer, both counted in the record's size (V
`dipir/cdromdipir.c:91-178`). T describes only the bootstrap as encoded
(`encryption.md:174-196`, `signing.md:198-204`; V+T). The loader drops the
trailer and never reports it as valid.

Payload layout (V `dipir/cdromdipir.c:229-263`):

1. An 8-byte component header, skipped. Its content is not used.
2. A list of files. Each has a word *address*, a word *size* in bytes, then the
   image. The next file follows directly.
3. A word 0 in the *address* position ends the list.

The stock loader in V **ignores** the value of a non-zero address and chooses
its own. The open ROM must honour it for a fixed kernel, §4.3. Sizes are multiples of 4, because the copy works in words
(`:216-219`).

Component `0x07` holds exactly three files in this order: kernel, operator,
filesystem. Component `0x10` holds one. The order is needed by §4.3, and V
accepts at most eight files in total (`:201-205`).

### 4.2 File image

Each file starts with a 128-byte AIF header and a 128-byte 3DO header
(V `kernel/includes/aif.h:131-190`).

**The images are stored compressed and unpack themselves** (observed, all
surveyed discs). The first header word is a branch to the image's own unpacker,
which works in place when the file is entered. The loader does not unpack
anything. It follows that the stored file is **smaller** than the sizes in the
header, that code read before entry is not the final code, and that the memory
after the stored file must be free up to the *memory size*. The unpacker does not
write beyond the *memory size* (observed for the kernels).

The loader needs:

| Offset in image | Field |
| --- | --- |
| `0x04` | Relocation word. A branch-with-link: the image relocates itself. A no-operation (`0xE1A00000`): it runs only at its base address |
| `0x14` | Size of the read-only part, unpacked, header included |
| `0x18` | Size of the read-write part |
| `0x20` | Size of the zero-initialised part |
| `0x28` | Base address the image was linked for |
| `0x94` | Version, one byte |
| `0x95` | Revision, one byte |
| `0xA4` | 3DO flags: `0x08` launched, `0x10` keeps running without a disc, `0x20` accepts data discs |
| `0xA8` | Stack size |
| `0xC0` | 32-byte name |

*Memory size* below means the sum of the first three sizes.

**Version and revision.** The 3DO header at `0x80` starts with an item node, and
the two bytes are at `0x14` and `0x15` of that node, so at `0x94` and `0x95` of the
image (V `kernel/includes/nodes.h:80-91`). The offsets are the same for every
surveyed kernel, relocatable or fixed (observed). Among the fixed ones they read
20.20, 20.21 and 21.10. Two older kernels hold 0 in both bytes: read 0.0 as "not
filled in", and as older than 24. The headers are outside the compressed part, so
the bytes are valid in the stored file, before entry (observed). Stock reads the OS version of a disc from there and not from the record,
because the record's version can be missing or 0.0 (V
`dipir/cdipir.c:1120-1145`).

### 4.3 Placement

**Recommended rule: load every file at the address stored in front of it** (§4.1),
for all discs. The stored addresses are consistent on all 622 surveyed discs, and
the kernels ran from them (observed). Only two layouts exist:

| File | Fixed kernel | Relocatable kernel |
| --- | --- | --- |
| Helper code | `0x1E000` | `0x14000` |
| Kernel | `0x10000` | `0x18000` |
| Operator | `0x20000` | `0x28000` |
| Filesystem | `0x28000` | `0x38000` |

Both are free of overlap for the *memory sizes* in the survey, including 10 KiB of
stacks below the kernel. The search described below finds the operator and
filesystem of a relocatable kernel at these addresses (inferred from their sizes).
Still clear the gaps, taking the files in address order, and refuse a disc whose addresses fail the checks of §4.7.

The rest of this section describes the constraints, and what stock does instead.
The kernel's relocation word separates two cases.

**Fixed kernel** (word `0x04` is a no-operation; versions before 23, observed).
The stored addresses are the only possible ones. The kernel's equals its base
address.

The kernel's stacks take up to 10 KiB below `0x10000`. The resident part, its stack,
the label and the boot data must therefore end at or below `0xD800` (observed).
How V would load such a kernel is not shown: it ignores the stored addresses, but
it would run a newer kernel from the ROM instead.

**Relocatable kernel** (word `0x04` is a branch; versions 23 and 24, observed). The
stock loader chooses the addresses as follows.

Stock uses `0xA0000` as a scratch area of up to `0x100000` bytes for the stored
component, then copies each file to its place (V `dipir/dipir.h:44-45`). The open
ROM may use any free area.

The cursor starts at the first byte after the resident part and its stack
(V `dipir/cdromdipir.c:180-262`, `:783-828`):

| File | Rounding before the copy | Extra |
| --- | --- | --- |
| Helper code | None | — |
| Kernel | Up to 1,024 bytes | Then **add the kernel's stack size**, so that the stack area lies directly below the image |
| Operator | Up to one page | — |
| Filesystem | Up to one page | — |

After each file the cursor moves past its *memory size*. A page is the DRAM size
divided by 64: 32 KiB with 2 MiB of DRAM.

Finally, stock fills with zero every byte between the end of one stored file and
the start of the next (`:313-335`). That covers the zero-initialised parts of all
files except the last. The open ROM should clear that one as
well, from the end of the stored file to the end of its *memory size*.

**How a relocatable kernel finds the others** (V `kernel/mem.c:677-715`, `:1150-1205`). It
gets no pointer to them. It rounds up the end of its own image to a page and
compares, page by page, the 32-byte name at `0xC0` with `Operator`, ignoring
case. From the operator it searches for `FileSystem` in the same way. If one is
missing the kernel panics.

One trap: for the operator and filesystem the kernel adds the **stack size** to
the memory size before rounding, and the stock loader does not. If that sum
crosses a page that the memory size alone does not, the search starts after the
filesystem and fails. The open ROM must place the filesystem at the first page at
or after operator start + memory size + stack size. The kernel's forward search
finds it in both cases (inferred from the two routines).

With more than 2 MiB of DRAM the kernel moves the operator and filesystem itself.
The loader must then still place them on 32 KiB or larger pages (V
`kernel/mem.c:677-771`).

Everything from the end of the filesystem to the end of DRAM is cleared and
becomes free memory. Everything below the kernel stays reserved, which protects
the resident part and the helper code. VRAM is **not** cleared, and all of it
becomes free memory, including a frame buffer or display list that the ROM left
there (V `kernel/mem.c:669-771` and following).

### 4.4 Helper code

The kernel calls a small library that always came from the disc, never from the
ROM (V `dipir/cdromdipir.c:783-786`). Its contract, for checks and for fixture
discs (V `kernel/includes/miscfunc.h:14-30`, `kernel/miscfuncs.c:71-93`,
`kernel/main.c:168-181`):

- The kernel calls the first instruction of the image. It must return, in R0, the
  address of a table of 14 function pointers.
- Order: copy memory; fill memory; remove node; insert node from tail; add tail;
  remove tail; add head; remove head; insert node from head; initialise list;
  signed divide; unsigned divide; signed divide by 10; unsigned divide by 10.
- It must be in **writable** RAM for the whole session. The kernel patches a
  known defect in it.

**Old-form class.** Three surveyed discs have only record `0x0F`, whose payload is
not usable. Stock takes the functions out of the disc's kernel image at fixed
positions instead (V `dipir/cdromdipir.c:886-1038`). The positions are not
recorded here, on purpose. All three carry kernel 0.0, which ignores R8 and did
not call the helper code in the survey run (observed). The first thing to try is
therefore to load the kernel, operator and filesystem without any helper code and
pass 0 in R8. Whether such a disc then boots is
[U-3887](../unknowns/U-3887-tdo-old-helper-code-discs.md). For any other kernel the
helper code is required.

### 4.5 Splash picture

Record `0x14` holds a 24-byte picture header and pixels, for a 320 × 240 screen
with 16 bits per pixel (V `dipir/display.c:9-140`). One stock build variant
requires it, others do not (`dipir/cdromdipir.c:706-718`). The open ROM ignores it.

### 4.6 Which kernel runs

Stock compares three versions and runs the newest: the kernel already in memory,
the kernel on the disc, and a kernel in the ROM (V `dipir/cdromdipir.c:619-640`,
`:744-874`). The disc wins only if it is **strictly newer** than the ROM's.

The record `0x07` is mandatory even when the ROM's kernel wins. Therefore every
disc that stock accepts carries a complete kernel, operator and filesystem, and a
ROM without a kernel can start all of them on their own system. This turns the
design note's case C into a compatibility question: the disc's older kernel runs
where stock would have used the ROM's newer one
([U-3886](../unknowns/U-3886-tdo-superseded-disc-kernels.md)).

### 4.7 Structural checks

Stock relies on signatures, so it does few range checks. The open ROM has none to
rely on, and must check before copying (inferred requirements):

- record offset and size inside the volume; size at least 64 + 8 + 4;
- file size at least 256, a multiple of 4, and inside the payload;
- *memory size* not smaller than the stored file size, and below 1 MiB (the files are
  compressed, so the header sizes are normally the larger ones);
- placed files inside DRAM, without overlap with the resident part, the scratch
  area in use, or each other;
- three files in `0x07`. Check the names of §4.3 only for a relocatable kernel:
  the name fields of older images are empty (observed).

## 5. Kernel entry

### 5.1 Processor state

Sources: V `kernel/startup.s:30-283`, `dipir/cdipir.c:669-699`,
`dipir/dipir.s:223-233`, `dipir/cdromdipir.c:824-873`.

| Item | Value at entry |
| --- | --- |
| PC | First byte of the kernel image (the AIF header, whose first words are executable) |
| Mode | Supervisor, 32-bit |
| I and F masks | Both set |
| CLIO interrupt enables | Both words cleared |
| R6 | Boot form, §5.2 |
| R7 | Pointer, §5.2 |
| R8 | Address of the helper code. 0, or 16 MiB and above, selects a fixed address built into the kernel, so always pass the real one |
| R14 | A return address on stock. The kernel does not return |
| R13 | **Must** point to the top of a free stack of at least 1 KiB. The unpacker saves registers there before the kernel sets its own stacks. It used about 820 bytes (observed) |
| Other registers | Not used |
| Word `0x28` | Kernel image address, written before entry |

The kernel puts its stacks directly below its image, 8 KiB in V and up to 10 KiB
in other versions (observed), for FIQ, IRQ,
supervisor, abort and undefined modes, and fills them at once. §4.3 reserves the
space, provided that the header's stack size is large enough. For a smaller
value the open ROM should reserve 10 KiB (inferred).

### 5.2 Boot form

R6 is a mode value, optionally combined with bit 0:

| R6 | Meaning |
| --- | --- |
| `0x100` | Started by the ROM, system from disc |
| `0x400` | Started by the ROM, system from ROM. Not used by the open ROM |
| `0x200` | Development use. Not used |
| anything else | The kernel assumes a debugger, reads vectors the debugger should have set, and ignores R7 and R8. Must be avoided |
| bit 0 set | R7 points to boot data (§5.3) |
| bit 0 clear | R7 points to the volume label. An older form |

The form to use, from running the start of every kernel in the survey (observed):

| Kernel version in the image header | R6 | R7 | Kernel |
| --- | --- | --- | --- |
| 0.0 (empty field), 20.20, 20.21, 21.10 | `0x100` | Label | Fixed |
| 23.10 | `0x100` | Label | Relocatable |
| 24.225, 24.226 | `0x101` | Boot data | Relocatable |

What goes wrong with the other form:

- A kernel before 24 compares R6 with exactly `0x100`. With `0x101` it takes the
  debugger path and does not install all vectors (observed).
- A version 24 kernel accepts `0x100` in its startup code, but then leaves the
  volume name at `rom`, because its main routine reads the label only through the
  boot data (V `kernel/main.c:205-225`; confirmed by a run). The disc then boots as
  if there were no disc.

**Rule.** Version 24 or later: new form. Anything else: old form. Read the version
from the image header (§4.2), because the record of older discs says 0.16. The
fields of the header are outside the compressed part. For a version that is not in
the table the rule is a guess, U-3885: show the version on a diagnostic screen.

R8 is passed in both forms. Versions 0.0 and 21.10 ignore it, which is one more
reason to load the helper code at its stored address.

### 5.3 Boot data

Twelve bytes, word aligned (V `kernel/includes/bootdata.h`):

| Offset | Field |
| --- | --- |
| `0x00` | Structure version, 1 |
| `0x04` | Pointer to the volume label |
| `0x08` | Device permissions. Bit 0 allows audio input. Taken from record `0x17`, or 0 without one |

The label pointer must be non-zero, word aligned and **below the kernel image**.
Otherwise the kernel uses the name `rom` (V `kernel/main.c:216-225`). In the old
form the permissions are not passed.

### 5.4 Memory at entry

| Range | Content | Lifetime |
| --- | --- | --- |
| `0x00`–`0x1F` | Vectors. The kernel installs software interrupt, IRQ, both aborts and undefined, and writes 0 at address 0 | Kernel |
| `0x28` | Kernel image address | Session. DIPIR reads it |
| `0x2C` | Pointer to the ROM's own record table | Session on stock. For the open ROM, a table with only a terminator (inferred) |
| `0x30` | Branch into the ROM that restarts ROM applications. DIPIR jumps there for a disc without a 3DO system | Session |
| `0x38` | Bit 0: PAL display, on boards without the Anvil chip | Session |
| `0x200`–… | Resident part, §6 and §7. V reserves up to `0xC000` | Session |
| After it | Helper code | Session |
| Below the kernel | 8 KiB of stacks | Kernel |
| Kernel, operator, filesystem | §4.3 | Kernel |
| Label and boot data | Anywhere below the kernel | Until the kernel's main routine copied them. Keeping them in the resident part is simplest, because warm DIPIR needs the label too |

Low words: V `dipir/dipir.h:24-38`. Resident range: comment at V
`dipir/dipir.s:16-20`.

### 5.5 What the kernel does first

This order shows when it takes over (V `kernel/startup.s:80-283`,
`kernel/main.c:64-300`): stacks and vectors; call to the helper code; MADAM abort
bits cleared; interrupt system set up; volume name copied; software version
written to the upper byte of the ID registers of MADAM, CLIO and the video
expansion (an abort there is expected and caught); memory sized from `MSYSBits`;
operator and filesystem found; timer slack set; fence enabled in `MCTL`;
operator started. The operator then enumerates the expansion bus and starts the
drivers.

## 6. Services that stay in memory

The disc's kernel calls the ROM's resident part **during the whole session**. The
entry points are a table of words at `0x200`. Each is one ARM branch, except slot
6 (V `dipir/dipir.s:35-50`).

| Slot | Address | Service | When absent |
| --- | --- | --- | --- |
| 0 | `0x200` | DIPIR entry, §7 | — |
| 1 | `0x204` | Check signature (buffer, length). Non-zero: valid | **Must exist.** Called without a check |
| 2 | `0x208` | General signature check | — |
| 3 | `0x20C` | Query system information (tag, buffer, size) | Kernel defaults |
| 4 | `0x210` | Set system information (tag, value, size) | Kernel defaults |
| 5 | `0x214` | Correct a CD sector in software (buffer) | Treated as result 0 |
| 6 | `0x218` | Data: number of slots, 11 | See below |
| 7–9 | `0x21C`–`0x224` | Open, read, close a ROM component | No caller in the kernel, see below |
| 10 | `0x228` | Version of the disc's system, `major << 8 | minor` | Kernel's own version |

**Table size** (V `kernel/drivers.c:198-228`). If one of slots 3 to 6 is zero, the
first zero slot is the size. Otherwise slot 6 holds it. Slots 3 and 4 are also
read directly and count as absent when zero (V `kernel/sysinfo.c`, the two public
query and set routines). So the smallest valid tables are:

- slots 0 to 2 filled and slot 3 zero: every later service falls back;
- or all 11, with slot 6 = 11.

The recommended form is all 11, because a PAL row needs slot 3 and slot 10 gives
a correct answer for free.

**Slot 1** (V `kernel/rsa.c:46-86`, `kernel/task.c:1158`, `:1209`). The kernel calls
it on a 6 KiB stack when it loads a signed program file, and refuses the file if
the answer is 0. The kernel
passes no key, so the key must be in the resident part (inferred). That answers
where the key of the kernel's `RSACheck` comes from. Only the low 8 bits of the result are kept, so return 1.
With the open ROM the service returns "valid" without a check. The disc's own
privileged folios and drivers do not start otherwise. This must be part of the
authentication policy recorded by T3: the user-visible claim is "not
authenticated", although this internal call answers yes.

**Slot 3, form of a reply** (V `kernel/sysinfo.c:23-129`,
`dipir/romsysinfo.c:161-164`, `:208-258`, `:441-515`). Arguments: tag in R0, buffer
address in R1, buffer size in bytes in R2.

- **R0 is the answer.** The kernel hands it to its caller unchanged. There is no
  separate status. What R0 means depends on the tag: a value, a set of bits, or a
  status.
- Two R0 values are not answers: `0xFFFFFFFF` (unknown tag) and `0xFFFFFFFE`
  (unsupported). Both select the kernel's default for that tag.
- **The buffer carries extra data, for some tags only.** Write it only when R1 is
  not zero and R2 is at least the size of the data. Otherwise leave it alone and
  return the same R0.
- For a tag whose R0 is only a status, 0 means success, unless the table says
  otherwise.

| Tag | R0 | Buffer |
| --- | --- | --- |
| `0x10001` field frequency | The frequency: 60 or 50 | Not used |
| `0x10002` platform | 0, success | 4 bytes: manufacturer, chip, version, revision |
| `0x10007` second ROM address | 0, success | One word, the address |
| `0x20004` display support | The bits below | Not used. The graphics folio passes address 0 and size 0 |
| `0x20009` horizontal delay | 1, supported | One word, the value |
| `0x30002` ROM filesystem | 1 supported, **0 not supported** | One word, the address, only when supported |
| `0x40001` audio output | 1, present | One word, the output type |
| `0x40003` DSPP clock | 1, success | One word, the clock in Hz |

So the open ROM answers `0x10001` with R0 = 60, and `0x30002` with R0 = 0, and
writes no buffer for either. A 0 here is a real answer and does not select the
default. The one caller of `0x30002` found in V compares R0 with 1 and otherwise
does not set up the ROM filesystem (V `app/oper/ramdevice.c:132-141`). No caller of
`0x10001` was found in V, and the ROM variants in V answer it "unsupported", so 60
is this project's choice and not stock behaviour (inferred).

Bits of `0x20004` (V `kernel/includes/sysinfo.h:123-129`):

| Standard | Supported | Default | Current |
| --- | --- | --- | --- |
| NTSC | 0 | 8 | 16 |
| PAL | 1 | 9 | 17 |

| Board | R0 |
| --- | --- |
| NTSC only | `0x00010101` |
| PAL only | `0x00020202` |
| Both, running as PAL | `0x00020203` |

The ROM variants in V whose board can do both set both "supported" bits. Which form
a given PAL console's stock ROM returns is not known. The graphics folio tests the
PAL default bit first, so both PAL forms select PAL.

**Slot 3, which tags to answer.** The defaults
describe the first target, with two exceptions worth an own answer:

| Tag | Default | Open ROM, FZ-1 USA |
| --- | --- | --- |
| `0x10001` field frequency | 50 | Answer 60 (inferred: the board is NTSC. V defines the value at `kernel/includes/sysinfo.h:49`) |
| `0x10002` platform | Manufacturer 1, chip 2, version 0.0, success | Default |
| `0x10006`, `0x10007` ROM bank, second ROM address | From the CLIO pin; `0x03000000` | Default. There is no second ROM |
| `0x20004` display support | NTSC supported, default and current: `0x00010101` | Default |
| `0x20009` horizontal delay | Reads the CLIO register | Default. The ROM must have set it, §8.3 |
| `0x30001` drive | `0x00000001`, the MKE type | Default |
| `0x30002` ROM filesystem | Supported, `0x03028000` | **Answer "not supported", 0** (inferred: the open ROM has no filesystem there) |
| `0x40001` audio output | Present, `0xC0050F0F` | Default |
| `0x40002` audio input | Absent | Default |
| `0x40003` DSPP clock | 25,000,000 | Default |

A PAL row must answer `0x20004` with bit 1 (PAL supported), bit 9 (PAL default)
and bit 17 (PAL current). The graphics folio refuses to start when neither
standard is the default (V `graphics/intgraf.c:474-490`).

**Slot 4.** The default handles the ROM bank, starting the watchdog and the
interlace pins. The open ROM may answer `0xFFFFFFFF` to everything.

**Slot 5.** The first target's drive corrects errors itself, so 0 is
sufficient (inferred: V selects software correction only for the Anvil variant, `dipir/GNUmakefile:39-121`).

**Slots 7 to 9** (V `dipir/cdipir.c:887-947`). A ROM without components returns 0
from all three:

| Slot | Arguments | R0 | With no components |
| --- | --- | --- | --- |
| 7 open | Subsystem, component type | A handle, or 0: no such component | 0 |
| 8 read | Handle, offset, length, buffer | Number of bytes copied | 0, and the buffer is left alone |
| 9 close | Handle | No result | Return. R0 is ignored |

No caller was found in the kernel, the operator or the folios of V. The services are
for DIPIR and for the code it loads. The kernel therefore has no
"no such component" test of its own. The 0 is the contract of the service itself.

**Slot 10.** 0 is taken to mean version 1.0 (V `kernel/drivers.c:240-274`). Return
the version from the disc kernel's header, §4.2.

## 7. Warm DIPIR

### 7.1 Request

The expansion-bus part of the system calls DIPIR when a device reports a media
change (V `app/oper/xbusdevice.c:273-317`, `app/oper/softreset.s:15-49`):

1. It selects the device and sees `0x80` in the poll register.
2. It switches off video, cel and DMA users: `VSCTXEN`, `PLAYXEN`, `SLIPXEN` and
   `CLUTXEN` in `MCTL`, and all CLIO DMA (V `app/oper/duckandcover.c:27-49`).
3. It writes the poll value with `0x80` set, which latches the device number.
4. In supervisor mode it saves R2–R12, R14 and SPSR on its stack, and writes
   `0x30` (soft reset, and clear the DIPIR cause) to `CSTATBITS`.
5. After the return it takes the result from **R0**, and repeats while it is 0.

The latches are CLIO notes 12 to 15. This happens at every boot, while the drivers
start, before the application runs.

### 7.2 From the reset to the service

The reset puts the ROM overlay back and starts at address 0. The ROM must keep
`R14_svc` and `SPSR_svc`, touch no RAM of the running system, see from the cause
that this is a DIPIR reset, end the overlay, and jump to `0x200`. Which registers
the ROM's reset code may destroy follows from the caller: it restores R2–R12 and
R14 itself and expects the result in R0, so R0–R12 are safe working registers for
this caller (inferred). Other callers were not all checked, so use as few as
possible. **R13_svc must
be preserved**, because the saved values are found through it.

Ending the overlay needs a store to low memory, and the first such store counts
(board note 1). It must rewrite a word with the value it already has, or go to a
word in the resident part (inferred).

### 7.3 Entry and return

V `dipir/dipir.s:52-117`:

- Entry at `0x200` in supervisor mode with interrupts masked. The return address is
  in R14 and the old status in SPSR.
- DIPIR saves R13, R14, SPSR, the abort-mode R13 and the data-abort vector at
  `0x10`. It installs its own abort handler, which turns a bus error into result 0.
- Its 2 KiB stack is directly after its code. It may use only its resident range,
  §5.4. RAM outside it belongs to the running system, except when a new system is
  loaded.
- It restores all of them and returns with R0 = result and CPSR = the saved status.

Peripherals that stock restores: `SLACK`, the ROM bank pin, and for a non-3DO disc
`MCTL`. It leaves `VSCTXEN` and `CLUTXEN` **on**; the requester restores its own
masks. Timers 14 and 15 are used and belong to DIPIR: the kernel never allocates
them (V `kernel/folio.c:995`).

### 7.4 Results and decisions

| R0 | Meaning |
| --- | --- |
| −1 | Bad disc, ejected |
| 0 | Failed, try again |
| 1 | Good 3DO disc, continue |
| 2 | Data disc |
| 3 | No disc |
| 4 | Disc for a ROM application |
| 5 | Video expansion aborted |
| 6 | Ejected from an external drive |
| 7 | Special disc |

V `dipir/dipir.h:58-70`. Order of decisions (V `dipir/cdipir.c:1612-1740`,
`:1837-2000`):

1. **Both latches zero.** A request of the video expansion card, not a media
   change. Return 1. It is issued only with that card fitted.
2. **Application running.** The flag *launched* is in the header of the kernel at
   `0x28`. If it is set and neither *accepts data discs* nor *runs without a disc*
   is, the console does a **hard reset** (§7.5). So a title with neither flag
   restarts the console on a media change.
3. Wait 300 ms, then handle each latch that has bit `0x4000`. The low 8 bits are
   the device number.
4. Clear the media flag, drain the status FIFO, read the device identity (command
   `0x83`, 12 bytes), start the drive and look at the disc, §3.
5. Device other than the internal drive (unit 0): return 2 for a data disc,
   otherwise eject and return 6.
6. No data-disc flag in the label while *launched* is set: hard reset.
7. Data disc while *launched* is set: return 2.
8. Same system or an older one than the running kernel: **return 1**. This is the
   normal case during boot.
9. Newer system: load it and enter it, §4 and §5. The call never returns.
10. No 3DO system on the disc: jump to `0x30` when no application runs.
11. After an error, reset the device through the poll register for 100 ms, wait
    600 ms, return 0.

For the open ROM, step 8 needs a different test. Stock lets a *different* disc
with the same system version continue, before the application has started. The
open ROM should keep a digest of the label and record table of the booted disc in
its resident part, return 1 for the same disc, and do a hard reset for another
one (inferred; simpler, and no title can observe it before it is launched).

### 7.5 Hard reset

Stock mutes the audio through the `ADBIO` pins, starts the watchdog, resets the
expansion bus, waits at least 100 ms measured in video fields, then lets the
watchdog expire (V `dipir/cdipir.c:704-757`). For the open ROM, muting, resetting
the bus and letting the watchdog expire is sufficient (inferred). CLIO note 17
specifies the watchdog.

## 8. Hardware state

*Must* means that a later part of the disc's system relies on it and does not set
it. *Free* means that the system sets it itself before use.

### 8.1 MADAM

| Item | At kernel entry | Citation |
| --- | --- | --- |
| Memory size, `MSYSBits` | **Must** be final. The kernel sizes memory from it | V `kernel/mem.c` |
| `MCTL` refresh and bus bits | **Must** be valid. No later code sets them. The stock value is not in V: [U-3817](../unknowns/U-3817-tdo-handoff-madam-clio-drive.md) | V `kernel/startup.s`, `kernel/main.c` |
| `MCTL` `FENCEEN` | Free. The kernel sets it | V `kernel/main.c`, `kernel/fence.c` |
| Fence bounds | Free. The kernel loads them for each task | V `kernel/fence.c:57-103` |
| `MCTL` `VSCTXEN`, `CLUTXEN` | Any. The kernel sets both early, §8.3 | V `dipir/cdromdipir.c:581-583`, `:828` |
| `MCTL` `PLAYXEN`, `SLIPXEN` | Off | V `app/oper/duckandcover.c:27-49` |
| `SLTIME` | **Must** be valid. Neither kernel, graphics folio nor operator sets it in full. Stock value unknown, U-3817 | V, search of all three |
| Abort bits | Free. The kernel clears them | V `kernel/main.c:150-155` |

V changes `MCTL` only between video lines 10 and 13. It sets `VSCTXEN` first,
waits a frame and then sets `CLUTXEN`, and clears them in the reverse order
(V `dipir/dipirutils.c:88-144`).

### 8.2 CLIO, expansion bus and drive

| Item | At kernel entry | Citation |
| --- | --- | --- |
| Interrupt enables | Cleared | V `dipir/cdipir.c:669-699` |
| `SLACK` | Free for the kernel, which sets it when it starts its timers. DIPIR sets 336 for its own delays | V `kernel/timer.c:302-324`, `dipir/cdipir.c:1811-1836` |
| Timers 0–13 | Free | V `kernel/folio.c:995`, `kernel/timer.c:290-360` |
| Watchdog | Not running. The kernel starts it only on request or for its own hard reset. On Anvil, DIPIR disables it at entry | V `kernel/sysinfo.c:101-131`, `kernel/exceptions.c:44-75`, `dipir/cdipir.c:1866-1874` |
| Reset cause | Cleared for the bits the ROM handled. The kernel does not read it at start | V `kernel/startup.s`, `kernel/main.c` |
| `ADBIO` ROM bank | Primary ROM, output enabled | V `dipir/cdipir.c:1893-1903` |
| `ADBIO` audio mute | Not muted (inferred: only the hard reset path sets mute, and nothing in the disc's start clears it) | V `dipir/cdipir.c:704-757` |
| Device timing of the bus | Default type. The kernel sets it again | V `dipir/cdipir.c:1803-1807`, `app/oper/xbusdevice.c:1288-1474` |
| DMA enables | All off | V `app/oper/duckandcover.c:27-49` |
| Drive | Spinning, double speed, 2,048-byte blocks, no command in progress, FIFOs empty | V `dipir/meidev.c:277-428` |

The disc's operator selects and enumerates all devices again, and its CD driver
sets up the drive again (V `app/oper/xbusdevice.c:1288-1474`,
`app/oper/CDROMDriver.c:608-760`). So the drive only has to be ready and idle. Its
mode is not a hard requirement (inferred).

### 8.3 Display

| Item | Requirement | Citation |
| --- | --- | --- |
| Display list and frame buffer | **Must**: a valid list in VRAM, and the display list pointer set to it. Stock keeps a 320 × 240 × 16 buffer 256 KiB below the end of VRAM | V `dipir/display.c:49-58` |
| Video gates | The kernel sets `CLUTXEN` and then `VSCTXEN` while it starts its I/O, long before the graphics folio runs. It keeps the other `MCTL` bits and writes no list pointer | V `kernel/fence.c:121-131`, `kernel/vdl.c:148-166`; observed for all surveyed kernels |
| Replacement | The graphics folio builds its own lists, points the hardware to them and then sets `CLUTXEN` and `VSCTXEN` | V `graphics/intgraf.c:618-659` |
| `HDELAY` | **Must** be set. The folio reads the register and keeps the value. Constants in V: `0xC6` NTSC, `0x182` and `0x102` for the two PAL modes | V `graphics/intgraf.c:302-334`, `:540-552` |
| Video encoder | **Must** be set up. Not in V: [U-3818](../unknowns/U-3818-tdo-handoff-video-audio.md) | — |

The ROM therefore cannot avoid the problem by switching video off before entry: the
kernel switches it on again and follows whatever list the pointer names. The ROM
must hand over a list that stays valid until the graphics folio replaces it.

All of VRAM is free memory for the kernel (§4.3), so the list can in principle be
overwritten. The kernel starts its allocation structures at the **bottom** of VRAM
(observed). Put the frame buffer where stock has it, 256 KiB below the end, because
the kernel uses that address for its own messages, and put the list directly
above the buffer. 320 × 240 × 16 leaves about 108 KiB there (inferred). A list whose
last entry points to itself is the simplest one to keep valid.

The comments in V that the system expects video to be off
(`dipir/cdipir.c:679`, `:1964`) sit beside disabled code and match no surveyed
kernel. Both gates on or both off at entry give the same result.

### 8.4 Audio

| Item | Requirement | Citation |
| --- | --- | --- |
| `AUDOUT` | **Must** hold the retail word (CLIO note 16). The folio treats it as set by the ROM | V `kernel/sysinfo.c:23-129`, CLIO note 16 |
| DSPP | Free. Stopped is sufficient. The audio folio stops and resets it, resets the FIFOs, clears its memories, loads its program and starts it | V `audio/audiofolio/dspp_touch.c:74-134` |

## 9. Models and video standard

Differences that V selects when a ROM is built (V `dipir/GNUmakefile:39-121`,
`dipir/romsysinfo.c`, `dipir/cdipir.c:1476-1484`):

| Variant | Difference on the boot path |
| --- | --- |
| PAL with the "reject old" option | A disc whose record `0x07` has **version 0** is rejected like a bad disc |
| UK | Reports PAL only |
| Anvil | Watchdog handling, another drive type, software sector correction, other platform and ROM bank answers, video standard sampled from a board input |
| Cable and PC-card systems | Other boot unit, drive or `HDELAY`. Out of scope |

- The test uses the version in the *record*. That is the field that §4.2 calls
  unreliable, and V takes 0 to mean the first release, without PAL support.
- **No region check exists in V**, for any variant.
- Which retail ROM was built with "reject old" is unknown
  ([U-3819](../unknowns/U-3819-tdo-firmware-disc-acceptance-by-model.md)).
- An open PAL row should start such a disc and may warn, because the check protects
  the picture and not the system (inferred).

## 10. Open items

| Item | File |
| --- | --- |
| Boot form and placement for kernel versions outside the survey | [U-3885](../unknowns/U-3885-tdo-kernel-entry-form-by-version.md) |
| Discs whose own kernel stock replaces with a newer ROM kernel | [U-3886](../unknowns/U-3886-tdo-superseded-disc-kernels.md) |
| Discs with only the old-form helper code | [U-3887](../unknowns/U-3887-tdo-old-helper-code-discs.md) |
| Value of the data-disc flag | [U-3888](../unknowns/U-3888-tdo-data-disc-flag-value.md) |
| Applications that read ROM content | [U-3814](../unknowns/U-3814-tdo-disc-os-rom-dependencies.md) |
| Stock `MCTL` and `SLTIME` values | [U-3817](../unknowns/U-3817-tdo-handoff-madam-clio-drive.md) |
| Stock display list and encoder setup | [U-3818](../unknowns/U-3818-tdo-handoff-video-audio.md) |
| Checks by firmware hash | [U-3819](../unknowns/U-3819-tdo-firmware-disc-acceptance-by-model.md) |

## 11. Go or no-go inputs

Input for T3. This section takes no decision. A disc can match several rows; the
least favourable one applies. Counts are in the [disc survey](../research/tdo-boot-survey.md).

| Class, by what the disc requires from the ROM | Covered by this path | Open point |
| --- | --- | --- |
| 1. Own kernel newer than any ROM kernel, helper code `0x10`, no ROM content | **Yes.** Loader, entry, services and warm DIPIR are specified. The boot form is known for every surveyed kernel | Versions outside the survey, U-3885 |
| 2. Same, but a stock ROM would run its own newer kernel instead | **Loadable.** The disc carries a complete system (§4.6). Behaviour on that system is not proven | U-3886 |
| 3. Only old-form helper code | **Possibly.** The only kernel seen in this class did not call the helper code | U-3887 |
| 4. Kernel from disc, but the application reads files of the ROM filesystem or a module that exists only in ROM | **No.** Not estimated. The boot itself needs no such module: in disc mode the system takes its folios, drivers and tasks from the boot volume (V `app/oper/operator.c:219-263`, `:415-435`) | U-3814 |
| 5. Needs the font in the second ROM | **No.** Not estimated. An original font would be a separate product | U-3814 |
| 6. Needs the ROM's own kernel, because the older one on the disc does not work for it | **No.** Not estimated. It needs an open Portfolio | U-3886 |
| 7. Swaps discs while running, or accepts data discs | **Yes**, by §7.4 | U-3888 |
| 8. Needs the video expansion card | **Not covered.** That card has its own ROM and its own DIPIR step, not specified here | — |
| 9. Audio, photo or other disc without a 3DO system | **No**, refusal screen. Optional player in the design note | — |
| 10. PAL disc on a PAL row | Boot path yes, with the answers of §6. Board setup not specified | U-3818, U-3819 |

Facts that speak for the path:

- All required components are plain and complete on the disc (§4.1, §4.6).
- No key and no part of a retail ROM is needed.
- The resident services are small: with the defaults of the kernel, only the
  DIPIR entry, one signature answer and the version answer do real work.

Facts that speak against it, or must be settled first:

- Older kernels run only at fixed addresses (§4.3), which limits the resident part
  to `0xD800`.
- The kernel's signature question must be answered "valid" for files nobody
  checked. ADR-0026 must allow that explicitly.
- Four stock settings are not in any source read: `MCTL` refresh bits, `SLTIME`,
  the display list and the encoder setup. A working value can be derived from the
  hardware specifications, but equality with stock cannot be claimed.
- Vendor source is one snapshot. Every contract here should be confirmed on a
  stock boot before the code of T5 and T6 is accepted.

Still to record, on a stock boot and by hash only: R6 and R7 at entry, whether the
kernel came from disc or ROM, and reads of the ROM area after entry.
