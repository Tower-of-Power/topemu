<!-- SPDX-License-Identifier: MPL-2.0 -->
# ADR-0021 — Neo Geo AES and MVS as a cartridge family (`System<NeoGeo>`)

- Status: accepted (2026-12-17, orchestrator under the owner's delegation; one cross-family review by muse-spark-1.3, approved with no blocking findings). Notes of 2026-12-24 in "Durable storage" rule 2 and under the identity table, amended by [ADR-0069](0069-session-clock.md). Rewind policy amended 2026-12-25.
- Date: 2026-12-17
- Decider: orchestrator under the owner's delegation, after one cross-family review
- Scope: [#867](https://github.com/Tower-of-Power/topemu/issues/867) in [M-NG](https://github.com/Tower-of-Power/topemu/issues/816), [approved plan r2](https://plans.paulo.dev/p/m-ng-neo-geo-aes-mvs-b5b38b21) D1–D14
- Specs: S-NG-SYS ([board.rs](../../crates/top-neogeo/src/board.rs), #836), S-NG-CART ([cartridge](../../crates/top-cart/src/neogeo/mod.rs), [Z80 banking](../../crates/top-cart/src/neogeo/z80_banking.rs), [ADPCM buses](../../crates/top-cart/src/neogeo/pcm_buses.rs), [layout](../../crates/top-content/src/neogeo/layout.rs), [catalogue](../../crates/top-content/src/neogeo/catalogue.rs), [.neo](../../crates/top-content/src/neogeo/neo_format.rs), [prepared image](../../crates/top-content/src/neogeo/prepared.rs), #840), S-NG-PROT ([protection.rs](../../crates/top-cart/src/neogeo/protection.rs), #843), S-NG-MVS ([mvs](../../crates/top-neogeo/src/mvs.rs), [rtc](../../crates/top-neogeo/src/rtc.rs), [card](../../crates/top-neogeo/src/card.rs), [slots](../../crates/top-neogeo/src/slots.rs), #845), S-NG-AV (LSPC §9 in [top-lspc](../../crates/top-lspc/src/lib.rs), OPNB §8 in [top-opnb](../../crates/top-opnb/src/lib.rs), #861) and the CORPUS0 [firmware inventory](../../crates/top-content/src/firmware/neogeo.rs) (#824)

## Amendment (2026-12-25)

Remove rewind onto a divergent timeline from the detach cases in
"Durable storage", item 4 ("Detach"). A rewind inside one launch stays on the session's own
lineage in every family. An attached session keeps confirming battery saves
after rewind and writes the restored image, even if the file holds a newer
image. Foreign or uncertain savestate-file loads still detach and notify the
player. Replay and competing sessions remain detached. See
[ADR-0070 T4](0070-save-media.md#25-states).

## Context

An arcade cabinet and a home console run the same cartridge on one 68000, one Z80, one LSPC and one YM2610. They differ in what surrounds them. The cabinet has DIP switches, coins, a battery clock on its own 32.768 kHz crystal, 64 KiB of battery RAM and up to six slots. The console has a card slot and a crystal documented as 24,167,829 Hz. A cartridge can carry a decryption chip, a bank or arithmetic device, or battery RAM of its own. The player pulls the card, swaps the cartridge, changes the slot or restores an old savestate. Each of those must neither lose the cabinet's bookkeeping nor undo a later save.

The Neo Geo CD already runs the same chips under [ADR-0016](0016-neo-geo-cd-family.md), with its own grid, interrupt routing, upload windows and card lifetime. Cartridge boards differ at every one of those points (S-NG-SYS quirks 11 and 13). This record fixes the software contracts for the cartridge family. The specs own hardware evidence, confidence and divergences, and this record cites them and does not restate them. Reference roles follow the [CLEAN-ROOM](../process/CLEAN-ROOM.md) Neo Geo AES / MVS row: MAME contracts the board, protection and MVS-only parts, Geolith the shared chips, FBNeo is the third voice, and MAME-for-ai is the runnable oracle. Geolith runs only `.neo` files we export, so it confirms reproduction and never decryption. Implement from the specs and independently authored fixtures. Short citations name a spec's own numbering: SYS n is a quirk of S-NG-SYS, RTC §n and LSPC §n a section of that header, and `U-nnnn` an entry of the [unknown ranges](../unknowns/RANGES.md), which reserves U-2400–2479. A workaround requires [registration](../process/HACKS.md) before use.

## Decision

### Family and ownership

Build one static `System<NeoGeo>` in `top-core::neogeo`, a sibling of `System<Ngcd>`. AES and MVS are two **board profiles** of that one composition, each with its own firmware roles, clock grid and device set. A cabinet with one to six slots is one MVS profile with an ordered slot manifest. [ADR-0015](0015-sms-gg-family.md) supplies the family-boundary precedent, [ADR-0016](0016-neo-geo-cd-family.md) the chips and card precedent and [ADR-0019](0019-neo-geo-pocket-family.md) the structure of this record.

The [top-neogeo](../../crates/top-neogeo/src/lib.rs) crate owns the cartridge board devices and their local tests. Run `cargo test -p top-neogeo --lib` to exercise them independently. The [composition module](../../crates/top-core/src/neogeo/mod.rs) re-exports these modules and owns the `System` and `Composition` integration. Pass prepared data into the board through this boundary. The family crate must remain independent of `top-core` and `top-content`.

| Owner and specification | Boundary |
|---|---|
| [Board](../../crates/top-neogeo/src/board.rs), `top-core::neogeo::board` | Per-board 68000 decode, byte strobes and lanes, vector overlay, system latch, watchdog and reset, interrupt flops and acknowledge, Z80 command and reply latches, clocks and firmware roles (S-NG-SYS). Nothing here is shared with `ngcd`. |
| [Cabinet](../../crates/top-neogeo/src/mvs.rs), `neogeo::{mvs,rtc,card,slots}` | MVS only: DIPs, coins, counters, test and service, 64 KiB backup RAM, controller select and peripherals, the uPD4990A, the 2 KiB card and slot switching with its LEDs (S-NG-MVS). The AES owns only the card window, which `neogeo::card` serves for both boards. |
| [Cartridge](../../crates/top-cart/src/neogeo/mod.rs), `top-cart::neogeo` | P windows and bank latch, NEO-ZMC Z80 banking, the two logical ADPCM buses and the running protection devices (S-NG-CART, S-NG-PROT). One cartridge instance per slot. |
| [Content](../../crates/top-content/src/neogeo/mod.rs), `top-content::neogeo` | Set resolution, the two-layer catalogue, `.neo`, prepared images and every static load transform, outside `top-core`. [Firmware roles](../../crates/top-content/src/firmware/neogeo.rs) per board. |
| `top-m68000`, `top-z80` | Unchanged cores on the board's buses. The Z80 I/O read hook already carries the full 16-bit address NEO-ZMC needs (S-NG-CART Z80 §1). |
| [`top-lspc`](../../crates/top-lspc/src/lib.rs), [`top-opnb`](../../crates/top-opnb/src/lib.rs) | Existing passive chips. They receive a board profile and read-only fetch adapters (S-NG-AV LSPC §§9.1–9.4, OPNB §§8.1–8.2). No crate for a CPU or a video chip is created. |

**Sharing rules (I-NG-SHARE1, #872).** Share only what the evidence shows identical: the chip crates, the palette word storage and pure operations. The following stay per board: decode, byte strobes and lanes, watchdog and reset, card control, the interrupt and acknowledge policy, upload windows, and the fix and sprite storage policy.

1. A chip takes a board profile (grid domain tag, input-clock periods in that grid's units) and fetch adapters that are pure functions of storage and have no time input. No chip names an NGCD type, and none embeds board policy. Palette storage holds the banked words and takes an index, a value and a lane mask. The byte-lane choice for a byte write (by A1 on the CD) belongs to the board that calls it.
2. A chip rejects a foreign grid domain before mutation, in both argument orders. The raster slot labels stay written once as master-clock counts and scale with the profile's grid.
3. A sharing cut passes **all** layers of [NGCD-BASELINES](../process/NGCD-BASELINES.md) with no pinned value edited: synthetic digests, the NGCD identity witness in [standalone_ids.rs](../../crates/top-core/tests/standalone_ids.rs), the legacy File and board layout lock, sound-rig parity and the 17-row firmware matrix. It adds authored fixtures that exercise lane, wait and IRQ/acknowledge behaviour through the shared interface for **both** boards. An expected value is never produced by the code under test.
4. NGCD keeps writing, hashing and loading its existing chunk versions byte for byte. A layout the cartridge needs (ADPCM-B voice state, for instance) appends a new chunk version selected by the profile.
5. If one piece cannot hold rules 1–4, or costs more to share than to copy, the cartridge keeps its own copy and an issue records the later unification. A duplicate never edits NGCD.

I-NG-SHARE1 merges before I-NG-CORE1. A cut that touches `top-lspc`, `top-opnb`, `top-m68000`, `top-z80`, `top-core::ngcd` or shared Neo code also runs the NGCD tests and baselines.

### Boards, firmware and resolution

The host resolves one immutable row before allocating a session. Auto selects MVS MV-1 with the first available stock Europe BIOS in CORPUS0 preference order, `sp-s2.sp1` first. A cartridge recipe that declares an AES-only set selects the AES. An explicit board or BIOS always wins over a default, and the host reports an error when its role set is incomplete. The MV-2F, MV-4F and MV-6F profiles and the older MV-1 chipsets are separate rows qualified in phase C (S-NG-SYS "Chipset revisions", U-2411).

Roles follow S-NG-SYS "Firmware roles". An MVS row loads BIOS, SM1, SFIX and L0. An AES row loads BIOS and L0 and never the SM1/SFIX pair. Hash equality identifies each image, and a name or size never substitutes one. The role set and its SHA-1 are a catalogue fact, with the SHA-256 of the guest-order bytes in identity. L0 is the role already catalogued for NGCD. `neodebug.rom` is a diagnostic row. The Universe BIOS is a separate identified-firmware row with per-claim eligibility under the claims rules below. The MV-1B row that has no SM1 and the second 128 KiB quarters of the 512 KiB BIOS images stay as U-2410 until qualified. Region is the BIOS row's, not a strap. PAL consoles stay unsupported until a PAL row is qualified (#975). Run the unmodified BIOS with no HLE and no boot patch. Qualification is by row and separate for AES empty, AES with cartridge, MVS empty (crosshatch), MVS service menu and MVS game boot (I-NG-BOOT1).

### Two clock grids

Merging this ADR reserves **`DomainId::NgMvs = 5`** and **`DomainId::NgAes = 6`** in [top-time](../../crates/top-time/src/lib.rs). Each is checked against `origin/main` at merge. I-NG-CORE1 (#874) added the variants (values 5 and 6 were free on `origin/main`) and `NeoGeoTimebase::{MVS, AES}`. Md=0, Cd=1, Drive=2, `Ngcd = 3` and `Ngp = 4` keep their meanings. The NGCD unit is **not** reused: its 24,168,000 Hz is a rounded provisional (S-NG-SYS).

| Edge | Master clocks | MVS ticks (1/1,536,000,000 s) | AES ticks (1/386,685,264,000 s) |
|---|---:|---:|---:|
| Master clock | 1 | 64 | 16,000 |
| 68000 clock | 2 | 128 | 32,000 |
| Z80 T-state | 6 | 384 | 96,000 |
| YM input, master/3 | 3 | 192 | 48,000 |
| Dot | 4 | 256 | 64,000 |
| Line, 384 dots | 1,536 | 98,304 | 24,576,000 |
| Field, 264 lines | 405,504 | 25,952,256 | 6,488,064,000 |
| FM / ADPCM-B update (144 YM) | 432 | 27,648 | 6,912,000 |
| ADPCM-A nibble (432 YM) | 1,296 | 82,944 | 20,736,000 |
| SSG counter step (32 YM) | 96 | 6,144 | 1,536,000 |
| Watchdog period, 3,244,030 clocks | 3,244,030 | 207,617,920 | 51,904,480,000 |
| VBlank request, 58 clocks after line start | 58 | 3,712 | 928,000 |
| Timer reload point, 1,146 clocks after line start | 1,146 | 73,344 | 18,336,000 |
| Output stereo pair, 48 kHz | — | 32,000 | 8,055,943 |
| uPD4990A crystal edge, 32,768 Hz | — | 46,875 | none, no calendar |
| Calendar second | — | 1,536,000,000 | none |
| Calendar 4,096 Hz pulse, half-period | — | 187,500 | none |

The MVS unit is exact for the 24 MHz master clock, the 32.768 kHz crystal and the 48 kHz output (RTC §10). A `u64` covers about 380 years. The AES unit is the least grid for the documented 24,167,829 Hz crystal and 48 kHz, covers about 552 days and keeps the YM at 8,055,943 Hz. The documented crystal is single-source and the AES raster is unsettled (S-NG-SYS, U-2406, AV U-2478). A qualified result that contradicts it appends a **new** tag and a behaviour epoch, and never edits tag 6. MAME and FBNeo run the AES on 24 MHz and Geolith changes only its reported presentation rate, so every oracle comparison records that clock difference.

The host reports **15,625/264 fields/s** for MVS (59.1856…) and **8,055,943/135,168 fields/s** for AES (59.5994…), and converts to floating point only at a host interface that needs it. Use checked `u64` deadlines, wide products and direct jumps to the next due phase. Place cold tick zero at the start of physical line 248 at H=0, before the VBlank request, with the readable V origin of AV §9.1. The first full field ends at 25,952,256 (MVS) or 6,488,064,000 (AES). The elapsed-time dividers (calendar, watchdog) first expire after a whole period. Pair index 0 is due at zero. Use `[from,T)` for every run. A cut at T retains **all** events at T and a repeated cut emits nothing, per [ADR-0002 §7](0002-timebase-and-scheduling.md) and [ADR-0005 §§2, 4](0005-presentation-enhancement-integrity.md). Over `[0,T)` the count of stereo pairs is `ceil(T / 32,000)` (MVS) or `ceil(T / 8,055,943)` (AES).

Generalize composition reference bounds as [ADR-0016](0016-neo-geo-cd-family.md) did. A cartridge composition accepts two ordered endpoints of its **own** domain only. Add `NeoGeoTimebase` for comparison, alignment and the interrupt lines in `top-bus::line`. Check live domains before equal-tag shortcuts, comparison, floor or alignment. Reject a foreign time before mutation at **each** of these boundaries, and test each in both argument orders and at equal numeric edges:

| Boundary | Where |
|---|---|
| Run and bounds | [Execution](../../crates/top-core/src/exec.rs), run and stoppable-run entry, cut targets |
| Input | Host event and timestamped control entry (DIP, coin, card, slot buttons, reset, power) |
| Clock | Time constructors for grants, samples and receipts, CPU clock configuration, chip profiles |
| Observer | [observe.rs](../../crates/top-bus/src/observe.rs) `domain_from_u8` and its callers |
| Snapshot | [snapshot.rs](../../crates/top-state/src/snapshot.rs) `get_cut`, state and movie headers |
| Host | [top-host-api](../../crates/top-host-api/src/lib.rs) `DomainId` re-export, frontend and libretro time mapping |

An infallible internal comparison of incompatible domains fails in either order. Sega, NGCD and NGP grids reject the two new tags, and the two new grids reject each other and every older tag. Round-trip all seven tags through observations, states and host times. Reject every other byte, including 7 and 255, a valid tag in the wrong family, a foreign cut, foreign alignment and both mixed orders. Preserve every earlier fixture and the NGCD witness.

### What happens at one tick

This is a **versioned software tie policy** (NG tie revision 1). Where the specs hold no simultaneous board capture, it is a choice, revisable with a behaviour-epoch bump (U-2402, U-2403, U-2405, U-2455). Use [ADR-0002 §§3–8](0002-timebase-and-scheduling.md) and [ADR-0007](0007-amendments-from-first-implementation.md). Exact and Fast start from one resource table. The 68000 has one bus slot. The Z80 has its own memory and no shared RAM with the 68000. The two CPUs meet only in the command and reply latches. A grant reserves time, a strobe applies one effect and release permits another. There is no DMA master on a cartridge board.

**Pin samples** (IPL, NMI, Z80 INT) at t see the transition history strictly before t. **Bus data reads** sample their device at the step that owns them below. Fetches by the LSPC, YM and Z80 at t use storage and slot state from before the 68000 effect at t. Resolve coincident events in this order, independent of host traversal.

1. Apply timestamped host changes in acceptance order: live DIPs, coin levels, test and service, pad and select levels, card insert, eject and write protect, next and previous slot buttons, reset and power. A reset cancels in-flight CPU and device work, reinstates the reset state and restarts both CPUs from their reset sequences (ADR-0007 §5). A watchdog expiry takes the same reset path **before** a coincident 68000 kick. A warm reset keeps work and backup RAM, reselects BIOS vectors and does not re-raise the level-3 request (SYS 13, 14).
2. MVS only. Advance the uPD4990A: crystal edges, divider taps and timing pulses, and DATA OUT. A strobe at t restarts its own wave from t and the first new edge is one whole half-period later (RTC §§6, 10).
3. Advance the LSPC raster and timer, then the YM chip. Line origin and animation, the VBlank request at line start + 58 clocks, then at + 1,146 clocks the sprite and fix preparation and the VBlank reload. The dot step decrements the old live timer first, then latches expiry, then applies the repeat reload, then any VBlank reload. Request flops L1 (VBlank), L2 (raster) and L3 (power-on, cold only) set here. For the YM take timer A then B, the SSG step and ADPCM nibble before latching the sample, and retire the busy count before a coincident port write. Render and PCM fetches see RAM, palette bank, slot and V from before the 68000 effect at t. LSPC §§4–6 and §9, OPNB §§1.3, 3–6 and §8.
4. Commit the due **68000 effect**. A read samples its device value (after steps 1–3) and applies any read side effect once. A write acts as follows. Only odd-byte writes act on the latch and output ranges (SYS 20).
   - The acknowledge write at `3C000C` clears the selected flops, including one set at t. The 68000's own acknowledge cycle clears none (SYS 13).
   - A kick at `300001` restarts the watchdog at t.
   - The command write sets pending and, if the Z80's NMI enable is set, asserts the NMI level (SYS 10, MAME semantics).
   - A latch write takes effect for the next grant: Q1 for the next 68000 vector read, Q5 for the next Z80 fetch, Q0, Q7 and the palette bank for pixels sampled after t, Q2 and Q3 for the next card write, Q6 for the next backup write.
   - A P-bank write changes the next banked read.
   - A write to `380021` runs the **slot-switch contract** at t, applying every row of the slot-switch table in S-NG-MVS slots. The new slot's P, C, S, M1 and V are visible to every access that starts after t. The bank latch and Z80 banks return to their start state. The old slot's devices keep their state. The Z80 and YM2610 reset as the adopted board reference does. A Z80 strobe at t is cancelled.
5. Commit the due **Z80 effects**, after the 68000's. A port-00 read sees a command posted at t, and a read or write of port 00 acknowledges it and drops the NMI level. A port-08 write enables NMI and, with a command pending, asserts it at once. A port-18 write disables it. A reply written at port 0C at t is not seen by a 68000 read at t, because the 68000 effect is ordered first. A bank-select read applies its bank at its effect. Already granted strobes complete once.
6. Commit the due 48 kHz visit, integrating the YM and SSG over the interval ending at t. A port write at t becomes audible on the following generator edge.
7. Recompute the interrupt levels (3 over 2 over 1; each flop independent; autovectors `$64`, `$68`, `$6C`) and the Z80 NMI and INT lines. Settle and collect new starts only after every change. A pin sample at t sees the pre-t line. New grants see everything committed at t.

Exercise **t−1, t and t+1 grid ticks** around each edge with legal CPU edges, a shifted fixture phase or exclusive cuts where one-tick spacing is impossible. Compare straight, split and fresh restored runs at a common end, including ordered samples, grants, strobes, request IDs, state, pixel codes and indexed PCM. Require exactly one of each due effect.

| Event relative to t | t−1 | t | t+1 |
|---|---|---|---|
| Coin, test, service, DIP or pad change against a 68000 read of the input | New | New | Old |
| Card insert or eject against a card access | New | New | Old |
| Card write-protect switch against a card write | Blocked | Blocked | Written |
| uPD4990A pulse or DATA OUT edge against a read of `320001` | New | New | Old |
| Timing-pulse command strobe against the old wave's edge due at t | Old edge dropped | Old edge, then restart | Old edge |
| VBlank request against the 68000's IPL sample | Eligible | Pending for a later sample | Pending later |
| Request set at t against the acknowledge write at `3C000C` | Cleared | Cleared, the coincident set is dropped | Pending |
| Counter reload write against the dot step at t | New count | Old count, then new | Old count |
| Watchdog kick against expiry | Postponed | Expires | Expires |
| Host reset against a 68000 effect due at t | Dropped | Dropped | Applied, then reset |
| 68000 command write against a Z80 port-00 read | Seen | Seen | Not seen |
| 68000 command write against the Z80's NMI sample (enabled) | Eligible | Pending for a later sample | Pending later |
| Z80 NMI-disable write against a 68000 command write | Not asserted | Asserted and dropped within t, never sampled | Asserted until t+1 |
| Z80 reply write against a 68000 read of `320000` | New | Old | Old |
| Q1 vector latch write against a 68000 read that starts at t | New | New | Old |
| P-bank write against a banked-window read that starts at t | New | New | Old |
| Q5 source write against a Z80 fetch | New | Old | Old |
| Q7 palette bank or Q0 shadow write against a pixel sample | New | Old | Old |
| Palette or SCB write against the line sampler (slot 573) | New | Old | Old |
| Slot switch against an LSPC, YM or Z80 fetch | New slot | Old slot | Old slot |
| Slot switch against a 68000 read that starts at t | New slot | New slot | Old slot |
| Slot switch against a Z80 strobe at t | Z80 held in reset, no strobe | Strobe cancelled | Strobe kept |
| YM timer overflow against a flag-clear write | Cleared | Cleared | Pending |
| Output deadline against an exclusive cut | Included | Pending | Pending |

Also trace a cold boot to the first game frame, a watchdog reset with retained work RAM, the level-3 request then two acknowledges, a two-slot switch with a Q5 write only after it, and repeated commands to a Z80 that never reads port 00. Require equal digests for the tie rows on both profiles and for the A and B grids.

### Debugger stops on both CPUs (ADR-0013 matrix)

Run `run_neogeo_stoppable` through the single driver and anchor of [ADR-0013 §§1–3](0013-debugger-stop-and-replay.md). The 68000 is rank 0, the Z80 rank 1, then devices by canonical source ID. Reporting order never decides a grant. A device stop is the strict next grid tick after its event, and a master's last commit at T requests the cut T+1 (clarification of 2026-12-03). The reported event edge stays T. Debugger reads are side-effect free peeks: a read of `320000`, a status read, a card read or a Z80 bank-select port never changes state.

| Case | Rule at the cut |
|---|---|
| Ties at one tick | 68000 `Insn` and `Before`, Z80 `Insn`, line start, timer expiry, an IRQ or NMI assertion and a calendar edge, all raised at T, are discovered together. They report in rank order at the exclusive cut T. Arriving at T from three directions gives the same report. |
| Exclusive pre-stop | The run stops before announcing or issuing a phase at T. A bus access that would apply at T is **not** applied. An unissued 68000 access, a Z80 fetch, a line start and a pending timer expiry remain due exactly once. |
| Committed post-stop | `After`, `Accept`, `InsnEnd` and watch hits request the first representable cut containing the commit, T+1. A store to a latch, `3C000C`, `300001`, `2FFFF0` or `380021` is applied at T+1, along with its decrement or acceptance. A Z80 `OUT` and a bank-select read likewise. |
| Slot switch | A stop between the `380021` write and the BIOS's next latch write shows the **mixed** state of S-NG-MVS slots quirks 3–5 and 10: new slot, reset banks, Q5 unchanged. A load from it reproduces that state and never a re-derived one. |
| Z80 bank and NMI | A pre-stop at a bank-select `IN` shows the old window and a post-stop the new one, with the full 16-bit I/O address kept. A pre-stop at a command write shows NMI low and a post-stop shows the level high or still masked, as its enable says. |
| Interrupt entry | An `Accept` of level n steps to the handler's first instruction (`HandlerEntry`). The Z80 NMI is a level (SYS 10) and its `Accept` follows the pending flag, not a pulse. |
| One-shot resume | A continue from a stop at T does not report the same rule again. A later visit to the same PC and a second write on the same edge are separate occurrences, with keys scoped to the cut and accepted history. A load or edit expires them. |
| Writer history | Each applied byte records its resolved storage and the slot. An ignored write (ROM, locked card, protected backup RAM, an empty slot) is an attempt and never the last writer. |
| Split and replay | A run split at **every stop point**, restored into a fresh machine and replayed, produces equal retained pixels, indexed PCM and effects. Speculative effects after T never escape. Probes, mutation and cheats pass the session gate below. |

The two devices that need a stop of their own use ADR-0013 §4 commands: step line stops at the LSPC's next distinct line-start edge strictly after the command cut, and step frame ends at the field cut above. T-NEO-DBG0 (#901) already wired the family.

### Content, catalogue and transforms

Use one pure bounded classifier in `top-content::neogeo` for library scan and launch. It accepts a set archive, a merged, split or non-merged layout with parent and BIOS archives, a bare `.neo`, and the project's [prepared image](../../crates/top-content/src/neogeo/prepared.rs). Resolution follows [catalogue](../../crates/top-content/src/neogeo/catalogue.rs) quirks 1–7: look up each member by SHA-1 in the set archive, then the parent chain, then the BIOS archive. A name is ignored when the hash decides. Aliases resolve in the fixed order id, set name, alias table, unique hash match. Two recipes matching at the same step are a conflict and never "first wins".

1. **Two layers.** Layer 1 is inventory (hashes, regions and offsets from the pinned MAME lists and DATs, FBNeo rows only on the user's machine). Layer 2 is the reviewed TopEmu recipe: load operations, board and mapper profile, transforms, devices and provenance. A set with a row and no recipe is *identified, unsupported*. Support status is per row and rises only when the row passes its declared content, boot and device checks (I-NG-QUAL).
2. **Static transforms run on load, outside `top-core`,** in recipe order: the C, S and M1 decryption of the CMC chips, the NEO-SMA, PVC, KOF2002-family and KOF98 transforms of P, and the two PCM2 variants (S-NG-PROT T1–T9). Normalized regions, never encrypted bytes, reach the core. No transform runs at execution time.
3. **Running devices** (SMA ID, RNG and banks, PVC RAM, the KOF98 overlay, PRO-CT0, the Metal Slug X serial, cartridge RAM and the Jockey GP and V-Liner I/O; S-NG-PROT R1–R6) belong to `top-cart::neogeo` and to state. A recipe lists every chip of its cartridge and a late set runs only when each is present.
4. **Identity.** The compatibility identity is the recipe id plus the SHA-256 of every normalized region and the cartridge RAM size (the prepared manifest digest). Raw member hashes are provenance and never decide identity. A `.neo` that needs a running device needs an identified recipe. Export refuses a cartridge whose recipe the `.neo` header cannot represent. Load operations and plane order stay per S-NG-CART layout. There is no on-disk transform cache in the first version.
5. **Typed errors**, never a silent fallback:

| Error | Cause |
|---|---|
| `MissingMember` | A hash named by the recipe is in no supplied archive. |
| `MissingParent` / `MissingBios` | A clone or split set lacks the parent or BIOS archive it needs. |
| `HashMismatch` | The member exists with other bytes. It names the member, the expected SHA-1 and the actual SHA-1. |
| `Conflict` | Two recipes match the same step (the catalogue's `Ambiguous`), or one archive holds several entries named like a member with different bytes and none of them is the member. A hash that decides never conflicts: the same name with other bytes in another archive is ignored. |
| `RecipeUnsupported` | The set is identified, but no reviewed recipe, a required transform or a required device is unavailable. |
| `NormalizedMismatch` | A built region differs from the hash its recipe pins. |
| `SizeMismatch`, `NeoNeedsRecipe`, `ExportRefused` | A region disagrees with its recipe, a `.neo` needs a device without a recipe, or the target format cannot hold the behaviour. |

Late sets pass 100 MiB. ROMs stay outside state and rewind, and the load runs off the video thread.

### State identity and compatibility

Use [ADR-0003](0003-state-model.md) and [State File format 2](../specs/STATE-FILE-FORMAT.md). The family allocates scalar chunk tags `NGCT` (board), `NGMV` (cabinet), `NGRT` (calendar), `NGMC` (card) and `NGCR` (one cartridge slot), with board IDs 0 AES and 1 MVS in a family-local field, **behaviour epoch 1**, tie revision 1 and initial Positional schema revision 1. The chips use their existing tags `M68K`, `Z80 `, `LSPC` and `OPNB` under Neo-family instance paths. Each implementation cut appends layouts to [schema registry](../../schemas/), refreshes [standalone_ids.rs](../../crates/top-core/tests/standalone_ids.rs) and adds a continuity fixture. Never reuse a retired ID or change an earlier reader in place. Other systems' goldens, **including the NGCD witness**, never change.

Split state into three contracts, as plan D8:

| Contract | Contents |
|---|---|
| **Immutable compatibility** (`IDEN` v1) | Board and chassis, slot count, chipset generation, grid tag, firmware role SHA-1 and guest SHA-256, tie, epoch, resource, cut, audio and input policies, event capacity, enabled options and hack revisions, wiring and controller classes, and the ordered slot manifest: per slot the recipe id, region digests and cartridge RAM size, with empty slots listed. Boot-class DIP bits and RTC policy. |
| **Reproducible boot inputs** | Initial backup RAM image and its hash, initial card bytes and hash, initial cartridge RAM per slot, the RTC seed (policy, calendar, phase, applied off seconds and resolved start calendar), boot-class DIPs. A movie and a netplay start carry them. |
| **Mutable state** | Active slot, input levels, live DIPs (free play, freeze), inserted card, its bytes and write-protect, the latch, flops and counters, every device continuation, displays and lamps, current backup, work and cartridge RAM, and every slot's own device state. |

*Note, 2026-12-24 (architecture guardian, [ADR-0069](0069-session-clock.md) §7.2):* the RTC policy leaves the immutable compatibility row. Its byte becomes the constant 2 (`Retained`), so no epoch changes, and leaves the identity the next time the epoch changes for another reason. This holds once ADR-0069's step 5 is on main.

DIP class is the S-NG-MVS table: bits 6 and 7 are live changes with a timestamp, all others need a new boot. The current card, backup and cartridge RAM digests are **not** in identity, so a matching File restores an earlier one.

| Tag / instance | Mutable contents |
|---|---|
| `NGCT` / `NCBD` | Time, divider phase, event queue and cursor, grants and receipts, latch bits, vector overlay, watchdog, flops with occurrence IDs, command and reply latches, NMI enable and pending, input levels, select lines, counters and lockouts, work RAM and Z80 RAM as keyed blocks. |
| `NGMV` / `NCMV` | Backup RAM (64 KiB, durable key), displays, marquee and slot selector, bookkeeping view. |
| `NGRT` / `NCRT` | Calendar, divider phase, command and shift registers, timing-pulse and interval modes, line levels. |
| `NGMC` / `NCMC` | Card presence, write-protect, 2,048 bytes. |
| `NGCR` / `NCS0..NCS5` | P bank, Z80 bank registers, device continuations, cartridge RAM (durable key). |
| `M68K`, `Z80 `, `LSPC`, `OPNB` | Existing codecs with Neo-family paths. ADPCM-B and any cartridge-only state append a profile-selected chunk version. |

`Slot` holds typed scalars and stamped pages. `Positional` has exact identity and a fixed size for the resolved machine, including the worst-case cartridge. `File` carries versioned chunks at field cuts and stable continuation addresses. Stage a complete load and check envelope, identity, manifest digests, schema, versions, lengths, unique keys, discriminants, time and cut invariants, continuation and transaction agreement and fitted devices before committing anything. A restore verifies each normalized region against the manifest digest and fails with a typed missing-media error when the content is absent or differs. Failure leaves machine, output, journals and every durable image intact. Reconcile the session per [ADR-0013](0013-debugger-stop-and-replay.md). A mid-field private replay keeps the retained A/V prefix and discards speculative effects. Writer authority and integrity claims never come from a state. Rewind and run-ahead across a slot switch, a card change, an IRQ, a bank change or a partial PCM index must equal straight execution.

### Durable storage

Every durable image uses the confirmed offer and acknowledge writer of [session persistence](../../crates/top-session/src/persistence.rs), as ADR-0016 and ADR-0019 do. No wall-clock reads occur in `top-core`.

| Store | Key and contents |
|---|---|
| Cabinet | One **cabinet instance id** per cabinet, created by the host and recorded in the image. One 64 KiB backup image, the uPD4990A battery fields, the identity of the BIOS that last ran on it and a host timestamp anchor. The AES has no cabinet. |
| Card | A user object keyed by card id. 2,048 bytes and the write-protect switch. Many cards, inserted and ejected at timestamped inputs, exportable. |
| Cartridge RAM | Keyed by recipe id and normalized region digests, only for battery RAM (S-NG-PROT R6). A multi-slot cabinet has one image per fitted cartridge. |

1. **Backup RAM and BIOS change.** The image belongs to the BIOS that wrote it (S-NG-MVS 8, 9). A different BIOS gets a typed prompt: keep, fresh generation, or a new cabinet. Without a user the default keeps the image and never edits its bytes. A fresh image is always a new generation.
2. **Battery continuity.** The host loads the cabinet at cold open. A virgin cabinet seeds the calendar from one host timestamp, with phase zero. A retained cabinet advances its calendar by `max(0, floor((now − anchor) / 1 s))` whole seconds, using absolute instants and the calendar rules of RTC §3, and never overwrites a BIOS-set time. The anchor is host metadata recorded with the confirmed image and is never sampled again on retry. Fixed time takes the configured calendar at each cold boot with an off delta of zero. Both policies are immutable until the next boot. The policy, seed, phase and applied off seconds go into identity, the movie and replay headers, with the initial durable bytes' hashes sealed. Playback reconstructs from them and never touches the host clock. Reset and power cycling do not advance the calendar in session ticks.

   *Note, 2026-12-24 (architecture guardian, [ADR-0069](0069-session-clock.md) §3 and §7):* a new cabinet starts at the player's local time and no longer at UTC. A session with a fixed date saves nothing of the clock. The policy, seed, phase and seconds away are session inputs and leave the identity. This holds once ADR-0069's step 5 is on main.
3. **Write protocol.** Capture each dirty image from one confirmed Slot as immutable bytes plus the head generation it expects. Serialize per key and rebase queued successors only on this writer's own successful commit. Under the store lock compare the head, stage with sync, rename on the same filesystem and sync the directory. On a conflict **detach every key of the session** before replacing anything. Retry transient errors with the same captured bytes and check first for a previous successful publication. Retain the prior complete generation. A corrupt store is refused without overwriting.
4. **Detach.** An old File load across launches, a rewind onto a divergent timeline, replay and a competing session work on a **session-private copy of every image**. Compare durable contents and timeline provenance before publishing. Foreign or uncertain lineage detaches even when bytes match. Revoke pending write authority under the lock, notify the user and keep the detachment outside guest state until unload. Savestates retain private progress. A later load, confirmation or unload cannot reattach. Private rollback and run-ahead to the same retained timeline discard speculation and keep ordinary confirmation.
5. **Test set:** A saves, B saves, restore old A, play, reload and unload leaves B's cabinet and card byte-identical (A/B/A); eject and reinsert; two stale writers; a retry after each publication step; a discarded run-ahead prediction; factory reset isolation.

### Integrity and claims

Apply [ADR-0005 §§8–10](0005-presentation-enhancement-integrity.md) at dispatch in `top-session`, recording stable option IDs and versions.

| Resolved option | Class and admission to Hardcore / Ranked / Verify |
|---|---|
| Stock board and BIOS row, recognized recipe with Supported status, default hacks | Configuration and identified content. A candidate for all three under the cold-boot, input-source and durable-seed rules. |
| Overclock of either CPU, sprites above 96 per line (flicker removal) and boot shortcuts | Enhancements. Refused by all three claims. |
| Universe BIOS (all versions), `neodebug.rom`, an identified-only row or an AES row whose clock is unqualified | Separate firmware and configuration identity for ordinary play and matched movies. Refused by all three. The Universe guest can enable cheats after boot, so an empty host cheat list cannot establish eligibility. |
| 304-pixel crop, scaling, filters and masks | Final presentation. Allowed for all three. The raster, field phase, pixel ratio and mixer come from the board profile, never from the crop. |
| Debugger mute and solo | Presentation of stems. The canonical PCM, state and digests are unchanged, so it is claim-neutral. |
| Host or fixed RTC time | Host time is admitted. A prescribed fixed default is admitted. A user-entered seed is refused for Hardcore and Ranked and recorded in Verify. |

**One session gate.** Memory and register writes from the debugger, GDB, probes, mutation, cheats, patches, debug DIPs and the sound-command player all go through one `top-session` gate before reaching the machine. The gate taints the session with the source and the tick, refuses while any claim is active, and records the input in the movie only as a typed event that replays. Read-only inspection and trace use no gate and keep Verify intact. Refuse also rewind, user restores, informed presentation, migrated starts, missing provenance and taint. An out-of-band close cannot produce a successful Verify ending.

## Implementation cuts and acceptance

Merge this decision before the cuts. Use synthetic fixtures first and run the applicable tie witnesses and the NGCD baselines at each cut. A bound below is a fixture timeout in emulated time. On timeout report the first differing event or the last milestone. Record board, options, hashes, input script, observation scope and evidence level. Mark private checks unrun when the media is unavailable. Never attach media.

| Cut | Witness and stopping point |
|---|---|
| I-NG-PREP1 #870, I-NG-SHARE1 #872 | Load the synthetic cartridge and a prepared image through typed errors. Profile inputs and fetch adapters pass the sharing rules, with the NGCD layers unchanged. |
| I-NG-CORE1 #874 | Within 4 fields per case (10 for the watchdog): both grids, wrong-grid rejection in both orders at every boundary, the tie table on both profiles, the slot-switch effect. Gate: the synthetic cartridge stops, splits, restores and reaches the same digest on both CPUs with the ADR-0013 matrix. |
| I-NG-LSPC2 #877, I-NG-OPNB2 #879 | S-NG-AV fixtures: 20-bit tiles, SFIX and the banked fix, ADPCM-A and B buses with register vectors, mute and solo outside canonical PCM. |
| I-NG-MVS1 #881, I-NG-CARD1 #883 | Backup RAM, calendar schedule, DIP classes, coins, test, service and the card lanes and locks. The synthetic Z80 handshake in self-test. |
| I-NG-BOOT1 #886 | Within 3,600 fields per row, per-row gates: AES empty and with cartridge, MVS crosshatch, service menu and game boot. Private firmware rows marked unrun when unavailable. |
| F-NG-CONTENT #889 | Synthetic merged, split and non-merged sets, a missing parent, a conflict and an unsupported recipe, `.neo` import with recipe check. |
| F-NG-PERSIST #893, F-NG-SESSION #897 | The durable test set above, savestates, rewind, run-ahead and movies with the sealed seed, session gate and claim gates. Corrupt each identity and version in turn. |
| T-NEO-DBG1…8, T-NEO-GDB #933–#950 | The stop matrix, writer history and the gate. |
| F-NG-DESK #906, then phases B and C | Library, firmware by role, board and region per game, DIPs with classes, card and cabinet manager, the first desktop breakpoint, protection cuts #910–#925, then SLOTS1, VARIANTS, PAD2 #927–#931 each with its own gate. |

**I-NG-CORE1 first slice (#874), as implemented.** One cartridge slot per machine. `top-neogeo` holds the board logic with its unit tests (map and wait states, latch, interrupt flops, link, watchdog, input registers, the cartridge fetch adapters, board profiles and firmware). `top-cart::neogeo` holds the cartridge side (regions, P windows and bank latch, NEO-ZMC banks, PCM buses). `top-core::neogeo` composes them: `System<NeoGeo>`, host input queue, state chunks `NGCT` (board) and `NGCR` (slot) at behaviour epoch 1 with `schemas/*.lock` rows, `run_neogeo_stoppable` through the single driver with the two-CPU matrix, and the existing stage hooks. It reuses the shared LSPC and OPNB cuts of I-NG-SHARE1 without edits. Choices that the specs leave open and that this cut fixed, each under its unknown: the latch reset clears Q1 and Q5 only (U-2413), a reset clears the P bank latch and restores the linear Z80 banks (U-2419, U-2416), the AES status read of `320001` reads `E7` (U-2408), palette byte writes pick the lane by address parity (U-2476), and an unmapped read returns the 68000 prefetch word IRC rather than re-reading the program counter (U-2401). Play batches private RAM and ROM cycles up to the next device or pin deadline. An observed or single-stepped run still visits every tick, and the two schedules match. Not in this cut: the cabinet devices `NGMV`, `NGRT`, `NGMC` (I-NG-MVS1, I-NG-CARD1), slot switching (SLOTS1), banked fix (I-NG-LSPC2), the ADPCM-B engine (I-NG-OPNB2) and running protection devices (I-NG-PROT).

**I-NG-OPNB2 (#879), as implemented.** `top-opnb` gains `AdpcmB` (the ADPCM-B voice of OPNB §8.3) and `CartOpnb`, the shared chip plus that voice, as the `OPNB` chunk version 2 selected by the cartridge profile. `Opnb` and its version 1 layout, the Neo Geo CD chunk and every NGCD baseline are untouched. `top-core::neogeo` composes `CartOpnb` and the two logical buses through `PcmBus` over `PcmRegions` (shared or separate V-B). `Stem::AdpcmB` is the debugger solo for the voice and never changes chip state. Fixture: the `synthetic-adpcmb-v1` variant in `testroms/neogeo`, oracle-qualified on MAME 0.289 (`oracle-adpcm-b.manifest`).

The M-NG-1 owner demo is five unprotected sets on AES and MVS with a savestate round trip, rewind, a saved and reopened card, free play and a breakpoint. M-NG-2 adds one exact revision per protection recipe to gameplay. M-NG-3 adds the multi-slot cabinet and special controllers. Cheats, music, `.neo` export, achievements, libretro, PAL and link cable remain outside this milestone (#954–#975).

## Consequences and known risks

- Two grids cost two tags and a larger rejection surface than one shared Neo unit. They keep the 32.768 kHz crystal exact on the MVS and do not move the NGCD contract. If a measurement shows 24 MHz for the AES, a new tag replaces tag 6 for new states and the old ones keep loading by their own tag.
- A tie policy chosen without a board capture can be wrong where the hardware differs. It is versioned, and every row names its unknown. A dropped coincident interrupt set (the acknowledge row) is the likeliest to change (U-2403).
- Sharing the LSPC and OPNB risks the NGCD users. The rules gate it with the NGCD baselines and allow duplication instead of drift.
- Late protected sets work only with every chip of their recipe, so support is by row and the phase closes with I-NG-QUAL. The 100 MiB sets stay outside state and rewind.
- A cross-launch File load detaches every durable image. Tell the player that progress made after loading an old state survives only in savestates.
- Cabinet BIOS changes can look like data loss. The prompt and the generation history keep the earlier image recoverable.

## Alternatives considered

- Reusing the NGCD tag and unit would put 24,168,000 Hz and the CD interrupt routing into cartridge states and would blur which family a receipt belongs to.
- One shared Neo grid at 24 MHz for both boards would make the AES crystal wrong for good as soon as it is qualified, and would break the RTC's integer pulses if a coarser unit were used.
- Deferring the AES unit would leave its tag unassigned while the first AES cut needs it. Assigning it with the documented crystal and a rule for contradiction keeps the order of cuts.
- A common board crate for AES, MVS and CD would couple the CD's decode, upload windows and card lifetime to the cartridge's vector overlay, system latch and watchdog, none of which agree.
- Running protection chips as runtime decryption would put encrypted bytes into the core and every state. Static transforms with normalized-region identity keep the core simple and make the oracle comparison direct.
- One save file per game would split the cabinet's bookkeeping. One cabinet image with an explicit BIOS-change policy matches what the BIOS itself keeps.

## Supersession

None. ADR-0016's tag 3 and every NGCD contract stand. ADR-0013's matrix is applied here and not amended. ADR-0005's claim rules are applied and not amended. ADR-0003's formats are used unchanged.

**I-NG-MVS1 (#881), as implemented: behaviour epoch 2.** The MVS gains its cabinet devices; the AES is unchanged and carries inert state. `top-neogeo` holds the logic with its unit tests: `rtc::Upd4990a` (the calendar chip as a lazy model with no scheduled events, exact on the MVS grid of the S-NG-MVS header), `rtc::Calendar` (BCD record, four-year leap rule, a pure `from_unix` for the frontend's seal), `mvs::Cabinet` (coin counter coils, counts and lockouts) and the DIP, coin-wiring and backup-index helpers. `top-core::neogeo` composes them: the 64 KiB battery RAM is the durable block `NCMV` key 1 behind latch Q6, the calendar bits ride on `320001` bits 6 and 7, the `380051` and coin output writes act on odd-byte writes only, and a host `Input::Dips` changes only freeze and free play. State: scalar chunks `NGMV` v1 (cabinet outputs) and `NGRT` v1 (the chip) with rows in `schemas/*.lock`; the epoch moved from 1 to 2 because the MVS machine behaves differently, so a File saved at epoch 1 does not load. The host input source gained `Dips`, which changes the `NGCT` File layout, so `NGCT` is chunk version 2 (the CORE1 row stays in `schemas/*.lock`; there is no v1 reader, the epoch bump already refuses an epoch 1 File). **Identity** takes the cabinet wiring, the boot-class DIP bits and the RTC policy. **Boot inputs** (not identity, sealed in `CabinetSeal` for a movie header): the full DIP byte, the chip's start state (the sealed seed) and the SHA-256 of the initial backup image. Choices the specs leave open, each under its unknown: a calendar edge at a tick is visible to a 68000 access at that tick (the chip runs ahead of the CPU effect, like the LSPC and the YM2610 in the NG tie), restarted waves are high for their first half-period, a warm reset keeps the chip, its pins, the backup RAM and the counters but engages both lockouts (U-2451, U-2453, U-2454). Not in this cut: the controller select and peripherals (I-NG-PAD2), the link window stub (I-NG-LINK1: the `200000` window stays the spec's default and a named extension point), slot switching and the displays (SLOTS1) and the card (I-NG-CARD1, `NGMC`).

**I-NG-CARD1 (#883), as implemented: behaviour epoch 3.** Both AES and MVS gain the 2 KiB JEIDA memory-card slot (`top-neogeo::card::MemoryCard`, composed in `top-core::neogeo`). Word reads of `800000..=BFFFFF` return `0xFF00 | byte` in normal space (latch Q4 set) and `0xFFFF` when absent or in attribute/register space (Q4 clear), mirrored every 4 KiB; byte reads return `0xFF` on both lanes; word writes and even-byte writes store the low lane when inserted, unlocked (Q2 clear and Q3 set) and not write-protected, while odd-byte writes are ignored; Q4 does not block writes; odd-byte writes to `380011` latch the 3-bit bank register (cleared on reset, no visible effect on the 2 KiB card); status B (`380000`) bits 6..4 carry CD1, CD2 and WP (all three 1 when absent); card accesses carry two extra 68000 wait cycles. State: scalar chunk `NGMC` v1 (`NCMC`) plus the 2 KiB durable block `NCMC` key 1 on both boards, and `NGCT` v3 (adding `CardInserted` and `CardWriteProtect` to the host input queue) with rows appended to `schemas/*.lock`. The behaviour epoch moved from 2 to 3 because `Region::Card` now answers `CycleStatus::Ok` with card/all-ones data instead of open bus and the File format adds `NGMC` and `NGCT` v3. **Boot inputs** (not identity, sealed in `CardSeal`): initial presence, write-protect switch and the SHA-256 of the initial 2 KiB image (zero-filled when absent). Runtime insert, eject and write-protect changes arrive as timestamped `Input::CardInserted` and `Input::CardWriteProtect` events. Choices under their unknowns: MAME byte lanes and Q4 register select (U-2457, U-2458), 2 KiB 8-bit geometry only (U-2459), simultaneous CD1/CD2 transitions with `FBNeo` write-protect blocking (`single-source (FBNeo)`, U-2460), and card presence, switch and bytes preserved across warm reset while the `380011` bank latch clears. Durable host storage stays in F-NG-PERSIST (#893).

**I-NG-LINK1 (#1063), as implemented: behaviour epoch 4.** `top-cart::neogeo` adds `LinkProfile` (`None` / `Linkable`) and 68000 program-header NGH inspection (`0x0006`, `0x0019`, `0x0038`); `top-content::neogeo` selects `LinkProfile` from the catalogue row (`ridhero`, `ridheroh`, `lbowling`, `trally`, recorded NGH, `linkable` board or `link` device token) or program header. `top-neogeo::cart_link::CartLink` implements the two-byte `$200000`/`$200001` no-partner stub behind a clean device boundary (`read`, `peek`, `write`, `reset`, `valid`) for I-NG-LINK2 (#1065): active on both AES and MVS regardless of `DIP_LINK_ENABLE` per S-NG-MVS quirk 28 (amended by #1064), `single-source (FBNeo)` (U-2428). `top-core::neogeo` routes 68000 bus reads/writes of `$200000`/`$200001` through `CartLink` (keeping the window off the Play private-memory batch path), keeps debugger peeks side-effect-free, includes `LinkProfile` in machine and File identity, bumps slot chunk `NGCR` to version 2 (`CartLink` appended to `SlotFile`) and bumps behaviour epoch to 4.

**I-NG-LINK2 (#1065), as implemented: no epoch or schema change.** `top-neogeo::comm::CommMcu` models the communications microcontroller of Riding Hero and League Bowling at its pins, and runs no image. `top-neogeo::link_cable::LinkCable` is the cable: a shared bus for two to four MVS cabinets or two AES consoles, with its state and the check of it (ADR-0040 C3). `top-core::neogeo::LinkedNeoGeo` owns a `System<NeoGeo>` on a cable and puts the model in place of the `CartLink` stub from power-on. Its bench checkpoint wraps the unchanged single-machine image, so chunks, identities and files of single machines stay as they are; a machine without a cable carries one empty field. `top-runtime::bench` adds the ADR-0040 adapters `NeoGeoLinkSeat` and `neogeo_link_cable`. The seat's law covers the behaviour epoch, the state schema and the revisions of the microcontroller and the cable. Limits: all machines have the same board (ADR-0040 T5), Thrash Rally is refused (another, undumped microcontroller, U-2429), and there is no user interface for the link. Timing choices are in U-2427.
