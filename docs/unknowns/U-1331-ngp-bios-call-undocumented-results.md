# U-1331 — BIOS vectors

## Question

What ABI, if any, belongs to slots $03/$0A/$0C/$0F, and how are numeric status/error bits encoded across BIOS revisions?

## Why it matters

Calling conventions can be inferred incorrectly if the debugger labels undocumented aliases or interprets a reserved register as an error code.

## What the references say

SNK System Call and Serial Communication manuals document named calls and symbolic results. ares `cpu/debugger.cpp:41–164` leaves those four slots unnamed. No-Intro BIOS inspection found a time-record validator at $03, a substantial routine at $0C, and a null beta $0F. The World Color $0A target and the two examined retail $0F targets return immediately. English mono $0A touches display control. Mednafen `bios.cpp:189–216` and `biosHLE.cpp:241–625` provide HLE status behavior, which is not sufficient to validate every retail result. The [system spec](../../crates/top-core/src/ngp/mod.rs) pins the reference revisions.

## How it could be settled

Trace known calls with synthetic valid and invalid buffers and cross-reference the official SYSTEM.INC definitions if located. Analyze the unnamed slots per SHA-1 and distinguish shared targets from valid selectors.

## Current implementation choice

Log named calls with documented arguments and raw results. Identify the other slots by number.
