---
system: md
component: "SVP host decode"
question: "How do byte lanes (no /UWR wired?), holes, unused control offsets, cell-window permutation and stores, and mailbox ties behave on the 68000 side?"
impact: medium
impact_note: word paths settled, the rest open
---
# U-0193 — SVP host decode, byte lanes, cell windows and mailbox

- System: `md`
- Component: SVP gate array (68000 side)
- Impact: **medium** — word accesses used by retail code are settled; byte, hole and cell behaviour is not
- Filed by: review R45 (opus-5.5), 2026-11-30, from the SVP header in [crates/top-svp/src/lib.rs](../../crates/top-svp/src/lib.rs) proposals
- Source keys: as in the SVP header in [crates/top-svp/src/lib.rs](../../crates/top-svp/src/lib.rs) (confidence per `docs/process/CLEAN-ROOM.md`).

## Question

How does the SVP board respond to 68000 byte accesses to DRAM and to `$A15000–$A1500F` (lanes, and whether even-byte stores land given that no /UWR input is wired)? What appears in the holes `$200000–$2FFFFF` and `$380000–$38FFFF`, and in `$3B0000–$3FFFFF`? What do unused control offsets return? What do the higher PM0 bits and a zero command do? Who wins when a DSP set and a host clear coincide? Which cell-arrange permutation is right, the lineage one (A/G/P/M) or F's, and do cell-window writes land?

## Why it matters

An implementer needs a lane and decode policy for every host access. The A/G/P/M cell permutation is one lineage, rewritten from retail test code, and F's differs. HP's pin table suggests even-address byte stores may be invisible to the board.

## What the references say

- **N §3** (`single-source`) — hole reads show residue from the DSP bus. `$3B0000+` reads return `$FFFF`. Reset values: `$A15000/02/06/08/0A/0C/0E` = `$FFFF`, `$A15004` = 0.
- **HP** svpdev pinout (`hw-measured` wiring) — the SVP drives cartridge /DTACK (pin 28 to B20) and receives A1–A23, /AS, /ASEL, /CE0, /CAS0, /LWR and /VRES. No /UWR is listed.
- **SM** (notaz, SpritesMind p=35460, `single-source`) — routing /DTACK through a 32X adapter makes *Virtua Racing* run.
- **A/J** — merge byte stores into DRAM by lane (A board 80–85, J `svp.rs`:386–423). **P** — byte reads of control registers take the word side effect, and byte writes bypass the SVP handler (P `memory.c`:110–122,157–161). **M** — DRAM writes ignore the byte mask (M board 460–468).
- **Cell windows** — A/G/P/M share one permutation (P `memory.c`:47–62, M board 437–450, notes "rewritten 68k test code"). F takes host A16..A2, drops A1 and uses it for both reads and writes (F `SVP.vhd`:275–291). J has no cell windows.
- **F** `SVP.vhd`:240–274 — a zero command does not set the flag. A DSP set wins over a simultaneous host clear.

## How it could be settled

Use a logic-analyser capture on a real SVP cartridge: /AS, /LWR, /UWR (to confirm it is unconnected), /DTACK, A1–A23 and D0–D15. Run synthetic 68000 byte and word accesses across every range. A DSP-side DRAM dump through PM4 shows which byte stores landed. For the cell windows, fill linear DRAM with address-tagged words and read every cell-window word. Needs real SVP hardware.

## Current implementation choice

`top-svp` (prior discussion, reviewed in R3h) implements the model below. Each choice is a `Config` field or a fixed baseline, and each has a test that fails if the choice changes. Tests are in `crates/top-svp/src/spec_rows.rs` unless prefixed `tests::`. No hack is registered for this behaviour, and no idle-loop shortcut exists.

- Lanes: big-endian lane merge. Even-byte DRAM stores land (A/J). `host_upper_dram_write = false` drops them (HP's missing /UWR). Test: `u0193_host_byte_lanes_and_upper_store_wiring`.
- Mailbox: a zero command still sets bit 1 (A/P). A byte read of either status byte clears bit 0. Byte command writes merge one lane. Test: `u0193_zero_command_sets_flag_and_byte_status_reads_clear`.
- Cell windows: the A/G/P/M permutation, read only. Writes are acknowledged and dropped. Test: `host_cell_windows_check_values_and_read_only`.
- `$200000–$2FFFFF` and `$380000–$38FFFF` are not answered, so the base bus policy applies. `$3B0000–$3FFFFF` reads `$FFFF` and drops writes. `$A15006–$A1500F` acknowledges reads but drives no lanes. Long and odd-word requests are not answered. Tests: `host_map_rom_dram_mirrors_holes_and_unused`, `u0193_control_offsets_and_bus_forms`.
- The crate has no same-tick set/clear tie. The composition orders host beats against DSP edges.
