// SPDX-License-Identifier: MPL-2.0
//! What the session does with a backend for host code: who owns it, what it
//! reports, and that none of its code outlives a jump.
//!
//! The backend here makes no host code. It keeps a copy of each block that it
//! was asked for, passes every instruction to the interpreter, and fails the
//! test when it is asked to run a block that it does not hold. What only the
//! memory of the real backend can show is tested in `top-runtime`.
//!
//! The program works for a while after each vertical blank and then sleeps. A
//! loop that never ends has the same blocks and costs a test ten times as much.

use alloc::{collections::BTreeMap, rc::Rc};
use core::cell::{Cell, RefCell};

use top_core::dc::{CompiledBlock, NativeCompile, NativeContext, NativeFailure, NativeHandle};

use super::{
    blocks::{FIVE, LOOP, ONE, boot, looping, same},
    *,
};

/// Adds a constant to r3 and stores it in texture memory, 2,000 times. Then it
/// rewrites the instruction with the constant and sleeps until the vertical
/// blank. A stale block adds the wrong constant.
fn waking() -> Box<[u8]> {
    const TURNS: u32 = 2_000;
    /// Where an interrupt goes: VBR is zero after a reset.
    const HANDLER: usize = 0x600;
    const VBLANK_IN: u32 = 1 << 3;
    let stores = [
        (REGS + 0x0CC, pair(21, 100)), // SPG_VBLANK_INT: in at line 100
        (0xA05F_6930, VBLANK_IN),      // the mask of level 6
    ];
    let words = [
        0x490E, ONE, // ldc r9, sr; loop: mov #1, r2
        0x332C, 0x2432, // add r2, r3; mov.l r3, @r4
        0x4610, 0x8BFA, // dt r6; bf loop
        0x2871, 0x66A3, // mov.w r7, @r8; mov r10, r6
        0x27BA, 0x001B, // xor r11, r7; sleep
        0xAFF5, 0x0009, // bra loop; nop
    ];
    let registers = [
        (3, 0),
        (4, 0xA500_0000),
        (6, TURNS),
        (7, FIVE.into()),
        (8, LOOP + 2),
        // Every interrupt level, and the bank of registers of the handler.
        (9, 0x6000_0000),
        (10, TURNS),
        (11, u32::from(ONE ^ FIVE)),
        (13, 0xA05F_6900), // the flags of the interrupts
        (14, VBLANK_IN),
    ];
    let mut rom = looping(&stores, &words, &registers);
    // mov.l r14, @r13; mov.l @r13, r15; rte; nop
    let handler = [0x2DE2_u16, 0x6FD2, 0x002B, 0x0009];
    for (bytes, word) in rom[HANDLER..].chunks_exact_mut(2).zip(handler) {
        assert_eq!(bytes, [0; 2], "the constants reach the handler");
        bytes.copy_from_slice(&word.to_le_bytes());
    }
    rom
}

/// Why the backend of these tests gives up.
const LOST: NativeFailure = NativeFailure("the test took it");

/// What a test can see of the backend that it gave away.
#[derive(Debug, Default)]
struct Seen {
    /// Blocks with a handle now.
    held: RefCell<BTreeMap<u64, CompiledBlock>>,
    runs: Cell<u64>,
    clears: Cell<u64>,
    dropped: Cell<bool>,
}

#[derive(Debug)]
struct Stepping {
    seen: Rc<Seen>,
    next: u64,
    /// Gives up in the middle of a block after this many runs.
    fail_after: Option<u64>,
}

impl NativeBlocks for Stepping {
    fn compile(&mut self, block: &CompiledBlock) -> Result<NativeCompile, NativeFailure> {
        self.next += 1;
        self.seen.held.borrow_mut().insert(self.next, *block);
        Ok(NativeCompile::Ready(NativeHandle(self.next)))
    }

    fn run(
        &mut self,
        handle: NativeHandle,
        context: &mut NativeContext<'_>,
    ) -> Result<(), NativeFailure> {
        let held = self.seen.held.borrow().get(&handle.0).copied();
        assert!(held.as_ref() == Some(context.block()), "a stale handle");
        let runs = self.seen.runs.get();
        if self.fail_after == Some(runs) {
            context.step();
            return Err(LOST);
        }
        self.seen.runs.set(runs + 1);
        while context.step() {}
        Ok(())
    }

    fn release(&mut self, handle: NativeHandle) {
        let held = self.seen.held.borrow_mut().remove(&handle.0);
        assert!(held.is_some(), "a handle that was freed before");
    }

    fn clear(&mut self) {
        self.seen.held.borrow_mut().clear();
        self.seen.clears.set(self.seen.clears.get() + 1);
    }
}

impl Drop for Stepping {
    fn drop(&mut self) {
        self.seen.dropped.set(true);
    }
}

fn backend(fail_after: Option<u64>) -> (Box<dyn NativeBlocks>, Rc<Seen>) {
    let seen = Rc::new(Seen::default());
    let backend = Stepping {
        seen: Rc::clone(&seen),
        next: 0,
        fail_after,
    };
    (Box::new(backend), seen)
}

fn lost() -> DcNativeState {
    DcNativeState::Failed(LOST.0.into())
}

fn state(session: &DcSession) -> Option<DcNativeState> {
    session.native_blocks().map(|view| view.state)
}

#[test]
fn the_session_says_how_blocks_run() {
    let mut exact = boot(waking(), false);
    let mut play = boot(waking(), true);
    assert_eq!(state(&play), None, "off unless the host sets it");

    // Accurate has no blocks to run.
    let (unused, seen) = backend(None);
    exact.set_native_blocks(Ok(unused));
    assert!(seen.dropped.get());
    assert_eq!(state(&exact), None);

    let reason = String::from("no executable memory");
    play.set_native_blocks(Err(reason.clone()));
    assert_eq!(state(&play), Some(DcNativeState::Refused(reason)));
    same(&mut exact, &mut play, 1);
    let view = play.native_blocks().unwrap();
    assert_eq!((view.compiled, view.runs), (0, 0));
    assert!(view.block_instructions > 0, "the interpreter runs blocks");

    let (working, seen) = backend(None);
    play.set_native_blocks(Ok(working));
    assert_eq!(state(&play), Some(DcNativeState::Active));
    same(&mut exact, &mut play, 1);
    let view = play.native_blocks().unwrap();
    assert!(view.compiled > 0 && view.runs > 1_000, "{view:?}");
    assert_eq!(
        view.native_instructions, 0,
        "it passed on every instruction"
    );
    assert!(view.exact_instructions > 0, "the sleep is no block");
    let shown = play.probe().unwrap().dc_ext().unwrap().dc_native();
    assert_eq!(shown, Some(view));

    // A new choice of profile starts without it.
    play.set_play(true);
    assert!(seen.dropped.get());
    assert_eq!(state(&play), None);
    same(&mut exact, &mut play, 1);
}

#[test]
fn a_backend_that_fails_leaves_the_machine_as_it_is() {
    let mut exact = boot(waking(), false);
    let mut play = boot(waking(), true);
    let (failing, seen) = backend(Some(1_000));
    play.set_native_blocks(Ok(failing));
    same(&mut exact, &mut play, 1);
    assert_eq!(seen.runs.get(), 1_000);
    assert!(seen.dropped.get() && seen.held.borrow().is_empty());
    assert_eq!(state(&play), Some(lost()));
    let failed = play.native_blocks().unwrap();

    // The state stays, also after a jump, and the interpreter goes on.
    let saved = play.save_bytes(StateContext::SameInstance).unwrap();
    same(&mut exact, &mut play, 1);
    play.load_bytes(StateContext::SameInstance, &saved).unwrap();
    exact
        .load_bytes(
            StateContext::File,
            &play.save_bytes(StateContext::File).unwrap(),
        )
        .unwrap();
    same(&mut exact, &mut play, 1);
    let view = play.native_blocks().unwrap();
    assert_eq!(view.state, lost());
    assert_eq!(view.runs, failed.runs);
    assert!(view.block_instructions > failed.block_instructions);
}

/// Every way out of the timeline frees all handles before the next block.
#[test]
fn no_handle_outlives_a_jump() {
    type Jump = fn(&mut DcSession, &[Vec<u8>; 2]);
    let jumps: [(&str, Jump); 5] = [
        ("a state file", |session, states| {
            session.load_bytes(StateContext::File, &states[0]).unwrap();
        }),
        ("a rewind", |session, states| {
            let context = StateContext::SameInstance;
            session.load_bytes(context, &states[1]).unwrap();
        }),
        ("a run ahead", |session, _| {
            let context = StateContext::SameInstance;
            let start = session.save_bytes(context).unwrap();
            let speculative = RunControl {
                phase: ExecutionPhase::Speculative,
                ..RETAIN
            };
            let mut out = FrameOutputs {
                video: VideoOut::None,
                audio: &mut Heard(0, 0),
                effects: &mut NoEffects,
            };
            let outcome = session.run_frame(speculative, &mut out);
            assert_eq!(outcome, RunOutcome::FrameDone);
            session.load_bytes(context, &start).unwrap();
        }),
        ("the lid", |session, _| {
            event(session, HostEventKind::DiscEjected(true)).unwrap();
        }),
        ("the power switch", |session, _| {
            event(session, HostEventKind::Reset(ResetKind::PowerOn)).unwrap();
        }),
    ];

    let mut exact = boot(waking(), false);
    let mut play = boot(waking(), true);
    let (working, seen) = backend(None);
    play.set_native_blocks(Ok(working));
    same(&mut exact, &mut play, 1);
    let states = [&mut exact, &mut play].map(|session| {
        [StateContext::File, StateContext::SameInstance]
            .map(|context| session.save_bytes(context).unwrap())
    });
    assert!(states[0] == states[1], "the backend is in a state");

    // Without a jump the code stays from one field to the next.
    let quiet = seen.clears.get();
    same(&mut exact, &mut play, 1);
    assert_eq!(seen.clears.get(), quiet);
    for (name, jump) in jumps {
        assert!(!seen.held.borrow().is_empty(), "before {name}");
        let before = (seen.clears.get(), seen.runs.get());
        jump(&mut exact, &states[0]);
        jump(&mut play, &states[1]);
        assert!(seen.held.borrow().is_empty(), "after {name}");
        assert!(seen.clears.get() > before.0, "{name}");
        same(&mut exact, &mut play, 1);
        assert!(seen.runs.get() > before.1, "{name}");
        assert_eq!(state(&play), Some(DcNativeState::Active), "{name}");
    }
}
