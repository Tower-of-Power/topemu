// SPDX-License-Identifier: MPL-2.0
//! Neo Geo cartridge protection and encryption: recipes per exact set revision (S-NG-PROT).
//!
//! This is a specification module. It holds no code yet. The load-time
//! transforms are implemented by I-NG-CMC1 (#912), I-NG-SMA1 (#914), I-NG-PCM2
//! (#917), I-NG-KOF2K2 (#919), I-NG-PVC1 (#921) and I-NG-PROT1 (#910) inside
//! the content preparation of `top-content::neogeo` (plan decision D6). The
//! runtime devices are implemented in `top-cart::neogeo` by the same cuts plus
//! I-NG-CARTRAM (#923). Region names, load operations and the recipe schema are
//! in `top-content::neogeo::{layout, catalogue}`. The plain P bank latch is in
//! the [`super`] header, the banked fix fetch is §9.4 of the `top-lspc` header
//! (S-NG-AV), and the address map the devices plug into is
//! `top-core::neogeo::board` (S-NG-SYS).
//!
//! # Used in
//!
//! Neo Geo AES and MVS cartridges that carry a protection or encryption chip
//! (NEO-CMC 042 or 050, NEO-SMA, NEO-PCM2, NEO-PVC, PRO-CT0) or protection logic
//! on the PROG board (the KOF98 and Metal Slug X programmable-logic chips), and
//! the two `BrezzaSoft` gambling cartridges with battery RAM. The same cartridge
//! behaves the same on AES and MVS. Fifty-four entries of the pinned software
//! list (307 entries: 51 licensed releases and three bootlegs that reuse a
//! licensed chip's slot) and five arcade-only V-Liner sets use a recipe from
//! this page \[1]\[2].
//!
//! # Overview
//!
//! Plan decision D6 splits protection into two kinds of work.
//!
//! ```text
//! Kind        Where it runs                         What it is                                   Example
//! transform   content preparation, before the core  a pure function from member bytes to          CMC C decryption, S derived from C,
//!             (top-content, never top-core)          normalized region bytes, applied in order     CMC50 M1, PCM2 V, SMA/PVC/KOF2002/KOF98 P
//! device      the running core (top-cart)           state that the 68000 reads or writes          SMA ID/RNG/banks, PVC RAM, KOF98 overlay,
//!                                                    while the game runs; part of savestates       PRO-CT0, Metal Slug X serial, cart RAM
//! ```
//!
//! A recipe (catalogue layer 2) names, in this order: the load operations that
//! build the six raw regions from members (`layout`), the ordered transform
//! list, the device list, and the fix bank type the LSPC adapter receives
//! (§9.4 of `top-lspc`). After the transforms every region is *normalized*: the
//! core never sees encrypted bytes and never decrypts at run time.
//!
//! **Compatibility identity.** Two cartridges are the same when their recipe id
//! and the SHA-256 of every normalized region (after all transforms) are equal.
//! Raw member hashes (SHA-1, CRC32) only prove which dumps were used. They are
//! provenance and never decide identity (catalogue quirk 7, plan D6).
//!
//! **Late sets combine devices.** From 1999 on, one cartridge carries several
//! chips at once. A recipe therefore lists several transforms and devices, and a
//! set works only when every one of them is present. The recipe table below
//! says which chips each set combines (plan: phase B closes with I-NG-QUAL for
//! this reason).
//!
//! # Vocabulary
//!
//! The names are `TopEmu`'s. They are what catalogue layer 2 stores. The
//! references use their own names for the same ideas. Those names are not
//! stored (data policy in `docs/process/CLEAN-ROOM.md`).
//!
//! ```text
//! Transform             Region(s)        Parameters                                 Section
//! CmcC                  C                chip table set (CMC42 | CMC50), title key   T1
//! CmcS                  S from C         S size (the recipe's declared S size)       T2
//! Cmc50M1               M1 from M1-crypt none (the key comes from the data)          T3
//! SmaP                  P                variant (kof99 | garou | garouh | mslug3 |  T4
//!                                        mslug3a | kof2000)
//! Pcm2V1                VA               block size (4, 8 or 16 bytes)               T5
//! Pcm2V2                VA               variant (one of seven constant sets)        T6
//! K2k2P                 P                block order (A | B | C)                     T7
//! PvcP                  P                variant (mslug5 | svc | kof2003 | kof2003h) T8
//! Kof98P                P                none                                        T9
//!
//! Device                68000 addresses                         Section
//! SmaDevice             $2FE446 ID, RNG pair, bank register      R1
//! PvcDevice             $2FE000-$2FFFFF RAM with side effects    R2
//! Kof98Overlay          $000100-$000103 read, $20AAAA write      R3
//! ProCt0                $200000-$2FFFFF read and write           R4
//! MslugxSerial          $2FFFE0-$2FFFEF read and write           R5
//! CartRam8K             $200000-$201FFF battery RAM              R6
//! VlinerIo              $280000, $2C0000 (plus the panel)        R6
//! Fix bank type         none | 1 (per line) | 2 (per tile)       top-lspc §9.4 (a parameter, not a device here)
//! ```
//!
//! # Recipe table (per exact set revision)
//!
//! One row per set name of the pinned MAME software list, plus the arcade-only
//! V-Liner sets of the MAME driver. A clone with the same row as its parent is
//! listed next to it. "Key" names the title key of T1 by the line of the MAME
//! key list where it is defined (`prot_cmc.h`, \[3]). The keys and tables are
//! hardware facts that the implementation takes from that cited location. This
//! page does not repeat them. Transforms run left to right. "Fix" is the fix
//! bank type, which has a visible effect only when S is larger than 128 KiB
//! (marked `*`). The rows follow the MAME slot assignment \[1]\[2] and were
//! checked against Geolith's per-title board table \[20] and `FBNeo`'s init
//! functions \[30]. Disagreements are in the quirks.
//!
//! ```text
//! Sets                                   Chips on the board             Transforms                                   Devices                Fix   Swlist line
//! fatfury2, ssideki                      PRO-CT0                        -                                            ProCt0                 none  2645, 2885
//! kof98, kof98a, kof98k, kof98ka         PROG logic (overlay)           Kof98P                                       Kof98Overlay           none  7329
//! kof98h (AES)                           none                           -  (plain cartridge, S-NG-CART)               -                      none  7493
//! mslugx                                 PROG logic (serial)            -                                            MslugxSerial           none  7855
//! kof99, kof99h, kof99e, kof99k          NEO-SMA + CMC42                SmaP(kof99), CmcC(42, key :13), CmcS          SmaDevice(kof99)       1     7904
//! kof99ka                                CMC42                          CmcC(42, key :13), CmcS                       -                      1     8080
//! garou, garouha                         NEO-SMA + CMC42                SmaP(garou), CmcC(42, key :14), CmcS          SmaDevice(garou)       1*    8206
//! garouh                                 NEO-SMA + CMC42                SmaP(garouh), CmcC(42, key :14), CmcS         SmaDevice(garouh)      1*    8253
//! mslug3                                 NEO-SMA + CMC42                SmaP(mslug3), CmcC(42, key :15), CmcS         SmaDevice(mslug3)      1*    8487
//! mslug3a                                NEO-SMA + CMC42                SmaP(mslug3a), CmcC(42, key :15), CmcS        SmaDevice(mslug3a)     1*    8533
//! mslug3h                                CMC42                          CmcC(42, key :15), CmcS                       -                      1*    8579
//! kof2000                                NEO-SMA + CMC50                SmaP(kof2000), Cmc50M1, CmcC(50, key :25),    SmaDevice(kof2000)     2*    8633
//!                                                                       CmcS
//! kof2000n                               CMC50                          Cmc50M1, CmcC(50, key :25), CmcS              -                      2*    8677
//! zupapa                                 CMC42                          CmcC(42, key :16), CmcS                       -                      1     3930
//! ganryu                                 CMC42                          CmcC(42, key :17), CmcS                       -                      1     8166
//! s1945p                                 CMC42                          CmcC(42, key :18), CmcS                       -                      1     8390
//! preisle2                               CMC42                          CmcC(42, key :19), CmcS                       -                      1     8438
//! bangbead                               CMC42                          CmcC(42, key :20), CmcS                       -                      1     8731
//! nitd                                   CMC42                          CmcC(42, key :21), CmcS                       -                      1     8771
//! sengoku3, sengoku3a                    CMC42                          CmcC(42, key :22), CmcS                       -                      1     8810
//! kof2001, kof2001h                      CMC50                          Cmc50M1, CmcC(50, key :26), CmcS              -                      1     8893
//! jockeygp, jockeygpa                    CMC50 + 8 KiB battery RAM      Cmc50M1, CmcC(50, key :37), CmcS              CartRam8K              1     9872
//! mslug4, mslug4h                        NEO-PCM2 (SNK) + CMC50         Cmc50M1, CmcC(50, key :27), CmcS, Pcm2V1(8)   -                      1*    8990
//! rotd, rotdh                            NEO-PCM2 (SNK) + CMC50         Cmc50M1, CmcC(50, key :28), CmcS, Pcm2V1(16)  -                      1     9081
//! pnyaa, pnyaaa                          NEO-PCM2 (SNK) + CMC50         Cmc50M1, CmcC(50, key :29), CmcS, Pcm2V1(4)   -                      1     9273
//! kof2002                                PCM2 (Playmore) + CMC50        K2k2P(A), Cmc50M1, CmcC(50, key :30), CmcS,   -                      none  9173
//!                                                                       Pcm2V2(0)
//! matrim                                 PCM2 (Playmore) + CMC50        K2k2P(A), Cmc50M1, CmcC(50, key :31), CmcS,   -                      2*    9224
//!                                                                       Pcm2V2(1)
//! samsho5, samsho5a, samsho5h            PCM2 (Playmore) + CMC50        K2k2P(B), Cmc50M1, CmcC(50, key :32), CmcS,   -                      1     9496
//!                                                                       Pcm2V2(4)
//! samsh5sp, samsh5sph, samsh5spho        PCM2 (Playmore) + CMC50        K2k2P(C), Cmc50M1, CmcC(50, key :33), CmcS,   -                      1     9731
//!                                                                       Pcm2V2(6)
//! mslug5, mslug5h                        NEO-PVC + PCM2 + CMC50         PvcP(mslug5), Pcm2V2(2), Cmc50M1,             PvcDevice              1     9350
//!                                                                       CmcC(50, key :34), CmcS
//! svc                                    NEO-PVC + PCM2 + CMC50         PvcP(svc), Pcm2V2(3), Cmc50M1,                PvcDevice              2*    9445
//!                                                                       CmcC(50, key :35), CmcS
//! kof2003                                NEO-PVC + PCM2 + CMC50         PvcP(kof2003), Pcm2V2(5), Cmc50M1,            PvcDevice              2*    9636
//!                                                                       CmcC(50, key :36), CmcS
//! kof2003h                               NEO-PVC + PCM2 + CMC50         PvcP(kof2003h), Pcm2V2(5), Cmc50M1,           PvcDevice              2*    9679
//!                                                                       CmcC(50, key :36), CmcS
//! vliner, vliner7e, vliner6e,            none (plain) + 8 KiB battery   -                                            CartRam8K, VlinerIo    none  arcade :10330-10390
//!   vliner54, vliner53                   RAM, extra inputs
//! ```
//!
//! Bootleg entries that reuse a licensed chip's slot in the software list are
//! classified here so the importer can name them. Their support level is
//! decided per row (plan D13). Until a later bootleg spec exists they are
//! `listed-only`:
//!
//! ```text
//! ms4plus      bootleg of mslug4: Cmc50M1, CmcC(50, key :27), Pcm2V1(8). Own S member (256 KiB), so no CmcS; fix none.   swlist 10453
//! kf2k2pls,    bootlegs of kof2002: K2k2P(A), Cmc50M1, CmcC(50, key :30), Pcm2V2(0). Own S member, no CmcS; fix none.      swlist 10529
//!   kf2k2pla
//! ```
//!
//! # Load-time transforms
//!
//! All offsets are byte offsets in the *normalized* region (big-endian P, C in
//! pair-interleaved order, layout quirks 2 and 4). Where a reference works on
//! host-order 16-bit words, the statement below has been converted to the
//! normalized byte order. A transform reads the raw region that the load
//! operations built and writes the normalized region in place. Every transform
//! is a bijection or a gather. None of them reads the console's BIOS or the
//! clock, so each is a pure function of the members. Region shapes and sizes
//! (member offsets, declared sizes, P of 1, 5, 6, 8 or 9 MiB) are facts about
//! media read from the pinned software list \[1]. Like the catalogue, they
//! carry no hardware confidence level. Behaviour claims carry one.
//!
//! ## T1 `CmcC`: NEO-CMC sprite (C) decryption
//!
//! 1. **Unit.** C is processed in 4-byte groups, where `groups` is the C region
//!    byte length divided by 4 and group `g` is bytes `4g..4g+3` of the region.
//!    Two passes run in this order: a data pass on every encrypted group `e` in
//!    `0..groups` into a temporary buffer, then an address pass that gathers
//!    each decrypted group `d` from the temporary buffer \[3]\[31].
//! 2. **Data pass.** Let `(in0, in1, in2, in3)` be the four raw bytes at
//!    `4e..4e+3` for encrypted group index `e` (unclamped, `0..groups`), and
//!    let `(out0, out1, out2, out3)` be the four data-pass output bytes for
//!    group `e`. Split the low bytes of `e` as `lo = e & $FF` (bits 0 to 7) and
//!    `hi = (e >> 8) & $FF` (bits 8 to 15), and let `mixed_lo = lo XOR A5[hi]`
//!    (where `A5` is the step-5 address table below).
//!
//!    The four bytes form two couples: `(0, 3)` and `(1, 2)`. Each chip family
//!    provides four 256-byte data tables (`D1` to `D4`, listed in source order
//!    in quirk 4): the **first pair** (`D1`, `D2`) is indexed by `hi` (bits 8
//!    to 15 of `e`), and the **second pair** (`D3`, `D4`) supplies the
//!    per-couple third table indexed by `mixed_lo` (`D3` for couple `(0, 3)`,
//!    `D4` for couple `(1, 2)`). Between the two couples, `D1` and `D2` swap
//!    roles: for `(0, 3)`, `D1[hi]` supplies bits 7 to 1 of the byte-0 mask and
//!    `D2[hi]` supplies bit 0 of the byte-3 mask; for `(1, 2)`, `D2[hi]`
//!    supplies bits 7 to 1 of the byte-1 mask and `D1[hi]` supplies bit 0 of
//!    the byte-2 mask.
//!
//!    Each XOR mask is formed directly from the source table bytes as
//!    `(upper & $FE) | (low & $01)` with no bit shifts and no bitwise
//!    inversion: bits 7 to 1 come from bits 7 to 1 (`& $FE`) of the upper-bits
//!    table byte, and bit 0 comes from bit 0 (`& $01`) of the low-bit table
//!    byte.
//!
//!    ```text
//!    Couple   Output byte   Mask bits 7..1 (& $FE)   Mask bit 0 (& $01)
//!    (0, 3)   byte 0        D1[hi]                   D3[mixed_lo]
//!    (0, 3)   byte 3        D3[mixed_lo]             D2[hi]
//!    (1, 2)   byte 1        D2[hi]                   D4[mixed_lo]
//!    (1, 2)   byte 2        D4[mixed_lo]             D1[hi]
//!    ```
//!
//!    Before applying the XOR masks, each couple conditionally exchanges its
//!    two raw input bytes:
//!    - Couple `(0, 3)`: swap `in0` and `in3` when bit 8 of `e` (bit 0 of `hi`)
//!      is 1. Then `out0` receives that position-0 byte XOR-ed with the byte-0
//!      mask, and `out3` receives the position-3 byte XOR-ed with the byte-3
//!      mask (so when swapped, `out0 = in3 XOR mask0` and `out3 = in0 XOR
//!      mask3`; when not swapped, `out0 = in0 XOR mask0` and `out3 = in3 XOR
//!      mask3`).
//!    - Couple `(1, 2)`: swap `in1` and `in2` when
//!      `(bit 16 of e) XOR (bit 0 of A4[hi])` is 1, where `A4` is the step-4
//!      address table. Then `out1` receives that position-1 byte XOR-ed with
//!      the byte-1 mask, and `out2` receives the position-2 byte XOR-ed with
//!      the byte-2 mask (so when swapped, `out1 = in2 XOR mask1` and `out2 =
//!      in1 XOR mask2`; when not swapped, `out1 = in1 XOR mask1` and `out2 =
//!      in2 XOR mask2`).
//!
//!    The data pass therefore depends on the raw encrypted group index `e`, not
//!    on the decrypted group index `d` \[3]\[31]. Confidence `consensus (MAME,
//!    FBNeo)`.
//! 3. **Address pass.** The decrypted group at index `d` (bytes `4d..4d+3`) is
//!    copied from the data-pass output group at the clamped index derived from
//!    `E(d)` (quirk 5). `E` starts from the 24-bit unsigned group index `d`,
//!    XORs the 8-bit title key into bits 0 to 7, then applies five steps using
//!    the five 256-byte address tables `A1` to `A5`. Each step XORs one byte of
//!    the current index with a table entry chosen by another byte of the
//!    current index:
//!    (1) bits 8 to 15 XOR-ed with `A1[bits 16 to 23]`,
//!    (2) bits 8 to 15 XOR-ed with `A2[bits 0 to 7]`,
//!    (3) bits 16 to 23 XOR-ed with `A3[bits 0 to 7]`,
//!    (4) bits 16 to 23 XOR-ed with `A4[bits 8 to 15]`,
//!    (5) bits 0 to 7 XOR-ed with `A5[bits 8 to 15]`.
//!    Each step sees the result of the previous step. MAME computes `E`
//!    (decrypted to encrypted, gather). `FBNeo` folds a constant chip-wide byte
//!    XOR (`$FB` for CMC42, `$5C` for CMC50) into `D3`, `D4`, `A2`, `A3` (index
//!    XOR), `A5` (value XOR) and its title keys, and computes the inverse in
//!    reverse order (encrypted to decrypted, scatter). The two agree bit for
//!    bit on both passes \[3]\[31]. Confidence `consensus (MAME, FBNeo)`.
//! 4. **Table sets and keys.** There are two sets of nine 256-byte tables: one
//!    for CMC42 and one for CMC50 (`prot_cmc.cpp:92-470`, \[3]). The title key
//!    is one byte per title (`prot_cmc.h:13-37`, \[3]). Both are hardware facts
//!    recorded at those data-only locations. MAME's tables must be paired with
//!    MAME's title keys (not mixed with `FBNeo`'s re-keyed tables). The nine
//!    tables appear in each chip's block in this exact order:
//!
//!    ```text
//!    Order  Role   CMC42 lines   CMC50 lines   Use
//!    1      D1     :92-110       :284-302      data pass, indexed by hi (0/3 upper, 1/2 bit 0)
//!    2      D2     :113-131      :305-323      data pass, indexed by hi (1/2 upper, 0/3 bit 0)
//!    3      D3     :134-152      :326-344      data pass, indexed by mixed_lo (couple 0/3)
//!    4      D4     :155-173      :347-365      data pass, indexed by mixed_lo (couple 1/2)
//!    5      A1     :178-197      :368-386      address step 1 (bits 8-15 ^= A1[bits 16-23])
//!    6      A2     :200-218      :389-407      address step 2 (bits 8-15 ^= A2[bits 0-7])
//!    7      A3     :221-239      :410-428      address step 3 (bits 16-23 ^= A3[bits 0-7])
//!    8      A4     :242-260      :431-449      address step 4 (bits 16-23 ^= A4[bits 8-15]) and 1/2 swap
//!    9      A5     :263-281      :452-470      address step 5 (bits 0-7 ^= A5[bits 8-15]) and mixed_lo
//!    ```
//!
//!    MAME notes that the step-1 table (`A1`) is incomplete for lack of data
//!    (U-2430).
//! 5. **Clamp to the C size and 48 MiB indexing.** After the five address-pass
//!    steps, `E(d)` is reduced to the region. For a power-of-two C size, `E(d)`
//!    is masked with `groups - 1`. For a C of 1.5 times a power of two (48 MiB
//!    = `$3000000` bytes = `$C00000` groups: `mslug4`, `mslug4h`, `ms4plus`,
//!    `preisle2`), let `Q` be that power of two counted in groups (`$800000`,
//!    32 MiB): groups `d` below `Q` mask `E(d)` with `Q - 1`, and groups `d` at
//!    or above `Q` map to `Q + (E(d) & (Q/2 - 1))`.
//!
//!    On 48 MiB C regions, the data pass runs first over every encrypted group
//!    `e` in `0..groups` (`0..$C00000`) using the **raw**, unclamped group
//!    index `e` — including bit 16 of `e` for the couple `(1, 2)` byte exchange
//!    — before the address pass gathers each decrypted group `d` from the
//!    clamped `E(d)` index into the data-pass output. MAME special-cases the
//!    48 MiB (and out-of-scope 96 MiB PCB) sizes; `FBNeo` derives the same
//!    split rule for any size and likewise passes the raw group index
//!    (chunk base plus offset) to the couple `(1, 2)` swap \[3]\[31].
//!    Confidence `consensus (MAME, FBNeo)` on both the data-pass indexing and
//!    the clamp rule. The bytes are confirmed by the whole-region hash against
//!    the oracle (I-NG-QUAL).
//! 6. **C keeps its tail.** `CmcS` reads the last bytes of decrypted C. The C
//!    region is not shortened, so sprite tile codes that reach the tail read
//!    the S data as sprite data, as in MAME and `FBNeo` \[3]\[31].
//!
//! ## T2 `CmcS`: S derived from decrypted C
//!
//! 7. **Source.** CMC cartridges have no S chip. Their S region of declared
//!    size `n` is built from the last `n` bytes of the *decrypted* C region,
//!    so `CmcS` runs after `CmcC`. The recipe declares `n` (128 KiB or 512 KiB in
//!    the catalogue) and has no S member \[1]\[3].
//! 8. **Byte order.** S byte `i` comes from tail byte
//!    `(i with bits 0-4 cleared) + 4 * (i mod 8) + 2 * (1 - bit 3 of i) + (bit 4 of i)`.
//!    Inside each 32-byte tile the eight rows of the S layout (layout quirk 8)
//!    are read from rows of four bytes in the tail, so the C tail holds the fix
//!    tile in sprite-style row order. Confidence `consensus (MAME, FBNeo,
//!    Geolith)`. Geolith applies the same rearrangement when it repairs a
//!    bootleg's S (`geo_neo.c:266-283`) \[3]\[20]\[31].
//! 9. **Sets with their own S.** `ms4plus`, `kf2k2pls` and `kf2k2pla` (bootlegs)
//!    carry an S member and no `CmcS` step. An imported `.neo` S of a CMC set is
//!    never trusted without the recipe (layout quirk 9, `neo_format` quirk 6).
//!
//! ## T3 `Cmc50M1`: CMC50 Z80 program decryption
//!
//! 10. **Input, zero-fill sizing and output.** The `M1-crypt` region is always
//!     declared 512 KiB (`$80000`), even when the encrypted ROM member is
//!     smaller: 128 KiB (`mslug4`, `mslug4h`, `rotd`, `rotdh`, `kof2002`,
//!     `matrim`, and bootlegs `ms4plus`, `kf2k2pls`, `kf2k2pla`), 256 KiB
//!     (`kof2000`, `kof2000n`, `kof2001`, `kof2001h`), or 512 KiB (`pnyaa`,
//!     `pnyaaa`, `mslug5`, `mslug5h`, `svc`, `samsho5*`, `kof2003*`,
//!     `samsh5sp*`, `jockeygp*`). The member loads at offset 0 of `M1-crypt`
//!     and any unfilled bytes up to `$7FFFF` are zero-filled (`$00`, layout
//!     quirk 3) \[1]\[3]\[31]. Both the transform input and the output M1 region
//!     are 512 KiB; the output is plain Z80 program, stored once (layout quirk
//!     10). Because
//!     the address scramble preserves bits 16 to 18 (each 64 KiB block permutes
//!     within itself), every zero-filled upper 64 KiB block past the loaded
//!     member stays `$00` in the 512 KiB output M1 region. MAME then copies the
//!     512 KiB output into its doubled audio image (`slot.cpp:284-292`,
//!     `prot_cmc.cpp:713-714`), which is a mapping detail that `TopEmu` does
//!     not reproduce. Confidence `consensus (MAME, FBNeo)` \[1]\[3]\[31].
//! 11. **Key from the data.** The 16-bit key is the unsigned sum, modulo
//!     65,536, of the first 64 KiB (`$00000..$0FFFF`) of bytes of the
//!     *encrypted* `M1-crypt` region (always wholly inside the loaded member,
//!     whose minimum size is 128 KiB). Confidence `consensus (MAME's 16-bit sum
//!     helper, FBNeo's explicit byte sum)` \[3]\[31].
//! 12. **Address scramble.** For every output address `a` in `0..$80000`,
//!     output byte `a` is `M1-crypt[S(a)]`. `S` keeps bits 16 to 18
//!     (`block = (a >> 16) & 7`, the 64 KiB block) unchanged and transforms the
//!     low 16 bits (`w = a & $FFFF`) in five sequential steps:
//!
//!     1. **Key XOR:** permute the 16-bit key with the fixed key permutation
//!        below and XOR it into `w`.
//!     2. **Per-block permutation:** permute the 16 bits of `w` using row
//!        `block` (`0..7`) of the per-block permutation table below.
//!     3. **Low-byte table XOR:** XOR bits 0 to 7 of `w` with entry
//!        `(w >> 8) & $FF` of the second 256-byte M1 table
//!        (`prot_cmc.cpp:643-661`).
//!     4. **High-byte table XOR:** XOR bits 8 to 15 of `w` with entry `w & $FF`
//!        (using the new low byte from step 3) of the first 256-byte M1 table
//!        (`prot_cmc.cpp:623-641`).
//!     5. **Final bit interleave:** permute the 16 bits of `w` with the fixed
//!        interleave permutation below.
//!
//!     Then `S(a) = (block << 16) | w`.
//!
//!     **Bit-permutation vectors (hardware facts).** Every 16-entry row below
//!     lists the **input bit index** (`0` = LSB, `15` = MSB) placed into each
//!     **output bit** from bit 15 down to bit 0, left to right (so the leftmost
//!     number selects the input bit moved to output bit 15, and the rightmost
//!     number selects the input bit moved to output bit 0). Note that in MAME
//!     and `FBNeo` the per-block matrix is stored LSB-first and reversed when
//!     indexed into their bit-swap helper; every row here is normalized to the
//!     same MSB-to-LSB order (`prot_cmc.cpp:666-688` \[3],
//!     `neo_decrypt.cpp:701-723` \[31]):
//!
//!     ```text
//!     Permutation   Out bit: 15 14 13 12 11 10  9  8  7  6  5  4  3  2  1  0
//!     Key (step 1)           12  0  2  4  8 15  7 13 10  1  3  6 11  9 14  5
//!     Block 0 (step 2)        4  5  9  6 13 11 12  0  8  3  2  1  7 10 14 15
//!     Block 1 (step 2)       12  6  0 10 14  4 13  5  3  2  9 15 11  8  1  7
//!     Block 2 (step 2)        9 12 11 13  5  2  0  4  1 15  7 10  3 14  6  8
//!     Block 3 (step 2)        5 14 12  1 10  0  6 13  7 11  4  3  9 15  8  2
//!     Block 4 (step 2)       11  0  2  5 12  7  4  9 10  8  3 14 15  6 13  1
//!     Block 5 (step 2)       13 10  5  8  1 12 14  6  2  9  0  7  4  3 15 11
//!     Block 6 (step 2)        2  4  7 12  0  3  9 11 14  1 15  6  8 13  5 10
//!     Block 7 (step 2)        6  1 13 15  8  5 10 14 11  4 12  2  0  7  3  9
//!     Final (step 5)          7 15 14  6  5 13 12  4 11  3 10  2  9  1  8  0
//!     ```
//!
//!     The two 256-entry lookup tables are at data-only lines
//!     `prot_cmc.cpp:623-661` \[3] (first table `:623-641` for step 4 high-byte
//!     XOR, second table `:643-661` for step 3 low-byte XOR). `FBNeo` has the
//!     exact same two tables and bit permutations (`neo_decrypt.cpp:648-684`,
//!     `:701-723`) \[31]. Confidence `consensus (MAME, FBNeo)`.
//!
//! ## T4 `SmaP`: NEO-SMA program decryption
//!
//! 13. **Region shape.** The P region is declared 9 MiB. The encrypted program
//!     members fill `$100000..$8FFFFF`. The SMA chip's own 256 KiB (a member
//!     the software list loads at `$0C0000`) fills `$0C0000..$0FFFFF` and is
//!     not transformed. `$000000..$0BFFFF` is empty before the transform and is
//!     built by step (c) below \[1]\[4].
//! 14. **Three steps.** (a) *Data lines*: every 16-bit word of
//!     `$100000..$8FFFFF` has its 16 bits permuted with a per-variant
//!     permutation. (b) *Banked address lines*: the area is cut into blocks of
//!     a per-variant size. Inside each block the word index is permuted with a
//!     per-variant permutation of its bits. (c) *Fixed part*: word `k` of
//!     `$000000..$0BFFFF` (384 Ki words) is copied from word
//!     `base + 2 * p(k)` of the region, where `p` permutes the low 18 bits of
//!     a 19-bit index and keeps bit 18. Permutations: `prot_sma.cpp:353-498`
//!     \[4].
//!
//!     ```text
//!     Variant   (b) blocks               (b) area              (c) base   Step order
//!     kof99     2 KiB (10-bit index)     $100000..$6FFFFF      $700000    a, b, c
//!     garou     32 KiB (14-bit index)    $100000..$8FFFFF      $710000    a, c, b
//!     garouh    32 KiB (14-bit index)    $100000..$8FFFFF      $7F8000    a, c, b
//!     mslug3    64 KiB (15-bit index)    $100000..$8FFFFF      $5D0000    a, c, b
//!     mslug3a   64 KiB (15-bit index)    $100000..$8FFFFF      $5D0000    a, c, b
//!     kof2000   2 KiB (10-bit index)     $100000..$739FFF      $73A000    a, b, c
//!     ```
//!
//!     The order matters where the step (c) source lies inside the step (b)
//!     area (garou, garouh, mslug3, mslug3a): there (c) reads the bytes before
//!     (b) moves them. For kof99 and kof2000 the source lies outside the area,
//!     and `FBNeo`'s order a, c, b gives the same bytes as MAME's a, b, c.
//!     Confidence `consensus (MAME, FBNeo)` \[4]\[30].
//!
//! ## T5 `Pcm2V1`: NEO-PCM2 sample decryption, first variant (SNK, 1999)
//!
//! 15. **Half swap.** V-A is cut into blocks of `B` bytes (`B` = 4, 8 or 16 per
//!     recipe). In each block the first and second halves are exchanged: byte
//!     `x` of a block goes to `x XOR B/2`. MAME processes every block. `FBNeo`
//!     stops one block before the end and leaves the last block unchanged
//!     \[5]\[30]. Contract MAME, `single-source (MAME)` for the last block and
//!     `consensus` for the rest. V-B is absent on every PCM2 recipe, so the
//!     ADPCM-B bus reads the normalized V-A (`pcm_buses` quirk 2).
//!
//! ## T6 `Pcm2V2`: NEO-PCM2 sample decryption, second variant (Playmore, 2002)
//!
//! 16. **Address and data.** Applies to the first 16 MiB of V-A. For every
//!     index `i` below 16 MiB: the destination is `i` with bits 0 and 16
//!     exchanged, XOR a per-variant 24-bit constant. The value is the source
//!     byte at `(i + per-variant offset) mod 16 MiB`, XOR-ed with byte
//!     `(destination mod 8)` of a per-variant 8-byte key. The source is the
//!     whole region as loaded (all reads happen before any write). Seven
//!     constant sets exist (variants 0 to 6, `prot_pcm2.cpp:61-76`). Variants
//!     2 and 3 share one 8-byte key, and so do variants 5 and 6. Confidence `consensus (MAME, FBNeo)`
//!     \[5]\[30].
//!
//! ## T7 `K2k2P`: KOF2002-family program block order
//!
//! 17. **Block permutation.** The program is cut into 512 KiB blocks and the
//!     blocks are reordered. Output block `j` is input block `s(j)`. Order A
//!     (`kof2002`, `kf2k2pls`, `matrim`): the eight blocks of `$100000..$4FFFFF`
//!     are permuted and the first MiB is unchanged. Order B (`samsho5`) and order
//!     C (`samsh5sp`): the sixteen blocks of `$000000..$7FFFFF` are permuted.
//!     The orders are at `prot_kof2k2.cpp:25-70`. MAME keeps a separate
//!     function for `matrim` with the same order as `kof2002` \[6]. `FBNeo`
//!     computes order A with a formula and gives B and C as tables
//!     \[30]. Confidence `consensus (MAME, FBNeo)`. No device follows: the
//!     KOF2002-family PROG board uses the plain bank latch of the [`super`]
//!     header.
//!
//! ## T8 `PvcP`: NEO-PVC program decryption
//!
//! 18. **Steps.** For the 9 MiB variants (`kof2003`, `kof2003h`) a step (0)
//!     comes first: each byte `x` of the last MiB (`$800000 + x`) is XOR-ed with
//!     the byte at `$100000 + (x OR 2)`. Then for every variant: (1) every byte
//!     of the first MiB is XOR-ed with byte `(offset mod 32)` of a 32-byte key K1,
//!     and every byte of `$100000..$7FFFFF` with byte `(offset mod 32)` of a key
//!     K2. (2) In each 4-byte group from `$100000` to `$7FFFFF`, bytes 1 and 2
//!     form a 16-bit value (byte 1 low, byte 2 high). Bits 0-3 and 12-15 of
//!     that value stay and bits 4-11 are permuted. (3) In the first MiB the
//!     sixteen 64 KiB blocks are reordered by a permutation of the low four bits
//!     of the block number. (4) Above the first MiB, 256-byte blocks are moved:
//!     the block at offset `o` comes from `o` with bits 8-11 XOR-ed with a
//!     per-variant constant and bits 12-19 permuted. Bits 0-7 and 20-23 do not
//!     change, so blocks stay inside their MiB. (5) Relocation: the last MiB of
//!     the data (`$700000` for 8 MiB, `$800000` for 9 MiB) moves to `$100000`,
//!     and the data that was at `$100000` moves up by 1 MiB. Keys, permutations
//!     and constants per variant: `prot_pvc.cpp:99-293` \[7]. `FBNeo` has the
//!     same structure in its PVC callbacks \[30]. Confidence `consensus (MAME,
//!     FBNeo)` on the structure. The bytes are confirmed by the whole-region
//!     hash against the oracle.
//!
//! ## T9 `Kof98P`: KOF98 program descramble
//!
//! 19. **Shape.** The P members fill `$000000..$5FFFFF` (6 MiB declared). The
//!     first 2 MiB hold an encrypted 1 MiB: the scrambled words of the first
//!     MiB are spread over both MiB. The last 4 MiB are plain.
//! 20. **Steps.** (a) The first MiB is rebuilt word by word from the first two
//!     MiB in groups of 512 bytes. The first 2 KiB (`$000000..$0007FF`) are
//!     never changed. Inside each group, words of the lower and upper 256 bytes
//!     are taken from positions that alternate between the two MiB. The
//!     selection has three variants by address range (below `$080000`,
//!     `$080000..$0BFFFF`, `$0C0000` and above), and four fixed word copies are
//!     made per group. The mapping is data (`prot_kof98.cpp:28-74`) \[8].
//!     `FBNeo` expresses the same descramble as eight address XOR rules
//!     (`d_neogeo.cpp:7037-7069`) \[30]. (b) The 4 MiB at `$200000` move to
//!     `$100000`. The MiB at `$500000..$5FFFFF` keeps its bytes from before the
//!     move, which duplicate `$400000..$4FFFFF`. Confidence `consensus (MAME,
//!     FBNeo)` on the region structure. The two formulations of (a) were not
//!     compared bit by bit. The whole-region hash against the oracle settles
//!     them.
//!
//! ## Cross-cutting transform rules
//!
//! 21. **Order.** The transforms of one recipe touch disjoint regions, except
//!     `CmcS`, which reads C after `CmcC`. The canonical order is P, M1, V, C, S. A
//!     recipe lists its transforms in that order. MAME runs them in a
//!     different order per board, with the same result \[3]-\[7].
//! 22. **Verification.** Each transform is checked by the SHA-256 of the whole
//!     normalized region against the pinned oracle (MAME-for-ai), read before
//!     the first instruction executes (plan: oracle section). Geolith runs only
//!     `.neo` files that `TopEmu` exports, so it confirms that the bytes play,
//!     never that they decrypt.
//! 23. **`.neo` export.** A `.neo` file holds normalized regions, so every
//!     transform above is representable. The devices (R1-R6) and the fix bank
//!     type are not. Export refuses a recipe with a device unless the reader
//!     can identify the recipe by hash (`neo_format` quirk 6, plan F-NG-NEO).
//!
//! # Runtime devices
//!
//! Each device claims the listed 68000 addresses in the cartridge windows
//! (`board` header, address map). An address that no device claims keeps the
//! plain cartridge behaviour of the [`super`] header.
//!
//! ## R1 `SmaDevice`: NEO-SMA ID, random numbers and banks
//!
//! ```text
//! Variant   Bank register   RNG read addresses      ID
//! kof99     $2FFFF0         $2FFFF8, $2FFFFA        $2FE446
//! garou     $2FFFC0         $2FFFCC, $2FFFF0        $2FE446
//! garouh    $2FFFC0         $2FFFCC, $2FFFF0        $2FE446
//! mslug3    $2FFFE4         none                    $2FE446
//! mslug3a   $2FFFE4         none                    $2FE446
//! kof2000   $2FFFEC         $2FFFD8, $2FFFDA        $2FE446
//! ```
//!
//! Sources: `neogeo.cpp:1442-1476` \[2], `geo_sma.h:36-126` \[21],
//! `d_neogeo.cpp:7626,7939,8043,8287,8388,8576` \[30].
//!
//! 24. **ID register.** A word read at `$2FE446` returns `$9A37`. Byte reads
//!     return `$9A` at `$2FE446` and `$37` at `$2FE447`. Confidence `consensus
//!     (MAME, FBNeo)`. Geolith returns the two bytes the other way round on byte
//!     reads \[2]\[20]\[30]. Contract MAME.
//! 25. **Random numbers.** A 16-bit linear feedback shift register. A read at
//!     either RNG address returns the current value and then advances it once:
//!     shift left by one and insert, as the new bit 0, the XOR of bits 2, 3, 5,
//!     6, 7, 11, 12 and 15 of the old value. At reset the value is `$2345`.
//!     Confidence `consensus (MAME, FBNeo, Geolith)` for the polynomial and the
//!     seed \[4]\[20]\[30]. Geolith returns the value *after* advancing, so its
//!     sequence is one step ahead. Contract MAME (value before advancing),
//!     `consensus (MAME, FBNeo)`. A byte read at either address of a pair
//!     advances the generator in `FBNeo` and returns the matching half. MAME
//!     installs word handlers only. Geolith advances on byte reads. MAME says
//!     the generator was confirmed for kof99 only. Geolith also gives `mslug3`
//!     and `mslug3a` RNG addresses (`$2FFFF8`, `$2FFFFA`), MAME and `FBNeo` give
//!     none. Contract MAME. Open questions are U-2431.
//! 26. **Bank register.** A word write to the variant's bank register selects
//!     the banked window. Six data bits, chosen by a per-variant bit list, form
//!     a 6-bit index into a 64-entry offset table. The window then shows P from
//!     `$100000 + offset`. Offsets are not multiples of 1 MiB. The bit lists
//!     and tables are at `prot_sma.cpp:172-322` \[4]. `FBNeo` has the same
//!     tables with `$100000` already added \[30], and Geolith has them in
//!     `geo_sma.h` \[21]. Confidence `consensus (MAME, FBNeo, Geolith)`. Indices
//!     beyond the listed entries read offset 0 in MAME (its tables are padded
//!     with zero). U-2432.
//! 27. **Reset.** The banked window shows `$100000` (bank 0 of the plain rule)
//!     and the RNG is `$2345`. The ID has no state.
//! 28. **The plain latch on SMA boards.** MAME installs the SMA register as one
//!     word and leaves the plain bank latch (`$2FFFF0..$2FFFFF`, [`super`]
//!     quirk 2) active on the other addresses of that range. On garou boards
//!     that is the whole range. `FBNeo` and Geolith route all writes to the SMA
//!     handler, which ignores every address except its register. MAME marks
//!     its arrangement as temporary. Contract MAME, recorded as divergence.
//!     Games are not known to write there (U-2432).
//! 29. **No RNG window collision.** On garou boards `$2FFFF0` is an RNG read
//!     address. Reads there never select a bank.
//!
//! ## R2 `PvcDevice`: NEO-PVC RAM, colour conversion and banks
//!
//! ```text
//! Address            Access       Function
//! $200000..$2FDFFF   read         banked P window (base set below)
//! $2FE000..$2FFFFF   read/write   8 KiB cartridge RAM (word and byte access)
//! $2FFFE0            write        side effect: unpack the colour word at $2FFFE0
//! $2FFFE2 (result)   read         unpacked G in the high byte, B in the low byte (5 bits each)
//! $2FFFE4 (result)   read         unpacked dark bit in the high byte, R in the low byte
//! $2FFFE8, $2FFFEA   write        side effect: pack G/B ($2FFFE8) and dark/R ($2FFFEA) into $2FFFEC
//! $2FFFF0..$2FFFF3   write        side effect: bank switch (MAME: any word $2FFFF0..$2FFFFE, quirk 33)
//! ```
//!
//! 30. **RAM first.** A write always stores its data in the RAM first (with
//!     its byte lanes). The side effect then reads the RAM. Confidence
//!     `consensus (MAME, FBNeo, Geolith)` \[7]\[20]\[30].
//! 31. **Unpack.** The word at `$2FFFE0` is a palette word in the Neo Geo
//!     format: bits 0-3, 4-7 and 8-11 hold the upper four bits of B, G and R;
//!     bits 12, 13 and 14 hold the lowest bit of B, G and R; bit 15 is the
//!     dark bit. The unpack writes each colour as a 5-bit value (upper four
//!     bits shifted up by one, low bit in bit 0) to `$2FFFE3` (B), `$2FFFE2`
//!     (G), `$2FFFE5` (R) and the dark bit as bit 0 of `$2FFFE4`. The other
//!     bits of those bytes become 0. Confidence `consensus (MAME, FBNeo,
//!     Geolith)`.
//! 32. **Pack.** The inverse: B from bits 0-4 of `$2FFFE9`, G from bits 0-4 of
//!     `$2FFFE8`, R from bits 0-4 of `$2FFFEB`, dark from bit 0 of `$2FFFEA`.
//!     The palette word is written to `$2FFFEC`. Higher bits of the source bytes
//!     are ignored. Confidence `consensus (MAME, FBNeo, Geolith)`.
//! 33. **Bank switch.** The new base is
//!     `$100000 + (byte $2FFFF2 << 16 | byte $2FFFF3 << 8 | byte $2FFFF0)`.
//!     Then the RAM is changed: byte `$2FFFF1` becomes `$A0`, bit 0 of byte
//!     `$2FFFF0` is cleared and bit 7 of byte `$2FFFF2` is cleared. A later
//!     read of these bytes shows the changed values. Confidence `consensus
//!     (MAME, FBNeo, Geolith)` for the formula and the side effects, relative
//!     to each reference's P layout. `FBNeo` omits the `$100000` because its
//!     P layout differs, and adds a `kof2003` adjustment from a header byte.
//!     In MAME a write to any word `$2FFFF0..$2FFFFE` triggers the switch.
//!     `FBNeo` and Geolith trigger only on `$2FFFF0..$2FFFF3`. Contract MAME
//!     (U-2433). The base is a byte offset, not a 1 MiB bank.
//! 34. **Unpack and pack triggers.** MAME unpacks on a write to the word at
//!     `$2FFFE0` (either byte). It packs on a write to the words at `$2FFFE8`
//!     or `$2FFFEA`. `FBNeo` agrees. Geolith also unpacks on writes to
//!     `$2FFFE2..$2FFFE3`, which are its own result bytes. Contract MAME,
//!     `consensus (MAME, FBNeo)`.
//! 35. **Reset and power-on.** The RAM is zero at power-on (`FBNeo` clears it,
//!     MAME's array starts zeroed). MAME's reset does not touch it.
//!     The banked window shows `$100000` after reset. U-2433.
//!
//! ## R3 `Kof98Overlay`: KOF98 header overlay
//!
//! 36. **Three states.** A word write of `$0090` to `$20AAAA` selects the
//!     *challenge* state. `$00F0` selects the *header* state. Any other value
//!     leaves the state unchanged. In the challenge state, word reads of
//!     `$000100` and `$000102` return `$00C2` and `$00FD`. In the header state
//!     they return `$4E45` and `$4F2D` (the text `NEO-`). In the initial
//!     *default* state they return the normalized P words at those addresses.
//!     Confidence `consensus (MAME, FBNeo, Geolith)` for the values and the
//!     trigger \[8]\[20]\[30]. MAME documents that the `$0090` answer was
//!     worked out on real hardware.
//! 37. **Who sees it.** MAME installs a read handler, so data reads and
//!     instruction fetches both see the overlay. `FBNeo` and Geolith change the
//!     P bytes, with the same effect. `FBNeo` also accepts byte writes at
//!     `$20AAAA` and `$20AAAB` and builds the 16-bit value from them. MAME
//!     takes the word only. Geolith ignores a write of `$0055` to `$205554`,
//!     MAME logs `$00AA`. Contract MAME. Reset behaviour: MAME keeps the state
//!     (its reset is empty) and starts in the default state at power-on.
//!     U-2434.
//! 38. **Other addresses.** The plain bank latch at `$2FFFF0..$2FFFFF` works
//!     as usual (P is 6 MiB). The overlay is above the BIOS vector overlay
//!     (`$000000..$00007F`) and never overlaps it.
//!
//! ## R4 `ProCt0`: PRO-CT0 (ALPHA-8921, SNK-9201) security mode
//!
//! The PRO-CT0 is the serializer of `top-lspc` §9.5. On `fatfury2` and
//! `ssideki` the PROG board also wires it to the 68000 as a challenge and
//! response device. MAME models the chip at pin level. Geolith and `FBNeo`
//! return fixed answers for the addresses the two games use \[9]\[10]\[20]\[30].
//!
//! 39. **State.** A 32-bit shift register `SR` and three input pins, LOAD,
//!     EVEN and H. Power-on value 0 (MAME).
//! 40. **Write.** A write of any width anywhere in `$200000..$2FFFFF` drives
//!     the pins from the address and clocks the chip once. LOAD is A1, EVEN is
//!     A2 and H is A3. The 32-bit parallel input `C` is built from the data
//!     and the address. `C0..C15` take `D0, D4, D1, D5, D2, D6, D3, D7, D8,
//!     D12, D9, D13, D10, D14, D11, D15`. `C16..C31` take `A4, A8, A5, A9, A6,
//!     A10, A7, A11, A12, A16, A13, A17, A14, A18, A15, A19` in the same
//!     pattern. On the clock edge: if LOAD is 1, `SR` becomes `C`. Otherwise
//!     each of the four bytes of `SR` shifts by two bits on its own. When H is
//!     1 the six low bits of every byte move up two places and the two low
//!     bits become 0. When H is 0 the six high bits move down two places and
//!     the two high bits become 0. Confidence `single-source (MAME)`, which
//!     cites the hardware notes of the chip \[9]\[10].
//! 41. **Read.** A read anywhere in `$200000..$2FFFFF` sets EVEN and H from A2
//!     and A3 (no clock) and returns one byte in `D0..D7`, upper byte 0. Two
//!     4-bit outputs `GA` and `GB` are taken from `SR`. When H is 1, `GA` is
//!     bits 31, 23, 15, 7 (bit 3 to bit 0) and `GB` is bits 30, 22, 14, 6. When
//!     H is 0, `GA` is bits 24, 16, 8, 0 and `GB` is bits 25, 17, 9, 1. When EVEN
//!     is 1, `GA` and `GB` are exchanged. The data bus carries `D0..D7` =
//!     `GA2, GA3, GA0, GA1, GB2, GB3, GB0, GB1`. Confidence `single-source
//!     (MAME)`.
//! 42. **Acceptance vectors.** Geolith and `FBNeo` list six challenge writes
//!     (address and data) with the 32-bit answer each expects, plus the read
//!     addresses where the answer's top byte (or its nibble swap) is returned
//!     and the byte writes that shift the answer by 8 bits
//!     (`geo_m68k.c:247-334`, `d_neogeo.cpp:4624-4760`) \[20]\[30]. These two
//!     sources agree. I-NG-PROT1 uses them as test vectors for the pin-level
//!     model, which is the contract. Where those two sources return ROM or 0
//!     for other addresses in the window, the contract is quirk 41. Open
//!     questions: U-2435.
//! 43. **No P banking.** The P of both sets is 1 MiB, and the device replaces
//!     the whole banked window, the plain latch included \[2].
//!
//! ## R5 `MslugxSerial`: Metal Slug X serial protection
//!
//! 44. **State.** A 16-bit command and a 16-bit counter, both 0 at power-on
//!     (MAME constructor) \[11].
//! 45. **Writes** (word, `$2FFFE0..$2FFFEF`): `$2FFFE0` clears the command.
//!     `$2FFFE2` and `$2FFFE4` OR their data into the command. `$2FFFE6` has no
//!     effect. `$2FFFEA` clears the counter and the command. Other addresses in
//!     the range have no effect. Confidence `consensus (MAME, Geolith)`.
//!     `FBNeo` clears only the counter at `$2FFFEA`. Contract MAME \[11]\[20]\[30].
//! 46. **Reads** (word, any address `$2FFFE0..$2FFFEF`). With command `$0001`:
//!     the result is one bit of a bit stream stored in P from `$0DEDD2`, most
//!     significant bit first. Bit `counter mod 8`, counted from bit 7 down, of
//!     the byte at `$0DEDD2 + ((counter >> 3) & $FFF)`. The counter then
//!     increments. With command `$0FFF`: the same bit for index `s - 1`,
//!     where `s` is the word in 68000 work RAM at `$10F00A`, and the counter
//!     does not change. Any other command: 0. Confidence `consensus (MAME,
//!     FBNeo, Geolith)` for the results \[11]\[20]\[30]. `FBNeo` decodes only
//!     `$2FFFE8`, MAME and Geolith the whole range (contract MAME).
//! 47. **Hack flag.** A cartridge chip cannot read 68000 work RAM, so the
//!     `$0FFF` command is an emulator shortcut that all three references
//!     share ("how should this be calculated?" in MAME). The implementation
//!     must register it in `docs/process/HACKS.md` before it lands
//!     (I-NG-PROT1). The real mechanism is U-2436.
//! 48. **Banks.** `$2FFFF0..$2FFFFF` keeps the plain bank latch (P is 5 MiB).
//!
//! ## R6 `CartRam8K` and `VlinerIo`: `BrezzaSoft` cartridges
//!
//! 49. **RAM.** 8 KiB of battery-backed RAM at `$200000..$201FFF`, word and
//!     byte access. It is zero the first time a cartridge instance is created
//!     and keeps its contents across power cycles (durable storage per plan
//!     D9, I-NG-CARTRAM). Confidence `consensus (MAME, FBNeo, Geolith)` for
//!     the window and size \[2]\[12]\[20]\[30]. Geolith notes that if the RAM
//!     still holds unused credits the game starts directly at the betting
//!     screen. That is expected behaviour, not a fault.
//! 50. **Rest of the banked window.** `FBNeo` and Geolith return `$FFFF` for
//!     every other read in `$202000..$2FFFFF` (except the V-Liner ports) and
//!     ignore writes. Geolith states that the game shows no title screen
//!     otherwise. MAME leaves the plain banked window there. For `jockeygp`
//!     that also reads `$FFFF`, because its P region is filled with `$FF` from
//!     `$100000`. For the V-Liner sets (P of 1 MiB or less) MAME shows the
//!     fixed P data again ([`super`] quirk 5). Contract MAME, recorded as
//!     divergence (U-2437).
//! 51. **V-Liner inputs.** A word read at `$280000` returns the operator panel
//!     (active low: coin 1 and 2 in bits 0 and 1, operator menu bit 4, clear
//!     credit bit 5, hopper out bit 7, other bits unknown). A word read at
//!     `$2C0000` returns an input whose meaning is unknown: `$0003` when idle
//!     in MAME and `FBNeo`, `$FFC0` in Geolith (contract MAME). V-Liner has no
//!     controller ports. The P1 byte of `$300000` carries the panel joystick and
//!     four buttons. That is the input profile of S-NG-MVS (#845), stated here
//!     only so the recipe can name it \[2]\[20]\[30]. `FBNeo` also changes the
//!     reply read at `$320000` for V-Liner only. MAME does not, contract MAME.
//! 52. **Jockey GP.** CMC50 recipe plus the RAM. No extra ports. MAME notes
//!     that two system input bits freeze the game when asserted. That is again
//!     an S-NG-MVS input-profile fact \[2].
//!
//! # Out of scope
//!
//! - Bootleg protection boards (the `boot_*` software-list slots and their
//!   arcade sets: `kof10th`, `kf2k3bl`, `svcboot`, `cthd2003`, `kog`, `sbp` and
//!   others). Plan: issues for later. The catalogue lists them as
//!   `listed-only`.
//! - The dedicated-PCB sets (`ms5pcb`, `svcpcb`, `kf2k3pcb` in MAME's
//!   `neopcb.cpp`) are a different board, not cartridges.
//! - The four multi-play entries with a microcontroller member (layout
//!   overview).
//! - Peripherals (mahjong panel, trackball, NEO-FTC1, dial): I-NG-PAD2.
//! - The link-cable registers of the linkable titles: plan, issues for later.
//!
//! # Known unknowns
//!
//! - U-2430: CMC C scramble coverage (the incomplete step-1 table, and C
//!   sizes of 1.5 times a power of two).
//! - U-2431: SMA random numbers (per-title sequence, byte reads, value before
//!   or after the step, mslug3 addresses, seed on soft reset).
//! - U-2432: SMA register decode (bank register width and lanes, unlisted
//!   indices, whether the plain latch stays live, ID mirrors).
//! - U-2433: PVC trigger ranges, RAM at power-on and reset, bases past P.
//! - U-2434: KOF98 overlay across reset, byte writes and other values.
//! - U-2435: PRO-CT0 register at reset, upper data byte, decode inside the
//!   window, reads and the clock.
//! - U-2436: Metal Slug X serial mechanism (the `$0FFF` command), byte access,
//!   reset.
//! - U-2437: `BrezzaSoft` unclaimed reads, the `$2C0000` input and the first
//!   RAM contents.
//!
//! The banked fix fetch itself is U-2466 (S-NG-AV). The serializer placement
//! is U-2467.
//!
//! # References
//!
//! 1. MAME `neogeo` software list, CC0-1.0, `slot` feature per entry and the
//!    region sizes (`ref: MAME@7713cf7:hash/neogeo.xml`, entry lines in the
//!    recipe table). Slot name table (`ref:
//!    MAME@7713cf7:src/devices/bus/neogeo/slot.cpp:140-202`).
//! 2. MAME arcade driver: chip list of the cartridge boards
//!    (`ref: MAME@7713cf7:src/mame/snk/neogeo.cpp:185-212`), device address
//!    installation per cartridge type (`:1391-1535`, KOF98 `:1434-1437`, SMA
//!    `:1442-1476`, PVC `:1477-1484`, `BrezzaSoft` `:1525-1535`), PVC and SMA bank
//!    pass-through (`:1222-1243`), V-Liner and Jockey GP configs and inputs
//!    (`:2857-2873`, `:3008-3054`), set list (`:11959-12233`).
//! 3. MAME CMC: algorithm notes and tables (`ref:
//!    MAME@7713cf7:src/devices/bus/neogeo/prot_cmc.cpp:34-90,92-470`), C
//!    passes (`:474-551`), table-set choice (`:554-590`), S from C
//!    (`:603-612`), M1 tables (`:623-661`) and scramble/decrypt (`:664-714`),
//!    title keys (`prot_cmc.h:13-37`), per-title boards and fix types
//!    (`cmc.cpp:53-279`, `cmc.h:23-215`), slot audio allocation
//!    (`slot.cpp:284-292`), region zero-fill (`src/emu/romload.cpp:1428-1431`,
//!    `:1507-1510`), arcade `audiocrypt` macros (`neogeo.cpp:2328-2350`).
//! 4. MAME SMA: reset seed (`ref:
//!    MAME@7713cf7:src/devices/bus/neogeo/prot_sma.cpp:24-27`), bank tables
//!    and bit lists (`:172-322`), ID (`:326-329`), RNG (`:332-349`), P
//!    transforms (`:353-498`), boards (`sma.cpp:65-160`, `sma.h:10-128`).
//! 5. MAME PCM2: both variants (`ref:
//!    MAME@7713cf7:src/devices/bus/neogeo/prot_pcm2.cpp:27-90`), boards
//!    (`pcm2.cpp:70-134`, `pcm2.h:13-93`).
//! 6. MAME KOF2002 family: block orders (`ref:
//!    MAME@7713cf7:src/devices/bus/neogeo/prot_kof2k2.cpp:25-70`), boards
//!    (`kof2k2.cpp:72-158`, `kof2k2.h:16-111`).
//! 7. MAME PVC: RAM, colour and bank (`ref:
//!    MAME@7713cf7:src/devices/bus/neogeo/prot_pvc.cpp:33-94`), P transforms
//!    (`:99-293`), boards (`pvc.cpp:72-140`, `pvc.h:16-103`).
//! 8. MAME KOF98: P transform and overlay (`ref:
//!    MAME@7713cf7:src/devices/bus/neogeo/prot_kof98.cpp:28-128`), board
//!    (`kof98.cpp:51-54`).
//! 9. MAME Fatal Fury 2 protection wiring (`ref:
//!    MAME@7713cf7:src/devices/bus/neogeo/prot_fatfury2.cpp:34-73`).
//! 10. MAME ALPHA-8921 pin model (`ref:
//!     MAME@7713cf7:src/devices/machine/alpha_8921.cpp:92-192`), which cites
//!     the PRO-CT0 page of the `NeoGeo` development wiki.
//! 11. MAME Metal Slug X protection (`ref:
//!     MAME@7713cf7:src/devices/bus/neogeo/prot_mslugx.cpp:8-87`).
//! 12. MAME V-Liner RAM (`ref: MAME@7713cf7:src/devices/bus/neogeo/rom.cpp:69-91`).
//! 20. Geolith board handlers (`ref: Geolith@b165a0d:src/geo_m68k.c`): SMA
//!     `:57,89-121,336-389`, PVC `:391-490`, KOF98 `:492-528`, Metal Slug X
//!     `:555-617`, PRO-CT0 `:247-334`, `BrezzaSoft` `:643-679`, RNG seed at
//!     reset `:1287`. Per-title board and fix-type choice
//!     (`src/geo_neo.c:139-372`).
//! 21. Geolith SMA addresses and tables (`ref: Geolith@b165a0d:src/geo_sma.h:36-126`).
//! 30. `FBNeo` driver (`ref: FBNeo@c6e0c69:src/burn/drv/neogeo/d_neogeo.cpp`):
//!     SMA `:2035-2200`, PCM2 `:2203-2270`, PVC `:2271-2380`, Fatal Fury 2
//!     `:4624-4790`, KOF98 `:7037-7146`, Metal Slug X `:7404-7516`, SMA init per
//!     title `:7592-7626,7939,8043,8287,8388,8576`. Gambling boards
//!     (`neo_run.cpp:1108-1150,1244-1260`).
//! 31. `FBNeo` CMC (`ref: FBNeo@c6e0c69:src/burn/drv/neogeo/neo_decrypt.cpp`):
//!     re-keyed C tables (`:77-447`), S from C (`:453-505`), C passes
//!     (`:481-549`), chip init and key XOR (`:608-645`), M1 tables (`:648-684`)
//!     and scramble/decrypt (`:686-741`). Chunked C load (`neogeo.cpp:70-160`),
//!     512 KiB zero-filled Z80 buffer (`neo_run.cpp:713-722`,
//!     `src/burn/burn_memory.cpp:31-45`).
//!
//! Provenance. MAME, Geolith and `FBNeo` were read at the pinned revisions of
//! `docs/process/CLEAN-ROOM.md` (Neo Geo AES / MVS cartridge row). No code was
//! copied into this page. The T3 `Cmc50M1` bit-permutation vectors are recorded
//! directly in T3 as hardware facts with citations; the 256-entry lookup tables
//! and title keys are cited by data-only line ranges and taken from there at
//! implementation time as hardware facts. The set-to-recipe mapping was derived
//! from the software list's `slot` feature and checked against Geolith's
//! per-title table and `FBNeo`'s init functions. Where the three differ, the
//! contract is MAME (the cartridge reference) and the difference is recorded
//! above.
