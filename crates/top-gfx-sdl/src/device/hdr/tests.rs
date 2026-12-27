// SPDX-License-Identifier: MPL-2.0
use super::*;
use sdl3_sys::everything::{
    SDL_BLENDMODE_NONE, SDL_CreateTexture, SDL_DownloadFromGPUTexture, SDL_FColor, SDL_FPoint,
    SDL_FRect, SDL_GPUTextureRegion, SDL_GPUTextureTransferInfo, SDL_PIXELFORMAT_RGB565,
    SDL_PIXELFORMAT_RGBA32, SDL_PIXELFORMAT_XRGB1555, SDL_PIXELFORMAT_XRGB8888, SDL_RenderGeometry,
    SDL_RenderTexture, SDL_SetRenderTarget, SDL_SetTextureBlendMode, SDL_TEXTUREACCESS_STATIC,
    SDL_TEXTUREACCESS_TARGET, SDL_UpdateTexture, SDL_Vertex,
};
use std::ptr;
use top_gfx::{
    Blend,
    hdr::{AutoHdrMode, decode_srgb},
};

#[test]
fn composition_requires_a_working_pipeline_and_prefers_extended_linear() {
    let first = choose_output(|_| Some(())).unwrap().0;
    assert_eq!(first.space, HdrOutputSpace::ExtendedLinear);
    assert_eq!(first.format, TextureFormat::R16g16b16a16Float);
    let fallback = choose_output(|o| (o.space != first.space).then_some(()))
        .unwrap()
        .0;
    assert_eq!(fallback.space, HdrOutputSpace::Hdr10Pq);
    assert_eq!(fallback.format, TextureFormat::R10g10b10a2Unorm);
    assert!(choose_output(|_| None::<()>).is_none());
}

// Grey ramp, saturated sprites, a hue sweep, then six mesh backgrounds.
fn chart() -> Vec<[u8; 3]> {
    (0..=255)
        .map(|code| [code; 3])
        .chain([
            [255, 0, 0],
            [0, 0, 255],
            [0, 255, 255],
            [255, 255, 0],
            [255, 0, 255],
            [255, 215, 15],
            [0, 255, 0],
            [145, 180, 204],
        ])
        .chain((8..250).map(|code| [code, 255, 255 - code]))
        .chain([[128; 3], [64; 3]])
        .chain([[255; 3]; 4])
        .collect()
}

fn paint(renderer: &Offscreen, chart: &[[u8; 3]]) -> NonNull<SDL_GPUTexture> {
    assert_eq!(chart.len(), 512);
    let raw = renderer.0.as_ptr();
    // Use the desktop's XRGB source with a zero padding byte. The RGB
    // sampling path must still mark a source copy opaque.
    let mut xrgb: Vec<_> = chart
        .iter()
        .map(|&[r, g, b]| u32::from_be_bytes([0, r, g, b]))
        .collect();
    xrgb[256..258].fill(0); // Only the packed sources can paint these sprites.
    // SAFETY: this offscreen renderer owns the textures until destruction.
    // The full 256 x 2 XRGB source occupies two tightly packed 1024-byte rows.
    unsafe {
        let target = SDL_CreateTexture(
            raw,
            SDL_PIXELFORMAT_RGBA32,
            SDL_TEXTUREACCESS_TARGET,
            256,
            2,
        );
        let game = SDL_CreateTexture(
            raw,
            SDL_PIXELFORMAT_XRGB8888,
            SDL_TEXTUREACCESS_STATIC,
            256,
            2,
        );
        assert!(!game.is_null() && !target.is_null());
        assert!(SDL_UpdateTexture(
            game,
            ptr::null(),
            xrgb.as_ptr().cast(),
            1024
        ));
        assert!(SDL_SetRenderTarget(raw, target));
        assert!(SDL_SetTextureBlendMode(game, SDL_BLENDMODE_NONE));
        assert!(SDL_RenderTexture(raw, game, ptr::null(), ptr::null()));
        paint_packed_sources(raw);
        paint_overlays(raw);
        renderer.submit(NonNull::new(target).unwrap()).unwrap()
    }
}

// Draw the red and blue sprites through SDL's two packed 16-bit source
// paths. Both must set the opaque game marker.
fn paint_packed_sources(raw: *mut SDL_Renderer) {
    for (x, format, pixel) in [
        (0.0, SDL_PIXELFORMAT_RGB565, 0xf800_u16),
        (1.0, SDL_PIXELFORMAT_XRGB1555, 0x001f_u16),
    ] {
        let dst = SDL_FRect {
            x,
            y: 1.0,
            w: 1.0,
            h: 1.0,
        };
        // SAFETY: the live renderer owns the texture. Its single texel
        // occupies exactly the two bytes of the native-endian source.
        unsafe {
            let game = SDL_CreateTexture(raw, format, SDL_TEXTUREACCESS_STATIC, 1, 1);
            assert!(!game.is_null());
            assert!(SDL_UpdateTexture(
                game,
                ptr::null(),
                ptr::from_ref(&pixel).cast(),
                2
            ));
            assert!(SDL_SetTextureBlendMode(game, SDL_BLENDMODE_NONE));
            assert!(SDL_RenderTexture(raw, game, ptr::null(), &raw const dst));
        }
    }
}

fn paint_overlays(raw: *mut SDL_Renderer) {
    // SAFETY: the live renderer owns the white texel. Each indexed quad
    // covers exactly one pixel in the second row of the chart.
    unsafe {
        let atlas = SDL_CreateTexture(raw, SDL_PIXELFORMAT_RGBA32, SDL_TEXTUREACCESS_STATIC, 1, 1);
        assert!(!atlas.is_null());
        assert!(SDL_UpdateTexture(
            atlas,
            ptr::null(),
            [255_u8; 4].as_ptr().cast(),
            4
        ));
        for (x, blend, c, a) in [
            (250.0, Blend::Multiply, 0.5, 1.0),
            (251.0, Blend::Premultiplied, 0.25, 0.5),
            (252.0, Blend::Premultiplied, 1.0, 1.0),
            (253.0, Blend::Premultiplied, 0.5, 0.5),
            (254.0, Blend::Premultiplied, 0.25, 0.0),
            (255.0, Blend::Multiply, 1.0, 1.0),
        ] {
            let vertices =
                [(x, 1.0), (x + 1.0, 1.0), (x, 2.0), (x + 1.0, 2.0)].map(|(x, y)| SDL_Vertex {
                    position: SDL_FPoint { x, y },
                    color: SDL_FColor {
                        r: c,
                        g: c,
                        b: c,
                        a,
                    },
                    tex_coord: SDL_FPoint { x: 0.5, y: 0.5 },
                });
            assert!(SDL_SetTextureBlendMode(
                atlas,
                crate::device::mesh_blend(blend, true)
            ));
            assert!(SDL_RenderGeometry(
                raw,
                atlas,
                vertices.as_ptr(),
                4,
                [0, 1, 3, 0, 3, 2].as_ptr(),
                6
            ));
        }
    }
}

fn read_pixels(
    gpu: &gpu::Device,
    cmd: gpu::CommandBuffer,
    target: &gpu::Texture<'_>,
) -> Vec<[f32; 4]> {
    let buffer = gpu
        .create_transfer_buffer()
        .with_usage(gpu::TransferBufferUsage::DOWNLOAD)
        .with_size(512 * 16)
        .build()
        .unwrap();
    let copy = gpu.begin_copy_pass(&cmd).unwrap();
    let source = SDL_GPUTextureRegion {
        texture: target.raw(),
        w: 256,
        h: 2,
        d: 1,
        ..SDL_GPUTextureRegion::default()
    };
    let destination = SDL_GPUTextureTransferInfo {
        transfer_buffer: buffer.raw(),
        pixels_per_row: 256,
        rows_per_layer: 2,
        offset: 0,
    };
    // SAFETY: target and buffer describe the same 512 RGBA32F pixels and
    // live through the fence. The mapped slice is copied before unmapping.
    unsafe {
        SDL_DownloadFromGPUTexture(copy.raw(), &raw const source, &raw const destination);
    }
    gpu.end_copy_pass(copy);
    let fence = cmd.submit_and_acquire_fence(gpu).unwrap();
    gpu.wait_fences(true, &[fence]).unwrap();
    let mapped = buffer.map::<[f32; 4]>(gpu, false);
    let result = mapped.mem().to_vec();
    mapped.unmap();
    result
}

// CI provisions Mesa for the blocking shards. Developers without Vulkan
// can still run the remaining surface tests on SDL's software driver.
fn unavailable(reason: &str) {
    let error = sdl3::get_error();
    assert!(
        std::env::var_os("TOP_REQUIRE_VULKAN").is_none(),
        "{reason}: {error}"
    );
    eprintln!("skipped: {reason}: {error}");
}

#[test]
fn offscreen_vulkan_fragment_matches_both_cpu_encoders_and_protects_ui() {
    assert!(sdl3::hint::set_with_priority(
        "SDL_VIDEO_DRIVER",
        "offscreen",
        &sdl3::hint::Hint::Override,
    ));
    let sdl = sdl3::init().unwrap();
    let Ok(video) = sdl.video() else {
        unavailable("SDL offscreen video driver unavailable");
        return;
    };
    assert_eq!(video.current_video_driver(), "offscreen");
    let Ok(gpu) = gpu::Device::new(&video, ShaderFormat::SPIRV, false) else {
        unavailable("no offscreen Vulkan device");
        return;
    };
    let renderer = Offscreen::new(&gpu).unwrap();
    let mut chart = chart();
    let source = paint(&renderer, &chart);
    // The marker must change without changing encoded SDL RGB blending.
    chart[506] = [64; 3]; // 128 * 0.5
    chart[507] = [96; 3]; // round(255 * 0.25 + 64 * 0.5)
    // Compare before quantization, on a full float target.
    let format = TextureFormat::R32g32b32a32Float;
    let pass = Pass::new(&gpu, format).unwrap();
    let target = gpu
        .create_texture(
            gpu::TextureCreateInfo::new()
                .with_format(format)
                .with_usage(gpu::TextureUsage::COLOR_TARGET)
                .with_width(256)
                .with_height(2)
                .with_layer_count_or_depth(1)
                .with_num_levels(1),
        )
        .unwrap();
    let full = Some(Rect {
        x: 0,
        y: 0,
        width: 256,
        height: 2,
    });
    let left = Some(Rect {
        x: 1,
        y: 1,
        width: 2,
        height: 1,
    });
    let right = Some(Rect {
        x: 5,
        y: 1,
        width: 2,
        height: 1,
    });
    for output in OUTPUTS {
        Pass::new(&gpu, output.format).unwrap();
        for mode in [
            AutoHdrMode::Subtle,
            AutoHdrMode::Balanced,
            AutoHdrMode::Vivid,
        ] {
            let settings = HdrSettings {
                mode,
                paper_white_nits: Some(300),
                peak_nits: None,
            };
            for edr in [true, false] {
                let white = if edr { 1.0 } else { 2.5 };
                let map = Mapping::resolve(settings, 1, white, 8.0, edr).unwrap();
                // Independent expectations for all four edges, the gap
                // between compare panes and a library retaining the source.
                for games in [[full, None], [left, right], [None; 2]] {
                    let cmd = gpu.acquire_command_buffer().unwrap();
                    let uniforms = map.uniforms(output.space, games);
                    pass.draw(&gpu, &cmd, source, &target, &uniforms).unwrap();
                    let pixels = read_pixels(&gpu, cmd, &target);
                    assert_eq!(pixels.len(), chart.len());
                    for (i, (&rgb, pixel)) in chart.iter().zip(pixels).enumerate() {
                        let game = if games[0] == full {
                            i < 506
                        } else {
                            games[0] == left && matches!(i, 257 | 258 | 261 | 262)
                        };
                        compare_pixel(map, output.space, game, rgb, pixel, i);
                    }
                }
            }
        }
    }
    println!("compared 512 Vulkan samples in each of 36 HDR configurations");
}

fn compare_pixel(
    map: Mapping,
    output: HdrOutputSpace,
    game: bool,
    rgb: [u8; 3],
    pixel: [f32; 4],
    index: usize,
) {
    let mut light = decode_srgb(rgb);
    if game {
        light = map.params.expand_pixel_linear(light);
    }
    let expected = match output {
        HdrOutputSpace::Hdr10Pq => map.params.encode_hdr10_pq(light),
        HdrOutputSpace::ExtendedLinear => map
            .params
            .encode_extended_linear(light)
            .map(|c| f64::from(c * if game { map.game_scale } else { map.ui_scale })),
        HdrOutputSpace::Sdr => unreachable!(),
    };
    // GPU pow and dot need not round as on the CPU. Compare RGBA32F well
    // below one output code, including signed extended-linear components.
    for (got, want) in pixel.into_iter().zip(expected) {
        assert!(
            (f64::from(got) - want).abs() < 0.0001,
            "{output:?} {map:?} pixel {index} game={game}: {got} vs {want}",
        );
        if !game && output == HdrOutputSpace::ExtendedLinear {
            assert!((0.0..=map.ui_scale).contains(&got));
            if rgb == [255; 3] {
                assert_eq!(got.to_bits(), map.ui_scale.to_bits());
            }
        }
    }
    assert_eq!(pixel[3].to_bits(), 1.0_f32.to_bits());
}
