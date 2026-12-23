---
system: md
component: "MD VDP display"
question: "What happens when display enable or width changes mid-line?"
impact: medium
impact_note: "transitional pixels and VRAM accesses, HACK-0004"
---
# U-0292 — Mid-line display transition

The exact mid-line display transition behaviour remains unresolved for Mode 5 software that exercises it. See the VDP spec (`crates/top-vdp/src/lib.rs`) and the part 2 review. Confidence in the interim choice is `unknown`.

What is known (2026-12-22, issue #188, Nuked-MD static, `crates/top-vdp/src/lib.rs` reference 22; die analysis by static trace, not simulated):

- Display enable acts on two paths. The slot decoder and status bit 3 use the register bit at once. The layer selector sees it only after an eleven-stage shift register clocked once per pixel, so the picture blanks and returns later than the fetches do.
- H40 select enters the horizontal counter's decoder directly, with no line latch. A mid-line change can therefore miss or repeat a counter event. That agrees with the skips and double steps Kabuto measured. The result for each position is not known.
- ares latches the width once per line, and applies display enable per slot with a wait for an empty FIFO when turning on. Genesis Plus GX blanks from the write position and halves the sprite pixel budget when the display returns late in horizontal blank. Its comment says that amount is not exact.

The cores disagree, so none is adopted as the transition contract.

## How it could be settled

Use a striped plane, an opaque sprite row and a fixed backdrop in H40 and H32. Aim one write per frame with the HV counter and move it two pixels per frame across the whole line, blanking included.

1. `$01` bit 6 off, then on, as two sweeps. Capture RGB and sync, and VRAM RAS/CAS. Record the first blanked pixel, the first restored pixel and the first changed fetch slot. The predicted distance between register change and pixel change is constant across the active area.
2. `$0C` bits 0 and 7 together, then bit 7 alone, in both directions. Record line length, HV counter values on the next line, sprite count and any changed VRAM bytes.
3. Repeat each sweep with an empty FIFO and with four queued VRAM words.

Run it on an MD1 and on an integrated ASIC. Save RAM can hold the HV and status halves; the pixel half needs a capture.

Current implementation choice: [HACK-0004](../hacks/HACK-0004-mid-line-display-transition.md). Apply the new enable and width immediately until the next H slot, omitting transitional leakage and corruption. Only report this on picture or border lines. A debug-register write while the raster runs is reported the same way.
