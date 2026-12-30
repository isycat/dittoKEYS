//! Writes `update.json` into a directory of release files, signed with the
//! key in the environment's RELEASE_KEY.
use release_updates::{KEYS, sign::Key};
use std::{env, fs, path::Path};

fn main() -> Result<(), String> {
    let args: Vec<String> = env::args().skip(1).collect();
    let (args, any) = match args.split_last() {
        // For trying releases out with a key no program carries.
        Some((last, rest)) if last == "--any-key" => (rest, true),
        _ => (&args[..], false),
    };
    let [program, version, release] = args else {
        return Err("Usage: sign-release PROGRAM VERSION DIRECTORY [--any-key]".into());
    };
    let key = env::var("RELEASE_KEY")
        .ok()
        .and_then(|line| Key::read(&line))
        .ok_or("RELEASE_KEY is missing or damaged.")?;
    if !any && !KEYS.contains(&key.public()) {
        return Err("No program carries this key, so none would take the release.".into());
    }
    let json = key.manifest(program, version, Path::new(release))?;
    fs::write(Path::new(release).join("update.json"), json).map_err(|e| e.to_string())?;
    println!("Signed {program} {version}");
    Ok(())
}
