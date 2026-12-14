// SPDX-License-Identifier: MPL-2.0
//! Clean-room QOI2 picture encoder per `crates/top-content/src/mmi/mod.rs` notes 5-8.
//!
//! Emits raw QOI2 payload bytes (no per-picture header, no QOI trailer)
//! supporting all seven opcode classes:
//! - `00..=3F`: indexed slot lookup
//! - `40..=7F` except `6A`: short RGB delta (`-2..=1` per channel)
//! - `6A`: full RGBA replacement (`R, G, B, A`)
//! - `80..=BF`: luma delta (`dg` in `-32..=31`, `dr-dg` / `db-dg` in `-8..=7`)
//! - `C0..=DF`: short repeat (`1..=32`)
//! - `E0..=FB`: long repeat (`(2 + low5) * 32`, `64..=928`)
//! - `FC..=FF`: literal RGB block (`1..=4` RGB triples)

/// Computes the 64-slot QOI2 colour hash `(3R + 5G + 7B + 11A) mod 64`.
#[must_use]
pub const fn hash_rgba(rgba: [u8; 4]) -> usize {
    (3 * rgba[0] as usize + 5 * rgba[1] as usize + 7 * rgba[2] as usize + 11 * rgba[3] as usize)
        & 63
}

/// Encodes an RGB24 raster (3 bytes per pixel, row-major) into QOI2 payload bytes.
///
/// # Panics
///
/// Panics if `rgb.len()` is not a multiple of 3.
#[must_use]
pub fn encode_rgb24(rgb: &[u8]) -> Vec<u8> {
    assert_eq!(
        rgb.len() % 3,
        0,
        "RGB24 buffer length must be a multiple of 3"
    );
    encode_pixels(rgb.chunks_exact(3).map(|c| [c[0], c[1], c[2], 255]), false)
}

/// Encodes an RGB24 raster while forcing pixel 0 through opcode `0x6A` (RGBA
/// literal with `A = 255`) so tests can exercise all seven opcode classes even
/// on 3-channel pictures.
///
/// # Panics
///
/// Panics if `rgb.len()` is not a multiple of 3.
#[must_use]
pub fn encode_rgb24_with_rgba_first(rgb: &[u8]) -> Vec<u8> {
    assert_eq!(
        rgb.len() % 3,
        0,
        "RGB24 buffer length must be a multiple of 3"
    );
    encode_pixels(rgb.chunks_exact(3).map(|c| [c[0], c[1], c[2], 255]), true)
}

/// Encodes an RGBA32 raster (4 bytes per pixel, row-major) into QOI2 payload bytes.
///
/// # Panics
///
/// Panics if `rgba.len()` is not a multiple of 4.
#[must_use]
pub fn encode_rgba32(rgba: &[u8]) -> Vec<u8> {
    assert_eq!(
        rgba.len() % 4,
        0,
        "RGBA32 buffer length must be a multiple of 4"
    );
    encode_pixels(
        rgba.chunks_exact(4).map(|c| [c[0], c[1], c[2], c[3]]),
        false,
    )
}

/// Builds an RGB24 test raster of `width * height` pixels (must be at least 80
/// pixels) designed so that [`encode_rgb24_with_rgba_first`] exercises every
/// single one of the seven QOI2 opcode classes, including multi-literal slot
/// reuse (`FC..=FF` followed by `00..=3F`).
///
/// # Panics
///
/// Panics if `width * height < 80`.
#[must_use]
pub fn build_opcode_exercise_rgb24(width: u32, height: u32) -> Vec<u8> {
    let pixel_count = (width as usize) * (height as usize);
    assert!(
        pixel_count >= 80,
        "opcode exercise raster requires at least 80 pixels"
    );

    let mut rgb = Vec::with_capacity(pixel_count * 3);
    let mut push = |r: u8, g: u8, b: u8| {
        rgb.extend_from_slice(&[r, g, b]);
    };

    // Pixel 0: emitted via 0x6A (RGBA literal).
    push(10, 20, 30);

    // Pixels 1..=4: 4 mutually distant RGB triples -> emitted as 0xFF (4-literal block).
    // Each triple updates its QOI2 hash slot.
    let lit0 = [200u8, 10, 15];
    let lit1 = [40u8, 220, 50];
    let lit2 = [15u8, 60, 240];
    let lit3 = [230u8, 180, 12];
    for c in [lit0, lit1, lit2, lit3] {
        push(c[0], c[1], c[2]);
    }

    // Pixel 5: immediately reuses lit1's slot -> 0x00..=0x3F (multi-literal slot reuse).
    push(lit1[0], lit1[1], lit1[2]);

    // Pixel 6: short RGB delta from lit1 (dr=+1, dg=-2, db=+1) -> 0x40..=0x7F (!= 0x6A).
    let after_short = [
        lit1[0].wrapping_add(1),
        lit1[1].wrapping_sub(2),
        lit1[2].wrapping_add(1),
    ];
    push(after_short[0], after_short[1], after_short[2]);

    // Pixel 7: luma delta from after_short (dg=+12, dr=+15, db=+8) -> 0x80..=0xBF.
    let after_luma = [
        after_short[0].wrapping_add(15),
        after_short[1].wrapping_add(12),
        after_short[2].wrapping_add(8),
    ];
    push(after_luma[0], after_luma[1], after_luma[2]);

    // Pixels 8..=12: 5 repeats of after_luma -> 0xC0..=0xDF (short run).
    for _ in 0..5 {
        push(after_luma[0], after_luma[1], after_luma[2]);
    }

    // Pixel 13: jump to a fresh colour via 0xFC (1-literal), then repeat for all
    // remaining pixels (>= 66 pixels) -> triggers 0xE0..=0xFB (long run) + short tail.
    let tail = [128u8, 64, 192];
    let _ = push;
    while rgb.len() < pixel_count * 3 {
        rgb.extend_from_slice(&tail);
    }

    rgb
}

/// Produces a truncated QOI2 payload (missing final bytes, incomplete raster).
#[must_use]
pub fn mutate_truncate(payload: &[u8]) -> Vec<u8> {
    if payload.len() <= 1 {
        return Vec::new();
    }
    let keep = payload.len() / 2;
    payload[..keep].to_vec()
}

/// Produces a QOI2 payload whose final run overshoots the raster pixel count.
#[must_use]
pub fn mutate_run_past_end(width: u32, height: u32) -> Vec<u8> {
    let pixel_count = (width as usize) * (height as usize);
    let mut out = Vec::new();
    // Emit one literal, then emit a run of `pixel_count + 16` pixels so the
    // final run crosses past `pixel_count`.
    out.extend_from_slice(&[0xFC, 0x20, 0x40, 0x60]);
    emit_run(&mut out, pixel_count + 16);
    out
}

/// Appends trailing payload bytes after a complete picture raster.
#[must_use]
pub fn mutate_trailing_payload(payload: &[u8]) -> Vec<u8> {
    let mut out = payload.to_vec();
    out.extend_from_slice(&[0x00, 0xC0]);
    out
}

fn encode_pixels<I>(pixels: I, force_first_rgba: bool) -> Vec<u8>
where
    I: ExactSizeIterator<Item = [u8; 4]>,
{
    let total = pixels.len();
    let mut out = Vec::with_capacity(total / 4 + 16);
    let mut prev = [0u8, 0, 0, 255];
    let mut table = [[0u8; 4]; 64];
    // Track slots explicitly populated by non-run opcodes so the encoder never
    // depends on whether a decoder updates the table during an initial pixel-0 run.
    let mut populated = [false; 64];
    let mut run: usize = 0;
    let mut literals: Vec<[u8; 3]> = Vec::with_capacity(4);

    for (idx, px) in pixels.enumerate() {
        if idx == 0 && force_first_rgba {
            out.push(0x6A);
            out.extend_from_slice(&px);
            prev = px;
            let h = hash_rgba(px);
            table[h] = px;
            populated[h] = true;
            continue;
        }

        if px == prev {
            flush_literals(&mut out, &mut literals);
            run += 1;
            continue;
        }

        if run > 0 {
            emit_run(&mut out, run);
            run = 0;
        }

        let h = hash_rgba(px);
        if populated[h] && table[h] == px {
            flush_literals(&mut out, &mut literals);
            out.push(u8::try_from(h).expect("hash < 64"));
            prev = px;
            continue;
        }

        if px[3] != prev[3] {
            flush_literals(&mut out, &mut literals);
            out.push(0x6A);
            out.extend_from_slice(&px);
            prev = px;
            table[h] = px;
            populated[h] = true;
            continue;
        }

        if let Some(op) = try_short_delta(prev, px) {
            flush_literals(&mut out, &mut literals);
            out.push(op);
            prev = px;
            table[h] = px;
            populated[h] = true;
            continue;
        }

        if let Some([b0, b1]) = try_luma_delta(prev, px) {
            flush_literals(&mut out, &mut literals);
            out.push(b0);
            out.push(b1);
            prev = px;
            table[h] = px;
            populated[h] = true;
            continue;
        }

        // Batch up to 4 RGB literals in a single FC..=FF block.
        // Update prev and table immediately because the decoder updates them
        // after each literal in the block.
        literals.push([px[0], px[1], px[2]]);
        prev = px;
        table[h] = px;
        populated[h] = true;
        if literals.len() == 4 {
            flush_literals(&mut out, &mut literals);
        }
    }

    flush_literals(&mut out, &mut literals);
    if run > 0 {
        emit_run(&mut out, run);
    }

    out
}

fn flush_literals(out: &mut Vec<u8>, literals: &mut Vec<[u8; 3]>) {
    if literals.is_empty() {
        return;
    }
    let count = literals.len();
    debug_assert!((1..=4).contains(&count));
    out.push(0xFC | u8::try_from(count - 1).expect("1..=4"));
    for rgb in literals.drain(..) {
        out.extend_from_slice(&rgb);
    }
}

fn emit_run(out: &mut Vec<u8>, mut remaining: usize) {
    // Long run E0..=FB: (2 + low5) * 32 -> 64..=928 pixels.
    while remaining >= 64 {
        let chunks = (remaining / 32).min(29);
        out.push(0xE0 | u8::try_from(chunks - 2).expect("2..=29"));
        remaining -= chunks * 32;
    }
    // Short run C0..=DF: 1 + low5 -> 1..=32 pixels.
    while remaining > 0 {
        let take = remaining.min(32);
        out.push(0xC0 | u8::try_from(take - 1).expect("1..=32"));
        remaining -= take;
    }
}

#[allow(clippy::cast_possible_wrap, clippy::cast_sign_loss)]
fn try_short_delta(prev: [u8; 4], px: [u8; 4]) -> Option<u8> {
    let dr = px[0].wrapping_sub(prev[0]) as i8;
    let dg = px[1].wrapping_sub(prev[1]) as i8;
    let db = px[2].wrapping_sub(prev[2]) as i8;
    if (-2..=1).contains(&dr) && (-2..=1).contains(&dg) && (-2..=1).contains(&db) {
        let op = 0x40 | (((dr + 2) as u8) << 4) | (((dg + 2) as u8) << 2) | ((db + 2) as u8);
        if op != 0x6A {
            return Some(op);
        }
    }
    None
}

#[allow(clippy::cast_possible_wrap, clippy::cast_sign_loss)]
fn try_luma_delta(prev: [u8; 4], px: [u8; 4]) -> Option<[u8; 2]> {
    let dr = px[0].wrapping_sub(prev[0]) as i8;
    let dg = px[1].wrapping_sub(prev[1]) as i8;
    let db = px[2].wrapping_sub(prev[2]) as i8;
    let red_rel = dr.wrapping_sub(dg);
    let blue_rel = db.wrapping_sub(dg);
    if (-32..=31).contains(&dg) && (-8..=7).contains(&red_rel) && (-8..=7).contains(&blue_rel) {
        let b0 = 0x80 | ((dg + 32) as u8);
        let b1 = (((red_rel + 8) as u8) << 4) | ((blue_rel + 8) as u8);
        return Some([b0, b1]);
    }
    None
}
