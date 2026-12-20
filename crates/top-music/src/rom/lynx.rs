// SPDX-License-Identifier: MPL-2.0
//! Native Atari Lynx `.lnx` cartridge export and clean-room 65SC02 player ROM.
//!
//! The exported image is a standard 64-byte `"LYNX"` v1 cartridge (`256`-byte
//! pages in Bank 0, up to `240` pages = `61,440` bytes of stream data) loaded
//! into DRAM at `$0400` by the companion 512-byte 65SC02 boot ROM
//! ([`boot_rom`]).
//!
//! # Stream layout in DRAM (`$0400`)
//!
//! | Offset | Size | Field |
//! |---|---|---|
//! | `$00..$04` | 4 | Magic `b"LXSM"` |
//! | `$04` | 1 | Format version (`1`) |
//! | `$05` | 1 | Flags (bit 0 = Lynx II stereo, `0` = Lynx I mono) |
//! | `$06` | 1 | `pages` (`1..=240`, number of 256-byte cart blocks to load) |
//! | `$07` | 1 | Reserved (`0`) |
//! | `$08..$0A` | 2 | Stream start address in DRAM (`$0410`, LE16) |
//! | `$0A..$0C` | 2 | Loop target address in DRAM (LE16, or `$0000` for one-shot) |
//! | `$0C..$0E` | 2 | Stream byte length (LE16) |
//! | `$0E..$10` | 2 | Reserved (`0`) |
//! | `$10..` | N | Encoded field records |
//!
//! # Record grammar
//!
//! - `$FF`: stop (silences all four channels once, then idles).
//! - `$FE, lo, hi`: jump to 16-bit DRAM address and immediately decode that field.
//! - `$80 | count` (`1..=125`): run of `count` empty fields.
//! - `count` (`1..=48`): `count` `(reg, value)` pairs written to `$FD00 + reg`.

use top_sound_rig::lynx::{LynxChannel, LynxWrite};

use crate::{
    RenderProfile, Song,
    compiler::{self, lynx::CompiledLynx},
};

use super::Error;

/// Standard `.lnx` v1 header size in bytes.
pub const LNX_HEADER_LEN: usize = 64;
/// Bytes per Bank-0 cartridge page (`256` bytes/block -> 64 KiB ROM).
pub const PAGE_SIZE: usize = 256;
/// Maximum cartridge pages loaded into DRAM (`$0400..=$F3FF`).
pub const MAX_PAGES: usize = 240;
/// Maximum payload bytes (`61,440` bytes, well below `$FC00` I/O space).
pub const MAX_PAYLOAD: usize = MAX_PAGES * PAGE_SIZE;
/// DRAM load address of the stream header (`$0400`).
pub const LOAD_ADDR: u16 = 0x0400;
/// Stream header length in bytes.
pub const STREAM_HEADER_LEN: usize = 16;
/// DRAM address where field records start (`$0410`).
pub const STREAM_START: u16 = LOAD_ADDR + 16;
/// Zero-page address written once per Timer 2 field IRQ as a deterministic marker.
pub const FIELD_MARKER_ADDR: u16 = 0x00ff;

const MAGIC: &[u8; 4] = b"LXSM";
const FORMAT_VERSION: u8 = 1;
const STOP: u8 = 0xff;
const JUMP: u8 = 0xfe;
const IDLE_MAX: usize = 0x7d;
const ROM_ORIGIN: u16 = 0xfe00;

/// The twelve Mikey writes emitted once when the 65SC02 player reaches `STOP`.
#[must_use]
pub fn mute_sequence() -> Vec<LynxWrite> {
    let mut writes = Vec::with_capacity(12);
    for ch in LynxChannel::ALL {
        writes.push(LynxWrite {
            reg: LynxWrite::channel_reg(ch, 5),
            value: 0,
        });
        writes.push(LynxWrite {
            reg: LynxWrite::channel_reg(ch, 0),
            value: 0,
        });
        writes.push(LynxWrite {
            reg: LynxWrite::channel_reg(ch, 2),
            value: 0,
        });
    }
    writes
}

/// Export a zero-based subsong as a runnable Atari Lynx `.lnx` cartridge image.
///
/// # Errors
/// Returns a region error, compiler diagnostics, or a capacity error if the
/// packed stream exceeds DRAM (`61,440` bytes).
pub(super) fn export(
    song: &Song,
    subsong: usize,
    region: Option<RenderProfile>,
) -> Result<Vec<u8>, Error> {
    if region.is_some() {
        return Err(Error::LynxRegion);
    }
    let compiled = compiler::lynx::compile(song, subsong, compiler::Options::default())
        .map_err(Error::Compile)?;
    image(song, &compiled)
}

/// Decode the field write lists stored in an exported `.lnx` image.
///
/// # Errors
/// Returns a diagnostic if the `.lnx` header, stream header, or records are malformed.
pub fn read_fields(image: &[u8]) -> Result<Vec<Vec<LynxWrite>>, &'static str> {
    read_stream(image).map(|(fields, _)| fields)
}

/// Decode the field writes and optional loop field stored in an exported `.lnx` image.
///
/// # Errors
/// Returns a diagnostic if the `.lnx` header, stream header, or records are malformed.
pub fn read_stream(image: &[u8]) -> Result<(Vec<Vec<LynxWrite>>, Option<usize>), &'static str> {
    let (stream, loop_addr) = parse_image(image)?;
    decode_stream(stream, loop_addr)
}

fn parse_image(image: &[u8]) -> Result<(&[u8], Option<u16>), &'static str> {
    if image.len() < LNX_HEADER_LEN + STREAM_HEADER_LEN || &image[..4] != b"LYNX" {
        return Err("not an Atari Lynx .lnx music image");
    }
    let bank0 = u16::from_le_bytes([image[4], image[5]]);
    let version = u16::from_le_bytes([image[8], image[9]]);
    if usize::from(bank0) != PAGE_SIZE || version != 1 {
        return Err("unsupported .lnx header layout");
    }
    let payload = &image[LNX_HEADER_LEN..];
    if &payload[..4] != MAGIC {
        return Err("missing LXSM stream magic");
    }
    if payload[4] != FORMAT_VERSION {
        return Err("unsupported LXSM stream version");
    }
    let pages = usize::from(payload[6]);
    if pages == 0 || pages > MAX_PAGES || payload.len() != pages * PAGE_SIZE {
        return Err("invalid LXSM page count");
    }
    let start = u16::from_le_bytes([payload[8], payload[9]]);
    let loop_addr = u16::from_le_bytes([payload[10], payload[11]]);
    let stream_len = usize::from(u16::from_le_bytes([payload[12], payload[13]]));
    if start != STREAM_START || STREAM_HEADER_LEN + stream_len > payload.len() {
        return Err("invalid LXSM stream bounds");
    }
    let loop_target = (loop_addr != 0).then_some(loop_addr);
    Ok((
        &payload[STREAM_HEADER_LEN..STREAM_HEADER_LEN + stream_len],
        loop_target,
    ))
}

fn image(song: &Song, compiled: &CompiledLynx) -> Result<Vec<u8>, Error> {
    let mut stream = Vec::new();
    let mut places = Vec::new();
    for (field, bytes) in records(compiled) {
        places.push((field, stream.len()));
        stream.extend(bytes);
    }
    let loop_addr = if let Some(field) = compiled.loop_field {
        let offset = places
            .iter()
            .find(|(first, _)| *first == field)
            .map(|&(_, offset)| offset)
            .expect("a loop starts a record");
        let target = STREAM_START
            .checked_add(u16::try_from(offset).map_err(|_| Error::LynxCapacity {
                bytes: STREAM_HEADER_LEN + stream.len(),
            })?)
            .ok_or(Error::LynxCapacity {
                bytes: STREAM_HEADER_LEN + stream.len(),
            })?;
        stream.push(JUMP);
        stream.extend(target.to_le_bytes());
        target
    } else {
        stream.push(STOP);
        0u16
    };
    let total = STREAM_HEADER_LEN + stream.len();
    if total > MAX_PAYLOAD {
        return Err(Error::LynxCapacity { bytes: total });
    }
    let pages = total.div_ceil(PAGE_SIZE);
    let mut out = vec![0u8; LNX_HEADER_LEN + pages * PAGE_SIZE];
    write_lnx_header(&mut out[..LNX_HEADER_LEN], song);

    let payload = &mut out[LNX_HEADER_LEN..];
    payload[..4].copy_from_slice(MAGIC);
    payload[4] = FORMAT_VERSION;
    payload[5] = u8::from(compiled.board.is_lynx_ii());
    payload[6] = u8::try_from(pages).expect("pages <= 240");
    payload[8..10].copy_from_slice(&STREAM_START.to_le_bytes());
    payload[10..12].copy_from_slice(&loop_addr.to_le_bytes());
    payload[12..14].copy_from_slice(
        &u16::try_from(stream.len())
            .expect("stream fits 16-bit length")
            .to_le_bytes(),
    );
    payload[STREAM_HEADER_LEN..STREAM_HEADER_LEN + stream.len()].copy_from_slice(&stream);
    Ok(out)
}

fn write_lnx_header(header: &mut [u8], song: &Song) {
    header[..4].copy_from_slice(b"LYNX");
    header[4..6].copy_from_slice(
        &u16::try_from(PAGE_SIZE)
            .expect("256-byte page")
            .to_le_bytes(),
    );
    header[8..10].copy_from_slice(&1u16.to_le_bytes());
    let title = song
        .ext
        .get("metadata")
        .and_then(|meta| meta.get("title"))
        .and_then(toml::Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .unwrap_or("TOPSOUND");
    for (dst, ch) in header[10..41].iter_mut().zip(title.chars()) {
        *dst = if ch.is_ascii_graphic() || ch == ' ' {
            u8::try_from(ch).expect("ASCII char")
        } else {
            b'?'
        };
    }
    header[42..48].copy_from_slice(b"TopEmu");
}

fn records(compiled: &CompiledLynx) -> Vec<(usize, Vec<u8>)> {
    let fields = &compiled.fields;
    let mut records = Vec::new();
    let mut at = 0;
    while at < fields.len() {
        if fields[at].is_empty() {
            let mut end = at + 1;
            while end < fields.len()
                && end - at < IDLE_MAX
                && fields[end].is_empty()
                && compiled.loop_field != Some(end)
            {
                end += 1;
            }
            let count = u8::try_from(end - at).expect("idle count fits seven bits");
            records.push((at, vec![0x80 | count]));
            at = end;
        } else {
            let writes = &fields[at];
            let mut bytes = vec![u8::try_from(writes.len()).expect("field writes fit u8")];
            for write in writes {
                bytes.extend([write.reg, write.value]);
            }
            records.push((at, bytes));
            at += 1;
        }
    }
    records
}

fn decode_stream(
    stream: &[u8],
    header_loop: Option<u16>,
) -> Result<(Vec<Vec<LynxWrite>>, Option<usize>), &'static str> {
    let mut fields = Vec::new();
    let mut record_starts = Vec::new();
    let mut index = 0usize;
    while index < stream.len() {
        let start = index;
        let op = stream[index];
        index += 1;
        if op == STOP {
            if index != stream.len() || header_loop.is_some() {
                return Err("unexpected bytes or loop address after stop");
            }
            return Ok((fields, None));
        }
        if op == JUMP {
            if stream.len() - index != 2 {
                return Err("truncated or trailing jump record");
            }
            let target = u16::from_le_bytes([stream[index], stream[index + 1]]);
            if header_loop != Some(target) {
                return Err("jump target does not match stream header");
            }
            let offset = usize::from(
                target
                    .checked_sub(STREAM_START)
                    .ok_or("jump target precedes stream start")?,
            );
            let loop_field = record_starts
                .iter()
                .find(|&&(at, _)| at == offset)
                .map(|&(_, field)| field)
                .ok_or("jump target is not a record start")?;
            return Ok((fields, Some(loop_field)));
        }
        record_starts.push((start, fields.len()));
        if op & 0x80 != 0 {
            let count = usize::from(op & 0x7f);
            if count == 0 || count > IDLE_MAX {
                return Err("idle count out of range");
            }
            fields.extend((0..count).map(|_| Vec::new()));
            continue;
        }
        let count = usize::from(op);
        if count == 0 || count > compiler::lynx::MAX_WRITES {
            return Err("write count out of range");
        }
        if stream.len() - index < count * 2 {
            return Err("truncated write record");
        }
        let mut writes = Vec::with_capacity(count);
        for _ in 0..count {
            let reg = stream[index];
            let value = stream[index + 1];
            index += 2;
            if !LynxWrite::is_audio_reg(reg) {
                return Err("non-audio Mikey register in stream");
            }
            writes.push(LynxWrite { reg, value });
        }
        fields.push(writes);
    }
    Err("Lynx music stream has no terminator")
}

/// Assemble the clean-room 512-byte 65SC02 synthetic boot ROM (`$FE00–$FFFF`).
///
/// The player runs on both Lynx I (`M65sc02`) and Lynx II (`M65sc02BitOps`)
/// without Rockwell bit instructions:
///
/// 1. Disables page-mode variance (`MAPCTL = $80`) and silences Mikey audio.
/// 2. Shifts cartridge blocks `0..pages` via `IODIR`/`IODAT`/`SYSCTL1` and
///    copies each 256-byte page from `RCART0` (`$FCB2`) into DRAM `$0400+`.
/// 3. Configures Mikey Timer 0 (`158` at 1 us = `2,544` ticks/line) and linked
///    Timer 2 (`104` -> `105` lines = `267,120` ticks/field) with IRQ bit 2.
/// 4. On each Timer 2 IRQ, acknowledges `INTRST`, writes zero-page `$FF` as a
///    field marker, and applies the current field's Mikey audio writes.
///
/// # Panics
/// Never in practice: the player fits comfortably inside the 506 bytes before
/// the `$FFFA–$FFFF` vector table.
#[must_use]
#[allow(clippy::too_many_lines)]
pub fn boot_rom() -> [u8; 512] {
    let mut asm = Asm::new();

    // Zero-page variables:
    // $00..$01: 16-bit pointer (loader destination / player stream cursor)
    // $02:      cartridge block index
    // $03:      total cartridge pages
    // $04:      scratch byte (bit shifter / write counter)
    // $05:      remaining idle fields
    // $06:      stopped flag (0 = playing, 1 = stopped)
    let clear_audio = asm.label();
    let load_loop = asm.label();
    let load_done = asm.label();
    let idle_loop = asm.label();
    let load_page = asm.label();
    let shift_bit = asm.label();
    let bit_low = asm.label();
    let copy_byte = asm.label();
    let next_byte = asm.label();
    let next_done = asm.label();
    let irq_handler = asm.label();
    let decode_op = asm.label();
    let write_loop = asm.label();
    let do_idle = asm.label();
    let do_jump = asm.label();
    let do_stop = asm.label();
    let irq_done = asm.label();

    // reset ($FE00):
    asm.op(0x78); // SEI
    asm.op(0xd8); // CLD
    asm.imm(0xa2, 0xff); // LDX #$FF
    asm.op(0x9a); // TXS
    asm.imm(0xa9, 0x80); // LDA #$80 (disable sequential page mode)
    asm.abs(0x8d, 0xfff9); // STA MAPCTL

    // Silence $FD20..$FD44 and $FD50 before enabling playback.
    asm.imm(0xa9, 0x00); // LDA #$00
    asm.imm(0xa2, 0x20); // LDX #$20
    asm.bind(clear_audio);
    asm.abs(0x9d, 0xfd00); // STA $FD00,X
    asm.op(0xe8); // INX
    asm.imm(0xe0, 0x45); // CPX #$45
    asm.branch(0xd0, clear_audio); // BNE clear_audio
    asm.abs(0x8d, 0xfd50); // STA MSTEREO

    // Configure cartridge address shift pins: IODIR.1 = output, SYSCTL1 = power on.
    asm.imm(0xa9, 0x02); // LDA #$02
    asm.abs(0x8d, 0xfd8a); // STA IODIR
    asm.abs(0x8d, 0xfd87); // STA SYSCTL1

    // Load block 0 into $0400..$04FF.
    asm.imm(0xa9, 0x00); // LDA #$00
    asm.zp(0x85, 0x00); // STA $00 (ptr_lo)
    asm.zp(0x85, 0x02); // STA $02 (block = 0)
    asm.imm(0xa9, 0x04); // LDA #$04
    asm.zp(0x85, 0x01); // STA $01 (ptr_hi = $04)
    asm.jsr(load_page);

    // Load remaining pages (1..pages) into consecutive DRAM pages.
    asm.abs(0xad, LOAD_ADDR + 6); // LDA $0406 (header.pages)
    asm.zp(0x85, 0x03); // STA $03
    asm.bind(load_loop);
    asm.zp(0xe6, 0x02); // INC $02 (block)
    asm.zp(0xa5, 0x02); // LDA $02
    asm.zp(0xc5, 0x03); // CMP $03
    asm.branch(0xf0, load_done); // BEQ load_done
    asm.zp(0xe6, 0x01); // INC $01 (ptr_hi)
    asm.jsr(load_page);
    asm.branch(0x80, load_loop); // BRA load_loop

    // Initialize player state from stream header ($0408..$0409).
    asm.bind(load_done);
    asm.abs(0xad, LOAD_ADDR + 8); // LDA $0408 (stream_start_lo)
    asm.zp(0x85, 0x00); // STA $00
    asm.abs(0xad, LOAD_ADDR + 9); // LDA $0409 (stream_start_hi)
    asm.zp(0x85, 0x01); // STA $01
    asm.imm(0xa9, 0x00); // LDA #$00
    asm.zp(0x85, 0x05); // STA $05 (idle = 0)
    asm.zp(0x85, 0x06); // STA $06 (stopped = 0)

    // Arm Mikey Timer 0 (158 @ 1 us = 2,544 ticks/line) and linked Timer 2
    // (104 -> 105 lines = 267,120 ticks/field). Initial TIM2CNT = 0 fires the
    // first field IRQ after 1 line; every subsequent IRQ is 267,120 ticks apart.
    asm.imm(0xa9, 158); // LDA #158
    asm.abs(0x8d, 0xfd00); // STA TIM0BKUP
    asm.abs(0x8d, 0xfd02); // STA TIM0CNT
    asm.imm(0xa9, 104); // LDA #104
    asm.abs(0x8d, 0xfd08); // STA TIM2BKUP
    asm.imm(0xa9, 0x00); // LDA #0
    asm.abs(0x8d, 0xfd0a); // STA TIM2CNT
    asm.imm(0xa9, 0xff); // LDA #$FF
    asm.abs(0x8d, 0xfd80); // STA INTRST
    asm.imm(0xa9, 0x9f); // LDA #$9F (IRQ | RELOAD | COUNT | LINK)
    asm.abs(0x8d, 0xfd09); // STA TIM2CTLA
    asm.imm(0xa9, 0x18); // LDA #$18 (RELOAD | COUNT | 1 us)
    asm.abs(0x8d, 0xfd01); // STA TIM0CTLA
    asm.op(0x58); // CLI
    asm.bind(idle_loop);
    asm.branch(0x80, idle_loop); // BRA idle_loop

    // load_page: shift $02 MSB-first into 74HC164, reset 74HC4040, copy 256 B from RCART0.
    asm.bind(load_page);
    asm.zp(0xa5, 0x02); // LDA $02
    asm.zp(0x85, 0x04); // STA $04
    asm.imm(0xa0, 0x08); // LDY #$08
    asm.bind(shift_bit);
    asm.zp(0x06, 0x04); // ASL $04
    asm.imm(0xa9, 0x00); // LDA #$00
    asm.branch(0x90, bit_low); // BCC bit_low
    asm.imm(0xa9, 0x02); // LDA #$02 (CAD = 1)
    asm.bind(bit_low);
    asm.abs(0x8d, 0xfd8b); // STA IODAT
    asm.imm(0xa9, 0x03); // LDA #$03 (strobe high)
    asm.abs(0x8d, 0xfd87); // STA SYSCTL1
    asm.imm(0xa9, 0x02); // LDA #$02 (strobe low)
    asm.abs(0x8d, 0xfd87); // STA SYSCTL1
    asm.op(0x88); // DEY
    asm.branch(0xd0, shift_bit); // BNE shift_bit
    asm.imm(0xa0, 0x00); // LDY #$00
    asm.bind(copy_byte);
    asm.abs(0xad, 0xfcb2); // LDA RCART0
    asm.zp(0x91, 0x00); // STA ($00),Y
    asm.op(0xc8); // INY
    asm.branch(0xd0, copy_byte); // BNE copy_byte
    asm.op(0x60); // RTS

    // next_byte: read ($00) into A and increment 16-bit pointer ($00..$01). Preserves X.
    asm.bind(next_byte);
    asm.imm(0xa0, 0x00); // LDY #$00
    asm.zp(0xb1, 0x00); // LDA ($00),Y
    asm.zp(0xe6, 0x00); // INC $00
    asm.branch(0xd0, next_done); // BNE next_done
    asm.zp(0xe6, 0x01); // INC $01
    asm.bind(next_done);
    asm.op(0x60); // RTS

    // irq_handler: Timer 2 60 Hz field dispatcher.
    asm.bind(irq_handler);
    asm.op(0x48); // PHA
    asm.op(0x8a); // TXA
    asm.op(0x48); // PHA
    asm.op(0x98); // TYA
    asm.op(0x48); // PHA

    asm.imm(0xa9, 0x04); // LDA #$04 (Timer 2 IRQ bit)
    asm.abs(0x8d, 0xfd80); // STA INTRST
    asm.zp(0x85, FIELD_MARKER_ADDR.to_le_bytes()[0]); // STA $FF (field marker)

    asm.zp(0xa5, 0x06); // LDA $06 (stopped)
    asm.branch(0xd0, irq_done); // BNE irq_done
    asm.zp(0xa5, 0x05); // LDA $05 (idle)
    asm.branch(0xf0, decode_op); // BEQ decode_op
    asm.zp(0xc6, 0x05); // DEC $05
    asm.branch(0x80, irq_done); // BRA irq_done

    asm.bind(decode_op);
    asm.jsr(next_byte);
    asm.imm(0xc9, STOP); // CMP #$FF
    asm.branch(0xf0, do_stop); // BEQ do_stop
    asm.imm(0xc9, JUMP); // CMP #$FE
    asm.branch(0xf0, do_jump); // BEQ do_jump
    asm.imm(0xc9, 0x80); // CMP #$80
    asm.branch(0xb0, do_idle); // BCS do_idle

    // Write `A` register pairs `(reg, value)` to `$FD00 + reg`.
    asm.zp(0x85, 0x04); // STA $04 (count)
    asm.bind(write_loop);
    asm.jsr(next_byte); // A = reg
    asm.op(0xaa); // TAX
    asm.jsr(next_byte); // A = value
    asm.abs(0x9d, 0xfd00); // STA $FD00,X
    asm.zp(0xc6, 0x04); // DEC $04
    asm.branch(0xd0, write_loop); // BNE write_loop
    asm.branch(0x80, irq_done); // BRA irq_done

    asm.bind(do_idle);
    asm.imm(0x29, 0x7f); // AND #$7F
    asm.op(0x38); // SEC
    asm.imm(0xe9, 0x01); // SBC #$01
    asm.zp(0x85, 0x05); // STA $05
    asm.branch(0x80, irq_done); // BRA irq_done

    asm.bind(do_jump);
    asm.jsr(next_byte); // A = target_lo
    asm.op(0xaa); // TAX
    asm.jsr(next_byte); // A = target_hi
    asm.zp(0x86, 0x00); // STX $00
    asm.zp(0x85, 0x01); // STA $01
    asm.branch(0x80, decode_op); // BRA decode_op

    asm.bind(do_stop);
    asm.imm(0xa9, 0x01); // LDA #$01
    asm.zp(0x85, 0x06); // STA $06 (stopped = 1)
    asm.imm(0xa9, 0x00); // LDA #$00
    for ch in LynxChannel::ALL {
        let base = 0xfd00u16 + u16::from(LynxWrite::channel_reg(ch, 0));
        asm.abs(0x8d, base + 5); // STA AUDcCTL
        asm.abs(0x8d, base); // STA AUDcVOL
        asm.abs(0x8d, base + 2); // STA AUDcOUTVAL
    }

    asm.bind(irq_done);
    asm.op(0x68); // PLA
    asm.op(0xa8); // TAY
    asm.op(0x68); // PLA
    asm.op(0xaa); // TAX
    asm.op(0x68); // PLA
    asm.op(0x40); // RTI

    asm.finish(irq_handler)
}

struct Asm {
    code: Vec<u8>,
    labels: Vec<Option<usize>>,
    fixups: Vec<(usize, usize, bool)>, // (site, label, is_branch)
}

impl Asm {
    fn new() -> Self {
        Self {
            code: Vec::with_capacity(256),
            labels: Vec::new(),
            fixups: Vec::new(),
        }
    }

    fn label(&mut self) -> usize {
        let id = self.labels.len();
        self.labels.push(None);
        id
    }

    fn bind(&mut self, label: usize) {
        assert!(self.labels[label].is_none(), "duplicate label");
        self.labels[label] = Some(self.code.len());
    }

    fn op(&mut self, opcode: u8) {
        self.code.push(opcode);
    }

    fn imm(&mut self, opcode: u8, value: u8) {
        self.code.extend([opcode, value]);
    }

    fn zp(&mut self, opcode: u8, addr: u8) {
        self.code.extend([opcode, addr]);
    }

    fn abs(&mut self, opcode: u8, addr: u16) {
        let [low, high] = addr.to_le_bytes();
        self.code.extend([opcode, low, high]);
    }

    fn jsr(&mut self, label: usize) {
        self.code.push(0x20);
        let site = self.code.len();
        self.code.extend([0, 0]);
        self.fixups.push((site, label, false));
    }

    fn branch(&mut self, opcode: u8, label: usize) {
        self.code.push(opcode);
        let site = self.code.len();
        self.code.push(0);
        self.fixups.push((site, label, true));
    }

    fn finish(mut self, irq_label: usize) -> [u8; 512] {
        for &(site, label, is_branch) in &self.fixups {
            let target = self.labels[label].expect("unbound label");
            if is_branch {
                let delta = isize::try_from(target).expect("target fits isize")
                    - isize::try_from(site + 1).expect("site fits isize");
                let rel = i8::try_from(delta).expect("65SC02 branch offset fits i8");
                self.code[site] = rel.to_le_bytes()[0];
            } else {
                let addr = ROM_ORIGIN + u16::try_from(target).expect("ROM offset fits u16");
                self.code[site..site + 2].copy_from_slice(&addr.to_le_bytes());
            }
        }
        assert!(self.code.len() <= 0x1fa, "player exceeds 506-byte boot ROM");
        let mut rom = [0xea; 512];
        rom[..self.code.len()].copy_from_slice(&self.code);
        let irq_addr = ROM_ORIGIN
            + u16::try_from(self.labels[irq_label].expect("IRQ label bound"))
                .expect("IRQ offset fits u16");
        rom[0x1fa..0x1fc].copy_from_slice(&ROM_ORIGIN.to_le_bytes()); // NMI
        rom[0x1fc..0x1fe].copy_from_slice(&ROM_ORIGIN.to_le_bytes()); // RESET
        rom[0x1fe..0x200].copy_from_slice(&irq_addr.to_le_bytes()); // IRQ
        rom
    }
}
