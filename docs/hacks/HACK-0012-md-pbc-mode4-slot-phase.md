# HACK-0012 — MD Mode 4 PBC slot phase

- Status: active, enabled by default for PBC
- Affects: Power Base Converter software using MD Mode 4
- Component: `top-vdp`, `HackId::PbcMode4SlotPhase`
- Symptom without the hack: strict execution stops before the first Mode 4 dot and reports HACK-0012.
- What the hack does: rotate the measured relative active-line blocks with slot 14 at d=295, reuse the schedule on the pre-active line, and allow every two-dot slot on other lines and with display disabled. Apply one queued byte per eligible slot strictly after its strobe. The emulator stops the device if a strobe would exceed the 512-entry queue. Both the capacity and the stop are project choices. Hardware overrun behavior remains unknown ([U-0400](../unknowns/U-0400-sms-vdp-access-overrun.md)).
- Hypothesis about the real hardware behaviour: the SMS sync-to-pixel phase is applicable to the MD Mode 4 capture. The pre-active schedule, blanking service, mid-line transitions and slot-to-pixel commit phase still need hardware confirmation.
- Evidence that would settle it: sweep buffered VRAM reads, SAT writes and visible CRAM writes across slots while capturing VRAM, /WAIT, Z80 strobes and sync on MD1 and MD2 hosts with the original converter, including PAL. Check for overrun under sustained transfer pressure and observe whether SAT and pattern fetches continue while the display is disabled.
- References: [PBC timing](../specs/sms/pbc.md#timing-and-clocks), [Genesis relative slot trace](../specs/sms/vdp.md#vram-and-cram-service-time), [U-0002](../unknowns/U-0002-md-vdp-slot-schedule-all-modes.md), [U-0503](../unknowns/U-0503-pbc-bus-timing.md)
- prior discussion
