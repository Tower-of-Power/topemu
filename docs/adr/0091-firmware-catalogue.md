<!-- SPDX-License-Identifier: MPL-2.0 -->
# ADR-0091 — Firmware sets, revisions and one start rule

- Status: Accepted, 2026-12-28, by the architecture guardian under the owner's delegation
- Date: 2026-12-28
- Deciders: the architecture guardian under the owner's delegation
- Inputs: #3401, #3062 T14, [ADR-0005 §8](0005-presentation-enhancement-integrity.md),
  [CD32 D7](../research/cd32/plan.md), [N-Gage gap 5](../research/ngage/plan.md),
  [Pippin D6](../research/pippin/plan.md), [PlayStation D8](../research/psx/plan.md)

## Context

A folder with three Pippin 1.0 lanes and a complete 1.3 image cannot supply
a requested 1.0 board. Picking the first file of the right size, or the
first recognised file for each role independently, can hide the missing lane
or assemble a board that never existed. The current Pippin reader already
protects against this. Other families need the same guarantee.

These are observations of the repository at `ec563a414`, with high confidence
about the software contract. They make no new claims about hardware.

| Existing constraint | Evidence |
| --- | --- |
| One or four files, in board order, with an explicit ROM choice | `crates/top-content/src/firmware/pippin.rs:76-128`, `crates/top-runtime/src/family/pippin.rs:255` |
| Two chips with alternatives for the first, or three distinct 32X roles | `crates/top-content/src/firmware/channelf.rs:9-39`, `crates/top-content/src/firmware.rs:1557-1583` |
| Marty validates a board set before opening saves. Neo Geo normalises bytes after identification | `crates/top-runtime/src/family/marty.rs:287-309`, `crates/top-content/src/firmware/neogeo.rs:165-180,1103-1111,1151` |
| CD-i has system, cartridge and controller images. 3DO distinguishes stock and opt-in classes | `crates/top-cdi/src/firmware.rs:15-55`, `crates/top-content/src/firmware/tdo.rs:685-725` |
| PlayStation ranks revisions by sales region. Saturn uses a model. Dreamcast shares boot images across regions | `crates/top-content/src/firmware/psx.rs:37-79`, `crates/top-runtime/src/saturn.rs:113-128`, `crates/top-content/src/firmware/dc.rs:2-16` |
| Odyssey² needs the 8048 program. Neo Geo Pocket's BIOS is bus-visible at 0xff0000–0xffffff, so it does not cover that case | `crates/top-content/src/firmware/odyssey2.rs:4-13`, `crates/top-core/src/ngp/board.rs:299` |

## Decision

1. **The family declares complete alternatives.** In
   `top_content::firmware::catalogue`, a set belongs to one exact machine,
   hardware model, region, class and revision. Use stable keys. A family
   maps aliases or shared regions to a common key before lookup. There is
   no wildcard. Declare each compatible combination once, in preference
   order, reusing authoritative family digests. Validate all sets for the
   target before selection. Each role names a required or optional part
   and lists its accepted nonempty images in preference order. Report
   the actual match. Use these alternatives for independent controller
   revisions and byte-order aliases (see `crates/top-marty/src/firmware.rs:228-243`
   and `crates/top-content/src/firmware/ngcd.rs:30-42`). Put constraints
   between roles in separate sets.

   A processor-internal role names the processor and needs no bus address.
   Coupled expansions such as CD-i's cartridge or Odyssey²'s Voice have
   a separate fitted hardware configuration with both halves required.
   Independent optional roles would allow a half-populated expansion.
   The family owns assembly, byte order, configuration and machine inputs.

2. **Measure before choosing.** Use raw byte count and SHA-1 for a file.
   The inventory scans loose files and bounded ZIP members through
   `firmware::images::visit` (`crates/top-content/src/firmware/images.rs:72-118`).
   Ignore unrelated discoveries. A file explicitly assigned to a role
   overrides discovery for that role, including an optional role. Refuse a
   mismatch or unknown assignment. Surface errors opening the folder or
   reading explicit choices. Discovery skips unreadable files and damaged
   members under the visitor's existing limits.
   Keep paths outside the resolver and verify again if reopening a file.
   A hash identifies content here and makes no authenticity claim.

3. **A system package is one image.** A family importer supplies unique
   nonempty canonical UTF-8 member keys and bytes, independent of host paths
   and archive order. Sort by key bytes. Feed SHA-1 the ASCII domain
   `top-firmware-package-v1` followed by a zero byte, then for every member
   the key length, key, payload length and payload. Lengths are unsigned
   64-bit little-endian byte counts. Compare as a package with the sum of
   payload lengths. Reject zero total payload and duplicate keys. This scheme
   is local to discovery. Existing system image and content hashes stay
   under their own contracts.

4. **Require firmware by default** (#3062, #3401). An automatic request
   considers stock sets only. A specific choice pins class and revision,
   including any open replacement. Use a named explicit-only class for
   special models, prototypes or third-party images requiring opt-in
   (`crates/top-content/src/firmware.rs:105-110`). Preserve the family's
   restrictions on their use. Open firmware needs its own verified
   bytes and explicit opt-in under ADR-0005 §8. It never authorises an
   empty start. Do not synthesise HLE or substitute a different revision.
   PlayStation, Saturn and Dreamcast require firmware. Proposals in N64 D9
   and WonderSwan D6 alone provide no proof. A machine designed without
   firmware belongs to #3417.

   Select the first eligible set satisfying every required role and every
   explicit assignment. Include matching optional roles in declaration
   order. Only an all-optional stock set with a reviewed family plan
   citation proving that exact start can yield no images. Defer that
   result until every eligible set with images has failed. Never take it
   for an explicit choice or assignment. Reviewers verify the proof. A
   nonblank string alone cannot establish hardware behaviour.

5. **Fail before publishing a session or touching saves.** Report an
   unsupported selection, invalid catalogue, missing role, mismatched
   assignment or incompatible revisions. Preserve the target, revision
   and relevant role and image facts without paths. Keep the requested
   choice separate from the candidate being diagnosed. To identify a split
   set, consider all revisions and classes of this target, even for a pin.
   At least one required part must match the candidate. All its remaining
   required roles must have evidence elsewhere, with no single row able
   to account for the combination. Evidence never grants eligibility.

   Prefer rows accepting all assignments. Report a split set before a
   simple absence, then a mismatch before an unknown role. Check mismatches
   in board order. Within the same failure category prefer more matched
   roles for split or missing sets, or more recognised assignment keys
   for rejected assignments. Break ties in catalogue order.

   The desktop should translate one message naming machine, model, region,
   revision and role, for example “Pippin
   Atmark (Japan) needs lane 4 for ROM 1.0.” Keep per-disc facts in #3379.

## Consequences

Resolution uses only declared order and measured content. Discovery hashes
each candidate once and stores metadata. Package sorting costs O(n log n)
for n members. Nothing runs in a machine loop. Savestate, movie and content
identities are unchanged. Existing launchers retain their own selection and
integrity checks until a family migrates with parity tests.

## Alternatives considered

- Extending `Slot` with more sizes still leaves cross-role compatibility
  and package identity implicit.
- Treating each directory as a set makes a rename or archive repack affect
  selection and prevents sharing identical images across rows.
- Falling back to an open image or a firmware-free start on lookup failure
  would silently change the machine and violate the start rule.

## Acceptance tests

`crates/top-content/src/firmware/catalogue/tests.rs` exercises synthetic
images, discovery order, revision pins, regional and hardware constraints,
incompatible parts, optional and internal roles, proof requirements, explicit
replacements and package framing. A family migration must also compare
existing launch identities and verify the desktop diagnostic for that family.

## Unverified and open questions

**UNVERIFIED** with external media. Family migrations, the desktop translation
and N-Gage's mapping from package contents to canonical keys remain future
work. No firmware-free family start is approved here.
