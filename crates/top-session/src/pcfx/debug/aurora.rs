// SPDX-License-Identifier: MPL-2.0
//! Owned passive PC-FXGA register, FIFO and buffer views.

use alloc::vec::Vec;
use top_core::{
    System,
    pcfx::{AuroraDebugPlane, Pcfx, huc6261::VdcPixel},
};
use top_host_api::{DebugError, DebugRgba, PcfxAuroraImage, PcfxAuroraRequest, PcfxAuroraView};

use crate::debug::pcfx_events::Capture;

pub(super) fn capture(
    system: &System<Pcfx>,
    request: PcfxAuroraRequest,
    capture: Option<bool>,
    recent: Option<&Capture>,
) -> Result<PcfxAuroraView, DebugError> {
    let aurora = system.pcfx_aurora().ok_or(DebugError::Unsupported)?;
    let view = aurora.debug_view();
    let plane = match request {
        PcfxAuroraRequest::Display(buffer) => Some(AuroraDebugPlane::Display(buffer)),
        PcfxAuroraRequest::Depth => Some(AuroraDebugPlane::Depth),
        PcfxAuroraRequest::Texture(bank) => Some(AuroraDebugPlane::Texture(bank)),
        PcfxAuroraRequest::Registers | PcfxAuroraRequest::Fifo => None,
    };
    let image = plane
        .map(|plane| capture_image(system, plane, view.texel_bits))
        .transpose()?;
    Ok(PcfxAuroraView {
        request,
        registers: view.registers,
        mode: view.mode,
        line: view.line,
        dot: view.dot,
        front: view.front,
        irq: view.irq,
        banks: view.banks,
        texel_bits: view.texel_bits,
        fifo: view.fifo[..usize::from(view.fifo_len)].to_vec(),
        packet: view.packet,
        capture,
        recent_commands: recent.map_or_else(Vec::new, Capture::recent_aurora_commands),
        image,
    })
}

fn capture_image(
    system: &System<Pcfx>,
    plane: AuroraDebugPlane,
    texel_bits: u8,
) -> Result<PcfxAuroraImage, DebugError> {
    let aurora = system.pcfx_aurora().ok_or(DebugError::Unsupported)?;
    let (width, height) = aurora.debug_size(plane).ok_or(DebugError::InvalidTarget)?;
    let count = usize::from(width) * usize::from(height);
    let mut image = DebugRgba {
        width,
        height,
        pixels: Vec::with_capacity(count),
    };
    let mut words = Vec::with_capacity(count);
    let offsets = system
        .pcfx_encoder()
        .planes
        .map(|plane| plane.palette_offset);
    let color = |out: u16| match plane {
        AuroraDebugPlane::Display(_) => {
            let pixel = VdcPixel::from_bits(out);
            if pixel.pen() == 0 {
                [0; 4]
            } else {
                super::video::opaque(super::video::indexed(
                    system,
                    offsets[4 + usize::from(pixel.sprite())],
                    pixel.colour(),
                ))
            }
        }
        AuroraDebugPlane::Depth => {
            let gray = out.to_be_bytes()[0];
            [gray, gray, gray, 255]
        }
        AuroraDebugPlane::Texture(_) => {
            let gray = (out >> (texel_bits - 8)).to_le_bytes()[0];
            [gray, gray, gray, 255]
        }
    };
    for y in 0..height {
        for x in 0..width {
            let (word, out) = aurora
                .debug_sample(plane, x, y)
                .ok_or(DebugError::InvalidTarget)?;
            words.push(word);
            image.pixels.push(color(out));
        }
    }
    Ok(PcfxAuroraImage { image, words })
}
