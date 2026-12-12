# Synthetic transport fixture

Run `testroms/mcd/build.sh DIR` with a private empty output directory.
The assembler version is Binutils 2.44. The generator and checker use the
Python 3 standard library. The authored boot entry in the first sector at
payload offset 0x40 returns 42 in D0.

| Track | Encoding | Absolute INDEX 00 | Absolute INDEX 01 |
|---|---|---:|---:|
| 1 | Mode 1 | — | 150 |
| 2 | XA Form 1 and Form 2 | 158, stored | 160 |
| 3 | Stereo PCM | 166, virtual | 169 |

Lead-out is absolute frame 177. The P–W sidecar contains one packed symbol
stream per logical sector, including the three virtual sectors. Q encodes
track, index, relative and absolute MSF with a complemented CRC. R–W carry a
walking bit. The BIN files contain 2352-byte sectors. Python implements the
EDC and the two Reed–Solomon parity checks in ECMA-130 §14 and Annex A.
[ECMA-130, second edition](https://ecma-international.org/publications-and-standards/standards/ecma-130/)
ECMA-130 does not define XA. The generator computes the Form 1 P and Q
parity with the four header bytes treated as zero. No source in this
repository cites that rule yet, so 5d decoder tests must not rely on it as
hardware evidence.

To check the alternate encoding, run
`python3 testroms/mcd/check-disc.py DIR/disc --chd` with chdman 0.289
(mame0289-dirty). The checker pins the zlib CHD hash, extracts the CUE,
and compares the normalized bytes and TOC with the original. It supplies
the same explicit sidecar to both views. The digest includes the sector
format, track, index, gap provenance, raw sector, subchannel and TOC.

The checker also writes `fixture.frames` in the private fixture directory.
Each normalized frame contains 2352 raw bytes followed by 96 packed subcode
symbols. Virtual gaps are materialized once. The core tests load this same
stream for decoding, subcode and CD audio. The CHD round trip compares every
normalized frame as well as the TOC and digest.
