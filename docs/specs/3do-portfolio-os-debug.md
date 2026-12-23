<!-- SPDX-License-Identifier: MPL-2.0 -->
# Spec — 3DO / Portfolio OS-Aware Debugging (`T-3DO-DBG3`)

Behaviour specification written under the two-stage clean-room pipeline
([`docs/process/CLEAN-ROOM.md`](../process/CLEAN-ROOM.md)): this document
describes the memory layouts, discovery rules, linked-list invariants, SWI
dispatch conventions, and passive safety bounds of the 3DO Portfolio operating
system for debugger inspection (`#898`). It contains no pasted vendor source
code and no transliteration of another implementation. Stage 2 implementation
must work from this specification and its tests without opening vendor source.

- System / component: `tdo` / Portfolio OS debugger inspection (`T-3DO-DBG3`, issue `#898`, epic `#422`)
- Status: draft (Stage 1 research complete)
- Research provenance: Stage 1 consulted the archived Portfolio OS V24/2.5
  vendor source (`trapexit/portfolio_os@bee7b0c8e4287083c73cb5497b658880c9e7af8e`)
  and public Portfolio 2.5 SDK documentation. Per the original vendor source
  rule in [`docs/process/CLEAN-ROOM.md`](../process/CLEAN-ROOM.md), this
  research agent will **not implement** Stage 2.

---

## 1. `KernelBase` Discovery and Version Detection

All Portfolio kernel data structures reside in guest physical DRAM (big-endian
ARM60 byte order) and are rooted at the kernel folio object `KernelBase`.
Passive inspection must locate `KernelBase` without mutating guest RAM, CPU
registers, or hardware state, and must report an explicit non-detected state
during power-on reset, ROM POST, DIPIR execution, or bare-metal homebrew runs.

### 1.1 Preconditions and Reset-Shadow Exclusion

1. **Reset overlay check:** Immediately after hard or soft reset, low addresses
   (`0x0000_0000..=0x02FF_FFFF`) mirror the selected 1 MiB boot ROM until the
   first low-RAM store clears the reset overlay (`crates/top-machine-tdo/src/board.rs`
   note 1). Passive inspection must either verify that the reset shadow is
   inactive or reject any candidate whose pointers resolve into ROM/unwritten
   memory.
2. **Fitted physical RAM bounds:** Determine the fitted DRAM and VRAM extents
   from the live MADAM `MSYSBits` (`0x0330_0004`) decode in
   `crates/top-machine-tdo/src/board.rs` note 1 and `Madam::ram_layout()`
   (matching DIPIR and `FindRamSize` in `mem.c:340-384`), producing
   `dram_size`, `vram_start`, and `vram_size`:
   - Retail baseline (`MSYSBits = 0x29`, Panasonic FZ-1 / FZ-10): 2 MiB DRAM at
     `0x0000_0000..=0x001F_FFFF`, followed contiguously by 1 MiB VRAM at
     `0x0020_0000..=0x002F_FFFF` (`dram_size = 0x0020_0000`,
     `vram_start = 0x0020_0000`, `vram_size = 0x0010_0000`).
   - Expanded configurations (e.g., development stations): DRAM + VRAM are
     contiguous starting at `0x0000_0000` and capped at 16 MiB total
     (`0x0100_0000`), with optional second 1 MiB VRAM bank when
     `vram_size == 2 MiB`.
   - Kernel data structures (`KernelBase`, `List`, `Task`, `Folio`, `MsgPort`,
     `Message`, `IOReq`, `ItemTable`, `MemHdr`, `MemList`) are allocated in
     DRAM. Free memory chunks (`MEMFREENODE`) may reside in DRAM or VRAM.

### 1.2 Passive Discovery Paths

Try the primary and secondary discovery paths in order and cross-validate both
when available: if both pass the validation checklist and return the same
address, report `Both`; if both pass and disagree, report `NotDetected`.

1. **Path A — Low-memory `MAGIC_KERNELADR` (`0x0000_0028`):**
   - During retail CD, ROM-over-CD, and FMV boot, DIPIR writes the load base
     address of the kernel (`Sherry`) AIF image into physical address
     `0x0000_0028` (`MAGIC_KERNELADR` / `SHERRY_ADDR`) before jumping to the
     kernel (`dipir.h:24`, `cdromdipir.c:826,868`, `fmvdipir.c:286`,
     `romsysinfo.c:30`).
   - The kernel binary begins with a 128-byte `AIFHeader` (`+0x00..+0x7F`),
     followed immediately by a 128-byte `_3DOBinHeader` (`+0x80..+0xFF`),
     followed immediately at offset `+0x100` (`256` bytes) by a 32-bit word
     holding the runtime `KernelBase` pointer (`startup.s:54-67`,
     `romsysinfo.c:64-65`).
   - Read `sherry_base = peek_u32(0x0000_0028)`. If `sherry_base` is 4-byte
     aligned and `sherry_base + 0x104 <= dram_size` (and `sherry_base >= 0x400`),
     read `kb_candidate = peek_u32(sherry_base + 0x100)`.
   - Note: `0x0000_0028` is zero or uninitialized before DIPIR hands off to
     Portfolio, and may be absent on direct-launched development kernels or
     earlier ROM-app builds (`U-1082`).

2. **Path B — ARM SWI Vector (`0x0000_0008`) Instruction Decode:**
   - During early kernel startup, `startup.s:229-231` installs an unconditional
     ARM branch `B newswi` at `0x0000_0008` (`ARM_SWIVec`) via
     `InstallArmVector`.
   - Read `swi_vec = peek_u32(0x0000_0008)`.
   - If `(swi_vec & 0xFF00_0000) == 0xEA00_0000` (unconditional `B`):
     - Compute signed 24-bit branch target:
       `target = (0x0000_0008 + 8 + (sext24(swi_vec & 0x00FF_FFFF) << 2)) & 0xFFFF_FFFF`.
   - Else if `(swi_vec & 0xFF7F_F000) == 0xE51F_F000` (`LDR pc, [pc, #±imm12]`,
     used when a debugger stub or SWI-trace hook chains the vector):
     - Compute literal address `lit = 0x0000_0008 + 8 + (swi_vec & 0xFFF)` when
       bit 23 (`U`) is 1, or `lit = 0x0000_0008 + 8 - (swi_vec & 0xFFF)` when
       bit 23 (`U`) is 0, and read `target = peek_u32(lit)`.
   - If `target` is 4-byte aligned and inside DRAM (`0x0000_0400 <= target < dram_size`):
     - Scan up to 32 consecutive ARM words starting at `target` for the
       handler's PC-relative load of `KernelBase` into `r8` (`LDR r8, [pc, #±imm12]`):
       - Encoding match: `(insn & 0xFF7F_F000) == 0xE51F_8000` (pre-indexed
         immediate `LDR` with `Rn = 15`, `Rd = 8`, `L = 1`, `B = 0`, `W = 0`,
         unconditional `cond = 0xE`).
       - Effective literal address: `lit_addr = insn_addr + 8 + imm12` when
         bit 23 (`U`) is 1, or `insn_addr + 8 - imm12` when bit 23 (`U`) is 0
         (in `startup.s:588`, `KernelBase` precedes `newswi`, so `U = 0`).
       - If `lit_addr` is 4-byte aligned and inside DRAM, read
         `kb_candidate = peek_u32(lit_addr)` and run the validation checklist.

3. **Zero-false-positive multi-field validation checklist:**
   A candidate `kb_addr` is accepted **only if every mandatory invariant passes**:
   - **Alignment & span:** `(kb_addr & 0xF) == 0` (16-byte item alignment
     enforced by `InitKB` and `AssignItem`, `folio.c:862-871`, `item.c:139`),
     `kb_addr >= 0x0000_0400`, and `kb_addr + 0x114 <= dram_size`.
   - **Kernel `ItemNode` header:**
     - `n_SubsysType` (`+0x08`) == `1` (`KERNELNODE`)
     - `n_Type` (`+0x09`) == `4` (`FOLIONODE`)
     - `n_Flags` (`+0x0B`) has both `NODE_NAMEVALID` (`0x80`) and
       `NODE_ITEMVALID` (`0x10`) set
     - `n_Size` (`+0x0C`) is in `0x00C0..=0x0400` (exact V24 internal size is
       `0x011C` / 284 bytes)
     - `n_Name` (`+0x10`) points to a valid NUL-terminated ASCII string in
       DRAM (or ROM if `ITEMNODE_CONSTANT_NAME` is set) matching `"kernel"`
       case-insensitively (`folio.c:941`)
     - `n_Item` (`+0x18`) == `1` (Kernel is always Item `#1`, `main.c:305`)
   - **Folio vector counts & negative table bounds:**
     - `f_MaxSwiFunctions` (`+0x29`) >= `20` (V20+ has at least 30 kernel SWIs;
       V24 has 43)
     - `f_MaxUserFunctions` (`+0x2A`) >= `16` (V24 has 79, covering 45 user +
       34 supervisor vectors)
     - `kb_addr >= 4 * (f_MaxUserFunctions + f_MaxSwiFunctions)` (the negative
       function table does not underflow address zero)
   - **Self-consistent `kb_FolioList` (`+0x7C`):**
     - Pointer is 4-byte aligned in DRAM; target `List` header has
       `l.n_SubsysType == 1`, `l.n_Type == 2` (`LISTNODE`), `l_filler` (`+0x18`)
       == `0`, and walking at most 64 nodes from `l_Head` reaches `kb_addr`
       (the kernel folio is normally the first entry, `folio.c:941`).
   - **Self-consistent `kb_ItemTable` (`+0xAC`) and `kb_MaxItem` (`+0xB0`):**
     - `kb_MaxItem` is a multiple of `128` in `128..=4096`.
     - `kb_ItemTable` is 4-byte aligned in DRAM; `block0 = peek_u32(kb_ItemTable)`
       is 4-byte aligned in DRAM.
     - Entry 1 (`block0 + 8`): `ie_ItemAddr == kb_addr` and `ie_ItemInfo == 1`.
   - **Hardware/OS sanity flag:**
     - `kb_CPUFlags` (`+0xB4`) has `KB_SHERRY` (`0x0000_0008`) set
       (`folio.c:886`).

If neither Path A nor Path B yields a candidate passing all mandatory checks,
the inspector reports `NotDetected` (never falls back to brute-force scanning
unvalidated memory, guaranteeing zero false positives during boot, DIPIR, or
non-Portfolio software).

### 1.3 Detected OS Version and Confidence Reporting

Once `KernelBase` is validated, read its version metadata from
`kb.fn.n_Version` (`+0x14`) and `kb.fn.n_Revision` (`+0x15`), copied at boot
from `__my_3DOBinHeader._3DO_Item` (`folio.c:1006-1007`), and classify the
layout confidence:

| `n_Version.n_Revision` (`DiscOs` code) | Portfolio Release | Layout Confidence |
|---|---|---|
| `20.1` .. `20.21` (`0x1401..0x1415`) | Portfolio 1.0 – 1.2.3 (`sherryvers.h:57-61`) | `PreV24Partial` (see `U-1080`) |
| `21.10` (`0x150A`) | Portfolio 1.3 (`sherryvers.h:62`) | `PreV24Partial` (see `U-1080`) |
| `23.10` (`0x170A`) | Portfolio 1.4 (`sherryvers.h:63`) | `PreV24Partial` (see `U-1080`) |
| `24.x` (`0x18xx`) with `kb.fn.n_Size == 0x11C` | Portfolio 2.5 / V24 (`sherryvers.h:79`) | `ExactV24` |
| Other `n_Version` or unexpected `n_Size` | Unknown / custom kernel | `UnknownVersion` (core header + size-gated reads only) |

Also report runtime environment flags from `kb_CPUFlags` (`+0xB4`):
- `0x0000_0800` `KB_ROMOVERCD`: ROM kernel booted over CD
- `0x0000_2000` `KB_ROMAPP`: ROM-resident app kernel (no disc)
- `0x0000_8000` `KB_NODBGR`: retail / no host debugger attached
- `0x0000_0080` `KB_GREEN`, `0x0000_0020` `KB_RED`, `0x0000_0004` `KB_ARM600`,
  `0x0000_1000` `KB_CONTROLPORT`, `0x0010_0000` `KB_SERIALPORT`,
  `0x0100_0000` `KB_REBOOTED`
and hardware revisions `kb_MadamRev` (`+0xF0`) and `kb_ClioRev` (`+0xF1`).

---

## 2. Core Kernel Structures and Linked Lists

### 2.1 Binary ABI Rules

- **Endianness:** Big-endian 32-bit ARM60 (`KB_BIGENDIAN`). Every 32-bit word
  and pointer is read big-endian.
- **Alignment:** Natural scalar alignment (1-byte `uint8`/`int8`, 2-byte
  `uint16`/`int16`, 4-byte `uint32`/`int32`/`Item`/`Err`/pointer). Structs
  have a minimum alignment and size multiple of 4 bytes (`structs.i:106,246`).
- **Item alignment:** Every `ItemNode` allocated through `AllocateSizedNode` or
  registered via `GetItem`/`AssignItem` is aligned to a 16-byte boundary
  (`(addr & 0xF) == 0`, `item.c:139,163`).
- **Version-gating rule:** Offsets below are exact for pinned Portfolio V24/2.5
  (`bee7b0c8e4287083c73cb5497b658880c9e7af8e`). Whenever a structure's header
  contains `n_Size`, the inspector **must not** read any field whose end offset
  exceeds `n_Size` (or the documented V24 size). Fields added in V24 are marked
  explicitly below and tracked in [`U-1080`](../unknowns/U-1080-tdo-portfolio-pre-v24-struct-layouts.md).

### 2.2 `MinNode`, `NamelessNode`, `Node`, `ItemNode`, and `List`

#### `MinNode` — 8 bytes (`0x08`)

Minimal doubly-linked hook embedded inside larger structures (`nodes.h:122-126`).

| Offset | Size | Type | Field | Notes |
|---|---|---|---|---|
| `0x00` | 4 | `MinNode*` | `n_Next` | Next link, or `&list + 0x18` at tail |
| `0x04` | 4 | `MinNode*` | `n_Prev` | Previous link, or `&list + 0x14` at head |

#### `NamelessNode` — 16 bytes (`0x10`)

Compact typed node without a name pointer; also used directly as the in-place
free-chunk header (`MEMFREENODE`) in memory free lists (`nodes.h:64-73`,
`allocmem.c:38,200-232`).

| Offset | Size | Type | Field | Notes |
|---|---|---|---|---|
| `0x00` | 4 | `NamelessNode*` | `n_Next` | Forward link |
| `0x04` | 4 | `NamelessNode*` | `n_Prev` | Backward link |
| `0x08` | 1 | `uint8` | `n_SubsysType` | Owning folio subsystem ID (`NST_*`) |
| `0x09` | 1 | `uint8` | `n_Type` | Node type within subsystem |
| `0x0A` | 1 | `uint8` | `n_Priority` | Descending queue priority (`0..=255`, higher first) |
| `0x0B` | 1 | `uint8` | `n_Flags` | Upper nibble system (`0x80` NAMEVALID, `0x40` RSRV1, `0x20` SIZELOCKED, `0x10` ITEMVALID); lower nibble type-specific |
| `0x0C` | 4 | `int32` | `n_Size` | Total byte size of node (or free chunk) |

#### `Node` — 20 bytes (`0x14`)

Standard named kernel node (`nodes.h:51-61`).

| Offset | Size | Type | Field | Notes |
|---|---|---|---|---|
| `0x00` | 16 | `NamelessNode` | `n_Next..n_Size` | Same layout as `NamelessNode` |
| `0x10` | 4 | `char*` | `n_Name` | Pointer to NUL-terminated string, or `0`; meaningful when `n_Flags & 0x80` (`NODE_NAMEVALID`) |

#### `ItemNode` — 36 bytes (`0x24`)

Header for every kernel-tracked `Item` (`nodes.h:75-92`).

| Offset | Size | Type | Field | Notes |
|---|---|---|---|---|
| `0x00` | 20 | `Node` | `n_Next..n_Name` | Standard `Node` prefix (`n_Flags & 0x10` `NODE_ITEMVALID` set) |
| `0x14` | 1 | `uint8` | `n_Version` | Item major version |
| `0x15` | 1 | `uint8` | `n_Revision` | Item minor revision |
| `0x16` | 1 | `uint8` | `n_FolioFlags` | Folio debug flags (`0x01` `FF_DEBUG1`, `0x02` `FF_DEBUG2`) |
| `0x17` | 1 | `uint8` | `n_ItemFlags` | `0x80` `ITEMNODE_NOTREADY`, `0x40` `ITEMNODE_CONSTANT_NAME`, `0x20` `ITEMNODE_PRIVILEGED` (V24), `0x10` `ITEMNODE_UNIQUE_NAME` |
| `0x18` | 4 | `Item` (`int32`) | `n_Item` | Encoded item number matching `ItemEntry.ie_ItemInfo` |
| `0x1C` | 4 | `Item` (`int32`) | `n_Owner` | Owning `Task` item number (or `0` for system-owned) |
| `0x20` | 4 | `void*` | `n_ReservedP` | Reserved pointer |

#### `List` — 32 bytes (`0x20`)

Amiga/Exec-style overlapping 3-pointer doubly-linked list anchor (`list.h:26-49`,
`list.i:16-28`).

| Offset | Size | Type | Field | Notes |
|---|---|---|---|---|
| `0x00` | 20 | `Node` | `l` | `n_SubsysType=1`, `n_Type=2` (`LISTNODE`), `n_Size=0x20` |
| `0x14` | 4 | `Link*` | `l_Head` (`head.links.flink`) | Pointer to first node, or `list_addr + 0x18` if empty |
| `0x18` | 4 | `Link*` | `l_Middle` (`l_filler`) | Always `0`; serves as forward-walk sentinel (`head.links.blink` / `tail.links.flink`) |
| `0x1C` | 4 | `Link*` | `l_Tail` (`tail.links.blink`) | Pointer to last node, or `list_addr + 0x14` if empty |

**Traversal contract (`list.h:52-91`):**
- Forward sentinel: `fwd_sentinel = list_addr + 0x18`.
- Backward sentinel: `bwd_sentinel = list_addr + 0x14`.
- A valid `List` always has `peek_u32(list_addr + 0x18) == 0`.
- Empty test: `l_Head == fwd_sentinel` (and `l_Tail == bwd_sentinel`).
- Forward step: start at `cur = l_Head`; while `cur != fwd_sentinel`, yield
  `cur` and advance `cur = peek_u32(cur + 0x00)` (`n_Next`). Before yielding,
  verify `cur` is 4-byte aligned, in valid RAM, not previously visited, and
  (optionally, as a consistency warning) `peek_u32(cur + 0x04) == prev`.
- Embedded-hook lists: when a list links an embedded `MinNode` at byte offset
  `E` inside an outer struct, recover the outer struct address as `cur - E`:
  - `KernelBase->kb_Tasks` links `Task::t_TasksLinkNode` (`E = 0xD4`, `task.h:189`).
  - `Device::dev_IOReqs` links `IOReq::io_Link` (`E = 0x24`, `io.h:112`).

### 2.3 `ItemEntry` and Two-Level `ItemTable`

Portfolio represents every kernel and folio resource by a 32-bit signed `Item`
handle (`item.h:79-88`, `item.c:49-299`).

#### `Item` Bitfield Encoding

| Bits | Mask | Meaning |
|---|---|---|
| `31` | `0x8000_0000` | Sign bit: `1` indicates an error code (`Err`) or `ITEM_NOT_AN_ITEM`, never a valid item |
| `30:16` | `0x7FFF_0000` (`ITEM_GEN_MASK`) | 15-bit generation counter; incremented by `+0x10000` each time the slot is freed (`item.c:289`) |
| `15:12` | `0x0000_F000` (`ITEM_FLGS_MASK`) | Internal flags (`0x4000` = `ITEM_WAS_OPENED` in per-task `t_ResourceTable`, `task.h:142`) |
| `11:0` | `0x0000_0FFF` (`ITEM_INDX_MASK`) | 12-bit slot index (`0..=4095`); indices `0..=15` (`MIN_ITEM = 16`) are reserved for fixed system folios (`item.c:49-53`) |

#### `ItemEntry` — 8 bytes (`0x08`)

| Offset | Size | Type | Field | Notes |
|---|---|---|---|---|
| `0x00` | 4 | `void*` | `ie_ItemAddr` | 16-byte-aligned pointer to `ItemNode`, or `0` if slot is free |
| `0x04` | 4 | `uint32` | `ie_ItemInfo` | Live slot: full `Item` ID matching `((ItemNode*)ie_ItemAddr)->n_Item`. Free slot: upper generation bits `0x7FFF_0000` + next free-slot index in `0x0000_0FFF` (`0` = end of free list) |

#### Two-Level Lookup Algorithm

- `KernelBase->kb_ItemTable` (`+0xAC`) points to `ItemEntry *ItemPtrTable[32]`
  (`MAX_BLOCKS = 32`, `ITEMS_PER_BLOCK = 128`, `MAX_ITEMS = 4096`).
- `KernelBase->kb_MaxItem` (`+0xB0`) holds the number of currently allocated
  slots (`128 * active_blocks`, `<= 4096`).
- Lookup for `item >= 0`:
  1. `index = item & 0x0FFF`. Reject if `index >= kb_MaxItem`.
  2. `block = index >> 7` (`0..31`), `slot = index & 0x7F` (`0..127`).
  3. `block_ptr = peek_u32(kb_ItemTable + block * 4)`. Reject if `0`, unaligned,
     or outside DRAM.
  4. `ie_addr = peek_u32(block_ptr + slot * 8)`, `ie_info = peek_u32(block_ptr + slot * 8 + 4)`.
  5. Entry is live if `ie_addr != 0`, `(ie_addr & 0xF) == 0`, `ie_addr` is in
     DRAM, and `peek_u32(ie_addr + 0x18) == item` (for full enumeration across
     all slots `0..kb_MaxItem`, check `ie_addr != 0` and
     `peek_u32(ie_addr + 0x18) == ie_info`).

### 2.4 `Folio` and `KernelBase`

#### `Folio` — 112 bytes (`0x70`)

Every folio is an `ItemNode` (`n_SubsysType = 1`, `n_Type = 4` `FOLIONODE`)
whose function vector table extends in the **negative** address direction
immediately preceding the `Folio` structure (`folio.h:50-115`, `folio.c:445-524`).

| Offset | Size | Type | Field | Notes |
|---|---|---|---|---|
| `0x00` | 36 | `ItemNode` | `fn` | `n_SubsysType=1`, `n_Type=4`, `n_Name` = folio name, `n_Version`/`n_Revision` |
| `0x24` | 4 | `int32` | `f_OpenCount` | Active open reference count |
| `0x28` | 1 | `uint8` | `f_TaskDataIndex` | Slot index into `Task::t_FolioData` if folio uses per-task data |
| `0x29` | 1 | `uint8` | `f_MaxSwiFunctions` | Number of SWI handlers (`0..=255`) |
| `0x2A` | 1 | `uint8` | `f_MaxUserFunctions` | Number of user (and for Kernel, user + supervisor) negative-indexed function vectors |
| `0x2B` | 1 | `uint8` | `f_MaxNodeType` | Highest node type number + 1 in `f_NodeDB` |
| `0x2C` | 4 | `NodeData*` | `f_NodeDB` | Array of `{ uint8 size; uint8 flags; }` pairs |
| `0x30` | 4 | `func*` | `f_OpenFolio` | Open callback |
| `0x34` | 4 | `func*` | `f_CloseFolio` | Close callback |
| `0x38` | 4 | `func*` | `f_DeleteFolio` | Delete callback |
| `0x3C` | 4 | `ItemRoutines*` | `f_ItemRoutines` | 8-pointer item dispatch table (`ir_Find`..`ir_Load`) |
| `0x40` | 4 | `func*` | `f_FolioCreateTask` | Task-create hook |
| `0x44` | 4 | `func*` | `f_FolioDeleteTask` | Task-delete hook |
| `0x48` | 4 | `func*` | `f_FolioRestoreTask` | Context-restore hook |
| `0x4C` | 4 | `func*` | `f_FolioSaveTask` | Context-save hook |
| `0x50` | 4 | `uint32*` | `f_DebugTable` | Optional per-function debug bitmask (`MASTERDEBUG`) |
| `0x54` | 4 | `void*` | `f_DemandLoad` | Demand-loader context (added in V24 from reserved slots; `0x00` in earlier builds) |
| `0x58` | 24 | `int32[6]` | `reserved2[6]` | Reserved expansion slots (total `0x2C..0x6F` = 17 words in `EXTERNAL_RELEASE`) |

**Negative function vector table (`folio.h:109-114`, `startup.s:633-637`):**
- User vector `-k` (`1 <= k <= f_MaxUserFunctions`):
  `addr = folio_addr - 4 * k`.
  - For the Kernel folio (`f_MaxUserFunctions = 79` in V24), slots `-1..-45`
    are user-mode `KBV_*` routines (`KBV_REMHEAD = -1` .. `KBV_NEXTTAGARG = -45`),
    and slots `-46..-79` are supervisor-mode routines (`superinternalPutMsg` at
    `-46` through `internalDoIO` at `-79`, `folio.c:656-756`).
- SWI vector `s` (`0 <= s < f_MaxSwiFunctions`):
  `addr = folio_addr - 4 * (f_MaxUserFunctions + 1 + s)`.
- Total vector allocation: `nnvecs = (f_MaxUserFunctions + f_MaxSwiFunctions + 3) & ~3`,
  placed immediately below `folio_addr` so `folio_addr` remains 16-byte aligned.

#### `KernelBase` — 284 bytes (`0x11C`) internal V24 (`0x118` public)

Defined in `kernel.h:24-106` and `kernel.i:16-86`.

| Offset | Size | Type | Field | Notes |
|---|---|---|---|---|
| `0x00` | 112 | `Folio` | `kb` | Kernel folio header (`fn.n_Item == 1`, `fn.n_Name == "kernel"`) |
| `0x70` | 4 | `List*` | `kb_RomTags` | ROM tag list |
| `0x74` | 4 | `List*` | `kb_MemFreeLists` | System/supervisor `List` of `MemList` pools |
| `0x78` | 4 | `List*` | `kb_MemHdrList` | System `List` of `MemHdr` descriptors (DRAM, VRAM1, optional VRAM2) |
| `0x7C` | 4 | `List*` | `kb_FolioList` | Master `List` of all loaded `Folio` items |
| `0x80` | 4 | `List*` | `kb_Drivers` | Loaded `Driver` items |
| `0x84` | 4 | `List*` | `kb_Devices` | Loaded `Device` items |
| `0x88` | 4 | `List*` | `kb_TaskWaitQ` | Blocked `Task` items (linked via `Task::t`) |
| `0x8C` | 4 | `List*` | `kb_TaskReadyQ` | Priority-ordered ready `Task` items (linked via `Task::t`) |
| `0x90` | 4 | `List*` | `kb_MsgPorts` | Public/global `MsgPort` items |
| `0x94` | 4 | `List*` | `kb_Semaphores` | Global `Semaphore` items |
| `0x98` | 4 | `Task*` | `kb_CurrentTask` | Currently executing `Task`, or `0` during suicide/boot transition |
| `0x9C` | 4 | `Node**` | `kb_InterruptHandlers` | Array of `kb_MaxInterrupts` FIRQ handler list/node pointers |
| `0xA0` | 4 | `uint32` | `kb_TimerBits` | Bitmask of available CLIO timers (initially `0x3FFF`) |
| `0xA4` | 4 | `uint32` | `kb_ElapsedQuanta` | Timer ticks elapsed in current task quantum |
| `0xA8` | 4 | `uint32*` | `kb_VRAMHack` | Private (`screenstart`) |
| `0xAC` | 4 | `ItemEntry**` | `kb_ItemTable` | Two-level item pointer table (`ItemPtrTable[32]`) |
| `0xB0` | 4 | `int32` | `kb_MaxItem` | Allocated item-table capacity (`128..=4096`) |
| `0xB4` | 4 | `uint32` | `kb_CPUFlags` | System/silicon/boot environment flags (see §1.3) |
| `0xB8` | 1 | `uint8` | `kb_MaxInterrupts` | Interrupt table count (`INT_MAX = 46` in V24) |
| `0xB9` | 1 | `uint8` | `kb_Forbid` | Task-switch lockout counter |
| `0xBA` | 1 | `uint8` | `kb_FolioTableSize` | Folio table size |
| `0xBB` | 1 | `uint8` | `kb_PleaseReschedule` | Nonzero when reschedule pending on SWI/FIRQ return |
| `0xBC` | 4 | `uint32*` | `kb_MacPkt` | Host debugger packet pointer |
| `0xC0` | 4 | `uint32` | `kb_Flags` | Kernel misc flags (`0x01` `KB_TASK_DBG`) |
| `0xC4` | 4 | `uint32` | `kb_Reserved` | Reserved |
| `0xC8` | 4 | `uint32` | `kb_numticks` | Timebase conversion shift/numerator |
| `0xCC` | 4 | `uint32` | `kb_denomticks` | Timebase conversion denominator (`128000`) |
| `0xD0` | 4 | `uint32` | `kb_Obsolete` | Obsolete `MSYSBits` shadow |
| `0xD4` | 1 | `uint8` | `kb_FolioTaskDataCnt` | Active per-task folio data slots |
| `0xD5` | 1 | `uint8` | `kb_FolioTaskDataSize` | Allocated per-task folio data table size |
| `0xD6` | 1 | `uint8` | `kb_DRAMSetSize` | DRAM bitmap words |
| `0xD7` | 1 | `uint8` | `kb_VRAMSetSize` | VRAM bitmap words |
| `0xD8` | 4 | `Folio**` | `kb_DataFolios` | Array of folios owning per-task data slots |
| `0xDC` | 4 | `jmp_buf*` | `kb_CatchDataAborts` | Active supervisor Data Abort `setjmp` guard |
| `0xE0` | 4 | `uint32` | `kb_QuietAborts` | Suppressed abort-cause mask |
| `0xE4` | 4 | `uint32*` | `kb_RamDiskAddr` | Optional RAM disk base address |
| `0xE8` | 4 | `int32` | `kb_RamDiskSize` | Optional RAM disk byte size |
| `0xEC` | 4 | `List*` | `kb_ExtendedErrors` | Registered `ErrorText` node list |
| `0xF0` | 1 | `uint8` | `kb_MadamRev` | MADAM revision (`0` Red, `1` Green+) |
| `0xF1` | 1 | `uint8` | `kb_ClioRev` | CLIO revision (`0` Red, `1` Green+) |
| `0xF2` | 2 | `uint8[2]` | `kb_Resbyte0..1` | Reserved padding bytes |
| `0xF4` | 4 | `Item` | `kb_DevSemaphore` | Device-list semaphore item |
| `0xF8` | 4 | `List*` | `kb_SystemStackList` | System stack list |
| `0xFC` | 4 | `uint32` | `kb_NumTaskSwitches` | Total task switches (incremented in `DEVELOPMENT` builds, `task.c:1463`) |
| `0x100` | 4 | `uint32*` | `kb_VRAM0` | Kernel-reserved VRAM bank 0 pointer |
| `0x104` | 4 | `uint32` | `kb_VRAM0Size` | Kernel-reserved VRAM bank 0 size |
| `0x108` | 4 | `uint32*` | `kb_VRAM1` | Kernel-reserved VRAM bank 1 pointer |
| `0x10C` | 4 | `uint32` | `kb_VRAM1Size` | Kernel-reserved VRAM bank 1 size |
| `0x110` | 4 | `char*` | `kb_BootVolumeName` | Pointer to 32-byte boot volume name (`"rom"` or disc label volume ID) |
| `0x114` | 4 | `List*` | `kb_Tasks` | Master `List` of all tasks via `Task::t_TasksLinkNode` (gate on `n_Size >= 0x118`) |
| `0x118` | 4 | `uint32` | `kb_MemEnd` | Physical RAM end address (`mem.c:809`; gate on `n_Size >= 0x11C`, absent in `EXTERNAL_RELEASE`) |

### 2.5 `Task` — 232 bytes (`0xE8`) internal V24 (`0xDC` public)

Defined in `task.h:64-137` and `task.i:34-88`.

| Offset | Size | Type | Field | Notes |
|---|---|---|---|---|
| `0x00` | 36 | `ItemNode` | `t` | `n_SubsysType=1`, `n_Type=5` (`TASKNODE`); `n_Priority` (`10..=199` user, `1..=254` privileged); `n_Flags` low nibble: `0x01` `TASK_READY`, `0x02` `TASK_WAITING`, `0x04` `TASK_RUNNING`, `0x08` `TASK_SUPER` |
| `0x24` | 4 | `Task*` | `t_ThreadTask` | `0` = top-level task (process); non-zero = thread pointing to its owning parent `Task` (`task.c:766-782`) |
| `0x28` | 4 | `Item*` | `t_ResourceTable` | Array of `t_ResourceCnt` owned/opened `Item` handles (`ITEM_WAS_OPENED = 0x4000` marks opened items) |
| `0x2C` | 4 | `int32` | `t_ResourceCnt` | Capacity of `t_ResourceTable` |
| `0x30` | 4 | `uint32` | `t_WaitBits` | Signal mask currently awaited by `WaitSignal` |
| `0x34` | 4 | `uint32` | `t_SigBits` | Pending received signal bits |
| `0x38` | 4 | `uint32` | `t_AllocatedSigs` | Allocated signal bits (`0x0000_00FF` preallocated system signals: `0x01` `SIGF_MEMGONE`, `0x02` `SIGF_MEMLOW`, `0x04` `SIGF_ABORT`, `0x08` `SIGF_IODONE`, `0x10` `SIGF_DEADTASK`, `0x20` `SIGF_ONESHOT`) |
| `0x3C` | 4 | `uint32*` | `t_StackBase` | Lowest byte address of user stack (16-byte aligned for tasks) |
| `0x40` | 4 | `int32` | `t_StackSize` | User stack size in bytes (stack top is `t_StackBase + t_StackSize`; `r10`/`sl` initialized to `t_StackBase + 0x80`) |
| `0x44` | 52 | `uint32[13]` | `t_regs[0..12]` | Saved `r0..r12` (see register frame rule below) |
| `0x78` | 4 | `uint32*` | `t_sp` | Saved `r13` (`sp`) |
| `0x7C` | 4 | `uint32` | `t_lk` | Saved `r14` (`lr`) |
| `0x80` | 4 | `uint32` | `t_pc` | Saved `r15` (`pc`) |
| `0x84` | 4 | `uint32` | `t_psr` | Saved CPSR/SPSR (`0x10` = user 32-bit mode; low 4 bits non-zero = supervisor mode) |
| `0x88` | 4 | `uint32` | `t_Userpsr` | Saved user `SPSR_svc` when task landed in supervisor mode (`startup.s:1039-1040`) |
| `0x8C` | 4 | `uint32*` | `t_ssp` | Saved supervisor `r13_svc` |
| `0x90` | 4 | `uint32*` | `t_Usersp` | Saved user `r13_usr` when landed in supervisor mode |
| `0x94` | 4 | `uint32` | `t_Userlk` | Saved user `r14_usr` when landed in supervisor mode |
| `0x98` | 4 | `int32` | `t_FreeResourceTableSlot` | Cached free index in `t_ResourceTable` (`-1` if none) |
| `0x9C` | 4 | `int32` | `t_SuperStackSize` | Supervisor stack size in bytes (default `0x800` = 2 KiB, or `0` for `USERONLY`) |
| `0xA0` | 4 | `uint32*` | `t_SuperStackBase` | Lowest byte address of supervisor stack (or `0`) |
| `0xA4` | 4 | `Item` | `t_WaitItem` | Item the task is currently waiting on (if any) |
| `0xA8` | 4 | `List*` | `t_FreeMemoryLists` | Per-process `List` of `MemList` nodes (shared by all threads of the same parent task, `task.c:940`) |
| `0xAC` | 4 | `void**` | `t_FolioData` | Per-task folio data pointer array |
| `0xB0` | 4 | `uint32` | `t_FolioContext` | Bitmask of folios with save/restore hooks active on this task |
| `0xB4` | 8 | `timeval` | `t_ElapsedTime` | `+0xB4`: `int32 tv_sec`, `+0xB8`: `int32 tv_usec` |
| `0xBC` | 4 | `uint32` | `t_MaxTicks` | Quantum duration in timer ticks |
| `0xC0` | 4 | `uint32` | `t_MaxUSecs` | Quantum duration in microseconds (default `15000`) |
| `0xC4` | 4 | `uint32*` | `t_PageTable` | ARM600 page table pointer (unused/`0` on retail ARM60) |
| `0xC8` | 4 | `uint32*` | `t_ssl` | Supervisor stack limit (`t_SuperStackBase + 0x200` bytes = +128 `uint32` words, `task.c:887`) |
| `0xCC` | 4 | `uint32` | `t_NumTaskLaunch` | Launch counter (incremented in `DEVELOPMENT` builds, `task.c:1464`) |
| `0xD0` | 4 | `uint32` | `t_Flags` | `0x01` `TASK_DATADISCOK`, `0x02` `TASK_ALLOCATED_SP`, `0x04` `TASK_EXITING` |
| `0xD4` | 8 | `MinNode` | `t_TasksLinkNode` | Embedded link in `KernelBase->kb_Tasks` (`n_Next` at `+0xD4`, `n_Prev` at `+0xD8`; `Task_Addr` subtracts `0xD4`) |
| `0xDC` | 4 | `Item` | `t_ExitMessage` | V24 internal: optional exit-status message sent to parent (gate on `n_Size >= 0xE0`) |
| `0xE0` | 4 | `uint32` | `t_ExitStatus` | V24 internal: task exit status (gate on `n_Size >= 0xE4`) |
| `0xE4` | 4 | `Task*` | `t_Killer` | V24 internal: killing task pointer (gate on `n_Size >= 0xE8`) |

**Saved register frame semantics (`startup.s:803-808,979-1047`, `task.c:224-236`):**
1. **Current running task (`task_addr == kb_CurrentTask`):** Live architectural
   registers are in the ARM60 CPU (`Arm60State`), not in `Task::t_regs`.
2. **Descheduled task with `(t_psr & 0x0F) == 0` (preempted from user mode):**
   `t_regs[0..12]`, `t_sp` (`r13_usr`), `t_lk` (`r14_usr`), `t_pc`, and `t_psr`
   contain the live user-mode context; `t_ssp` is the supervisor stack pointer.
3. **Descheduled task with `(t_psr & 0x0F) != 0` (blocked inside a SWI via
   `Land()`):** `t_regs[0..12]`, `t_sp`, `t_lk`, `t_pc`, and `t_psr` contain
   the supervisor-mode kernel context, while `t_Usersp`, `t_Userlk`, and
   `t_Userpsr` hold the user-mode `r13_usr`, `r14_usr`, and `SPSR_svc`. When
   `t_SuperStackBase != 0`, the saved user return PC sits at
   `t_SuperStackBase + t_SuperStackSize - 8` (pushed by `newswi` on entry,
   confirmed by `task.c:229-231`).

**Task enumeration strategy:**
- Primary (V24+): Walk `KernelBase->kb_Tasks` (subtracting `0xD4` per node),
  cross-tagging each task's scheduling queue state from `kb_CurrentTask`,
  `kb_TaskReadyQ`, `kb_TaskWaitQ`, and `t.n_Flags`.
- Fallback (pre-V24 or when `kb_Tasks` is absent/invalid): Form the
  deduplicated union `{ kb_CurrentTask } ∪ walk(kb_TaskReadyQ) ∪ walk(kb_TaskWaitQ)`
  (and optionally any `TASKNODE` found in `kb_ItemTable`).

### 2.6 `MsgPort` and `Message` (`Msg`)

#### `MsgPort` — 80 bytes (`0x50`)

Defined in `msgport.h:22-30` and `msgport.i:16-22`. Enumerated via
`KernelBase->kb_MsgPorts` (`+0x90`) or `kb_ItemTable` (`n_SubsysType == 1`,
`n_Type == 10` `MSGPORTNODE`).

| Offset | Size | Type | Field | Notes |
|---|---|---|---|---|
| `0x00` | 36 | `ItemNode` | `mp` | `n_SubsysType=1`, `n_Type=10`, `n_Owner` = owning `Task` item; `n_Flags & 0x01` = `MSGPORT_SIGNAL_ALLOCATED` |
| `0x24` | 4 | `uint32` | `mp_Signal` | Signal bitmask sent to `mp.n_Owner` on `SendMsg` / `ReplyMsg` |
| `0x28` | 32 | `List` | `mp_Msgs` | Priority-ordered queue of waiting `Message` nodes (linked via `Message::msg`) |
| `0x48` | 4 | `void*` | `mp_UserData` | Application-supplied user pointer |
| `0x4C` | 4 | `uint32` | `mp_Reserved` | Kernel reserved |

#### `Message` (`Msg`) — 68 bytes (`0x44`)

Defined in `msgport.h:40-54` and `msgport.i:29-39`. Buffered messages allocate
extra bytes immediately following the 68-byte header (`n_Size >= 0x44`).

| Offset | Size | Type | Field | Notes |
|---|---|---|---|---|
| `0x00` | 36 | `ItemNode` | `msg` | `n_SubsysType=1`, `n_Type=9` (`MESSAGENODE`), `n_Owner` = creator/sender `Task` item; `n_Flags` low nibble: `0x01` `MESSAGE_SENT`, `0x02` `MESSAGE_REPLIED`, `0x04` `MESSAGE_SMALL`, `0x08` `MESSAGE_PASS_BY_VALUE` |
| `0x24` | 4 | `Item` | `msg_ReplyPort` | Reply `MsgPort` item (or `0` if no reply expected) |
| `0x28` | 4 | `uint32` | `msg_Result` | Result value written by `ReplyMsg` |
| `0x2C` | 4 | `void*` | `msg_DataPtr` | Data buffer pointer (standard/buffered), or raw `val1` (`MESSAGE_SMALL`) |
| `0x30` | 4 | `int32` | `msg_DataSize` | Data length in bytes (standard/buffered), or raw `val2` (`MESSAGE_SMALL`) |
| `0x34` | 4 | `Item` | `msg_MsgPort` | When queued (`MESSAGE_SENT` or `MESSAGE_REPLIED`): current `MsgPort` item; when dequeued: holding `Task` item (`ports.c:366-367,406`) |
| `0x38` | 4 | `uint32` | `msg_DataPtrSize` | Allocated buffer capacity for `MESSAGE_PASS_BY_VALUE` |
| `0x3C` | 4 | `Item` | `msg_SigItem` | Designated signal receiver task item |
| `0x40` | 4 | `uint32` | `msg_Waiters` | Number of tasks waiting in `WaitPort` on this message |

### 2.7 `IOBuf`, `IOInfo`, `IOReq`, and `Device`

#### `IOBuf` — 8 bytes (`0x08`) and `IOInfo` — 32 bytes (`0x20`)

Defined in `io.h:29-48` and `io.i:16-31`.

| Offset in `IOInfo` | Offset in `IOReq` | Size | Type | Field | Notes |
|---|---|---|---|---|---|
| `0x00` | `0x34` | 1 | `uint8` | `ioi_Command` | `0` `CMD_WRITE`, `1` `CMD_READ`, `2` `CMD_STATUS`, `>= 3` device-specific (e.g. Timer `3..5`, XBUS `3..11`, File `3..12`) |
| `0x01` | `0x35` | 1 | `uint8` | `ioi_Flags` | Bit `1` (`0x02`) = `IO_QUICK` |
| `0x02` | `0x36` | 1 | `uint8` | `ioi_Unit` | Target device unit |
| `0x03` | `0x37` | 1 | `uint8` | `ioi_Flags2` | Reserved (zero) |
| `0x04` | `0x38` | 4 | `uint32` | `ioi_CmdOptions` | Device-dependent options |
| `0x08` | `0x3C` | 4 | `uint32` | `ioi_User` | User tag / back-pointer |
| `0x0C` | `0x40` | 4 | `int32` | `ioi_Offset` | Transfer offset (blocks/bytes/ticks depending on device) |
| `0x10` | `0x44` | 4 | `void*` | `ioi_Send.iob_Buffer` | Send buffer pointer |
| `0x14` | `0x48` | 4 | `int32` | `ioi_Send.iob_Len` | Send buffer byte length |
| `0x18` | `0x4C` | 4 | `void*` | `ioi_Recv.iob_Buffer` | Receive buffer pointer |
| `0x1C` | `0x50` | 4 | `int32` | `ioi_Recv.iob_Len` | Receive buffer byte length |

#### `IOReq` — Base 112 bytes (`0x70`)

Defined in `io.h:119-133` and `io.i:50-67`. Device drivers may allocate larger
extended `IOReq` structs (`io.n_Size >= 0x70`).

| Offset | Size | Type | Field | Notes |
|---|---|---|---|---|
| `0x00` | 36 | `ItemNode` | `io` | `n_SubsysType=1`, `n_Type=14` (`IOREQNODE`), `n_Owner` = owning task item |
| `0x24` | 8 | `MinNode` | `io_Link` | Linked into `io_Dev->dev_IOReqs` (`IOReq_Addr` subtracts `0x24`) |
| `0x2C` | 4 | `Device*` | `io_Dev` | Target `Device` pointer (read `io_Dev->dev.n_Item` and `io_Dev->dev.n_Name` for device identity) |
| `0x30` | 4 | `func*` | `io_CallBack` | Optional supervisor completion callback (`0` if message/signal completion) |
| `0x34` | 32 | `IOInfo` | `io_Info` | Embedded `IOInfo` command descriptor (table above) |
| `0x54` | 4 | `int32` | `io_Actual` | Bytes actually transferred |
| `0x58` | 4 | `uint32` | `io_Flags` | Low 16 bits system: `0x01` `IO_DONE`, `0x02` `IO_QUICK`, `0x04` `IO_INTERNAL`, `0x08` `IO_WAITING`; upper 16 bits device-specific |
| `0x5C` | 4 | `int32` | `io_Error` | Completion error (`0` = OK, negative `Err` on failure) |
| `0x60` | 8 | `int32[2]` | `io_Extension[2]` | Driver scratch words |
| `0x68` | 4 | `Item` | `io_MsgItem` | Dual-mode completion target (`sendio.c:267-271,546-565`): if it resolves to a `MESSAGENODE`, completion replies via that message to its `msg_ReplyPort`; otherwise it equals the owner `Task` item and completion sends `SIGF_IODONE` (`0x08`) |
| `0x6C` | 4 | `Item` | `io_SigItem` | Optional `Task` item awaiting `SIGF_ONESHOT` (`0x20`) during abort/delete wait (gate on `n_Size >= 0x70`) |

#### `Device` — 112 bytes (`0x70`) (for `IOReq` enumeration)

Defined in `device.h:47-63`. Enumerated via `KernelBase->kb_Devices` (`+0x84`).

| Offset | Size | Type | Field | Notes |
|---|---|---|---|---|
| `0x00` | 36 | `ItemNode` | `dev` | `n_SubsysType=1`, `n_Type=15` (`DEVICENODE`) |
| `0x24` | 4 | `Driver*` | `dev_Driver` | Backing `Driver` pointer |
| `0x28` | 4 | `int32` | `dev_OpenCnt` | Active open count |
| `0x2C` | 16 | `func*[4]` | `dev_CreateIOReq..dev_Close` | Device hooks |
| `0x3C` | 4 | `int32` | `dev_IOReqSize` | Allocated byte size of this device's `IOReq`s |
| `0x40` | 32 | `List` | `dev_IOReqs` | All `IOReq` items created for this device (linked via `IOReq::io_Link` at `+0x24`) |
| `0x60` | 1 | `uint8` | `dev_MaxUnitNum` | Maximum valid unit number |
| `0x61` | 3 | `uint8[3]` | `dev_Reserved[3]` | Padding |
| `0x64` | 12 | `void*[3]` | `dev_Init`, `dev_DeleteDev`, `dev_Extension` | Lifecycle hooks and V24 demand-load extension |

### 2.8 `MemHdr`, `MemList`, `FreeNode` (`MEMFREENODE`), and `MemTrack`

#### `MemHdr` — 56 bytes (`0x38`)

Describes a physical memory pool in `KernelBase->kb_MemHdrList` (`+0x78`):
DRAM (`priority 101`), VRAM Bank 1 (`priority 100`), and optional VRAM Bank 2
(`priority 99`) (`mem.h:53-68`, `mem.i:24-38`, `mem.c:576-667`).

| Offset | Size | Type | Field | Notes |
|---|---|---|---|---|
| `0x00` | 20 | `Node` | `memh_n` | `n_SubsysType=1`, `n_Type=3` (`MEMHDRNODE`), `n_Name` (e.g. `"DRAM memory"`, `"VRAM Bank 1 memory"`) |
| `0x14` | 4 | `uint32` | `memh_Types` | `MEMTYPE_*` capability mask: `0x0001_0000` VRAM, `0x0002_0000` DMA, `0x0004_0000` CEL, `0x0008_0000` DRAM, `0x0010_0000` AUDIO, `0x0020_0000` DSP, `0x1000_0000` BANK1, `0x2000_0000` BANK2, `0x4000_0000` BANKSELECT |
| `0x18` | 4 | `int32` | `memh_PageSize` | Protection/system page size (`1 << memh_PageShift`): 32 KiB (`0x8000`) on 2 MiB DRAM; 16 KiB (`0x4000`) on 1 MiB VRAM (32 KiB per 1 MiB bank on 2 MiB VRAM) |
| `0x1C` | 4 | `uint32` | `memh_PageMask` | `memh_PageSize - 1` |
| `0x20` | 4 | `int32` | `memh_VRAMPageSize` | Hardware VRAM page size (`2048` for VRAM; equals `memh_PageSize` for DRAM) |
| `0x24` | 4 | `uint32` | `memh_VRAMPageMask` | `memh_VRAMPageSize - 1` |
| `0x28` | 4 | `uint32*` | `memh_FreePageBits` | System free-page bitmap (`memh_FreePageBitsSize` words): bit 0 is the LSB of each big-endian 32-bit word, so system page `p` is unallocated iff `(word >> (p % 32)) & 1 == 1` |
| `0x2C` | 4 | `uint8*` | `memh_MemBase` | Pool base address (inclusive) |
| `0x30` | 4 | `uint8*` | `memh_MemTop` | Pool top address (exclusive); total pool size = `memh_MemTop - memh_MemBase` |
| `0x34` | 1 | `uint8` | `memh_FreePageBitsSize` | Number of `uint32` words in `memh_FreePageBits` (typically `2` = 64 pages on retail 2 MiB DRAM / 1 MiB VRAM) |
| `0x35` | 1 | `uint8` | `memh_PageShift` | `log2(memh_PageSize)` (`15` for 32 KiB, `14` for 16 KiB) |
| `0x36` | 1 | `uint8` | `memh_VRAMPageShift` | `log2(memh_VRAMPageSize)` (`11` for 2 KiB VRAM) |
| `0x37` | 1 | `uint8` | padding | Struct alignment padding |

#### `MemList` — 52 bytes (`0x34`) in V24 (`0x30` pre-Oct-1994)

Each `MemList` tracks one memory pool's owned pages, fence write bits, and
sub-page free chunks inside either `KernelBase->kb_MemFreeLists` (supervisor
pool) or `Task::t_FreeMemoryLists` (per-process pool) (`mem.h:127-139`,
`mem.i:71-81`).

| Offset | Size | Type | Field | Notes |
|---|---|---|---|---|
| `0x00` | 20 | `Node` | `meml_n` | `n_SubsysType=1`, `n_Type=11` (`MEMLISTNODE`) |
| `0x14` | 4 | `uint32` | `meml_Types` | Copy of `meml_MemHdr->memh_Types` |
| `0x18` | 4 | `uint32*` | `meml_OwnBits` | Bitmap of pages owned by this task/kernel (`meml_OwnBitsSize` `uint32` words; bit `p` = `1` means page `p` is owned) |
| `0x1C` | 4 | `uint32*` | `meml_WriteBits` | MADAM fence write-permission bitmap for user tasks (`0` for supervisor `kb_MemFreeLists`) |
| `0x20` | 4 | `MemHdr*` | `meml_MemHdr` | Owning `MemHdr` descriptor |
| `0x24` | 4 | `List*` | `meml_l` | Address-ordered, coalesced `List` of free chunks (`NamelessNode`, `MEMFREENODE`) |
| `0x28` | 4 | `Item` | `meml_Sema4` | Optional semaphore guarding multi-threaded pool access (`0` if single-threaded) |
| `0x2C` | 1 | `uint8` | `meml_OwnBitsSize` | Number of `uint32` words in `meml_OwnBits` / `meml_WriteBits` |
| `0x2D` | 3 | `uint8[3]` | `meml_Reserved[3]` | Padding |
| `0x30` | 4 | `List*` | `meml_AlignedTrackSize` | V24 (Oct 31, 1994+): `List` of `MemTrack` nodes for `MEMTYPE_TRACKSIZE` aligned allocations (gate on `meml_n.n_Size >= 0x34`) |

#### `FreeNode` (`MEMFREENODE` = `NamelessNode`, 16 bytes `0x10`) and `MemTrack` (16 bytes `0x10`)

- **Free chunks (`allocmem.c:38-44,167-232`):** Every free sub-page block in
  `meml_l` is aligned to `MEM_ALLOC_ALIGN_SIZE = 16` bytes, has a size that is
  a positive multiple of 16 bytes, and stores a 16-byte `NamelessNode` header
  in-place at the start of the free region (`n_SubsysType = 1`, `n_Type = 1`
  `MEMFREENODE`, `n_Size` = total free bytes in that chunk). Nodes are sorted
  by ascending address and coalesced on free.
- **`MemTrack` (`allocmem.c:50-55`):** `0x00` `MinNode mt_Link` (8 bytes),
  `0x08` `void *mt_Addr`, `0x0C` `int32 mt_Size`.
- **Pool accounting (`availMem.c:116-218`):**
  - `pool_total_bytes = memh_MemTop - memh_MemBase` (reject if `MemTop <= MemBase`).
  - `sys_free_bytes = popcount(memh_FreePageBits[0..memh_FreePageBitsSize]) * memh_PageSize`.
  - `sys_largest_bytes = longest_contiguous_one_bit_run(memh_FreePageBits) * memh_PageSize`.
  - Per `MemList`:
    - `owned_bytes = popcount(meml_OwnBits[0..meml_OwnBitsSize]) * memh_PageSize`.
    - `free_list_bytes = sum(chunk.n_Size for chunk in walk(meml_l))` and
      `largest_free_chunk = max(chunk.n_Size)`.
    - `allocated_bytes = owned_bytes.saturating_sub(free_list_bytes)`.
  - Note: Portfolio permanently reserves the top 4 KiB of each VRAM bank in
    `InitVMEM` (`allocmem.c:1825-1848`) as a hardware workaround.

### 2.9 Standard Subsystem (`NST_*`) and Kernel Node Type Registry

| `n_SubsysType` | Name | Source |
|---|---|---|
| `0` | Debugger (`DEBUGGERNODE`) | `debug.h:24`, `debuggerfolio.h:91` |
| `1` | Kernel (`NST_KERNEL` / `KERNELNODE`) | `nodes.h:22`, `kernelnodes.h:17` |
| `2` | Graphics (`NST_GRAPHICS`) | `nodes.h:23` |
| `3` | File (`NST_FILESYS` / `FILEFOLIO`) | `nodes.h:24`, `filesystem.h:26` |
| `4` | Audio (`NST_AUDIO` / `AUDIONODE`) | `nodes.h:25`, `audio.h:61` |
| `5` | Math (`NST_MATH` / `MATHFOLIO`) | `nodes.h:26`, `operamath.h:145` |
| `6` | Network (`NST_NETWORK`) | `nodes.h:27` |
| `7` | JetStream (`NST_JETSTREAM`) | `nodes.h:28` |
| `8` | A/V (`NST_AV`) | `nodes.h:29` |
| `9` | International (`NST_INTL`) | `nodes.h:30` |
| `10` | Connection (`NST_CONNECTION`) | `nodes.h:31` |
| `15` | Security (`NST_SECURITY`) | `nodes.h:32` |
| `16..4095` | Dynamically allocated folios (`NODETOSUBSYS(f) = f->fn.n_Item & 0x0FFF`) | `nodes.h:38-40` |

Kernel node types (`n_SubsysType == 1`, `kernelnodes.h:19-41`): `1` `MEMFREENODE`,
`2` `LISTNODE`, `3` `MEMHDRNODE`, `4` `FOLIONODE`, `5` `TASKNODE`,
`6` `FIRQNODE`, `7` `SEMA4NODE`, `8` `SEMA4WAIT`, `9` `MESSAGENODE`,
`10` `MSGPORTNODE`, `11` `MEMLISTNODE`, `12` `ROMTAGNODE`, `13` `DRIVERNODE`,
`14` `IOREQNODE`, `15` `DEVICENODE`, `16` `TIMERNODE`, `17` `ERRORTEXTNODE`,
`18` `HLINTNODE`.

---

## 3. SWI Decoding and Trace Contract

### 3.1 ARM `SWI #imm24` Encoding and Dispatch Semantics

In ARMv3, a software interrupt instruction has opcode bits `[27:24] == 0b1111`
and condition bits `[31:28]` (`class_of(word) == Armv3Class::Swi`). Portfolio's
`newswi` handler (`startup.s:566-637`) decodes executed SWIs as follows:

1. **Immediate vs dynamic `r12` dispatch (`startup.s:576-578`):**
   - Extract `imm24 = insn & 0x00FF_FFFF`.
   - If `imm24 == 0`, the effective 24-bit SWI code is taken from register `r12`
     at SWI entry (`swi_code = (imm24 == 0) ? r12 : imm24`).
   - Otherwise `swi_code = imm24`.
2. **Folio and function extraction (`startup.s:590-626`):**
   - `folio_num = (swi_code >> 16) & 0xFF` (upper 8 bits of the 24-bit code;
     note `folio_num == 1` is Kernel `KERNELSWI = 0x10000`, **not** `0`).
   - **Special case `folio_num == 0`:**
     - `swi_code < 0x0000_0100`: ARM/system/host-debugger SWIs (`startup.s:537-554`):
       - `0x0000_0010` (`OS_GetEnv`): returns `r1 = 0` (top-of-memory stub).
       - `0x0000_0011` (`OS_Exit`): redirects to Kernel `DeleteItem(current_task)`
         (`0x0001_0003`).
       - Other `0x0000_0001..=0x0000_00FF`: forwarded to `oldswi` (Mac host
         debugger, or ignored when `KB_NODBGR` is set).
     - `swi_code >= 0x0000_0100`: if Debugger Folio (`Item 0`) is installed,
       subtract `0x100` and mask to 8 bits: `swi_idx = (swi_code - 0x100) & 0xFF`
       (`startup.s:618-626`). Note that `Debug()` (`debug.h:29`) uses
       `SWI #0x0000_0101` (`swi_idx = 1`).
   - **Normal folios (`folio_num >= 1`):**
     - `folio_num` in `1..=15`: direct lookup in `ItemPtrTable[0][folio_num]`.
     - `folio_num >= 16`: full `kb_ItemTable` lookup (`folio_num < kb_MaxItem`,
       verified `n_SubsysType == 1` and `n_Type == 4`).
     - `swi_idx = swi_code & 0xFF` (only the low 8 bits are indexed; must be
       `< folio->f_MaxSwiFunctions`, otherwise `aborttask` kills the caller).
     - Target handler address is read from the negative SWI vector table:
       `handler = peek_u32(folio_addr - 4 * (f_MaxUserFunctions + 1 + swi_idx))`.
3. **User-mode folio calls vs SWIs (`folio.h:109-114,190-198`):**
   - Non-privileged user-mode folio routines (and supervisor-mode routines) are
     **not** invoked via `SWI`; callers jump directly through negative offsets
     `((FolioFunc*)folio)[-k]` (`k = 1..=f_MaxUserFunctions`, `VTYPE_USER = 1`,
     `VTYPE_SUPER = 2`).
   - SWI calls always use non-negative indices `0..f_MaxSwiFunctions - 1`
     (`VTYPE_SWI = 0`) encoded in `swi_code & 0xFF` (after subtracting `0x100`
     for Debugger Folio `0`).
   - Calling a SWI from supervisor mode (`(SPSR & 0x03) != 0`) triggers
     `swi_overrun` (`startup.s:572-574`).

### 3.2 Canonical SWI Tables (Pinned Portfolio V24 / 2.5)

Arguments follow the 32-bit ARM APCS convention (`r0..r3` for first four
arguments, return value in `r0`; additional arguments on user stack `r13_usr`).

#### Folio `0x00` — ARM / Monitor Reserved & Debugger Folio (`"debugger"`)

Sources: `startup.s:537-554,615-626`, `debug.h:24-29`, `aif.h:162`,
`debuggerfolio.c:106-127`, `debuggerfolio.h:104-110`.

| Code (`imm24`) | Index | Name | Key Arguments (`r0..r3`) / Notes |
|---|---|---|---|
| `0x000000` | — | *(dynamic via `r12`)* | Effective `swi_code = r12` |
| `0x000010` | — | `OS_GetEnv` | Returns `r1 = 0` (top-of-memory compat) |
| `0x000011` | — | `OS_Exit` | Kills current task via `DeleteItem(cur_task)` |
| `0x000100..0x000109` | `0..9` | Monitor compat (`0x0101` = `Debug()`) | Break into host debugger (`GoMonitorSWIHandler`) |
| `0x00010A` | `10` | `DebugTaskLaunch` (`PORTFOLIO_DEBUG_TASK`) | `r0=Task*`, `r1=startAddr` |
| `0x00010B..0x00010D` | `11..13` | Monitor compat | `GoMonitorSWIHandler` |
| `0x00010E` | `14` | `ConnectTasks` | `r0=Item b1`, `r1=Item b2` (note: `debuggerfolio.h:108-109` swaps `0x0E`/`0x0F` declarations relative to `debuggerfolio.c:111-112`; dispatch table is authoritative) |
| `0x00010F` | `15` | `SetSkelItemInfo` | `r0=Item`, `r1=TagArg*` |
| `0x000110` | `16` | Monitor compat | `GoMonitorSWIHandler` |
| `0x000111` | `17` | `TaskExit` | `r0=Item taskID` |

#### Folio `0x01` — Kernel Folio (`"kernel"`, `KERNELSWI = 0x10000`)

Sources: `src/kernel/folio.c:607-654`, `item.h:30-39`, `task.h:200-207`,
`msgport.h:81-91`, `io.h:160-165`, `mem.h:214,229-230`, `semaphore.h:68-69`,
`folio.h:198`, `time.h:85`, `hardware.h:381`, `debug.h:27-28`, `super.h:263-265`,
`sherryvers.h:35`, `sysstate.h:49`.

| Index | Code | Name | Key Arguments (`r0..r3`) & Return | Notes |
|---|---|---|---|---|
| `0` | `0x10000` | `CreateSizedItem` | `r0=ctype`, `r1=TagArg*`, `r2=size` -> `Item` | `CreateItem` passes `size=0` |
| `1` | `0x10001` | `WaitSignal` | `r0=sigMask` -> `int32 sigs` | Blocks until signal arrives |
| `2` | `0x10002` | `SendSignal` | `r0=Item task`, `r1=sigMask` -> `Err` | `task==0` targets current task |
| `3` | `0x10003` | `DeleteItem` | `r0=Item` -> `Err` | |
| `4` | `0x10004` | `FindItem` | `r0=ctype`, `r1=TagArg*` -> `Item` | |
| `5` | `0x10005` | `OpenItem` | `r0=Item`, `r1=void* args` -> `Item` | |
| `6` | `0x10006` | `UnlockItem` / `UnlockSemaphore` | `r0=Item sem` -> `Err` | |
| `7` | `0x10007` | `LockItem` / `LockSemaphore` | `r0=Item sem`, `r1=flags` -> `int32` | `SEM_WAIT=1`, `SEM_SHAREDREAD=2` |
| `8` | `0x10008` | `CloseItem` | `r0=Item` -> `Err` | |
| `9` | `0x10009` | `Yield` | *(none)* -> `void` | Yields remaining quantum |
| `10` | `0x1000A` | `SetItemPri` | `r0=Item`, `r1=uint8 newpri` -> `int32 oldpri` | |
| `11` | `0x1000B` | `Forbid` *(disabled unless `FORBID`)* | *(none)* -> `void` | `illegal` no-op in stock V24 |
| `12` | `0x1000C` | `Permit` *(disabled unless `FORBID`)* | *(none)* -> `void` | `illegal` no-op in stock V24 |
| `13` | `0x1000D` | `AllocMemBlocks` | `r0=int32 size`, `r1=uint32 typebits` -> `void*` | System page allocation |
| `14` | `0x1000E` | `kprintf` | `r0=const char* fmt`, `r1..r3=varargs` -> `void` | Kernel debug console print |
| `15` | `0x1000F` | `GetThisMsg` | `r0=Item msg` -> `Item` | |
| `16` | `0x10010` | `SendMsg` / `SendSmallMsg` | `r0=Item mp`, `r1=Item msg`, `r2=data/val1`, `r3=size/val2` -> `Err` | |
| `17` | `0x10011` | `ReadHardwareRandomNumber` | *(none)* -> `uint32` | Reads CLIO RNG |
| `18` | `0x10012` | `ReplyMsg` / `ReplySmallMsg` | `r0=Item msg`, `r1=int32 result`, `r2=data/val1`, `r3=size/val2` -> `Err` | |
| `19` | `0x10013` | `GetMsg` | `r0=Item mp` -> `Item` | Dequeues head message |
| `20` | `0x10014` | `ControlMem` | `r0=void* p`, `r1=int32 size`, `r2=cmd`, `r3=Item task` -> `Err` | `MEMC_*` (`1..4`) |
| `21` | `0x10015` | `AllocSignal` | `r0=uint32 sigMask` -> `int32` | |
| `22` | `0x10016` | `FreeSignal` | `r0=uint32 sigMask` -> `Err` | |
| `23` | `0x10017` | `SetFunction` | `r0=Item folio`, `r1=int32 vnum`, `r2=int32 vtype`, `r3=void* newfunc` -> `void* old` | Privileged; patches folio vector |
| `24` | `0x10018` | `SendIO` | `r0=Item ior`, `r1=const IOInfo*` -> `Err` | Async I/O |
| `25` | `0x10019` | `AbortIO` | `r0=Item ior` -> `Err` | |
| `26` | `0x1001A` | `RSACheck` | `r0=uchar* buf`, `r1=int32 len` -> `int32` | |
| `27` | `0x1001B` | `SuperBCopy` (`wcopy`) | `r0=int32* src`, `r1=int32* dst`, `r2=int32 cnt` -> `int32` | Privileged word copy |
| `28` | `0x1001C` | `SetItemOwner` | `r0=Item i`, `r1=Item newOwner` -> `Err` | |
| `29` | `0x1001D` | `CallBackSuper` | `r0=Err(*code)()`, `r1=arg1`, `r2=arg2`, `r3=arg3` -> `Err` | Privileged supervisor callback |
| `30` | `0x1001E` | `MayGetChar` | *(none)* -> `int` | Diagnostic serial read |
| `31` | `0x1001F` | *reserved (`illegal`)* | — | |
| `32` | `0x10020` | *reserved (`illegal`)* | — | |
| `33` | `0x10021` | `SystemScavengeMem` | *(none)* -> `int32` | Returns reclaimed bytes |
| `34` | `0x10022` | `CompleteIO` | `r0=IOReq* ior` -> `void` | Privileged; V21+ |
| `35` | `0x10023` | `swiDiscOsVersion` | `r0=uint32 set` -> `uint32` | V24+ (`sherryvers.h:35`) |
| `36` | `0x10024` | `FindAndOpenItem` | `r0=int32 ctype`, `r1=TagArg*` -> `Item` | V24+ demand loader |
| `37` | `0x10025` | `DoIO` | `r0=Item ior`, `r1=const IOInfo*` -> `Err` | V24+ sync I/O |
| `38` | `0x10026` | `SampleSystemTime` | *(none)* -> `uint32` | V24+ low-overhead timestamp |
| `39` | `0x10027` | `SetExitStatus` | `r0=int32 status` -> `Err` | V24+ |
| `40` | `0x10028` | `WaitPort` | `r0=Item mp`, `r1=Item msg` -> `Item` | V24+ |
| `41` | `0x10029` | `WaitIO` | `r0=Item ior` -> `Err` | V24+ |
| `42` | `0x1002A` | `Print3DOHeader` | `r0=_3DOBinHeader*`, `r1=char* what`, `r2=char* copy` -> `void` | V24+ internal |
| `43` | `0x1002B` | `SetSystemState` *(post-Nov-14-1994 V24)* | `r0=uint32 tag`, `r1=void* info`, `r2=size_t len` -> `Err` | Declared in `sysstate.h:49`; absent in `folio.c` Rev 1.167 (`U-1081`) |

#### Folio `0x02` — Graphics Folio (`"Graphics"`, `GRAFSWI = 0x20000`)

Sources: `src/graphics/intgraf.c:69-144`, `src/graphics/includes/intgraf.h:205-257,516-547`,
`src/graphics/includes/graphics.h:66,851-852,943-944`. Slots marked `NULROUTINE`
are defunct/reserved in pinned V24 (`f_MaxSwiFunctions = 54`).

| Index | Code | Name | Key Arguments (`r0..r3`) / Status |
|---|---|---|---|
| `0` | `0x20000` | *(`GrafInit` — `NULROUTINE`)* | Defunct |
| `1` | `0x20001` | `SetReadAddress` | `r0=Item bitmap`, `r1=ubyte* buf`, `r2=int32 width` |
| `2` | `0x20002` | `ResetReadAddress` | `r0=Item bitmap` |
| `3` | `0x20003` | `SetClipOrigin` | `r0=Item bitmap`, `r1=int32 x`, `r2=int32 y` |
| `4` | `0x20004` | *(`WaitForLine` — `NULROUTINE`)* | Defunct |
| `5` | `0x20005` | `EnableVAVG` | `r0=Item screen` |
| `6` | `0x20006` | `DisableVAVG` | `r0=Item screen` |
| `7` | `0x20007` | `EnableHAVG` | `r0=Item screen` |
| `8` | `0x20008` | `DisableHAVG` | `r0=Item screen` |
| `9` | `0x20009` | `SetScreenColor` | `r0=Item screen`, `r1=uint32 colorEntry` |
| `10` | `0x2000A` | `ResetScreenColors` | `r0=Item screen` |
| `11` | `0x2000B` | *(`ResetSystemGraphics` — `NULROUTINE`)* | Defunct |
| `12` | `0x2000C` | *(`NULROUTINE`)* | Reserved |
| `13` | `0x2000D` | `SetScreenColors` | `r0=Item screen`, `r1=uint32* entries`, `r2=int32 count` |
| `14` | `0x2000E` | `SuperResetCurrentFont` | *(none)* |
| `15` | `0x2000F` | *(`NULROUTINE`)* | Reserved (`_SETFGPEN` moved to user vector) |
| `16` | `0x20010` | *(`NULROUTINE`)* | Reserved (`_SETBGPEN` moved to user vector) |
| `17` | `0x20011` | `AddScreenGroup` | `r0=Item screenGroup`, `r1=TagArg*` |
| `18` | `0x20012` | `RemoveScreenGroup` | `r0=Item screenGroup` |
| `19` | `0x20013` | `SetClipWidth` | `r0=Item bitmap`, `r1=int32 clipWidth` |
| `20` | `0x20014` | `SetClipHeight` | `r0=Item bitmap`, `r1=int32 clipHeight` |
| `21..22` | `0x20015..0x20016` | *(`NULROUTINE`)* | Reserved |
| `23` | `0x20017` | `DrawScreenCels` | `r0=Item screen`, `r1=CCB* ccb` |
| `24` | `0x20018` | *(`FillEllipse` — `NULROUTINE`)* | Defunct |
| `25` | `0x20019` | *(`SuperOpenFileFont` — `NULROUTINE`)* | Defunct |
| `26` | `0x2001A` | *(`SetFileFontCacheSize` — `NULROUTINE`)* | Defunct |
| `27` | `0x2001B` | `SuperOpenRAMFont` | `r0=Font* font` |
| `28` | `0x2001C` | *(`OpenFileFont` — `NULROUTINE`)* | Defunct |
| `29` | `0x2001D` | `DrawText16` | `r0=GrafCon*`, `r1=Item bitmap`, `r2=uint16* text` |
| `30` | `0x2001E` | *(`SuperCloseFont` — `NULROUTINE`)* | Defunct |
| `31` | `0x2001F` | `DrawChar` | `r0=GrafCon*`, `r1=Item bitmap`, `r2=uint32 ch` |
| `32` | `0x20020` | *(`CopyLine` — `NULROUTINE`)* | Defunct |
| `33` | `0x20021` | `DrawTo` | `r0=Item bitmap`, `r1=GrafCon*`, `r2=Coord x`, `r3=Coord y` |
| `34` | `0x20022` | *(`NULROUTINE`)* | Reserved |
| `35` | `0x20023` | `FillRect` | `r0=Item bitmap`, `r1=GrafCon*`, `r2=Rect*` |
| `36` | `0x20024` | `SetCurrentFontCCB` | `r0=CCB* ccb` |
| `37` | `0x20025` | `GetCurrentFont` | *(none)* -> `Font*` |
| `38` | `0x20026` | `DrawText8` | `r0=GrafCon*`, `r1=Item bitmap`, `r2=uint8* text` |
| `39` | `0x20027` | `DrawCels` | `r0=Item bitmap`, `r1=CCB* ccb` |
| `40` | `0x20028` | *(`NULROUTINE`)* | Reserved |
| `41` | `0x20029` | `SetCEControl` | `r0=Item bitmap`, `r1=int32 controlWord`, `r2=int32 controlMask` |
| `42` | `0x2002A` | `SetCEWatchDog` | `r0=Item bitmap`, `r1=int32 db_ctr` |
| `43` | `0x2002B` | *(`NULROUTINE`)* | Reserved |
| `44` | `0x2002C` | *(`DeleteScreenGroup` — `NULROUTINE`)* | Defunct (moved to user vector) |
| `45` | `0x2002D` | `DisplayScreen` | `r0=Item screen0`, `r1=Item screen1` |
| `46` | `0x2002E` | *(`DeleteVDL` — `NULROUTINE`)* | Defunct |
| `47` | `0x2002F` | `SetVDL` | `r0=Item screen`, `r1=Item vdl` -> `Item oldVdl` |
| `48` | `0x20030` | *(`SubmitVDL` — `NULROUTINE`)* | Defunct |
| `49` | `0x20031` | *(`NULROUTINE`)* | Reserved |
| `50` | `0x20032` | `CreateScreenGroup` (`realCreateScreenGroup`) | `r0=Item* screenArray`, `r1=CreateScreenArgs*` -> `Item` |
| `51` | `0x20033` | `ModifyVDL` | `r0=Item vdl`, `r1=TagArg*` -> `Err` |
| `52` | `0x20034` | `SetVBLAttrs` | `r0=TagArg*` -> `Err` |
| `53` | `0x20035` | `GetVBLAttrs` | `r0=TagArg*` -> `Err` |

#### Folio `0x03` — File Folio (`"File"`, `FILEFOLIOSWI = 0x30000`)

Sources: `src/filesystem/FileFolio.c:248-265`, `src/filesystem/includes/filefunctions.h:21-43`
(`f_MaxSwiFunctions = 15`).

| Index | Code | Name | Key Arguments (`r0..r3`) & Return |
|---|---|---|---|
| `0` | `0x30000` | `OpenDiskFile` | `r0=char* path` -> `Item` |
| `1` | `0x30001` | `CloseDiskFile` | `r0=Item fileItem` -> `int32` |
| `2` | `0x30002` | `FileDaemonInternals` | Internal filesystem daemon hook |
| `3` | `0x30003` | *(`UnimplementedSWI`)* | Unimplemented |
| `4` | `0x30004` | `MountFileSystem` | `r0=Item deviceItem`, `r1=int32 unit`, `r2=uint32 blockOffset` -> `Item` |
| `5` | `0x30005` | `OpenDiskFileInDir` | `r0=Item dirItem`, `r1=char* path` -> `Item` |
| `6` | `0x30006` | `MountMacFileSystem` | `r0=char* path` -> `Item` |
| `7` | `0x30007` | `ChangeDirectory` | `r0=char* path` -> `Item` |
| `8` | `0x30008` | `GetDirectory` | `r0=char* pathBuf`, `r1=int pathBufLen` -> `Item` |
| `9` | `0x30009` | `CreateFile` | `r0=char* path` -> `Item` |
| `10` | `0x3000A` | `DeleteFile` | `r0=char* path` -> `Err` |
| `11` | `0x3000B` | `CreateAlias` | `r0=char* aliasPath`, `r1=char* realPath` -> `Item` |
| `12` | `0x3000C` | `LoadOverlay` | `r0=void*` -> `int32` (internal) |
| `13` | `0x3000D` | `DismountFileSystem` | `r0=char* name` -> `Err` |
| `14` | `0x3000E` | `CreateLink` | `r0=char* firstPath`, `r1=char* secondPath`, `r2=int funci` -> `Err` (internal) |

#### Folio `0x04` — Audio Folio (`"audio"`, `AUDIOSWI = 0x40000`)

Sources: `src/audio/audiofolio/audio_folio.c:118-159`,
`src/audio/audiofolio/includes/audio.h:433-511` (`f_MaxSwiFunctions = 40`).

| Index | Code | Name | Key Arguments (`r0..r3`) & Return |
|---|---|---|---|
| `0` | `0x40000` | `TweakKnob` | `r0=Item knob`, `r1=int32 value` -> `Err` |
| `1` | `0x40001` | `StartInstrument` | `r0=Item ins`, `r1=TagArg*` -> `Err` |
| `2` | `0x40002` | `ReleaseInstrument` | `r0=Item ins`, `r1=TagArg*` -> `Err` |
| `3` | `0x40003` | `StopInstrument` | `r0=Item ins`, `r1=TagArg*` -> `Err` |
| `4` | `0x40004` | `TuneInsTemplate` | `r0=Item tmpl`, `r1=Item tuning` -> `Err` |
| `5` | `0x40005` | `TuneInstrument` | `r0=Item ins`, `r1=Item tuning` -> `Err` |
| `6` | `0x40006` | `PutSampleInfo` *(obsolete / reserved)* | Internal / obsolete |
| `7` | `0x40007` | `TestHack` | `r0=TagArg*` -> `Err` (internal) |
| `8` | `0x40008` | `ConnectInstruments` | `r0=Item srcIns`, `r1=char* srcName`, `r2=Item dstIns`, `r3=char* dstName` -> `Err` |
| `9` | `0x40009` | `TraceAudio` | `r0=int32 mask` -> `uint32` |
| `10` | `0x4000A` | `AllocAmplitude` | `r0=int32 amp` -> `int32` |
| `11` | `0x4000B` | `FreeAmplitude` | `r0=int32 amp` -> `Err` |
| `12` | `0x4000C` | `DisconnectInstruments` | `r0=Item srcIns`, `r1=char* srcName`, `r2=Item dstIns`, `r3=char* dstName` -> `Err` |
| `13` | `0x4000D` | `SignalAtTime` | `r0=Item cue`, `r1=AudioTime time` -> `Err` |
| `14` | `0x4000E` | `RunAudioSignalTask` | Private timer support |
| `15` | `0x4000F` | `SetAudioRate` | `r0=Item owner`, `r1=frac16 rate` -> `Err` |
| `16` | `0x40010` | `SetAudioDuration` | `r0=Item owner`, `r1=uint32 frames` -> `Err` |
| `17` | `0x40011` | `TweakRawKnob` | `r0=Item knob`, `r1=int32 value` -> `Err` |
| `18` | `0x40012` | `StartAttachment` | `r0=Item att`, `r1=TagArg*` -> `Err` |
| `19` | `0x40013` | `ReleaseAttachment` | `r0=Item att`, `r1=TagArg*` -> `Err` |
| `20` | `0x40014` | `StopAttachment` | `r0=Item att`, `r1=TagArg*` -> `Err` |
| `21` | `0x40015` | `LinkAttachments` | `r0=Item at1`, `r1=Item at2` -> `Err` |
| `22` | `0x40016` | `MonitorAttachment` | `r0=Item att`, `r1=Item cue`, `r2=int32 cueAt` -> `Err` |
| `23` | `0x40017` | `SetMasterTuning` *(reserved in V24)* | Internal / obsolete |
| `24` | `0x40018` | `AbandonInstrument` | `r0=Item ins` -> `Err` |
| `25` | `0x40019` | `AdoptInstrument` | `r0=Item tmpl` -> `Item` |
| `26` | `0x4001A` | `ScavengeInstrument` | `r0=Item tmpl`, `r1=uint8 pri`, `r2=int32 maxAct`, `r3=int32 sysWide` -> `Item` |
| `27` | `0x4001B` | `SetAudioItemInfo` | `r0=Item item`, `r1=TagArg*` -> `Err` |
| `28` | `0x4001C` | `PauseInstrument` | `r0=Item ins` -> `Err` |
| `29` | `0x4001D` | `ResumeInstrument` | `r0=Item ins` -> `Err` |
| `30` | `0x4001E` | `WhereAttachment` | `r0=Item att` -> `int32` |
| `31` | `0x4001F` | `IncrementGlobalIndex` | *(none)* -> `uint32` (internal) |
| `32` | `0x40020` | `BendInstrumentPitch` | `r0=Item ins`, `r1=frac16 bendFrac` -> `Err` |
| `33` | `0x40021` | `AbortTimerCue` | `r0=Item cue` -> `Err` |
| `34` | `0x40022` | `EnableAudioInput` | `r0=int32 onOrOff`, `r1=TagArg*` -> `Err` |
| `35` | `0x40023` | `SetAudioFolioInfo` | `r0=const TagArg*` -> `Err` (privileged) |
| `36` | `0x40024` | `ReadProbe` | `r0=Item probe`, `r1=int32* valuePtr` -> `Err` |
| `37` | `0x40025` | *(`swiNotImplemented`)* | Unimplemented |
| `38` | `0x40026` | `GetAudioFrameCount` | *(none)* -> `uint16` |
| `39` | `0x40027` | `GetAudioCyclesUsed` | *(none)* -> `int32` |

#### Folio `0x05` — Math Folio (`"Operamath"`, `MATHSWI = 0x50000`)

Sources: `src/libs/operamath/mathfolio.c:35-62,84-110,136-162`,
`src/libs/operamath/includes/operamath.h:145-166,400-475` (`f_MaxSwiFunctions = 25`).

| Index | Code | Name | Key Arguments (`r0..r3`) & Return |
|---|---|---|---|
| `0` | `0x50000` | `MulVec3Mat33_F16` | `r0=vec3f16 dest`, `r1=vec3f16 vec`, `r2=mat33f16 mat` |
| `1` | `0x50001` | `MulMat33Mat33_F16` | `r0=mat33f16 dest`, `r1=mat33f16 src1`, `r2=mat33f16 src2` |
| `2` | `0x50002` | `MulManyVec3Mat33_F16` | `r0=vec3f16* dest`, `r1=vec3f16* src`, `r2=mat33f16 mat`, `r3=int32 count` |
| `3` | `0x50003` | `MulObjectVec3Mat33_F16` | `r0=void** objList`, `r1=ObjOffset1*`, `r2=int32 count` |
| `4` | `0x50004` | `MulObjectMat33_F16` | `r0=void** objList`, `r1=ObjOffset2*`, `r2=mat33f16 mat`, `r3=int32 count` |
| `5` | `0x50005` | `MulManyF16` | `r0=frac16* dest`, `r1=frac16* src1`, `r2=frac16* src2`, `r3=int32 count` |
| `6` | `0x50006` | `MulScalarF16` | `r0=frac16* dest`, `r1=frac16* src`, `r2=frac16 scalar`, `r3=int32 count` |
| `7` | `0x50007` | `MulVec4Mat44_F16` | `r0=vec4f16 dest`, `r1=vec4f16 vec`, `r2=mat44f16 mat` |
| `8` | `0x50008` | `MulMat44Mat44_F16` | `r0=mat44f16 dest`, `r1=mat44f16 src1`, `r2=mat44f16 src2` |
| `9` | `0x50009` | `MulManyVec4Mat44_F16` | `r0=vec4f16* dest`, `r1=vec4f16* src`, `r2=mat44f16 mat`, `r3=int32 count` |
| `10` | `0x5000A` | `MulObjectVec4Mat44_F16` | `r0=void** objList`, `r1=ObjOffset1*`, `r2=int32 count` |
| `11` | `0x5000B` | `MulObjectMat44_F16` | `r0=void** objList`, `r1=ObjOffset2*`, `r2=mat44f16 mat`, `r3=int32 count` |
| `12` | `0x5000C` | `Dot3_F16` | `r0=vec3f16 v1`, `r1=vec3f16 v2` -> `frac16` |
| `13` | `0x5000D` | `Dot4_F16` | `r0=vec4f16 v1`, `r1=vec4f16 v2` -> `frac16` |
| `14` | `0x5000E` | `Cross3_F16` | `r0=vec3f16 dest`, `r1=vec3f16 v1`, `r2=vec3f16 v2` |
| `15` | `0x5000F` | `AbsVec3_F16` | `r0=vec3f16 vec` -> `frac16` |
| `16` | `0x50010` | `AbsVec4_F16` | `r0=vec4f16 vec` -> `frac16` |
| `17` | `0x50011` | `MulVec3Mat33DivZ_F16` | `r0=vec3f16 dest`, `r1=vec3f16 vec`, `r2=mat33f16 mat`, `r3=frac16 n` |
| `18` | `0x50012` | `MulManyVec3Mat33DivZ_F16` | `r0=mmv3m33d* s` |
| `19..24` | `0x50013..0x50018` | *(`MathError`)* | Unassigned error traps |

#### Other Folios Present in Pinned Portfolio (User-Vector Only, 0 SWIs)

- **Folio `0x09` (`NST_INTL`, `"international"`):** 6 user vectors (`-1..-6`),
  `f_MaxSwiFunctions = 0` (`international_folio.c:35-79`).
- **Dynamic `"compression"`:** 8 user vectors (`-1..-8`),
  `f_MaxSwiFunctions = 0` (`compression_folio.c:15-39`).
- **Dynamic `"jstring"`:** 16 user vectors (`-1..-16`),
  `f_MaxSwiFunctions = 0` (`jstring_folio.c:16-49`).

### 3.3 Dynamic Folio Resolution and Passive SWI Trace Contract

1. **Dynamic folio-name and target resolution:** For every observed SWI:
   - Look up `folio_num` in the live guest `kb_ItemTable` (or `kb_FolioList`
     when `KernelBase` is detected) to obtain the live `Folio`'s `fn.n_Name`,
     `fn.n_Version`/`n_Revision`, `f_MaxSwiFunctions`, and the live handler
     function pointer at `folio_addr - 4 * (f_MaxUserFunctions + 1 + swi_idx)`.
   - Use the canonical tables above to attach a symbolic function name when
     `folio_num` matches `0x00..=0x05` (and `swi_idx < f_MaxSwiFunctions`).
   - For any dynamically loaded or unlisted folio (`folio_num >= 6`, or an
     out-of-table index within `f_MaxSwiFunctions`), display the live folio name
     from `fn.n_Name` (e.g. `<folio_name>#<swi_idx>`) plus the live handler
     address (which can also be resolved through loaded `TdoSymbols` if present).
2. **SWI trace capture contract:**
   - Tracing is strictly opt-in (zero overhead when closed / in default `Play`).
   - Trigger on committed ARM `SWI` instructions whose condition code passed
     (excluding skipped/unexecuted conditional `SWI`s).
   - Capture per-entry fields in a bounded rewindable ring buffer (e.g., max
     `4096` entries, tracking a `dropped` counter):
     - Timestamp (`Time` / field & scanline stamp)
     - Caller `pc` (address of the `SWI` instruction)
     - Raw `imm24`, effective `swi_code` (resolving `imm24 == 0` via `r12`),
       decoded `folio_num` and `swi_idx`
     - Resolved `folio_name` and optional `swi_name` + live `handler_addr`
     - Entry arguments `r0..r3`
     - Active task snapshot (`kb_CurrentTask` item ID and name, if detected)
   - Must follow the `Rewind` mark discipline of `TdoSystemCapture` and
     `TdoVideoObserver` so speculative runs never publish trace records.

---

## 4. Safety, Read-Only, and Determinism Bounds

1. **Purely passive reads:** Every inspection routine reads `&System<Tdo>`
   exclusively through side-effect-free peek primitives (`tdo_peek_word`,
   `tdo_peek_byte`, `tdo_registers`, `tdo_madam`). Inspection must **never**
   write RAM, mutate MADAM/CLIO/ARM registers, clear interrupt/abort latches,
   advance timers, or alter scheduler/bus state.
2. **Determinism:** No wall-clock time, no host RNG, no hash-map iteration order
   dependence (use `BTreeMap`/`BTreeSet` or deterministic traversal order) in
   either `top-core` or `top-session`.
3. **Address-space bounds:**
   - Struct pointers must be 4-byte aligned (16-byte aligned for `ItemNode`
     when validating `ItemTable` entries) and completely within fitted DRAM
     (`0x0000_0400 <= addr` and `addr + struct_size <= dram_size`, using checked
     addition to prevent 32-bit wraparound).
   - Free-block (`MEMFREENODE`) pointers in VRAM `MemList`s may additionally
     lie inside fitted VRAM (`vram_start <= addr` and
     `addr + 0x10 <= vram_start + vram_size`).
   - C-string pointers (`n_Name`, `kb_BootVolumeName`) may lie inside fitted
     DRAM (`0x0000_0400..dram_size`) or, when `ITEMNODE_CONSTANT_NAME` is set
     (or for ROM-backed strings), inside the 1 MiB ROM window
     (`0x0300_0000..=0x030F_FFFF`). Never read strings from MMIO/SlowBus/SPORT
     (`0x0310_0000..`).
4. **Cycle, corruption, and bound guards:**
   Every linked-list traversal and table walk must enforce hard deterministic
   limits and record explicit truncation/corruption diagnostics rather than
   panicking or looping indefinitely:
   - **Cycle detection:** Maintain a `BTreeSet<u32>` of visited node addresses
     per walk (or Floyd's tortoise-and-hare pointer check); abort that walk with
     a `CycleDetected` warning on repeat.
   - **Backward-link check:** Record a non-fatal `BrokenBacklink` warning if
     `node.n_Prev != expected_prev`.
   - **Hard caps (recommended defaults):**
     - `MAX_LIST_NODES = 1024` (tasks, folios, ports, messages, IOReqs,
       devices, mem headers, free chunks per list)
     - `MAX_ITEM_SLOTS = 4096` (architectural `MAX_ITEMS`, `item.c:50`)
     - `MAX_STRING_BYTES = 128` (stop at first NUL byte or cap; replace
       non-printable/non-UTF-8 bytes safely)
     - `MAX_MEMHDRS = 16`, `MAX_MEMLISTS_PER_OWNER = 16`,
       `MAX_PAGE_BITMAP_WORDS = 16` (512 pages max)
     - `MAX_SWI_TRACE_ENTRIES = 4096`
5. **Graceful multi-version degradation:**
   - Never guess fields beyond an object's `n_Size` or unverified pre-V24
     offsets.
   - Report detected `KernelVersion` (`version`, `revision`), `LayoutConfidence`
     (`ExactV24`, `PreV24Partial`, `UnknownVersion`), discovery path (`LowMem` /
     `SwiVector` / `Both`), and per-section warnings (`Truncated`, `CycleDetected`,
     `InvalidPointer`, `PreV24Fallback`).

---

## 5. Claims, Citations, and Confidence

| # | Claim | Citation | Confidence |
|---|---|---|---|
| 1 | DIPIR writes the loaded kernel AIF base address to `0x0000_0028` (`MAGIC_KERNELADR` / `SHERRY_ADDR`), and `KernelBase` is stored at `sherry_base + 0x100` (`sizeof(AIFHeader) + sizeof(_3DOBinHeader)`). | `ref: portfolio_os@bee7b0c8e4287083c73cb5497b658880c9e7af8e:src/dipir/dipir.h:24`, `src/dipir/cdromdipir.c:826,868`, `src/dipir/romsysinfo.c:30,64-65`, `src/kernel/startup.s:54-67` | `official (vendor source)` |
| 2 | Kernel startup installs `B newswi` at ARM SWI vector `0x0000_0008`, and `newswi` loads `KernelBase` into `r8` via PC-relative `LDR`. | `ref: portfolio_os@bee7b0c8e4287083c73cb5497b658880c9e7af8e:src/kernel/startup.s:24,229-231,322-335,588` | `official (vendor source)` |
| 3 | Structure alignment uses natural field alignment with 4-byte minimum struct alignment; `ItemNode` allocations are 16-byte aligned. | `ref: portfolio_os@bee7b0c8e4287083c73cb5497b658880c9e7af8e:src/includes/structs.i:106,120,246`, `src/kernel/folio.c:862-871`, `src/kernel/item.c:139,163` | `official (vendor source)` |
| 4 | `MinNode` (`0x08`), `NamelessNode` (`0x10`), `Node` (`0x14`), `ItemNode` (`0x24`), and overlapping 3-pointer `List` (`0x20`, forward sentinel `+0x18`, backward sentinel `+0x14`) layouts and flags. | Public Portfolio 2.5 SDK headers (`nodes.h`, `list.h`); `ref: portfolio_os@bee7b0c8e4287083c73cb5497b658880c9e7af8e:src/kernel/includes/nodes.h:22-126`, `src/kernel/includes/nodes.i:26-74`, `src/kernel/includes/list.h:26-91`, `src/kernel/includes/list.i:16-28` | `official` (public prefixes) / `official (vendor source)` |
| 5 | `ItemEntry` (`0x08`) and two-level `ItemTable` (32 blocks × 128 entries = 4096 max items, `MIN_ITEM=16`, `ITEM_GEN_MASK=0x7FFF_0000`, `ITEM_FLGS_MASK=0x0000_F000`, `ITEM_INDX_MASK=0x0000_0FFF`, free-list chaining in `ie_ItemInfo`). | `ref: portfolio_os@bee7b0c8e4287083c73cb5497b658880c9e7af8e:src/kernel/includes/item.h:79-88`, `src/kernel/item.c:49-299` | `official (vendor source)` |
| 6 | `Folio` (`0x70`) layout, negative user/SWI function vector indexing (`folio[-(f_MaxUserFunctions + 1 + swi)]`), and `KernelBase` (`0x11C` internal V24 / `0x118` public) layout and `KB_*` flags. | Public Portfolio 2.5 SDK headers (`folio.h`, `kernel.h`, `GetFolioFunc`, `KBV_*`); `ref: portfolio_os@bee7b0c8e4287083c73cb5497b658880c9e7af8e:src/kernel/includes/folio.h:50-115`, `src/kernel/includes/folio.i:16-24`, `src/kernel/includes/kernel.h:24-166`, `src/kernel/includes/kernel.i:16-86`, `src/kernel/folio.c:445-524,607-1015` | `official` (public prefixes/vectors) / `official (vendor source)` |
| 7 | `Task` (`0xE8` internal V24 / `0xDC` public) layout, `t_ThreadTask` thread/task distinction, `t_TasksLinkNode` (`+0xD4`) in `kb_Tasks`, stack limits (`+0x80` user, `+0x200` super), and user vs supervisor `Land()` saved register frame semantics. | Public Portfolio 2.5 SDK header (`task.h` public `0xDC` prefix); `ref: portfolio_os@bee7b0c8e4287083c73cb5497b658880c9e7af8e:src/kernel/includes/task.h:47-190`, `src/kernel/includes/task.i:17-88`, `src/kernel/task.c:224-236,766-950,1270-1475`, `src/kernel/startup.s:803-808,979-1047` | `official` (public prefix) / `official (vendor source)` |
| 8 | `MsgPort` (`0x50`) and `Message` (`0x44`) layouts, flags, and dual `msg_MsgPort` ownership/queue semantics. | Public Portfolio 2.5 SDK header (`msgport.h`); `ref: portfolio_os@bee7b0c8e4287083c73cb5497b658880c9e7af8e:src/kernel/includes/msgport.h:22-65`, `src/kernel/includes/msgport.i:16-45`, `src/kernel/ports.c:218-246,356-411` | `official` (public prefixes) / `official (vendor source)` |
| 9 | `IOBuf` (`0x08`), `IOInfo` (`0x20`), `IOReq` (base `0x70`), and `Device` (`0x70`) layouts, `io_Link` (`+0x24`) on `dev_IOReqs`, and `io_MsgItem` / `io_SigItem` completion semantics. | Public Portfolio 2.5 SDK headers (`io.h`, `device.h`); `ref: portfolio_os@bee7b0c8e4287083c73cb5497b658880c9e7af8e:src/kernel/includes/io.h:29-140`, `src/kernel/includes/io.i:16-67`, `src/kernel/includes/device.h:26-63`, `src/kernel/sendio.c:258-281,520-585` | `official` (public prefixes) / `official (vendor source)` |
| 10 | `MemHdr` (`0x38`), `MemList` (`0x34` V24 / `0x30` pre-Oct-1994), `MEMFREENODE` (`NamelessNode`, `0x10`, 16-byte aligned coalesced chunks), `MemTrack` (`0x10`), and `AvailMem` page-bitmap/free-list accounting. | Public Portfolio 2.5 SDK header (`mem.h`); `ref: portfolio_os@bee7b0c8e4287083c73cb5497b658880c9e7af8e:src/kernel/includes/mem.h:42-140`, `src/kernel/includes/mem.i:16-82`, `src/kernel/mem.c:340-384,576-811`, `src/kernel/allocmem.c:38-55,167-232,1825-1848`, `src/libs/c/availMem.c:116-218` | `official` (public prefixes) / `official (vendor source)` |
| 11 | SWI encoding (`imm24 == 0` -> `r12`, `folio = (swi >> 16) & 0xFF`, `idx = swi & 0xFF`, folio `0` split at `0x100`, Kernel = folio `1` `KERNELSWI = 0x10000`) and canonical SWI tables for Debugger (`0`), Kernel (`1`), Graphics (`2`), File (`3`), Audio (`4`), Math (`5`), plus 0-SWI folios (`9` International, Compression, JString). | Public Portfolio 2.5 SDK headers (`__swi` numbers in `kernel.h`, `graphics.h`, `filefunctions.h`, `audio.h`, `operamath.h`, `debug.h`); `ref: portfolio_os@bee7b0c8e4287083c73cb5497b658880c9e7af8e:src/kernel/startup.s:537-637`, `src/kernel/folio.c:607-756`, `src/graphics/intgraf.c:69-144`, `src/filesystem/FileFolio.c:248-265`, `src/audio/audiofolio/audio_folio.c:118-159`, `src/libs/operamath/mathfolio.c:35-162`, `src/debuggerfolio/folio/debuggerfolio.c:106-127`, `src/international/folio/international_folio.c:35-79`, `src/compression/folio/compression_folio.c:15-39`, `src/jstring/folio/jstring_folio.c:16-49` | `official` (public `__swi` numbers) / `official (vendor source)` |
| 12 | `DiscOs` version numbering across Portfolio 1.0 (`20.1`) through 1.4 (`23.10`) and V24/2.5 (`24.x`), plus V24 additions (`FindAndOpenItem`, `DoIO`, `SampleSystemTime`, `SetExitStatus`, `WaitPort`, `WaitIO`, `Print3DOHeader`, `SetSystemState`, `MEMTYPE_TRACKSIZE`, demand-loading). | `ref: portfolio_os@bee7b0c8e4287083c73cb5497b658880c9e7af8e:src/kernel/includes/sherryvers.h:57-79`, `src/kernel/KernelChangeLog.doc:1-400`, `src/kernel/KernelReleaseNotes.doc:214-379`, `src/kernel/includes/sysstate.h:49` | `official (vendor source)` |

---

## 6. Divergences and Version Notes

1. **Kernel folio number is `0x01`, not `0x00`:** High-level summaries sometimes
   describe Kernel as folio `0`, whereas Portfolio assigns `NST_KERNEL = 1`
   (`KERNELSWI = 0x10000`) and reserves folio `0` (`DEBUGGERNODE`) for ARM
   system SWIs (`0x0000..0x00FF`) and the optional Debugger Folio (`0x0100+`).
2. **`SetSystemState` (`KERNELSWI + 43`):** Declared in `sysstate.h:49`
   (Nov 15, 1994) and implemented in `sysstate.c`, but not yet wired into
   `KernelFunctions[]` in `folio.c` Rev 1.167 (Nov 9, 1994, where
   `f_MaxSwiFunctions = 43` covers `0..=42`). Dynamic range checking against
   live `f_MaxSwiFunctions` handles both builds cleanly (`U-1081`).
3. **`MemList` size (`0x30` vs `0x34`):** `mem.i` (Oct 12, 1994) predates the
   Oct 31, 1994 addition of `meml_AlignedTrackSize` in `mem.h:138`. Gating
   offset `+0x30` on `meml_n.n_Size >= 0x34` handles both layouts without
   over-reading.
4. **Portfolio's own `items.c` audio SWI name array:** `src/app/other/items.c:643-681`
   accidentally lists audio SWI names in reverse order relative to runtime
   indices; `audio_folio.c:118-159` and `audio.h:433-511` are authoritative.
5. **Pre-V24 (Portfolio 1.0–1.4 / stock FZ-1 ROM-app) struct & SWI deltas:**
   Pinned vendor source represents Portfolio V24/2.5 (late 1994 / early 1995).
   Exact struct field offsets and SWI slot counts in earlier shipped V20–V23
   retail kernels remain unverified and are tracked in `U-1080`, `U-1081`, and
   `U-1082`.

---

## 7. Open Questions

- Pre-V24 (Portfolio 1.0–1.4 / V20–V23 and stock FZ-1 ROM-app) exact field
  offsets for `KernelBase`, `Task`, `MsgPort`, `Message`, `IOReq`, `MemList`,
  and `Folio` → [`docs/unknowns/U-1080-tdo-portfolio-pre-v24-struct-layouts.md`](../unknowns/U-1080-tdo-portfolio-pre-v24-struct-layouts.md)
- Pre-V24 and post-Nov-1994 SWI table deltas (including `SetSystemState`
  `0x1002B` and unlisted system folios `6`, `7`, `8`, `10`, `15`) →
  [`docs/unknowns/U-1081-tdo-portfolio-pre-v24-swi-deltas.md`](../unknowns/U-1081-tdo-portfolio-pre-v24-swi-deltas.md)
- Low-memory handoff pointer availability (`0x0000_0028` `MAGIC_KERNELADR` and
  ROM sysinfo/debugger hooks) across stock FZ-1, FZ-10, GoldStar, and Sanyo
  ROM revisions and ROM-app mode →
  [`docs/unknowns/U-1082-tdo-portfolio-lowmem-rom-versions.md`](../unknowns/U-1082-tdo-portfolio-lowmem-rom-versions.md)

---

## 8. Test Expectations (Stage 2)

All Stage 2 tests are pure Rust unit/integration tests using synthetic big-endian
DRAM fixtures (no ROM, BIOS, or disc bytes committed):

1. **Zero false positives (`official (vendor source)`):** Zeroed DRAM, random
   noise DRAM, active reset-overlay ROM shadow, partial pre-`InitItemTable`
   boot state, and bogus `0x0000_0028` / `0x0000_0008` vectors all return
   `NotDetected`.
2. **`KernelBase` discovery parity:** Both Path A (`0x0000_0028` + `+0x100`)
   and Path B (`0x0000_0008` `B newswi` + `LDR r8, [pc, #-imm12]`, plus
   chained `LDR pc, [pc, #+imm12]`) resolve `KernelBase` independently and agree
   when both are present.
3. **Full synthetic Portfolio V24 snapshot:** Populated `KernelBase`,
   two-level `ItemTable` (including generation mismatch and free-list slots),
   `Folio` list with negative user/SWI vectors, `Task` (running, ready, waiting,
   user-mode vs supervisor `Land()` frame, parent task + child thread),
   `MsgPort` + `Message` (standard, small, buffered), `Device` + `IOReq`
   (message-notified vs `SIGF_IODONE`-notified), and `MemHdr` / `MemList` /
   `MEMFREENODE` (DRAM + VRAM Bank 1) decode to exact expected snapshots.
4. **Pre-V24 graceful degradation:** Truncated `KernelBase` (`n_Size = 0x114`,
   no `kb_Tasks`) and `MemList` (`n_Size = 0x30`, no `meml_AlignedTrackSize`)
   with `n_Version = 20` report `PreV24Partial` and recover tasks from
   `kb_CurrentTask` + `kb_TaskReadyQ` + `kb_TaskWaitQ`.
5. **Cycle and corruption resilience:** Self-loop, 2-node cycle, out-of-bounds
   pointer, unaligned pointer, unterminated string, and oversized list (`> 1024`
   nodes) terminate deterministically within bounded steps and emit structured
   warnings without panicking.
6. **SWI decoding and tracing:** Covers `imm24 == 0` (`r12` fallback),
   folio `0x00` (`0x0010`, `0x0011`, `0x0101`, `0x010A`), Kernel `0x10000..=0x1002A`,
   Graphics/File/Audio/Math canonical tables, dynamic folio `>= 16` live name
   and vector resolution, `SetFunction`-patched handler address visibility, and
   `Rewind` rollback parity.
7. **Passivity and determinism:** Capturing a full OS snapshot leaves the
   `System<Tdo>` state digest bit-identical to an uninspected run.
