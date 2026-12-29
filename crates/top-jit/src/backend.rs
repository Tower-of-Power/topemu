// SPDX-License-Identifier: MPL-2.0
//! Unified native compiler façade and shared emission error/result types.

use core::fmt;

use crate::aarch64::compile_aarch64;
use crate::ir::{IrBlock, IrValidateError, LabelId};
use crate::mem::{CompiledBlockHandle, ExecutableArena, MemError};
use crate::regalloc::{RegAllocError, RegAllocPlan, TargetArch, X64Abi};
use crate::x86_64::compile_x86_64;

/// Error returned while assembling or lowering an [`IrBlock`] to native code.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum EmitError {
    /// Input block failed structural validation.
    InvalidIr(IrValidateError),
    /// Deterministic register allocation failed.
    RegAlloc(RegAllocError),
    /// Label was bound more than once in the assembler.
    DuplicateLabel(LabelId),
    /// Branch referenced a label that was never bound.
    UndefinedLabel(LabelId),
    /// Relative branch displacement exceeded the target instruction encoding range.
    BranchOutOfRange { label: LabelId, offset: i64 },
    /// Stack frame size exceeded the emitter's encodable limit.
    FrameTooLarge { bytes: u64 },
    /// Emitted code buffer exceeded encodable size limit.
    CodeTooLarge,
    /// Immediate operand exceeded the target instruction's encodable bit width.
    ImmediateOutOfRange { value: i64 },
    /// No native back-end is available for the current host CPU.
    UnsupportedHost,
}

impl fmt::Display for EmitError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            Self::InvalidIr(err) => write!(f, "invalid IR: {err}"),
            Self::RegAlloc(err) => write!(f, "register allocation failed: {err}"),
            Self::DuplicateLabel(label) => write!(f, "duplicate assembler label L{}", label.0),
            Self::UndefinedLabel(label) => write!(f, "undefined assembler label L{}", label.0),
            Self::BranchOutOfRange { label, offset } => {
                write!(
                    f,
                    "branch to label L{} out of range (offset {offset})",
                    label.0
                )
            }
            Self::FrameTooLarge { bytes } => {
                write!(f, "stack frame size ({bytes} bytes) exceeds emitter limit")
            }
            Self::CodeTooLarge => write!(f, "emitted machine code exceeds size limit"),
            Self::ImmediateOutOfRange { value } => {
                write!(f, "immediate operand {value} out of encodable range")
            }
            Self::UnsupportedHost => write!(f, "no native JIT backend for this host CPU"),
        }
    }
}

impl std::error::Error for EmitError {}

impl From<IrValidateError> for EmitError {
    fn from(err: IrValidateError) -> Self {
        Self::InvalidIr(err)
    }
}

impl From<RegAllocError> for EmitError {
    fn from(err: RegAllocError) -> Self {
        Self::RegAlloc(err)
    }
}

/// Emitted machine code bytes together with the deterministic register
/// allocation plan that produced them.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CompiledCode {
    /// Target architecture of `bytes`.
    pub arch: TargetArch,
    /// Deterministic machine-code bytes ready for [`ExecutableArena::write_block`].
    pub bytes: Vec<u8>,
    /// Register allocation and spill-slot plan used during lowering.
    pub plan: RegAllocPlan,
}

/// Error returned by [`NativeCompiler::compile_into_arena`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CompileAndMapError {
    Emit(EmitError),
    Mem(MemError),
}

impl fmt::Display for CompileAndMapError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            Self::Emit(err) => write!(f, "code emission failed: {err}"),
            Self::Mem(err) => write!(f, "executable arena failed: {err}"),
        }
    }
}

impl std::error::Error for CompileAndMapError {}

impl From<EmitError> for CompileAndMapError {
    fn from(err: EmitError) -> Self {
        Self::Emit(err)
    }
}

impl From<MemError> for CompileAndMapError {
    fn from(err: MemError) -> Self {
        Self::Mem(err)
    }
}

/// High-level compiler selecting either the x86-64 (`K-04`) or ARM64 (`K-05`)
/// back-end.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NativeCompiler {
    X86_64(X64Abi),
    AArch64,
}

impl NativeCompiler {
    /// Selects the native compiler matching the current host CPU and OS ABI, if
    /// supported.
    #[must_use]
    pub const fn host() -> Option<Self> {
        match TargetArch::host() {
            Some(TargetArch::X86_64) => Some(Self::X86_64(X64Abi::host())),
            Some(TargetArch::AArch64) => Some(Self::AArch64),
            None => None,
        }
    }

    /// Returns the target CPU architecture of this compiler.
    #[must_use]
    pub const fn arch(self) -> TargetArch {
        match self {
            Self::X86_64(_) => TargetArch::X86_64,
            Self::AArch64 => TargetArch::AArch64,
        }
    }

    /// Compiles `block` deterministically into machine-code bytes without
    /// touching executable memory.
    ///
    /// # Errors
    /// Returns [`EmitError`] if validation, register allocation, or lowering fails.
    pub fn compile(self, block: &IrBlock) -> Result<CompiledCode, EmitError> {
        match self {
            Self::X86_64(abi) => compile_x86_64(block, abi),
            Self::AArch64 => compile_aarch64(block),
        }
    }

    /// Compiles `block` and appends the resulting bytes into a writable
    /// [`ExecutableArena`].
    ///
    /// # Errors
    /// Returns [`CompileAndMapError`] on emission or arena-write failure.
    pub fn compile_into_arena(
        self,
        block: &IrBlock,
        arena: &mut ExecutableArena,
    ) -> Result<CompiledBlockHandle, CompileAndMapError> {
        let code = self.compile(block)?;
        let handle = arena.write_block(code.arch, &code.bytes)?;
        Ok(handle)
    }
}
