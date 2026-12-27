<!-- SPDX-License-Identifier: MPL-2.0 -->
# Apple Pippin: achievements and cheats applicability note (`P-11`)

- **Date:** 2026-12-27
- **Epic:** #2815 (plan ticket `P-11`, depends on `P-1`)
- **Related documents:** [plan.md](plan.md), [README.md](README.md),
  [disc-layout.md](disc-layout.md),
  [docs/compatibility/pippin.md](../../compatibility/pippin.md),
  [ADR-0005](../../adr/0005-presentation-enhancement-integrity.md) (§10),
  [ADR-0022](../../adr/0022-retroachievements.md),
  [ADR-0058](../../adr/0058-pippin-family.md)
- **Status:** Normative applicability note and future contract. No code changes
  in `P-11`.

## 1. Decision in brief

1. **RetroAchievements: not applicable / disabled today.** Upstream
   `RetroAchievements/rcheevos` `v12.5.0` defines **no console ID**
   (`crates/top-rcheevos/vendor/rcheevos/include/rc_consoles.h:14-102`),
   **no memory region table**
   (`crates/top-rcheevos/vendor/rcheevos/src/rcheevos/consoleinfo.c:1049`), and
   **no disc-hashing rule**
   (`crates/top-rcheevos/vendor/rcheevos/src/rhash/hash.c:1406`) for Apple
   Pippin (the only Apple entry is `RC_CONSOLE_APPLE_II = 38`). Accordingly,
   `top-host-api::AchievementConsole` has no Pippin variant and
   `top-session::PippinSession` does not implement `AchievementMemory`.
2. **Cheats: not implemented today (`cheats=None`).** Pippin has no cartridge
   slot and no period cheat device (no Game Genie, no Pro Action Replay).
   Media is read-only CD-ROM and the 4 MiB Macintosh Toolbox ROM is never
   patched (plan D5, D6). `top-cheats` has no `System::Pippin` variant and
   `apps/top-app/tests/families/pippin.txt:7` records `cheats=None`.
3. **Architectural constraint:** Unlike flat-RAM consoles, Pippin boots Classic
   Mac OS (System 7.5.2) on a PowerPC 603 with virtual memory (`MSR[IR]` /
   `MSR[DR]`), non-contiguous physical RAM bank windows (`0`–`16 MiB` optional
   expansion), and dynamic Memory Manager heap relocation. Any future
   RetroAchievements or RAM-cheat design must account for these OS and MMU
   constraints explicitly rather than assuming fixed RAM offsets.

## 2. Why Macintosh-derived virtual memory and System 7.5.2 constrain achievements and cheats

### 2.1 Physical vs. logical (effective) addressing on the PowerPC 603 MMU

The PowerPC 603 translates instruction fetches and data accesses independently
when `MSR[IR]` or `MSR[DR]` is enabled, consulting 4 IBAT / 4 DBAT pairs first
and then 16 segment registers plus software-loaded 64-entry two-way TLBs
(`ITLB`/`DTLB` miss vectors `0x1000`, `0x1100`, `0x1200`; `tlbld` / `tlbli`).
See `crates/top-session/src/pippin/debug.rs:85-129` for TopEmu's passive
translation path.

This creates a fundamental mismatch with flat-memory achievement and cheat
engines:

- **`rcheevos` (`rc_memory_region_t`) and `top-cheats` expect one linear,
  static address space** indexed by a 32-bit offset at each frame cut.
- Once the NanoKernel and System 7.5.2 enable `MSR[DR]`, a contiguous logical
  buffer in a guest application (such as an `ApplZone` handle, A5 global area,
  or stack frame) is not guaranteed to map to contiguous physical RAM bytes or
  to stay at the same physical page across launches.
- Conversely, reading or writing by **effective address** requires consulting
  the 603's current `MSR[DR]`, DBATs, segment registers, and software TLB. On a
  603, an entry absent from the 64-entry DTLB is a TLB miss (the CPU does not
  walk the hashed page table in hardware; guest miss handlers do). A passive
  evaluator or cheat engine **must never** trigger a guest TLB miss exception
  or mutate TLB LRU/miss registers (`DMISS`/`DCMP`/`HASH1`/`HASH2`/`RPA`), so
  any logical-address lookup can legitimately fail as unmapped on a cold TLB
  entry even when the guest page exists in the hashed page table.

### 2.2 System 7.5.2 dynamic heap relocation and mixed 68k/PowerPC execution

Secondary documentation reports that retail Pippin discs boot a stripped-down
Macintosh System 7.5.2 System Folder and launch Macintosh applications
([README.md](README.md#1-what-the-machine-is),
[disc-layout.md](disc-layout.md#1-overall-disc-layout); `secondary`,
unverified on retail media) atop a 4 MiB PowerPC Macintosh Toolbox ROM with a
68LC040 user-mode emulator ([README.md](README.md#1-what-the-machine-is);
`secondary`). Under Classic Mac OS, documented in Apple's *Inside Macintosh*
and inspected passively by `crates/top-session/src/pippin/debug/mac.rs:1-66`
(`official` for OS structure definitions):

- Fixed low-memory globals (`0x0000..0x1DFF`) hold OS pointers (`MemTop`,
  `BufPtr`, `HeapEnd`, `TheZone`, `ApplLimit`, `SysZone`, `ApplZone`,
  `CurrentA5`, `CurStackBase`, `OSTable`, `ToolTable`), not game-specific
  variables.
- Application data lives in **Memory Manager heap zones** (`SysZone`,
  `ApplZone`, `TheZone`) using 24-bit, 32-bit, or Modern Memory Manager
  (`heapType & 0x02 != 0`) block headers, plus the A5 world and stack.
- Relocatable blocks (`Handle` → master pointer → block payload) move in memory
  whenever the Memory Manager compacts or purges a zone (`_CompactMem`,
  `_PurgeMem`, `_MoveHHi`).
- Even non-relocatable pointers and A5-world bases can shift across launches
  (inferred from Classic Mac OS memory management; unverified on Pippin retail
  media):
  - Across discs, where each bootable disc supplies its own System Folder
    (`secondary`, [README.md](README.md#1-what-the-machine-is)) and may load
    different extensions or drivers;
  - Across ROM revisions (`golden-master`, `1.0`, `1.2`, `1.3`), which may
    produce different system-heap and Toolbox memory footprints;
  - Across installed memory sizes (`pippin.expansion`: `none`, `2mib`, `4mib`,
    `8mib`, `16mib`), which change available physical RAM and therefore shift
    high-memory boundaries (`MemTop`, `BufPtr`, `ApplLimit`, and stack/A5
    placement).

**Practical impact:**

- **Static RAM cheat codes (`ADDRESS:VALUE`)** are fragile across ROM
  revisions, memory expansion settings, and even separate boots of the same
  disc whenever game state lives inside a relocatable handle or dynamically
  sized heap zone.
- **RetroAchievements logic** cannot rely on fixed flat addresses for most
  application state. It would require multi-level pointer chains (`AddAddress`)
  starting from stable low-memory anchors (such as `CurrentA5` or `ApplZone`)
  and dereferencing master pointers—which only works if the exposed RA address
  space matches the exact 32-bit pointer domain those guest pointers target,
  and still breaks whenever a relocatable block is purged or its layout depends
  on undocumented Modern Memory Manager internals.
- **Code patching in RAM is unsafe:** the PowerPC 603 has separate 8 KiB
  instruction and data caches (`icbi`, `manual` in
  [README.md](README.md#21-processor)), and if the guest ROM's 68k emulator
  retains cached/translated state in RAM (inferred from PowerPC Macintosh
  68k-emulator behaviour; unverified on Pippin retail ROMs), overwriting RAM
  bytes from outside the CPU does not guarantee coherent code modification.

### 2.3 Sparse physical RAM banks and Memory Expansion (2–16 MiB)

In `top-pippin` (`crates/top-pippin/src/map.rs:6-170`,
`crates/top-pippin/src/model.rs:1-84`, `crates/top-pippin/src/memory.rs:45-111`),
physical RAM is arranged into four 16 MiB Aspen bank windows, separate from the
1 MiB frame buffer:

| Physical window | Bank | Atmark (`none`) | `+2mib` | `+4mib` | `+8mib` | `+16mib` |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| `0x0000_0000..=0x00FF_FFFF` | 0 (board) | 4 MiB | 4 MiB | 4 MiB | 4 MiB | 4 MiB |
| `0x0100_0000..=0x01FF_FFFF` | 1 (board) | 1 MiB | 1 MiB | 1 MiB | 1 MiB | 1 MiB |
| `0x0200_0000..=0x02FF_FFFF` | 2 (module) | 0 | 1 MiB | 4 MiB | 8 MiB | 16 MiB |
| `0x0300_0000..=0x03FF_FFFF` | 3 (module) | 0 | 1 MiB | 0 | 0 | 0 |
| **Main RAM total** | 0–3 | **5 MiB** | **7 MiB** | **9 MiB** | **13 MiB** | **21 MiB** |
| `0xF000_0000..=0xF00F_FFFF` | Video | 1 MiB | 1 MiB | 1 MiB | 1 MiB | 1 MiB |

(@WORLD and KMP 2000 on-board bank layouts remain open in
[U-5022](../../unknowns/U-5022-pippin-ram-per-model.md); secondary sources cite
a 32 MB chipset ceiling and 37 MB OS ceiling in [README.md](README.md#22-memory).)

Two layout facts matter directly for any future memory map:

1. **Physical windows are sparse, while `Memory::ram()` is packed.** Inside
   each 16 MiB window, addresses above the fitted bank size decode to
   `Region::BankHole` except for the ROM sizing probe aliases at window offsets
   `0x40_0000`, `0xC0_0000`, and `0xC0_1000` (`map::bank_alias`, `U-5022`).
   Inside `top-pippin`, `Memory::ram()` packs only the installed banks densely
   into one `MemBlock`. A future RA memory map or cheat validator must never
   conflate packed `MemBlock` offsets with sparse physical bus addresses.
2. **Expansion size changes the valid RAM extent.** A cheat or achievement
   referencing bank 2 (`0x0200_0000..`) or bank 3 (`0x0300_0000..`) is out of
   bounds on a stock Atmark (`pippin.expansion = none`). Just as `top-cheats`
   validates optional SRAM against the mounted board on SNES, NES, and Virtual
   Boy, any future Pippin map must validate against the active launch's fitted
   banks rather than silently aliasing or extending RAM.

### 2.4 Big-endian byte order

Both the PowerPC 603 (in Pippin's big-endian mode) and the ROM's 68LC040
emulator store multi-byte integers **big-endian** in `Memory::ram()`. Any
future `top-cheats` word patch must write big-endian bytes, and any future
`AchievementMemory` implementation must specify its exact byte-order rule
against upstream `rcheevos` conformance tests (avoiding silent endianness
mismatches of the kind settled for 68000 consoles in
[U-0082](../../unknowns/U-0082-ra-md-achievement-byte-order.md)).

### 2.5 Disc identity and ROM authentication

Pippin library identification (`top_disc::hfs::volume`,
`crates/top-content/src/disc/family.rs:824-828`) identifies discs by reading
the Apple Partition Map, bootable `Apple_HFS` volume, and Pippin MDB trailer
(`0x1F8..=0x1FF`). Meanwhile, retail ROMs `1.0` and `1.2` authenticate the boot
HFS volume using an RSA-360 / MD5 chunk-sampling check ([disc-layout.md](disc-layout.md#5-authentication-file-layout-and-verification-summary),
[U-5082](../../unknowns/U-5082-pippin-disc-authentication.md)).

- Soft-patching or altering a retail disc's HFS volume breaks boot under ROM
  `1.0` / `1.2` (or fails intermittently depending on which 5 random chunks the
  ROM samples).
- Per [ADR-0005](../../adr/0005-presentation-enhancement-integrity.md) §10.5
  and [ADR-0022](../../adr/0022-retroachievements.md) §4.2, any future
  achievement hashing must hash the **resolved** disc content and never allow a
  modified disc to inherit an unmodified disc's achievement set.

## 3. Integrity gate policy (`Hardcore`, `Ranked`, `Verify`)

TopEmu enforces one uniform integrity gate across all families
([ADR-0005](../../adr/0005-presentation-enhancement-integrity.md) §10,
[ADR-0022](../../adr/0022-retroachievements.md) §5):

| Claim | Current Pippin status | Governing rules |
| --- | --- | --- |
| `Hardcore` | **Unavailable** (no RA console ID, no `AchievementMemory`, no RAdmin approval) | If ever enabled: confirmed frame cuts only; cold boot on Casual→Hardcore (`RC_CLIENT_EVENT_RESET`); non-silent refusal of user state loads, rewind, cheats, memory edits, debugger probes (`P-6`–`P-9` detached before entry), slow motion, frame advance, run-ahead ([U-3201](../../unknowns/U-3201-ra-hardcore-run-ahead-policy.md)), and machine-altering options; pause gated by `rc_client_can_pause`. |
| `Ranked` | **Unavailable** (no netplay transport or integrity gate wired on `PippinSession` yet) | Same purity and pace rules as `Hardcore`, using confirmed peer inputs; any desync or foreign state load ends the claim. |
| `Verify` | **Deterministic replay foundation present (`M-12`)** (`CAPS.determinism_claim = true`, TOPM replay checks state hashes and AV digests); full `IntegrityClaim` session gate wiring remains future work | Headless replay from power-on (or reproducible checkpoint) with sealed movie input; pace unrestricted; passive trace-only inspection allowed (`Verify` exception in ADR-0005 §10.2); `MachineAltering` entries (including any future cheats) unconditionally refused. |

Specific Pippin launch items under ADR-0005 §10.3 & §10.5:

- **`pippin.expansion` (`EnhancementClass::Configuration`, `takes_effect_on_load: true`,
  `crates/top-session/src/pippin/mod.rs:493-521`):** Admitted as configuration
  and recorded in launch identity (and savestate bank layout, so a loaded state
  cannot resize RAM). Under any future `Hardcore` eligibility rule, RA or
  TopEmu may restrict Hardcore to stock memory (`none`) if expanded RAM alters
  gameplay timing or memory layout.
- **`pippin.rom` revision (`golden-master`, `1.0`, `1.2`, `1.3`):** Recorded by
  exact SHA-1 in launch and movie identity (`crates/top-runtime/src/family/pippin/replay.rs`).
  Any future `Hardcore` eligibility rule must state explicitly which ROM
  revisions are admitted (for example, whether non-authenticating `1.3` or
  pre-release `golden-master` images are permitted).
- **Console-owned durable storage (128 KiB flash, 256 B Cuda PRAM, RTC):**
  Shared across discs on the console (`SaveOwner::Console`,
  `crates/top-runtime/src/family/pippin.rs:75-100`). Initial durable bytes and
  clock origin are recorded in epoch/movie evidence (ADR-0005 §10.5). As on
  every other family, pre-existing save files prepared outside Hardcore are
  governed by the achievement set's logic (ADR-0005 §10.7).
- **Debugger (`P-6`–`P-9`):** `PippinSession::probe()` currently exposes
  read-only inspection (`editable_spaces()` is empty; `Probe::write` returns
  `Err(DebugError::Unsupported)`). Under `Hardcore` and `Ranked`, attaching any
  probe or memory viewer must still be refused per ADR-0005 §10.3.
- **Any future cheats:** Installing any non-empty cheat set (even a single-byte
  RAM patch) counts as `MachineAltering` / outside write in the session
  integrity gate (`crates/top-cheats/src/lib.rs:36-41`). While `Hardcore`,
  `Ranked`, or `Verify` is active, any request to install or enable cheats must
  be refused non-silently without altering the active epoch (ADR-0005 §10.2
  item 4, §10.3). A cheat active *before* entering a claim taints session
  provenance, so entering any claim must force a clean cold boot with cheats
  unloaded (ADR-0005 §10.2 item 2).

## 4. Concrete contract for future support

No code should be added to `top-cheats`, `top-host-api`, `top-rcheevos`, or
`top-session::pippin` for Pippin achievements or cheats until the prerequisites
below are satisfied.

### 4.1 Future RetroAchievements contract

1. **Upstream specification first:** Wait for an official `RC_CONSOLE_*` ID,
   `rc_console_memory_regions` definition, and `rc_hash` APM/HFS disc hashing
   specification in `RetroAchievements/rcheevos`. Do **not** invent a private
   console ID or map Pippin onto `RC_CONSOLE_APPLE_II` (`38`) or another
   system's ID.
2. **Verified retail boot:** Complete retail ROM boot milestones (`M-4`–`M-9`)
   and desktop launch (`P-2`), and resolve bank-layout unknowns (`U-5022`) and
   RAdmin Hardcore approval ([ADR-0022](../../adr/0022-retroachievements.md)
   §6.2).
3. **Side-effect-free `AchievementMemory`:** Implement `AchievementMemory` on
   `PippinSession` in `#![no_std]` `top-session` (zero dependency on
   `top-rcheevos` or `top-achievements`), matching the exact upstream memory
   map and byte order. Reads must occur only at confirmed frame cuts, must
   never mutate guest RAM, TLB LRU/miss registers, or device registers, and
   must stop cleanly at `Region::BankHole`, unmapped banks, or end-of-map
   boundaries (following the passive read discipline of
   `crates/top-session/src/pippin/debug.rs:193-214`).
4. **Full integrity gate wiring:** Wire `IntegrityClaim` (`Hardcore`, `Ranked`,
   `Verify`) into `PippinSession` so debugger probes, state loads, rewind,
   frame advance, slow motion, and cheats are refused non-silently, and launch
   evidence records ROM SHA-1, model, `pippin.expansion`, disc fingerprint(s),
   flash/PRAM digests, and clock origin.
5. **Conformance tests:** Add `rc_libretro_memory_init` and synthetic APM/HFS
   `rc_hash` conformance tests under `crates/top-rcheevos/tests/`, plus Gate P
   matrix tests in `crates/top-session/src/pippin/`.

### 4.2 Future RAM cheats contract

If a future ticket adds local (non-Hardcore) RAM cheats for Pippin:

1. **Accepted and refused code kinds:**
   - **Accept** `Kind::Ram` (`ADDRESS:VALUE` in hex, supporting byte and
     aligned big-endian 16-bit halfword; optionally aligned big-endian 32-bit
     word if `top-cheats` extends `Patch` for 32-bit platforms).
   - **Refuse** `Kind::GameGenie`, `Kind::Par`, and `Kind::Rom` (no cartridge
     code hardware; ROM is never patched per D5/D6; discs are read-only).
2. **Explicit address domain (never ambiguous):**
   - **Canonical physical RAM (required baseline):** Check bank bounds
     explicitly against the running console's fitted banks
     (`bank < BANKS && (address % BANK_WINDOW) < banks[bank]`) in addition to
     `top_pippin::map::decode`—because `decode` also returns `Region::Ram` for
     the ROM sizing probe aliases at window offsets `0x40_0000`, `0xC0_0000`,
     and `0xC0_1000` (`crates/top-pippin/src/map.rs:123-170`). Permit writes
     **only** inside canonical fitted bank ranges (excluding `Region::BankHole`,
     those sizing aliases, ROM `0xFFC0_0000..`, flash `0x4000_0000..`, frame
     buffer `0xF000_0000..` unless explicitly opted in, and all MMIO devices).
     Refuse any multi-byte write that crosses a bank boundary (matching
     `Memory::region`).
   - **Effective/logical RAM (optional later extension, distinct syntax or
     explicit space tag):** If ever added to handle System 7.5.2 virtual
     memory, translate passively via the 603 MMU at field start without
     touching TLB state or raising guest exceptions; skip/report cleanly if the
     page is not currently translated or resolves outside writable RAM.
     Document clearly in UI and compatibility docs that System 7.5.2 heap
     relocation means static logical addresses are not stable across
     compactions or memory configurations.
3. **Layering, determinism, and savestates:**
   - Keep `top-core`, `top-pippin`, and `top-machine-pippin` completely free of
     cheat code. Parsing and static validation belong in `top-cheats`; active
     application belongs in `top-session::PippinSession`.
   - Apply RAM patches once per field at field start before guest execution
     through the normal `MemBlock` write barrier. Never serialize cheats into
     savestate images (matching `crates/top-cheats/src/lib.rs:25-41`).
   - Enforce ADR-0005 §10.2–§10.3: refuse any request to install or enable
     cheats while `Hardcore`, `Ranked`, or `Verify` is active (leaving the
     active epoch untouched), and treat any cheat active prior to entry as
     session taint requiring a clean cold boot with cheats unloaded.
   - Bind games-index cheat entries (`cheats-v1.schema.json`) to the verified
     disc fingerprint, and record the required `pippin.rom` revision and
     `pippin.expansion` size when a code depends on OS/heap placement.

## 5. References

- `crates/top-rcheevos/vendor/rcheevos/include/rc_consoles.h:14-102`,
  `crates/top-rcheevos/vendor/rcheevos/src/rcheevos/consoleinfo.c:1049`, and
  `crates/top-rcheevos/vendor/rcheevos/src/rhash/hash.c:1406` — `rcheevos`
  `v12.5.0` console IDs, memory region dispatch, and buffer hashing (no Pippin
  entry; `RC_CONSOLE_APPLE_II = 38`).
- `crates/top-host-api/src/achievements.rs:13-88` — `AchievementConsole` and
  `AchievementMemory` contract.
- `crates/top-cheats/src/lib.rs:1-41,242-390` — cheat engine determinism,
  savestate separation, integrity tainting, and supported systems/kinds.
- `crates/top-pippin/src/map.rs:6-170`, `crates/top-pippin/src/model.rs:1-84`,
  `crates/top-pippin/src/memory.rs:45-111` — Aspen physical RAM bank windows,
  `2`/`4`/`8`/`16 MiB` expansion layout, sizing aliases, and frame buffer.
- `crates/top-content/src/disc/family.rs:824-828` — `top_disc::hfs::volume`
  read-only identification requiring bootable HFS + Pippin MDB trailer.
- `crates/top-session/src/pippin/mod.rs:69-76,493-556` — `PippinSession`
  capabilities, `pippin.expansion` (`EnhancementClass::Configuration`), and
  empty `MemoryMap`.
- `crates/top-session/src/pippin/debug.rs:85-129,193-214,380-388` — passive 603
  MMU translation and read-only `Probe` discipline.
- `crates/top-session/src/pippin/debug/mac.rs:1-66` — Classic Mac OS low-memory
  globals, trap tables, and 24-bit/32-bit/Modern Memory Manager heap zones.
- `crates/top-runtime/src/family/pippin.rs:53-100` — `pippin.rom`, console
  flash, parameter RAM, and Cuda RTC ownership.
- `apps/top-app/tests/families/pippin.txt:1-7` — family declaration
  (`apple.pippin`, `PIP`, `cheats=None`).
- [ADR-0005](../../adr/0005-presentation-enhancement-integrity.md) (§10),
  [ADR-0022](../../adr/0022-retroachievements.md),
  [ADR-0058](../../adr/0058-pippin-family.md),
  [U-5022](../../unknowns/U-5022-pippin-ram-per-model.md),
  [U-5082](../../unknowns/U-5082-pippin-disc-authentication.md).
