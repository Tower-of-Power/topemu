<!-- SPDX-License-Identifier: MPL-2.0 -->
# PC Engine headless oracle (Mesen2)

M-PCE uses the pinned Mesen2 build through `mesen-for-ai` for differential
research (epic #854, qualification #467). The observations below have high
confidence for this build, profile and stimulus. They establish emulator
behavior. Hardware timing and board-specific claims need their own evidence.

## Clean-room boundary

Stage 1 research inspected the Mesen2 and wrapper sources listed below and
ran project-authored fixtures. Stage 2 implementers use TopEmu's specifications
and the recorded traces. The assembly and collector are TopEmu-authored.
Only hashes and selected instruction, register and bus records are tracked.
The HuCard runs used no external firmware. The CUE checks used firmware
identified by hash. Keep images and raw captures in external scratch.
See [CLEAN-ROOM.md](../process/CLEAN-ROOM.md).

## Pin

| Item | Value |
|---|---|
| Wrapper | [`3856ee25a00e7afb98b70514f73dd87ccc32a603`](https://github.com/paulomanrique/mesen-for-ai/tree/3856ee25a00e7afb98b70514f73dd87ccc32a603) |
| Mesen2 / MesenCE | [`20ba206cef5ba207c21203176d02cb9f43dda9fb`](https://github.com/SourMesen/Mesen2/tree/20ba206cef5ba207c21203176d02cb9f43dda9fb), Linux x86-64 Release, 2.2.1, framework-dependent .NET 8.0.33 |
| Executable SHA-256 | `f6ad16a68c5a306a01791a341d70662d956960e9d9cb215651b2d030629fa0c2` |
| `Mesen.dll` SHA-256 | `036f6e56e44d20271329988008fe56491895aaffc187eeb9f0862241fb986f8b` |
| `MesenCore.so` SHA-256 | `0eecec73d3ab0700bd931dbe5cbde1a32e7546652dec87d74c3722a22a50a233` |
| Local patches | Both wrapper patches pass reverse-apply checks against the Mesen worktree. `mesence-lua-input-subport.patch` SHA-256 `0eebefe90fe651eea57055e19e48b1eaceb4bdc62f908d059c83ebbe0636321c`. `mesence-pce-read6-zero-length.patch` SHA-256 `9e5f52ddd9897b97a8c9f863dfededad1697137e8bd67bec18378bbae93822f7`. |
| Effective CPU profile | `PcEngine.RamPowerOnState=1` (zero), `EnableRandomPowerOnState=false`, `ConsoleType=Auto`, stock 21,477,270 Hz master clock, single VDC for these HuCards. Auto presents the TurboGrafx region for CPU I/O. |
| Effective I/O profile | One two-button controller, no TurboTap or scripted input. `EnableCdRomForHuCardGames=false`, `DisableCdRomSaveRamForHuCardGames=false` (BRAM support present), `CdRomType=Arcade` (effective on CUE media). |
| Runner | Fresh home per capture. Script I/O/OS and network permissions enabled by the wrapper, 60-second Lua timeout. The recorder uses file I/O only. Maximum-speed runner. Video output is outside the qualified profile. |

Requalification after a pin change should record executable and patch
identities, settings, fixture hashes, boundary and changed observations.
The original build invocation is unavailable. See the same build's
[SNES pin notes](SNES-MESEN-ORACLE.md#pin).

## Reproduce the HuCard goldens

Set `WRAPPER` to the wrapper checkout, `MESEN_BIN` to the pinned executable,
`CC65_BIN` to the directory containing the pinned `ca65` and `ld65` from
[the fixture README](../../testroms/pce/README.md), and `SCRATCH` to a new
absolute disposable directory outside both checkouts. Run from the TopEmu
root with Xvfb installed. For a tool prefix provisioned by
`tools/build-cc65.sh`, `make -C testroms/pce oracle` also assembles these
three HuCards.

```sh
set -eu
mkdir -p "$SCRATCH"
export MESEN_BIN TMPDIR="$SCRATCH"
unset MESEN_PCECD_FIRMWARE MESEN_PCE_TURBOTAP

for fixture in mailbox cpu-oracle irq-oracle; do
    "$CC65_BIN/ca65" -t pce --cpu huc6280 -g \
        -o "$SCRATCH/$fixture.o" "testroms/pce/$fixture.s"
    "$CC65_BIN/ld65" -C testroms/pce/hucard.cfg \
        -o "$SCRATCH/$fixture.pce" "$SCRATCH/$fixture.o"
    for pass in 1 2; do
        MESEN_MCP_SESSION_ROOT="$SCRATCH/$fixture-$pass" \
        MESEN_TESTRUNNER_TIMEOUT=30 PCE_TRACE="$SCRATCH/$fixture-$pass.trace" \
            timeout 90 "$WRAPPER/scripts/run_headless.sh" \
            "$SCRATCH/$fixture.pce" "$PWD/testroms/pce/oracle.lua"
        cmp "testroms/pce/goldens/$fixture.trace" "$SCRATCH/$fixture-$pass.trace"
    done
done
(cd testroms/pce/goldens && sha256sum -c SHA256SUMS)
```

The runner invokes Mesen's testrunner under Xvfb. A script can first see
the fixture after a frame has elapsed. The recorder arms at the reset
vector's target with CPU cycle zero. If its first exec callback misses that
boundary, it requests a HuCard reset. This build reloads the HuCard on reset.
The recorder stops on the write that publishes the mailbox, with a bound of
4,096 recorded instructions. An incomplete stream has no `END` line.

The [trace format](../specs/ORACLE-TRACE-FORMAT.md#pc-engine-instruction-and-event-records-pce-oracle-v1)
defines the fields. The probe records all executed instructions. Reads are
selected in logical `$0000–$21FF` and writes in `$0000–$22FF`, filtering
the first page to MPR0=$FF. An additional write watch at `$2300` samples IRQ
requests during the short transfer. The long transfer goes to `$2301` and
the CPU rows bracket it. The IRQ event is a delivery marker. Timestamped
callback samples give bounds on assertion timing. See the
[goldens and SHA-256 manifest](../../testroms/pce/goldens/).

| Fixture | HuCard SHA-1 | Complete capture |
|---|---|---|
| TOOL0 mailbox | `1f8ae9e8e2d0c7e182aa5bedd3cefba34f8f598f` | `54 4F 50 01 42` at master 1152, CPU 96 |
| CPU | `0e7dc2b8d904532e69e4715022ce11d8d549c03f` | `54 4F 50 01 44` at master 2550, CPU 787 |
| IRQ | `0b887dac9198143f0800efc5cb5ee0787725b7dc` | `54 4F 50 01 45` at master 595623, CPU 51006 |

## Evidence for HuC6280 implementation

Each capture matched byte for byte in two independent testrunner sessions
with fresh homes.

| Observation | Evidence in the committed traces |
|---|---|
| Addressing, stack and control flow | The CPU fixture covers zero page and its wrap when loading a pointer at `$FF`, indexed page crossing, read/modify/write, bit operations and branches, pushes/pulls, register clears/swaps, JSR, BSR, RTS and BRK/RTI. For example, the indirect indexed load consumes seven CPU counts and the absolute indexed load consumes five, both returning `$81`. |
| T mode and decimal | ORA, AND, EOR and ADC with T update `$2060` at X=$60 and preserve A=$55. The binary logical operations take five CPU counts, decimal T-ADC takes six. Decimal `$49+$51` yields A=$00/P=$4F and subtracting one yields A=$99/P=$CC. SET followed by LDA or SBC is consumed without a write through X. |
| MMU | TAM mask `$54` installs `$37` in MPR2/4/6. TMA masks `$04/$0C/$00/$80` return `$37/$B7/$B7/$00`. The two nonzero selected MPR values for `$0C` are `$37/$91`. P is preserved. |
| CPU speed | CSL at low speed, CSH from low speed, CSH at high speed, and CSL from high speed take 36, 27, 9 and 18 master ticks respectively. Each advances the CPU count by three. |
| VDC, VCE and PSG | At high speed, absolute RAM and PSG accesses take 15 master ticks, and the same absolute forms to VDC or VCE take 18. The Mesen CPU counter records five for all these loads and six for the VDC/VCE stores. ST0/ST1/ST2 take 15 master ticks each, with strobe writes at offsets `$0000/$0002/$0003`. At low speed the VCE load takes 72 master ticks. |
| Block modes | TII, TDD, TIN, TIA and TAI each take 41 CPU counts for four ordinary bytes. Their destination writes expose the increment, decrement, fixed and alternating patterns. TIA with four VCE writes takes 45 CPU counts. TII from the PSG window copies the latched byte `$A5` twice, a known Mesen model divergence from the alternate block-read behavior recorded by #472. |
| Timer and IRQ priority | The 256-byte TIN starts at master 186. Its first write observing timer request bit 2 is at 3261. Delivery follows the transfer at master 4869, with saved return PC `$E021`. In the second case the guest reads pending bits `$06`. After CLI and its following NOP, timer vectors first at 595152. Timer acknowledge leaves IRQ1 pending. RTI leads to IRQ1 delivery at 595248, and the VDC status read returns `$20` and clears it. |

The CPU fixture is a representative set of instruction families. Exhaustive
opcode/addressing coverage, zero-length transfers, external IRQ2 arbitration,
exact request assertion cycles, same-cycle acknowledgement races and VRAM
contention remain outside these goldens. The checked cases agree with the
corresponding Mesen-side behavior in the concurrent #472 specification,
including the model-specific block read.

## CD qualification and limits

The normal synthetic CUE used the TOOL0 `cd-boot.bin` padded to 32 cooked
2048-byte sectors, with a single `MODE1/2048` track at `INDEX 01 00:00:00`.
The padded track SHA-1 was `3fad71a19453ba2daf3e991f8ab498c162d4c6b4`.
This tests the loader and firmware execution. The authored track lacks
the initial loader required to boot the guest mailbox through stock firmware.

| Firmware | Size | SHA-1 | Capture role |
|---|---:|---|---|
| Japan Super CD-ROM System v3.0 | 262,144 | `79f5ff55dd10187c7fd7b8daab0b3ffbd1f56a2c` | Normal CUE, supplied with `MESEN_PCECD_FIRMWARE` |
| Japan Games Express blue | 32,768 | `014881a959e045e00f4db8f52955200865d40280` | Synthetic ISO descriptor probe, supplied as `gecard.pce` in the isolated MesenCE firmware directory |

- **Cold CUE.** The System Card executed for three observed end-frame
  callbacks at master clocks 349440, 708435 and 1067430. Lua exposed 64 KiB
  CD RAM, 192 KiB card RAM and 2 MiB Arcade RAM in the default Arcade
  profile. This establishes access to those domains.
- **CD reset.** Requesting `emu.reset()` at the first normal CUE end-frame
  closed the runner with exit status 255 before the second callback, matching
  the failure reported by the wrapper. Start a fresh session per CD capture
  and advance with `reset=false`.
- **READ(6).** The pinned patch widens the remaining-sector count and
  interprets a zero length byte as 256 sectors. The stock base revision
  returns success without a transfer for that byte. The wrapper documents a
  previous end-to-end command validation. This qualification verified the
  source change and artifact identities. The previous validation supplies
  the 256-sector transfer evidence.
- **Games Express detection.** The stock loader selects Games Express
  firmware from an eight-byte ISO primary volume descriptor prefix at
  LBA 16 when the first track is data. The same padded track with only
  those bytes added (SHA-1 `37b59a08181b10b936dec907e28f7faaad5518bc`)
  exited 255 with System Card 3 alone and reached three frame callbacks
  with the Games Express card present. The generic ISO prefix is enough
  to take the shortcut on this synthetic track. Treat auto-selection as
  a compatibility policy with possible false positives.

## Coverage by board and observable

| Scope | Oracle boundary | Secondary reference or evidence |
|---|---|---|
| PC Engine and TurboGrafx-16 HuCard | Qualified for the base HuC6280 and single-VDC bus windows in Auto mode. Console-specific I/O straps and cold state are outside the goldens. | Mednafen `pce` and Geargrafx for CPU/bus comparison. Use board measurements for reset state and region/CD straps. |
| CoreGrafx / II, Shuttle, GT / TurboExpress, LT, other base-board revisions | No separate model for these boards in this Mesen pin. | Hardware board and register measurements for revision behavior, portable I/O and adapter dependencies. |
| HuCard mappers and peripherals | The flat 8 KiB fixtures exercise no expansion RAM, bank-select mapper, backup cartridge or scripted controller timing. | Mednafen `pce` for SF2 and card RAM comparisons, Geargrafx for peripherals, board measurements for decode and controller timing. |
| SuperGrafx | Mesen can select a second VDC and VPC with a `.sgx` image or explicit mode. Priority, dual-VDC contention and the extra RAM were outside this qualification. | Geargrafx and ares for VPC and dual-VDC comparisons, hardware for contention and pixel timing. |
| Original CD-ROM² / TurboGrafx-CD, Super CD-ROM² and Duo variants | The loader uses a common System Card 3 file and abstract CD memory profiles. The qualified CUE run does not resolve actual firmware provenance, installed add-on, transport timing or separate Duo board wiring. | Mednafen `pce` and Geargrafx for SCSI/CDDA/ADPCM behavior, original units and firmware hashes for revision-specific contracts. |
| Arcade Card Pro and Duo | The default CUE profile exposes a common 2 MiB expansion. No proof of the distinct provider, slot/ROM contention, or Pro and Duo boot paths. | Mednafen `pce` and Geargrafx for Arcade register behavior, card teardowns and hardware for board ownership and boot behavior. |
| Games Express blue / green | The descriptor shortcut and the blue firmware selection were exercised. Green-card and manual slot-selection behavior are unqualified. | Mednafen `pce` for explicit firmware handling and physical cards for boot compatibility. |
| LaserActive PAC-N1/N10 / LD-ROM² | Mesen has no LaserActive PAC or LaserDisc device. Its CD model supplies no LaserDisc command or A/V timing evidence. | Geargrafx LaserActive code as secondary research evidence, PAC and player captures for commands, latency and A/V. |
| Per-cycle CPU bus, IRQ pin edges, VDC/VCE and PSG | The direct Lua profile observes CPU boundaries, selected register writes and delivery. It collapses dummy/data callback kinds and does not expose a full ordered bus including internal idles or the exact request assertion edge. Register writes do not establish pixel/audio correctness. | Use CPU and device specs with hardware timing evidence for missing phases. Use Geargrafx or ares for investigation and hardware captures for final pixel/audio timing comparisons. |

MCP `watch.create` can observe `pceMemory` and `console.state` can sample
state. Use the direct Lua recorder for these goldens. The wrapper trace
endpoints track bounds and have no instruction stream. Use unqualified
exports as investigation aids only. An instruction trace or a delivery
callback alone cannot gate cycle-level or pin-edge equivalence.

## References

Paths refer to the pins above unless stated otherwise.

- Wrapper `README.md:118–152` (media, CD reset and READ(6) validation),
  `scripts/run_headless.sh:27–109` (profiles), `bridge.lua:257–282`
  (domains), `:427` (state), `:503` (stepping), `:521` (watches) and
  `:819` (trace endpoints).
- Mesen2 `UI/Utilities/TestRunner.cs:21–59`,
  `UI/Config/PcEngineConfig.cs:27–36`, `Core/PCE/PceCpu.cpp:60–113`,
  `:429–490` and `Core/PCE/PceConstants.h:7`.
- Callback and access phases: `Core/Debugger/LuaApi.cpp:405–435`,
  `Core/Debugger/ScriptManager.h:41–68`,
  `Core/PCE/PceMemoryManager.h:102–141`,
  `Core/PCE/PceMemoryManager.cpp:207–315` and `Core/PCE/PceTimer.cpp:15–57`.
- CD and board resolution: `Core/PCE/PceConsole.cpp:35–164`,
  `Core/Shared/FirmwareHelper.h:330–366`, and the patched
  `Core/PCE/CdRom/PceScsiBus.cpp:234–263` and `Core/PCE/PceTypes.h:408`.
- Secondary research pins: [Mednafen pce](https://github.com/libretro/beetle-pce-libretro/tree/974fe085a9842be2069afc95beaf469a90e9ae44/mednafen/pce),
  [Geargrafx](https://github.com/drhelius/Geargrafx/tree/9e871983493275a77c56829a33d432d940e18f39/src),
  [ares](https://github.com/ares-emulator/ares/tree/99a40a48677075c4b6b120ef69c656fe48fbed98/ares/pce).
  See Mednafen `pce.cpp:381–413,447` for Games Express detection and firmware,
  Geargrafx `src/laseractive.cpp` for LaserActive, and ares `ares/pce/vdp`
  for the two-VDC path.
