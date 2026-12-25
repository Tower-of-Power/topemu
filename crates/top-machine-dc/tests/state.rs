// SPDX-License-Identifier: MPL-2.0
//! Saved states in the middle of everything that takes time.
mod common;

use core::num::NonZeroU64;

use common::{CORE, CORE_REGS, MAPLE, Program, RAM, SECOND};
use top_holly::sb::normal;
use top_machine_dc::Machine;
use top_maple::ControllerCondition;
use top_state::file::{self, Directory, Error, MediaPolicy};
use top_state::{HashCache, Scratch, Slot, StateHash, Synced, hash, load, save};
use top_time::Time;

/// Longer than the drive's reset and the whole Maple transfer.
const END: u64 = SECOND / 700 / CORE;

/// Starts the drive, a flash ROM write, the sound processor, a timer with its
/// interrupt, both kinds of DMA, a render and a Maple transfer, then sleeps
/// between interrupts.
fn busy() -> Program {
    let mut program = Program::new();
    program.listen(0xA000_0000 - 0x600 + 0x200);
    program.store(&[(0xFFD8_000C, 50), (0xFFD8_0008, 40)]);
    program.store16(&[(0xFFD8_0010, 0x20), (0xFFD0_0004, 0xF000)]);
    for (address, value) in [
        (0xFFD8_0004, 1),
        (0xA05F_709C, 0xA1),
        (0xA020_0555, 0xAA),
        (0xA020_02AA, 0x55),
        (0xA020_0555, 0xA0),
        (0xA021_0000, 0x12),
    ] {
        program.set(0, value).set(1, address).code(&[0x2100]); // mov.b r0,@r1
    }
    program.set(2, RAM + 0x1000).set(3, 0x100).set(4, 0);
    // mov.l r4,@r2; add #4,r2; add #1,r4; dt r3; bf to the start
    program.code(&[0x2242, 0x7204, 0x7401, 0x4310, 0x8BFA]);
    // tas.b @r1, and a block from the store queue with pref @r1
    program.set(1, RAM + 0x800).code(&[0x411B]);
    program.store(&[(0xFF00_0038, 0x0C), (0xE000_2000, 0x55)]);
    program.set(1, 0xE000_2000).code(&[0x0183]);
    program.store(&[
        (0xA070_2C00, 0),
        (0xFFA0_0020, 0x0C00_1000),
        (0xFFA0_0028, 0x20),
        (0xFFA0_002C, 0x12C1),
        (0xFFA0_0040, 0x8201),
        (0xA05F_6800, 0x1100_0000),
        (0xA05F_6804, 0x400),
        (0xA05F_6808, 1),
        (0xA500_0000, 0x8000_0000),
        (0xA500_0004, 0x8000_0000),
        (CORE_REGS + 0x008, 0),
        (CORE_REGS + 0x060, 0x0010_0000),
        (CORE_REGS + 0x014, 1),
        (RAM + 0x100, 0x8000_0000),
        (RAM + 0x104, 0x0C00_0200),
        (RAM + 0x108, 0x0000_2001),
        (MAPLE + 0x8C, 0x6155_007F),
        (MAPLE + 0x04, 0x0C00_0100),
        (MAPLE + 0x14, 1),
        (MAPLE + 0x18, 1),
    ]);
    program.halt();
    program.at = 0x200;
    program.set(1, 0xFFD8_0010).set(0, 0x20).code(&[
        0x6411, // Read the flag, then clear it.
        0x2101, 0x7A01, // add #1,r10
        0x002B, 0x0009,
    ]);
    program
}

struct Console {
    synced: Synced<Machine>,
    cache: HashCache,
    scratch: Scratch<Machine>,
}

impl Console {
    fn new(instance: u64) -> Self {
        let mut machine = busy().machine();
        machine.set_controller(0, Some(ControllerCondition::idle()));
        let instance = NonZeroU64::new(instance).unwrap();
        let mut synced = Synced::new(machine, instance, &identity()).unwrap();
        synced.set_cut(Time::dc(0));
        let mut scratch = Scratch::new(synced.sys.scalars());
        let cache = HashCache::new(&synced, &mut scratch);
        Self {
            synced,
            cache,
            scratch,
        }
    }

    /// Runs to a core clock.
    fn run(&mut self, clock: u64) {
        let cut = Time::dc(clock * CORE);
        self.synced.sys.run_until(cut).unwrap();
        self.synced.set_cut(cut);
    }

    fn hash(&mut self) -> StateHash {
        hash(&mut self.synced, &mut self.cache, &mut self.scratch).unwrap()
    }

    fn write(&mut self) -> Vec<u8> {
        let params = self.synced.sys.params().clone();
        params.with_file_identity(|id| {
            let (size, _) = file::buffer_requirements(&self.synced, id, &mut self.scratch).unwrap();
            let mut image = vec![0; size];
            let len = file::encode(&self.synced, id, &mut image, &mut self.scratch).unwrap();
            image.truncate(len);
            image
        })
    }

    fn read(&mut self, image: &[u8]) -> Result<(), Error> {
        let params = self.synced.sys.params().clone();
        let mut directory = Directory::new(64);
        params.with_file_identity(|id| {
            file::decode(
                &mut self.synced,
                id,
                image,
                &mut self.scratch,
                &mut directory,
                MediaPolicy::Require,
            )
            .map(|_| ())
        })
    }
}

fn identity() -> top_state::MachineIdentity<'static> {
    busy().machine().identity()
}

/// The state at the end of a run that nothing interrupts.
fn uninterrupted() -> StateHash {
    let mut console = Console::new(1);
    console.run(END);
    let machine = &console.synced.sys;
    let raised = machine.board().irq.read(0x100).unwrap();
    for bit in [
        normal::CH2_DMA_DONE,
        normal::RENDER_DONE_VIDEO,
        normal::MAPLE_DMA_DONE,
    ] {
        assert!(raised & (1 << bit) != 0, "bit {bit} of {raised:X}");
    }
    assert!(machine.processor().cpu.regs.r[10] > 5, "no interrupts");
    let memory = machine.main_memory();
    assert_eq!([memory[0x800], memory[0x2000]], [0x80, 0x55]);
    console.hash()
}

#[test]
fn a_state_at_every_cut_goes_on_the_same_way() {
    let mut console = Console::new(2);
    let seed = console.synced.sys.scalars();
    let mut slot = Slot::new(&console.synced, seed);
    let every = 0..4_000;
    let later = (4_000..END).step_by(997);
    for clock in every.chain(later) {
        console.run(clock);
        save(&mut console.synced, &mut slot).unwrap();
        // What happens next is forgotten.
        console.run(clock + 40);
        load(&mut console.synced, &mut slot).unwrap();
    }
    console.run(END);
    assert_eq!(console.hash(), uninterrupted());
}

#[test]
fn a_file_brings_the_state_to_another_console() {
    let whole = uninterrupted();
    let mut first = Console::new(3);
    let mut second = Console::new(4);
    for clock in [0, 1_001, 2_500, 3_300, 30_000, 200_000] {
        first.run(clock);
        let image = first.write();
        second.read(&image).unwrap();
        assert_eq!(second.hash(), first.hash(), "clock {clock}");
        assert_eq!(second.synced.sys.now(), first.synced.sys.now());
        second.run(END);
        assert_eq!(second.hash(), whole, "from clock {clock}");
    }
    // A damaged file changes nothing.
    let mut image = first.write();
    let middle = image.len() / 2;
    image[middle] ^= 0x10;
    assert!(second.read(&image).is_err());
    assert_eq!(second.hash(), whole);
}
