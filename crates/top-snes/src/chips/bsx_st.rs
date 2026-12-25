// SPDX-License-Identifier: MPL-2.0
//! Satellaview (BS-X MCC, SHVC-031 Memory Pack) and Sufami Turbo (Bandai PT-923).
//!
//! # Used in
//!
//! - Super Famicom BS-X town cartridge (BSC-1A5B9P-01) and its Memory Pack
//!   socket. The Satellaview receiver connects separately to the 28-pin
//!   underside expansion port. Other slotted cartridges have their own
//!   board maps \[2]–\[6], \[11].
//! - Bandai Sufami Turbo Base Cassette and its two mini-cartridge sockets
//!   \[2]–\[6].
//!
//! # Overview
//!
//! The BS-X base ROM supplies the S-CPU reset vector and town program. The
//! MCC selects which device responds to cartridge accesses. The cartridge
//! contains 512 KiB of volatile pseudo-static RAM (PSRAM) for downloads and
//! execution and 32 KiB of battery-backed SRAM for town data. The detachable
//! 8 Mbit (1 MiB) Memory Pack is normally rewritable flash. Slotted games
//! also used immutable mask-ROM Data Packs. The underside receiver has a
//! B-bus interface and a separate analogue `SoundLink` path \[2]–\[7], \[11].
//!
//! The Sufami Turbo BIOS boots the adapter. The S-CPU sees its ROM and two
//! ordered sets of ROM and SRAM windows. Games use the secondary windows
//! to access compatible media and saves. Neither cartridge subsystem
//! has an independent guest CPU. In the offline contract, any timed
//! BS-X clock effect derives from the SNES master timeline \[1]–\[6].
//!
//! # Register / port map
//!
//! The MCC window is banks $00–$0F at $5000–$5FFF. The bank selects a
//! one-bit register. Mesen2 decodes $5000 only within each window and
//! uses D7 (note 2, \[2]–\[4], \[7]).
//!
//! ```text
//! Bank   D7 function                             Reset
//! 00     Ready/IRQ flag candidate                   1
//! 01     Ready/IRQ enable candidate                 1
//! 02     0 LoROM, 1 HiROM (PSRAM and pack)           1
//! 03/04  PSRAM enable, low / high bank group        1 / 0
//! 05/06  PSRAM select, low / high bit               1 / 1
//! 07/08  Base ROM overlay, low / high bank group    1 / 1
//! 09/0A  Memory hole enable, low / high bank group  1 / 0
//! 0B     Memory hole location select               1
//! 0C     Memory Pack write-enable candidate        0
//! 0D     Memory Pack /WP candidate                 0
//! 0E     Apply pending map changes                  —
//! 0F     Undetermined hardware function             —
//! ```
//!
//! The receiver's byte registers occupy $2188–$219F in banks $00–$3F
//! and $80–$BF. The table gives the offline Mesen2 baseline. Only the
//! listed writes have effects (note 7, \[2]).
//!
//! ```text
//! Stream 1  Stream 2  Read                          Write
//! $2188     $218E     Channel bits 7–0              Select bits 7–0
//! $2189     $218F     Channel bits 13–8 in D5–D0    Select bits 13–8
//! $218A     $2190     Prefix queue count            —
//! $218B     $2191     Prefix / accumulate status    Enable prefix, clear its count
//! $218C     $2192     Data byte                     Enable data, clear its count
//! $218D     $2193     Accumulated status            —
//!
//! Shared              Read                          Write
//! $2194               LED / stream control         Latch (D0 enables status read-clear)
//! $2195               $00                          —
//! $2196               $10 receiver status          —
//! $2197               SoundLink / EXT latch        Latch (reset $FF)
//! $2198               $80 serial I/O               —
//! $2199               $01 serial I/O               —
//! $219A               $10                          —
//! $219B–$219F         Console B-bus read result     —
//! ```
//!
//! Sufami Turbo has memory windows and no software-visible bank-switch
//! register. These are all at $8000–$FFFF of the listed banks in the
//! baseline (notes 9–11, \[2]–\[6]).
//!
//! ```text
//! Banks (low / high mirror)     Target
//! $00–$1F / $80–$9F             Adapter BIOS ROM
//! $20–$3F / $A0–$BF             Slot A ROM
//! $40–$5F / $C0–$DF             Slot B ROM
//! $60–$63 / $E0–$E3             Slot A SRAM, if fitted
//! $70–$73 / $F0–$F3             Slot B SRAM, if fitted
//! ```
//!
//! # Behaviour and quirks
//!
//! 1. **Stock BS-X identity and media.** The verified 1,048,576-byte Japan
//!    Rev 1 base ROM has SHA-1
//!    604556b2e62860af18db5a77f2956ebc75450020 and SHA-256
//!    3ce321496edc5d77038de2034eb3fb354d7724afd0bc7fd0319f3eb5d57b984d.
//!    Rev 0 has no verified entry in the project inventory (U-3054).
//!    English translations and DRM-free images each have a separate
//!    non-stock identity, even when their size matches Rev 1. The stock
//!    boot role is the cartridge program on the MCC board (inventory and
//!    consensus on roles, \[1]–\[6]). Distinguish an empty socket, Type 1
//!    flash pack and read-only mask-ROM pack. An empty socket contributes
//!    no memory responder. An explicitly inserted erased flash pack
//!    responds with $FF in array mode. Mask ROM reads mirror to populated
//!    ROM and ignore flash commands (consensus on distinct media,
//!    \[3]–\[6], \[13]). The established PSRAM is on the base cartridge.
//!    Other reported pack types, including RAM packs, leave capacity,
//!    interface and retail provenance open (U-3052). A pack suffix
//!    cannot determine its memory technology. Other slotted hosts,
//!    including Same Game and SD Gundam G Next, require their own
//!    board profiles \[3]\[13].
//!
//! 2. **MCC latch and reset.** Writes to $00–$0D sample D7. A write to
//!    $0E:5000, including zero, makes pending mapping changes visible
//!    together. Reads at $nn:5000 for $00–$0D combine applied D7 with
//!    incoming bus bits D6–D0. $0E/$0F drive D7 low and retain D6–D0.
//!    Other offsets in the window read open bus and ignore writes. Start
//!    with the D7 values in the register map and no pending change.
//!    Mesen2 only stages D7 when it differs from the applied bit, so a
//!    subsequent write of the applied bit before commit leaves the
//!    pending change intact. $00/$01 have no ready IRQ effect in the
//!    baseline. $0F has no map effect. ares and bsnes decode the full
//!    $5xxx window and require D7 on commit. Hardware reports differ on
//!    the hidden and IRQ functions (single-source (Mesen2) for the
//!    baseline, U-3045, \[2]–\[4], \[7]).
//!
//! 3. **Map priority, pack and holes.** The SNES WRAM banks $7E–$7F and
//!    system windows retain their board decode. Cartridge window priority
//!    is base ROM overlay, PSRAM, hole, Memory Pack. Base ROM uses
//!    sequential 32 KiB pages starting at bank $00 or $80 in $8000–$FFFF
//!    through $3F or $BF respectively. A bank group adds $00 (low) or
//!    $80 (high) to each bank in the following descriptions.
//!
//!    In `LoROM`, pack upper halves start at pack offset zero in each
//!    group. Lower halves in group banks $40 onward also start at offset
//!    zero at bank $40 and advance by 32 KiB per bank. In `HiROM`, group
//!    banks $00–$3F select the pack's corresponding upper 32 KiB of a
//!    64 KiB bank, and group banks $40 onward expose the full 64 KiB pack
//!    banks. Pack offsets mirror within the physical array. If $09 (low)
//!    or $0A (high) is set, the following windows in that group are
//!    undriven unless covered by higher priority memory.
//!
//!    ```text
//!    Mode   $0B  Group-relative banks and addresses of hole
//!    LoROM   0   $00–$1F:$8000–$FFFF
//!    LoROM   1   $40–$5F:$0000–$FFFF
//!    HiROM   0   $00–$0F:$8000–$FFFF, $40–$4F:$0000–$FFFF
//!    HiROM   1   $20–$2F:$8000–$FFFF, $60–$6F:$0000–$FFFF
//!    ```
//!
//!    No memory is fitted in the hole. ares and bsnes differ on the
//!    `LoROM` hole's upper half and some aliases. MAME uses a partial decode
//!    (single-source (Mesen2) on exact windows, U-3046, \[2]–\[5], \[7]).
//!
//! 4. **PSRAM and town SRAM.** Both PSRAM enables address a single array.
//!    In `LoROM`, $06:$05 selects base bank $00, $20, $40 or $60 in the
//!    group. Map 16 banks from the base. Banks starting at $00 and $20
//!    use the upper half with a 32 KiB stride. Banks starting at $40 and
//!    $60 use both halves and a 64 KiB stride, mirrored within 512 KiB.
//!    Each enabled group also has lower halves in $70 onward ($70–$7D
//!    in the low group, $F0–$FF in the high group) mapped sequentially
//!    in 32 KiB pages from array offset zero. In `HiROM` the selector
//!    chooses $00, $10, $20 or $30 with eight upper halves and eight
//!    full banks $40 higher, at a 64 KiB stride. The former address
//!    the upper halves of the latter. The enabled `HiROM` group also
//!    maps $20–$3F:$6000–$7FFF as contiguous 8 KiB pages starting at
//!    array offset $6000. Use the selected map at each commit. Edges
//!    where the reference can leave a stale PSRAM window are U-3046.
//!    CPU writes change the addressed PSRAM byte. Store its contents
//!    in snapshots, retain through reset, and initialize it through
//!    deterministic power-on RAM policy. PSRAM has no battery save.
//!    Town SRAM is separate at $10–$17:$5000–$5FFF. Mesen2 extends this
//!    through $1F as a mirror of the 32 KiB. Town saves belong to the
//!    compatible base cartridge save identity and follow it across pack
//!    swaps. Durable flash mutations belong to the pack (notes 6 and
//!    12). Consensus on capacities and the town SRAM window, single-source
//!    (Mesen2) on exact aliases \[2]–\[5], \[7].
//!
//! 5. **Type 1 flash states.** Decode commands after MCC mapping and
//!    mirroring. The Mesen2 baseline accepts commands at array offset
//!    zero. After reset the pack reads the array and has no armed
//!    operation. $00/$FF clears status and information read modes.
//!    $10 or $40 arms a single byte program. The next mapped flash
//!    write supplies both the destination and data, even at offset zero.
//!    It clears selected 1 bits, can never set a programmed 0 bit,
//!    and disarms the operation. $20 followed by $D0 erases the selected
//!    64 KiB block to $FF. Only block zero can be selected by the
//!    reference decoder. $A7 followed by $D0 erases all 16 blocks.
//!    Erases complete synchronously in the comparison. A mismatched
//!    confirmation leaves the array untouched.
//!
//!    $70 makes the next flash read return $80 ready and consume
//!    compatible status, except that extended status has priority at
//!    its two addresses. $71 exposes $C0 at array offset $0002 and $82
//!    at $0004. $75 gives Type 1 pack information at CPU low-15-bit
//!    addresses $7F00–$7F13. There the first and third bytes are M
//!    ($4D) and P ($50), offset $06 is $1A for an 8 Mbit pack, and
//!    other bytes are zero. Other reads use the array. This pack
//!    record is distinct from chip manufacturer/device ID, which ares
//!    and bsnes return after $90. Command gating, one-shot status and
//!    information response are single-source (Mesen2). Multi-block
//!    selection, chip ID, status/busy timing and the fuller command
//!    set remain hardware verification work. MAME's pack handler reads
//!    the array and has no flash write behavior (U-3047, \[2]–\[5], \[7]).
//!
//! 6. **Protection, persistence and state.** Two proposed controls are
//!    MCC $0C (forward pack writes) and $0D (flash /WP). ares and bsnes
//!    distinguish the controls and recognize $77 then $D0 to lock the
//!    addressed block. Their lock operation requires /WP inactive, and
//!    locked blocks reject program and erase while /WP is active. Their
//!    successful erase clears the corresponding lock. The hardware
//!    note describes chip erase with /WP inactive as the route to
//!    clearing locks. Mesen2 records the MCC bits but has no flash lock
//!    state. $77 has no lock effect and the bits do not gate writes in
//!    that baseline (single-source (Mesen2), U-3048, \[2]–\[4], \[7]).
//!
//!    Project policy keeps the imported pack immutable and separates
//!    runtime flash changes from the source image. Bind a durable writable
//!    backing explicitly when persistence is requested. A session-only
//!    binding retains mutations in memory and snapshots. Reopen a durable
//!    backing by its pack save key. Snapshots include flash bytes or an
//!    equivalent verified delta and all observable command, read-mode and
//!    mapping state. Mesen2 snapshots flash changes and saves writable
//!    slotted game packs separately, while its ordinary .bs launch is
//!    session-only. ares saves flash independently of the BIOS \[1]–\[3].
//!
//! 7. **Offline receiver and clock.** Attach the base unit through the
//!    28-pin board interface. Forward unrelated B-bus accesses to the
//!    normal console decoder. A board without this port rejects receiver
//!    attachment. Channels, latches, queue counts and status start at
//!    zero. $2194 starts at $00. Each stream has a 14-bit channel and
//!    separate prefix and data enables. Any nonzero write enables the
//!    respective latch and zeros its count. Both enables are required
//!    for a prefix count. An enabled empty nonzero channel returns a
//!    zero prefix count and reports $0F in the low nibble of its next
//!    prefix, which ORs into status. A disabled prefix or data latch
//!    reads zero. An enabled empty data read holds its last byte,
//!    initially zero. Status reads report accumulated flags and clear
//!    them if $2194 D0 is set. $2197 latches output with `SoundLink`
//!    silent. The fixed readings in the table are reference defaults
//!    (single-source (Mesen2), U-3049, \[2]–\[5], \[11]).
//!
//!    The offline profile supplies only the channel-zero clock reply.
//!    It counts from the date that the session gives at construction,
//!    the player's wall time (ADR-0069), by elapsed emulated master
//!    cycles. The state holds that date and no identity does. Latch date and time at the start of the data read
//!    for a reply (project policy \[1]\[11]). The reference queues one
//!    22-byte reply after an enabled empty poll, visible on access
//!    after one receiver tick (master frequency divided by 1000,
//!    rounded down). Its prefix is $90 (first and last). Offsets
//!    0–9 are $00 $00 $00 $00 $10 $01 $01 $00 $00 $00. Offsets 10–17
//!    are binary second, minute, hour, weekday (Sunday = 1), day,
//!    month and the little-endian full year. Offsets 18–21 are zero.
//!    Consuming 22 bytes retires the data packet. Reading the last
//!    prefix retires the prefix independently. Preserve pending
//!    reply, time phase and latches in snapshots. Mesen2 formats the
//!    reply in host localtime and supports file-fed streams. ares,
//!    bsnes and MAME use a shorter time read with different fields.
//!    The layout and readiness here are single-source (Mesen2) with
//!    the deterministic time source above. Offline mode has no file-fed
//!    or network broadcasts, downloaded channel data or `SoundLink` PCM
//!    \[1]–\[5], \[11].
//!
//! 8. **Boot paths and offline catalog.** Town boot starts at the
//!    selected base ROM's reset vector and leaves file selection,
//!    startup checks, PSRAM copying and handoff to that ROM. Direct
//!    boot is an explicit mode for independently bootable media with
//!    verified native entry and mapping. It requires the same explicit
//!    BS-X roles. A bare pack or a failed town boot cannot select it.
//!    Mesen2 loads the base ROM for .bs and uses town boot. The public
//!    snes9x interface documents both launch modes. Stock-equivalent
//!    direct handoff is unverified (U-3050, \[1]\[2]\[10]).
//!
//!    For pack headers at `LoROM` $7FB0 or `HiROM` $FFB0, the map/speed
//!    field $xFD8 has a low nibble of 0 for `LoROM` or 1 for `HiROM`.
//!    In execution byte $xFD9, D4 mutes `SoundLink`, D6–D5 value 0
//!    requests flash execution and value 1 copies to 512 KiB PSRAM
//!    for execution. Values 2–3 fail. D7 skips the broadcast intro
//!    and D3–D0 lack an established function. The firmware owns these
//!    decisions. It checks allocation and checksums and handles limited
//!    starts at $xFD4–$xFD5 on writable media. The per-download date at
//!    $xFD6–$xFD7 is pack metadata, separate from the receiver's date
//!    reply (single-source (Super Famicom Development Wiki), \[8]).
//!
//!    Label these stock editions **requires broadcast for the original
//!    session**. A local pack and clock alone cannot reproduce them
//!    (historical sources \[5]\[9], U-3051).
//!
//!    - **BS The Legend of Zelda** (Maps 1 and 2) and **BS Zelda:
//!      Ancient Stone Tablets** (all weeks) require live `SoundLink`.
//!      Ancient Stone Tablets also uses PSRAM data required for stock
//!      gameplay. The original BS Zelda has broadcast intro and ending
//!      material.
//!    - **BS F-Zero Grand Prix** (four leagues) and **BS F-Zero Grand
//!      Prix 2** (broadcast episodes) require `SoundLink` and timed
//!      broadcast material. Grand Prix 2's downloadable Practice
//!      edition has a separate identity and excludes the full episodes.
//!    - **BS Fire Emblem: Archanea Saga**, **BS Super Mario USA Power
//!      Challenge**, **BS Super Mario Collection**, **BS Marvelous**
//!      (Camp Arnold and Time Athletic), **BS Dragon Quest I** and
//!      **Excitebike: Bunbun Mario Battle** are `SoundLink` editions.
//!      `SoundLink` classification establishes missing original audio or
//!      cues. Code progress must be verified by revision.
//!    - **Waiwai de Q / Satella-Q** uses live PSRAM content with no
//!      complete Memory Pack program to start offline.
//!
//!    Apply the same label to other evidenced `SoundLink` or live-data
//!    editions. Classify recordings, restorations, practice versions
//!    and independently playable editions by exact identity. An
//!    unclassified pack has unknown broadcast dependence.
//!
//! 9. **Sufami Turbo boot and mapping.** The verified 262,144-byte
//!    Japanese adapter BIOS has SHA-1
//!    ef86ea192eed03d5c413fdbbfd46043be1d7a127 and SHA-256
//!    edacb453da14f825f05d1134d6035f4bf034e55f7cfb97c70c4ee107eabc7342.
//!    Bank $00's reset vector is in the BIOS. Each ROM window advances
//!    in 32 KiB pages and mirrors within the installed ROM size.
//!    Upper bank mirrors see the same data. The ROMs are immutable.
//!    Fitted SRAM mirrors within its actual capacity inside its slot's
//!    SRAM window. Battery-less media have no SRAM responder. ares
//!    describes extended Slot B ROM decode and wider SRAM windows.
//!    MAME agrees on the narrow upper-half SRAM windows and Fullsnes
//!    reports a Slot B lower-half SRAM access. Use the table windows for
//!    the Mesen2 baseline. U-3053 tracks decode outside those windows
//!    and per-board capacities (consensus on slot order and common
//!    window interiors, single-source (Mesen2) on exact overall
//!    apertures, \[1]–\[6]).
//!
//! 10. **Empty sockets and order.** Every composition starts in the
//!     BIOS. Slot selection remains explicit, even with no Slot A.
//!     An empty socket drives neither its ROM nor its SRAM window and
//!     ignores writes. Use the board's normal open-bus handling there.
//!     Slot B is visible as secondary media to BIOS or game code. The
//!     loader never promotes it to A. This is the `TopEmu` composition
//!     contract \[1]. ares, bsnes and MAME have independent sockets.
//!     Mesen2's mini-cart launcher begins with A, and the public snes9x
//!     interface documents all four combinations. The exact stock
//!     B-only prompt remains U-3053 \[2]–\[6], \[10].
//!
//!     ```text
//!     Slot A  Slot B  Guest-visible result
//!     filled  empty   BIOS boots A, B does not respond
//!     filled  filled  BIOS boots A, B available for guest linking
//!     empty   filled  BIOS runs, only B media visible, no A handoff
//!     empty   empty   BIOS runs with both sockets undriven
//!     ```
//!
//! 11. **Per-cartridge saves and links.** Each cartridge that provides
//!     SRAM owns an independent array. Game code can inspect B's ROM
//!     and read or write B's SRAM through the B aperture. Compatibility,
//!     pairing and stored data interpretation belong to guest software.
//!     SD Gundam Generations and SD Ultra Battle have linkable releases.
//!     Some titles need their B cartridge to have saved data from a
//!     previous A-slot run. Determine SRAM capacity from verified board
//!     facts or validated mini-cart metadata. The header declares 2 KiB
//!     units at file offset $37. Mesen2 uses embedded title markers for
//!     known 2 KiB and 8 KiB titles. These are comparison evidence and
//!     do not replace D8 resolution. Persist by cartridge and layout,
//!     so a physical cartridge's save can follow it from A to B. Two
//!     simultaneous instances of the same ROM still need distinct
//!     writable save identities. Their live arrays are independent.
//!     The adapter has no shared save store and does not synthesize
//!     link data, initialize B from A or merge saves (consensus on
//!     independent SRAM and guest-controlled linking, project policy
//!     on identity, \[1]–\[6], \[10]).
//!
//! 12. **Atomic resolution and identity (`TopEmu` contract).** Under
//!     D2/D8 and #859, a bare .bs returns `CompositionRequired` with the
//!     Memory Pack role and a bare .st returns it with the Sufami
//!     mini-cartridge role. The explicit manifest, CLI or UI selects
//!     the host and pack or the adapter and ordered A/B, including
//!     explicit empties. For BS-X the board, receiver presence, boot
//!     profile and start date are also explicit configuration.
//!     Validate the user-supplied firmware role and digest before
//!     construction. A missing BIOS yields a typed missing firmware
//!     diagnostic naming the role and accepted stock identity. An image
//!     with the wrong digest yields a typed identity mismatch, even
//!     with a correct name and size. An explicit non-stock selection,
//!     if supported, binds a distinct identity. Filenames cannot infer
//!     slots or select firmware on their own. Keep source, base,
//!     ordered patch-chain and final digests. Session identity binds
//!     the board, each member's identity in its role (or explicit
//!     empty), and startup configuration. Swapping A and B changes
//!     that identity. Battery keys are separate and exclude unrelated
//!     slot changes. Failed resolution publishes no session, map or
//!     save mutation. Reject a savestate with a different composition
//!     before mutating live state. Stage 2 assigns and versions
//!     state chunks under the append-only schema rules \[1]\[11].
//!
//! # Known unknowns
//!
//! - [U-3045](../../../../docs/unknowns/U-3045-bsx-mcc-register-decode.md) — MCC aliasing, reset, pending latches, /IRQ and $0F.
//! - [U-3046](../../../../docs/unknowns/U-3046-bsx-mcc-memory-map.md) — map edges, holes and PSRAM overlay transitions.
//! - [U-3047](../../../../docs/unknowns/U-3047-bsx-flash-command-timing.md) — Type 1 flash commands and status/busy timing.
//! - [U-3048](../../../../docs/unknowns/U-3048-bsx-flash-protection.md) — write gating, block lock and /WP.
//! - [U-3049](../../../../docs/unknowns/U-3049-bsx-offline-receiver.md) — receiver idle bits, absent channel and time reply.
//! - [U-3050](../../../../docs/unknowns/U-3050-bsx-direct-handoff.md) — stock-to-program handoff state for direct launch.
//! - [U-3051](../../../../docs/unknowns/U-3051-bsx-broadcast-dependencies.md) — per-revision broadcast dependencies and offline progress.
//! - [U-3052](../../../../docs/unknowns/U-3052-bsx-pack-technology.md) — alternate pack types, wiring and RAM-pack provenance.
//! - [U-3053](../../../../docs/unknowns/U-3053-sufami-slot-decode.md) — full decode, absent-slot BIOS behavior and physical SRAM capacities.
//! - [U-3054](../../../../docs/unknowns/U-3054-bsx-rev0-identity.md) — verified Rev 0 identity and compatibility.
//!
//! # References
//!
//! 1. `TopEmu`, [M-SNES #651](https://github.com/Tower-of-Power/topemu/issues/651)
//!    (D1/D2/D8/D10), [cartridge spec #859](https://github.com/Tower-of-Power/topemu/issues/859)
//!    (crates/top-cart/src/snes/mod.rs:196–216),
//!    [this brief #918](https://github.com/Tower-of-Power/topemu/issues/918),
//!    and corpus/firmware/snes-inventory.toml:187–205 (verified digests).
//! 2. Mesen2 at [20ba206cef5ba207c21203176d02cb9f43dda9fb](https://github.com/SourMesen/Mesen2/tree/20ba206cef5ba207c21203176d02cb9f43dda9fb).
//!    Under Core/SNES/, Coprocessors/BSX/BsxCart.cpp:14–38,46–198 (MCC),
//!    Coprocessors/BSX/BsxMemoryPack.cpp:9–62,64–99,116–163 (commands and
//!    persistence), Coprocessors/BSX/BsxSatellaview.cpp:18–118,135–143
//!    (B-bus), Coprocessors/BSX/BsxStream.cpp:13–65,76–257,260–275
//!    (empty stream and time), MemoryMappings.cpp:6–42 (aliases),
//!    BaseCartridge.cpp:44–73,395–415,418–448,544–554,609–629,670–691
//!    (loading and saves), and Coprocessors/SufamiTurbo/SufamiTurbo.h:39–140
//!    (slots). Also Core/Shared/FirmwareHelper.h:172–205 and
//!    UI/Interop/FirmwareTypeExtensions.cs:21–30 (firmware roles).
//! 3. ares at [f14ca4059b788e1f8e57ccafa98d70b0bdfcb558](https://github.com/ares-emulator/ares/tree/f14ca4059b788e1f8e57ccafa98d70b0bdfcb558).
//!    Under ares/sfc/, coprocessor/mcc/mcc.cpp:9–74,85–250,
//!    slot/bsmemory/bsmemory.cpp:144–215,217–307,343–355,438–503,
//!    expansion/satellaview/satellaview.cpp:1–125,
//!    cartridge/load.cpp:148–182 and slot/sufamiturbo/memory.cpp:1–19.
//!    Also mia/Database/Super Famicom Boards.bml:9–55,969–981,
//!    and mia/medium/sufami-turbo.cpp:18–74.
//! 4. bsnes [v115, 8e80d2f8a43e34a82931e25143b279e5fbcfaedc](https://github.com/bsnes-emu/bsnes/tree/8e80d2f8a43e34a82931e25143b279e5fbcfaedc).
//!    Under bsnes/sfc/, coprocessor/mcc/mcc.cpp:11–78,89–253,
//!    slot/bsmemory/bsmemory.cpp:137–202,267–292,334–340,430–488,
//!    expansion/satellaview/satellaview.cpp:12–125, and
//!    cartridge/load.cpp:85–115,221–255. BS-X overlaps with ares and
//!    is counted as shared evidence where applicable.
//! 5. MAME [0.289, f34f02505e32c1993c6a782b6814232cbfc74e36](https://github.com/mamedev/mame/tree/f34f02505e32c1993c6a782b6814232cbfc74e36).
//!    src/devices/bus/snes/bsx.cpp:5–12,131–233,286–455,533–547,
//!    src/devices/bus/snes/sufami.cpp:59–154,
//!    `src/devices/bus/snes/snes_slot.cpp:176–213`,
//!    hash/snes.xml:341–343,9442–9470,67869–67879,
//!    `hash/snes_strom.xml:73–217` and
//!    `hash/snes_bspack.xml:81–126,306–674,984–1123,1211–1285,1805–1931`.
//!    The local research mirror at 38d342ae00aeed50494d00697b8ca14d56c7bdc1
//!    contains research tooling. Citations use the upstream tag.
//! 6. Martin Korth, [Fullsnes](https://problemkaputt.de/fullsnes.htm),
//!    Satellaview MCC, receiver, cartridge hardware, and Sufami Turbo
//!    hardware and headers ([numbered mirror](https://patrickjohnston.org/ASM/ROM%20data/snestek.htm),
//!    lines 7500–8053).
//! 7. `ikari_01` and Martin Korth, [BS-X MMIO](https://wiki.superfamicom.org/bs-x-mmio)
//!    (decode and protection observations). See also \[13] for hardware
//!    discussion about the unpopulated MCC memory window.
//! 8. Super Famicom Development Wiki, [BS-X Satellaview Header](https://wiki.superfamicom.org/bs-x-satellaview-header),
//!    map mode, limited starts, file/execution type and checksum sections.
//! 9. `LuigiBlood`, [Dispelling confusion about Satellaview](https://superfamicom.org/blog/2022/07/dispelling-confusion-about-satellaview/)
//!    and [Satellaview — An Explainer](https://project.satellaview.org/articles/2026-01-23-SatellaviewExplainer.html),
//!    preservation status and the individual `SoundLink` title sections.
//! 10. Snes9x project, [Unix 1.63 user documentation](https://github.com/snes9xgit/snes9x/blob/921f9f7b83660eb44ad263022a57a4a029057c37/unix/docs/readme_unix.html),
//!     Satellaview and Sufami Turbo sections (`readme_unix.html:299–342`).
//!     No snes9x source or runtime comparison was used.
//! 11. `TopEmu`, [S-SNES-SYS #865](https://github.com/Tower-of-Power/topemu/issues/865),
//!     crates/top-snes/src/sys.rs:66–83,116–131,534–555
//!     for the board and connector and
//!     [U-1596](../../../../docs/unknowns/U-1596-snes-expansion-port-soundlink-and-irq-contract.md).
//! 12. `TopEmu`, [clean-room policy](../../../../docs/process/CLEAN-ROOM.md),
//!     SNES reference settings and the no-copied-code rule.
//! 13. `LuigiBlood`, `ikari_01` and Martin Korth, [BS-X Satellaview Datapak discussion](https://forums.nesdev.org/viewtopic.php?t=14493)
//!     and [Data Packs](https://wiki.superfamicom.org/data-packs), board and
//!     mask-ROM versus flash observations.
//!
//! ## Clean-room provenance
//!
//! Stage 1 author gpt-6.2-sol may also implement #935 or #937. Reference
//! comparisons were static at the pins above. No emulator runs, vendor
//! source, commercial media or hardware captures were used. Future oracle
//! runs should pin NTSC-J, a stock BIOS identity where needed, two standard
//! pads, zero-filled RAM where configurable, explicit initial saves and
//! slots, a fixed BS-X date, absent broadcast inputs, and disabled cheats,
//! overclocking and run-ahead \[12].
//!
//! ## Fixture list
//!
//! Stage 2 supplies these project-authored programs and fixture media. Use
//! distinct marker data for each device and persist only synthetic saves.
//! Confidence of the expected effects follows the cited notes.
//!
//! - **MCC latch and priority (notes 2–4).** Read reset D7 against known
//!   open bus. Stage a layout switch and change the BIOS, PSRAM and hole
//!   enables. Before commit the old mapping answers. A commit byte of zero
//!   installs the pending values together. Probe $5001, compare upper and
//!   lower halves in both modes and sample a hole underneath PSRAM and BIOS.
//!   Snapshot with an uncommitted change and commit after restore.
//! - **PSRAM and SRAM (notes 3–4, 12).** Write a marker through the lower
//!   group's `HiROM` PSRAM full-bank window and read it through the high
//!   group after enabling both. Switch to `LoROM` and check the $70/$F0
//!   aliases after mapping changes. Town SRAM survives changing packs and
//!   reloading its save. PSRAM survives a snapshot round trip and is
//!   initialized afresh on a fresh power cycle.
//! - **Flash modes and erase (notes 5–6).** Program two values into one
//!   byte and observe only 1-to-0 changes. Round-trip a snapshot after
//!   arming program. Check one-shot $70, $71's fixed responses, the $75
//!   Type 1 record and return to array mode. A wrong erase confirmation
//!   leaves both sampled blocks intact. A block-zero erase leaves the
//!   second block intact. Chip erase restores both to $FF. The baseline
//!   exposes no lock effect after $77/$D0. A durable pack reopens with
//!   its mutations and the imported source digest stays unchanged. An
//!   empty socket is undriven, an erased pack drives $FF, and a mask
//!   ROM retains its marker under all flash commands.
//! - **Offline clock and status (notes 7–8).** Probe both stream groups
//!   with disabled latches, an enabled absent nonzero channel and
//!   channel zero. Expect no broadcast packets, the documented empty
//!   prefix/status and read-clear behavior, and one 22-byte clock reply
//!   at the emulated tick. Exercise second/day rollover from a fixed
//!   seed and restore midway through a reply. Repeated runs give equal
//!   time bytes and silent `SoundLink`. Unrelated B-bus accesses reach the
//!   console, and a board without the connector rejects attachment.
//! - **BS-X boot selection and flags (notes 8, 12).** A synthetic base
//!   starts with its own reset marker. Separate test pack descriptors
//!   select flash and PSRAM execution and preserve mute and intro flags.
//!   The synthetic menu handoff exposes these choices through marker
//!   reads. A declared native direct entry has its own boot identity.
//!   An undeclared direct entry yields a typed failure. A catalog
//!   fixture for a known stock `SoundLink` edition reports missing
//!   broadcast content even with a valid clock and pack.
//! - **Sufami slot matrix (notes 9–10).** For A-only, A+B, B-only and
//!   neither, read the BIOS reset marker, distinct A/B ROM markers
//!   through each populated window and its mirror, and open bus through
//!   each empty window. Empty writes have no effect. The synthetic BIOS
//!   hands off only to A when present.
//! - **Sufami SRAM and link (note 11).** Probe 0, 2 and 8 KiB cases.
//!   Read and update B's save from code running in A and verify
//!   per-cartridge reload. Move one save binding from A to B in a
//!   separate session and observe the same bytes. Duplicate one ROM in
//!   both sockets with distinct save bindings and verify isolation.
//! - **Composition failures and identity (note 12).** A bare .bs or
//!   .st returns its typed composition request. Missing BIOS and
//!   wrong-role or wrong-digest BIOS return typed errors before any
//!   state or save change. A successful explicit launch retains the
//!   ordered slot roles. Swapping slots, changing firmware identity
//!   or replacing an empty slot causes an old snapshot to be rejected.

use alloc::{boxed::Box, vec};
use sha1::Sha1;
use sha2::{Digest, Sha256};
use top_cart::snes::{
    BSX_BASE_JP_REV1, BSX_FLASH_BLOCK_BYTES, BSX_FLASH_BYTES, BSX_PSRAM_BYTES, BsxBaseRomError,
    BsxBaseRomInput, BsxBaseRomSpec, BsxBootProfile, BsxBroadcastStatus, BsxCatalogEntry,
    BsxDirectEntry, BsxExecutionTarget, BsxPackInput, BsxPackKind, BsxPackMapMode, Mapper,
    VerifiedBsxBaseRom, classify_bsx_broadcast, verify_bsx_base_rom_with_hasher,
};
use top_state::{MemBlock, MemClass, MemId, pod_struct};
use top_time::civil::{CivilTime, ClockAct};

use crate::{
    Board,
    cart::{Cartridge, mirror},
};

/// Pre-allocated volatile 512 KiB BS-X PSRAM block ID (`MemId` key `22`).
pub const BSX_PSRAM_MEM_ID: MemId = MemId {
    path: [0; 4],
    key: 22,
};

/// Pre-allocated 1 MiB BS-X Memory Pack Type 1 flash block ID (`MemId` key `23`).
pub const BSX_FLASH_MEM_ID: MemId = MemId {
    path: [0; 4],
    key: 23,
};

/// The start date of the receiver's clock (`MemId` key `35`): the seconds of a
/// [`CivilTime`], 8 bytes, little-endian. No guest address reaches it.
pub const BSX_CLOCK_MEM_ID: MemId = MemId {
    path: [0; 4],
    key: 35,
};

/// Reset D7 bitmask for MCC registers `$00–$0F` (note 2 table).
///
/// Bits set: `$00, $01, $02, $03, $05, $06, $07, $08, $09, $0B` (`0x0BEF`).
const MCC_RESET_APPLIED: u16 = 0x0BEF;

/// Typed refusal returned when constructing a BS-X offline composition fails.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BsxBootError {
    /// A BS-X mapper or bare `.bs` pack requires explicit BS-X composition.
    CompositionRequired,
    /// User-supplied base cartridge ROM failed role, length, or digest verification.
    BaseRom(BsxBaseRomError),
    /// Selected motherboard lacks the 28-pin underside expansion port (`SNN-CPU-01`).
    ExpansionPortUnavailable(Board),
    /// Supplied Memory Pack or durable flash backing has an invalid extent.
    InvalidPackExtent,
    /// Direct boot was requested without a verified declared entry or with an empty socket.
    UndeclaredDirectEntry,
    /// Declared direct-boot entry has an invalid reset vector or execution target.
    InvalidDirectEntry,
}

/// Complete explicit BS-X offline composition input (notes 1, 6–8, 12).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BsxComposition<'a> {
    pub base_rom: BsxBaseRomInput<'a>,
    pub pack: BsxPackInput<'a>,
    pub receiver: bool,
    pub boot: BsxBootProfile,
    /// The date at the first master edge (ADR-0069).
    pub now: CivilTime,
    pub catalog: &'a [BsxCatalogEntry],
}

/// Resolved boot identity of an attached BS-X composition (note 12).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BsxBootIdentity {
    pub base_role_id: &'static str,
    pub base_sha256: [u8; 32],
    pub base_stock: bool,
    pub pack_kind: BsxPackKind,
    pub pack_source_sha256: [u8; 32],
    pub pack_source_len: usize,
    pub pack_durable_save_key: Option<[u8; 32]>,
    pub receiver: bool,
    pub direct_entry: Option<BsxDirectEntry>,
}

/// Admit and verify the canonical stock BS-X Japan Rev 1 base ROM (`snes-bsx-jp-rev1`).
///
/// # Errors
/// Returns a typed [`BsxBaseRomError`] when missing, bound to the wrong role,
/// wrong length, or failing SHA-1 / SHA-256 checks.
#[allow(clippy::result_large_err)]
pub fn admit_stock_base_rom(
    input: BsxBaseRomInput<'_>,
) -> Result<VerifiedBsxBaseRom, BsxBaseRomError> {
    admit_base_rom(&BSX_BASE_JP_REV1, true, input)
}

/// Admit and verify a BS-X base ROM against an explicit specification (e.g. a
/// synthetic test base ROM or explicit non-stock translation identity).
///
/// # Errors
/// See [`admit_stock_base_rom`].
#[allow(clippy::result_large_err)]
pub fn admit_base_rom(
    expected: &BsxBaseRomSpec,
    stock: bool,
    input: BsxBaseRomInput<'_>,
) -> Result<VerifiedBsxBaseRom, BsxBaseRomError> {
    verify_bsx_base_rom_with_hasher(expected, stock, input, |bytes| {
        (Sha1::digest(bytes).into(), Sha256::digest(bytes).into())
    })
}

/// Compute a [`BsxBaseRomSpec`] from synthetic base ROM bytes for unit and
/// integration fixtures without retail firmware.
#[must_use]
pub fn digest_base_rom(role_id: &'static str, bytes: &[u8]) -> BsxBaseRomSpec {
    BsxBaseRomSpec {
        role_id,
        bytes: bytes.len(),
        sha1: Sha1::digest(bytes).into(),
        sha256: Sha256::digest(bytes).into(),
    }
}

/// Build a deterministic 32 KiB synthetic BS-X base ROM containing `program`
/// at `$00:8000`, `reset_vector` at `$00:FFFC`, and `marker` at `$00:FFE0`.
///
/// # Panics
/// Never panics by construction: all slice indices lie within the allocated 32 KiB buffer.
#[must_use]
pub fn synthetic_base_rom(program: &[u8], reset_vector: u16, marker: u8) -> Box<[u8]> {
    let mut rom = vec![0xEAu8; 0x8000];
    let copy_len = program.len().min(0x7FA0);
    rom[..copy_len].copy_from_slice(&program[..copy_len]);
    rom[0x7FE0] = marker;
    rom[0x7FFC..0x7FFE].copy_from_slice(&reset_vector.to_le_bytes());
    rom.into_boxed_slice()
}

/// Receiver tick period in console master cycles (`floor(master_hz / 1000)`, note 7).
#[must_use]
pub const fn receiver_tick_cycles(board: Board) -> u64 {
    if board.pal() { 21_281 } else { 21_477 }
}

/// Whole seconds from master edge 0.
fn seconds_run(now_master: u64, pal: bool) -> u64 {
    if pal {
        now_master / 21_281_370
    } else {
        u64::try_from(u128::from(now_master) * 11 / 236_250_000).unwrap_or(u64::MAX)
    }
}

/// Format the 22-byte offline channel-0 clock reply (note 7). `start` is the
/// date at master edge 0. After the year 9999 the date is zero.
///
/// # Panics
/// Never panics by construction: all indices lie within the 22-byte output array.
#[must_use]
pub fn format_clock_packet(start: CivilTime, now_master: u64, pal: bool) -> [u8; 22] {
    let mut out = [0u8; 22];
    out[4] = 0x10;
    out[5] = 0x01;
    out[6] = 0x01;
    let ran = seconds_run(now_master, pal);
    if let Some(now) = CivilTime::new(start.seconds().saturating_add(ran)) {
        let date = now.civil();
        out[10] = date.second;
        out[11] = date.minute;
        out[12] = date.hour;
        out[13] = date.weekday + 1;
        out[14] = date.day;
        out[15] = date.month;
        let [ylo, yhi] = date.year.to_le_bytes();
        out[16] = ylo;
        out[17] = yhi;
    }
    out
}

/// MCC `$00–$0F` latched and pending D7 register state (note 2).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BsxMccScalars {
    /// Applied D7 bits for registers `$00–$0D` (bits 14..15 always 0).
    pub applied: u16,
    /// Staged pending D7 bits for registers `$00–$0D`.
    pub pending: u16,
    /// Bitmask of registers `$00–$0D` carrying an uncommitted pending change.
    pub dirty: u16,
}

impl Default for BsxMccScalars {
    fn default() -> Self {
        Self::town_reset()
    }
}

pod_struct!(BsxMccScalars {
    1 => applied: u16,
    2 => pending: u16,
    3 => dirty: u16,
});

impl BsxMccScalars {
    /// Hardware reset MCC state for Town boot (note 2 register table).
    #[must_use]
    pub const fn town_reset() -> Self {
        Self {
            applied: MCC_RESET_APPLIED,
            pending: MCC_RESET_APPLIED,
            dirty: 0,
        }
    }

    /// Initial MCC state for a verified direct-boot entry (note 8).
    #[must_use]
    pub const fn direct_reset(entry: BsxDirectEntry) -> Self {
        let mut applied: u16 = 0x0803; // $00=1, $01=1, $0B=1; $07=$08=$09=$0A=0
        if matches!(entry.map_mode, BsxPackMapMode::HiRom) {
            applied |= 1 << 2;
        }
        if matches!(entry.execution_target, BsxExecutionTarget::Psram) {
            // Enable PSRAM in both bank groups at base bank $00 ($05=0, $06=0).
            applied |= (1 << 3) | (1 << 4);
        }
        Self {
            applied,
            pending: applied,
            dirty: 0,
        }
    }

    /// Validate POD MCC register bitmasks.
    #[must_use]
    pub const fn valid(&self) -> bool {
        (self.applied & 0xC000) == 0 && (self.pending & 0xC000) == 0 && (self.dirty & 0xC000) == 0
    }

    /// Query applied D7 bit for MCC register `reg` (`0..=15`).
    #[must_use]
    pub const fn bit(&self, reg: u8) -> bool {
        reg < 16 && (self.applied >> reg) & 1 != 0
    }

    /// Read MCC register at `$00–$0F:$5000`, combining D7 with incoming open bus `mdr`.
    #[must_use]
    pub const fn read_reg(&self, bank: u8, mdr: u8) -> u8 {
        if bank <= 0x0D && self.bit(bank) {
            0x80 | (mdr & 0x7F)
        } else {
            mdr & 0x7F
        }
    }

    /// Write MCC register at `$00–$0F:$5000` (note 2 staging and `$0E` commit).
    pub fn write_reg(&mut self, bank: u8, data: u8) {
        if bank <= 0x0D {
            let mask = 1u16 << bank;
            let bit = (data & 0x80) != 0;
            let applied = (self.applied & mask) != 0;
            // Mesen2 only stages D7 when it differs from the applied bit, so a
            // subsequent write of the applied bit before commit leaves a pending
            // change intact (note 2).
            if bit != applied {
                if bit {
                    self.pending |= mask;
                } else {
                    self.pending &= !mask;
                }
                self.dirty |= mask;
            }
        } else if bank == 0x0E {
            let commit_mask = self.dirty & 0x3FFF;
            self.applied = (self.applied & !commit_mask) | (self.pending & commit_mask);
            self.pending = self.applied;
            self.dirty = 0;
        }
    }
}

/// Decoded BS-X cartridge target outside WRAM and console I/O (notes 3–4).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BsxCartTarget {
    BaseRom(usize),
    Psram(usize),
    Hole,
    Flash(usize),
    MaskRom(usize),
}

/// Side-effect-free MCC cartridge decode implementing the exact priority order:
/// Base ROM overlay > PSRAM > Memory Hole > Memory Pack (notes 3–4).
#[must_use]
pub fn decode_cart_target(
    mcc: BsxMccScalars,
    address: u32,
    base_rom_len: usize,
    pack_kind: BsxPackKind,
    pack_len: usize,
) -> Option<BsxCartTarget> {
    let [lo, hi, bank, _] = address.to_le_bytes();
    if matches!(bank, 0x7E | 0x7F) {
        return None;
    }
    let offset = u16::from_le_bytes([lo, hi]);
    let high_group = (bank & 0x80) != 0;
    let gb = bank & 0x7F;
    let hirom = mcc.bit(0x02);
    let bios_en = if high_group {
        mcc.bit(0x08)
    } else {
        mcc.bit(0x07)
    };
    let psram_en = if high_group {
        mcc.bit(0x04)
    } else {
        mcc.bit(0x03)
    };
    let psram_sel = (u8::from(mcc.bit(0x06)) << 1) | u8::from(mcc.bit(0x05));
    let hole_en = if high_group {
        mcc.bit(0x0A)
    } else {
        mcc.bit(0x09)
    };
    let hole_sel = mcc.bit(0x0B);

    // Priority 1: Base ROM overlay ($00–$3F / $80–$BF : $8000–$FFFF).
    if bios_en && gb <= 0x3F && offset >= 0x8000 && base_rom_len != 0 {
        let raw = usize::from(gb) * 0x8000 + usize::from(offset & 0x7FFF);
        return Some(BsxCartTarget::BaseRom(mirror(raw, base_rom_len)));
    }

    // Priority 2: 512 KiB PSRAM.
    if psram_en && let Some(psram_off) = decode_psram_offset(hirom, psram_sel, gb, offset) {
        return Some(BsxCartTarget::Psram(psram_off));
    }

    // Priority 3: Memory hole (undriven unless covered by higher priority).
    if hole_en && in_memory_hole(hirom, hole_sel, gb, offset) {
        return Some(BsxCartTarget::Hole);
    }

    // Priority 4: Memory Pack (Empty contributes no responder).
    if pack_kind == BsxPackKind::Empty || pack_len == 0 {
        return None;
    }
    let raw = decode_pack_raw(hirom, gb, offset)?;
    match pack_kind {
        BsxPackKind::FlashType1 => Some(BsxCartTarget::Flash(raw & (BSX_FLASH_BYTES - 1))),
        BsxPackKind::MaskRom => Some(BsxCartTarget::MaskRom(mirror(raw, pack_len))),
        BsxPackKind::Empty => None,
    }
}

fn decode_psram_offset(hirom: bool, psram_sel: u8, gb: u8, offset: u16) -> Option<usize> {
    let mask = BSX_PSRAM_BYTES - 1;
    if hirom {
        let base = psram_sel * 0x10;
        if (base..base + 0x08).contains(&gb) && offset >= 0x8000 {
            let rel = usize::from(gb - base);
            return Some((rel * 0x1_0000 + usize::from(offset)) & mask);
        }
        let full_base = base + 0x40;
        if (full_base..full_base + 0x08).contains(&gb) {
            let rel = usize::from(gb - full_base);
            return Some((rel * 0x1_0000 + usize::from(offset)) & mask);
        }
        if (0x20..=0x3F).contains(&gb) && (0x6000..=0x7FFF).contains(&offset) {
            let rel = usize::from(gb - 0x20);
            return Some((0x6000 + rel * 0x2000 + usize::from(offset & 0x1FFF)) & mask);
        }
        None
    } else {
        let base = psram_sel * 0x20;
        if (base..base + 0x10).contains(&gb) {
            let rel = usize::from(gb - base);
            if base < 0x40 {
                if offset >= 0x8000 {
                    return Some((rel * 0x8000 + usize::from(offset & 0x7FFF)) & mask);
                }
            } else {
                return Some((rel * 0x1_0000 + usize::from(offset)) & mask);
            }
        }
        if gb >= 0x70 && offset < 0x8000 {
            let rel = usize::from(gb - 0x70);
            return Some((rel * 0x8000 + usize::from(offset)) & mask);
        }
        None
    }
}

const fn in_memory_hole(hirom: bool, hole_sel: bool, gb: u8, offset: u16) -> bool {
    if hirom {
        if hole_sel {
            (matches!(gb, 0x20..=0x2F) && offset >= 0x8000) || matches!(gb, 0x60..=0x6F)
        } else {
            (gb <= 0x0F && offset >= 0x8000) || matches!(gb, 0x40..=0x4F)
        }
    } else if hole_sel {
        matches!(gb, 0x40..=0x5F)
    } else {
        gb <= 0x1F && offset >= 0x8000
    }
}

fn decode_pack_raw(hirom: bool, gb: u8, offset: u16) -> Option<usize> {
    if hirom {
        if gb <= 0x3F {
            (offset >= 0x8000).then(|| usize::from(gb) * 0x1_0000 + usize::from(offset))
        } else {
            Some(usize::from(gb - 0x40) * 0x1_0000 + usize::from(offset))
        }
    } else if offset >= 0x8000 {
        Some(usize::from(gb) * 0x8000 + usize::from(offset & 0x7FFF))
    } else if gb >= 0x40 {
        Some(usize::from(gb - 0x40) * 0x8000 + usize::from(offset))
    } else {
        None
    }
}

/// Decode BS-X Town SRAM window `$10–$1F:$5000–$5FFF` (32 KiB mirrored at `$18–$1F`, note 4).
#[must_use]
pub fn decode_town_sram_offset(address: u32) -> Option<usize> {
    let [lo, hi, bank, _] = address.to_le_bytes();
    let offset = u16::from_le_bytes([lo, hi]);
    if (0x10..=0x1F).contains(&bank) && (0x5000..=0x5FFF).contains(&offset) {
        Some((usize::from(bank & 0x07) << 12) | usize::from(offset & 0x0FFF))
    } else {
        None
    }
}

/// Type 1 flash Memory Pack command and read-mode state machine (notes 5–6).
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct BsxFlashScalars {
    /// Armed multi-write command (`0` idle, `0x10`/`0x40` program, `0x20` block-0 erase,
    /// `0xA7` chip erase, `0x77` no-op lock command in baseline).
    pub armed_cmd: u8,
    /// One-shot `$70` compatible status read pending (`$80`).
    pub status_pending: bool,
    /// `$71` extended status mode active (`$C0` at `$0002`, `$82` at `$0004`).
    pub ext_status: bool,
    /// `$75` Type 1 pack information read mode active (`$7F00–$7F13`).
    pub info_mode: bool,
}

pod_struct!(BsxFlashScalars {
    1 => armed_cmd: u8,
    2 => status_pending: bool,
    3 => ext_status: bool,
    4 => info_mode: bool,
});

impl BsxFlashScalars {
    /// Validate POD flash state.
    #[must_use]
    pub const fn valid(&self) -> bool {
        matches!(self.armed_cmd, 0 | 0x10 | 0x20 | 0x40 | 0x77 | 0xA7)
    }

    /// Reset command and read modes to array mode without altering flash bytes.
    pub const fn reset(&mut self) {
        self.armed_cmd = 0;
        self.status_pending = false;
        self.ext_status = false;
        self.info_mode = false;
    }

    /// Side-effect-free peek of a Type 1 flash read at `address` / `pack_offset`.
    #[must_use]
    pub fn peek(&self, flash: &MemBlock, address: u32, pack_offset: usize) -> u8 {
        if let Some(ext) = self.extended_status_byte(pack_offset) {
            return ext;
        }
        if self.status_pending {
            return 0x80;
        }
        if let Some(info) = self.pack_info_byte(address) {
            return info;
        }
        flash.get(pack_offset).unwrap_or(0xFF)
    }

    /// Guest-visible read of a Type 1 flash address (consumes one-shot `$70` status).
    pub fn read(&mut self, flash: &MemBlock, address: u32, pack_offset: usize) -> u8 {
        if let Some(ext) = self.extended_status_byte(pack_offset) {
            return ext;
        }
        if self.status_pending {
            self.status_pending = false;
            return 0x80;
        }
        if let Some(info) = self.pack_info_byte(address) {
            return info;
        }
        flash.get(pack_offset).unwrap_or(0xFF)
    }

    /// Guest write to a Type 1 flash address (notes 5–6).
    pub fn write(&mut self, flash: &mut MemBlock, pack_offset: usize, data: u8) {
        match self.armed_cmd {
            0x10 | 0x40 => {
                // Single-byte program: clears selected 1 bits, never sets 0 bits, disarms.
                let old = flash.get(pack_offset).unwrap_or(0xFF);
                let wrote = flash.set(pack_offset, old & data);
                debug_assert!(wrote);
                self.armed_cmd = 0;
            }
            0x20 => {
                self.armed_cmd = 0;
                if pack_offset == 0 && data == 0xD0 {
                    erase_range(flash, 0, BSX_FLASH_BLOCK_BYTES);
                }
            }
            0xA7 => {
                self.armed_cmd = 0;
                if pack_offset == 0 && data == 0xD0 {
                    erase_range(flash, 0, BSX_FLASH_BYTES);
                }
            }
            0x77 => {
                // Baseline records no flash block lock state (note 6, U-3048).
                self.armed_cmd = 0;
            }
            _ => {
                if pack_offset != 0 {
                    return;
                }
                match data {
                    0x00 | 0xFF => self.reset(),
                    0x10 | 0x20 | 0x40 | 0x77 | 0xA7 => self.armed_cmd = data,
                    0x70 => self.status_pending = true,
                    0x71 => self.ext_status = true,
                    0x75 => self.info_mode = true,
                    _ => {}
                }
            }
        }
    }

    #[allow(clippy::trivially_copy_pass_by_ref)]
    const fn extended_status_byte(&self, pack_offset: usize) -> Option<u8> {
        if !self.ext_status {
            return None;
        }
        match pack_offset {
            0x0002 => Some(0xC0),
            0x0004 => Some(0x82),
            _ => None,
        }
    }

    #[allow(clippy::trivially_copy_pass_by_ref)]
    fn pack_info_byte(&self, address: u32) -> Option<u8> {
        if !self.info_mode {
            return None;
        }
        let [lo, hi, ..] = address.to_le_bytes();
        let cpu_lo15 = u16::from_le_bytes([lo, hi]) & 0x7FFF;
        if !(0x7F00..=0x7F13).contains(&cpu_lo15) {
            return None;
        }
        Some(match cpu_lo15 - 0x7F00 {
            0x00 => b'M',
            0x02 => b'P',
            0x06 => 0x1A, // 8 Mbit Type 1 pack
            _ => 0x00,
        })
    }
}

fn erase_range(flash: &mut MemBlock, start: usize, len: usize) {
    const CHUNK: [u8; 256] = [0xFF; 256];
    let end = start.saturating_add(len).min(flash.len());
    let mut pos = start;
    while pos < end {
        let step = (end - pos).min(CHUNK.len());
        let wrote = flash.write(pos, &CHUNK[..step]);
        debug_assert!(wrote);
        pos += step;
    }
}

/// One Satellaview B-bus stream channel (`$2188–$218D` or `$218E–$2193`, note 7).
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct BsxStreamScalars {
    pub channel: u16,
    pub prefix_latch: bool,
    pub data_latch: bool,
    pub prefix_count: u8,
    pub data_count: u8,
    pub status: u8,
    pub last_data: u8,
    pub reply_ready_at: Option<u64>,
    pub packet_latched: bool,
    pub packet_offset: u8,
    pub packet: [u8; 22],
}

pod_struct!(BsxStreamScalars {
    1 => channel: u16,
    2 => prefix_latch: bool,
    3 => data_latch: bool,
    4 => prefix_count: u8,
    5 => data_count: u8,
    6 => status: u8,
    7 => last_data: u8,
    8 => reply_ready_at: Option<u64>,
    9 => packet_latched: bool,
    10 => packet_offset: u8,
    11 => packet: [u8; 22],
});

impl BsxStreamScalars {
    /// Validate POD stream invariants.
    #[must_use]
    pub fn valid(&self) -> bool {
        self.channel <= 0x3FFF
            && self.prefix_count <= 1
            && self.data_count <= 22
            && self.packet_offset <= 22
            && u16::from(self.packet_offset) + u16::from(self.data_count) <= 22
            && (!self.packet_latched || self.data_count > 0)
            && (self.reply_ready_at.is_none() || (self.prefix_count == 0 && self.data_count == 0))
    }

    fn promote_if_ready(&mut self, now_master: u64) {
        if let Some(ready_at) = self.reply_ready_at
            && now_master >= ready_at
        {
            self.reply_ready_at = None;
            self.prefix_count = 1;
            self.data_count = 22;
            self.packet_latched = false;
            self.packet_offset = 0;
        }
    }

    fn effective_counts(&self, now_master: u64) -> (u8, u8) {
        if self
            .reply_ready_at
            .is_some_and(|ready_at| now_master >= ready_at)
        {
            (1, 22)
        } else {
            (self.prefix_count, self.data_count)
        }
    }

    fn peek(&self, reg_offset: u8, now_master: u64, board: Board, start: CivilTime) -> u8 {
        let (prefix_count, data_count) = self.effective_counts(now_master);
        match reg_offset {
            0 => self.channel.to_le_bytes()[0],
            1 => self.channel.to_le_bytes()[1] & 0x3F,
            2 => {
                if self.prefix_latch && self.data_latch {
                    prefix_count
                } else {
                    0
                }
            }
            3 => {
                if !self.prefix_latch {
                    0
                } else if prefix_count > 0 {
                    0x90
                } else if self.channel != 0 {
                    0x0F
                } else {
                    0x00
                }
            }
            4 => {
                if !self.data_latch {
                    0
                } else if data_count > 0 {
                    if self.packet_latched {
                        self.packet
                            .get(usize::from(self.packet_offset))
                            .copied()
                            .unwrap_or(self.last_data)
                    } else {
                        let pkt = format_clock_packet(start, now_master, board.pal());
                        pkt[0]
                    }
                } else {
                    self.last_data
                }
            }
            5 => self.status,
            _ => 0,
        }
    }

    fn read(
        &mut self,
        reg_offset: u8,
        now_master: u64,
        board: Board,
        start: CivilTime,
        clear_status_on_read: bool,
    ) -> u8 {
        self.promote_if_ready(now_master);
        match reg_offset {
            0 => self.channel.to_le_bytes()[0],
            1 => self.channel.to_le_bytes()[1] & 0x3F,
            2 => self.read_prefix_count(now_master, board),
            3 => self.read_prefix(now_master, board),
            4 => self.read_data(now_master, board, start),
            5 => {
                let value = self.status;
                if clear_status_on_read {
                    self.status = 0;
                }
                value
            }
            _ => 0,
        }
    }

    fn read_prefix_count(&mut self, now_master: u64, board: Board) -> u8 {
        if !(self.prefix_latch && self.data_latch) {
            return 0;
        }
        if self.prefix_count > 0 {
            return self.prefix_count;
        }
        if self.channel == 0 && self.data_count == 0 && self.reply_ready_at.is_none() {
            self.reply_ready_at = Some(now_master.saturating_add(receiver_tick_cycles(board)));
        }
        0
    }

    fn read_prefix(&mut self, now_master: u64, board: Board) -> u8 {
        if !self.prefix_latch {
            return 0;
        }
        if self.prefix_count > 0 {
            self.prefix_count -= 1;
            self.status |= 0x90;
            return 0x90;
        }
        if self.channel != 0 {
            self.status |= 0x0F;
            return 0x0F;
        }
        if self.data_latch && self.data_count == 0 && self.reply_ready_at.is_none() {
            self.reply_ready_at = Some(now_master.saturating_add(receiver_tick_cycles(board)));
        }
        0x00
    }

    fn read_data(&mut self, now_master: u64, board: Board, start: CivilTime) -> u8 {
        if !self.data_latch {
            return 0;
        }
        if self.data_count == 0 {
            return self.last_data;
        }
        if !self.packet_latched {
            self.packet = format_clock_packet(start, now_master, board.pal());
            self.packet_latched = true;
            self.packet_offset = 0;
        }
        let byte = self
            .packet
            .get(usize::from(self.packet_offset))
            .copied()
            .unwrap_or(self.last_data);
        self.last_data = byte;
        self.packet_offset += 1;
        self.data_count -= 1;
        if self.data_count == 0 {
            self.packet_offset = 0;
            self.packet_latched = false;
        }
        byte
    }

    fn write(&mut self, reg_offset: u8, data: u8) {
        match reg_offset {
            0 => {
                let hi = self.channel.to_le_bytes()[1];
                self.channel = u16::from_le_bytes([data, hi]);
            }
            1 => {
                let lo = self.channel.to_le_bytes()[0];
                self.channel = u16::from_le_bytes([lo, data & 0x3F]);
            }
            3 => {
                self.prefix_latch = data != 0;
                if data != 0 {
                    self.prefix_count = 0;
                }
            }
            4 => {
                self.data_latch = data != 0;
                if data != 0 {
                    self.data_count = 0;
                    self.packet_latched = false;
                    self.packet_offset = 0;
                }
            }
            _ => {}
        }
    }
}

/// Offline Satellaview underside receiver register state (`$2188–$219F`, note 7).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BsxReceiverScalars {
    pub streams: [BsxStreamScalars; 2],
    pub led_control: u8,
    pub ext_latch: u8,
}

impl Default for BsxReceiverScalars {
    fn default() -> Self {
        Self {
            streams: [BsxStreamScalars::default(); 2],
            led_control: 0x00,
            ext_latch: 0xFF,
        }
    }
}

pod_struct!(BsxReceiverScalars {
    1 => streams: [BsxStreamScalars; 2],
    2 => led_control: u8,
    3 => ext_latch: u8,
});

impl BsxReceiverScalars {
    /// Validate both receiver streams.
    #[must_use]
    pub fn valid(&self) -> bool {
        self.streams[0].valid() && self.streams[1].valid()
    }

    /// Side-effect-free peek of `$2188–$219F`.
    #[must_use]
    pub fn peek(&self, reg: u16, now_master: u64, board: Board, start: CivilTime, mdr: u8) -> u8 {
        match reg {
            0x2188..=0x218D => {
                let off = u8::try_from(reg - 0x2188).unwrap_or(0);
                self.streams[0].peek(off, now_master, board, start)
            }
            0x218E..=0x2193 => {
                let off = u8::try_from(reg - 0x218E).unwrap_or(0);
                self.streams[1].peek(off, now_master, board, start)
            }
            0x2194 => self.led_control,
            0x2195 => 0x00,
            0x2196 | 0x219A => 0x10,
            0x2197 => self.ext_latch,
            0x2198 => 0x80,
            0x2199 => 0x01,
            _ => mdr,
        }
    }

    /// Guest read of `$2188–$219F`.
    pub fn read(
        &mut self,
        reg: u16,
        now_master: u64,
        board: Board,
        start: CivilTime,
        mdr: u8,
    ) -> u8 {
        let clear_status = (self.led_control & 0x01) != 0;
        match reg {
            0x2188..=0x218D => {
                let off = u8::try_from(reg - 0x2188).unwrap_or(0);
                self.streams[0].read(off, now_master, board, start, clear_status)
            }
            0x218E..=0x2193 => {
                let off = u8::try_from(reg - 0x218E).unwrap_or(0);
                self.streams[1].read(off, now_master, board, start, clear_status)
            }
            0x2194 => self.led_control,
            0x2195 => 0x00,
            0x2196 | 0x219A => 0x10,
            0x2197 => self.ext_latch,
            0x2198 => 0x80,
            0x2199 => 0x01,
            _ => mdr,
        }
    }

    /// Guest write to `$2188–$219F`.
    pub fn write(&mut self, reg: u16, data: u8) {
        match reg {
            0x2188..=0x218D => {
                let off = u8::try_from(reg - 0x2188).unwrap_or(0);
                self.streams[0].write(off, data);
            }
            0x218E..=0x2193 => {
                let off = u8::try_from(reg - 0x218E).unwrap_or(0);
                self.streams[1].write(off, data);
            }
            0x2194 => self.led_control = data,
            0x2197 => self.ext_latch = data,
            _ => {}
        }
    }
}

/// Canonical POD scalar state for a BS-X offline composition (`Scalars` tag `34`).
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct BsxScalars {
    pub mcc: BsxMccScalars,
    pub flash: BsxFlashScalars,
    pub receiver: Option<BsxReceiverScalars>,
}

pod_struct!(BsxScalars {
    1 => mcc: BsxMccScalars,
    2 => flash: BsxFlashScalars,
    3 => receiver: Option<BsxReceiverScalars>,
});

impl BsxScalars {
    /// Cold power-on BS-X scalar state.
    #[must_use]
    pub fn cold(receiver: bool, direct_entry: Option<BsxDirectEntry>) -> Self {
        Self {
            mcc: direct_entry.map_or_else(BsxMccScalars::town_reset, BsxMccScalars::direct_reset),
            flash: BsxFlashScalars::default(),
            receiver: receiver.then(BsxReceiverScalars::default),
        }
    }

    /// Reset MCC, flash command mode, and receiver latches on console warm reset
    /// (PSRAM, town SRAM, and flash array bytes are preserved).
    pub fn warm_reset(&mut self, direct_entry: Option<BsxDirectEntry>) {
        self.mcc = direct_entry.map_or_else(BsxMccScalars::town_reset, BsxMccScalars::direct_reset);
        self.flash.reset();
        if let Some(receiver) = &mut self.receiver {
            *receiver = BsxReceiverScalars::default();
        }
    }

    /// Validate POD scalars against `mapper`.
    #[must_use]
    pub fn valid(&self, mapper: Mapper) -> bool {
        let Mapper::Bsx { receiver, .. } = mapper else {
            return false;
        };
        self.mcc.valid()
            && self.flash.valid()
            && self.receiver.is_some() == receiver
            && self.receiver.as_ref().is_none_or(BsxReceiverScalars::valid)
    }
}

/// Copyable snapshot of BS-X mapping state for side-effect-free debugger address
/// classification (`SnesAddressMap`).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BsxAddressMap {
    pub mcc: BsxMccScalars,
    pub base_rom_len: usize,
    pub pack_kind: BsxPackKind,
    pub pack_len: usize,
}

/// Mounted BS-X base cartridge + Memory Pack storage and immutable metadata.
pub struct BsxCartridge {
    pub psram: MemBlock,
    /// [`BSX_CLOCK_MEM_ID`], if the receiver is fitted.
    pub clock: Option<MemBlock>,
    pub flash: Option<MemBlock>,
    pub mask_rom: Option<Box<[u8]>>,
    pub identity: BsxBootIdentity,
    pub broadcast_status: BsxBroadcastStatus,
}

impl BsxCartridge {
    /// Construct and validate a BS-X composition before mutating machine state.
    #[allow(clippy::result_large_err)]
    pub fn build(
        board: Board,
        base_rom: &VerifiedBsxBaseRom,
        composition: BsxComposition<'_>,
    ) -> Result<(Self, BsxScalars, Mapper), BsxBootError> {
        if composition.receiver && !board.has_expansion_port() {
            return Err(BsxBootError::ExpansionPortUnavailable(board));
        }

        let (pack_kind, flash, mask_rom, pack_source_sha256, pack_source_len, durable_key) =
            build_pack_storage(composition.pack)?;

        let pack_bytes = flash
            .as_ref()
            .map(MemBlock::bytes)
            .or(mask_rom.as_deref())
            .unwrap_or(&[]);
        let direct_entry = validate_direct_entry(composition.boot, pack_kind, pack_bytes)?;
        let psram = MemBlock::new(BSX_PSRAM_MEM_ID, MemClass::Volatile, BSX_PSRAM_BYTES);
        let clock = composition.receiver.then(|| {
            let mut clock = MemBlock::new(BSX_CLOCK_MEM_ID, MemClass::Volatile, 8);
            let wrote = clock.write(0, &composition.now.seconds().to_le_bytes());
            debug_assert!(wrote);
            clock
        });

        let broadcast_status = if pack_kind == BsxPackKind::Empty {
            BsxBroadcastStatus::OfflinePlayable
        } else {
            classify_bsx_broadcast(pack_source_sha256, pack_source_len, composition.catalog)
        };

        let identity = BsxBootIdentity {
            base_role_id: base_rom.role_id,
            base_sha256: base_rom.sha256,
            base_stock: base_rom.stock,
            pack_kind,
            pack_source_sha256,
            pack_source_len,
            pack_durable_save_key: durable_key,
            receiver: composition.receiver,
            direct_entry,
        };
        let scalars = BsxScalars::cold(composition.receiver, direct_entry);
        let mapper = Mapper::Bsx {
            receiver: composition.receiver,
            direct: direct_entry.is_some(),
        };
        Ok((
            Self {
                psram,
                clock,
                flash,
                mask_rom,
                identity,
                broadcast_status,
            },
            scalars,
            mapper,
        ))
    }

    /// Copy the pack image into PSRAM after cold power-on RAM policy fill when a
    /// verified direct-boot entry targets PSRAM execution.
    pub fn init_direct_psram(&mut self) {
        let Some(entry) = self.identity.direct_entry else {
            return;
        };
        if entry.execution_target != BsxExecutionTarget::Psram {
            return;
        }
        let Some(src) = self.pack_bytes() else {
            return;
        };
        let copy_len = src.len().min(BSX_PSRAM_BYTES);
        if copy_len != 0 {
            let bytes = src[..copy_len].to_vec();
            let wrote = self.psram.write(0, &bytes);
            debug_assert!(wrote);
        }
    }

    /// The date at master edge 0, for the receiver. A state holds it.
    #[must_use]
    pub fn clock_start(&self) -> CivilTime {
        let mut seconds = [0; 8];
        for (offset, byte) in seconds.iter_mut().enumerate() {
            let cell = self.clock.as_ref().and_then(|clock| clock.get(offset));
            *byte = cell.unwrap_or(0);
        }
        CivilTime::new(u64::from_le_bytes(seconds)).unwrap_or(CivilTime::MAX)
    }

    /// Change the date of the receiver as the player asked for it. `false`
    /// without a receiver. It keeps its place inside the second, and it holds no
    /// date before 1970 at master edge 0.
    pub fn change_clock(&mut self, act: ClockAct, now_master: u64, pal: bool) -> bool {
        let start = match act {
            ClockAct::Set(date) => date.seconds().saturating_sub(seconds_run(now_master, pal)),
            ClockAct::Advance(seconds) => self.clock_start().seconds().saturating_add(seconds),
        };
        let start = CivilTime::new(start).unwrap_or(CivilTime::MAX);
        self.clock
            .as_mut()
            .is_some_and(|clock| clock.write(0, &start.seconds().to_le_bytes()))
    }

    #[must_use]
    pub const fn direct_entry(&self) -> Option<BsxDirectEntry> {
        self.identity.direct_entry
    }

    #[must_use]
    pub fn pack_len(&self) -> usize {
        if let Some(flash) = &self.flash {
            flash.len()
        } else if let Some(rom) = &self.mask_rom {
            rom.len()
        } else {
            0
        }
    }

    #[must_use]
    pub fn pack_bytes(&self) -> Option<&[u8]> {
        if let Some(flash) = &self.flash {
            Some(flash.bytes())
        } else {
            self.mask_rom.as_deref()
        }
    }

    #[must_use]
    pub fn writable_flash_bytes(&self) -> Option<&[u8]> {
        self.flash.as_ref().map(MemBlock::bytes)
    }

    #[must_use]
    pub fn address_map(&self, scalars: &BsxScalars, base_rom_len: usize) -> BsxAddressMap {
        BsxAddressMap {
            mcc: scalars.mcc,
            base_rom_len,
            pack_kind: self.identity.pack_kind,
            pack_len: self.pack_len(),
        }
    }

    /// Peek MCC `$00–$0F:$5000` or Town SRAM `$10–$1F:$5000–$5FFF`.
    #[must_use]
    pub fn peek_mcc_or_sram(
        scalars: &BsxScalars,
        sram: &MemBlock,
        address: u32,
        mdr: u8,
    ) -> Option<u8> {
        let [lo, hi, bank, _] = address.to_le_bytes();
        let offset = u16::from_le_bytes([lo, hi]);
        if bank <= 0x0F && offset == 0x5000 {
            return Some(scalars.mcc.read_reg(bank, mdr));
        }
        if let Some(sram_off) = decode_town_sram_offset(address) {
            return sram.get(sram_off);
        }
        None
    }

    /// Write MCC `$00–$0F:$5000` or Town SRAM `$10–$1F:$5000–$5FFF`.
    pub fn write_mcc_or_sram(
        scalars: &mut BsxScalars,
        sram: &mut MemBlock,
        address: u32,
        data: u8,
    ) -> bool {
        let [lo, hi, bank, _] = address.to_le_bytes();
        let offset = u16::from_le_bytes([lo, hi]);
        if bank <= 0x0F && offset == 0x5000 {
            scalars.mcc.write_reg(bank, data);
            return true;
        }
        if let Some(sram_off) = decode_town_sram_offset(address) {
            let wrote = sram.set(sram_off, data);
            debug_assert!(wrote);
            return true;
        }
        false
    }

    /// Side-effect-free peek of cartridge space decoded by the MCC.
    #[must_use]
    pub fn peek_cart(&self, scalars: &BsxScalars, cart: &Cartridge, address: u32) -> Option<u8> {
        match decode_cart_target(
            scalars.mcc,
            address,
            cart.rom.len(),
            self.identity.pack_kind,
            self.pack_len(),
        )? {
            BsxCartTarget::BaseRom(off) => cart.read_rom(address, off),
            BsxCartTarget::Psram(off) => self.psram.get(off),
            BsxCartTarget::Hole => None,
            BsxCartTarget::Flash(off) => {
                let flash = self.flash.as_ref()?;
                Some(scalars.flash.peek(flash, address, off))
            }
            BsxCartTarget::MaskRom(off) => self.mask_rom.as_ref()?.get(off).copied(),
        }
    }

    /// Guest read of cartridge space decoded by the MCC (consumes one-shot flash status).
    pub fn read_cart(
        &self,
        scalars: &mut BsxScalars,
        cart: &Cartridge,
        address: u32,
    ) -> Option<u8> {
        match decode_cart_target(
            scalars.mcc,
            address,
            cart.rom.len(),
            self.identity.pack_kind,
            self.pack_len(),
        )? {
            BsxCartTarget::BaseRom(off) => cart.read_rom(address, off),
            BsxCartTarget::Psram(off) => self.psram.get(off),
            BsxCartTarget::Hole => None,
            BsxCartTarget::Flash(off) => {
                let flash = self.flash.as_ref()?;
                Some(scalars.flash.read(flash, address, off))
            }
            BsxCartTarget::MaskRom(off) => self.mask_rom.as_ref()?.get(off).copied(),
        }
    }

    /// Guest write to cartridge space decoded by the MCC (PSRAM and Type 1 Flash).
    pub fn write_cart(
        &mut self,
        scalars: &mut BsxScalars,
        base_rom_len: usize,
        address: u32,
        data: u8,
    ) {
        let Some(target) = decode_cart_target(
            scalars.mcc,
            address,
            base_rom_len,
            self.identity.pack_kind,
            self.pack_len(),
        ) else {
            return;
        };
        match target {
            BsxCartTarget::Psram(off) => {
                let wrote = self.psram.set(off, data);
                debug_assert!(wrote);
            }
            BsxCartTarget::Flash(off) => {
                if let Some(flash) = &mut self.flash {
                    scalars.flash.write(flash, off, data);
                }
            }
            BsxCartTarget::BaseRom(_) | BsxCartTarget::Hole | BsxCartTarget::MaskRom(_) => {}
        }
    }
}

#[allow(clippy::result_large_err)]
fn validate_direct_entry(
    boot: BsxBootProfile,
    pack_kind: BsxPackKind,
    pack_bytes: &[u8],
) -> Result<Option<BsxDirectEntry>, BsxBootError> {
    match boot {
        BsxBootProfile::Town => Ok(None),
        BsxBootProfile::Direct(None) => Err(BsxBootError::UndeclaredDirectEntry),
        BsxBootProfile::Direct(Some(entry)) => {
            if pack_kind == BsxPackKind::Empty {
                return Err(BsxBootError::UndeclaredDirectEntry);
            }
            if entry.reset_vector < 0x8000
                || matches!(entry.execution_target, BsxExecutionTarget::Invalid(_))
            {
                return Err(BsxBootError::InvalidDirectEntry);
            }
            let vec_off = match entry.map_mode {
                BsxPackMapMode::LoRom => 0x7FFC,
                BsxPackMapMode::HiRom => 0xFFFC,
            };
            let actual_vec = pack_bytes
                .get(vec_off..vec_off + 2)
                .map(|pair| u16::from_le_bytes([pair[0], pair[1]]));
            if actual_vec != Some(entry.reset_vector) {
                return Err(BsxBootError::InvalidDirectEntry);
            }
            Ok(Some(entry))
        }
    }
}

type BuiltPack = (
    BsxPackKind,
    Option<MemBlock>,
    Option<Box<[u8]>>,
    [u8; 32],
    usize,
    Option<[u8; 32]>,
);

#[allow(clippy::result_large_err)]
fn build_pack_storage(pack: BsxPackInput<'_>) -> Result<BuiltPack, BsxBootError> {
    match pack {
        BsxPackInput::Empty => Ok((BsxPackKind::Empty, None, None, [0; 32], 0, None)),
        BsxPackInput::ErasedFlash { durable } => {
            let base = vec![0xFFu8; BSX_FLASH_BYTES].into_boxed_slice();
            let sha256: [u8; 32] = Sha256::digest(&base).into();
            let mut block = MemBlock::media_backed(BSX_FLASH_MEM_ID, base);
            let save_key = apply_durable_flash(&mut block, durable)?;
            Ok((
                BsxPackKind::FlashType1,
                Some(block),
                None,
                sha256,
                BSX_FLASH_BYTES,
                save_key,
            ))
        }
        BsxPackInput::FlashType1 { source, durable } => {
            if source.is_empty() || source.len() > BSX_FLASH_BYTES {
                return Err(BsxBootError::InvalidPackExtent);
            }
            let source_sha256: [u8; 32] = Sha256::digest(source).into();
            let mut base = vec![0xFFu8; BSX_FLASH_BYTES];
            base[..source.len()].copy_from_slice(source);
            let mut block = MemBlock::media_backed(BSX_FLASH_MEM_ID, base.into_boxed_slice());
            let save_key = apply_durable_flash(&mut block, durable)?;
            Ok((
                BsxPackKind::FlashType1,
                Some(block),
                None,
                source_sha256,
                source.len(),
                save_key,
            ))
        }
        BsxPackInput::MaskRom(source) => {
            if source.is_empty() || source.len() > BSX_FLASH_BYTES {
                return Err(BsxBootError::InvalidPackExtent);
            }
            let source_sha256: [u8; 32] = Sha256::digest(source).into();
            Ok((
                BsxPackKind::MaskRom,
                None,
                Some(source.to_vec().into_boxed_slice()),
                source_sha256,
                source.len(),
                None,
            ))
        }
    }
}

#[allow(clippy::result_large_err)]
fn apply_durable_flash(
    block: &mut MemBlock,
    durable: Option<top_cart::snes::BsxDurableFlash<'_>>,
) -> Result<Option<[u8; 32]>, BsxBootError> {
    let Some(durable) = durable else {
        return Ok(None);
    };
    if let Some(initial) = durable.initial_bytes {
        if initial.len() != BSX_FLASH_BYTES {
            return Err(BsxBootError::InvalidPackExtent);
        }
        let wrote = block.write(0, initial);
        debug_assert!(wrote);
    }
    Ok(Some(durable.save_key))
}
