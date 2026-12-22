---
system: ngp
component: "BIOS vectors"
question: "What ABI, if any, belongs to slots $03/$0A/$0C/$0F, and how are numeric status/error bits encoded across BIOS revisions?"
impact: low
impact_note: debugger annotation
---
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

The debugger's BIOS-call log (F-NGP-DBG3, `crates/top-session/src/debug/ngp_bios.rs`) applies it as follows.

- It logs `SWI 1` with the number in `RW3`, and a `CALL` from outside the BIOS into a routine that a call-table slot names (the low 24 bits of the entry at `$FFFE00 + 4 × id`). The number of a subroutine call is the slot.
- Two slots that name one routine are told apart by `RW3`. When `RW3` selects neither, the call is dropped rather than guessed.
- A call reached by a jump (a game wrapper that tail-jumps into the BIOS) is not seen. Whether such wrappers exist in retail games, and what return context they leave, is open.
- Results are bank 3 at the matching return, read as the documented register of each named call. Slots with no name report the number and no fields.

The optional HLE BIOS enhancement (`crates/top-ngp/src/hle.rs`, `crates/top-core/src/ngp/hle.rs`, issue #309) records the following provisional choices where the merged specs are silent:

- **Unnamed slots (`$03`, `$0A`, `$0C`, `$0F`) and out-of-range slots (`> $1A`):** return cleanly without modifying registers or memory.
- **Status encodings:** flash calls (`$06`, `$07`, `$08`, `$0D`) and alarm calls (`$09`, `$0B`) return `$00` on success and `$FF` on failure in `RA3`; serial calls follow the S-NGP-SYS §8 single-source disassembly table (`$00` success, `$FF` TX full, `$01` RX empty; `RWA3` count in bits 0–7, overflow/framing/parity/overrun in bits 8–11).
- **RAM interrupt hook table (`$6FB8–$6FFF`):** maps `$6FB8..$6FC4` to `SWI 3..6`, `$6FC8` to `INT0` (alarm), `$6FCC` to `INT4` (VBlank), `$6FD0` to `INT5` (Z80), `$6FD4..$6FE0` to `INTT0..3`, `$6FE4`/`$6FE8` to `INTTX0`/`INTRX0`, and `$6FF0..$6FFC` to `INTTC0..3`. Slot 14 (`$6FEC`) is reserved/unwired and, like all unhooked entries, defaults to a BIOS `RETI` stub.
- **Out-of-spec argument handling (`$04`, `$0E`):** `VECT_INTLVSET` (`$04`) passes `RB3` priority `0..=6` through to the MCU (mapping `>= 7` to `0`/disabled) rather than rejecting level `6` outside the documented `0..=5` range; `VECT_GEMODESET` (`$0E`) treats `RA3 == $00` as K1GE compatibility and any nonzero `RA3` (not only `$10`) as native K2GE mode.
- **Disconnected serial send (`$11`):** `VECT_COMSENDSTART` drains the 64-byte TX ring immediately while no link peer is attached, avoiding hangs in games that poll transmit occupancy.
- **K2GE compatibility palette and system font (`$05`):** boot seeds `$8380–$83FF` with a linear 8-shade greyscale ramp and uses an original clean-room 8×8 ASCII bitmap font for `$A000–$AFFF` rather than stock BIOS artwork.
- **Power-down and resume:** `VECT_SHUTDOWN` (`$00`) and Power `NMI` complete the `$B6=$50` + STOP-mode `HALT` sequence so durable flash saves commit, without implementing stock setup screens, powered-off alarm wake or `$6F84`/`$6F86` resume handshakes (see also U-1332).
