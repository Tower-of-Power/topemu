---
system: md
component: "MD VDP DMA (copy)"
question: "Does a VRAM copy armed with CD4 clear lock the VDP (Exodus, GPGX comment) or just not copy (die model)?"
impact: medium
impact_note: "copy armed with the VRAM-write code"
filed_from: "VDP implementation questions (VDP-Q, prior discussion and reference 164) on 2026-11-30"
---
# U-0300 — VRAM copy armed with CD4 clear: lock-up or no-op?

- System: `md`
- Component: MD VDP DMA (copy)
- Impact: **medium** — a homebrew or a buggy title that arms a copy with the VRAM-write code either freezes the console or silently copies nothing
- Source keys: see *What the references say* (confidence per `docs/process/CLEAN-ROOM.md`).

## Question

Register `$17` selects copy (bits 7–6 = `11`) and the second control word sets CD5 but leaves CD4 clear, for example code `100001` (VRAM write + CD5). What does the VDP do? Possible answers: a hard lock-up that only a power cycle clears; no copy and normal operation afterwards; a stuck DMA-busy flag; something else.

## Why it matters

The documented copy command is code `110000` (CD5 + CD4). Code that reuses its 68k→VRAM command builder for a copy produces `100001`. An emulator that copies anyway (BlastEm, ares, jgenesis) hides the bug. An emulator that freezes breaks the program. prior discussion F4: the crate accepted only the VRAM-write code, which is the wrong gate in both directions.

## What the references say

- **Sega Technical Overview 1.00, p. 45; Address Checker Spec §5.2** — the only documented copy form is CD5 CD4 CD3 CD2 = `1 1 0 0`, CD1 CD0 = `00`. Neither document describes another code. `official` for the documented form only.
- **Exodus (`exodus-linux@07fe89d:Devices/315-5313/S315-5313_General.cpp:2673–2682`)** — "hardware tests have shown" that CD0–CD3 are ignored for copy and that CD4 must be set, "otherwise the VDP locks up hard when the DMA operation is triggered". The emulator itself only leaves a TODO there. Reported `hw-measured`, not re-run.
- **Genesis Plus GX (`2499cd3:core/vdp_ctrl.c:3166–3171`)** — comment: CD4 must be set, "otherwise VDP locks (hard reset needed)". The code then skips the copy. `single-source` comment, which echoes Exodus.
- **BlastEm (`1935a966:vdp.c:1337`)** — TODO "Figure out what happens if CD bit 4 is not set in DMA copy mode". It copies regardless.
- **ares (`1875ec6:ares/md/vdp/dma.cpp`, `DMA::copy`) and jgenesis (`c00da91:vdp.rs`, `progress_vram_copy_dma`)** — copy regardless of the code.
- **Nuked-MD sim (2026-11-30, `crates/top-vdp/src/lib.rs` citation `Nuked-MD sim`)** — three four-byte copies with the display off. Code `110000` made four VRAM writes. Code `100001` made **no** VRAM write. Code `110001` made four. A data-port write after the `100001` copy worked, so the die model did not lock up. The DMA-busy status bit was not sampled. `hw-measured` by die analysis, for the model.

## How it could be settled

A self-measuring ROM on a console: fill a destination with a marker, arm a copy with `100001`, then poll status bit 1 (DMA busy) with a timeout, read the destination back, and write a sentinel to save RAM before and after. Run it on an MD1 (YM7101) and on a later integrated ASIC. A hang leaves only the "before" sentinel. Also probe `100000` (CD5 only) and `110101` to confirm that CD3–CD0 are ignored.

## Current implementation choice

`crates/top-vdp/src/lib.rs` § Copy: the copy needs CD5 and CD4, and CD3–CD0 are ignored. With CD4 clear there is no VRAM write, and the machine records a hardware-lint observation (strict mode may stop). No lock-up is modelled. No hack is registered: the interim follows the die model, the only source that ran this case, and the lint event keeps the divergence visible.
