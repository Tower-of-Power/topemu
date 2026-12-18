// SPDX-License-Identifier: MPL-2.0
//! The host symbol table and the host functions (header sections 4.3 and 4.4). Each function
//! queues the bytes and releases of the 6507 instruction it stands for.

use top_cortexm::{HostContext, Stop};

use super::queue::{Entry, FULL_MASK};
use super::run::{
    BACKPRESSURE, BLOCK_QUEUE, BLOCK_READ, FaultCause, Memory, PERIPHERAL_BASE, READ_DONE,
    READ_IDLE, READ_WAITING, STUB_BASE, TABLE_BASE,
};

/// The host functions the stub page offers, in slot order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Host {
    Lda2,
    Ldx2,
    Ldy2,
    LdaStuff,
    LdxStuff,
    LdyStuff,
    Sta3,
    Stx3,
    Sty3,
    Sax3,
    Sta4,
    Stx4,
    Sty4,
    Write5,
    Write6,
    Write3,
    Write4,
    Jmp3,
    Nop2,
    Nop2n,
    Txs2,
    Jsr6,
    Pha3,
    Php3,
    Pla4,
    Plp4,
    JmpToRam3,
    CopyOverblank,
    StartOverblank,
    EndOverblank,
    Read6,
    Read4,
    Memset,
    Memcpy,
    Randint,
    InitNvStore,
    WriteNvChunk,
    ProcessNvStoreEvents,
    IsNvBusy,
    Pla4Ex,
    Plp4Ex,
    WaitForAddress,
    InjectDmaData,
}

/// Symbol names and their functions. The slot of a function is its index.
pub(super) const FUNCTIONS: &[(&[u8], Host)] = &[
    (b"vcsLda2", Host::Lda2),
    (b"vcsLdx2", Host::Ldx2),
    (b"vcsLdy2", Host::Ldy2),
    (b"vcsLdaForBusStuff2", Host::LdaStuff),
    (b"vcsLdxForBusStuff2", Host::LdxStuff),
    (b"vcsLdyForBusStuff2", Host::LdyStuff),
    (b"vcsSta3", Host::Sta3),
    (b"vcsStx3", Host::Stx3),
    (b"vcsSty3", Host::Sty3),
    (b"vcsSax3", Host::Sax3),
    (b"vcsSta4", Host::Sta4),
    (b"vcsStx4", Host::Stx4),
    (b"vcsSty4", Host::Sty4),
    (b"vcsWrite5", Host::Write5),
    (b"vcsWrite6", Host::Write6),
    (b"vcsWrite3", Host::Write3),
    (b"vcsWrite4", Host::Write4),
    (b"vcsJmp3", Host::Jmp3),
    (b"vcsNop2", Host::Nop2),
    (b"vcsNop2n", Host::Nop2n),
    (b"vcsTxs2", Host::Txs2),
    (b"vcsJsr6", Host::Jsr6),
    (b"vcsPha3", Host::Pha3),
    (b"vcsPhp3", Host::Php3),
    (b"vcsPla4", Host::Pla4),
    (b"vcsPlp4", Host::Plp4),
    (b"vcsJmpToRam3", Host::JmpToRam3),
    (b"vcsCopyOverblankToRiotRam", Host::CopyOverblank),
    (b"vcsStartOverblank", Host::StartOverblank),
    (b"vcsEndOverblank", Host::EndOverblank),
    (b"vcsRead6", Host::Read6),
    (b"vcsRead4", Host::Read4),
    (b"memset", Host::Memset),
    (b"memcpy", Host::Memcpy),
    (b"randint", Host::Randint),
    (b"vcsInitNvStore", Host::InitNvStore),
    (b"vcsWriteNvChunk", Host::WriteNvChunk),
    (b"vcsProcessNvStoreEvents", Host::ProcessNvStoreEvents),
    (b"vcsIsNvBusy", Host::IsNvBusy),
    (b"vcsPla4Ex", Host::Pla4Ex),
    (b"vcsPlp4Ex", Host::Plp4Ex),
    (b"vcsWaitForAddress", Host::WaitForAddress),
    (b"injectDmaData", Host::InjectDmaData),
];

/// Value of a host symbol and whether it is a Thumb function (header section 4.3).
pub(super) fn symbol(name: &[u8]) -> Option<(u32, bool)> {
    if let Some(slot) = FUNCTIONS.iter().position(|(known, _)| *known == name) {
        // A function address has bit 0 set.
        return Some(((STUB_BASE + 4 * slot as u32) | 1, true));
    }
    let table = |offset| Some((TABLE_BASE + offset, false));
    let gpio = |offset| Some((PERIPHERAL_BASE + offset, false));
    match name {
        b"ColorLookup" => table(0),
        b"ReverseByte" => table(0x200),
        b"ADDR_IDR" => gpio(0x10),
        b"DATA_IDR" => gpio(0x410),
        b"DATA_ODR" => gpio(0x414),
        b"DATA_MODER" => gpio(0x400),
        _ => None,
    }
}

/// The 49 bytes of the overblank routine that the 6507 copies into RIOT RAM at `$80`. The
/// source, with the cycle comments, is `testroms/a2600/elf/overblank.s`.
pub(super) const OVERBLANK: [u8; 49] = [
    0xa0, 0x00, 0xa5, 0xe0, 0x85, 0x02, 0x85, 0x2d, 0x98, 0x4a, 0xaa, 0xb5, 0xe0, 0x90, 0x04, 0x4a,
    0x4a, 0x4a, 0x4a, 0xc8, 0xc0, 0x1d, 0xd0, 0x04, 0xa2, 0x02, 0x86, 0x00, 0xc0, 0x20, 0xd0, 0x04,
    0xa2, 0x00, 0x86, 0x00, 0xc0, 0x3f, 0xd0, 0xdc, 0xea, 0xad, 0xff, 0xff, 0xd0, 0xfb, 0x4c, 0x00,
    0x10,
];

/// Where the overblank routine sits in RIOT RAM and the address of the branch after its
/// polling load.
const OVERBLANK_BASE: u8 = 0x80;
const OVERBLANK_BRANCH: u16 = 0x00ac;

/// A host call that did not finish.
enum Halt {
    Blocked(u8),
    Fault(FaultCause),
}

type Done = Result<(), Halt>;

impl Memory<'_> {
    fn entry(&self, address: u16, mask: u16, value: u8, release: bool) -> Entry {
        Entry {
            address: address & 0x1fff,
            mask,
            value,
            release,
            stamp: self.st.core,
        }
    }

    fn push(&mut self, entry: Entry) -> Done {
        self.queue
            .push(entry)
            .map_err(|_| Halt::Fault(FaultCause::QueueOverflow))
    }

    /// Drives `value` at the next sequential address.
    fn put(&mut self, value: u8) -> Done {
        let address = self.st.next;
        let entry = self.entry(address, FULL_MASK, value, false);
        self.push(entry)?;
        self.st.next = address.wrapping_add(1) & 0x1fff;
        Ok(())
    }

    /// Drives `value` at `address` and continues after it.
    fn put_at(&mut self, value: u8, address: u16) -> Done {
        let entry = self.entry(address, FULL_MASK, value, false);
        self.push(entry)?;
        self.st.next = address.wrapping_add(1) & 0x1fff;
        Ok(())
    }

    fn skip(&mut self, count: u32) {
        self.st.next = (u32::from(self.st.next) + count) as u16 & 0x1fff;
    }

    /// Drives `value` at `address` without moving the counter.
    fn stuff(&mut self, value: u8, address: u16) -> Done {
        let entry = self.entry(address, FULL_MASK, value, false);
        self.push(entry)
    }

    fn release(&mut self, address: u16, mask: u16) -> Done {
        let entry = self.entry(address, mask, 0, true);
        self.push(entry)
    }

    /// `opcode`, then the one-byte operand.
    fn immediate(&mut self, opcode: u8, value: u32) -> Done {
        self.put(opcode)?;
        self.put(value as u8)
    }

    /// `opcode`, the zero-page address, then a release at it.
    fn store_zero_page(&mut self, opcode: u8, zp: u32) -> Done {
        self.put(opcode)?;
        self.put(zp as u8)?;
        self.release(u16::from(zp as u8), FULL_MASK)
    }

    /// `opcode`, the two address bytes, then a release at the address.
    fn store_absolute(&mut self, opcode: u8, address: u32) -> Done {
        self.put(opcode)?;
        self.put(address as u8)?;
        self.put((address >> 8) as u8)?;
        self.release(address as u16, FULL_MASK)
    }

    /// `LDA #value` and `STA zp`, then a release at `zp`.
    fn write_zero_page(&mut self, zp: u32, value: u32) -> Done {
        self.immediate(0xa9, value)?;
        self.store_zero_page(0x85, zp)
    }

    fn write_absolute(&mut self, address: u32, value: u32) -> Done {
        self.immediate(0xa9, value)?;
        self.store_absolute(0x8d, address)
    }

    /// The reset vector and the console-side start-up sequence (header section 7, steps 3 and 4).
    pub(super) fn start_sequence(&mut self) {
        let _ = self.start();
    }

    fn start(&mut self) -> Done {
        self.put_at(0x00, 0x1ffc)?;
        self.put(0x10)?;
        self.st.next = 0x1000;
        self.copy_overblank()?;
        self.start_overblank()?;
        self.end_overblank()?;
        self.nop_sled(1024)
    }

    fn copy_overblank(&mut self) -> Done {
        for (i, byte) in OVERBLANK.into_iter().enumerate() {
            self.write_zero_page(u32::from(OVERBLANK_BASE) + i as u32, u32::from(byte))?;
        }
        Ok(())
    }

    fn start_overblank(&mut self) -> Done {
        self.put(0x4c)?;
        self.put(OVERBLANK_BASE)?;
        self.put(0x00)?;
        self.release(u16::from(OVERBLANK_BASE), FULL_MASK)
    }

    fn end_overblank(&mut self) -> Done {
        self.put_at(0x00, 0x1fff)?;
        self.release(OVERBLANK_BRANCH, FULL_MASK)?;
        self.st.next = 0x1000;
        Ok(())
    }

    fn nop_sled(&mut self, count: u32) -> Done {
        if count > 0 {
            self.put(0xea)?;
            self.skip(count - 1);
        }
        Ok(())
    }

    /// Runs the host function of `slot`: reads its arguments from R0..R3 and writes R0.
    ///
    /// # Errors
    /// The stop the core must raise: [`Stop::Blocked`] to retry the fetch later, or a fault
    /// whose cause is left in `self.cause`.
    pub(super) fn host_call(
        &mut self,
        slot: u32,
        ctx: &mut HostContext<'_>,
        address: u32,
    ) -> Result<(), Stop> {
        let result = match FUNCTIONS.get(slot as usize) {
            Some(&(_, host)) => self.run(host, slot, ctx),
            None => Err(Halt::Fault(FaultCause::Unmapped {
                address,
                access: top_cortexm::Access::Fetch,
            })),
        };
        match result {
            Ok(()) => Ok(()),
            Err(Halt::Blocked(reason)) => {
                self.st.block = reason;
                Err(Stop::Blocked)
            }
            Err(Halt::Fault(cause)) => {
                self.cause = Some(cause);
                Err(Stop::Fault {
                    address,
                    access: top_cortexm::Access::Fetch,
                })
            }
        }
    }

    fn run(&mut self, host: Host, slot: u32, ctx: &mut HostContext<'_>) -> Done {
        use Host::{
            CopyOverblank, EndOverblank, InitNvStore, InjectDmaData, IsNvBusy, Jmp3, JmpToRam3,
            Jsr6, Lda2, LdaStuff, Ldx2, LdxStuff, Ldy2, LdyStuff, Memcpy, Memset, Nop2, Nop2n,
            Pha3, Php3, Pla4, Pla4Ex, Plp4, Plp4Ex, ProcessNvStoreEvents, Randint, Read4, Read6,
            Sax3, Sta3, Sta4, StartOverblank, Stx3, Stx4, Sty3, Sty4, Txs2, WaitForAddress, Write3,
            Write4, Write5, Write6, WriteNvChunk,
        };
        let (a0, a1) = (ctx.reg(0), ctx.reg(1));
        match host {
            Memset | Memcpy | Randint | InitNvStore | WriteNvChunk | ProcessNvStoreEvents
            | IsNvBusy => return self.library(host, ctx),
            Pla4Ex | Plp4Ex | WaitForAddress | InjectDmaData => {
                return Err(Halt::Fault(FaultCause::UnsupportedHostFunction(slot as u8)));
            }
            Read4 | Read6 => return self.read(host == Read6, a0, ctx),
            _ => {}
        }
        // Back-pressure: a call that would add entries waits while ten or more are queued.
        if self.queue.len() >= BACKPRESSURE {
            return Err(Halt::Blocked(BLOCK_QUEUE));
        }
        match host {
            Lda2 => self.immediate(0xa9, a0),
            Ldx2 => self.immediate(0xa2, a0),
            Ldy2 => self.immediate(0xa0, a0),
            LdaStuff => self.immediate(0xa9, 0),
            LdxStuff => self.immediate(0xa2, 0),
            LdyStuff => self.immediate(0xa0, 0),
            Sta3 => self.store_zero_page(0x85, a0),
            Stx3 => self.store_zero_page(0x86, a0),
            Sty3 => self.store_zero_page(0x84, a0),
            Sax3 => self.store_zero_page(0x87, a0),
            Sta4 => self.store_absolute(0x8d, a0),
            Stx4 => self.store_absolute(0x8e, a0),
            Sty4 => self.store_absolute(0x8c, a0),
            Write5 => self.write_zero_page(a0, a1),
            Write6 => self.write_absolute(a0, a1),
            Write3 => {
                self.put(0x85)?;
                self.put(a0 as u8)?;
                self.stuff(a1 as u8, u16::from(a0 as u8))
            }
            Write4 => {
                self.put(0x8d)?;
                self.put(a0 as u8)?;
                self.put((a0 >> 8) as u8)?;
                self.stuff(a1 as u8, a0 as u16)
            }
            Jmp3 => {
                self.put(0x4c)?;
                self.put(0x00)?;
                self.put(0x10)?;
                self.st.next = 0x1000;
                Ok(())
            }
            Nop2 => self.put(0xea),
            Nop2n => self.nop_sled(a0),
            Txs2 => self.put(0x9a),
            Jsr6 => {
                self.put(0x20)?;
                self.put(a0 as u8)?;
                self.release(0, 0x1000)?;
                self.put((a0 >> 8) as u8)?;
                self.st.next = a0 as u16 & 0x1fff;
                Ok(())
            }
            Pha3 => self.stack_access(0x48),
            Php3 => self.stack_access(0x08),
            Pla4 => self.stack_access(0x68),
            Plp4 => self.stack_access(0x28),
            JmpToRam3 => self.store_absolute(0x4c, a0),
            CopyOverblank => self.copy_overblank(),
            StartOverblank => self.start_overblank(),
            EndOverblank => self.end_overblank(),
            _ => unreachable!("library and unsupported functions returned above"),
        }
    }

    /// An opcode, then a release on the first access with A12 low: the stack access.
    fn stack_access(&mut self, opcode: u8) -> Done {
        self.put(opcode)?;
        self.release(0, 0x1000)
    }

    /// `vcsRead4` and `vcsRead6`: queue `LDA abs`, then block until the 6507 has read the
    /// address and hand the byte on the bus to the program.
    fn read(&mut self, nop: bool, address: u32, ctx: &mut HostContext<'_>) -> Done {
        match self.st.read_state {
            READ_WAITING => return Err(Halt::Blocked(BLOCK_READ)),
            READ_DONE => {
                ctx.set_reg(0, u32::from(self.st.read_byte));
                self.st.read_state = READ_IDLE;
                if self.st.read_nop {
                    self.put(0xea)?;
                }
                return Ok(());
            }
            _ => {}
        }
        if self.queue.len() >= BACKPRESSURE {
            return Err(Halt::Blocked(BLOCK_QUEUE));
        }
        self.put(0xad)?;
        self.put(address as u8)?;
        self.put((address >> 8) as u8)?;
        self.release(address as u16, FULL_MASK)?;
        self.st.read_state = READ_WAITING;
        self.st.read_addr = address as u16 & 0x1fff;
        self.st.read_nop = nop;
        Err(Halt::Blocked(BLOCK_READ))
    }

    /// `memset`, `memcpy`, `randint` and the storage stubs (header section 4.4, notes 8, 9).
    fn library(&mut self, host: Host, ctx: &mut HostContext<'_>) -> Done {
        let stop = |s: Stop| Halt::Fault(FaultCause::of(s));
        match host {
            Host::Memset => {
                let (dst, value, count) = (ctx.reg(0), ctx.reg(1) as u8, ctx.reg(2));
                for i in 0..count {
                    self.host_write(dst.wrapping_add(i), value).map_err(stop)?;
                }
                ctx.set_reg(0, dst);
            }
            Host::Memcpy => {
                let (dst, src, count) = (ctx.reg(0), ctx.reg(1), ctx.reg(2));
                for i in 0..count {
                    let byte = self.host_read(src.wrapping_add(i)).map_err(stop)?;
                    self.host_write(dst.wrapping_add(i), byte).map_err(stop)?;
                }
                ctx.set_reg(0, dst);
            }
            Host::Randint => ctx.set_reg(0, self.st.random()),
            Host::IsNvBusy => ctx.set_reg(0, 0),
            _ => {}
        }
        Ok(())
    }
}
