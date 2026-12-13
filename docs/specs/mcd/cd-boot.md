<!-- SPDX-License-Identifier: MPL-2.0 -->
# Spec — Mega CD disc boot (Mode 2) to the BIOS menu

- System / chip: `mcd` / Mega CD attached to a Mega Drive, booting from the CD side (Mode 2)
- Status: draft (milestone M1 of the Mega CD plan)

Stage-one contract for milestone **M1: power on with the regional BIOS and
no disc, and reach the BIOS animation and control panel**. It adds only
what M1 needs on top of the existing specs. The
[gate array](gate-array.md) owns addresses, lanes, registers, Word RAM,
PRG-RAM, interrupts and backup-RAM decode. The [drive spec](cd-drive.md)
owns CDD, CDC, CD-DA and subcode. [pcm.md](pcm.md) owns the RF5C164.
[mode1-attachment.md](mode1-attachment.md) owns the cartridge-boot profile.
Where this file restates one of their rules, it cites the section and
does not change it. The status audit
lists what exists today.

Reference choice follows [CLEAN-ROOM.md](../../process/CLEAN-ROOM.md):
Genesis Plus GX is the contract for Mega CD behaviour. ares, BlastEm and
MAME are the comparison set. Where GPGX and BlastEm agree against ares,
the row is `consensus`.

## Evidence key

| Key | Source |
|---|---|
| **GA**, **CD**, **P** | This repository's [gate-array.md](gate-array.md), [cd-drive.md](cd-drive.md) and [pcm.md](pcm.md), cited by section. Their own citations and confidence apply. |
| **H** | Sega *Mega-CD Hardware Manual* v1.0, printed pages (indexed in GA's evidence key). |
| **G** | ref: Genesis Plus GX@`2499cd3e3d1d8b7d0130d8b2825adb4cc608b2c0`, `core/cd_hw/{scd.c,cdd.c,cdc.c,cd_cart.c}`, `core/{genesis.c,loadrom.c,mem68k.c}` and `libretro/libretro.c`. Same commit as GA's G key. |
| **B** | ref: BlastEm@`1935a96634f89ff43ee43bcdbeb1d7257c70afdb` (libretro mirror), `{segacd.c,cdd_mcu.c,lc8951.c,genesis.c}`. Same commit as CD's B key. |
| **A** | ref: ares (archived ares reference fork)@`f14ca4059b788e1f8e57ccafa98d70b0bdfcb558`, `ares/md/mcd/{mcd.cpp,cdd.cpp,cdc.cpp}`. The fork does not change these files' Mega CD behaviour for the rows cited. GA/CD cite upstream ares@`1875ec6e`. |
| **TM** | crates/top-core/src/md/board.rs (`crates/top-core/src/md/board.rs`) §1.1 and [MD bus spec](../../../crates/top-core/src/md/board.rs) for the MD side of `/CART`. |
| **O** | Observation on corpus images by this research task, hashes only (§2). Records stored bytes, not hardware behaviour. |

MAME was not inspected for this file. Its Mega CD rows in GA remain the
only MAME evidence.

## 1. Boot select and the Main memory map

With no cartridge in the MD slot, `/CART` is high and the CD unit decodes
its expansion space at base **B = `$000000`** (Mode 2). With a cartridge
present, B = `$400000` (Mode 1). (GA §1, H pp. 5–8, 55–58 `official`.)
G selects the base the same way: B = 0 for a CD image, `$40` banks for a
cartridge with the CD attached (G `loadrom.c:719–733,764–781`;
`scd.c:1589–1592`).

M1 uses GA §1's Main-window table with B = 0. No new rule is needed:

| Main range | M1 contract | Evidence |
|---|---|---|
| `$000000–$01FFFF` | Boot ROM, read-only. Writes have no effect. Mirrors every `$40000` through `$1FFFFF` (with the PRG window below). | GA §1 (`official` + `consensus` for mirrors) |
| `$000070–$000073` | Level-4 (H-INT) autovector: high word and gate-array latch. §2. | GA §3 |
| `$020000–$03FFFF` | 128 KiB PRG-RAM bank under grant, mirrored with the ROM pair. | GA §§1, 3 |
| `$200000–$3FFFFF` | Word RAM, decoded by mode, mirrored every `$40000`. | GA §§1, 4 |
| `$400000–$7FFFFF` | Cartridge slot (`/CE0`), empty in M1. §3. | TM, GA §8 |
| `$A12000–$A120FF` | Gate-array registers, unchanged from Mode 1. | GA §2 |

The Mode 1 composition already resolves every one of these targets
through the C island. M1 changes only the base and the boot-ROM
aperture's mirror rule. Every crossing in the composition plan's table
keeps its resolution point (68000, Z80 bridge and VDP source DMA, with
the original master).

## 2. H-INT vector words in Mode 2

In Mode 2 the 68000 fetches its level-4 autovector from `$000070–$000073`,
which is the gate-array override location (B + `$70`). GA §3 and U-0222
record the dispute. The high word is either ROM data (G, Pi) or a forced
`$FFFF` (J, A). The low word is the `$A12006` latch, all ones at power-on
(H p. 58 `official`).

**O:** each of the four BIOS images below stores `$FFFF` at `$70`. For
these images the two high-word models give the same read. Each also
stores `$FD0C` at `$72`, which the gate-array latch replaces.

| Image (No-Intro name) | SHA-256 | Header region byte |
|---|---|---|
| Sega CD (USA) | `779b09a46c25ae2b1493e0ec7e1aaf4b5963aa2e13b3aa1378b2ce5ccccca2e9` | `U` |
| Mega-CD (Europe) | `16735df92fcc1d0fc6a1eced244867e95281c5006340926082b74e363e073dc4` | `E` |
| Mega-CD (Japan) (Rev A) | `ef286dc2a2f563f36f06c76c0e0628b3eadf18dd860d05f0cafa119f86f4fbdc` | `J` |
| Sega CD 2 (USA) | `fb477cdbf94c84424c2feca4fe40656d85393fe7b7b401911b45ad2eb991258c` | `U` |

Contract for M1:

- A **read** of `$000070` returns the ROM word in the non-strict profile.
  This is the same model choice as Mode 1 (`mod.rs::main_effect`,
  mode1-attachment.md H1). A read of `$000072` returns the latch.
- **Strict** mode stops with U-0222 only when the bound BIOS image's word
  at `$70` is not `$FFFF`, because only then do the two models disagree.
  For the four images above, strict mode does not stop on this read.
- The latch's power-on value is `$FFFF` (H p. 58 `official`; G writes all
  ones into its image at `scd.c:1801–1803`; A resets its 32-bit latch to
  all ones at `mcd.cpp:211–213`, `consensus`).

## 3. Cartridge slot, TMSS and `/DISK` in Mode 2

- **TMSS.** The overlay is enabled only while `/CART` is low. In Mode 2
  it is forced off and the boot ROM's own `"SEGA"` write unlocks the VDP
  on TMSS boards (TM §1.1, FC die model `single-source`). G applies TMSS
  only when the system is a plain MD (`genesis.c:307–313`). A Mode 2
  machine therefore needs no TMSS ROM. If a TMSS ROM is supplied, it stays
  unmapped.
- **Empty slot.** `$400000–$7FFFFF` reads float under the board's
  open-bus profile, and writes are discarded. This is the existing MD
  baseline for an empty external window (../../../crates/top-core/src/md/board.rs "Empty
  cartridge/expansion", `consensus` B/G). The backup RAM cartridge (GA §8)
  is out of M1 scope.
- **Cartridge reset.** G resets cartridge hardware only when booting
  from the cartridge (`genesis.c:284–288`). With an empty slot there is
  nothing to reset.
- **`/DISK`.** The version register reports the disk unit present (bit 5
  = 0), as already implemented for Mode 1 in H1 (../../../crates/top-core/src/md/board.rs line 161, Sega
  p. 72 `official`).

## 4. Power-on and reset

| Event | Effect on the CD side | Evidence |
|---|---|---|
| Cold power-on | GA §3 "Cold gate-array initialization": Sub held in reset with Main access to PRG bank 0; Word RAM 2M with Main ownership (`RET=1, DMNA=0`); IRQ enables zero; CDD control `$0100`. Main `$A12000` reads `$0002` (bus granted, SRES asserted) and `$A12002` reads `$0001`. | H pp. 20–25, 55–57 `official`; G `scd.c:1805–1856` (`$0002`, `$0001`, Sub reset and halt) |
| Sub start | The BIOS uploads the Sub program under grant, then releases SRES and SBRQ. Sub fetches its reset vectors from PRG-RAM `$000000–$000007`. | GA §3 (`official` + `consensus`) |
| MD front-panel reset (`/VRES`) in Mode 2 | **Resets the MD side only.** Main 68000, Z80/FM per the MD reset rules. The gate array, Sub CPU, PRG/Word RAM, BRAM, drive, CDC, PCM and the H-INT latch keep running state. The BIOS restarts at `$000000` and reinitializes the Sub through the normal protocol. | G `genesis.c:276–282` (CD hardware reset only on power-on, "FRES"); B `genesis.c:2106–2121` (soft reset touches 68000, Z80, YM only), `consensus`. A `mcd.cpp:207–227` resets the CD side except the vector latch, divergent. [U-0550](../../unknowns/U-0550-mcd-front-panel-reset-fanout.md) |
| Forced gate reset, SRES | Unchanged from GA §3. Main SRES/SBRQ writes in strict mode: §4.2. | GA §3 |
| Sub peripheral reset (RES0) | **Adopted after M1e**, §4.1: the ready bit reads 1 immediately, and the write resets the Sub-side peripherals listed there. | §4.1 |

The front-panel row changes no existing Mode 1 behaviour. In Mode 1 the
cartridge's code runs the same protocol.

### 4.1 Peripheral reset (RES0) and its ready bit (adopted after M1e)

The M1e trace shows all three
regional BIOSes writing `$00` to `$FF8001` and then polling bit 0. Today's
core holds the bit at 0 for 5,000,000 CD edges (the manual's ~100 ms).
The BIOS never got a 1 in time and repeated the reset. The references
agree on what the BIOS sees:

| Item | Contract (both non-strict profiles) | Evidence |
|---|---|---|
| Trigger | A Sub write that drives the low lane of `$FF8000` with bit 0 = 0 (byte write to `$FF8001`, or a word write). A write with bit 0 = 1 has no reset effect. | G `scd.c:833–841,1185–1196`, A `io-internal.cpp:196–199`, `consensus`. B starts its timer on a write of **1** (`segacd.c:799–804`), divergent. |
| Ready readback | Bit 0 of `$FF8001` reads **1** at every read, including the first read after a RES0 write. Bits 7–4 (version) read 0. | G `scd.c:590–595` ("always return 1") and `:1879`; A `io-internal.cpp:4–7`; `consensus`. B reads 1 except within 5,000,000 CD clocks after writing bit 0 = 1 (`segacd.c:19–20,703–708`). A BIOS RES0 write (`$00`) never opens B's window, so B also returns 1 to this BIOS. The manual's ~100 ms busy (H pp. 20–22, `official`) is not reproduced by any reference for a write of 0. |
| Reset fan-out | At the write's effect, reset: CDC mode/address register (`$FF8004` → 0); stopwatch (→ 0, restart its divider); timer reload and expiry (stopped); IRQ mask `$FF8032` (→ 0) and every pending Sub interrupt request; CDD control `$FF8036` (→ `$0100`: HOCK, DRS, DTS clear, D/M = 1); CDD status nibbles RS0–RS8 → 0 and RS9 → `$F`; CDD command nibbles → `$F`; CDC host data and DMA address readback → `$FFFF`; the CDD (drive state per §7, fader to full scale), the CDC (as its RESET register), the stamp ASIC (idle, registers cleared) and the PCM (pcm.md C4); the font and graphics registers `$FF804C–$FF8066` (→ 0); the subcode buffer and address. | G `scd.c:1858–1900` (`scd_reset(0)`), `single-source`. A resets only the drive (`mcd.cpp:221–226`). [U-0220](../../unknowns/U-0220-mcd-reset-fanout-and-res0-ready.md) |
| Kept | LED latch, memory mode `$FF8002` (WP, bank, MODE, DMNA, RET), communication flags and all sixteen mailbox words, PRG-RAM, Word RAM, BRAM, wave RAM (except through the PCM reset above), the H-INT vector latch, the Main-visible IFL2 bit, and the Sub CPU itself. | G clears none of these on RES0 (comment cites msu-md-sample for the mailboxes), `single-source`. |
| Main-visible IFL2 | Not cleared by RES0. A RES0 clears the Sub's pending level-2 request but leaves IFL2 at `$A12000` bit 8 as it was. Only a later level-2 IACK clears it. Keep the two as separate bits. | G keeps IFL2 in `regs[0].byte.h` (`scd_68k_irq_ack`, `scd.c:2363–2383`) apart from `scd.pending`, `single-source`. |

**Strict mode** keeps its existing RES0 stop (`Unknown::ResetFanout`,
U-0220) at the write. The ready-bit read is not a separate stop.

### 4.2 Main Sub-control writes in strict mode (U-0023 boundary)

The strict trace stops at field 4–5 on the BIOS's `bset` of SBRQ at
`$A12001`. At that point the Sub is held in reset and has run no
instruction. Strict currently stops on **any** change of the raw SRES or
SBRQ latch (`gate.rs::control_edge`). The references agree on the
observable result of this write:

- **Power-on SBRQ is 1.** G powers on with `$A12000` low byte `$02`
  (`scd.c:1805–1807`), B with `busreq = 1` (`segacd.c:1679–1680`),
  `consensus`. Today's `Gate::POWER` has `requested = false`, which
  turns the BIOS's no-op `bset` into a "change".
- **While SRES = 0 the Sub does not run, and Main has the PRG bus.** The
  grant bit reads 1 whatever SBRQ is written. G forces the status to
  `$02` on any write with bit 0 = 0 (`mem68k.c:738–744`, comment
  "verified on real hardware"). A Sub in STOP keeps the grant bit at 0
  (`mem68k.c:746–750`). B grants access while `reset` is
  asserted (`can_main_access_prog`, `segacd.c:1089`). GA §3 (B
  `hw-measured`) also says asserting reset requests the bus.
- **Both apply the write at its effect.** Neither models a grant
  latency (G `mem68k.c:710–752`, B `segacd.c:1394–1410`).

Contract for strict mode:

1. Compare **effective** state, not raw latches. Effective request =
   `SBRQ || !SRES`. Effective run = `SRES && !SBRQ`.
2. No stop when the effective state does not change. This covers the
   BIOS's SBRQ write while SRES = 0 and repeated identical writes.
3. No stop for a transition **into** "held" from "held" (SBRQ toggled
   while SRES = 0) or for **release** from held to run. Release timing is
   already exact: `exit_reset` and the Sub's next-edge sampling (5a,
   `sub_samples_a_coincident_sres_release_on_its_next_edge`).
4. **Keep the stop** (U-0023) when a write asks a **running** Sub for its
   bus or asserts SRES on it. Then the grant depends on the Sub's
   in-flight cycle and on STOP (B's STOP refusal is `hw-measured`, GA
   §3), and no reference models that latency.
5. INT2: a Main request with IEN2 set takes effect at the write, as G
   (`mem68k.c:684–707`) and B (`segacd.c:1396–1405`) do. The Sub samples
   the level through its IPL receiver. Strict stops only when the
   request coincides with a level-2 IACK (`SimultaneousWrite`, U-0124).
   Otherwise the BIOS's per-frame INT2 would stop strict at the next
   field.

Non-strict behaviour does not change. It already applies these writes at
their effect.

### 4.3 CFM/CFS handshake

The M1e stall shows Main writing CFM `$05` and polling CFS bit 6. These
flags are plain software latches. The existing contract (GA §§2, 5)
holds, with one lane correction for Main word writes:

| Access | Effect | Evidence |
|---|---|---|
| Main byte write to `$A1200E` **or** `$A1200F` | Writes CFM with the data byte. CFS is unaffected. | G `mem68k.c:929–934`, GA §2 (K `single-source`), `consensus` |
| Main **word** write to `$A1200E` | Writes CFM with **D7–0**. D15–8 are ignored. CFS is unaffected. | G `mem68k.c:1280–1286`, `single-source`. G's comment names a retail title (Mortal Kombat) that depends on it. **Amends** GA §2, which says D15–8 on the strength of K's lane expectations (`single-source`). H is `official` only for ownership. Per CLEAN-ROOM, the reference wins. A word-write probe goes on the hardware queue under [U-0224](../../unknowns/U-0224-mcd-comm-collision-window.md). Not on the M1 boot path: the BIOS uses byte writes. |
| Sub byte write to `$FF800E` **or** `$FF800F`, or a word write | Writes CFS (D7–0 of a word). CFM is unaffected. | G `scd.c:1074–1079,1440–1446` |
| Either CPU reads | `$xx0E` = CFM, `$xx0F` = CFS. No side effect. | G `mem68k.c:390–396`, GA §2 |
| Reset | RES0 keeps both (§4.1). Power-on clears both. | G `scd.c:1858–1865`, H pp. 20–25 |

Main waits for CFS bit 6, which the Sub BIOS sets after its own
initialization completes. In M1e the Sub never reaches that point
(§13), so the bit stays 0. The flag logic itself is not the fault.

## 5. Sub address space the BIOS needs

In M1 the Sub map must answer every canonical window in GA §1's Sub
table. Two windows exist only as stops today. Neither may be replaced by
an ignore-write or zero-read shim (mode1-attachment.md, "Stops that also
occur NON-STRICT").

### 5.1 Internal backup RAM (`$FE0000–$FEFFFF`)

The implementation contract is [backup-ram.md](backup-ram.md).

Implement GA §8 exactly:

- 8 KiB store. Low lane only: index = `(address mod $4000) div 2`, so the
  64 KiB window holds four aliases of the 16 KiB CPU span (K `hw-measured`
  via GA §8).
- Even-byte writes leave the store unchanged. A word write stores its
  low byte (G `scd.c:415–431`).
- High-lane read data: **`$FF`** in the non-strict profile (G
  `scd.c:399–413`, `single-source` reference contract; J returns zero).
  Strict mode stops with U-0223 on a high-lane **read**, never on a write.
- No wait states beyond the ordinary Sub cycle. Timing is not documented.
  The access uses the Sub bus like PRG-RAM and does not touch Word RAM
  arbitration.

**Persistence (project design).** The store is battery-backed and
belongs to the CD unit, not the disc. Its bytes are an effect-journal
persistence store in the C island (composition plan, "Backup RAM" row).

- One image per CD BIOS region (Japan, USA, Europe), shared by every
  disc booted with that region. This matches G's default
  (`libretro/libretro.c:1401–1406`, one file per region) and the physical unit.
  A per-disc option is a frontend setting for later.
- The file is the raw 8,192-byte store, byte *i* = store index *i*. No
  header, no byte swapping, no host-side filesystem formatting. G's
  frontend writes a formatted directory into a blank store
  (`libretro/libretro.c:1136–1149`). That is a frontend convenience. We keep
  storage bytes distinct from the software format (GA §8) and let the
  BIOS handle an unformatted store. Record in the M1 acceptance what the
  BIOS shows for a blank store.
- An absent file powers on as all zero bytes (G `scd.c:1786`, the
  reference fill). The physical fill of a never-written or battery-dead
  store is [U-0551](../../unknowns/U-0551-mcd-internal-bram-initial-content.md).
- A wrong-length file is rejected at load, with the length in the error.
  It is never truncated or padded.

### 5.2 RF5C164 (`$FF0000–$FF7FFF`)

The implementation contract is [pcm.md §M1c](pcm.md#m1c-implementation-contract).

Replace the wave-port fixture with the full chip specified in
[pcm.md](pcm.md): register file, eight voices, loop markers, pan/level,
wave RAM banking, the low-lane aperture with its documented image, and
PCM output into the board mix. CDC destination 4 keeps its existing
contract (CD "Host transfers", P1/P7/P10). The BIOS initializes the chip
during boot. Whether its own audio uses PCM voices is decided by the M1
trace, not assumed here. Either way games need the chip, and pcm.md is
already the reviewed contract.

### 5.3 Everything else

Gate registers, PRG-RAM, Word RAM, CDC, CDD, subcode and graphics keep
their current implementation and specs.

## 6. Expected first stops on the BIOS path

The real BIOS has never run on this core (audit). The table names the
existing stops a disc-less BIOS boot can plausibly hit. For each one it
gives the reference behaviour that the non-strict M1 profile adopts if
the trace actually reaches it. **Adopt a row only when the trace hits
it.** Record the hit (BIOS hash, first time, address, width, data) in the
M1 PR. A stop not in this table goes back to research. Strict mode keeps
every stop.

| Stop today (both profiles unless noted) | Reference behaviour to adopt on a hit | Evidence |
|---|---|---|
| CDC write to AR0 (SBOUT), `CdcDecode` | No effect on any modelled state. The selector stays at 0 (CD "CDC indexed port"). | G `cdc.c:574–747` (no case for AR0), `single-source`. B latches the byte and clears STBSY when SOUTEN is set (`lc8951.c:118–123`). A pushes it into a status FIFO (`cdc.cpp:202–210`). Wiring of the SBOUT channel stays U-0210. |
| CDC write to AR14, `CdcDecode` | No effect. The selector advances as for any other register 1–F. | G `cdc.c:740–748` (`default`), `single-source`. A treats it as LC89510 CTRL2 (`cdc.cpp:306–310`). CD says do not infer CTRL2. U-0210. |
| CDD command 0xA (track jump), `Cdd` | With a disc and the tray closed: report Paused, head unchanged, audio muted (D/M = 1). With the tray open: refuse it and keep state 5. With no disc and the tray closed: return the §7.1 no-disc reply, preserving RS1–RS8. The open/no-disc guards are adopted in M2e prior discussion. | G `cdd.c:2295–2307`, A `cdd.cpp:484–500` (no head movement), `consensus` for "no move". B moves the head (CD "Command and status space"). |
| CDD commands 5, B, E, F, `Cdd` | Leave the drive state unchanged and report it with the normal checksum. | G `cdd.c:2356–2361`, B `cdd_mcu.c:584–586`, `consensus`. A reports a command error (`cdd.cpp:515–516`). [U-0552](../../unknowns/U-0552-mcd-cdd-unassigned-commands.md) |
| CDD write while a command is sending, `Cdd` | No change. Keep the stop. This is a driver-protocol bug, not a BIOS path. Report it with the trace. | U-0019 |
| Fader write with DEF bits set, `Fader` | Store DEF. Apply no de-emphasis filter on the default LC7883 board. Gain is unaffected. | G `scd.c:1522–1527` (default board keeps bits 15..4 only), `single-source`. Filter response stays U-0212. |
| Fader write with gain above `$400`, `Fader` | Keep the stop. G treats bits 15..4 as a 12-bit volume, so a gain above unity is a G divergence from CD (SDM/H `official`). Report it if the BIOS does it. | CD "CD-DA and subcode" |
| Sub high-lane BRAM read (strict only) | §5.1. | U-0223 |

**M2e adoption.** prior discussion
adopts the 0xA row, including its open-tray and no-disc guards. Those guards
are an adopted model policy (`unknown` for hardware confirmation), following
the seek/scan admission boundaries and the §7.1 reply model. They do not
claim a new mechanism measurement. Strict mode keeps its CDD stop.

**Adopted after M1e** (trace mcd-m1e-bios-trace.md,
USA `f4f315ad…`, Europe `f891e0ea…`, Japan `4846f448…`). None of the
conditional rows above was hit. The trace, the diagnostic follow-up in §13.1 and the F8 re-run hit four
places that were not in this table:

| Hit (first time, BIOS) | Adopted | Section |
|---|---|---|
| Sub RES0 write `$FF8001 = $00`, then ready polled and read as 0 (non-strict, all three regions, first fields) | Ready reads 1 immediately; G fan-out. | §4.1 |
| Strict `InterruptLatency` on Main `bset` SBRQ at `$A12001` with Sub held in reset (USA/Europe MD tick 11,072,082, Japan 11,072,838) | Power-on SBRQ = 1; compare effective state; stop only on running-Sub transitions. | §4.2 |
| After the RES0 fix, the Sub re-initializes on its first accepted INT2, every two fields (diagnostic build, USA, §13.1) | Status packets before the first command after reset are all zero; the no-disc report and stop rules of §7.1. | §7.1 |
| F8 (implementation reference 656): Europe and Japan stop on U-0221, a Sub byte write to odd `$FF8031` (Europe field 83, Japan field 80) | The odd timer byte reloads like the even byte. Stopwatch byte reads and writes and the divider phase follow §14. | §14 |

Two Mode 2 behaviours need no new rule. The BIOS raises Sub IRQ2 from
its Main V-INT handler through `$A12000` (GA §6). Disc-less drive
polling runs through HOCK and IRQ4 every 1/75 s (CD "CDD mailbox").

## 7. Drive with no disc

M1 boots with an empty, closed tray. The power-on drive state is
"no disc" (RS0 = `$B`), as `cdd.rs` already models for an empty TOC
(CD "Command and status space"; G `cdd.c:224`, A `cdd.cpp:540`, B
`cdd_mcu.c:236`, `consensus`). With no disc:

- Commands that need media (3, 4, 7, 8, 9) leave the no-disc state and
  report it. This matches the existing CD table and G's rule that stop and
  close-tray return to "no disc" (`cdd.c:2102–2118,2310–2332`).
- Close tray (C) reports Stopped once, then no disc (G `single-source`,
  CD row C).
- Open tray (D) reports Tray open until a close.
- Tray state and media insertion are host events with a timestamp
  (composition plan, "Disc inputs"). M1 needs only "no disc, closed". The
  open/insert/close sequence is milestone M2.

### 7.1 CDD status packets the BIOS sees (adopted after M1e)

The status packet carries the **reply to the last command**. Later
exchanges can update its drive state. §13.1 shows how the pre-command
packet ends the BIOS re-initialization loop.

| Rule | Contract | Evidence |
|---|---|---|
| Before the first command | After power-on and after RES0, until the Sub completes a command (TC9 write), every exchange delivers RS0–RS8 = 0 and RS9 = `$F`. This is a valid checksum, and RS0 = 0 reads as "stopped". | G: status registers reset to 0/`$F` (`scd.c:1867–1876`) and changed only in `cdd_process` on the TC9 write (`scd.c:1539–1543`); B: "did not receive our first command so just send zeroes" (`cdd_mcu.c:379–381`); A: zeroed `status[]` plus `checksum()` at power (`cdd.cpp:714–724`), updated in `process()`. `consensus` |
| Status poll (TC0 = 0) with no disc | RS0 = `$B`. RS1–RS8 keep their previous values, which are zero after reset. Checksum recomputed. | G `cdd.c:2046–2060` (RS1–RS8 not updated when the drive is stopped or above Pause), A (`Idle` leaves `status[1..8]`), `consensus`. B reports its requested format (`$F` until a report request). |
| Stop (TC0 = 1) with no disc | Reply RS0 = 0 (stopped) with RS1–RS8 = 0 once. The next reply is no disc (RS0 = `$B`). | G `cdd.c:2102–2118` (stop reply, then the drive state is no-disc), `single-source`. |
| Report request (TC0 = 2) with no disc | RS0 = `$B`. RS1–RS8 keep their previous values. No TOC is fabricated. | G (status above Pause), B "a drive with no disc answers a TOC request with no disc" (`cdd_mcu.c:360–363`), `consensus` |

For a loaded disc in a closed tray, use the following non-strict rules.
The format numbers and field layout are defined in
[cd-drive.md, Report formats](cd-drive.md#report-formats).
Report cadence and physical acquisition time remain
[U-0019](../../unknowns/U-0019-mcd-cdd-protocol-status-timing.md) and
[U-0570](../../unknowns/U-0570-mcd-tray-travel-and-toc-read-time.md).

| Rule | Contract | Evidence |
|---|---|---|
| Stop (TC0 = 1) with a disc | Return one stopped packet with RS0–RS8 = 0 and RS9 = `$F`. Mute playback and return the drive to reading TOC (state 9). A subsequent idle reply reports state 9. | G [`cdd_process`, STOP](https://github.com/ekeeke/Genesis-Plus-GX/blob/2499cd3e/core/cd_hw/cdd.c#L2102-L2118), as described in the admission finding, `single-source`. |
| Poll (TC0 = 0) in reading TOC | RS0 = 9. Retain the previous RS1–RS8 payload and recompute RS9. | G and A idle payload rules above. Retaining the payload is `consensus`. |
| Report request (TC0 = 2) in reading TOC | RS0 = 9. RS1 echoes format 3 for lead-out, 4 for first and last track, or 5 for a valid requested track start. Other supported selectors and out-of-range track starts report RS1 = `$F`. | Format fields and invalid track handling follow the [CDD report table](cd-drive.md#report-formats), `consensus` for the common fields and `single-source` G for out-of-range track. Answering formats 3–5 in state 9 is a compatibility rule based on USA, Europe and Japan BIOS observations in Tower. In the stalled trace the BIOSes read 4 and 3 with RS0 = 0 and kept polling. The corrected USA trace proceeded through 5 with RS0 = 9. Physical confirmation is `unknown` (U-0019). |
| Power-on or close the tray with a disc, including after a swap | The drive stays in state 9 until a command changes it. The normalized TOC is immediately available. There is no sector deadline for TOC acquisition. Keep the pre-command packet at power-on and return RS0 = 0 once on a guest close (TC0 = C). | G [power/reset](https://github.com/ekeeke/Genesis-Plus-GX/blob/2499cd3e/core/cd_hw/cdd.c#L210-L232) and [guest close](https://github.com/ekeeke/Genesis-Plus-GX/blob/2499cd3e/core/cd_hw/cdd.c#L2310-L2332), and the [host close/swap contract](disc-media.md#32-contract), `single-source`. Immediate availability and the absent acquisition deadline describe the instant baseline. Physical timing is `unknown` (U-0570). |

## 8. BIOS identity and catalog

The catalog, selection rules and launch contract are [bios-catalog-launch.md](bios-catalog-launch.md).

The machine identity binds the BIOS SHA-256, region slot and emulated
hardware profile (Model 1 in M1). Catalog status and the BIOS's model class
are session metadata, under the adopted M1d identity decision in
[bios-catalog-launch.md §1.4](bios-catalog-launch.md#14-identity). M1 extends the catalog in `top-content` from one SHA-1
per region to every Mega-CD, Sega CD, Multi-Mega, CDX, WonderMega,
X'Eye and LaserActive BIOS revision in the owner's No-Intro set. Each
entry gives region, model class (Model 1, Model 2, CDX/Multi-Mega,
WonderMega, WonderMega M2/X'Eye, LaserActive) and revision label.

- Region comes from the console board, as in Mode 1. A BIOS whose region
  differs from the board is refused (`CdLoadError::BiosRegionMismatch`).
- An unknown-hash 128 KiB image stays a `Candidate` and boots. It is never
  treated as verified.
- Model-class behaviour differences (G's WonderMega/X'Eye fader chips,
  CDX/WonderMega M2 five-bit CDC selector, both noted in CD) are **out of
  M1**. M1 boots a non-Model-1 BIOS on the Model 1 board profile and says
  so in the session status. It never claims model accuracy.
- The catalog stores hashes and labels only, never bytes (corpus policy).

## 9. Profile identity

M1 adds a second non-strict profile, `mcd-cd-boot-nonstrict-v1`. It
contains `msu-md-physical-nonstrict-v1` (11-sector seek, one-step fader,
atomic subcode baseline) plus every §6 row adopted on a trace hit. The
profile string, the adopted rows and the BRAM persistence key are part of
the machine identity. Adopting a further §6 row bumps the profile version.
Strict mode remains the diagnostic profile.

**After M1e** the profile becomes `mcd-cd-boot-nonstrict-v2`, adding §4.1,
the §4.3 word-lane amendment and the §7.1 status-packet rules. Both are gate-array behaviour, so
they apply to Mode 1 as well. The MSU-MD profile becomes
`msu-md-physical-nonstrict-v2`. Old states of either profile are refused
with the usual identity message (pre-release). The §4.2 strict-mode rule
changes no non-strict result and no profile string. It changes the
behaviour epoch of strict stops only.

**After F8** both profiles move to `-v3` (`mcd-cd-boot-nonstrict-v3`,
`msu-md-physical-nonstrict-v3`), adding the §14 timer and stopwatch byte
rules. This is gate-array behaviour, shared by both boot modes.

**After the BIOS CD player fix** both profiles move to v6
(`mcd-cd-boot-nonstrict-v6` and `msu-md-physical-nonstrict-v6`) at
behaviour epoch **20**. The disc-present §7.1 rules share the same drive.
Earlier identities are refused. See [disc-media.md §5](disc-media.md#5-profiles-and-identity)
and the [state format history](../STATE-FILE-FORMAT.md).

**After the retail boot decoder fix** both profiles move to v7 at behaviour
epoch **21** and `MCD ` v11. The decoder retains the capture locations
needed to publish its buffered correction result. See the [drive spec](cd-drive.md#decoder-controls-storage-and-status).

## 10. Test plan

Automated gates use authored firmware only. No BIOS, disc or BRAM image
from the corpus enters the repository or CI (corpus policy, composition
plan "Real BIOS and the synthetic disc").

| # | Test | Discriminator |
|---|---|---|
| T1 | **Mode 2 stand-in firmware.** Our own 128 KiB image with a `"SEGA"` header powers on at `$000000` on a TMSS board with no cartridge. It writes `"SEGA"` to `$A14000`, requests the Sub bus, uploads Sub code to PRG bank 0, releases, exchanges one command/status pair and waits on IFL2. | TMSS overlay mapped, B = `$400000`, or a missing `/CART` check must fail. |
| T2 | Main map sweep from the stand-in: ROM mirror at `$040000` and `$1C0000`, PRG mirror at `$060000`, Word RAM mirror at `$240000` and `$3C0000`, float at `$400000`, ROM write ignored. | A Mode 1 decode at the wrong base must fail. |
| T3 | Vector words: read `$000070` and `$000072` before and after `$A12006` writes. Strict mode with a stand-in whose `$70` word is `$FFFF` must not stop. With `$1234` it must stop with U-0222. | §2 rule |
| T4 | BRAM: Sub fills all four aliases with distinct low bytes, checks the alias rule, even-byte write ignored, word write keeps its low byte, high-lane read `$FF`. Power off, reload the persisted image into a fresh machine, read back. Wrong-length image is refused. | A high-lane write that changes the store, or a padded image, must fail. |
| T5 | Front-panel reset during a Sub mailbox loop: Main restarts at `$000000`, the Sub keeps its PC and RAM, the latch survives. | Resetting the CD side must fail. |
| T6 | PCM per pcm.md's test plan, plus CDC destination 4 into the live chip. | pcm.md |
| T7 | No-disc drive: power-on reports, commands 3/4/C/D with no media, HOCK/IRQ4 cadence with Sub halted and running. | CD |
| T8 | Exact-cut gate from the composition plan on T1–T7: Play vs Global Exact at every exclusive cut, cold and after mid-run save/load. | composition "Landing sequence" |

**Real-BIOS trace (manual, not CI).** Run each catalogued regional BIOS
for 1,800 fields from power-on with no disc, non-strict. Record the first
stop or none. Then run each catalogued regional BIOS strict to its first
stop. Keep, per BIOS hash, the field reached, the stops hit and the §6
rows adopted. Keep only hashes and observations. No memory or bus
payload dumps.

**Owner acceptance (hand test).** The owner launches "Mega CD — no disc"
on a desktop build with a USA, Europe or Japan BIOS. Acceptance is all of:
the BIOS logo animation plays with sound, the control panel appears and
accepts the pad, the memory manager opens on the internal BRAM, and a
front-panel reset returns to the logo. Report BIOS hash, region, profile,
and host seconds per emulated second for that run. No compatibility
sweep.

## 11. Divergences

| Topic | GPGX (contract) | Others |
|---|---|---|
| Front-panel reset fanout | MD side only | B same; A resets the CD side (U-0550) |
| H-INT high word | ROM image overwritten with `$FFFF` at power-on | J/A force `$FFFF`; equal for the §2 images |
| BRAM high lane | `$FF` | J zero (U-0223) |
| SBOUT write | ignored | B latch + STBSY; A FIFO |
| Unassigned CDD command | status unchanged | B same; A command error (U-0552) |
| Command 0xA | pause, no move | A no move; B moves |
| Blank BRAM | frontend pre-formats | this spec: never pre-format |

## 12. Unknowns filed

- [U-0550](../../unknowns/U-0550-mcd-front-panel-reset-fanout.md) — what the MD front-panel reset does to the Mega CD side.
- [U-0551](../../unknowns/U-0551-mcd-internal-bram-initial-content.md) — contents of a never-written or battery-dead internal BRAM.
- [U-0552](../../unknowns/U-0552-mcd-cdd-unassigned-commands.md) — drive response to CDD commands 5, B, E and F.

Numbers U-0538 to U-0549 are left for parallel 32X branches.

## 13. After M1e: the next stall and the change list

### 13.1 What happens once RES0 is fixed

A throwaway local diagnostic build ran the USA image (`f4f315ad…`) for up
to 900 fields, non-strict. It was never committed and has been deleted.
It applied experimental switches and logged gate accesses.

**Step 1, §4.1 ready bit only** (no fan-out). The Sub leaves its RES0
loop:

- It clears CFS and the status mailboxes, enables IRQ2/IRQ4
  (`$FF8033 = $14`), sets HOCK and receives one CDD packet per 1/75 s.
  Today's code sends RS0 = `$B`, RS1 = `$F`. The Sub answers with
  command 0, then command 1.
- Main writes CFM `$05`, raises INT2 each frame and pulses CFM bit 1.
- On the **first INT2 the Sub accepts**, its level-2 handler (entered at
  Sub `$0005F2` through the PRG-RAM vector) runs back into
  initialization within about 600 Sub clocks. It disables IRQs, clears
  HOCK, issues RES0, resets the CDC and clears CFS. This repeats every two
  fields, so CFS bit 6 is never set. The trace's `$0003D4–$0003DA` is
  the Sub's idle loop when INT2 arrives, not a RES0 wait.
- Changing only the no-disc report's RS1 (§7.1 row 2) does not help.

**Step 2, adding §7.1 row 1** (all-zero packets until the first command
after HOCK is enabled; the diagnostic approximated "after reset" as
"after HOCK on"). The loop ends:

- One RES0 in 300 fields. CFS takes `$49`, `$4B`, `$4D`, `$4F` (bit 6
  set).
- IEN becomes `$16`: the stamp ASIC interrupt (IRQ1) is in use.
- The Sub issues report requests (TC0 = 2).
- The screen shows the SEGA logo over the Earth/Moon background
  (`© 1992 SEGA Ver. 1.10`). M1e had stopped before the logo.

**Still open.** The captured image is identical at fields 300 and 900, so
the intro may be stalled again or waiting. The control panel was not
reached in 900 fields and no pad input was sent. In this build the drive
stayed in state 0 after the Sub's stop command (§7.1 row 3 not applied).
The F8 re-run with the full fix list answers what happens next. Europe
and Japan were not re-run.

### 13.2 Change list for the implementation PR (M1e fix)

Implementing agent must differ from this research agent.

| # | Change | File(s) | Test |
|---|---|---|---|
| F1 | RES0 ready reads 1 at every read; remove the 5,000,000-edge busy and the `res0_ready` field (state version bump). | `crates/top-core/src/mcd/gate.rs` | Sub writes `$FF8001 = $00` then reads `$FF8001`: bit 0 = 1 on the next cycle. Word read: bits 7–4 = 0. |
| F2 | RES0 fan-out of §4.1 at the write's effect: gate registers, timer/stopwatch, IRQ mask and Sub pending requests, CDD (state, HOCK, RS/TC nibbles), CDC (as RESET), stamp ASIC, PCM (already done), font/graphics registers, subcode. Keep the "Kept" row unchanged. | `gate.rs`, `cdd.rs`, `cdc.rs`, `graphics.rs`, `sub.rs` | Sentinels in every kept and reset item, RES0, read back. A pending IRQ4 and a running timer vanish. Mailboxes, CFM/CFS, LEDs and memory mode survive. Cut between the write's grant and effect replays exactly. |
| F3 | Separate the Main-visible IFL2 bit from the Sub's level-2 pending request. Set both on an enabled Main request. Clear both on level-2 IACK. RES0 clears only the pending request. | `gate.rs` | INT2 request, RES0, read `$A12000` bit 8 = 1. Re-enable IEN2: no interrupt. Then IACK path clears IFL2. |
| F4 | `Gate::POWER.requested = true`. | `gate.rs` | Power-on `$A12000` low byte reads `$02` as before. A `bset` of SBRQ while SRES = 0 changes nothing. |
| F5 | Strict `control_edge` on effective state per §4.2 rules 1–5. Update `strict_control_edges_name_their_unknowns` to the new cases. | `gate.rs`, `crates/top-core/tests/support/mcd.rs` | Held → held: no stop. Held → run: no stop. Run → request or reset: U-0023 stop. Enabled INT2 alone: no stop. INT2 coincident with IACK: U-0124 stop. |
| F6 | Main word write to `$A1200E`: CFM = D7–0 (§4.3). | `gate.rs` | Word `$12AB` → CFM `$AB`; byte writes unchanged. |
| F6b | CDD packets per §7.1: replies built when a command completes; all zero with RS9 = `$F` before the first command after power-on or RES0; no-disc poll and report replies keep RS1–RS8; stop with no disc replies stopped once, then no disc. | `cdd.rs` | Power-on with HOCK on and no command: packets `0…0F`. Then poll: RS0 = `$B`, RS1–RS8 = 0. Stop: one stopped reply, then `$B`. Existing disc-present report tests unchanged. |
| F7 | Profile strings `mcd-cd-boot-nonstrict-v2` and `msu-md-physical-nonstrict-v2`, identity/epoch bump, refused old states. | `bios.rs`, `mod.rs` and their identity tests | Old-profile state refused with the identity message. |
| F8 | Re-run M1e: three regional BIOSes, non-strict and strict, 1,800 fields, with START pressed after the intro. Report the first stop or the stall point and whether CFS bit 6 is set. Report every new stall back to research with gate-access context (as §13.1). Never add a BIOS-specific workaround. | trace report | Owner acceptance per §10 if the control panel appears. |

F1–F6b are covered by authored firmware only. F8 uses the corpus BIOS by
hash, outside git, as in M1e.

## 14. Timer and stopwatch byte access (adopted after F8)

The F8 re-run (implementation prior discussion, appended to the
M1e report) boots the USA BIOS to
the logo music, control panel and memory manager. The Europe and Japan
images stop at fields 83 and 80, in non-strict mode, on a Sub **byte
write to odd `$FF8031`**. Today's `gate.rs` stops on any timer write
without the upper strobe (`Unknown::TimerPhase`, U-0221). The written
value was not captured and is not needed: the rule below is
value-independent.

### 14.1 Timer `$FF8030`/`$FF8031` (Sub only)

| Access | Contract | Evidence |
|---|---|---|
| Word write | Reload = D7–0. A nonzero reload *N* schedules IRQ3 (if IEN3) at the write's effect + (*N*+1) × 384 Sub clocks (1,536 CD edges each), then every (*N*+1) × 384. Zero stops the timer. This is today's code. | H p. 30 `official`; K 953–1018 `hw-measured` for restart at the write |
| Byte write to even `$FF8030` | Same, with reload = the written byte. Today's code. | K 953–1018 `hw-measured` |
| Byte write to **odd `$FF8031`** | **Same as the even byte**: reload = the written byte, interval restarts at the write, zero stops. | Value: G `scd.c:1082–1101` (cases `$30` and `$31` together, comment "verified on real hardware … mcd-verificator"); B `segacd.c:1040–1058` (timer writes treated word-wide), `:945–950`; A `io-internal.cpp:260–264` (low byte, any lane); J and M per GA §10. All five store the byte: `consensus`. Phase: G restarts at the write, which matches K's measured even-byte behaviour. B, A, J and M clock on a shared divider. Non-strict adopts G, the reference. |
| Read (word or odd byte) | Reload in D7–0. D15–8 read 0, and an even-byte read returns 0. | G register copy (`scd_read_word`/`scd_read_byte` default paths, `scd.c:630–643`), `single-source` for D15–8 = 0. A returns the reload in D7–0 (`io-internal.cpp:69–72`), `consensus`, but leaves D15–8 unmapped. Today's code returns 0 there. |

**Strict mode** keeps `Unknown::TimerPhase` (U-0221) on an odd-byte
timer write only. Its value is consensus, but its interval phase rests on
one reference plus the measured even byte. Word and even-byte writes
never stop.

### 14.2 Stopwatch `$FF800C` (Sub) and `$A1200C` (Main)

| Access | Contract | Evidence |
|---|---|---|
| Sub word write, any value | Clears the 12-bit count. The 384-clock divider keeps its phase, so the next increment lands on the old divider boundary, not 1,536 CD edges after the write. | Clear on any value: G `scd.c:1429–1437`, B `segacd.c:924–929`, A `io-internal.cpp:240–242`, `consensus`, with K `hw-measured` for `$FFFF`. J loads the data instead (divergent). Phase kept: G (re-syncs its divider, no restart), B (`timers_run` first, `segacd.c:549–557`), A (shared timer clock), M (clear deferred to the divider edge), `consensus`. **Changes today's code**, which restarts the divider at the clear (`stopwatch_origin = edge`). |
| Sub byte write to `$FF800C` or `$FF800D` | Same as a word write (clear, phase kept). | G treats `$08–$0D` as word-only and routes byte writes to the word handler (`scd.c:1144–1149`); B treats stopwatch writes word-wide (`segacd.c:1051`); A clears on any write (`io-internal.cpp:240–242`). `consensus` |
| Read, word (either CPU) | Current count in D11–0, D15–12 = 0. Today's code. | GA §2 |
| Read, byte (either CPU) | The addressed byte of the current word: `$xx0C` = D15–8 (bits 11–8), `$xx0D` = D7–0. | B `segacd.c:778–782` (byte = half of the current word), A (per-word read, then lane), `consensus`. G's byte path returns a register copy refreshed only at frame end (`scd.c:630–643`, word path `:683–688`), which is an artifact of its frame-sync model. Not adopted. |
| Main write `$A1200C/D` | Ignored (unchanged). | GA §2 |

Stopwatch byte reads and writes no longer stop in either profile.
Timer and stopwatch keep one shared 1,536-CD-edge divider phase for the
stopwatch. The timer's own interval is anchored at its write (14.1).

### 14.3 What the diagnostic build shows

A throwaway diagnostic build (never committed, now deleted) applied only
14.1's odd-byte rule and 14.2's byte and phase rules on top of the reference 656
head (`81978bb9`). It ran the Europe (`f891e0ea…`) and Japan (`4846f448…`)
images non-strict, 1,800 fields each, with START, DOWN and A pressed
after field 1,200:

- **Both complete 1,800 fields with no stop.**
- **Europe** shows the intro over Earth/Moon (`© 1993 SEGA Ver. 1.00`) with
  "Press RESET to open the CD tray". **Japan** shows the cloud intro
  (`© SEGA 1991 Ver1.00`) with its "press the start button" prompt.
- After the pad sequence **both open the memory manager**: built-in
  memory "please format", cartridge memory "not present".
- Logo music was not separately checked.
- Both BIOSes wrote their 8,192-byte BRAM file before any format was
  requested.

One application defect also showed: with a fresh data root and no
`Saves` folder, Europe's stock `--headless-mega-cd … --region europe`
run failed on the BRAM write-back (`…/Saves/mega-cd-europe.brm: No such
file or directory`). The session or app must create the saves folder
before the first BRAM write, as it does for cartridge saves. This is
not a hardware behaviour. It goes to the implementer as change T5.

### 14.4 Change list for the implementation PR (F8 follow-up)

Implementing agent must differ from this research agent.

| # | Change | File(s) | Test |
|---|---|---|---|
| T1 | Timer odd byte (§14.1): a byte write to `$FF8031` reloads exactly like `$FF8030`. Strict keeps `TimerPhase` for the odd byte only. | `crates/top-core/src/mcd/gate.rs` (`(Port::Sub, 0x30)`) | Odd-byte write of *N* = 3: IRQ3 pending at effect + 4 × 1,536 CD edges, then periodically. Odd-byte 0 stops. Strict: odd-byte write stops before effect and replays from the cut. Even/word unchanged. |
| T2 | Stopwatch clear keeps divider phase (§14.2): on any Sub write, set the origin to the last divider boundary at or before the write instead of the write edge. | `gate.rs` (`(_, 0x0c)`) | Clear 600 CD edges after a boundary: the count reads 1 at the next boundary (936 edges later), not 1,536 after the clear. Word `$0000`, `$1234` and `$FFFF` all clear. |
| T3 | Stopwatch byte access (§14.2): byte reads return the addressed byte of the current count on both ports. Byte writes to either Sub address clear. Remove the non-word `TimerPhase` stop. | `gate.rs` | Byte reads of `$A1200C/D` and `$FF800C/D` match the word read's halves at the same edge. A Sub byte write to `$FF800D` clears. Main byte writes are ignored. |
| T4 | Profile strings `-v3` for both profiles (§9), identity/epoch bump, old states refused. | `bios.rs`, `mod.rs`, identity tests | Old `-v2` state refused with the identity message. |
| T5 | Create the saves folder before the first BRAM write-back (app/session). | `apps/top-app` save path / `top-runtime` writer | Fresh `TOP_DATA_DIR`: a BRAM write creates `Saves/` and the file. |
| T6 | Re-run F8 for Europe and Japan (and USA as regression), non-strict and strict, 1,800 fields, same pad sequence. Report the first stop or the screens reached and any new stall to research. | trace report | Owner acceptance per §10 for each region that reaches the memory manager. |

T1–T3 use authored firmware only. T6 uses the corpus BIOS by hash,
outside git.

## Revision history

- 2026-12-10 — first draft for M1 (Claude Opus 5.5, research only).
- 2026-12-10 — M1e follow-up (Claude Opus 5.5, research only): §4.1 RES0 ready and fan-out adopted, §4.2 strict SRES/SBRQ/INT2 rule, §4.3 CFM/CFS incl. Main word-lane amendment, §6 adopted rows, §9 profile v2, §13 remaining stall and change list.
- 2026-12-10 — F8 follow-up (Claude Opus 5.5, research only): §14 timer odd-byte, stopwatch byte and phase rules, diagnostic evidence for Europe/Japan, change list T1–T6; §6 row and §9 profile v3.
