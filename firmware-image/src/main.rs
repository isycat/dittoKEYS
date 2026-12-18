use firmware_image::drop_ctrl_v1::{APPLICATION, check_binary, from_elf};
use std::{env, fs, io::Write, path::Path, process::ExitCode};

#[cfg(feature = "rp2-cli")]
mod rp2;

const USAGE: &str = "usage:
  firmware-image <Drop CTRL v1 ELF> [new.bin]
  firmware-image --check-bin <Drop CTRL v1 BIN>
  firmware-image --uf2 <board.yaml> <linked.bin> <link-origin> [new.uf2]
  firmware-image --verify-uf2 <board.yaml> <linked.bin> <link-origin> <existing.uf2>

Enable the rp2-cli feature for UF2. Use the XIP address from the linker map
as link-origin, e.g. 0x10000000. Omitting new.uf2 validates in memory only.
Use local files only. See firmware-image/README.md for the board descriptor.";

fn run() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<_> = env::args_os().skip(1).collect();
    let (vectors, len) = match args.as_slice() {
        [arg] if arg == "--help" || arg == "-h" => {
            println!("{USAGE}");
            return Ok(());
        }
        [option, rest @ ..] if option == "--uf2" || option == "--verify-uf2" => {
            #[cfg(feature = "rp2-cli")]
            return rp2::run(option == "--verify-uf2", rest);
            #[cfg(not(feature = "rp2-cli"))]
            {
                let _ = rest;
                return Err("build firmware-image with --features rp2-cli for UF2".into());
            }
        }
        [option, path] if option == "--check-bin" => {
            let bytes = fs::read(path)?;
            (check_binary(&bytes)?, bytes.len())
        }
        [input] | [input, _] => {
            let image = from_elf(&fs::read(input)?)?;
            if let Some(output) = args.get(1) {
                let path = Path::new(output);
                if path.extension().is_none_or(|ext| ext != "bin") {
                    return Err("expected a new .bin file".into());
                }
                let mut file = fs::File::create_new(path)?;
                file.write_all(&image.bytes)?;
                file.sync_all()?;
            }
            (image.vectors, image.bytes.len())
        }
        _ => return Err(USAGE.into()),
    };
    println!(
        "Drop CTRL v1 layout, {len} bytes at {:#x}..{:#x}, stack {:#x}, reset {:#x}",
        APPLICATION.start,
        APPLICATION.start as usize + len,
        vectors.stack,
        vectors.reset
    );
    Ok(())
}
fn main() -> ExitCode {
    if let Err(e) = run() {
        eprintln!("firmware-image: {e}");
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    }
}
