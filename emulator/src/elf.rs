/// Collect initialized flash segments only. An ELF file may contain debug and symbol data.
pub fn load_elf(data: &[u8]) -> (Vec<u8>, u64) {
    let u32at = |i: usize| u32::from_le_bytes(data[i..i + 4].try_into().unwrap()) as usize;
    let u16at = |i: usize| u16::from_le_bytes(data[i..i + 2].try_into().unwrap()) as usize;
    assert_eq!(&data[4..6], &[1, 1]);
    assert_eq!(u16at(18), 40);
    let mut result = vec![];
    let mut ram_end = 0x20000000;
    for i in 0..u16at(44) {
        let ph = u32at(28) + i * u16at(42);
        let size = u32at(ph + 16);
        if u32at(ph) != 1 {
            continue;
        }
        let dest = u32at(ph + 8);
        let extent = u32at(ph + 20);
        if dest >= 0x20000000 {
            assert!(dest + extent <= 0x20020000);
            ram_end = ram_end.max(dest + extent)
        }
        if size == 0 {
            continue;
        }
        let offset = u32at(ph + 4);
        let address = u32at(ph + 12);
        assert!(address >= 0x4000 && address + size <= 0x38000);
        let dest = address - 0x4000;
        result.resize(result.len().max(dest + size), 255);
        result[dest..dest + size].copy_from_slice(&data[offset..offset + size]);
    }
    (result, ram_end as u64)
}
