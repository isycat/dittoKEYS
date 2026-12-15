#![cfg(feature = "native")]
use isycat::{
    Config, SIZE,
    protocol::{CHUNK, SIGNATURE, Session, Status, digest},
};

fn stage(session: &mut Session, c: &mut Config, bytes: &[u8]) {
    let mut p = [0; 32];
    p[..2].copy_from_slice(&[0xd2, 1]);
    p[2..14].copy_from_slice(SIGNATURE);
    assert!(!session.request(c, &mut p, Status::default(), |_| panic!()));
    assert_eq!(p[0], 0xd2);
    for (i, chunk) in bytes.chunks(CHUNK).enumerate() {
        p[0] = 0xd4;
        p[1..3].copy_from_slice(&((i * CHUNK) as u16).to_le_bytes());
        p[3] = chunk.len() as u8;
        p[4..4 + chunk.len()].copy_from_slice(chunk);
        assert!(!session.request(c, &mut p, Status::default(), |_| panic!()));
        assert_eq!(p[0], 0xd4);
    }
}

#[test]
fn commit_requires_valid_complete_snapshot_and_successful_storage() {
    let mut c = Config::default();
    let mut next = c.clone();
    next.nkro = !next.nkro;
    let valid = next.encode().unwrap();
    let mut session = Session::default();
    for case in 0..6 {
        let mut bytes = valid;
        if case == 1 {
            bytes[5] = 1;
        } // cycle
        stage(
            &mut session,
            &mut c,
            &bytes[..if case == 0 { SIZE - 1 } else { SIZE }],
        );
        if case == 2 {
            let mut hello = [0; 32];
            hello[0] = 0xd0;
            session.request(&mut c, &mut hello, Status::default(), |_| panic!());
        }
        let mut p = [0; 32];
        p[0] = 0xd5;
        p[1..5].copy_from_slice(&digest(&bytes).to_le_bytes());
        if case == 3 {
            p[1] ^= 1;
        }
        assert_eq!(
            session.request(&mut c, &mut p, Status::default(), |data| {
                assert!(case >= 4);
                assert_eq!(data, valid);
                case == 5
            }),
            case == 5
        );
        assert_eq!(
            p[0],
            match case {
                4 => 0xfe,
                5 => 0xd5,
                _ => 255,
            }
        );
        if case < 5 {
            assert_eq!(c, Config::default())
        } else {
            assert_eq!(c, next)
        }
        p[0] = 0xd5;
        assert!(!session.request(&mut c, &mut p, Status::default(), |_| panic!()));
        assert_eq!(p[0], 255);
    }
}

#[test]
fn refuses_unknown_sender_and_aborts_out_of_order_chunks() {
    let mut c = Config::default();
    let mut session = Session::default();
    for header in [[0xd2, 1, 0, 0], [0xd4, 0, 0, 1]] {
        let mut p = [0; 32];
        p[..4].copy_from_slice(&header);
        session.request(&mut c, &mut p, Status::default(), |_| panic!());
        assert_eq!(p[0], 255);
    }
    for (offset, n) in [(1, 1), (0, 29), (0, 0), (65535, 1)] {
        stage(&mut session, &mut c, &[]);
        for (off, len) in [(offset as u16, n), (0, 1)] {
            let mut p = [0; 32];
            p[0] = 0xd4;
            p[1..3].copy_from_slice(&off.to_le_bytes());
            p[3] = len;
            session.request(&mut c, &mut p, Status::default(), |_| panic!());
            assert_eq!(p[0], 255);
        }
    }
}
