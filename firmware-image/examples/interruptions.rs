//! Opt-in offline test against a private QMK v12 backup and build-check output.
use firmware_image::{
    drop_ctrl_v1::{APPLICATION, from_elf},
    update::{Error, Phase, Simulator},
};
use std::{env, fs, path::Path};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

fn read(path: &Path, max: u64) -> Result<Vec<u8>> {
    let meta = fs::metadata(path).map_err(|e| format!("{}: {e}", path.display()))?;
    if !meta.is_file() || meta.len() > max {
        return Err(format!(
            "expected a regular file up to {max} bytes at {}",
            path.display()
        )
        .into());
    }
    Ok(fs::read(path)?)
}

fn interrupt(sim: &mut Simulator, stop: usize) -> Result<()> {
    for _ in 0..stop {
        sim.step()?;
    }
    let p = sim.progress();
    assert_eq!(p.done, stop);
    match p.phase {
        Phase::Verify => {
            sim.interrupt();
        }
        Phase::Erase | Phase::Program | Phase::Activate => {
            sim.interrupt_after(17)?;
        }
        _ => return Err(format!("unexpected terminal state {p:?}").into()),
    }
    assert_eq!(sim.run(), Err(Error::Interrupted));
    assert!(sim.protected_unchanged());
    Ok(())
}

fn restore(sim: &mut Simulator, original: &[u8]) -> Result<()> {
    sim.recover()?;
    let p = sim.run()?;
    assert!(p.recovering && p.phase == Phase::Complete && p.done == p.total);
    if let Some(i) = sim.flash().iter().zip(original).position(|(a, b)| a != b) {
        return Err(format!("restored memory differs at {i:#x}").into());
    }
    assert_eq!(sim.flash().len(), original.len());
    Ok(())
}

fn check(dir: &Path, backup: &[u8], sblk: u8) -> Result<(usize, usize)> {
    let bytes = read(&dir.join("isycat.bin"), APPLICATION.len() as u64)?;
    let elf = read(&dir.join("isycat.elf"), 16 * 1024 * 1024)?;
    if from_elf(&elf)?.bytes != bytes {
        return Err("binary differs from the checked ELF payload".into());
    }
    let fresh = || Simulator::new(&bytes, backup, sblk);
    let mut baseline = fresh()?;
    if !baseline.recovery_is_v12() {
        return Err("backup does not match the QMK v12 SHA-256 fingerprint".into());
    }
    let original = baseline.flash().to_vec();
    let start = APPLICATION.start as usize;
    assert!(original[start..start + backup.len()] == *backup);
    let installed = baseline.run()?;
    assert!(
        !installed.recovering
            && installed.phase == Phase::Complete
            && installed.done == installed.total
    );
    assert!(baseline.protected_unchanged());
    assert!(baseline.flash()[start..start + bytes.len()] == bytes);
    restore(&mut baseline, &original)?;
    let restores = baseline.progress().total;

    // Each run starts from an independent initial image. Include activation
    // and repeat the sweep while restoring a fully installed application.
    for recovering in [false, true] {
        let total = if recovering {
            restores
        } else {
            installed.total
        };
        for stop in 0..total {
            let mut sim = fresh()?;
            if recovering {
                sim.run()?;
                sim.recover()?;
            }
            interrupt(&mut sim, stop)
                .and_then(|_| restore(&mut sim, &original))
                .map_err(|e| {
                    format!(
                        "recovering={recovering}, operation {} of {total}: {e}",
                        stop + 1
                    )
                })?;
        }
    }
    Ok((installed.total, restores))
}

fn main() -> Result<()> {
    let args: Vec<_> = env::args_os().skip(1).collect();
    let [backup, matrix, sblk] = args.as_slice() else {
        return Err(
            "usage: interruptions <v12.bin> <build-check output directory> <SBLK 0..7>".into(),
        );
    };
    let sblk: u8 = sblk.to_str().ok_or("invalid SBLK")?.parse()?;
    let backup = read(Path::new(backup), APPLICATION.len() as u64)?;
    println!("Synthetic 256 KiB memory, SBLK={sblk}, 17-byte prefix on erase and program");
    let mut count = 0;
    for profile in ["native", "via", "both"] {
        let dir = Path::new(matrix).join(profile);
        let (updates, restores) =
            check(&dir, &backup, sblk).map_err(|e| format!("{profile}: {e}"))?;
        println!(
            "{profile} restored after {updates} update interruptions and {restores} restore interruptions"
        );
        count += updates + restores;
    }
    println!("{count} interrupted simulations recovered byte-for-byte");
    Ok(())
}
