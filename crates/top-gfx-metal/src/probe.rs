// SPDX-License-Identifier: MPL-2.0
//! What the Metal device of this system can do.

use std::sync::OnceLock;

use top_gfx::draw3d::{InternalScale, MetalDeviceCapabilities, MetalProbe};

use crate::MAX_SCALE;
use crate::device::Device;

/// Side of the largest texture that an Apple device of family 7 or later takes
/// (Apple, "Metal Feature Set Tables").
const MAX_TEXTURE_DIM: u32 = 16_384;

/// Asks the system for its default Metal device. The answer is kept for the
/// life of the process.
///
/// Only an Apple design with tile memory counts as available: it is the only
/// kind on which the renderer has been compared with the model.
#[derive(Clone, Copy, Debug, Default)]
pub struct SystemMetalProbe;

impl MetalProbe for SystemMetalProbe {
    fn probe(&self) -> MetalDeviceCapabilities {
        static ANSWER: OnceLock<(MetalDeviceCapabilities, String)> = OnceLock::new();
        let (capabilities, name) = ANSWER.get_or_init(|| match Device::open() {
            Ok(device) if device.apple_family() => (
                MetalDeviceCapabilities {
                    available: true,
                    apple_silicon_tile_memory: true,
                    programmable_blending: true,
                    float32_depth_stencil: true,
                    max_texture_dim: MAX_TEXTURE_DIM,
                    max_scale: u8::try_from(MAX_SCALE)
                        .ok()
                        .and_then(|scale| InternalScale::new(scale).ok())
                        .unwrap_or_default(),
                    device_name: "",
                },
                device.name(),
            ),
            _ => (MetalDeviceCapabilities::UNAVAILABLE, String::new()),
        });
        MetalDeviceCapabilities {
            device_name: if capabilities.available {
                name
            } else {
                capabilities.device_name
            },
            ..*capabilities
        }
    }
}
