---
system: tdo
component: "OperaFS extents"
question: "Which shipped layouts use interleaved bursts, avatar high bits or cache extents?"
impact: medium
impact_note: debugger sector ownership
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1068 — OperaFS interleaving, avatar high bits and cache extents

- **Question** — Which shipped version-1 volumes use interleaved file data, nonzero avatar high bytes or Catapult cache copies, and which Portfolio builds resolve each layout?
- **Why it matters** — Contiguous assumptions can attribute another file's sector to a gap or report a stale cache mapping as the original file extent.
- **What the references say** — The [archived Portfolio file driver](https://github.com/trapexit/portfolio_os/blob/bee7b0c8e4287083c73cb5497b658880c9e7af8e/src/filesystem/FileDriver.c#L724-L805) describes the interleave projection and avatar block mask, with interleave support disabled in that source (official (vendor source)). The [mastering guide](https://3dodev.com/documentation/development/opera/pf25/ppgfldr/smmfldr/cdmfldr/background_and_overview) describes optimized placement (official). See OperaFS notes 2 and 5.
- **How it could be settled** — Inspect the period mastering documentation and layout metadata for legally supplied samples and compare named file offsets with their observed reads. Record image and firmware hashes and a structural summary only.
- **Current implementation choice** — Spec only. Map verified contiguous avatars, mask the runtime flaw byte when converting avatar addresses, and report unqualified interleaving/cache sectors without guessed paths.
