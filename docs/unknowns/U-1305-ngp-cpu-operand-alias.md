---
system: ngp
component: "TLCS-900/H operand aliases"
question: "Which writes win for aliased registers and what traffic occurs for reserved fields?"
impact: medium
impact_note: "affects stack updates and I/O side effects"
---
# U-1305 — TLCS-900/H operand aliases

## Question

Which writes win for aliased registers and what traffic occurs for reserved fields?

## Why it matters

Register overlap can change the next stack address. A discarded I/O read may still acknowledge a device.

## What the references say

Official CPU900H pp.42–46,53,92,119–124,145 define alignment, normal register maps and the unchanged STCF byte. They do not specify every bus access or alias. ares [8] updates the base during address selection and skips invalid A-indexed byte accesses.

Numbers refer to the [CPU spec and pinned references](../../crates/top-tlcs900/src/lib.rs).

## How it could be settled

Compare stack self-push/pop, auto-update with matching destination, invalid step codes, extended odd word codes and byte carry operations with A=7,8,15. Use an external read/write counter and capture register lanes.

## Current implementation choice

Spec only. Use the single-source ares choices in §§2–6. Distinguish invalid operand fields from entirely unassigned opcodes.
