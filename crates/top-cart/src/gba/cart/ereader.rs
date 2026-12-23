// SPDX-License-Identifier: MPL-2.0
//! Nintendo Card e-Reader and e-Reader+ Game Pak (AGB-010, AGB-014).
//!
//! ## Used in
//!
//! | Board | ROM code at `ACh` | Retail ROM | Parallel backup | Card region |
//! |---|---|---:|---:|---|
//! | Original Japanese Card e-Reader | PEAJ | 4 MiB | 64 KiB Flash | 0 |
//! | North American e-Reader | PSAE | 8 MiB | 128 KiB Flash | 1 |
//! | Japanese Card e-Reader+ | PSAJ | 8 MiB | 128 KiB Flash | 2, also accepts original Japanese cards |
//!
//! Retail metadata and region behaviour are documented in \[1]\[2]\[3]\[4]\[9].
//!
//! ## Overview
//!
//! The Game Pak contains a user-supplied program ROM, Flash, a PGA and a
//! camera with two red LEDs. A swipe presents the printed strip to the
//! camera. The Type 1 sensor has a 402×302, 7-bit grayscale output. Retail
//! software normally configures a 320×246 window. The PGA presents one
//! thresholded 320-bit scanline at a time and can raise Game Pak IRQ.
//! Console PHI supplies the camera clock. The camera has a separate
//! bit-banged two-wire control bus. The cartridge program reads scanlines
//! and interprets dotcodes, handles region checks, and reads/writes saves.
//! It is loaded as ordinary Game Pak ROM and is distinct from the console
//! boot BIOS. [1][2][4]
//!
//! ## Register / port map
//!
//! All addresses and masks in the tables are hexadecimal. Apply the
//! Game Pak cycle, lane and alignment rules from S-GBA-CART (#471).
//!
//! | CPU address | Width | Access and decoded bits |
//! |---|---|---|
//! | 0DF80000–0DF9FFFF | 16 | R/W, one mirrored latch. Bits 3:0 writable, bit 0 drives PGA pin 93 |
//! | 0DFA0000–0DFBFFFF | 16 | R/W, one mirrored reset register. Bit 1 reset, bit 2 reads 1, bits 3 and 8 writable |
//! | 0DFC0000–0DFDFFFF | 16 | R, scan window. Byte offset repeats every 100h |
//! | Window 00–27 | 16 | 40 packed scanline bytes |
//! | Window 28–87 | 16 | 48 peak brightness values, one 7-bit value per halfword |
//! | Window 88–89 | 16 | Minimum pixel brightness, 7 bits in the low byte |
//! | Window 8A–FF | 16 | Zero |
//! | 0E00FF80–0E00FFAF | 8 | R/W, 48 block thresholds, bits 6:0 |
//! | 0E00FFB0 | 8 | R/W, control 0. Bits 0 SDA, 1 SCL, 2 direction (1 = host drives), 3 LED/IRQ enable, 4 scan, 5 PHI enable, 6 camera supply. Bit 7 reads zero in the model |
//! | 0E00FFB1 | 8 | R/W, control 1. Bit 1 ready (hardware set, software clear), bit 4 resync-related, bit 5 LED anode select (0 = 3 V, 1 = 5.1 V), bit 7 reads 1 |
//! | 0E00FFB2–0E00FFB3 | 8 | R/W, LED on-duration latch, low then high byte |
//! | 0E00FFB4–0E00FFBF | 8 | Zero, writes ignored |
//! | 0E00FFC0–0E00FFFF | 8 | Mirror of FF80–FFBF |
//! | 0E000000–0E00FF7F | 8 | Flash or Flash command in the selected bank |
//!
//! Unlisted bits read zero and ignore writes. The scanner read window
//! ignores writes. See quirks 1–4 for bus routing, serial and timing.
//!
//! ## Behaviour and quirks
//!
//! 1. **Board selection and save routing (documented, with divergences,
//!    [1][2][3][4][5]).** Select the scanner through the explicit
//!    board override or the cartridge catalog, before generic backup
//!    detection. Keep the actual ROM length and ordinary WS0/WS1/WS2
//!    mapping. Only the listed WS2 addresses take the scanner path. On an
//!    8 MiB board, GBATEK reports ROM at 0C000000–0C7FFFFF and cartridge
//!    open bus from there to the scanner, and at 0DFE0000–0DFFFFFF.
//!    Use the S-GBA-CART open-bus address pattern for undriven offsets.
//!    Check the byte-wide overlay before Flash decode in either bank. For
//!    the default, normalize backup mirrors per S-GBA-CART, then decode
//!    the overlay by the low 16 bits. Byte transactions retain backup bus
//!    timing even when accessing scanner registers. No separate SRAM
//!    array sits behind the scanner. mGBA uses Flash 128 KiB for all three
//!    codes. Follow the documented 64 KiB geometry for PEAJ. NanoBoyAdvance
//!    agrees on Flash 128 KiB for PSAE and PSAJ and provides no scanner
//!    model. The pinned Mesen2 GBA cart also has no scanner route.
//!
//!    Persist Flash as ascending raw bytes, with bank 0 first and bank 1
//!    following for 128 KiB. Preserve the full backing payload including
//!    bytes behind the register overlay. Account for overlay accesses
//!    before the shared Flash parser, even during ID or program mode.
//!    Bank 0 sectors D000h and E000h contain calibration and its duplicate.
//!    A 4 KiB sector has a 20-byte identity field (ASCII `Card-E Reader 2001`
//!    and two zero bytes), a little-endian checksum at 14h, and calibration
//!    at 16h. Compute the checksum by summing the other 2047 little-endian
//!    halfwords into a wide accumulator S and storing the low 16 bits of
//!    the complement of `S + (S >> 16)`. The 64-byte calibration record
//!    has thresholds at 00h–2Fh, vertical offset at 30h, brightness at 31h,
//!    LED duration at 32h–33h (LE), adjustment at 36h–37h (signed LE),
//!    and camera type at 3Ch–3Fh (LE, 0 absent, 1 Type 1, 2 Type 2).
//!    For a fresh uninitialized save, provision two identical synthetic
//!    Type 1 sectors with a valid checksum. Use threshold 30h, vertical
//!    offset 18h, brightness 2Dh, LED duration 0400h and 77h at calibration
//!    offset 38h. Zero-fill the other calibration/sector bytes and leave
//!    the rest of the fresh Flash erased. These are model defaults. Keep
//!    any user-provided Flash intact. The Plus-format stored application
//!    starts in bank 1 and can continue into bank 0. Treat firmware save
//!    layout and app CRC as opaque to the backup backend.
//!
//!    The later boards have a physical link pass-through. Link and
//!    `GameCube` communication use ordinary console SIO. The cartridge
//!    camera does not participate in link traffic. The original lacks
//!    that connector and is reported to support Z80 applications only.
//!    Later firmware supports NES or native GBA apps as well, and handles
//!    title encoding and region acceptance. Never rewrite a card region
//!    to satisfy the loaded ROM.
//!
//! 2. **PGA register and DMA semantics (GBATEK, mGBA comparison,
//!    [1][3]).** Reset volatile latches to 0 except reset readback 0004h
//!    and control 1 readback 80h. A write with reset bit 1 asserted resets
//!    the scanner and serial transfer state and holds scanning inactive
//!    until deasserted. Keep the reset register's writable bits on readback
//!    during assertion. It does not erase Flash. In unimplemented analog
//!    modes retain the register latches. mGBA uses bit 7 instead of bit 8
//!    in the reset write mask and leaves much of the backup overlay
//!    unimplemented. Use the documented bit positions and mirrors.
//!
//!    In a line byte at address `0DFC0000 + (39 - x/8)`, bit `x%8`
//!    corresponds to pixel x from the left (x = 0..319). GBATEK reports
//!    0 = black, 1 = white. mGBA's synthetic raw-dot path uses the
//!    opposite polarity. Use the documented polarity at the bus and keep
//!    optical dots as 1 = black internally. Software normally copies
//!    20 incrementing halfwords via DMA3 to RAM after ready. Set source
//!    (040000D4h) to 0DFC0000h, destination (040000D8h) to the RAM row,
//!    and count/control (040000DCh) to 80000014h for immediate 16-bit
//!    transfer. Ready is independent of the interrupt
//!    controller's IF bit 13. Reading line data does not advance it.
//!    A software write of 1 to ready preserves that bit. A write of 0
//!    clears it. Raise the Game Pak request on a ready 0→1 transition
//!    when control 0 bit 3 enables it. Acknowledging either flag does
//!    not acknowledge the other.
//!
//!    Threshold cell `8*(y/41) + (7 - x/40)` uses zero-based coordinates
//!    in the nominal camera window. For the digital model feed black
//!    as intensity 0 and white as 7Fh. A sample above the threshold is
//!    white. Accumulate per-cell maxima and the frame minimum on this
//!    same pre-threshold input, publish them when a camera frame ends,
//!    and clear the accumulators for the next frame. That rule models
//!    the documented purpose of the ports. Mid-frame readback on hardware
//!    is unresolved. LED duration models the PWM latch with effective
//!    on-time capped at 2000h ticks (about 1 ms at 8 MHz), with zero
//!    denoting LED off. Keep the raw written latch on reads. The digital
//!    scan shape is independent of LED analog gain. U-2665 and U-2667
//!    track uncertainties.
//!
//! 3. **Camera serial bus (GBATEK plus a deterministic edge model,
//!    [1][3]).** SDA goes 1→0 with SCL high to start (or restart), and
//!    0→1 with SCL high to stop. Require both the old and new SCL level
//!    high and the host driving SDA for these conditions. Clock bytes
//!    MSB first. The receiver samples on SCL rising edges. A transmitter
//!    changes its bit while SCL is low and holds it during the high phase.
//!    On the ninth clock the transmitting end releases the wire and the
//!    receiver drives low for ACK or lets it read high for NACK. When
//!    control 0 bit 2 is clear, return the camera-driven SDA or high
//!    if released. An address or operation the camera does not accept
//!    NACKs and waits for stop/restart. Previously written registers
//!    and the addressed index survive stop and restart.
//!
//!    Write transaction = START, 22h, index, zero or more data bytes,
//!    STOP. Read = START, 22h, index, repeated START, 23h, then data
//!    bytes with host ACK except NACK on the last, then STOP. Increment
//!    the byte index after each transferred data byte, including the last
//!    one. Data writes to RO/unused indices are ignored but still count
//!    as transfers. Use the ordinary byte-addressed index and wrap at `FFh`.
//!    Firmware delays are about 2.5 µs between phases. mGBA approximates
//!    the protocol with falling-edge handling and partial direction/ACK
//!    logic. Use the observed firmware transaction framing above.
//!
//!    | Camera | Register(s) | Meaning / typical configured value |
//!    |---|---|---|
//!    | 1 (DV488800) | 00 | RO, 12h |
//!    | 1 | 01, 02 | Mode latches, normally 05h, 0Eh |
//!    | 1 | 10–11, 12–13 | Vertical crop offset (calibration + 7), horizontal offset 0030h |
//!    | 1 | 14–15, 16–17 | Height 00F6h, width 0140h |
//!    | 1 | 20–21, 22–23 | Blank interval latches, 00C4h, 0400h |
//!    | 1 | 25–28, 30–34 | Exposure or brightness configuration latches. Firmware often writes 14h to 31–33 and 02h to 34 |
//!    | 1 | 50–52, 56 | Byte latches |
//!    | 1 | 53–55 | Two-bit latches |
//!    | 1 | 57–5A | Two RO measurement pairs used during camera calibration |
//!    | 2 | 00, 01 | Mode latches, normally 22h, 50h |
//!    | 2 | 02–03, 04–05 | Vertical crop offset (calibration + 28h), horizontal offset 001Eh |
//!    | 2 | 06–07, 08–09 | Height 00F6h, width 0140h |
//!    | 2 | 0D–20 | Byte latches for firmware configuration |
//!
//!    Type 1 pairs are high byte first, and indices 80h–FFh alias
//!    00h–7Fh. In the digital model, initialize the window dimensions
//!    to 320×246, use zero for unresolved measurement/unused reads and
//!    ignore unused writes. The rest of the Type 1 supported writable
//!    registers start at zero. Type 2 uses low byte first and the listed
//!    pure latches, with the same window and zero defaults. GBATEK reports
//!    firmware support for Type 2 with no identified production sample.
//!    See U-2666 for the undocumented and unstable cases.
//!
//! 4. **Scan timing and deterministic swipe (TopEmu contract informed
//!    by [1][3]).** Retail setup writes WAITCNT = 5803h (including
//!    16.78 MHz PHI), toggles reset and power with delays of about 10 ms
//!    and 40 ms, programs the camera, raises control 0 bit 4 to resync
//!    to line zero, and enables the LED/IRQ. The controller produces
//!    physical lines between CPU reads. Failure to copy a line promptly
//!    can lose it. The clocks, blanking settings and LED pulse width
//!    alone do not establish the scanline period. mGBA publishes data
//!    on control writes and on ready acknowledgements, with LED-derived
//!    delay passed to CPU IRQ scheduling. It does not clock the sensor
//!    on a free-running measured cadence.
//!
//!    Start the first implementation with acknowledgement-driven line
//!    delivery at bus transaction completion. A rising scan bit snaps
//!    the camera to line 0 and admits one pending strip, if no strip is
//!    active. The first line is published once scan and LED/IRQ enable
//!    are both set, and only while reset is clear. With scanning active,
//!    a ready 1→0 acknowledgement advances one row and publishes the
//!    next line, setting ready again. A repeated zero write without a
//!    pending line does not advance. LED/IRQ disable pauses publication.
//!    Clearing scan deasserts ready and stops the scan without clearing
//!    IF. Retain the active strip when interrupted and restart its
//!    movement on the next start. A scanner reset clears in-flight
//!    state and an active swipe, but leaves queued future swipes and
//!    persisted Flash alone. Do not treat LED duration as a scanline
//!    clock. Defer overwrite and physical calibration timing to U-2667.
//!
//!    Use the mGBA geometry for the deterministic swipe: three camera
//!    samples across and down per optical dot, with strip placement and
//!    displacement specified here independent of bit packing. In a
//!    camera frame with horizontal origin X, pixel x on row y samples
//!    optical column `floor((X + x)/3) - 184` and row
//!    `floor((y - 10)/3)`. The raster is the borderless W×40 raster of
//!    quirk 5. Use a white background outside it. Initialize X to −24.
//!    At the programmed height, wrap y to zero and increase X by 210
//!    camera pixels. Use the programmed dimensions capped at 320×246
//!    and treat zero dimensions as the nominal size. Fill unused
//!    columns white. After the frame whose successor has its leftmost
//!    sample beyond the strip's right edge, retire the active swipe.
//!    Admit the next strip on the next rising scan bit, with blank
//!    capture available in the meantime. Camera crop and blanking
//!    controls otherwise only affect readback in this model.
//!
//!    The session frontend validates and normalizes a selected host file
//!    into one immutable raster per swipe. Each event carries an emulated
//!    master-cycle timestamp and the raster (width 635 or 985, height
//!    40, top-down rows, MSB-first bytes, bit 1 = black, zero row padding).
//!    A movie may store the same immutable bytes out of line and resolve
//!    them by verified content hash before replay. Queue events FIFO in
//!    recorded order at their timestamps, before a bus access completing
//!    at the same timestamp. A swipe arriving while scan is already
//!    enabled can be admitted at the next row-0 boundary if the current
//!    scan interval has yet to admit a swipe. This permits delivery while
//!    the guest polls blank lines. Admit at most one new swipe per scan
//!    interval. An interval starts on a rising scan edge and ends on
//!    stop or scanner reset. Rewinding an interrupted swipe counts as
//!    using that interval, leaving the pending FIFO intact.
//!    Reject a late or invalid event without changing the queue. Persist
//!    pending and active rasters or replay-resolvable identities, cursor,
//!    serial phase, register latches and pending IRQ/line state in
//!    savestates, with the normal schema-version rules when implemented.
//!    File loading and UI time stay outside the core. One physical swipe
//!    is one strip, even for applications spanning multiple strips.
//!
//! 5. **Optical raster (documented, corroborated for the data cells by
//!    mGBA, [6][7]).** A short strip has 18 blocks and a long strip has
//!    28. Each advances 35 dots horizontally. The borderless raster
//!    is `(35*N + 5) × 40`, or 635×40 / 985×40. Use x increasing
//!    to the right, y increasing down, and 1 for a black dot.
//!
//!    At every boundary `b = 0..N`, place two 5×5 anchors at
//!    `x=35*b` with top rows y=0 and 35. Each anchor has a black
//!    5×5 square with its four corners removed. In each block, place
//!    12 alignment dots on rows 2 and 37 at x offsets
//!    `8,10,12,14,16,18,21,23,25,27,29,31` from its left anchor's
//!    origin. Each boundary column at x=`35*b+2` has a black reference
//!    dot at y=7 followed by eight blank dots, then a 16-bit address
//!    at y=16..31, MSB first. Short strips use addresses `A[1..19]`
//!    inclusive, and long strips `A[25..53]` inclusive. Generate A
//!    from A[0]=03FFh. For index i>0, XOR the previous word with
//!    `0769h * lowbit(i)` (ordinary integer product with the largest
//!    power of two dividing i). Also XOR 0769h for i divisible by 8,
//!    0ED2h for i divisible by 16, and both 1DA4h and 0769h for i
//!    divisible by 32.
//!
//!    For block b < N enumerate its cells top down and left to right:
//!    rows 4–6 have x=7..32, rows 7–32 have x=3..36, and rows 33–35
//!    have x=7..32, all x relative to `35*b` and ranges inclusive.
//!    This yields 1040 cells. A byte occupies ten cells, upper nibble
//!    first. Within a nibble's 5-bit symbol visit its high bit first.
//!    The mapping for nibbles 0 through F is `00 01 02 12 04 05 06 16
//!    08 09 0A 14 0C 0D 11 10` in hex. On decode, any other 5-bit
//!    symbol marks its containing byte as an erasure. Finish all 104
//!    bytes in the current block before moving to the next block.
//!
//! 6. **Raw block header, interleave and error correction (documented,
//!    [6][7][8][9]).** The first two bytes of each 104-byte raw
//!    block carry the next pair of a cyclic 24-byte header. Header
//!    data for short is `00 02 00 01 40 10 00 1C`, and for long
//!    `00 03 00 19 40 10 00 2C`. The middle fields give first boundary
//!    index, codeword size and parity size. The last byte gives
//!    interleave depth I (28/44). Append 16 parity bytes, then place
//!    header bytes 2*(b mod 12) and 2*(b mod 12)+1 at the front of
//!    block b. Recover a header using its repeat and RS parity,
//!    validating all geometry fields. Treat conflicting repeated
//!    bytes as erasures and use the good observation if only one
//!    observation was erased.
//!
//!    Remove both header bytes from every block and concatenate the
//!    remaining 102-byte fields into one stream S. Fragment f,
//!    byte j is `S[j*I + f]`, with f in 0..I−1 and j in 0..63.
//!    Equivalently, if k=j*I+f, raw file offset is
//!    `104*(k/102) + 2 + k%102`, using integer division. Each
//!    fragment has 48 data bytes followed by 16 parity bytes.
//!    Ignore the trailing 44 (short) or 40 (long) bytes of S
//!    during decode. A canonical encoder fills the tail with zero.
//!    Tools also store signatures there. A RAW-to-BMP-to-RAW
//!    conversion can preserve the entire raw strip, including its
//!    unused tail, if no corrections are needed.
//!
//!    Both codes are shortened Reed–Solomon over GF(256), with primitive
//!    polynomial 187h (`x^8+x^7+x^2+x+1`) and generator element
//!    α = 02h. The generator is the monic product of
//!    `(x + α^r)` for r = 78h through 87h inclusive (16 roots,
//!    unit step). Use a (24,8) code for the block header and a
//!    (64,48) code for each fragment. Data byte 0 is the coefficient
//!    of the highest degree. Divide `D(x)*x^16` by the generator in
//!    GF(256). Append the remainder coefficients in descending degree
//!    (x^15 first), complemented with `FFh` on the wire. For decoding,
//!    uncomplement the parity bytes and evaluate the complete codeword
//!    at the 16 roots. For a conventional RS decoder, shortening
//!    prepends implicit zero data symbols to the full 255-symbol
//!    word. It adds no bytes to the wire.
//!
//!    Repair missing-block and illegal-symbol bytes as known erasures
//!    where their positions are known. With v unknown erroneous bytes
//!    and e erased bytes the guaranteed correction bound is
//!    `2*v + e <= 16` per codeword. Recheck syndromes and the applicable
//!    Data Header checksums after repair. Ambiguous or uncorrectable
//!    data is an import error for conversion. Report which strip and
//!    codeword failed. If the caller explicitly requests a damaged
//!    optical swipe from a geometrically valid BMP, keep the original
//!    raster so the guest can see those failures. The usual import is
//!    validated. No silent substitution of a valid modulation symbol.
//!
//! 7. **Data Header and application payload (documented, [6][9]).**
//!    Concatenate the corrected 48 data bytes of fragments 0 through
//!    I−1 for a full BIN strip. Fragment 0 is the Data Header, a
//!    distinct layer from the rotating block header. The table gives
//!    offsets and conventional values for a reconstructed header.
//!
//!    | Offset | Meaning / default |
//!    |---|---|
//!    | 00–02 | Header length 0030h big-endian, then 01h |
//!    | 03 | Primary type, bit 0 contributes card type bit 4 |
//!    | 04–05 | 00 01 |
//!    | 06–07 | Payload length `(I-1)*48`, big-endian (0510h / 0810h) |
//!    | 08–0B | 00 00 10 12 |
//!    | 0C | High nibble supplies card type bits 3:0 |
//!    | 0D | Low nibble is card region (0 original Japan, 1 North America, 2 Japan Plus) |
//!    | 0E–0F | Strip type 02h short / 01h long, followed by 00h |
//!    | 10–11 | Opaque bytes carried by legacy BIN |
//!    | 12 | 10h |
//!    | 13–14 | Data checksum (BE) |
//!    | 15–19 | 19 00 00 00 08 |
//!    | 1A–21 | ASCII NINTENDO identifier |
//!    | 22–25 | 00 22 00 09 |
//!    | 26–29 | Size info (LE), bits 1–4 strip number (1-based), 5–8 strip count, 9–23 combined app length, 24–31 conventionally 02h |
//!    | 2A–2D | Flags (LE), bit 0 save prompt, bit 1 omit subtitles, bit 2 NES app |
//!    | 2E | Header checksum |
//!    | 2F | Global checksum |
//!
//!    The data checksum is the low 16 bits of the complement of the
//!    sum of big-endian halfwords in fragments 1..I−1. Header checksum
//!    is XOR of bytes 0Ch, 0Dh, 10h, 11h and 26h through 2Dh. Global
//!    checksum is the low byte of the complement of the sum of header
//!    bytes 00h through 2Eh and the XOR checksum of each data fragment.
//!    Retain full header and padding on a full BIN roundtrip. Validate
//!    header identity, strip length and data/header checksum before
//!    automatic import. Diagnose a global checksum mismatch separately:
//!    legacy producers and firmware can treat it differently (U-2669).
//!    Require all three for a newly encoded header.
//!
//!    Application data can include a main title (17 or 33 bytes),
//!    optional subtitles (21 or 33 bytes each), then an initial VPK
//!    length and VPK stream. Native GBA applications have an extra
//!    four zero bytes before the VPK stream. Later strips carry their
//!    own header and titles, then continue the VPK stream. Some card
//!    types carry game-specific data in place of an application.
//!    Preserve these payloads and allow the guest to interpret them.
//!    Card conversion operates on the optical format, without executing
//!    applications or decompressing their VPK streams.
//!
//! 8. **File recognition and conversion (format evidence [6][7][9][10],
//!    sample evidence \[11], import policy below).** Select by validated
//!    content. An extension
//!    or explicit format selects the intended parser when necessary.
//!
//!    | Format | Short | Long | Recognition and conversion |
//!    |---|---:|---:|---|
//!    | RAW | 1872 B | 2912 B | 18 or 28 raw blocks. Validate/correct cyclic block header and match geometry. Decode as in quirks 5–6 |
//!    | Full BIN | 1344 B | 2112 B | (28 or 44) × 48 bytes. Validate Data Header as in quirk 7 |
//!    | Legacy BIN | 1308 B | 2076 B | One strip with a reduced 12-byte header. Validate size and legacy fields, then expand |
//!    | BMP | normally 639×44 | normally 989×44 | Windows BMP signature and supported DIB, recognized anchors, address order and dot geometry |
//!
//!    RAW and full BIN may concatenate complete strips. Starting at the
//!    current offset, identify a candidate geometry by its header and
//!    consume its exact size. Require a unique complete segmentation of
//!    the file, with zero trailing bytes. Allow an explicit format choice
//!    where different parsers accept the input. Reject truncation,
//!    overlong records and ambiguous matches. Verify bounds before
//!    allocating or slicing. Retain the file's order for separate
//!    session swipes instead of using application metadata to reorder
//!    them. Size alone cannot distinguish a valid card from unrelated
//!    media. An e-Reader battery image is routed by the Flash import
//!    contract and never inferred to be a card from its extension.
//!
//!    For reduced BIN, scatter its first 12 bytes into the full header
//!    at offsets 0Dh, 0Ch, 10h, 11h and 26h..2Dh in that order. Payload
//!    begins at input offset 0Ch and becomes bytes 30h and onward.
//!    Restore the constant fields in quirk 7, including Primary Type
//!    01h for short or 02h for long as the legacy default. mGBA's reduced
//!    short template uses 13h at 0Bh. Use 12h as the documented conventional
//!    value and retain supplied values on full BIN input. For automatic
//!    legacy recognition require region 0, 1 or 2. For application card
//!    types require a nonzero strip number no greater than the count
//!    and a count no greater than 8 for region 0 or 12 otherwise.
//!    Permit explicit legacy import for other structurally bounded
//!    records and a Primary Type override when the omitted bit is
//!    known. Regenerate checksums.
//!    Export legacy BIN only when requested, since it discards header
//!    information. Full BIN to RAW adds parity and interleaves as above.
//!    Converting RAW to BIN removes the optical header, parity and tail.
//!
//!    For BMP intake support uncompressed Windows 1-bpp BMP with
//!    `BITMAPINFOHEADER` (DIB size at least 40), one plane, two palette
//!    entries and valid pixel offset. Normalize signed height (positive
//!    bottom-up, negative top-down), read packed MSB-first pixels and
//!    derive black from the darker palette entry using integer brightness
//!    `299*R + 587*G + 114*B`. Equal brightness is ambiguous. Stride is `4*ceil(width/32)` bytes at 1 bpp. Ignore
//!    padding bits and bytes. Check row and file bounds. DPI metadata is
//!    advisory. Accept the borderless raster and the normal 2-dot white
//!    border, including exact positive integer scaling of either one
//!    with uniform source pixels per dot. Choose orientation by the
//!    anchor pairs, alignment dots and increasing address sequence,
//!    allowing a 180° rotation. Reject ambiguous geometry. Nonuniform
//!    photographs, compressed BMP and headerless mGBA bitmap buffers
//!    need a separate explicit importer. mGBA's 3520/5456-byte packed
//!    buffers alone are not complete BMP files.
//!
//!    BMP to RAW collects the 104 bytes per block via quirk 5 and uses
//!    quirk 6 for validation and optional correction. RAW to BMP renders
//!    the full raster plus the 2-dot border by default. Write a standard
//!    uncompressed 1-bpp BMP with the white palette entry first, black
//!    second, positive height and rows bottom up. Zero unused row bits
//!    and alignment bytes. For scan events, render validated BIN to RAW
//!    and RAW to optical dots. Validated BMP already has the optical
//!    dots, so keep its actual normalized raster. A separate repaired
//!    export may re-render from corrected raw bytes.
//!
//! ## Independent test vectors
//!
//! These synthetic expectations derive from the field polynomial, layout
//! equations and register contract above. They require no retail media.
//!
//! 1. **Bus and serial.** Reset gives 0004h at 0DFA0000 and 80h at
//!    0E00FFB1. Write 0108h to 0DFBFFFE and read 010Ch at 0DFA0000.
//!    Write F0h to threshold 0E00FF80, read 70h at 0E00FFC0 and
//!    confirm no Flash byte changed. On Type 1, send START 22 53 FF A5
//!    STOP, all bytes ACK. Send START 22 53 repeated START 23, read two
//!    bytes with ACK then NACK and STOP. Expect 03 01 from indices
//!    53h and 54h. Read of 80h returns the same 12h as 00h.
//! 2. **Scanline and IRQ.** An input line of white except black at
//!    x=0, 7, 8, 319 produces bytes 7Fh at offset 00h, `FEh` at
//!    26h and 7Eh at 27h, with other bytes `FFh`. First and final DMA
//!    halfwords are `FF7Fh` and 7EFEh. Ready is 82h with other control
//!    1 bits clear and IF bit 13 is set. Reading the 20 halfwords
//!    leaves ready and the cursor unchanged. Clearing IF while ready
//!    stays high does not reassert IF. Acknowledge via control 1 and
//!    the next delivered line sets IF again. If scanning is cleared
//!    first, the acknowledge advances no rows.
//! 3. **Geometry.** Boundary words A[1], A[2], A[8], A[19], A[25],
//!    A[32], A[53] are 0496, 0A44, 227A, 4E27, 6619, 8282, D597h.
//!    A first raw byte of 37h places `1001010110` in x=7..16 of
//!    y=4, black for 1. The illegal five-bit symbol `11111b` marks its
//!    containing byte as an erasure. A long bordered BMP has 124 bytes per row and
//!    5456 pixel bytes before headers. Reversing its palette entries
//!    and inverting only the image bits yields the same optical mask.
//! 4. **Reed–Solomon and interleave.** For data 00h through 2Fh in
//!    ascending order, parity is `68 B9 51 63 E4 DF 20 E0 06 08 25 AE
//!    46 B5 04 D8`. For all-zero data parity is 16 bytes `FFh`.
//!    XOR 01h at byte 0 and erase parity bytes 48 through 61 inclusive.
//!    The bound is exact and decoding recovers both data and parity.
//!    With 17 marked erasures, reject the codeword under the contract.
//!    The short block header's first parity byte is 10h and last 72h.
//!    The long header's first parity byte is 0Eh and last 93h.
//!    For I=28, raw offsets 103 and 106 belong to fragment 17 and
//!    fragment 18 respectively, both at byte 3 (zero-based). Fragment
//!    0 parity byte 0 lands at offset 1372. Short tail starts at raw
//!    offset 1828 and long tail at 2872 (decimal).
//! 5. **Legacy header.** A synthetic short legacy BIN starts with
//!    `00 00 00 00 22 04 00 02 02 00 00 00` and has 1296 zero payload
//!    bytes. Its expansion has 01h at 03h, 05 10 at 06h–07h and
//!    FF FF at 13h–14h. The header XOR is 26h and the global checksum
//!    8Ah. Conversion through RAW and BMP to full BIN recovers all
//!    1344 expanded bytes. This tests container conversion independently
//!    of whether the payload runs as a guest application.
//! 6. **Session replay.** Enqueue two distinct normalized masks at cycle
//!    T before a scan-start write completing at T. The first takes
//!    effect in that scan. The second remains queued until a fresh
//!    start after the first ends. Save after an odd number of rows
//!    with ready asserted, restore, then poll, DMA and acknowledge.
//!    The 40 bytes, IF transitions and consumption order match the
//!    same continuation before restore. An invalid BMP or a late event
//!    leaves the scan queue and cursor untouched.
//!
//! ## Known unknowns
//!
//! - U-2665 — Scan register aliases, reset side effects and read masks
//!   across boards and access widths.
//! - U-2666 — Serial register aliases, retry/stretching timing and Type 2
//!   hardware behaviour.
//! - U-2667 — Measured line cadence, overwrite, sensor polarity and PWM
//!   timing relative to Game Pak IRQ.
//! - U-2668 — Original-board decode/geometry and calibration variants.
//! - U-2669 — Owner corpus variants, full-header checksum conventions,
//!   legacy omitted type and irregular image framing.
//!
//! ## References
//!
//! 1. Martin Korth, [GBATEK e-Reader I/O and overview](https://problemkaputt.de/gbatek.htm#gbacartereader),
//!    pinned local `gbatek.htm:4628–5031`.
//! 2. [gba-ereader 0.1.0 revision metadata](https://docs.rs/gba-ereader/0.1.0/gba_ereader/version/index.html)
//!    (public format documentation), and [AGB accessory catalog](https://maru-chang.com/hard/agb/index.htm)
//!    (AGB-010 and AGB-014 hardware revisions).
//! 3. [mGBA], `src/gba/overrides.c:58–61,366–367`,
//!    `src/gba/memory.c:611–625,717–739,986–998,1073–1092`,
//!    `src/gba/cart/ereader.c:182–283,569–762`,
//!    `src/gba/gba.c:581–595`. Research comparison only.
//! 4. [NanoBoyAdvance], `src/platform/core/src/game_db.cc:58,97`,
//!    `src/nba/src/bus/bus.cc:126–171,233–271`. [Mesen2],
//!    `Core/GBA/Cart/GbaCart.cpp:76–107,160–181`. Cart routing comparison.
//! 5. `CaitSith2`, [US e-Reader save format](https://www.caitsith2.com/ereader/ereader%20save%20format.txt),
//!    lines 2–36. S-GBA-CART [TopEmu #1606](https://github.com/Tower-of-Power/topemu/pull/1606),
//!    `crates/top-core/src/gba/cart/{mod.rs:11–30,49–58,backup.rs:24–33,59–69,flash.rs:26–51}`
//!    at `a33662d8845356784360485c91c68f36d1bb01f7`.
//! 6. Martin Korth, [GBATEK dotcode](https://problemkaputt.de/gbatek.htm#gbacartereaderdotcodeformat),
//!    local `gbatek.htm:5039–5259,5302–5327,5944–6058,6081–6135`.
//!    Pinned HTML SHA-256 `d22096bb7a35d5ada5f345c9d8e38d011d6e39d7e9292b76d09509579865ac4d`.
//! 7. [mGBA], `src/gba/cart/ereader.c:32–56,124–137,286–566,1539–1645`.
//! 8. `CaitSith2`, [Nintendo eReader Dotcode encoder/decoder](https://github.com/lambda-larry/nedclib#nintendo-ereader-dotcode-encoderdecoder),
//!    README sections Usage and E-Reader card info.
//! 9. `CaitSith2`, [e-Reader card BIN information](https://www.caitsith2.com/ereader/ereader%20card%20info.txt),
//!    lines 3–39,59–78.
//! 10. Microsoft, [BITMAPINFOHEADER](https://learn.microsoft.com/windows/win32/api/wingdi/ns-wingdi-bitmapinfoheader)
//!     and [device-independent bitmap layout](https://learn.microsoft.com/windows/win32/gdi/device-independent-bitmaps).
//! 11. Owner's local No-Intro archive samples, inspected in memory.
//!     The cyclic header, Data Header identifier and length, and all
//!     three Data Header checksums match quirk 7 in the five RAW strips
//!     sampled. Example SHA-256 for 1872 bytes:
//!     `3fa08d74456546d9e44436e0597f5a76814f153fadc84ddd3439af8cf304ac0d`.
//!     Example SHA-256 for 2912 bytes:
//!     `ac3b60871649ef291851374b653bc3d85dc04118d11f6bea341e7f2e2036cbe4`.
//!     This sample contains no BIN or BMP files.
//!
//! Implementation inputs are this header and independent fixtures.
//! Reference emulator source was consulted during research only. No
//! vendor source was consulted. Owner media are referenced by hash only.
//!
//! [mGBA]: https://github.com/mgba-emu/mgba/tree/c63a312f61a6e48ba3d10b63aa6e9344f0f7801c
//! [NanoBoyAdvance]: https://github.com/nba-emu/NanoBoyAdvance/tree/55b5cf0ae3d929582ac5bfd486558173502b8354
//! [Mesen2]: https://github.com/SourMesen/Mesen2/tree/b9fa69ddc6d0a331fb103fdb5eef6904305703c2

use alloc::boxed::Box;
#[cfg(any(feature = "board-exceptions", feature = "identify"))]
use sha2::{Digest, Sha256};
use top_state::{MemBlock, Pod};

use crate::gba::ports::CardId;
#[cfg(any(feature = "board-exceptions", feature = "identify"))]
use crate::gba::ports::InputError;

pub const QUEUE: usize = 64;

/// Immutable, canonical optical raster, with geometry implied by byte length.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Swipe {
    id: CardId,
    dots: Box<[u8]>,
}

impl Swipe {
    /// # Errors
    /// Rejects inconsistent dimensions, padding or content identity.
    #[cfg(any(feature = "board-exceptions", feature = "identify"))]
    pub fn from_attachment(id: CardId, dots: Box<[u8]>) -> Result<Self, InputError> {
        let padding = match dots.len() {
            3200 => 0x1f,
            4960 => 0x7f,
            _ => return Err(InputError::UnsupportedInput),
        };
        if id.len != dots.len() as u64
            || id.sha256 != <[u8; 32]>::from(Sha256::digest(&dots))
            || dots
                .chunks_exact(dots.len() / 40)
                .any(|row| row[row.len() - 1] & padding != 0)
        {
            return Err(InputError::UnsupportedInput);
        }
        Ok(Self { id, dots })
    }

    #[must_use]
    pub const fn id(&self) -> CardId {
        self.id
    }

    #[must_use]
    pub fn bytes(&self) -> &[u8] {
        &self.dots
    }

    fn width(&self) -> i16 {
        if self.dots.len() == 3200 { 635 } else { 985 }
    }

    fn black(&self, x: i16, y: i16) -> bool {
        if !(0..self.width()).contains(&x) || !(0..40).contains(&y) {
            return false;
        }
        let x = usize::try_from(x).unwrap_or_default();
        self.dots[usize::try_from(y).unwrap_or_default() * (self.dots.len() / 40) + x / 8]
            & (0x80 >> (x % 8))
            != 0
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
#[repr(u8)]
enum SerialPhase {
    Idle = 0,
    Address = 1,
    Index = 2,
    Write = 3,
    Read = 4,
}

#[derive(Clone, Copy, Debug, Pod)]
struct Camera {
    #[id(1)]
    registers: [u8; 128],
    #[id(2)]
    index: u8,
    #[id(3)]
    phase: SerialPhase,
    #[id(4)]
    next: SerialPhase,
    #[id(5)]
    clocks: u8,
    #[id(6)]
    byte: u8,
    #[id(7)]
    sda: bool,
    #[id(8)]
    kind: u8,
}

impl Camera {
    fn new(kind: u8) -> Self {
        let mut registers = [0; 128];
        if kind == 2 {
            registers[6] = 246;
            registers[8] = 64;
            registers[9] = 1;
        } else if kind == 1 {
            registers[0] = 0x12;
            registers[0x15] = 246;
            registers[0x16] = 1;
            registers[0x17] = 64;
        }
        Self {
            registers,
            index: 0,
            phase: SerialPhase::Idle,
            next: SerialPhase::Idle,
            clocks: 0,
            byte: 0,
            sda: true,
            kind,
        }
    }

    fn edge(&mut self, old: u8, new: u8) {
        let host = new & 4 != 0;
        let old_sda = if old & 4 != 0 { old & 1 != 0 } else { self.sda };
        let new_sda = if host { new & 1 != 0 } else { self.sda };
        if host && old & 2 != 0 && new & 2 != 0 && old_sda != new_sda {
            self.phase = if new_sda {
                SerialPhase::Idle
            } else {
                SerialPhase::Address
            };
            self.clocks = 0;
            self.byte = 0;
            self.sda = true;
            return;
        }
        if old & 2 == 0 && new & 2 != 0 {
            self.rise(new_sda);
        } else if old & 2 != 0 && new & 2 == 0 {
            self.fall();
        }
    }

    fn rise(&mut self, data: bool) {
        if self.phase == SerialPhase::Idle || self.clocks >= 9 {
            return;
        }
        if self.clocks == 8 {
            if self.phase == SerialPhase::Read {
                self.index = self.index.wrapping_add(1);
                self.next = if data {
                    SerialPhase::Idle
                } else {
                    SerialPhase::Read
                };
            }
        } else if self.phase != SerialPhase::Read {
            self.byte = self.byte << 1 | u8::from(data);
            if self.clocks == 7 {
                self.next = match self.phase {
                    SerialPhase::Address if self.kind != 0 && self.byte == 0x22 => {
                        SerialPhase::Index
                    }
                    SerialPhase::Address if self.kind != 0 && self.byte == 0x23 => {
                        SerialPhase::Read
                    }
                    SerialPhase::Index => {
                        self.index = self.byte;
                        SerialPhase::Write
                    }
                    SerialPhase::Write => {
                        self.write_register();
                        self.index = self.index.wrapping_add(1);
                        SerialPhase::Write
                    }
                    _ => SerialPhase::Idle,
                };
            }
        }
        self.clocks += 1;
    }

    fn write_register(&mut self) {
        let index = self.register_index();
        if self.kind == 2 {
            if matches!(index, 0..=9 | 0x0d..=0x20) {
                self.registers[usize::from(index)] = self.byte;
            }
            return;
        }
        let mask = match index {
            1..=2 | 0x10..=0x17 | 0x20..=0x23 | 0x25..=0x28 | 0x30..=0x34 | 0x50..=0x52 | 0x56 => {
                0xff
            }
            0x53..=0x55 => 3,
            _ => return,
        };
        self.registers[usize::from(index)] = self.byte & mask;
    }

    fn fall(&mut self) {
        if self.clocks == 9 {
            self.phase = self.next;
            self.clocks = 0;
            self.byte = 0;
        }
        self.sda = match (self.phase, self.clocks) {
            (SerialPhase::Idle, _) | (SerialPhase::Read, 8) => true,
            (SerialPhase::Read, bit) => {
                self.registers
                    .as_slice()
                    .get(usize::from(self.register_index()))
                    .copied()
                    .unwrap_or(0)
                    & (0x80 >> bit)
                    != 0
            }
            (_, 8) => self.next == SerialPhase::Idle,
            _ => true,
        };
    }

    fn register_index(&self) -> u8 {
        if self.kind == 1 {
            self.index & 0x7f
        } else {
            self.index
        }
    }

    fn dimension(&self, limit: u16) -> u16 {
        let width = limit == 320;
        let size = if self.kind == 2 {
            let at = if width { 8 } else { 6 };
            u16::from_le_bytes([self.registers[at], self.registers[at + 1]])
        } else {
            let at = if width { 0x16 } else { 0x14 };
            u16::from_be_bytes([self.registers[at], self.registers[at + 1]])
        };
        if size == 0 { limit } else { size.min(limit) }
    }
}

/// Mutable PGA, camera and swipe cursor state (GBAE).
#[derive(Clone, Copy, Debug, Pod)]
pub struct ReaderState {
    #[id(1)]
    latch: u8,
    #[id(2)]
    reset: u16,
    #[id(3)]
    control: u8,
    #[id(4)]
    status: u8,
    #[id(5)]
    led: u16,
    #[id(6)]
    thresholds: [u8; 48],
    #[id(7)]
    line: [u8; 40],
    #[id(8)]
    peak: [u8; 48],
    #[id(9)]
    minimum: u8,
    #[id(10)]
    max_so_far: [u8; 48],
    #[id(11)]
    min_so_far: u8,
    #[id(12)]
    camera: Camera,
    #[id(13)]
    pending: [Option<CardId>; QUEUE],
    #[id(14)]
    active: Option<CardId>,
    #[id(15)]
    admitted: bool,
    #[id(16)]
    x: i16,
    #[id(17)]
    y: u16,
}

impl Default for ReaderState {
    fn default() -> Self {
        Self::new(1)
    }
}

impl ReaderState {
    #[must_use]
    pub fn new(kind: u8) -> Self {
        Self {
            latch: 0,
            reset: 0,
            control: 0,
            status: 0,
            led: 0,
            thresholds: [0; 48],
            line: [0; 40],
            peak: [0; 48],
            minimum: 0,
            max_so_far: [0; 48],
            min_so_far: 127,
            camera: Camera::new(kind),
            pending: [None; QUEUE],
            active: None,
            admitted: false,
            x: -24,
            y: 0,
        }
    }

    #[must_use]
    pub fn valid(&self) -> bool {
        self.latch <= 15
            && self.reset & !0x10a == 0
            && self.control < 128
            && self.status & !0x32 == 0
            && self.y < 246
            && (-24..=3546).contains(&self.x)
            && self.camera.clocks <= 9
            && self.camera.kind <= 2
            && self.minimum <= 127
            && self.min_so_far <= 127
            && self
                .thresholds
                .iter()
                .chain(&self.peak)
                .chain(&self.max_so_far)
                .all(|&x| x <= 127)
            && self
                .pending
                .windows(2)
                .all(|pair| pair[0].is_some() || pair[1].is_none())
    }

    pub fn cards(&self) -> impl Iterator<Item = CardId> + '_ {
        self.pending.iter().flatten().copied().chain(self.active)
    }

    #[must_use]
    pub fn queued(&self) -> usize {
        self.pending.iter().flatten().count()
    }

    pub fn enqueue(&mut self, card: CardId) {
        if let Some(slot) = self.pending.iter_mut().find(|slot| slot.is_none()) {
            *slot = Some(card);
        }
    }

    #[must_use]
    pub fn read_word(&self, offset: u32) -> Option<u16> {
        Some(match offset {
            0x1f8_0000..=0x1f9_ffff => u16::from(self.latch),
            0x1fa_0000..=0x1fb_ffff => self.reset | 4,
            0x1fc_0000..=0x1fd_ffff => {
                let index = (offset as usize & 0xfe) / 2;
                match index {
                    0..20 => u16::from_le_bytes([self.line[index * 2], self.line[index * 2 + 1]]),
                    20..68 => u16::from(self.peak[index - 20]),
                    68 => u16::from(self.minimum),
                    _ => 0,
                }
            }
            _ => return None,
        })
    }

    pub fn write_word(&mut self, offset: u32, value: u16) {
        match offset {
            0x1f8_0000..=0x1f9_ffff => self.latch = value.to_le_bytes()[0] & 15,
            0x1fa_0000..=0x1fb_ffff => {
                if value & 2 != 0 {
                    let pending = self.pending;
                    *self = Self::new(self.camera.kind);
                    self.pending = pending;
                }
                self.reset = value & 0x10a;
            }
            _ => {}
        }
    }

    #[must_use]
    pub fn read_byte(&self, register: u8) -> u8 {
        match register {
            0..=47 => self.thresholds[usize::from(register)],
            48 if self.control & 4 == 0 => (self.control & !1) | u8::from(self.camera.sda),
            48 => self.control,
            49 => self.status | 0x80,
            50 => self.led.to_le_bytes()[0],
            51 => self.led.to_le_bytes()[1],
            _ => 0,
        }
    }

    pub fn write_byte<'a>(
        &mut self,
        register: u8,
        value: u8,
        resolve: impl Fn(CardId) -> Option<&'a Swipe>,
    ) -> bool {
        if self.reset & 2 != 0 {
            return false;
        }
        match register {
            0..=47 => self.thresholds[usize::from(register)] = value & 127,
            48 => {
                let old = self.control;
                self.control = value & 127;
                self.camera.edge(old, self.control);
                if value & 16 == 0 {
                    self.status &= !2;
                } else if old & 16 == 0 {
                    self.x = -24;
                    self.y = 0;
                    self.admitted = self.active.is_some();
                    self.clear_measurements();
                    self.admit();
                }
            }
            49 => {
                let ready = self.status & 2;
                self.status = value & 0x30 | (value & ready);
                if ready != 0 && value & 2 == 0 && self.control & 16 != 0 {
                    self.advance_row(&resolve);
                }
            }
            50 | 51 => {
                let mut bytes = self.led.to_le_bytes();
                bytes[usize::from(register - 50)] = value;
                self.led = u16::from_le_bytes(bytes);
            }
            _ => {}
        }
        if self.control & 0x18 != 0x18 || self.status & 2 != 0 {
            return false;
        }
        self.admit();
        self.capture(self.active.and_then(resolve));
        self.status |= 2;
        true
    }

    fn admit(&mut self) {
        if self.y == 0 && !self.admitted && self.pending[0].is_some() {
            self.active = self.pending[0].take();
            self.pending.rotate_left(1);
            self.x = -24;
            self.admitted = true;
        }
    }

    fn clear_measurements(&mut self) {
        self.max_so_far = [0; 48];
        self.min_so_far = 127;
    }

    fn advance_row<'a>(&mut self, resolve: impl Fn(CardId) -> Option<&'a Swipe>) {
        self.y += 1;
        if self.y < self.camera.dimension(246) {
            return;
        }
        self.y = 0;
        self.peak = self.max_so_far;
        self.minimum = self.min_so_far;
        self.clear_measurements();
        if let Some(swipe) = self.active.and_then(resolve) {
            self.x += 210;
            if self.x.div_euclid(3) - 184 >= swipe.width() {
                self.active = None;
                self.x = -24;
            }
        }
    }

    fn capture(&mut self, swipe: Option<&Swipe>) {
        let origin = self.x;
        let row = (i16::try_from(self.y).unwrap_or_default() - 10).div_euclid(3);
        self.pack_line(|x| {
            let column = (origin + i16::try_from(x).unwrap_or_default()).div_euclid(3) - 184;
            swipe.is_some_and(|strip| strip.black(column, row))
        });
    }

    fn pack_line(&mut self, black: impl Fn(usize) -> bool) {
        self.line = [0xff; 40];
        let width = usize::from(self.camera.dimension(320));
        for x in 0..320 {
            let pixel = if x < width && black(x) { 0 } else { 127 };
            let cell = 8 * (usize::from(self.y) / 41) + 7 - x / 40;
            self.max_so_far[cell] = self.max_so_far[cell].max(pixel);
            self.min_so_far = self.min_so_far.min(pixel);
            if x < width && pixel <= self.thresholds[cell] {
                self.line[39 - x / 8] &= !(1 << (x % 8));
            }
        }
    }
}

pub(super) fn camera_kind(backup: Option<&MemBlock>) -> u8 {
    let Some(backup) = backup else { return 1 };
    for sector in [0xd000, 0xe000] {
        let bytes = &backup.bytes()[sector..sector + 4096];
        if &bytes[..20] == b"Card-E Reader 2001\0\0" && bytes[20..22] == calibration_checksum(bytes)
        {
            return match bytes[0x52..0x56] {
                [0, 0, 0, 0] => 0,
                [2, 0, 0, 0] => 2,
                _ => 1,
            };
        }
    }
    1
}

fn calibration_checksum(sector: &[u8]) -> [u8; 2] {
    let sum: u32 = sector
        .chunks_exact(2)
        .enumerate()
        .filter(|&(i, _)| i != 10)
        .map(|(_, p)| u32::from(u16::from_le_bytes([p[0], p[1]])))
        .sum();
    let [low, high, ..] = (!(sum + (sum >> 16))).to_le_bytes();
    [low, high]
}

pub(super) fn initialize_flash(block: &mut MemBlock) {
    let mut sector = [0; 4096];
    sector[..18].copy_from_slice(b"Card-E Reader 2001");
    sector[0x16..0x46].fill(0x30);
    sector[0x46..0x4a].copy_from_slice(&[0x18, 0x2d, 0, 4]);
    sector[0x4e] = 0x77;
    sector[0x52] = 1;
    let checksum = calibration_checksum(&sector);
    sector[20..22].copy_from_slice(&checksum);
    let _ = block.write(0xd000, &sector);
    let _ = block.write(0xe000, &sector);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn send(camera: &mut Camera, byte: u8) {
        for bit in (0..8).rev() {
            let data = 4 | ((byte >> bit) & 1);
            camera.edge(data, data | 2);
            camera.edge(data | 2, data);
        }
        camera.edge(0, 2);
        assert!(!camera.sda);
        camera.edge(2, 0);
    }

    fn receive(camera: &mut Camera, ack: bool) -> u8 {
        let mut byte = 0;
        for _ in 0..8 {
            camera.edge(0, 2);
            byte = byte << 1 | u8::from(camera.sda);
            camera.edge(2, 0);
        }
        let data = 4 | u8::from(!ack);
        camera.edge(data, data | 2);
        camera.edge(data | 2, data);
        byte
    }

    #[test]
    fn serial_repeated_start_and_camera_alias() {
        let mut camera = Camera::new(1);
        camera.edge(7, 6);
        for byte in [0x22, 0x53, 0xff, 0xa5] {
            send(&mut camera, byte);
        }
        camera.edge(6, 7);
        camera.edge(7, 6);
        send(&mut camera, 0x22);
        send(&mut camera, 0x53);
        camera.edge(7, 6);
        send(&mut camera, 0x23);
        assert_eq!(receive(&mut camera, true), 3);
        assert_eq!(receive(&mut camera, false), 1);
        camera.edge(6, 7);
        camera.edge(7, 6);
        send(&mut camera, 0x22);
        send(&mut camera, 0x80);
        camera.edge(7, 6);
        send(&mut camera, 0x23);
        assert_eq!(receive(&mut camera, false), 0x12);
    }

    #[test]
    fn threshold_packing_matches_pga_lane_order() {
        let mut reader = ReaderState::default();
        reader.pack_line(|x| matches!(x, 0 | 7 | 8 | 319));
        assert_eq!(reader.read_word(0x1fc_0000), Some(0xff7f));
        assert_eq!(reader.read_word(0x1fd_ff26), Some(0x7efe));
        assert_eq!(&reader.line[1..38], &[0xff; 37]);
    }

    #[cfg(any(feature = "board-exceptions", feature = "identify"))]
    #[test]
    fn reset_mirrors_and_fifo_scan_acknowledgement() {
        use alloc::vec;

        let mut reader = ReaderState::default();
        assert_eq!(reader.read_word(0x1fa_0000), Some(4));
        assert_eq!(reader.read_byte(49), 0x80);
        reader.write_word(0x1fb_fffe, 0x108);
        assert_eq!(reader.read_word(0x1fa_0000), Some(0x10c));

        let mut dots = vec![0; 3200];
        dots[0] = 0x80;
        let first = Swipe::from_attachment(
            CardId {
                len: 3200,
                sha256: Sha256::digest(&dots).into(),
            },
            dots.into_boxed_slice(),
        )
        .unwrap();
        let other = CardId {
            len: 4960,
            sha256: [1; 32],
        };
        reader.enqueue(first.id());
        reader.enqueue(other);
        let resolve = |id| (id == first.id()).then_some(&first);
        assert!(reader.write_byte(48, 24, resolve));
        assert_eq!(reader.active, Some(first.id()));
        assert_eq!(reader.pending[0], Some(other));
        assert_eq!(reader.read_byte(49), 0x82);
        assert_eq!(reader.read_word(0x1fc_0000), Some(0xffff));
        assert_eq!(reader.y, 0);
        assert!(!reader.write_byte(49, 2, resolve));
        assert!(reader.write_byte(49, 0, resolve));
        assert_eq!(reader.y, 1);
        assert!(!reader.write_byte(48, 0, resolve));
        assert!(!reader.write_byte(49, 0, resolve));
        assert_eq!(reader.y, 1);
        assert!(reader.write_byte(48, 24, resolve));
        assert_eq!(reader.pending[0], Some(other));
        reader.write_word(0x1fa_0000, 2);
        assert_eq!(reader.active, None);
        assert_eq!(reader.pending[0], Some(other));
    }
}
