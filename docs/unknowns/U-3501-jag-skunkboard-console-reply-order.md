---
system: jag
component: "Skunkboard console services"
question: "Does the host free the buffer of a request before or after it writes the reply into the other buffer, and what does it put there when a line of input is refused?"
impact: low
impact_note: "programs that read text or files from a host through a Skunkboard"
filed_from: "[host side](../../crates/top-cart/src/skunkboard/console.rs) (issue #2713)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3501 — Skunkboard console reply order

- **Question** — Does the host free the buffer of a request before or after it writes the reply into the other buffer, and what does it put there when a line of input is refused?
- **Why it matters** — A program that watches the wrong buffer first could take the free mark for an answer, or wait forever.
- **What the references say** — The board's notes say that a reply comes in the other buffer, and that a file block of length 0 reports an error. They do not give the order of the two writes, nor a refusal for a line of text.
- **How it could be settled** — A specification author, who may read the published host tool, checks the order there. A program on a real board can record both states while a request is open.
- **Current implementation choice** — In `skunkboard::console`: the request's buffer is freed first and the reply follows, with a length of 0 for no answer.
