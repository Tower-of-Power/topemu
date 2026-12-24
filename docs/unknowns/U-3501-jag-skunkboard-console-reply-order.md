---
system: jag
component: "Skunkboard console services"
question: "Does the host free the buffer of a request before or after it writes the reply into the other buffer, and what does it put there when a line of input is refused?"
impact: resolved
impact_note: "answered by the published host tool and program library"
filed_from: "[host side](../../crates/top-cart/src/skunkboard/console.rs) (issue #2713)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3501 — Skunkboard console reply order

- **Question** — Does the host free the buffer of a request before or after it writes the reply into the other buffer, and what does it put there when a line of input is refused?
- **Why it matters** — A program that watches the wrong buffer first could take the free mark for an answer, or wait forever.
- **What the references say** — Settled. The host tool frees the request first and writes the reply afterwards. It then waits until the program writes 0 to the state of the reply, and only then frees that buffer too. A refused line of input is an empty string with its 0, length 1 (`tursilion/skunk_jcp@eeded0ed2aee2fac3a3c19090539fe06c025d6cf`, `jcp/jcp.c:1484-1580`, `:1645-1700`; `jcp/skunk.s:245-315`, `official`).
- **How it could be settled** — Nothing is left to settle.
- **Current implementation choice** — As the tool does, in `skunkboard::console`.
