use crate::Port;
use std::{env, fs, path::PathBuf};
use yaml_rust::{Yaml, YamlLoader};

/// Compile the direct matrix and optional rotary pins from the same YAML
/// document that supplies the keymap dimensions.
pub fn generate_inputs(source: &str) {
    let output = PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("inputs.rs");
    fs::write(output, inputs(source)).unwrap();
}

fn inputs(source: &str) -> String {
    let docs = YamlLoader::load_from_str(source).expect("invalid board YAML");
    assert_eq!(docs.len(), 1);
    let board = &docs[0];
    assert_eq!(board["chip"].as_str(), Some("stm32f303"));
    let matrix = &board["matrix"];
    assert_eq!(matrix["diodes"].as_str(), Some("col_to_row"));
    // Reserve the USB data pair and SWD before allocating GPIOs.
    let mut used = [0x7800u16, 0, 0];
    let mut pin = |v: &Yaml| {
        let name = v.as_str().expect("expected a pin");
        let (port, number) = match name.as_bytes() {
            [b'P', b'A', ..] => (Port::A, &name[2..]),
            [b'P', b'B', ..] => (Port::B, &name[2..]),
            [b'P', b'C', ..] => (Port::C, &name[2..]),
            _ => panic!("unsupported GPIO {name}"),
        };
        assert!(number.bytes().all(|b| b.is_ascii_digit()));
        let n: u8 = number.parse().expect("expected pin index");
        assert!(
            n < 16 && used[port as usize] & (1 << n) == 0,
            "invalid, reserved or duplicate GPIO {name}"
        );
        used[port as usize] |= 1 << n;
        (port, n)
    };
    if let Some(buses) = board["buses"].as_hash() {
        for bus in buses.values() {
            for name in ["sck", "miso", "mosi", "scl", "sda"] {
                if !bus[name].is_badvalue() {
                    pin(&bus[name]);
                }
            }
        }
    }
    if !board["leds"]["enable"].is_badvalue() {
        pin(&board["leds"]["enable"]);
    }
    if let Some(chips) = board["leds"]["chips"].as_hash() {
        for cs in chips.values() {
            pin(cs);
        }
    }
    let mut out = String::new();
    let mut group = |name: &str, pins: &[Yaml]| {
        assert!((1..=16).contains(&pins.len()));
        let (port, first) = pin(&pins[0]);
        let mut nums = vec![first];
        for v in &pins[1..] {
            let (other, n) = pin(v);
            assert_eq!(port, other, "{name} needs a single GPIO port");
            nums.push(n);
        }
        out.push_str(&format!(
            "pub const {name}:stm32f303::Pins<{}>=stm32f303::Pins::new(stm32f303::Port::{port:?},{nums:?});\n",
            pins.len()
        ));
    };
    group("STROBES", matrix["strobe"].as_vec().unwrap());
    group("INPUTS", matrix["read"].as_vec().unwrap());
    if let Some(rotary) = board["encoder"].as_hash() {
        let pick = |id: &str| rotary[&Yaml::String(id.into())].clone();
        group("ROTARY", &[pick("a"), pick("b")]);
    }
    for (field, name) in [("settle", "SETTLE_US"), ("release", "RELEASE_US")] {
        let time: u16 = matrix[field]
            .as_str()
            .and_then(|s| s.strip_suffix("us"))
            .and_then(|s| s.parse().ok())
            .expect("expected microseconds");
        assert!(time > 0);
        out.push_str(&format!("pub const {name}:u16={time};\n"));
    }
    out
}

#[test]
fn pin_assignment_checks_port_ownership() {
    let yaml = "---\nchip: stm32f303\nmatrix: {strobe: [PB2, PB1], read: [PA4, PA0], diodes: col_to_row, settle: 1us, release: 30us}\nencoder: {a: PC15, b: PC14}\nbuses: {spi1: {sck: PA5}}\n...\n";
    assert!(inputs(yaml).contains("Port::B,[2, 1]"));
    for bad in [
        "PA0", "PB0", "PA5", "PA11", "PA12", "PA13", "PA14", "PA16", "PD3",
    ] {
        assert!(
            std::panic::catch_unwind(|| inputs(&yaml.replace("PA4", bad))).is_err(),
            "{bad}"
        );
    }
}
