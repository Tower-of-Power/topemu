// SPDX-License-Identifier: MPL-2.0
//! DBG2 through the family probe. The guest builds all tables in RAM.

use alloc::vec::Vec;
use top_host_api::{
    DebugError, MartyAddress, MartyBreakpointKind, MartyCpuMode, MartyDescriptorKind,
    MartyInterruptView, MartyProbeExt, MartyTaskStack, Probe, RunOutcome, StateContext,
};

use super::{boot_program, run_once};
use crate::MartySession;

// In the reset program DS has base zero and the default operand size is 16.
fn store(code: &mut Vec<u8>, at: u16, value: u32) {
    code.extend([0x66, 0xc7, 0x06]); // MOV DWORD PTR [disp16], imm32
    code.extend(at.to_le_bytes());
    code.extend(value.to_le_bytes());
}

pub(super) fn entry(code: &mut Vec<u8>, at: u16, low: u32, high: u32) {
    store(code, at, low);
    store(code, at + 4, high);
}

pub(super) fn load_table(code: &mut Vec<u8>, base: u32, limit: u16, instruction: u8) {
    store(code, 0x80, u32::from(limit));
    store(code, 0x82, base);
    code.extend([0x66, 0x0f, 0x01, instruction, 0x80, 0x00]); // LGDT or LIDT
}

pub(super) fn protected(code: &mut Vec<u8>, flags: u32) {
    code.extend([0x0f, 0x20, 0xc0, 0x66, 0x0d]); // MOV EAX, CR0 then OR EAX, imm32
    code.extend((flags | 1).to_le_bytes());
    code.extend([0x0f, 0x22, 0xc0, 0xeb, 0x00]); // MOV CR0, EAX then JMP $+2
}

fn run(code: &[u8]) -> MartySession {
    let mut session = boot_program(code);
    assert_eq!(run_once(&mut session), RunOutcome::FrameDone);
    assert!(session.marty_cpu().unwrap().halted);
    session
}

#[test]
fn marty_dbg2_real_vectors_use_idtr_and_the_sx_bus() {
    let mut code = Vec::new();
    load_table(&mut code, 0x0100_0301, 0x03ff, 0x1e);
    store(&mut code, 0x06fd, 0xabcd_1234);
    let session = run(&code);
    let probe: &dyn Probe = &session;
    let ext = probe.marty_ext().unwrap();
    assert_eq!(
        ext.marty_interrupt(255),
        Ok(MartyInterruptView::Real {
            linear: 0x0100_06fd,
            cs: 0xabcd,
            ip: 0x1234,
        })
    );
    assert_eq!(ext.marty_page_walk(0), Err(DebugError::Unavailable));
    assert_eq!(ext.marty_descriptor(0), Err(DebugError::InvalidTarget));
    assert_eq!(ext.marty_descriptor(4), Err(DebugError::Unavailable));
    assert_eq!(ext.marty_task_state(), Err(DebugError::Unavailable));
}

#[test]
fn marty_dbg2_global_and_cached_local_descriptors_obey_inclusive_limits() {
    let mut code = Vec::new();
    load_table(&mut code, 0x1000, 0x26, 0x16);
    entry(&mut code, 0x1008, 0x2000_0007, 0x8200); // LDT
    entry(&mut code, 0x1010, 0x0000_ffff, 0x00cf_fa00);
    entry(&mut code, 0x1018, 0x0013_5678, 0x1234_ec03);
    entry(&mut code, 0x2000, 0x5678_4321, 0x120a_7634);
    protected(&mut code, 0);
    code.extend([0xb8, 8, 0, 0x0f, 0x00, 0xd0]); // MOV AX, 8 then LLDT AX
    store(&mut code, 0x1008, 0x3000_0007); // Change the GDT behind LDTR.
    let mut session = run(&code);
    let before = session.state_hash().unwrap();
    assert_eq!(session.marty_cpu().unwrap().mode, MartyCpuMode::Protected);
    assert_eq!(
        session.marty_descriptor(3).unwrap().kind,
        MartyDescriptorKind::Reserved
    );
    assert_eq!(
        session.marty_descriptor(8).unwrap().kind,
        MartyDescriptorKind::Ldt {
            base: 0x3000,
            limit: 7
        }
    );
    let data = session.marty_descriptor(7).unwrap();
    assert_eq!(data.linear, 0x2000);
    assert_eq!(data.raw, 0x120a_7634_5678_4321);
    assert!(!data.present());
    assert_eq!(data.dpl(), 3);
    assert_eq!(
        data.kind,
        MartyDescriptorKind::Data {
            base: 0x1234_5678,
            limit: 0xa_4321,
            big: false,
            expand_down: true,
            writable: true,
        }
    );
    assert_eq!(session.marty_descriptor(12), Err(DebugError::InvalidTarget));
    let code = session.marty_descriptor(0x13).unwrap();
    assert_eq!(code.access(), 0xfa);
    assert_eq!(
        code.kind,
        MartyDescriptorKind::Code {
            base: 0,
            limit: u32::MAX,
            big: true,
            conforming: false,
            readable: true,
        }
    );
    assert_eq!(
        session.marty_descriptor(0x18).unwrap().kind,
        MartyDescriptorKind::CallGate {
            selector: 0x13,
            offset: 0x1234_5678,
            wide: true,
            parameters: 3,
        }
    );
    assert_eq!(
        session.marty_descriptor(0x20),
        Err(DebugError::InvalidTarget)
    );
    assert_eq!(session.state_hash().unwrap(), before);
}

#[test]
fn marty_dbg2_idt_uses_gate_width_and_preserves_invalid_slots() {
    let mut code = Vec::new();
    load_table(&mut code, 0x4000, 0x26, 0x1e);
    entry(&mut code, 0x4000, 0x001b_5678, 0x1234_ee00);
    entry(&mut code, 0x4008, 0x0008_3456, 0xdead_8700);
    entry(&mut code, 0x4010, 0x0010_0000, 0x8500);
    protected(&mut code, 0);
    let session = run(&code);
    let gate = |vector| {
        let MartyInterruptView::Protected(entry) = session.marty_interrupt(vector).unwrap() else {
            panic!("expected an IDT descriptor");
        };
        assert_eq!(entry.linear, 0x4000 + 8 * u32::from(vector));
        entry
    };
    assert_eq!(
        gate(0).kind,
        MartyDescriptorKind::InterruptGate {
            selector: 0x1b,
            offset: 0x1234_5678,
            wide: true,
        }
    );
    assert_eq!(
        gate(1).kind,
        MartyDescriptorKind::TrapGate {
            selector: 8,
            offset: 0x3456,
            wide: false,
        }
    );
    assert_eq!(
        gate(2).kind,
        MartyDescriptorKind::TaskGate { selector: 0x10 }
    );
    assert!(!gate(3).present());
    assert_eq!(gate(3).kind, MartyDescriptorKind::Reserved);
    assert_eq!(session.marty_interrupt(4), Err(DebugError::InvalidTarget));
}

#[test]
fn marty_dbg2_virtual_8086_uses_the_protected_idt() {
    let mut code = Vec::new();
    load_table(&mut code, 0x4000, 15, 0x1e);
    entry(&mut code, 0x4008, 0x0010_0000, 0x8500);
    // IRETD frame with VM set, resuming at 0040:0000. The remaining
    // stack and data segment slots are zero in the power-on image.
    store(&mut code, 0x5004, 0x0040);
    store(&mut code, 0x5008, 0x0002_0002);
    store(&mut code, 0x0400, 0xfeeb); // JMP $
    protected(&mut code, 0);
    code.extend([0xbc, 0x00, 0x50, 0x66, 0xcf]); // MOV SP, 5000h then IRETD
    let mut session = boot_program(&code);
    session
        .marty_add_breakpoint(
            MartyAddress::Physical(0x0400),
            MartyBreakpointKind::Execute,
            1,
        )
        .unwrap();
    assert!(matches!(run_once(&mut session), RunOutcome::Stopped(_)));
    assert_eq!(session.marty_cpu().unwrap().mode, MartyCpuMode::Virtual8086);
    let MartyInterruptView::Protected(gate) = session.marty_interrupt(1).unwrap() else {
        panic!("virtual 8086 delivered a real-mode vector");
    };
    assert_eq!(gate.linear, 0x4008);
    assert_eq!(gate.kind, MartyDescriptorKind::TaskGate { selector: 0x10 });
}

fn task_program(access: u8, limit: u16) -> Vec<u8> {
    let mut code = Vec::new();
    load_table(&mut code, 0x1000, 15, 0x16);
    entry(
        &mut code,
        0x1008,
        0x3000_0000 | u32::from(limit),
        u32::from(access) << 8,
    );
    protected(&mut code, 0);
    code.extend([0xb8, 8, 0, 0x0f, 0x00, 0xd8]); // MOV AX, 8 then LTR AX
    code
}

#[test]
fn marty_dbg2_386_task_uses_cached_tr_and_saved_registers() {
    let mut code = task_program(0x89, 0x67);
    for slot in 0..26_u16 {
        store(&mut code, 0x3000 + 4 * slot, 0xbeef_1000 + u32::from(slot));
    }
    store(&mut code, 0x1008, 0x5000_0067); // Rewrite the TSS base behind TR.
    let session = run(&code);
    assert_eq!(
        session.marty_descriptor(8).unwrap().kind,
        MartyDescriptorKind::Tss {
            base: 0x5000,
            limit: 0x67,
            wide: true,
            busy: true
        }
    );
    let task = session.marty_task_state().unwrap();
    assert_eq!(task.tr.base, 0x3000);
    assert_eq!(task.backlink, 0x1000);
    assert_eq!(
        task.stacks[2],
        MartyTaskStack {
            esp: 0xbeef_1005,
            ss: 0x1006
        }
    );
    assert_eq!(task.cr3, Some(0xbeef_1007));
    assert_eq!((task.eip, task.eflags), (0xbeef_1008, 0xbeef_1009));
    assert_eq!((task.gpr[0], task.gpr[7]), (0xbeef_100a, 0xbeef_1011));
    assert_eq!(
        (task.es, task.cs, task.ss, task.ds),
        (0x1012, 0x1013, 0x1014, 0x1015)
    );
    assert_eq!((task.fs, task.gs), (Some(0x1016), Some(0x1017)));
    assert_eq!(task.ldtr, 0x1018);
    assert_eq!(task.trap, Some(true));
    assert_eq!(task.io_map_base, Some(0xbeef));
}

#[test]
fn marty_dbg2_286_task_words_and_short_limits() {
    let mut code = task_program(0x81, 0x2b);
    store(&mut code, 0x3002, 0x0030_ffee);
    store(&mut code, 0x300e, 0x0202_8001);
    store(&mut code, 0x3012, 0x2345_abcd);
    store(&mut code, 0x3028, 0x0050_0040);
    let task = run(&code).marty_task_state().unwrap();
    assert_eq!(
        task.stacks[0],
        MartyTaskStack {
            esp: 0xffee,
            ss: 0x30
        }
    );
    assert_eq!((task.eip, task.eflags), (0x8001, 0x0202));
    assert_eq!((task.gpr[0], task.gpr[1]), (0xabcd, 0x2345));
    assert_eq!((task.ds, task.ldtr), (0x40, 0x50));
    assert_eq!((task.cr3, task.fs, task.gs), (None, None, None));
    assert_eq!((task.trap, task.io_map_base), (None, None));
    for (access, limit) in [(0x81, 0x2a), (0x89, 0x66)] {
        let session = run(&task_program(access, limit));
        assert_eq!(session.marty_task_state(), Err(DebugError::InvalidTarget));
    }
}

fn paged_program() -> Vec<u8> {
    let mut code = Vec::new();
    // The second directory slot permits user reads only. All three high
    // bytes in CR3, the directory and the leaf wrap on the 24-bit SX bus.
    store(&mut code, 0x8000, 0x9007);
    store(&mut code, 0x9000, 0x0007);
    store(&mut code, 0x9024, 0x9007); // map the page table into itself
    store(&mut code, 0x93e0, 0x000f_8007); // program page
    store(&mut code, 0x8004, 0x0100_a005);
    store(&mut code, 0xa008, 0x0200_5047);
    store(&mut code, 0xa00c, 0x7007);
    store(&mut code, 0xa010, 0xdead_0006); // absent, software bits retained
    // GDT[0] straddles the two mapped pages. IDT[0] crosses into the hole.
    load_table(&mut code, 0x0040_2ffb, 7, 0x16);
    load_table(&mut code, 0x0040_3fff, 7, 0x1e);
    store(&mut code, 0x5ffb, 0x5678_4321);
    store(&mut code, 0x5fff, 0x34);
    store(&mut code, 0x7000, 0x0012_0af2);
    code.extend([0x66, 0xb8, 0x00, 0x80, 0x00, 0x03, 0x0f, 0x22, 0xd8]); // CR3 = 03008000h
    protected(&mut code, 0x8000_0000);
    code
}

#[test]
fn marty_dbg2_page_walk_permissions_holes_and_split_table_reads_are_pure() {
    let session = run(&paged_program());
    let before = session.save_bytes(StateContext::File).unwrap();
    let cpu = session.marty_cpu().unwrap();
    let linear = 0x0040_2ffb;
    let walk = session.marty_page_walk(linear).unwrap();
    assert_eq!(walk.directory.physical, 0x8004);
    assert_eq!(walk.directory.raw, 0x0100_a005);
    assert!(walk.directory.present() && walk.directory.user());
    assert!(!walk.directory.writable() && !walk.directory.accessed());
    let leaf = walk.table.unwrap();
    assert_eq!(leaf.physical, 0xa008);
    assert_eq!(leaf.raw, 0x0200_5047);
    assert!(leaf.present() && leaf.user() && leaf.writable() && leaf.dirty());
    assert!(!leaf.accessed());
    assert!(walk.user_readable && !walk.user_writable);
    assert_eq!(walk.physical, Some(0x5ffb));
    assert_eq!(
        session.marty_descriptor(0).unwrap().raw,
        0x120a_f234_5678_4321
    );
    assert_eq!(session.marty_interrupt(0), Err(DebugError::Unavailable));
    let hole = session.marty_page_walk(0x0040_4000).unwrap();
    assert_eq!(hole.table.unwrap().raw, 0xdead_0006);
    assert_eq!(hole.physical, None);
    assert!(!hole.user_readable && !hole.user_writable);
    let absent = session.marty_page_walk(u32::MAX).unwrap();
    assert_eq!(absent.directory.physical, 0x8ffc);
    assert!(!absent.directory.present());
    assert_eq!((absent.table, absent.physical), (None, None));
    assert!(!session.marty_translate(linear).unwrap().from_tlb);
    assert_eq!(session.marty_cpu().unwrap(), cpu);
    // Report the first changed offset without printing two entire state files.
    let after = session.save_bytes(StateContext::File).unwrap();
    assert_eq!(before.len(), after.len());
    let changed = before.iter().zip(&after).position(|(a, b)| a != b);
    assert_eq!(changed, None);
}

#[test]
fn marty_dbg2_page_walk_shows_memory_while_translation_keeps_a_stale_tlb_hit() {
    let mut code = paged_program();
    code.extend([0xa0, 0x00, 0x02]); // MOV AL, [0200h] caches page zero
    store(&mut code, 0x9000, 0x4007); // replace PTE[0] without flushing
    let session = run(&code);
    let cached = session.marty_translate(0x200).unwrap();
    assert!(cached.from_tlb);
    assert_eq!(cached.physical, Some(0x200));
    let walk = session.marty_page_walk(0x200).unwrap();
    assert_eq!(walk.physical, Some(0x4200));
    assert!(walk.user_readable && walk.user_writable);
    assert_eq!(session.marty_translate(0x200).unwrap(), cached);
}
