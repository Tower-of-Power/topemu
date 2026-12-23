---
system: jag
component: "CD drive audio format"
question: "Which drive command does CD_osamp send for 2, 4 and 8 times oversampling?"
impact: low
impact_note: "one call of the open CD BIOS"
filed_from: "[Open CD BIOS](../../firmware/jag-open-cd/README.md) (issue #2338)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3897 — Drive format words for CD oversampling

- **Question** — Which drive command does CD_osamp send for 2, 4 and 8 times oversampling?
- **Why it matters** — A title that asks for oversampled audio gets an error from the open CD BIOS.
- **What the references say** — The call list gives the argument, 0 to 3 for 1 to 8 times. The Butch specification says that the word `$70nn` sets the audio format and that `$7001` is audio without oversampling. It does not give the other values.
- **How it could be settled** — Log the words that a stock CD BIOS sends for each argument.
- **Current implementation choice** — The open CD BIOS accepts 0 and sets `err_flag` for the rest.
