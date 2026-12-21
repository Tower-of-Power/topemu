// SPDX-License-Identifier: MPL-2.0
//! Super Game Boy / Super Game Boy 2 — ICD2-N / ICD2-R, SGB-CPU 01 / CPU SGB2.
//! X9-SNES-SGB. Part of #953. Part of #651.
//!
//! # Used in
//!
//! - **SGB1 (1994).** Nintendo Super NES / Super Famicom adapter, boards
//!   SGB-N-10 and SGB-R-10. The host supplies the master clock. The adapter
//!   contains a 256 KiB SNES program ROM, the ICD2, a DMG-derived Game Boy
//!   `SoC` and a Game Boy cartridge socket. Stock SNES ROM identities are
//!   Japan v1.0, Japan/USA v1.1 and World v1.2. \[2]\[4]\[5]\[9]
//! - **SGB2 (1998).** Japan-only SHVC-SGB2-01. The adapter has a 512 KiB
//!   SYS-SGB2-10 SNES program ROM (v1.0 role), CPU SGB2, ICD2, a dedicated
//!   crystal and a serial link socket. The clock contract also defines
//!   timing for an SGB2 composed with a PAL host. \[2]\[4]\[7]\[9]
//!
//! # Overview
//!
//! The S-CPU runs the adapter's SNES BIOS through the normal SNES bus. The
//! embedded SM83 boots from a separate 256-byte boot ROM and runs the inserted
//! GB cartridge. ICD2 exposes the GB's LCD shades and JOYP packets to the
//! S-CPU and sends SNES controller bits back to JOYP. The BIOS copies rows
//! through SNES WRAM and updates S-PPU display memory. Game Boy audio travels
//! through stereo cartridge pins to the console's analog output stage.
//! SGB1 divides SNES MCK. SGB2 divides its own 20,971,520 Hz oscillator,
//! delivering 4,194,304 GB T-cycles per second at the stock divide-by-five
//! setting. \[1]\[2]\[5]\[7]\[10] (consensus).
//!
//! # Register / port map
//!
//! ```text
//! SNES banks      Offset(s)    Owner
//! 00–3F,80–BF     6000–7FFF    ICD2 aperture; 6800–6FFF is a hole
//! 00–7D,80–FF     8000–FFFF    SNES BIOS
//! 40–7D,C0–FF     0000–7FFF    SNES BIOS lower mirrors
//! 7E–7F           0000–FFFF    Console WRAM
//!
//! Canonical  R/W   Meaning
//! 6000       R     D7..3 character row, D2 zero, D1..0 write bank
//! 6001       W     D1..0 read bank; every write rewinds read cursor
//! 6002       R     D0 packet ready, D7..1 zero; polling is non-destructive
//! 6003       W     D7 run/release; D5..4 pad mode; D1..0 divider
//! 6004–6007  W     Pads 1–4, active low; D0..7 Right Left Up Down A B Select Start
//! 600F       R     ICD2 revision, baseline 21h
//! 7000–700F  R     Packet bytes 0–15; byte 0 read acknowledges ready
//! 7800–780F  R     One shared sequential row data port, modulo 512
//! ```
//!
//! # Behaviour and quirks
//!
//! 1. **Board decode and bus access.** In a ROM window, form the `LoROM`
//!    offset from the bank's low seven bits times $8000 plus the address's
//!    low 15 bits. Wrap at $40000 (SGB1) or $80000 (SGB2). This includes
//!    banks $70–$7D and $F0–$FF. $00:FFFC–FFFD fetch the SNES reset vector
//!    from ROM offsets $7FFC–$7FFD. The adapter has no SNES cartridge
//!    SRAM window. Child cartridge RAM is on the GB bus. Use ordinary
//!    SNES bus timing and MEMSEL rules. \[1]\[2]\[4]\[5]\[9]\[11] (consensus).
//!
//!    Select ICD2 only in the listed banks before decoding an offset.
//!    Within the aperture keep address bits 15–11 and 3–0 for **both**
//!    directions ($F80F). Thus e.g. $BF:67F3 writes control and $80:77F0
//!    acknowledges byte zero. Mesen2 models write aliases and ares only
//!    models the read aliases. Mesen2, ares and Fullsnes support read
//!    mirrors, including the shared $7801–$780F data port. bsnes v115
//!    limits the decode for the register and row ports. Reserved
//!    register writes have no effect. \[1]\[2]\[3]\[5] (consensus for
//!    read aliases, single-source (Mesen2) for the mirrored write baseline).
//!
//!    In the $6800–$6FFF hole use undriven SNES bus semantics (Fullsnes
//!    board map and ares cartridge manifest). Within selected ICD2 ranges
//!    drive $00 for unassigned reads, including reads of write-only ports,
//!    and drive $21 at $600F. Fullsnes describes $21 silicon with read
//!    aliases and $61 silicon with open-bus-like leakage. The board and ROM
//!    revision do not identify the leakage profile. See U-3070.
//!    \[1]\[2]\[3]\[5] (consensus emulator baseline).
//!
//!    Apply register side effects at the A-bus access timestamp for CPU
//!    and DMA. A peek views the synchronized snapshot at the current cut
//!    with neither cursor increment nor packet acknowledgement. For
//!    packet peeks expose a read-only byte view of the adapter latch.
//!    \[1]\[2]\[5]\[11] (`TopEmu` integration contract).
//!
//! 2. **LCD rows and DMA.** Maintain four banks of 512 bytes, of which
//!    bytes 0–319 are twenty tiles of sixteen bytes and bytes 320–511
//!    read as $FF. For each post-palette shade at column X and line Y,
//!    its low and high bits occupy planes 0 and 1 at offsets
//!    `16 × floor(X/8) + 2 × (Y mod 8)` and the next byte. Within each
//!    byte the leftmost pixel is bit 7. A suppressed startup pixel drives
//!    shade zero. Use the live write bank for each pixel, discard pixels
//!    outside 160×144, and update the addressed bit of each plane.
//!    Writing $6001 selects a bank and resets its shared read cursor to
//!    zero. Any alias of $7800 advances the cursor including padding,
//!    wrapping from 511 to zero within the selected bank. A fixed-source
//!    320-byte DMA read can copy a completed strip to SNES WRAM. BIOS
//!    code subsequently transfers its staged frame to S-PPU VRAM.
//!    \[1]\[2]\[4]\[5]\[10] (consensus for planar payload,
//!    padding, cursor and banking, except MAME's 320-byte cursor).
//!
//!    Use the GB adapter's ordered `Pixel`, `RowLatch`, `HSync`,
//!    `VSync` and `LcdEnable` events. Store pixels as delivered. `RowLatch`
//!    reports the completed line and its pixel count. At `HSync` report
//!    the new line with its low three bits masked off and advance the
//!    write bank modulo four at lines 8, 16, …, 144, once per boundary.
//!    `VSync` resets the reported line to zero and preserves the bank.
//!    LCD disable holds the last reported row and bank until a new
//!    frame or host reset. Preserve existing bank contents until
//!    overwritten by subsequent pixels. BIOS should read a completed
//!    bank, avoiding one actively being written. The same-bank baseline
//!    returns the bytes as of the access cut. These edges match the
//!    #951 signals and ares's line-start model. Mesen2 advances at the
//!    final pixel before `HBlank` and resets its row counter at `VBlank`
//!    entry. Fullsnes reports row $11 through `VBlank`. See U-3072.
//!    \[1]\[2]\[5]\[10] (single-source (ares) edge baseline with
//!    `TopEmu` signal semantics).
//!
//! 3. **Oscillators and phase.** $6003 D1..0 selects respectively
//!    ÷4, ÷5, ÷7 and ÷9 in both models. SGB1's incoming oscillator is
//!    the SNES master clock (nominal NTSC 236,250,000/11 Hz or PAL
//!    21,281,370 Hz). SGB2's is always 20,971,520 Hz, with 4,194,304 Hz
//!    being its rate at ÷5. A divider change therefore alters GB CPU,
//!    PPU and APU pace together. Use `SgbClock::Sgb1` for either region
//!    and `Sgb2Ntsc` or `Sgb2Pal` for the SGB2 host region. The named SNES
//!    board's APU oscillator is a separate timing concern.
//!    \[1]\[2]\[3]\[5]\[7]\[10]\[11] (consensus).
//!
//!    The #951 interface advances from a SNES-master cut into the GB
//!    reference domain, which has **four** ticks per GB T-cycle. In this
//!    grid, L is the phase limit and S the subticks per SNES master cycle.
//!    The host observes a `SgbStamp` numerator over S.
//!
//!    ```text
//!    Clock       L                         S
//!    Sgb1        1260                      4 × 1260
//!    Sgb2Ntsc    236250000 × 1260          4 × 1260 × 20971520 × 11
//!    Sgb2Pal     21281370 × 1260           4 × 1260 × 20971520
//!    ```
//!
//!    With divider d, the next running GB reference edge at host cut t
//!    has subtick numerator t × S + (L − phase) × d. Consecutive edges
//!    have spacing L × d. Phase measures progress through the current
//!    reference tick and survives live divider changes. Use the adapter
//!    for conversion and advancement. Wide integer math and its
//!    `next_edge()` preserve fractional phase. A whole-tick deadline for
//!    observing an edge uses `SgbStamp::strict_successor`, floor(stamp/S)+1,
//!    even for an integral edge. \[10]\[11] (`TopEmu` integration contract).
//!
//!    At cut T advance `SgbCoreDevice::advance_to(Time::snes_master(T), sink)`
//!    and deliver every GB event strictly before T, in timestamp and
//!    emission order. Run host reads/writes at T against that prefix.
//!    Host events at T, including a divider or pad write, precede a tied
//!    GB edge, which is consumed on the next advance past T. Use this
//!    barrier for CPU/DMA accesses, external inputs and save/stop cuts
//!    in both Play and Exact. Audio publication requires chronological
//!    merge with existing S-DSP holds and output sample boundaries.
//!    Ordinary SNES scheduling continues during GB reset.
//!
//!    A stop in the S-APU domain can lie between SNES master ticks.
//!    Use the same exclusive rule there, including GB edges between
//!    the preceding whole master tick and the exact stop. If the
//!    board's APU/master ratio is r/s, scale both L and S by r.
//!    A master tick then spans S × r units and an APU tick S × s
//!    units. From the current cut, subtract the delay from the
//!    elapsed units, saturate at zero and divide by the period
//!    rounding up to count edges. Retain the fraction of the next
//!    edge at the stop in the composing state. Integer phase updates
//!    remain exact because S is divisible by every d. Use relative
//!    differences or integer/fraction pairs to avoid large absolute
//!    intermediate products. The existing `advance_to` takes whole
//!    master cuts; Stage 2 needs a composition entry that extends
//!    this exclusive rule to fractional cuts and validates the
//!    saved phase there. Keep the standalone adapter format and its
//!    whole-master contract. At a GB/S-DSP tie, close any ending PCM
//!    interval first and use a stable event order for the next hold
//!    (S-DSP then GB). \[10]\[11]\[12]\[13] (`TopEmu` integration contract).
//!
//! 4. **Cold start and reset.** At console power-on, construct the
//!    verified ROM pair and GB cartridge with the configured seed. Both
//!    cuts start at zero. The S-CPU takes its normal reset sequence and
//!    the child starts held in reset. Pad latches are $FF, pad index
//!    zero, packet latch empty, cursors/line/banks zero, active row bytes
//!    zero and padding reads $FF. Use control low bits 0 from the
//!    adapter's cold state (the held divider is inert). Mesen2
//!    initializes control to $01 and active row storage to zero.
//!    ares initializes visible row storage to $FF and resets more
//!    ICD2 latches on release. The first BIOS control write selects
//!    the operational divider. \[1]\[2]\[5]\[10] (`TopEmu` cold contract).
//!
//!    Forward $6003 to `write_control` at the synchronized cut. A 1→0
//!    transition freezes the GB cut, clears phase/pending JOYP wake and
//!    emits LCD disable and silence. A 0→1 transition resets the GB
//!    components at the existing GB cut with the same seed, remaps
//!    its boot ROM, clears the partial row and packet receiver, selects
//!    pad index zero and schedules the first new GB edge at that cut.
//!    Retain the mounted game, child durable RAM, pad latches and the
//!    host's row banks/cursor across such a GB-only reset. Repeated
//!    writes with D7 high affect control fields without restarting
//!    the GB. On console hardware reset, synchronize to the reset
//!    timestamp, restore the cold host ICD2 state and hold the child
//!    in reset. Reset the child-facing pads to $FF and clear the exposed
//!    packet state. Keep scheduler time monotonic and let the next BIOS
//!    release restart the GB from firmware. If the GB adapter needs a
//!    console-reset entry point to clear its receiver while held,
//!    retain its state validation and durable blocks. Physical reset
//!    domains and power-up values are open in U-3071.
//!    \[1]\[2]\[3]\[5]\[10]\[13] (`TopEmu` reset contract).
//!
//! 5. **Packets and pads.** The receiver sees writes to JOYP D5..4.
//!    $00 arms a packet. Alternate $30 idle with a $20 zero or $10 one,
//!    sending the sixteen bytes least significant bit first within
//!    each byte. Follow the last byte with idle and a zero stop pulse.
//!    Once accepted, $6002 reads 1, bytes are visible at $7000–$700F,
//!    and the next real read of byte zero clears ready while leaving
//!    packet bytes available. The next reception replaces bytes in the
//!    same receive store as each byte completes. `SgbCoreDevice` owns
//!    the partial shifter, latch, ready flag and pad state. Route $6002,
//!    $7000–$700F and $6004–$6007 to its `packet_ready`,
//!    `read_packet_byte` and `write_pad` boundary. A `Packet` event
//!    is useful for tracing. The BIOS polls the latch. bsnes v115
//!    instead provides a software queue popped by $6002 reads.
//!    See U-3073 for overlapping reception and polling.
//!    \[1]\[2]\[3]\[4]\[5]\[6]\[10] (consensus for valid packets and
//!    acknowledgement apart from the queued model, `TopEmu` single-latch
//!    contract for partial packets).
//!
//!    $6003 D5..4 values 0, 1 and 3 select one, two or four pads;
//!    baseline value 2 also selects four pads pending U-3073. A mode
//!    write masks the current zero-based player by player-count minus
//!    one. A rising P15 advances the masked index. With both selects
//!    high sense is $F minus the zero-based index. With a select
//!    low, sense is the selected pad's direction or action nibble
//!    (both low ANDs the nibbles). SNES input comes through the BIOS
//!    reading the console controllers and writing the ICD2 latches.
//!    SGB2 serial activity uses the GB serial pins and is independent
//!    of SNES multiplayer. \[1]\[2]\[5]\[6]\[8]\[10] (consensus for
//!    documented modes, single-source (Mesen2) for reserved mode 2).
//!
//! 6. **BIOS commands and transfers.** The child boot ROM transmits six
//!    header packets carrying the GB cartridge header $0104–$014F with
//!    framing bytes. The BIOS uses this to admit enhancements. The
//!    normal game header uses SGB flag $03 and old licensee $33. The
//!    first command packet's byte zero is (opcode << 3) | packet count
//!    (1–7, including the first); continuation packets provide sixteen
//!    payload bytes apiece. The SNES program assembles and executes
//!    these commands through its normal CPU, WRAM, PPU and APU paths.
//!    ICD2 handles pin-level transport even when the BIOS ignores an
//!    opcode or disables enhancements. \[1]\[2]\[5]\[6]\[8]\[10]
//!    (official command protocol and consensus ownership). Pan Docs
//!    reports real hardware reception of pulses and idle gaps as short
//!    as two GB M-cycles (hw-measured, sgb-speedtest). Use the longer
//!    timings below for the nominal test packets. \[6]
//!
//!    - **Palettes.** $00–$03 (PAL01, PAL23, PAL03, PAL12) apply
//!      paired RGB555 palettes with shared colour zero. $0B `PAL_TRN`
//!      loads 512 four-colour system palettes from 4 KiB of video
//!      transfer data. $0A `PAL_SET` selects four palette IDs (LE
//!      words bytes 1–8) and can select an attribute file (byte 9 D7,
//!      index D5..0) and cancel the window mask (D6). \[6]\[8]
//!    - **Attributes.** A 20×18 grid selects palettes per GB tile.
//!      $04 `ATTR_BLK` applies rectangle interior, outline and exterior
//!      via six-byte records. $05 `ATTR_LIN` paints horizontal or
//!      vertical lines in record order. $06 `ATTR_DIV` selects a
//!      division row or column and three palettes. $07 `ATTR_CHR`
//!      writes a sequential row- or column-major run of packed
//!      two-bit attributes, most significant pair first. $15
//!      `ATTR_TRN` loads 45 files (90 bytes per file, five per tile
//!      row, 4,050 bytes in the 4 KiB transfer). $16 `ATTR_SET` selects
//!      a file using byte 1 D5..0 and optionally clears the mask
//!      with D6. \[6]\[8]
//!    - **Border.** $13 `CHR_TRN` loads a 4 KiB half of the 4bpp tile
//!      set (128 × 32 bytes). Byte 1 D0 selects tiles $00–$7F
//!      or $80–$FF. $14 `PCT_TRN` supplies the 32×28 visible tile map,
//!      extra row at $700–$73F and RGB555 border palettes 4–6 at
//!      $800–$85F within the transferred block. The 256×224 presentation
//!      surrounds the centred 160×144 window. \[6]\[8]
//!    - **Sound and input.** $08 SOUND selects BIOS effects and
//!      scores via the SNES sound subsystem. $09 `SOU_TRN` carries a
//!      4 KiB stream of little-endian lengths, ARAM addresses and
//!      data, terminated by zero length and an SPC700 entry address.
//!      Its firmware-mediated upload goes through the SNES APU
//!      ports. Nintendo documents six frames for `SOU_TRN` completion
//!      and a five-packet initialization sequence in chapter 6 §5.3.
//!      $11 `MLT_REQ` asks the BIOS to set the corresponding
//!      pad-count field in $6003, preserving run and divider. \[6]\[8]
//!    - **Mask and data.** $17 `MASK_EN` byte 1 D1..0 selects normal,
//!      freeze, black or shared colour zero for the GB window. An
//!      active mask leaves GB execution and ICD2 capture running.
//!      $0F `DATA_SND` sends 1–11 inline bytes to the supplied
//!      24-bit SNES RAM address. $10 `DATA_TRN` uses the video
//!      transfer path for a 4 KiB RAM payload. BIOS-specific
//!      destination checks, side effects and execution timing
//!      come from running the admitted firmware. \[6]\[8]
//!
//!    For bulk transfers, place 256 unsigned GB tiles in display order
//!    (20 per character row), with LCD on, BGP=$E4, zero scrolling
//!    and no overlapping sprites. The first 4,096 bytes reconstructed
//!    from the displayed tile stream are the payload. This is pixel
//!    capture through $6001/$7800 and ordinary SNES traffic. There is
//!    no ICD2 bulk-data port. Keep the source image stable for the
//!    BIOS capture window. Pan Docs reports a next-frame start and up
//!    to five subsequent frames of generic transfer activity. Command
//!    observations here describe the bytes and effects to look for,
//!    while LLE runs the actual BIOS for revision-specific sequencing.
//!    \[5]\[6]\[8] (official display-transfer protocol and
//!    single-source (Pan Docs) for the frame window).
//!
//! 7. **Audio composition.** GB SO1/SO2 route to cartridge pins 31
//!    (SOUND-L) and 62 (SOUND-R), then to the board analog mixer with
//!    S-DSP output. Observe the console output mute at that mixer.
//!    `SOUND` and `SOU_TRN` feed SNES sound software through the BIOS;
//!    the cartridge stereo feed works independently of these commands.
//!    \[1]\[3]\[5]\[6]\[10] (consensus route, single-source (Fullsnes)
//!    for the board mute path).
//!
//!    Receive timestamped `SgbSignal::Audio` holds. Use
//!    `SgbCoreDevice::audio()` to initialize or verify the held level
//!    after mounting/restoring. `None` supplies zero. For each channel
//!    of the stereo pair sum the four routed signed `PsgStems.channels`
//!    levels plus `vin` (zero here) and multiply by the corresponding
//!    `volumes` and nominal scale 64 (the standalone GB level scale).
//!    Apply the console output gate to the GB level and use the existing
//!    gated S-DSP stream. Keep each held source distinct until summation.
//!    Integrate the wide signed sum over the SNES mixer's canonical
//!    48 kHz intervals with exact integer interval weights, preserving
//!    the SGB stamp fractions and existing S-APU clock ratio. Close an
//!    interval before applying a level change at its ending boundary.
//!    Divide by interval width toward zero and saturate the final stereo
//!    output to i16. Keep interval arithmetic bounded independently
//!    of absolute emulated time, using wide accumulators if the common
//!    denominator requires them. This is the deterministic nominal
//!    mix for Stage 2. Analog gain, filtering and board-dependent mute
//!    transients are unknown (U-3074). \[5]\[10]\[12] (`TopEmu` integer
//!    projection contract, `#![deny(clippy::float_arithmetic)]`).
//!
//! 8. **Boot admission, state and identity.** Match normalized BIOS
//!    byte count and hash against the four SNES inventory roles.
//!    Verify the matching 256-byte GB boot role (`gb-sgb` or `gb-sgb2`)
//!    via the Game Boy boot resolver. Missing or wrong-role stock media
//!    is a typed boot error before either side powers on. The named
//!    stock SNES ROM images are distinct from ares's combined ROM and
//!    boot-firmware database entries. Treat the SNES ROM, GB boot ROM
//!    and GB game ROM as immutable mounts. Bind the SNES firmware
//!    role, normalized size and digest, SNES board and seed, mapper
//!    model, IPL identity and `SgbCoreDevice::identity()` to the SNES
//!    composition fingerprint and portable identity checks. The child
//!    identity binds boot role/class/digest, GB profile, GB game image
//!    and configuration, seed and clock. Test stubs use a distinct
//!    identity and a fixture-only entry point. User battery contents
//!    are mutable state. \[1]\[2]\[4]\[9]\[10]\[13] (D6 `TopEmu` contract).
//!
//!    Save one atomic SNES cut with `SgbScalars` nested in the optional
//!    SNES SGB state. It contains GB continuations, both cursors, phase,
//!    divider, run state, JOYP/packet receiver, partial LCD row and
//!    pending JOYP wake. Bind `SgbConfig` through the immutable mount.
//!    Store host ICD2 raster/bank/cursor state and volatile row storage,
//!    plus mixer holds and the in-flight mix interval. Use the adapter's
//!    Stateful block interface for child WRAM, HRAM, VRAM and OAM
//!    (volatile) and optional cartridge RAM (preserve its existing
//!    class, durable for battery-backed RAM). Map their standalone IDs
//!    to distinct SNES IDs at the composition boundary. Validate the
//!    child cut against the exact SNES composition cut, the GB internals
//!    against their GB cut and all block identities/extents before
//!    installing scalars and memory. Restore audio and pending signal
//!    state without replaying prior pin edges. `GBSG` v1 is the
//!    standalone device layout. The composing SNES owns the portable
//!    version bump and tests when its state structure changes.
//!    \[10]\[11]\[12]\[13] (`TopEmu` state contract).
//!
//!    Stage 2 reservations against post-8C main `a0a1f237c284` are
//!    `Mapper::Sgb` identities 0x80/0x81 for SGB1/SGB2 respectively
//!    and `Scalars` tag 39. In the SNES `MemId` namespace reserve keys
//!    29–34 for ICD2 rows, child WRAM, HRAM, VRAM, OAM and optional
//!    cart RAM, respectively. In `top_host_api::debug::snes` reserve
//!    `SourceId(26)` and `AddressSpace(38..=44)` for child logical
//!    bus, child ROM, WRAM, HRAM, VRAM, OAM and cart RAM in that order.
//!    Expose ICD2 access through the SNES logical bus. The pinned base's
//!    last occupied SNES scalar tag is 38, XBAND SRAM is key 27,
//!    and its last SNES debug address space is 37. Append new layout
//!    identities in Stage 2 under the normal schema and standalone-ID
//!    policy. \[13] (`TopEmu` contract).
//!
//! # Known unknowns
//!
//! - [U-3070](../../../../../docs/unknowns/U-3070-snes-sgb-icd2-decode.md)
//!   covers ICD2 revision signature, mirrors and unused reads.
//! - [U-3071](../../../../../docs/unknowns/U-3071-snes-sgb-reset-phase.md)
//!   covers physical reset retention and divider transition phase.
//! - [U-3072](../../../../../docs/unknowns/U-3072-snes-sgb-lcd-row-timing.md)
//!   covers LCD edge timing, disabled display and active-bank access.
//! - [U-3073](../../../../../docs/unknowns/U-3073-snes-sgb-packet-pad-races.md)
//!   covers packet overwrite/acknowledgement races and reserved pad mode.
//! - [U-3074](../../../../../docs/unknowns/U-3074-snes-sgb-audio-pins.md)
//!   covers cartridge audio gain, coupling and mute response.
//!
//! Sibling GB-side ICD2 unknowns:
//! - [U-2072](../../../../../docs/unknowns/U-2072-gb-sgb-icd2-register-decode-and-revisions.md)
//!   covers ICD2 partial address decode, `$600F` revisions and `$6000`/`$7000` edges.
//! - [U-2073](../../../../../docs/unknowns/U-2073-gb-sgb-icd2-clock-divider-and-reset-phase.md)
//!   covers ICD2 clock-divider live switching and reset phase on the GB side.
//! - [U-2074](../../../../../docs/unknowns/U-2074-gb-sgb-icd2-row-buffer-and-lcd-edge-timing.md)
//!   covers ICD2 LCD pin sync edges and row-buffer boundaries.
//! - [U-2075](../../../../../docs/unknowns/U-2075-gb-sgb-packet-mlt-edge-cases-and-analog-audio.md)
//!   covers malformed `JOYP` packet edge cases, `MLT_REQ` code 2 and analog audio.
//!
//! # References
//!
//! 1. `SourMesen`, [Mesen2 at 20ba206cef5ba207c21203176d02cb9f43dda9fb](https://github.com/SourMesen/Mesen2/tree/20ba206cef5ba207c21203176d02cb9f43dda9fb).
//!    `Core/SNES/Coprocessors/SGB/SuperGameboy.cpp:18–139,141–205,251–322,369–397`,
//!    `Core/Gameboy/GbPpu.cpp:168–198,212–233,499–508`,
//!    `Core/SNES/BaseCartridge.cpp:566–568,699–715`,
//!    `Core/Shared/FirmwareHelper.h:208–227`. The local `mesen-for-ai`
//!    checkout has no Mesen2 C++ sources. The pinned upstream files
//!    provided the source evidence.
//! 2. ares, [author's mirror at f14ca4059b788e1f8e57ccafa98d70b0bdfcb558](https://github.com/paulomanrique/ares-for-ai/tree/f14ca4059b788e1f8e57ccafa98d70b0bdfcb558).
//!    `ares/sfc/coprocessor/icd/io.cpp:1–78`; `interface.cpp:1–95`,
//!    `icd.cpp:9–19,36–85` and `serialization.cpp:1–30` in the same ICD
//!    directory. `mia/Database/Super Famicom Boards.bml:106–113,567–575`,
//!    `mia/Database/Super Famicom.bml:1467–1504`,
//!    `mia/medium/super-famicom.cpp:36–95,360–371`.
//! 3. Near, [bsnes v115 at 8e80d2f8a43e34a82931e25143b279e5fbcfaedc](https://github.com/bsnes-emu/bsnes/tree/8e80d2f8a43e34a82931e25143b279e5fbcfaedc).
//!    Under `bsnes/sfc/coprocessor/icd/`, `io.cpp:1–80`,
//!    `interface.cpp:1–105`, `icd.cpp:11–27,39–43,60–101`.
//! 4. MAME [mame0289, f34f02505e32c1993c6a782b6814232cbfc74e36](https://github.com/mamedev/mame/tree/f34f02505e32c1993c6a782b6814232cbfc74e36).
//!    `hash/snes.xml:27102–27212,67881–67891`,
//!    `src/devices/bus/snes/sgb.cpp:65–97,151–181,196–331`.
//!    Software list corroborates board and ROM facts. The device's stub
//!    JOYP and packet paths limit its use as a timing reference.
//! 5. Martin Korth, [Fullsnes, SGB / ICD2 I/O map](https://patrickjohnston.org/ASM/ROM%20data/snestek.htm#snescartsupergameboy)
//!    and [SNES cartridge slot pinout](https://patrickjohnston.org/ASM/ROM%20data/snestek.htm#snescartridgeslotpinouts).
//!    Mirror HTML `snestek.htm:2003–2023,8335–8470,14930–14980`,
//!    SHA-256 `2a924cd1e4ff568849ab7311e03986aef5e78915777bc8e2d326a51df4bff7b3`.
//! 6. gbdev, [Pan Docs at 728441ad545534989550d3f6c39782af43800b3b](https://github.com/gbdev/pandocs/tree/728441ad545534989550d3f6c39782af43800b3b/src).
//!    `src/SGB_Command_Packet.md:1–59`, `src/SGB_Unlocking.md:1–44`,
//!    `src/SGB_Command_Palettes.md:1–99`, `src/SGB_Command_Attribute.md:1–145`,
//!    `src/SGB_Command_Border.md:1–84`, `src/SGB_Command_Sound.md:1–167`,
//!    `src/SGB_Command_Multiplayer.md:1–49`,
//!    `src/SGB_Command_System.md:1–33,74–119`, `src/SGB_VRAM_Transfer.md:1–43`.
//! 7. Gekkio, [GB Complete Technical Reference at 8a7a0128e6cf3ca59cdfdf802d08cf9c53c01d21](https://github.com/Gekkio/gb-ctr/tree/8a7a0128e6cf3ca59cdfdf802d08cf9c53c01d21),
//!    `chapter/console/clocks.typ:14–23` (oscillator and T-cycle).
//! 8. Nintendo, [Game Boy Programming Manual](https://manuals.plus/m/f1464942f931a9f2cbe177d3b26bdcdc063612ed124920912038b357e1efa91f.pdf),
//!    chapter 6, pp. 138–180, including p. 162 for `SOU_TRN`, and chapter 7.
//! 9. SuperFamicom.org, ROM Information for [Super Game Boy](https://superfamicom.org/info/super-game-boy)
//!    and [Super Game Boy 2](https://superfamicom.org/info/super-game-boy-2).
//!    Matched all SHA-1s and lengths to MAME's pinned catalogue. SHA-256
//!    values are published metadata for those matching images.
//!    `TopEmu` `corpus/firmware/snes-inventory.toml`, roles
//!    `snes-sgb1-v10`, `snes-sgb1-v11`, `snes-sgb1-v12`, `snes-sgb2-v10`.
//! 10. `TopEmu` #780/#951, `crates/top-core/src/gb/sgb.rs:68–106,428–454,620–705,729–835,837–1125,1146–1299`,
//!     `crates/top-core/src/gb/boot.rs:438–499`,
//!     `crates/top-core/src/gb/mod.rs:1532–1580,2084–2134`,
//!     `crates/top-core/src/gb/state.rs:374–402`,
//!     `crates/top-time/src/lib.rs:827–848`,
//!     `firmware/gb-boot/README.md:18–30` and ADR-0025 §9.
//! 11. `TopEmu` SNES bus/timebase, `crates/top-core/src/snes/board.rs:67–107`,
//!     `crates/top-core/src/snes/cart.rs:473–530`,
//!     `crates/top-core/src/snes/sys.rs:751–820`, `crates/top-time/src/snes.rs:10–76`.
//! 12. `TopEmu` audio, `crates/top-core/src/lib.rs:9`,
//!     `crates/top-gb-apu/src/lib.rs:982–995,1225–1264`,
//!     `crates/top-core/src/gb/state.rs:123–162`,
//!     `crates/top-core/src/snes/audio.rs:18–87`,
//!     `crates/top-audio/src/snes.rs:7–85`.
//! 13. `TopEmu` [#953](https://github.com/Tower-of-Power/topemu/issues/953)
//!     and [#651](https://github.com/Tower-of-Power/topemu/issues/651),
//!     post-8C main `a0a1f237c284d8be4a76833c4bc0ddaeceeeab0b`,
//!     `crates/top-cart/src/snes/mod.rs:681–718`,
//!     `crates/top-core/src/snes/machine.rs:90–128`,
//!     `crates/top-core/src/snes/state.rs:1897–2017,2195–2271`,
//!     `crates/top-core/src/snes/xband.rs:439–443`,
//!     `crates/top-host-api/src/debug.rs:2852–2916`.
//! 14. Snes9x [1.63 user documentation](https://github.com/snes9xgit/snes9x/blob/921f9f7b83660eb44ad263022a57a4a029057c37/unix/docs/readme_unix.html).
//!     Black-box comparison only. No binary observations or source
//!     behaviour from Snes9x establish any part of this contract.
//!
//! ## Fixture list
//!
//! These are requirements for Stage 2 fixtures, using project-authored
//! S-CPU and SM83 test programs, generated tile patterns and optional
//! synthetic battery data. Make the test-only mount accept a manifest
//! with the expected fixture hashes and sizes, plus `BootSource::TestStub`
//! for the 256-byte GB bootstrap. The GB fixture can unmap the stub and
//! jump into the synthetic cartridge. The SNES test program services
//! the ICD2 through the normal cartridge bus. Any command interpretation
//! in a test program serves only as a witness to transport and integration.
//! The ICD2 model and retail mount both execute ordinary hardware paths.
//!
//! 1. **ROM mirrors and admission.** Fill each 32 KiB bank with its
//!    distinct index, apart from the generated program/vector. With
//!    the 256 KiB fixture, $07:8000 → 7, $08:8000 → 0 and
//!    $FF:0000 → 7. With the 512 KiB fixture, $0F:8000 → 15,
//!    $10:8000 → 0 and $FF:0000 → 15. Read the vector mirror at
//!    $80:FFFC and check main WRAM at $7E:6000. Verify $BF:67F3
//!    drives control and $00:6800 preserves a primed open bus.
//!    Reject missing/incorrect-role firmware and a wrong digest even
//!    with the correct size. Verify that changing the fixture boot
//!    image, game, SNES ROM or selected board changes identity.
//! 2. **Packets and pads.** The SM83 sends a synthetic $89,$01 `MLT_REQ`
//!    packet with zero fill and an LSB-first asymmetric marker in an
//!    ignored byte. Use 5 M-cycles for pulses and 15 for idle. A bad
//!    one stop after a fresh start leaves ready low. For a valid
//!    retry, two $6002 reads return 1, a byte-zero peek and a real
//!    byte-one read retain ready, and a $80:77F0 read returns $89
//!    and clears ready. The S-CPU witness writes $91 to $6003 and
//!    $FE/$DF to $6004/$6005. Test direction sense $E on pad 1,
//!    action sense $D on pad 2 and ID order $F,$E,$F on successive
//!    polls starting with index zero. Check four-pad cycling to $C
//!    and one-pad clamp. Use $A5 as the ignored marker. Include a
//!    two-packet `ATTR_BLK` whose third record straddles the boundary. Compare the 15 + 16 assembled
//!    bytes and detect premature execution in the SNES witness.
//! 3. **LCD and bulk transfer.** Emit shades 0,1,2,3,0,1,2,3 in
//!    the first eight pixels of line 0. Expect $55,$33 at bank 0
//!    offsets 0,1, $6000=$09 after `HSync` for line 8, and a new bank
//!    at each eight-line boundary. Use $6001 to reselect bank 0,
//!    verify a peek preserves the cursor, and read 513 bytes via
//!    $7800 and its aliases. Expect 320 planar bytes, 192 $FF bytes
//!    and then $55 again. Use fixed-source SNES DMA to $2180 to
//!    copy one complete strip to WRAM. For bulk tests display tiles
//!    0–255 using a generated payload byte at offset i of
//!    (i XOR (i >> 8)) mod 256, unscrolled with BGP=$E4. The SNES
//!    witness receives all 4,096 bytes in order, even while holding a
//!    previously drawn GB window on the S-PPU. Change one displayed
//!    shade and expect the corresponding two plane bits to reflect it.
//! 4. **Command witnesses.** Send PAL01/23/03/12 with colour zero
//!    $001F and distinct nonzero entries. The SNES witness copies
//!    the expected entries to CGRAM. Exercise `PAL_TRN/PAL_SET`
//!    (indices 0, 1, 255, 511), then `ATTR_BLK`, `ATTR_LIN`, `ATTR_DIV`
//!    and `ATTR_CHR` (write palette values 0,1,2,3 across a row
//!    boundary). Inspect the witness's tile palette selections.
//!    Load `ATTR_TRN` with distinguishable files 0 and 44 and select
//!    either file with `ATTR_SET/PAL_SET`, including cancel-mask flags.
//!    Exercise `CHR_TRN` twice with D0=0/1 and different payloads,
//!    then `PCT_TRN` with an asymmetric tile map and colours. Observe
//!    the witness's separate VRAM half writes and border CGRAM
//!    entries. Exercise `MASK_EN` 0/1/2/3 and assert resumed, held,
//!    black and shared-colour window endpoints while capture
//!    continues. Send an 11-byte `DATA_SND` and a 4 KiB `DATA_TRN` to
//!    distinct $7F scratch addresses. Observe exact bytes and
//!    unchanged sentinels. Send SOUND with distinct effect IDs and
//!    `SOU_TRN` with a short data record plus a zero-size terminator.
//!    Observe the SNES witness's APU port traffic and payload in
//!    synthetic SPC700 ARAM. For `DATA_SND` write $80–$8A to
//!    $7F:0100 and for `DATA_TRN` use the generated block at $7F:2000.
//!    For `SOU_TRN` use the record (length 3, destination $2B00,
//!    payload $11,$22,$33), followed by (length 0, entry $0400).
//!    Stock BIOS behaviour requires the owner run under fixture 7.
//! 5. **Timing, reset and restoration.** With SGB1 release at master
//!    100 using $81, advance to 105 and observe four GB reference
//!    edges at 100, 101¼, 102½ and 103¾. The edge at 105 is pending.
//!    A $83 write at 105 preserves that edge and yields the next time
//!    107¼. Separately change from ÷5 to ÷9 at 101 and expect the
//!    next edge at 101 + 9/20. Verify all four divider spacings on
//!    both regions and SGB2's exact NTSC/PAL periods from L × d / S,
//!    with an independent rational oracle. Compare one advance with
//!    split advances over equal boundaries, including an APU-only cut
//!    between a fractional GB edge and the next master edge. Verify
//!    the GB cut and phase upon restore. Save/restore mid-packet,
//!    mid-row read and mid-audio interval, compare later packets,
//!    rows, audio and cuts in Play and Exact, and verify a mismatched
//!    identity or config leaves the current composition intact.
//!    Clear run and verify silence and stationary GB time, then
//!    release and check ROM entry, unchanged optional battery RAM
//!    and reset of the packet receiver. Repeat with console reset.
//! 6. **Audio.** Route only one synthetic GB DAC to the left output
//!    with volume 2 and held level +3, then to the right with volume
//!    1 and held level −2. Expected GB holds are [+384,0] and
//!    [0,−128]. Pair the first and second holds over equal halves
//!    of one 48 kHz interval with S-DSP held at [+100,−100].
//!    Expect [+292,−164], signed division toward zero and the same
//!    sample after save/restore across the fractional transition.
//!    Exercise the output mute, $6003 reset-to-silence and final saturation.
//! 7. **Owner acceptance.** Start each admitted firmware pair, then
//!    run a user-supplied GB game that transmits a border and
//!    palettes. Record sizes/digests, board, control writes, packet
//!    acknowledgements, row DMA, CGRAM and border outcome. Hold `SOU_TRN`
//!    data for the documented processing window when testing sound. Compare
//!    A/V and pad paths and repeat after restoring a mid-transfer
//!    snapshot. This is the consolidated epic check with retail
//!    media supplied locally by the owner.

use alloc::{boxed::Box, vec};
use sha1::Sha1;
use sha2::{Digest, Sha256};
use top_audio::{SnesMixer, SnesSample};
use top_bus::av::SourceId;
use top_cart::snes::{
    Mapper, SgbBiosError, SgbBiosInput, SgbBiosSpec, SgbModel, VerifiedSgbBios,
    verify_sgb_bios_with_hasher, verify_stock_sgb_bios_with_hasher,
};
use top_gb_apu::PsgStems;
use top_state::{MemBlock, MemClass, MemId, StateError, Stateful, pod_struct};
use top_time::{DomainId, Time};

use crate::{
    gb::{
        BootSource, GbPowerOnError,
        sgb::{
            SgbClock, SgbConfig, SgbCoreDevice, SgbScalars as GbSgbScalars, SgbSignal, SgbSink,
            SgbStamp,
        },
    },
    snes::{Board, audio::AudioClock},
};

/// Pre-allocated SNES `MemId` key `29` for the volatile ICD2 4×320-byte row buffer.
pub const SGB_ROW_BUFFER_MEM_ID: MemId = MemId {
    path: [0; 4],
    key: 29,
};
/// Pre-allocated SNES `MemId` key `30` for child Game Boy WRAM (volatile).
pub const SGB_GB_WRAM_MEM_ID: MemId = MemId {
    path: [0; 4],
    key: 30,
};
/// Pre-allocated SNES `MemId` key `31` for child Game Boy HRAM (volatile).
pub const SGB_GB_HRAM_MEM_ID: MemId = MemId {
    path: [0; 4],
    key: 31,
};
/// Pre-allocated SNES `MemId` key `32` for child Game Boy VRAM (volatile).
pub const SGB_GB_VRAM_MEM_ID: MemId = MemId {
    path: [0; 4],
    key: 32,
};
/// Pre-allocated SNES `MemId` key `33` for child Game Boy OAM (volatile).
pub const SGB_GB_OAM_MEM_ID: MemId = MemId {
    path: [0; 4],
    key: 33,
};
/// Pre-allocated SNES `MemId` key `34` for optional child Game Boy cartridge RAM.
pub const SGB_GB_CART_RAM_MEM_ID: MemId = MemId {
    path: [0; 4],
    key: 34,
};

/// Active 2bpp planar payload bytes per ICD2 row bank (20 tiles × 16 bytes).
pub const SGB_ROW_BANK_ACTIVE_BYTES: usize = 320;
/// Full sequential read stride per ICD2 row bank (`320..511` read `$FF`).
pub const SGB_ROW_BANK_STRIDE: usize = 512;
/// Number of ICD2 character-row banks.
pub const SGB_ROW_BANKS: usize = 4;
/// Total stored volatile row-buffer bytes (`4 × 320 = 1,280`).
pub const SGB_ROW_BUFFER_BYTES: usize = SGB_ROW_BANKS * SGB_ROW_BANK_ACTIVE_BYTES;
/// Baseline ICD2 silicon revision reported at `$600F` (note 1, U-3070).
pub const ICD2_REVISION: u8 = 0x21;
/// Nominal integer gain applied to GB `PsgStems` before SNES mixing (note 7).
pub const SGB_AUDIO_NOMINAL_SCALE: i32 = 64;

const MAX_GB_AUDIO_LEVEL: u32 = 60 * 8 * 64;
const MAX_COMBINED_AUDIO_LEVEL: u128 = 32_768 + 60 * 8 * 64;

/// Typed refusal produced when constructing an SNES Super Game Boy composition fails.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SgbBootError {
    /// A `Mapper::Sgb` board requires explicit SGB composition boot (BIOS + GB boot + GB cart).
    CompositionRequired,
    /// User-supplied SNES SGB BIOS failed role, length, or digest verification.
    Bios(SgbBiosError),
    /// Embedded Game Boy boot ROM or cartridge failed admission.
    Gb(GbPowerOnError),
    /// Retail SGB boot entry point refused a fixture-only `BootSource::TestStub`.
    TestStubDisallowed,
}

/// Complete explicit Super Game Boy / Super Game Boy 2 composition input (note 8).
pub struct SgbComposition<'a> {
    pub bios: SgbBiosInput<'a>,
    pub gb_boot: BootSource,
    pub gb_rom: Box<[u8]>,
    pub gb_save_ram: Option<&'a [u8]>,
}

/// Resolved immutable boot identity of a mounted Super Game Boy composition (note 8).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SgbBootIdentity {
    pub bios_role_id: &'static str,
    pub model: SgbModel,
    pub bios_sha256: [u8; 32],
    pub bios_len: usize,
    pub bios_stock: bool,
    pub clock: SgbClock,
    pub gb_identity: [u8; 16],
    pub gb_boot_sha256: [u8; 32],
    pub gb_boot_len: usize,
    pub gb_rom_sha256: [u8; 32],
    pub gb_rom_len: u64,
    pub gb_cart_ram_len: usize,
    pub gb_cart_battery: bool,
}

impl SgbBootIdentity {
    /// Stable clock-domain tag for machine fingerprinting and file identities.
    #[must_use]
    pub const fn clock_tag(self) -> u8 {
        match self.clock {
            SgbClock::Sgb1 => 0,
            SgbClock::Sgb2Ntsc => 1,
            SgbClock::Sgb2Pal => 2,
        }
    }
}

/// Select the [`SgbClock`] mapping for a given SNES host board and adapter model (note 3).
#[must_use]
pub const fn sgb_clock_for(board: Board, model: SgbModel) -> SgbClock {
    match model {
        SgbModel::Sgb1 => SgbClock::Sgb1,
        SgbModel::Sgb2 => {
            if board.pal() {
                SgbClock::Sgb2Pal
            } else {
                SgbClock::Sgb2Ntsc
            }
        }
    }
}

/// Admit and verify one of the four stock SNES SGB BIOS roles (`snes-inventory.toml`).
///
/// # Errors
/// Returns a typed [`SgbBiosError`] if the BIOS is missing, bound to an unknown
/// role, has the wrong byte count, or fails SHA-1 / SHA-256 verification.
#[allow(clippy::result_large_err)]
pub fn admit_stock_bios(input: SgbBiosInput<'_>) -> Result<VerifiedSgbBios, SgbBiosError> {
    verify_stock_sgb_bios_with_hasher(input, |bytes| {
        (Sha1::digest(bytes).into(), Sha256::digest(bytes).into())
    })
}

/// Admit and verify an SNES SGB BIOS against an explicit specification (e.g. for
/// synthetic fixtures without retail firmware).
///
/// # Errors
/// See [`admit_stock_bios`].
#[allow(clippy::result_large_err)]
pub fn admit_bios(
    expected: &SgbBiosSpec,
    stock: bool,
    input: SgbBiosInput<'_>,
) -> Result<VerifiedSgbBios, SgbBiosError> {
    verify_sgb_bios_with_hasher(expected, stock, input, |bytes| {
        (Sha1::digest(bytes).into(), Sha256::digest(bytes).into())
    })
}

/// Compute an [`SgbBiosSpec`] from synthetic BIOS bytes for unit and integration fixtures.
#[must_use]
pub fn digest_bios(role_id: &'static str, model: SgbModel, bytes: &[u8]) -> SgbBiosSpec {
    SgbBiosSpec {
        role_id,
        model,
        bytes: bytes.len(),
        sha1: Sha1::digest(bytes).into(),
        sha256: Sha256::digest(bytes).into(),
    }
}

/// Build a deterministic synthetic SNES SGB BIOS image (256 KiB for SGB1, 512 KiB
/// for SGB2) where every 32 KiB bank is filled with its bank index (`0..7` or
/// `0..15`), `program` is placed at `$00:8000`, and `reset_vector` at `$00:FFFC`.
///
/// # Panics
/// Never panics by construction: all offsets lie inside the allocated BIOS buffer.
#[must_use]
pub fn synthetic_bios(model: SgbModel, program: &[u8], reset_vector: u16) -> Box<[u8]> {
    let total = model.expected_bios_bytes();
    let banks = total / 0x8000;
    let mut rom = vec![0u8; total];
    for bank in 0..banks {
        let fill = u8::try_from(bank).unwrap_or(0);
        rom[bank * 0x8000..(bank + 1) * 0x8000].fill(fill);
    }
    let copy_len = program.len().min(0x7FC0);
    rom[..copy_len].copy_from_slice(&program[..copy_len]);
    rom[0x7FFC..0x7FFE].copy_from_slice(&reset_vector.to_le_bytes());
    rom.into_boxed_slice()
}

/// Whether `address` falls inside the active ICD2 register/buffer aperture
/// (`$00–$3F` / `$80–$BF`: `$6000–$67FF` or `$7000–$7FFF`). `$6800–$6FFF` is a hole.
#[must_use]
pub(in crate::snes) const fn is_icd2_window(address: u32) -> bool {
    if address & 0x40_0000 != 0 {
        return false;
    }
    let [lo, hi, ..] = address.to_le_bytes();
    let offset = u16::from_le_bytes([lo, hi]);
    matches!(offset, 0x6000..=0x67ff | 0x7000..=0x7fff)
}

/// Project native Game Boy [`PsgStems`] into nominal signed stereo levels
/// (`sum(channels + vin) * volume * 64`; `None` yields `[0, 0]`; note 7).
#[must_use]
pub fn gb_audio_level(stems: Option<PsgStems>) -> [i32; 2] {
    let Some(stems) = stems else {
        return [0; 2];
    };
    core::array::from_fn(|side| {
        let sum = i32::from(stems.channels[0][side])
            + i32::from(stems.channels[1][side])
            + i32::from(stems.channels[2][side])
            + i32::from(stems.channels[3][side])
            + i32::from(stems.vin[side]);
        sum * i32::from(stems.volumes[side]) * SGB_AUDIO_NOMINAL_SCALE
    })
}

/// Exact integer-only stereo integrator combining S-DSP and gated GB cartridge
/// pin holds over canonical SNES 48 kHz intervals (note 7).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SgbAudioMixer {
    pub index: u64,
    pub elapsed: [u8; 16],
    pub area_left: [u8; 16],
    pub area_right: [u8; 16],
    pub dsp_held: [i16; 2],
    pub gb_held: [i32; 2],
    pub muted: bool,
}

pod_struct!(SgbAudioMixer {
    1 => index: u64,
    2 => elapsed: [u8; 16],
    3 => area_left: [u8; 16],
    4 => area_right: [u8; 16],
    5 => dsp_held: [i16; 2],
    6 => gb_held: [i32; 2],
    7 => muted: bool,
});

impl Default for SgbAudioMixer {
    fn default() -> Self {
        Self::cold()
    }
}

impl SgbAudioMixer {
    /// Cold power-on state matching `Dsp::new()` (`FLG.6` mute initially asserted).
    #[must_use]
    pub const fn cold() -> Self {
        Self {
            index: 0,
            elapsed: [0; 16],
            area_left: [0; 16],
            area_right: [0; 16],
            dsp_held: [0; 2],
            gb_held: [0; 2],
            muted: true,
        }
    }

    fn effective_levels(&self) -> (i128, i128) {
        if self.muted {
            (i128::from(self.dsp_held[0]), i128::from(self.dsp_held[1]))
        } else {
            (
                i128::from(self.dsp_held[0]) + i128::from(self.gb_held[0]),
                i128::from(self.dsp_held[1]) + i128::from(self.gb_held[1]),
            )
        }
    }

    fn integrate_to(&mut self, target_offset: u128) {
        let elapsed = u128::from_le_bytes(self.elapsed);
        let dt = i128::try_from(target_offset.saturating_sub(elapsed)).unwrap_or(0);
        let (left_level, right_level) = self.effective_levels();
        let area_l = i128::from_le_bytes(self.area_left) + left_level * dt;
        let area_r = i128::from_le_bytes(self.area_right) + right_level * dt;
        self.area_left = area_l.to_le_bytes();
        self.area_right = area_r.to_le_bytes();
        self.elapsed = target_offset.to_le_bytes();
    }

    /// Close the current 48 kHz interval, dividing by `width_total` toward zero
    /// and saturating each channel to `i16`.
    #[must_use]
    pub fn close_interval(&mut self, width_total: u128) -> SnesSample {
        self.integrate_to(width_total);
        let divisor = i128::try_from(width_total).unwrap_or(1).max(1);
        let left = i128::from_le_bytes(self.area_left) / divisor;
        let right = i128::from_le_bytes(self.area_right) / divisor;
        let stereo = [clamp_i16(left), clamp_i16(right)];
        let index = self.index;
        self.index += 1;
        self.elapsed = [0; 16];
        self.area_left = [0; 16];
        self.area_right = [0; 16];
        SnesSample {
            source: SourceId::SnesApu,
            index,
            stereo,
        }
    }

    /// Publish all 48 kHz intervals ending before `at` (or at `at` when `include_boundary`).
    pub(in crate::snes) fn publish_to(
        &mut self,
        audio: AudioClock,
        clock: SgbClock,
        snes_mixer: &mut SnesMixer,
        at: Time,
        include_boundary: bool,
        sink: &mut impl FnMut(SnesSample),
    ) {
        let pos_ac = audio.position(at);
        let width_ac = u128::from(audio.width());
        let width_total = width_ac * u128::from(clock.subticks_per_master());
        loop {
            let end_ac = u128::from(self.index + 1) * width_ac;
            if end_ac > pos_ac || (end_ac == pos_ac && !include_boundary) {
                break;
            }
            let _ = snes_mixer.close(audio.width());
            sink(self.close_interval(width_total));
        }
    }

    /// Close any ending interval at or before `stamp`, integrate up to `stamp`,
    /// and update the held GB stereo level.
    pub(in crate::snes) fn change_gb(
        &mut self,
        audio: AudioClock,
        clock: SgbClock,
        snes_mixer: &mut SnesMixer,
        stamp: SgbStamp,
        gb_held: [i32; 2],
        sink: &mut impl FnMut(SnesSample),
    ) {
        let (ev_ac, rem_u) = stamp_to_ac(audio, clock, stamp);
        let width_ac = u128::from(audio.width());
        let scale = u128::from(clock.subticks_per_master());
        let width_total = width_ac * scale;
        loop {
            let end_ac = u128::from(self.index + 1) * width_ac;
            if end_ac > ev_ac {
                break;
            }
            let _ = snes_mixer.close(audio.width());
            sink(self.close_interval(width_total));
        }
        let start_ac = u128::from(self.index) * width_ac;
        let offset = ev_ac.saturating_sub(start_ac) * scale + u128::from(rem_u);
        self.integrate_to(offset);
        self.gb_held = gb_held;
    }

    /// Close any ending interval at or before `at`, integrate up to `at`,
    /// and update the held S-DSP stereo level.
    pub(in crate::snes) fn change_dsp(
        &mut self,
        audio: AudioClock,
        clock: SgbClock,
        snes_mixer: &mut SnesMixer,
        at: Time,
        dsp_held: [i16; 2],
        sink: &mut impl FnMut(SnesSample),
    ) {
        self.publish_to(audio, clock, snes_mixer, at, true, sink);
        let pos_ac = audio.position(at);
        let start_ac = u128::from(self.index) * u128::from(audio.width());
        let offset = pos_ac.saturating_sub(start_ac) * u128::from(clock.subticks_per_master());
        self.integrate_to(offset);
        self.dsp_held = dsp_held;
    }

    /// Close any ending interval at or before `at`, integrate up to `at`,
    /// and apply a console output mute (`FLG.6`) transition.
    pub(in crate::snes) fn set_muted(
        &mut self,
        audio: AudioClock,
        clock: SgbClock,
        snes_mixer: &mut SnesMixer,
        at: Time,
        muted: bool,
        sink: &mut impl FnMut(SnesSample),
    ) {
        if self.muted == muted {
            return;
        }
        self.publish_to(audio, clock, snes_mixer, at, true, sink);
        let pos_ac = audio.position(at);
        let start_ac = u128::from(self.index) * u128::from(audio.width());
        let offset = pos_ac.saturating_sub(start_ac) * u128::from(clock.subticks_per_master());
        self.integrate_to(offset);
        self.muted = muted;
    }

    /// Direct offset-based integration helper used by unit tests (Fixture 6).
    pub fn set_gb_at_offset(&mut self, offset: u128, gb_held: [i32; 2]) {
        self.integrate_to(offset);
        self.gb_held = gb_held;
    }

    /// Direct offset-based S-DSP level helper used by unit tests (Fixture 6).
    pub fn set_dsp_at_offset(&mut self, offset: u128, dsp_held: [i16; 2]) {
        self.integrate_to(offset);
        self.dsp_held = dsp_held;
    }

    /// Direct offset-based mute helper used by unit tests (Fixture 6).
    pub fn set_muted_at_offset(&mut self, offset: u128, muted: bool) {
        self.integrate_to(offset);
        self.muted = muted;
    }

    /// Validate bounded mixer invariants against the SNES cut, S-DSP state,
    /// and expected GB held audio level.
    #[must_use]
    pub(in crate::snes) fn valid(
        &self,
        audio: AudioClock,
        clock: SgbClock,
        snes_mixer: SnesMixer,
        dsp_muted: bool,
        expected_gb_held: [i32; 2],
        cut: Time,
    ) -> bool {
        let scale = u128::from(clock.subticks_per_master());
        let width_ac = u128::from(audio.width());
        let width_total = width_ac * scale;
        let start_ac = u128::from(self.index) * width_ac;
        let cut_ac = audio.position(cut);
        let elapsed = u128::from_le_bytes(self.elapsed);
        let Some(cut_delta_ac) = cut_ac.checked_sub(start_ac) else {
            return false;
        };
        let cut_offset = cut_delta_ac * scale;
        let max_area = elapsed.saturating_mul(MAX_COMBINED_AUDIO_LEVEL);
        self.index == snes_mixer.index()
            && self.muted == dsp_muted
            && self.gb_held == expected_gb_held
            && self
                .gb_held
                .iter()
                .all(|&v| v.unsigned_abs() <= MAX_GB_AUDIO_LEVEL)
            && elapsed <= width_total
            && elapsed <= cut_offset
            && (self.index == 0 || start_ac < cut_ac)
            && cut_ac <= start_ac + width_ac
            && i128::from_le_bytes(self.area_left).unsigned_abs() <= max_area
            && i128::from_le_bytes(self.area_right).unsigned_abs() <= max_area
    }
}

fn clamp_i16(value: i128) -> i16 {
    let clamped = value.clamp(i128::from(i16::MIN), i128::from(i16::MAX));
    i16::try_from(clamped).unwrap_or(0)
}

fn stamp_to_ac(audio: AudioClock, clock: SgbClock, stamp: SgbStamp) -> (u128, u64) {
    let scale = u128::from(clock.subticks_per_master());
    let whole_master = stamp.subticks / scale;
    let sub_rem = stamp.subticks % scale;
    let master_ac_unit = u128::from(audio.master) * u128::from(audio.denominator());
    let scaled_sub = sub_rem * master_ac_unit;
    let extra_ac = scaled_sub / scale;
    let rem_u = u64::try_from(scaled_sub % scale).unwrap_or(0);
    (whole_master * master_ac_unit + extra_ac, rem_u)
}

/// Canonical POD scalar state for a Super Game Boy composition (`Scalars` tag `39`).
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct SgbScalars {
    pub device: GbSgbScalars,
    pub reported_row: u8,
    pub write_bank: u8,
    pub read_bank: u8,
    pub read_cursor: u16,
    pub cut_rem: u32,
    pub phase_rem: u32,
    pub audio: SgbAudioMixer,
}

pod_struct!(SgbScalars {
    1 => device: GbSgbScalars,
    2 => reported_row: u8,
    3 => write_bank: u8,
    4 => read_bank: u8,
    5 => read_cursor: u16,
    6 => cut_rem: u32,
    7 => phase_rem: u32,
    8 => audio: SgbAudioMixer,
});

impl SgbScalars {
    /// Cold power-on scalars wrapping the initial child GB device scalars.
    #[must_use]
    pub fn cold(device: GbSgbScalars) -> Self {
        Self {
            device,
            reported_row: 0,
            write_bank: 0,
            read_bank: 0,
            read_cursor: 0,
            cut_rem: 0,
            phase_rem: 0,
            audio: SgbAudioMixer::cold(),
        }
    }

    /// Validate ICD2 host scalars and nested GB device scalars (independent of cut).
    ///
    /// # Errors
    /// Returns [`StateError::InvalidScalar`] when any field is out of range or
    /// nested GB validation fails.
    pub fn validate(&self, board: Board, config: &SgbConfig) -> Result<(), StateError> {
        let ratio_r = board.clocks().ratio().0;
        if self.reported_row & 7 != 0
            || self.reported_row > 144
            || self.write_bank >= 4
            || self.read_bank >= 4
            || self.read_cursor >= 512
            || self.cut_rem >= ratio_r
            || self.phase_rem >= ratio_r
        {
            return Err(StateError::InvalidScalar);
        }
        SgbCoreDevice::validate(&self.device, config)
    }

    /// Validate ICD2 host scalars, nested GB fractional cut/phase, and audio mixer
    /// against the exact SNES composition cut.
    ///
    /// # Errors
    /// Returns [`StateError::InvalidScalar`] if cut, fractional phase, GB internals,
    /// or audio mixer invariants fail.
    pub fn validate_cut(
        &self,
        board: Board,
        config: &SgbConfig,
        snes_mixer: SnesMixer,
        dsp_muted: bool,
        cut: Time,
    ) -> Result<(), StateError> {
        self.validate(board, config)?;
        let clocks = board.clocks();
        let ratio_r = clocks.ratio().0;
        let (master_floor, cut_rem) = clocks
            .convert(cut, DomainId::SnesMaster)
            .ok_or(StateError::InvalidScalar)?;
        if self.cut_rem != cut_rem {
            return Err(StateError::InvalidScalar);
        }
        SgbCoreDevice::validate_fractional(
            &self.device,
            config,
            master_floor,
            self.cut_rem,
            self.phase_rem,
            ratio_r,
        )?;
        let expected_gb = gb_audio_level(SgbCoreDevice::audio_from_scalars(&self.device));
        if !self.audio.valid(
            AudioClock::new(board),
            config.clock(),
            snes_mixer,
            dsp_muted,
            expected_gb,
            cut,
        ) {
            return Err(StateError::InvalidScalar);
        }
        Ok(())
    }
}

/// Mounted Super Game Boy / Super Game Boy 2 cartridge adapter owning the
/// embedded [`SgbCoreDevice`], the volatile ICD2 4×320-byte row buffer, and
/// immutable boot identity metadata.
pub(in crate::snes) struct SgbCartridge {
    pub(in crate::snes) device: SgbCoreDevice,
    pub(in crate::snes) row_buffer: MemBlock,
    pub(in crate::snes) identity: SgbBootIdentity,
}

struct Icd2Sink<'a, F> {
    row_buffer: &'a mut MemBlock,
    scalars: &'a mut SgbScalars,
    audio: AudioClock,
    clock: SgbClock,
    snes_mixer: &'a mut SnesMixer,
    pcm: &'a mut F,
}

impl<F: FnMut(SnesSample)> SgbSink for Icd2Sink<'_, F> {
    fn signal(&mut self, at: SgbStamp, signal: SgbSignal) {
        match signal {
            SgbSignal::Pixel {
                line,
                x,
                shade,
                blanked,
            } => {
                if line < 144 && x < 160 {
                    let effective = if blanked { 0 } else { shade & 3 };
                    let tile = usize::from(x) / 8;
                    let tile_y = usize::from(line & 7);
                    let bank_base =
                        usize::from(self.scalars.write_bank) * SGB_ROW_BANK_ACTIVE_BYTES;
                    let plane0_off = bank_base + tile * 16 + tile_y * 2;
                    let plane1_off = plane0_off + 1;
                    let mask = 0x80u8 >> (x & 7);
                    let mut p0 = self.row_buffer.get(plane0_off).unwrap_or(0);
                    let mut p1 = self.row_buffer.get(plane1_off).unwrap_or(0);
                    if effective & 1 != 0 {
                        p0 |= mask;
                    } else {
                        p0 &= !mask;
                    }
                    if effective & 2 != 0 {
                        p1 |= mask;
                    } else {
                        p1 &= !mask;
                    }
                    let _ = self.row_buffer.set(plane0_off, p0);
                    let _ = self.row_buffer.set(plane1_off, p1);
                }
            }
            SgbSignal::HSync { line } => {
                self.scalars.reported_row = line & 0xf8;
                if line != 0 && line <= 144 && line.trailing_zeros() >= 3 {
                    self.scalars.write_bank = (self.scalars.write_bank + 1) & 3;
                }
            }
            SgbSignal::VSync => {
                self.scalars.reported_row = 0;
            }
            SgbSignal::Audio(stems) => {
                let level = gb_audio_level(stems);
                self.scalars.audio.change_gb(
                    self.audio,
                    self.clock,
                    self.snes_mixer,
                    at,
                    level,
                    self.pcm,
                );
            }
            SgbSignal::RowLatch { .. }
            | SgbSignal::LcdEnable(_)
            | SgbSignal::Joyp { .. }
            | SgbSignal::Packet(_) => {}
        }
    }
}

impl SgbCartridge {
    /// Validate and construct a Super Game Boy composition before mutating machine state.
    #[allow(clippy::result_large_err)]
    pub(in crate::snes) fn build(
        board: Board,
        bios: &VerifiedSgbBios,
        gb_seed: u64,
        composition: SgbComposition<'_>,
    ) -> Result<(Self, SgbScalars, Mapper, SgbConfig), SgbBootError> {
        let clock = sgb_clock_for(board, bios.model);
        let (gb_boot_sha256, gb_boot_len) = match &composition.gb_boot {
            BootSource::Official(bytes) | BootSource::Open(bytes) | BootSource::TestStub(bytes) => {
                (Sha256::digest(bytes).into(), bytes.len())
            }
            BootSource::DeterministicHandover => ([0; 32], 0),
        };
        let device = SgbCoreDevice::new_with_mem_ids(
            clock,
            gb_seed,
            composition.gb_boot,
            composition.gb_rom,
            composition.gb_save_ram,
            [
                SGB_GB_WRAM_MEM_ID,
                SGB_GB_HRAM_MEM_ID,
                SGB_GB_VRAM_MEM_ID,
                SGB_GB_OAM_MEM_ID,
                SGB_GB_CART_RAM_MEM_ID,
            ],
        )
        .map_err(SgbBootError::Gb)?;
        let gb_config = device.gb_config();
        let scalars = SgbScalars::cold(device.scalars());
        let identity = SgbBootIdentity {
            bios_role_id: bios.role_id,
            model: bios.model,
            bios_sha256: bios.sha256,
            bios_len: bios.bytes.len(),
            bios_stock: bios.stock,
            clock,
            gb_identity: device.identity(),
            gb_boot_sha256,
            gb_boot_len,
            gb_rom_sha256: device.gb_rom_sha256(),
            gb_rom_len: device.gb_rom_len(),
            gb_cart_ram_len: device.gb_cart_ram_len(),
            gb_cart_battery: device.gb_cart_battery(),
        };
        let row_buffer = MemBlock::new(
            SGB_ROW_BUFFER_MEM_ID,
            MemClass::Volatile,
            SGB_ROW_BUFFER_BYTES,
        );
        let mapper = bios.model.mapper();
        Ok((
            Self {
                device,
                row_buffer,
                identity,
            },
            scalars,
            mapper,
            gb_config,
        ))
    }

    #[must_use]
    pub(in crate::snes) const fn clock(&self) -> SgbClock {
        self.identity.clock
    }

    /// Advance the embedded Game Boy strictly before `target` (which may lie in
    /// either the SNES master or S-APU domain) and deliver all ICD2 signals.
    pub(in crate::snes) fn advance_to(
        &mut self,
        scalars: &mut SgbScalars,
        board: Board,
        audio: AudioClock,
        snes_mixer: &mut SnesMixer,
        target: Time,
        pcm: &mut impl FnMut(SnesSample),
    ) {
        let clocks = board.clocks();
        let Some((master_floor, target_rem)) = clocks.convert(target, DomainId::SnesMaster) else {
            return;
        };
        let ratio_r = clocks.ratio().0;
        let clock = self.clock();
        let cur_rem = scalars.cut_rem;
        let mut phase_rem = scalars.phase_rem;
        let mut sink = Icd2Sink {
            row_buffer: &mut self.row_buffer,
            scalars,
            audio,
            clock,
            snes_mixer,
            pcm,
        };
        if self
            .device
            .advance_fractional(
                master_floor,
                target_rem,
                ratio_r,
                cur_rem,
                &mut phase_rem,
                &mut sink,
            )
            .is_ok()
        {
            scalars.cut_rem = target_rem;
            scalars.phase_rem = phase_rem;
        }
    }

    /// Side-effect-free peek of the ICD2 aperture (`$00–$3F/$80–$BF:$6000–$67FF,$7000–$7FFF`).
    /// Returns `None` outside the aperture or inside the `$6800–$6FFF` open-bus hole.
    #[must_use]
    pub(in crate::snes) fn peek_icd2(&self, scalars: &SgbScalars, address: u32) -> Option<u8> {
        if !is_icd2_window(address) {
            return None;
        }
        let [lo, hi, ..] = address.to_le_bytes();
        let canon = u16::from_le_bytes([lo, hi]) & 0xf80f;
        let value = match canon {
            0x6000 => (scalars.reported_row & 0xf8) | (scalars.write_bank & 0x03),
            0x6002 => u8::from(self.device.packet_ready()),
            0x600f => ICD2_REVISION,
            0x7000..=0x700f => {
                let idx = u8::try_from(canon - 0x7000).unwrap_or(0);
                self.device.peek_packet_byte(idx)
            }
            0x7800..=0x780f => self.row_byte(scalars.read_bank, scalars.read_cursor),
            _ => 0x00,
        };
        Some(value)
    }

    /// Guest CPU/DMA read of the ICD2 aperture with side effects (`$7000` ack, `$7800` auto-inc).
    #[must_use]
    pub(in crate::snes) fn read_icd2(
        &mut self,
        scalars: &mut SgbScalars,
        address: u32,
    ) -> Option<u8> {
        if !is_icd2_window(address) {
            return None;
        }
        let [lo, hi, ..] = address.to_le_bytes();
        let canon = u16::from_le_bytes([lo, hi]) & 0xf80f;
        let value = match canon {
            0x6000 => (scalars.reported_row & 0xf8) | (scalars.write_bank & 0x03),
            0x6002 => u8::from(self.device.packet_ready()),
            0x600f => ICD2_REVISION,
            0x7000..=0x700f => {
                let idx = u8::try_from(canon - 0x7000).unwrap_or(0);
                self.device.read_packet_byte(idx)
            }
            0x7800..=0x780f => {
                let byte = self.row_byte(scalars.read_bank, scalars.read_cursor);
                scalars.read_cursor = (scalars.read_cursor + 1) & 511;
                byte
            }
            _ => 0x00,
        };
        Some(value)
    }

    /// Guest CPU/DMA write to the ICD2 aperture at the synchronized SNES master cut.
    pub(in crate::snes) fn write_icd2(
        &mut self,
        scalars: &mut SgbScalars,
        audio: AudioClock,
        snes_mixer: &mut SnesMixer,
        address: u32,
        data: u8,
    ) {
        if !is_icd2_window(address) {
            return;
        }
        let [lo, hi, ..] = address.to_le_bytes();
        let canon = u16::from_le_bytes([lo, hi]) & 0xf80f;
        match canon {
            0x6001 => {
                scalars.read_bank = data & 0x03;
                scalars.read_cursor = 0;
            }
            0x6003 => {
                let clock = self.clock();
                let mut sink = Icd2Sink {
                    row_buffer: &mut self.row_buffer,
                    scalars,
                    audio,
                    clock,
                    snes_mixer,
                    // Safe k = 0 invariant: loop publishes through the cut before stepping the master edge.
                    pcm: &mut |_| {},
                };
                self.device.write_control(data, &mut sink);
                scalars.phase_rem = 0;
            }
            0x6004..=0x6007 => {
                let port = u8::try_from(canon - 0x6004).unwrap_or(0);
                self.device.write_pad(port, data);
            }
            _ => {}
        }
    }

    /// Console hardware reset at SNES master edge `now` (note 4).
    /// Restores cold host ICD2 latches and row storage, holds the child GB in
    /// reset with pads `$FF` and cleared packet receiver, keeps clocks monotonic,
    /// and preserves durable GB cartridge RAM.
    pub(in crate::snes) fn console_reset(
        &mut self,
        scalars: &mut SgbScalars,
        audio: AudioClock,
        snes_mixer: &mut SnesMixer,
        now: u64,
    ) {
        scalars.reported_row = 0;
        scalars.write_bank = 0;
        scalars.read_bank = 0;
        scalars.read_cursor = 0;
        scalars.cut_rem = 0;
        scalars.phase_rem = 0;
        let _ = self.row_buffer.fill(0, SGB_ROW_BUFFER_BYTES, 0);
        self.device.console_reset();
        let stamp = SgbStamp {
            subticks: u128::from(now) * u128::from(self.clock().subticks_per_master()),
        };
        scalars
            .audio
            // Safe k = 0 invariant: loop publishes through the cut before stepping the master edge.
            .change_gb(audio, self.clock(), snes_mixer, stamp, [0; 2], &mut |_| {});
    }

    fn row_byte(&self, bank: u8, cursor: u16) -> u8 {
        let index = usize::from(cursor);
        if index < SGB_ROW_BANK_ACTIVE_BYTES {
            self.row_buffer
                .get(usize::from(bank & 3) * SGB_ROW_BANK_ACTIVE_BYTES + index)
                .unwrap_or(0)
        } else {
            0xff
        }
    }

    pub(in crate::snes) fn blocks<F: FnMut(&MemBlock)>(&self, mut f: F) {
        f(&self.row_buffer);
        self.device.blocks(f);
    }

    pub(in crate::snes) fn blocks_mut<F: FnMut(&mut MemBlock)>(&mut self, mut f: F) {
        f(&mut self.row_buffer);
        self.device.blocks_mut(f);
    }
}
