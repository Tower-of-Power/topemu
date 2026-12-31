// SPDX-License-Identifier: MPL-2.0
//! The Metal device: compiled kernels, shared buffers and one blocking run.
//!
//! This is the only module of the crate with `unsafe` code. Its interface is
//! safe: a buffer is reached through its owner, and [`Device::run`] borrows
//! every buffer mutably until the device has finished with them.
//!
//! ## References
//!
//! 1. Apple, "Metal Shading Language Specification", version 4.1, §1.6
//!    (compiler options) and §8 (numerical compliance).
//! 2. Apple, "Metal" framework reference: `MTLDevice`, `MTLCompileOptions`,
//!    `MTLComputeCommandEncoder`.

#![allow(unsafe_code)]

use core::slice::{from_raw_parts, from_raw_parts_mut};

use objc2::rc::{Retained, autoreleasepool};
use objc2::runtime::{NSObjectProtocol, ProtocolObject};
use objc2::sel;
use objc2_foundation::NSString;
use objc2_metal::{
    MTLBuffer, MTLCommandBuffer, MTLCommandBufferStatus, MTLCommandEncoder, MTLCommandQueue,
    MTLCompileOptions, MTLComputeCommandEncoder, MTLComputePipelineState,
    MTLCreateSystemDefaultDevice, MTLDevice, MTLGPUFamily, MTLLibrary,
    MTLMathFloatingPointFunctions, MTLMathMode, MTLResourceOptions, MTLSize,
};

use top_pvr2::shade::Accumulators;

use crate::MetalError;

/// A device with its command queue.
pub struct Device {
    device: Retained<ProtocolObject<dyn MTLDevice>>,
    queue: Retained<ProtocolObject<dyn MTLCommandQueue>>,
}

/// One compiled kernel.
pub struct Kernel {
    state: Retained<ProtocolObject<dyn MTLComputePipelineState>>,
}

/// A buffer that the processor and the device share.
pub struct Buffer {
    buffer: Retained<ProtocolObject<dyn MTLBuffer>>,
}

/// One kernel over a grid of `[columns, rows]` threads.
pub struct Dispatch<'a> {
    pub kernel: &'a Kernel,
    pub grid: [usize; 2],
}

impl Device {
    /// The default device of the system.
    pub fn open() -> Result<Self, MetalError> {
        let device = MTLCreateSystemDefaultDevice().ok_or(MetalError::NoDevice)?;
        let queue = device
            .newCommandQueue()
            .ok_or_else(|| MetalError::Device("no command queue".to_owned()))?;
        Ok(Self { device, queue })
    }

    pub fn name(&self) -> String {
        self.device.name().to_string()
    }

    /// Whether the device is an Apple design with tile memory.
    pub fn apple_family(&self) -> bool {
        self.device.supportsFamily(MTLGPUFamily::Apple7)
    }

    /// Compiles `source` with IEEE arithmetic and returns the named kernels.
    pub fn kernels<const N: usize>(
        &self,
        source: &str,
        names: [&str; N],
    ) -> Result<[Kernel; N], MetalError> {
        let options = MTLCompileOptions::new();
        // The two selectors came with macOS 15. Before it, this one flag
        // stands for both.
        if options.respondsToSelector(sel!(setMathMode:)) {
            options.setMathMode(MTLMathMode::Safe);
            options.setMathFloatingPointFunctions(MTLMathFloatingPointFunctions::Precise);
        } else {
            #[allow(deprecated)]
            options.setFastMathEnabled(false);
        }
        let library = self
            .device
            .newLibraryWithSource_options_error(&NSString::from_str(source), Some(&options))
            .map_err(|error| MetalError::Compile(error.localizedDescription().to_string()))?;
        let mut kernels = Vec::with_capacity(N);
        for name in names {
            let function = library
                .newFunctionWithName(&NSString::from_str(name))
                .ok_or_else(|| MetalError::Compile(format!("no kernel named {name}")))?;
            let state = self
                .device
                .newComputePipelineStateWithFunction_error(&function)
                .map_err(|error| MetalError::Compile(error.localizedDescription().to_string()))?;
            kernels.push(Kernel { state });
        }
        kernels
            .try_into()
            .map_err(|_| MetalError::Compile("a kernel is missing".to_owned()))
    }

    /// A buffer of at least `bytes` bytes, all zero.
    pub fn buffer(&self, bytes: usize) -> Result<Buffer, MetalError> {
        let buffer = self
            .device
            .newBufferWithLength_options(bytes.max(16), MTLResourceOptions::StorageModeShared)
            .ok_or_else(|| MetalError::Device(format!("no memory for {bytes} bytes")))?;
        Ok(Buffer { buffer })
    }

    /// Runs `dispatches` one after the other and waits for the end. Buffer `n`
    /// of `buffers` is argument `n` of every kernel.
    pub fn run(
        &self,
        buffers: &mut [Buffer],
        dispatches: &[Dispatch<'_>],
    ) -> Result<(), MetalError> {
        autoreleasepool(|_| {
            let missing = || MetalError::Device("no command buffer".to_owned());
            let commands = self.queue.commandBuffer().ok_or_else(missing)?;
            // The default encoder is serial: a dispatch sees what the one
            // before it wrote.
            let encoder = commands.computeCommandEncoder().ok_or_else(missing)?;
            for (index, buffer) in buffers.iter().enumerate() {
                // SAFETY: the offset is inside the buffer and the index is one
                // of the few that the kernels declare. The command buffer
                // keeps the buffer alive.
                unsafe { encoder.setBuffer_offset_atIndex(Some(&buffer.buffer), 0, index) };
            }
            for Dispatch { kernel, grid } in dispatches {
                if grid.contains(&0) {
                    continue;
                }
                encoder.setComputePipelineState(&kernel.state);
                let group = kernel.state.maxTotalThreadsPerThreadgroup().min(grid[0]);
                let size = |width, height| MTLSize {
                    width,
                    height,
                    depth: 1,
                };
                encoder
                    .dispatchThreads_threadsPerThreadgroup(size(grid[0], grid[1]), size(group, 1));
            }
            encoder.endEncoding();
            commands.commit();
            commands.waitUntilCompleted();
            if commands.status() == MTLCommandBufferStatus::Completed {
                Ok(())
            } else {
                let error = commands.error();
                Err(MetalError::Device(error.map_or_else(
                    || "the commands did not complete".to_owned(),
                    |error| error.localizedDescription().to_string(),
                )))
            }
        })
    }
}

impl Buffer {
    pub fn bytes(&self) -> &[u8] {
        // SAFETY: shared storage is mapped for the life of the buffer and has
        // `length` bytes. The device writes to it only inside `Device::run`,
        // which borrows the buffer mutably.
        unsafe {
            from_raw_parts(
                self.buffer.contents().cast::<u8>().as_ptr(),
                self.buffer.length(),
            )
        }
    }

    pub fn bytes_mut(&mut self) -> &mut [u8] {
        // SAFETY: as for `bytes`, and `self` is borrowed mutably. Buffers are
        // never cloned, so there is no second owner.
        unsafe {
            from_raw_parts_mut(
                self.buffer.contents().cast::<u8>().as_ptr(),
                self.buffer.length(),
            )
        }
    }

    /// The content as accumulation buffers.
    pub fn accumulators(&self) -> &[Accumulators] {
        let bytes = self.bytes();
        // SAFETY: `Accumulators` is an array of bytes: every value is valid
        // and it has the alignment of a byte. The length is rounded down.
        unsafe {
            from_raw_parts(
                bytes.as_ptr().cast(),
                bytes.len() / size_of::<Accumulators>(),
            )
        }
    }

    pub fn word(&self, index: usize) -> u32 {
        let mut bytes = [0; 4];
        bytes.copy_from_slice(&self.bytes()[4 * index..4 * index + 4]);
        u32::from_le_bytes(bytes)
    }

    /// Writes `words` from the start.
    pub fn write_words(&mut self, words: &[u32]) {
        for (place, word) in self.bytes_mut().chunks_exact_mut(4).zip(words) {
            place.copy_from_slice(&word.to_le_bytes());
        }
    }
}
