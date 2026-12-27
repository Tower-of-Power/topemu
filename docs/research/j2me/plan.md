<!-- SPDX-License-Identifier: MPL-2.0 -->
# Epic proposal — Mobile J2ME

**Goal.** Run an offline MIDlet suite on a declared handset, save and
rewind it, and reproduce the same execution on another host. Establish a
2D baseline before tackling vendor extensions, audio and the two 3D APIs.
This is a research backlog. No ticket, tag, crate, time budget or handset
accuracy claim is approved here.

Each row is a proposed issue. Use its ID and title as the issue title,
link the cited [research note](README.md) section, copy its prerequisite
and acceptance columns, and link blockers. IDs are local to this plan.
Within a milestone, a number in **After** refers to that table. Each
milestone inherits the preceding exit criteria. Split a row before coding
if it spans independent review boundaries.

## M0 — Decide the machine and the proof

[Scope](README.md#1-which-programs-and-apis),
[identity](README.md#2-from-files-to-a-handset) and
[kernel decisions](README.md#6-decisions-needed-before-integration).

| ID and issue | After | Acceptance |
| --- | --- | --- |
| M0.1 Survey the catalog and freeze evidence | — | Publish counts by JAR hash and suite pair, source, denominator, unknowns and stages reached. If the private corpus is empty, record zero runs and keep the public sample separate. Approve comparison revisions and settings per API. |
| M0.2 Decide the family boundary | 1 | Review a family ADR with the guardian. Set slug, machine tag, time domain, display `SourceId` and pixel layout, instance paths, schema ownership, Exact profile and permitted dependencies. Settle the managed runtime, costs, substitutions and integrity requirements with #3417. Document firmware-free startup and offline trust limits. |
| M0.3 Specify scheduling and state | 2 | Freeze tick arithmetic, horizon, ties, continuations, quota and collection policy, version changes and invalid-state rejection. Trace §3 field closure and half-open audio, simultaneous host changes and deadlines, wake versus quantum expiry, monitor reacquisition and a collection spanning a frame. |
| M0.4 Specify content and persistent identity | 2 | Agree with ADR-0066/0070/0077 owners on ordered JAR and optional JAD media, library lookup by digest, effective property digest, per-field profile selection, suite entry, private RMS and upgrades. Pin the cases below. |
| M0.5 Establish the research ledger | 1 | Reserve a free J2ME range with the plan. File individual unresolved observations from §7, each with a falsifying probe. In a separate policy PR, add approved reference rows and update `tools/similarity_references.toml` together. Keep policy choices in the ADR. |
| M0.6 Define the fixture and trace protocol | 3, 4, 5 | Specify a project-authored fixture builder, reference trace fields, limits and negative cases. Pin every tool version. Record the evidence level of each assertion and separate conformance from model choices. |

**Exit.** An accepted ADR and reviewed trace expectations let two people
predict the same result for a cut, an identity mismatch and an unavailable
API. No shared ID is claimed in advance.

| M0.4 identity vector | Expected result |
| --- | --- |
| Move the pair together, preserving both files | Same media, set key, boot and saves |
| Change an effective custom JAD property | Same JAR and private RMS. Different descriptor, set key, settings entry and boot. Refuse an old state or movie against this pair before mutation |
| Reformat the JAD without changing effective values | Different descriptor and set key. Same property digest and private RMS |
| Open a paired movie with only the JAR available | Report the missing descriptor by role, length and digest. Supply the original elsewhere in the library and replay by digest |
| Mismatched vendor, name, version or JAR size | Fail admission before opening a save |
| Select the second MIDlet in one suite | Different boot, same stores |
| Override only the keypad with a compatible map | Keep panel provenance and save. Bind the new map |
| Change JAR bytes but keep name and vendor | Different medium. Require explicit migration to reuse a save |
| Change only a facts citation or the recorded starting second | Same machine identity. Replay still uses the recorded time |

## M1 — Run verified CLDC 1.1 bytecode

[VM and time model](README.md#3-machine-and-execution-model).
Build the serial path first. Each test can stop at an arbitrary tick.

| ID and issue | After | Acceptance |
| --- | --- | --- |
| M1.1 Read bounded class files | — | Specify the CLDC edition matrix with primary section locators. Decode constant pools, descriptors, code and handlers. Reject unsupported versions, overflows and protected definitions without partial admission. |
| M1.2 Verify before dispatch | 1 | Check instruction boundaries, merges, reference types, constructor rules and CLDC stack maps. Reject forged maps and invalid handlers. Test valid legacy cases and 1.0 versus 1.1 gates. |
| M1.3 Build the managed arena | 1 | Zero the fixed-capacity arena under every power-on profile. Derive first-fit gaps from an external allocation table. Keep free bytes zero. Reject overlaps, out-of-bounds ranges and stale handles. Compare identity hashes across reuse, restore and host allocation patterns. |
| M1.4 Interpret instructions and link classes | 2, 3 | Execute methods, fields, switches, exceptions, arrays and initialization with explicit frames. Cover recursion, failed initialization and missing optional classes. Publish a tested opcode matrix. |
| M1.5 Implement numeric semantics | 4 | Cover wide slots, shifts, wrapping arithmetic, integer division extremes, signed zero, subnormals, unordered compares, conversions and Java remainder. Compare bit vectors across hosts. |
| M1.6 Schedule green threads | 4 | Implement priority, yield, preemption, monitor entry/exit, recursion, wait sets, notify, timeout, interrupt and join. A spinning thread cannot monopolize its priority. Reproduce tie traces before and after reload. |
| M1.7 Collect deterministically | 3, 6 | Trace precise roots, weak references and native continuations. Test cycles, waiting threads, retry and exhaustion. Charge bounded zero fills before freeing each range. Restore mid-fill and compare the cursor, free bytes and next allocation. |
| M1.8 Supply core classes and clocks | 5, 6, 7 | Cover CLDC strings, streams, resources, collections, class lookup, seeded Random, guest clock and deadline queue. Test clock edits, relative sleep, simultaneous deadlines and a paused host. |
| M1.9 Assemble and checkpoint the VM | 8 | Wire kernel cuts, identity and append-only layouts. Exercise internal `Slot`, user `File` and plain movie anchors. Reject invalid references and versions atomically. Compare unbroken, single-step, fragmented, save/load and replay runs across class initialization and GC. |

**Exit.** The same synthetic class workload produces identical instruction
and scheduling traces, exception sites, allocations and state digests with
different cut sizes on x86-64 and AArch64. Unimplemented classes and opcodes
are listed explicitly. No reliance on a host Java installation at run time.

## M2 — First playable 2D MIDlets

[Install and select](README.md#2-from-files-to-a-handset) and
[observable behaviour](README.md#4-what-a-running-game-observes).

| ID and issue | After | Acceptance |
| --- | --- | --- |
| M2.1 Import and prepare a suite | — | Pass the M0.4 cases on generated local JAR/JAD pairs and JAR alone. Exercise folded lines, missing ordinal, duplicate entries and bounded extraction. Start through the shared family runtime with an explicit 240×320 handset. |
| M2.2 Drive the application manager and timers | 1 | Test start, pause, transient refusal, resume, self-destruction, conditional and forced destroy. Separate guest pause from host pause. Implement `java.util.Timer` and `TimerTask` in `top-midp`. Test fixed-rate catch-up, fixed-delay drift, cancellation and restore inside callbacks. |
| M2.3 Implement LCDUI and paint delivery | 2 | Implement Display, Canvas, commands and the needed high-level screens. Test paint coalescing, a nested service request, hidden Canvas and FIFO callbacks after paint. No host window dependency. |
| M2.4 Draw deterministic 2D graphics | 3 | Test clipping, anchors, translation, mutable images, bounded PNG, alpha, glyph metrics and readback. Hash known synthetic panels at full and reduced drawable sizes. |
| M2.5 Wire phone controls | 3 | Record the 12 keys, two softkeys, D-pad and fire with ADR-0065/0067. Compare press order, repeat, action mapping, focus loss and movie replay. Reuse #3341 and #3321 interfaces. |
| M2.6 Implement the game package | 4, 5 | Test hidden and held-on-show keys, a press released before poll, callback suppression, partial flush, animated tiles, sprite transforms and collisions, and layer order. Add the separate 2.1 reinsertion case. |
| M2.7 Publish on the frame grid | 6 | Under #3230 compare zero, one, multiple and on-edge posts. The first call delivers the 204,798 post at 204,800 and 800 pairs through 204,544. Restore at the edge without repeating the field or losing the next pair. Exercise duplicate delivery, no-video stepping and restore after a skipped post. |
| M2.8 Persist RMS | 2 | Use one content-owned medium. Test two entries, deleted IDs, mode and quota errors, ordering, listeners, close/reopen, retained rewind, detached file loads and confirmed-only disk writes. |
| M2.9 Prove a playable loop | 7, 8 | Boot two project-authored fixtures, a callback-driven Canvas and a polling GameCanvas game. Reach menu, play, pause, save, exit, cold reopen and resume. Rewind over a score change and replay to identical state, input, video and RMS. |

**Exit.** One recorded run per fixture passes headlessly from the same
content and boot inputs. Record which MIDP surfaces remain unsupported.
A playable subset is insufficient evidence of whole-profile conformance.

## M3 — Profiles, Nokia UI, audio and desktop

[Catalog and vendors](README.md#1-which-programs-and-apis) and
[audio](README.md#5-media-and-software-3d).

| ID and issue | After | Acceptance |
| --- | --- | --- |
| M3.1 Resolve handset profiles | — | Extend the facts projection. Exercise every §2 panel, automatic choice, conflicts, explanation and overrides. Prove 640 portrait rows, landscape clipping, contact drag/release and letterboxed input replay. |
| M3.2 Implement Nokia UI | 1 | Test FullCanvas softbuttons, DirectGraphics formats, masks, signed strides, rotation, reflection and readback. Check the synthetic counterpart of the 128×128 failure in §1. |
| M3.3 Model media players | — | Test supported types, resource limits, asynchronous listeners, time, seek, stop, close, looping and error paths. Refuse unavailable protocols predictably. |
| M3.4 Mix PCM and tones | 3 | Decode bounded WAV PCM and validate ToneControl sequences. Implement Nokia Sound separately. Compare tone and PCM overlap, output phase after seeking, muted execution and listener order. |
| M3.5 Implement MIDI and SP-MIDI | 4 | Reuse the SMF library. Verify program changes, channel volume, sustain, tempo changes, polyphony limits and deterministic voice stealing with isolated synthetic events. Restore mid-envelope and compare PCM and callbacks. |
| M3.6 Qualify optional formats | 4 for MP3 and AMR, 5 for SF2 | Separate tickets per format. Document scope and licence evidence for each. Test malformed data, unsupported variants and exact decoder continuation. Keep any unqualified format disabled. |
| M3.7 Add desktop and debugger | 1, 2, 5 | Use the shared family declarations and runtime. Show resolved profile and source, entry selection, unsupported APIs and save status. Add read-only VM frames, heap roots, monitor queues, deadlines, paint, RMS and player inspection via the J2ME family extension in `top-host-api`. No new family methods on `Probe`. |
| M3.8 Revisit earlier phones | 1, 2, 4 | Exercise CLDC 1.0 and MIDP 1.0 exclusions, then the 2.1 delta matrix. Rank Siemens, Samsung and Motorola work by measured blocking calls. Open one API ticket per supported vendor surface. |

**Exit.** A synthetic Nokia title and an MMAPI workload run with matching
desktop and headless digests, including save/load during simultaneous music
and effects. The capability report lists unavailable extensions and every
substitution. Optional formats have individual go/no-go results.

## M4 — Software 3D and qualification

[Rendering contracts](README.md#5-media-and-software-3d) and
[risk register](README.md#7-risk-register).

| ID and issue | After | Acceptance |
| --- | --- | --- |
| M4.1 Establish the raster reference | — | Pin coordinate, clipping, edge, depth, texture, alpha and blending vectors. Compare candidate shared GLES stages against each required rule. Retain the serial path where they differ. |
| M4.2 Load M3G resources | — | Validate section lengths, compression, checksums, IDs and bounded external references. Reject cycles and malformed graphs. Round-trip mutable object state. |
| M4.3 Render M3G | 1, 2 | Exercise immediate and World draws, animation, lighting, morphing and skinning. Alternate 2D and 3D on an image and the display. Compare target bytes after release. |
| M4.4 Specify Mascot v3 resources | — | Pin evidence by file revision, pose units, transforms and command semantics. Test synthetic models and actions. Record unresolved encodings separately, including Vodafone and DoCoMo differences. |
| M4.5 Render Mascot v3 | 1, 4 | Compare queued and immediate draws, pose changes, texture coordinates, overlay order, flush and restore mid-list. No 3D support claim for unverified carrier variants. |
| M4.6 Qualify large states and presentation | 3, 5 | Run the #3388 measurements below during GC and 3D. Publish the family row. Verify refusal of incompatible assets, versions and profiles. |
| M4.7 Publish the compatibility matrix | 6 | Repeat the M0.1 survey by stage and profile. Separate reproduced failures, missing APIs, untested ports and measured successes. Link each discrepancy to a probe, unknown or registered hack. |

**M4.6 qualification** ([ADR-0071 §§5.4–5.5, 7](../../adr/0071-large-states.md)).
Measure at least 1,200 fields in play on each of x86-64 and ARM64. Record
median and p99 stamped and changed pages per field, packed bytes, capture
cost and seconds in 512 MiB in the family header. Above 4 MiB of block
capacity, default rewind off until p99 capture costs at most 5% of a field
and at least five seconds fit. Measure speculation separately at p99 on
both hosts, including save, load, advances and presentation. For a large
profile, withhold run-ahead until one frame passes. Greater depth needs
a second slot and separate measurement. Withhold rollback until eight
replayed frames fit in one display interval.

**Exit.** Both 3D paths have independent pixel and continuation evidence,
including mixed 2D draws. Keep any unverified capability unavailable. Report
speed separately from correctness. Later work on JSR-75, a two-seat JSR-82
link, Japanese carrier profiles or a faster VM needs its own scope and proof.

## Evidence required on every implementation ticket

- Record the specification edition, method or section, confidence and
  numbered quirks where the behaviour is implemented. Cite each comparator
  by revision, settings and trace location. No borrowed implementation,
  copyrighted fixture, bank, dump or extracted asset. Keep external material
  private and identify it by hash.
- At a minimum capture tick, phase, thread and object IDs, class/method and
  bytecode offset, event serial, state digest, canonical video and audio
  digests and durable-image digest where applicable. Compare the first
  divergent event. Matching final frames alone cannot establish determinism.
- Include success, malformed input, boundary and restored execution cases.
  Show that host clock, load, audio muting and presentation changes do not
  change machine state. Publish missing measurements as **UNVERIFIED**.
- Follow the [merge gate](../../process/MERGE-GATE.md). State which tests
  require private media and which actually ran. A skipped case earns no
  coverage. Require a separate accepted decision for any change of shared
  contract.
