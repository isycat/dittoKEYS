use firmware_image::drop_ctrl_v1::{APPLICATION, check_binary, from_elf};
use std::{env, fs, io::Write, path::Path, process::ExitCode};

fn run() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<_> = env::args_os().skip(1).collect();
    let (vectors, len) = match args.as_slice() {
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
        _ => return Err("usage: firmware-image <ELF> [new.bin] | --check-bin <BIN>".into()),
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
