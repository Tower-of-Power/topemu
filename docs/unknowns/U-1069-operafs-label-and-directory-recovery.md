---
system: tdo
component: "OperaFS recovery"
question: "Which alternate labels and directory-copy or empty-directory layouts does stock Portfolio accept?"
impact: medium
impact_note: family probe and debugger
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1069 — OperaFS alternate labels and directory recovery

- **Question** — Which mastering/release families contain noncanonical label placement, empty directory encodings, unusable but active copies, or conflicting replica metadata that stock Portfolio accepts?
- **Why it matters** — The classifier can reject a real volume if it overfits a layout, and a debugger can misattribute sectors if it silently chooses a conflicting directory copy.
- **What the references say** — [Portfolio mount code](https://github.com/trapexit/portfolio_os/blob/bee7b0c8e4287083c73cb5497b658880c9e7af8e/src/filesystem/MountFileSystem.c#L444-L515) probes block zero and defined backup offsets after checking label fields. The [directory reader](https://github.com/trapexit/portfolio_os/blob/bee7b0c8e4287083c73cb5497b658880c9e7af8e/src/filesystem/DirectoryAccess.c#L196-L246) describes ordinary record traversal (official, vendor source). Neither establishes a retail corpus for exceptional layouts. See OperaFS notes 1 and 3.
- **How it could be settled** — Compare mastering documentation and extant volume metadata by hash. Check parser behavior using small synthetic, host-only layouts for empty directories, link terminators and disagreeing label/root copies.
- **Current implementation choice** — Spec only. Require coherent geometry and at least one valid root chain and expose replica provenance. Treat contradictory or unsupported structures as inconclusive for automatic family selection.
