// SPDX-License-Identifier: MPL-2.0
//! Game Boy Advance cheat device code formats: `GameShark` / Action Replay
//! v1 and v2, Action Replay v3 (sold as MAX), and `CodeBreaker` Advance.
//!
//! This header is the clean-room specification of issue #633 part 1. The
//! raw cheat interface below is shared by the standalone GBA session.
//!
//! # Used in
//! External devices that sit between an AGB, AGS or OXY console and the Game
//! Pak: InterAct/Datel `GameShark` Advance and Action Replay (v1, v2), Datel
//! Action Replay v3 / MAX, and Pelican `CodeBreaker` Advance (Xploder in
//! Europe, later also sold as `GameShark` SP) \[1]\[2].
//!
//! # Overview
//! A device installs a *hook* (an address in cartridge ROM executed about
//! once per frame) and, at each pass, applies its code list to RAM, VRAM or
//! I/O. A few codes are *ROM patches*: hardware on the connector replaces the
//! halfword the cartridge would drive at one address. Codes are normally
//! distributed encrypted \[1]\[2].
//!
//! `TopEmu` has no device firmware. Writes and conditions are applied at the
//! session's per-field cheat point before the oscillator bus and ROM
//! patches as a read overlay, as the crate documentation describes for
//! other systems. The timestamped replacement boundary runs the first pass
//! so newly enabled programs take effect at the same cut as raw patches.
//!
//! # Line syntax
//! One code line per input line. Hex digits are case-insensitive and ASCII
//! whitespace between them is ignored (published lists print both
//! `361E3586 CD38BA79` and `361E3586CD38BA79`) \[5]. After removing
//! whitespace:
//!
//! ```text
//! 16 digits  W1 W2   two 32-bit words   GameShark / Action Replay v1, v2, v3
//! 12 digits  W  H    32-bit + 16-bit    CodeBreaker
//! ```
//!
//! Any other length or a non-hex character is an error. Some codes take
//! further lines; those continuation lines are encrypted exactly like first
//! lines and have no type of their own, so decode must be sequential. Blank
//! lines are skipped and do not count as code lines.
//!
//! # Telling the formats apart
//! * The digit count separates `CodeBreaker` from the other two.
//! * v1/v2 and v3 lines look identical, and so do raw and encrypted lines.
//!   The caller must state the format. Automatic detection is safe only on
//!   the game ID marker: a line whose *second* word is `001DC0DE` as typed
//!   is a raw (decrypted) v1/v2 or v3 list; a line that yields `001DC0DE`
//!   after decryption with exactly one of the two seed sets identifies that
//!   generation. The marker alone does not tell raw v1/v2 from raw v3. Without
//!   the marker do not guess. (This rule is our design; a reference that
//!   guesses by address plausibility exists \[6] and is not adopted.)
//! * A `CodeBreaker` list is encrypted after, and only after, a type `9` line
//!   in the same list; that first `9` line is in clear. Lines before it are
//!   clear. A list without one is raw \[2]\[3]\[7] (consensus).
//!
//! # Encryption
//! All arithmetic is unsigned and wraps at the stated width.
//!
//! ## `GameShark` / Action Replay (all generations)
//! The pair `(W1, W2)` is one 64-bit block of the Tiny Encryption Algorithm,
//! 32 cycles, delta `0x9E3779B9`, with four key words `S0..S3`
//! (consensus \[1]\[6]\[8]). To decrypt, with `a = W1`, `v = W2`, for
//! `i` from 32 down to 1:
//!
//! ```text
//! d = i * 0x9E3779B9
//! v -= ((a << 4) + S2) ^ (a + d) ^ ((a >> 5) + S3)
//! a -= ((v << 4) + S0) ^ (v + d) ^ ((v >> 5) + S1)
//! ```
//!
//! | Generation | `S0` | `S1` | `S2` | `S3` |
//! | --- | --- | --- | --- | --- |
//! | v1 / v2 | `09F4FBBD` | `9681884A` | `352027E9` | `F3DEE5A7` |
//! | v3 | `7AA9648F` | `7FAE6994` | `C0EFAAD5` | `42712C57` |
//!
//! ### Seed change (`DEADFACE 0000xxyy`)
//! A decrypted line whose first word is `DEADFACE` replaces the four seeds
//! for all following lines. Each seed `Sy` is built from four bytes, `x` = 0
//! first and most significant: byte = `T1[(xx + x) & 0xFF] +
//! T2[(yy + y) & 0xFF]`, truncated to 8 bits \[1]\[6] (consensus). `T1` and
//! `T2` are 256-byte tables held in the device's firmware, different in each
//! generation. They are device dump data and are **not** part of this
//! project, so a `DEADFACE` line is reported as unsupported (U-2607). Without
//! the tables nothing after it can be decrypted.
//!
//! ## `CodeBreaker`
//! Lay the 48-bit code out as bytes `c0..c5`: `c0..c3` is the 32-bit word
//! `W` little-endian, `c4..c5` the halfword `H` little-endian. So `c3` is the
//! first two printed digits and `c5` the ninth and tenth.
//!
//! Generator: state `r`, one step is `r = r * 0x41C64E6D + 0x3039` (32-bit).
//! `next()` takes three steps, giving states `r1`, `r2`, `r3`, and returns
//! `((r1 << 14) & 0xC0000000) + ((r2 >> 1) & 0x3FFF8000) +
//! ((r3 >> 16) & 0x7FFF)`; the generator state afterwards is `r3`. Where the
//! text says "set `r` to `next()`", the returned value replaces the state
//! \[1]\[7].
//!
//! Seeding from a type `9` line (`c3` is `0x9n`; `c2`, the `yy` digits, is
//! not used and must not be validated \[1]):
//!
//! 1. `perm[i] = i` for `i` in 0..48. Set `r = 0x1111 ^ c4`. Eighty times:
//!    `a = next() % 48`, then `b = next() % 48`, swap `perm[a]`, `perm[b]`.
//! 2. `K = W & 0xFFFF` of this line; `k0` is its low byte, `k1` its high byte.
//! 3. Set `r = 0x4EFAD1C3`, then `c3 - 0x90` times set `r` to `next()`.
//!    `A = next()`, `B = next() & 0xFFFF`.
//! 4. Set `r = 0xF254 ^ c5`, then `c5` times set `r` to `next()`.
//!    `C = next()`, `D = next() & 0xFFFF`.
//!
//! Decrypting a later line, in this order:
//!
//! 1. Bit shuffle over 48 bits. Bit number `n` lives in byte
//!    `order[n / 8]`, bit `n % 8`, with `order = [3, 2, 1, 0, 5, 4]`. For `n`
//!    from 47 down to 0, swap bit number `n` with bit number `perm[n]`.
//! 2. `W ^= C` (bytes `c0..c3`) and `H ^= D` (bytes `c4..c5`). \[1] omits the
//!    halfword `XOR`; \[7] has it and both published vector sets below need it
//!    (consensus with \[9]).
//! 3. Compute both results from the bytes as they stand after step 2:
//!
//! ```text
//! mid  = c1 | (c2 << 8)                      (unaligned halfword)
//! W'   = (mid * 0x00010001) ^ A
//!        ^ ((c3 * 0x01010000) + (c0 * 0x100) + c5)
//!        ^ (k0 * 0x01010101) ^ (k1 * 0x01000000)
//! H'   = (c5 | ((c0 ^ c4) << 8)) ^ (k0 * 0x0101) ^ B      (low 16 bits)
//! ```
//!
//! A later type `9` line is first decrypted like any line and then reseeds
//! (single-source \[7]).
//!
//! # Code types (all shown decrypted)
//! Addresses are CPU addresses. `x`, `y` are data digits. Confidence is
//! consensus unless a note says otherwise.
//!
//! In the `CodeBreaker` and v1/v2 tables, a digit printed as `0` must be `0`
//! after decryption; anything else is reported as unsupported (our choice,
//! which also catches a wrong key). Digits covered by an address mask given
//! here are not constrained; in particular bits 27..24 of a v1/v2 ROM patch
//! word are ignored \[6]. v3 value words are instead truncated to the code's
//! size \[6]\[8].
//!
//! ## `CodeBreaker` \[1]\[2]\[7]
//! The first digit of `W` is the type and `a = W & 0x0FFFFFFF`.
//!
//! | Line | Meaning |
//! | --- | --- |
//! | `0000xxxx 000y` | Enable code: game CRC `xxxx`, flags `y` (bit 1 disable IRQs, bit 3 CRC present). |
//! | `1aaaaaaa 000z` | Enable code: hook at ROM offset `W & 0x01FFFFFF`; `z` is device handler placement. |
//! | `2aaaaaaa yyyy` | 16-bit OR: `[a] = [a] \| yyyy`. |
//! | `3aaaaaaa 00yy` | 8-bit write. |
//! | `4aaaaaaa yyyy` + `iiiicccc ssss` | 16-bit slide: `cccc` writes (`n` = 0 to `cccc - 1`; none if 0), `[a + n*ssss] = yyyy + n*iiii` (`ssss` in bytes, value wraps). |
//! | `5aaaaaaa cccc` + data lines | List ("super") write. **Unsupported**, U-2609. |
//! | `6aaaaaaa yyyy` | 16-bit AND. |
//! | `7aaaaaaa yyyy` | If `[a] == yyyy`, run the next code. |
//! | `8aaaaaaa yyyy` | 16-bit write. |
//! | `9xyyxxxx xxxx` | Encryption seed line (above). |
//! | `Aaaaaaaa yyyy` | If `[a] != yyyy`, run the next code. |
//! | `Baaaaaaa yyyy` | If `[a] > yyyy`, signed 16-bit (single-source \[1]; U-2609). |
//! | `Caaaaaaa yyyy` | If `[a] < yyyy`, signed 16-bit (single-source \[1]; U-2609). |
//! | `D0000020 yyyy` | Buttons: run the next code if `KEYINPUT & yyyy == 0` (keys are active low, so all listed buttons are held). Other `D` addresses are unsupported. |
//! | `Eaaaaaaa yyyy` | 16-bit add: `[a] += yyyy`. |
//! | `Faaaaaaa yyyy` | If `[a] & yyyy != 0`, run the next code. |
//!
//! "Next code" is the next complete code including its continuation line.
//! A condition at the end of a list has nothing to guard and is an error.
//!
//! ## `GameShark` / Action Replay v1 and v2 \[1]\[2]\[6]
//! Recognise `W2 == 001DC0DE` and `W1 == DEADFACE` before looking at the
//! first digit. `a = W1 & 0x0FFFFFFF`.
//!
//! | Line | Meaning |
//! | --- | --- |
//! | `0aaaaaaa 000000xx` | 8-bit write. |
//! | `1aaaaaaa 0000xxxx` | 16-bit write. |
//! | `2aaaaaaa xxxxxxxx` | 32-bit write. |
//! | `3000cccc xxxxxxxx` + address lines | Write the 32-bit value to `cccc - 1` addresses, two per line. Quirk 1. `cccc < 2` is an error. |
//! | `6aaaaaaa y000xxxx` | ROM patch: halfword `xxxx` at `0x08000000 + ((W1 & 0x00FFFFFF) << 1)`. `y` = 0 enabled by the hook, 1 enabled from boot; other `y` unsupported. |
//! | `8a1aaaaa 000000xx` | 8-bit write while the device button is held. **Unsupported**. |
//! | `8a2aaaaa 0000xxxx` | 16-bit write while the device button is held. **Unsupported**. |
//! | `80F00000 0000xxxx` | Slow down while the device button is held. **Unsupported**. |
//! | `Daaaaaaa 0000xxxx` | If `[a] == xxxx` (16-bit), run the next code. Non-zero upper half of `W2` is **unsupported** (U-2608). |
//! | `E0zzxxxx 0aaaaaaa` | If `[W2] == xxxx` (16-bit), run the next `zz` code lines. \[1] says "codes"; counting lines is our choice (U-2608). A count that ends inside a multi-line code or past the list is an error. |
//! | `Faaaaaaa 00000x0y` | Enable code: hook at `a`; `y` 1..3 selects the hook style, `x` whether the device must be off at boot. |
//! | `xxxxxxxx 001DC0DE` | Enable code: game ID, the little-endian word at cartridge offset `0xAC`. |
//! | `DEADFACE 0000xxyy` | Seed change. **Unsupported** (above). |
//!
//! When `cccc - 1` is odd, the second word of the last address line is
//! padding: it must be zero and is skipped, not treated as an address \[1].
//! No other list slot may be zero.
//!
//! All other first digits (`4`, `5`, `7`, `9`, `A`, `B`, `C`) and other `8`
//! forms are unsupported.
//!
//! ## Action Replay v3 / MAX \[1]\[2]\[10]\[11]
//! Classify a first line in this order: `W2 == 001DC0DE` (game ID, as
//! above); `W1 == 00000000` (special); `W1 == DEADFACE` (seed change,
//! unsupported); top byte `C4` or `C5` (hook at
//! `0x08000000 | (W1 & 0x01FFFFFF)`; \[1]\[2] list `C4`, and `C5` as its
//! address bit 24 rests on a field note in \[10] alone, single-source, which
//! \[6] rejects); otherwise a data or condition code with
//! these fields:
//!
//! ```text
//! bits 31..30  group    bits 29..27  condition   bits 26..25  size
//! bit  24      extra    bits 23..20  region      bits 19..0   offset
//! address = (region << 24) | offset
//! size: 0 = 8-bit, 1 = 16-bit, 2 = 32-bit, 3 = special
//! ```
//!
//! ### Data codes (condition = 0)
//!
//! | Top byte | `W2` | Meaning |
//! | --- | --- | --- |
//! | `00` | `xxxxxxyy` | Write byte `yy` to `xxxxxx + 1` consecutive bytes. |
//! | `02` | `xxxxyyyy` | Write halfword `yyyy` to `xxxx + 1` consecutive halfwords. |
//! | `04` | `yyyyyyyy` | 32-bit write. |
//! | `40` | `xxxxxxyy` | Byte write to `[address] + xxxxxx` (`[address]` is a 32-bit pointer read). |
//! | `42` | `xxxxyyyy` | Halfword write to `[address] + 2*xxxx`. |
//! | `44` | `yyyyyyyy` | Word write to `[address]`. |
//! | `80`, `82`, `84` | value | 8, 16 or 32-bit add, wrapping. |
//! | `C6` | `0000yyyy` | 16-bit I/O write to `0x04000000 \| (W1 & 0x00FFFFFF)`. |
//! | `C7` | `yyyyyyyy` | 32-bit I/O write, same address rule. |
//!
//! `C4` to `C7` are whole top bytes: in condition-0, group-3 codes the size
//! and extra bits select the operation and do not carry their usual meaning.
//! In groups 0 to 2, size 3 and extra = 1 are unsupported, as are other
//! group-3 data bytes.
//!
//! ### Condition codes (condition != 0)
//! `[address] <op> W2`, both truncated to the size, sign-extended for the
//! signed forms. The memory value is on the left \[1]\[6]\[8]; \[2] words
//! several of them the other way round (U-2608). \[6] compares 8 and 16-bit
//! signed values zero-extended and \[8] treats test 7 as a logical `AND`;
//! neither is adopted.
//!
//! | condition | 1 | 2 | 3 | 4 | 5 | 6 | 7 |
//! | --- | --- | --- | --- | --- | --- | --- | --- |
//! | test | `==` | `!=` | signed `<` | signed `>` | unsigned `<` | unsigned `>` | `[a] & W2 != 0` |
//!
//! So top bytes `08`/`0A`/`0C` are 8/16/32-bit `==`. Size 3 is a test that is
//! always false (the "always skip" codes). The group gives the reach when the
//! test fails:
//!
//! | group | reach |
//! | --- | --- |
//! | 0 | skip the next code |
//! | 1 | skip the next two codes |
//! | 2 | block: skip up to the matching `ELSE`, `ENDIF`, or end of list |
//! | 3 | stop: run nothing further in this list on this pass (single-source \[8]) |
//!
//! For group 3, \[1] says "turn off all codes" (and that it loops until the
//! condition holds), \[2] "disable all codes", and \[6] rejects the form.
//! Stopping the current pass, re-evaluated on the next, is the adopted
//! reading (U-2608).
//!
//! ### Special codes (`W1 == 00000000`), selected by the top byte of `W2`
//!
//! | `W2` | Following line | Meaning |
//! | --- | --- | --- |
//! | `00000000` | none | End of list. Further lines are an error. |
//! | `0800xx00` | none | Slow down. **Unsupported**. |
//! | `10aaaaaa`, `12aaaaaa`, `14aaaaaa` | `zzzzzzzz 00000000` | 8/16/32-bit write while the device button is held. **Unsupported**. |
//! | `18aaaaaa`, `1Aaaaaaa`, `1Caaaaaa`, `1Eaaaaaa` | `0000zzzz 00000000` | ROM patch slots 1..4: halfword `zzzz` at `0x08000000 + ((W2 & 0x00FFFFFF) << 1)`. A slot used twice is an error. |
//! | `40000000` | none | `ENDIF`: closes the open block. |
//! | `60000000` | none | `ELSE`: the rest of the block runs only if the test failed. |
//! | `80aaaaaa`, `82aaaaaa`, `84aaaaaa` | `yyyyyyyy vvccssss` | 8/16/32-bit slide, quirk 3. |
//!
//! Every other special value is unsupported. The slide and button address is
//! `W2` decoded with the region/offset rule above (region = bits 23..20).
//!
//! Within a list, an `ELSE`/`ENDIF` without an open block, or a block
//! condition inside an open block, is reported as unsupported (U-2608).
//! One-line and two-line conditions may appear inside a block.
//!
//! # Behaviour and quirks
//! 1. v1/v2 list write: the device also writes the value to the address equal
//!    to the value itself. That is a device bug \[2] and is not reproduced; it
//!    explains why `cccc` counts one more than the listed addresses \[1]\[6].
//! 2. v3 lists often end a 32-bit slide with `80000000 00000000` (add 0 to
//!    address 0) to dodge a device editor bug \[1]\[2]. Accept that exact line
//!    as a no-op even though address 0 is not writable.
//! 3. v3 slide: `cc` writes; start value `yyyyyyyy` truncated to the size; the
//!    value grows by `vv` and the address by `ssss * size_in_bytes` after each
//!    write. `cc = 0` writes nothing \[1]\[2]\[6]. Whether `vv` is signed is
//!    U-2608.
//! 4. 16- and 32-bit targets must be aligned \[1]. Every static target,
//!    including each step of a fill, slide or list write, must be aligned and
//!    admitted RAM, otherwise the list is refused.
//! 5. A pointer write whose computed target is misaligned or not admitted RAM
//!    is skipped on that pass; it is not a decode error (our choice).
//! 6. A ROM patch replaces the halfword at a physical cartridge offset, so it
//!    must be visible to CPU, DMA and prefetch through all three ROM mirrors
//!    (`08`, `0A`, `0C`) (inference from the connector position). The v1/v2
//!    device held one patch, v3 up to four \[1].
//! 7. Hook lines are accepted but not installed: the list runs once per
//!    field. Device timing differs when a game's hook runs more or less often
//!    than that (our choice; report it as a note).
//! 8. The `001DC0DE` word must match the running ROM's offset `0xAC` word,
//!    otherwise refuse the list (our choice; \[6]\[8] ignore the ID). The `CodeBreaker` CRC line is accepted and
//!    not checked, because ROM identity is already bound by hash (our choice).
//!
//! # What the implementation must report
//! Nothing is dropped silently. A list is admitted whole or not at all, and
//! the error names the first offending line and why. This applies to: bad
//! syntax; a missing continuation line; every entry marked **Unsupported**
//! and every unlisted type; `DEADFACE`; misaligned or unwritable direct
//! addresses; a game ID mismatch. A raw cheat contract that cannot express an
//! operation (32-bit write, slide, add, `OR`, `AND`, pointer write,
//! condition, ROM halfword) must also report it rather than approximate it,
//! for example as an unconditional write. Writable regions are those the
//! session admits (issue #503); ordinary codes target `02000000..=0203FFFF`,
//! `03000000..=03007FFF` and, for some, I/O at `04000000`.
//!
//! Encryption state belongs to one ordered list. `CodeBreaker` codes that need
//! a `9` seed line must be decoded together with it, master lines first; never
//! carry seeds between independently enabled entries implicitly.
//!
//! # Test vectors
//! The encrypted words are published code list entries. For `CodeBreaker` the
//! plain words are published too. For the other formats the plain words were
//! computed from the algorithm above and checked against facts it does not
//! contain: the `001DC0DE` marker, the game ID letters, and a raw
//! `CodeBreaker` code for the same cheat.
//!
//! ## `CodeBreaker` \[3]\[4]
//! Super Mario Advance master code, encrypted list and the raw list published
//! on the same page:
//!
//! ```text
//! 971CEF98 A128   (seed line, stays as typed)
//! 60E39595 617C -> 000042E1 000A
//! 37FDCD4A CF53 -> 10001306 0007
//! ```
//!
//! Advance Wars 1.1, again with the raw form published alongside:
//!
//! ```text
//! 9F50A234 5E0D   (seed line)
//! C5091D9C 0F9C -> 0000317D 000A
//! 941A1AEE 77B1 -> 1006C9E4 0007
//! 0E5B395C 1A96 -> 33004420 0001
//! ```
//!
//! ## v1 / v2 seeds \[12]\[13]\[14]\[5]
//!
//! ```text
//! 40CA9C2C 0425B83A -> 454B4D41 001DC0DE   Mario Kart, ID "AMKE"
//! 89EC6F20 9693B97D -> F802D80A 00000101   its hook line
//! C050AB08 880EC237 -> 454D4141 001DC0DE   Castlevania CotM, ID "AAME"
//! 15B2D50A FFA32F8E -> F80007E8 00000001
//! 147A74C4 EB37BE2B -> 03001C76 0000003F   SMA energy; raw CB list has 33001C76
//! F3A359D3 07E372A3 -> D4000130 000003F9   16-bit condition on KEYINPUT
//! 361E3586 CD38BA79 -> 12025BCC 00000044   Pokemon Ruby item slot
//! ```
//!
//! ## v3 seeds \[15]\[16]
//!
//! ```text
//! D8BAE4D9 4864DCE5 -> C40005EC 00008401   Pokemon Emerald hook
//! A86CDBA5 19BA49B3 -> 45455042 001DC0DE   ID "BPEE"
//! BFF956FA 2F9EC50D -> 02225EE0 00000044   one 16-bit write
//! BB0C2FFA D24902D2 -> 00000000 18042785   ROM patch 1 at 08084F0A
//! 78DA95DF 44018CB4 -> 00002100 00000000   its value line: 2100
//! ```
//!
//! No public vector for a `DEADFACE` list is usable without the tables.
//!
//! # Known unknowns
//! * U-2607 `DEADFACE` reseeding needs device tables the project does not
//!   carry.
//! * U-2608 `GameShark` / Action Replay edge semantics (condition operand
//!   order, block nesting, group-3 scope, `E` count unit, slide increment
//!   sign, `D` sub-forms).
//! * U-2609 `CodeBreaker` list write length unit and signed comparisons.
//!
//! # References
//! `NanoBoyAdvance`, the GBA reference emulator, has no cheat engine, and
//! neither Mesen2 nor ares has GBA cheats, so no reference emulator decides
//! divergences here. Line numbers are for the pinned files.
//!
//! 1. Martin Korth, GBATEK, "GBA Cheat Devices", snapshot SHA-256
//!    `d22096bb…5ac4d`, `gbatek.htm:6340-6625`,
//!    <https://problemkaputt.de/gbatek-gba-cheat-devices.htm>.
//! 2. `EnHacklopedia`, "Hacking GBA",
//!    <https://doc.kodewerx.org/hacking_gba.html>.
//! 3. Alma's Guides, Super Mario Advance `CodeBreaker` codes,
//!    <https://almarsguides.com/retro/walkthroughs/gba/games/supermarioadvance/codebreaker/>.
//! 4. Ethereal Games, Advance Wars Code Breaker codes,
//!    <https://etherealgames.com/gba/a/advance-wars/code-breaker-codes-us/>.
//! 5. `SuperCheats`, Pokemon Ruby codes (spaceless v1 line),
//!    <https://www.supercheats.com/gameboyadvance/pokemonrubycodes.htm>.
//! 6. ref: mGBA@c63a312f61a6e48ba3d10b63aa6e9344f0f7801c:src/gba/cheats/gameshark.c:13,65-89,104-280;
//!    src/gba/cheats/parv3.c:12,51-343; src/core/cheats.c:644-797.
//! 7. ref: mGBA@c63a312f61a6e48ba3d10b63aa6e9344f0f7801c:src/gba/cheats/codebreaker.c:26-187,189-340.
//! 8. ref: SkyEmu@c40cef7797143a37ae57dc771cd32899e02191f9:src/gba.h:2835-3200
//!    (v3 only). It treats the v3 fill count as an offset, unlike \[1], \[2]
//!    and \[6]; not adopted.
//! 9. The published vectors \[3]\[4].
//! 10. GBATEK, "Pro Action Replay V3", `gbatek.htm:6515-6625`. Its quoted
//!     address mask differs from the region/offset rule used by \[6]\[8]; the
//!     rule here is theirs.
//! 11. \[2] gives the ROM patch address as a right shift; \[1], \[6] and \[8]
//!     shift left, and the latter is used.
//! 12. Alma's Guides, Mario Kart Super Circuit `GameShark` codes,
//!     <https://almarsguides.com/retro/walkthroughs/gba/games/mariokartsupercircuit/gameshark/>.
//! 13. Alma's Guides, Castlevania: Circle of the Moon Action Replay codes,
//!     <https://almarsguides.com/retro/walkthroughs/gba/games/castlevaniacircleofthemoon/actionreplay/>.
//! 14. Alma's Guides, Super Mario Advance `GameShark` codes,
//!     <https://almarsguides.com/retro/walkthroughs/gba/games/supermarioadvance/gameshark/>.
//! 15. `SuperCheats`, Pokemon Emerald "Cool Codes",
//!     <https://www.supercheats.com/gameboyadvance/pokemon-emerald/3170/ar-codes/cool-codes/>.
//! 16. `SuperCheats`, Pokemon Ruby codes (wild level patch),
//!     <https://www.supercheats.com/gameboyadvance/pokemonrubycodes.htm>.

use crate::{DecodeError, Kind, hex_text, parse_hex};

/// Width of one aligned, little-endian GBA access.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum Width {
    Byte = 1,
    Half = 2,
    Word = 4,
}

/// One live GBA cheat. ROM addresses are CPU addresses in any Game Pak
/// wait-state window. RAM cheats target canonical EWRAM or IWRAM.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RawPatch {
    pub kind: Target,
    pub address: u32,
    pub width: Width,
    pub value: u32,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Target {
    Ram,
    Rom,
}

/// Decode `ADDRESS:VALUE` using two, four or eight hex value digits.
///
/// # Errors
/// Rejects invalid syntax, alignment and targets outside the admitted regions.
pub fn decode_raw(kind: Kind, code: &str) -> Result<RawPatch, DecodeError> {
    let kind = match kind {
        Kind::Ram => Target::Ram,
        Kind::Rom => Target::Rom,
        _ => return Err(DecodeError::OutOfRange("GBA raw cheat formats")),
    };
    let (address, value) = code
        .split_once([':', '='])
        .ok_or(DecodeError::MissingSeparator)?;
    let address = hex_text(address);
    let value = hex_text(value);
    if address.len() != 8 {
        return Err(DecodeError::WrongLength);
    }
    let width = match value.len() {
        2 => Width::Byte,
        4 => Width::Half,
        8 => Width::Word,
        _ => return Err(DecodeError::WrongLength),
    };
    let patch = RawPatch {
        kind,
        address: parse_hex(address, DecodeError::AddressTooWide)?,
        width,
        value: parse_hex(value, DecodeError::ValueTooWide)?,
    };
    patch.validate()?;
    Ok(patch)
}

impl RawPatch {
    /// # Errors
    /// Rejects unaligned, out-of-range or oversized operations.
    pub fn validate(self) -> Result<(), DecodeError> {
        let bytes = u32::from(self.width as u8);
        if self.address % bytes != 0 {
            return Err(DecodeError::OddAddress);
        }
        let admitted = match self.kind {
            Target::Ram => {
                matches!(self.address, 0x0200_0000..=0x0203_ffff | 0x0300_0000..=0x0300_7fff)
            }
            Target::Rom => matches!(self.address, 0x0800_0000..=0x0dff_ffff),
        };
        if !admitted {
            return Err(DecodeError::OutOfRange("GBA cheat memory"));
        }
        if self.width != Width::Word && self.value >= 1 << (bytes * 8) {
            return Err(DecodeError::ValueTooWide);
        }
        Ok(())
    }
}

#[cfg(test)]
mod raw_tests {
    use super::*;

    #[test]
    fn raw_widths_and_alignment() {
        for (text, width, value) in [
            ("0203ffff:AA", Width::Byte, 0xaa),
            ("03007ffe:1234", Width::Half, 0x1234),
            ("03007ffc:12345678", Width::Word, 0x1234_5678),
        ] {
            let patch = decode_raw(Kind::Ram, text).unwrap();
            assert_eq!((patch.width, patch.value), (width, value));
        }
        assert_eq!(
            decode_raw(Kind::Ram, "03000002:12345678"),
            Err(DecodeError::OddAddress)
        );
        assert!(decode_raw(Kind::Ram, "04000130:0000").is_err());
    }
}

mod cipher;
mod device;
mod program;

pub use device::{
    DeviceFormat, ListError, ListNote, decode_device, decode_list, decode_raw_list, detect_device,
};
pub use program::{Operation, Program, Test, Update, ram_address};
