---
system: a2600
component: "6507 power-on state"
question: "What do A, X, Y, P and S hold at power-on on a real 6507, before the reset sequence steps S down three times?"
impact: medium
impact_note: "a game that never sets S pushes wherever it points"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1406 — 6507 registers at power-on

- **Question** — What do A, X, Y, P and S hold on a real 6507 when the power comes on, and how much do they change between chips and power cycles?
- **Why it matters** — The reset sequence does not load S. It makes three stack cycles with the writes suppressed, so S ends three below its power-on value. A program that never runs `TXS` keeps that value. Page 1 mirrors page 0 on the 2600, so a push with S below $80 writes a TIA register.
- **Evidence** — The title of Centipede (SHA-1 `0b5914bc1526a9beaf54d7fd11408175cd8fcc72`) never sets S, and uses `PLA` and `PHA` pairs as delays. With S = $42 at the first instruction, a push writes $0143, a mirror of RSYNC, twice in each field. The lines restart early and the title is drawn out of place. With S from $80 up the pushes land in RAM and the title is correct. The game was sold in large numbers and is not known for a broken title, so the real value is most likely in $80..$FF (inference, medium). Stella shows the correct title from its own power-on value.
- **How it could be settled** — A test ROM that stores the five registers as its first instructions, run on several consoles with repeated power cycles.
- **Current implementation choice** — S powers on at $00, so that the program starts with S = $FD, the value that is usual for the 6502 family. A, X, Y and P come from the durable seed of the session.
