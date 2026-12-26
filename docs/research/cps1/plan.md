<!-- SPDX-License-Identifier: MPL-2.0 -->
# Capcom CP System and CPS Changer implementation plan

- Date: 2026-12-26
- Cabinet family: `arcade`, driver `cps1`
- Home console: `cps_changer` (`Family::CpsChanger`), library label **Capcom - CPS Changer**
- Shared hardware: `crates/top-arcade-cps1`
- Input: [hardware research](README.md), especially §§3–9 for the board contract
- Unknown range: U-5600..U-5639 in [RANGES.md](../../unknowns/RANGES.md)
- Status: proposal. ADR-0075 and the Arcade skeleton are prerequisites for integration.
  At baseline `10932bb80` they are still pending. Check the names and edges against
  the merged API before opening the driver change.

## 1. Decisions

| # | Decision | Reason |
|---|---|---|
| D1 | List CPS-1 cabinets under **Arcade** and home sets exclusively under **Capcom - CPS Changer**. | The owner chose a separate home console with its own defaults, bindings and saves. |
| D2 | Select cabinet or `Cps1Variant::Changer`, clock, sound board, CPS-B layout, graphics PAL and input wiring independently. | `sfzch` and `wofch` have different audio. `wof` and `wofch` have different CPS-B registers. |
| D3 | Use immutable validated ROM regions and one reviewed recipe per revision. | Region size, title and parent alone cannot identify wiring. |
| D4 | Use the 16 MHz video crystal as the board time base. Save independent phase accumulators. | 1,024 ticks per line and 268,288 per frame are exact. FM and Z80 must carry fractional cycles. |
| D5 | Implement one deterministic path first. Trace bus accesses, IRQs, sampling and output before optimising. | One driver must replay identically with or without observers and after state restore. |
| D6 | Admit only profiles with the required devices. Return a specific unsupported-board or missing-media error otherwise. | A boot with the wrong audio board or invented DIP settings is misleading. |

D1 is the product decision. D2–D6 are proposed implementation choices. Evidence for the distinctions is in the
[research note](README.md) §§1–4, 6, 7 and 9. Use the [contribution rules](../../../CONTRIBUTING.md)
and [clean-room policy](../../process/CLEAN-ROOM.md). Write each device's contract,
numbered quirks, open questions and pinned references into its module header before
coding from that contract and tests. Label tests for reference-only behaviour
`single-source`. Keep proposed crate names out of workspace manifests until implementation.

## 2. Crate map

| Location | Layer | Responsibility |
|---|---|---|
| `top-m68000`, `top-z80`, `top-ym2151` | chip, existing | CPU cores and OPM. Check IRQ, byte strobes, clock inputs and state interfaces first. |
| `top-msm6295` | chip, M1 | Four ADPCM voices, command parsing, sample bus and SS divider. Reuse the shared chip when available. |
| `crates/top-arcade-cps1` | `layer = "family"`, M1 | Both buses, scheduling, video ASICs, PAL selection, peripherals, chip composition, mono routing and board state. |
| `top-arcade::romset` | Arcade skeleton | MAME-compatible set, parent, device and region descriptions. Keep archive I/O in the host. |
| `crates/top-machine-arcade/src/drivers/cps1.rs` | machine, M1 | Construct cabinet profiles only. Adapt JAMMA, kick harness, DIP switches, coin hardware and state to Arcade. |
| `crates/top-machine-cps-changer` | proposed machine, M1 | Thin console assembly selecting `Cps1Variant::Changer` and home I/O on the same board. |
| `top-qsound` | chip, M2 | DSP16A-based QSound device, stereo stream and host handshake, reusable by CPS-2. |
| `crates/top-host-api/src/debug/family/` | host, M3 | Expose the common board inspection data through `arcade.rs` and `cps_changer.rs`. |

Both machines depend directly on `top-arcade-cps1`. Implement every board feature
once there, including the PPU, sound routing and timing. Neither machine depends
on the other. The board depends only on permitted foundation,
library, chip and audio crates. Pass typed regions and settings down from the machine.
Keep the board independent of the Arcade registry, kernel and host. If DSP16A becomes
a separate chip, compose the two chips in the family. No chip-to-chip dependency.
Both runtimes use the same ROM-set resolver. Each owns its bindings and save namespace.

### 2.1. Home console declaration (M1)

Follow [ADR-0064 §§2.1–2.5](../../adr/0064-family-declaration.md) and
[ADR-0065](../../adr/0065-controls-pointers-and-vibration.md).

1. Declare `crates/top-families/src/family/cps_changer.rs` with key `cps_changer`
   and label **Capcom - CPS Changer**. The file stem yields `Family::CpsChanger`
   and `System::CpsChanger`. Keep console-specific text in
   `locales/<lang>/cps_changer.ftl`. A console research entry under
   `docs/research/cps_changer/` can link to the shared board specification.
2. Build the home session in `crates/top-runtime/src/family/cps_changer.rs`.
   Default to two Super Famicom / CPS Fighter pads with Start, Select and six
   bindable actions each. Omit coin chutes, operator controls, kick-harness
   options and cabinet DIP presets. Preserve the program's home start behaviour.
   Add a desktop module only for console-specific UI.
3. Classify the validated set before listing or launching. Keep one catalogue
   with explicit family ownership per recipe. A parent relationship determines
   where to look for missing members, never which family owns the selected set.
   Reject a family mismatch at launch. Never list a Changer set twice.

## 3. Milestone 1 — standard audio and home controls

### 3.1. Catalogue and loader

**Documented**, single-source set assignments from [D and V](README.md#references).
See [D 5556–5577, 7094–7125, 10016–10042, 14338–14468, 14979, 15016–15028,
15065–15076, 15183–15188] and [V 1780–1786, 1821–1838, 1874–1889, 1959, 2013–2016].
These are target profiles, with the PAL windows in §7 of the research note.

| Gate | Exact set | MHz | CPS-B and PAL | Exercise |
|---|---|---|---|---|
| M1a | `ffight` | 10 | 04, S224B | Two-player JAMMA, mixed program socket widths, staircase priority |
| M1b | `sf2` | 10 | 11, STF29 | Six buttons per player, line scroll |
| M1b | `sf2ee`, `sf2ue` | 10 | 18, STF29 | Relocated ports, parent inheritance |
| M1b | `sf2ce` | 12 | 21 default, S9263B | Fast standard board, GFX RAM execution |
| M1c | `sfzch` | 12 | 21 default, provisional SFZ63B | Two home pads and 8 MiB graphics |
| M1 follow-up | `sfach`, `sfzbch` | 12 | Same candidate as `sfzch` | Publicity variants, validate separately |
| M2 | `captcomm`, `knights` | 10 | 21 configured, CC63B and KR63B respectively | Extra players and retained configuration |
| M2 | `wof`, `wofch` | 12 | 21 configured and default respectively, TK263B | Compare cabinet and home using QSound |

Route `sfzch` in M1 and `wofch` in M2 to `cps_changer`. Keep `wof` in Arcade.
Validate the publicity releases independently before assigning a library entry.
The pinned inventory identifies `ffight`, `captcomm` and `knights` as arcade sets.
A title sold for Changer does not establish that its home program or PAL matches
an arcade dump. No distinct home recipes for those three were found in [D 15183–15188].
Keep them separate pending [U-5603](../../unknowns/U-5603-cps1-changer-boards.md).

1. Pin the source revision on each inventory row. Identify members by size, CRC32
   and SHA-1. Use `top-arcade::romset` for merged, split and non-merged sets with
   clone selection, parent lookup and device dependencies. Use the host's supported
   archives and loose directories. These profiles require no CHD.
2. Review these proposed layer-2 recipes against each member’s pinned size, CRC32
   and SHA-1.
   They follow `single-source (MAME)` loader evidence [D 5556–5577, 14427–14461].
   For `ffight`, interleave two even/odd pairs into the first 512 KiB, then swap
   bytes within words of the next 512 KiB.
   For `sfzch`, assemble four consecutive word-swapped 512 KiB parts. Interleave
   graphics per §7. Preserve the fixed and continued audio halves and separate
   sample region. Identify any derived star window by a slice of the assembled region.
3. Exercise the same synthetic regions through each packaging form. Check the
   first and final byte of each lane and every bank boundary. Reject missing,
   ambiguous, truncated, overlapping, out-of-bounds and mismatched members. Report
   bad or undumped parts explicitly. Never silently substitute the parent board.

### 3.2. Board, video and sound

1. **Bus first.** Start a synthetic 68000 program from reset vectors, execute from
   RAM, write both lanes and acknowledge level 2. Run an independent Z80 program
   that switches banks, polls both latches and acknowledges YM timer IRQ. Verify
   the byte/word asymmetry in §3 and repeat a read before overwriting a command.
2. **Time.** Schedule to the next bus or device event. Before a visible register
   change, advance affected devices to that tick. Test 262 lines, the 239→240
   and 261→0 boundaries and the blank-to-active transition. After 15,625 lines
   expect 3,579,545 standard Z80 clocks. Track uncertain edge ordering in U-5601.
3. **Video.** Start with four one-plane patterns, alternate Scroll 1 columns and
   cross a map band on every layer. Check all PAL boundaries and holes, the B-04
   port permutation, all 24 layer orders, each priority group, transparent pens,
   mask 0A, intensity endpoints, RowScroll wrap and both flips. Compare buffered
   OBJ frames across a marker, a full list and a group spanning code nibble F.
4. **Sound.** Verify all four busy bits, stop masks, inclusive sample ends,
   mid-command restore, both SS rates and YM IRQ clearing. Feed the two FM channels
   and ADPCM to the deterministic mixer. Compare event times and per-source samples
   before mixing. Do not copy reference mixer gains as measured board values.
5. **Input.** Test idle and one pressed switch at a time for both players, the
   three DIP banks, counters, lockouts, kick harness, Select and Start. Assert
   that Changer action 5 never inserts a coin. Keep the physical labels provisional
   under [U-5602](../../unknowns/U-5602-cps1-changer-input.md).

### 3.3. Exit criteria

- Scan a mixed synthetic collection. Assert one **Arcade** row and one
  **Capcom - CPS Changer** row. Each set appears once in its own family. Launch
  both from the library and headless through the shared loader. Check that the
  home session has pad bindings and no coin actions, including after relaunch.
- Have an optional owner-media run for each admitted profile. With the
  media present, reach self-test or attract, start play and record video, audio and
  input checkpoints. Report skipped sets explicitly. Never mark them verified.
- Restore between two sound-command bytes, midway through a scanline and across
  the OBJ latch. Compare subsequent state, frame, audio and event hashes against
  uninterrupted execution. Save CPU/chip state, clock phases, pending interrupts,
  bank and latch values, both RAMs, video registers, palette, display and pending
  OBJ data, inputs and outputs. Rebuild derived caches. Reject a mismatched set,
  region hash, wiring profile or chip identity.
- Reject cross-family state loads and isolate persistent media. Append cabinet
  identities in `schemas/arcade.lock`, console identities in `schemas/cps_changer.lock`
  and shared chip layouts in `schemas/shared.lock`. Bump changed chunk versions
  or epoch and refresh the applicable standalone identity tests for both families. No host paths,
  wall clock or thread timing in core state.

## 4. Milestone 2 — extended boards

1. Add `strider` and `forgottn` with §8 star windows. Test both plane scrolls,
   suppressed points, wrap, overlap and twinkle across restore. For `forgottn`
   add two rotary inputs, independent counter reset and split-byte reads.
2. Exercise extra-player and retained CPS-B profiles with `captcomm` and `knights`.
   Test multiply halves and distinguish battery-dependent configurations from
   the default. Add 93C46 persistence for *Pang! 3* and Dash with distinct word
   organisations. Test interrupted serial transactions, cold reset and save isolation.
3. Integrate `top-qsound` and the Kabuki CPU interface separately. Require
   validated device media and supported CPU behaviour before enabling a protected
   set. Test byte-lane isolation in both shared windows, DSP ready transitions,
   program banking, stereo output and state replay. Compare `wof` with `wofch`
   before expanding to *Cadillacs and Dinosaurs* and *The Punisher*. Reuse the
   sound device for CPS-2 only after checking that board's clocks and bus contract.
4. Gate each board on its own synthetic tests and optional owner-media evidence.
   Leave exceptional raster hardware behind explicit board selection. Record any
   new uncertainty in the [ledger](../../unknowns/README.md).

## 5. Milestone 3 — debugger and MCP verification

- Expose the 68000 and Z80 as distinct targets through existing `Probe` capabilities.
  Test execute breakpoints, read/write watchpoints, byte lanes, bank-aware traces,
  single-step and code/data logging (CDL). Debugger reads must leave counters,
  interrupt acknowledge, latches and EEPROM pins untouched.
- Expose the same board views through both family extensions for beam position,
  CPS-A/B registers, selected PAL bank, OBJ list and palette pages. Confirm that
  enabling inspection leaves replay hashes unchanged. Keep commands off the common
  `WorkspaceCommand` enum per [CONTRIBUTING.md](../../../CONTRIBUTING.md).
- Drive a headless pair via MCP. Compare *Final Fight* with its SNES port and
  *Street Fighter II* with a console release at named gameplay events. Align by
  scene and input, record each system's own tick and refresh rate, and explain
  differences in sprite counts, layer order, input and sound. Ports are comparison
  material. Use board measurements and a pinned stock reference for accuracy.
- Record revision, set and region hashes, cabinet/DIP settings, initial NVRAM
  hash, scripted inputs, checkpoint ticks, first divergence and confidence.
  Keep media, captures and dumps out of Git, issues and pull requests.

## 6. Review and merge

This research change is documentation only. Verify Markdown, links, ledger,
formatting and architecture lint. Require a read-only review of the citations,
clean-room compliance and unresolved assumptions.
Resolve blockers and require a passing GitHub Actions [merge gate](../../process/MERGE-GATE.md)
on the current merge with main. Later implementation changes add focused tests
for their own milestone.
