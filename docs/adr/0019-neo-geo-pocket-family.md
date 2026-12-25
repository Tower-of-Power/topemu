<!-- SPDX-License-Identifier: MPL-2.0 -->
# ADR-0019 — Neo Geo Pocket and Pocket Color as one native family

- Status: accepted (2026-12-17, orchestrator under the owner's delegation; opus-5.5 review, one revision round). Note of 2026-12-24 in "RTC lifecycle": rule 2, amended by [ADR-0069](0069-session-clock.md). Rewind policy amended 2026-12-25.
- Date: 2026-12-17
- Decider: orchestrator after cross-family review
- Scope: [#325](https://github.com/Tower-of-Power/topemu/issues/325) in [M-NGP](https://github.com/Tower-of-Power/topemu/issues/350), [approved plan](https://plans.paulo.dev/p/m-ngp-neo-geo-pocket-e-pocket-color-b1adcf98) D1–D10

## Amendment (2026-12-25)

Remove rewind onto a divergent timeline from the detach cases in
"One host writer", item 4. A rewind inside one launch stays on the session's own
lineage in every family. An attached session keeps confirming battery saves
after rewind and writes the restored image, even if the file holds a newer
image. Foreign or uncertain savestate-file loads still detach and notify the
player. Replay and competing sessions remain detached. See
[ADR-0070 T4](0070-save-media.md#25-states).

## Context

A monochrome cartridge can show eight greys on a Pocket and a BIOS-selected colour palette on a Pocket Color. Changing games on either console preserves its clock and setup. Moving a cartridge to the other console takes the game's flash save with it. Loading an old state must reproduce both sets of bytes without undoing a later save by either machine.

This record fixes the software contracts. The six specs below own the hardware evidence, confidence and divergences. Use ares at `99a40a48677075c4b6b120ef69c656fe48fbed98` as the reference and Mednafen, MAME and RACE as comparisons under the [clean-room policy](../process/CLEAN-ROOM.md). Implement from those specs and independently authored tests. Keep single-source results labelled. The [unknown ranges](../unknowns/RANGES.md) reserves U-1300–1359. A workaround requires [registration](../process/HACKS.md) before use.

## Decision

### Family and device ownership

Build one static `System<Ngp>` in `top-core::ngp`. The [top-ngp](../../crates/top-ngp/src/lib.rs) family crate owns the Pocket tick rate (`top_ngp::TICKS_PER_SECOND`, the only definition of 12,288,000) and the battery calendar ([rtc](../../crates/top-ngp/src/rtc.rs)), with their local tests. Run `cargo test -p top-ngp --lib` to exercise them independently. `top-core::ngp` re-exports `Rtc` and owns the composition, so existing paths keep working. The family crate depends only on the foundation crates and must remain independent of `top-core` and `top-content`. The two host systems have distinct board, firmware and profile identities. Desktop and headless use the same resolver and session. The [SMS/GG](0015-sms-gg-family.md) precedent supplies the family boundary and [Neo Geo CD](0016-neo-geo-cd-family.md) the independent timebase and shared-save precedent.

| Owner and specification | Boundary |
|---|---|
| [CPU](../../crates/top-tlcs900/src/lib.rs) and [extract](../specs/ngp/tlcs900h.extract.json) | `top-tlcs900` owns the TLCS-900/H ISA, generated decode and disassembly, queue, local state counts, samples and continuation. Its bus interface carries addresses, lanes and timing descriptors. The composition decodes board addresses. |
| [MCU](../../crates/top-core/src/ngp/mcu.rs) | `ngp::mcu` owns the TMP95C061 registers, selects, interrupt arbitration, timer chains, micro-DMA sequencer, ports, serial, ADC and watchdog. The CPU's four LDC channel tuples are the single register file used by DMA. Keep selectors, in-flight work and pending sources in the MCU. |
| [SYS](../../crates/top-core/src/ngp/mod.rs) | The board owns decode, clocks, gear, console I/O, the [RTC](../../crates/top-ngp/src/rtc.rs) wiring (the calendar device is in `top-ngp`), batteries, reset, Power, accepted events and wiring. Reuse `top-z80` on its own bus. Map the same 4 KiB at main `$7000–7FFF` and Z80 `$0000–0FFF`. The mailbox at `$BC` / Z80 `$8000` is separate. |
| [Video](../../crates/top-k2ge/src/lib.rs) | Passive `top-k2ge` owns K1GE or K2GE registers, VRAM, line latches, pixel composition and blank outputs. Emit 160 × 152 digital codes, K1GE shade or K2GE RGB444, including compatibility palette lookup on K2GE. |
| [PSG](../../crates/top-psg/src/t6w28.rs) and [board audio](../../crates/top-audio/src/ngp.rs) | A distinct `top-psg::t6w28` variant owns the common selection latch, two attenuation banks, tone and noise clocks. Share byte-format and divider helpers only. `top-audio::ngp` owns two unsigned byte holds, source selection and indexed stereo projection. Keep Sega state and goldens unchanged. |
| [Flash](../../crates/top-cart/src/ngp/mod.rs) | `top-cart::ngp` owns geometry and independent command parsers, arrays, locks, status and busy clocks per select. Guest BIOS and direct commands use the same byte interface. |

### Content, model and firmware resolution

Use one pure bounded classifier in `top-cart` for library scan and launch. `top-content` owns files, archive enumeration, hashing and firmware inventory. `.ngp`, `.ngc` and `.npc` (case insensitive) invite inspection. Run the same evidence checks for pathless or renamed bytes. Never infer board, flash manufacturer or native colour from a suffix.

1. Require the complete 64-byte header at payload offset zero. Bound decompression by the existing archive limits and the ordinary 4 MiB cartridge ceiling. Larger containers need a validated external padding map before classification. Check lengths and offsets with overflow detection before slicing.
2. Auto requires one exact 28-byte SYS §6 recognition code, including the leading space on the third-party form, mode `$00` or `$10` at `$23`, and an in-bounds executable entry. Read the LE32 at `$1C`, use its low 24 bits, and require a byte in the supplied mapped payload beyond the header. Translate CS0 from `$200000` and a fitted CS1 from `$800000` plus file offset `$200000`. Exclude erased fill added by normalization, holes and absent selects. Report the BCD ID, revision, bounded title and reserved-byte anomalies. These are classifier rules, with actual BIOS acceptance left to the guest (U-1330).
3. Match all family candidates. Return a typed conflict on multiple matches or multiple plausible archive members. Require an explicit family/member and revalidate it before launch. A structurally valid unlicensed homebrew can use explicit NGP with a diagnostic. Preserve its bytes and the BIOS check. A short header, suffix-only licence match, invalid mode or entry into a missing chip cannot win Auto. A Sega-only payload renamed `.ngc` stays Sega, a valid Pocket payload renamed `.bin` remains eligible, and a two-game ZIP never picks its first entry.
4. Resolve geometry in Flash §2 order. Prefer validated explicit evidence, then exact hash catalogue, then unambiguous length. Default to one Toshiba 512 KiB, 1 or 2 MiB device, or two 2 MiB devices for a credible 4 MiB pair. Round a noncanonical smaller image up per §2 with erased tail. Preserve verified IDs and normalization. A repeated half, disputed padding, unknown ID or unsupported map gives bounded read-only access and a reason until resolved. Never probe destructively, infer CS1 from surplus length alone or silently apply a save for another geometry (U-1352).

**Auto always selects NGPC.** Explicit NGP selects K1GE even for `$10`. Dual-mode and colour-only software share that flag. Let the firmware and game choose the mono path or show their own warning. On K2GE, reset native, accept MODE writes from the issuing main instruction in BIOS space per Video §7 and SYS §10 (U-1334/1340). The BIOS chooses compatibility for `$00` and owns its palette. Expose both library rows and the resolved board.

Require exactly 65,536 user-supplied bytes and an exact raw SHA-1 in the matching `top-content` role (SYS §11). Prefer World for the chosen board, then the other production mono row if needed. Honour an explicit revision or fail. Aliases with identical bytes collapse.

| Role | Choice | SHA-1 |
|---|---|---|
| NGP | World En/Ja, also Japan/Europe En/Ja | `470781ddb614d4eca11e5a3d8a97be0e04314af6` |
| NGP | Japan/Europe En | `2f6429b68446536d8b03f35d02f1e98beb6460a0` |
| NGP | Japan En beta, explicit diagnostic only | `50db9b1c267baf88a0d969dea4f72d92e46cdfaf` |
| NGPC | World En/Ja | `edc13192054a59be49c6d55f83b70e2510968e86` |

Reject missing, wrong-size, unknown and cross-model BIOSes before publishing a session. Report model, required role, expected length and hashes and observed identity when available. Run unmodified firmware, with no HLE, boot patch, auto-press on HALT or production path to [testboot](../../firmware/ngp-testboot/README.md). Hold reset for ten local states, then read the low three reset-vector bytes at `$FFFF00`. Start with empty queue, CS0/1 disabled, Z80 held and watchdog enabled. Apply the profile before execution. Allow a virgin setup or no-cart utility session. A virgin console starts at the reset vector. With a stock BIOS and a nonzero word at `$6C7A` in retained work RAM, start in BIOS system call 0 (the entry at `$FFFE00`) with stack `$6C00`. The firmware of that console was already running, so the start keeps what it left: work and shared RAM, the clock and WDMOD at `$F0`. All four stock images write `$F0` while they run, and a start at the reset vector keeps the reset value `$80`. Let the firmware reach its switched-off wait and inspect the retained RAM. The reset vector is the battery insertion path: in the Color image `edc13192054a59be49c6d55f83b70e2510968e86` ($FF204A) and the monochrome World image `470781ddb614d4eca11e5a3d8a97be0e04314af6` ($FF1DE4) it discards the clock and asks for the setup again. The HLE BIOS always starts at its reset vector. A host reset follows the same rule and a watchdog reset takes the reset vector (SYS §§7–9, U-1332, #2175).

### One clock grid

Merging this ADR reserves **`DomainId::Ngp = 4`** in [top-time](../../crates/top-time/src/lib.rs). CORE1 (#331) adds the variant. Preserve Md=0, Cd=1, Drive=2 and Ngcd=3. One tick is **1/12,288,000 second** (SYS §12). Use checked `u64` deadlines, wide integer products and jumps to the next due phase. A “master tick” in MCU is two scheduler ticks.

| Edge | Scheduler ticks |
|---|---:|
| Master, video, provisional peripheral fc | 2 |
| TLCS input clock at gear g | 2 × 2^g |
| TLCS state, g = 0…4 | 4, 8, 16, 32, 64 |
| Z80 T-state or T6W28 input clock | 4 |
| Sound visit, 192 kHz | 64 |
| Stereo pair, 48 kHz | 256 |
| RTC crystal candidate, 32,768 Hz | 375 |
| RTC second | 12,288,000 |
| Timer taps φT1, φT4, φT16, φT256 | 256, 1,024, 4,096, 65,536 |
| ADC channel fast / slow, UART bit at 19,200 | 320 / 640, 640 |
| Watchdog periods | 131,072 / 524,288 / 2,097,152 / 8,388,608 |
| STOP warm-up short / long | 32,768 / 131,072 |
| Line, 515 master clocks | 1,030 |
| Reset field, 199 lines | 204,970 |

The host reports **1,228,800/20,497 fields/s** at reset. For stable REF use `12,288,000 / (1,030 × (REF + 1))`. Keep pacing rational until the final host conversion. Use [ADR-0005 §2](0005-presentation-enhancement-integrity.md) cut revision 1. Place cold tick zero immediately before line 152 clock 0, the VBlank transition, with no synthetic preceding IRQ. Clock phases start at zero. Elapsed-time dividers first expire after a whole period unless restored from the profile. The first complete default interval ends at 204,970. Predict the next strictly future line-152 edge once per cut from current registers, capped at 257 lines (264,710 ticks). A mid-field REF write changes live readback immediately, clamps to at least 152 and affects the next line comparison, wrapping when the retiring line is at or above REF. Keep the promised target, mark a displaced interval unaligned and predict afresh. A repeated cut emits nothing. All phases at T remain pending after `[from,T)`, including line change, input and sample zero.

Provide `NgpTimebase` and composition reference bounds for ordered Ngp endpoints. Carry the domain through [Execution](../../crates/top-core/src/exec.rs), clocks, receiving records, grants, cuts, debugger receipts and replay. Check live domains before equal-tag shortcuts, comparison, floor and alignment. Reject foreign times at external boundaries before mutation. Infallible internal comparisons of incompatible domains fail in either order, even at equal numeric edges. Sega and NGCD grids reject Ngp.

CORE1 extends [observe.rs](../../crates/top-bus/src/observe.rs) checked `domain_from_u8` and callers, [snapshot.rs](../../crates/top-state/src/snapshot.rs) `get_cut` and [top-host-api](../../crates/top-host-api/src/lib.rs) re-export consumers. Round-trip all five tags through observations, states and host times. Reject all other bytes including 5 and 255, a known foreign cut, foreign alignment and both mixed comparison orders. Preserve earlier fixtures.

### Gear and standby

Start at gear 4. A write to `$80` takes effect at its byte strobe. Latch gear per issued beat or internal span, finish work already charged at its old rate and use the new period from the next start. Direct values 5–7 continue the three-bit shift provisionally (CPU §7, MCU §16, U-1306/1312). Apply the conversion once. Never retime another clock or a pending WAIT by scaling the grid.

**Provisional phase (U-1306).** Anchor the divider at cold tick zero. On a gear change set the new anchor E to the committed end of the last span or beat charged at the old gear. With state period S, subsequent state edges fall at `E + nS` and rising CLK at `E + 2nS` for positive integers n. Work may start at E. Keep this phase across cuts, DMA and HALT. During IDLE and STOP use the projected state edges only to schedule restart. No gated device advances until restart.

| WDMOD[3:2] | After HALT retires, with next PC retained and no opcode fetch |
|---|---|
| 0 RUN | Dummy states, poll every rising CLK (two states) strictly after HALT retirement. Peripherals run. DMA can transfer while halted. An eligible completion or other serviceable interrupt wakes and vectors. Masked INT0 can wake without a vector. |
| 2 IDLE | Freeze clocked MCU work with residual phases preserved. NMI, INT0 or reset wake. Restart at the first state edge strictly after asynchronous wake. |
| 1 STOP | Also stop the oscillator. Restart at the first state edge strictly after wake tick plus selected warm-up. For reset use zero warm-up. |
| 3 | Reserved, report unsupported standby on entry pending U-1316. |

In IDLE and STOP retain requests, with no DMA transfer or wake from DMA or INTTC alone. Arbitrate after restart. A masked INT0 resumes at the next PC. For all three modes the battery clock continues. Keep external raster, sound and enabled Z80 running independently until actual power-down (MCU §§14–16, U-1314/1316/1333). Save and trace gear changes, anchor E, old and new period, charged remainder, standby entry, gate mask, wake cause, warm-up deadline and first resumed edge.

### What happens at one tick

Use [ADR-0002 §§3–8](0002-timebase-and-scheduling.md) and [ADR-0007](0007-amendments-from-first-implementation.md). Start Exact and Fast with the same resource table. The main engine and its DMA substitute share one bus slot. The sound CPU has another. Advance each to the common frontier of every resource it touches. A grant reserves time, a strobe applies one effect, and release permits another grant. Use `grant < effect = end` for TLCS beats pending U-1300/1324. Preserve Z80 cycle-specific offsets and samples.

Tie revision 1 is a software choice. **Sample before changes, then start after changes.** At t capture pin samples, read data, line/pixel inputs and the sound visit's inputs from state strictly before t. A read side effect belongs to the change phase. Resolve changes in this order, independent of host traversal.

1. Apply timestamped host events in acceptance order. Map stick, A, B and Option to `$B0` bits 0–6, keeping diagonals and recorded raw combinations (U-1329). Power drives `$B1.0` active low and uses the existing `$B3.2` gate for NMI. A held press adds no edge. Record reset and Power separately. Reset drops ungranted work and abandons CPU results under ADR-0007 §5. Preserve effects already owed by granted transactions.
2. Advance the raster. On visible lines latch Video §10 registers, bounds and sprite snapshot at clock 0. For the provisional 480-clock drawing interval sample pixel x at clock `3x` from live patterns and palette (U-1336/1342/1343). Set BLNK entering line 152 and clear at wrap. With enables set, /VBLANK falls on entry and rises at wrap. INT4 normally uses the BIOS falling selection. /HBLANK falls at clock 480 on lines 0–150 and at clock 0 on entry to the terminal line. Release at each corresponding line end. No pulse on line 151. Gate the active-low waveforms with `$8000`, recomputing after control writes (U-1318/1337/1341).
3. Propagate actual TI0 rises into externally clocked T0. Process the prescaler and timers in numeric order, cascading matches, captures and output changes per MCU §§7–9. Derived pin transitions are consequences of the driving change, never another CPU sample. Route TO3 rises into the Z80 IRQ latch. Then service serial, ADC, watchdog, RTC and flash deadlines. Watchdog expiry beats a simultaneous kick. Overflow asserts INTWD and also resets the CPU if WDMOD.1 is set (MCU §13). The alarm drives INT0 separately from its pending bit. If a timed operation completes on a flash read, return pre-edge status once, then leave array mode ready for the next read. No link peer supplies data.
4. Commit due **main** effects, either a DMA beat or a TLCS beat, in increasing byte order. Apply register writes, read clears and pin consequences once. A zero written to a request bit clears even a coincident assertion. A late TI0 rise caused by a control write runs the same edge logic once. Finish a DMA unit after its last effect, update pointers and count, disarm on zero and pend INTTC. Retain requests that arrived after consumption. A DMA grant and a CPU grant cannot own this slot together.
5. Apply Z80 effects after main effects. `$B9=$55` resets and starts at zero, clearing local IRQ/NMI, `$AA` stops new execution. Honour already granted strobes once. Neither command erases RAM, mailbox or PSG. `$BA` strobes coalesce until the next eligible boundary, NMI ahead of IRQ. Z80 `$C000` raises INT5. OUT to low port `$FF` clears the Z80 IRQ latch and lowers INT5, preserving a captured MCU request. IRQ acceptance alone leaves the board latch set. Mailbox reads have no acknowledgement. In a synthetic tie between BA and reset, reset wins. A simultaneous Z80 write wins over a main write to the mailbox or common PSG selector (SYS §§3–4, MCU §18).
6. Commit the due 192 kHz visit using the captured pre-write inputs. Merge the old-clock transition first and the ordered write deltas second, so a noise reseed survives a coincident shift. A period write leaves the live countdown intact. Cold DAC mode freezes the PSG. `$B8=$55` selects and clocks PSG, `$AA` selects DAC. Both ports still accept writes. `$A2` changes right, `$A3` left on a separate beat. At ticks 64, 128, … take the selected post-step PSG sum divided by four or the held DAC per side. Projection v1 emits silence at index 0 and the mean of the four visits ending at tick `256n` at index n > 0. Use Q24 amplitudes rounded to nearest, ties to even, for the PSG table and DAC code/255. Accumulate wide, scale to 32767, round ties to even and saturate once to signed 16-bit L/R. Keep DC removal and speaker fold in presentation. Save the partial sum, count and next index. This box filter is reproducible and can alias (U-1349–1351).
7. Settle lines and complete the engine phases due at t. A poll uses its saved sample with retiring CPU state. Changes at t are visible to later samples. Collect new starts only after all changes. For shared RAM collect both requests before granting, keep a current grant through release, prefer main (including DMA) on a free tie and retry a losing Z80 request one T-state later until free. No overlap, duplicated read or private HALT shortcut (U-1327).

**Interrupt and DMA boundary.** Capture pending latches with occurrence IDs and routing at the CPU poll. Repeated assertions of an already pending source coalesce until clear. A fresh request after clear has a different ID. Use MCU §§1–6. Fixed level 7 first (NMI before watchdog), then matching DMA at level 6 even if its ordinary level is disabled, then enabled ordinary levels 6 down to 1. Require level ≥ retiring IFF for maskable service. Break DMA ties by lowest channel and other ties by lowest vector. A masked routed request stays pending, with no ordinary fallback. DI blocks DMA. Duplicates shadow behind the first channel. For IRQ, latch the selection once and acknowledge the selected latch at vector fetch, using the MCU fallback `$28` if withdrawn. Keep held-level INT0 and its software clear semantics separate (U-1301/1313).

A DMA winner consumes its pending latch at acceptance before any transfer. It replaces the next opcode when running or dummy cycles in HALT RUN. No frame, IFF change or HALT release. Keep a distinct resumable unit. Budget four internal setup states then source read and destination write using CPU beat splitting and waits (8 states byte/word, 12 long before extras). Counter mode `$14` spends five internal states, increments DMAS and does no bus access. This placement is provisional (U-1314). Post-adjust exactly once and decrement modulo 65,536. Suppress polls during the unit. When running, sample again at the first state edge strictly after completion, before another opcode. In HALT RUN the first rising CLK strictly after the last effect (the increment in counter mode) is the post-unit poll. A serviceable INTTC wakes and vectors there. A masked INTTC stays pending and leaves the CPU halted. The extra boundary is arbitration latency, separate from the unit cost. Independent devices continue between beats.

### Tie witnesses

For **each** row vary the event in the first column around the named edge t. Use legal CPU edges and shift fixture phase or place exclusive cuts at t−1, t and t+1 ticks where one-tick guest spacing is impossible. Compare straight, split and fresh restored runs at a common end, including ordered samples, grants, strobes, request IDs, state, pixel codes and indexed PCM. Require exactly one of each due effect. The three columns describe event placement, independent of where the run splits.

| Event relative to t | t−1 | t | t+1 |
|---|---|---|---|
| Power falls with gate open, or pad changes, against CPU poll or port read | New edge or bits | Old sample, change retained | Old sample |
| Gate enable against Power fall | NMI | No NMI | No NMI |
| REF lowered below current line against line end | Wrap | Old comparison | Old comparison |
| Scroll DMA or sprite write against line latch, palette write against pixel | New | Old | Old |
| TI0 rise against T0 enable strobe, initially off | No count | No count | Count once |
| Line 152 falling INT4 or T0 match against retirement sample | Eligible | Pending for later | Pending later |
| Timer, ADC or INT4 assertion against software clear | Clear | Clear | Pending |
| TO3 rise against Z80 IRQ sample | Seen | Later sample | Later sample |
| TO3 rise against Z80 OUT FF | Clear | Clear | IRQ latched |
| DMA source against poll with IFF=6 | Unit replaces fetch | Wait for later poll | Wait for later poll |
| Terminal count against next running arbitration sample | INTTC eligible | Still invisible | Still invisible |
| Eligible HDMA source against HALT RUN rising CLK | Start one unit, stay halted | Pending for next rise | Wait for next rise |
| HALT unit pends INTTC against rising CLK | Serviceable wakes and vectors, masked leaves INTTC pending and CPU halted | No poll during completion, decide at next rise | Still busy, decide at first rise after completion |
| Alarm raises enabled edge-mode INT0 against running CPU poll | Eligible if unmasked | Pending for later poll | Wait for later poll |
| Main shared request against Z80 request, free initially, both span t+1 | Main holds | Main wins | Z80 holds |
| Main mailbox write against Z80 read | New | Old | Old |
| Main mailbox write against Z80 write | Z80 wins | Z80 wins | Main wins |
| Main PSG latch against Z80 data | New selector | New selector | Old selector |
| BA or INT5 rising against corresponding CPU sample | Seen | Later sample | Later sample |
| BA strobe against Z80 reset/run | Cleared | Reset wins in a synthetic tie | Pending |
| INT5 rise against MCU acknowledge of older INT5 | Coalesces before clear | Clear then new request | New request later |
| Gear write against next independent start | New rate | New rate | Old rate |
| WAIT release against hold sample | Proceed | Hold | Hold |
| NMI against IDLE restart edge | Can resume | Later edge | Later edge |
| INT0 rise against candidate IDLE state edge | Restart at t | Restart at t + S | Restart at t + S |
| STOP INT0 rise plus warm-up against candidate state edge | Restart at t | Restart at t + S | Restart at t + S |
| Watchdog service against expiry | Postpone | Expire | Expire |
| RTC disarm against matching minute carry | No match | Match latches edge-mode INT0 pending, then line goes low | Match then later release |
| Timed flash completion against poll | Array | Busy | Busy |
| DAC write or source switch against visit and PCM index 4 at tick 1,024 | Fourth visit changes | Old four visits | Old four visits |
| Output deadline against exclusive cut | Included | Pending | Pending |

For both INT0 standby rows drive enabled edge-mode INT0 alone. At restart require a vector if serviceable and the retained next PC without a vector if masked. In STOP vary the rise around `t − warm-up` for both durations. Verify no arbitration during warm-up.

In a synthetic fixture, end a gear 0 → 4 write at tick 100, off the cold 64-tick grid. The next state ends at 164 and the next rising CLK is 228. With a queued six-state HALT starting at 100 and no waits, retire at 484. The first HALT RUN poll is at 612. Inject HDMA at 611, 612 and 613 and check the row above.

Also trace a full reset raster (152 TI0 rises, one BLNK interval), HBlank → T0 → DMA → `$8034` with alternating offsets, INT4 rising versus falling selection, TO3 → IRQ → OUT and repeated `$C000` without OUT. At ties between DMA channels invert source-vector order and require channel 0 first. At a Z80 restart collide a pending BA with reset on both sides of the strobe. Check coalescing, held RAM and retained mailbox. At any T ≥ 0, `[0,T)` contains exactly `ceil(T/256)` stereo pairs.

### Amendment to ADR-0004 — TLCS-900/H

Extend [ADR-0004 §§0, 2, 5, 7 and 11](0004-cpu-core-form.md) for a third table-driven micro-op core alongside 68000 and Z80. Keep the SH-2 form and existing table grammars. Adopt [EXTRACT-FORMAT v2](../specs/EXTRACT-FORMAT.md) only for `(2, tlcs900h)`. CPU1 builds the engine, continuation, actions and disassembler. CPU2 adds physical timing to **that same engine**. No instruction-at-once fallback. Preserve the no-unsafe, integer-only, guest-safe rules of §10.

#### Before issue

The composition supplies a pure descriptor function of 24-bit byte address, board decode and current MCU chip-select state. It returns bus width and programmed extra states, with external-WAIT eligibility. Fixed low I/O, ROM, work, shared and video decode precedes CS0…3 then BEXCS. Use SYS §§1–2 and MCU §15 for board windows. At normal boot, ROM, work, shared and video are wide. Low I/O and both cartridge selects are byte-wide. Use Toshiba codes 0/1/2/3 = +2/+1/+1 with external WAIT/+0. Keep absent selects timed, returning zero. Use zero extra low-page synchronization states for the Pocket baseline (U-1324–1326). Test the generic CPU's CLK-dependent I/O synchronization separately.

At **each** refill window or logical transfer start, after same-tick changes, the engine snapshots the descriptors for up to four possible byte addresses, wrapping each at 24 bits. A demand fill is its own one-beat transfer. This is a bounded configuration lookup before `Start`, with no bus request, memory preview, pin sample or time charge. Keep the latch in machine state until exit. A CS write cannot reprice an in-flight transfer or retry. Decode the actual target at grant, using the retained beat width and lanes. Resolve dynamic WAIT only on issued beats.

- **Transfer loop.** Walk ascending offsets, low byte first. Use a word for an aligned pair on a wide bus and a byte otherwise. An odd wide long is B/W/B, a narrow long four low-lane bytes. Split based on each beat address (U-1324). Advance by bytes committed. At most four beats, each with its own offset, lanes and request ID. A beat quotes **two local states** (T1 and T2) plus programmed waits per CPU §§7–8. Thus at gear 0 a zero-wait beat costs eight ticks. SYS §12's four ticks measure one state. External holds extend between T1 and T2.
- **Window loop.** Merge adjacent internal tokens. Consume `f` and `dN` from the four-byte FIFO, advancing PC once per byte. On empty, demand a beat immediately. Charge the leading opcode miss in full. Accumulate later inline and suffix miss quotes against the next internal window of this instruction only. Subtract once, floor at zero, clear debt and discard any remainder at exit. In remaining budget refill at PC + occupancy at the earliest opportunity only if two slots are free and the whole quote fits. Use at most N budgeted states and four refill beats for `iN`. Idle out residue. WAIT holds add elapsed time without using more budget. Writes never snoop the queue. Redirect `x` flushes even on a taken jump to fallthrough. The trailing `i2` offers the target read once.
- **Edges.** The engine selects declared beat, idle and exit edges from saved descriptors and counters. Attach zero-time operations (consume, redirect, HALT) to transitions. No zero-time cycle or private loop in an action. Unroll shifts to at most 16 steps. Give repeat and final elements distinct paths, returning to dispatch at every element without refetching the prefix on continuation. An interrupted repeat stacks instruction start, a final element stacks next PC. For independent BC, zero means 65,536. An XBC alias has no finite whole-run guarantee (CPU §5, U-1302).

#### Engine positions and restart

Each expanded timed step has positive duration, at most one bus cycle and one in-cycle sample. No pre-cycle sample. An action executes once before `Start`, stores operands, latches and a declared condition, and cannot read inputs, invoke the bus or assign the next step. Only the engine advances the continuation.

| Position | Stop and resume contract |
|---|---|
| Start | Check the exclusive limit before each request or retry. Issue the latched request. Posted blocks with the same sequence. Granted retains timing and sample obligation. An open wait blocks until resolved. Re-read the bound after every bus call. |
| InCycle | Stop before a due sample at or beyond the bound, including inline Done and internal idle. Save None/Due/Taken, open or exact edge, received values and IDs. A taken sample cannot run again. |
| Finish | Stop before each finish and every target access at the bound. The composition applies the strobe once. Pending keeps the same transaction and consumed-sample mark. Inline Done skips finish and retains returned data until any owed sample is taken. |
| Commit | Once result and sample obligations are satisfied, commit once, advance time and sequence, then follow the recorded edge. Preserve an unpaid internal span across an earlier cut. No replay of stack reservation, address update, destructive read or write. |

For TLCS the poll is at the **start of the final state** of the last beat or idle, anchored one local state back from actual end, including waits (U-1301). No poll between prefix and opcode, between split beats or during entry. Poll per repeat element and at HALT RUN rising CLK. Decide acceptance against retiring IFF, including EI and RETI. Suppress further polling through entry until the first handler instruction retires. Preserve ADR-0007 §3 edge ordering for effect-first kinds on other cores.

If the final path is unknown until a read returns, retain a conditional input snapshot at the candidate edge. For example CPIR can continue on the read or terminate after an extra `i1`. On continuation use the saved candidate, on termination discard it without accepting anything and poll in the trailing idle. Cover a window exhausted by inline demand the same way. The conditional snapshot is engine-owned and stoppable. Only the selected poll can consume an occurrence. Never reconstruct earlier levels from a later line value.

**Serializable continuation.** Keep architectural registers and control tuples, bank and alternate flags, INTNEST, instruction start and PC, queue bytes/head/count, decode space, prefix and fields, effective addresses, partial data and write masks, condition, repeat position, entry/standby and deferred-poll state. Include descriptor base/count/entries, beat offset and lanes, budget, demand debt, gear and phase, charged residue, request and sequence, timing, result, candidate and selected sample state. Retain the composition's matching transaction, receiving records and arbiter separately. File uses stable `form_id, digest, behaviour_rev, segment, step, position` with segment 0 decode, 1 execution, 2 entry, 3 standby and 255 absent. Give unfinished prefix paths stable IDs. Validate the pair before resuming. No raw dispatch pointers or File table indices.

#### Generator obligations

[tablegen](../../tools/tablegen) emits checked-in tables and disassembly from the description. `tablegen --check` must reproduce them. CPU1 seals IDs, actions and control flow. CPU2 requires physical expansion against the independent extract for every path. Refuse emission on any failed obligation.

1. Unique keys, disjoint selectors and complete dispatch including illegal exits. Enumerate lead and constrained second bytes, prefixes, fields and suffix opcodes. Distinguish `F3 13` from `F3 03`. Consume through the rejected byte only. Cover all 393 current form families with their modes and every special entry.
2. All actions exist and are used. Every declared condition has an edge, including taken/miss, valid/high, enable/disable, repeat/final, illegal and entry. Prove progress and local bounds by decreasing bytes or budget, bounded shifts and one repeat element plus recurrence. No hidden control flow or unbounded zero-time path.
3. Compare **ordered** expanded kinds, stream consumption, widths, offsets, lanes, waits, state counts, flushes and sample indices for each path, using finite queue, alignment, width and wait classes and symbolic external holds. Check prefix cost once, `ik` including zero, nominal totals under CPU §7 preconditions and cold-demand deltas separately. Check exception stack/vector 16/16, 16/8, 8/16, 8/8 at 18/22/24/23 states with the special 8/8 budget (U-1307). Reset has ordered W+B on wide memory and no asserted total. Require a single selected poll where specified, including conditional candidates and deferred entries.
4. Seal each form's reachable segments, edges, samples, latch roles and action revisions in `continuations.lock`. Before the first release CPU2 may re-seal changed continuations for physical timing with a `behaviour_rev` bump. Check `actions.lock` arm and whole-CPU behaviour digests against the trusted base under ADR-0007 §12. Validate timing anchors at composition construction. Static checks cannot prove computed addresses, values or silicon timing. Use the rig for semantics and independent traces for timing.

#### Per-CPU rig row for ADR-0004 §11

Use [CPU-VECTOR-FORMAT v1](../specs/CPU-VECTOR-FORMAT.md), both [manifest-pinned suites](../../corpus/oracles/tlcs900h.sha256) and the [disagreement ledger](../specs/CPU-VECTOR-DISAGREEMENTS.md). The following is the TLCS-900/H row, split by field for review.

| Field or contract | CPU1 | CPU2 |
|---|---|---|
| Header, `id`, `reference`, `instruction`, `memory_initial` | Validate format/version, suite, provenance and unique IDs. Retain optional citation. Cold empty queue, instruction bytes at initial PC, bounded sparse RAM and one retirement before successor. MAME seed bus is byte wide. | Same setup plus independently specified queue, WAIT and input scripts for timing tests. |
| `initial` → `final` | Load and compare PC, raw SR (15/11 set, 10 clear), `f_alt`, independent `bank`/RFP, all four banks of XWA/XBC/XDE/XHL, XIX/XIY/XIZ, `xssp` as single XSP, all four DMA source/destination/count/mode tuples. Mask only producer-specific `xnsp` via a CPU1 ledger entry for both suites. | Same. No implicit flag masks. |
| `memory_final`, `data_accesses` | Compare every listed byte and the exact sorted distinct set of kind/address/value, including unchanged writes. Empty asserts none, null is unavailable. | Keep these checks. |
| `bus_events` | Compare ordered data bytes, including stack and repeated taps, with kind/address/value and region. Preserve byte tap order. Defer MAME `instruction-stream` including lookahead. Null supplies no trace. | Compare stream events and interleaving, ledger MAME prefetch differences against CPU §8. Use the extract for model ordering. Require explicit scope for unclassified events before asserting a comparison. |
| `bus_clock` and `cycle` | Validate schema only. Neither seed gives event timing. | Compare stamps only with a declared matching clock and phase. Use separate expected expansion, samples and elapsed states for untimed seeds. Never synthesize stamps from totals or array positions. |

Run every vector straight, split at **every stop point** with Positional save into a fresh CPU **and** fresh Stateful test bus, and under seeded random bounds in `top-vectors`. Keep the append-only observation log outside restore. Compare each run to the oracle within scope and to straight execution for all model events, final state and timing.

Fail on unspecified reads. CPU1 has one exemption for the MAME seed while `instruction-stream` comparison is deferred. Log and supply deterministic zero for missing bytes fetched solely as speculative FIFO lookahead and never consumed before the stop. Track those bytes through the queue and restores. Fail on consumption, on an unspecified demand or data read, or if an exempt byte affects retirement. Keep the refill in split-run comparisons.

Exercise Posted, repeated Pending, open WAIT, inline Done, reset, split read-to-clear, interrupted repeat, HALT wake and gear changes. Inject a swapped pair of strobes and a duplicated poll and require the first differing edge. A MAME pass is single-source agreement.

Before growing the seeds, replace the [generator](../../tools/generate_tlcs900h_vectors.py)'s abort on manual/MAME disagreement with preserved observations and ledger dispositions. On regeneration record the producer build in provenance options and keep its fetch recipe next to the corpus (#327, #996). The seed run used the packaged MAME directly, so MAME-for-ai is recorded as unused; see [the producer pin](../tools/MAME-NGPC-PRODUCER.md). Include [emit.rs](../../testroms/ngp/emit.rs) by test-only path in CPU1 for the two rejected previous-bank word forms (#328). [AS build 318](../../testroms/ngp/README.md) qualifies only the checked encodings. It supplies no execution oracle.

### State identity and compatibility

Use [ADR-0003](0003-state-model.md) and [State File format 2](../specs/STATE-FILE-FORMAT.md). Allocate family tag `NGP ` (trailing space), board IDs 0 NGP and 1 NGPC in a family-local field, **behaviour epoch 1**, tie revision 1 and initial Positional schema revision 1. Start TLCS `behaviour_rev` at 1. These are first allocations. Each implementation cut appends new layouts to [schema registry](../../schemas/), refreshes [standalone IDs](../../crates/top-core/tests/standalone_ids.rs) and adds a continuity fixture. Bump affected versions and schema on layout change and the family epoch on observable change. Never reuse retired IDs or change earlier readers in place.

Bind `IDEN` v1 to the resolved board, chip and boot revisions, BIOS role and SHA-1, exact BIOS and base ROM SHA-256 and lengths (or explicit no cart), patch chain and normalized image digest, normalization map and per-select geometry. Include presence, manufacturer/device, capacity, block boundaries, protection policy, writable status and timing profile. Include the clock, tie, resource, cut, audio and input policies, event capacity, enabled configuration and hack revisions. Use this identity for state compatibility, movies and peer agreement. Filenames, host paths, writer generations and current mutable bytes are outside it. So are the inputs of one launch: RTC policy, seed, off time, start calendar and phase, and the hashes of the initial profile and flash save. The state's own chunks hold everything a resumed machine reads from them (behaviour epoch 9, #2279).

| Scalar tag / instance path | First version | Mutable contents and stable memory keys |
|---|---:|---|
| `NGP ` / `NPBD` | 1 | Board time, divider phase, event queue/cursor, gear, Power and shutdown sequence, gates, mailbox, pins, receiving records, grants, receipts, pending effects and retries. Durable keys 1 work RAM (12 KiB), 2 shared RAM (4 KiB). |
| `T9H ` / `NPTL` | 1 | TLCS architectural state and full continuation above. |
| `Z80 ` / `NPZ8` | 4 | Existing Z80 codec and continuation. Board holds and IRQ/NMI wiring stay in NPBD. |
| `NMCU` / `NPMC` | 1 | Registers, ports, priorities, pending/accepted IDs, timer phases, captures, ADC, serial, watchdog, standby, wake and DMA unit, including read data, offsets and outstanding beat. |
| `NRTC` / `NPRT` | 1 | Live calendar, run/control, oscillator and divider phase, selection, alarm bytes, arm and line. MCU pending remains in NPMC. |
| `NSDN` / `NPSD` | 1 | BIOS off path: powered-on flag, request, `$50` marker and STOP-halt ticks and the halt PC (RTC1 #336, behaviour epoch 7). The board owns it beside NPBD so the NPBD layout stays at version 5. |
| `NHLE` / `NPHL` | 1 | Optional HLE BIOS runtime state: clock-gear auto-restore flag, alarm mode and 64-byte serial TX/RX rings (issue #309, behaviour epoch 8). Zeroed for stock and synthetic boots; kept beside NPBD so NPBD stays at version 5. |
| `KXGE` / `NPGE` | 1 | Variant registers, MODE, raster and pin phases, line snapshot, fetch state and pending pixel. Volatile keys 1 patterns, 2 maps, 3 sprite records, 4 palette selectors, 5 RGB RAM when fitted. |
| `T6W8` / `NPSG` | 1 | Common latch, periods, counters, gates, LFSR, stereo attenuations and visit phase. |
| `NPAM` / `NPMX` | 1 | Selector, DAC holds, projection history, partial interval and next PCM index. |
| `NFLA` / `NPFL` | 1 | Per-chip command progress, mode, locks, pending operation, target/data, deadline, poll phase and erase acknowledgement. MediaBacked keys 1 CS0 and 2 CS1 only when fitted. |

`NRTC` version 2 (RTC1) holds the alarm bytes, selection and line in addition to the calendar, control byte and divider deadline. The boot record, outside the state identity, holds the RTC policy, seed, applied off seconds, start phase, start calendar and the initial profile hash (`Start`, `ConsoleProfile` in `top-core::ngp`).

Use `MEM ` v1 block layouts and `END ` v1. Slot retains typed scalars and stamped pages for private rollback. Positional has exact identity/schema and fixed size per configuration, including worst-case flash patches. File at field cuts carries versioned chunks and stable continuation addresses. In both byte forms encode flash as the standard 64-byte XOR-cell patch over the immutable normalized base. Neither contains the base or BIOS. Hash the reconstructed machine, including mutable flash and profile contents.

Stage a complete load. Check envelope, identity, media, schema, versions, checksums, lengths, unique paths and keys, discriminants, timing and cut invariants, continuation/transaction agreement, patch masks, fitted targets and pending operations before committing anything. Reject unsupported migrations. Failure leaves machine, output, journals and both durable images intact. On success restamp imports, invalidate derived caches and reconcile session staging per [ADR-0013](0013-debugger-stop-and-replay.md). A mid-field private replay preserves the retained A/V prefix and discards speculative effects. Writer authority and integrity claims never come from a state.

### RTC lifecycle

The host loads one profile per physical model, shared by every game and BIOS revision on that model. Persist the full opaque work and shared RAM and the battery RTC fields in NPRT (SYS §9, MCU §§20–21). Start virgin RAM at zero and allow firmware setup. Factory reset creates a new generation of that model's virgin profile with cartridge saves untouched. No CPU registers, video RAM or guest PC in the profile.

1. **Host time** is the default. At cold open take a single host timestamp and local calendar. For a virgin profile seed from that calendar with phase zero. For a retained profile use its guest calendar and phase, advancing the backed clock by `max(0, floor((now − saved_anchor) / 1 second))` whole seconds. Use absolute instants for the subtraction. The anchor is host metadata recorded with the confirmed image, never sampled again on retry. Do not overwrite a BIOS-set time with today's calendar. Apply the same run gate and minute matches during elapsed off time, preserving a latched alarm for firmware on boot. No background session launches.
2. **Fixed time** takes the configured valid calendar at each cold boot, phase zero and off-time delta zero. Preserve retained settings, control and alarm state. Setting a calendar alone never fires a match. Keep the two policies immutable until a new boot. There is no live host clock adjustment in this milestone.

   *Note, 2026-12-24 (architecture guardian, [ADR-0069](0069-session-clock.md) S9 and A5):* a session with a fixed date saves nothing of the clock. The clock part of the profile stays as it was before the session, with its stamp. A running clock can be changed by the recorded event `Clock` (wire tag 45). Both hold once ADR-0069's steps 4 and 9 are on main.
3. Record policy, seed calendar including weekday/year phase, initial fractional phase, applied off seconds and resolved start calendar in movie and replay headers, not in state identity. Seal the initial durable profile and flash diff with their hashes in the recording. Playback reconstructs from those inputs without sampling the host or applying elapsed time twice. Verify the resulting start before the first run. Peers must agree on the inputs and byte images.
4. In session count 375 ticks per oscillator edge and 32,768 edges per second, independently of gear and standby. Preserve both remainders. With `$90.0` clear the divider runs and carries are suppressed. Use live BCD reads under MCU §20 (U-1321). On a running minute carry compare the selected fields after rollover. Disarm clears selection and lowers INT0. Writes to `$98–9B` select fields, an omitted field is unconstrained and literal `$FF` is data. An armed match holds INT0 until disarm (U-1322). Leave wake, matching-cartridge checks and resume flags to firmware.
5. A restore resumes the saved phase, pending alarm and line exactly. The RTC origin, console profile and flash save a launch started from are not identity, so a File, Positional image or movie checkpoint loads in a later launch with the same board, BIOS and cartridge. The clock continues from the saved calendar, not from the new launch's. Validate the entire image in staging and enter detached play. Never silently substitute the current cold seed or import authority. Replay from a cold boot still needs the recorded inputs to match. States of behaviour epoch 8 and earlier are refused: their identity includes the inputs (#2279). Test the same recording under two host dates and a deliberately different applied seed.

### Power and confirmed persistence

**Power is guest input.** Queue press and release with tick and accepted ordinal. A press while off or waiting for power-on, including virgin setup, never fences durable publication. Distinguish three cases.

- **Frontend close.** At the next accepted cut fence publication and request a press, with release 8,198,800 ticks (40 default fields) later: a running stock BIOS shuts down at the 31st consecutive VBlank with the button down, so the 30-field launch press is too short here (U-1329, #2175). A held button adds no falling edge. A closed `$B3.2` gate suppresses NMI. Even if the guest ignores the press, keep the close deadline and fallback.
- **Launch.** A stock BIOS waits for Power after a cold boot. The session queues one press 90 default fields after tick zero and its release 30 fields later, before any input, and again after a soft reset. The HLE BIOS gets neither. The press is guest input in the machine's event queue, so states, rewind and movies hold it only while it is due (#2175).
- **Ordinary play.** A user press alone leaves publication running, including a gated or ignored press. Open the fence only on the first BIOS shutdown marker (`$50` written to `$B6` from powered-on operation), whether button-driven or guest-initiated. If shutdown is still unconfirmed after 61,440,000 ticks from that marker, including the deadline tick, lift the fence and resume ordinary confirmed publication. A `$05` wake write lifts this ordinary-play fence immediately.

At fence entry retain the last confirmed frame at or before entry as fallback and suspend new durable publication. Repeated markers or user presses cannot move the fallback or extend the deadline. A frontend close during a marker fence retains its fallback and takes over with the close budget. Do not terminate on NMI, a vector call, a marker alone or an ordinary HALT.

For v1 recognize the BIOS off path by a BIOS write of `$50` to `$B6` followed by a BIOS-space STOP-mode HALT with no intervening `$05` wake write. Require either an active shutdown request or a transition from powered-on operation, so the initial battery-insertion wait cannot end setup. Record the sequence and halt PC in the trace and qualify it against each firmware row (U-1332). Freeze ordinary execution there. Retain the final cut including completed writes, confirm the terminal interval and commit the pair before ending. The same terminal cut applies when the guest initiates shutdown. Resume later through a fresh firmware entry. Only the BIOS decides whether the retained `$4000–5FFF` range supports resume.

Run a frontend close **unpaced** for at most **five emulated seconds, 61,440,000 ticks**, from the accepted request. This product limit must cover the BIOS shutdown path plus the worst qualified flash workload, including several sequential 441 ms erases. BOOTIO1 and RTC1 record the measured request-to-shutdown length in ticks per firmware and the flash workload used. Run through the deadline tick. Without confirmed shutdown by then, warn of an abrupt close and allow only the fence's confirmed fallback to reach disk. Never flush a partial shutdown or promote speculative frames. Report I/O failure separately and keep the last complete pair recoverable.

**Flash save v1.** Key the cartridge independently of model by full base hash, normalization and resolved geometry. Use a versioned `NPFD` envelope, big-endian integers, generation u64, base SHA-256 and length, normalized digest, geometry fingerprint, bounded record count and ascending unique (chip u8, block u16, length u32, payload) records. Use the actual Flash §1 physical block lengths, including the 32/8/8/16 KiB top split. Each record replaces the entire changed block, including all-`$FF` erased results and BIOS sectors. Omission restores normalized base. Protect the entire preceding envelope with a SHA-256 trailer. Validate version, identity, count, order, exact lengths, extent, digest and end of input before applying to a fresh base.

This specializes [ADR-0003 §5.2](0003-state-model.md)'s **host save** encoding for Pocket per Flash §7. The private durable diff can contain unchanged bytes inside a replacement block. Keep it external and never use it as a repository fixture with third-party media. Savestates keep the XOR codec. Persist only completed nonvolatile effects. Baseline locks clear on cartridge power cycle, and busy operations and command progress live in snapshots only. No writable identity means no durable flash mutation.

Use Flash §§3–5 for program, erase and protect. For a qualified timed profile round reported durations up to whole ticks (33 µs → 406, 57.5 ms → 706,560, 441 ms → 5,419,008). Restrict those candidate times to the measured operation and device scope. For unqualified operations use the ares immediate baseline with one erase acknowledge. Never manufacture a DQ5 failure for an impossible program: it ends in the ordinary time with old AND data (behaviour epoch 10, #4286). Exercise pending status and restore with a scripted timed profile (U-1353–1355).

**One host writer.** Extend [session persistence](../../crates/top-session/src/persistence.rs) with a transaction over the two independent keys. The profile envelope `NPRF` v1 contains model, generation, timestamp anchor, exact RAM and clock payloads and checksum. Keep the durable projection of NPRT in the confirmed Slot alongside the RAM pages. Use an explicit empty flash member for no-cart sessions. Neither a live machine cursor nor a speculative frame is a save source.

1. Capture both images from one confirmed Slot (or the confirmed terminal cut). Queue immutable bytes and their expected profile and cart head generations. Keep last-successful images and dirty tracking until durable success. Serialize writes, rebasing queued successors only on this writer's own successful commits.
2. Under one store lock reread and compare **both** heads. On conflict detach both before any replacement. Otherwise allocate one fresh transaction generation. Stage and sync both versioned members, rename into place on the same filesystem and sync the directory. Publish a checked manifest with one atomic replacement and directory sync last. Retain the prior complete generation for recovery. Retry transient errors with the same captured bytes, checking for a previously successful manifest publication first.
3. The manifest maps each profile and cartridge key to its latest committed transaction. A transaction names both members and their hashes. Verify the pair within **each originating transaction**. A factory reset or read-only launch uses the empty member without advancing any cartridge head. After B saves, profile B's new generation and A's older cartridge generation can legitimately coexist. Keep referenced partners available. Never roll the shared profile back to A merely because A was reopened. Ignore orphan writes. On missing, corrupt or mismatched members recover the previous complete publication and warn. Warn also on an incomplete staged pair after a crash. If none exists refuse a corrupt store without overwriting it.
4. Old File loads, rewind onto a divergent timeline, replay and competing sessions use a **detached private working copy of both images**. Compare durable contents and timeline provenance before publishing the restore. A foreign or uncertain lineage detaches even if bytes happen to match. Revoke pending write authority under the same lock, notify the user and retain detachment outside guest state until unload. Later loads, confirmation, shutdown and unload cannot reattach or flush either member. Savestates keep private progress. Private rollback and run-ahead back to the same retained timeline discard speculation and preserve ordinary confirmation.

### Options and integrity

Apply [ADR-0005 §§8–10](0005-presentation-enhancement-integrity.md) at dispatch in `top-session`. Record stable option IDs and versions. Model (`ngp.model`, Auto/NGP/NGPC), BIOS and `ngp.rtc` (Host/Fixed) are hardware or seed configuration resolved at boot. The resolved board is the compatibility key. LCD grid and ghosting (`ngp.lcd.grid`, `ngp.lcd.ghosting`) are live final-presentation enhancements, off by default. Give them only resolved surfaces and presentation history. Clear history on discontinuity. They change neither machine compatibility nor canonical digests. Guest palette settings remain guest state.

| Claim | Eligibility on a clean stock boot |
|---|---|
| Hardcore | Qualified board/BIOS and recognized content, local recorded input, approved initial durable provenance and pace controls. Admit host-generated time or a prescribed fixed default. Refuse a user-entered seed. The achievement mapping of #342 (offsets `$0000..=$3FFF` = guest `$4000..=$7FFF`, in `crates/top-session/src/ngp/achievements.rs`) is in place, so the claim is enabled. |
| Ranked | Same seed and pace restrictions, agreed build, identity, initial RTC inputs and byte-identical profile and flash, local and confirmed peer inputs. Negotiate one host seed or prescribed fixed default. Refuse any mismatch before play. |
| Verify | Sealed movie inputs and initial durable bytes only, including the actual Host or Fixed seed. Admit recorded custom fixed time. No host reseeding, live input, durable publication or pace requirement. Trace-only inspection is permitted. |

Admit final LCD effects for all three. Refuse diagnostic firmware, synthetic boot, unqualified geometry, missing provenance, taint, migrated starts, live clock edits, user restores, rewind, cheats, arbitrary writes, non-default hacks and informed presentation. No claim follows a state file. Retain only claim-approved private recovery. A recorded Power event must come from the claim's input source. An out-of-band close cannot inject a successful Verify ending.

## Implementation cuts and acceptance

Merge this decision before CPU1. Use synthetic fixtures first. Supply timing stand-ins for unfinished devices and run the applicable tie witnesses at each cut. The limits below are fixture budgets in emulated time, separate from the product close timeout. Report the first different event or last milestone on timeout. Record board, options, hashes, input script, observation scope and evidence level. Mark private checks unrun when unavailable. Never attach media or dumps.

| Cut and owner | Witness and stopping point |
|---|---|
| CPU1 #328, CPU §§1–6, tablegen and rig | Within 1,024 local states per seed, check both suites in all three modes. Test the emitter through Cargo and decode/disassemble the AS examples. Stop at semantic retirement and a serializable engine. |
| CPU2 #329, CPU §§7–8 | Within 4,096 states per short script verify nominal LD XWA immediate 5 (2 demand + 3 residual), LDX 8, taken/missed JR 5/2, aligned/odd wide INC.W 6/10 and RETI 12. Add cold queue, mixed widths, WAIT across a poll, exception, repeat and HALT scripts. Stop at ordered expansion and split equivalence. |
| MCU1 #330, MCU §§1–16 | Within two seconds trace timer cascades, gear, standby and priority collisions, a zero-count wrap and a two-channel raster substitute. Restore between DMA read and write and require exactly one destination strobe, matching TC order and state digest. |
| CORE1 #331, SYS §§1–7, 10–12 | Test domains, firmware and content negatives. Synthetic only, with the explicit paired reset stub and hello, require `$004000` pending zero then `$A5` within one reset field. Suppress unrelated events and watchdog expiry in this harness only. The stub leaves the watchdog running. Longer fixtures must service or disable it with qualified encodings. |
| BOOTIO1 #332, MCU §§10–13, 17–20 | Within ten seconds check AN0=1023, completion IRQ and clear, disconnected serial, Power and RTC. With both hashed production firmware families reach video initialization and record state digests. |
| K2GE1 #333 and SND1 #334, Video §§1–11 and both sound headers | Within four synthetic fields check alternating DMA scroll, line and live palette boundaries, shade/RGB codes, two-port traces and DAC steps. Check 48,000 indexed pairs in one second and restore mid-group. Allow 30 seconds from scripted Power for both virgin setup screens and boot sound. Preserve MD/SMS PSG fixtures. |
| CART1 #335, Flash §§1–6 | Within ten seconds per synthetic case drive both selects directly and via firmware, test protected and absent targets, reset, pending restore, erase acknowledgement and impossible program. Allow ten minutes per private mono and Color game to reach play and verify a save in memory. |
| RTC1 #336 and PERSIST1 #337, MCU §§19–21, SYS §9, Flash §7 | Seed just before minute/day rollover, cover standalone alarms and each standby, then run virgin → setup → Power → reopen and initialized resume within 60 seconds per script. Check continued publication after power-on, ignored and gated presses, and marker timeout. Test confirmation on the close deadline and fallback one tick later. Inject failure after each publication step, a stale writer and a discarded prediction. A saves → B advances the shared profile → restore old A → play, reload and unload must leave B's profile and both primary saves byte-identical. |
| SESSION #338 and desktop #339 | Within 12 synthetic fields per loopback interrupt and restore during a beat, DMA, busy flash, wake and partial PCM. Compare corrected replay, rewind and run-ahead against straight execution. Corrupt each identity and version in turn. Verify atomic refusal, claim gates, factory reset isolation and identical desktop/headless classification. |

The owner demo adds three Color games, one mono game on both models, a raster title, shutdown/resume and a debugger stop inside a BIOS call with the SYS §8 vector log. The optional HLE BIOS, link devices, music export and libretro core remain outside this milestone (#309–314).

## Consequences and alternatives

- A CPU-clock grid would lose the RTC phase at odd oscillator edges. The common integer grid preserves that phase through gear changes. Physical oscillator and sleep measurements could revise the profile (U-1316/1333).
- A fixed instruction charge cannot express a bank-dependent split, an interrupted repeat or a moved poll. The descriptor latch adds state and proof cases. Hardware traces of refill, WAIT and interrupt recognition could change the ordering revision (U-1300–1307).
- A file per game would fork BIOS setup. A single mutable console file would let old states erase another title's progress. Independent keys and a common publication point cost extra storage and require explicit conflict reporting. Detached progress remains available in savestates.
- RTC boot inputs are not part of identity (#2279). Every cross-launch File load detaches both the profile and cartridge, even if the inputs match. This is stricter than NGCD. Tell the player that in-game saves made after loading an old state survive only in savestates.
- A title-specific display or flash shortcut would hide the very hardware question a fixture should answer. Record the measured board, firmware and trace before revising a provisional choice.

## Supersession

On acceptance this amends ADR-0004 for the TLCS-900/H and specializes ADR-0003 §5.2 for the Pocket host flash diff. ADR-0002's instant law, ADR-0005's claim rules and other families' formats remain unchanged.
