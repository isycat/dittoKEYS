use super::*;
use std::{cell::RefCell, rc::Rc};

const CODE: u64 = 0x1000;
const RAM: u64 = 0x2000_0000;

fn cpu(code: &[u16]) -> Cpu<()> {
    let mut cpu = Cpu::new(());
    cpu.mem_map(CODE, 0x1000, Rights::READ_EXECUTE);
    cpu.mem_map(RAM, 0x2000, Rights::READ_WRITE);
    let bytes: Vec<u8> = code.iter().flat_map(|half| half.to_le_bytes()).collect();
    cpu.mem_write(CODE, &bytes).unwrap();
    cpu.set_reg(Reg::Sp, RAM + 0x1000);
    cpu
}
/// Run `code` once with R0 to R2 set and return the core.
fn run(code: &[u16], r: [u32; 3]) -> Cpu<()> {
    let mut cpu = cpu(code);
    for (reg, value) in [Reg::R0, Reg::R1, Reg::R2].into_iter().zip(r) {
        cpu.set_reg(reg, value.into());
    }
    let end = CODE + 2 * code.len() as u64;
    cpu.run(CODE, end, Some(100)).unwrap();
    assert_eq!(cpu.reg(Reg::Pc), end);
    cpu
}
fn r0(code: &[u16], r: [u32; 3]) -> u32 {
    run(code, r).reg(Reg::R0) as u32
}

#[test]
fn addition_sets_carry_and_overflow() {
    // adds r0, r1, r2; mrs r0, apsr
    let flags = |a, b| r0(&[0x1888, 0xf3ef, 0x8000], [0, a, b]) >> 28;
    assert_eq!(flags(1, 1), 0b0000);
    assert_eq!(flags(u32::MAX, 1), 0b0110);
    assert_eq!(flags(0x7fff_ffff, 1), 0b1001);
    assert_eq!(flags(0x8000_0000, 0x8000_0000), 0b0111);
}

#[test]
fn shifts_past_the_word_width() {
    // lsls, lsrs, asrs, rors r0, r1
    let shift = |op, value, by| r0(&[op], [value, by, 0]);
    assert_eq!(shift(0x4088, 1, 31), 1 << 31);
    assert_eq!(shift(0x4088, 1, 32), 0);
    assert_eq!(shift(0x40c8, 1 << 31, 33), 0);
    assert_eq!(shift(0x4108, 1 << 31, 200), u32::MAX);
    assert_eq!(shift(0x41c8, 1, 33), 1 << 31);
    // lsrs r0, r1, #32 is encoded as a shift by zero
    assert_eq!(r0(&[0x0808], [7, u32::MAX, 0]), 0);
}

#[test]
fn it_block_runs_one_branch_and_hides_the_other_from_code_hooks() {
    // cmp r0, #0; ite eq; moveq r0, #1; movne r0, #2
    let code = [0x2800, 0xbf0c, 0x2001, 0x2002];
    for (value, expected, skipped) in [(0, 1, 0x1006), (5, 2, 0x1004)] {
        let mut cpu = cpu(&code);
        cpu.set_reg(Reg::R0, value);
        let seen = Rc::new(RefCell::new(Vec::new()));
        let log = Rc::clone(&seen);
        cpu.hook_code(None, move |cpu| log.borrow_mut().push(cpu.reg(Reg::Pc)));
        cpu.run(CODE, CODE + 8, None).unwrap();
        assert_eq!(cpu.reg(Reg::R0), expected);
        assert_eq!(seen.borrow().len(), 3);
        assert!(!seen.borrow().contains(&skipped));
    }
}

#[test]
fn a_nested_call_in_an_it_block_resumes_the_block() {
    // cmp r0, #0; ite eq; moveq r0, #1; movne r0, #2, then a handler that
    // changes the flags: cmp r0, r0; bx lr
    let mut cpu = cpu(&[0x2800, 0xbf0c, 0x2001, 0x2002, 0x4280, 0x4770]);
    cpu.set_reg(Reg::R0, 5);
    cpu.run(CODE, CODE + 6, None).unwrap();
    let context = cpu.context();
    cpu.set_reg(Reg::Lr, 0x101);
    cpu.run(CODE + 8, 0x100, None).unwrap();
    assert_eq!(cpu.reg(Reg::Pc), 0x100);
    cpu.restore(context);
    cpu.run(CODE + 6, CODE + 8, None).unwrap();
    assert_eq!(cpu.reg(Reg::R0), 2);
}

#[test]
fn a_stop_leaves_the_instruction_for_the_next_run() {
    // adds r0, #1; adds r0, #1
    let mut cpu = cpu(&[0x3001, 0x3001]);
    let first = Rc::new(RefCell::new(true));
    cpu.hook_code(Some(0x1002), move |cpu| {
        if first.replace(false) {
            cpu.stop();
        }
    });
    cpu.run(CODE, CODE + 4, None).unwrap();
    assert_eq!((cpu.reg(Reg::R0), cpu.reg(Reg::Pc)), (1, 0x1002));
    cpu.run(0x1002, CODE + 4, None).unwrap();
    assert_eq!(cpu.reg(Reg::R0), 2);
}

#[test]
fn memory_hooks_see_values_and_can_supply_them() {
    // ldr r0, [r1]; strb r0, [r1, #4]
    let mut cpu = cpu(&[0x6808, 0x7108]);
    cpu.set_reg(Reg::R1, RAM);
    let seen = Rc::new(RefCell::new(Vec::new()));
    let log = Rc::clone(&seen);
    cpu.hook_memory(On::Both, RAM..=RAM + 7, move |cpu, access| {
        log.borrow_mut().push(access);
        if !access.write {
            cpu.mem_write(RAM, &0x1234_5678u32.to_le_bytes()).unwrap();
        }
    });
    cpu.run(CODE, CODE + 4, None).unwrap();
    assert_eq!(cpu.reg(Reg::R0), 0x1234_5678);
    assert_eq!(cpu.mem_read_as_vec(RAM + 4, 2).unwrap(), [0x78, 0]);
    let access = |write, address, size, value| Access {
        write,
        address,
        size,
        value,
    };
    assert_eq!(
        *seen.borrow(),
        [access(false, RAM, 4, 0), access(true, RAM + 4, 1, 0x78)]
    );
}

#[test]
fn push_and_pop_return() {
    // push {r0, r1, lr}; pop {r1, r2, pc}
    let mut cpu = cpu(&[0xb503, 0xbd06]);
    cpu.set_reg(Reg::R0, 7);
    cpu.set_reg(Reg::R1, 8);
    cpu.set_reg(Reg::Lr, 0x101);
    cpu.run(CODE, 0x100, Some(2)).unwrap();
    assert_eq!((cpu.reg(Reg::R1), cpu.reg(Reg::R2)), (7, 8));
    assert_eq!((cpu.reg(Reg::Pc), cpu.reg(Reg::Sp)), (0x100, RAM + 0x1000));
}

#[test]
fn an_exclusive_store_needs_its_load() {
    // strex r0, r2, [r1]
    let store = [0xe841, 0x2000];
    assert_eq!(r0(&store, [9, RAM as u32, 5]), 1);
    // ldrex r0, [r1] first
    let cpu = run(&[0xe851, 0x0f00, 0xe841, 0x2000], [9, RAM as u32, 5]);
    assert_eq!(cpu.reg(Reg::R0), 0);
    assert_eq!(cpu.mem_read_as_vec(RAM, 1).unwrap(), [5]);
}

#[test]
fn wide_arithmetic() {
    let [a, b] = [0xfff0_0010, 3];
    assert_eq!(r0(&[0xfbb1, 0xf0f2], [0, a, b]), a / b); // udiv
    assert_eq!(r0(&[0xfb91, 0xf0f2], [0, a, b]), 0xfffa_aab0); // sdiv
    assert_eq!(r0(&[0xfb01, 0x0012], [100, 7, 5]), 65); // mls r0, r1, r2, r0
    assert_eq!(r0(&[0xf3c1, 0x1007], [0, 0xabcd, 0]), 0xbc); // ubfx #4, #8
    assert_eq!(r0(&[0xf341, 0x1007], [0, 0xabcd, 0]), 0xffff_ffbc); // sbfx
    assert_eq!(r0(&[0xf361, 0x100b], [u32::MAX, 0, 0]), 0xffff_f00f); // bfi #4, #8
    assert_eq!(r0(&[0xfab1, 0xf081], [0, 0x00ff_0000, 0]), 8); // clz
}

#[test]
fn saturation_sets_q_and_lanes_set_ge() {
    let q = |cpu: &Cpu<()>| cpu.state.flags.q;
    // usat r0, #8, r1
    let cpu = run(&[0xf381, 0x0008], [0, 300, 0]);
    assert_eq!((cpu.reg(Reg::R0), q(&cpu)), (255, true));
    let cpu = run(&[0xf381, 0x0008], [0, 200, 0]);
    assert_eq!((cpu.reg(Reg::R0), q(&cpu)), (200, false));
    // uqadd8 r0, r1, r2
    assert_eq!(
        r0(&[0xfa81, 0xf052], [0, 0xff01_80f0, 0x0101_8020]),
        0xff02_ffff
    );
    // uadd8 r0, r1, r2; sel r0, r1, r2
    let code = [0xfa81, 0xf042, 0xfaa1, 0xf082];
    assert_eq!(r0(&code, [0, 0xff01_80f0, 0x0102_8020]), 0xff02_80f0);
}

#[test]
fn faults_name_the_instruction() {
    let fault = |code: &[u16], r1: u64| {
        let mut cpu = cpu(code);
        cpu.set_reg(Reg::R1, r1);
        cpu.run(CODE, 0, Some(10)).unwrap_err()
    };
    let pc = CODE as u32;
    // ldr r0, [r1]; str r0, [r1]; ldm r1, {r0, r2}; bx r1; udf #0; vmov
    let address = 0x3000_0000;
    assert_eq!(
        fault(&[0x6808], address.into()),
        Fault::Unmapped { pc, address }
    );
    let address = pc;
    assert_eq!(fault(&[0x6008], CODE), Fault::ReadOnly { pc, address });
    let address = RAM as u32 + 2;
    assert_eq!(fault(&[0xc905], RAM + 2), Fault::Unaligned { pc, address });
    let target = RAM as u32;
    assert_eq!(fault(&[0x4708], RAM), Fault::NotThumb { pc, target });
    assert_eq!(
        fault(&[0x4708], RAM + 1),
        Fault::NotExecutable { pc: target }
    );
    for [first, second] in [[0xde00, 0], [0xee00, 0x0a10]] {
        assert_eq!(
            fault(&[first, second], 0),
            Fault::Instruction { pc, first, second }
        );
    }
}
