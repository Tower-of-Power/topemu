<!-- SPDX-License-Identifier: MPL-2.0 -->
# ADR-0025 — Game Boy family

- Status — Accepted as implemented, 2026-12-24, by the architecture guardian under the owner's delegation. See "Review at acceptance" below. Note of 2026-12-24 in §7.1: the two clock events, amended by [ADR-0069](0069-session-clock.md).
- Scope — M-GB [#742], architecture and implementation gates.
- Basis — [M-GB plan] D1–D19, [ADR-0002], [ADR-0003], [ADR-0004],
  [ADR-0005], [ADR-0006] and [ADR-0013]. [ADR-0020] supplies the bounded
  raster precedent and [ADR-0021] the standalone grid and state precedent.

## 1. Machine and profile identity

Use one `System<Gb>` in `top_core::gb`. The board owns the address decoder,
clock and IRQ latches, timer, joypad, serial, boot overlay and DMA grants.
The SM83 proposes one M-cycle at a time. The PPU supplies gate and fetch
phases and draws the canonical LCD stream. The APU supplies native
integer stereo stems. Keep mapper and peripheral logic in
`top_core::gb::cart` or the fitted GB device, and media resolution in
`top_cart::gb`. The chip crates are `top-sm83`, `top-gb-ppu` and
`top-gb-apu`. Add them to the chip-crate architecture checks when they
become executable. Keep the SM83 vector harness in `top-vectors`.
Hardware details and confidence remain in the source specs.
Implement from those headers and independently authored tests per
the [clean-room policy]. [R-SM83], [R-PPU], [R-APU], [R-SYS], [R-CART].

Freeze these family-local profile discriminants:

| `GbProfile` | Physical selection | Default firmware role |
| --- | --- | --- |
| `Dmg0 = 0` | DMG-CPU 0 | `gb-dmg0` |
| `DmgA = 1`, `DmgB = 2`, `DmgC = 3` | DMG-CPU A/B/C | `gb-dmg` |
| `Mgb = 4` | CPU MGB (Pocket) | `gb-mgb` |
| `Cgb0 = 5` | CPU CGB 0 | `gb-cgb0` |
| `CgbA = 6`, `CgbB = 7`, `CgbC = 8`, `CgbD = 9`, `CgbE = 10` | CPU CGB A–E | `gb-cgb` |
| `Agb = 11` | AGB compatibility host, AGB-A silicon baseline | `gb-agb` |
| `Sgb = 12`, `Sgb2 = 13` | ICD2 host composition only | `gb-sgb`, `gb-sgb2` |

The default revisions for ordinary DMG and CGB launches are `DmgB` and
`CgbE`. R-PPU §12 and R-SYS govern revision-specific behaviour, including
fallbacks for unmeasured DMG silicon. Firmware revision, cartridge
capability, the KEY0-latched mode, and KEY1 speed are independent of
physical profile. The AGB profile runs the SM83, with the late colour
raster and AGB bus, audio and IR rules. Native ARM GBA remains in #462's
M-GBA plan. The special CGB-E and AGB0 images in R-BOOT's catalogue notes
require their own firmware qualification before use.

## 2. Clock grid and shared APIs

The standalone and pair reference grid is `GbTimebase` at
`2^24 = 16_777_216` ticks/s. A base T-cycle and a PPU dot each cost four
ticks, an APU tick eight, a line `456 * 4 = 1_824` and a nominal field
`154 * 1_824 = 280_896`. A CPU T-cycle costs four ticks at normal speed
or two at double speed, giving M-cycles of 16 or 8 ticks. Clock gating,
speed-switch holds and divider resets come from the board. The nominal
CPU speed change leaves the PPU and APU base clocks unchanged.
[R-SYS], [R-SM83], [R-APU].

Reserve `DomainId::Gb = 7` on this base, where the tag list ends at
`NgMvs = 5`, `NgAes = 6` and contains no Lynx or SNES entry. Recheck the allocation at ADR merge and
PLUMB #774 integration. Resolve any intervening
reservation before it ships a wire tag. The future `Gba` gets its own
free tag under #462. The only 1:1 conversion is an explicit bridge
(`gb_to_gba` / `gba_to_gb`) that checks the source tag and live bound,
then copies the absolute edge into the destination tag after checking
its bound. The bridge assumes a shared origin and is outside ordinary
machine, state and input admission. A powered AGB compatibility host
uses `Gb` throughout. [top-time], [#462].

`GbTimebase` implements `cmp`, `align_up`, `align_after` and
`to_ref_floor` on absolute family-local edges. Check both operand tags
and bounds before any equality or same-tag fast path, including two
identical foreign timestamps. Clock alignment also checks the
`ClockDef.domain`, phase and live range before computing an edge.
`to_ref_floor` returns the input edge after validation. Override
`Composition::reference_bounds` to return the checked local pair
only for ordered GB endpoints. Check the same bounds in the ordinary
and stoppable entries, on queued input and on stop-target reduction.
Use reference origin zero and reserve `u64::MAX` as the terminal
exclusive horizon. Use checked deadline and strict-successor arithmetic,
reject unrepresentable external cuts before dispatch, and saturate
internal alignment to the terminal horizon per `Timebase`. MD/CD/Drive
timebases and other standalone grids must independently reject `Gb`.
The embeddable clock adapter in §9 supplies exact host-reference
comparison for composed runs.

| Shared boundary | PLUMB contract |
| --- | --- |
| Grants, pins, stops and inputs | Carry the domain through `Reservation`, `Apply`, pin latches/receipts, observation `Time`, ADR-0013 stop reports and `HostEvent.at`. For a GB-local scalar edge or legacy edge-only payload, supply the already-validated family domain at the boundary. An omitted `HostEvent.at` stamps the current cut. Reject foreign, past or invalid edges before changing a queue, pin, machine, observer or output cursor. |
| Snapshot cut | `top-state/src/snapshot.rs` `get_cut` accepts tag 7 with the existing one-byte tag plus big-endian `u64` edge. `put_cut` already writes that shape. Preserve 0–6, including Drive=2. Check composition compatibility before committing the load. |
| Scalar time | `top-state/src/codec.rs` `Pod for DomainId` round-trips 7 via the existing `u8` payload. Retain the old `PinDomain::describe`, `WIRE`, `WIRE_LEN` and `Time` field IDs. Scalar Drive=2 stays invalid. Decoding a known tag establishes syntax. Check pins and receipts against the composition before load. |
| Observation packets | Append 7 in `top_bus::observe::domain_from_u8`. `domain_tag` already emits the discriminant. Check packet and record domains at the family consumer, including absent, unknown and foreign domains under the existing packet validity rules. Preserve the format and IDs of legacy packets. |
| Output and diagnostics | Add `top_bus::av::SourceId::GbPpu` and `GbApu` in append-only order (7 and 8 on this base). The scheduler's separate `top_bus::SourceId` stays `Master`, `Device`, `Stage` and `Host`. Use its device variant for scoped effects. Add `GuestCpu::Sm83`. #838 appends GB `GuestDiagnosticKind` codes after `A2600HmoveRace = 16`, with stable string IDs and a report-once bit per kind. Derive faults from the actual arbitration outcome, including re-addressed transfers and dropped writes with secondary effects. |

### 2.1 Exact 48 kHz audio

Use one cold-boot origin for both seats and every pass. Let
`B(n) = floor(u128(n) * 131_072 / 375)`, the same edge as
[`top_audio::grid_tick`][grid] for `hz = 16_777_216`. Number stereo
samples from index zero. Index `i` integrates the piecewise-constant
stems over `[B(i), B(i+1))` and emits at `B(i+1)`. The first sample
closes at tick 349. R-APU §11's sample number `n` is the closing
boundary number `i+1`. Emit a closing sample at `t` before using any
new level for the interval beginning at `t`. A cut at `t` leaves
that emission pending for the next run. Host audio batches carry the
first zero-based index and contiguous frames.

Keep the next index, its boundary and the remainder
`r = (n * 131_072) mod 375` at boundary `B(n)`. From `B(0)=0`,
`r=0`, add `(r + 131_072) / 375` ticks to advance one boundary and
set `r = (r + 131_072) % 375` using integer division. For a jump or
validation use `u128` and check the result against the live bound.
Save the current integration frontier, partial integer stem areas and
fixed-point HPF accumulators along with the next index. Integrate in
`i64` or wider and apply one fixed rounding and saturation at closure.
Keep the pinned canonical HPF independent of host filter settings.
Batch by absolute boundary, even during LCD off, HALT and STOP. The
pair header's elapsed-credit threshold describes the average rate.
Its literal first threshold would round to tick 350, so the floor
grid above controls timestamps. Every nominal slice contains 803 or
804 samples and the seats' indices agree. Split or restore at any tick
and the joined ordered batches and final mixer state must match a
straight run. No host rates or floating-point math enter this path.
[R-APU] §11, [R-LINK] §5.

At the #462 chip boundary the APU accepts native step counts and the
board delivers divider levels, rising/falling edges, stopped/speed
state and register access context. The shared crate's first executable
slice is owned by M-GB. M-GBA extends `Variant::AgbNative` in place
and supplies its own sequencer source and GBA audio-layer FIFO, bias
and PWM mixing. `Variant::AgbGbHost` uses the SM83 board's divider and
the single-bank GB register path. [R-APU] cross-plan contract.

## 3. Bus ownership and intra-cycle ordering

### 3.1 One board arbitration result

At every due strobe the board evaluates R-PPU §10's pure access queries
against the physical profile, speed, direction-specific gates, both DMA
phases and driven data, effective addresses and bus latches. R-SYS §7
owns board decode, unmapped readback, boot overlay and mapper banking.
It uses that same resolver for actual transfers and observers. A mode
reported by STAT can differ from the physical gate. CPU fetches use
read grants and the IDU can drive a qualified monochrome OAM event
even on an internal micro-op. The board alone applies the returned
primary action and secondary corruption or contention. [R-PPU] §§8–10,
[R-SYS] §§1, 7, [R-SM83] §§10–11.

| Strobe or active slot | Cartridge / WRAM | VRAM | OAM |
| --- | --- | --- | --- |
| Free (LCD off or outside PPU gates) | CPU | CPU | CPU |
| PPU mode 2 search | CPU | CPU subject to transition gate | PPU scan with per-direction CPU gate |
| PPU mode 3 draw | CPU | PPU fetch with per-direction CPU gate | PPU OBJ with per-direction CPU gate |
| OAM DMA transferring | DMA on active cart/Main or WRAM source | DMA on VRAM source, PPU/CPU by gate on the free bus | DMA destination, with PPU latch/word contention |
| GDMA or granted HDMA burst | DMA on decoded source phase | DMA destination and PPU contention | PPU or OAM DMA as due |

DMG/MGB (also SGB/SGB2) share Main for cart and WRAM. CGB/AGB use
split buses, including in colour compatibility mode. For an active byte
outside warm-up apply the R-PPU §10 current-source and DMG echo
exceptions before the conflict predicates:

| OAM DMA source | DMG/MGB CPU conflict | CGB/AGB CPU conflict |
| --- | --- | --- |
| Cart ROM or external cart | Main (cart and WRAM) | Cart reroutes, WRAM/echo redirects to WRAM alias |
| VRAM | VRAM source collision plus PPU gate | VRAM source collision plus PPU gate |
| WRAM | Main (cart and WRAM) | WRAM/echo conflicts, cart remains available |
| High page `$E000–$FFFF` | Clear source bit 13, then Main conflict | DMA sources `$FF`, cart reads `$FF` and drops writes, WRAM/echo redirects |

Where R-SYS's prose says current source and R-PPU §10 distinguishes
the driven and next addresses, use the driven source for substituted
read/write data and `next_source` for the exception and the explicit
`C000 | ((next_source-1) & 1000) | (addr & 0FFF)` WRAM alias (hex).
Apply board bank decode after redirection. For colliding writes keep
R-PPU §10's per-revision rules. Below `$A000` colour clears the
contended OAM byte and CGB-E/AGB also route the write to the aliased
destination. DMG below `$A000` routes the mapped write. At or above
`$A000` use the AND (DMG/MGB, CGB-B), replacement (CGB-0/A, AGB),
or unchanged (CGB-C/D/E) OAM byte where the WRAM alias and invalid
page rules have not already resolved the access.

A fresh FF46 write is M0. M1 can still read OAM through its PPU gate.
Apply the R-PPU warm-up write denial. From M2 through M161 transfer one
byte per CPU M-cycle. On restart the old transfer keeps its bus and
cursor through M0/M1 until it ends or M2 takes over. OAM DMA on its own
substitutes or drops an access without holding the CPU. I/O/HRAM/IE
remain locally decoded. A gated read ordinarily gives `$FF` and a
gated write drops, with the qualified DMG OAM corruption path still
active. R-PPU §§8–10 govern the CPU/DMA/PPU address path during a
collision, including DMG OR and colour phase-dependent DMA/AND
addressing during OAM DMA from VRAM.

The granted VRAM DMA burst holds the CPU globally through lead-in,
payload and tail and retains the proposal and sequence for the next
grant. An armed HDMA between bursts leaves the CPU running. Use
R-PPU §9's complete burst duration (32 dots of data per block, two
lead-in dots per burst and two normal-speed tail dots). R-SYS §7's
block count describes payload and lead-in. GDMA pays the overhead for
one continuous burst. During concurrent PPU fetches keep the
R-PPU §10 zero read, other-bank write, CGB-E/double-speed AND or
normal-speed suppression rule, and concurrent OAM-byte substitution.
DMA completion releases resources only after its last scheduled bus
use. Bus observations name the actual address, owner, result and
secondary storage effect. [R-PPU] §§9–10, [R-SYS] §7.

PPU catch-up may skip idle time up to the nearest fetch/gate, IRQ,
DMA, CPU strobe, input or cut that can affect the result. It advances
the same transition state in Play and Inspect and never skips an
owner change or observable pixel. At a stop, flush only history
strictly before the target, preserving pending grants, latches and
partial spans. A Before/proposal stop leaves an unissued access
pending. A grant receipt and pre-application stop describe the
pending scheduled strobe. An After stop uses the strict reference
successor of the applied edge (standalone `t+1`) under ADR-0013.
Use the retained result for peeks and writer history. A peek drives
no guest bus and never recreates contention.

### 3.2 GB tie revision 1

Use the SM83 continuation and board grant as in [ADR-0004] and
R-SM83 §11. In a granted M-cycle starting at `g`, put the ordinary
read sample and write effect at the start of the final CPU T-cycle,
`g + 3*T` (`T=4` or `2` Gb ticks). This is the end-of-cycle
baseline for U-2007, with the commit and IRQ boundary at `g + 4*T`.
Retain R-PPU §4's early/late and transient write classes as actual
scheduled phases relative to that baseline. A late transition at
the cycle end is a pending peripheral latch from the original write
and runs before CPU retirement there. For LCDC use the phased bit
updates, including the early CGB double-speed 6–1 latch, with bit 7
effective at its steady strobe. The board records the selected phase
and intermediates. Regranting a held cycle starts from a new `g`
with the same proposal identity and no duplicate write.

The following order is the deterministic integration baseline where
hardware evidence leaves a tie open. The per-profile earlier/later
phases, comparator availability and latches in R-PPU §§4–6 and R-APU
§§1, 6–8 still apply. The priority is between events with equal
effective timestamps after those phase adjustments.

| Order at tick `t` | Due work and result |
| --- | --- |
| 0. Exclusive boundary | Recognize a frame cut or pre-effect stop before any effect at `t`. If proceeding, apply stamped host changes in acceptance order. Pair deliveries latch one immutable serial/IR wire snapshot after both seats' inputs. |
| 1. Physical gates and device bus slots | Advance the scheduled physical PPU phase and direction gates, deliver due DMA bytes with R-PPU collision data, then release a DMA whose final occupied phase ends here. A strobe during an occupied slot uses the old owner, even if it is the last byte. A strobe at the first free phase uses the new owner. Represent each occupied slot as half-open and put its release at its end, after bus uses strictly inside that slot. Publish cycle-independent mode sources and the LY/comparator phase. |
| 2. Granted CPU strobe | Evaluate access with those gates. Apply CPU-visible writes (including IF, LYC and phased STAT enables), retain the old values where the register requires a transient, and stage any causally generated LCD or DIV transition. SB is written before a same-tick scheduled shift. SC's forced falling toggle uses old SC control as part of the write, preserving R-SYS/R-LINK's bit-count reset before that toggle and committing new SC afterward. |
| 3. Compare, then STAT | Use effective LYC and the live LY comparator phase, including the revision-specific line-153 and unavailable windows. Process the ordered physical source transitions and write-induced sources of §5, evaluate the OR after each specified phase change and latch rising edges once. The DMG all-enabled transient and CGB retained bits are explicit phases. LCDC transitions use §6's clock/gate resets. Publish STAT and VBlank requests after a tied IF write. |
| 4. TIMA and divider | Evaluate any TAC-write transition at the pre-advance divider phase, then the natural divider advance and any DIV reset. Detect edges on the actual successive levels, with no second edge for a level already low. The reload aperture owns TIMA for the reload M-cycle. A tied TIMA write loses, a tied TMA write feeds the reload, and a pending-window TIMA write outside the aperture cancels the reload and IRQ. Commit mature reload and IF.2, suppressing a coincident TIMA increment into the reload latch. |
| 5. DIV-APU | Catch up old audio through the boundary, close any PCM sample due there, then deliver effective DIV-APU tap transitions in causal order to the APU. A tied register strobe has updated the relevant APU latch. NR52 samples the pre-edge tap for its skip latch. Keep the revision-specific trigger/sequencer cases from R-APU. |
| 6. SIO | Consume due internal divider toggles and external clock events under the effective SC at this phase. External input uses the wire snapshot latched in step 0. Retain the SC forced-toggle exception from step 2. Commit byte completion and IF.3, and enqueue new wire drives with the one-tick delay. |
| 7. CPU boundary | Sample IRQ and commit according to R-SM83 §§6–11, including HALT/STOP and interrupt dispatch re-samples. Keep the distinct CPU acknowledge strobe and bus role. |

For step 1 a PPU read in contention or a pixel pop with a specified
live-write transient uses that phase's R-PPU data rule. Physical gate
advance in step 1 does not consume such a later data latch early.
Step 4's provisional subcycle policy and the remaining cross-device
ties are software ordering, tracked against U-2007, U-2011/U-2012,
U-2014/U-2017, U-2030/U-2031, U-2043/U-2045 and U-2065/U-2066.
Change visible ordering with a behaviour-epoch bump after qualification.

Require each named gate below at exclusive `t-1/t/t+1` cuts around
the common edge. Move the stimulus across adjacent legal strobe
phases as well. Compare straight, split, restored and armed runs for
ordered receipts, bytes, IRQs, continuation and joined A/V. At `t`
both tied effects are still pending. Use staged board events for
pairs that cannot naturally align on a given speed or profile.
Verify each pair independently before testing multi-source IRQ ties.

| Gate | Distinguishing observation | First owners |
| --- | --- | --- |
| `gb_tie_write_mode` | VRAM/OAM gate transitions, BGPI advance on blocked data, and LCDC reset versus a due mode edge | #776, #782, #786, #795 |
| `gb_tie_write_stat` | IF clear then reassert, DMG transient, CGB retained enable and high-wire blocking | #782, #786, #795 |
| `gb_tie_write_lyc` | LYC and mode-source changes at a live or unavailable comparator, including line 153 | #782, #786, #795 |
| `gb_tie_mode_lyc_stat` | Early source versus reported mode, combined wire sees no false low/high pulse | #786, #795 |
| `gb_tie_write_tima_reload` | Pending cancel, reload wins over TIMA, new TMA wins the reload data | #776, #782, #795 |
| `gb_tie_write_oam_dma_end` | Last contended byte, `FF46` restart and first released OAM/source access | #782, #786, #795 |
| `gb_tie_write_vram_dma_end` | Held proposal releases once after the last byte/tail, including a coincident PPU fetch | #786, #795 |
| `gb_tie_write_div_apu` | Natural versus forced transition, NR52 skip latch, length/envelope trigger and old-area PCM closure | #782, #788, #795 |
| `gb_tie_write_sio` | DIV/SC and SB against an internal or delivered shift, including eighth-bit IF.3 | #782, #795, #818 |
| `gb_tie_reload_dma_apu_sio_irq` | One divider transition stream, correct DMA grant and IRQ priority even when several requests coincide | #782, #788, #795 |

Every fixture in the following table also uses the `gb_tie_` prefix
and the same three exclusive cuts. Run each DMA case with OAM DMA
and granted VRAM DMA where supported.

| First event family | Additional pair fixtures |
| --- | --- |
| Mode | `mode_stat`, `mode_lyc`, `mode_reload`, `mode_dma_end`, `mode_div_apu`, `mode_sio` |
| STAT | `stat_lyc`, `stat_reload`, `stat_dma_end`, `stat_div_apu`, `stat_sio` |
| LYC | `lyc_reload`, `lyc_dma_end`, `lyc_div_apu`, `lyc_sio` |
| TIMA reload | `reload_dma_end`, `reload_div_apu`, `reload_sio` |
| DMA end | `oam_end_hdma_end`, `dma_end_div_apu`, `dma_end_sio` |
| DIV-APU | `div_apu_sio` |

## 4. Frame cut and canonical LCD

### Amendment to ADR-0005 §2.1

For `System<Gb>` and `GbSession`, replace §2.1 rules 1–3 with a
bounded, detected cut. Use frame convention `frame_cut = 3` for both
GB library labels in the movie and netplay identity. Keep convention
1 for predicted families and 2 for A2600. GB pair slices carry their
own topology and delivery-clock revision in the pair manifest. Reject
a convention mismatch before playback or state installation.

At the start of a logical frame let `F` be its accepted start cut.
Set a hard deadline `D = F + 280_896` (checked, with the terminal
horizon as the final bound). Save `F` across a partial run,
breakpoint, or restore. A CPU LCDC write can change the next real or
synthetic candidate but can never move `D`. The ordinary
`next_frame_cut` query is pure and can report the earliest current
candidate assuming no future changes, capped at `D`. `run_frame`
uses a bounded entry that re-evaluates live candidates while advancing.
Use the first eligible tick greater than `F`, in this priority
order for equal ticks:

1. **Real** — physical entry to line 144 with the LCD running. Use the
   physical line boundary even though LY readback, STAT and IF.0 are
   later events (R-PPU §5). Suppress the first restarted *picture* from
   LCD-on through its first VBlank completion. That line-144 entry
   still cuts and the completed picture is `LcdBlanked`. The PPU's
   raster, IRQ and bus-gate phases continue during suppression.
2. **Synthetic** — while off, each `off_at + k * 280_896` for
   positive `k` anchored to the last effective disable strobe.
   An enable before the candidate invalidates it. The cut is
   `LcdBlanked`, with no guest VBlank event or IRQ.
3. **Ceiling** — the deadline if neither earlier candidate survives.
   Mark it unaligned. If the panel is off or suppressed, output
   `LcdBlanked`. Otherwise retain the actual available pixels and
   mark their completion status. Generate no raster transition,
   blank pixels, IRQ or reset to fill the interval.

Decide using the timing state from strictly before the candidate
tick. For example, an LCD-off write at the exact physical entry still
allows that real cut. An LCD-on write at a synthetic deadline leaves
that synthetic cut eligible. A host reset stamped at the boundary
runs in the next interval and may cancel a pending raster event there.
Returning a real cut publishes metadata for pixels already emitted.
The guest transition at the cut, including any IRQ due there, remains
pending. Record the boundary reason and occurrence once so the call
starting at that tick processes the guest event without reporting
the old frame boundary again. Pair delivery has its own output
closure rule in §8.

`GbSession` owns the boundary context and the A/V prefix. Schedule
the live horizon with the same mechanism in Play, Exact and Inspect.
Play reaches the accepted cut as ordinary completion, even with no
observer or output sink attached. The bounded entry must return the
actual target as the machine frontier. A breakpoint inside
`[F,D)` retains `[F,S)` at stop `S` and resumes with the same
detector and ceiling. Exact-target advancement, including debugger
replay, uses the same detector transitions. Use the ADR-0013 private
entry slot and rewindable sink marks where discovery cannot supply
the canonical cut directly. Hold proposals, delayed effects and
audio closure at the exclusive cut. Input, observations, pixels,
indexed audio and effects at the boundary belong to the next
interval. A split scanline keeps its emitted pixels and beam position.
For a file load that cannot supply a matching output prefix, flag the
first affected interval incomplete and omit its digest. A private
restore keeps the prefix with its session checkpoint.

Canonical drawn video is 160×144. DMG/MGB emit shade 0–3 after
BGP/OBP lookup. CGB/AGB emit RGB555 after CRAM lookup, even for
compatibility cartridges. `LcdBlanked` is a distinct canonical
value for a blank panel half-open span or completed suppressed
picture. A host may draw it as off-white or white. The digest includes
the tag independently of any shade or RGB555 colour. A disable starts
the blank span at its effect and discards the PPU's unfinished picture.
The interval's already-emitted prefix remains in the output history.
Alignment requires real boundaries at both ends. A fully captured
synthetic blank carries complete output. [R-PPU] §§5–6, 11.

| Frame gate | Required witness |
| --- | --- |
| `gb_cut_on_to_off` | Disable before line 144, retain earlier pixels, blank at the strobe, cut by the original deadline, then keep the off-grid origin |
| `gb_cut_off_to_on` | Enable before the synthetic edge, cancel it and recognize the restarted physical VBlank when eligible. Keep the first picture blank and its guest timing live |
| `gb_cut_repeated_lcdc` | Toggle across several candidate deadlines, including always on outside brief off windows, and bound each logical frame by `F + 280_896` |
| `gb_cut_deadline_ties` | Real beats ceiling, synthetic beats ceiling, due writes/inputs and a coincident PCM closure all remain pending. A real cut and a synthetic cut cannot both be eligible in one pre-tick LCD state |
| `gb_cut_split_prefix` | Split mid-line and just before, at and after each cut kind. Compare complete stream and cut reasons, including a debugger stop followed by frame step |
| `gb_cut_restored_prefix` | Restore mid-interval and at the cut with pending effects. Compare count, time, reason, state, sample indices and joined output with continuous Play |

## 5. Host pacing and integrity

`av_info().fps` derives from the exact nominal
`16_777_216 / 280_896 = 59.72750056960583… Hz` ratio. Convert to
floating point only for a host field that requires it. This is the
nominal cadence even when LCD toggles produce shorter intervals.
It is about 0.454% below 60 Hz and outside the 0.2% vsync match
window. Pace native emulation from the audio clock with a
high-resolution timer fallback. Use VRR near the native rate when
available. At fixed 60 Hz the host displays the latest complete
picture through a mailbox, repeating a picture when no new one is
ready and dropping superseded presentation pictures if the display
lags. Keep guest time and the audio timeline native. An explicit
**Lock to 60 Hz** option increases guest speed by about 0.456% and
is a machine-altering enhancement. [ADR-0005] §§3–4, 10,
[ADR-0006] §§1.6–1.7.

Use one session dispatch-time gate in every host. Evaluate firmware,
content, options, inputs and claimed authority at the operation
boundary. Shader/palette controls act on final canonical output, with
presentation history downstream of the digest.

| Operation | Claim decision |
| --- | --- |
| Identified stock content, stock profile and firmware, native speed | Eligible only under the claim's build, configuration and media allowlist. Forcing a different identified profile is refused in Ranked/Verify. |
| Project open boot ROM | Ineligible for Hardcore, Ranked and Verify until TopEmu qualifies the exact SHA-1 and policy. |
| Host palette, LCD colour correction, integer fixed-point frame blending, pixel grid shader, crop, AGB centred/stretched panel and host refresh adaptation | Final presentation. Admit within integrity under ADR-0005. |
| Boot-time palette buttons, RTC start/advance and camera or tilt samples | Guest input. Pass the same gate at dispatch with sealed source, domain, event order and payload. A boot override changes guest CRAM. Admission follows the claim's input policy. |
| Cheats, debug writes, freeze, fast boot, overclock and speed lock to 60 Hz | Refused under claims. |
| Debugger attach | Require explicit logged claim exit or refuse. Verification's authorized trace-only collector follows ADR-0005 §10.2. |
| Speculative run-ahead and rollback | Only the authorized private driver can dispatch and restore its own exact same-epoch slot. Hardcore run-ahead stays off pending driver qualification, Ranked uses its approved confirmed input/rollback path, Verify uses the sealed log. Stage output and suppress unconfirmed external effects. |
| User state load, rewind or stale mutation handle | Gate at dispatch. Refuse during a claim. A save contains no claim or writer authority. |

## 6. State, boot and firmware

Use ADR-0003's exact compatibility identity, initial inputs and
mutable state. Bind the resolved silicon and clock/host profile,
firmware role/class/SHA-1 and policy, immutable cartridge digests and
mapper wiring and geometry, peripherals and topology, seed policy,
tie/cut/audio/input policy revisions, fixed input capacity, schema
and behaviour epoch. Use the internal normalized payload SHA-256
for state and save binding per R-CART. External media references use
SHA-1. In a movie or sealed session start, record the deterministic
seed, initial durable content identity and RTC inputs needed for
reproduction. Pending inputs, current speed, latched mode, device
phase and current durable bytes belong to mutable state.

At cold power-on use the versioned R-SYS §6 byte stream keyed by
seed, profile, region, physical offset and draw number. The same
physical cell backs aliases. Follow the documented distributions
and fixed reset values for VRAM/WRAM/HRAM/OAM/wave RAM and fresh
cartridge RAM. Resolve the developer per-boot randomization option
in the host and record the chosen seed before the machine starts.

| Chunk tag | State and instance scope |
| --- | --- |
| `GBBD` | Board, cut and clock phases, host queue and cursors, IRQ latches, banking, boot latch, speed/hold/resume and bus receipts, WRAM/HRAM as keyed blocks, frame detector state |
| `SM83` | CPU registers, IRQ/HALT/STOP/lock state and versioned micro-op continuation |
| `GBPP` | PPU raster, fetch/FIFO and window state, access gates, LCD blank/suppression, keyed VRAM/OAM/palette storage |
| `GBAP`, `GBMX` | Shared APU variant, channels and latches, and board mixer with time, phase, partial area and sample index respectively |
| `GBTM`, `GBJP`, `GBSI`, `GBDM` | Timer/divider and reload, joypad matrix and settling, serial endpoint, and the two DMA engines |
| `GBCT` | One cartridge instance with stable mapper ID, mapper-local versioned registers, in-flight operations and keyed SRAM/EEPROM/flash/RTC backing. Mapper-specific extensions get append-only chunk versions or new tags when introduced |
| `GBIR`, `GBPT` | Optical endpoint/medium phases and printer hardware, each under a fitted peripheral instance |
| `GBPR` | Pair delivery frontier, two ordered seat subtrees, bridge latches, in-flight wire edges and topology |
| `GBMA` | Mobile Adapter GB on one seat of a pair: packet engine, session and its 256-byte configuration memory |
| `GBSG` | Host composition adapter state when ICD2 ships, including clock mapping and latched lines |

Use initial chunk version 1 for each at first implementation,
behaviour epoch 1 and tie revision 1. Place chip chunks under the
GB root or a seat path and allocate stable memory block keys under
the owning instance. The `Slot` holds typed scalars and stamped
pages at any canonical cut. `Positional` is exact identity with
a fixed bound for the resolved machine, also used for private
checkpoints and deltas. A user `File` uses versioned chunks and
stable continuation addresses at the accepted delivery cut. GB's
bounded field may be unaligned, so keep the PPU and mixer
continuations needed to run from that cut. Track matched retained
output and journal marks in the session's private checkpoint.

Stage the full load. Before assignment validate media, epoch/schema,
chunk versions, lengths, unique instance keys, scalar ranges, domain
and cut, clock phase, DMA/grant/CPU continuation, input cursor, and
peripheral topology. Reject a mismatch atomically, leaving every
machine frontier, output cursor, writer and durable file intact.
Apply equivalent preflight to in-process and wire loads. Only
regenerate derived views after validation. A change to a chunk or
behaviour bumps its version or epoch and appends the corresponding
[schema registry] and [standalone identity][ids] rows when implemented.
Keep old IDs and rows. #774 PLUMB adds shared tags and routing
without changing any existing family's `standalone_ids` golden or
`schemas/*.lock` row, or generating a GB state fixture before CORE1.

### 6.1 Boot roles and measured handover

Use the eight firmware roles in §1. Resolve official, user-supplied
images by exact SHA-1 independently of filename. For each implemented
open role use the project's reproducible RGBDS image in
[firmware/gb-boot] and identify it by its own hash and policy.
The project image contains no Nintendo logo or comparison data.
It draws live cartridge header pixels and admits readable malformed
logos/checksums per R-BOOT. SGB acceptance itself belongs to the SNES
host. Keep a missing or unqualified firmware choice explicit in
launch and in the recorded identity.

Cold boot runs from PC `$0000` with the overlay enabled. The board
intercepts `$0000–$00FF` plus `$0200–$08FF` on colour profiles.
`$0100–$01FF` always reads the cartridge. Keep R-SYS's write-strobe
suppression and the conventional colour file's unmapped hole.
The executed `$FF50` bit-0 write takes effect once, locks KEY0,
and hands off just before the first cartridge fetch at `$0100`.
The cut preserves registers and IRQ state, elapsed time and VBlank
count, hidden DIV phase, LCD line/dot/mode and APU sequencer/channel
phase, OAM/VRAM/palette and touched memory, KEY0/OPRI order and
final banking. Use the R-SYS §5 and firmware README CPU, I/O and
fixture timing tables together. CPU registers refer to this prefetch
cut. Later probe samples and header- or input-dependent values stay
labelled as such.

Use native AGB `A=$11, B=$01, F=$00` as the target and attach the
Whichboot `F=$80` discrepancy to U-2040 and R-BOOT's U-2048 witness.
Compatibility uses the gated title sum plus one and its increment
flags. The title gate, fourth-character collisions, KEY0/OPRI and
palette latches follow R-BOOT. Keep the two AGB boot revision
identities distinct even where R-SYS gives them a shared provisional
row. Record timing or state differences from official handover for
each implemented open hash, including malformed headers, instead of
substituting synthetic state for the official path. Fast boot is a
separate machine-altering launch option. [R-SYS], [R-BOOT],
[firmware/gb-boot], [U-2040], [U-2048].

## 7. Cartridge resolution, input and persistence

All four consumers (scan, open, headless and future libretro) call
one `top_cart::gb` resolver. Scan uses the bounded 32 KiB prefix,
optional 80-byte MMM01 tail-header probe and 64-byte GBX footer
probe from R-CART. Launch resolves the full immutable payload.
Strip a verified GBX wrapper and use the normalized payload digest.
Resolve explicit mapper/geometry override first, then versioned
SHA-1 facts, then verified GBX wiring and R-CART's bounded
header/heuristic cascade for unknown hashes. Incomplete evidence
at scan is provisional and updated from authoritative launch results.
Retain payload family, mapper and capabilities, resolved board profile
and library label as independent values. The latter uses
`top_cart::Family::GameBoy` and `GameBoyColor` with
`is_game_boy` for the shared native family. Use the two labels
“Game Boy” and “Game Boy Color”, with dual in the latter and SGB
enhancement as a badge. Both use the same opener and session.
Recognize `.gb`, `.gbc`, `.cgb` and `.sgb` in family routing.
In PLUMB, route recognized content to typed unsupported results
until the executable family lands. Follow R-CART for recognition
when an extension is the only available hint.

Default DMG-only carts to DMG and dual/native-only carts to CGB.
Allow explicit per-game profile, applicable catalogue preferences
and a global prefer-colour policy. An SGB recommendation is a
capability signal until the host composition ships and is then an
explicit option. Keep raw nonstandard CGB bits for board KEY0
behaviour and warn per R-CART. Profile overrides do not relabel
payload capability. Use actual wiring and geometry for persisted
data. Map recognized but unimplemented mappers to typed
`UnsupportedMapper`. CART1's mapper ID set covers the tier-1
ROM-only/MBC1(M)/MBC2/MBC3(MBC30)/MBC5 and tier-2/peripheral
variants without requiring tier-2 execution. [R-CART], [cartridge spec].

### 7.1 Recorded devices and RTC

Reuse `HostEventKind::Pad` for GB joypad levels mapped to its
P1 matrix and ordered seats. Append `GbRtcStart`, `GbRtcAdvance`,
`GbTilt` and `GbCameraFrame` event kinds in #774, with explicit
movie/netplay tags and seat scope. Keep outward rumble on the existing `top_bus::av::Level::Rumble`
and printer pages on a typed edge-effect sink. Those two outward
payloads complete #774’s host API scope. Tilt is a
signed 16-bit fixed-point sample per axis, normalized over
`[-4g,+4g]` (1/8192 g per unit with saturating positive endpoint).
Apply R-CART's rounded and clamped sensor transform. The mapper
powers on with `latch_ready = false`, overriding the aggregate
cartridge reset row at `cart/mod.rs:272`. Only `$55` arms and resets
the latches, and the first armed `$AA` captures the current tilt.
The camera event holds the normalized `128 × 112` L8 frame as
recorded data. The capture strobe latches the last accepted image
per R-CART. Host acquisition and normalization never run in the
core. [joypad], [camera], [MBC7].

Record RTC start at the session's initial cut as a normalized RTC
seed/event and retain the accepted start and live calendar/counter
phase in state. The board advances fitted RTCs by emulated time.
On reopen, optional offline catch-up becomes one stamped
`GbRtcAdvance` input for the resolved device/seat (elapsed seconds
and resulting anchor metadata), applied once before first guest
execution. Host I/O normalizes the timestamp beforehand. Replay
uses that input, and loading an earlier state does not reread the
wall clock or reapply an already-consumed event. Use checked O(1)
calendar/counter arithmetic. Preserve width-valid out-of-range
MBC3 values through the first wrap, then apply normal modular day
and sticky carry rules.

*Note, 2026-12-24 (architecture guardian, [ADR-0069](0069-session-clock.md) §7.3):*
`GbRtcStart` (tag 24) and `GbRtcAdvance` (tag 25) retire. The start value
and the seconds away come from the session's start record, and a change
during play is the event `Clock` (tag 45). The two tags keep decoding, are
never sent and never reused. This holds once ADR-0069's step 7 is on main.

*Note, 2026-12-25 (with ADR-0069 step 7):* the host's time that goes into a
footer is the time that belongs to the saved registers, and no longer the time
of the start. A clock that only ticks makes no write, and goes into the file with
the next one and at the end of the session.

- With no host epoch, keep the imported clock and use zero delta.
  For a halted clock preserve its counters and re-anchor when an
  epoch is available.
- On regression clamp elapsed to zero, preserve live and latched
  state, warn `ClockRegression` and re-anchor.
- For malformed time below `852_076_800` or unrecognized footer
  length, preserve SRAM, warn `MalformedRtcFooter` and use the
  mapper's R-CART reset/carry hint and a new anchor. Treat a valid
  bare SRAM import as no RTC metadata and follow the specified
  bare-save initialization.
- Apply the same gate to all inputs, including the scheduled
  boot palette buttons, device events and normalized reopen event.
  Persist epoch metadata only from the host's confirmed writer.

### 7.2 Durable writer

Use one writer of confirmed state per save key (content, durable
profile and device geometry, with seat qualification for a pair).
Detach the bytes, epoch metadata and generation from the retained
machine before asynchronous write. Coalesce only confirmed
generations and atomically replace the owned file. Speculative
execution, rewind and state load have no commit authority. Initial
seeding/import copies bytes and never rewrites the source. Batteryless
RAM and in-flight command/capture cursors remain volatile. [ADR-0003]
§10, [ADR-0006] §1.7, [R-CART] §§5–6.

| Storage | Durable representation |
| --- | --- |
| Battery SRAM (including camera) | Ordered raw mapper SRAM. Pad short imports with `$FF`, warn on unexpected surplus. MBC2 exports 512 low-nibble bytes and also accepts 256 packed bytes, even cell in the low nibble. |
| MBC3/MBC30 with RTC | Raw SRAM followed by canonical 48 B footer (five live and five latched LE `u32` fields plus LE `u64` epoch). Accept 44 B with zero-extended `u32` epoch, sanity-checked legacy 9/13 B or bare SRAM per R-CART. Mask each register to hardware width. RTC-only carts allow zero SRAM bytes. |
| HuC3 and TAMA5 | HuC3 SRAM with 128 B packed MCU nibbles and LE `u64` epoch. TAMA5 32 B RAM plus 32 B packed RTC and LE `u64` epoch. Accept documented alternate layouts per R-CART. |
| MBC7 | 93LC56 256 B (or resolved 93LC66 512 B) EEPROM, native container with explicit word order. Raw default is LE16 and BE16 is an explicit interop option. |
| MBC6 | Versioned container with 32 KiB SRAM, 1 MiB flash, 256 B hidden region and sector-0 protection byte. Import documented concatenated/split representations with default hidden/protection state. |

## 8. Link, optical IR and confirmed output

Use `System<GbPair>` and `GbPairSession` with ordered seats
`A=0, B=1`. Both Game Gear VDPs share a raster origin. Each GB LCD
can restart independently. Pair delivery slice `k` is
`[k*280_896, (k+1)*280_896)` on the common cold-boot GB grid.
Resume after a partial stop to the same slice end. Advance both
seats, cable and IR to the minimum scheduled event strictly before
the target. Preserve per-seat raster buffers and partially drawn
rows across delivery. Each seat contributes its completed VBlank
pictures (zero, one or two can fall in a slice), canonical blank
state and partial raster metadata. At a slice end display the latest
completed picture or the panel blank. A completion at the slice
end is due in the next slice. An LCD-off edge starts `LcdBlanked`
immediately, and the first restarted completion remains blank.
R-LINK's off-white or white panel mapping is host presentation.
Both seats provide the indexed PCM range from §2.1, with independent
mixer state under the same interval. [R-LINK] §§4–6,
[Game Gear pair precedent].

The master follows DIV-selected serial phase and the armed slave
samples its supplied shift edges. Honor fast CGB, mixed speed,
disconnected idle-high and the R-LINK dual-master fallback where
each refuses external clock and shifts in ones. Apply accepted
inputs, deliver previously scheduled wire changes to an immutable
snapshot, step seats at the due tick, then schedule new drives at
`t+1`. Preserve the divider flip-flop, bit count, SB/SC and
in-flight wire edges through a cut. Model `RP`, HuC1 and HuC3
optical paths with endpoint capabilities, propagation and receive
levels independent of serial attachment. AGB provides no CGB IR
transceiver. [serial], [R-LINK] §§1–3, 7–8.

Keep the identity, wiring, firmware and content digest of each
seat in [A, B] order. A restore validates both seats, accessory
chunks, bridge and optical queues and matching cuts together before
changing either seat. Use the standalone slot for seat A, and the
seat-qualified `-link-b` slot for B, even for identical cartridge
SHA-1s. B may first seed a detached copy from its standalone image.
Each seat gets its own confirmed writer.

The Printer lives on the serial output path as deterministic
hardware. `PRINT` emits immutable shade pixels and job parameters
per R-LINK §10. Stage its edge effect under
`(timeline epoch, time, source, ordinal)` with a seat-scoped
source. Confirm once and journal the key outside machine state.
Private replay and rewind preserve the confirmation history
needed to prevent repeat delivery. An exact File reload in the
same running session cannot mint a fresh key for a known print.
Speculative effects never reach the host or filesystem. Host
exposure mapping, paper stitching and image encoding happen after
confirmation. Emit rumble as a retained level effect. Save the
emulated hardware latch if needed to reassert the correct level on
load, while the physical motor and its host handle stay external.
[R-LINK] §§9–10.

## 9. Embeddable Super Game Boy

The GB side of the ICD2 device lives at
`crates/top-core/src/gb/sgb.rs`. #780 R-SGB writes its source spec
in Wave 3, #951 implements the device in Wave 7 and #953 owns the
SNES-side ICD2 integration. `System<Gb>` shares a board/chip stepping
boundary with the device. Parameterize it by an explicit clock-step
adapter providing phase deadlines and exclusive advance in the
owning reference grid. Keep the SM83, PPU and APU units local to
their devices. Standalone supplies `GbTimebase`. SGB uses the
clock mappings below.

| Interface | Contract |
| --- | --- |
| SGB1 clock input | SNES-master-derived. Use the host SNES domain and selected ICD2 divider/latch, including the nominal divide-by-five setting. Changes are timestamped, preserve pending phase and follow #780 for exact divider options and transitions. |
| SGB2 clock input | Independent exact 20,971,520 Hz crystal divided by 5 = 4,194,304 GB base T-cycles/s. Relate its edges to the host with an exact rational epoch and saved phase. Use host-reference comparison for exclusive cuts, including strict successor for post-stop effects. |
| LCD | Timestamped final 2-bit shade pixels and row position/row latch events (with explicit blanking and raster phase), consumed by the ICD2 row storage on the SNES side. The GB side can provide the partial row at a composition cut. The SNES side owns transfer and composition. |
| Input and packets | Timestamped controller inputs from the host, ordered P14/P15 writes out, and immediate P10–P13 sense into the GB P1 matrix. The GB-side pin adapter provides the packet receiver and player index. The SNES side owns command interpretation and delivers its resulting control writes. |
| Audio | Hand the host timestamped native integer stereo spans on the actual device clock mapping. The SNES audio layer integrates/mixes them on its own reference. The embedded device has no standalone 48 kHz pacing or desktop session. |
| Save/restore | One atomic host composition snapshot with the selected GB profile and both firmware identities, clock origin/divider/phase, GB continuation, joypad/packet lines, pending pixel/audio edges and ICD2 latches in their owning chunks. Stage validation across both sides before committing. |

Run the real SNES and GB firmware identities for the hardware
composition with clock and pins. #951's synthetic host harness
drives that same interface and matches a standalone-equivalent
video digest under equal GB clock steps and inputs, including a
split and restore during a partial row or packet. [#951], [#780],
[R-SYS], [R-BOOT].

### 9.1 GB device contract

`gb::sgb::SgbCoreDevice` mounts one SGB-profile board with its own
GB boot identity and cartridge. It reuses the normal board scheduler
with an ICD2 pin sink and a native APU path. The constructed device
starts with `$6003.7` low. The host calls `advance_to` with an exclusive
`SnesMaster` cut and applies tied control and pad writes at that cut
before resuming. `next_edge` gives the exact next GB reference edge.
A host effect that must follow an emitted edge can use
`SgbStamp::strict_successor` to find the next whole master tick.

- **Clock.** A GB reference tick is one quarter of a base T-cycle.
  `$6003[1:0]` selects 4, 5, 7 or 9 oscillator cycles per base
  T-cycle. SGB1 takes oscillator cycles directly from the SNES master
  grid. SGB2 maps its 20,971,520 Hz crystal against the NTSC
  236,250,000/11 Hz or PAL 21,281,370 Hz master clock, including for
  dividers other than the nominal 5. Timestamps are integer numerators
  over the device's fixed `subticks_per_master`. Divider changes
  preserve the fraction already elapsed toward the next GB reference
  edge. Reset hold freezes GB execution and drives silence. Release
  resets the GB board into its mounted boot overlay and starts a fresh
  clock phase at the release cut. It clears the pin-side packet, player
  index and partial row while retaining the host-supplied pad levels.
  Cartridge reset follows the shared GB board's RAM retention rules.
  Live divider and reset-pin measurements remain U-2073.
- **LCD.** Each `Pixel` carries a post-palette shade (0–3), line and
  column. The startup picture suppressed by the shared PPU carries
  the blank flag and shade zero. `RowLatch` completes a visible
  row, followed at the same timestamp by `HSync` at the next
  scanline, including the transition into VBlank. `VSync` marks the
  next line-zero start. Disabling LCDC removes the partial row and
  emits an enable edge. The host can freeze its previous picture until
  active output resumes. The host consumes the pin events into its
  four physical row banks and controls read-out and DMA. Exact
  hardware sync and freeze timing remain U-2074.
- **JOYP.** Supply the four active-low pad bytes in ICD2 port order.
  The pin adapter applies the selected row to the active controller,
  steps the index on every rising P15, and returns `$F - index`
  with both selectors high. `$6003[5:4]` masks the index for 1,
  2 or 4 players, using four for the provisional code 2. Every
  resolved GB selector write reaches the packet receiver, including
  writes during boot. The receiver accepts a start pulse, separated
  LSB-first data pulses and a zero stop bit after 128 bits. The host
  can observe accepted packets or poll the ready latch and read its
  sixteen bytes. Reading byte zero acknowledges the latch. Firmware
  on the SNES side owns boot acceptance and multi-packet commands.
- **Audio.** `Audio` emits changes to the native `top_gb_apu::PsgStems`
  level, held until the next edge. Each channel and VIN are routed
  integer stereo pairs, with left/right master volumes supplied in
  the same payload. VIN is zero for this board. A reset-silence edge
  carries no stems. The SNES mixer applies its own integration, gain
  and filtering on the actual master grid. The embedded scheduler
  clocks the APU directly and has no 48 kHz resampler.
- **State.** The `GBSG` v1 `Stateful` component holds the GB
  CPU, board, PPU, APU, local continuation, oscillator phase,
  selector/sense and player state, packet shift cursor, and partial
  row. The same canonical RAM and cartridge blocks are visited in
  board order. The current audio level derives from saved APU and
  reset state. The GB identity binds the cartridge digest, firmware
  hash, seed, model, and clock. The host binds that identity and its
  own identity in the composition, then stages both components
  before committing a restore. Edges already sent to the sink,
  SNES row banks and SNES mixer history belong to the owning host.

## 10. Performance and implementation gates

On one thread, target at least **20× real time** in a native-rate
GB `top-bench` scenario. Report machine, scenario (DMG and CGB,
including PPU catch-up and 48 kHz output), simulated ticks,
wall time and throughput. Host timing belongs to the bench
runner. Compare state, canonical A/V and ordered observations
against Exact before optimizing Play past an event deadline.

Route debugger collectors through one non-generic
`GbSharedObserver` multiplexer in the session, following
[`SharedObserver`][shared observer] and [CONTRIBUTING].
Use the existing silent Play path without per-feature hooks,
capture, allocation, or dynamic dispatch when collectors are off.
Collect observed events on the Inspect path with one stable
scheduler instantiation per normal GB composition, independent of
the number of collectors. Feature filtering and telemetry stay
outside generic scheduling loops. Preserve MD scheduler
instantiation counts and Play's existing observer instantiations.
ADR-0013 replay restores the collector marks and retains only
canonical records. Measure observer-off code paths and the
contribution guide's release budget when runnable implementation
touches the relevant paths.

| Cut | Acceptance owned by implementation |
| --- | --- |
| PLUMB #774 | Shared tag/codec/observation round-trips, foreign-domain rejection before shortcuts or writes, legacy descriptor and state identity goldens preserved |
| CPU1 #776, CORE1 #782 | SM83 vector step and board-phase receipts, timer/joypad/serial, GB state and bounded frame cut at all exclusive-stop phases |
| PPU1 #786, APU1 #788, CART1 #790, CGB1 #795 | Bus/tie and raster gates for each profile group, exact PCM including split phase, resolver convergence and durable round trips |
| Firmware #793/#804, SESSION #798, DESK #817 | Measured successful cut and malformed header deltas by role/hash, frame prefix recovery, input journal and pacing/claim checks |
| Tier 2 and link/peripherals | Cartridge-specific storage and latches, same-ROM isolated saves, mid-byte and optical replay, printer once across confirmation and rewind |
| ICD2 #780/#951/#953 | Exact composed-clock timing, boundary latches and synthetic host digest |
| Epic Wave 11 | Consolidated build, tests, architecture lint and performance check |

## 11. Plan decisions and Wave 1 resolutions

The accepted Wave 1 source specs and the following integration
decisions refine the plan:

| Plan | Refinement |
| --- | --- |
| D2 / D16 | Allocate GB tag 7 on this base, specify codec and bound checks, and use the integer floor audio grid. Keep U-2000..U-2079 for M-GB. U-2038 is the native-AGB PSG cross-plan entry, tagged GBA and settled under #495, within the M-GB block. M-GBA's own provisional block is U-2600..U-2679 per #462. |
| D3 | Assign board-level grant and DMA arbitration to GB, keep PPU gate/fetch behaviour in the PPU spec, and fix #462's shared APU ownership and variant boundary. Ratify the software tie revision and the ICD2 module/clock contracts. |
| D4 | Use the bounded detector and physical line-144 edge, even for the suppressed first picture. Define synthetic and fallback priority, ceiling and half-open output. |
| D5 | Align R-SYS/R-BOOT handover and role usage. Native AGB flags follow the `F=$00` target with the U-2040/U-2048 caveat. Keep official and open identities distinct by hash and policy. |
| D6–D8 | Freeze default silicon revisions and whole-profile selection independently of header mode and library label. Use R-CART's bounded scan, deterministic launch precedence and committed fact-table scope, which currently covers MAME and test-corpus entries. No-Intro/Aftermarket expansion remains deferred. |
| D9 | Tag LCD blanking directly and preserve hardware colourization in the canonical output. Use the existing A/V versus scheduler source namespaces. |
| D10–D11 | Normalize the single resume delta, preserve malformed/regressed timestamp handling and mapper-specific durable formats, and scope writes to confirmed detached generations. |
| D12 | Ratify R-LINK's independent raster phases, bounded common clock, floor-grid PCM, optical routing and print deduplication. Use the pre-write/tied-edge distinction in §3 for SC's internal write-induced toggle and subsequently due clock events. |
| D13–D14 | Set MBC7 `latch_ready=false` at cold power-on from the armed-only rule in MBC7 §2, use recorded integer input, and make the versioned power-on seed part of deterministic boot inputs. Rumble state stores the emulated latch, with motor delivery through the output path. |
| D15 | Name each claim gate, exact open-firmware qualification, and the distinct native rate, fixed-display adaptation and guest speed change. |
| D17 | Pin the observer-off path and the one-thread 20× benchmark target. |
| D18–D19 | Fix dual titles to the Color row. The resolver is shared with future libretro. Shipping that core remains deferred by #275. Native GBA, Virtual Boy and bulk compatibility sweeps remain outside this epic. |

D1's clean-room reference hierarchy stays as in the plan. Source
headers supply detailed evidence, including the unresolved profile
or write-phase cases, with their unknown IDs tracked in the
[unknowns index]. Any added compatibility hack follows the
[registered hacks policy].

## Review at acceptance (2026-12-24)

Accepted as implemented. The gate issue #771 and all 16 implementation
issues are closed; the epic #742 stays open. The numbers and names this
record reserves were compared with `main` at `c7d4a85c1`. The design was
not read again line by line. The notes say where the text and the code
differ today; in each of them the code and the lock file are the later
word, and none changes the decision.

1. The numbers are final: `DomainId::Gb = 7`, `SourceId::GbPpu = 7` and
   `GbApu = 8`, `GuestCpu::Sm83 = 4`. Where §2 asks for a recheck at merge,
   that is history; the Lynx, the SNES and the GBA have since taken 9, 10, 11
   and 14.
2. The mappers moved to `crates/top-cart/src/gb/`. Board, boot ROM, joypad,
   serial port, timer, printer and link moved to `top-gb`. The composition,
   the state, the pair and the Super Game Boy code are still in
   `top-core/src/gb`.
3. The behaviour epoch is 3 and several chunks are past version 1.
   `schemas/gb.lock` is the authority. `GBIR` and `GBPT` have no row of their
   own: they are saved inside the pair layout.
4. The clock bridge that §2 names `gb_to_gba` and `gba_to_gb` does not exist
   on `main` under those names.
5. Still open, and not settled by this acceptance: the subcycle policy that
   step 4 calls provisional, U-2073 and U-2074, the qualification of the
   project's own boot ROM, and the libretro core (#275).

[#742]: https://github.com/Tower-of-Power/topemu/issues/742
[#462]: https://github.com/Tower-of-Power/topemu/issues/462
[#780]: https://github.com/Tower-of-Power/topemu/issues/780
[#951]: https://github.com/Tower-of-Power/topemu/issues/951
[M-GB plan]: https://plans.paulo.dev/p/m-gb-game-boy-e-game-boy-color-356977c6
[ADR-0002]: 0002-timebase-and-scheduling.md
[ADR-0003]: 0003-state-model.md
[ADR-0004]: 0004-cpu-core-form.md
[ADR-0005]: 0005-presentation-enhancement-integrity.md
[ADR-0006]: 0006-frontend-core-contract-and-video-backends.md
[ADR-0013]: 0013-debugger-stop-and-replay.md
[ADR-0020]: 0020-atari-2600-family.md
[ADR-0021]: 0021-neo-geo-cartridge-family.md
[R-SM83]: ../../crates/top-sm83/src/lib.rs
[R-PPU]: ../../crates/top-gb-ppu/src/lib.rs
[R-APU]: ../../crates/top-gb-apu/src/lib.rs
[R-SYS]: ../../crates/top-gb/src/board.rs
[R-CART]: ../../crates/top-cart/src/gb/mod.rs
[R-BOOT]: ../../crates/top-gb/src/boot.rs
[R-LINK]: ../../crates/top-core/src/gb/pair.rs
[serial]: ../../crates/top-gb/src/serial.rs
[joypad]: ../../crates/top-gb/src/joypad.rs
[cartridge spec]: ../../crates/top-core/src/gb/cart/mod.rs
[camera]: ../../crates/top-cart/src/gb/camera.rs
[MBC7]: ../../crates/top-cart/src/gb/mbc7.rs
[firmware/gb-boot]: ../../firmware/gb-boot/README.md
[top-time]: ../../crates/top-time/src/lib.rs
[grid]: ../../crates/top-audio/src/lib.rs#L484
[schema registry]: ../../schemas/
[ids]: ../../crates/top-core/tests/standalone_ids.rs
[Game Gear pair precedent]: ../../crates/top-session/src/gg_pair.rs
[shared observer]: ../../crates/top-session/src/debug/access_observer.rs
[CONTRIBUTING]: ../../CONTRIBUTING.md
[unknowns index]: ../unknowns/INDEX.md
[clean-room policy]: ../process/CLEAN-ROOM.md
[registered hacks policy]: ../process/HACKS.md
[U-2040]: ../unknowns/U-2040-gb-boot-handover-phase.md
[U-2048]: ../unknowns/U-2048-gb-colour-boot-cut-and-polling.md
