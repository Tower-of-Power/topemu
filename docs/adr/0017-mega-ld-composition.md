<!-- SPDX-License-Identifier: MPL-2.0 -->
# ADR-0017 — Mega LD composition

- Status: accepted (2026-12-12, after an opus review; its blocker and nits are folded in)
- Date: 2026-12-12
- Decider: orchestrator under the owner's delegation, after review
- Inputs: epic reference 791, M-MLD r2, D1–D10 and review disposition, roadmap, Mega LD research, [ADR-0002](0002-timebase-and-scheduling.md), [ADR-0003](0003-state-model.md), [ADR-0005](0005-presentation-enhancement-integrity.md), [ADR-0006](0006-frontend-core-contract-and-video-backends.md), [ADR-0016](0016-neo-geo-cd-family.md)

## Context

A game can hold one LaserDisc picture while sound and data advance. A stop encoded in the vertical blanking interval (VBI) can pause playback even when nobody requests video. A tile and the backdrop can drive identical VDP colours but admit different amounts of the disc picture. A save containing just the sector number and the last RGB frame cannot reproduce any of these cases. Research §§1–4 (official for the PAC-S10 board paths, single-source ares for the model).

Use ares `99a40a4867` for the bridge, transport, overlay and MMI format. Genesis Plus GX remains the Mega CD reference. BlastEm's standalone player and Nemesis's notes are comparison evidence. The R1 specs under `docs/specs/mld/` (`pac-bridge.md`, `ld-drive.md`, `overlay-audio.md`, `media-mmi.md`; pending in R1 when this ADR was accepted) own hardware claims, confidence and divergences. Implement from those specs and independently authored fixtures under the [clean-room policy](../process/CLEAN-ROOM.md). This record defines the software boundary.

## Decision

### One Mega CD board variant

Construct `System<MdCd>` in disc-boot mode with an explicit **Sega PAC** board in `CdConfig`. Reuse `CdMachine`, the sub-68000 island, gate array, memories, stamp engine, CDC, DMA, PCM and backup RAM. Put bridge banks, command/status logic, transport, field memory controls and mix descriptors in **`crates/top-core/src/mld/`**. Model the player at the PD6103A register interface. No player MCU image is required. [Mega CD composition](../../crates/top-core/src/mcd/mod.rs), research §§1, 4

Resolve firmware before construction. Select the Sega PAC board by BIOS hash within the Mega LD profile. Require `CD_BIOS_LEN` and an exact [catalogue](../../crates/top-content/src/firmware.rs) match against research §6. Default to US 1.04 on NTSC-U and JP 1.02 on NTSC-J. Also accept US 1.02 and JP 1.05 in their respective regions. Bind the actual SHA-256 and region. Refuse mismatched or unknown images. Ordinary Mega CD keeps `CdSelection::Refused` for all four. Give the PAC its own board tag and profile in construction and File identity. [`CdBiosIdentity::identity_bytes`](../../crates/top-core/src/mcd/bios.rs) currently writes Model 1 regardless of catalogue class. Preserve that encoding for existing machines. Allow a closed empty tray at power-on. The PAC exists only as NTSC hardware (US and JP): refuse PAL timing (`DriveClock::nominal` with `pal`) for this board, alongside the region binding.

Keep three integration points in `mcd/`.

1. **Board selection and reset.** Install PAC devices only on this variant. At the main gate reset effect in `CdMachine::main_effect`, synchronize the drive, reset CDD and bridge, restore drive clocking and preserve I0C onward per `pac-bridge.md` (single-source ares, research §4). Keep cold initialization separate.
2. **Sub-bus decode.** For memory cycles classify the full sub address **before** `& 0xf_ffff`. Otherwise `$FDFE41` becomes `$DFE41` in Word RAM. Use one classifier for [`SubPlayBus::cycle` and deferred catch-up](../../crates/top-core/src/mcd/play.rs), [`SubBus::cycle` grants and `Island::effect`](../../crates/top-core/src/mcd/sub.rs), DMA contention and trace attribution. That covers all six `& 0xfffff` sites: the two Play paths in `play.rs`, the `sub.rs` grant and effect paths, the stamp-arbitration overlap (`graphics.rs`), the Word RAM wait (`word.rs`) and the CDC DMA address (`mcd/mod.rs`). A PAC hit incurs no Word RAM wait or stamp arbitration. Preserve the request and strobes across a cut. Catch up to the effect, sample or commit once using the bridge's lane, staging and snapshot rules. All misses and ordinary boards keep their existing aliases.
3. **Transport and CDC feed.** Use the same PAC event logic from `drive_before` and `drive_before_play`. Include its deadlines in catch-up and IRQ wake bounds, including while Sub sleeps. Leave the existing CDC register, buffer, DMA and interrupt machinery in place.

### One position, separate delivery

Keep the `Md`, `Cd` and `Drive` domains of [ADR-0002 §§2–3 and amendment 5c](0002-timebase-and-scheduling.md). `DomainTimebase::with_drive` already compares the oscillator epochs exactly. [`DriveClock::nominal`](../../crates/top-time/src/lib.rs) supplies 384 drive edges per 44,100 Hz stereo pair and 225,792 per 588 pairs. The MD VDP still determines the field cut. LD picture and field are transport state derived under `ld-drive.md`. Neither a new oscillator nor a new `DomainId` is needed to distinguish this board.

Only the PAC transport moves the head. In normal play advance the absolute block address (ABA) once per 588 pairs on **both data and audio tracks**. Derive picture, field, VBI and programmed stops, seek dwell, still, step, skip and scan from that cursor and the spec's counters. Latch the delivering side and ABA for subcode and the CDC byte schedule. Feed `Cdc::incoming` with its own byte index and deadlines. A delivery, DMA read or decoder IRQ cannot advance the cursor. Bypass the ordinary [`Cdd::tick` sector increment](../../crates/top-core/src/mcd/cdd.rs) on the LD path. Today's `Stream.audio` chooses between PCM pairs and data bytes. A PAC data transfer must leave the analog pair clock running.

Run to exclusive cuts. At T, samples see the prior state, host changes apply first in acceptance order, device changes follow the spec's tie order and starts see the result. Keep events at the target pending. In line-slice Play, Main may produce VDP spans before Sub catches up. Record timed PAC changes and join them to those spans once both sides reach the slice boundary. Sampling the last register values for the whole line would move an edge backwards. Preserve the cut sequence for mid-line Play replay. No wall clock, display cadence, thread timing or decoder completion enters `top-core`.

### Immutable inputs and picture access

**`crates/top-content/src/mmi/`** admits only the pinned ares MMI format for this milestone. Validate ZIP64 stored members, `MediaInfo.json`, ordered sides, CAV/CLV region counts, embedded CUE references, stream lengths, alignment, QON indexes, picture bounds and digests before publishing the set. Return typed errors for unknown streams, invalid ranges or failed validation. Keep paths, archive handles and QON/QOI codecs on the host. Raw capture formats and RF conversion are future work. Research §4, `media-mmi.md`

| Input | Contract |
|---|---|
| Digital channel | Normalize CUE/BIN to the admitted TOC, pregap, 2,352-byte frames and packed subcode. Use `CdMedia::with_frame_source` with the canonical disc fingerprint and media digest. [`ResidentDisc`](../../crates/top-content/src/disc/import.rs) also covers streaming imports. A full side's digital channel alone can be about 315 MiB, over the [256 MiB resident cap](../../crates/top-content/src/disc/budget.rs). Keep that cap. |
| RawAudio | Supply a second immutable [`FrameSource`](../../crates/top-core/src/mcd/cdd.rs) per side. Map the spec's aligned analog origin to absolute frames of 588 little-endian signed stereo pairs (`SectorKind::Audio`). Fill the unused subcode with zeroes and include it in the provider digest. Bind this normalized audio identity and the original stream digest to the side. Its identity lives in its own domain (`mld-analog-v1`), never the disc-canon identity `FrameSource::identity()` documents for discs, so it cannot collide with a CD fingerprint. `media-mmi.md` defines the analog origin before ABA 0 and the partial last group of 588 pairs: both are admitted as explicit silence ranges declared by the spec and covered by the digest, not samples manufactured at run time. Keep this logical audio timeline separate from the digital TOC and CDC. |
| VBI | At import decode the specified rows into a resident picture-to-code table retaining field, validity and stop information. Hash its canonical entries and bind the hash to the side. Give the core read-only access even on headless, muted and speculative passes. |
| Side manifest | The per-side bundle (digital source, analog source, VBI table, video region bounds and identities) is immutable `CdConfig` data, one entry per side, so the side index from `MediaControl::set_image_index` stays a single index. |
| RawVideo | Keep the immutable indexed picture source on the presentation side. The core receives region bounds and identities. It never requests picture bytes. |

Read each required frame completely before consuming its edge. A source may block the host. An I/O, CRC or identity failure returns `MediaFault` through `RunFault::Media`, retaining only the prefix before that edge. Never manufacture samples or sectors. Key derived frame caches by side, stream and frame and invalidate on rebinding. Picture output faults have different semantics below.

### Canonical video and native projection

Extend [ADR-0005 §§3, 5–6](0005-presentation-enhancement-integrity.md) and [ADR-0006 §§1.2, 1.7, 3](0006-frontend-core-contract-and-video-backends.md) for Mega LD. Keep the existing [`FieldWriter` and `Field`](../../crates/top-bus/src/av.rs) for unoccluded VDP codes. Add two synchronized, session-lent tracks.

- **Backdrop plane.** Emit one classification bit per code from the final layer winner. Reuse the [VDP priority and palette attribution logic](../../crates/top-vdp/src/ports/render.rs), including the underlying winner for shadow/highlight operators. Apply `overlay-audio.md` to borders, blanking and exceptional dots. Colour comparison (`contains_non_backdrop`), a CRAM index and the 32X `MD_TRANSPARENT` flag each lose information. Select a specialized `DotSink` at board dispatch, with a compile-time opt-in covering scalar and grouped paths. Plain MD, Mega CD and 32X incur zero plane allocation, per-dot branches or extra stores. PAC Play needs no debugger tap.
- **Line descriptor.** For each emitted line carry its raster and maximal contiguous runs of equal effective controls. Give each run a start and length in MD ticks relative to the line origin, the selected picture key (side identity, region and index) or explicit absence, LD field, overlay mode, both six-bit VDP weights, blank and hold. Compare foreign edges exactly before assigning the first affected MD tick under the instant law. Split at effective changes and coalesce across batch boundaries. Select the weight by backdrop class and derive the complementary LD weight. The core latches displayed, held and pending keys at emulated edges, including hold requested while blank. A pending swap depends only on the emulated latch rule.

Define **`MLD1`** as XXH64 with seed zero over the tag, the full VID2 encoding, then each line's backdrop bytes (one 0/1 byte per code in span order) and counted descriptor runs in time order. Use ADR-0005 big-endian scalars, u32 counts, offsets, lengths and picture indices, 32-byte side digests and byte tags, flags and weights. Encode presence before the optional key. Freeze enum values with the first fixture. Expose `MLD1` from the Mega LD session only, as a tagged digest alongside `AUD1`. `FrameDigests` gains no field, and `FrameDigests.vid2` keeps its semantics for ordinary fields. A short track, missing prefix or incomplete field has no complete digest. Compare confirmed evidence independently of state, DAC profile, decode and delivery. Keep a **separate resolved RGB digest** over active pixel bytes with dimensions, DAC and compositor revisions for projection tests. Exclude pitch padding and enhancements.

Implement the versioned integer compositor in **`top-session`**. Apply the specified DAC mapping, H32/H40 aperture and H40 offset, border rules, weights, rounding and blanking to make the native XRGB8888 surface before shaders or any future libretro adapter. Follow ares's 240p-style sampling of 480i first. Resolve I0C field selection independently of VDP interlace and `FieldInfo.parity`. Research §§3–4 (single-source ares). Desktop comes first. Libretro is deferred under reference 780.

**Exact miss path.** Seal the codes, plane, descriptors, media binding and projection settings together for the producing pass. Give the request a session generation, cut and unique pass identifier. Pass owned data to the presentation worker before the session reuses its arenas. Keep the integer projection in `no_std` code and supply the decode worker through a host adapter. It may prefetch by immutable picture key. On a miss it must synchronously obtain and decode that exact picture for the request or report an output fault identifying the pass and key. Keep decode off the emulation thread. Never substitute the last ready picture, consult the current drive after restore, retry a guest interval or delay a guest latch. Publish only the selected pass's result. Drop stale results after replay, rewind or branch replacement. A sealed prediction explicitly selected for display remains valid across its private restore. A failed projection supplies no RGB digest and leaves canonical evidence, PCM and guest progress unchanged.

### Audio before saturation

Read both 44.1 kHz stems in `top-core::mld`. Only digital audio frames supply digital sound. Timestamp pairs in Drive time and effective routing, mute, duplicate, halve, attenuation and gain changes at their actual domain edges. Apply I01, I0D–I0F and I1E–I1F per `overlay-audio.md`. Keep the raw held pair for each stem so a control write between pairs changes the remaining area immediately when effective.

Every routed gain in the specs is at most 1 (I0F/255, (256−I1F)/256, halve, duplicate), so routed levels fit the `i16` holds of `PcmInput`. Round toward zero once when a routed level is formed; a future gain above 1 must widen the hold instead of clamping before the single saturation point. Use separate [`PcmInput`](../../crates/top-audio/src/pcm.rs) histories for the routed levels. Integrate the old level to each edge before changing it, retaining exact fractional phase. Sample each on the power-on 48 kHz grid. In Play extend [`pending_cd_audio` and `flush_cd_audio`](../../crates/top-core/src/md/machine.rs) so each grid position closes with the correct earlier levels even when Sub runs later. In serial execution close the same intervals directly. Combine RF5C164 PCM and both disc stems in wide integers with [`MdMixer::sample_projected_base`](../../crates/top-audio/src/lib.rs) for FM/PSG. Replace the ordinary CD-DA contribution on this path. Saturate **once** in `MdMixer::mix_expansion` to signed 16-bit stereo. This is Tower's digital projection policy under ADR-0005 §4. Physical clipping and relative levels remain open. Delivery flags govern only the output sink.

### Identity, state and replay

Extend the [machine fingerprint](../../crates/top-core/src/mcd/mod.rs) and [portable File identity](../../crates/top-core/src/mcd/file.rs). Bind the PAC board, BIOS, region, timing profile and epochs and the audio projection, alongside existing configuration. The compositor and the `MLD1` evidence versions are **not** machine identity: the compositor keeps no machine state, the same reasoning ADR-0005 §§3–4 applies to `DacProfile`. List them as ADR-0005 §10.5 presentation and evidence entries and in the resolved RGB digest header. A compositor fix therefore never invalidates savestates, movies or netplay peers. This refines plan C5, which bound the compositor version. Hash a versioned, length-delimited ordered manifest including each side's sequence, format, region bounds, stream lengths and digests, digital timeline identity, analog alignment, indexed video identity and VBI table hash. Distinguish an empty set. Paths and cache state have no role. Use the same compatibility keys for movies and peer admission.

Extend [ADR-0003 §§3, 5, 10](0003-state-model.md) Slot, Positional and versioned File forms with the same continuation. Preserve ordinary Mega CD state formats. In addition to existing CPU, transaction, RAM, drive and mixer state, save the following.

| Owner | Required continuation |
|---|---|
| Bridge | Live and staged banks, dirty bits, snapshots, handshake and trigger history, pending operations, status counters, reset and clock enables. |
| Transport | Tray, selected side or empty, pending media events and acceptance counter, ABA, pair phase, targets, seek and service deadlines, direction, rate and step/skip/scan phases, programmed and VBI stop, repeat and cancel latches, in-flight CDC delivery side, frame, byte and next edge. |
| Video | Transport picture and field, displayed, held and pending identities with field selections, pending latch time, hold/blank, mode, faders and unconsumed timed changes. |
| Audio | Raw and routed holds, gains, mutes and pending edges, both resamplers' scale, elapsed time and partial sums, next grid index and any unfinished mix needed for future samples. |

Validate schema, identity, ranges, deadlines, side membership and all referenced media before commit. Failure leaves the running session and persistence intact. Rebind sources on load. Under hold resolve the saved **held** key even on a cold cache with a different current picture. Media bytes, VBI table contents, decoded pictures, completed output and worker queues stay outside machine state. Retain or regenerate a stopped pass's prefix with all tracks together.

Expose open and close through `MediaControl`. While open, accept a manifest side index or the empty sentinel. A flip selects another side in that set. Record accepted events with their emulated cut and acceptance order against the initial tray, selection and ordered manifest, following [`CdSwapMovie`](../../crates/top-session/src/cd_movie.rs). Reject foreign sides, past events and invalid transitions without mutation. A different set requires a new session.

The current [`NativeSession<MdCd>`](../../crates/top-session/src/mdcd.rs) lacks rewind and run-ahead. Provide a PAC-specific `CoreSession` in `top-session` over the same composition. **Land both drivers before desktop exposure.**

- Port the [rewind ring](../../crates/top-session/src/rewind.rs) with field anchors, deltas and matching sealed output or deterministic replay. Restore selection and pending inputs with the machine. Discard the abandoned future.
- Port [run-ahead](../../crates/top-session/src/run_ahead.rs) with a private Slot after the retained field, separate speculative capture and a sealed prediction before restoring the Slot. Keep only retained state, digests and PCM. Journal effects by pass. Only confirmed frames can commit effects and backup RAM. User rewind cannot undo committed effects.

Apply ADR-0005 §10 to `Verify`, `Hardcore` and `Ranked`. Require eligible cold-boot provenance, verified inputs and the resolved profile. Refuse an unsupported claim explicitly. Keep run-ahead disabled under Hardcore pending driver approval. Report approximations, hacks, enhancements and refusal reasons. Refuse user loads, rewind, outside writes, machine-altering options and informed presentation during a claim. Allow recorded in-set swaps and only claim-approved private recovery. A save conveys no authority. Missing required evidence or a mismatch ends verification at the affected cut. Reproducibility confers no hardware certification.

The native blend is required. True field weave is a later, default-off enhancement. Weaving finished surfaces alone is final presentation. Fetching an unselected LD field or replacing footage is informed presentation. List enhancements separately from the native compositor version and keep them out of canonical digests.

## Consequences and known risks

The importer pays the VBI indexing cost once per admission. Report it separately from playback. A cold picture cache can delay presentation. Measure warm and cold runs on a pinned workload, with a Play instruction budget of Mega CD +15% per field, compositor p95 below 1 ms per frame and real time on the owner's M4. Verify zero ordinary-board overhead by symbol size and instruction-count comparisons.

| Proof | Discriminator |
|---|---|
| T1 and media admission | Boot both preferred BIOS revisions empty. Exercise byte and word accesses, deferred effects, alias isolation and gate reset directly. Admit a full-length authored digital layout without resident sector allocation. |
| T2a | On synthetic CAV/CLV sides check ABA 0 and LBA 0 against pictures 1 and 61, VBI and programmed stops, cancel ordering, step/scan, CDC payload and IRQs with one advance per 588 pairs, and ordered side replay. |
| T2b | Equal-colour tile and backdrop must diverge at I1A=FC and I1B=00. Check field markers, independent stereo ramps, a gain edge and clipping across a save. Force a cache miss, stale completion and decode failure. Compare canonical evidence with delivery disabled. |
| T2c | Restore mid-seek and under hold with cold caches. Compare retained state, MLD1 and AUD1 after rewind and run-ahead 1 with uninterrupted play. Reject reordered sides and a changed VBI table before mutation. A changed compositor version blocks only evidence and claim comparison, never a state load. |
| T3 | With owner media, run one scripted US Pyramid Patrol segment. Allow 3,600 fields to control, then compare 600 fields and their restored replay. Retail qualification is pending. |

**Open questions.** The research ledger assigns decode, link, BIOS recognition and reset to U-0860–0863. Use a direct bridge harness independent of synthetic-disc recognition. Seek dwell, address alignment and stop ordering need synchronized status and VBI captures (U-0864–0866). Genlock, I19 near-black keying and analog gain or phase need measured video and audio (U-0867–0869). Follow the pinned approximations pending evidence. Independent capture validation remains U-0870. Reserve U-0860–0919 for Mega LD.

## Alternatives considered

- **Decode pictures in the core.** This brings a large archive, codec and cache into deterministic execution and couples replay to output work. The resident VBI table supplies guest-visible codes without picture delivery.
- **Load the digital channel resident.** Even a single full side can exceed the existing admission ceiling. Streaming preserves bounded memory and deterministic indexed reads.
- **Mix analog audio in the session.** A clipped base loses cancellation with the disc stems. Session mixing also loses timed control edges, resampler continuity and canonical audio evidence.
- **Reuse the binary select track or display the last ready frame.** A source selector cannot represent two weighted contributions. Completion order cannot identify the picture held by the guest.

## Supersession

None. This proposal extends ADR-0005 and ADR-0006 for Mega LD only.
