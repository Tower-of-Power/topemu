---
system: md
component: "Z80 silicon variant"
question: "Which Z80 die is inside later MD ASICs and the unlisted MD2 alternates, and do SCF/CCF, LD A,I PF and OUT (C),0 differ there?"
impact: medium
impact_note: "flag-exact homebrew and ZEXALL-on-hardware"
filed_from: "MD specs and ADR-0002 on 2026-11-29"
---
# U-0094 — Which Z80 die is on each remaining Mega Drive board

- System: `md`
- Component: Z80 silicon variant
- Impact: **medium** — three flag and value edges; ZEXALL-on-hardware and flag-exact homebrew
- Source keys: see *What the references say* (confidence per `docs/process/CLEAN-ROOM.md`).

## Question

Which Z80 die sits inside the later all-in-one ASICs, and which alternate discrete parts (if any) were fitted on boards the Console5 photo lists do not name? On those parts, do `SCF`/`CCF` Y/X, the `LD A,I` / `LD A,R` `PF` glitch, and the `OUT (C),0` value differ from the Zilog NMOS and Zilog CMOS rules?

The discrete CPUs named in `crates/top-z80/src/lib.rs` §20 D-3 are no longer this question. This entry stays open for the gaps below.

## Why it matters

The three edges are programmer-visible. A core that ships one Z80 for every board will fail a ZEXALL run on the board whose part is the other vendor, or it will "fix" a driver that was written against the part Sega actually fitted. Open-bus bytes per board stay in [U-0012](U-0012-md-board-revision-fingerprint-behaviours.md) and [U-0095](U-0095-md-z80-open-bus-exact-byte.md). This entry is which die remains unnamed, and the flag/value consequences of those unnamed dies.

## What the references say

- **crates/top-z80/src/alu.rs §3.3 and §20 D-1** — Zilog NMOS and Zilog CMOS use the Q rule (pattern A): if the previous instruction modified flags, Y and X come from `A`; otherwise they are the old Y/X OR-ed with `A`. David Banks, *Undocumented Flags* (<https://github.com/hoglet67/Z80Decoder/wiki/Undocumented-Flags>), verified that on Zilog NMOS and second-sources. Patrik Rak, 2012, <https://www.worldofspectrum.org/forums/discussion/41704/scf-ccf-flags-new-discovery>. ZjoyKiLer, stardot Z80 Protocol Decoder thread, 2024 (<https://stardot.org.uk/forums/viewtopic.php?t=15464>): Zilog NMOS and Zilog CMOS match, and NEC NMOS always copies Y from bit 5 of `A` and X from bit 3 of `A`, so `Q` is ignored. A 2024 report on three ST `Z84C00AB6` parts says they follow the Zilog Q rule and still have the NMOS `LD A,I`/`LD A,R` PF-clear-on-interrupt bug, while `OUT (C),0` is 255 like Zilog CMOS. The Undocumented Flags page still shows an ST CMOS formula Banks later called a transcription error; do not implement it. A 2018 aside that Y/X can sometimes be unstable on every vendor is not a model. Confidence of the two stable rules: `hw-measured` on the parts those reports name, not on a Mega Drive. The MAME TODO quoted by Genesis Plus GX (`2499cd3:core/z80/z80.c:27-30`), NEC as `(F&A)&$28`, is not the measured NEC rule. jgenesis (`c00da91`) preserves X/Y. Both are withdrawn as models.
- **crates/top-z80/src/lib.rs §20 D-3** — Console5 TechWiki, retrieved 2026-11-30 (<https://console5.com/wiki/Mega_Drive_/_Genesis>, <https://console5.com/wiki/Mega_Drive_II_/_Genesis_2>). `Z08400` is Zilog NMOS and `Z84C00` is Zilog CMOS (Zilog product numbering; cpu-world lists `Z0840004PSC` as NMOS, 4 MHz, DIP-40). Named discrete parts:

  | Board | Listed CPU |
  |---|---|
  | MD1 USA VA2 IC6, VA3 (837-7071) IC6 | `Z0840004PSC` (Zilog NMOS) |
  | MD1 USA VA6 (315-5483) IC6, VA7 (171-6217-11) IC4 | printed `Z08400044PSC` |
  | MD2 VA1.8 USA, VA1.8 PAL, VA2.3 USA, VA3 IC4; Nomad 837-11864 IC5 | `Z84C0006FEC` (Zilog CMOS) |

  The catalog 4 MHz NMOS DIP is `Z0840004PSC`. The extra digit on `Z08400044PSC` was not resolved. Both strings are the Z08400 family, not Z84C00. Nuked-MD's NMOS target for an FC1004-era board (about MD1 VA7) agrees with that family. Confidence of the photo strings: `single-source` (Console5). Confidence that Zilog NMOS and Zilog CMOS share pattern A: `hw-measured` on the non-MD parts in D-1, not on these boards.
- **Still unnamed.** Yamaha FJ3002 `315-5960` (MD2 VA4) and `FQ8007` `315-6123` include the Z80. The die vendor inside the ASIC is not on the photo lists. A repair wiki's note of Sega's MD2 service manual names Toshiba `TMPZ84C00AU-6` or NEC `μPD9033GB` (Sega `315-5676`) as alternate IC4 parts on some PAL and RGB boards. That manual was not opened. `μPD9033` is not a `μPD780`, so the D780C `SCF`/`CCF` rule does not transfer. Confidence: `single-source` for the existence of the note, `unknown` for the boards. NEC `D780C-1` is on Master System board 837-6067 IC1 (<https://console5.com/wiki/Sega_Master_System>), not in the Mega Drive lists. Do not model a D780C on a Mega Drive from the SMS part. Sharp LH0080 and GoldStar were not found on an MD board list.
- **Special reset.** Stevenson's MTX set (Zilog, Mostek, SGS, NMOS and CMOS) did not include NEC. If a Mega Drive board is ever shown to have an NEC CPU, whether that CPU's special reset matches §1.2 is unmeasured. It is not a reason to reopen the Zilog rule.
- **crates/top-z80/src/lib.rs §20 D-4** — ares's header comment says CMOS=`$00` / NMOS=`$FF` for `OUT (C),0`; the executing code and MAME agree on NMOS=`$00` / CMOS=`$FF`. That comment contradiction is resolved by the spec. It is not a second hardware measurement. CMOS versus NMOS still flips A-10 and A-13. The ST CMOS report that a CMOS part can keep the NMOS PF bug is a lead for A-10's vendor scope, not a change to the Z84C00 default.

## How it could be settled

Package photos, one per remaining board, naming the Z80 or the ASIC. For `Z08400044PSC`, a photo clear enough to decide whether the extra digit is print or a different ordering code. Open the MD2 service manual the repair wiki cites, instead of citing the wiki. If a photo shows `TMPZ84C00`, `μPD9033`, or an NEC `D780C` on a Mega Drive, run the E-series flag probes (ZEXALL-class `SCF`/`CCF`, `LD A,I` with IFF changing under the instruction, `OUT (C),0`) on that board and store the results in save RAM. Do not close this entry from the Console5 Zilog rows, and do not close it from Nuked-MD's default.

## Current implementation choice

none yet (no emulation code exists in this repository; no hack is registered for this behaviour).

Spec interim (`crates/top-z80/src/lib.rs` §20 D-1 and D-3): pattern A, and the NMOS A-10/A-13 defaults, on every board whose listed CPU is a Z08400. Pattern A, and the CMOS A-10/A-13 defaults, on every board whose listed CPU is a `Z84C0006FEC`. Expose NEC always-from-`A` as a variant. Do not ship the MAME AND formula or jgenesis's preserve-X/Y behaviour as that variant. Do not model an NEC D780C on a Mega Drive from the Master System part. The ASIC dies and the unopened service-manual alternates stay open here.
