// SPDX-License-Identifier: MPL-2.0
//! Debugger extension of the Sony `PlayStation` family.
//!
//! # Overview
//!
//! Exposes side-effect-free snapshots of the `PlayStation` processor package
//! (the `CW33300` / `R3000A` core, its coprocessor 0 registers, the cache
//! control register and the interrupt controller) and coprocessor 2, the
//! Geometry Transformation Engine (GTE), at a published cut \[1]\[2].
//! Observes kernel calls and exposes video memory with texture page and
//! palette overlays \[3]\[4]. Inspects the sound and CD units at the
//! same cut \[5]\[6]. Browses the inserted memory cards \[8].
//!
//! # Register / port map
//!
//! - **CPU**: 32 general-purpose registers (`zero`..`ra`), `hi`, `lo`, `pc`,
//!   branch/load delay pipeline state, multiply/divide countdown, cache control
//!   (`0xfffe_0130`), and board interrupt registers `I_STAT` (`0x1f80_1070`) /
//!   `I_MASK` (`0x1f80_1074`).
//! - **COP0**: `bpc` (r3), `bda` (r5), `tar` (r6), `dcic` (r7), `badvaddr`
//!   (r8), `bdam` (r9), `bpcm` (r11), `sr` (r12), `cause` (r13, with the live
//!   external interrupt line in bit 10), `epc` (r14), and `prid` (r15).
//! - **GTE (COP2)**: 32 data registers (`VXY0`..`LZCR`) and 32 control
//!   registers (`RT11RT12`..`FLAG`), provided both as raw `MFC2`/`CFC2`
//!   readback words and as decoded vectors, matrices, FIFOs, accumulators and
//!   flags.
//! - **Kernel**: entry points at RAM offsets `a0`, `b0`, `c0`. Register `t1`
//!   selects a function, `a0..a3` hold arguments and `ra` the return address.
//! - **VRAM**: 1024 × 512 little-endian words. Draw mode bits 0..3 select
//!   the column in units of 64 words, bit 4 the half and bits 7..8 the depth.
//!   The primitive's CLUT selects a column in units of 16 and a row.
//! - **SPU**: 24 voice blocks at `0x1f80_1c00 + 16n`, mixer and status
//!   from offset `0x180`, current volume pairs from `0x200`.
//! - **CD-ROM**: command and response at `0x1f80_1801`, interrupt type
//!   in bits 0..2 at `0x1f80_1803` (bank 1).
//!
//! # Behaviour and quirks
//!
//! 1. Kernel names describe the retail ABI \[3] (community documentation).
//!    A program can replace a vector or reach it by fall-through. The trace
//!    reports the registers visible to the vector's first instruction. A
//!    pending load in the jump delay slot has yet to retire \[2]. The trace
//!    makes no inference about the code installed there or whether it returns.
//! 2. A page is 256 × 256 texels. Packed indices start at the least
//!    significant bits. Page and palette columns wrap within a row \[4]
//!    (high confidence, matches the GPU model). Inspection shows storage,
//!    before texture windowing and independently of cached samples.
//! 3. SPU addresses here count bytes. Start and repeat registers count
//!    eight-byte units, the decoder cursor counts halfwords. Voice 0 has
//!    no modulation source. High confidence for the implemented mixer \[5].
//! 4. CD events follow the sub-CPU accepting a command and delivering
//!    each response, including masked interrupts. The viewer borrows raw
//!    data in the drive pipeline before correction. Equal Mode 2 subheader
//!    copies identify XA by project convention. A mismatch remains visible
//!    as formless data, since a damaged copy is ambiguous \[6].
//!
//! 5. TTY output records raw requests at the firmware vectors, including
//!    writes to descriptor 1. It leaves formatting and terminal processing
//!    to the guest. Internal calls can bypass or nest vectors (U-4590).
//!    High confidence for the documented interface \[3]\[7].
//! 6. A card directory describes up to 15 files. Titles stay in Shift JIS
//!    and each icon frame retains all 16 bits of its palette colours.
//!    Export borrows only complete files at the same cut as the directory.
//!    High confidence for the storage format \[8].
//! 7. A paused debugger can install a homebrew `PS-X EXE` and name its RAM
//!    addresses. This edits the current machine and leaves firmware startup
//!    and kernel calls alone. Symbol names belong to the debugger \[9].
//!
//! # References
//!
//! 1. `psx-spx`, "CPU Specifications", "Interrupts" and "Geometry
//!    Transformation Engine (GTE)", <https://psx-spx.consoledev.net/>.
//!    Community specification.
//! 2. IDT, *R30xx Family Software Reference Manual*, 1994.
//! 3. `psx-spx`, "Kernel (BIOS)", A-, B- and C-Functions,
//!    <https://psx-spx.consoledev.net/kernelbios/>.
//! 4. `psx-spx`, "Graphics Processing Unit (GPU)",
//!    <https://psx-spx.consoledev.net/graphicsprocessingunitgpu/>,
//!    `top-psx-gpu/src/setup.rs:138-148`, `cache.rs:48-99`, `vram.rs:63-65`.
//! 5. `top-psx-spu/src/lib.rs:26-68`, `spu.rs:410-450`, `voice.rs:55-68`.
//! 6. `top-psx-cdc/src/controller.rs:421-479`, `drive.rs:506-555`,
//!    `top-disc/src/mode2.rs:5-35` (Green Book II.4).
//! 7. `top-machine-psx/src/debug/tty.rs:10-37`, firmware console ABI.
//! 8. `top-psx/src/card_files.rs:7-57`, directory, title and icon frames,
//!    and `top-machine-psx/src/machine.rs:206-211`, inserted card storage.
//! 9. `top-machine-psx/src/debug/executable.rs:9-41` and
//!    `top-session/src/psx/symbols.rs:4-25`, debugger load policy.

use alloc::{string::String, vec::Vec};

use crate::{DebugError, Probe, Time};

/// Calling-convention names of the 32 general-purpose registers.
pub const PSX_GPR_NAMES: [&str; 32] = [
    "zero", "at", "v0", "v1", "a0", "a1", "a2", "a3", "t0", "t1", "t2", "t3", "t4", "t5", "t6",
    "t7", "s0", "s1", "s2", "s3", "s4", "s5", "s6", "s7", "t8", "t9", "k0", "k1", "gp", "sp", "fp",
    "ra",
];

/// Names of the 32 GTE data registers (`MFC2` / `MTC2`, indices 0..=31) \[1].
pub const PSX_GTE_DATA_NAMES: [&str; 32] = [
    "VXY0", "VZ0", "VXY1", "VZ1", "VXY2", "VZ2", "RGBC", "OTZ", "IR0", "IR1", "IR2", "IR3", "SXY0",
    "SXY1", "SXY2", "SXYP", "SZ0", "SZ1", "SZ2", "SZ3", "RGB0", "RGB1", "RGB2", "RES1", "MAC0",
    "MAC1", "MAC2", "MAC3", "IRGB", "ORGB", "LZCS", "LZCR",
];

/// Names of the 32 GTE control registers (`CFC2` / `CTC2`, indices 0..=31) \[1].
pub const PSX_GTE_CONTROL_NAMES: [&str; 32] = [
    "RT11RT12", "RT13RT21", "RT22RT23", "RT31RT32", "RT33", "TRX", "TRY", "TRZ", "L11L12",
    "L13L21", "L22L23", "L31L32", "L33", "RBK", "GBK", "BBK", "LR1LR2", "LR3LG1", "LG2LG3",
    "LB1LB2", "LB3", "RFC", "GFC", "BFC", "OFX", "OFY", "H", "DQA", "DQB", "ZSF3", "ZSF4", "FLAG",
];

/// Branch delay-slot state for the instruction about to run.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum PsxDelaySlot {
    /// Not in a branch delay slot.
    #[default]
    None,
    /// In the delay slot of a not-taken branch.
    NotTaken,
    /// In the delay slot of a taken branch or jump.
    Taken,
}

/// A load in flight whose value becomes visible after the next instruction
/// (the `R3000A` load delay slot).
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct PsxLoadDelayView {
    /// Destination general register index (`0..=31`).
    pub register: u8,
    /// Value waiting to land.
    pub value: u32,
}

/// Defined coprocessor 0 registers of the `PlayStation` `CW33300` core \[1]\[2].
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct PsxCop0View {
    /// r3: breakpoint on execute.
    pub bpc: u32,
    /// r5: breakpoint on data access.
    pub bda: u32,
    /// r6: target address (jump destination).
    pub tar: u32,
    /// r7: breakpoint control (`DCIC`).
    pub dcic: u32,
    /// r8: bad virtual address (`BadVaddr`).
    pub badvaddr: u32,
    /// r9: data access breakpoint mask.
    pub bdam: u32,
    /// r11: execute breakpoint mask.
    pub bpcm: u32,
    /// r12: status register (`SR`).
    pub sr: u32,
    /// r13: cause register (`CAUSE`), with the live external interrupt line in bit 10.
    pub cause: u32,
    /// r14: exception program counter (`EPC`).
    pub epc: u32,
    /// r15: processor revision identifier (`PRID`).
    pub prid: u32,
}

impl PsxCop0View {
    /// `SR` bit 0 (`IEc`): interrupts enabled in the current mode.
    #[must_use]
    pub const fn interrupts_enabled(&self) -> bool {
        self.sr & 1 != 0
    }

    /// `SR` bit 1 (`KUc`): current mode is user mode.
    #[must_use]
    pub const fn user_mode(&self) -> bool {
        self.sr & (1 << 1) != 0
    }

    /// `SR` bit 16 (`IsC`): data accesses go to the instruction cache.
    #[must_use]
    pub const fn cache_isolated(&self) -> bool {
        self.sr & (1 << 16) != 0
    }

    /// `SR` bit 22 (`BEV`): exception vectors are in firmware ROM.
    #[must_use]
    pub const fn boot_vectors(&self) -> bool {
        self.sr & (1 << 22) != 0
    }

    /// `SR` bit 30 (`CU2`): coprocessor 2 (GTE) is usable.
    #[must_use]
    pub const fn cop2_usable(&self) -> bool {
        self.sr & (1 << 30) != 0
    }

    /// `SR` bits 15..8: interrupt mask byte (`IM7..IM0`).
    #[must_use]
    pub const fn interrupt_mask(&self) -> u8 {
        ((self.sr >> 8) & 0xff) as u8
    }

    /// `CAUSE` bits 15..8: pending interrupt bits (`IP7..IP0`).
    #[must_use]
    pub const fn interrupt_pending(&self) -> u8 {
        ((self.cause >> 8) & 0xff) as u8
    }

    /// `CAUSE` bits 6..2: exception code (`Excode`).
    #[must_use]
    pub const fn exception_code(&self) -> u8 {
        ((self.cause >> 2) & 0x1f) as u8
    }

    /// `CAUSE` bit 31 (`BD`): the recorded exception occurred in a branch delay slot.
    #[must_use]
    pub const fn in_branch_delay(&self) -> bool {
        self.cause & (1 << 31) != 0
    }

    /// `CAUSE` bit 30 (`BT`): the branch preceding the faulting delay slot was taken.
    #[must_use]
    pub const fn branch_taken(&self) -> bool {
        self.cause & (1 << 30) != 0
    }
}

/// Processor, coprocessor 0 and board interrupt controller state at a cut.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct PsxCpuView {
    /// General-purpose registers `r0..r31` (`zero`..`ra`).
    pub gpr: [u32; 32],
    /// Multiply/divide high register.
    pub hi: u32,
    /// Multiply/divide low register.
    pub lo: u32,
    /// Next instruction address.
    pub pc: u32,
    /// Coprocessor 0 registers.
    pub cop0: PsxCop0View,
    /// Whether the next instruction is in a branch delay slot.
    pub delay_slot: PsxDelaySlot,
    /// Pending load in flight, if any.
    pub load_delay: Option<PsxLoadDelayView>,
    /// Core cycles remaining until the multiply/divide unit finishes.
    pub multiply_cycles_left: u32,
    /// Bus and instruction cache control register (`0xfffe_0130`).
    pub cache_control: u32,
    /// Board interrupt status register (`I_STAT`, `0x1f80_1070`, bits 10..0).
    pub irq_stat: u16,
    /// Board interrupt mask register (`I_MASK`, `0x1f80_1074`, bits 10..0).
    pub irq_mask: u16,
    /// External interrupt line into the processor (`I_STAT & I_MASK != 0`).
    pub irq_line: bool,
}

/// Geometry Transformation Engine (COP2) registers at a cut \[1].
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct PsxGteView {
    /// Raw data registers `0..=31` as returned by `MFC2`.
    pub data: [u32; 32],
    /// Raw control registers `0..=31` as returned by `CFC2`.
    pub control: [u32; 32],
    /// Input vectors `V0`, `V1`, `V2` as `[x, y, z]`.
    pub vectors: [[i16; 3]; 3],
    /// Input colour and command code `[r, g, b, code]` (`RGBC`).
    pub rgbc: [u8; 4],
    /// Average Z value (`OTZ`).
    pub otz: u16,
    /// Intermediate registers `IR0..IR3`.
    pub ir: [i16; 4],
    /// Screen XY FIFO `SXY0..SXY2` as `[x, y]`.
    pub sxy: [[i16; 2]; 3],
    /// Screen Z FIFO `SZ0..SZ3`.
    pub sz: [u16; 4],
    /// Colour FIFO `RGB0..RGB2` as `[r, g, b, code]`.
    pub rgb: [[u8; 4]; 3],
    /// Prohibited/scratch register `RES1`.
    pub res1: u32,
    /// Multiply-accumulate registers `MAC0..MAC3`.
    pub mac: [i32; 4],
    /// Packed 15-bit colour readback from `IR1..IR3` (`IRGB` / `ORGB`).
    pub irgb: u16,
    /// Leading-zero count source (`LZCS`).
    pub lzcs: i32,
    /// Leading-zero/one count result (`LZCR`, `1..=32`).
    pub lzcr: u8,
    /// Rotation matrix (`RT`), row-major.
    pub rotation: [[i16; 3]; 3],
    /// Translation vector `[TRX, TRY, TRZ]`.
    pub translation: [i32; 3],
    /// Light source matrix (`LLM`), row-major.
    pub light: [[i16; 3]; 3],
    /// Background colour `[RBK, GBK, BBK]`.
    pub background_colour: [i32; 3],
    /// Light colour matrix (`LCM`), row-major.
    pub light_colour: [[i16; 3]; 3],
    /// Far colour `[RFC, GFC, BFC]`.
    pub far_colour: [i32; 3],
    /// Screen offset `[OFX, OFY]`.
    pub screen_offset: [i32; 2],
    /// Projection plane distance (`H`, unsigned).
    pub projection_distance: u16,
    /// Depth cueing parameter A (`DQA`).
    pub depth_cue_a: i16,
    /// Depth cueing parameter B (`DQB`).
    pub depth_cue_b: i32,
    /// Z scale factors `[ZSF3, ZSF4]`.
    pub z_scale: [i16; 2],
    /// Calculation error flags (`FLAG`, control register 31).
    pub flag: u32,
}

impl PsxGteView {
    /// `FLAG` bit 31: summary error flag (OR of bits 30..23 and 18..13).
    #[must_use]
    pub const fn error(&self) -> bool {
        self.flag & (1 << 31) != 0
    }
}

/// Firmware dispatch vector reached by an executed instruction.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PsxKernelTable {
    A0,
    B0,
    C0,
}

impl PsxKernelTable {
    /// Retail names from the documented ABI \[3]. Unnamed stubs and unknown
    /// selectors remain numeric. Do not truncate a wide selector to a byte.
    #[must_use]
    pub fn function_name(self, selector: u32) -> Option<&'static str> {
        match self {
            Self::A0 => a_function(selector),
            Self::B0 => b_function(selector),
            Self::C0 if selector >= 0x80 => b_function(selector - 0x80),
            Self::C0 => c_function(selector),
        }
    }
}

fn a_function(selector: u32) -> Option<&'static str> {
    Some(match selector {
        0x00 => "open",
        0x01 => "lseek",
        0x02 => "read",
        0x03 => "write",
        0x04 => "close",
        0x05 => "ioctl",
        0x06 => "exit",
        0x07 => "isatty",
        0x08 => "getc",
        0x09 => "putc",
        0x0a => "todigit",
        0x0b => "atof",
        0x0c => "strtoul",
        0x0d => "strtol",
        0x0e => "abs",
        0x0f => "labs",
        0x10 => "atoi",
        0x11 => "atol",
        0x12 => "atob",
        0x13 => "setjmp",
        0x14 => "longjmp",
        0x15 => "strcat",
        0x16 => "strncat",
        0x17 => "strcmp",
        0x18 => "strncmp",
        0x19 => "strcpy",
        0x1a => "strncpy",
        0x1b => "strlen",
        0x1c => "index",
        0x1d => "rindex",
        0x1e => "strchr",
        0x1f => "strrchr",
        0x20 => "strpbrk",
        0x21 => "strspn",
        0x22 => "strcspn",
        0x23 => "strtok",
        0x24 => "strstr",
        0x25 => "toupper",
        0x26 => "tolower",
        0x27 => "bcopy",
        0x28 => "bzero",
        0x29 => "bcmp",
        0x2a => "memcpy",
        0x2b => "memset",
        0x2c => "memmove",
        0x2d => "memcmp",
        0x2e => "memchr",
        0x2f => "rand",
        0x30 => "srand",
        0x31 => "qsort",
        0x32 => "strtod",
        0x33 => "malloc",
        0x34 => "free",
        0x35 => "lsearch",
        0x36 => "bsearch",
        0x37 => "calloc",
        0x38 => "realloc",
        0x39 => "InitHeap",
        0x3a => "_exit",
        0x3b => "getchar",
        0x3c => "putchar",
        0x3d => "gets",
        0x3e => "puts",
        0x3f => "printf",
        0x40 => "SystemErrorUnresolvedException",
        0x41 => "LoadTest",
        0x42 => "Load",
        0x43 => "Exec",
        0x44 => "FlushCache",
        0x45 => "init_a0_b0_c0_vectors",
        0x46 => "GPU_dw",
        0x47 => "gpu_send_dma",
        0x48 => "SendGP1Command",
        0x49 => "GPU_cw",
        0x4a => "GPU_cwp",
        0x4b => "send_gpu_linked_list",
        0x4c => "gpu_abort_dma",
        0x4d => "GetGPUStatus",
        0x4e => "gpu_sync",
        0x4f | 0x50 | 0x53 | 0x9a | 0x9b | 0xa1 => "SystemError",
        0x51 => "LoadExec",
        0x52 => "GetSysSp",
        0x54 | 0x71 => "_96_init",
        0x55 | 0x70 => "_bu_init",
        0x56 | 0x72 => "_96_remove",
        _ => return a_device_function(selector),
    })
}

fn a_device_function(selector: u32) -> Option<&'static str> {
    Some(match selector {
        0x5b => "dev_tty_init",
        0x5c => "dev_tty_open",
        0x5d => "dev_tty_in_out",
        0x5e => "dev_tty_ioctl",
        0x5f => "dev_cd_open",
        0x60 => "dev_cd_read",
        0x61 => "dev_cd_close",
        0x62 => "dev_cd_firstfile",
        0x63 => "dev_cd_nextfile",
        0x64 => "dev_cd_chdir",
        0x65 => "dev_card_open",
        0x66 => "dev_card_read",
        0x67 => "dev_card_write",
        0x68 => "dev_card_close",
        0x69 => "dev_card_firstfile",
        0x6a => "dev_card_nextfile",
        0x6b => "dev_card_erase",
        0x6c => "dev_card_undelete",
        0x6d => "dev_card_format",
        0x6e => "dev_card_rename",
        0x78 => "CdAsyncSeekL",
        0x7c => "CdAsyncGetStatus",
        0x7e => "CdAsyncReadSector",
        0x81 => "CdAsyncSetMode",
        0x90 => "CdromIoIrqFunc1",
        0x91 => "CdromDmaIrqFunc1",
        0x92 => "CdromIoIrqFunc2",
        0x93 => "CdromDmaIrqFunc2",
        0x94 => "CdromGetInt5errCode",
        0x95 => "CdInitSubFunc",
        0x96 => "AddCDROMDevice",
        0x97 => "AddMemCardDevice",
        0x98 => "AddDuartTtyDevice",
        0x99 => "add_nullcon_driver",
        0x9c => "SetConf",
        0x9d => "GetConf",
        0x9e => "SetCdromIrqAutoAbort",
        0x9f => "SetMem",
        0xa0 => "_boot",
        0xa2 => "EnqueueCdIntr",
        0xa3 => "DequeueCdIntr",
        0xa4 => "CdGetLbn",
        0xa5 => "CdReadSector",
        0xa6 => "CdGetStatus",
        0xa7 => "bufs_cb_0",
        0xa8 => "bufs_cb_1",
        0xa9 => "bufs_cb_2",
        0xaa => "bufs_cb_3",
        0xab => "_card_info",
        0xac => "_card_load",
        0xad => "_card_auto",
        0xae => "bufs_cb_4",
        0xaf => "card_write_test",
        0xb2 => "ioabort_raw",
        0xb4 => "GetSystemInfo",
        _ => return None,
    })
}

fn b_function(selector: u32) -> Option<&'static str> {
    Some(match selector {
        0x00 => "alloc_kernel_memory",
        0x01 => "free_kernel_memory",
        0x02 => "init_timer",
        0x03 => "get_timer",
        0x04 => "enable_timer_irq",
        0x05 => "disable_timer_irq",
        0x06 => "restart_timer",
        0x07 => "DeliverEvent",
        0x08 => "OpenEvent",
        0x09 => "CloseEvent",
        0x0a => "WaitEvent",
        0x0b => "TestEvent",
        0x0c => "EnableEvent",
        0x0d => "DisableEvent",
        0x0e => "OpenTh",
        0x0f => "CloseTh",
        0x10 => "ChangeTh",
        0x12 => "InitPAD2",
        0x13 => "StartPAD2",
        0x14 => "StopPAD2",
        0x15 => "PAD_init2",
        0x16 => "PAD_dr",
        0x17 => "ReturnFromException",
        0x18 => "ResetEntryInt",
        0x19 => "HookEntryInt",
        0x1a..=0x1f | 0x21..=0x23 | 0x2a | 0x2b | 0x52 | 0x5a => "SystemError",
        0x20 => "UnDeliverEvent",
        0x32..=0x3b => return a_function(selector - 0x32),
        0x3c..=0x3f => return a_function(selector - 1),
        0x40 => "cd",
        0x41 => "format",
        0x42 => "firstfile2",
        0x43 => "nextfile",
        0x44 => "rename",
        0x45 => "erase",
        0x46 => "undelete",
        0x47 => "AddDrv",
        0x48 => "DelDrv",
        0x49 => "PrintInstalledDevices",
        0x4a => "InitCARD2",
        0x4b => "StartCARD2",
        0x4c => "StopCARD2",
        0x4d => "_card_info_subfunc",
        0x4e => "_card_write",
        0x4f => "_card_read",
        0x50 => "_new_card",
        0x51 => "Krom2RawAdd",
        0x53 => "Krom2Offset",
        0x54 => "_get_errno",
        0x55 => "_get_error",
        0x56 => "GetC0Table",
        0x57 => "GetB0Table",
        0x58 => "_card_chan",
        0x59 => "testdevice",
        0x5b => "ChangeClearPAD",
        0x5c => "_card_status",
        0x5d => "_card_wait",
        _ => return None,
    })
}

fn c_function(selector: u32) -> Option<&'static str> {
    Some(match selector {
        0x00 => "EnqueueTimerAndVblankIrqs",
        0x01 => "EnqueueSyscallHandler",
        0x02 => "SysEnqIntRP",
        0x03 => "SysDeqIntRP",
        0x04 => "get_free_EvCB_slot",
        0x05 => "get_free_TCB_slot",
        0x06 => "ExceptionHandler",
        0x07 => "InstallExceptionHandlers",
        0x08 => "SysInitMemory",
        0x09 => "SysInitKernelVariables",
        0x0a => "ChangeClearRCnt",
        0x0b => "SystemError",
        0x0c => "InitDefInt",
        0x0d => "SetIrqAutoAck",
        0x12 => "InstallDevices",
        0x13 => "FlushStdInOutPut",
        0x15 => "_cdevinput",
        0x16 => "_cdevscan",
        0x17 => "_circgetc",
        0x18 => "_circputc",
        0x19 => "_ioabort",
        0x1a => "set_card_find_mode",
        0x1b => "KernelRedirect",
        0x1c => "AdjustA0Table",
        0x1d => "get_card_find_mode",
        _ => return None,
    })
}

/// Register values at a firmware vector, before its first instruction.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PsxKernelCall {
    pub at: Time,
    /// Virtual address as executed, including the caller's segment.
    pub pc: u32,
    pub table: PsxKernelTable,
    /// Full `t1` register.
    pub selector: u32,
    pub arguments: [u32; 4],
    pub return_pc: u32,
}

impl PsxKernelCall {
    /// Documented name if this vector and selector have one.
    #[must_use]
    pub fn name(&self) -> Option<&'static str> {
        self.table.function_name(self.selector)
    }
}

/// Committed entries, oldest first. A clear, a configuration change or
/// leaving the timeline starts a new epoch.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PsxTrace<T> {
    pub capacity: usize,
    pub entries: Vec<T>,
    pub total_recorded: u64,
    pub dropped: u64,
    pub epoch: u64,
}

/// Firmware dispatch history.
pub type PsxKernelTrace = PsxTrace<PsxKernelCall>;

/// Maximum retained TTY calls. Each can carry up to 4096 bytes.
pub const PSX_MAX_TTY_CALLS: usize = 1024;

/// Bytes requested by one executed firmware call, before terminal processing.
/// The vector and selector identify nested requests separately.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PsxTtyWrite {
    pub at: Time,
    pub pc: u32,
    pub selector: u32,
    /// Raw bytes, including embedded zeros in counted writes.
    pub bytes: Vec<u8>,
    /// The source left readable storage or exceeded the per-call limit.
    pub truncated: bool,
}

/// Console history. Capacity and drop counts are in calls.
pub type PsxTtyTrace = PsxTrace<PsxTtyWrite>;

/// The actual envelope generator phase. A silent released voice remains
/// in release until the next key on.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PsxAdsrPhase {
    Attack,
    Decay,
    Sustain,
    Release,
}

/// One voice. Stereo pairs are in left, right order. All addresses are
/// byte offsets in sound RAM.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PsxVoiceView {
    pub pitch: u16,
    /// Programmed volume or sweep settings.
    pub volume: [u16; 2],
    pub current_volume: [i16; 2],
    pub adsr: [u16; 2],
    pub phase: PsxAdsrPhase,
    pub level: i16,
    pub start: u32,
    /// Next halfword to decode, which can run ahead of playback.
    pub current: u32,
    pub repeat: u32,
    pub reverb: bool,
    pub noise: bool,
    pub pitch_modulated: bool,
}

/// Sound unit at a published cut. Stereo pairs are left, right.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PsxSpuView {
    pub voices: [PsxVoiceView; 24],
    pub control: u16,
    pub status: u16,
    pub master_volume: [u16; 2],
    pub current_master_volume: [i16; 2],
    pub reverb_volume: [i16; 2],
    /// Work area start and current byte offsets.
    pub reverb_base: u32,
    pub reverb_current: u32,
}

impl PsxSpuView {
    #[must_use]
    pub const fn enabled(&self) -> bool {
        self.control & 0x8000 != 0
    }

    #[must_use]
    pub const fn muted(&self) -> bool {
        self.control & 0x4000 == 0
    }

    #[must_use]
    pub const fn reverb_writes(&self) -> bool {
        self.control & 0x80 != 0
    }
}

/// All 512 KiB, borrowed without using the SPU transfer port.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PsxSoundRam<'a> {
    pub bytes: &'a [u8],
}

impl PsxSoundRam<'_> {
    /// Little-endian halfword at a byte offset. Never wraps at the end.
    #[must_use]
    pub fn word(&self, offset: usize) -> Option<u16> {
        let bytes = self.bytes.get(offset..)?.first_chunk::<2>()?;
        Some(u16::from_le_bytes(*bytes))
    }
}

/// Controller activity at its device edge, independent of CPU accesses.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum PsxCdEvent {
    Command {
        at: Time,
        number: u8,
        parameters: Vec<u8>,
    },
    Interrupt {
        at: Time,
        /// INT1 through INT5, before the mask is applied.
        kind: u8,
        response: Vec<u8>,
    },
}

/// Retained CD controller history.
pub type PsxCdTrace = PsxTrace<PsxCdEvent>;

/// One four-byte XA subheader.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PsxXaSubheader {
    pub file: u8,
    pub channel: u8,
    pub submode: u8,
    pub coding: u8,
}

/// One data sector in the drive pipeline. No host read or FIFO access.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PsxSectorView<'a> {
    pub raw: &'a [u8; 2352],
    /// Minute, second, frame (BCD), and mode.
    pub header: [u8; 4],
    /// Both candidates in disc order for Mode 2, even if they differ.
    pub subheaders: Option<[PsxXaSubheader; 2]>,
    /// User bytes without correction codes, or all 2336 bytes for formless
    /// Mode 2. Unrecognised formats have no decoded payload.
    pub payload: Option<&'a [u8]>,
}

impl PsxSectorView<'_> {
    /// XA by the equal-copy convention.
    #[must_use]
    pub fn xa(&self) -> Option<PsxXaSubheader> {
        let [first, second] = self.subheaders?;
        (first == second).then_some(first)
    }
}

/// Dimensions in 16-bit cells.
pub const PSX_VRAM_WIDTH: u16 = 1024;
/// Rows in the 1 MiB surface.
pub const PSX_VRAM_HEIGHT: u16 = 512;

/// A region in VRAM words. A region crossing the right edge continues
/// at the left of the same row.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PsxVramOverlay {
    pub x: u16,
    pub y: u16,
    pub width: u16,
    pub height: u16,
}

impl PsxVramOverlay {
    /// Whether a cell of the surface falls inside the overlay.
    #[must_use]
    pub const fn contains(self, x: u16, y: u16) -> bool {
        x < PSX_VRAM_WIDTH
            && y < PSX_VRAM_HEIGHT
            && x.wrapping_sub(self.x) % PSX_VRAM_WIDTH < self.width
            && y.wrapping_sub(self.y) < self.height
    }
}

/// Texture page encoded as in the draw mode or the second polygon UV word.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PsxTexturePage(pub u16);

impl PsxTexturePage {
    /// Four or eight bits per index, or one direct colour word per texel.
    #[must_use]
    pub const fn bits_per_texel(self) -> u16 {
        match (self.0 >> 7) & 3 {
            0 => 4,
            1 => 8,
            _ => 16,
        }
    }

    /// Footprint of the 256 × 256 texels in storage.
    #[must_use]
    pub const fn overlay(self) -> PsxVramOverlay {
        PsxVramOverlay {
            x: (self.0 & 15) * 64,
            y: ((self.0 >> 4) & 1) * 256,
            width: self.bits_per_texel() * 16,
            height: 256,
        }
    }

    /// Palette selected by the high half of a primitive's first UV word.
    /// Direct colour has no palette.
    #[must_use]
    pub const fn clut(self, selector: u16) -> Option<PsxVramOverlay> {
        let width = match self.bits_per_texel() {
            4 => 16,
            8 => 256,
            _ => return None,
        };
        Some(PsxVramOverlay {
            x: (selector & 63) * 16,
            y: (selector >> 6) & 511,
            width,
            height: 1,
        })
    }
}

/// Borrowed, side-effect-free VRAM surface at a single cut.
#[derive(Clone, Copy, Debug)]
pub struct PsxVramView<'a> {
    /// Row-major words, low byte first, including the original mask bit.
    pub bytes: &'a [u8],
    /// Current draw-mode page. CLUT selection belongs to a primitive.
    pub page: PsxTexturePage,
}

impl PsxVramView<'_> {
    /// Raw BGR555 and mask bit, or `None` outside the surface.
    #[must_use]
    pub fn word(&self, x: u16, y: u16) -> Option<u16> {
        if x >= PSX_VRAM_WIDTH || y >= PSX_VRAM_HEIGHT {
            return None;
        }
        let offset = (usize::from(y) * usize::from(PSX_VRAM_WIDTH) + usize::from(x)) * 2;
        Some(u16::from_le_bytes([
            *self.bytes.get(offset)?,
            *self.bytes.get(offset + 1)?,
        ]))
    }

    /// Read a page at raw UV coordinates and resolve any indexed colour
    /// through the selected CLUT. Zero and bit 15 are preserved.
    #[must_use]
    pub fn texel(&self, page: PsxTexturePage, clut: u16, u: u8, v: u8) -> Option<u16> {
        let area = page.overlay();
        let bits = page.bits_per_texel();
        let bit = u16::from(u) * bits;
        let x = (area.x + bit / 16) % PSX_VRAM_WIDTH;
        let word = self.word(x, area.y + u16::from(v))?;
        let Some(palette) = page.clut(clut) else {
            return Some(word);
        };
        let index = (word >> (bit % 16)) & (palette.width - 1);
        self.word((palette.x + index) % PSX_VRAM_WIDTH, palette.y)
    }
}

/// The inserted card at a single cut. Unformatted cards report no free
/// blocks and an empty directory.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PsxCardDirectory<'a> {
    pub formatted: bool,
    pub free_blocks: u8,
    /// Live files in first-block order, including recognizable damaged files.
    pub files: Vec<PsxCardFile<'a>>,
}

/// One memory card directory entry and its contents at the same cut.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PsxCardFile<'a> {
    /// Physical block number, 1..=15.
    pub first_block: u8,
    /// Directory name and Shift JIS title without terminators.
    pub name: &'a [u8],
    pub title: &'a [u8],
    /// Number of reachable blocks, even when the chain ends in damage.
    pub blocks: u8,
    /// Zero to three 16 × 16 row-major BGR555 frames in playback order.
    /// Zero is transparent, `0x8000` is opaque black.
    pub icons: Vec<[u16; 256]>,
    /// Borrowed 8 KiB blocks in file order, absent if export is unsafe.
    pub data: Option<Vec<&'a [u8]>>,
}

impl PsxCardFile<'_> {
    /// Copy the raw save including its title and icons, without directory
    /// frames or a host container. A damaged chain yields no partial data.
    #[must_use]
    pub fn export(&self) -> Option<Vec<u8>> {
        Some(self.data.as_ref()?.concat())
    }
}

/// Debugger methods of the Sony `PlayStation` family.
pub trait PsxProbeExt: Probe {
    /// Install a complete `PS-X EXE` and replace its symbols at a pause.
    /// Pass an empty string for an executable without symbols. The next
    /// run begins at the entry PC under the current machine configuration.
    ///
    /// # Errors
    /// Refuses malformed files, inaccessible RAM or an unstable cut. A
    /// refusal leaves the program, symbols and debugger history intact.
    fn load_psx_executable(&mut self, image: &[u8], symbols: &str) -> Result<(), DebugError>;

    /// Replace the session's RAM labels, or clear them with an empty string.
    /// Use hexadecimal `address name` lines or BSD-style output from
    /// `nm --defined-only` on a linked homebrew image. Label breakpoints
    /// already installed retain the addresses they resolved to.
    ///
    /// # Errors
    /// Returns `InvalidTarget` on a bad or oversized map. Keeps the old map.
    fn load_psx_symbols(&mut self, symbols: &str) -> Result<(), DebugError>;

    /// Browse slot 0 or 1. Empty and out-of-range slots return `None`.
    fn psx_card_directory(&self, slot: usize) -> Option<PsxCardDirectory<'_>>;

    /// Inspect all voice decoders and the mixer.
    fn psx_spu(&self) -> PsxSpuView;

    /// Borrow sound RAM without advancing the transfer cursor.
    fn psx_sound_ram(&self) -> PsxSoundRam<'_>;

    /// Inspect the newest (0) or preceding (1) raw sector in flight.
    /// Empty slots, audio and out-of-range ages return `None`.
    fn psx_cd_sector(&self, age: usize) -> Option<PsxSectorView<'_>>;

    /// Retained controller events, or `None` while disabled.
    fn psx_cd_trace(&self) -> Option<PsxCdTrace>;

    /// Enable with a bounded capacity or disable with `None`.
    ///
    /// # Errors
    /// Returns `InvalidTarget` outside `1..=MAX_TRACE_CAPACITY`.
    fn set_psx_cd_trace(&mut self, capacity: Option<usize>) -> Result<(), DebugError>;

    /// Start a fresh trace epoch without changing capacity.
    ///
    /// # Errors
    /// Returns `Unavailable` while disabled.
    fn clear_psx_cd_trace(&mut self) -> Result<(), DebugError>;

    /// Borrow the live VRAM surface without reading a GPU port.
    fn psx_vram(&self) -> PsxVramView<'_>;

    /// Firmware console requests, or `None` while disabled.
    fn psx_tty_trace(&self) -> Option<PsxTtyTrace>;

    /// Enable independently of kernel tracing or disable with `None`.
    ///
    /// # Errors
    /// Returns `InvalidTarget` outside `1..=PSX_MAX_TTY_CALLS`.
    fn set_psx_tty_trace(&mut self, capacity: Option<usize>) -> Result<(), DebugError>;

    /// Discard retained output and start a fresh epoch.
    ///
    /// # Errors
    /// Returns `Unavailable` while disabled.
    fn clear_psx_tty_trace(&mut self) -> Result<(), DebugError>;

    /// Retained kernel calls, or `None` while disabled.
    fn psx_kernel_trace(&self) -> Option<PsxKernelTrace>;

    /// Enable with a bounded capacity or disable with `None`.
    ///
    /// # Errors
    /// Returns `InvalidTarget` outside `1..=MAX_TRACE_CAPACITY`.
    fn set_psx_kernel_trace(&mut self, capacity: Option<usize>) -> Result<(), DebugError>;

    /// Start a fresh trace epoch without changing capacity.
    ///
    /// # Errors
    /// Returns `Unavailable` while disabled.
    fn clear_psx_kernel_trace(&mut self) -> Result<(), DebugError>;

    /// Processor, coprocessor 0 and board interrupt controller state, read
    /// without side effects.
    ///
    /// # Errors
    /// Returns `Unavailable` when the session has no processor to show.
    fn psx_cpu(&self) -> Result<PsxCpuView, DebugError>;

    /// Geometry Transformation Engine (coprocessor 2) registers, read without
    /// side effects.
    ///
    /// # Errors
    /// Returns `Unavailable` when the session has no geometry engine to show.
    fn psx_gte(&self) -> Result<PsxGteView, DebugError>;
}

/// Debugger commands of the Sony `PlayStation` family.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum PsxCommand {
    /// Replace the program and its optional symbol map in a single edit.
    LoadExecutable { image: Vec<u8>, symbols: String },
    /// Replace only the debugger's symbol map.
    LoadSymbols(String),
    /// `Some` enables capture at the given capacity, `None` disables it.
    KernelTrace(Option<usize>),
    /// Discard retained calls.
    ClearKernelTrace,
    /// Start or disable CD command and interrupt capture.
    CdTrace(Option<usize>),
    /// Discard retained controller events.
    ClearCdTrace,
    /// Start or disable firmware text capture.
    TtyTrace(Option<usize>),
    /// Discard retained console requests.
    ClearTtyTrace,
}

impl PsxCommand {
    /// Whether the command is admitted only at a stable pause.
    #[must_use]
    pub const fn requires_pause(&self) -> bool {
        matches!(self, Self::LoadExecutable { .. })
    }

    /// Apply the command to a session that implements the extension.
    ///
    /// # Errors
    /// Forwards the session's debugger admission errors.
    pub fn apply(self, probe: &mut dyn PsxProbeExt) -> Result<(), DebugError> {
        match self {
            Self::LoadExecutable { image, symbols } => probe.load_psx_executable(&image, &symbols),
            Self::LoadSymbols(symbols) => probe.load_psx_symbols(&symbols),
            Self::KernelTrace(capacity) => probe.set_psx_kernel_trace(capacity),
            Self::ClearKernelTrace => probe.clear_psx_kernel_trace(),
            Self::CdTrace(capacity) => probe.set_psx_cd_trace(capacity),
            Self::ClearCdTrace => probe.clear_psx_cd_trace(),
            Self::TtyTrace(capacity) => probe.set_psx_tty_trace(capacity),
            Self::ClearTtyTrace => probe.clear_psx_tty_trace(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kernel_function_names_cover_retail_vectors_aliases_and_unknowns() {
        use PsxKernelTable::{A0, B0, C0};

        assert_eq!(A0.function_name(0x2a), Some("memcpy"));
        assert_eq!(A0.function_name(0xb4), Some("GetSystemInfo"));
        assert_eq!(B0.function_name(0x17), Some("ReturnFromException"));
        assert_eq!(B0.function_name(0x3d), Some("putchar"));
        assert_eq!(B0.function_name(0x35), A0.function_name(3));
        assert_eq!(C0.function_name(0x0a), Some("ChangeClearRCnt"));
        assert_eq!(C0.function_name(0x88), Some("OpenEvent"));
        for (table, selector) in [(A0, 0x13f), (B0, 0x11), (C0, 0x1e), (C0, u32::MAX)] {
            assert_eq!(table.function_name(selector), None);
        }
    }

    #[test]
    fn vram_overlays_use_word_coordinates_and_wrap_within_one_row() {
        for (mode, width, colours) in [
            (0, 64, 16),
            (0x80, 128, 256),
            (0x100, 256, 0),
            (0x180, 256, 0),
        ] {
            let page = PsxTexturePage(mode | 0x1f);
            let area = page.overlay();
            assert_eq!(
                (area.x, area.y, area.width, area.height),
                (960, 256, width, 256)
            );
            assert!(area.contains(960, 256));
            assert!(area.contains(1023, 511));
            assert!(!area.contains(960, 255));
            assert!(!area.contains(959, 256));
            assert!(!area.contains(1024, 256));
            assert_eq!(area.contains(0, 256), width > 64);
            assert!(!area.contains(width - 64, 256));
            let palette = page.clut(0xffff);
            if colours == 0 {
                assert_eq!(palette, None);
            } else {
                let row = palette.unwrap();
                assert_eq!(
                    (row.x, row.y, row.width, row.height),
                    (1008, 511, colours, 1)
                );
                assert!(row.contains(1023, 511));
                assert_eq!(row.contains(0, 511), colours == 256);
                assert!(!row.contains(0, 0));
                assert!(!row.contains(colours - 16, 511));
            }
        }
    }

    #[test]
    fn register_name_tables_cover_all_32_slots() {
        assert_eq!(PSX_GPR_NAMES[0], "zero");
        assert_eq!(PSX_GPR_NAMES[29], "sp");
        assert_eq!(PSX_GPR_NAMES[31], "ra");
        assert_eq!(PSX_GTE_DATA_NAMES[0], "VXY0");
        assert_eq!(PSX_GTE_DATA_NAMES[15], "SXYP");
        assert_eq!(PSX_GTE_DATA_NAMES[31], "LZCR");
        assert_eq!(PSX_GTE_CONTROL_NAMES[0], "RT11RT12");
        assert_eq!(PSX_GTE_CONTROL_NAMES[26], "H");
        assert_eq!(PSX_GTE_CONTROL_NAMES[31], "FLAG");
    }

    #[test]
    fn cop0_and_gte_flag_helpers_decode_hardware_bits() {
        let cop0 = PsxCop0View {
            sr: (1 << 30) | (1 << 22) | (1 << 16) | (0xa5 << 8) | 0x03,
            cause: (1 << 31) | (1 << 30) | (0x04 << 8) | (8 << 2),
            ..PsxCop0View::default()
        };
        assert!(cop0.interrupts_enabled());
        assert!(cop0.user_mode());
        assert!(cop0.cache_isolated());
        assert!(cop0.boot_vectors());
        assert!(cop0.cop2_usable());
        assert_eq!(cop0.interrupt_mask(), 0xa5);
        assert_eq!(cop0.interrupt_pending(), 0x04);
        assert_eq!(cop0.exception_code(), 8);
        assert!(cop0.in_branch_delay());
        assert!(cop0.branch_taken());

        let clean = PsxGteView::default();
        assert!(!clean.error());
        let flagged = PsxGteView {
            flag: (1 << 31) | (1 << 17),
            ..PsxGteView::default()
        };
        assert!(flagged.error());
    }
}
