// SPDX-License-Identifier: MPL-2.0
use super::*;
use sdl3_sys::everything::{
    SDL_BLENDMODE_NONE, SDL_CreateTexture, SDL_DownloadFromGPUTexture, SDL_FRect,
    SDL_GPUTextureRegion, SDL_GPUTextureTransferInfo, SDL_PIXELFORMAT_RGBA32, SDL_RenderFillRect,
    SDL_RenderTexture, SDL_SetRenderDrawColor, SDL_SetRenderTarget, SDL_SetTextureAlphaMod,
    SDL_SetTextureBlendMode, SDL_TEXTUREACCESS_STATIC, SDL_TEXTUREACCESS_TARGET, SDL_UpdateTexture,
};
use std::ptr;
use top_gfx::hdr::{AutoHdrMode, decode_srgb};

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

// Two rows catch flips. The last sample is an opaque white UI rectangle.
fn chart() -> Vec<[u8; 4]> {
    (0..=255)
        .map(|code| [code, code, code, 255])
        .chain((0..=255).map(|code| [code, 255, 255 - code, 255]))
        .collect()
}

fn paint(renderer: &Offscreen, chart: &[[u8; 4]]) -> NonNull<SDL_GPUTexture> {
    assert_eq!(chart.len(), 512);
    let raw = renderer.0.as_ptr();
    let ui = SDL_FRect {
        x: 255.0,
        y: 1.0,
        w: 1.0,
        h: 1.0,
    };
    // SAFETY: this offscreen renderer owns both textures until destruction.
    // The full 256 x 2 RGBA source occupies two tightly packed 1024-byte rows.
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
            SDL_PIXELFORMAT_RGBA32,
            SDL_TEXTUREACCESS_STATIC,
            256,
            2,
        );
        assert!(!game.is_null() && !target.is_null());
        assert!(SDL_UpdateTexture(
            game,
            ptr::null(),
            chart.as_ptr().cast(),
            1024
        ));
        assert!(SDL_SetRenderTarget(raw, target));
        assert!(SDL_SetTextureBlendMode(game, SDL_BLENDMODE_NONE));
        assert!(SDL_SetTextureAlphaMod(game, 0));
        assert!(SDL_RenderTexture(raw, game, ptr::null(), ptr::null()));
        assert!(SDL_SetRenderDrawColor(raw, 255, 255, 255, 255));
        assert!(SDL_RenderFillRect(raw, &raw const ui));
        renderer.submit(NonNull::new(target).unwrap()).unwrap()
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
    let chart = chart();
    let source = paint(&renderer, &chart);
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
    for output in OUTPUTS {
        Pass::new(&gpu, output.format).unwrap();
        for mode in [
            AutoHdrMode::Subtle,
            AutoHdrMode::Balanced,
            AutoHdrMode::Vivid,
        ] {
            let settings = HdrSettings {
                mode,
                paper_white_nits: Some(200),
                peak_nits: None,
            };
            let map = Mapping::resolve(settings, 1, 2.5, 5.0, false).unwrap();
            let cmd = gpu.acquire_command_buffer().unwrap();
            pass.draw(&gpu, &cmd, source, &target, &map.uniforms(output.space))
                .unwrap();
            let pixels = read_pixels(&gpu, cmd, &target);
            assert_eq!(pixels.len(), chart.len());
            for (i, (&[r, g, b, _], pixel)) in chart.iter().zip(pixels).enumerate() {
                let light = if i == 511 {
                    [1.0; 3]
                } else {
                    map.params.expand_pixel_linear(decode_srgb([r, g, b]))
                };
                let expected = match output.space {
                    HdrOutputSpace::Hdr10Pq => map.params.encode_hdr10_pq(light),
                    HdrOutputSpace::ExtendedLinear => map
                        .params
                        .encode_extended_linear(light)
                        .map(|c| f64::from(c * map.scale)),
                    HdrOutputSpace::Sdr => unreachable!(),
                };
                for (got, want) in pixel.into_iter().zip(expected) {
                    assert!(
                        (f64::from(got) - want).abs() < 1.0 / 1023.0,
                        "{:?} {mode:?} pixel {i}: {got} vs {want}",
                        output.space
                    );
                }
            }
        }
    }
    println!("compared 512 Vulkan samples in each of six HDR configurations");
}
