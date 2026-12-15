use firmware_image::{Error, drop_ctrl_v1::*};

const HEADER: usize = 52;
const LOAD: usize = 256;
const TABLE: usize = 608;
const HANDLER: u32 = 0x4261;

fn put(bytes: &mut [u8], i: usize, n: u32) {
    bytes[i..i + 4].copy_from_slice(&n.to_le_bytes());
}

fn fixture() -> Vec<u8> {
    let mut b = vec![0; LOAD + TABLE + 8];
    b[..7].copy_from_slice(b"\x7fELF\x01\x01\x01");
    put(&mut b, 16, 40 << 16 | 2);
    put(&mut b, 20, 1);
    put(&mut b, 24, HANDLER);
    put(&mut b, 28, HEADER as u32);
    put(&mut b, 36, 0x0500_0400);
    put(&mut b, 40, 32 << 16 | 52);
    put(&mut b, 44, 4);
    let start = LOAD as u32;
    let code = start + TABLE as u32;
    for (i, segment) in [
        [1, start, 0x4000, 0x4000, TABLE as u32, TABLE as u32, 4, 4],
        [1, code, 0x4260, 0x4260, 4, 4, 5, 4],
        [1, code + 4, SRAM.start, 0x4268, 4, 4, 6, 4],
        [1, code + 8, SRAM.start + 4, SRAM.start + 4, 0, 500, 6, 4],
    ]
    .into_iter()
    .enumerate()
    {
        for (j, word) in segment.into_iter().enumerate() {
            put(&mut b, HEADER + i * 32 + j * 4, word);
        }
    }
    put(&mut b, LOAD, SRAM.end - 8);
    for i in 1..152 {
        if !matches!(i, 7..=10 | 13) {
            put(&mut b, LOAD + i * 4, HANDLER)
        }
    }
    b[LOAD + TABLE..].copy_from_slice(&[0xfe, 0xe7, 0, 0, 1, 2, 3, 4]);
    b
}

#[test]
fn data_uses_load_address_gaps_are_erased_and_bss_is_omitted() {
    let file = fixture();
    let image = from_elf(&file).unwrap();
    assert_eq!(image.address, 0x4000);
    assert_eq!(image.vectors.reset, HANDLER);
    assert_eq!(&image.bytes[..TABLE], &file[LOAD..LOAD + TABLE]);
    assert_eq!(
        &image.bytes[TABLE..],
        &[0xfe, 0xe7, 0, 0, 255, 255, 255, 255, 1, 2, 3, 4]
    );
    assert_eq!(check_binary(&image.bytes), Ok(image.vectors));
    let mut qmk = image.bytes;
    put(&mut qmk, 0, 0x2000_bac8);
    check_binary(&qmk).unwrap();
}

#[test]
fn truncated_or_malformed_elf_is_rejected() {
    let file = fixture();
    for n in 0..file.len() {
        assert!(from_elf(&file[..n]).is_err(), "truncation at {n}");
    }
    for (i, value) in [
        (0, 0),
        (4, 2),
        (16, 62 << 16 | 2),
        (20, 0),
        (24, HANDLER + 2),
        (28, u32::MAX - 3),
        (32, 0xffff_ffff),
        (36, 0),
        (40, 32),
        (44, 0xffff),
        (HEADER, 2),
        (HEADER + 4, 0xffff_fffc),
        (HEADER + 16, 0xffff_ffff),
        (HEADER + 28, 7),
        (HEADER + 32 + 24, 4),
        (HEADER + 32 + 24, 7),
        (HEADER + 96 + 20, u32::MAX),
    ] {
        let mut b = file.clone();
        put(&mut b, i, value);
        assert!(from_elf(&b).is_err(), "offset {i}");
    }
}

#[test]
fn both_load_and_execution_addresses_are_bounded() {
    let mut b = fixture();
    for bad in [
        0,
        0x3ffc,
        0x37ffe,
        0x38000,
        0x3c000,
        0x4400_0000,
        0x0080_4000,
        0xffff_fffc,
    ] {
        put(&mut b, HEADER + 64 + 12, bad);
        assert_eq!(from_elf(&b), Err(Error::Flash));
    }
    put(&mut b, HEADER + 64 + 12, 0x4260);
    assert_eq!(from_elf(&b), Err(Error::Overlap));
    put(&mut b, HEADER + 64 + 12, 0x37ffc);
    assert_eq!(from_elf(&b).unwrap().bytes.len(), 208 * 1024);
    put(&mut b, HEADER + 96 + 20, 128 * 1024);
    assert_eq!(from_elf(&b), Err(Error::Ram));
    for blocks in 0..=2 {
        check_reservation(208 * 1024, blocks).unwrap();
    }
    assert!(check_reservation(208 * 1024, 3).is_err());
    assert!(check_reservation(208 * 1024 + 1, 0).is_err());
    assert!(check_reservation(65536, 255).is_err());
}

#[test]
fn rejects_malformed_stack_or_vectors_including_peripheral_handlers() {
    for sp in [
        SRAM.start,
        0x2001_0000,
        SRAM.end - 4,
        SRAM.end,
        SRAM.end + 8,
    ] {
        let mut b = fixture();
        put(&mut b, LOAD, sp);
        assert_eq!(from_elf(&b), Err(Error::Stack));
    }
    for (vector, pc) in [
        (1, 0x1267),
        (1, 0x4001),
        (2, 0),
        (3, 0x4260),
        (9, HANDLER),
        (15, 0x4265),
        (16, 0x4269),
        (151, 0x38001),
    ] {
        let mut b = fixture();
        put(&mut b, LOAD + vector * 4, pc);
        assert_eq!(from_elf(&b), Err(Error::Vector(vector)));
    }
}
