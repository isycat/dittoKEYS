use firmware_image::{
    Image,
    drop_ctrl_v1::{APPLICATION, check_binary},
    samba::{Error, Loader, Probe, RegisterError},
};

fn image(size: usize) -> Image {
    let mut bytes = vec![0; size];
    bytes[..4].copy_from_slice(&0x2001_fff8u32.to_le_bytes());
    for i in 1..152 {
        if !matches!(i, 7..=10 | 13) {
            bytes[i * 4..i * 4 + 4].copy_from_slice(&0x4261u32.to_le_bytes());
        }
    }
    let vectors = check_binary(&bytes).unwrap();
    Image {
        address: APPLICATION.start,
        bytes,
        vectors,
    }
}

const REPLIES: [(&str, &[u8]); 7] = [
    ("N#", b"\n\r"),
    ("w41002018,#", &0x6006_0306u32.to_le_bytes()),
    ("V#", b"v2.18Jun 22 2018 17:28:08\n\r"),
    ("w41004008,#", &0x8006_0200u32.to_le_bytes()),
    ("h41004012,#", &0x0d11u16.to_le_bytes()),
    ("w4100402c,#", &0x0003_0100u32.to_le_bytes()),
    ("w41004018,#", &0xffff_fffcu32.to_le_bytes()),
];

fn replay(probe: &mut Probe, steps: usize) {
    for &(request, reply) in &REPLIES[..steps] {
        assert_eq!(probe.request().as_deref(), Some(request));
        assert!(probe.preview().is_none());
        probe.receive(&reply[..1], false).unwrap();
        probe.receive(&reply[1..], true).unwrap();
    }
}

#[test]
fn simulator_requires_completed_transcript_and_matching_memory() {
    use firmware_image::update::{Error as UpdateError, Simulator};
    let mut new = image(8193);
    let mut old = image(981);
    let tags = b"Massdrop\0CTRL Keyboard\0v2.18Jun 22 2018 17:28:08";
    for app in [&mut new, &mut old] {
        app.bytes[700..700 + tags.len()].copy_from_slice(tags);
    }
    let mut flash = vec![0xff; 256 * 1024];
    flash[0x4000..0x4000 + old.bytes.len()].copy_from_slice(&old.bytes);
    let mut p = Probe::new(&new, &old.bytes).unwrap();
    replay(&mut p, 7);
    assert_eq!(
        Simulator::from_probe(&p, &flash).err(),
        Some(UpdateError::Probe)
    );
    for bytes in flash[0x4000..0x8000].chunks(500) {
        p.receive(bytes, true).unwrap();
    }
    let mut sim = Simulator::from_probe(&p, &flash).unwrap();
    assert_eq!(sim.progress().blocks, p.preview().unwrap().erase_blocks);
    assert_eq!(sim.run().unwrap().pages, p.preview().unwrap().program_pages);
    sim.recover().unwrap();
    sim.run().unwrap();
    assert_eq!(sim.flash(), flash);
    flash[0x7fff] = 0;
    assert_eq!(
        Simulator::from_probe(&p, &flash).err(),
        Some(UpdateError::BackupMismatch(0x7fff))
    );
}

#[test]
fn read_only_transcript_and_rounded_erase_bounds() {
    let new = image(8193);
    let mut old = image(981);
    old.bytes[..4].copy_from_slice(&0x2000_bac8u32.to_le_bytes());
    let mut p = Probe::new(&new, &old.bytes).unwrap();
    replay(&mut p, 7);
    let mut address = 0x4000;
    while let Some(request) = p.request() {
        assert_eq!(request.len(), 19);
        assert!(request.starts_with('R') && request.ends_with('#'));
        let addr = usize::from_str_radix(&request[1..9], 16).unwrap();
        let len = usize::from_str_radix(&request[10..18], 16).unwrap();
        assert_eq!(addr, address);
        assert!((1..=500).contains(&len));
        assert!(addr + len <= 0x8000);
        let data: Vec<_> = (addr..addr + len)
            .map(|a| old.bytes.get(a - 0x4000).copied().unwrap_or(0xff))
            .collect();
        p.receive(&data, true).unwrap();
        address += len;
    }
    assert_eq!(address, 0x8000);
    let preview = p.preview().unwrap();
    assert_eq!(preview.loader, Loader::June2018);
    assert_eq!(preview.device_id, 0x60060306);
    assert_eq!(preview.erase_blocks, 2);
    assert_eq!(preview.program_pages, 17);
    assert_eq!(preview.backup_bytes, 981);
}

#[test]
fn rejects_unknown_hardware_and_unsafe_geometry() {
    let new = image(208 * 1024);
    let old = image(900);
    let status = |value| {
        Error::Register(RegisterError::Status {
            value,
            loading: false,
        })
    };
    let see = |value| {
        Error::Register(RegisterError::Seestat {
            value,
            required: 208 * 1024,
        })
    };
    let param = |value| Error::Register(RegisterError::Param(value));
    for (steps, reply, expected) in [
        (0, b"\r\n" as &[u8], Error::Protocol),
        (1, &0x6006_0005u32.to_le_bytes(), Error::Chip),
        (3, &0x8006_0100u32.to_le_bytes(), param(0x8006_0100)),
        (3, &0x0006_0200u32.to_le_bytes(), param(0x0006_0200)),
        (3, &0x8005_0200u32.to_le_bytes(), param(0x8005_0200)),
        (4, &0x0f11u16.to_le_bytes(), status(0x0f11)),
        (4, &0x0d31u16.to_le_bytes(), status(0x0d31)),
        (4, &0x0d01u16.to_le_bytes(), status(0x0d01)),
        (4, &0x0d10u16.to_le_bytes(), status(0x0d10)),
        (4, &0x0d15u16.to_le_bytes(), status(0x0d15)),
        (5, &0x0004_0300u32.to_le_bytes(), see(0x0004_0300)),
        (5, &0x0003_0200u32.to_le_bytes(), see(0x0003_0200)),
        (5, &0x0004_0204u32.to_le_bytes(), see(0x0004_0204)),
        (
            6,
            &0xf7ff_ffffu32.to_le_bytes(),
            Error::Register(RegisterError::Runlock {
                value: 0xf7ff_ffff,
                mask: 0x0fff_fffc,
            }),
        ),
    ] {
        let mut p = Probe::new(&new, &old.bytes).unwrap();
        replay(&mut p, steps);
        assert_eq!(p.receive(reply, true), Err(expected));
        if let Error::Register(issue) = expected {
            let message = firmware_image::update::Error::Register(issue).to_string();
            let address = &REPLIES[steps].0[1..9];
            assert!(message.contains(&address.to_ascii_uppercase()), "{message}");
            let raw = reply
                .iter()
                .rev()
                .map(|b| format!("{b:02X}"))
                .collect::<String>();
            assert!(message.contains(&format!("0x{raw}")), "{message}");
        }
        assert_eq!(p.receive(b"", true), Err(expected));
        assert!(p.request().is_none() && p.preview().is_none());
    }
}

#[test]
fn march_ctrl_identity_and_rejected_version_details() {
    let app = image(8192);
    let mut p = Probe::new(&app, &app.bytes).unwrap();
    replay(&mut p, 2);
    p.receive(b"v2.20 Mar 27 2019 10:04:47 [ctrl]\n", false)
        .unwrap();
    p.receive(b"\r", true).unwrap();
    for &(_, reply) in &REPLIES[3..] {
        p.receive(reply, true).unwrap();
    }
    for chunk in app.bytes.chunks(500) {
        p.receive(chunk, true).unwrap();
    }
    let result = p.preview().unwrap();
    assert_eq!(result.loader, Loader::March2019);
    assert_eq!(result.device_id, 0x6006_0306);

    for rejected in [
        b"v2.18".as_slice(),
        b"v2.20 Mar 27 2019 10:04:47",
        b"v2.20 Mar 27 2019 10:04:47 [alt]\n\r",
        b"v2.20 Mar 27 2019 10:04:47 [ctrl]\0",
        b"v2.20 Mar 27 2019 10:04:47 [ctrl]\n\r!",
        b"\x1b\n\r\xff",
        &[b'X'; 127],
    ] {
        let mut p = Probe::new(&app, &app.bytes).unwrap();
        replay(&mut p, 2);
        let Err(Error::Version(reply)) = p.receive(rejected, true) else {
            panic!("expected rejection of {rejected:?}");
        };
        assert!(p.request().is_none());
        let message = firmware_image::update::Error::Version(reply).to_string();
        assert!(!message.chars().any(char::is_control));
        if rejected.starts_with(&[0x1b]) {
            assert!(message.contains(r"\x1b\n\r\xff"));
        } else if rejected.len() == 127 {
            assert!(message.contains("…\" (127 bytes)"));
            assert_eq!(message.matches('X').count(), 40);
        }
    }
}

#[test]
fn no_preview_without_complete_matching_backup() {
    let mut new = image(8192);
    let old = image(800);
    assert!(matches!(Probe::new(&new, &[]), Err(Error::Recovery)));
    new.address = 0;
    assert!(matches!(Probe::new(&new, &old.bytes), Err(Error::Image)));
    new.address = 0x4000;
    for bad in [0, 799, 800, 8191] {
        let mut p = Probe::new(&new, &old.bytes).unwrap();
        replay(&mut p, 7);
        let mut data = old.bytes.clone();
        data.resize(8192, 0xff);
        data[bad] ^= 1;
        let result = data
            .chunks(500)
            .try_for_each(|chunk| p.receive(chunk, true));
        assert_eq!(result, Err(Error::Mismatch(0x4000 + bad as u32)));
        assert!(p.request().is_none() && p.preview().is_none());
    }
}

#[test]
fn partial_timeout_surplus_and_short_replies_fail_closed() {
    let new = image(1024);
    for step in 0..=7 {
        let mut p = Probe::new(&new, &new.bytes).unwrap();
        replay(&mut p, step);
        p.receive(&[0], false).unwrap();
        assert_eq!(p.timeout(), Err(Error::Timeout));
        assert!(p.request().is_none() && p.preview().is_none());
        let mut p = Probe::new(&new, &new.bytes).unwrap();
        replay(&mut p, step);
        assert_eq!(p.receive(&[0; 501], false), Err(Error::Protocol));
        let mut p = Probe::new(&new, &new.bytes).unwrap();
        replay(&mut p, step);
        assert!(p.receive(&[], true).is_err());
        assert!(p.request().is_none() && p.preview().is_none());
    }
}
