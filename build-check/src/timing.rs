use crate::{MODES, Result};

/// Check the exact CSV emitted by the build matrix. Fail a missing path as
/// well as a slow path, so a partially written run cannot pass CI.
pub fn check(csv: &str, cold: u32, warm: u32) -> Result<()> {
    let mut lines = csv.lines();
    if cold == 0
        || warm == 0
        || lines.next()
            != Some("mode,initial_cache,initial_s,keymap_edit_s,rust_edit_s,restore_s,binary_bytes")
    {
        return Err("invalid build time limits or CSV header".into());
    }
    let mut regressions = Vec::new();
    for (mode, _) in MODES {
        let line = lines.next().ok_or("incomplete build timing report")?;
        let fields = line.split(',').collect::<Vec<_>>();
        if fields.len() != 7
            || fields[0] != mode
            || !matches!(fields[1], "cold" | "shared")
            || fields[6].parse::<usize>()? == 0
        {
            return Err(format!("invalid build timing row for {mode}").into());
        }
        for (index, label) in ["initial", "keymap", "Rust", "restore"]
            .into_iter()
            .enumerate()
        {
            let seconds = fields[index + 2].parse::<f64>()?;
            if !seconds.is_finite() || seconds <= 0.0 {
                return Err(format!("invalid time for {mode} {label}").into());
            }
            let limit = if index == 0 && fields[1] == "cold" {
                cold
            } else {
                warm
            };
            if seconds > f64::from(limit) {
                regressions.push(format!(
                    "{mode} {label} took {seconds:.3}s (limit {limit}s)"
                ));
            }
        }
    }
    if lines.next().is_some() {
        return Err("unexpected extra timing rows".into());
    }
    if !regressions.is_empty() {
        return Err(regressions.join("\n").into());
    }
    Ok(())
}

#[test]
fn timing_paths() {
    let csv = "mode,initial_cache,initial_s,keymap_edit_s,rust_edit_s,restore_s,binary_bytes\nnative,cold,30,4,5,6,123\nvia,shared,7,3,4,5,123\nboth,shared,5,6,7,8,123\n";
    assert!(check(csv, 30, 8).is_ok());
    assert!(check(csv, 29, 8).is_err());
    assert!(check(csv, 30, 7).is_err());
    assert!(check(&csv.replace("shared,7", "shared,NaN"), 30, 8).is_err());
    assert!(check(&csv.replace("both,", "via,"), 30, 8).is_err());
}
