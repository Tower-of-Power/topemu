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
//! B-bus interface and a separate analogue SoundLink path \[2]–\[7], \[11].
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
//!    In LoROM, pack upper halves start at pack offset zero in each
//!    group. Lower halves in group banks $40 onward also start at offset
//!    zero at bank $40 and advance by 32 KiB per bank. In HiROM, group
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
//!    LoROM hole's upper half and some aliases. MAME uses a partial decode
//!    (single-source (Mesen2) on exact windows, U-3046, \[2]–\[5], \[7]).
//!
//! 4. **PSRAM and town SRAM.** Both PSRAM enables address a single array.
//!    In LoROM, $06:$05 selects base bank $00, $20, $40 or $60 in the
//!    group. Map 16 banks from the base. Banks starting at $00 and $20
//!    use the upper half with a 32 KiB stride. Banks starting at $40 and
//!    $60 use both halves and a 64 KiB stride, mirrored within 512 KiB.
//!    Each enabled group also has lower halves in $70 onward ($70–$7D
//!    in the low group, $F0–$FF in the high group) mapped sequentially
//!    in 32 KiB pages from array offset zero. In HiROM the selector
//!    chooses $00, $10, $20 or $30 with eight upper halves and eight
//!    full banks $40 higher, at a 64 KiB stride. The former address
//!    the upper halves of the latter. The enabled HiROM group also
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
//!    them if $2194 D0 is set. $2197 latches output with SoundLink
//!    silent. The fixed readings in the table are reference defaults
//!    (single-source (Mesen2), U-3049, \[2]–\[5], \[11]).
//!
//!    The offline profile supplies only the channel-zero clock reply.
//!    Bind an immutable calendar seed with a specified time basis
//!    (UTC) before construction and advance it by elapsed emulated
//!    master cycles. Latch date and time at the start of the data read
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
//!    or network broadcasts, downloaded channel data or SoundLink PCM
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
//!    For pack headers at LoROM $7FB0 or HiROM $FFB0, the map/speed
//!    field $xFD8 has a low nibble of 0 for LoROM or 1 for HiROM.
//!    In execution byte $xFD9, D4 mutes SoundLink, D6–D5 value 0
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
//!      Ancient Stone Tablets** (all weeks) require live SoundLink.
//!      Ancient Stone Tablets also uses PSRAM data required for stock
//!      gameplay. The original BS Zelda has broadcast intro and ending
//!      material.
//!    - **BS F-Zero Grand Prix** (four leagues) and **BS F-Zero Grand
//!      Prix 2** (broadcast episodes) require SoundLink and timed
//!      broadcast material. Grand Prix 2's downloadable Practice
//!      edition has a separate identity and excludes the full episodes.
//!    - **BS Fire Emblem: Archanea Saga**, **BS Super Mario USA Power
//!      Challenge**, **BS Super Mario Collection**, **BS Marvelous**
//!      (Camp Arnold and Time Athletic), **BS Dragon Quest I** and
//!      **Excitebike: Bunbun Mario Battle** are SoundLink editions.
//!      SoundLink classification establishes missing original audio or
//!      cues. Code progress must be verified by revision.
//!    - **Waiwai de Q / Satella-Q** uses live PSRAM content with no
//!      complete Memory Pack program to start offline.
//!
//!    Apply the same label to other evidenced SoundLink or live-data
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
//!     loader never promotes it to A. This is the TopEmu composition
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
//! 12. **Atomic resolution and identity (TopEmu contract).** Under
//!     D2/D8 and #859, a bare .bs returns `CompositionRequired` with the
//!     Memory Pack role and a bare .st returns it with the Sufami
//!     mini-cartridge role. The explicit manifest, CLI or UI selects
//!     the host and pack or the adapter and ordered A/B, including
//!     explicit empties. For BS-X the board, receiver presence, boot
//!     profile and clock seed are also explicit configuration.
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
//! - [U-3045](../../../../../docs/unknowns/U-3045-bsx-mcc-register-decode.md) — MCC aliasing, reset, pending latches, /IRQ and $0F.
//! - [U-3046](../../../../../docs/unknowns/U-3046-bsx-mcc-memory-map.md) — map edges, holes and PSRAM overlay transitions.
//! - [U-3047](../../../../../docs/unknowns/U-3047-bsx-flash-command-timing.md) — Type 1 flash commands and status/busy timing.
//! - [U-3048](../../../../../docs/unknowns/U-3048-bsx-flash-protection.md) — write gating, block lock and /WP.
//! - [U-3049](../../../../../docs/unknowns/U-3049-bsx-offline-receiver.md) — receiver idle bits, absent channel and time reply.
//! - [U-3050](../../../../../docs/unknowns/U-3050-bsx-direct-handoff.md) — stock-to-program handoff state for direct launch.
//! - [U-3051](../../../../../docs/unknowns/U-3051-bsx-broadcast-dependencies.md) — per-revision broadcast dependencies and offline progress.
//! - [U-3052](../../../../../docs/unknowns/U-3052-bsx-pack-technology.md) — alternate pack types, wiring and RAM-pack provenance.
//! - [U-3053](../../../../../docs/unknowns/U-3053-sufami-slot-decode.md) — full decode, absent-slot BIOS behavior and physical SRAM capacities.
//! - [U-3054](../../../../../docs/unknowns/U-3054-bsx-rev0-identity.md) — verified Rev 0 identity and compatibility.
//!
//! # References
//!
//! 1. TopEmu, [M-SNES #651](https://github.com/Tower-of-Power/topemu/issues/651)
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
//!    src/devices/bus/snes/snes_slot.cpp:176–213,
//!    hash/snes.xml:341–343,9442–9470,67869–67879,
//!    hash/snes_strom.xml:73–217 and
//!    hash/snes_bspack.xml:81–126,306–674,984–1123,1211–1285,1805–1931.
//!    The local research mirror at 38d342ae00aeed50494d00697b8ca14d56c7bdc1
//!    contains research tooling. Citations use the upstream tag.
//! 6. Martin Korth, [Fullsnes](https://problemkaputt.de/fullsnes.htm),
//!    Satellaview MCC, receiver, cartridge hardware, and Sufami Turbo
//!    hardware and headers ([numbered mirror](https://patrickjohnston.org/ASM/ROM%20data/snestek.htm),
//!    lines 7500–8053).
//! 7. ikari_01 and Martin Korth, [BS-X MMIO](https://wiki.superfamicom.org/bs-x-mmio)
//!    (decode and protection observations). See also \[13] for hardware
//!    discussion about the unpopulated MCC memory window.
//! 8. Super Famicom Development Wiki, [BS-X Satellaview Header](https://wiki.superfamicom.org/bs-x-satellaview-header),
//!    map mode, limited starts, file/execution type and checksum sections.
//! 9. LuigiBlood, [Dispelling confusion about Satellaview](https://superfamicom.org/blog/2022/07/dispelling-confusion-about-satellaview/)
//!    and [Satellaview — An Explainer](https://project.satellaview.org/articles/2026-01-23-SatellaviewExplainer.html),
//!    preservation status and the individual SoundLink title sections.
//! 10. Snes9x project, [Unix 1.63 user documentation](https://github.com/snes9xgit/snes9x/blob/921f9f7b83660eb44ad263022a57a4a029057c37/unix/docs/readme_unix.html),
//!     Satellaview and Sufami Turbo sections (readme_unix.html:299–342).
//!     No snes9x source or runtime comparison was used.
//! 11. TopEmu, [S-SNES-SYS #865](https://github.com/Tower-of-Power/topemu/issues/865),
//!     crates/top-core/src/snes/sys.rs:66–83,116–131,534–555
//!     for the board and connector and
//!     [U-1596](../../../../../docs/unknowns/U-1596-snes-expansion-port-soundlink-and-irq-contract.md).
//! 12. TopEmu, [clean-room policy](../../../../../docs/process/CLEAN-ROOM.md),
//!     SNES reference settings and Stage 1/Stage 2 separation.
//! 13. LuigiBlood, ikari_01 and Martin Korth, [BS-X Satellaview Datapak discussion](https://forums.nesdev.org/viewtopic.php?t=14493)
//!     and [Data Packs](https://wiki.superfamicom.org/data-packs), board and
//!     mask-ROM versus flash observations.
//!
//! ## Clean-room provenance
//!
//! Stage 1 author gpt-6.2-sol may not implement #935 or #937. Reference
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
//!   group's HiROM PSRAM full-bank window and read it through the high
//!   group after enabling both. Switch to LoROM and check the $70/$F0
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
//!   time bytes and silent SoundLink. Unrelated B-bus accesses reach the
//!   console, and a board without the connector rejects attachment.
//! - **BS-X boot selection and flags (notes 8, 12).** A synthetic base
//!   starts with its own reset marker. Separate test pack descriptors
//!   select flash and PSRAM execution and preserve mute and intro flags.
//!   The synthetic menu handoff exposes these choices through marker
//!   reads. A declared native direct entry has its own boot identity.
//!   An undeclared direct entry yields a typed failure. A catalog
//!   fixture for a known stock SoundLink edition reports missing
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
