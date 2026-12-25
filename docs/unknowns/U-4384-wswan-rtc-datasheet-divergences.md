---
system: wswan
component: "S-3511A clock"
question: "On WonderSwan Bandai 2003 cartridges, which of the WSdev-documented S-3511A behaviours reflect real silicon vs the datasheet?"
impact: low
impact_note: "only software that depends on immediate POWER clear, command 9 alarm overwrite, alarm hour bit-6 masking, immediate write triggers, or mode-transition latch retention"
filed_from: "[top-wswan](../../crates/top-wswan/src/rtc.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4384 — WSdev vs S-3511A datasheet divergences on WonderSwan

**Question** — On Bandai 2003 WonderSwan cartridges, how do the following five behaviours compare between real silicon and the Seiko S-3511A datasheet?

1. **POWER flag clearing.** WSdev ("Real-Time Clock") describes reading the status register as clearing the power-lost flag immediately. The Seiko S-3511A datasheet (pp. 7, 13, Fig. 13) says reading status reports the latch and resumes voltage sampling, which updates bit 7 at the end of the next mid-second sampling pulse (about 1/2 + 1/64 s into the second).
2. **Command 9 (`0x19` / wire `0x69`).** WSdev says command 9 reads two `0xFF` bytes from the idle line and writes `0xFFFF` to the alarm register. The S-3511A datasheet leaves the INT register write-only (`0x68`), with no documented read command `0x69`.
3. **Alarm hour bit-6 masking.** The earlier WonderSwan model masked `alarm[0] & 0xBF` and `alarm[1] & 0x7F` before matching. The datasheet compares the packed hour (including PM in bit 7) and minute bytes.
4. **Immediate trigger on register writes.** The earlier WonderSwan model re-evaluated alarm and minute interrupt conditions immediately after any command completed. The datasheet triggers alarm and minute interrupts on minute carry (plus the transient zero-time midnight alarm on time-only writes, FAQ 17S35004).
5. **Mode-transition latch retention.** The earlier WonderSwan model retained the latched interrupt when switching between non-frequency, non-disabled modes. `top-s3511a` clears the latch on mode change unless entering minute-edge mode within 10 ms of a minute carry (see U-3541).

**Evidence and confidence.**

- Seiko Instruments, *S-3511A Series datasheet*, pp. 7–13, 27 (`official`, primary source for the chip).
- `WSdev` wiki, "Real-Time Clock" (<https://ws.nesdev.org/wiki/Real-Time_Clock>) and "Bandai 2003" (<https://ws.nesdev.org/wiki/Bandai_2003>) (`single-source (WSdev)`).

**How it could be settled.** Probe a real Bandai 2003 RTC cartridge: read status twice within 10 ms after power loss, issue command `0x19` and observe alarm interrupts, write alarm bytes with bit 6 / bit 7 set, write time to match the alarm, and switch between alarm and minute modes while asserted.

**Current choice.** Follow `top-s3511a` (the Seiko datasheet) for (1), (3), (4) and (5). Keep (2) in the Bandai 2003 wrapper (`top-wswan::rtc::Interface`) by replaying `0x68, 0xFF, 0xFF` when command `0x19` completes.
