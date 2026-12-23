---
system: mcd
component: "CDD (MiCom) protocol"
question: "What is the complete CDD (MiCom) protocol: full command set, status codes, and the timing of status reports?"
impact: high
impact_note: "every Mega CD disc interaction uses it"
---
# U-0019 — CDD protocol: full command set, status codes, status-report timing

- System: `mcd`
- Component: CDD (MiCom) protocol
- Impact: **high** — every Mega CD disc interaction uses it
- Source keys: see *What the references say* (confidence per `docs/process/CLEAN-ROOM.md`).

## Question

What is the complete CDD (MiCom) protocol: full command set, status codes, and the timing of status reports?

## Why it matters

The CDD sits between the gate array and the CD drive; every seek, play and FMV stream depends on its status timing. The closest official document (X'Eye Technical Manual) reportedly contains commands and error codes but not status codes. Emulator CDD behaviour is reconstructed from BIOS behaviour, not from a protocol spec.

## What the references say

- **docs/research/docs-census.md, §12** — `partial`; status codes and timing undocumented. Evidence: X'Eye technical manual (commands/errors only, per SpritesMind, `single-source`), BIOS disassembly, Genesis Plus GX / BlastEm behaviour.
- **docs/research/docs-census.md, §4.10 and §11 items 2/9** — Mega-CD bulletins #10-#18 are lost; CXP5084 MiCom firmware/docs not located; the X'Eye manuals are owner-acquire items.
- **docs/research/docs-census.md, §6.13/§6.15** — SpritesMind MEGA CD Preservation page is the only public gate-array-to-CD-board link description (`single-source`, partly open questions); DarkMorford BIOS disassembly is reference-only (never vendor).

- **Sega Mega-CD Maintenance Manual (export rev. A), CD-board/host interface section, archived project notes `segaretro-mega-cd-official`** (`official`, damaged OCR of Japanese text; added by R-MCD-CD review 2026-11-30) — describes a 5-byte (10-nibble) CDD↔host exchange over a four-bit bus (DB0–DB3) every 13.3 ms. The handshake uses the IRQ, HSCK (host clock) and CDCK (CD clock) lines, and the connector also carries HOCK and RESET. The per-nibble edge order is only partly legible. A clean scan of this section would settle part of the handshake question without a console.

- **M1e follow-up** ([`crates/top-mcd/src/cdd.rs` §7.1, §13.1](../../crates/top-mcd/src/cdd.rs)) — G, B and A all deliver an all-zero status packet (RS9 = `$F`) until the Sub's first command after reset. They build later packets as replies to commands, not from drive state at every exchange. In a diagnostic build the retail BIOS re-initializes on every INT2 unless the first rule holds. Contract adopted in `crates/top-mcd/src/cdd.rs` §7.1 (`consensus`). The physical packet before the first command remains open here.

## How it could be settled

Document route first: acquire the JVC X'Eye Technical Manual (RG-M10BU no.34) and verify the Software Supplement Materials completeness (docs-census §2.9). Then hardware-lab: logic-analyser capture of the gate-array-to-CD-board link during scripted seeks/plays on MCD1 and MCD2 drives, decoded against the BIOS disassembly. A self-measuring ROM alone cannot observe the internal link.

## Current implementation choice

The authored transport profile uses the MCD2 estimate of 121,600 drive edges to RS0 and 616 per following nibble. IRQ4 is requested at RS7 and captured on the next Sub clock. Strict mode stops on HOCK enable before selecting this phase. Unsupported command/report formats stop with this unknown. Outside strict mode a bad checksum or bad command replaces a closed drive's state with RS0 = 6 or 7 and ends the sector timeline until a stop, seek, pause, resume, scan, track jump or tray command arrives. How long the physical unit reports an error is open: A keeps it until the next transport command, B reports it once and keeps the state underneath.

Pause and resume are accepted in every closed-tray state with a disc, including after a stop ([`crates/top-mcd/src/cdd.rs`, "Pause, resume and scan"](../../crates/top-mcd/src/cdd.rs)). Two parts of that rule stay open: the spin-up time after a stop, which the model leaves out (K `test_cdd.c:282-370` lists 198 status packets for a seek from stopped, `single-source`), and the state the physical drive rests in after a stop (G reports 9, A settles paused, B stays at 0).
