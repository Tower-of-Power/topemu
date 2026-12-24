---
system: zeebo
component: "MP3 decoder"
question: "Which intensity positions of MPEG-2 layer III are illegal, and which bands does intensity stereo cover in a mixed block?"
impact: low
impact_note: "MP3 files at 16, 22.05 and 24 kHz with intensity stereo, which common encoders do not write"
filed_from: "[layer III decoder](../../crates/top-mpeg1-audio/src/layer3.rs) (issue #3179)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5441 — MP3 decoder: intensity stereo of MPEG-2 layer III

- **Question** — In MPEG-2 layer III, which intensity positions are illegal, so that the band is not intensity coded? In a mixed block, which long and short bands does intensity stereo cover?
- **Why it matters** — It decides the left and right level of the upper bands in files at 16, 22.05 and 24 kHz that use intensity stereo. Mono files, plain stereo and MPEG-1 files are not affected. It concerns any system that uses the crate, not only the Zeebo.
- **What the references say** — The text of ISO/IEC 13818-3 is not public and was not read. Three decoders were run on the same streams (`consensus` only where they agree):
  - Current FFmpeg and minimp3 treat the largest value that fits in a scale factor's width as illegal. The older FFmpeg release that was run, and mpg123, do not.
  - The long bands of a mixed block are covered only if all short windows of the right channel are zero. FFmpeg does this, and it agreed in every granule of the streams where all short blocks were mixed. minimp3 differs in mixed blocks.
  - No decoder that was run follows both rules, so two of the eleven test streams match none of them as a whole.
- **How it could be settled** — The text of ISO/IEC 13818-3, or the conformance streams of ISO/IEC 13818-4 with their reference output.
- **Current implementation choice** — Quirks 3 and 4 of `crates/top-mpeg1-audio/src/layer3.rs`: the largest value of the width is illegal, and no long band of a mixed block is covered if any short window has a line that is not zero.
