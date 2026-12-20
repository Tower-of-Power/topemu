<!-- SPDX-License-Identifier: MPL-2.0 -->
# Atari Lynx debugger

This guide covers stand-alone Atari Lynx I and Atari Lynx II sessions
(`.lnx`, `LNX2`, `.lyx` and BLL `.o` executables). Start a game and choose
**Debug → Open debugger** to pause the 65SC02 and inspect the console. The
[workspace guide](debug-workspace.md) covers the shared window, keyboard
bindings, **Find and hold a value** and **Measure a run**. Conditions use the
language of [debugger expressions](debug-expressions.md#atari-lynx-conditions),
edits follow the [mutation rules](debug-mutation.md#45-the-65sc02-atari-lynx),
and sidecar formats are summarized in
[symbols and source](debug-symbols.md#atari-lynx-debugger-symbols-and-source).
For hardware architecture and timing contracts, see
[ADR-0027](adr/0027-atari-lynx-family.md). There is no GDB server for the
Atari Lynx.

Use the same hardware model (**Lynx I** or **Lynx II**, `lynx.model`) for each
reproduction. Ordinary launches default to **Lynx II**, which adds the Rockwell
bit instructions on the 65SC02, Lynx II `MAPCTL` readback inversion and the
stereo audio attenuation matrix (`$FD40`–`$FD50`).

## Opening the debugger, boot modes and `MAPCTL`

### Zero-cost `Play` and integrity claims

All Lynx debug collectors, rules, steps, trace logging, coverage, profiling,
last-writer tracking and buffer flip tracking are opt-in and off by default.
When nothing is armed (`LynxSharedObserver::is_active()` is `false`),
`LynxSession` runs the unmodified `Play` path (`System::run_lynx_with_av`) with
zero observer overhead.

Opening the debugger (`open_debugger_leaving_claim`) leaves any active
integrity claim (`Hardcore`, `Ranked`, `Verify`) and invalidates the cold-boot
timeline. While a claim is held, `CoreSession::probe()` returns `None` and
every debug query, collector, edit or export returns `DebugError::Refused`. See
[Integrity effects](#integrity-effects).

### Stock cartridges vs BLL `.o` executables

| Media | Boot path | Boot ROM | Integrity claims |
| --- | --- | --- | --- |
| `.lnx` / `LNX2` (64-byte header) | Stock 512-byte boot ROM decrypts the cartridge's first-stage bootstrap. | Required in **Settings → BIOS** (`Slot::LynxBoot`, key `lynx-boot`). | Supported when launched clean. |
| `.lyx` (raw headerless ROM) | Same stock boot ROM path. Unlisted sizes with multiple layouts prompt for an explicit geometry (`lynx.geometry`). | Required (`lynx-boot`). | Supported when launched clean. |
| BLL `.o` (`BS93` 10-byte header) | Direct DRAM load into `$0000`–`$FBFF` via [HACK-0029](hacks/HACK-0029-lynx-bll-direct-load.md) (`lynx.bll_direct_load`, on by default for BLL media). | Not required. | Unconditionally refused (`LynxError::ClaimRefused`). |

### `MAPCTL` (`$FFF9`) overlays vs physical memory spaces

On Atari Lynx hardware, `MAPCTL` (`$FFF9`) overlays Suzy (`$FC00`–`$FCFF`, bit 0
clear), Mikey (`$FD00`–`$FDFF`, bit 1 clear), the 512-byte boot ROM
(`$FE00`–`$FFF7`, bit 2 clear) and the CPU vectors (`$FFFA`–`$FFFF`, bit 3
clear) over 64 KiB of physical DRAM. `$FFF8` always maps to DRAM and `$FFF9`
always maps to `MAPCTL`. Bit 7 controls CPU sequential page mode (`0` enables
4-tick page-mode fetches after the first `MAPCTL` write). On **Lynx I**, reading
`MAPCTL` returns the written byte verbatim; on **Lynx II**, reading `MAPCTL`
returns `(val | $70) ^ $80`.

The debugger exposes eight side-effect-free address spaces
([`top_host_api::lynx`](../crates/top-host-api/src/debug.rs)) and three event
sources (`CPU` / `65SC02`, `SUZY` / `Suzy`, `MIKEY` / `Mikey`):

| Space (`top_host_api::lynx`) | Workspace label | Size | Semantics |
| --- | --- | --- | --- |
| `BUS` | 65SC02 bus | 64 KiB | Live 16-bit logical view through `MAPCTL`; never triggers I/O side effects. |
| `DRAM` | Physical DRAM | 64 KiB | Raw `$0000`–`$FFFF` DRAM, bypassing all `MAPCTL` overlays. Writable. |
| `MIKEY_REGS` | Mikey MMIO | 256 B | Direct `$FD00`–`$FDFF` Mikey peek regardless of `MAPCTL`. Read-only. |
| `SUZY_REGS` | Suzy MMIO | 256 B | Direct `$FC00`–`$FCFF` Suzy peek regardless of `MAPCTL`. Read-only. |
| `BOOT_ROM` | Boot ROM | 512 B | Mounted boot ROM image (`$FE00`–`$FFFF`), when present. Read-only. |
| `CART_ROM` | Cartridge ROM | Media size | Raw cartridge ROM payload bytes without clocking `74HC4040`. Read-only. |
| `CART_NVRAM` | Cartridge NVRAM | Board size | Bank-1 NVRAM / `LNX2` persistent RAM, when fitted. Writable. |
| `EEPROM` | EEPROM | Chip size | Serial Microwire `93C46`–`93C86` bytes, when fitted. Writable. |

## The panels and session tools

The shared **Debug → Open debugger** workspace displays the panels below for an
attached `LynxSession` ([panel definitions](../crates/top-ui/src/debugger/tools.rs)):

| Panel | Use it to |
| --- | --- |
| CPU | Read the 65SC02 listing, registers (`PC`, `A`, `X`, `Y`, `S`, `P`, `MAPCTL`), source excerpt and raster position; set breakpoints and step. |
| Edit & freeze | Edit physical `DRAM`, `CART_NVRAM`, `EEPROM` and 65SC02 registers atomically, undo/redo and manage freezes. |
| Search | Search `DRAM`, `CART_NVRAM` or `EEPROM` for values and freeze a match. |
| Trace | Record a split-safe bounded 65SC02 instruction log with optional registers. |
| Code / data | Inspect physical code, operand, read, write and modified-code flags across DRAM, boot ROM, cartridge ROM, NVRAM and EEPROM. |
| Profiler | Attribute exact 16 MHz master ticks to 65SC02 functions and hot PCs. |
| Lynx events (`Panel::LynxEvents`) | Inspect the line × time bus-ownership timeline, `CPUSLEEP`, IRQs, register accesses and 16 MHz frame budget. |
| Mikey audio (`Panel::LynxAudio`) | Inspect the 4 LFSR voices, stereo attenuation, 48 kHz oscilloscope and playback-only mute/solo. |
| Guest faults (`Panel::Faults`) | Enable the 8 opt-in Lynx hardware fault detectors and copy a diagnostic prompt. |

Select **Lynx events** and **Mikey audio** directly in the panel bar (the shared
**Graphics** and **Audio** layout presets do not map to Lynx panels yet).

Additional Lynx tools are implemented in `LynxSession` and `Probe` through the
same non-generic `LynxSharedObserver` (`LynxCollectorFlags`: `CPU_TRACE`,
`BUS_TRACE`, `RASTER_LCD_DMA`, `SUZY_SPRITE`, `MIKEY_AUDIO_UART`,
`SCB_INSPECTOR`, `MIKEY_PANELS`, `EVENT_VIEWER`, `AUDIO_PANEL`,
`MEMORY_TOOLS`, `GUEST_DIAGNOSTICS`) and are called directly through the
session/probe API by a host or test harness:

- **SCB chain inspector & single-SCB stepping**: `open_lynx_scb_inspector`,
  `lynx_scb_launches`, `step_lynx_scb`.
- **160 × 102 4-bpp buffer viewers & flip tracker**: `lynx_buffer_view`,
  `set_lynx_buffer_flip_tracking`, `open_lynx_buffer_viewer_leaving_claim`,
  `lynx_buffer_flips`, `clear_lynx_buffer_flips`.
- **Mikey panels & timer/palette history**: `open_lynx_mikey_panels`,
  `lynx_mikey_panels`, `lynx_mikey_debug`.
- **Lynx-specific steps & rules**: `step_until_suzy_done`,
  `step_until_timer_irq`, `set_lynx_cpu_rule`.
- **CDL-guided ca65 export & symbol import**: `Probe::cdl_export_source`,
  `add_cc65_dbg`, `add_lyxass_symbols`, `add_newcc65_map`,
  `load_symbol_sources`.

[Session debugger](../crates/top-session/src/lynx/debug.rs) and
[shared observer](../crates/top-session/src/debug/lynx.rs).

## 65SC02 stepping, breakpoints and expressions

### Lynx I vs Lynx II disassembly

The 65SC02 disassembler ([`crates/top-probe/src/m65sc02.rs`](../crates/top-probe/src/m65sc02.rs))
follows the active `LynxModel`:

- Both profiles decode all 151 documented NMOS 6502 opcodes plus the CMOS
  65SC02 additions (`BRA`, `(zp)` ALU addressing, `STZ`, `TSB`, `TRB`,
  `BIT #/zp,X/abs,X`, `JMP (abs,X)`, `PHX`/`PHY`/`PLX`/`PLY`, `INC A`/`DEC A`).
- Reserved CMOS `NOP` widths match silicon: `$CB` and `$DB` are 1-byte reserved
  `NOP`s (the Lynx 65SC02 has no WDC `WAI`/`STP`); `$02/$22/$42/$62/$82/$C2/$E2`,
  `$44` and `$54/$D4/$F4` are 2-byte `NOP`s; `$5C`, `$DC` and `$FC` are 3-byte
  `NOP`s.
- **Lynx I (`Profile::LynxI`, 178 documented opcodes):** low nibbles `$x7` and
  `$xF` decode as 1-byte reserved `NOP`s.
- **Lynx II (`Profile::LynxII`, 210 documented opcodes):** adds Rockwell bit
  operations `RMB0`–`RMB7` (`$07`–`$77`), `SMB0`–`SMB7` (`$87`–`$F7`),
  `BBR0`–`BBR7` (`$0F`–`$7F`) and `BBS0`–`BBS7` (`$8F`–`$FF`).

The listing reads through the live `MAPCTL` bus view (`BUS`) without side
effects. Check the `MAPCTL` register readout if `$FC00`–`$FFFF` shows DRAM
instead of Suzy, Mikey or the boot ROM.

### Breakpoints, watchpoints and `MAPCTL`-aware matching

- **Instruction breakpoints:** click a listing gutter, enter an address in
  **Break at**, call `Probe::break_at_label` with a loaded symbol (optionally
  prefixed with `65sc02:` or `lynx:`), or install `RuleSelector::Instruction` /
  `RuleSelector::SourceLine`.
- **Conditional breakpoints and watchpoints:** use **Conditional rule** in the
  workspace for PC conditions (`RuleSelector::Conditional` with
  `RuleTrigger::Pc`), or install a `LynxCpuRule` via
  `LynxSession::set_lynx_cpu_rule` for full exec, read and write watchpoints
  over `BUS`, `DRAM`, `MIKEY_REGS` or `SUZY_REGS` (`Pre` or `Post` phase,
  optional byte `value` on `Post`, source `CPU`, `SUZY`, `MIKEY` or
  `ANY_EVENT_SOURCE`, optional expression, `every`, `once`, and `Stop` or
  `Mark`).
- **`MAPCTL`-aware space filtering:**
  - `BUS` matches every bus access in the range regardless of `MAPCTL`.
  - `DRAM` matches Suzy DMA (`master == 1`), CPU accesses decoding to `Dram`,
    and CPU writes to `$FE00`–`$FFF7` or `$FFFA`–`$FFFF` (which write through to
    underlying DRAM even while Boot ROM is overlaid).
  - `MIKEY_REGS` (`$00`–`$FF`) matches CPU accesses to `$FD00`–`$FDFF` only while
    `MAPCTL.1 == 0`.
  - `SUZY_REGS` (`$00`–`$FF`) matches CPU accesses to `$FC00`–`$FCFF` only while
    `MAPCTL.0 == 0`.

A rule hit log keeps the latest 128 records (`Probe::rule_hits`,
`Probe::rule_status`). An expression that evaluates to `Unavailable` (for
example division by zero or reading `val` on a PC rule with no access payload)
records an `Unavailable` hit and auto-disables that rule so execution continues.
[CPU rule engine](../crates/top-session/src/debug/lynx_cpu.rs).

### Expressions

Conditions use the same wrapping 64-bit signed arithmetic, operator precedence,
short-circuit `&&`/`||`, casts (`u8`, `s8`, `u16`, `s16`, `u32`, `s32`) and
limits (4,096 source bytes, 128 nodes, depth 32, 32-byte peek budget) described
in [debugger expressions](debug-expressions.md). Names are case-insensitive and
accept optional scoped prefixes: `lynx.` accepts all Lynx variables,
`cpu.`/`m65sc02.` accept CPU and frame variables, `mikey.` accepts Mikey
registers and frame variables, `suzy.` accepts Suzy registers and frame
variables, and `io.` accepts Mikey/Suzy registers and frame variables.

| Names | Value |
| --- | --- |
| `A`, `X`, `Y`, `S`/`SP`, `P`, `PC` | 65SC02 registers at the cut. |
| `N`/`FN`/`FLAG_N`, `V`/`FV`/`FLAG_V`, `B`/`FB`/`FLAG_B`, `D`/`FD`/`FLAG_D`, `I`/`FI`/`FLAG_I`, `Z`/`FZ`/`FLAG_Z`, `C`/`FC`/`FLAG_C` | Individual bits of `P` (`0` or `1`). |
| `line`/`scanline`, `frame`, `phase`, `tick` | Current Mikey LCD raster line, completed frames, 10-bit prescaler phase and 16 MHz master tick. |
| `timer0`..`timer7` | Current countdown value (`TIMnCNT`) of Timers 0–7. |
| `suzy_active`, `sleeping`, `suzy_done`, `irq`/`irq_asserted`, `math_busy` | Live Suzy sprite busy, Mikey `CPUSLEEP`, `SDONEACK` pending latch, asserted `/IRQ`, and Suzy math busy (`0` or `1`). |
| `addr`/`address`, `val`/`value` | Access address (defaults to `PC` on PC stops) and transferred byte (`Unavailable(NotCaptured)` without an access payload). |
| Mikey registers | Side-effect-free live reads of `TIM0BKUP`..`TIM7CTLB`, `AUD0VOL`..`AUD3MISC`, `ATTEN_A`..`ATTEN_D`, `MPAN`, `MSTEREO`, `INTRST`, `INTSET`, `IRQMASK`, `MAGRDY0`, `MAGRDY1`, `AUDIN`, `SYSCTL1`, `MIKEYHREV`, `MIKEYSREV`, `IODIR`, `IODAT`, `SERCTL`, `SERDAT`, `SDONEACK`, `CPUSLEEP`, `DISPCTL`, `PBKUP`, `DISPADR`/`DISPADRL`/`DISPADRH`, `MTEST0`–`MTEST2`, `GREEN0`–`GREENF`, `BLUERED0`–`BLUEREDF`, `MAPCTL`. |
| Suzy registers | Side-effect-free live reads of 16-bit pairs and `*L`/`*H` bytes (`TMPADR`, `TILTACUM`, `HOFF`, `VOFF`, `VIDBAS`, `COLLBAS`, `VIDADR`, `COLLADR`, `SCBNEXT`, `SPRDLINE`, `HPOSSTRT`, `VPOSSTRT`, `SPRHSIZ`, `SPRVSIZ`, `STRETCH`, `TILT`, `SPRDOFF`, `SPRVPOS`, `COLLOFF`, `VSIZACUM`, `HSIZOFF`, `VSIZOFF`, `SCBADR`, `PROCADR`), math aliases `MATHA`–`MATHP`, `SPRCTL0`–`SPRINIT`, `SUZYHREV`, `SUZYSREV`, `SUZYBUSEN`, `SPRGO`, `SPRSYS`, `JOYSTICK`, `SWITCHES`, `RCART0`, `RCART1`. |
| `peek8`, `peek16le`, `peek16be`, `peek32le`, `peek32be` | Side-effect-free memory peek: `peek8(space, addr)` with space `lynx`/`bus` (default if omitted), `dram`/`ram`, `mikey` (`$00`–`$FF`) or `suzy` (`$00`–`$FF`). |
| Loaded 65SC02 symbols | Bare unique name or qualified `65sc02:name` / `lynx:name`, frozen to its 16-bit address at compile time. |

Examples:

- Break when a routine runs during visible lines with Suzy busy:
  `line < 102 && suzy_active`
- Break on a write of `'T'` (`$54`) to the `mailbox` completion marker:
  `LynxCpuRule::write_at(0x0080).with_condition("val == $54")`
- Inspect a little-endian word in physical DRAM even while Boot ROM is mapped:
  `peek16le(dram, $FFFE) == $0222`
- Check if Mikey Timer 2 (VBlank) IRQ is pending while interrupts are masked:
  `(INTSET & $04) != 0 && cpu.i == 1`

[Expression engine](../crates/top-probe/src/expression/lynx.rs).

### Stepping

| Step / API | Where it stops |
| --- | --- |
| **Step** (`StepUnit::Instruction`) | At the next 65SC02 instruction start. |
| **Step over** (`StepUnit::Over`) | On `JSR` (`$20`), at `PC + 3` with caller stack pointer `S` restored. Any other instruction is one step. |
| **Step out** (`StepUnit::Out`) | At the instruction after a return (`RTS`/`RTI`) that moves `S` above the starting stack level. |
| **Run to cursor** (`StepUnit::RunTo`) | At an instruction start matching the selected 16-bit PC. |
| **Step source** (`StepUnit::Source`) | At the first instruction belonging to a different mapped source line, entering calls. Falls back to one instruction if unmapped. |
| **Step line** (`StepUnit::Line`) | At the exact predicted cut immediately after Timer 0's next terminal borrow. Automatically re-predicts if the guest writes Timer 0 (`$FD00`–`$FD03`). |
| **Step field** (`StepUnit::Field`) | At the logical frame boundary (VBlank line 0 edge, or `FIELD_MAX` cap). |
| `LynxSession::step_until_suzy_done()` | At the first post-Suzy 65SC02 instruction after Suzy finishes its active SCB list (`StopDetail::Event`, `LYNX_EVENT_SUZY_DONE = 0x4C03`, `LYNX_CLAIM_SUZY_DONE = "lynx.suzy.done"`). |
| `LynxSession::step_until_timer_irq(timer)` | When Mikey timer `timer` (`0..=7`; `4` matches ComLynx UART IRQ bit 4) fires an enabled IRQ and the 65SC02 enters the handler at `*($FFFE..=$FFFF)`. |

`StepUnit::Beam` is unsupported on Lynx (`DebugError::Unsupported`). Bounded
navigation steps (`Over`, `Out`, `RunTo`, `Source`, `Line`, `SuzyDone`,
`TimerIrq`) stop with `StopDetail::StepLimit` after 60 fields (`STEP_FIELDS`)
if their target is never reached. A mid-frame stop retains the frame's
predicted target and `[F, S)` video/audio prefix unchanged so continuing
finishes the exact same frame as an uninterrupted run.

## Sprite problems: SCB chain inspector and buffer viewers

### Inspecting an SCB chain

Enable `LynxCollectorFlags::SCB_INSPECTOR` with
`LynxSession::open_lynx_scb_inspector()` before the sprite launch, run the
frame, then inspect `LynxSession::lynx_scb_launches()`.

The inspector retains up to **16 `SPRGO` launches** (`LynxScbLaunch`) and up to
**64 SCBs per launch** (`omitted_entries` counts overflow). Each launch records
its `field`, timestamp `at`, `first_scb`, `everon_enabled` (`SPRGO.2`) and how
the chain terminated (`TerminalLink` when the link is `< $0100`,
`StopOnCurrent`, `Aborted` by writing `SPRGO.0 = 0`, or `Restarted`).

For each descriptor (`LynxScbEntry`), check:

- **`control` (`LynxScbControl`):** decoded 5-byte prefix (`SPRCTL0`, `SPRCTL1`,
  `SPRCOLL`) — hardware `sprite_type` (`0..=7`), `bits_per_pen` (`1..=4`),
  horizontal/vertical flip, `totally_literal`, `reload_depth` (`0..=3`),
  `reuse_palette`, `skip`, `start_left`/`start_up`, `collision_disabled` and
  4-bit `collision_id`.
- **`next` vs `completion_link`:** compares the link pointer fetched in the
  prefix with the live link at completion, catching ISRs that rewrite `SCBNEXT`
  during an IRQ pause.
- **`setup` (`LynxScbSetup`):** effective `data` pointer, signed `hpos`/`vpos`,
  unsigned 8.8 `hsize`/`vsize`, signed 8.8 `stretch`/`tilt`, and the effective
  16-entry `pens` table (accounting for palette reuse and hardware's 6-byte
  fetch truncation when the palette starts at `$xxFA`).
- **`preview` (`LynxScbPreview`):** cropped 4-bpp preview (`bounds`, packed
  `pixels` and `coverage` bitmask) captured from Suzy's remapped pen stream in
  the unrotated `160 × 102` build window.
- **`collision` (`LynxScbCollision`):** deposited `max_id` and `everon_flag`
  (bit 7 set when no generated pixel reached the visible window).
- **`ticks` (`LynxScbTicks`):** `setup`, `offset`, `data` and `total` Suzy work
  in 16 MHz master ticks (excluding LCD DMA grants and time off bus).
- **Last-writer attribution (`building_pc` and `writers`):** maps every fetched
  SCB byte to the 65SC02 instruction (`pc`, `address`, `at`) that last wrote
  that DRAM byte, pointing straight to the code that misbuilt the descriptor.

To isolate a corrupted or missing sprite in a long chain:

1. Call `LynxSession::step_lynx_scb()` (arms `LYNX_SCB_STEP_EVENT = 0x4C07`)
   and run until the first descriptor completes.
2. Inspect the completed `LynxScbEntry` (`control`, `setup`, `preview`,
   `collision`, `building_pc`) and capture `lynx_buffer_view` on `VidBas` and
   `CollBas` to verify the pixels and collision IDs Suzy just wrote.
3. Repeat `step_lynx_scb()` to walk the chain one SCB at a time until the
   offending sprite appears.

[SCB data types](../crates/top-host-api/src/debug/lynx_scb.rs) and
[SCB inspector](../crates/top-session/src/debug/lynx_scb.rs).

### Display, render and collision buffer viewers

Call `LynxSession::lynx_buffer_view(mode)` (or `Probe::lynx_buffer_view(mode)`)
for a side-effect-free `160 × 102` 4-bpp snapshot (`80`-byte stride, `8,160`
bytes total; high nibble = even pixel `x & 1 == 0`, low nibble = odd pixel
`x & 1 == 1`; reads wrap cleanly modulo `$10000` in physical DRAM):

| `LynxBufferFollowMode` | Base address | Palette decoding |
| --- | --- | --- |
| `DispAdr` | Mikey `DISPADR & $FFFC` (also reports `raw_base` and VBlank-line-2 `latched_dispadr`). | Live Mikey 12-bit `$GBR` palette (`nibble * 17` pure integer RGB888). |
| `VidBas` | Suzy `VIDBAS` (`$FC08`–`$FC09`). | Live Mikey 12-bit `$GBR` palette. |
| `CollBas` | Suzy `COLLBAS` (`$FC0A`–`$FC0B`). | Deterministic 16-colour `LYNX_COLLISION_PALETTE` (ID `0` dark neutral background; IDs `1`–`15` distinct high-contrast colours). |
| `Custom(addr)` | Arbitrary 16-bit physical DRAM base. | Live Mikey 12-bit `$GBR` palette. |

Use `index_at(x, y)`, `pixel_rgb(x, y)` and `pixel_rgba(x, y)` to verify exact
nibble values and colours. Compare `base` with `latched_dispadr` if a buffer
swap appears one frame late (Mikey latches `DISPADR & $FFFC` on VBlank line 2).

To verify double-buffering, enable flip tracking with
`set_lynx_buffer_flip_tracking(true)` (or
`open_lynx_buffer_viewer_leaving_claim(true)`). This marks
`EnhancementClass::InformedPresentation` and records every frame-to-frame
change of `DISPADR`, `VIDBAS` and `COLLBAS` in `LynxBufferFlipLog` (up to 256
events with `dropped` count and discontinuity `epoch`, read via
`lynx_buffer_flips()` and reset via `clear_lynx_buffer_flips()`).
[Buffer viewer types](../crates/top-host-api/src/debug/lynx_buffers.rs) and
[renderer](../crates/top-session/src/debug/lynx_buffers.rs).

## Frame budget and bus contention

Open **Lynx events** (`Panel::LynxEvents`, or call
`LynxSession::open_lynx_event_viewer()` / `Probe::set_lynx_events(true)`,
reading `lynx_events_view()` and resetting via `clear_lynx_events()`),
choose **Start capture**, run or step through the slowdown and pause. Choose
**Clear history** to start fresh or **Stop capture** to discard the history and
return to zero-cost `Play`.

Capture retains up to **2 finalized frames** plus the open partial frame, up to
**32,768 events per frame** (`MAX_LYNX_FRAME_EVENTS`), and up to **512
coalesced bus spans per scanline** (`MAX_LYNX_LINE_SPANS`). Always check the
gap, eviction and per-frame lost-event warnings before trusting an empty
region.

The panel offers three views of the selected frame:

- **Line × time grid:** scanlines run vertically (`VBlank` and visible
  rasters), 16 MHz master ticks run horizontally (standard 60 Hz is `2,544`
  ticks/line × `105` lines = `267,120` ticks/frame). Each scanline is shaded by
  the five mutually exclusive `LynxBusOwner` buckets — **CPU (65SC02)**,
  **Suzy**, **LCD DMA**, **DRAM refresh** and **Idle** — overlaid with a
  **CPUSLEEP** stripe and clickable event markers. Filter by the five
  `LynxEventCategory` toggles (**Bus / Suzy / DMA**, **CPU sleep**,
  **Timer / UART IRQ**, **Mikey / MAPCTL**, **Suzy reg**) or type a register,
  IRQ or hex address (`SPRGO`, `CPUSLEEP`, `T2`, `$FD92`) in the filter box.
  Select any mark or span and click **Show in listing** to jump to the issuing
  65SC02 PC and source line.
- **Event list:** chronological, keyboard-navigable rows of the same filtered
  events with full detail and **Show in listing**.
- **Frame budget:** exact 16 MHz master-tick partition where
  `cpu_ticks + suzy_ticks + lcd_dma_ticks + refresh_ticks + idle_ticks == total_ticks`
  and `cpu_sleep_ticks + cpu_awake_ticks == total_ticks`. It also breaks out
  **Suzy sprite work** vs **Suzy DMA handshake**, **Asleep during LCD DMA**
  (`suzy_lcd_dma_ticks`), **CPU awake stalled** (`cpu_stalled_ticks`), burst
  counts (28-tick LCD DMA bursts, 4-tick standalone DRAM refreshes, sleep
  intervals) and per-IRQ counts (`T0`–`T3`, `UART`, `T5`–`T7`). Use
  **Show only lines with Suzy or CPU sleep** to isolate heavy raster bands.

### Spotting frame stalls and Suzy starvation

- **Stalled or capped frames:** compare `total_ticks` against your target frame
  period (`213,360` at 75 Hz, `267,120` at 60 Hz, `319,200` at 50 Hz). A frame
  hitting `400,000` ticks (`FIELD_MAX`) with `partial frame` indicates Timer 0
  or Timer 2 stopped or missed a VBlank edge.
- **Suzy starvation & DMA contention:** check `Suzy DMA handshake` and
  `Asleep during LCD DMA` in **Frame budget**, and filter the grid by
  **CPU sleep** and **Timer / UART IRQ**. Frequent `IRQ wake` events inside
  `CPUSLEEP` spans show Mikey interrupts preempting Suzy mid-sprite; moving
  heavy `SPRGO` launches toward VBlank or reducing unnecessary HBlank IRQ work
  cuts both DMA overhead and wake/re-sleep churn.
- **CPU bus stalls:** high `CPU awake stalled` ticks mean the 65SC02 is
  spinning on Mikey/Suzy or colliding with 28-tick LCD DMA bursts on visible
  lines.

[Event data records](../crates/top-host-api/src/debug/lynx_events.rs),
[collector](../crates/top-session/src/debug/lynx_events.rs) and
[panel](../crates/top-ui/src/debugger/tools/lynx_events.rs).

## Timers, IRQs, UART, LCD and palette

Call `LynxSession::open_lynx_mikey_panels()` to enable
`LynxCollectorFlags::MIKEY_PANELS` and sample `LynxSession::lynx_mikey_panels()`
(`LynxMikeyView`) at any cut without side effects (live state without history
is also readable through `lynx_mikey_debug()`):

- **8 timers (`timers[0..8]`) and 10-bit `prescaler_phase`:** Mikey has two
  fixed linking paths:
  - **Even chain (`LYNX_EVEN_TIMER_CHAIN`):** `Timer 0` (HBlank / line period)
    → `Timer 2` (VBlank / frame period) → `Timer 4` (ComLynx UART baud clock).
  - **Odd ring (`LYNX_ODD_TIMER_RING`):** `Timer 1` → `Timer 3` → `Timer 5` →
    `Timer 7` → `Audio 0` → `Audio 1` → `Audio 2` → `Audio 3` → `Timer 1`.
  Each `LynxTimerRow` shows its clock source (`Prescaler` period `16 << sel`
  ticks = `1 µs`..`64 µs`, or `Linked` predecessor), `bkup`, `cnt`, `ctla`,
  `ctlb`, `queued_links`, `borrow_in`, `borrow_out`, `done`, `last_clock`,
  `irq_enabled` and `irq_pending`.
- **Interrupts (`interrupts`):** shows `intrst`/`intset` pending bits,
  `timer_mask` (`TIMnCTLA.7` for `n != 4`), `effective_mask` (adding bit 4 when
  `SERCTL.7` `TXINTEN` or `SERCTL.6` `RXINTEN` is set — Timer 4 has no timer
  IRQ; bit 4 belongs solely to the ComLynx UART) and `irq_asserted`.
- **ComLynx UART (`uart`):** reads live `serctl`, `control` and `serdat`
  **without popping the RX queue**, plus `turbo` (`MTEST0.4`), `divider`,
  `tx_busy`, `tx_hold`, `tx_ready_delay`, `staged_tx_high`, `rx_next`,
  `rx_len`, `rx_head_flags`, `rx_head_echo_hold`, `rx_hold_data`,
  `rx_hold_flags`, `overrun`, `parity_error`, `framing_error` and `irq_level`.
- **GPIO (`gpio`):** shows `iodir`, raw `iodat` output latch, `resolved_iodat`
  and the five decoded pins in bit order — `ExternalPower` (bit 0),
  `CartAddressData` (bit 1), `NoExp` (bit 2), `Rest` (bit 3) and `Audin`
  (bit 4) — with direction and resolved level.
- **LCD and palette (`lcd`, `palette[16]`):** shows `dispctl`, `pbkup`,
  `dispadr`, `latched_dispadr`, `dma_address`, `line`, `pixel`, `burst_group`,
  `line_ticks_elapsed`, `visible`, `visible_lines`, `rest`, `blanked`, and all
  16 live `$GBR` / `rgb888` colours.
- **Retained history (`history: Option<LynxMikeyHistory>`):** records up to
  **4,096 timer ticks** (`timer_ticks`, distinguishing hardware prescaler/link
  clocks from software `CTLB` strobes) and up to **1,024 mid-frame palette
  changes** (`palette_changes`, with exact `tick`, `line`, next scanout
  `pixel`, `index`, `old_gbr` and `new_gbr`), plus drop counters. Because
  Mikey emits a due 12-tick LCD pixel in Phase 2 before a same-tick CPU palette
  write commits in Phase 7, a palette write on tick `t` takes effect on the
  next pixel (`pixel` reflects that exact boundary).

To trace a broken raster palette split or missed IRQ:

1. Enable Mikey panels (`open_lynx_mikey_panels()`), then step to the target
   IRQ with `step_until_timer_irq(0)` (HBlank) or `step_until_timer_irq(2)`
   (VBlank), or break on a palette write (`$FDA0`–`$FDBF`).
2. Read `lynx_mikey_panels()` and compare `history.palette_changes` (`line`,
   `pixel`) against `lcd.line` and `lcd.pixel` to verify whether your write
   landed in HBlank or mid-visible scanline.
3. For a silent IRQ, compare `interrupts.intset`, `interrupts.effective_mask`
   and 65SC02 `P.I`; for UART, inspect `uart.rx_len`, `uart.serctl` and
   `uart.irq_level` without disturbing `SERDAT`.

[Mikey snapshot types](../crates/top-host-api/src/debug/lynx_mikey.rs) and
[Mikey collector](../crates/top-session/src/debug/lynx_mikey.rs).

## Audio debugging

Open **Mikey audio** (`Panel::LynxAudio`, or call
`LynxSession::open_lynx_audio_panel()` / `Probe::set_lynx_audio_panel(true)`).
Even with the monitor off, the panel shows live readouts for Channels A–D at
the current cut:

- Clock source (`Divider N master ticks` or `Linked · N queued` on the odd
  ring), counter mode (`Direct DAC` when `AUDxCTL.3 == 0`, `Auto-reload`,
  `One-shot` / `One-shot done`), `Reload` (`backup`) and `Count`.
- 12-bit `LFSR` state, `Taps` (`tap_mask`), `Feedback` byte and `lfsr_period`
  (`clocks / pattern`).
- Derived `Shift` rate (`shift_millihz`) and `Pattern` fundamental plus nearest
  equal-tempered note name (`pattern_millihz`; omitted when `lfsr_period <= 1`,
  since fixed points have no pitch).
- `Volume`, signed `Output`, `Integrate` vs `Direct output` mode, and a
  **Hardware ultrasonic cutoff** indicator (`ultrasonic_mute`, active when
  `COUNT_EN = 1` and the borrow period is `< 32` ticks).
- **Lynx II stereo vs Lynx I mono:** on Lynx II, displays `MSTEREO`, `MPAN`,
  per-channel `ATTEN_A`–`ATTEN_D` and effective `Hardware weight L/R` out of
  15; on Lynx I, displays `Lynx I mono`.

Click **Enable monitor** to start the 48 kHz oscilloscope and host remixing:

- **Oscilloscope:** captures the latest **1,536 samples per channel** on the
  canonical 48 kHz grid (a 32 ms window), displaying each voice's unmasked
  signed DAC output independently of mute or solo.
- **Mute / Solo:** toggle **Mute** or **Solo** on Channels A–D, or click
  **Reset mute / solo** (via `Probe::set_lynx_audio_mix` with `LynxAudioMix`).
  Any active solo overrides mutes. Mute and solo affect
  host playback only — they never modify Mikey registers, guest timing or
  canonical `AUD1` digests.
- Click **Disable monitor** to release the oscilloscope buffer and restore
  zero-cost `Play`.

[Audio panel types](../crates/top-host-api/src/debug/lynx_audio.rs),
[monitor](../crates/top-session/src/debug/lynx_audio.rs) and
[UI panel](../crates/top-ui/src/debugger/tools/lynx_audio.rs).

## Saves, memory tools, CDL, profiler and disassembly export

### Inspecting cartridge banks, NVRAM and EEPROM without side effects

Atari Lynx cartridges stream through a shift register (`74HC164`) and 11-bit
ripple counter (`74HC4040`) clocked by `RCART0`/`RCART1` (`$FCB2`–`$FCB3`), and
Microwire `93C46`/`93C56`/`93C66`/`93C76`/`93C86` EEPROMs share `AUDIN` and the
ripple counter's `A1`/`A7` lines. Reading `$FCB2`/`$FCB3` or `$FD8B` (`IODAT`)
through normal hardware cycles mutates those counters.

All TopEmu debugger peeks are strictly side-effect-free
([`crates/top-core/src/lynx/debug.rs`](../crates/top-core/src/lynx/debug.rs)):

- Select `CART_ROM`, `CART_NVRAM` or `EEPROM` in the memory viewer (or call
  `Probe::peek`) to inspect raw ROM, Bank-1 persistent RAM or Microwire EEPROM
  bytes directly without shifting `74HC164`, incrementing `74HC4040`, clocking
  EEPROM pins or decrementing the 100-poll EEPROM busy counter.
- Call `LynxSession::lynx_peek_cart_page(bank, page, offset, &mut out)` to read
  a specific bank (`0..4`: Bank 0, Bank 0A, Bank 1, Bank 1A) and page
  (`0..bank.blocks`), and `LynxSession::lynx_cart_debug()` to inspect live
  `block`, `offset`, `strobe`, `audin`, `eeprom_kind`, `eeprom_phase`,
  `eeprom_readonly`, `eeprom_output_high`, `eeprom_busy_polls`,
  `eeprom_address` and bank geometry.
- Desktop sessions keep durable saves in separate files: `lynx-<key>.e2p` for
  Microwire EEPROM and `lynx-<key>.nvram` for Bank-1 persistent RAM.

### Atomic edits, undo/redo, freezes and search

Pause, then open **Edit & freeze** or **Search**
([mutation contract](debug-mutation.md#45-the-65sc02-atari-lynx)):

- **Writable spaces (`Probe::editable_spaces()`):** physical `DRAM` (64 KiB,
  bypassing `MAPCTL`), `CART_NVRAM` (when fitted) and `EEPROM` (when fitted).
  Logical `BUS` edits are admitted only when every byte in the range decodes to
  `Dram` under live `MAPCTL`; touching any overlaid byte refuses the whole
  batch. `CART_ROM`, `BOOT_ROM`, `MIKEY_REGS` and `SUZY_REGS` are read-only
  (`DebugError::Refused`).
- **65SC02 register pokes:** `PC`, `A`, `X`, `Y`, `S` and `P` on `CPU` are
  admitted only when `lynx_debug_quiescent()` holds (canonical cut, CPU awake —
  not in `CPUSLEEP`, between instructions, and no opcode fetch effect already
  latched). Poking `PC` clears cached DRAM page-mode row state. Poking
  `MAPCTL`, Suzy or Mikey registers is refused.
- **Atomicity and undo/redo:** every batch is validated before writing (capped
  at 4,096 bytes per caller edit), no-op writes are omitted without incrementing
  `debug_epoch` or `outside_writes`, and **Undo** / **Redo** verify matching
  cut, `debug_epoch` and current values.
- **Freezes and search:** **Search** scans physical `DRAM`, `CART_NVRAM` or
  `EEPROM` and freezes results via **Freeze** (`freeze_memory_search_result`) or
  **Freeze current bytes** (`add_freeze`, up to 256 entries / 64 KiB total).
  Freezes reassert atomically at logical field boundaries (not inside a
  mid-frame stop). Debugger edits to `EEPROM` or `CART_NVRAM` never fabricate
  durable disk writes outside normal field confirmation.

### Last writer, trace, CDL and profiler

| Tool | What it captures on Atari Lynx |
| --- | --- |
| **Track last writer** | Opt-in, rewindable per-byte attribution over `DRAM`, `CART_NVRAM` and `EEPROM`. Records 65SC02 instruction PCs, Suzy DMA beats (`WriterOrigin::Dma`, source `SUZY`) and admitted debugger edits (`WriterOrigin::DebugMutation`). A `BUS` query resolves to `DRAM` only while `MAPCTL` maps that address to DRAM. |
| **Trace** | Split-safe bounded 65SC02 instruction ring (`lynx::CPU_MASK`) that carries multi-byte instructions cleanly across mid-instruction splits, with optional `A X Y S P` register snapshots (**Registers**) and symbol annotation. |
| **Profiler** | Opt-in per-function 65SC02 profiler charging exact **16 MHz master ticks** from one instruction start to the next (including `CPUSLEEP` and bus waits). Tracks `JSR`, `BRK`, hardware `IRQ` entries and `RTS`/`RTI` returns under **Functions** (self and inclusive ticks, with `~` for inferred frames) and **Hot PCs**. |
| **Code / data** | Opt-in physical coverage over `DRAM`, `BOOT_ROM` (when mounted), `CART_ROM` (when present), `CART_NVRAM` (when fitted) and `EEPROM` (when fitted), with `C` (code), `O` (operand), `R` (data/stack/vector read), `W` (data/stack write) and `M` (modified code). Writes to `$FE00`–`$FFFF` while Boot ROM is overlaid log to physical `DRAM`. Coverage persists across state loads and rewinds with a bumped epoch. |

[Memory tools implementation](../crates/top-session/src/debug/lynx_memory.rs).

### Export what ran as ca65 source

With **Code / data** logging active and no integrity claim held, call
`Probe::cdl_export_source()` (or `LynxSession::cdl_export_source()`) to export
ca65-compatible assembly source (the shared CDL panel's **Copy DASM source**
button is for the Atari 2600 only):

- **BLL `.o` executables:** uses physical `DRAM` coverage over the original
  payload range to decode executed instructions with the active Lynx I
  (`.setcpu "65SC02"`) or Lynx II (`.pc02`) profile. Emits `BLLHDR`, `PAYLOAD`
  and any `BLLTAIL` segments, forces `a:` on zero-page-range absolute operands
  so `ca65` keeps exact 3-byte encodings, emits reserved NOPs, `BRK`, modified
  code, overlapping code and data/unreached bytes as `.byte` with explanatory
  comments, prefixes imported 65SC02 symbols with `sym_` and generates `entry`,
  `sub_XXXX` and `loc_XXXX` labels.
- **Cartridges (`.lnx` / `.lyx`):** because serial cartridge reads through
  `RCART0`/`RCART1` have no fixed CPU execution address, emits the optional
  64-byte `EXEHDR` and physical ROM banks/pages (`BOOTLDR`) in file order as
  `.byte` rows annotated with `CART_ROM` read/write coverage.

Every export embeds a ready-to-use `ld65` linker configuration in `; ld65 | `
comment lines. To reassemble an exported `export.s` byte for byte:

```sh
sed -n 's/^; ld65 | //p' export.s > export.cfg
ca65 -o export.obj export.s
ld65 -C export.cfg -o export.bin export.obj
```

For the project's `mailbox.o` fixture (`testroms/lynx/mailbox.s`), the exported
`BLLHDR`/`PAYLOAD` segments also assemble directly against
[`testroms/lynx/bll.cfg`](../testroms/lynx/bll.cfg).
[ca65 exporter](../crates/top-probe/src/lynx_export.rs) and
[session export glue](../crates/top-session/src/debug/lynx_export.rs).

## Names and source

### Building `testroms/lynx` with debug info

Install the [pinned cc65 toolchain](tools/CC65-LYNX.md) and build the
project-authored `mailbox` fixture outside the repository tree
([`testroms/lynx/build.sh`](../testroms/lynx/build.sh)):

```sh
tools/build-cc65.sh
OUT_DIR=/tmp/topemu-lynx-mailbox testroms/lynx/build.sh
```

The script invokes `ca65 -g -t lynx` and `ld65 --dbgfile`, writing four files
to `$OUT_DIR`:

- `mailbox.lnx` and `mailbox.lnx.dbg` (cartridge entry `$0200`)
- `mailbox.o` and `mailbox.o.dbg` (BLL direct-load entry `$0400`)

Debug info stays strictly in the `.dbg` sidecars without changing a single byte
of `mailbox.lnx` or `mailbox.o`. Both variants write `54 4F 50 01 42` (`TOP`,
version `1`, result `$42`) to RAM `$0080`–`$0084` and loop at `@park`.

### Supported symbol formats

Load sidecars onto `LynxSession` via the importer methods below (symbols are
host-only metadata — loading them never arms `LynxSharedObserver` or alters
`Play`):

| Toolchain / format | `LynxSession` / `Symbols` method | Gives |
| --- | --- | --- |
| `cc65` / `ca65` / `ld65 --dbgfile` (v2) | `add_cc65_dbg(file, text)` | 16-bit 65SC02 symbols (labels before equates, `scope::name`, `parent:@local`, C `csym` aliases) and C/assembly source line spans. C lines (`type=1`) take precedence over generated assembly (`type=0`); `EXEHDR`/`BLLHDR`/`DIRECTORY` and uninitialized `rw` segments without `ooffs` skip source spans. |
| `lyxass` / BLL `.equ` and `.sym` | `add_lyxass_symbols(file, text)` | 16-bit symbols from `name equ $addr`, `name = $addr`, `$addr name`, `name: $addr` and `0400 name`. Values above `$FFFF` are skipped with a warning. |
| `newcc65` (`link65`/`ra65`) & `ld65 -m` `.map` | `add_newcc65_map(file, text)` | Validates segment tables and imports exported/global symbols in `$0000`–`$FFFF`. |

Call `LynxSession::load_symbol_sources(read)` to cache source text for the
**Source** excerpt and **Interleave disassembly**. Replacing symbols with
`set_symbols` drops any previously bound `SourceLine` breakpoints.

### End-to-end `mailbox.o` source workflow

1. Build `mailbox.o` and `mailbox.o.dbg` with `testroms/lynx/build.sh` as above.
2. Boot `mailbox.o` on `LynxSession` (no integrity claim; `HACK-0029` enabled),
   call `add_cc65_dbg("mailbox.o.dbg", text)` and `load_symbol_sources(...)`
   resolving `mailbox.s` from `testroms/lynx/`.
3. Set a source-line breakpoint with `RuleSelector::SourceLine { file: "mailbox.s", line: 51, .. }`
   (or break at `entry` with `break_at_label("entry")`, or set a write rule at
   `mailbox` with `LynxCpuRule::write_at(0x0080).with_condition("val == $54")`).
4. Step line-by-line with **Step source** (`StepUnit::Source`), inspect
   `source_view` with **Interleave disassembly**, and evaluate symbol-aware
   expressions such as `peek8(dram, mailbox+4) == $42` or `pc == lynx:entry`.

[cc65 importer](../crates/top-probe/src/symbols/cc65.rs),
[lyxass importer](../crates/top-probe/src/symbols/lyxass.rs),
[newcc65 importer](../crates/top-probe/src/symbols/newcc65.rs) and
[symbol tests](../crates/top-session/tests/lynx_symbols_debug.rs).

## Find guest faults

Open **Guest faults** (`Panel::Faults`, or call
`LynxSession::open_lynx_guest_diagnostics()` / `Probe::set_lynx_faults(true)`,
inspecting retained findings with `lynx_faults_view()`),
select **Start detectors**, then run or step through your code. All eight
detectors are passive observers — they never alter emulation and only publish
findings from retained passes. Each rule reports once per capture; choose
**Report again** (`clear_lynx_faults`) to re-arm all latches, or
**Stop detectors** to discard findings and restore zero-cost `Play`.

To catch uninitialised DRAM reads (`lynx-uninitialised-ram`), arm the detectors
at a fresh power-on cut before the first instruction runs (`ram_armed` is
`true`). A state load, rewind or history gap disarms RAM tracking until the
next power cycle; a DRAM edit before arming prevents late arming, while a DRAM
edit while armed marks the touched bytes as initialised.

| Rule ID | Title | Reports |
| --- | --- | --- |
| `lynx-sleep-deadlock` | CPU asleep with no wake source | `CPUSLEEP` remains active after Phase 7 while Mikey's timer/UART IRQ enable mask is zero and both Suzy busy bits (`SPRSYS.7` and `SPRSYS.0`) are clear. Declined `CPUSLEEP` writes do not trigger. |
| `lynx-draw-buffer-overrun` | Suzy write outside its draw buffer | A Suzy video or collision pixel store lands outside the linear 8,160-byte interval `[base, base + 8160)` for live `VIDBAS` or `COLLBAS` (including wrapping past `$FFFF`). SCB collision/EVERON depository stores are excluded. |
| `lynx-eeprom-protocol` | EEPROM protocol violation | On real Microwire pins: `CS` falls mid-command or mid-write, a `WRITE` or `ERASE` completes while `EWDS`-protected, or a `DI`-high start bit arrives on rising `CLK` while `CS` is high and the device is busy. Leading zeroes, early `READ` stop, Ready/Busy polls and unsupported `WRAL`/`ERAL` no-ops do not trigger. |
| `lynx-stack-wrap` | Page-one stack wrapped | A 65SC02 `StackPush` at `$0100` wraps `S` from `$00` to `$FF`, or a `StackPull` at `$0100` wraps `S` from `$FF` to `$00`. Ordinary page-1 loads/stores, `TXS` and reset dummy cycles do not trigger. |
| `lynx-math-result-busy` | Suzy math result read while busy | A consumed CPU read of `$FC52`–`$FC55`, `$FC60`–`$FC63` or `$FC6C`–`$FC6F` (while mapped to Suzy) executes while `SPRSYS.7` (math busy) is set. |
| `lynx-scb-chain` | Long or looping Suzy SCB chain | Within one `SPRGO.0` launch, Suzy revisits an SCB address or begins a 1,025th descriptor (including skipped SCBs). Completion, cancellation or a new `SPRGO` clears the visited set. |
| `lynx-uninitialised-ram` | DRAM read before initialisation | A consumed CPU, Suzy or LCD DMA read (or CPU opcode fetch) of physical DRAM before its first write after power-on. BLL direct-load payload bytes and CPU/Suzy/host writes count as initialised; discarded CPU reads, Boot ROM reads and refresh-only cycles do not. |
| `lynx-uart-overrun` | ComLynx receive overrun | `SERCTL.3` transitions from clear to set on a hardware or software UART baud clock, meaning the RX pipeline lost a byte. |

### Copy prompt evidence format

Click **Copy prompt** beside any finding to copy a self-contained English
diagnostic prompt built by [`top_host_api::guest::prompt`](../crates/top-host-api/src/guest.rs):

- Notice title and `Rule: <lynx-*>` identifier
- `Address: $<XXXX>` and `Master tick: <tick>`
- Optional `ROM SHA-1:` (when supplied by the host)
- Optional `Last CPU instruction:` (address and resolved symbol, when available)
- The rule's observed evidence and concrete fix guidance

[Guest fault detector](../crates/top-session/src/debug/lynx_guest.rs) and
[panel](../crates/top-ui/src/debugger/tools/guest_faults.rs).

## Integrity effects

- **Opening the debugger** (`open_debugger_leaving_claim`,
  `open_lynx_scb_inspector`, `open_lynx_mikey_panels`,
  `open_lynx_audio_panel`, `open_lynx_event_viewer`,
  `open_lynx_guest_diagnostics`, `open_lynx_buffer_viewer_leaving_claim`)
  leaves any active integrity claim (`Hardcore`, `Ranked`, `Verify`) and
  invalidates the cold-boot timeline.
- **Under a claim**, `CoreSession::probe()` returns `None` and every debug
  query, collector, edit, freeze, buffer snapshot and CDL export returns
  `DebugError::Refused`. BLL `.o` direct-load media (`HACK-0029`) cannot be
  launched under any claim.
- **Informed presentation:** enabling buffer flip tracking or opening the
  buffer viewer marks `EnhancementClass::InformedPresentation`.
- **Edits and freezes:** any changing memory edit, register poke or freeze
  reassertion increments `debug_epoch` and `outside_writes`, drops run-ahead
  prediction, cancels armed steps (for interactive edits/pokes), invalidates
  resume keys and ends movie recording.
- **Observation is passive and never serialized:** SCB inspection, buffer
  views, Mikey panels, the event viewer, the audio monitor and playback
  mute/solo, guest fault detectors, trace, CDL, profiler, last writer, symbols
  and edit transcripts are host-side metadata. They never change machine state
  or canonical `VID2`/`AUD1` digests and never enter savestates or
  `schemas/*.lock`.
- **Detaching** (`detach_debugger`) clears the observer, rules, steps,
  collectors and active memory search while preserving any incomplete frame's
  cut and video/audio prefix.
