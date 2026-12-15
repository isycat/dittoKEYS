use crate::{Cpu, word};
#[derive(Default)]
pub(super) struct Host;
pub(super) fn access(cpu: &mut Cpu, write: bool, address: u64, value: u32) {
    if write && (0x41000105..0x41000200).contains(&address) && address & 31 == 5 && value & 128 != 0
    {
        let ep = (address - 0x41000105) / 32;
        let bank = u64::from(word(cpu, 0x41000024)) + ep * 32 + 16;
        let data = cpu
            .mem_read_as_vec(
                word(cpu, bank) as u64,
                (word(cpu, bank + 4) & 0x3fff) as usize,
            )
            .unwrap();
        if ep == 1 {
            cpu.get_data_mut().report(data.try_into().unwrap())
        }
    }
}
