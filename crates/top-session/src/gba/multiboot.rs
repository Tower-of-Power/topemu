// SPDX-License-Identifier: MPL-2.0
//! Host launch of multiboot (`.mb`) images. The composition and both boot
//! paths are specified in `top_core::gba::multiboot`.

use core::num::NonZeroU64;
use top_core::gba::{
    GbaConfigError, GbaConsole, GbaFirmwareSource, GbaMultibootImage, GbaMultibootTransfer,
};

use super::{
    GbaSession,
    link::{GbaLinkSession, GbaLinkSessionError},
};

pub use top_core::gba::GbaMultibootError;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GbaMultibootLaunchError {
    Image(GbaMultibootError),
    Direct(GbaConfigError),
    Cable(GbaLinkSessionError),
}

impl GbaSession {
    /// Start an image through the direct EWRAM preset. It has its own boot
    /// identity and holds no integrity claim.
    ///
    /// # Errors
    /// Refuses unapproved explicit stock firmware.
    pub fn launch_multiboot_direct(
        console: GbaConsole,
        instance: NonZeroU64,
        image: &GbaMultibootImage,
        source: GbaFirmwareSource,
        stock: Option<&[u8]>,
    ) -> Result<Self, GbaMultibootLaunchError> {
        let config = image
            .direct_config(console, instance, source, stock)
            .map_err(GbaMultibootLaunchError::Image)?;
        Self::from_config(config).map_err(GbaMultibootLaunchError::Direct)
    }
}

impl GbaLinkSession {
    /// Start an image over the cable: seat 0 is the synthetic sender and seat
    /// 1 the cartridge-less receiver, which the host presents and controls.
    ///
    /// # Errors
    /// Refuses unapproved explicit stock firmware.
    pub fn launch_multiboot(
        console: GbaConsole,
        instance: NonZeroU64,
        image: &GbaMultibootImage,
        transfer: GbaMultibootTransfer,
        source: GbaFirmwareSource,
        stock: Option<&[u8]>,
    ) -> Result<Self, GbaMultibootLaunchError> {
        let config = image
            .cable_config(console, instance, transfer, source, stock)
            .map_err(GbaMultibootLaunchError::Image)?;
        Self::from_config(config).map_err(GbaMultibootLaunchError::Cable)
    }
}
