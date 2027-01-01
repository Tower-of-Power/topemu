// SPDX-License-Identifier: MPL-2.0
//! M3 synthetic fixtures. Hardware expectations are single-source as
//! identified in the population, protection and cabinet module headers.
//! The scripted device checks port traffic only. No title data or keys.

use crate::{
    cabinets::{
        Attachment, Cabinet, CabinetError, CardCommand, CardPosition, CardReply, Gear, Profile,
        TRACK_BYTES, Touch,
    },
    cart::{
        ADDR_AUTO_ADVANCE_BIT, CART_ID_CLK_BIT, CART_ID_CS_BIT, CART_ID_DATA_BIT,
        CART_ID_RETURN_BIT, CART_ID_RST_BIT, Cartridge, CartridgeDescriptor, DMA_ENDPOINT_BIT,
        G1_TICKS_PER_UNIT, G1Direction, G1DmaRequest, G1Error, M2_MAP_MODE_BIT,
        M2_STACK_SELECT_BIT, ProtectionDevice, ProtectionMaterial, REG_CART_ID_IN, REG_CART_ID_OUT,
        REG_DMA_ADDR_HI, REG_DMA_ADDR_LO, REG_PIO_ADDR_HI, REG_PIO_ADDR_LO, REG_PIO_DATA,
        population::{Board, Inventory, Layout, PopulationError, SerialPart, Socket},
    },
    io::{decode_jvs_frame, encode_jvs_frame},
    jvs::{JVS_DEFAULT_TIMEOUT_TICKS, JvsBusExchange, JvsSenseLevel},
    protection::{Beat, Device, Error, MaterialId, PopulatedCart, Progress, Request, Requirements},
};
use alloc::{boxed::Box, vec, vec::Vec};
use top_state::StateError;

const MIB: u32 = 1 << 20;
const VERIFIED: ProtectionMaterial = ProtectionMaterial::VerifiedLocal;
const ID: MaterialId = [0x24; 32];

fn chip(size: usize, value: u8) -> Box<[u8]> {
    vec![value; size * MIB as usize].into_boxed_slice()
}

fn board(layout: Layout) -> Board {
    let mut pcb = Board::new(layout, None).unwrap();
    pcb.fit(Socket::Program, chip(2, 0x52)).unwrap();
    pcb
}

#[test]
fn single_source_m2_banks_stack_and_program_strap() {
    for layout in [Layout::Flash7885A, Layout::Mask7919A, Layout::Wide8132B] {
        let mut pcb = board(layout);
        let width = if layout == Layout::Wide8132B { 16 } else { 8 };
        pcb.fit(Socket::Data(0), chip(width, 0x91)).unwrap();
        assert_eq!(pcb.byte(2 * MIB, M2_MAP_MODE_BIT), 0x52);
        assert_eq!(pcb.byte(4 * MIB, M2_MAP_MODE_BIT), 0xff);
        assert_eq!(pcb.byte(4 * MIB, 0), 0x91);
        assert_eq!(pcb.byte(8 * MIB, M2_MAP_MODE_BIT), 0x91);
        assert_eq!(
            pcb.byte(16 * MIB, M2_MAP_MODE_BIT),
            if width == 16 { 0x91 } else { 0xff }
        );
        assert_eq!(pcb.byte(24 * MIB, M2_MAP_MODE_BIT), 0xff);
        assert_eq!(pcb.byte(M2_STACK_SELECT_BIT, 0), 0xff);
        let mut slave = Board::new(Layout::Flash7885A, None).unwrap();
        slave.fit(Socket::Data(0), chip(4, 0x8e)).unwrap();
        pcb.stack(slave).unwrap();
        assert_eq!(pcb.byte(M2_STACK_SELECT_BIT + 4 * MIB, 0), 0x8e);
        assert_eq!(
            pcb.byte(M2_STACK_SELECT_BIT + 8 * MIB, M2_MAP_MODE_BIT),
            0x8e
        );
        assert_eq!(
            pcb.stack(board(Layout::Flash7885A)),
            Err(PopulationError::InvalidStack)
        );
    }
}

#[test]
fn single_source_scatter_before_alias_and_mixed_clone() {
    let mut paired = board(Layout::Paired7978B);
    let mut first = chip(8, 0x11);
    first[2] = 0x55;
    paired.fit(Socket::Data(0), first).unwrap();
    assert_eq!(paired.validate(), Err(PopulationError::MissingLane));
    paired.fit(Socket::Data(1), chip(8, 0x22)).unwrap();
    for start in [4 * MIB, 16 * MIB] {
        assert_eq!(
            (0..5)
                .map(|p| paired.byte(start + p, 0))
                .collect::<Vec<_>>(),
            [0x11, 0x11, 0x22, 0x22, 0x55]
        );
    }
    assert_eq!(paired.byte(16 * MIB - 1, 0), 0x22);
    let mut mixed = board(Layout::Mixed7978B);
    let mut second = chip(8, 0x20);
    second[2 * MIB as usize] = 0x37;
    mixed.fit(Socket::Data(1), second).unwrap();
    mixed.fit(Socket::Data(14), chip(4, 0x67)).unwrap();
    mixed.fit(Socket::Data(15), chip(4, 0x89)).unwrap();
    assert_eq!(mixed.byte(4 * MIB, 0), 0x37);
    assert_eq!(mixed.byte(120 * MIB, 0), 0x67);
    assert_eq!(mixed.byte(128 * MIB, 0), 0x67);
    assert_eq!(mixed.byte(128 * MIB + 2, 0), 0x89);
    let clone = board(Layout::Mask7919A);
    assert_ne!(mixed.profile(), clone.profile());
    assert_eq!(clone.byte(4 * MIB, M2_MAP_MODE_BIT), 0xff);
    assert_eq!(
        PopulatedCart::mount(
            clone,
            requirements(ProtectionDevice::M1Actel),
            Script::new(ProtectionDevice::M1Actel)
        )
        .err(),
        Some(Error::Bus(G1Error::MismatchedProtectionDevice))
    );
}

#[test]
fn single_source_nfs_program_has_priority_over_flash() {
    let mut pcb = Board::new(Layout::Nfs8346C, None).unwrap();
    assert_eq!(pcb.validate(), Err(PopulationError::MissingProgram));
    pcb.fit(Socket::Data(0), chip(64, 0xd4)).unwrap();
    assert_eq!(pcb.byte(0, 0), 0xd4);
    pcb.fit(Socket::Program, chip(4, 0xa1)).unwrap();
    assert_eq!(pcb.byte(4 * MIB - 1, 0), 0xa1);
    assert_eq!(pcb.byte(4 * MIB, 0), 0xd4);
    assert_eq!(pcb.byte(64 * MIB, 0), 0xff);
    assert_eq!(
        pcb.fit(Socket::Data(8), chip(1, 0)),
        Err(PopulationError::WrongSocket)
    );
    assert_eq!(
        pcb.fit(Socket::Data(1), chip(4, 0)),
        Err(PopulationError::WrongSize)
    );
    assert_eq!(
        pcb.fit(Socket::Program, chip(2, 0)),
        Err(PopulationError::Occupied)
    );
}

#[test]
fn inventory_is_never_an_executable_layout() {
    for item in [
        Inventory::Nrs7930B,
        Inventory::NamcoMaskB,
        Inventory::NamcoMaskC,
        Inventory::UnverifiedM3,
        Inventory::Unverified7885B,
        Inventory::ReadoutOnly,
    ] {
        assert_eq!(
            Board::new(Layout::InventoryOnly(item), None).err(),
            Some(PopulationError::InventoryOnly(item))
        );
    }
    assert_eq!(
        Board::new(Layout::Paired7978B, Some(SerialPart::X76F100)).err(),
        Some(PopulationError::WrongSerial)
    );
}

fn requirements(part: ProtectionDevice) -> Requirements {
    let descriptor = match part {
        ProtectionDevice::M1Actel => CartridgeDescriptor::m1(part, VERIFIED),
        ProtectionDevice::Pic16c621a => CartridgeDescriptor::m4(part, VERIFIED),
        ProtectionDevice::None => {
            CartridgeDescriptor::m2(part, part, ProtectionMaterial::NotRequired)
        }
        _ => CartridgeDescriptor::m2(part, part, VERIFIED),
    };
    Requirements {
        descriptor,
        material_id: (part != ProtectionDevice::None).then_some(ID),
        serial: None,
    }
}

#[derive(Clone)]
struct Script {
    part: ProtectionDevice,
    material: Option<MaterialId>,
    expected: Vec<Request>,
    inputs: Vec<(u16, Beat)>,
    starts: usize,
    beats: usize,
}

impl Script {
    fn new(part: ProtectionDevice) -> Self {
        Self {
            part,
            material: Some(ID),
            expected: Vec::new(),
            inputs: Vec::new(),
            starts: 0,
            beats: 0,
        }
    }
}

impl Device for Script {
    fn part(&self) -> ProtectionDevice {
        self.part
    }
    fn verified_material(&self) -> Option<MaterialId> {
        self.material
    }
    fn valid(&self) -> bool {
        self.starts <= self.expected.len() && self.beats <= self.inputs.len()
    }
    fn reset(&mut self) {
        self.starts = 0;
        self.beats = 0;
    }
    fn begin(&mut self, request: Request) -> bool {
        assert_eq!(self.expected.get(self.starts), Some(&request));
        self.starts += 1;
        true
    }
    fn clock(&mut self, input: u16) -> Beat {
        let (word, beat) = self.inputs[self.beats];
        assert_eq!(input, word);
        self.beats += 1;
        beat
    }
}

#[test]
fn all_channels_refuse_absent_and_mismatched_material_and_models() {
    for (layout, part) in [
        (Layout::Paired7978B, ProtectionDevice::M1Actel),
        (Layout::Mask7919A, ProtectionDevice::Sega315_5881),
        (Layout::Nfs8346C, ProtectionDevice::Pic16c621a),
    ] {
        let mut recipe = requirements(part);
        assert_eq!(
            PopulatedCart::mount(board(layout), recipe, ()).err(),
            Some(Error::MissingDevice)
        );
        let check = |req, model| PopulatedCart::mount(board(layout), req, model).err();
        assert_eq!(
            check(recipe, Script::new(ProtectionDevice::Pic16c622a)),
            Some(Error::Bus(G1Error::MismatchedProtectionDevice))
        );
        let mut model = Script::new(part);
        model.material = None;
        assert_eq!(
            check(recipe, model.clone()),
            Some(Error::Bus(G1Error::MissingProtectionMaterial))
        );
        model.material = Some([0x42; 32]);
        assert_eq!(check(recipe, model), Some(Error::WrongMaterial));
        recipe.descriptor.material = ProtectionMaterial::ReadoutOnly;
        assert_eq!(
            check(recipe, Script::new(part)),
            Some(Error::Bus(G1Error::UnsupportedReadoutOnly))
        );
    }
}

#[test]
fn serial_select_rising_edges_pin_reset_and_checkpoint_identity() {
    let mut recipe = requirements(ProtectionDevice::None);
    let mut empty = PopulatedCart::mount(board(Layout::Mask7919A), recipe, ()).unwrap();
    let pins = CART_ID_CS_BIT | CART_ID_CLK_BIT | CART_ID_DATA_BIT;
    empty.write_reg(REG_CART_ID_OUT, pins).unwrap();
    empty.drive_serial_return(false);
    assert_eq!(empty.serial().clocks, 0);
    assert_eq!(empty.read_reg(REG_CART_ID_IN), Ok(CART_ID_RETURN_BIT));
    recipe.serial = Some(SerialPart::X76F100);
    assert_eq!(
        PopulatedCart::mount(board(Layout::Mask7919A), recipe, ()).err(),
        Some(Error::Population(PopulationError::WrongSerial))
    );
    let mut pcb = Board::new(Layout::Mask7919A, recipe.serial).unwrap();
    pcb.fit(Socket::Program, chip(2, 1)).unwrap();
    let mut cart = PopulatedCart::mount(pcb, recipe, ()).unwrap();
    cart.write_reg(REG_CART_ID_OUT, pins).unwrap();
    cart.write_reg(REG_CART_ID_OUT, pins).unwrap();
    cart.drive_serial_return(false);
    let cut = cart.save_state();
    assert_eq!(cart.serial().clocks, 1);
    assert_eq!(cart.serial().shift, 1);
    cart.write_reg(REG_CART_ID_OUT, CART_ID_RST_BIT).unwrap();
    assert_eq!(cart.serial().clocks, 0);
    cart.load_state(&cut).unwrap();
    assert_eq!(cart.read_reg(REG_CART_ID_IN), Ok(0));
    assert_eq!(empty.load_state(&cut), Err(StateError::InvalidScalar));
    cart.reset();
    assert_eq!(cart.serial().clocks, 0);
    assert_eq!(cart.read_reg(REG_CART_ID_IN), Ok(CART_ID_RETURN_BIT));
}

fn address<D: Device>(cart: &mut PopulatedCart<D>, dma: bool, addr: u32) {
    let (hi, lo) = if dma {
        (REG_DMA_ADDR_HI, REG_DMA_ADDR_LO)
    } else {
        (REG_PIO_ADDR_HI, REG_PIO_ADDR_LO)
    };
    let [a, b, c, d] = addr.to_be_bytes();
    cart.write_reg(hi, u16::from_be_bytes([a, b])).unwrap();
    cart.write_reg(lo, u16::from_be_bytes([c, d])).unwrap();
}

fn dma(length: u32) -> G1DmaRequest {
    G1DmaRequest {
        dest: 0x0c00_0000,
        length,
        direction: G1Direction::FromCart,
        allowed_range: None,
    }
}

#[test]
fn m1_consumption_precedes_visibility_and_reset_cancels_staged_words() {
    let mut model = Script::new(ProtectionDevice::M1Actel);
    model.expected.push(Request::M1Dma(0));
    model.inputs = vec![
        (0x5252, Beat::Consumed),
        (0x5252, Beat::Exchanged(0x5678)),
        (0x5252, Beat::Produced(0x9abc)),
    ];
    let mut cart =
        PopulatedCart::mount(board(Layout::Paired7978B), requirements(model.part), model).unwrap();
    assert_eq!(cart.read_reg(REG_PIO_DATA), Ok(0x5252));
    address(&mut cart, true, 0x8000_0000);
    cart.start_dma(0, dma(3)).unwrap();
    assert_eq!(cart.pump_dma(), Ok(false));
    assert_eq!(cart.progress().staged_bytes, 0);
    assert_eq!(cart.pump_dma(), Ok(false));
    assert_eq!(
        cart.progress(),
        Progress {
            consumed_words: 2,
            staged_bytes: 2,
            delivered_bytes: 0
        }
    );
    let cut = cart.save_state();
    let mut out = [0xcc; 3];
    assert_eq!(
        cart.commit_dma_unit(G1_TICKS_PER_UNIT, &mut out),
        Err(Error::Pending)
    );
    cart.reset();
    assert!(cart.state().aborted_on_reset());
    assert_eq!(cart.progress(), Progress::default());
    cart.load_state(&cut).unwrap();
    assert_eq!(cart.pump_dma(), Ok(true));
    assert_eq!(
        cart.commit_dma_unit(0, &mut out),
        Err(Error::Bus(G1Error::NotReady))
    );
    assert_eq!(
        cart.commit_dma_unit(G1_TICKS_PER_UNIT, &mut out[..2]),
        Err(Error::Bus(G1Error::BufferTooSmall))
    );
    assert_eq!(out, [0xcc; 3]);
    assert!(
        cart.commit_dma_unit(G1_TICKS_PER_UNIT, &mut out)
            .unwrap()
            .completed
    );
    assert_eq!(out, [0x78, 0x56, 0xbc]);
    assert_eq!(cart.progress().delivered_bytes, 3);
    address(&mut cart, true, 0xa000_0000);
    cart.start_dma(0, dma(2)).unwrap();
    assert_eq!(cart.pump_dma(), Ok(true));
    cart.commit_dma_unit(G1_TICKS_PER_UNIT, &mut out).unwrap();
    assert_eq!(&out[..2], &[0x52; 2]);
}

#[test]
fn early_end_and_fault_are_sticky_without_publishing_a_partial_unit() {
    for (beat, error) in [
        (Beat::End, Error::EndOfStream),
        (Beat::Fault, Error::DeviceFault),
    ] {
        let mut model = Script::new(ProtectionDevice::M1Actel);
        model.expected.push(Request::M1Dma(0));
        model.inputs = vec![(0x5252, Beat::Exchanged(0x1111)), (0x5252, beat)];
        let mut cart =
            PopulatedCart::mount(board(Layout::Paired7978B), requirements(model.part), model)
                .unwrap();
        address(&mut cart, true, 0x8000_0000);
        cart.start_dma(0, dma(4)).unwrap();
        assert_eq!(cart.pump_dma(), Ok(false));
        assert_eq!(cart.pump_dma(), Err(error));
        let cut = cart.save_state();
        cart.cancel_dma();
        cart.load_state(&cut).unwrap();
        let mut out = [0; 4];
        assert_eq!(cart.pump_dma(), Err(error));
        assert_eq!(
            cart.commit_dma_unit(G1_TICKS_PER_UNIT, &mut out),
            Err(error)
        );
        assert_eq!(out, [0; 4]);
        assert!(!cart.state().dma_irq_pending());
    }
}

#[test]
fn single_source_m2_live_registers_and_work_ram_resume_between_beats() {
    let mut model = Script::new(ProtectionDevice::Sega315_5881);
    model.expected.push(Request::M2Stream {
        source: 0x0100_0001,
        control: 0x4210,
    });
    model.inputs = vec![(0x3412, Beat::Consumed), (0x7856, Beat::Exchanged(0xabcd))];
    let mut cart =
        PopulatedCart::mount(board(Layout::Wide8132B), requirements(model.part), model).unwrap();
    address(&mut cart, false, 0xc002_0002);
    for value in [0x1234, 0x5678] {
        cart.write_reg(REG_PIO_DATA, value).unwrap();
    }
    assert_eq!(&cart.work_ram()[2..6], &[0x34, 0x12, 0x78, 0x56]);
    address(&mut cart, false, 0xc001_fff8);
    for value in [1, 0x0100, 0x4210] {
        cart.write_reg(REG_PIO_DATA, value).unwrap();
    }
    assert_eq!(cart.read_reg(REG_PIO_DATA), Err(Error::Pending));
    assert_eq!(cart.state().pio_addr, 0xc001_fffe);
    let cut = cart.save_state();
    cart.reset();
    assert_eq!(&cart.work_ram()[2..6], &[0; 4]);
    cart.load_state(&cut).unwrap();
    assert_eq!(cart.read_reg(REG_PIO_DATA), Ok(0xabcd));
    assert_eq!(cart.state().pio_word_count, 1);
    assert_eq!(cart.read_reg(REG_PIO_DATA), Err(Error::InvalidPort));
    address(&mut cart, false, 0x4002_ffff);
    assert_eq!(cart.write_reg(REG_PIO_DATA, 1), Err(Error::InvalidPort));
}

#[test]
fn single_source_m4_channel_restages_after_sixteen_words_and_reset() {
    for is_dma in [false, true] {
        let mut model = Script::new(ProtectionDevice::Pic16c621a);
        model.expected = if is_dma {
            vec![Request::M4Dma(6), Request::M4Dma(38)]
        } else {
            vec![Request::M4Pio(6), Request::M4Pio(38)]
        };
        model.inputs = (0..17)
            .map(|i| (0x5252, Beat::Exchanged(0x4300 + i)))
            .collect();
        let mut cart =
            PopulatedCart::mount(board(Layout::Nfs8346C), requirements(model.part), model).unwrap();
        assert_eq!(cart.read_reg(REG_PIO_ADDR_HI), Ok(0x2000));
        address(&mut cart, false, 0xc000_0006);
        if is_dma {
            address(&mut cart, true, 0x8000_0006);
            cart.start_dma(0, dma(34)).unwrap();
            for _ in 0..15 {
                assert_eq!(cart.pump_dma(), Ok(false));
            }
        } else {
            for i in 0..15 {
                assert_eq!(cart.read_reg(REG_PIO_DATA), Ok(0x4300 + i));
            }
        }
        let cut = cart.save_state();
        cart.reset();
        assert_eq!(cart.read_reg(REG_PIO_DATA), Ok(0x5252));
        cart.load_state(&cut).unwrap();
        if is_dma {
            let mut out = [0; 32];
            assert_eq!(cart.pump_dma(), Ok(true));
            let commit = cart.commit_dma_unit(G1_TICKS_PER_UNIT, &mut out).unwrap();
            assert!(!commit.completed);
            assert_eq!(&out[30..], &[15, 0x43]);
            assert_eq!(cart.pump_dma(), Ok(true));
            assert!(
                cart.commit_dma_unit(2 * G1_TICKS_PER_UNIT, &mut out)
                    .unwrap()
                    .dma_irq_raised
            );
            assert_eq!(&out[..2], &[16, 0x43]);
        } else {
            assert_eq!(cart.read_reg(REG_PIO_DATA), Ok(0x430f));
            assert_eq!(cart.read_reg(REG_PIO_DATA), Ok(0x4310));
        }
    }
}

fn panel(profile: Profile) -> Cabinet {
    Cabinet::new(profile, profile.required()).unwrap()
}

fn jvs(cab: &mut Cabinet, node: u8, payload: &[u8]) -> Vec<u8> {
    let wire = encode_jvs_frame(node, payload).unwrap();
    cab.receive(&wire).unwrap();
    let exchange = cab.finish_frame(0, JVS_DEFAULT_TIMEOUT_TICKS);
    let JvsBusExchange::Reply { reply_wire, .. } = exchange else {
        panic!("missing reply: {exchange:?}")
    };
    let packet = decode_jvs_frame(&reply_wire).unwrap();
    assert_eq!(packet.node, 0);
    packet.payload
}

fn assign(cab: &mut Cabinet) {
    assert_eq!(jvs(cab, 0xff, &[0xf1, 1]), [1, 1]);
}

#[test]
fn every_profile_requires_all_declared_parts_and_validates_restore_identity() {
    for profile in [
        Profile::Type2,
        Profile::Rotary,
        Profile::Driving,
        Profile::Gun,
        Profile::Mahjong,
        Profile::Touch,
        Profile::Card,
        Profile::Keyboard,
        Profile::Outputs,
        Profile::Hopper,
        Profile::DualHopper,
    ] {
        for idx in 0..profile.required().len() {
            let mut list = profile.required().to_vec();
            let missing = list.remove(idx);
            assert_eq!(
                Cabinet::new(profile, &list).err(),
                Some(CabinetError::Missing(missing))
            );
            list.push(list[0]);
            assert_eq!(
                Cabinet::new(profile, &list).err(),
                Some(CabinetError::Unexpected(list[0]))
            );
        }
        let mut cab = panel(profile);
        assign(&mut cab);
        let other = if profile == Profile::Gun {
            Profile::Type2
        } else {
            Profile::Gun
        };
        let before = cab.sense();
        assert_eq!(
            cab.load_state(&panel(other).save_state()),
            Err(StateError::InvalidScalar)
        );
        assert_eq!(cab.sense(), before);
        let wire = encode_jvs_frame(1, &[0x32, 1, 0xe0]).unwrap();
        let split = wire.iter().position(|&b| b == 0xd0).unwrap() + 1;
        cab.receive(&wire[..split]).unwrap();
        let open = cab.save_state();
        cab.reset();
        assert_eq!(cab.sense(), JvsSenseLevel::Unaddressed2V5);
        cab.receive(&wire[split..]).unwrap();
        assert!(matches!(
            cab.finish_frame(0, JVS_DEFAULT_TIMEOUT_TICKS),
            JvsBusExchange::FrameError(_)
        ));
        cab.load_state(&open).unwrap();
        cab.receive(&wire[split..]).unwrap();
        assert!(matches!(
            cab.finish_frame(0, JVS_DEFAULT_TIMEOUT_TICKS),
            JvsBusExchange::Reply { .. }
        ));
    }
    assert_eq!(
        Cabinet::new(Profile::Gun, &[Attachment::Type1, Attachment::GunSense]).err(),
        Some(CabinetError::Unexpected(Attachment::Type1))
    );
}

#[test]
fn single_source_type2_combined_reports_and_rotary_wrap() {
    let mut cab = panel(Profile::Type2);
    assign(&mut cab);
    assert_eq!(
        jvs(&mut cab, 1, &[0x14]),
        [
            1, 1, 1, 2, 12, 0, 2, 2, 0, 0, 3, 8, 10, 0, 4, 2, 0, 0, 0x12, 22, 0, 0, 0
        ]
    );
    assert_eq!(
        cab.inputs([0x1000, 0], 0, [0; 8]),
        Err(CabinetError::InvalidInput)
    );
    cab.inputs([1, 0x800], 0, [0xffff; 8]).unwrap();
    cab.rotate(0, -1).unwrap();
    cab.rotate(1, 2).unwrap();
    assert_eq!(
        jvs(&mut cab, 1, &[0x20, 2, 2, 0x22, 1, 0x23, 2]),
        [1, 1, 0, 0x80, 0, 0, 0x10, 1, 255, 255, 1, 255, 255, 0, 2]
    );
    cab.rotate(0, 1).unwrap();
    assert_eq!(jvs(&mut cab, 1, &[0x23, 1]), [1, 1, 0, 0]);
    let cut = cab.save_state();
    let reset = encode_jvs_frame(0xff, &[0xf0, 0xd9]).unwrap();
    cab.receive(&reset).unwrap();
    assert!(matches!(
        cab.finish_frame(1, JVS_DEFAULT_TIMEOUT_TICKS),
        JvsBusExchange::NoResponse { .. }
    ));
    assign(&mut cab);
    assert_eq!(jvs(&mut cab, 1, &[0x23, 2]), [1, 1, 0, 0, 0, 0]);
    cab.load_state(&cut).unwrap();
    assert_eq!(jvs(&mut cab, 1, &[0x23, 2]), [1, 1, 0, 0, 0, 2]);
}

#[test]
fn rotary_node_is_independent_and_reset_clears_motion() {
    let mut cab = panel(Profile::Rotary);
    assign(&mut cab);
    assert_eq!(cab.sense(), JvsSenseLevel::Unaddressed2V5);
    assert_eq!(jvs(&mut cab, 0xff, &[0xf1, 2]), [1, 1]);
    cab.rotate(1, -2).unwrap();
    assert_eq!(jvs(&mut cab, 2, &[0x23, 2]), [1, 2]);
    assert_eq!(jvs(&mut cab, 1, &[0x23, 2]), [1, 1, 0, 0, 255, 254]);
    cab.reset();
    assign(&mut cab);
    assert_eq!(jvs(&mut cab, 1, &[0x23, 2]), [1, 1, 0, 0, 0, 0]);
}

#[test]
fn drive_axes_gear_and_separate_force_reply() {
    let mut cab = panel(Profile::Driving);
    assign(&mut cab);
    cab.drive(0, 65535, 0, Gear::High).unwrap();
    assert_eq!(
        jvs(&mut cab, 1, &[0x22, 3, 0x20, 1, 1]),
        [1, 1, 0, 0, 255, 255, 0, 0, 1, 0, 1]
    );
    cab.drive(65535, 0, 65535, Gear::Low).unwrap();
    assert_eq!(
        jvs(&mut cab, 1, &[0x22, 3, 0x20, 1, 1]),
        [1, 1, 255, 255, 0, 0, 255, 255, 1, 0, 2]
    );
    cab.force_feedback().unwrap().send(-20).unwrap();
    let cut = cab.save_state();
    cab.reset();
    assert_eq!(
        cab.force_feedback().unwrap().sample(5),
        Err(CabinetError::Idle)
    );
    cab.load_state(&cut).unwrap();
    assert_eq!(cab.force_feedback().unwrap().sample(-1), Ok((-20, 65535)));
}

#[test]
fn single_source_gun_aim_trigger_reload_and_invalid_channel() {
    let mut cab = panel(Profile::Gun);
    assign(&mut cab);
    cab.aim(0, Some((0x12e0, 0x34d0)), true, false).unwrap();
    let query = [0x25, 1, 0x20, 1, 1];
    let on = [1, 1, 0x12, 0xe0, 0x34, 0xd0, 1, 0, 2];
    assert_eq!(jvs(&mut cab, 1, &query), on);
    let cut = cab.save_state();
    cab.aim(0, None, false, false).unwrap();
    assert_eq!(jvs(&mut cab, 1, &query), [1, 1, 0, 0, 0, 0, 1, 0, 0]);
    cab.aim(0, Some((50, 20)), true, true).unwrap();
    assert_eq!(jvs(&mut cab, 1, &query), [1, 1, 0, 0, 0, 0, 1, 0, 3]);
    assert_eq!(jvs(&mut cab, 1, &[0x25, 0]), [1, 2]);
    cab.reset();
    assign(&mut cab);
    assert_eq!(jvs(&mut cab, 1, &query), [1, 1, 0, 0, 0, 0, 1, 0, 0]);
    cab.load_state(&cut).unwrap();
    assert_eq!(jvs(&mut cab, 1, &query), on);
}

#[test]
fn single_source_mahjong_selects_in_command_order() {
    let mut cab = panel(Profile::Mahjong);
    assign(&mut cab);
    cab.matrix([1, 0, 0, 0, 8]).unwrap();
    let scan = [0x20, 1, 1];
    assert_eq!(jvs(&mut cab, 1, &scan), [1, 1, 0, 0]);
    assert_eq!(
        jvs(
            &mut cab,
            1,
            &[0x32, 1, 0x10, 0x20, 1, 1, 0x32, 1, 1, 0x20, 1, 1]
        ),
        [1, 1, 1, 0, 0x80, 1, 1, 0, 8]
    );
    let cut = cab.save_state();
    cab.reset();
    assign(&mut cab);
    assert_eq!(jvs(&mut cab, 1, &scan), [1, 1, 0, 0]);
    cab.load_state(&cut).unwrap();
    assert_eq!(jvs(&mut cab, 1, &scan), [1, 1, 0, 8]);
}

#[test]
fn single_source_touch_checksum_both_axes_and_partial_packet_restore() {
    let mut cab = panel(Profile::Touch);
    let points = [
        Touch {
            x: 1023,
            y: 1023,
            down: true,
            charge: false,
        },
        Touch::default(),
    ];
    let port = cab.touch().unwrap();
    port.write(0x39).unwrap();
    assert_eq!(port.sample(points), Err(CabinetError::Busy));
    assert_eq!(
        core::iter::from_fn(|| port.read()).collect::<Vec<_>>(),
        [0xaa, 0x39, 0, 0x1d]
    );
    port.sample(points).unwrap();
    assert_eq!(port.read(), Some(0xaa));
    let cut = cab.save_state();
    cab.reset();
    assert_eq!(cab.touch().unwrap().read(), None);
    cab.load_state(&cut).unwrap();
    let port = cab.touch().unwrap();
    let rest = core::iter::from_fn(|| port.read()).collect::<Vec<_>>();
    assert_eq!(rest[..7], [0x10, 0x7f, 255, 255, 0, 0, 0]);
    assert_eq!(rest.into_iter().fold(0xaa, u8::wrapping_add), 0);
    port.sample(points).unwrap();
    assert_eq!(core::iter::from_fn(|| port.read()).nth(2), Some(0x3f));
}

#[test]
fn single_source_card_ack_capture_pending_write_abort_and_eject() {
    let mut cab = panel(Profile::Card);
    let reader = cab.card().unwrap();
    reader.insert([[1; TRACK_BYTES]; 3]).unwrap();
    assert_eq!(reader.position(), CardPosition::Shutter);
    assert_eq!(
        reader.command(CardCommand::Read(0)),
        Err(CabinetError::InvalidInput)
    );
    assert_eq!(reader.command(CardCommand::Capture), Ok(6));
    assert_eq!(reader.enquire(), Err(CabinetError::Busy));
    reader.complete().unwrap();
    assert_eq!(
        reader.enquire(),
        Ok(CardReply::Position(CardPosition::Captured))
    );
    let data = [4; TRACK_BYTES];
    assert_eq!(reader.command(CardCommand::Write(1, data)), Ok(6));
    let cut = cab.save_state();
    cab.reset();
    let reader = cab.card().unwrap();
    assert_eq!(reader.complete(), Err(CabinetError::Idle));
    reader.command(CardCommand::Read(1)).unwrap();
    reader.complete().unwrap();
    assert_eq!(reader.enquire(), Ok(CardReply::Track([1; TRACK_BYTES])));
    cab.load_state(&cut).unwrap();
    let reader = cab.card().unwrap();
    reader.complete().unwrap();
    reader.enquire().unwrap();
    reader.command(CardCommand::Read(1)).unwrap();
    reader.complete().unwrap();
    assert_eq!(reader.enquire(), Ok(CardReply::Track(data)));
    reader.command(CardCommand::Eject).unwrap();
    cab.reset();
    let reader = cab.card().unwrap();
    assert_eq!(reader.position(), CardPosition::Captured);
    reader.command(CardCommand::Eject).unwrap();
    reader.complete().unwrap();
    assert_eq!(
        reader.enquire(),
        Ok(CardReply::Position(CardPosition::Ejected))
    );
    assert_eq!(
        reader.remove().unwrap(),
        [[1; TRACK_BYTES], data, [1; TRACK_BYTES]]
    );
    assert_eq!(reader.position(), CardPosition::Empty);
}

#[test]
fn keyboard_pending_report_reset_and_resume() {
    let mut cab = panel(Profile::Keyboard);
    cab.keyboard().unwrap().latch(1, 2, [3; 6]).unwrap();
    let cut = cab.save_state();
    cab.reset();
    assert_eq!(cab.keyboard().unwrap().read(), None);
    cab.load_state(&cut).unwrap();
    assert_eq!(
        cab.keyboard().unwrap().read(),
        Some([1, 2, 3, 3, 3, 3, 3, 3])
    );
    assert_eq!(cab.keyboard().unwrap().read(), None);
    assert!(cab.card().is_none());
}

#[test]
fn output_board_masks_unused_lines_and_rejects_bad_packets() {
    let mut cab = panel(Profile::Outputs);
    assign(&mut cab);
    assert_eq!(jvs(&mut cab, 1, &[0x32, 3, 0xe0, 0xd0, 255]), [1, 1]);
    assert_eq!(cab.outputs(), [0xe0, 0xd0, 0xfc]);
    assert_eq!(jvs(&mut cab, 1, &[0x38, 22, 0]), [1, 1]);
    assert_eq!(jvs(&mut cab, 1, &[0x38, 23, 1]), [1, 2]);
    assert_eq!(jvs(&mut cab, 1, &[0x32, 3, 0]), [1, 2]);
    let cut = cab.save_state();
    cab.reset();
    assert_eq!(cab.outputs(), [0; 3]);
    cab.load_state(&cut).unwrap();
    assert_eq!(cab.outputs(), [0xe0, 0xd0, 0xf8]);
}

#[test]
fn payout_pulses_do_not_repeat_on_restore_or_destroy_stock_on_reset() {
    for profile in [Profile::Hopper, Profile::DualHopper] {
        let mut cab = panel(profile);
        assign(&mut cab);
        let dual = profile == Profile::DualHopper;
        if !dual {
            assert_eq!(
                cab.hopper().unwrap().load([0, 1]),
                Err(CabinetError::InvalidInput)
            );
        }
        cab.hopper().unwrap().load([2, u16::from(dual)]).unwrap();
        assert_eq!(jvs(&mut cab, 1, &[0x32, 1, 0xc0]), [1, 1]);
        assert_eq!(cab.payout(), Ok([true, dual]));
        let cut = cab.save_state();
        cab.reset();
        assert_eq!(cab.payout(), Ok([false; 2]));
        assert_eq!(cab.hopper().unwrap().stock(), [1, 0]);
        cab.load_state(&cut).unwrap();
        assert_eq!(cab.payout(), Ok([false; 2]));
        assert_eq!(cab.payout(), Ok([true, false]));
        assert_eq!(cab.hopper().unwrap().stock(), [0, 0]);
    }
}

#[test]
fn single_source_m2_pio_strap_controls_dma_selection_and_protection() {
    let mut primary = board(Layout::Mask7919A);
    let mut upper = Board::new(Layout::Flash7885A, None).unwrap();
    upper.fit(Socket::Data(0), chip(4, 0x82)).unwrap();
    primary.stack(upper).unwrap();
    let mut cart = PopulatedCart::mount(primary, requirements(ProtectionDevice::None), ()).unwrap();
    address(&mut cart, false, 0x1040_0000);
    assert_eq!(cart.read_reg(REG_PIO_DATA), Ok(0x8282));
    address(&mut cart, true, 0x9040_0000);
    cart.start_dma(0, dma(2)).unwrap();
    assert_eq!(cart.pump_dma(), Ok(true));
    let mut out = [0; 2];
    cart.commit_dma_unit(G1_TICKS_PER_UNIT, &mut out).unwrap();
    assert_eq!(out, [0x82; 2]);
    address(&mut cart, false, 0x3040_0000);
    assert_eq!(cart.read_reg(REG_PIO_DATA), Ok(0xffff));
    address(&mut cart, true, 0x9040_0000);
    cart.start_dma(0, dma(2)).unwrap();
    assert_eq!(cart.pump_dma(), Ok(true));
    cart.commit_dma_unit(G1_TICKS_PER_UNIT, &mut out).unwrap();
    assert_eq!(out, [0xff; 2]);

    let mut blocked = dma(2);
    blocked.allowed_range = Some((0, 2));
    cart.start_dma(0, blocked).unwrap();
    assert_eq!(
        cart.pump_dma(),
        Err(Error::Bus(G1Error::ProtectionViolation))
    );
    assert_eq!(
        cart.commit_dma_unit(G1_TICKS_PER_UNIT, &mut out),
        Err(Error::Bus(G1Error::ProtectionViolation))
    );
    assert_eq!(cart.progress(), Progress::default());
    assert!(!cart.state().dma_busy);
    assert_eq!(out, [0xff; 2]);
}

/// A `171-7919A` whose ROMs hold the number of their socket, with the end of
/// each one marked.
fn mask_board(program_mib: usize) -> Cartridge {
    let mut pcb = Board::new(Layout::Mask7919A, Some(SerialPart::X76F100)).unwrap();
    let mut program = chip(program_mib, 0x40);
    program[0] = 0x4e;
    pcb.fit(Socket::Program, program).unwrap();
    for (socket, value) in [(0, 0x01), (1, 0x02), (20, 0x21)] {
        let mut rom = chip(8, value);
        rom[4 * MIB as usize] = value | 0x80;
        pcb.fit(Socket::Data(socket), rom).unwrap();
    }
    Cartridge::populated(pcb, None).unwrap()
}

fn latch(cart: &mut Cartridge, dma: bool, value: u32) {
    let [lo, mid, high, top] = value.to_le_bytes();
    let (hi_port, lo_port) = if dma {
        (REG_DMA_ADDR_HI, REG_DMA_ADDR_LO)
    } else {
        (REG_PIO_ADDR_HI, REG_PIO_ADDR_LO)
    };
    assert!(cart.write_reg(hi_port, u16::from_le_bytes([high, top])));
    assert!(cart.write_reg(lo_port, u16::from_le_bytes([lo, mid])));
}

fn pio_word(cart: &mut Cartridge, address: u32) -> u16 {
    latch(cart, false, address);
    cart.read_reg(REG_PIO_DATA).unwrap().unwrap()
}

fn dma_bytes(cart: &mut Cartridge, address: u32) -> [u8; 4] {
    latch(cart, true, address);
    let mut out = [0; 4];
    cart.peek_dma_bytes(0, &mut out);
    out
}

#[test]
fn single_source_populated_m2_cartridge_decodes_both_bank_sizes() {
    const LINEAR: u32 = M2_MAP_MODE_BIT;
    let mut cart = mask_board(2);
    assert_eq!(
        cart.check_dma_access(),
        Ok(()),
        "a board without a protection device is open"
    );
    // Offset, word with 8 MiB banks, word with 4 MiB banks.
    for (offset, linear, small) in [
        (0, 0x404e_u16, 0x404e_u16),
        // The 2 MiB program repeats inside its 4 MiB select.
        (2 * MIB, 0x404e, 0x404e),
        (4 * MIB, 0xffff, 0x0101),
        (8 * MIB, 0x0101, 0x0202),
        (12 * MIB, 0x0181, 0xffff),
        (16 * MIB, 0x0202, 0xffff),
        // The last socket of the board, in each mode.
        (84 * MIB, 0xffff, 0x2121),
        (168 * MIB, 0x2121, 0xffff),
        // Bit 27 repeats the small banks.
        (132 * MIB, 0xffff, 0x0101),
        // No second board is fitted.
        (M2_STACK_SELECT_BIT, 0xffff, 0xffff),
    ] {
        assert_eq!(pio_word(&mut cart, LINEAR | offset), linear, "{offset:x}");
        // The PIO latch selects the bank size for DMA too.
        let bytes = dma_bytes(&mut cart, ADDR_AUTO_ADVANCE_BIT | offset);
        assert_eq!(bytes[..2], linear.to_le_bytes(), "{offset:x}");
        assert_eq!(pio_word(&mut cart, offset), small, "{offset:x}");
        let bytes = dma_bytes(&mut cart, ADDR_AUTO_ADVANCE_BIT | LINEAR | offset);
        assert_eq!(bytes[..2], small.to_le_bytes(), "{offset:x}");
    }
}

#[test]
fn single_source_populated_m2_latches_advance_apart() {
    let mut cart = mask_board(4);
    // DMA with a fixed address repeats one word.
    assert_eq!(dma_bytes(&mut cart, 0), [0x4e, 0x40, 0x4e, 0x40]);
    assert_eq!(
        dma_bytes(&mut cart, ADDR_AUTO_ADVANCE_BIT),
        [0x4e, 0x40, 0x40, 0x40]
    );
    let start = ADDR_AUTO_ADVANCE_BIT | M2_MAP_MODE_BIT;
    latch(&mut cart, false, start);
    // The ROM ignores the write, and the latch moves on as after a read.
    assert!(cart.write_reg(REG_PIO_DATA, 0x1234));
    assert_eq!(cart.state().pio_addr, start + 2);
    assert_eq!(cart.read_reg(REG_PIO_DATA), Ok(Some(0x4040)));
    assert_eq!(cart.state().pio_addr, start + 4);
    assert_eq!(cart.state().dma_addr, ADDR_AUTO_ADVANCE_BIT);
    // With a fixed address neither access moves it.
    latch(&mut cart, false, M2_MAP_MODE_BIT);
    assert!(cart.write_reg(REG_PIO_DATA, 0x1234));
    assert_eq!(cart.read_reg(REG_PIO_DATA), Ok(Some(0x404e)));
    assert_eq!(cart.state().pio_addr, M2_MAP_MODE_BIT);
}

#[test]
fn a_board_without_a_protection_device_answers_ones_on_its_port() {
    let mut cart = mask_board(4);
    for address in [DMA_ENDPOINT_BIT, DMA_ENDPOINT_BIT | 0x1_fffe] {
        assert_eq!(pio_word(&mut cart, address), 0xffff);
        assert_eq!(dma_bytes(&mut cart, address), [0xff; 4]);
        assert_eq!(
            dma_bytes(&mut cart, ADDR_AUTO_ADVANCE_BIT | address),
            [0xff; 4]
        );
    }
    // The bit of one latch does not move the other host to the port.
    latch(&mut cart, false, DMA_ENDPOINT_BIT);
    assert_eq!(dma_bytes(&mut cart, 0)[0], 0x4e);
}

#[test]
fn only_an_m2_board_with_a_program_runs_without_a_device() {
    for layout in [Layout::Paired7978B, Layout::Nfs8346C] {
        assert_eq!(
            Cartridge::populated(board_without_program(layout), None).err(),
            Some(PopulationError::NeedsDevice)
        );
    }
    assert_eq!(
        Cartridge::populated(board_without_program(Layout::Mask7919A), None).err(),
        Some(PopulationError::MissingProgram)
    );
}

fn board_without_program(layout: Layout) -> Board {
    Board::new(layout, None).unwrap()
}
