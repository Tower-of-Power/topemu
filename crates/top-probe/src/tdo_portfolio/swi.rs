// SPDX-License-Identifier: MPL-2.0
//! Canonical SWI names from the merged Portfolio ABI spec §3.2.
//! Runtime vector counts and addresses come from the guest folio (§3.3).

use alloc::string::String;

use top_core::tdo::debug::{ArmMemory, Armv3Class, SwiContext, SwiEvent, class_of};

use super::{
    Detection, FOLIO, LinkRegion, TASK, discover, handler, item_index, read_node, walk_list,
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DecodedSwi {
    pub imm24: u32,
    pub code: u32,
    pub folio: u8,
    pub index: u8,
    pub monitor: bool,
}

#[must_use]
pub fn decode_swi(opcode: u32, r12: u32) -> Option<DecodedSwi> {
    if class_of(opcode) != Armv3Class::Swi {
        return None;
    }
    let imm24 = opcode & 0x00ff_ffff;
    let code = if imm24 == 0 { r12 & 0x00ff_ffff } else { imm24 };
    let folio = code.to_le_bytes()[2];
    let monitor = folio == 0 && code < 0x100;
    let indexed = if folio == 0 && !monitor {
        code - 0x100
    } else {
        code
    };
    Some(DecodedSwi {
        imm24,
        code,
        folio,
        index: indexed.to_le_bytes()[0],
        monitor,
    })
}

/// Canonical Portfolio name. When a live folio is available, check its vector
/// count before using this table.
#[must_use]
pub fn swi_name(swi: DecodedSwi) -> Option<&'static str> {
    if swi.monitor {
        return match swi.index {
            0x10 => Some("OS_GetEnv"),
            0x11 => Some("OS_Exit"),
            _ => None,
        };
    }
    let table = match swi.folio {
        0 => DEBUGGER,
        1 => KERNEL,
        2 => GRAPHICS,
        3 => FILE,
        4 => AUDIO,
        5 => MATH,
        _ => return None,
    };
    table.get(usize::from(swi.index)).copied().flatten()
}

#[must_use]
pub fn resolve_swi(memory: ArmMemory<'_>, event: SwiEvent) -> SwiContext {
    let Some(swi) = decode_swi(event.opcode, event.r12) else {
        return SwiContext::default();
    };
    let mut context = SwiContext::default();
    if swi.monitor {
        context.folio_name = Some(String::from("ARM / Monitor"));
        context.function_name = swi_name(swi);
    }
    let Detection::Detected(kernel) = discover(memory) else {
        return context;
    };
    let Some(node) = kernel.node(memory) else {
        return context;
    };
    context.task = node
        .word(0x98)
        .and_then(|address| read_node(memory, address, true).ok())
        .filter(|task| task.is_kernel_type(TASK))
        .and_then(|task| Some((task.word(0x18)?, task.name(true).ok().flatten())));
    if swi.monitor {
        return context;
    }
    let folio = kernel
        .item_at(memory, u32::from(swi.folio))
        .ok()
        .flatten()
        .filter(|node| node.is_kernel_type(FOLIO))
        .or_else(|| {
            let list = node.word(0x7c)?;
            walk_list(memory, list, super::MAX_LIST_NODES, LinkRegion::Dram)
                .links
                .into_iter()
                .filter_map(|address| read_node(memory, address, true).ok())
                .find(|folio| {
                    folio.is_kernel_type(FOLIO)
                        && folio
                            .word(0x18)
                            .is_some_and(|item| item_index(item) == u32::from(swi.folio))
                })
        });
    if let Some(folio) = folio {
        context.folio_name = folio.name(true).ok().flatten();
        if folio.byte(0x29).is_some_and(|max| swi.index < max) {
            context.function_name = swi_name(swi);
            context.handler = handler(memory, folio, swi.index).ok().flatten();
        }
    }
    context
}

const DEBUGGER: &[Option<&str>] = &[
    Some("GoMonitorSWIHandler"),
    Some("Debug"),
    Some("GoMonitorSWIHandler"),
    Some("GoMonitorSWIHandler"),
    Some("GoMonitorSWIHandler"),
    Some("GoMonitorSWIHandler"),
    Some("GoMonitorSWIHandler"),
    Some("GoMonitorSWIHandler"),
    Some("GoMonitorSWIHandler"),
    Some("GoMonitorSWIHandler"),
    Some("DebugTaskLaunch"),
    Some("GoMonitorSWIHandler"),
    Some("GoMonitorSWIHandler"),
    Some("GoMonitorSWIHandler"),
    Some("ConnectTasks"),
    Some("SetSkelItemInfo"),
    Some("GoMonitorSWIHandler"),
    Some("TaskExit"),
];

const KERNEL: &[Option<&str>] = &[
    Some("CreateSizedItem"),
    Some("WaitSignal"),
    Some("SendSignal"),
    Some("DeleteItem"),
    Some("FindItem"),
    Some("OpenItem"),
    Some("UnlockItem"),
    Some("LockItem"),
    Some("CloseItem"),
    Some("Yield"),
    Some("SetItemPri"),
    Some("Forbid"),
    Some("Permit"),
    Some("AllocMemBlocks"),
    Some("kprintf"),
    Some("GetThisMsg"),
    Some("SendMsg"),
    Some("ReadHardwareRandomNumber"),
    Some("ReplyMsg"),
    Some("GetMsg"),
    Some("ControlMem"),
    Some("AllocSignal"),
    Some("FreeSignal"),
    Some("SetFunction"),
    Some("SendIO"),
    Some("AbortIO"),
    Some("RSACheck"),
    Some("SuperBCopy"),
    Some("SetItemOwner"),
    Some("CallBackSuper"),
    Some("MayGetChar"),
    None,
    None,
    Some("SystemScavengeMem"),
    Some("CompleteIO"),
    Some("swiDiscOsVersion"),
    Some("FindAndOpenItem"),
    Some("DoIO"),
    Some("SampleSystemTime"),
    Some("SetExitStatus"),
    Some("WaitPort"),
    Some("WaitIO"),
    Some("Print3DOHeader"),
    Some("SetSystemState"),
];

const GRAPHICS: &[Option<&str>] = &[
    None,
    Some("SetReadAddress"),
    Some("ResetReadAddress"),
    Some("SetClipOrigin"),
    None,
    Some("EnableVAVG"),
    Some("DisableVAVG"),
    Some("EnableHAVG"),
    Some("DisableHAVG"),
    Some("SetScreenColor"),
    Some("ResetScreenColors"),
    None,
    None,
    Some("SetScreenColors"),
    Some("SuperResetCurrentFont"),
    None,
    None,
    Some("AddScreenGroup"),
    Some("RemoveScreenGroup"),
    Some("SetClipWidth"),
    Some("SetClipHeight"),
    None,
    None,
    Some("DrawScreenCels"),
    None,
    None,
    None,
    Some("SuperOpenRAMFont"),
    None,
    Some("DrawText16"),
    None,
    Some("DrawChar"),
    None,
    Some("DrawTo"),
    None,
    Some("FillRect"),
    Some("SetCurrentFontCCB"),
    Some("GetCurrentFont"),
    Some("DrawText8"),
    Some("DrawCels"),
    None,
    Some("SetCEControl"),
    Some("SetCEWatchDog"),
    None,
    None,
    Some("DisplayScreen"),
    None,
    Some("SetVDL"),
    None,
    None,
    Some("CreateScreenGroup"),
    Some("ModifyVDL"),
    Some("SetVBLAttrs"),
    Some("GetVBLAttrs"),
];

const FILE: &[Option<&str>] = &[
    Some("OpenDiskFile"),
    Some("CloseDiskFile"),
    Some("FileDaemonInternals"),
    Some("UnimplementedSWI"),
    Some("MountFileSystem"),
    Some("OpenDiskFileInDir"),
    Some("MountMacFileSystem"),
    Some("ChangeDirectory"),
    Some("GetDirectory"),
    Some("CreateFile"),
    Some("DeleteFile"),
    Some("CreateAlias"),
    Some("LoadOverlay"),
    Some("DismountFileSystem"),
    Some("CreateLink"),
];

const AUDIO: &[Option<&str>] = &[
    Some("TweakKnob"),
    Some("StartInstrument"),
    Some("ReleaseInstrument"),
    Some("StopInstrument"),
    Some("TuneInsTemplate"),
    Some("TuneInstrument"),
    Some("PutSampleInfo"),
    Some("TestHack"),
    Some("ConnectInstruments"),
    Some("TraceAudio"),
    Some("AllocAmplitude"),
    Some("FreeAmplitude"),
    Some("DisconnectInstruments"),
    Some("SignalAtTime"),
    Some("RunAudioSignalTask"),
    Some("SetAudioRate"),
    Some("SetAudioDuration"),
    Some("TweakRawKnob"),
    Some("StartAttachment"),
    Some("ReleaseAttachment"),
    Some("StopAttachment"),
    Some("LinkAttachments"),
    Some("MonitorAttachment"),
    Some("SetMasterTuning"),
    Some("AbandonInstrument"),
    Some("AdoptInstrument"),
    Some("ScavengeInstrument"),
    Some("SetAudioItemInfo"),
    Some("PauseInstrument"),
    Some("ResumeInstrument"),
    Some("WhereAttachment"),
    Some("IncrementGlobalIndex"),
    Some("BendInstrumentPitch"),
    Some("AbortTimerCue"),
    Some("EnableAudioInput"),
    Some("SetAudioFolioInfo"),
    Some("ReadProbe"),
    None,
    Some("GetAudioFrameCount"),
    Some("GetAudioCyclesUsed"),
];

const MATH: &[Option<&str>] = &[
    Some("MulVec3Mat33_F16"),
    Some("MulMat33Mat33_F16"),
    Some("MulManyVec3Mat33_F16"),
    Some("MulObjectVec3Mat33_F16"),
    Some("MulObjectMat33_F16"),
    Some("MulManyF16"),
    Some("MulScalarF16"),
    Some("MulVec4Mat44_F16"),
    Some("MulMat44Mat44_F16"),
    Some("MulManyVec4Mat44_F16"),
    Some("MulObjectVec4Mat44_F16"),
    Some("MulObjectMat44_F16"),
    Some("Dot3_F16"),
    Some("Dot4_F16"),
    Some("Cross3_F16"),
    Some("AbsVec3_F16"),
    Some("AbsVec4_F16"),
    Some("MulVec3Mat33DivZ_F16"),
    Some("MulManyVec3Mat33DivZ_F16"),
    Some("MathError"),
    Some("MathError"),
    Some("MathError"),
    Some("MathError"),
    Some("MathError"),
    Some("MathError"),
];

#[cfg(test)]
mod tests {
    use super::{decode_swi, swi_name};

    #[test]
    fn decoder_dispatches_monitor_and_all_canonical_folios() {
        for (opcode, r12, folio, index, function) in [
            (0xef00_0010, 0, 0, 0x10, "OS_GetEnv"),
            (0xef00_0000, 0xab00_0010, 0, 0x10, "OS_GetEnv"),
            (0xef00_0011, 0, 0, 0x11, "OS_Exit"),
            (0xef00_0101, 0, 0, 1, "Debug"),
            (0xef00_010a, 0, 0, 10, "DebugTaskLaunch"),
            (0xef01_0000, 0, 1, 0, "CreateSizedItem"),
            (0xef01_002a, 0, 1, 42, "Print3DOHeader"),
            (0xef01_002b, 0, 1, 43, "SetSystemState"),
            (0xef02_0027, 0, 2, 39, "DrawCels"),
            (0xef03_0005, 0, 3, 5, "OpenDiskFileInDir"),
            (0xef04_0000, 0, 4, 0, "TweakKnob"),
            (0xef04_0027, 0, 4, 39, "GetAudioCyclesUsed"),
            (0xef05_0001, 0, 5, 1, "MulMat33Mat33_F16"),
            (0xef00_0000, 0x10009, 1, 9, "Yield"),
        ] {
            let swi = decode_swi(opcode, r12).unwrap();
            assert_eq!((swi.folio, swi.index), (folio, index));
            assert_eq!(swi.monitor, folio == 0 && swi.code < 0x100);
            assert_eq!(swi_name(swi), Some(function));
        }
        assert!(decode_swi(0xe1a0_0000, 0).is_none());
        assert_eq!(swi_name(decode_swi(0xef10_0001, 0).unwrap()), None);
    }
}
