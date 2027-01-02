// SPDX-License-Identifier: MPL-2.0
//! SNK Neo Geo Pocket system — Toshiba TLCS-900/H (TMP95C061 family), Z80,
//! K1GE/K2GE video and T6W28 sound.
//!
//! # Used in
//!
//! Neo Geo Pocket (NGP, monochrome K1GE) and Neo Geo Pocket Color (NGPC, K2GE),
//! including the smaller Color model. The same cartridge connector and base
//! CPU/audio architecture serve both models. See the firmware and cartridge
//! matrix below. \[1]\[5]\[8]
//!
//! # Physical units and connectors
//!
//! | Unit or connector | Implementation | Needs the kernel |
//! | --- | --- | --- |
//! | Pocket and Pocket Color console boards | `board`, `mod.rs` (assembly) | Yes |
//! | TMP95C061 main MCU and peripherals | `mcu`, `top-tlcs900` (CPU) | Yes for MCU scheduling and profiling |
//! | Sound Z80 and stereo PSG/DAC | `sound`, `audio`, `top-z80`, `top-psg::t6w28`, `top-audio::ngp` | Yes for wiring and profiling |
//! | LCD and K1GE/K2GE controller | `top-k2ge`, `video` (frame), `mod.rs` (wiring) | Yes for wiring |
//! | Battery-backed clock | `top-ngp::rtc` | No |
//! | Built-in stick, A, B, Option and Power | `mod.rs` (input), `board` (I/O) | Yes for wiring |
//! | Shutdown tracker | `top-ngp::shutdown` | No |
//! | Cartridge | `top-cart::ngp` | No |
//! | Cartridge slot | `board` (chip selects) | Yes |
//! | Link port | `board` (pins), `mcu::serial`, `link` (host peer) | Yes for wiring |
//! | Headphone and external power jacks | No separate model | — |
//!
//! There are no separate add-on or external peripheral units in the assembly.
//!
//! # Overview
//!
//! The TLCS-900/H runs the SNK system ROM and cartridge program. It shares a
//! 4 KiB RAM with the sound Z80, which has no private ROM on the board. The
//! `KxGE` drives the 160 × 152 LCD. Low I/O combines MCU peripherals and
//! console-specific wiring. The MCU register and pin contract is issue #320,
//! video is #322, sound is #323, and cartridge flash is #324. \[1]\[5]\[8]\[10]
//!
//! The master/fastest CPU clock is 6,144,000 Hz. The Z80 and T6W28 run at half
//! that frequency, 3,072,000 Hz. SNK's CPU gear values 0–4 divide the CPU
//! clock by 1, 2, 4, 8 or 16. A TLCS timing-table *state* consumes two CPU
//! clocks at the selected gear. At gear 0 one state takes two master clocks,
//! so a zero-wait external beat (T1 + T2) takes four master clocks or eight
//! scheduler ticks (TLCS-900/H §7). The video clock stays at the master frequency
//! (official CPU gear and raster period, consensus board dividers). \[2]\[5]\[7]\[8]\[10]
//!
//! # Register / port map
//!
//! TLCS addresses below are inclusive and hexadecimal. These are the normal
//! boot mappings after BIOS chip-select setup. Width describes the bus
//! interface. Waits are *extra* CPU states per transfer. \[1]\[7]\[8]\[10]\[13]
//!
//! ```text
//! Address range    Width   Waits           Device / effect
//! 000000–00007F      8     0 in ares       MCU registers (#320)
//! 000080–0000FF      8     0 in ares       Console low I/O and unused slots
//! 000100–003FFF      —     CS/fallback     Unassigned
//! 004000–006BFF     16     0               Work RAM, user area including stack
//! 006C00–006FFF     16     0               Same work RAM, BIOS work area
//! 007000–007FFF     16     0 in ares       Shared Z80 RAM, 8-bit on Z80 side
//! 008000–0087FF     16     0 in ares       KxGE registers and palette apertures
//! 008800–008FFF     16     0 in ares       Sprite attributes and K2GE palette indices
//! 009000–009FFF     16     0 in ares       Scroll maps, 2 KiB per plane
//! 00A000–00BFFF     16     0 in ares       Character RAM
//! 00C000–1FFFFF      —     CS/fallback     Unassigned
//! 200000–3FFFFF      8     0 at boot       CS0, cartridge flash chip 0
//! 400000–7FFFFF      —     CS/fallback     Unassigned
//! 800000–9FFFFF      8     0 at boot       CS1, cartridge flash chip 1 if fitted
//! A00000–FEFFFF      —     CS/fallback     Unassigned
//! FF0000–FFFFFF     16     0               64 KiB system ROM, read-only
//! ```
//!
//! ```text
//! TLCS addr    Access  Console function
//! 000080       R/W     CPU clock gear, bits 2:0
//! 000090–97    R/W     RTC enable, BCD calendar/time, weekday and leap data
//! 0000A0–A3    W       PSG right/left, DAC right/left
//! 0000B0       R       Up, Down, Left, Right, A, B, Option in bits 0–6
//! 0000B1       R       Bit 0 Power pin (active low in ares), bit 1 backup good, bit 2 link sense
//! 0000B2       R/W     Link RTS disable, bit 0
//! 0000B3       R/W     Power NMI gate, bit 2
//! 0000B4–B7    R/W     Board latches in ares, $B6 used in BIOS power transitions
//! 0000B8       W       Sound path select, $55 PSG / $AA DAC (ares; see quirk note)
//! 0000B9       W       Z80 run/reset gate, $55 start / $AA halt
//! 0000BA       W       Z80 NMI strobe
//! 0000BC       R/W     Main CPU side of the one-byte mailbox
//! ```
//!
//! ```text
//! Z80 space    Access  Function
//! 0000–0FFF    R/W     4 KiB RAM, same bytes as TLCS $007000–$007FFF
//! 4000/4001    W       PSG right/left ports
//! 8000         R/W     Same mailbox byte as TLCS $0000BC
//! C000         W       Raise TLCS INT5, data ignored
//! other mem    R/W     Unmapped, reads $00 in ares, writes ignored
//! I/O xxFF     OUT     Clear Z80 IRQ and lower TLCS INT5 in ares
//! other I/O    IN/OUT  Reads $00 in ares, writes ignored
//! ```
//!
//! # Behaviour and quirks
//!
//! 1. **Transfer ordering and waits.** Addresses wrap at 24 bits. Accesses are
//!    little endian. An 8-bit region transfers one byte at a time in ascending
//!    address order. On a 16-bit region a word takes one transfer at an even
//!    address and two at an odd address. A long takes two transfers when even
//!    and three when odd (one byte, one aligned word, one byte). BIOS ROM and
//!    work RAM timings are official. Shared RAM and video 16-bit zero-wait
//!    timings follow ares pending board measurements. The Toshiba manual gives
//!    zero or one extra internal I/O state depending on CPU state. ares charges
//!    zero for its combined internal/board I/O page. Its dispatch selects the
//!    bus from the starting address. Re-decode at a boundary and exact I/O
//!    stalls are covered by U-1324. \[1]\[7]\[8]
//!
//! 2. **Chip selects and undriven regions.** Fixed I/O, ROM, work, sound and
//!    video decode precedes programmable CS0, CS1, CS2 and CS3 in ares, with
//!    CSX as the fallback. CS0/CS1 are disabled at reset. The inspected BIOSes write $20/$80 to $3C/$3E
//!    for the bases, $FF/$7F to $3D/$3F for the masks and $17 to both
//!    $68 and $69 to enable the selects with byte width and no extra waits. Width bit 2
//!    selects byte when set. Official wait codes 0/1/2/3 are +2/+1/+1 with
//!    external WAIT/+0. ares swaps the first two timings and leaves external
//!    WAIT unmodelled. The contract follows the Toshiba definitions, not
//!    the ares swap (U-1326). Code 3, used for cartridge boot, agrees. Preserve chip
//!    identity when a select moves. A small fitted device can mirror inside its
//!    window according to flash geometry (#324). An absent chip is not a
//!    mirror of the other chip. In ares, the unconnected selects/fallback and
//!    absent flash each read $00 per byte and ignore writes. The active select
//!    still charges its transfer cost. Open-bus electrical behavior and select
//!    reset/overlap details are U-1325/U-1326. \[1]\[7]\[8]\[10]\[13]
//!
//! 3. **Z80 execution and communication.** Reset starts with the sound CPU
//!    halted. TLCS can load RAM with the Z80 held, then write $55 to $B9 to
//!    restart execution at $0000. Every accepted $55 resets the processor and
//!    clears its local IRQ/NMI in ares. $AA stops execution without erasing the
//!    RAM, and other values have no effect. Any write to $BA requests a Z80
//!    NMI. ares consumes a pending strobe before checking its level IRQ at
//!    the next Z80 instruction boundary. Multiple pending strobes collapse
//!    into one. Both mailbox views read/write the same byte, with last
//!    completed write winning and no handshake on read. ares retains that
//!    byte across Z80 enable even as it resets CPU interrupt state. In normal
//!    operation the main CPU publishes a payload before strobing NMI. ares
//!    gives main-bus traffic priority: the Z80 waits in one-clock increments
//!    while the TLCS bus address is in shared RAM. The implementation should
//!    serialize visible accesses on emulated time, including DMA and a stable
//!    main-first tie, pending U-1327. \[6]\[8]\[9]\[10]
//!
//! 4. **Interrupt directions.** Rising TO3 (the TLCS timer 3 output) sets a
//!    latched Z80 IRQ. CPU acceptance alone leaves the board latch asserted.
//!    A Z80 $C000 memory write raises INT5 at the TLCS (hardware vector slot
//!    $FFFF30, game hook $006FD0). In ares an OUT with low address byte $FF
//!    acknowledges the Z80 latch and lowers the INT5 input. Lowering the pin
//!    and clearing an MCU pending request are separate events (#320). MAME
//!    acknowledges both lines on any OUT and explicitly flags its INT5 clear
//!    as uncertain. Keep ares's port decode until measured (U-1328).
//!    \[1]\[8]\[9]\[10]
//!
//! 5. **Panel and Power.** The click stick has four digital direction signals.
//!    Adjacent directions make diagonals. In $B0, 1 means pressed, and
//!    bits 0–6 are ordered as in the map. BIOS $6F82 is a debounced copy.
//!    MAME leaves raw bit 7 unused and ares assigns it a development input.
//!    Opposed directions are a host-input edge case, U-1329. Power is a
//!    separate input, reading high when released in ares. A falling edge with
//!    the $B3 gate enabled requests NMI. ares polls at the end of each scanline.
//!    MAME delivers changes through its input callback and has different raw
//!    $B1 polarity. ares returns 1 for the backup-good and link-sense bits
//!    with no link. The NGPC Dev Wiki reports link sense low with a peer. Queue
//!    presses and releases on the emulated time line for firmware to service. \[3]\[8]\[10]\[17]
//!
//! 6. **Cartridge header.** Offsets are relative to flash chip 0 and also
//!    visible from $200000. SNK's header contract is as follows (official).
//!
//!    ```text
//!    Offset     Bytes  Interpretation
//!    00–1B        28  ASCII recognition code
//!    1C–1F         4  Little-endian entry address, low 24 bits reach the bus
//!    20–21         2  Little-endian BCD catalog ID
//!    22            1  Catalog sub-ID / revision
//!    23            1  Mode, $00 monochrome or $10 color-capable
//!    24–2F        12  ASCII title
//!    30–3F        16  Reserved, set to zero
//!    ```
//!
//!    The 28 bytes are `COPYRIGHT BY SNK CORPORATION` for SNK or
//!    ` LICENSED BY SNK CORPORATION` for third parties (the latter starts
//!    with one space). RACE checks only their common suffix at $09–$1B.
//!    The inspected English mono and World Color BIOSes have a full 28-byte
//!    comparison routine and copy header entry, ID, revision, title and
//!    mode to $6C00, $6C04, $6C06, $6C08 and $6F90 respectively. The byte
//!    at $23 signals display mode intent. Dual-mode and color-only
//!    programs can both declare $10. File extension, catalog revision and
//!    BIOS version are distinct fields. Actual licence comparisons on unusual
//!    headers are U-1330. \[1]\[6]\[12]\[13]
//!
//! 7. **Reset, setup and game entry.** Fetch the 24-bit reset PC from
//!    $FFFF00–$FFFF02. On insertion of batteries the BIOS initializes its
//!    environment and can enter a wait for a Power edge. SNK's firmware takes
//!    over the reserved RAM, sets up the map and board I/O, processes the
//!    retained profile and startup reason, and recognizes a cartridge before
//!    handing off to its entry address. It sets $6F84 (boot flags), $6F87
//!    (language, 0 Japanese / 1 English), $6F91 (OS version, $00–$0F mono
//!    family, $10+ Color), and owns the interrupt-hook table at $6FB8–$6FFF.
//!    With no recognized cartridge the BIOS can run its internal utilities.
//!    A virgin or lost-backup profile enters firmware setup. On Color, a
//!    hardware report records language, date/time and color background
//!    prompts, followed by the intro and, with the sub-battery removed, a
//!    battery warning. Firmware chooses the exact prompts and defaults. MAME
//!    reports that an initial Power cycle is required to save the settings.
//!    ares offers optional boot-ROM patching and synthesizes a Power press in
//!    BIOS HALT. Those are emulator policies. `TopEmu`'s boot should execute the
//!    unmodified ROM and model the power input. \[1]\[3]\[7]\[8]\[13]\[16]
//!
//! 8. **BIOS calls for the debugger.** Put the numeric selector in RW3 with
//!    the arguments in register bank 3. Games can use SWI 1 or link SNK's
//!    `SYSTEM_CALL` wrapper for an indirect subroutine call. SWI 1 masks ordinary
//!    interrupts during dispatch. SNK specifies this route for shutdown and
//!    flash operations. Each entry is four bytes at $FFFE00 + 4 × ID. The
//!    actual target is the low 24 bits of that BIOS's entry, independent of
//!    the firmware revision's code layout. Log arguments at entry and
//!    outputs/status on the matching return, using the call form and return
//!    context to avoid mistaking aliased or internally reached targets for
//!    separate calls. SWI and the hardware interrupt table at $FFFF00 are
//!    a separate table from the BIOS ABI. A slot with no known name can be reported
//!    by number without assuming an argument or a return ABI.
//!    \[1]\[2]\[4]\[8]\[11]\[13]
//!
//!    The numeric IDs below agree with the ares/Mednafen lookup and the
//!    inspected BIOS tables. Arguments and results are from SNK unless noted.
//!    “—” means the manual specifies no input/output for that column. It
//!    does not bless other registers or reserved state as stable. \[2]\[4]\[8]\[11]\[13]
//!
//!    | ID | Name | Inputs | Outputs | Effect |
//!    |---|---|---|---|---|
//!    | $00 | `VECT_SHUTDOWN` | — | No ordinary return | Begin the BIOS power-down sequence. |
//!    | $01 | `VECT_CLOCKGEARSET` | RB3 gear 0–4, RC3 nonzero to auto-restore fast gear on panel input | — | Change the TLCS clock gear independently of the other board domains. |
//!    | $02 | `VECT_RTCGET` | XHL3 destination | Seven bytes through XHL3 | Write BCD year, month, day, hour, minute, second, then leap phase in bits 7–4 and weekday in bits 3–0. |
//!    | $03 | Unnamed | XHL3 points to a time record in examined retail BIOSes | Unverified | Validates time fields. The full contract is undocumented. |
//!    | $04 | `VECT_INTLVSET` | RB3 level 0–5, RC3 source 0–9 | — | Change priority while preserving a pending request. Zero disables. |
//!    | $05 | `VECT_SYSFONTSET` | RA3 high nibble background, low nibble foreground, each 0–3 | — | Load 256 system glyph patterns into $00A000–$00AFFF. |
//!    | $06 | `VECT_FLASHWRITE` | RA3 chip, RBC3 count of 256-byte units, XHL3 source, XDE3 chip-relative destination | RA3 status | Program flash. RBC3/XHL3/XDE3 may change. |
//!    | $07 | `VECT_FLASHALLERS` | RA3 chip | RA3 status | Erase unprotected blocks on the selected chip. |
//!    | $08 | `VECT_FLASHERS` | RA3 chip, RB3 block | RA3 status | Erase one unprotected block. SNK documents special handling for 16 Mbit blocks 32–34. |
//!    | $09 | `VECT_ALARMSET` | QC3 day, RB3 hour, RC3 minute | RA3 success/failure | Arm the active game's alarm for the running state. Calls the game's $6FC8 hook on a match, subject to the cartridge check. |
//!    | $0A | Unnamed | Unverified on mono | Unverified on mono | Color World returns immediately. English mono uses a display-related routine. |
//!    | $0B | `VECT_ALARMDOWNSET` | QC3 day, RB3 hour, RC3 minute | RA3 success/failure | Arm a wake alarm for the matching cartridge while powered off. Set the alarm boot flag on wake. |
//!    | $0C | Unnamed | Unknown | Unknown | Populated in the inspected BIOSes. |
//!    | $0D | `VECT_FLASHPROTECT` | RA3 = 1, RB3 first block, RC3 chip type (0/1/2 = 4/8/16 Mbit), RD3 number of blocks | RA3 status | Development-card CS1 operation. May clobber about $400 bytes from $006000. Protected blocks resist programming and erasing. |
//!    | $0E | `VECT_GEMODESET` | RA3 $00 for K1GE compatibility, $10 for native K2GE | — | Mode switches immediately on Color BIOS. Actual register bit polarity is given below. |
//!    | $0F | Unnamed | — in examined retail BIOSes | — in examined retail BIOSes | Immediate return in English mono and World Color. The beta slot is null. |
//!    | $10 | `VECT_COMINIT` | — | — | Initialize serial communication ports and BIOS state. |
//!    | $11 | `VECT_COMSENDSTART` | — | — | Start transmission of the queued bytes. |
//!    | $12 | `VECT_COMRECIVESTART` | — | — | Enable reception. |
//!    | $13 | `VECT_COMCREATEDATA` | RB3 byte | RA3 buffer status | Append to the 64-byte transmit ring or report full. |
//!    | $14 | `VECT_COMGETDATA` | — | RA3 buffer status, RB3 received byte on success | Dequeue a byte or report empty. |
//!    | $15 | `VECT_COMONRTS` | — | — | Drive RTS low so the peer may transmit. |
//!    | $16 | `VECT_COMOFFRTS` | — | — | Drive RTS high to pause the peer. |
//!    | $17 | `VECT_COMSENDSTATUS` | — | RWA3 count and error bits | Report transmit FIFO occupancy and overflow status. |
//!    | $18 | `VECT_COMRECIVESTATUS` | — | RWA3 count and error bits | Report receive occupancy, overflow, framing, parity and overrun, then clear receive error flags. |
//!    | $19 | `VECT_COMCREATEBUFDATA` | XHL3 source, RB3 byte count | XHL3 next source, RB3 bytes remaining | Append as much of the source buffer as fits. |
//!    | $1A | `VECT_COMGETBUFDATA` | XHL3 destination, RB3 byte count | XHL3 next destination, RB3 bytes remaining | Drain available bytes into the destination up to the requested count. |
//!
//!    INTLVSET source 0 is RTC alarm, 1 is Z80, 2–5 are timers 0–3 and
//!    6–9 are micro-DMA completion 0–3. Alarm fields are BCD and $FF makes
//!    that field a wildcard. The two alarm calls share one setting, so a new
//!    alarm replaces the preceding one. Both may clobber RB3/RC3. For flash,
//!    chip 0 is $200000 and chip 1 is $800000, and success is $00 in Mednafen's
//!    HLE. Preserve raw status in the debugger until retail error codes are
//!    validated. SNK's spelling is used for the two `COMRECI…` labels and
//!    GEMODESET. ares labels $0E GETMODESET and logs only RC3 of the flash page
//!    count. The NGPC Dev Wiki reports disassembly-derived serial statuses:
//!    RA3 $00 for success, $FF for full on transmit, $01 for empty on receive.
//!    RWA3 bits 0–7 report byte count, bit 8 buffer overflow and, for receive,
//!    bits 9–11 framing, parity and hardware overrun respectively (single-source).
//!    Unknown slots and remaining revision-dependent encodings are U-1331.
//!    \[2]\[4]\[8]\[11]\[13]\[17]
//!
//! 9. **Shutdown, retained state and resume.** Main cells power normal
//!    operation (two AAA in NGP, two AA in the original NGPC). The CR2032
//!    maintains the clock and settings when main power is unavailable. The
//!    BIOS samples main supply through AN0 and publishes a 10-bit result at
//!    $6F80. Backup-good is separate at $B1. Firmware can force shutdown on
//!    Power. For low voltage and optional inactivity timeout (documented as
//!    ten minutes), software should poll $6F85, finish any flash save and
//!    promptly invoke `VECT_SHUTDOWN`. The BIOS power-down/up path writes $50/$05
//!    respectively to $B6 in the inspected BIOSes. Use the actual shutdown
//!    path and off/wait state to identify a completed guest shutdown, since a
//!    title can call the vector and there can still be firmware work before
//!    the machine is off. \[1]\[2]\[3]\[8]\[10]\[13]\[16]
//!
//!    Setting the resume request in $6F86 makes $004000–$005FFF eligible for
//!    retention. With sufficient battery, matching catalog ID and no
//!    intervening game or internal utility (the daily alarm is an exception),
//!    BIOS can skip the intro, set the resume flag in $6F84 and enter the
//!    cartridge at its usual entry. The game validates and restores its own
//!    state from those bytes. Alarm wake and resume flags can coexist. This
//!    is a RAM-based software protocol, with a fresh entry PC and no promise
//!    of continued CPU, Z80 or video state. The $006000–$006BFF user area and
//!    the $006C00–$006FFF system work area have different BIOS ownership from
//!    the guaranteed resume range. \[1]\[3]
//!
//!    Preserve the whole $004000–$006FFF work RAM as opaque backing for
//!    console settings and resume, subject to BIOS reinitialization. ares
//!    also persists $007000–$007FFF independently. MAME persists work RAM
//!    and its first $20 board I/O bytes and seeds the RTC from host time.
//!    Model shared-RAM persistence as in ares pending U-1332. Neither snooped
//!    VRAM nor the CPU and Z80 register files form part of the console
//!    profile. Keep the RTC's calendar, fractional phase, enable and alarm
//!    state with the battery-backed profile, and keep cartridge flash durable
//!    independently of the console cells. The durable formats, the paired
//!    profile-and-flash transaction store, the Power publication fence and the
//!    writer are `top_ngp::persist` (host writer in `top-runtime`); this
//!    module exposes only the confirmed-cut images ([`NgpExt::ngp_capture`],
//!    [`NgpExt::ngp_flash_save`]), the pending shutdown marker
//!    ([`NgpExt::ngp_shutdown_marker`]) and a boot from a flash save
//!    ([`NgpExt::ngp_boot_saved`], whose hash is recorded beside the RTC
//!    inputs, outside the state identity). When main power is off, the
//!    backed RTC domain keeps time while the ordinary CPU/video/audio work
//!    stops. Wake on the powered-off alarm is conditional on the BIOS's
//!    matching-cartridge check. Common-timeline emulated elapsed time drives
//!    on-session progression, including HALT, and external time at a session
//!    boundary is an explicit input. STOP oscillator and retention-domain
//!    details need measurement (U-1332/U-1333). \[1]\[2]\[3]\[8]\[9]\[10]\[16]
//!
//!    On a host relaunch with retained RAM, ares starts with stack $6C00
//!    and enters system call 0 when $6C7A is nonzero, to let the BIOS perform
//!    shutdown cleanup. MAME instead jumps to $FF1800 with NVRAM loaded.
//!    These are relaunch conventions. TopEmu enters system call 0 in that case,
//!    for a launch with a retained profile and for a host reset, because the
//!    reset target of every image in item 11 sets the clock to a fixed 1998
//!    date and requests the first-boot setup. A continuous guest power cycle preserves
//!    its actual BIOS wait state and wakes on the appropriate input. The
//!    monitored cold boot entered a wait with $A5 at $6C7A. It wrote $5A
//!    transiently on wake, then $A5 again. Release/B6 handling and the exact
//!    completion marker are U-1332. \[8]\[10]\[13]
//!
//! 10. **Hardware, BIOS and cartridge matrix.** The OS version byte ($6F91)
//!     identifies the firmware family. K2GE mode is controlled separately.
//!     World Color firmware reads the header mode cached at $6F90 and selects
//!     compatibility below $10 or native mode at $10 and above. It reports
//!     the active compatibility setting in $6F95
//!     ($00 compatibility / $10 native in the examined World BIOS).
//!
//!     | Board | BIOS family | Monochrome cart, $00 | Dual-mode cart, usually $10 | Color-only cart, usually $10 |
//!     |---|---|---|---|---|
//!     | NGP / K1GE | Mono production | K1GE shades | Cartridge uses its monochrome path | Cartridge can boot and take its own incompatibility path on detecting the mono system |
//!     | NGP / K1GE | Mono beta | Same intended path, beta acceptance unverified | Same intended path, beta acceptance unverified | Revision-specific acceptance unverified |
//!     | NGPC / K2GE | Color World | K1GE-compatible rendering through the BIOS-selected color palette | Native K2GE for a $10 header | Native K2GE for a $10 header |
//!     | NGP / K1GE | Color firmware | Unvalidated cross-model pairing | Unvalidated cross-model pairing | Unvalidated cross-model pairing |
//!     | NGPC / K2GE | Mono firmware | Unvalidated cross-model pairing | Unvalidated cross-model pairing | Unvalidated cross-model pairing |
//!
//!     SNK documents the MODE write as privileged. On K2GE, bit 7 at $87E2
//!     is 0 for native color (reset) and 1 for K1GE upper-palette
//!     compatibility. The Color BIOS's `VECT_GEMODESET` writes $AA to $87F0,
//!     sets MODE and updates $6F95, then writes $55 to $87F0. MAME gates
//!     MODE on the $AA latch, which matches that firmware sequence. ares
//!     instead gates it on execution from the BIOS range and ignores direct
//!     game writes. Follow ares for the privilege check pending U-1334.
//!     K1GE has no native K2GE mode. In compatibility mode the 3-bit
//!     monochrome levels select RGB entries from the upper palette. The
//!     firmware's settings select that palette (black/white, red, green,
//!     blue or sepia observed on Color). The frontend's board selection
//!     leaves the palette to firmware. \[2]\[3]\[5]\[8]\[10]\[13]\[15]
//!
//!     Mono rejection is guest software behavior. For example, an original
//!     monochrome NGP owner reported that Dynamite Slugger ran far enough to
//!     play music and display a title-specific incompatibility warning.
//!     Match of the Millennium also has its own warning artwork and messages.
//!     These paths require the cartridge entry to run. The available evidence
//!     does not support a universal BIOS reject screen on $10. `TopEmu` should
//!     let the selected firmware and cartridge execute the path, without
//!     using the header as a frontend compatibility gate. \[1]\[5]\[13]\[14]
//!
//! 11. **Firmware identities.** Each row was hashed on the uncompressed
//!     65,536-byte No-Intro payload. Equivalent filenames share one identity.
//!     Regions below are catalogue labels. Pair the firmware with its
//!     matching board family. A missing firmware image should be diagnosed
//!     before launch. The reset and vector-0 targets are ROM observations.
//!     \[10]\[13]
//!
//!     | Model | No-Intro region and variant | SHA-1 | Reset PC | Vector 0 |
//!     |---|---|---|---|---|
//!     | NGP | World (En,Ja), Monochrome | `470781ddb614d4eca11e5a3d8a97be0e04314af6` | $FF1DE4 | $FF243E |
//!     | NGP | Japan, Europe (En,Ja), Monochrome (alias of the row above) | `470781ddb614d4eca11e5a3d8a97be0e04314af6` | $FF1DE4 | $FF243E |
//!     | NGP | Japan, Europe (En) | `2f6429b68446536d8b03f35d02f1e98beb6460a0` | $FF1DE8 | $FF2456 |
//!     | NGP | Japan (En), Beta | `50db9b1c267baf88a0d969dea4f72d92e46cdfaf` | $FF1DD8 | $FF2432 |
//!     | NGPC | World (En,Ja) | `edc13192054a59be49c6d55f83b70e2510968e86` | $FF204A | $FF27A2 |
//!
//! 12. **Raster period and tick grid.** The default terminal-line byte is
//!     $C6. Lines 0 through $C6 count inclusively, so a frame is 515 × 199
//!     = 102,485 master clocks and the rate is exactly 6,144,000/102,485 Hz
//!     (about 59.95 Hz). In ares, `VBlank` begins at line 152 and the raster
//!     returns to line 0 after the terminal line. Writing $8006 updates the
//!     terminal value immediately, clamped to at least 152. It affects
//!     comparisons at subsequent line boundaries. Lowering it below the
//!     current line wraps at the next boundary in ares. Mednafen uses the
//!     value un-clamped and wraps on equality with period + 1. MAME stores
//!     a reset value at $8007 while running fixed screen geometry. RACE
//!     chooses a fixed ending line with per-title exceptions. SNK calls
//!     the frame-rate register privileged. In the first five emulated
//!     seconds covering cold initialization, Power wake and initial setup,
//!     none of the four distinct BIOSes wrote $8006 or $8007. This trace
//!     leaves the reset $C6 in force in the ares model. Cartridge handoff,
//!     the physical write gate and mid-frame behavior remain U-1335.
//!     \[5]\[8]\[10]\[11]\[12]\[13]
//!
//!     Use 12,288,000 ticks/s as the proposed exact grid. This represents
//!     the 32.768 kHz RTC crystal candidate and the board clocks as integer
//!     periods. The RTC figure and divider/oscillator gating need physical
//!     confirmation (U-1333). ares synthesizes RTC seconds from system
//!     clocks. MAME uses a one-second timer. Record RTC phase independently
//!     of CPU gear. \[2]\[5]\[8]\[10]\[16]
//!
//!     ```text
//!     Event                                Ticks
//!     One master/video clock                   2
//!     One Z80 / T6W28 clock                    4
//!     TLCS state, gears 0/1/2/3/4      4/8/16/32/64
//!     One 48 kHz host audio sample           256
//!     One 32,768 Hz oscillator period        375
//!     Raster line                           1030
//!     Reset frame                         204970
//!     RTC second                        12288000
//!     ```
//!
//! # Known unknowns
//!
//! - U-1324 — Access width, I/O wait phase and decode at region crossings.
//! - U-1325 — Undriven bus values and absent flash apertures.
//! - U-1326 — Chip-select fallback, overlap and WAIT wiring.
//! - U-1327 — Shared-RAM arbitration and same-tick visibility.
//! - U-1328 — Z80 IRQ decode, acknowledge byte, NMI strobe depth and INT5 clearance.
//! - U-1329 — Power input polarity, panel sampling and battery status bits.
//! - U-1330 — Licence checks and malformed cartridge headers.
//! - U-1331 — Unnamed BIOS vectors and detailed ABI status encodings.
//! - U-1332 — Physical power-state completion and RAM retention domains.
//! - U-1333 — RTC oscillator, clock gating and backup alarm timing.
//! - U-1334 — K2GE privilege mechanism and foreign-BIOS pairings.
//! - U-1335 — Terminal-line privilege, range and write timing.
//!
//! # References
//!
//! 1. SNK, [System Programming Reference Manual](https://neogeopocket.es/articles/desarrollo-docs/system-programming/),
//!    “`NeoGeo` Pocket Function Table,” “Memory Map,” “User Program Startup/Shutdown”
//!    and “System Program Management Area” (official).
//! 2. SNK, [System Call Reference Manual v1.0](https://neogeopocket.es/articles/desarrollo-docs/system-calls/)
//!    and [System Library](https://neogeopocket.es/articles/desarrollo-docs/system-library/),
//!    dispatch and vector definitions (official).
//! 3. SNK, [System Work Reference Manual v1.0](https://neogeopocket.es/articles/desarrollo-docs/system-work-area/),
//!    “System Work Definition” (official).
//! 4. SNK, [Serial Communication Reference Manual v1.0](https://neogeopocket.es/articles/desarrollo-docs/serial-communication/),
//!    communication vector table and per-call definitions (official).
//! 5. SNK, [K1GE Technical Reference](https://neogeopocket.es/articles/desarrollo-docs/k1ge-technical-reference/)
//!    and [K2GE Technical Reference](https://neogeopocket.es/articles/desarrollo-docs/k2ge-technical-reference/),
//!    especially K2GE §4-7 through §4-9 and §5-3 (official).
//! 6. [NGPC Technical Data](https://devrs.com/ngp/files/ngpctech.txt),
//!    22–78, 117–147 (contemporary reverse-engineering notes).
//! 7. Toshiba, [TMP95C061 data sheet](https://bitsavers.trailing-edge.com/components/toshiba/_dataSheet/TMP95c061-ds.pdf),
//!    §3.1, §3.3, §3.6 (including mask table 3.6(4), p.57) and read/write timing diagrams (official for the MCU family).
//! 8. [ares](https://github.com/ares-emulator/ares/tree/99a40a48677075c4b6b120ef69c656fe48fbed98/ares/ngp)
//!    at `99a40a48677075c4b6b120ef69c656fe48fbed98`,
//!    `ares/ngp/cpu/memory.cpp:28–137,210–339`, `cpu/cpu.cpp:18–109,248–328`,
//!    `cpu/cpu.hpp:35–44`, `cpu/io.cpp:629–682,1030–1071,1268–1302,1463–1527`,
//!    `cpu/interrupts.cpp:106–148`, `cpu/timers.cpp:83–87`, `cpu/rtc.cpp:1–45`,
//!    `cpu/debugger.cpp:21–27,41–169`, `cartridge/cartridge.cpp:19–30,61–69`,
//!    `kge/kge.cpp:20–25,40–87`, `kge/kge.hpp:166–167`,
//!    `kge/memory.cpp:84–86,103–118,170–179`, `kge/dac.cpp:16–42,77–91`,
//!    `system/system.hpp:47`, `system/system.cpp:37–112` and
//!    `system/controls.cpp:1–36` (reference behavior).
//! 9. Same ares revision, `ares/ngp/apu/apu.cpp:10–25,33–81` and
//!    `ares/ngp/apu/memory.cpp:1–43` (reference behavior).
//! 10. [MAME](https://github.com/mamedev/mame/tree/c94e98df8fa5e863db1cd7eca379200a96936d6a/src/mame/snk)
//!     at `c94e98df8fa5e863db1cd7eca379200a96936d6a`,
//!     `src/mame/snk/ngp.cpp:16–27,235–331,560–654,710–742,752–785,804–877,918–927`,
//!     `src/mame/snk/k1ge.cpp:45–59,64–140,459–466`.
//! 11. [Mednafen](https://github.com/libretro/mednafen-git/tree/f0ee9d595db68ad5247ba5ac6a8367fdced9c3fc/src/ngp)
//!     at `f0ee9d595db68ad5247ba5ac6a8367fdced9c3fc`,
//!     `src/ngp/bios.cpp:189–216`, `biosHLE.cpp:60–630`,
//!     `mem.cpp:198–241,616–658` and `gfx.cpp:62,112,171,256,350`.
//! 12. [RACE](https://github.com/libretro/RACE/tree/c660d9ab5aafb47aefff90182ca90d319ad9b077)
//!     at `c660d9ab5aafb47aefff90182ca90d319ad9b077`, `main.c:120–155,169–215`
//!     and `tlcs900h.c:7670–7700` (high-level boot and header checks).
//! 13. No-Intro BIOS payload survey for the SHA-1 values above. Static inspection
//!     of the reset/vector entries, CS initialization at $FF1E03–$FF1E30
//!     (mono variants) or $FF2075–$FF2092 (Color), and MODE service at
//!     $FF17C4–$FF17F2 (Color), mode selection at $FF1CCC–$FF1CF8
//!     and $FF269B–$FF26B8 (Color), plus header handling at $FF2BE5–$FF2C2E
//!     (English mono) and $FF31EA–$FF3233 (World Color).
//!     Dynamic check in headless MAME 0.289 with
//!     no NVRAM and no cartridge: monitored main-bus writes to $8006–$8007,
//!     $87E2, $B6 and $6C7A for 300 frames, with Power pressed at frame 90
//!     and released at 100. This is firmware evidence on an emulator.
//! 14. [VGMuseum's NGPC warning screen gallery](https://www.vgmuseum.com/features/warn/ngpc.htm)
//!     and [original NGP owner report](https://smbhax.com/cgi-bin/gdb/n.pl?c=557)
//!     (observations of title-specific warnings).
//! 15. [Vidgame.net's NGPC console survey](https://www.vidgame.net/SNK/NGPC.html)
//!     (single-source report of compatibility palette options).
//! 16. [Physical NGPC first-boot report](https://pyra-handheld.com/boards/threads/neo-geo-pocket-color.67073/),
//!     [sub-battery replacement observations](https://livegamedeals.com/2020/04/16/how-to-replace-a-neo-geo-pocket-color-sub-battery/)
//!     and [NGP/NGPC battery comparison](https://en.wikipedia.org/wiki/Neo_Geo_Pocket#Technical_specifications).
//! 17. [NGPC Dev Wiki BIOS Reference](https://tixul.github.io/NgpCraft_dev_ref/01_Hardware/BIOS/),
//!     §10.2–10.3 (single-source disassembly report on status and cable sense).
//!
//! Research provenance (S-NGP-SYS, #321): read ares NGP and TLCS-900/H
//! disassembler source, Mednafen NGP, MAME NGP/K1GE/K2GE, and RACE NGP
//! source. Also consulted the SNK documents and Toshiba data sheet, and
//! inspected the hash-identified firmware. Under the clean-room policy this
//! researcher may also implement the NGP system component, the TLCS-900/H CPU
//! and the K1GE/K2GE video; no reference code is copied.
//!
//! Review note on $B8: MAME and Mednafen are reported to treat $B8 as a
//! sound-chip enable ($55 on, $AA off) rather than the ares PSG/DAC path
//! select. This is unverified here and recorded as a divergence; the
//! T6W28/DAC spec (#323) owns the audio consequence.

pub mod mcu;

mod audio;
mod board;
mod debugger;
mod hle;
mod inspect;
mod link;
mod mutation;
pub mod pair;
mod session;
mod sound;
mod state;
mod trace;
mod video;
pub use inspect::{
    Busy, ChipView, CommandPhase, FlashBlock, FlashChip, NgpViewExt, RtcView, SoundSnapshot,
    VideoView,
};
pub use link::{LinkEvent, LinkInputs, NgpLinkExt};
pub use session::{PAIR_TICKS, VIDEO_HEIGHT, VIDEO_WIDTH};
pub use video::Frame;
#[cfg(test)]
mod tests;

use crate::{
    Composition, Exec, Execution, MachineOwner, Resource, ResourceTable, Rewind, RunFault,
    RunOutcome, SubmitError, System, TableKind,
    profile::{Hooks, Stage},
    run::Reason,
};
use alloc::{boxed::Box, vec::Vec};
use audio::Audio;
pub use board::Board;
use board::{MainPort, Memory};
use core::{marker::PhantomData, num::NonZeroU64};
pub use debugger::{NgpDebugExt, Registers, disassemble};
use mcu::{Mcu, Source};
pub use mutation::{
    NgpEditExt, NgpFlashChange, NgpFlashError, NgpFlashWrite, NgpMemory, NgpMemoryChange,
    NgpMemoryWrite, NgpMutationError, NgpRegisterChange, NgpVideoChange, NgpVideoError,
    NgpVideoWrite,
};
use sha2::{Digest, Sha256};
use top_bus::{Master, av::AudioSink};
use top_cart::ngp::{
    Evidence, Flash, FlashSave, Profile, SaveIdentity, Timing, normalize, resolve,
};
pub use top_k2ge::Access as NgpVideoAccess;
use top_k2ge::{DRAW_TICKS, LINE_TICKS};
use top_ngp::TICKS_PER_SECOND;
use top_ngp::hle::{Hle, HleState};
pub use top_ngp::persist;
use top_ngp::persist::{Capture as SaveCapture, CartBody, ProfileBody};
use top_ngp::rtc;
pub use top_ngp::rtc::{Backup, Inputs, Policy, Rtc, calendar};
pub use top_ngp::shutdown::Shutdown;
use top_ngp::shutdown::{Off, OffState};
use top_state::{MachineIdentity, MemBlock, Slot, StateError, Synced};
use top_time::{DomainId, Time, civil::ClockAct};
use top_tlcs900::{Cpu, Stop};
pub use top_tlcs900::{DebugPokeError, DebugRegister};
use top_z80::Z80;
pub use trace::{InstructionByte, InstructionIteration, SoundEvent, TraceObserver};
use trace::{Tracing, Untraced};

use NgpTimebase as Grid;
pub use state::{NgpStateExt, Scalars};
pub use top_time::NgpTimebase;

pub const BIOS_LEN: usize = 0x1_0000;
const CAPACITY: usize = 32;
/// Epoch 9 took the inputs of one launch out of the identity (#2279). A launch
/// or host reset with retained RAM also starts elsewhere since then (#2175).
/// Epoch 10 ends a timed flash program that wants to raise a bit (#4286).
/// Epoch 11 takes the background color away from `$8118[7:6]` = 00 on K1GE.
const EPOCH: u32 = 11;
const RESET_HOLD: u64 = 10 * top_tlcs900::period(4);
static TABLE: ResourceTable =
    ResourceTable::exact::<2, { Resource::Global as usize + 1 }>(|seed| {
        top_state::xxh64(
            seed,
            b"NGP tie 1: main/DMA then Z80, shared RAM, reset raster",
        )
    });

/// Both boards share the same scheduler. Auto resolves to Color even for mono games.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum Model {
    Ngp = 0,
    #[default]
    Ngpc = 1,
}

impl Model {
    /// The graphics chip on this board.
    #[must_use]
    pub const fn kind(self) -> top_k2ge::Kind {
        match self {
            Self::Ngp => top_k2ge::Kind::K1ge,
            Self::Ngpc => top_k2ge::Kind::K2ge,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Input {
    /// Up, Down, Left, Right, A, B and Option, active high in bits 0..6.
    Pad(u8),
    Power(bool),
    Reset,
}

pub struct Ngp;

pub struct Machine {
    config: Config,
    cpu: Cpu,
    mcu: Mcu,
    link: Option<Box<link::Link>>,
    sound: Z80,
    board: Board,
    rtc: Rtc,
    /// The BIOS off path (ADR-0019 Power and shutdown sequence).
    off: Off,
    /// Optional HLE BIOS runtime state (zeroed for stock and synthetic boots).
    hle: Hle,
    flash: Flash,
    memory: Memory,
    audio: Audio,
    /// Finished lines, for display. Output only: not part of the state.
    frame: Frame,
    /// The durable images a debugger flash edit froze (`docs/debug-mutation.md` §4.3.3).
    /// Session metadata: not part of the state, and it survives a state load.
    held: Option<alloc::boxed::Box<mutation::Held>>,
}

pub struct Config {
    model: Model,
    bios: Box<[u8]>,
    cart: Box<[u8]>,
    synthetic: bool,
    hle: bool,
    /// The applied RTC inputs and the initial profile. A record of this launch,
    /// outside the state identity (ADR-0019 "RTC lifecycle", item 3).
    boot: Boot,
    /// Resolved flash geometry and timing (ADR-0019 IDEN).
    profile: Profile,
    /// SHA-256 over the normalized per-select images.
    images: [u8; 32],
    /// What binds a durable flash save to this cartridge (Flash §7).
    flash: SaveIdentity,
}

/// A cartridge image with the evidence that resolves its flash profile.
pub struct Cartridge {
    pub image: Box<[u8]>,
    pub evidence: Evidence,
    pub timing: Timing,
}

/// The battery-backed console profile of one physical model (ADR-0019 D7):
/// the opaque work and shared RAM and the RTC contents. No CPU registers,
/// video RAM or program counter belong to it, and it never holds a host clock.
/// The session persists it and hands it back at the next boot.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConsoleProfile {
    /// `$4000–6FFF`, 12 KiB.
    pub work: Box<[u8]>,
    /// `$7000–7FFF`, 4 KiB shared with the sound CPU.
    pub shared: Box<[u8]>,
    pub rtc: Backup,
}

impl ConsoleProfile {
    pub const WORK_LEN: usize = 0x3000;
    pub const SHARED_LEN: usize = 0x1000;
    /// A profile with the right lengths and a consistent clock.
    #[must_use]
    pub fn valid(&self) -> bool {
        self.work.len() == Self::WORK_LEN
            && self.shared.len() == Self::SHARED_LEN
            && self.rtc.valid()
    }
    /// The durable `NPRF` body of this profile for `model`, with the host
    /// anchor of the confirmed image (ADR-0019 "RTC lifecycle").
    #[must_use]
    pub fn to_body(&self, model: Model, anchor: u64) -> ProfileBody {
        ProfileBody {
            model: model as u8,
            anchor,
            work: self.work.to_vec(),
            shared: self.shared.to_vec(),
            rtc: self.rtc,
        }
    }
    /// The profile a durable body holds, if it fits this model.
    #[must_use]
    pub fn from_body(body: &ProfileBody, model: Model) -> Option<Self> {
        let profile = Self {
            work: body.work.as_slice().into(),
            shared: body.shared.as_slice().into(),
            rtc: body.rtc,
        };
        (body.model == model as u8 && profile.valid()).then_some(profile)
    }
    /// SHA-256 over the lengths and bytes, sealed into the boot record so a
    /// recording names the profile it started from.
    #[must_use]
    pub fn digest(&self) -> [u8; 32] {
        let mut hash = Sha256::new();
        hash.update(b"NPRF");
        for part in [&self.work, &self.shared] {
            hash.update((part.len() as u64).to_be_bytes());
            hash.update(part);
        }
        hash.update(self.rtc.to_bytes());
        hash.finalize().into()
    }
}

/// What the session decides before the first tick: the RTC inputs and the
/// retained profile, if the model has one. The machine never reads a clock.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Start {
    pub rtc: Inputs,
    pub profile: Option<ConsoleProfile>,
}

impl Start {
    /// A virgin profile with the BOOTIO1 fixed calendar.
    pub const FIXED: Self = Self {
        rtc: Inputs::FIXED,
        profile: None,
    };
}

/// Why a boot was refused before any state existed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BootError {
    /// The firmware image is not 64 KiB.
    Firmware,
    /// The cartridge image fits no flash profile.
    Cartridge,
    /// The RTC seed is not a valid calendar (`$91–97`, ADR-0019 D6).
    Calendar,
    /// Elapsed off time was given without a retained profile to advance, or
    /// together with the fixed policy.
    ElapsedTime,
    /// The retained profile has the wrong sizes or an inconsistent clock.
    Profile,
    /// The durable flash save does not belong to this cartridge.
    Flash,
    /// The composed state is invalid.
    State(StateError),
}

impl From<StateError> for BootError {
    fn from(error: StateError) -> Self {
        Self::State(error)
    }
}

/// The resolved RTC boot: inputs, the calendar and fractional phase they
/// produced and the hash of the profile they started from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Boot {
    inputs: Inputs,
    phase: u32,
    calendar: [u8; 7],
    profile: [u8; 32],
    /// SHA-256 of the durable flash save the cartridge started from, zero for
    /// none. Recorded beside the RTC inputs, outside the state identity.
    flash: [u8; 32],
}

impl Boot {
    /// Resolve the session inputs against the retained profile.
    fn resolve(start: &Start) -> Result<(Self, rtc::Started), BootError> {
        if start.profile.as_ref().is_some_and(|p| !p.valid()) {
            return Err(BootError::Profile);
        }
        let started =
            rtc::start(&start.rtc, start.profile.as_ref().map(|p| &p.rtc)).map_err(|refusal| {
                match refusal {
                    rtc::Refusal::Seed => BootError::Calendar,
                    rtc::Refusal::OffSeconds => BootError::ElapsedTime,
                    rtc::Refusal::Backup => BootError::Profile,
                }
            })?;
        let boot = Self {
            inputs: start.rtc,
            phase: started.phase,
            calendar: started.calendar,
            profile: start
                .profile
                .as_ref()
                .map_or([0; 32], ConsoleProfile::digest),
            flash: [0; 32],
        };
        Ok((boot, started))
    }
    /// Policy, seed, applied off seconds, start phase, start calendar and the
    /// initial profile hash, as movie and replay headers record them.
    fn bytes(&self) -> [u8; 59] {
        let mut out = [0; 59];
        out[..16].copy_from_slice(&self.inputs.to_bytes());
        out[16..20].copy_from_slice(&self.phase.to_be_bytes());
        out[20..27].copy_from_slice(&self.calendar);
        out[27..].copy_from_slice(&self.profile);
        out
    }
}

impl Config {
    fn new(
        model: Model,
        bios: Box<[u8]>,
        cart: Box<[u8]>,
        profile: Profile,
        synthetic: bool,
        hle: bool,
        boot: Boot,
    ) -> Self {
        let mut digest = Sha256::new();
        for image in normalize(&profile, &cart).iter().flatten() {
            digest.update((image.len() as u64).to_be_bytes());
            digest.update(image);
        }
        let images: [u8; 32] = digest.finalize().into();
        Self {
            flash: flash_identity(&profile, &cart, images),
            model,
            bios,
            cart,
            synthetic,
            hle,
            boot,
            profile,
            images,
        }
    }
}

/// What binds a durable flash save to a cartridge: the full base hash and
/// length, the normalized images and the resolved chip geometry (ADR-0019
/// "Flash save v1"). Timing is not geometry and never part of it.
fn flash_identity(profile: &Profile, cart: &[u8], images: [u8; 32]) -> SaveIdentity {
    let mut geometry = Sha256::new();
    geometry.update(b"NPGE");
    geometry.update(&profile.identity()[..10]);
    SaveIdentity {
        base: Sha256::digest(cart).into(),
        base_len: cart.len() as u64,
        normalized: images,
        geometry: geometry.finalize().into(),
    }
}

/// The key that names a cartridge's durable flash save, independent of the
/// model, the BIOS and the file name.
#[must_use]
pub fn flash_key(identity: &SaveIdentity) -> [u8; 32] {
    let mut hash = Sha256::new();
    hash.update(b"NPFK");
    hash.update(identity.base);
    hash.update(identity.base_len.to_be_bytes());
    hash.update(identity.normalized);
    hash.update(identity.geometry);
    hash.finalize().into()
}

impl Cartridge {
    /// The resolved flash profile and the identity of this cartridge's save,
    /// as a boot of it would derive them.
    ///
    /// # Errors
    /// The image fits no flash profile.
    pub fn save_identity(&self) -> Result<(Profile, SaveIdentity), BootError> {
        let profile = resolve(&self.image, self.evidence, self.timing)
            .map_err(|_| BootError::Cartridge)?
            .profile;
        let mut images = Sha256::new();
        for image in normalize(&profile, &self.image).iter().flatten() {
            images.update((image.len() as u64).to_be_bytes());
            images.update(image);
        }
        let identity = flash_identity(&profile, &self.image, images.finalize().into());
        Ok((profile, identity))
    }

    /// The body of `save` without a byte of the game: every record is combined
    /// by XOR with the image of the cartridge. It is what a movie carries.
    ///
    /// # Errors
    /// The image fits no flash profile, or the save is of another cartridge.
    pub fn save_patch(&self, save: &FlashSave) -> Result<Vec<u8>, BootError> {
        let (profile, identity) = self.save_identity()?;
        if save.identity != identity {
            return Err(BootError::Flash);
        }
        Ok(self.xor_image(&profile, save.clone())?.to_body())
    }

    /// The save that [`Self::save_patch`] encoded for this cartridge.
    ///
    /// # Errors
    /// The image fits no flash profile, or the patch is damaged or of another
    /// cartridge.
    pub fn save_from_patch(&self, patch: &[u8]) -> Result<FlashSave, BootError> {
        let (profile, identity) = self.save_identity()?;
        let save =
            FlashSave::from_body(patch, &identity, &profile).map_err(|_| BootError::Flash)?;
        self.xor_image(&profile, save)
    }

    fn xor_image(&self, profile: &Profile, save: FlashSave) -> Result<FlashSave, BootError> {
        let base = normalize(profile, &self.image);
        save.xor_base(profile, [base[0].as_deref(), base[1].as_deref()])
            .ok_or(BootError::Flash)
    }
}

impl Config {
    fn fingerprint(&self) -> [u8; 16] {
        let mut hash = Sha256::new();
        hash.update(b"NGP ");
        let boot_kind = if self.hle {
            2
        } else {
            u8::from(self.synthetic)
        };
        hash.update([self.model as u8, boot_kind, 1, 1, 1, 1]); // tie, cut, input and audio policies
        hash.update(TICKS_PER_SECOND.to_be_bytes());
        hash.update(TABLE.fingerprint().to_be_bytes());
        hash.update(sha1::Sha1::digest(&self.bios));
        for image in [&self.bios, &self.cart] {
            hash.update((image.len() as u64).to_be_bytes());
            hash.update(Sha256::digest(image));
        }
        hash.update(self.profile.identity());
        hash.update(self.images);
        let mut out = [0; 16];
        out.copy_from_slice(&hash.finalize()[..16]);
        out
    }
}

/// The CPU of a console that starts with this RAM (spec item 9, U-1332).
///
/// The reset vector is the battery insertion path: a stock BIOS sets its clock
/// to a fixed date there and asks for the setup again. A console that was
/// only switched off never takes it. When `$6C7A` says the BIOS has run on
/// this RAM, start in system call 0, which ends in the switched-off wait.
///
/// The firmware of such a console was already running, so WDMOD starts at the
/// value every stock image leaves in it, not at its reset value. It is the only
/// MCU register the routine needs and does not write first (U-1332).
fn start_cpu(config: &Config, memory: &Memory, mcu: &mut Mcu, release: u64) -> Cpu {
    const BIOS: u32 = 0xff_0000;
    const SHUTDOWN_VECTOR: usize = 0xfe00;
    const RAN: usize = 0x6c7a - 0x4000;
    /// Enabled with the longest period. All four stock images write it before
    /// they start a cartridge.
    const RUNNING_WDMOD: u8 = 0xf0;
    let ran = memory.work.bytes()[RAN..RAN + 2] != [0, 0];
    let mut vector = [0; 4];
    vector.copy_from_slice(&config.bios[SHUTDOWN_VECTOR..SHUTDOWN_VECTOR + 4]);
    let entry = u32::from_le_bytes(vector);
    if ran && !config.hle && (BIOS..BIOS + 0xfe00).contains(&entry) {
        mcu.write(0x6e, RUNNING_WDMOD);
        Cpu::power_on_at(release, 4, entry, 0x6c00)
    } else {
        Cpu::power_on(release, 4)
    }
}

mod owner {
    /// Capability for changing a Pocket machine outside its scheduler.
    pub struct Key(());
    pub(super) const KEY: Key = Key(());
}
use owner::KEY;

impl MachineOwner for Ngp {
    type Key = owner::Key;
}

/// Constructors for new code. The `System::ngp_*` spellings of [`NgpExt`] forward here.
impl Ngp {
    /// Power on the explicit paired synthetic fixture. See [`NgpExt::ngp_testboot_timed`].
    /// # Errors
    /// Rejects invalid fixture geometry, header or state layout.
    pub fn testboot(
        model: Model,
        bios: Box<[u8]>,
        cart: Box<[u8]>,
        timing: Timing,
        instance: NonZeroU64,
    ) -> Result<System<Self>, StateError> {
        if bios.len() != BIOS_LEN
            || !matches!(cart.len(), 0x8_0000 | 0x10_0000 | 0x20_0000 | 0x40_0000)
            || top_cart::ngp::classify(&cart, false, cart.len() == 0x40_0000).is_err()
        {
            return Err(StateError::Layout);
        }
        let profile = resolve(&cart, Evidence::Auto, timing)
            .map_err(|_| StateError::Layout)?
            .profile;
        let (boot, started) = Boot::resolve(&Start::FIXED).map_err(|_| StateError::Layout)?;
        Self::power_on(
            Config::new(model, bios, cart, profile, true, false, boot),
            &started,
            None,
            None,
            instance,
        )
    }

    /// Power on a resolved stock BIOS. See [`NgpExt::ngp_boot_saved`].
    /// # Errors
    /// As [`NgpExt::ngp_boot`], and a save that does not belong to the cartridge
    /// or is given without one.
    pub fn boot(
        model: Model,
        bios: Box<[u8]>,
        cartridge: Option<Cartridge>,
        start: &Start,
        flash: Option<&FlashSave>,
        instance: NonZeroU64,
    ) -> Result<System<Self>, BootError> {
        if bios.len() != BIOS_LEN {
            return Err(BootError::Firmware);
        }
        let (mut boot, started) = Boot::resolve(start)?;
        let (profile, cart) = match cartridge {
            Some(Cartridge {
                image,
                evidence,
                timing,
            }) => {
                let profile = resolve(&image, evidence, timing)
                    .map_err(|_| BootError::Cartridge)?
                    .profile;
                (profile, image)
            }
            None => (
                Profile {
                    chips: [None, None],
                    timing: Timing::IMMEDIATE,
                },
                Box::default(),
            ),
        };
        if let Some(save) = flash {
            boot.flash = Sha256::digest(save.to_body()).into();
        }
        let config = Config::new(model, bios, cart, profile, false, false, boot);
        if flash.is_some_and(|save| save.identity != config.flash || cart_absent(&config)) {
            return Err(BootError::Flash);
        }
        Ok(Self::power_on(
            config,
            &started,
            start.profile.as_ref(),
            flash,
            instance,
        )?)
    }

    /// Power on the optional HLE BIOS enhancement. See [`NgpExt::ngp_boot_hle_saved`].
    /// # Errors
    /// As [`NgpExt::ngp_boot_hle`], and a save that does not belong to the cartridge.
    pub fn boot_hle(
        model: Model,
        cartridge: Cartridge,
        start: &Start,
        flash: Option<&FlashSave>,
        instance: NonZeroU64,
    ) -> Result<System<Self>, BootError> {
        let (mut boot, started) = Boot::resolve(start)?;
        let Cartridge {
            image,
            evidence,
            timing,
        } = cartridge;
        let profile = resolve(&image, evidence, timing)
            .map_err(|_| BootError::Cartridge)?
            .profile;
        if let Some(save) = flash {
            boot.flash = Sha256::digest(save.to_body()).into();
        }
        let bios = top_ngp::hle::rom();
        let config = Config::new(model, bios, image, profile, false, true, boot);
        if flash.is_some_and(|save| save.identity != config.flash || cart_absent(&config)) {
            return Err(BootError::Flash);
        }
        Ok(Self::power_on(
            config,
            &started,
            start.profile.as_ref(),
            flash,
            instance,
        )?)
    }

    fn power_on(
        config: Config,
        started: &rtc::Started,
        profile: Option<&ConsoleProfile>,
        flash: Option<&FlashSave>,
        instance: NonZeroU64,
    ) -> Result<System<Self>, StateError> {
        let identity = MachineIdentity {
            fingerprint: config.fingerprint(),
            behaviour_epoch: EPOCH,
            tables: TABLE.fingerprint(),
            continuations: &[
                Cpu::continuation_digest(),
                crate::cpu_identity::z80_continuations(),
            ],
            host_event_capacity: u16::try_from(CAPACITY).map_err(|_| StateError::Layout)?,
        };
        let mut memory = Memory::new(&config.profile, &config.cart);
        if let Some(profile) = profile {
            // Applied before execution. The profile holds no CPU or video state.
            assert!(memory.work.write(0, &profile.work));
            assert!(memory.shared.write(0, &profile.shared));
        }
        if let Some(save) = flash {
            // Validated against this cartridge by the caller and by the
            // identity check at boot: every record lies inside its array.
            for (select, offset, bytes) in save.spans(&config.profile) {
                let block = memory.flash[select].as_mut().ok_or(StateError::Layout)?;
                if !block.write(offset, bytes) {
                    return Err(StateError::Layout);
                }
            }
        }
        let mut mcu = Mcu::default();
        let cpu = start_cpu(&config, &memory, &mut mcu, RESET_HOLD);
        // A latched alarm of the retained profile holds INT0 high at power-on.
        mcu.pin(Source::Int0, started.rtc.line());
        let machine = Machine {
            board: Board::new(),
            rtc: started.rtc,
            off: Off::new(),
            hle: Hle::new(),
            flash: Flash::default(),
            memory,
            config,
            cpu,
            mcu,
            link: None,
            sound: sound::fresh(0),
            audio: Audio::new(),
            frame: Frame::new(),
            held: None,
        };
        let mut synced = Synced::new(machine, instance, &identity)?;
        synced.set_cut(Time::ngp(0));
        Ok(System::from_synced(synced))
    }
}

/// The Pocket machine: construction, host input, durable images and board output.
pub trait NgpExt: Sized {
    /// Explicit paired synthetic fixture only. No path or production firmware lookup.
    /// The reset stub omits chip-select setup, so its harness supplies the SYS §2
    /// settings. Ordinary reset starts with CS0 and CS1 disabled.
    /// # Errors
    /// Rejects invalid fixture geometry, header or state layout.
    fn ngp_testboot(
        model: Model,
        bios: Box<[u8]>,
        cart: Box<[u8]>,
        instance: NonZeroU64,
    ) -> Result<Self, StateError>;

    /// As [`Self::ngp_testboot`] with a scripted flash timing profile.
    /// # Errors
    /// Rejects invalid fixture geometry, header or state layout.
    fn ngp_testboot_timed(
        model: Model,
        bios: Box<[u8]>,
        cart: Box<[u8]>,
        timing: Timing,
        instance: NonZeroU64,
    ) -> Result<Self, StateError>;

    /// Boot a resolved stock BIOS with a cartridge and a fixed RTC seed. The
    /// caller validates the firmware role and SHA-1 in top-content and the
    /// cartridge header with `top_cart::ngp::classify`. The flash profile
    /// follows Flash §2.
    /// # Errors
    /// See [`Self::ngp_boot`].
    fn ngp_cartridge(
        model: Model,
        bios: Box<[u8]>,
        cartridge: Cartridge,
        calendar: [u8; 7],
        instance: NonZeroU64,
    ) -> Result<Self, BootError>;

    /// Boot a resolved stock BIOS without a cartridge, with a fixed RTC seed.
    /// The caller validates the firmware role and SHA-1 in top-content.
    /// Calendar bytes follow $91–97 (MCU §20).
    /// # Errors
    /// See [`Self::ngp_boot`].
    fn ngp_bios(
        model: Model,
        bios: Box<[u8]>,
        calendar: [u8; 7],
        instance: NonZeroU64,
    ) -> Result<Self, BootError>;

    /// Boot a resolved stock BIOS with or without a cartridge from the
    /// session's RTC inputs and the retained console profile (ADR-0019 D6–D7).
    /// The machine never reads a clock: the host date and the seconds spent off
    /// arrive in `start`, and both are recorded in the state identity. The
    /// profile is applied before the first tick.
    /// # Errors
    /// Rejects a firmware that is not 64 KiB, an image no flash profile can
    /// hold, an invalid seed, elapsed time with nothing to advance, a malformed
    /// retained profile or an invalid state layout.
    fn ngp_boot(
        model: Model,
        bios: Box<[u8]>,
        cartridge: Option<Cartridge>,
        start: &Start,
        instance: NonZeroU64,
    ) -> Result<Self, BootError>;

    /// As [`Self::ngp_boot`], starting the cartridge from a durable flash
    /// save (ADR-0019 "Flash save v1") instead of the pristine base. The save
    /// must have been validated against this cartridge's
    /// [`Cartridge::save_identity`]. Its hash joins the state identity, so a
    /// recording names the flash it started from.
    /// # Errors
    /// As [`Self::ngp_boot`], and a save that does not belong to the cartridge
    /// or is given without one.
    fn ngp_boot_saved(
        model: Model,
        bios: Box<[u8]>,
        cartridge: Option<Cartridge>,
        start: &Start,
        flash: Option<&FlashSave>,
        instance: NonZeroU64,
    ) -> Result<Self, BootError>;

    /// Boot a cartridge with the optional HLE BIOS enhancement (no stock SNK
    /// firmware dump, ADR-0005 `MachineAltering`). Refused under Hardcore,
    /// Ranked and Verify.
    /// # Errors
    /// Rejects a cartridge that fits no flash profile, an invalid RTC seed,
    /// elapsed time without a retained profile, a malformed profile or an
    /// invalid state layout.
    fn ngp_boot_hle(
        model: Model,
        cartridge: Cartridge,
        start: &Start,
        instance: NonZeroU64,
    ) -> Result<Self, BootError>;

    /// As [`Self::ngp_boot_hle`], starting the cartridge from a durable flash
    /// save (ADR-0019 "Flash save v1") instead of the pristine base.
    /// # Errors
    /// As [`Self::ngp_boot_hle`], and a save that does not belong to the cartridge.
    fn ngp_boot_hle_saved(
        model: Model,
        cartridge: Cartridge,
        start: &Start,
        flash: Option<&FlashSave>,
        instance: NonZeroU64,
    ) -> Result<Self, BootError>;

    /// The console profile at the current cut: the work and shared RAM and the
    /// battery RTC contents with the time already spent in the current second.
    /// A session writes it only from a confirmed cut (ADR-0019 D7).
    #[must_use]
    fn ngp_console_profile(&self) -> ConsoleProfile;

    /// The RTC inputs and resolved start this machine booted from, as movies
    /// and replay headers record them: policy, seed,
    /// applied off seconds, start phase, start calendar and initial profile hash.
    #[must_use]
    fn ngp_boot_record(&self) -> [u8; 59];

    /// The durable flash save of this cartridge at the current cut: every
    /// physical block that differs from the normalized base. Completed
    /// nonvolatile effects only (Flash §7). `None` without a cartridge. A
    /// session writes it only from a confirmed cut.
    #[must_use]
    fn ngp_flash_save(&self) -> Option<FlashSave>;

    /// Both durable images of the current cut, for the host writer
    /// (`top_ngp::persist`). `anchor` is the host time of the confirmed image,
    /// which the session samples and the machine never sees.
    #[must_use]
    fn ngp_capture(&self, anchor: u64) -> SaveCapture;

    /// SHA-256 of the durable flash save this machine started from, zero when
    /// it started from the pristine base. Movie and replay headers seal it
    /// beside [`Self::ngp_boot_record`] (ADR-0019 "RTC lifecycle", item 3).
    #[must_use]
    fn ngp_flash_record(&self) -> [u8; 32];

    /// The tick of the BIOS shutdown marker (`$50` to `$B6` from powered-on
    /// operation) while it is pending: after the marker and before a wake
    /// write or the completed shutdown. The writer's fence starts here.
    #[must_use]
    fn ngp_shutdown_marker(&self) -> Option<u64>;

    /// The completed BIOS shutdown, once the BIOS wrote `$50` to `$B6` and
    /// halted in STOP mode from powered-on operation. The session then
    /// confirms the terminal cut and commits the profile and flash pair.
    #[must_use]
    fn ngp_shutdown(&self) -> Option<Shutdown>;

    /// The BIOS has written its `$05` wake marker and not yet shut down.
    #[must_use]
    fn ngp_powered_on(&self) -> bool;

    /// # Errors
    /// Refuses invalid, retroactive or excess events before changing the queue.
    fn submit_ngp(&mut self, at: Time, input: Input) -> Result<(), SubmitError>;

    /// Queue every one of `inputs`, in order, or none of them.
    ///
    /// # Errors
    /// The refusal of the first input that does not fit. The queue is then as
    /// it was.
    fn submit_ngp_all(&mut self, inputs: &[(Time, Input)]) -> Result<(), SubmitError>;

    /// Change the clock at the present cut (ADR-0069 A5).
    ///
    /// # Errors
    /// Refuses a machine inside an unfinished run.
    fn ngp_change_clock(&mut self, act: ClockAct) -> Result<(), SubmitError>;

    /// Run the board and publish the indexed 48 kHz pairs of the retained interval.
    ///
    /// `first` is the index of the first pair on the power-on grid. Pairs of an
    /// interval that did not reach its target are withdrawn with the interval.
    fn run_ngp_with_audio<X: Exec>(
        &mut self,
        exec: &mut X,
        target: Time,
        recovery: &mut Slot<Machine>,
        audio: &mut dyn AudioSink,
    ) -> RunOutcome<Reason<X>>
    where
        X::Obs: Rewind;

    /// Side-effect-free view for the headless harness.
    #[must_use]
    fn ngp_peek(&self, address: u32) -> u8;

    /// The most recent finished lines, converted by the caller with
    /// [`top_k2ge::rgb8`]. Output only: a state load keeps the previous
    /// lines until the raster redraws them.
    #[must_use]
    fn ngp_frame(&self) -> &Frame;

    #[must_use]
    fn ngp_registers(&self) -> &top_tlcs900::Registers;

    /// Length in bytes of the normalized cartridge image, zero with no cartridge.
    #[must_use]
    fn ngp_cartridge_len(&self) -> usize;

    /// The first strictly future tick at which the raster enters line 152, from
    /// the raster the current cut holds. See ADR-0019, “One clock grid”.
    #[must_use]
    fn ngp_field_end(&self) -> Time;

    /// Whether the cut stands exactly before an entry into line 152: the
    /// start of an aligned field, or the end of one.
    #[must_use]
    fn ngp_field_aligned(&self) -> bool;

    /// SHA-256 over the normalized cartridge images: the content identity
    /// that a named slot records.
    #[must_use]
    fn ngp_content_digest(&self) -> [u8; 32];

    /// Index of the next stereo pair the mixer will emit.
    #[must_use]
    fn ngp_audio_index(&self) -> u64;

    /// Whether this machine was built from the explicit paired synthetic
    /// fixture rather than a production firmware.
    #[must_use]
    fn ngp_synthetic(&self) -> bool;

    /// Whether this machine boots with the optional HLE BIOS enhancement.
    #[must_use]
    fn ngp_hle(&self) -> bool;

    /// SHA-1 of the firmware image the machine runs.
    #[must_use]
    fn ngp_bios_sha1(&self) -> [u8; 20];

    /// SHA-256 of the firmware image the machine runs.
    #[must_use]
    fn ngp_bios_sha256(&self) -> [u8; 32];

    /// A cartridge is fitted.
    #[must_use]
    fn ngp_has_cartridge(&self) -> bool;

    /// What binds a durable save to the fitted cartridge. Its `base` and
    /// `base_len` are the SHA-256 and the length of the image as it was loaded.
    #[must_use]
    fn ngp_save_identity(&self) -> Option<SaveIdentity>;

    /// A cartridge is fitted whose resolved profile holds a chip that cannot
    /// be written: bounded read-only access with a reason (ADR-0019 content
    /// resolution), which is not a qualified geometry.
    #[must_use]
    fn ngp_flash_read_only(&self) -> bool;

    /// The last finished image as `0x00RRGGBB` words, row-major, converted
    /// for the resolved board. At most [`VIDEO_WIDTH`] × [`VIDEO_HEIGHT`]
    /// words are written.
    fn ngp_xrgb8888(&self, out: &mut [u32]);
}

impl NgpExt for System<Ngp> {
    fn ngp_testboot(
        model: Model,
        bios: Box<[u8]>,
        cart: Box<[u8]>,
        instance: NonZeroU64,
    ) -> Result<Self, StateError> {
        Self::ngp_testboot_timed(model, bios, cart, Timing::IMMEDIATE, instance)
    }

    fn ngp_testboot_timed(
        model: Model,
        bios: Box<[u8]>,
        cart: Box<[u8]>,
        timing: Timing,
        instance: NonZeroU64,
    ) -> Result<Self, StateError> {
        Ngp::testboot(model, bios, cart, timing, instance)
    }

    fn ngp_cartridge(
        model: Model,
        bios: Box<[u8]>,
        cartridge: Cartridge,
        calendar: [u8; 7],
        instance: NonZeroU64,
    ) -> Result<Self, BootError> {
        let start = Start {
            rtc: Inputs::fixed(calendar),
            profile: None,
        };
        Self::ngp_boot(model, bios, Some(cartridge), &start, instance)
    }

    fn ngp_bios(
        model: Model,
        bios: Box<[u8]>,
        calendar: [u8; 7],
        instance: NonZeroU64,
    ) -> Result<Self, BootError> {
        let start = Start {
            rtc: Inputs::fixed(calendar),
            profile: None,
        };
        Self::ngp_boot(model, bios, None, &start, instance)
    }

    fn ngp_boot(
        model: Model,
        bios: Box<[u8]>,
        cartridge: Option<Cartridge>,
        start: &Start,
        instance: NonZeroU64,
    ) -> Result<Self, BootError> {
        Self::ngp_boot_saved(model, bios, cartridge, start, None, instance)
    }

    fn ngp_boot_saved(
        model: Model,
        bios: Box<[u8]>,
        cartridge: Option<Cartridge>,
        start: &Start,
        flash: Option<&FlashSave>,
        instance: NonZeroU64,
    ) -> Result<Self, BootError> {
        Ngp::boot(model, bios, cartridge, start, flash, instance)
    }

    fn ngp_boot_hle(
        model: Model,
        cartridge: Cartridge,
        start: &Start,
        instance: NonZeroU64,
    ) -> Result<Self, BootError> {
        Self::ngp_boot_hle_saved(model, cartridge, start, None, instance)
    }

    fn ngp_boot_hle_saved(
        model: Model,
        cartridge: Cartridge,
        start: &Start,
        flash: Option<&FlashSave>,
        instance: NonZeroU64,
    ) -> Result<Self, BootError> {
        Ngp::boot_hle(model, cartridge, start, flash, instance)
    }

    fn ngp_console_profile(&self) -> ConsoleProfile {
        self.machine().console_profile(self.cut().edge)
    }

    fn ngp_boot_record(&self) -> [u8; 59] {
        self.machine().config.boot.bytes()
    }

    fn ngp_flash_save(&self) -> Option<FlashSave> {
        self.machine().flash_save()
    }

    fn ngp_capture(&self, anchor: u64) -> SaveCapture {
        let m = self.machine();
        let profile = m
            .held
            .as_ref()
            .map_or_else(|| self.ngp_console_profile(), |held| held.profile.clone());
        SaveCapture {
            profile: profile.to_body(m.config.model, anchor),
            cart: self.ngp_flash_save().map(|save| CartBody {
                key: flash_key(&save.identity),
                body: save.to_body(),
            }),
        }
    }

    fn ngp_flash_record(&self) -> [u8; 32] {
        self.machine().config.boot.flash
    }

    fn ngp_shutdown_marker(&self) -> Option<u64> {
        self.machine().off.marker()
    }

    fn ngp_shutdown(&self) -> Option<Shutdown> {
        self.machine().off.report()
    }

    fn ngp_powered_on(&self) -> bool {
        self.machine().off.on()
    }

    fn ngp_change_clock(&mut self, act: ClockAct) -> Result<(), SubmitError> {
        let cut = self.cut().edge;
        self.access(&KEY).admit_with(
            |_| SubmitError::Invalid,
            |m| {
                m.rtc.change(act, cut);
                m.mcu.pin(Source::Int0, m.rtc.line());
                Ok(())
            },
        )
    }

    fn submit_ngp(&mut self, at: Time, input: Input) -> Result<(), SubmitError> {
        let cut = self.cut();
        self.access(&KEY)
            .admit_with(|_| SubmitError::Invalid, |m| m.submit(cut, at, input))
    }

    fn submit_ngp_all(&mut self, inputs: &[(Time, Input)]) -> Result<(), SubmitError> {
        let cut = self.cut();
        self.access(&KEY)
            .admit_with(|_| SubmitError::Invalid, |m| m.submit_all(cut, inputs))
    }

    fn run_ngp_with_audio<X: Exec>(
        &mut self,
        exec: &mut X,
        target: Time,
        recovery: &mut Slot<Machine>,
        audio: &mut dyn AudioSink,
    ) -> RunOutcome<Reason<X>>
    where
        X::Obs: Rewind,
    {
        with_pcm(self, audio, |system| {
            system.run_until(exec, target, recovery)
        })
    }

    fn ngp_peek(&self, address: u32) -> u8 {
        let m = self.machine();
        m.board.read(
            &m.config,
            &m.memory,
            &m.mcu,
            m.link.as_deref(),
            &m.rtc,
            &m.flash,
            address & 0xff_ffff,
            self.cut().edge,
        )
    }

    fn ngp_frame(&self) -> &Frame {
        &self.machine().frame
    }

    fn ngp_registers(&self) -> &top_tlcs900::Registers {
        self.machine().cpu.registers()
    }

    fn ngp_cartridge_len(&self) -> usize {
        self.machine().config.cart.len()
    }

    fn ngp_field_end(&self) -> Time {
        self.machine().field_end(self.cut().edge)
    }

    fn ngp_field_aligned(&self) -> bool {
        self.machine().entry_tick() == self.cut().edge
    }

    fn ngp_content_digest(&self) -> [u8; 32] {
        self.machine().config.images
    }

    fn ngp_audio_index(&self) -> u64 {
        self.machine().audio.mixer.index()
    }

    fn ngp_synthetic(&self) -> bool {
        self.machine().config.synthetic
    }

    fn ngp_hle(&self) -> bool {
        self.machine().config.hle
    }

    fn ngp_bios_sha1(&self) -> [u8; 20] {
        sha1::Sha1::digest(&self.machine().config.bios).into()
    }

    fn ngp_bios_sha256(&self) -> [u8; 32] {
        Sha256::digest(&self.machine().config.bios).into()
    }

    fn ngp_has_cartridge(&self) -> bool {
        !cart_absent(&self.machine().config)
    }

    fn ngp_save_identity(&self) -> Option<SaveIdentity> {
        self.ngp_has_cartridge()
            .then(|| self.machine().config.flash)
    }

    fn ngp_flash_read_only(&self) -> bool {
        self.machine()
            .config
            .profile
            .chips
            .iter()
            .flatten()
            .any(|chip| !chip.writable)
    }

    fn ngp_xrgb8888(&self, out: &mut [u32]) {
        self.machine().xrgb8888(out);
    }
}

impl Machine {
    fn xrgb8888(&self, out: &mut [u32]) {
        let kind = self.config.model.kind();
        for (word, &pixel) in out.iter_mut().zip(self.frame.pixels()) {
            let [r, g, b] = top_k2ge::rgb8(kind, pixel);
            *word = u32::from(r) << 16 | u32::from(g) << 8 | u32::from(b);
        }
    }
}

/// First line of vertical blank: the line a field ends on entering.
const VBLANK_LINE: u64 = 152;

/// Collect the indexed pairs of one run and publish them if the interval stays.
fn with_pcm<R>(
    system: &mut System<Ngp>,
    audio: &mut dyn AudioSink,
    run: impl FnOnce(&mut System<Ngp>) -> RunOutcome<R>,
) -> RunOutcome<R> {
    system.access(&KEY).with_auxiliary(|m| m.audio.arm());
    let outcome = run(system);
    let capture = system
        .access(&KEY)
        .with_auxiliary(|m| m.audio.output.take());
    if matches!(
        outcome,
        RunOutcome::Reached(_) | RunOutcome::DeviceStopped { .. } | RunOutcome::MediaFault { .. }
    ) && let Some(capture) = capture
    {
        capture.publish(audio);
    }
    outcome
}

/// No cartridge is fitted: no select has a chip.
fn cart_absent(config: &Config) -> bool {
    config.profile.chips == [None, None]
}

impl Composition for Ngp {
    type Machine = Machine;
    const REFERENCE_DOMAIN: DomainId = DomainId::Ngp;
    fn table(_: TableKind) -> &'static ResourceTable {
        &TABLE
    }
    fn scalar_seed(m: &Machine) -> Scalars {
        m.scalars()
    }
    fn state_refusal(m: &Machine) -> Option<&'static str> {
        m.link.as_ref().map(|_| "NGP live serial peer")
    }
    fn mark_private_recovery(m: &mut Machine) -> bool {
        if let Some(link) = &mut m.link {
            link.mark();
            return true;
        }
        false
    }
    fn device_can_stop(_: &Machine) -> bool {
        true
    }
    fn run<X: Exec>(m: &mut Machine, exec: &mut Execution<'_, X>, from: u64) {
        Self::run_interval(m, exec, from, Time::ngp(exec.target()))
            .expect("retained Pocket prefix");
    }
    fn run_interval<X: Exec>(
        m: &mut Machine,
        exec: &mut Execution<'_, X>,
        _: u64,
        _: Time,
    ) -> Result<(), (Time, RunFault)> {
        m.run_to::<X, Untraced>(exec)
    }
}

impl Machine {
    fn submit(&mut self, cut: Time, at: Time, input: Input) -> Result<(), SubmitError> {
        if !Grid.is_live(at) || at.edge == u64::MAX || matches!(input, Input::Pad(128..)) {
            return Err(SubmitError::Invalid);
        }
        if at.edge < cut.edge {
            return Err(SubmitError::Past);
        }
        let queue = &mut self.board.events;
        if queue[CAPACITY - 1].is_some() {
            return Err(SubmitError::Full);
        }
        let index = queue.partition_point(|e| e.is_some_and(|e| e.at <= at.edge));
        queue[index..].rotate_right(1);
        queue[index] = Some(board::Change::new(at.edge, input));
        Ok(())
    }

    /// See [`NgpExt::submit_ngp_all`].
    fn submit_all(&mut self, cut: Time, inputs: &[(Time, Input)]) -> Result<(), SubmitError> {
        let before = self.board.events;
        for &(at, input) in inputs {
            if let Err(error) = self.submit(cut, at, input) {
                self.board.events = before;
                return Err(error);
            }
        }
        Ok(())
    }

    /// See [`NgpExt::ngp_console_profile`].
    fn console_profile(&self, at: u64) -> ConsoleProfile {
        ConsoleProfile {
            work: self.memory.work.bytes().into(),
            shared: self.memory.shared.bytes().into(),
            rtc: self.rtc.backup(at),
        }
    }

    /// See [`NgpExt::ngp_flash_save`].
    fn flash_save(&self) -> Option<FlashSave> {
        if let Some(held) = &self.held {
            return held.flash.clone();
        }
        if cart_absent(&self.config) {
            return None;
        }
        let base = normalize(&self.config.profile, &self.config.cart);
        let current = [0, 1].map(|select| self.memory.flash[select].as_ref().map(MemBlock::bytes));
        Some(FlashSave::capture(
            self.config.flash,
            &self.config.profile,
            [base[0].as_deref(), base[1].as_deref()],
            current,
        ))
    }

    fn field_end(&self, cut: u64) -> Time {
        let entry = self.entry_tick();
        let terminal = u64::from(self.board.kge.raster_view().terminal);
        Time::ngp(if entry > cut {
            entry
        } else {
            entry + (terminal + 1) * LINE_TICKS
        })
    }

    /// The tick of the next entry into line 152 at or after the cut. It equals
    /// the cut when the entry is pending there.
    fn entry_tick(&self) -> u64 {
        let kge = &self.board.kge;
        let view = kge.raster_view();
        let line = u64::from(view.line);
        let terminal = u64::from(view.terminal);
        let draw_tail = if view.drawing {
            LINE_TICKS - DRAW_TICKS
        } else {
            0
        };
        let line_end = kge.next + draw_tail;
        if line < VBLANK_LINE {
            line_end + (VBLANK_LINE - 1 - line) * LINE_TICKS
        } else {
            line_end + (terminal.saturating_sub(line) + VBLANK_LINE) * LINE_TICKS
        }
    }

    /// Execute up to the exclusive target of the pass. `P` decides whether the
    /// policy's observer also takes the instruction and sound trace streams.
    fn run_to<X: Exec, P: Tracing<X>>(
        &mut self,
        exec: &mut Execution<'_, X>,
    ) -> Result<(), (Time, RunFault)> {
        loop {
            let at = self.next();
            exec.check_frontier(at);
            if at >= exec.target() {
                break;
            }
            exec.verify_cut(at);
            self.step::<X, P>(exec, at)
                .map_err(|reason| (Time::ngp(at), RunFault::UnknownHardware(reason)))?;
        }
        self.finish_cut(exec.target(), exec.policy().hooks());
        Ok(())
    }

    fn finish_cut(&mut self, target: u64, hooks: impl Hooks) {
        {
            let _scope = hooks.scope(Stage::NgpMcu);
            hooks.work(Stage::NgpMcu, 1);
            self.mcu
                .advance_link(target.saturating_sub(1), self.link.as_deref_mut());
        }
        // `[0, T)` holds exactly `ceil(T / 256)` pairs. A deadline at `T` stays pending.
        self.audio.advance(target, hooks);
    }

    fn next(&self) -> u64 {
        let b = &self.board;
        let main = b.main_deadline(&self.mcu, &self.cpu);
        [
            main,
            self.mcu.link_deadline(self.link.as_deref()),
            self.link.as_ref().and_then(|link| link.wire.poll),
            b.events[0].map(|event| event.at),
            b.beat.map(|beat| beat.end),
            b.sound.pending_effect(),
            b.enabled.then(|| self.sound.now().max(b.retry)),
            Some(b.kge.next),
            Some(self.rtc.next),
            self.flash.deadline(),
        ]
        .into_iter()
        .flatten()
        .min()
        .unwrap_or(u64::MAX)
    }

    fn step<X: Exec, P: Tracing<X>>(
        &mut self,
        exec: &mut Execution<'_, X>,
        at: u64,
    ) -> Result<(), &'static str> {
        let hooks = exec.policy().hooks();
        // Samples use the state strictly before this edge, even if a strobe,
        // host input or timer changes the same register during this tick.
        let prior = self.mcu;
        let pins = self.sound_inputs();
        let data = self.board.sample_main(self, at);
        let zdata = self.sample_sound(at);
        let mut reset = false;
        let mut host_reset = false;
        while let Some(event) = self.board.events[0].filter(|e| e.at == at) {
            self.board.events.rotate_left(1);
            self.board.events[CAPACITY - 1] = None;
            match event.input() {
                Input::Pad(bits) => self.board.pad = bits,
                Input::Power(down) => {
                    self.mcu.power_pin(down, self.board.io[1] & 4 != 0);
                    self.board.power = down;
                    if down {
                        self.off.press(at);
                    }
                }
                Input::Reset => host_reset = true,
            }
        }
        if self.board.kge.next == at {
            self.advance_video(hooks, at);
        }
        {
            let _scope = hooks.scope(Stage::NgpMcu);
            hooks.work(Stage::NgpMcu, 1);
            self.mcu.advance_link(at, self.link.as_deref_mut());
        }
        reset |= self.mcu.take_reset();
        if self.rtc.next == at {
            self.rtc.second();
            self.mcu.pin(Source::Int0, self.rtc.line());
        }
        // After the samples above: a poll at the deadline tick still sees status.
        if self.flash.deadline().is_some_and(|due| due <= at) {
            self.memory
                .settle_flash(&mut self.flash, &self.config.profile, at);
        }
        if reset || host_reset {
            self.reset(at, host_reset);
        }
        let mut port = MainPort {
            tracing: PhantomData::<P>,
            exec,
            model: self.config.model,
            instruction_address: 0,
            board: &mut self.board,
            rtc: &mut self.rtc,
            off: &mut self.off,
            flash: &mut self.flash,
            profile: self.config.profile,
            memory: &mut self.memory,
            mcu: &mut self.mcu,
            link: self.link.as_deref_mut(),
            prior,
            data,
            sound: &mut self.sound,
            audio: &mut self.audio,
        };
        port.commit_abandoned(at);
        let cpu_scope = hooks.scope(Stage::Tlcs900);
        let mut retired = 0_u64;
        loop {
            // Each transition can start at most one beat. Earlier
            // transitions at this tick may have changed instruction origin.
            port.instruction_address = self.cpu.instruction_address();
            match mcu::advance(&mut self.cpu, &mut port, at + 1) {
                Ok(Stop::Pending | Stop::Bound) => break,
                Ok(Stop::InvalidTiming | Stop::Unspecified) => return Err("NGP main bus timing"),
                Err(mcu::Fault::ReservedDma(_)) => return Err("TMP95C061 reserved DMA mode"),
                Err(mcu::Fault::ReservedStandby) => return Err("TMP95C061 reserved standby"),
                Err(_) => return Err("NGP main slot boundary"),
                Ok(Stop::Retired) => {
                    retired += 1;
                    hle::dispatch(&mut self.cpu, &mut self.hle, &mut port, &self.config, at);
                }
                Ok(_) => {
                    hle::dispatch(&mut self.cpu, &mut self.hle, &mut port, &self.config, at);
                }
            }
        }
        drop(cpu_scope);
        if let Some(link) = &mut self.link {
            self.mcu.poll_link(link, self.board.io[0] != 0);
        }
        hooks.work(Stage::Tlcs900, retired);
        self.off
            .observe(self.mcu.stopped(), self.cpu.registers().pc, at);
        self.step_sound::<X, P>(exec, at, pins, zdata);
        self.mcu
            .settle_wake(&mut self.cpu, at)
            .map_err(|_| "NGP wake boundary")
    }

    /// Apply the raster event at `at`: finish and emit a line, or start the next.
    fn advance_video(&mut self, hooks: impl Hooks, at: u64) {
        let frame = &mut self.frame;
        let mut drawn = 0_u64;
        let scope = hooks.scope(Stage::K2geRender);
        self.board.kge.advance(
            self.config.model.kind(),
            self.memory.video.bytes(),
            at,
            &mut |line, pixels| {
                drawn += 1;
                frame.line(line, pixels);
            },
        );
        drop(scope);
        hooks.work(Stage::K2geRender, drawn);
        board::pins(&self.board.kge, &mut self.mcu);
    }

    /// Reset the board. The watchdog takes the reset vector. The host's reset,
    /// which no Pocket button gives, starts as a launch does, so a console that
    /// has run keeps its settings. It wins over a watchdog reset at the same
    /// tick.
    fn reset(&mut self, at: u64, host: bool) {
        let b = &mut self.board;
        let end = b.beat.as_mut().map_or(at, |beat| {
            beat.abandoned = true;
            beat.end
        });
        let release = end.max(at.saturating_add(RESET_HOLD));
        self.mcu = Mcu::reset_at(at);
        self.cpu = if host {
            start_cpu(&self.config, &self.memory, &mut self.mcu, release)
        } else {
            Cpu::power_on(release, 4)
        };
        self.mcu.power_pin(b.power, false);
        // The battery domain keeps its alarm, so a held line stays high across reset.
        self.mcu.pin(Source::Int0, self.rtc.line());
        self.off = Off::new();
        self.hle = Hle::new();
        b.selects = board::Selects::new();
        if let Some(link) = &mut self.link {
            link.reset();
            if b.io[0] != 0 {
                link.rts(at, false);
            }
        }
        b.io = [0; 6];
        assert!(self.memory.video.write(0x7e2, &[0]));
        b.gate(&mut self.mcu, &mut self.sound, 0xaa, at);
    }
}
