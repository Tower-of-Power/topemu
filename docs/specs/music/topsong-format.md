<!-- SPDX-License-Identifier: MPL-2.0 -->
# Spec — .topsong project format

- Status: M14-0 design. M14-3 freezes the schema, limits and golden fixtures.
- Authority: [ADR-0018 D6](../../adr/0018-music-editor.md#d6--three-versions)

## Layout and header

A project is one diffable UTF-8 TOML file. The root header contains
`version` (schema), `engine` (tracker semantics), and `render_profile`
(clocks, variant, reset and phase, mix projection and export resampler).
A project selects one system target. Changing the target is an explicit
conversion with a report of losses. Shared instrument and sample tables
are keyed by stable IDs. Subsong tables contain timing and groove data,
an ordered matrix of pattern references, and per-channel patterns keyed
by stable ID. A pattern stores an ordered array of tracker row strings.
Repeated references on one channel resolve to the same pattern.

The exact TOML table and field names beyond the three header keys, their
types, defaults and required keys are pending M14-3. Reject duplicate
IDs, dangling references and values outside the declared target's ranges.

## Tracker rows

The plan's example is `"C-4 01 40 A04"`. This draft EBNF spells out the
shape for fixtures. Confirm placeholder spellings, accepted whitespace
and effect-code width in M14-3 before publishing v1.

```ebnf
row        = note, " ", byte-field, " ", byte-field, " ", effect,
             [ " ", effect, [ " ", effect, [ " ", effect ] ] ] ;
note       = pitch, accidental, octave | "..." | "OFF" ;
pitch      = "A" | "B" | "C" | "D" | "E" | "F" | "G" ;
accidental = "-" | "#" ;
octave     = "0" | "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" ;
byte-field = hex, hex | ".." ;
effect     = command, hex, hex | "..." ;
command    = hex, [ hex ] ;
hex        = "0" | "1" | "2" | "3" | "4" | "5" | "6" | "7" |
             "8" | "9" | "A" | "B" | "C" | "D" | "E" | "F" ;
```

Fields in order are note, instrument ID, volume, and one to four effects.
An empty note field has no new note action. A note-off ends the current
note. Empty instrument, volume and effect fields omit their respective
actions. An empty row has every field empty. The two-digit lexical range
is `00`–`FF` for IDs, volume and effect arguments in this draft. The
instrument ID must resolve. The target's note and volume ranges and each
effect's argument range further constrain these fields. M14-3 pins those
ranges, reserved values and formatting of canonical output.

## Samples and limits

Store each sample as canonical base64 (standard alphabet, required padding
and no whitespace) with SHA-256 over the decoded bytes. Include codec,
sample rate and optional loop bounds, and pair the sample reference with
a root note in its instrument. Validate loop bounds against decoded
sample length and codec alignment. Round-trip canonical samples and
reject malformed encodings, mismatched hashes and invalid metadata.
The codec list, accepted rates and the exact loop encoding are pending
M14-3 for MD, with later codecs defined in their target cuts.

M14-3 publishes finite limits for file size, encoded and decoded sample
sizes, aggregate sample bytes, pattern counts and traversal through
position jumps and pattern breaks. Check sizes before allocating or
decoding payloads and reject limit violations with a location and reason.
The traversal budget is independent of the driver write budget.

## Extensions, migrations and saves

Unknown keys are errors at the root and within core tables. Root
`[ext.*]` namespaces may contain arbitrary TOML values and nested data
which round-trip semantically without preserving comments or formatting.
Extensions have no effect on core playback semantics.

Validate the declared schema, apply chained migrations and validate the
result. Read every published schema, reject newer schemas with a clear
diagnostic and write the latest schema. Preserve `engine` and
`render_profile` across schema-only saves and migrations. An engine
upgrade is explicit. Pin old-file-to-EventLog goldens per version.

Save atomically by writing and validating a complete replacement in the
same directory, then replacing the destination. Retain the previous
successful file on failure. Autosave with backup is part of M14-6.

`.topinst` is a self-contained instrument exchange file with embedded
samples and local sample references. Apply the same sample encoding and
validation rules. Define its versioned layout and separate fixtures in
M14-3.
