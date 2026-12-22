---
system: sms / gg
component: "VDP power-on"
question: "Which display registers, memory bits, port latches and counters have repeatable cold values before the first firmware write on each revision?"
impact: medium
impact_note: boot state
filed_from: "SMS specs"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-0403 — Cold VDP state before startup software

**Question.** Which display registers, memory bits, port latches and counters have repeatable cold values before the first firmware write on each revision?

**Why it matters.** Direct-cartridge boot and first status/data reads are sensitive to initialization and reset release.

**What the references say.** SMS programming manual p. 18 gives an initialization vector (official). The firmware contribution to those values is unspecified. GG manual pp. 3, 16–17, 21–24 distinguishes reset, indeterminate registers and a CPU/VDP reset race (official). MAME and ares make deterministic but different choices (single-source each). No raw state sweep by revision was found. [Sega SMS manual](https://www.smspower.org/Development/SMSOfficialDocs), [Sega GG manual](https://www.smspower.org/Development/GGOfficialDocs).

**Implementation evidence.** [`ref: mamedev/mame@14a711c3e117:src/devices/video/315_5124.cpp:2050-2076`](https://github.com/mamedev/mame/blob/14a711c3e117de935c521f6d4645c94fc03bbfc4/src/devices/video/315_5124.cpp#L2050-L2076), [`ref: ares-emulator/ares@99a40a486770:ares/ms/vdp/vdp.cpp:199-215`](https://github.com/ares-emulator/ares/blob/99a40a48677075c4b6b120ef69c656fe48fbed98/ares/ms/vdp/vdp.cpp#L199-L215).

**How to settle it.** Use an own-code boot fixture with the first CPU writes under observation. Infer write-only registers from output and table addressing, read VRAM and buffer separately, and inspect colour output to infer CRAM. Repeat cold starts and warm resets on each board. Publish stable masks and counts rather than dumps.

**Current implementation choice.** For firmware boot, zero-fill unspecified memory and latches and apply documented GG register resets, using $01 as the explicit GG demo seed for RA. Sega says “1” on p. 24 without specifying the full byte. Firmware subsequently programs the VDP. For direct SMS boot use the listed SMS software vector. These are deterministic seeds. `VDP specification` (`crates/top-vdp/src/sms/mod.rs`).

At BIOS entry PROFILES1 clears R0–R9, VRAM and CRAM. It seeds RA and the running count together ($00 SMS, $01 GG) and begins at line 0, dot 0. First status has idle low bits ($1F SMS, $10 GG). Test these seeds before the first firmware VDP access on each revision. `System §3.3` (`crates/top-core/src/sms/bios.rs`).
