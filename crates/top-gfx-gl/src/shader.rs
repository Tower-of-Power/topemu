// SPDX-License-Identifier: MPL-2.0
use std::{
    any::Any,
    panic::{AssertUnwindSafe, catch_unwind},
    sync::Arc,
};

use glow::HasContext;
use std::io::Write;
use top_gfx::ShaderChain;
use top_shader::{
    Preset, Size, Viewport,
    gl::{FilterChain, FilterChainOptions, GLImage},
};

/// A preset request. GPU resources are owned by the drawing device.
pub struct Shader {
    pub(crate) preset: Preset,
    failure: Option<String>,
}

impl Shader {
    #[must_use]
    pub const fn new(preset: Preset) -> Self {
        Self {
            preset,
            failure: None,
        }
    }

    /// The error for a preset that fell back to the direct blit.
    #[must_use]
    pub fn failure(&self) -> Option<&str> {
        self.failure.as_deref()
    }

    pub(crate) fn report(&mut self, message: &str) {
        if self.failure.as_deref() != Some(message) {
            // Best effort: a closed or full stderr must not unwind here.
            let _ = writeln!(
                std::io::stderr(),
                "topemu: shader preset {}: {message}",
                self.preset
            );
            self.failure = Some(message.into());
        }
    }

    pub(crate) fn drew(&mut self) {
        self.failure = None;
    }
}

impl ShaderChain for Shader {
    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}

pub(crate) struct ActiveShader {
    pub preset: Preset,
    pub mipmap_input: bool,
    chain: Result<FilterChain, String>,
    frame: usize,
}

impl ActiveShader {
    /// The supplied context must be current.
    pub unsafe fn new(gl: &Arc<glow::Context>, preset: Preset) -> Self {
        let mut mipmap_input = false;
        let chain = preset.load().and_then(|pack| {
            mipmap_input = pack.passes[0].meta.mipmap_input;
            // SAFETY: The caller owns the current GL context for this chain.
            unsafe {
                FilterChain::load_from_pack(
                    pack,
                    Arc::clone(gl),
                    Some(&FilterChainOptions {
                        glsl_version: if cfg!(target_os = "macos") { 410 } else { 330 },
                        disable_cache: true,
                        ..FilterChainOptions::default()
                    }),
                )
            }
            .map_err(|error| error.to_string())
        });
        Self {
            preset,
            mipmap_input,
            chain,
            frame: 0,
        }
    }

    /// Both images and the filter chain must belong to the current context.
    pub unsafe fn render(&mut self, source: GLImage, output: &GLImage) {
        let Ok(chain) = &mut self.chain else { return };
        let viewport = Viewport::new_render_target_sized_origin(output, None).unwrap();
        // SAFETY: Input and output have distinct live names in the current context.
        let result = catch_unwind(AssertUnwindSafe(|| unsafe {
            chain
                .frame(&source, &viewport, self.frame, None)
                .map_err(|error| error.to_string())
        }));
        match result {
            Ok(Ok(())) => self.frame = self.frame.wrapping_add(1),
            Ok(Err(error)) => self.reject(error),
            Err(_) => self.reject("the OpenGL shader runtime aborted the pass".into()),
        }
    }

    pub fn reject(&mut self, error: String) {
        self.chain = Err(error);
    }

    pub fn failure(&self) -> Option<&str> {
        self.chain.as_ref().err().map(String::as_str)
    }
}

/// Allocates or resizes a dedicated output so a failed chain cannot
/// overwrite the composed target or the input used for the fallback.
pub(crate) unsafe fn output_image(
    gl: &glow::Context,
    image: &mut GLImage,
    [width, height]: [i32; 2],
) -> Result<(), String> {
    let size = Size {
        width: width.unsigned_abs(),
        height: height.unsigned_abs(),
    };
    if image.handle.is_some() && image.size == size {
        return Ok(());
    }
    // SAFETY: The context is current, the caller validated both dimensions,
    // and tex_image_2d allocates storage without reading any client memory.
    unsafe {
        if image.handle.is_none() {
            image.handle = Some(gl.create_texture()?);
        }
        let nearest = i32::try_from(glow::NEAREST).unwrap();
        gl.active_texture(glow::TEXTURE0);
        gl.bind_texture(glow::TEXTURE_2D, image.handle);
        gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MIN_FILTER, nearest);
        gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MAG_FILTER, nearest);
        gl.tex_image_2d(
            glow::TEXTURE_2D,
            0,
            i32::try_from(glow::RGBA8).unwrap(),
            width,
            height,
            0,
            glow::RGBA,
            glow::UNSIGNED_BYTE,
            glow::PixelUnpackData::Slice(None),
        );
        let error = gl.get_error();
        if error != glow::NO_ERROR {
            image.size = Size {
                width: 0,
                height: 0,
            };
            return Err(format!(
                "allocating shader output: OpenGL error {error:#06x}"
            ));
        }
    }
    image.size = size;
    image.format = glow::RGBA8;
    Ok(())
}
