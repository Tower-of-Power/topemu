// SPDX-License-Identifier: MPL-2.0
//! Desktop OpenGL renderer on a shell-owned context, or surfaceless EGL on Linux.
#![deny(unsafe_code)]
#![cfg(any(target_os = "linux", target_os = "macos"))]

#[allow(unsafe_code)]
mod dither;
#[cfg(target_os = "linux")]
#[allow(unsafe_code)]
mod egl;
#[allow(unsafe_code)]
mod renderer;
#[allow(unsafe_code)]
mod shader;

#[derive(Debug)]
pub struct InitError(pub(crate) String);
impl std::fmt::Display for InitError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}
impl std::error::Error for InitError {}

#[cfg(target_os = "linux")]
pub use egl::EglDevice;
pub use renderer::{Detached, GlBackend, WindowContext};
pub use shader::Shader;
pub use top_shader::{BuiltIn, Preset};

#[cfg(all(test, target_os = "linux"))]
mod conformance;
