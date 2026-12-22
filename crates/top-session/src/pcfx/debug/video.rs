// SPDX-License-Identifier: MPL-2.0
//! Build owned video snapshots from the current PC-FX cut.

use alloc::{boxed::Box, vec::Vec};
use top_core::{
    System,
    pcfx::{
        KING_FIRST_RASTER, KING_LAST_RASTER, KING_LINE_PIXELS, Pcfx, PcfxKingPixel as BgPixel,
        PcfxRainbowPixel as Pixel, PcfxVdc,
        huc6261::{Huc6261Regs, Yuv},
    },
};
use top_host_api::{
    DebugRgba, Huc6270Request, Huc6270View, PcfxAffine, PcfxEncoderView, PcfxKingLayer,
    PcfxKingView, PcfxKramView, PcfxPlaneView, PcfxRainbowView, PcfxVideoRequest, PcfxVideoView,
};

pub(super) fn capture(system: &System<Pcfx>, request: PcfxVideoRequest) -> PcfxVideoView {
    match request {
        PcfxVideoRequest::VdcA(request) => {
            PcfxVideoView::VdcA(Box::new(vdc(system, PcfxVdc::A, request)))
        }
        PcfxVideoRequest::VdcB(request) => {
            PcfxVideoView::VdcB(Box::new(vdc(system, PcfxVdc::B, request)))
        }
        PcfxVideoRequest::King { layer } => {
            PcfxVideoView::King(Box::new(king(system, layer.min(3))))
        }
        PcfxVideoRequest::Kram { start } => {
            let king = system.pcfx_king();
            let end = u32::try_from(king.kram.len() / 2).unwrap_or_default();
            let start = (start & !127).min(end.saturating_sub(128));
            let words = (start..(start + 128).min(end))
                .map(|address| {
                    let i = address as usize * 2;
                    u16::from_be_bytes([king.kram[i], king.kram[i + 1]])
                })
                .collect();
            PcfxVideoView::Kram(PcfxKramView { start, end, words })
        }
        PcfxVideoRequest::Rainbow => PcfxVideoView::Rainbow(Box::new(rainbow(system))),
        PcfxVideoRequest::Encoder => PcfxVideoView::Encoder(Box::new(encoder(system))),
    }
}

pub(super) fn indexed(system: &System<Pcfx>, offset: u8, pen: u8) -> Yuv {
    let index = (u16::from(pen) + 2 * u16::from(offset)) & 1023;
    Yuv::from_palette(system.pcfx_peek_palette(index).unwrap_or_default())
}

pub(super) fn opaque(yuv: Yuv) -> [u8; 4] {
    let [r, g, b] = yuv.to_rgb();
    [r, g, b, 255]
}

fn vdc(system: &System<Pcfx>, chip: PcfxVdc, request: Huc6270Request) -> Huc6270View {
    let offsets = system
        .pcfx_encoder()
        .planes
        .map(|plane| plane.palette_offset);
    crate::debug::huc6270::capture(system.pcfx_vdc(chip), request, |sprite, index| {
        indexed(system, offsets[4 + usize::from(sprite)], index).to_rgb()
    })
}

fn king(system: &System<Pcfx>, layer: u8) -> PcfxKingView {
    let king = system.pcfx_king();
    let height = KING_LAST_RASTER - KING_FIRST_RASTER + 1;
    let width = u16::try_from(KING_LINE_PIXELS).unwrap_or_default();
    let offset = system.pcfx_encoder().planes[usize::from(layer)].palette_offset;
    let mut pixels = Vec::with_capacity(usize::from(width) * usize::from(height));
    system.pcfx_preview_king_layer(usize::from(layer), |pixel| {
        pixels.push(match pixel {
            BgPixel::Transparent => [0; 4],
            BgPixel::Indexed(pen) => opaque(indexed(system, offset, pen)),
            BgPixel::Yuv { y, u, v } => opaque(Yuv::new(y, u, v)),
        });
    });
    PcfxKingView {
        layer,
        line: king.raster,
        clock: king.line_clock,
        status: king.status,
        layers: king.layers.map(|layer| PcfxKingLayer {
            mode: layer.mode,
            priority: layer.priority,
            scroll: layer.scroll,
            main_size: layer.main_size,
            sub_size: layer.sub_size,
            main_bases: layer.main_bases,
            sub_bases: layer.sub_bases,
            wraps: layer.wraps,
            affine: layer.affine.map(|affine| PcfxAffine {
                matrix: affine.matrix,
                center: affine.center,
            }),
        }),
        program: king.program.to_vec(),
        image: DebugRgba {
            width,
            height,
            pixels,
        },
    }
}

fn rainbow(system: &System<Pcfx>) -> PcfxRainbowView {
    let offset = system.pcfx_encoder().planes[6].palette_offset;
    let height = system.pcfx_rainbow_height();
    let image = (height != 0).then(|| DebugRgba {
        width: 256,
        height: u16::try_from(height).unwrap_or_default(),
        pixels: (0..height)
            .map_while(|row| system.pcfx_peek_rainbow_line(row))
            .flatten()
            .map(|pixel| match pixel {
                Pixel::Transparent => [0; 4],
                Pixel::Palette(index) => opaque(indexed(system, offset, index)),
                Pixel::Yuv { y, u, v } => opaque(Yuv::new(y, u, v)),
            })
            .collect(),
    });
    let view = system.pcfx_rainbow();
    let [y, u, v] = view.registers.null_yuv;
    PcfxRainbowView {
        image,
        registers: [
            view.registers.control,
            view.registers.hscroll,
            view.registers.hsync,
            y,
            u,
            v,
        ],
        phase: view.phase as u8,
        window: view.window_remaining,
        row: view.read_row,
        marker: view.block_type,
        remaining: view.stored_bytes_remaining,
        scanned: view.header_bytes_scanned,
        rle_pixels: view.rle_pixels,
        jpeg: [view.jpeg_column, view.jpeg_block, view.jpeg_bits],
        no_header: view.no_header,
        restarted: view.marker_restart,
    }
}

fn encoder(system: &System<Pcfx>) -> PcfxEncoderView {
    let view = system.pcfx_encoder();
    let mut rank = view.planes.map(|plane| PcfxPlaneView {
        plane: plane.plane as u8,
        enabled: plane.enabled,
        priority: plane.priority,
        blend_pair: plane.blend_pair,
        palette_offset: plane.palette_offset,
    });
    rank.sort_by_key(|plane| (plane.priority, plane.plane));
    PcfxEncoderView {
        line: view.raster,
        clock: view.line_clock,
        status: view.status,
        palette_address: view.palette_address,
        palette_latch: view.palette_latch,
        planes: rank,
        live: registers(view.registers),
        latched: registers(view.latched),
    }
}

fn registers(r: Huc6261Regs) -> [u16; 19] {
    let [cpo1, cpo2, cpo3, cpo4] = r.cpo;
    let [pri1, pri2] = r.pri;
    let [cky, cku, ckv] = r.key;
    let [a1, b1, a2, b2, a3, b3] = r.coefficient;
    [
        r.cr, cpo1, cpo2, cpo3, cpo4, pri1, pri2, cky, cku, ckv, r.ccr, r.ble, r.spbl, a1, b1, a2,
        b2, a3, b3,
    ]
}
