// SPDX-License-Identifier: MPL-2.0
//! Game Boy Advance interrupt controller, keypad and low-power gates (AGB `SoC`).
//!
//! **Used in** AGB-001, AGS-001/101 and OXY-001 GBA mode.
//!
//! **Overview.** Fourteen sources latch requests into IF. The board independently
//! drives the HALT wake condition and the ARM7TDMI IRQ pin. The keypad presents
//! active-low switches and compares them against a programmable mask.
//!
//! ## Register map
//!
//! ```text
//! Address   Bytes  Register  Read mask  Write mask  Reset  Write rule
//! 04000130    2    KEYINPUT    03FF       0000       03FF   ignored
//! 04000132    2    KEYCNT      C3FF       C3FF       0000   replace
//! 04000200    2    IE          3FFF       3FFF       0000   replace
//! 04000202    2    IF          3FFF       3FFF       0000   one clears
//! 04000208    2    IME         0001       0001       0000   replace
//! 04000301    1    HALTCNT       00         80         --   command
//! ```
//!
//! IE and IF share the following bit assignment. Bits 14–15 read zero.
//!
//! ```text
//! bit   0       1       2         3–6        7       8–11    12      13
//!       VBlank  HBlank  VCounter  Timer 0–3  Serial  DMA0–3  Keypad  Game Pak
//! ```
//!
//! KEYINPUT/KEYCNT bits 0–9 in order are A, B, Select, Start, Right, Left,
//! Up, Down, R, L. KEYINPUT gives 0 for pressed, 1 for released. In KEYCNT
//! 1 selects a key, bit 14 gates the request, bit 15 selects AND (clear for
//! OR). Unused bits read zero and ignore writes. The IME high byte and
//! `0400020A–20B` read zero. HALTCNT readback is zero. \[1\]\[2\]\[3\]
//!
//! ## Behaviour and quirks
//!
//! 1. **Request and acknowledgement (consensus).** A peripheral request sets
//!    its sticky IF bit independently of IE, IME and CPSR.I. IRQ entry never
//!    acknowledges it. Writing IF clears only written ones in addressed byte
//!    lanes. Byte writes to IE preserve the other byte, and a word at
//!    `04000200` includes both IE and IF on the same MMIO completion. \[1\]\[2\]
//! 2. **Board timing (single-source, NanoBoyAdvance).** Take t as the
//!    completion of a one-cycle MMIO access or the peripheral's request edge.
//!    At t+1 publish the pending IE, IF, IME. Changes to `IE & IF != 0`
//!    reach the wake gate at t+2. Changes to `IME & (IE & IF != 0)` reach
//!    the CPU IRQ pin at t+3. This is true on assertion and deassertion;
//!    independently scheduled edges can yield a short pulse. If acknowledge
//!    and request target one bit on the same clock, the baseline applies
//!    pending changes in dispatch order; hardware priority is U-2622.
//!    For PPU sources, relative to the blanking flag edge, the enabled VBlank
//!    or HBlank request is at +1. A VCOUNT increment is compared at +1;
//!    a false→true match with IRQ enabled requests at +2 from that increment.
//!    Timer and DMA completion times are in their own headers. \[2\]\[4\]
//! 3. **CPU recognition (single-source, NanoBoyAdvance).** Sample the pin at
//!    instruction boundaries with the IRQ-disable value latched at the start
//!    of the preceding instruction (or pipeline refill). An accepted IRQ
//!    spends one old-stream opcode fetch at its normal bus cost, then refills
//!    ARM words at `00000018` and `0000001C`, one clock each. There is no
//!    fixed additional board wait for IRQ and no FIQ source in this block.
//!    From acceptance to the vector instruction being ready to execute costs
//!    the old-stream fetch plus two BIOS clocks, excluding DMA contention.
//!    \[1\]\[5\]
//! 4. **HALT (consensus for wake mask, single-source for clocks).** HALTCNT
//!    writes require the CPU's visible R15 to lie in BIOS; authorization and
//!    byte lanes are shared with POSTFLG at `04000300`. Bit 7 clear consumes
//!    one cycle after the write before halting. DMA can issue the write for a
//!    CPU that is in BIOS. The CPU then sleeps before the access it is waiting
//!    to make, even inside a branch, and makes it after the wake (single-source,
//!    Mesen2 and the `haltcnt` test; NanoBoyAdvance finishes the branch first) \[6\]. The
//!    test's `CPUSET DMA` row still reads one clock short here, 4153 against 4154
//!    (U-2622). Continue scheduling PPU, APU,
//!    timer and DMA events. With the wake gate true, spend one further cycle
//!    before resuming the CPU. IME and CPSR.I only govern vectoring. An
//!    already-pending enabled source therefore permits immediate wake after
//!    the entry cycle. DMA can hold the CPU bus during wake. \[1\]\[2\]\[5\]
//! 5. **STOP (single-source, GBATEK).** Bit 7 set requests oscillator stop.
//!    Follow the platform contract in `firmware.rs`: pause CPU, video,
//!    audio, DMA, timers and the serial shift clock with remaining event
//!    times preserved. Enabled keypad, Game Pak and GPIO SI events can
//!    wake through the asynchronous path independently of IF propagation.
//!    NanoBoyAdvance leaves STOP unimplemented. Mesen2 stalls the CPU until
//!    its keypad condition is true, while continuing PPU and timer steps.
//!    Wake and restart latencies are U-2624 and U-2671. \[1\]\[5\]\[6\]
//! 6. **Key compare (single-source, NanoBoyAdvance).** With bit 14 set,
//!    evaluate on each key input event and after a KEYCNT write. Define
//!    P=`~KEYINPUT & 03FF` and M=`KEYCNT & 03FF`. OR mode requests IF bit 12
//!    if `P & M != 0`. AND requests when `P == M`, so additional keys
//!    prevent the match, and zero mask matches no keys pressed. The baseline
//!    requests on every qualifying evaluation, including a write while keys
//!    are held. One halfword write reevaluates only once, with both bytes
//!    committed. Separate byte accesses each reevaluate. GBATEK describes the
//!    AND mode as all selected keys pressed; extra-key and retrigger edge
//!    behavior are U-2623. \[1\]\[3\]
//!
//! ## Independent test vectors
//!
//! 1. With IE=IME=0, raise DMA2 at t=10 → IF=`0400` from t=11, pin low
//!    throughout. Complete IF byte write `04` to `04000203` at t=20 → IF
//!    clears at t=21. \[2\]
//! 2. Pre-enable IE bit 3 and IME. Timer 0 request at t=10 → IF bit 3 at 11,
//!    wake gate at 12 and CPU pin at 13. Clear IF bit 3 by a write completing
//!    at 20 → IF clear at 21, wake gate false at 22, pin low at 23. \[2\]
//! 3. With IME=0, leave HALT waiting and pre-enable IE bit 12. Keypad
//!    request at t=10 → first resumed CPU bus cycle may begin at t=13,
//!    with IRQ pin still low. \[2\]\[5\]
//! 4. Set `KEYCNT=C001` with A+B pressed → no keypad request. Release B
//!    at t=10 → `KEYINPUT=03FE`, IF bit 12 at t=11. With both down and
//!    `KEYCNT=4001`, both pressed qualifies immediately on the control write.
//!    \[2\]\[3\]
//! 5. Set IE bit 3 and preexisting IF bits 3 and 4. Complete 32-bit write
//!    `00080010` to IE at t=10 → IE=`0010`, IF=`0010` at t=11, so wake
//!    remains enabled throughout. \[2\]
//! 6. Accept an IRQ at a boundary with an ordinary one-cycle IWRAM old
//!    fetch and no DMA → one IWRAM clock plus two BIOS clocks before the
//!    vector instruction is ready (three clocks from acceptance). \[5\]
//!
//! ## Known unknowns
//!
//! - U-2622 — same-cycle IF request versus acknowledge and exact IRQ pulse capture.
//! - U-2623 — keypad AND with extra or zero keys and reassertion after acknowledge.
//! - U-2624 — STOP oscillator domains, wake source masks and restart latency.
//!
//! ## References
//!
//! 1. Martin Korth, [GBATEK, GBA Interrupt Control and System Control](https://problemkaputt.de/gbatek.htm#gbainterruptcontrol),
//!    local snapshot `gbatek.htm:2911–2932,3329–3517,3583–3601`.
//! 2. NanoBoyAdvance \[NBA\], `src/nba/src/hw/irq/irq.cc:10–13,25–159`,
//!    `src/nba/src/bus/io.cc:157–170,602–605,668–671`.
//! 3. \[NBA\], `src/nba/src/hw/keypad/keypad.cc:16–46,60–98`,
//!    `src/nba/src/hw/keypad/keypad.hh:18–33`, `src/nba/src/bus/io.cc:594–600`.
//! 4. \[NBA\], `src/nba/src/hw/ppu/ppu.cc:103–155,194–233`.
//! 5. \[NBA\], `src/nba/src/bus/io.cc:546–561`, `src/nba/src/core.cc:75–107`,
//!    `src/nba/src/arm/arm7tdmi.hh:34–79,188–219,228–244`.
//! 6. [Mesen2](https://github.com/SourMesen/Mesen2)
//!    `b9fa69ddc6d0a331fb103fdb5eef6904305703c2`,
//!    `Core/GBA/GbaMemoryManager.cpp:91–98,118–157,630–645,706–713`,
//!    `Core/GBA/GbaCpu.h:117–126,199–243`. The `haltcnt` test is
//!    [hw-test](https://github.com/nba-emu/hw-test)
//!    `haltcnt/source/main.c:73–98,147–160`.
//!
//! \[NBA\] [NanoBoyAdvance](https://github.com/nba-emu/NanoBoyAdvance)
//! revision `55b5cf0ae3d929582ac5bfd486558173502b8354`.

use top_state::Pod;

#[derive(Clone, Copy, Pod)]
struct Registers {
    #[id(1)]
    ie: u16,
    #[id(2)]
    flags: u16,
    #[id(3)]
    ime: bool,
}

impl Registers {
    /// IE, IF and IME reset to zero (register map).
    const RESET: Self = Self {
        ie: 0,
        flags: 0,
        ime: false,
    };

    fn enabled(self) -> bool {
        self.ie & self.flags != 0
    }
}

#[derive(Clone, Copy, Pod)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "The interrupt sequencer retains independent requests and pin levels"
)]
pub struct Irq {
    #[id(1)]
    visible: Registers,
    #[id(2)]
    pending: Registers,
    #[id(3)]
    publish: bool,
    #[id(4)]
    wake_due: Option<bool>,
    #[id(5)]
    pin_due: [Option<bool>; 2],
    #[id(6)]
    pub wake: bool,
    #[id(7)]
    pub pin: bool,
    #[id(8)]
    pub pin_since: u64,
    #[id(9)]
    keys: u16,
    #[id(10)]
    keycnt: u16,
    #[id(11)]
    key_request: bool,
}

impl Irq {
    /// Controller at power-on with every key released.
    pub const COLD: Self = Self {
        visible: Registers::RESET,
        pending: Registers::RESET,
        // Nothing is in the publication pipeline, and `IE & IF` is zero, so
        // the wake gate and the CPU pin are inactive (note 2).
        publish: false,
        wake_due: None,
        pin_due: [None; 2],
        wake: false,
        pin: false,
        pin_since: 0,
        // One bit per pressed key, so KEYINPUT reads its reset value 03FF.
        keys: 0,
        // KEYCNT resets to zero (register map), which gates the request off.
        keycnt: 0,
        key_request: false,
    };

    #[must_use]
    pub fn reset(self) -> Self {
        Self {
            keys: self.keys,
            ..Self::COLD
        }
    }

    pub fn request(&mut self, bits: u16) {
        self.pending.flags |= bits;
        self.publish |= bits != 0;
    }

    /// Whether [`Self::step`] and the keypad compare have nothing to do.
    pub const fn settled(&self) -> bool {
        !self.publish
            && !self.key_request
            && self.wake_due.is_none()
            && self.pin_due[0].is_none()
            && self.pin_due[1].is_none()
    }

    pub fn step(&mut self, at: u64) {
        if let Some(pin) = self.pin_due[0].take() {
            if pin != self.pin {
                self.pin_since = at;
                self.pin = pin;
            }
        }
        self.pin_due[0] = self.pin_due[1].take();
        if let Some(wake) = self.wake_due.take() {
            self.wake = wake;
        }
        // A request at this edge is folded only after this step.
        if self.publish {
            self.publish = false;
            self.visible = self.pending;
            self.wake_due = Some(self.visible.enabled());
            self.pin_due[1] = Some(self.visible.ime && self.visible.enabled());
        }
    }

    pub fn read(&self, offset: u16) -> Option<u8> {
        let word = match offset & !1 {
            0x130 => self.keys ^ 0x03ff,
            0x132 => self.keycnt,
            0x200 => self.visible.ie,
            0x202 => self.visible.flags,
            0x208 => u16::from(self.visible.ime),
            _ => return None,
        };
        Some(word.to_le_bytes()[usize::from(offset & 1)])
    }

    pub fn set_keys(&mut self, bits: u16) {
        self.keys = bits;
        self.key_request |= self.keys_match();
    }

    pub fn queue_key_compare(&mut self) {
        let keys = self.take_key_compare();
        self.request(keys);
    }

    pub fn take_key_compare(&mut self) -> u16 {
        if core::mem::take(&mut self.key_request) {
            crate::power::KEYPAD
        } else {
            0
        }
    }

    pub const fn enabled(&self) -> u16 {
        self.visible.ie
    }

    pub fn key_control(&mut self, lane: u16, size: top_bus::Size, value: u32) {
        let next = crate::bus::merge_bytes(u32::from(self.keycnt), lane, size, value);
        self.keycnt = crate::bus::low_halfword(next) & 0xc3ff;
        if self.keys_match() {
            self.request(1 << 12);
        }
    }

    fn keys_match(&self) -> bool {
        let mask = self.keycnt & 0x03ff;
        let matches = if self.keycnt & 0x8000 != 0 {
            self.keys == mask
        } else {
            self.keys & mask != 0
        };
        self.keycnt & 0x4000 != 0 && matches
    }

    pub fn write_byte(&mut self, offset: u16, value: u8) {
        let shift = 8 * (offset & 1);
        let data = u16::from(value) << shift;
        match offset {
            0x200..=0x201 => {
                self.pending.ie = ((self.pending.ie & !(0xff << shift)) | data) & 0x3fff;
            }
            0x202..=0x203 => self.pending.flags &= !data,
            0x208 => self.pending.ime = value & 1 != 0,
            _ => return,
        }
        self.publish = true;
    }

    pub fn valid(&self, tick: u64) -> bool {
        self.pending.ie | self.pending.flags | self.visible.ie | self.visible.flags <= 0x3fff
            && self.keys <= 0x03ff
            && self.keycnt & !0xc3ff == 0
            && self.pin_since <= tick
    }
}

#[cfg(test)]
mod tests {
    use super::Irq;
    use top_bus::Size;

    #[test]
    fn independent_publication_wake_pin_and_w1c() {
        let mut irq = Irq::COLD;
        irq.write_byte(0x200, 8);
        irq.write_byte(0x208, 1);
        for at in 1..=10 {
            irq.step(at);
        }
        irq.request(8);
        irq.step(11);
        assert_eq!(
            (irq.read(0x202), irq.wake, irq.pin),
            (Some(8), false, false)
        );
        irq.step(12);
        assert_eq!((irq.wake, irq.pin), (true, false));
        irq.step(13);
        assert!(irq.pin);
        for at in 14..=20 {
            irq.step(at);
        }
        // Device request and CPU acknowledgment in that dispatch order.
        irq.request(8);
        irq.write_byte(0x202, 8);
        irq.step(21);
        assert_eq!((irq.read(0x202), irq.wake, irq.pin), (Some(0), true, true));
        irq.step(22);
        assert_eq!((irq.wake, irq.pin), (false, true));
        irq.step(23);
        assert!(!irq.pin);
    }

    #[test]
    fn keypad_and_requires_exact_match() {
        let mut irq = Irq::COLD;
        irq.set_keys(3);
        irq.key_control(0, Size::Word, 0xc001);
        irq.queue_key_compare();
        irq.step(1);
        assert_eq!(irq.read(0x203), Some(0));
        irq.set_keys(1);
        irq.queue_key_compare();
        irq.step(2);
        assert_eq!(irq.read(0x130), Some(0xfe));
        assert_eq!(irq.read(0x203), Some(0x10));
    }
}
