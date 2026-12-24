---
system: zeebo
component: "Audio"
question: "What are the sample-level rules of the audio path: the MIDI wavetable and envelopes, the CMX and PMD players, sample-rate conversion, mixing, the 3D audio effects?"
impact: high
impact_note: "every game with sequenced music; integrity modes"
filed_from: "[hardware research](../research/zeebo/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5440 — Audio: audio synthesis and mixing

- **Question** — What are the sample-level rules of the audio path: the MIDI wavetable and envelopes, the CMX and PMD players, sample-rate conversion, mixing, the 3D audio effects?
- **Why it matters** — Every game with sequenced music; integrity modes.
- **What the references say** — The developer guide gives the formats, a 72-voice limit, a 512 kB wavetable at 44 kHz, the concurrency rules and the decoder allocation rule. The synthesiser runs in the DSP and is not documented. The file formats themselves are specified: see [audio formats](../research/zeebo/audio-formats.md). Two gaps remain there: whether the console's PMD files follow the published CMF draft, and how that draft frames ADPCM blocks and orders octets.
- **How it could be settled** — Recordings from a console for a probe set; the public format specifications for the sequenced formats.
- **Current implementation choice** — Specified formats are decoded to their specifications. Sequenced music uses our own synthesiser with a free wavetable, declared as a substitution in the integrity modes.
