---
system: psx
component: "CD-ROM controller commands"
question: "What does the controller do after a session or a table of contents entry is not found?"
impact: low
impact_note: "copy protection checks and disc players that ask for further sessions"
filed_from: "[CD-ROM controller specification](../../crates/top-psx-cdc/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4547 — Failed session and table of contents commands

- **Question** — What does the controller do after a session or a table of contents entry is not found?
- **Why it matters** — A program that waits for one error response can miss a second one, or can find the motor stopped.
- **What the references say** — For a disc with one session, `psx-spx` lists two error responses to a request for session 2. For an entry that is not there, it gives an error after about six seconds, a second one when the drive starts again, and then track 1 plays, with the motor off for a moment if the controller was not in audio mode (`doc (psx-spx)`). It gives no times for the second errors. Mednafen does not wait for a missing entry (`single-source (Mednafen)`).
- **How it could be settled** — A hardware test that asks for a missing session and a missing entry, and logs all responses and the status for ten seconds.
- **Current implementation choice** — One error response each. A missing session stops the motor. A missing entry fails after six seconds, with the head at rest at the start of the disc, and track 1 does not play.
