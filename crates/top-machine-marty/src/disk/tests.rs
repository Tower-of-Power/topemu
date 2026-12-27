// SPDX-License-Identifier: MPL-2.0
use alloc::vec;

use top_marty::clock::MICROSECOND;

use super::*;
use crate::board::Launch;
use crate::machine::Machine;
use crate::machine::tests::run;
use crate::testing::{Code, Log, launch, peek};

/// Where the program has the sector that it writes, and puts what it reads.
const SOURCE: u16 = 0x1000;
const TARGET: u16 = 0x2000;
/// Where it puts the status of the controller after the write and the read.
const WRITE_STATUS: u16 = 0x600;
const READ_STATUS: u16 = 0x602;
/// Set by the program: nothing was put here yet.
const PENDING: u16 = 0xffff;

/// A dump of 1.25 MB whose bytes are all `fill`.
pub fn image(fill: u8) -> FloppyImage {
    FloppyImage::open(&vec![fill; 1_261_568]).unwrap().remove(0)
}

/// Send a sector through DMA channel 0 with a command, and keep the status.
fn transfer(code: &mut Code, mode: u8, address: u16, command: u8, status: u16) {
    let [low, high] = address.to_le_bytes();
    for (port, value) in [
        (0xa0, 0x02),
        (0xa1, 0),
        (0xaa, mode),
        (0xa2, 0xff),
        (0xa3, 0x03),
        (0xa4, low),
        (0xa5, high),
        (0xa6, 0),
        (0xa7, 0),
        (0xaf, 0x0e),
        (0x0200, command),
    ] {
        code.out(port, value);
    }
    // L: IN AL, DX; TEST AL, 1; JNZ L; XOR AH, AH; MOV [status], AX
    let [low, high] = status.to_le_bytes();
    code.input(0x0200).bytes(&[0xa8, 0x01, 0x75, 0xfb]);
    code.bytes(&[0x30, 0xe4, 0xa3, low, high]);
}

/// A console that reads sector 1 of the first track, after it wrote it if
/// `writes` is set.
fn console(disk: Option<Disk>, writes: bool) -> Launch {
    let mut code = Code::default();
    code.start().vector(0x4b, 0x800).controllers([0x7f, 0xf7]);
    code.store(WRITE_STATUS, PENDING);
    code.store(READ_STATUS, PENDING);
    code.store(SOURCE, 0xbeef).store(SOURCE + 0x3fe, 0x1234);
    // Select the drive; motor and double density. Look at each field whether it
    // is ready. L: STI; HLT; CLI; IN AL, DX; TEST AL, 2; JZ L
    code.out(0x020c, 0x01).out(0x0208, 0x12);
    code.bytes(&[0xfb, 0xf4, 0xfa, 0xec, 0xa8, 0x02, 0x74, 0xf8]);
    code.out(0x0204, 1);
    if writes {
        transfer(&mut code, 0x48, SOURCE, 0xa0, WRITE_STATUS);
    }
    transfer(&mut code, 0x44, TARGET, 0x80, READ_STATUS);
    code.wait_for_ever();
    // PUSH AX; PUSH DX; clear the field interrupt; POP DX; POP AX; IRET
    let mut field = Code::default();
    field.bytes(&[0x50, 0x52]).out(0x05ca, 0);
    field.out(0x0010, 0x20).out(0x0000, 0x20);
    field.bytes(&[0x5a, 0x58, 0xcf]);
    let mut launch = launch(&[(0, &code), (0x800, &field)]);
    launch.floppy = disk;
    launch
}

fn word(machine: &Machine, address: u16) -> u16 {
    peek(machine.memory(), address.into())
}

/// Run until the program has a status.
fn finish(machine: &mut Machine, status: u16) {
    let start = machine.time();
    // Main memory is zero until the program starts.
    while machine.time() == 0 || word(machine, status) == PENDING {
        let next = machine.time() + 5000 * MICROSECOND;
        run(machine, next, &mut Log::default());
        assert!(next - start < 2_000_000 * MICROSECOND, "it never ends");
    }
}

/// A console that writes a sector and reads it.
pub fn writing_launch() -> Launch {
    console(Some(Disk::new(image(7), false)), true)
}

/// The same in the middle of the write.
pub fn writing() -> Machine {
    let mut machine = Machine::new(writing_launch()).unwrap();
    while machine.disk().unwrap().writes().is_none() {
        let next = machine.time() + 1000 * MICROSECOND;
        run(&mut machine, next, &mut Log::default());
        assert!(next < 2_000_000 * MICROSECOND, "no write");
    }
    assert_eq!(word(&machine, WRITE_STATUS), PENDING);
    machine
}

/// Run to the end of the read and check that it gave what was written.
pub fn check_read(machine: &mut Machine) {
    finish(machine, READ_STATUS);
    assert_eq!(word(machine, READ_STATUS), 0);
    let read = [0, 2, 0x3fc, 0x3fe].map(|offset| word(machine, TARGET + offset));
    assert_eq!(read, [0xbeef, 0, 0, 0x1234]);
}

#[test]
fn a_program_writes_a_sector_and_the_next_start_has_it() {
    let mut machine = writing();
    check_read(&mut machine);
    assert_eq!(word(&machine, WRITE_STATUS), 0);
    let writes = machine.disk().unwrap().writes().unwrap();
    assert_eq!(machine.disk().unwrap().image(), Some(&image(7)));

    let mut disk = Disk::new(image(7), false);
    assert_eq!(disk.put_back(&writes[..9]), Err(ImageError::Inconsistent));
    assert_eq!(disk.writes(), None);
    disk.put_back(&writes).unwrap();
    let mut next = Machine::new(console(Some(disk), false)).unwrap();
    check_read(&mut next);
    assert_eq!(next.disk().unwrap().writes(), Some(writes));
}

#[test]
fn marty_sector_writes_survive_an_overlay_mount_and_power_cycle() {
    let mut machine = writing();
    check_read(&mut machine);
    let overlay = machine.disk().unwrap().overlay();
    assert_eq!(&overlay[..2], &[0, 1]);
    // Cell 1500 lies inside the untouched second sector. A zero written
    // over a 7 in sector one legitimately gives an XOR byte of 7.
    let intact = 1500;
    let track = machine.disk().unwrap().writes().unwrap();
    assert_eq!(&track[6 + intact..][..32], &[7; 32]);
    assert_eq!(&overlay[7 + intact..][..32], &[0; 32]);
    let mut disk = Disk::from(image(7));
    disk.load_overlay(&overlay).unwrap();
    let mounted = Machine::new(console(Some(disk), false)).unwrap();
    let mut next = Machine::new(mounted.power_cycle().unwrap()).unwrap();
    check_read(&mut next);
    assert_eq!(next.disk().unwrap().overlay(), overlay);
    assert_eq!(next.disk().unwrap().image(), Some(&image(7)));
}

#[test]
fn a_protected_floppy_stays_as_it_is() {
    let mut machine = Machine::new(console(Some(Disk::new(image(7), true)), true)).unwrap();
    finish(&mut machine, READ_STATUS);
    assert_eq!(word(&machine, WRITE_STATUS), 0x40);
    assert_eq!(word(&machine, READ_STATUS), 0);
    assert_eq!(word(&machine, TARGET), 0x0707);
    assert_eq!(machine.disk().unwrap().writes(), None);
}
