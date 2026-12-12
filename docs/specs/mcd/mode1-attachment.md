<!-- SPDX-License-Identifier: MPL-2.0 -->
# Spec — Mega CD Mode 1 attachment and playable milestone

- System / chip: `mcd` / `MdCd` cartridge-boot composition
- Status: draft (R0; H1/H2 acceptance pending)

Run the cartridge's own Main/Sub programs through the existing Mega CD hardware.
MSU-MD is guest software, not a new command-interception device. This document
adds production attachment/launch requirements to mcd-composition.
The host media contract is [disc-content](disc-content.md). All launch/profile
rules are project policy; hardware claims and their confidence are listed here.
R0 inspected only our source and public documentation, never emulator reference
source or firmware bytes.

## Attachment and firmware

| Contract | Evidence / confidence |
|---|---|
| Cartridge boot (Mode 1) puts the Main CD boot-ROM aperture at `$400000–$41FFFF`, PRG window at `$420000`, Word RAM at `$600000`; gate I/O stays `$A12000`. Main reset vectors still come from the cartridge/normal MD boot path. | [Gate array §§1–3](gate-array.md#1-clock-and-cpu-address-spaces), Sega Hardware Manual pp.5–8, 55–58: `official`; cartridge startup explained in [Mode 1 guide](https://plutiedev.com/subcpu-in-mode1): `single-source`. |
| Software can inspect the BIOS header at `$400100` for the four-byte `SEGA` signature. Return the user's actual mapped bytes; never inject a signature. | Mode 1 guide, “Check if a Mega CD is present”: `single-source`, programmer documentation. |
| Version-register `$A10001` bit 5 is active low for Mega CD attachment (0 attached, 1 absent). Preserve region/version and other bits. | Same guide, presence checks: `single-source`. This is expansion presence, **not disc-in-tray status**; a mounted disc's tray/transport status belongs to CDD. |
| At expansion B+`$70` the documented Main level-4 vector uses the high half at `$70` and low latch at `$72`, writable through `$A12006` as a word. The latch cold-resets to all ones. | [Gate array §3](gate-array.md#3-sub-bus-control-prg-ram-and-reset), Sega H p.58: `official`. Distinguishing forced FFFF versus ROM high word remains [U-0222](../../unknowns/U-0222-mcd-hint-vector-bytes-and-high-word.md): `unknown`. |
| Sub resets through vectors in PRG-RAM, so cartridge software may upload and run its own Sub program. BIOS availability does not force BIOS routines to execute. | Gate array §3, H pp.7–8,56: `official` for reset/map; Mode 1 guide, introduction/startup: `single-source` for BIOS-free software takeover. |

Require a user-supplied, unmodified **128 KiB regional CD BIOS** for this milestone.
Select the existing `CdJapan`, `CdUsa` or `CdEurope` slot using the resolved machine
region (including explicit machine-region override), through
`crates/top-content/src/firmware.rs`. Reuse the BIOS settings/catalog introduced
by reference 379 (`apps/top-app/src/bios.rs`, `crates/top-ui/src/settings/bios.rs`). Headless
and desktop use the same resolver. A dummy disc data track is not the sole region
authority. Respect explicit BIOS-path overrides while retaining size/known-slot
validation: a catalog-known wrong-region image is an actionable mismatch; do not
silently pick it. Unknown-hash, size-valid images remain candidates with actual
hash and an explicit board/region profile, not verified model/region certifications.
Report selected slot, catalog status and hash. TMSS selection remains independent.
Never bundle, download, patch region checks or manufacture firmware.

“BIOS present” means these bytes and identity are available at the real aperture.
“BIOS executed” requires trace evidence of fetches/calls. H1 must satisfy signature
reads even when a chosen driver runs entirely from uploaded PRG-RAM. If it executes
BIOS code, every peripheral/BRAM/PCM behavior reached becomes required H2 work.
An authored stand-in tests mapping automatically; real compatibility rows use only
owner-supplied hash-identified firmware, without copying it into fixtures or docs.

## Decode, vector and cartridge preservation (H1)

The production constructor must accept the same cartridge board/profile, mapper
configuration, patch chain, SRAM/EEPROM/save image, MD options and applicable MD
firmware as ordinary MD. `power_on_cd_transport` calls `MdMachine::build` with
an empty TMSS ROM (`Box::default()`), an empty SVP IROM (`&[]`) and
`MdOptions::default()` (no explicit cartridge board). That constructor takes no
save image and no patch list (`crates/top-core/src/mcd/mod.rs`, around
1232–1258). Those fixture inputs are what H1 replaces; they are not an
attachment preset that already threads saves or firmware through.
Thread these inputs through cold/warm reset, persistence, native state and session
construction. Cartridge save keys/options stay stable when attachment changes;
state/replay identity additionally binds the disc/BIOS/profile.

Route the BIOS aperture as immutable ROM with the vector-low override only where
documented. Audit Main 68000, banked Z80 and VDP source DMA with original initiator,
width and lanes. Resolve expansion chip selects against the actual cartridge
mapper/board profile, including large-ROM mappers; do not impose a new 4 MiB ROM
cap or let a broad cartridge decode hide all of CD. An unsupported overlap is an
explicit configuration error, not silent truncation or changed cartridge saves.
Mode 2 CD-first boot and 32X+CD remain follow-ups.

For the labelled non-strict H1 profile, an even word read at `$400070` returns
the mapped BIOS word at offset `$70`; `$400072` returns the vector-low latch.
For example, authored firmware high word `$1234` and latch `$ABCD` yield
longword `$1234ABCD`. This is the documented-composition **model choice**, not a
measurement proving which chip drives the high word on all boards. Keep U-0222
open and preserve strict diagnostics for its unresolved high-word/byte-write
mechanism. Do not silently force `$FFFF` or patch the immutable BIOS buffer.
Word writes to `$A12006` are established; byte writes remain unsupported until
the missing lane evidence is reviewed. Preserve vector retention across the
documented forced initialization sequence per gate-array §3 (word/retention
test expectations are `single-source`, not newly measured hardware).

H1 acceptance: authored non-FFFF vector-high/signature, both presence probes,
ordinary cartridge reset entry, all applicable initiators/lanes, upload/reset/Sub
handshake, mapper and save round-trip, repeated reset, NTSC/PAL and state cuts;
reject wrong BIOS/profile before mutation. Bit 5 comes from deterministic machine
composition and never from a host timer or temporary import status.

## Playable profile: NON-STRICT physical Mega CD

Profile identity `msu-md-physical-nonstrict-v3` selects the current **11-sector
seek**, **one gain-code step per sample fader** and **atomic subcode publication
baseline**. These are labelled hypotheses with unmeasured mechanism/phase details,
not strict accuracy or flashcart no-seek semantics. Seek gaps mute CD-DA while MD
sound effects continue. The drive is shared; no parallel virtual head or mailbox
HLE shortcuts. The fader evidence is [drive CD-DA/subcode](cd-drive.md#cd-da-and-subcode)
(LC7883 attenuation table/Sega H pp.31–32 `official` for legal codes/ramp scale;
sample-edge ordering `single-source`). Fixed seek is the current software profile
at `cdd.rs:262`, with hardware timing [U-0020](../../unknowns/U-0020-mcd-seek-latency-per-mechanism.md)
`unknown`; packet phase [U-0019](../../unknowns/U-0019-mcd-cdd-protocol-status-timing.md),
analog/control details [U-0212](../../unknowns/U-0212-mcd-cdda-control-path-per-board.md)
and publication [U-0213](../../unknowns/U-0213-mcd-subcode-publication-timing.md)
remain `unknown`. Existing baseline behavior is not promoted to measurement.

H1/H2 must register any new compatibility hypothesis under
[HACKS](../../process/HACKS.md), with visibility, owner/debt, disabling and state
identity. This docs PR introduces no implementation or unregistered bypass.
Strict mode remains diagnostic; non-strict does not disable every unknown.

### Current strict-only stop inventory

This inventory describes repository code at R0, not physical hardware. Paths in
the next two tables are relative to `crates/top-core/src/mcd/`; line numbers are
audit locators, and named functions remain authoritative after edits. It covers
every MCD `Unknown` return reachable by a driver; ordinary MD's own strict stops
also remain active. `gate.rs::Unknown::evidence` supplies the exact ledger file.

| Trigger / Unknown | File reference | Evidence to retain |
|---|---|---|
| HOCK transition / Cdd | `cdd.rs:175`, `Cdd::register` | U-0019 |
| TC9 commit for command 3/4 / Seek | `cdd.rs:200`, `Cdd::register` | U-0020 |
| Any fader read/write / Fader | `cdd.rs:157` | U-0212 |
| Sector delivery and STA/sync-slot reads / Subcode | `mod.rs:962`, `drive_before`; `gate.rs:207`, `read_subcode` | U-0213 |
| COMIN read; enable DECEN from disabled / CdcDecode | `cdc.rs:180,259` | U-0210 |
| DTTRG with output enabled; change destination during pending transfer; DMA Word RAM versus stamp / CdcDma | `cdc.rs:122,235`; `mod.rs:785`, `dma_tick` | U-0211 |
| All bank/wave-fixture accesses / PcmWave | `sub.rs:151`, `wave_port` | U-0230 |
| Reset while Sub has an effect; INT2 coincident with IACK; other reset/busreq/INT2 transitions / ResetDuringGrant, SimultaneousWrite, InterruptLatency | `gate.rs:145–153`, `control_edge`, called by `mod.rs:339` | U-0123, U-0124, U-0023 |
| Sub version/control low-lane read; RES0 write; reset with graphics active/pending; unsupported mode handoff / Reserved, ResetFanout, GraphicsLatches, WordRam | `sub.rs:199–225`, `check_gate_write`, guarded at `:246` | U-0225, U-0220, U-0233, U-0021 |
| Main reset/Word RAM ownership change during graphics / GraphicsLatches, WordRam | `mod.rs:324–337`, `main_effect` | U-0233, U-0021 |
| Word RAM refresh delay, VDP DMA, changed view/ownership, denied read; wait/release and arbitration edge uncertainty / Refresh, WordRam | `mod.rs:357–375,570–577,614–632`; `sub.rs:252–260` | U-0024, U-0021 |
| Timer edge versus Sub IACK/register access / TimerPhase | `mod.rs:477–483` | U-0221 |
| Main/Sub same-mailbox read/write collision / MailboxRace | `mod.rs:503–511` | U-0224 |
| Graphics map/TVBA read, active V read; final V/GRON/IRQ edge / GraphicsLatches | `graphics.rs:150,286` | U-0233 |
| Graphics grant versus holder/refresh / WordRam, Refresh | `graphics.rs:211–215` | U-0021, U-0024 |
| Graphics aliasing previously written data, 32x32 low stamp 1–3, PM=3 / StampSample | `graphics.rs:241,260,282` | U-0234 |

### Stops that also occur NON-STRICT

| Trigger / Unknown | File reference | Milestone consequence |
|---|---|---|
| Internal BRAM `$E0000–$EFFFF` (low-20-bit Sub map); most unimplemented PCM registers/mirrors and other unmatched addresses / BusEffect | `sub.rs:296`, `Sub::effect` | The stop's evidence is U-0120. Implement the required BRAM/PCM slice from reviewed specs; no ignore-write/zero-register shim. BRAM lane uncertainty remains U-0223; PCM remains U-0230. |
| Wave fixture rejects anything except supported lower-lane wave access and bank/control writes / PcmWave | `sub.rs:150–170` | Current fixture has no voices. Some PCM control writes succeed without sound; trace wave/register use even without a stop. |
| Fader gain >1024 or any DEF bits set / Fader | `cdd.rs:164–165` | U-0212 research/implementation if used; EFDT is not a gain bit. |
| `$400070` even-word/high-half read (and expansion vector aliases), vector-register byte write / VectorLane | `mod.rs:389–390`; `gate.rs:325–327` | H1 fixes ROM-high model path for the non-strict profile; byte-write evidence remains U-0222. |
| Ungranted Main PRG-RAM access / PrgContention | `gate.rs:250`, `prg` | Preserve grant protocol; U-0023 if required behavior is missing. |
| Byte stopwatch access, low-only timer write / TimerPhase | `gate.rs:334–335,366–367` | U-0221; even-byte timer path is distinct. |
| CDD write while sending, unsupported command/report subtype (including downstream command/status rejection) / Cdd | `cdd.rs:203–211,278,329` | U-0019. Bad BCD/checksum cases already returning CDD error status are not all unknown stops. |
| CDC writes AR0/AR14, WA write while DECEN+WRRQ, erasure access, repeat correction without WRRQ, non-Mode-1 P/Q request / CdcDecode | `cdc.rs:220,251–261,282–284` | U-0210; do not infer audio is universally invisible to CDC. |
| CDC DTTRG with invalid destination or busy/ready transfer / CdcDma | `cdc.rs:235–236` | U-0211; no fabricated completion. |
| Wrong Word RAM owner, reserved Sub 2M packed window, dot write with PM=3 / WordRam or Reserved | `word.rs:97–100,121–122` | U-0021 / U-0225; ownership waits do not authorize an arbitrary returned value. |
| Graphics unsupported byte write, write during busy, zero-size start or 1M start / GraphicsLatches or WordRam | `graphics.rs`, `Graphics::register` | U-0233 / U-0021. A Main-owned 2M start waits for handoff in non-strict execution and stops in strict execution. |
| Sub pin cycle / ResetFanout | `sub.rs:243` | U-0220, with reset effect/continuation retained. |
| Unassigned gate/drive/CDC offsets, subcode write or Sub register holes/mirrors / Reserved | `gate.rs:404`; `cdd.rs:221`; `cdc.rs:174`; `sub.rs:295` | U-0225; retain exact offending address/width/lanes. |

**IRQ6 every delivered sector is a trace obligation**, even though the non-strict
baseline does not stop there: `gate.rs:198–206`, `publish_subcode`, advances the
ring by 98 bytes, leaves the sync slot untouched, atomically writes 96 symbols and
sets `drive_irq |= 0x40` on each publication. Strict sector delivery stops before
that at `mod.rs:962`; strict STA/sync reads stop separately. An enabled pending
IRQ can coalesce; publication count is not handler-entry count. Sega assigns
level 6 to subcode completion (gate-array §6, H pp.15,30,51–52 `official`);
every-sector phase/overrun/ack behavior is not certified by that assignment.
U-0213 owns it. Trace publication, mask, IPL, IACK and clear independently.

The stream currently feeds either CD-DA or CDC bytes (`mod.rs::stream_tick`).
This is a software profile, not proof of LC8951 behavior on audio/raw sync.
The expanded [U-0210](../../unknowns/U-0210-mcd-cdc-pipeline-reset-revision.md)
records that gap. It can affect a driver's polling even without an existing stop.

## H2 driver trace is the feature EXIT GATE

Start with authored cartridge/Sub transport and protocol exercises, then the
owner's exact hash-identified MSU-MD hacks and embedded driver revisions. A
software command list is a workload, never a core interception API. Cover startup,
play, track end, loop/offset, pause/resume, volume/fade, seek and reset while MD
audio continues. Mandatory trace fields: Main/Sub accesses and original masters,
BIOS reads versus fetches/calls, PCM registers/wave/voices, BRAM, `$400070`,
HOCK/TC9, fader gain/de-emphasis/EFDT, CDC audio/raw sync/IRQ5, subcode and IRQ6
each sector, handshake and interrupt mask/ack effects.

**Any hit on missing hardware, strict or non-strict, pulls the corresponding
reviewed hardware slice into the milestone before that driver can be certified.**
This includes PCM/BRAM/BIOS execution, de-emphasis/gain/vector behavior and IRQ6
requirements. Do not defer a required slice to H3a/H3b, suppress a stop, fabricate
registers or assume a silently accepted fixture write has implemented the chip.
An unresolved hardware question leaves that compatibility row unverified.

Acceptance records exact cartridge/patch/driver/canonical-disc/BIOS hashes,
machine/model/region/clocks and non-strict profile, required operations, first
divergence/stop and reviewed fixes. Keep only permitted metadata/spec findings
in the repo, not memory/bus payload dumps or copyrighted media. Use independent
sample/status expectations, seek gaps, mixed-mode boundaries, mid-fade/packet/DMA
state cuts and native mixed-audio/state equivalence. Publish host seconds per
emulated second for CD-DA+MD audio, plus separate peak media memory/import time,
with build/workload provenance. Existing 0.27 s/s is historical, not a fresh result.
H2 is feature acceptance; it introduces no CI or repository merge gate. No title
is currently certified by this docs PR, and no broad retail Mega CD claim follows.

## Desktop pairing and common preflight (F1/S1)

One cartridge library row may have one attached CUE. Automatic selection follows
the direct-path host companion matching policy below; it does not search the
directory for candidate names.
Use the existing classifier in `apps/top-app/src/library.rs` and reconcile
`crates/top-runtime/src/content.rs::is_media`; do not add a third classifier.
Audio members never become library rows. Broader audio exclusion remains intact.

Badge the cartridge with candidate/ready/error/off and show the selected CUE and
failure reason on inspection. Preflight fully parses/resolves/imports/cap-checks
the disc, resolves regional firmware, validates cartridge decode/options and
prepares immutable content identity before publishing a composite session.
Progress/cancellation uses host time only, never advances emulation.

Automatic discovery is advisory: boot ordinary MD unless preflight succeeds.
Malformed/missing/ambiguous/over-cap/BIOS-failed automatic candidates retain plain
MD launch and expose the attachment error. An explicit attach/override requests
a composite launch: failure reports the error and retains the running session,
without silently mounting nothing. An explicit Off ignores discovery. An explicit
path may use a different stem. Keep this choice per cartridge, portable relative
paths where possible, and revalidate after moves/changes. A standalone CUE does
not imply CD-first boot support. No second BIOS page or audio library entries.

Desktop and headless share prepared-content construction and transactional
state/load/reset. Identity uses [disc-content's fail-closed rules](disc-content.md#determinism-and-acceptance),
including the visible MP3 cross-architecture limitation. Optional MD rewind,
run-ahead or debugger capabilities require hybrid coverage or are explicitly
unavailable; do not silently advertise an MD-only implementation for `MdCd`.

## R0 verification boundary

These are reviewed-plan contracts awaiting implementation/review. R0 runs only
documentation checks and arithmetic/link consistency. C1/C2 own generated media
and decoder/allocation proofs; H1 owns mapping; H2 owns driver compatibility;
S1/F1 own session and desktop/headless integration. No Rust/build, real BIOS run,
performance measurement or MP3 cross-architecture qualification occurred here.


### Automatic host companion matching (owner decision, 2026-12-09)

Automatic MD+ and Mode 1 discovery checks only `rom.with_extension("cue")`,
then `rom.with_extension("CUE")`. It never lists the ROM directory, searches
subdirectories, or falls back to an unrelated CUE because it is the only one
in the folder. The first regular file at those paths wins. Filesystem case
rules apply: ordinary macOS/Windows volumes accept case differences; on
case-sensitive Linux the stem must have the ROM's exact spelling and the
extension must be `.cue` or `.CUE`. Other names use the existing manual
**Choose pack…** / disc selection path. Explicitly saved pairings still apply.

Discovery does not open ZIP/BIN payloads or import disc tracks. MD+ eligibility
reads at most 64 KiB plus one overflow byte from the matching CUE; data tracks
are rejected for MD+. Full track validation, hashing and resident import occur
only after an actual pack/disc association is selected, never merely because
an unrelated CUE/BIN is nearby. This is host selection policy, not hardware
behavior; it does not change MegaSD's device-launcher naming convention.
