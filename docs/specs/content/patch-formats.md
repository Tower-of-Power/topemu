# In-memory patch formats

Scope: host-side byte transforms, not hardware behavior. Derived exclusively
from public format descriptions; no emulator or patcher implementation source
was consulted. Confidence for format facts below is `single-source` (published
format descriptions).

## IPS

[IPS format, SnesLab](https://www.sneslab.net/wiki/IPS_file_format): `PATCH`
introduces records; `EOF` ends them. Integers are big endian. Each record has a
three-byte address and two-byte length followed by that many literal bytes.
Length zero instead introduces a two-byte repeat count and one repeated byte.
Records apply in file order. An optional three-byte size after EOF removes
bytes beyond that size. There are no embedded integrity checks.

Project policy: writes past the current end zero-fill gaps; an optional size
larger than the current result also zero-extends it. Reject any other trailer
length. The reserved address spelling `EOF` cannot introduce a record.

## BPS

[byuu's BPS description, archived copy](https://github.com/btimofeev/UniPatcher/wiki/BPS-%28old-doc%29):
`BPS1`, source size, target size, metadata length and metadata precede actions.
Integers use seven payload bits per byte, high bit marking the last byte;
each continuation adds the next place value before decoding further digits.
An action's low two bits select SourceRead, TargetRead, SourceCopy or TargetCopy;
its remaining bits plus one give the length. SourceRead uses the current
output position; TargetRead consumes patch literals. Copy actions move their
own initially-zero cursor by a signed relative offset (low bit is sign,
remaining bits magnitude), then advance it while copying. TargetCopy reads
already-emitted bytes, including overlap. Metadata is skipped without interpretation.
Three little-endian CRC32 values cover source, target and patch; patch CRC
excludes only its own four bytes. Actions must produce exactly the target size
and consume exactly the action region.

## UPS

[byuu's UPS specification, 2008-04-18, archived copy](https://github.com/btimofeev/UniPatcher/wiki/UPS):
`UPS1` precedes input and output sizes using the same integer encoding as BPS.
Blocks contain a relative skip followed by XOR bytes through a zero terminator.
The terminator also advances the cursor by one unchanged byte. Missing bytes
past either file's end are zero. The footer has little-endian input, output and
patch CRC32 values, with the patch CRC excluding itself. The format is
bidirectional: match the supplied base against either endpoint's size and CRC,
then transform to the other endpoint. Runs may cover the longer endpoint even
when shrinking; bytes outside the selected output are discarded.

## Host API policy

`patch::detect` recognizes magic; `apply` checks the requested magic and embedded
checksums. `apply_verified` checks patch and base SHA-1 before applying, then
result SHA-1 before returning bytes. Digests are binary `[u8; 20]` values.
All outputs are limited to 64 MiB. Checked arithmetic, bounded reads, fallible
reservation and copy-range checks reject malformed input. No file I/O or
content-specific exceptions are part of this module.
