# Hacks are debt with an owner

We are not purists. A **hack** is a shortcut or workaround we use when we **do
not yet understand a hardware mechanism** — for example, a per-game or
per-instruction workaround that supplies the answer a title expects without
modeling how the chip produces it — or when a workaround is **strictly vital to
make something playable** while the real mechanism remains unresolved. A hack is
a signal that our model of the hardware has a hole, so each one is tracked as
technical debt until it disappears.

## What is not a hack

Our own **HLE BIOS and HLE boot-ROM implementations** (such as `ngp.hle_bios`
on Neo Geo Pocket or optional Atari Lynx HLE boot in `#446`) are **not hacks**
and do **not** receive `HACK-NNNN` / `HackId` entries in
`docs/hacks/REGISTRY.toml`. They are explicit alternatives offered when a user
does not have an original BIOS or boot-ROM dump.

Under [ADR-0005](../adr/0005-presentation-enhancement-integrity.md), an HLE
BIOS or boot-ROM alternative is a boot-time **Machine-altering** option:

- off by default whenever a verified original firmware image is present;
- bound into machine, savestate, movie, and netplay compatibility identity;
- listed visibly in the UI, logs, and `IntegrityReport`; and
- refused under `Hardcore`, `Ranked`, and `Verify` integrity claims.

### Optional enhancements

An **optional enhancement** deliberately makes the machine differ from the
hardware because the user asked for it: a faster coprocessor clock, waived
wait states, a skipped idle loop. There is no hole in the model behind it and
no measurement that would retire it, so it is **not debt** and has no open
`tech-debt:hack` issue. Only a decision to drop the option removes it.

An enhancement that already has a `HACK-NNNN` id keeps it, with its `HackId`
gate, settings key and ledger file, because states, replays and saved settings
name that id. Its registry row carries `status = "enhancement"` instead of
`active`, and its `issue` is the closed record of the decision. New
enhancements do not need a `HACK-NNNN` id at all.

Under ADR-0005 an enhancement is a **Machine-altering** option:

- off by default (`default = false` in the registry);
- declared `EnhancementClass::MachineAltering` in the option schema, so the
  frontends show it as altering the machine and integrity modes lock it;
- bound into machine, savestate, movie and netplay identity;
- listed in the UI, logs and `IntegrityReport` while it is on; and
- refused under `Hardcore`, `Ranked` and `Verify` integrity claims, and by an
  execution mode whose result is a hardware-timing claim (the Mega Drive
  family's global Exact). A debugging profile may admit it if it reports it.

An option that fails one of these points is a hack, or a bug.

## Rules

1. **Registered.** Every hack has an id (`HACK-0001`) and a ledger file
   `docs/hacks/HACK-0001-<slug>.md`, and in code it is gated by a `HackId`
   enum value. No unregistered special cases (no `if crc == …` scattered in a
   chip).
2. **Visible.** The runtime logs when a hack fires; the UI shows the hacks
   active for the running game; the MCP tools report them; netplay and movies
   record them.
3. **Scoped.** Prefer a hack that models a plausible hardware mechanism
   (wrong but general) over a per-title patch. When it must be per-title, key it
   by content hash, not file name.
4. **Disable-able.** Every hack can be turned off, so we can always reproduce
   the failure it hides.
5. **Paired with an issue.** Each hack has a `tech-debt:hack` issue that
   describes the symptom, the hypothesis, what evidence would settle it, and
   which test ROM or measurement would replace it.

## Ledger entry template

```markdown
# HACK-NNNN — <short name>

- Status: active | replaced-by-model | removed
- Affects: <titles / homebrew, with content hashes>
- Component: <chip/area>
- Symptom without the hack:
- What the hack does:
- Hypothesis about the real hardware behaviour:
- Evidence that would settle it: (test ROM idea, measurement, document)
- References: (other emulators that do the same thing, forum threads)
- Issue: #<n>
```

Each registry entry declares a boolean `default`. Enable hypotheses needed
to finish a field by default. Strict mode disables all hypotheses and
reports the IDs required at the first affected dot before advancing it.

## VDP reference 364 hypothesis boundary

[HACK-0011](../hacks/HACK-0011-md-vdp-debug-unresolved-bits.md) registers
the normal-play omission of unresolved debug-register-0 bits, with
raw state retained and strict stops. Its activation records the omission; hardware effects remain unresolved. The plane-size aliases adopted by
the reference 364 spec amendment are instead cited `single-source` behaviour, which
`CLEAN-ROOM.md` permits with tagged tests; no plane-size hypothesis is needed
for that documented Mode-5 / 64 KiB subset.

## MegaSD MD+ interim model (replaced)

[HACK-0020](../hacks/HACK-0020-megasd-command-model.md) once supplied invented
MegaSD MD+ latency, reset, error, fade and mixing policies. The cited contract
in `crates/top-cart/src/megasd.rs` replaced them, and the profile no longer has
a gate. Its emulator-backed points still need hardware confirmation (U-0531,
U-0532).

## Optional SVP enhancement

[HACK-0021](../hacks/HACK-0021-svp-clock-multiplier.md) is the Play-only
optional enhancement **SVP clock multiplier** (`status = "enhancement"`, not
debt): 1× (hardware, default/off), 1.5×, 2×, 3× and 4×.
It deliberately accelerates only SSP1601 clocks. ROM/DRAM wait states are
counted in SSP clocks and therefore scale with the multiplier: a 5-clock ROM
fetch takes approximately 9 MD master ticks at 4× instead of 35. The MD master
timeline and arbitration against MD reservations are unchanged. Strict hardware
mode forces 1×; Global Exact and integrity mode refuse an accelerated machine. Every
non-default value is bound to the machine and File identities. It is an
intentional enhancement with no hardware hypothesis to settle, so it keeps its
id and gate without an open issue; baseline SVP timing is tracked by
[U-0194](../unknowns/U-0194-md-svp-clock-shared-access.md).

## XBAND disconnected modem

[HACK-0022](../hacks/HACK-0022-xband-offline-modem.md) provides the two settled
Rockwell data-pump status bits (index `$1E` D3 high, index `$0B` D7 low)
exercised by Mega Drive (`$3BC1BD` / `$3BC197`) and SNES (`$FB:C1BC` /
`$FB:C196`) XBAND offline boot and dialing checks via `top_cart::xband_asic`.
A composed cartridge binds the policy into its machine and `File` state
identities and can disable it per launch.

## Neo Geo CD copy-protection preset

[HACK-0026](../hacks/HACK-0026-ngcd-protection-bypass.md) registers the
copy-protection compatibility paths for disc recognition, the data-track
position index and the CDZ boot record. The registry default is off (Protection
On). The ordinary-play preset turns it on by owner decision (ADR-0016 D5), and
the user can select Protection On per launch. Protection Off is reported as
Machine-altering, is bound to state and replay identity, and is refused for
`Hardcore`, `Ranked` and `Verify` even when no substitution fires.

## Optional 32X cartridge ROM enhancement

[HACK-0027](../hacks/HACK-0027-x32-fast-cartridge-rom.md) is the optional
enhancement **Fast cartridge ROM access (homebrew)** for cartridge 32X Play
(`status = "enhancement"`, not debt). It is per game and off by default.
Global Exact and integrity-mode entry refuse the enhanced machine. The active
option is visible in the status bar and bound to state and replay identity.
It makes the emulated cartridge faster, not the emulator: the SH-2s run more
code per field, so the host cost per field rises.

## Metal Slug X serial protection work-RAM shortcut

[HACK-0028](../hacks/HACK-0028-neogeo-mslugx-serial-workram.md) registers
the emulator shortcut shared by MAME, Geolith and `FBNeo` for Metal Slug X
protection command `$0FFF`: reading the 16-bit index word `s` from 68000 work
RAM at `$10F00A` to index the P ROM bit stream at `$0DEDD2` (S-NG-PROT
quirk 47, [U-2436](../unknowns/U-2436-neogeo-mslugx-serial-mechanism.md)).
It is enabled by default for Metal Slug X cartridges, disable-able via
`MslugxWorkRamHack::Disabled`, reported in the protection device state and
debugger model when it fires, and bound to machine and File identity.

## Atari Lynx BLL `.o` direct load

[HACK-0029](../hacks/HACK-0029-lynx-bll-direct-load.md) registers direct
DRAM loading of Atari Lynx BLL `.o` (`BS93`) homebrew executables without a
stock 512-byte boot ROM (`ADR-0027` §9.2,
[U-2258](../unknowns/U-2258-lynx-bll-direct-load-handoff-and-epyx-headerless.md)).
It strictly validates header magic, payload length and `$0000..$FC00` bounds
before mutating memory or registers, is enabled by default for BLL media,
disable-able via `LynxConfig::bll_direct_load = false`, bound into launch and
`File` savestate identity, and unconditionally refused under `Hardcore`,
`Ranked` and `Verify` integrity claims.

## Optional Jaguar idle-loop skip

[HACK-0030](../hacks/HACK-0030-jag-idle-loop-skip.md) is the optional
enhancement **Idle-loop skip** for the Jaguar (`status = "enhancement"`, not
debt). It suppresses the branch fetches of a 68000 self-branch in console ROM,
which changes bus contention. It is off by default, declared machine-altering
in the option schema, bound to state, replay and peer identity, and refused
for all integrity claims.

## Mega Drive time label on SH7604 requests

The default `top-sh7604` constructor marks bus requests with `Time::md`.
The Saturn keeps this default for saved requests. Its count is the
processor's own time (ADR-0056 §2). The adapter in
`crates/top-machine-saturn/src/processor.rs` reads the bare count and drops the
label, and the test `time_labels` keeps it out of every other Saturn module.
This is debt in a type, not in behaviour. There is nothing to switch off, so it
has no `HackId` and no ledger file. Issue #3684 removes it.

That test lets `sound.rs` use `CycleReq` and name the Saturn domain once,
because the 68000 marks its requests with the domain of its own clock, which is
the one of the Saturn. The other rules of the test hold there too.

## NMI of the SH7604 as a level

`top-sh7604` takes NMI as a plain level. ADR-0004 §2.3 asks for a received edge
with an identity. The Saturn drives NMI, so its board keeps the guarantee
instead: the line is saved in `BoardScalars`, and only `drive_nmi` in
`crates/top-machine-saturn/src/processor.rs` moves it, which shows the processor
each edge before it runs on (note in ADR-0056 §2). An edge can be neither lost
nor taken twice. There is nothing to switch off, so it has no `HackId` and no
ledger file. Issue #3684 removes it together with the label above.

## SCC68070 instructions that run longer than printed

The SCC68070 profile of `top-m68000` keeps the bus cycles of the MC68000, which
fetches one more word after a change of flow than the SCC68070's manual counts.
`RTS` and `JMP (An)` therefore take one clock more than their printed total.
`crates/top-m68000/scc68070.long.txt` lists them with both times, and the
generator refuses a path that is not in it or that no longer needs it. This is a
gap in the model for every program, not a workaround for one, and there is
nothing to switch off, so it has no `HackId` and no ledger file. A measured order
of the bus cycles removes it ([U-4601](../unknowns/U-4601-cdi-scc68070-bus-cycle-placement.md)).
