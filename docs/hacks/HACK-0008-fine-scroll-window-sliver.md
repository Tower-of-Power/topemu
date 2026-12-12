# HACK-0008 — Fine-scroll window sliver

- Status: replaced-by-model. See [VDP specification](../specs/md/vdp.md#planes-and-the-window).
- Component: `top-vdp`, `HackId::WindowSliver`.
- Affects: Mode 5 software that exercises this case, independent of title.
- Former symptom with the switch disabled: rendering stops before the affected dot and reports the disabled hypothesis.
- Former interim model: Show the ordinarily fetched plane A pixels at a fine-scrolled window split.
- Evidence needed: Sweep fine scroll at each window boundary and capture the pixels on both sides.
- Unknown: [U-0294](../unknowns/U-0294-md-vdp-fine-scroll-window-sliver.md).
- prior discussion
