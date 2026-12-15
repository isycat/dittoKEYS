use super::*;
use Phase::*;

fn image(size: usize, seed: u8) -> Vec<u8> {
    let mut image = vec![seed; size];
    for (i, v) in image[..608].as_chunks_mut::<4>().0.iter_mut().enumerate() {
        let value = match i {
            0 => SRAM.end - 8,
            7..=10 | 13 => 0,
            _ => APPLICATION.start + 609,
        };
        v.copy_from_slice(&value.to_le_bytes());
    }
    let tags = b"Massdrop\0CTRL Keyboard\0v2.18Jun 22 2018 17:28:08";
    image[700..700 + tags.len()].copy_from_slice(tags);
    image
}

fn setup() -> Simulator {
    Simulator::new(&image(BLOCK + 23, 0xcb), &image(933, 0x21), 1).unwrap()
}

#[test]
fn withholds_vectors_until_entire_region_verified() {
    let mut sim = setup();
    assert_eq!(sim.recover(), Err(Error::State));
    assert!(!sim.recovery_is_v12());
    for i in 1..sim.progress().total {
        let p = sim.step().unwrap();
        assert_eq!(p.done, i);
        assert_eq!(sim.flash()[BASE..BASE + PAGE], [0xff; PAGE]);
        assert!(sim.protected_unchanged());
    }
    assert_eq!(sim.progress().phase, Activate);
    let p = sim.step().unwrap();
    assert_eq!(p.phase, Complete);
    assert_eq!(p.done, p.total);
    assert_eq!(sim.flash()[BASE..BASE + sim.candidate.len()], sim.candidate);
    assert!(
        sim.flash()[BASE + sim.candidate.len()..BASE + sim.span()]
            .iter()
            .all(|&b| b == 0xff)
    );
    assert_eq!(sim.interrupt(), p);
    sim.recover().unwrap();
    assert!(sim.run().unwrap().recovering);
    assert_eq!(sim.original, sim.flash);
}

#[test]
fn recovery_replays_after_every_update_operation_including_torn_writes() {
    for stop in 0..setup().progress().total {
        for torn in [false, true] {
            let mut sim = setup();
            for _ in 0..stop {
                sim.step().unwrap();
            }
            if torn && sim.progress().phase != Verify {
                assert_eq!(sim.interrupt_after(BLOCK + 1), Err(Error::State));
                let offset = sim.offset;
                let previous = sim.flash.clone();
                sim.interrupt_after(13).unwrap();
                assert_eq!(
                    sim.flash[BASE + offset + 13..],
                    previous[BASE + offset + 13..]
                );
                assert_eq!(sim.flash[..BASE + offset], previous[..BASE + offset]);
            } else {
                sim.interrupt();
            }
            assert!(sim.protected_unchanged());
            assert_eq!(sim.run(), Err(Error::Interrupted));
            sim.recover().unwrap();
            sim.interrupt_after(11).unwrap();
            sim.recover().unwrap();
            assert_eq!(sim.run().unwrap().phase, Complete);
            assert_eq!(sim.original, sim.flash);
        }
    }
}

#[test]
fn rejects_unknown_bytes_in_erase_span_and_stale_backup() {
    let sim = setup();
    let backup = &sim.original[BASE..BASE + sim.backup_len];
    for index in [BASE, BASE + sim.backup_len - 1, BASE + sim.span() - 1] {
        let mut flash = sim.original.clone();
        flash[index] ^= 1;
        assert_eq!(
            Simulator::from_flash(&sim.candidate, backup, 1, &flash).err(),
            Some(Error::BackupMismatch(index as u32))
        );
    }
    assert_eq!(
        Simulator::from_flash(&sim.candidate, backup, 1, &sim.original[..SIZE - 1]).err(),
        Some(Error::Geometry)
    );
}

#[test]
fn short_candidate_preserves_long_backup_tail() {
    let long = image(BLOCK * 3 + 12, 0x11);
    let mut sim = Simulator::new(&image(993, 0x55), &long, 0).unwrap();
    assert_eq!(sim.run().unwrap().blocks, 1);
    assert_eq!(sim.flash[BASE + BLOCK..BASE + long.len()], long[BLOCK..]);
    sim.recover().unwrap();
    sim.run().unwrap();
    assert_eq!(sim.original, sim.flash);
}

#[test]
fn rejects_wrong_stack_marker_geometry_and_vectors() {
    let good = image(998, 0x32);
    for index in [0, 4, 700] {
        let mut bad = good.clone();
        bad[index] ^= 8;
        if index == 4 {
            bad[index] &= !1;
        }
        assert_eq!(Simulator::new(&bad, &good, 1).err(), Some(Error::Candidate));
        assert_eq!(Simulator::new(&good, &bad, 1).err(), Some(Error::Recovery));
    }
    let largest = image(APPLICATION.len(), 0x41);
    assert_eq!(
        Simulator::new(&largest, &good, 3).err(),
        Some(Error::Geometry)
    );
    assert_eq!(
        Simulator::new(&good, &largest, 3).err(),
        Some(Error::Geometry)
    );
    assert_eq!(Simulator::new(&good, &good, 8).err(), Some(Error::Geometry));
    let mut sim = Simulator::new(&largest, &good, 2).unwrap();
    sim.run().unwrap();
    assert!(sim.protected_unchanged());
}

#[test]
fn faults_prevent_activation_even_after_last_verify_step() {
    for phase in [Verify, Activate] {
        for address in [BASE + 613, BASE + 2 * BLOCK - 1] {
            let mut sim = setup();
            while sim.progress().phase != phase {
                sim.step().unwrap();
            }
            sim.flash[address] ^= 1;
            assert_eq!(sim.run(), Err(Error::Mismatch(address as u32)));
            assert_eq!(sim.progress().phase, Failed);
            assert_eq!(sim.step(), Err(Error::State));
            assert_eq!(sim.flash[BASE..BASE + PAGE], [0xff; PAGE]);
            sim.recover().unwrap();
            sim.run().unwrap();
            assert_eq!(sim.original, sim.flash);
        }
    }
    let mut sim = setup();
    while sim.progress().phase != Program {
        sim.step().unwrap();
    }
    sim.flash[BASE + PAGE] = 0;
    assert_eq!(sim.step(), Err(Error::NeedsErase((BASE + PAGE) as u32)));
    sim.flash[SIZE - 1] ^= 1;
    assert!(!sim.protected_unchanged());
    assert_eq!(sim.recover(), Err(Error::Protected));
}
