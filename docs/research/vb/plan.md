<!-- SPDX-License-Identifier: MPL-2.0 -->
# Nintendo Virtual Boy: family plan (slug `vb`)

- **Date:** 2026-12-23
- **Status:** in execution. Epic [#2808](https://github.com/Tower-of-Power/topemu/issues/2808); the tickets of milestone 1 (chips and board) are its sub-issues, later milestones are in its checklist.
- **Research:** [README.md](README.md). **Unknown range:** U-4120..U-4179 (U-4120..U-4132 filed).
- **State (2026-12-25):** Milestones 1–4 implementation is complete: `top-vsu`, `top-vip`, `top-vb` and `top-machine-vb` are workspace members with unit tests; `top-systems::vb`, `top-session`, `top-runtime`, `top-ui` and `apps/top-app` provide desktop launch, live stereo and colour/pack presentation, battery RAM saves, savestates, full debugger views (VIP, VSU, timer, game pad with D12 low-battery switch, link port), RetroAchievements memory map (`RC_CONSOLE_VIRTUAL_BOY = 28`), RAM cheats, and `top-bench` Exact-profile benchmarks with peripheral clock batching and `NvcCpu::leap`. Retail game compatibility rows (`VB-COMPAT`) remain open for hand testing by the owner; no console software has been run automatically.

## 1. Scope

In: the retail console, every retail cartridge (ROM with optional battery
RAM), the controller, save RAM, savestates, the debugger and the desktop
with a choice of stereo presentation.

Out: the link port as a connection between two machines (the cable was never
sold; the registers exist and behave as an unconnected port), a
head-mounted output (later, see D3), and any firmware (the console has none).

## 2. Decisions

| # | Decision | Alternative rejected |
|---|---|---|
| D1 | **Reference emulator: Mednafen `vb`**, the same release already pinned for the PC-FX. One V810 lineage for both families. MAME `vboy` is the second voice. | MAME first: its V810 differs from the project's processor reference, which would give two contracts for one chip crate. |
| D2 | **The processor is a second profile of `top-v810`** (`Nvc`): PIR `0x5346`, CLI, SEI, XB, XH, REV, MPYHW, 20 MHz, 16-bit bus with the two wait settings of WCR. | A new `top-nvc` crate: it would copy 4,000 lines to add six instructions. |
| D3 | **The canonical picture is a stereo pair.** The machine delivers, per display frame, a left and a right picture of 384×224. The core never mixes the eyes. The desktop composes them: one eye, side by side, anaglyph with selectable colours, and later a head-mounted output. Until the kernel carries a view index (KERNEL-GAP K1), the machine packs the pair into one canonical picture of 768×224, left eye in columns 0..383 and right eye in 384..767, and declares that layout as a property of the source. | Anaglyph inside the core: it destroys information, cannot be undone by the desktop and bakes a colour choice into savestate screenshots and movies. Two video sources, one per eye: the session assumes one picture source per field. |
| D4 | **A pixel is an amount of light, not a colour.** The pixel code carries the emitted light of one LED for one frame, computed from the 2-bit level, BRTA/BRTB/BRTC and the column table repeat. The red of the display is a presentation profile (default red on black; grey and other tints are options). | A 2-bit index with a fixed four-shade palette: wrong for fades and for the column-table brightness tricks. |
| D5 | **Time base 20,000,000 ticks per second**, one tick per processor clock. Every hardware clock in the research note is an integer number of ticks. | A finer base for the brightness pulses: not needed, brightness is computed per column, not simulated per pulse. |
| D6 | **The VIP draws in the 28 blocks of 8 rows the hardware reports**, into the hidden frame-buffer pair, with a cost per block (U-4127). The display pass reads the shown pair column by column at its display time, so direct frame-buffer writes during display are visible where the hardware would show them. | Draw the whole frame at once when drawing starts: SBCOUNT, SBHIT and OVERTIME would be fiction. |
| D7 | **Display frame of 400,000 ticks** held in one constant of `top-vip` until U-4120 settles. | Model the mirror as a resonator: no evidence it is software-visible beyond the documented status bits. |
| D8 | **Exact profile only (settled 2026-12-25, VB-PERF).** With peripheral clock batching, `HALT` skipping to the next interrupt edge, and `NvcCpu::leap` on private memory (bit-identical to single-clock stepping, no savestate layout change), `Exact` runs at 2.42×–8.89× real time across idle, typical, and heavy synthetic scenes (1.39× real time with full-screen colour-origin tracing). No Play profile is needed. | Separate relaxed Play profile: unnecessary now that Exact clears real time by a wide margin. |
| D9 | **The VSU emits native samples at 125,000/3 Hz**, 10 bits per side, through its own sound source; resampling is the shared path. | Generate 48 kHz directly in the chip: breaks the project rule that chips emit native samples. |
| D10 | **Battery RAM size comes from the cartridge identification** (hash table first; 8 KiB for an unknown image, fitted from the start). *2026-12-24:* there is no table. Every pak that the MAME software list (CC0) gives a battery RAM has 8 KiB, which is the default, and the host writes no file until a program changes the RAM, so a table of the other paks could only lose a save by being wrong. | Always allocate 16 MiB: wasteful in savestates. |
| D11 | **The link port is modelled as unconnected hardware** in `top-vb`: registers read and write, an internal-clock transfer completes after 160 µs and receives all ones, an external-clock transfer never completes. | Leave the registers unmapped: homebrew that probes the port would hang differently from hardware. |
| D12 | **Controller mapping:** left pad to the host pad's direction pad, right pad to the right stick. The controller declares both direction pads (ADR-0065), so the player can bind the right one to anything. The low-battery bit is a debugger switch, off by default. | Expose the battery flag as a player setting: it has no player value. |
| D13 | **Machine tag `VBOY`** for chunked state files; domain id, source ids and schema lock rows are assigned at integration by the guardian. | Pick numbers now: parallel plans collided on numbers before. |

## 3. Crate map

| Crate | Layer | Content | Depends on |
|---|---|---|---|
| `top-v810` (existing) | chip | adds the `Nvc` profile | `top-state` |
| `top-vip` (new) | chip | VIP: memory, registers, interrupts, display sequence, column table and brightness, drawing of worlds, characters, objects | `top-state` |
| `top-vsu` (new) | chip | VSU: wave tables, six channels, envelope, sweep and modulation, noise, mixing | `top-state` |
| `top-vb` (new) | family | board: address decode, work RAM, timer, game pad port, link port, wait control, interrupt levels, cartridge slot, profile and timing constants | `top-state`, `top-cart` |
| `top-cart` (existing) | — | adds `vb`: header, sizes, battery RAM | — |
| `top-machine-vb` (new) | machine | assembly, scheduler, picture and sound output, state, session entry | `top-v810`, `top-vip`, `top-vsu`, `top-vb`, `top-cart`, `top-core`, `top-bus`, `top-audio`, `top-state`, `top-time` |

The pattern follows `top-a8` / `top-machine-a8` (ADR-0039) and the kernel
public API plan: chips know nothing of the board; the family crate owns the
wiring; the machine crate is the only one that sees the kernel.

## 4. Foundations needed from the shared architecture

| Id | KERNEL-GAP | Why | Interim |
|---|---|---|---|
| K1 | **A canonical frame cannot carry two views.** `top-bus::av::Span` has a raster and a time, no view. | The stereo pair is the machine's real output (D3). The same need returns with any two-screen system. | Side-by-side packing in one picture plus a layout property on the source. |
| K2 | **The picture is not a raster.** The display lights one column of 224 LEDs at a time; `Span` describes pixels serial in time along a line. | Honest timing of when light is emitted, for the debugger's event view and for latency. | Deliver each eye as 224 row spans stamped at the end of that eye's display window. |
| K3 | **Stereo composition in the presentation layer**: one eye, side by side, anaglyph, and a tint profile for a light-only source (D4). | Desktop and screenshots. | Show the packed side-by-side picture untouched. |
| K4 | **Numbers at integration**: domain id (`top-time`), picture and sound source ids (`top-bus`), schema lock family, facade registration (`top-systems`). | The run that wrote this plan may not touch them. | Crates stay out of the workspace. |
| K5 | **`top-v810` profile parameter.** The crate is one profile today; adding a second changes its behaviour digest and its state identity. | D2. | None; first implementation ticket. |
| K6 | **Two direction pads on one controller** in the input schema, to be checked against the host API. | D12. | Map the right pad to four buttons. |

## 5. Execution profiles

- **Exact:** the only profile. Processor per instruction with bus beats as
  `top-v810` models them; the timer, pad and link on the tick grid; the VIP
  per column for display and per 8-row block for drawing; the VSU per native
  sample. On unobserved, uncounted runs, `Machine::advance_fast` batches
  peripheral clocks (`tick_many`, `Sound::advance_many`), skips `HALT` to the
  next interrupt edge, and leaps private-memory instructions via
  `NvcCpu::leap`, keeping state and A/V output bit-identical to single-clock
  stepping.
- **Play:** not needed (D8, settled by VB-PERF on 2026-12-25).

### VB-PERF measurements (`top-bench`, release fat-LTO, `x86_64-linux`, `--warmup 3 --fields 6`)

| Workload | Before (insns/frame) | After (insns/frame) | Delta | After speed |
| --- | ---: | ---: | ---: | ---: |
| `vb-idle` | 153.82 M (20.93 ms) | 9.55 M (2.25 ms) | −93.8% | 8.89× RT |
| `vb-typical` | 438.49 M (61.45 ms) | 97.37 M (8.26 ms) | −77.8% | 2.42× RT |
| `vb-heavy` | 465.37 M (61.86 ms) | 120.10 M (7.85 ms) | −74.2% | 2.55× RT |
| `vb-heavy-colour` | 519.88 M (70.60 ms) | 175.67 M (14.35 ms) | −66.2% | 1.39× RT |

## 6. Debugger and desktop

Debugger (family extension under `crates/top-host-api/src/debug/family/vb.rs`):
processor and system registers; memory regions; VIP viewers for the 32
worlds, the 1,024 objects, the character tables, the background maps, each
of the four frame buffers, the column table and the brightness registers;
a drawing timeline per block; the VSU channels with wave and modulation
tables; timer, pad and link state.

Desktop: one library entry; the stereo mode and tint settings (apply live);
the controller mapping of D12; save RAM beside the content as for other
cartridge families.

## 7. Work breakdown

Sizes: S up to half a day, M one to two days, L three days or more, for one
thread. Order is dependency order; items at the same depth run in parallel.

| # | Ticket | Size | Depends on |
|---:|---|:---:|---|
| 1 | VB-REF: pin the reference emulator and add the CLEAN-ROOM row | S | — |
| 2 | VB-ADR: family ADR (D1..D13, machine tag, numbers from the guardian) | M | 1 |
| 3 | VB-K1: views in the canonical frame (K1, K2), shared architecture | M | 2 |
| 4 | VB-CPU1: `top-v810` profile parameter, PIR, CLI and SEI | M | 2 |
| 5 | VB-CPU2: XB, XH, REV, MPYHW with their clocks | S | 4 |
| 6 | VB-CPU3: bus beats and waits on a 16-bit bus, WCR | M | 4 |
| 7 | VB-CPU4: tests of the added instructions, digest refresh | S | 5, 6 |
| 8 | VB-CART: `top-cart::vb` header, sizes, battery RAM | S | 2 |
| 9 | VB-BOARD: `top-vb` decode, work RAM, interrupt levels | M | 2 |
| 10 | VB-TIMER: hardware timer with its edge cases (U-4124) | S | 9 |
| 11 | VB-PAD: game pad port, hardware and software read | S | 9 |
| 12 | VB-LINK: link port as unconnected hardware (D11) | S | 9 |
| 13 | VB-VIP1: specification re-read; memory, registers, interrupts | M | 2 |
| 14 | VB-VIP2: display sequence, column table, brightness to light | M | 13 |
| 15 | VB-VIP3: normal worlds, characters, palettes, backdrop | M | 13 |
| 16 | VB-VIP4: H-bias and affine worlds | M | 15 |
| 17 | VB-VIP5: object worlds and the four groups | S | 15 |
| 18 | VB-VIP6: drawing cost, SBCOUNT, SBHIT, OVERTIME (U-4127) | M | 15 |
| 19 | VB-VSU1: specification re-read (U-4131); wave channels, envelope, interval | M | 2 |
| 20 | VB-VSU2: sweep and modulation channel, noise | M | 19 |
| 21 | VB-VSU3: mixing and native sample output | S | 19 |
| 22 | VB-MACH1: `top-machine-vb` assembly, scheduler, reset, interrupts | L | 4, 9, 13, 19 |
| 23 | VB-MACH2: picture output as a stereo pair, sound output | M | 22, 3, 14, 21 |
| 24 | VB-STATE: state chunks, schema lock, identity tests | M | 22 |
| 25 | VB-SESS: session and facade registration, identification, save RAM | M | 22, 8 |
| 26 | VB-DESK1: library entry, input mapping | S | 25 |
| 27 | VB-DESK2: stereo modes and tint in the presentation layer (K3) | M | 23, 3 |
| 28 | VB-DBG1: debugger, processor and memory, VIP viewers | M | 25 |
| 29 | VB-DBG2: debugger, VSU, timer, pad | S | 25 |
| 30 | VB-COMPAT: run the library, compatibility rows | M | 23, 25 |
| 31 | VB-PERF: speed measurement, Play decision (D8) | S | 30 |
| 32 | VB-RA: achievements memory map and cheats | S | 25 |

## 8. Risks

1. **Stereo in the shared picture contract (K1).** It touches the kernel
   interface every family uses. The side-by-side packing keeps the family
   moving, but screenshots, movies and the bench inherit a double-width
   picture until K1 lands.
2. **Drawing cost (U-4127).** Documentation gives only the empty picture.
   The contract is the reference's constant time per block, single-source, so
   OVERTIME never happens; software that draws too much is not slowed down.
3. **A second profile in a shared processor crate (K5).** `top-v810` is in
   the PC-FX hot path with a pinned behaviour digest and savestate identity;
   the profile must cost the PC-FX nothing and must not change its state.
4. **Byte writes to video registers.** The chip takes 16 bits of the
   processor register on a byte write to an even address. `top-v810` hands
   out the byte only, so the high half is lost until K5 adds it.
5. **Brightness to light (U-4126).** The lit time of a pixel is settled. The
   curve from lit time to shade is a presentation choice without a
   measurement behind it.
