---
system: psx
component: "memory control"
question: "How many system clocks does one bus access take in each region, for each access width, for the first and for the following accesses of a sequence?"
impact: high
impact_note: "instruction timing of the Exact profile"
filed_from: "[Memory control specification](../../crates/top-psx/src/memctl.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4501 — Bus access time per region

- **Question** — How many system clocks does one bus access take in each region, for each access width, for the first and for the following accesses of a sequence? The delay and size registers hold write and read delays and four optional periods whose lengths come from the common delay register. How these add up is only partly documented, and the cost of an instruction-cache refill from RAM or ROM is not given as a number.
- **Why it matters** — Every instruction fetched outside the cache and every device access is timed by this. Titles that count loops against a timer or the vertical blank see the difference.
- **What the references say** — The community specification (`psx-spx`, "Memory Control") describes the fields and gives a formula it marks "somewhat like so". The formula contradicts the same page: with all sixteen low bits of a delay register zero, the text says a byte access takes three clocks and the formula gives six. It has no term for the hold period. The page adds 0 to 4 clocks for code in uncached RAM without a rule. `doc (psx-spx)`, low confidence.
- **How it could be settled** — A test program that times a fixed number of accesses per region against a free-running timer, run on a console, for each delay setting.
- **Current implementation choice** — `AccessTime` in the memory control module follows the published formula for the six external regions. A recovery length of zero adds nothing. The extra clocks for uncached code, RAM timing and cache refills are not computed.
