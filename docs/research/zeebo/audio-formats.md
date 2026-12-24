<!-- SPDX-License-Identifier: MPL-2.0 -->
# Zeebo: audio file formats

Ticket R-18. The formats a game hands to the platform's media interface, from public documents only, in our own words. The console's own behaviour (synthesis, mixing, rate conversion) is not here: it is [U-5440](../../unknowns/U-5440-zeebo-audio-synthesis-and-mixing.md).

What each document proves is the *format*. That the files of real titles follow these documents exactly is `unknown` for every format below, because no title was examined.

| Format | Where the specification is |
| --- | --- |
| IMA (DVI) ADPCM | Section 1; the decoder's crate header when ticket S-01 lands |
| QCELP, 13 kbit/s, full rate | Section 2: frame layout; the arithmetic stays in [QCELP] |
| QCP, the file around QCELP | Section 3 |
| CMX / PMD, taken to be CMF | Section 4 |

## References

- [IMA] Interactive Multimedia Association, *Recommended Practices for Enhancing Digital Audio Compatibility in Multimedia Systems*, revision 3.00, 21 October 1992, section 6.
- [MSW] Microsoft, *New Multimedia Data Types and Data Techniques*, 1994 update, IMA ADPCM wave type.
- [QCELP] 3GPP2 C.S0020-A v1.0, *High Rate Speech Service Option 17 for Wideband Spread Spectrum Communication Systems*.
- [QCP] RFC 3625, *The QCP File Format and Media Types for Speech Data*, September 2003 (informational).
- [CMF] Internet-Draft `draft-atarius-cmf-00`, *Compact Media Format*, July 2004. An expired draft, edited by an engineer of the chip vendor; it never became an RFC.
- [CMX] Qualcomm, *CMX* fact sheet (marketing document; read from a third-party copy).

## 1. IMA ADPCM

Four bits per sample, two tables (89 step sizes, 16 index changes), one predictor and one step index per channel [IMA 6]. The algorithm and both tables are fully specified, so two correct decoders agree on every sample.

The *framing* is not part of [IMA]. In a wave file each block starts, per channel, with a 16-bit first sample, a step index octet and a reserved octet; the codes follow in groups of four octets per channel, low nibble first [MSW]. Other containers may frame it differently, and CMF (section 4) does not say how it does.

## 2. QCELP at full rate

- One packet carries 160 samples at 8000 samples per second, which is 20 ms [QCELP 2.4.1].
- A full-rate ("Rate 1") packet has 266 bits [QCELP table 2.3.2.1-1]. Stored with padding it takes 34 octets, after one octet that holds the rate, 4 for full rate [QCP 3, examples].

| Part | Updates per packet | Bits | Fields [QCELP table 2.4.1-2] |
| --- | --- | --- | --- |
| Spectrum | 1 | 32 | LSPV1 to LSPV5: 6, 7, 7, 6, 6 |
| Pitch | 4, of 40 samples | 11 each | lag 7, half-sample flag 1, gain 3 |
| Codebook | 16, of 10 samples | 12, or 11 in every fourth | index 7, sign 1, gain 4 (3 in every fourth) |

These add up to 264 bits. The order of the bits inside the packet is [QCELP table 2.4.7.1-1].

- The other rates exist in the format: 1/2 (rate octet 3, 16 octets), 1/4 (2, 7 octets) and 1/8 (1, 3 octets) [QCP 3, example 1]. The research note (section 2.6) records QCELP without a rate, so a reader should accept all four.
- **Rounding.** The document describes the decoder in real numbers, and says that its master C simulation prevails wherever the two differ [QCELP 2.1]. That simulation is published apart, with 3GPP2 C.S0021-0. A decoder written from the text alone is correct in the sense of the text, and not proven sample-identical to the console's.

## 3. QCP

A RIFF file with form type `QLCM` [QCP 3]. Sizes are 32 bits. A chunk of odd length is followed by one zero octet that its size does not count. The chunks come in this order; those in brackets are optional: `fmt `, `vrat`, [`labl`], [`offs`], `data`, [`cnfg`], [`text`].

`fmt `, in order:

| Field | Octets | Meaning |
| --- | --- | --- |
| major, minor | 1, 1 | 1.0 for QCELP and EVRC, 2.0 for SMV |
| codec identifier | 16 | a GUID, first three parts little-endian; two values for QCELP: `5E7F6D41-` and `5E7F6D42-B115-11D0-BA91-00805FB4B97E` |
| codec version | 2 | 1 or 2 for QCELP |
| codec name | 80 | ASCII, zero-filled |
| average bits per second | 2 | |
| packet size | 2 | octets of the largest packet |
| block size | 2 | samples per packet |
| sampling rate | 2 | |
| sample size | 2 | bits |
| number of rates | 4 | valid entries in the next field |
| rate map | 8 × 2 | pairs: size of the rest of the packet, rate octet |
| reserved | 5 × 4 | written as zero; a reader accepts anything |

`vrat` holds a flag and the number of packets, 32 bits each. With the flag at zero every packet has the packet size of `fmt `, and its first octet is still the codec's rate. With the flag above zero and below `0xFFFF0000` each packet starts with its rate octet, and the rate map gives the length of the rest. Larger flag values are reserved.

`offs` is a seek table: a step in units of 100 ms, a count, and that many absolute file offsets.

## 4. CMX and PMD

The vendor sold its handset format as CMX, with files named `.pmd`; its own fact sheet says that CMX was standardised under the name CMF [CMX]. [CMF] describes a format whose version field reads `0500` and whose players must also accept versions 0200 to 0599, so older files of the same family are expected. That a `.pmd` file of this console is a CMF file is an **inference**, not a documented fact.

### 4.1 File

`cmid`, a 4-octet file length, then the header: a 2-octet header length, the content type (2 octets), the number of tracks (1 to 4) and the sub-chunks. The tracks follow.

- A sub-chunk is a 4-letter name, a 2-octet length and its data. Any order; a repeated one replaces the earlier; an unknown one is ignored.
- Required: `vers` (4 digits), `note` (0: note messages have 3 octets, 1: 4 octets, the extra one being velocity and octave shift; the count includes the delta time), `cnts` (names of the media present, separated by `;`).
- Optional, of interest to sound: `wave` (0: wave data is ADPCM, 1: QCELP; packets of the other kind are ignored), `cuep` (one 4-octet offset per track for a second start point, all ones when the track is silent there), `exsn`, `exsa`, `exsb`, `exsc` (lengths of extension messages).
- A track is `trac`, a 4-octet length and its events. Track 1 holds MIDI channels 1 to 4 and everything that is not MIDI, track 2 channels 5 to 8, and so on.

### 4.2 Events

Every event starts with a delta time of one octet, in ticks. A tick lasts `60000 / (tempo × timebase)` ms; the defaults, 125 and 48, make 10 ms.

- **Note**: 2 bits of channel, 6 bits of key (0 to 62; 15 is middle C), then one octet of duration in ticks. With `note` = 1 a further octet has 6 bits of velocity and 2 of octave shift (0, +1, −2, −1).
- **Control**: `0xFF`, a command octet, and its data. A command below `0x80` is the fine pitch bend: 3 bits of channel (0 to 3) and 13 of value, over two octets.

| Command | Data |
| --- | --- |
| `B0` | master volume, 0 to 127 |
| `B3` | master tune, `34` to `4C`, one semitone each, `40` in the middle |
| `BD`, `BE`, `BF` | pause, all notes off, reset controllers |
| `C0` to `CF` | tempo; the low four bits choose the timebase: 6, 12, 24, 48, 96, 192, 384, reserved, 15, 30, 60, 120, 240, 480, 960, reserved |
| `D0` | cue point: 0 start, 1 end |
| `D1` | jump: destination or jump, identifier 0 to 3, count (15 for ever) |
| `DE`, `DF` | no operation, end of track |
| `E0`, `E1` | program, bank (2 and 3: the two halves of General MIDI; 63: drums) |
| `E2`, `E3`, `E4` | volume, pan, pitch bend |
| `E5`, `E7` | channel assignment, pitch bend range |
| `E8`, `E9` | volume and pan of a wave channel |
| `EB`, `EC`, `ED`, `EE` | text, picture, light, vibration |
| `F1` to `F4` | wave, text, picture, animation packet, each with a 2-octet length |

From `E0` to `E9` the data octet is 2 bits of channel and 6 of value.

A **wave packet** has: channel (2 bits) and identifier (6); mode (2 bits: 0 store, 1 store and play, 2 play the stored one) and format (6 bits: 4 QCELP, 5 IMA ADPCM); a 4-octet offset to the next packet; a flag whose lowest bit says that the decoder keeps its state from the previous packet; for ADPCM, two octets with the rate (2 bits: 8, 16 or 32 kHz), two zero bits and the block size (12 bits); then the data.

### 4.3 What the draft leaves open

- The byte order of its multi-octet fields.
- The framing of an ADPCM block inside a wave packet.
- The default of the master tune, which the draft's table gives as 128, outside the range it allows (`34` to `4C`).
- The sound of an instrument: it refers to General MIDI Level 2.

The ticket that writes the reader (S-13) settles the first three from files, or records its choice.
