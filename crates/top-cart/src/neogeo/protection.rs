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
//! Proposed recipe tokens (not yet wired in `top-content`): `sma-p-kof99`,
//! `sma-p-garou`, `sma-p-garouh`, `sma-p-mslug3`, `sma-p-mslug3a`,
//! `sma-p-kof2000`.
//!
//! 13. **Region shape and sizing.** The P region must be exactly 9 MiB
//!     (`$900000` bytes); any other length must be rejected without mutating
//!     the buffer. The encrypted program members fill `$100000..$8FFFFF`
//!     (8 MiB). The SMA chip's own 256 KiB (a member the software list loads at
//!     `$0C0000`) fills `$0C0000..$0FFFFF` and is never transformed by any step.
//!     `$000000..$0BFFFF` (768 KiB = 384 Ki 16-bit words) is empty before the
//!     transform and is populated by step (c) below \[1]\[4].
//! 14. **Three steps and conventions.** All words are big-endian 16-bit words
//!     in normalized P byte order (`word i` occupies bytes `2i` high, `2i+1`
//!     low). Both MAME and `FBNeo` agree bit for bit on all three steps and all
//!     six variants (`FBNeo` swaps endianness around its `BITSWAP16` calls,
//!     confirming that every step acts on big-endian 16-bit words) \[4]\[30].
//!     Every permutation row below lists the **input bit index** (`0` = LSB,
//!     MSB on the left) placed into each **output bit** from MSB down to LSB,
//!     left to right (same convention as T3 `Cmc50M1`).
//!
//!     - **(a) Data lines (pure bit permutation, no XOR or inversion).** For
//!       every 16-bit word in `$100000..$8FFFFF` (`$400000` words), permute its
//!       16 data bits according to the variant's 16-bit vector below. Bytes in
//!       `$000000..$0FFFFF` (including `$0C0000..$0FFFFF`) are untouched.
//!     - **(b) Banked address lines (gather, non-aliasing).** Partition the
//!       variant's step (b) byte area (starting at `$100000`) into contiguous
//!       blocks of size `B` (`2 KiB` = 1,024 words / 10-bit word index,
//!       `32 KiB` = 16,384 words / 14-bit word index, or `64 KiB` = 32,768
//!       words / 15-bit word index). For each block, copy the block into a
//!       temporary buffer (no aliasing) and **gather** word `j` from
//!       `buffer[p_b(j)]`, writing the big-endian 16-bit word back to word `j`
//!       of the block.
//!     - **(c) Fixed part (gather, byte offset `base + 2 * p_c(k)`).** For
//!       every word index `k` in `0..$60000` (`393,216` words = `$0C0000`
//!       bytes), compute the 19-bit index `p_c(k)` by keeping bit 18 (`$40000`)
//!       unchanged and bijectively permuting bits 17..0 (`0..$3FFFF`). Read the
//!       big-endian 16-bit word at **byte offset** `base + 2 * p_c(k)` of the
//!       9 MiB region and write it to **byte offset** `2 * k`
//!       (`$000000..$0BFFFF`). Because `p_c` permutes bits 17..0 bijectively
//!       over `0..$3FFFF`, indices `k` in `$40000..$5FFFF` can map to any
//!       `p_c(k)` in `$40000..$7FFFF`; the maximum source byte offset stays
//!       strictly inside `$900000` for every variant (table below).
//!
//!     ```text
//!     Variant   (b) block / bits    (b) area            (c) base   Step order   Max (c) src byte
//!     kof99     2 KiB (10-bit)      $100000..$6FFFFF    $700000    a, b, c      $7F7FFE
//!     garou     32 KiB (14-bit)     $100000..$8FFFFF    $710000    a, c, b      $80FBFE
//!     garouh    32 KiB (14-bit)     $100000..$8FFFFF    $7F8000    a, c, b      $8F6FFE
//!     mslug3    64 KiB (15-bit)     $100000..$8FFFFF    $5D0000    a, c, b      $6CFFEE
//!     mslug3a   64 KiB (15-bit)     $100000..$8FFFFF    $5D0000    a, c, b      $6CBFFE
//!     kof2000   2 KiB (10-bit)      $100000..$739FFF    $73A000    a, b, c      $839DFE
//!     ```
//!
//!     Where the step (c) source lies inside the step (b) area (`garou`,
//!     `garouh`, `mslug3`, `mslug3a`), step (c) MUST read the post-(a), pre-(b)
//!     words (order `a, c, b`). For `kof99` and `kof2000` the step (c) source
//!     lies completely outside the step (b) area, so `a, b, c` and `a, c, b`
//!     produce identical bytes. All six variants have pairwise distinct
//!     permutations in steps (a), (b) and (c) (no pair shares any vector; even
//!     `garou`/`garouh` and `mslug3`/`mslug3a` differ in all three).
//!
//!     **Step (a) data-line permutations (hardware facts, out bit 15 down to 0):**
//!
//!     ```text
//!     Variant   Out bit: 15 14 13 12 11 10  9  8  7  6  5  4  3  2  1  0
//!     kof99              13  7  3  0  9  4  5  6  1 12  8 14 10 11  2 15
//!     garou              13 12 14 10  8  2  3  1  5  9 11  4 15  0  6  7
//!     garouh             14  5  1 11  7  4 10 15  3 12  8 13  0  2  9  6
//!     mslug3              4 11 14  3  1 13  0  7  2  8 12 15 10  9  5  6
//!     mslug3a             2 11 12 14  9  3  1  4 13  7  6  8 10 15  0  5
//!     kof2000            12  8 11  3 15 14  7  0 10 13  6  5  9  2  1  4
//!     ```
//!
//!     **Step (b) banked address-line permutations (hardware facts, right-aligned):**
//!     Rows are right-aligned to the `Out bit` columns: 10-bit rows (`kof99`,
//!     `kof2000`) list output bits 9 down to 0; 14-bit rows (`garou`,
//!     `garouh`) list output bits 13 down to 0; 15-bit rows (`mslug3`,
//!     `mslug3a`) list output bits 14 down to 0. Each entry is the input word-
//!     index bit placed into that column's output bit.
//!
//!     ```text
//!     Variant   Width   Out bit: 14 13 12 11 10  9  8  7  6  5  4  3  2  1  0
//!     kof99     10-bit                          6  2  4  9  8  3  1  7  0  5
//!     garou     14-bit               9  4  8  3 13  6  2  7  0 12  1 11 10  5
//!     garouh    14-bit              12  8  1  7 11  3 13 10  6  9  5  4  0  2
//!     mslug3    15-bit           2 11  0 14  6  4 13  8  9  3 10  7  5 12  1
//!     mslug3a   15-bit          12  0 11  3  4 13  6  8 14  7  5  2 10  9  1
//!     kof2000   10-bit                          4  1  3  8  6  2  7  0  9  5
//!     ```
//!
//!     **Step (c) fixed-part permutations (hardware facts, out bit 18 down to 0):**
//!
//!     ```text
//!     Variant   Out bit: 18 17 16 15 14 13 12 11 10  9  8  7  6  5  4  3  2  1  0
//!     kof99              18 11  6 14 17 16  5  8 10 12  0  4  3  2  7  9 15 13  1
//!     garou              18  4  5 16 14  7  9  6 13 17 15  3  1  2 12 11  8 10  0
//!     garouh             18  5 16 11  2  6  7 17  3 12  8 14  4  0  9  1 10 15 13
//!     mslug3             18 15  2  1 13  3  0  9  6 16  4 11  5  7 12 17 14 10  8
//!     mslug3a            18  1 16 14  7 17  5  8  4 15  6  3  2  0 13 10 12  9 11
//!     kof2000            18  8  4 15 13  3 14 16  2  6 17  7 12 10  0  5 11  1  9
//!     ```
//!
//!     Provenance: `prot_sma.cpp:353-498` \[4], `d_neogeo.cpp:7573-8540` \[30].
//!     Confidence `consensus (MAME, FBNeo)`.
//!
//! ## T5 `Pcm2V1`: NEO-PCM2 sample decryption, first variant (SNK, 1999)
//!
//! 15. **Half swap.** V-A is cut into blocks of `B` bytes (`B` = 4, 8 or 16 per
//!     recipe). Non-`B`-aligned lengths are rejected without mutating the
//!     buffer. In each block the first and second halves are exchanged: byte
//!     `x` of a block goes to `x XOR (B / 2)`. Because `B / 2` is even (2, 4 or
//!     8), byte order and 16-bit word order produce the exact same result. MAME
//!     processes every block. `FBNeo` stops one block before the end and leaves
//!     the last block unchanged \[5]\[30]. Contract MAME, `single-source
//!     (MAME)` for the last block and `consensus (MAME, FBNeo)` for the rest.
//!     V-B is absent on every PCM2 recipe, so the ADPCM-B bus reads the
//!     normalized V-A (`pcm_buses` quirk 2).
//!
//! ## T6 `Pcm2V2`: NEO-PCM2 sample decryption, second variant (Playmore, 2002)
//!
//! 16. **Address and data.** Applies to the first 16 MiB (`$1000000` bytes) of
//!     V-A; slices shorter than 16 MiB are rejected without mutating the
//!     buffer, and bytes at or above 16 MiB are left untouched. All reads come
//!     from the unmodified input snapshot before any write. For every byte
//!     index `i` in `0..$1000000`:
//!     - `dest = (i with bits 0 and 16 exchanged) XOR addr_xor`
//!     - `src = (i + src_offset) mod $1000000`
//!     - `out[dest] = in[src] XOR data_xor[dest & 7]`
//!
//!     **Per-variant constant sets (hardware facts):**
//!
//!     ```text
//!     Var  Sets         src_offset  addr_xor  data_xor[0..7]
//!     0    kof2002*     $000000     $0A5000   F9 E0 5D F3 EA 92 BE EF
//!     1    matrim       $FFCE20     $001000   C4 83 A8 5F 21 27 64 AF
//!     2    mslug5*      $FE2CF6     $04E001   C3 FD 81 AC 6D E7 BF 9E
//!     3    svc          $FFAC28     $0C2000   C3 FD 81 AC 6D E7 BF 9E
//!     4    samsho5*     $FEB2C0     $00A000   CB 29 7D 43 D2 3A C2 B4
//!     5    kof2003*     $FF14EA     $0A7001   4B A4 63 46 F0 91 EA 62
//!     6    samsh5sp*    $FFB440     $002000   4B A4 63 46 F0 91 EA 62
//!     ```
//!
//!     Variants 2 and 3 share one 8-byte key, and variants 5 and 6 share one
//!     8-byte key. Note that `FBNeo` names its two address struct fields in the
//!     opposite order (`nAddressOffset` holds `addr_xor` and `nAddressXor`
//!     holds `src_offset`), with identical constant values. Provenance:
//!     `prot_pcm2.cpp:61-76` \[5], `d_neogeo.cpp:2232-2249` and per-title
//!     callbacks \[30]. Confidence `consensus (MAME, FBNeo)`.
//!
//! ## T7 `K2k2P`: KOF2002-family program block order
//!
//! Proposed recipe tokens (not yet wired in `top-content`): `k2k2-p-a`,
//! `k2k2-p-b`, `k2k2-p-c`.
//!
//! 17. **Block permutation (gather, pure reorder).** Operates on the big-endian
//!     normalized P region (after `WordSwap` load steps), cutting it into
//!     512 KiB (`$80000`-byte) blocks. No data XOR, bit swap, or extra pass is
//!     performed, and there is no ordering constraint with `Cmc50M1`, `CmcC`,
//!     `CmcS`, or `Pcm2V2` (quirk 21). Every order is a **gather** from a
//!     non-aliasing snapshot: `output_block[j] = input_block[s[j]]`.
//!
//!     - **Order A (`kof2002`, `kf2k2pls`, `kf2k2pla`, `matrim`).** Expected P
//!       size is 5 MiB (`$500000`). The first MiB (`$000000..$0FFFFF`, blocks
//!       0 and 1) is unchanged. The eight 512 KiB blocks of `$100000..$4FFFFF`
//!       are reordered with **0-based indices relative to `$100000`** (so index
//!       `k` means byte offset `$100000 + k * $80000`):
//!
//!       ```text
//!       Output block j (rel. $100000):  0  1  2  3  4  5  6  7
//!       Input  block s[j]:              2  5  6  3  0  7  4  1
//!       ```
//!
//!     - **Order B (`samsho5`, `samsho5a`, `samsho5h`).** Expected P size is
//!       8 MiB (`$800000`). All sixteen 512 KiB blocks of `$000000..$7FFFFF`
//!       are reordered with **0-based indices relative to `$000000`**:
//!
//!       ```text
//!       Output block j:  0  1  2  3  4  5  6  7  8  9 10 11 12 13 14 15
//!       Input  block:    0  1 14 13 10  3  4  9  6 15 12  5  2 11  8  7
//!       ```
//!
//!     - **Order C (`samsh5sp`, `samsh5sph`, `samsh5spho`).** Expected P size
//!       is 8 MiB (`$800000`). All sixteen 512 KiB blocks of `$000000..$7FFFFF`
//!       are reordered with **0-based indices relative to `$000000`**:
//!
//!       ```text
//!       Output block j:  0  1  2  3  4  5  6  7  8  9 10 11 12 13 14 15
//!       Input  block:    0  1 10  9 12 11 14  5  2 13  8 15  4  7  6  3
//!       ```
//!
//!     **Sizing rules.** Lengths shorter than the permuted span (`$500000` for
//!     Order A, `$800000` for Orders B and C) or not aligned to 512 KiB
//!     (`$80000`) must be rejected without mutating the buffer. Unlike T4
//!     `SmaP` and T8 `PvcP` (which require exact region sizes because they read
//!     high fixed offsets or rotate the entire upper region), lengths larger
//!     than the permuted span in T7 leave trailing bytes past the span
//!     untouched.
//!     `matrim` uses the same table as `kof2002` in MAME; `FBNeo` computes
//!     Order A via formula (verified identical to the table above) and gives
//!     Orders B and C as identical tables. Provenance: `prot_kof2k2.cpp:25-70`
//!     \[6], `d_neogeo.cpp:2203-2219,10627-10631,11503-11507` \[30].
//!     Confidence `consensus (MAME, FBNeo)`. No runtime device follows: the
//!     KOF2002-family PROG board uses the plain bank latch of the [`super`]
//!     header.
//!
//! ## T8 `PvcP`: NEO-PVC program decryption
//!
//! Recipe tokens wired in `top-content::neogeo::pvc`: `pvc-p-mslug5`,
//! `pvc-p-svc`, `pvc-p-kof2003`, `pvc-p-kof2003h` (device: `pvc`).
//!
//! 18. **Region sizes and endianness.** Expected normalized big-endian P byte
//!     lengths are 8 MiB (`$800000`) for `mslug5`, `mslug5h`, and `svc`, and
//!     9 MiB (`$900000`) for `kof2003` and `kof2003h`; reject shorter or
//!     non-matching lengths without mutating the buffer. All offsets below are
//!     byte offsets in **normalized big-endian P order**. (MAME stores 16-bit
//!     big-endian words in little-endian host order, so `rom[i]` corresponds to
//!     normalized byte `P[i ^ 1]` and `BYTE_XOR_LE(i)` equals the normalized
//!     byte offset directly.)
//!
//!     **Steps (strictly in order (0), (1), (2), (3), (4), (5)):**
//!
//!     - **(0) Last-MiB pre-XOR (9 MiB variants only: `kof2003`, `kof2003h`).**
//!       For every byte offset `x` in `0..$100000` (the entire 1 MiB), XOR
//!       normalized byte `$800000 + x` with raw normalized byte
//!       `$100000 + (x | 2)` before step (1). Because reads come solely from
//!       `$100000..$1FFFFF` and writes go solely to `$800000..$8FFFFF`, this
//!       step never aliases itself. (Algebraically identical to MAME's
//!       host-order indexing because `((x ^ 1) | 2) ^ 1 == x | 2`.)
//!     - **(1) Repeating 32-byte XOR keys `K1` and `K2`.** Using the
//!       pre-relocation byte offset `b`:
//!       - For `b` in `$000000..$0FFFFF`, `P[b] ^= K1[(b ^ 1) mod 32]`.
//!       - For `b` in `$100000..$7FFFFF`, `P[b] ^= K2[(b ^ 1) mod 32]`.
//!
//!       MAME's `rom[i] ^= K[i & 31]` acts on normalized byte `P[i ^ 1]`.
//!       Bytes in `$800000..$8FFFFF` (9 MiB variants) are **not** XOR-ed with
//!       `K2`. (`FBNeo` derives `K1` and `K2` from the last 32 bytes of the
//!       first MiB `$0FFFE0..$0FFFFF` and eighth MiB `$7FFFE0..$7FFFFF`,
//!       bitwise-inverted for `K2` and for `svc`/`kof2003`/`kof2003h` `K1`,
//!       uninverted for `mslug5` `K1`; MAME records the keys explicitly below.)
//!     - **(2) Bit permutation of bits 11..4 (`$100000..$7FFFFF`).** For every
//!       4-byte group `(b0, b1, b2, b3)` starting at `$100000` through
//!       `$7FFFFC` inclusive, form `v = b0 | (b3 << 8)`. MAME's host-order
//!       bytes `(rom[1], rom[2])` map to normalized byte offsets
//!       `(0, 3) = (1 ^ 1, 2 ^ 1)` within the group.
//!       Bits 15..12 and 3..0 are unchanged; bits 11..4 are permuted using the
//!       variant's row below (absolute 16-bit word bit indices, MSB-to-LSB
//!       output bit order). Write `v & $FF` back to `b0` and `v >> 8` back to
//!       `b3`. (`FBNeo` stops early at `$5FFFFF` for `svc` and `$6FFFFF` for
//!       `mslug5` because it keeps those tails as scratch; contract MAME: full
//!       `$100000..$7FFFFF`.)
//!     - **(3) 64 KiB block reorder in `$000000..$0FFFFF` (gather).** Using a
//!       non-aliasing snapshot of the first MiB, output 64 KiB block `j`
//!       (`0` through `15` inclusive; 16 blocks total) comes from input 64 KiB
//!       block `p3(j)` given by the 4-bit permutation / 16-entry table below.
//!     - **(4) 256-byte block reorder above `$0FFFFF` (gather).** Using a
//!       non-aliasing snapshot, for every 256-byte block at offset `o` in
//!       **`$100000..$7FFFFF` (8 MiB variants)** or **`$100000..$8FFFFF`
//!       (9 MiB variants, including `$800000..$8FFFFF`)**, output block `o`
//!       comes from input block `src` where:
//!       - bits 23..20 and 7..0 of `src` equal those of `o` (blocks stay inside
//!         their MiB);
//!       - bits 11..8 of `src` equal `(bits 11..8 of o) XOR xor4`;
//!       - let `f = (o >> 12) & $FF` (the 8-bit field where field bit `0` is
//!         address bit 12 and field bit `7` is address bit 19). Permute `f`
//!         using the variant's 8-bit permutation `p4` below (field-relative bit
//!         indices `0..7`, MSB-to-LSB output bit order), and place the 8-bit
//!         result back into bits 19..12 of `src`.
//!       - Worked example (`mslug5`, `xor4 = $7`, `p4 = 5 4 7 6 1 0 3 2`):
//!         for `o = $120000`, `f = $20` (only field bit 5 = address bit 17 is
//!         set). Because `5` sits in the leftmost column (output field bit 7),
//!         `p4(f) = $80` (address bit 19), and `(0 XOR $7) << 8 = $0700`, so
//!         `src = $180700`.
//!     - **(5) 1 MiB rotate-up relocation (strictly after steps (0)–(4)).**
//!       This is a full **rotate/shift** of all MiB from `$100000` upward, NOT
//!       a two-MiB swap:
//!       - **8 MiB (`mslug5`, `svc`):** `$000000..$0FFFFF` stays; old
//!         `$700000..$7FFFFF` moves to `$100000..$1FFFFF`; old
//!         `$100000..$6FFFFF` moves to `$200000..$7FFFFF`.
//!       - **9 MiB (`kof2003`, `kof2003h`):** `$000000..$0FFFFF` stays; old
//!         `$800000..$8FFFFF` moves to `$100000..$1FFFFF`; old
//!         `$100000..$7FFFFF` moves to `$200000..$8FFFFF`.
//!
//!     Every step (2), (3) and (4) permutation across all four variants is an
//!     involution (self-inverse), so gather and scatter produce identical
//!     results; the specification still uses gather throughout. Beyond the
//!     parameters below (and step (0)/range/relocation size between 8 MiB and
//!     9 MiB), the four variants do not differ.
//!
//!     **Per-variant permutations and constants (hardware facts):**
//!     Every permutation column below lists the **input bit index** placed into
//!     each **output bit** from MSB down to LSB, left to right (same convention
//!     as T3 and T4):
//!     - Step (2) columns are **absolute** 16-bit word bit indices (`11` down
//!       to `4`; bits `15..12` and `3..0` stay unchanged).
//!     - Step (3) columns are **absolute** 4-bit block-index bit indices (`3`
//!       down to `0`).
//!     - Step (4) columns are **field-relative** bit indices of `f = (o >> 12)
//!       & $FF` (output field bit `7` = addr bit 19 down to output field bit
//!       `0` = addr bit 12).
//!
//!     ```text
//!     Variant   Size   Step (2) bits 11..4     Step (3) bits 3..0   Step (4) xor4   Step (4) f bits 7..0 (addr 19..12)   Step (4) end (excl.)
//!     mslug5    8 MiB  10 11  8  9  6  7  4  5   1  0  3  2         $7              5  4  7  6  1  0  3  2               $800000
//!     svc       8 MiB  10 11  8  9  6  7  4  5   2  3  0  1         $A              4  5  6  7  1  0  3  2               $800000
//!     kof2003   9 MiB   5  4  7  6  9  8 11 10   0  1  2  3         $8              4  5  6  7  1  0  3  2               $900000
//!     kof2003h  9 MiB  10 11  8  9  6  7  4  5   1  0  3  2         $4              6  7  4  5  0  1  2  3               $900000
//!     ```
//!
//!     Expanded step (3) 16-entry block tables (`output_64k[j] = input_64k[t[j]]`):
//!     - `mslug5`, `kof2003h`: `0, 4, 8, 12, 1, 5, 9, 13, 2, 6, 10, 14, 3, 7, 11, 15`
//!     - `svc`: `0, 2, 1, 3, 8, 10, 9, 11, 4, 6, 5, 7, 12, 14, 13, 15`
//!     - `kof2003`: `0, 8, 4, 12, 2, 10, 6, 14, 1, 9, 5, 13, 3, 11, 7, 15`
//!
//!     **Per-variant 32-byte XOR keys (hardware facts, index `0..31`):**
//!     (`mslug5` and `kof2003h` share `K1`; `svc` and `kof2003` share `K1`; all
//!     four `K2` keys are distinct.)
//!
//!     ```text
//!     Key                 Bytes 0..15                                       Bytes 16..31
//!     K1 mslug5/kof2003h  C2 4B 74 FD 0B 34 EB D7 10 6D F9 CE 5D D5 61 29   F5 BE 0D 82 72 45 0F 24 B3 34 1B 99 EA 09 F3 03
//!     K1 svc/kof2003      3B 6A F7 B7 E8 A9 20 99 9F 39 34 0C C3 9A A5 C8   B8 18 CE 56 94 44 E3 7A F7 DD 42 F0 18 60 92 9F
//!     K2 mslug5           36 09 B0 64 95 0F 90 42 6E 0F 30 F6 E5 08 30 64   08 04 00 2F 72 09 A0 13 C9 0B A0 3E C2 00 40 2B
//!     K2 svc              69 0B 60 D6 4F 01 40 1A 9F 0B F0 75 58 0E 60 B4   14 04 20 E4 B9 0D 10 89 EB 07 30 90 50 0E 20 26
//!     K2 kof2003          2F 02 60 BB 77 01 30 08 D8 01 A0 DF 37 0A F0 65   28 03 D0 23 D3 03 70 42 BB 06 F0 28 BA 0F F0 7A
//!     K2 kof2003h         2B 09 D0 7F 51 0B 10 4C 5B 07 70 9D 3E 0B B0 B6   54 09 E0 CC 3D 0D 80 99 87 03 90 82 FE 04 20 18
//!     ```
//!
//!     Provenance: `prot_pvc.cpp:99-293` \[7], `d_neogeo.cpp:9882-9926`,
//!     `:10122-10158`, `:11010-11049`, `:11110-11149` \[30]. Confidence
//!     `consensus (MAME, FBNeo)` on algorithm, keys/permutations and structure;
//!     contract MAME for the full step (2) and step (4) ranges. The full 8 MiB
//!     `mslug5` P region matched MAME 0.289 with SHA-256
//!     `29112a94b5c073de95919ab4efbc75427287739eab794ef442d2aa7c886c860f`.
//!
//! ## T9 `Kof98P`: KOF98 program descramble
//!
//! Recipe token: `kof98-p`.
//!
//! 19. **Shape and sizing.** The P region must be exactly 6 MiB (`$600000`
//!     bytes); any other length must be rejected without mutating the buffer.
//!     The first 2 MiB (`$000000..$1FFFFF`) hold an encrypted 1 MiB spread
//!     across both MiB; the last 4 MiB (`$200000..$5FFFFF`) are plain.
//! 20. **Steps (big-endian normalized P bytes).**
//!     - **(a) First-MiB word gather (`$000800..$0FFFFF`).** Bytes
//!       `$000000..$0007FF` (the first 2 KiB) are never changed. From a
//!       non-aliasing snapshot `src` of `$000000..$1FFFFF`, process every
//!       512-byte group `g` (`$000800`, `$000A00`, ..., `$0FFE00`):
//!       1. Within each 16-byte stripe `s` (`0, $10, ..., $F0`) inside the
//!          lower 256 bytes, gather each 16-bit word at lane `L` (`$0, $2, $4,
//!          $6, $8, $A, $C, $E`) from the table below: destination word
//!          `g + s + L` comes from `src[g + s + mib + src_lane + $100]` and
//!          destination word `g + s + L + $100` comes from
//!          `src[g + s + mib + src_lane]`.
//!       2. Address-range override for the four MiB-0 lanes (`$0, $4, $A, $E`):
//!          - For `g < $080000`: keep the swapped halves from sub-step 1.
//!          - For `$080000 <= g < $0C0000`: unswap those four lanes so
//!            `g + s + lane` reads `src[g + s + lane]` and `g + s + lane + $100`
//!            reads `src[g + s + lane + $100]`.
//!          - For `g >= $0C0000`: swap those four lanes relative to the unswapped
//!            positions (`g + s + lane` reads `src[g + s + lane + $100]` and
//!            `g + s + lane + $100` reads `src[g + s + lane]`).
//!       3. Finally, overwrite the four group-header words (taking precedence
//!          over sub-steps 1 and 2): `g + $000` <- `src[g + $000000]`,
//!          `g + $002` <- `src[g + $100000]`, `g + $100` <- `src[g + $000100]`,
//!          `g + $102` <- `src[g + $100100]`.
//!
//!       ```text
//!       Dest lane L   Source MiB (mib)   Source lane (src_lane)
//!       $0            $000000            $0
//!       $2            $100000            $0
//!       $4            $000000            $4
//!       $6            $100000            $4
//!       $8            $100000            $A
//!       $A            $000000            $A
//!       $C            $100000            $E
//!       $E            $000000            $E
//!       ```
//!
//!     - **(b) Plain bank relocation.** Copy the 4 MiB at `$200000..$5FFFFF`
//!       down to `$100000..$4FFFFF` (non-aliasing / memmove). Bytes
//!       `$500000..$5FFFFF` keep their pre-move values (duplicating
//!       `$400000..$4FFFFF`).
//!
//!     MAME's table formulation (`prot_kof98.cpp:28-74` \[8]) and `FBNeo`'s
//!     eight address XOR rules (`d_neogeo.cpp:7037-7069` \[30]) were verified
//!     mathematically to match across all 1,046,528 bytes in `$000800..$0FFFFF`
//!     (0 differences). Confidence `consensus (MAME, FBNeo)`.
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
//! Proposed device tokens (not yet wired in `top-content`): `sma-kof99`,
//! `sma-garou`, `sma-garouh`, `sma-mslug3`, `sma-mslug3a`, `sma-kof2000`.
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
//! Sources: `neogeo.cpp:1442-1476` \[2], `prot_sma.cpp:172-322` \[4],
//! `geo_sma.h:36-126` \[21], `d_neogeo.cpp:7592-8576` \[30].
//!
//! 24. **ID register.** A word read at `$2FE446` returns `$9A37`. Byte reads
//!     return `$9A` at `$2FE446` and `$37` at `$2FE447`. Confidence `consensus
//!     (MAME, FBNeo)`. Geolith returns the two bytes the other way round on byte
//!     reads \[2]\[20]\[30]. Contract MAME.
//! 25. **Random numbers.** A 16-bit linear feedback shift register. A word read
//!     at either RNG address returns the current 16-bit value and then advances
//!     it once: shift left by one and insert, as the new bit 0, the XOR of bits
//!     2, 3, 5, 6, 7, 11, 12 and 15 of the old value (masked to 16 bits; note
//!     `FBNeo` masks with `$0FFFFF`, which leaves the 16-bit read result
//!     unchanged). At reset the value is `$2345`. Confidence `consensus (MAME,
//!     FBNeo, Geolith)` for the polynomial and the seed \[4]\[20]\[30].
//!     Geolith returns the value *after* advancing, so its sequence is one step
//!     ahead. Contract MAME (value before advancing), `consensus (MAME,
//!     FBNeo)`. On byte reads at either lane of an RNG address (on variants
//!     that have RNG addresses), both MAME (via its 16-bit `read16sm_delegate`
//!     bus dispatch) and `FBNeo` advance the LFSR once and return the matching
//!     big-endian byte (upper byte at even address, lower byte at odd address);
//!     Geolith advances once and always returns the low byte. Contract MAME /
//!     `FBNeo` for byte reads. MAME states the generator was confirmed for
//!     `kof99` only. Geolith also gives `mslug3` and `mslug3a` RNG addresses
//!     (`$2FFFF8`, `$2FFFFA`); MAME and `FBNeo` give none. Contract MAME. Open
//!     hardware questions are U-2431.
//! 26. **Bank register.** A **word** write to the variant's bank register
//!     selects the banked window (`$200000..$2FFFFF`). Byte writes to the bank
//!     register are ignored (matching `FBNeo` and Geolith; MAME installs a
//!     `write16smo_delegate` without `mem_mask`, tracked in U-2432). Six bits
//!     of the written 16-bit word, selected by the variant's bit list below
//!     (listed from index bit 5 MSB down to index bit 0 LSB), form a 6-bit
//!     index into the variant's 64-entry byte-offset table. The banked window
//!     then reads normalized P from byte offset `$100000 + table[index]`. Every
//!     entry in all six tables is a byte offset relative to `$100000`, `table[0]`
//!     is `$000000` for every variant, and the highest reachable window end
//!     (`$100000 + max(table) + $100000 = $8E8000` for `garouh`) stays strictly
//!     within the 9 MiB (`$900000`) P region.
//!
//!     Unlisted entries beyond each variant's populated prefix are `$000000`
//!     in MAME and Geolith (so they select `$100000`). Note that `FBNeo`
//!     stores tables with `$100000` pre-added and leaves trailing static
//!     entries zero-initialized (`$000000` instead of `$100000`). Contract
//!     MAME (`$000000` relative offset = `$100000`). All six selector lists
//!     and populated offset tables match identically across MAME, `FBNeo` and
//!     Geolith (`consensus (MAME, FBNeo, Geolith)` \[4]\[21]\[30]):
//!
//!     **`kof99`** — selector bits (index bit 5..0, MSB to LSB): `5, 12, 10, 8, 6, 14`
//!     (33 populated entries; indices 33..63 are `$000000`):
//!
//!     ```text
//!     00..03: $000000 $100000 $200000 $300000
//!     04..07: $3CC000 $4CC000 $3F2000 $4F2000
//!     08..11: $407800 $507800 $40D000 $50D000
//!     12..15: $417800 $517800 $420800 $520800
//!     16..19: $424800 $524800 $429000 $529000
//!     20..23: $42E800 $52E800 $431800 $531800
//!     24..27: $54D000 $551000 $567000 $592800
//!     28..31: $588800 $581800 $599800 $594800
//!     32..32: $598000
//!     ```
//!
//!     **`garou`** — selector bits (index bit 5..0, MSB to LSB): `12, 14, 6, 7, 9, 5`
//!     (55 populated entries; indices 55..63 are `$000000`):
//!
//!     ```text
//!     00..03: $000000 $100000 $200000 $300000
//!     04..07: $280000 $380000 $2D0000 $3D0000
//!     08..11: $2F0000 $3F0000 $400000 $500000
//!     12..15: $420000 $520000 $440000 $540000
//!     16..19: $498000 $598000 $4A0000 $5A0000
//!     20..23: $4A8000 $5A8000 $4B0000 $5B0000
//!     24..27: $4B8000 $5B8000 $4C0000 $5C0000
//!     28..31: $4C8000 $5C8000 $4D0000 $5D0000
//!     32..35: $458000 $558000 $460000 $560000
//!     36..39: $468000 $568000 $470000 $570000
//!     40..43: $478000 $578000 $480000 $580000
//!     44..47: $488000 $588000 $490000 $590000
//!     48..51: $5D0000 $5D8000 $5E0000 $5E8000
//!     52..54: $5F0000 $5F8000 $600000
//!     ```
//!
//!     **`garouh`** — selector bits (index bit 5..0, MSB to LSB): `13, 11, 2, 14, 8, 4`
//!     (55 non-zero entries; indices 55..63 are explicitly `$000000`):
//!
//!     ```text
//!     00..03: $000000 $100000 $200000 $300000
//!     04..07: $280000 $380000 $2D0000 $3D0000
//!     08..11: $2C8000 $3C8000 $400000 $500000
//!     12..15: $420000 $520000 $440000 $540000
//!     16..19: $598000 $698000 $5A0000 $6A0000
//!     20..23: $5A8000 $6A8000 $5B0000 $6B0000
//!     24..27: $5B8000 $6B8000 $5C0000 $6C0000
//!     28..31: $5C8000 $6C8000 $5D0000 $6D0000
//!     32..35: $458000 $558000 $460000 $560000
//!     36..39: $468000 $568000 $470000 $570000
//!     40..43: $478000 $578000 $480000 $580000
//!     44..47: $488000 $588000 $490000 $590000
//!     48..51: $5D8000 $6D8000 $5E0000 $6E0000
//!     52..55: $5E8000 $6E8000 $6E8000 $000000
//!     56..59: $000000 $000000 $000000 $000000
//!     60..63: $000000 $000000 $000000 $000000
//!     ```
//!
//!     **`mslug3`** — selector bits (index bit 5..0, MSB to LSB): `9, 3, 6, 15, 12, 14`
//!     (49 populated entries; indices 49..63 are `$000000`):
//!
//!     ```text
//!     00..03: $000000 $020000 $040000 $060000
//!     04..07: $070000 $090000 $0B0000 $0D0000
//!     08..11: $0E0000 $0F0000 $120000 $130000
//!     12..15: $140000 $150000 $180000 $190000
//!     16..19: $1A0000 $1B0000 $1E0000 $1F0000
//!     20..23: $200000 $210000 $240000 $250000
//!     24..27: $260000 $270000 $2A0000 $2B0000
//!     28..31: $2C0000 $2D0000 $300000 $310000
//!     32..35: $320000 $330000 $360000 $370000
//!     36..39: $380000 $390000 $3C0000 $3D0000
//!     40..43: $400000 $410000 $440000 $450000
//!     44..47: $460000 $470000 $4A0000 $4B0000
//!     48..48: $4C0000
//!     ```
//!
//!     **`mslug3a`** — selector bits (index bit 5..0, MSB to LSB): `11, 12, 6, 1, 3, 15`
//!     (49 populated entries; indices 49..63 are `$000000`):
//!
//!     ```text
//!     00..03: $000000 $030000 $040000 $070000
//!     04..07: $080000 $0A0000 $0C0000 $0E0000
//!     08..11: $0F0000 $100000 $130000 $140000
//!     12..15: $150000 $160000 $190000 $1A0000
//!     16..19: $1B0000 $1C0000 $1F0000 $200000
//!     20..23: $210000 $220000 $250000 $260000
//!     24..27: $270000 $280000 $2B0000 $2C0000
//!     28..31: $2D0000 $2E0000 $310000 $320000
//!     32..35: $330000 $340000 $370000 $380000
//!     36..39: $390000 $3A0000 $3D0000 $3E0000
//!     40..43: $400000 $410000 $440000 $450000
//!     44..47: $460000 $470000 $4A0000 $4B0000
//!     48..48: $4C0000
//!     ```
//!
//!     **`kof2000`** — selector bits (index bit 5..0, MSB to LSB): `5, 10, 3, 7, 14, 15`
//!     (36 populated entries; indices 36..63 are `$000000`):
//!
//!     ```text
//!     00..03: $000000 $100000 $200000 $300000
//!     04..07: $3F7800 $4F7800 $3FF800 $4FF800
//!     08..11: $407800 $507800 $40F800 $50F800
//!     12..15: $416800 $516800 $41D800 $51D800
//!     16..19: $424000 $524000 $523800 $623800
//!     20..23: $526000 $626000 $528000 $628000
//!     24..27: $52A000 $62A000 $52B800 $62B800
//!     28..31: $52D000 $62D000 $52E800 $62E800
//!     32..35: $618000 $619000 $61A000 $61A800
//!     ```
//!
//!     Open hardware questions are U-2432.
//! 27. **Reset.** The banked window offset resets directly to `0` (showing
//!     normalized P from `$100000`, which also equals `table[0]` for all six
//!     variants) and the RNG resets to `$2345`. The ID has no state.
//! 28. **The plain latch on SMA boards.** MAME installs the SMA register as one
//!     word and leaves the plain bank latch (`$2FFFF0..$2FFFFF`, [`super`]
//!     quirk 2) active on the other addresses of that range. On garou boards
//!     that is the whole range. `FBNeo` and Geolith route all writes to the SMA
//!     handler, which ignores every address except its register. MAME marks
//!     its arrangement as temporary. Contract MAME, recorded as divergence.
//!     Games are not known to write there (U-2432).
//! 29. **No RNG window collision.** On `garou` and `garouh` boards `$2FFFF0`
//!     is an RNG read address only. Reads there return the LFSR value and never
//!     select a bank.
//!
//! ## R2 `PvcDevice`: NEO-PVC RAM, colour conversion and banks
//!
//! ```text
//! Address            Access       Function
//! $200000..$2FDFFF   read         banked P window: P[bank_base + (addr - $200000)] ($00 past end)
//! $2FE000..$2FFFFF   read/write   8 KiB cartridge RAM (word and byte access; reads have no side effects)
//! $2FFFE0..$2FFFE1   write        side effect: unpack the colour word at $2FFFE0
//! $2FFFE2 (result)   read         unpacked G in the high byte, B in the low byte (5 bits each)
//! $2FFFE4 (result)   read         unpacked dark bit in the high byte, R in the low byte
//! $2FFFE8..$2FFFEB   write        side effect: pack G/B ($2FFFE8) and dark/R ($2FFFEA) into $2FFFEC
//! $2FFFF0..$2FFFFF   write        side effect: bank switch (MAME contract; FBNeo/Geolith: $2FFFF0..$2FFFF3, quirk 33)
//! ```
//!
//! 30. **RAM first and reads.** A write always stores its data in the 8 KiB
//!     big-endian RAM first (respecting byte lanes). The side effect then reads
//!     the updated RAM. Reads in `$2FE000..$2FFFFF` return the RAM bytes
//!     directly with no side effects. Reads in `$200000..$2FDFFF` map to
//!     normalized P byte offset `bank_base + (addr - $200000)`, returning `$00`
//!     when that offset is at or past the end of P (U-2433). Confidence
//!     `consensus (MAME, FBNeo, Geolith)` \[7]\[20]\[30].
//! 31. **Unpack.** The big-endian word at `$2FFFE0` is a palette word in the
//!     Neo Geo format: bits 0-3, 4-7 and 8-11 hold the upper four bits of B, G
//!     and R; bits 12, 13 and 14 hold the lowest bit of B, G and R; bit 15 is
//!     the dark bit. The unpack writes each colour as a 5-bit value (upper four
//!     bits shifted up by one, low bit in bit 0) to `$2FFFE3` (B), `$2FFFE2`
//!     (G), `$2FFFE5` (R) and the dark bit as bit 0 of `$2FFFE4`. The other
//!     bits of those bytes become 0. Confidence `consensus (MAME, FBNeo,
//!     Geolith)`.
//! 32. **Pack.** The inverse: B from bits 0-4 of `$2FFFE9`, G from bits 0-4 of
//!     `$2FFFE8`, R from bits 0-4 of `$2FFFEB`, dark from bit 0 of `$2FFFEA`.
//!     The packed big-endian palette word is written to `$2FFFEC..$2FFFED`.
//!     Higher bits of the source bytes are ignored. Confidence `consensus
//!     (MAME, FBNeo, Geolith)`.
//! 33. **Bank switch.** First, using the RAM bytes **before** any modification:
//!     `bank_base = $100000 + (ram[$1FF2] << 16 | ram[$1FF3] << 8 | ram[$1FF0])`,
//!     with no additional mask applied in MAME (`prot_pvc.cpp:71-77` \[7]).
//!     Then update the RAM: byte `$2FFFF1` (`ram[$1FF1]`) becomes `$A0`, bit 0
//!     of byte `$2FFFF0` (`ram[$1FF0]`) is cleared (`&= $FE`), and bit 7 of
//!     byte `$2FFFF2` (`ram[$1FF2]`) is cleared (`&= $7F`). Later reads of
//!     these bytes show the modified values. Under the MAME contract this
//!     formula is **identical** for all four variants (`mslug5`, `svc`,
//!     `kof2003`, `kof2003h`). Confidence `consensus (MAME, FBNeo, Geolith)`
//!     for the formula ordering and RAM side effects relative to each
//!     reference's P layout. `FBNeo` omits the `$100000` because its P layout
//!     differs, and adds a `kof2003` adjustment from header byte `$108` bit 4
//!     for the same reason. In MAME a write (word or either byte lane) to any
//!     address in `$2FFFF0..$2FFFFF` triggers the switch. `FBNeo` and Geolith
//!     trigger only on `$2FFFF0..$2FFFF3`. Contract MAME (U-2433). The base is
//!     a byte offset, not a 1 MiB bank.
//! 34. **Unpack and pack triggers.** In MAME and `FBNeo`, a word write or a
//!     byte write to **either** lane of `$2FFFE0..$2FFFE1` triggers unpack, and
//!     a word write or a byte write to **either** lane of `$2FFFE8..$2FFFEB`
//!     triggers pack (`prot_pvc.cpp:84-94` \[7], `d_neogeo.cpp:2313-2327`
//!     \[30]). Geolith also unpacks on writes to `$2FFFE2..$2FFFE3`, which are
//!     its own result bytes. Contract MAME, `consensus (MAME, FBNeo)`.
//! 35. **Reset and power-on.** The RAM is zero and `bank_base` is `$100000` at
//!     power-on (`FBNeo` clears RAM; MAME's array starts zeroed). MAME's soft
//!     reset is empty, so both RAM and `bank_base` remain unchanged across a
//!     soft reset. U-2433.
//!
//! ## R3 `Kof98Overlay`: KOF98 header overlay
//!
//! 36. **Three states.** A word write of `$0090` to `$20AAAA` selects the
//!     *challenge* state. `$00F0` selects the *header* state. Any other value
//!     leaves the state unchanged. In the challenge state, reads of
//!     `$000100..$000103` return big-endian bytes `$00, $C2, $00, $FD` (words
//!     `$00C2` and `$00FD`). In the header state they return `$4E, $45, $4F,
//!     $2D` (words `$4E45` and `$4F2D`, the ASCII text `NEO-`). In the initial
//!     *default* state they return the normalized P bytes at those addresses.
//!     Confidence `consensus (MAME, FBNeo, Geolith)` for the values and the
//!     trigger \[8]\[20]\[30]. MAME documents that the `$0090` answer was
//!     worked out on real hardware.
//! 37. **Who sees it.** MAME installs a read handler, so data reads and
//!     instruction fetches both see the overlay. `FBNeo` and Geolith change the
//!     P bytes, with the same effect. `FBNeo` also accepts byte writes at
//!     `$20AAAA` and `$20AAAB` (with a missing `break;` fallthrough in its
//!     `$20AAAA` branch that also stores the upper byte as the lower byte).
//!     MAME takes the word only. Geolith ignores a write of `$0055` to
//!     `$205554`; MAME logs `$00AA`. Contract MAME (word writes only). Reset
//!     behaviour: MAME keeps the state across soft reset (its reset is empty)
//!     and starts in the default state at power-on. U-2434.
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
//!     the two high bits become 0. On an 8-bit write, the byte is duplicated
//!     onto both halves of `D0..D15` (byte-lane hardware details for `LOAD = 1`
//!     remain open under U-2435). Confidence `single-source (MAME)`, which
//!     cites the hardware notes of the chip \[9]\[10].
//! 41. **Read.** A read anywhere in `$200000..$2FFFFF` sets EVEN and H from A2
//!     and A3 (no clock) and returns one byte in `D0..D7`, upper byte 0 (so a
//!     byte read returns `0` on an even address and `D0..D7` on an odd
//!     address). Two 4-bit outputs `GA` and `GB` are taken from `SR`. When H is 1, `GA` is
//!     bits 31, 23, 15, 7 (bit 3 to bit 0) and `GB` is bits 30, 22, 14, 6. When
//!     H is 0, `GA` is bits 24, 16, 8, 0 and `GB` is bits 25, 17, 9, 1. When EVEN
//!     is 1, `GA` and `GB` are exchanged. The data bus carries `D0..D7` =
//!     `GA2, GA3, GA0, GA1, GB2, GB3, GB0, GB1`. Confidence `single-source
//!     (MAME)`.
//! 42. **Acceptance vectors.** Geolith and `FBNeo` list six challenge writes
//!     (address and data) with the 32-bit response each expects (returned top
//!     byte first, shifted once per byte by writing any value to a non-LOAD
//!     address such as `$255551` for `H = 0` or `$236009` for `H = 1`;
//!     `EVEN = 1` swaps the two nibbles of the read byte). Verified
//!     mathematically against the pin-level model above
//!     (`geo_m68k.c:247-334`, `d_neogeo.cpp:4624-4760`) \[20]\[30]:
//!
//!     ```text
//!     Write addr   Data     Shift H (addr)       Read addr (EVEN=0 / 1)   Expected 32-bit
//!     $211112      $1111    0 ($255551)          $200000 / $236004        $FF000000
//!     $233332      $3333    1 ($236009)          $236008 / $23600C        $0000FFFF
//!     $244442      $4444    1 ($236009)          $236008 / $23600C        $00FF0000
//!     $255552      $5555    0 ($255551)          $200000 / $236004        $FF00FF00
//!     $256782      $1234    0 ($255551)          $200000 / $236004        $F05A3601
//!     $242812      $1824    0 or 1               $236008 / $23600C        $81422418
//!     ```
//!
//!     (In Geolith/`FBNeo`, reads at `$255550`, `$2FF000`, `$2FFFF0`, `$236000`
//!     return the unswapped top byte and `$236004`, `$23600C` return the
//!     nibble-swapped byte; byte writes to `$236001/$236005/$236009/$23600D/
//!     $255551/$2FF001/$2FFFF1` shift left by 8 bits.) I-NG-PROT1 uses these as
//!     test vectors for the pin-level model, which is the contract. Where
//!     Geolith and `FBNeo` return ROM or 0 for other addresses in the window,
//!     the contract is quirk 41. Open questions: U-2435.
//! 43. **No P banking.** The P of both sets is 1 MiB, and the device replaces
//!     the whole banked window, the plain latch included \[2].
//!
//! ## R5 `MslugxSerial`: Metal Slug X serial protection
//!
//! 44. **State.** A 16-bit command and a 16-bit counter, both 0 at power-on
//!     (MAME constructor; soft reset leaves both unchanged) \[11].
//! 45. **Writes** (word, `$2FFFE0..$2FFFEF`): `$2FFFE0` clears the command.
//!     `$2FFFE2` and `$2FFFE4` OR their data into the command. `$2FFFE6` has no
//!     effect. `$2FFFEA` clears the counter and the command. Other addresses in
//!     the range have no effect. Confidence `consensus (MAME, Geolith)`.
//!     `FBNeo` clears only the counter at `$2FFFEA` and ignores byte writes in
//!     `$2FFFE0..$2FFFEF`. Contract MAME \[11]\[20]\[30].
//! 46. **Reads** (word, any address `$2FFFE0..$2FFFEF`). With command `$0001`:
//!     the result is one bit of a bit stream stored in normalized big-endian P
//!     from byte offset `$0DEDD2`, most significant bit first: bit
//!     `7 - (counter & 7)` of byte `P[$0DEDD2 + ((counter >> 3) & $FFF)]`,
//!     placed in bit 0 (`D0`) with bits 15..1 zero. The counter then increments
//!     (wrapping at 16 bits). With command `$0FFF`: the same bit for index
//!     `s - 1` (wrapping), where `s` is the big-endian word in 68000 work RAM
//!     at `$10F00A`, and the counter does not change. Any other command: 0.
//!     Confidence `consensus (MAME, FBNeo, Geolith)` for the results
//!     \[11]\[20]\[30]. `FBNeo` decodes only `$2FFFE8` for word reads (and
//!     returns P ROM on byte reads); MAME and Geolith decode the whole range
//!     (contract MAME).
//! 47. **Hack flag.** A cartridge chip cannot read 68000 work RAM, so the
//!     `$0FFF` command is an emulator shortcut that all three references
//!     share ("how should this be calculated?" in MAME). The implementation
//!     must register it in `docs/process/HACKS.md` before it lands
//!     (I-NG-PROT1; registered as `HACK-0028`). The real mechanism is U-2436.
//! 48. **Banks.** `$2FFFF0..$2FFFFF` keeps the plain bank latch (P is 5 MiB).
//!
//! ## R6 `CartRam8K` and `VlinerIo`: `BrezzaSoft` cartridges
//!
//! 49. **RAM.** 8 KiB of battery-backed big-endian RAM at `$200000..$201FFF`,
//!     word and byte access. It is zero the first time a cartridge instance is
//!     created and keeps its contents across power cycles and resets (durable
//!     storage per plan D9, I-NG-CARTRAM). Confidence `consensus (MAME, FBNeo,
//!     Geolith)` for the window and size \[2]\[12]\[20]\[30]. Geolith notes
//!     that if the RAM still holds unused credits the game starts directly at
//!     the betting screen. That is expected behaviour, not a fault.
//! 50. **Rest of the banked window.** `FBNeo` and Geolith return `$FFFF` for
//!     every other read in `$202000..$2FFFFF` (except the V-Liner ports) and
//!     ignore writes. Geolith states that the game shows no title screen
//!     otherwise. MAME leaves the plain banked window there. For `jockeygp`
//!     that also reads `$FFFF`, because its P region is filled with `$FF` from
//!     `$100000`. For the V-Liner sets (P of 1 MiB or less) MAME shows the
//!     fixed P data again ([`super`] quirk 5). Contract MAME, recorded as
//!     divergence (U-2437).
//! 51. **V-Liner inputs.** A word read at `$280000` returns the operator panel
//!     (active low, idle `$FFFF`: coin 1 and 2 in bits 0 and 1, operator menu
//!     bit 4, clear credit bit 5, hopper out bit 7, bits 2-3, 6 and 8-15
//!     unknown active low). A word read at `$2C0000` returns an input whose
//!     meaning is unknown: `$0003` when idle in MAME and `FBNeo` (bits 0-1
//!     active low, bits 6-15 active high), `$FFC0` in Geolith (contract MAME).
//!     V-Liner has no controller ports. The P1 byte of `$300000` carries the
//!     panel joystick and four buttons (active low). That is the input profile
//!     of S-NG-MVS (#845), stated here only so the recipe can name it
//!     \[2]\[20]\[30]. `FBNeo` also overrides `$320000` for V-Liner only to
//!     clear bit 7 of the sound reply when sound is pending (`nSoundStatus & 1
//!     == 0`). MAME does not; contract MAME.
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
//! copied into this page. Hardware-fact bit permutations, block tables, keys,
//! constant sets, bank selector lists, bank offset tables, and acceptance
//! vectors are recorded directly in T3 (`Cmc50M1`), T4 (`SmaP`), T6 (`Pcm2V2`),
//! T7 (`K2k2P`), T8 (`PvcP`), T9 (`Kof98P`), R1 (`SmaDevice`), and R4 (`ProCt0`)
//! with provenance citations; the large CMC 256-entry lookup tables and title
//! keys remain cited by data-only line ranges in T1/T3. The set-to-recipe
//! mapping was derived from the software list's `slot` feature and checked
//! against Geolith's per-title table and `FBNeo`'s init functions. Where the
//! three differ, the contract is MAME (the cartridge reference) and the
//! difference is recorded above.
