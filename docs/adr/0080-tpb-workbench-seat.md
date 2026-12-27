<!-- SPDX-License-Identifier: MPL-2.0 -->
# ADR-0080 — A native port reference seat on a native Workbench

- Status: Accepted
- Date: 2026-12-27
- Deciders: Architecture guardian under the owner's delegation, 2026-12-27
- Inputs: [Native Port Bridge v1](../tools/native-port-bridge.md),
  [ADR-0079](0079-mame-workbench-seat.md),
  [ADR-0006](0006-frontend-core-contract-and-video-backends.md) §§1.6–2,
  [ADR-0042](0042-movie-container.md) §2
- Amends: [ADR-0040](0040-multi-machine-bench.md) §§2.4, 2.9–2.12

## Context

A developer wants to mirror Right and A into an emulated machine and its
native Rust port, compare the rasters and hear the PCM at each cut. The
port already speaks TPB1 to MCP. Counting one port frame for each emulated
field would drift when the two field rates differ. The Workbench already
orders those cuts exactly. An external program can hang, crash or disagree
about its state and cannot provide native replay evidence.

The wire authority is the linked v1 specification. The existing consumer
is in `crates/top-mcp/src/native.rs:84–199,210–323` and
`crates/top-mcp/src/native/transport.rs:14–68,138–233`. Host contracts are
in `crates/top-host-api/src/lib.rs:97–205`, `crates/top-host-api/src/av.rs:123–171`
and `crates/top-workbench/src/seat.rs:46–75,114–199`. This is a host
mapping with no hardware accuracy claim.

## Decision

1. **Placement.** Allow one unlinked, observation-only external reference
   on a native bench, either the reference of ADR-0079 or this one.
   `top-tpb-seat` implements `CoreSession` and field-only `Seat` directly.
   The host owns the bench, its run guard, routing, holds, release, split
   sound and fault handling. Keep law revision 1. No cables, early starts,
   speculative execution, replay, run-ahead, coordinated saves, rewind or
   bench export. No changes to native eligibility, kernel, families, law,
   MCP or desktop. This step provides the headless adapter. A live host
   must enforce placement and the run restrictions before exposing it.
2. **Trust and wire.** Launch an explicitly selected, trusted executable
   directly with `--topemu-bridge` by default. Resolve its path before
   applying the child directory, arguments and environment. No port library,
   binary, media, shell command or downloader is bundled. The process has
   the user's privileges. Keep the bridge in that child and its pipes
   private. Use binary stdin and stdout, one outstanding TPB1 request, a
   12-byte prefix with little-endian lengths, a 1–4,194,304 byte JSON
   object and 0–67,108,864 payload bytes. Check lengths before allocation.
   Require `hello` with protocol 1 and a cold frame zero. Ignore unknown
   response fields and capability names. No new commands or framing.
3. **Clock and input.** Reduce `fps_num/fps_den` exactly. One successful
   `step` with `frames: 1` advances one seat edge. Check the cumulative
   port count without wrapping. Validate a whole untimed event batch
   before accepting any latch. Bind each configured joypad bit on ports
   0 and 1 to a declared button of the corresponding zero-based player,
   matching ASCII case and sending the declared spelling. Reject unknown
   or ambiguous mappings. Before every credit send a complete `set_input`
   per configured player, including empty sets on release. Only PowerOn
   maps to `reset`. Require count zero, restore initial geometry, discard
   picture and PCM, invalidate old states and reapply held pads on the
   next credit. Keep the seat edge at the reset instant. A sampled reset
   can reach `Seat::admit` without the re-anchoring of `BenchEvent::Reset`
   (`crates/top-workbench/src/bench.rs:552–562,1065–1077`).
4. **Observations.** Validate dimensions and exact payload accounting at
   every cut. Geometry may change. Square pixels, tight top-down `rgb24`
   or straight `rgba32` become native-endian XRGB8888 words (0x00RRGGBB).
   Discard alpha. Decode the remaining bytes as signed little-endian i16
   stereo, left first. Deliver one batch at the fixed advertised rate when
   nonempty. Never pad, resample or infer a sample count. Muting suppresses
   delivery only. The hosted sample index counts delivered pairs across
   loads and resets. With `inspect`, return the port's JSON `data` at a
   parked cut for an absent, text or object query. No memory writes, bus,
   CPU probe, expression evaluation by the host or arbitrary RPC.
5. **State.** Only a peer advertising `state` can service the core's
   same-instance, unmanaged buffer operations outside a running bench.
   Use the existing `save_state` and `load_state` commands. Send only the
   original opaque bytes back to the same process. Bind the host envelope
   to its instance and reset epoch, including the cut, geometry, staged
   pads and cached raster. Check the restored count and dimensions. A
   zero-byte picture selects the saved raster, never a later one. Clear
   pending PCM. No portable state, managed tokens, preservation guarantee
   on failed loads or Workbench checkpoints.
6. **Failure.** A worker owns the pipes. Bound both writes and reads per
   request, including hello and load, and drain stderr concurrently with
   an 8192-byte tail. A well-formed negative reply refuses that request
   without advancing. Never retry a credit automatically. A timeout,
   broken pipe, malformed response or inconsistent cut retires and reaps
   the child. Keep the last validated observations. Report a stopped core
   and a failed bench turn without publishing partial output. On normal
   drop request `shutdown`, allow up to 250 ms, then kill and reap if needed.
7. **Integrity.** The host keeps one guard for the entire run. Refuse
   Hardcore, Ranked and Verify before spawn and at dispatch. Successful
   attachment permanently marks the run and its derivatives non-canonical.
   Carry a machine-altering entry through the ordinary integrity gate even
   after removal. Only a fresh eligible native run can start clean. No
   achievements, account data, submissions, execution profile, manifest,
   digest or TOPM recording. Caller-supplied media, settings and build
   digests identify placement only. Before live use, resolve and retain
   executable, assets, controls, storage, launch profile and both origins
   in a separate diagnostic record. A port name proves no match.

## Consequences

There is no native savestate identity or determinism change. Pipe exchanges
and raster conversion cost time per field. A same-instance buffer may hold
both the complete opaque state and a picture. The transport is private to
the adapter for now. A change to TPB1 must keep both consumers compatible.

## Alternatives considered

- Linking the port into the host would share failures and require a new ABI.
- Driving MCP comparison tools would add a second scheduler and couple the
  seat to a server. Reusing the MAME bootstrap would require ports to
  implement another wire protocol.

## Acceptance tests

Use a media-free child on real pipes. Exercise the Workbench with mirrored
controls, unequal rates, release, reset and failed turns. Check both pixel
formats, changing geometry, variable and empty PCM, inspection, same-instance
suffixes and invalid state boundaries. Exercise missing features, refusals,
bad framing, stale counts, crash and blocked reads and writes. Check all
three claims at launch, dispatch and through the ordinary gate after detach.

## Unverified and open questions

**UNVERIFIED** with a production port or a live desktop bench. Before live
placement qualify each executable's input timing, sample continuity,
fractional clock, state suffixes, read-only inspection, pause and shutdown
behaviour. Measure field latency and memory use with representative rasters
and states. Platform packaging and host integration remain separate work.
