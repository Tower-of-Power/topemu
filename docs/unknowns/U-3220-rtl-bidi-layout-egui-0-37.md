---
system: all
component: interface / translation
question: "Can egui 0.37 lay out right-to-left and mixed-direction text (UAX #9 reordering, Arabic shaping, mirrored containers)? Right-to-left locales stay out of scope until it can."
impact: low
impact_note: "low today, high for any right-to-left locale"
filed_from: "UX-B5 (#1043, epic #1031) on 2026-12-20: right-to-left and bidirectional layout in egui 0.37 ([ADR-0023](../adr/0023-i18n-fluent.md) §7)"
---
# U-3220 — Right-to-left and bidirectional text layout in egui 0.37

- System: `all`
- Component: interface / translation (`top-i18n`, `top-ui`)
- Status: **Open** (filed 2026-12-20 by UX-B5, issue #1043, epic #1031)
- Impact: **low** today, **high** for any right-to-left locale — gates
  Arabic, Hebrew, Persian and Urdu interface catalogues

## Question

Can the desktop and living-room interfaces lay out right-to-left text, and
mixed left-to-right / right-to-left text, correctly on egui 0.37? In
particular:

1. Does egui 0.37 reorder a mixed-direction line by the Unicode
   Bidirectional Algorithm (UAX #9), so that an Arabic sentence with an
   English game title or a number inside it reads in the right order?
2. Does it shape Arabic joining forms (initial, medial, final, isolated)
   and lam-alef ligatures, or only map code points to their default glyphs?
3. Can containers mirror: panels, menus, the sidebar, toolbars, sliders,
   progress bars and text cursors placed from the right edge?
4. What happens to the FSI/PDI isolation marks (U+2068/U+2069) Fluent puts
   around placeables, if `top-i18n` turned isolation back on for a
   right-to-left locale?

## Why it matters

ADR-0023 makes the interface translatable, and UX-B5 (#1043) ships the
first non-Latin script (`ja`). The next requests are likely to include
right-to-left languages. A catalogue that passes every gate in
`crates/top-i18n/src/gate.rs` (parity, plurals, glossary, glyph coverage)
would still draw unreadable text if the toolkit lays out every line left to
right: letters in the wrong order, numbers and Latin titles in the wrong
place, punctuation on the wrong side, and controls that point the wrong way.
None of the current checks can see that.

## What the references say

- **ADR-0023 §7** (`docs/adr/0023-i18n-fluent.md:127-134`, confidence
  high, project decision): bidi isolation is off for every bundle because
  "egui 0.37 has no bidirectional layout"; revisit when a right-to-left
  locale is planned, which "also needs bidi layout in the toolkit".
- **`top-i18n` crate documentation, quirk 1**
  (`crates/top-i18n/src/lib.rs`, confidence high): isolation is off so the
  marks do not reach `AccessKit` names and glyph checks as invisible
  characters.
- **egui 0.37 text layout** (`epaint` `text::layout`, confidence medium,
  read from the API and observed behaviour, not from a written statement):
  a galley is built by placing glyphs left to right in logical order, row
  by row, with line breaking on the logical sequence. There is no bidi
  run resolution, no visual reordering and no right-to-left alignment mode
  for `Ui` layouts beyond right-aligned left-to-right text. Whether a
  future egui release adds a shaping backend with bidi support is not
  settled here.
- **Unicode UAX #9, the Bidirectional Algorithm**
  (<https://www.unicode.org/reports/tr9/>, confidence high): the reordering
  a conforming renderer must apply; it is a layout step, not something a
  catalogue can encode.
- **Project Fluent guide, "Bidirectionality"**
  (<https://projectfluent.org/fluent/guide/>, confidence high): Fluent
  isolates placeables with FSI/PDI so a renderer that implements UAX #9
  keeps them in place; it does not reorder text itself.

## How it could be settled

1. A fixed-font rendering test in `crates/top-ui/tests/` (next to
   `i18n_scripts.rs`) that lays out a mixed Arabic/Latin string with a
   bundled Arabic-capable font and compares glyph x positions against the
   UAX #9 visual order. On egui 0.37 it is expected to fail.
2. Check each egui release note and `epaint` text pipeline for bidi
   support (for example a `parley`/`swash`-style shaping backend) and
   re-run that test when the workspace upgrades egui.
3. A design review of which surfaces must mirror (sidebar side, toolbar
   order, slider direction, Living room focus movement) before any
   right-to-left catalogue is accepted.

## Current implementation choice

Right-to-left locales are **out of scope**. `top-i18n` keeps bidi isolation
off (ADR-0023 §7), the installed catalogues are left-to-right only
(`en-US`, `pt-BR`, `es`, `ja`, `de`), and the glyph gate does not cover
Arabic or Hebrew. No catalogue in a right-to-left language is accepted
until the toolkit lays out bidirectional text and this unknown is settled.
Not a hack: nothing is emulated or approximated meanwhile.
