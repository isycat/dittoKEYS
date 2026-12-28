#![cfg(feature = "native")]
use isycat::{
    Config, SIZE,
    protocol::{CHUNK, SIGNATURE, Session, Status, digest},
};

#[test]
fn polling_preserves_a_partially_read_snapshot() {
    let mut session = Session::default();
    let mut config = Config::default();
    let mut data = [0; SIZE];
    let mut p = [0; 32];
    p[0] = 0xd2;
    session.request(&mut config, &mut p, Status::default(), |_| panic!());
    let checksum = p[2..6].to_owned();
    config.nkro = !config.nkro;
    for (i, dst) in data.chunks_mut(CHUNK).enumerate() {
        p[0] = 0xd6;
        session.request(
            &mut config,
            &mut p,
            Status {
                uptime: 12345,
                locks: 4,
                ..Status::default()
            },
            |_| panic!(),
        );
        assert_eq!(p[14], 4);
        assert_eq!(p[24..28], 12345u32.to_le_bytes());
        p[0] = 0xd3;
        p[1..3].copy_from_slice(&((i * CHUNK) as u16).to_le_bytes());
        p[3] = dst.len() as u8;
        session.request(&mut config, &mut p, Status::default(), |_| panic!());
        assert_eq!(p[0], 0xd3);
        dst.copy_from_slice(&p[4..4 + dst.len()]);
    }
    assert_eq!(digest(&data).to_le_bytes().as_slice(), checksum);
    assert_eq!(Config::decode(&data), Some(Config::default()));
}

#[cfg(feature = "via")]
#[test]
fn via_matrix_offsets_are_in_rows() {
    let mut s = Session::default();
    let mut c = Config::default();
    let mut status = Status::default();
    status.matrix[9] = 128;
    status.matrix[10] = 6;
    for (start, expected) in [(9, [128, 6]), (10, [6, 0]), (11, [0, 0]), (255, [0, 0])] {
        let mut p = [0xff; 32];
        p[..3].copy_from_slice(&[2, 3, start]);
        assert!(!s.request(&mut c, &mut p, status, |_| panic!()));
        assert_eq!(p[3..5], expected);
        assert_eq!(p[5..], [0; 27]);
    }
}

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
    for header in [[0xd2, 1, 0, 0], [0xd2, 2, 0, 0], [0xd4, 0, 0, 1]] {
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

fn begin_patch(s: &mut Session, c: &mut Config) -> [u8; 32] {
    let mut begin = [0; 32];
    begin[..2].copy_from_slice(&[0xd2, 2]);
    begin[2..14].copy_from_slice(SIGNATURE);
    assert!(!s.request(c, &mut begin, Status::default(), |_| panic!()));
    assert_eq!(begin[..2], [0xd2, 2]);
    assert_eq!(begin[2..6], digest(&c.encode().unwrap()).to_le_bytes());
    let mut commit = [0; 32];
    commit[0] = 0xd8;
    commit[1..5].copy_from_slice(&begin[2..6]);
    commit[6] = 1;
    commit[7..11].copy_from_slice(&begin[2..6]);
    commit
}

fn patch(s: &mut Session, c: &mut Config, offset: usize, bytes: &[u8]) {
    let mut p = [0; 32];
    p[0] = 0xd4;
    p[1..3].copy_from_slice(&(offset as u16).to_le_bytes());
    p[3] = bytes.len() as u8;
    p[4..4 + bytes.len()].copy_from_slice(bytes);
    let sent = p;
    assert!(!s.request(c, &mut p, Status::default(), |_| panic!()));
    assert_eq!(p, sent);
}

#[test]
fn sparse_edits_preserve_gaps_and_apply_without_synchronous_storage() {
    let mut s = Session::default();
    let mut c = Config::default();
    c.light.speed = 42;
    let before = c.encode().unwrap();
    let mut next = c.clone();
    next.nkro = !next.nkro;
    next.palette[12][2] ^= 1;
    let after = next.encode().unwrap();
    let mut commit = begin_patch(&mut s, &mut c);
    for i in 0..SIZE {
        if before[i] != after[i] {
            patch(&mut s, &mut c, i, &after[i..i + 1]);
        }
    }
    let mut poll = [0; 32];
    poll[0] = 0xd6;
    assert!(!s.request(&mut c, &mut poll, Status::default(), |_| panic!()));
    assert_eq!(poll[28], 7 | isycat::EDGE_PAINT);
    assert_eq!(c.encode().unwrap(), before);
    commit[1..5].copy_from_slice(&digest(&after).to_le_bytes());
    let sent = commit;
    assert!(s.request(&mut c, &mut commit, Status::default(), |_| panic!()));
    assert_eq!(commit, sent);
    assert_eq!(c.encode().unwrap(), after);
    assert!(!s.request(&mut c, &mut commit, Status::default(), |_| panic!()));
    assert_eq!(commit[0], 0xff);
}

#[test]
fn live_game_only_edit_uses_current_state_and_respects_tracking() {
    let mut s = Session::default();
    let mut c = Config::default();
    for (follow, game, action, expected) in [
        (false, true, 0, true),
        (false, true, 1, false),
        (false, false, 2, true),
        (true, false, 2, false),
    ] {
        c.game.follow = follow;
        let mut commit = begin_patch(&mut s, &mut c);
        commit[5] = action;
        let status = Status {
            game,
            ..Status::default()
        };
        assert!(s.request(&mut c, &mut commit, status, |_| panic!()));
        assert_eq!(c.game.active, expected);
    }
}

#[test]
fn live_commit_requires_matching_stage_guard_and_writable_storage() {
    let mut s = Session::default();
    let mut c = Config::default();
    for case in 0..11 {
        let mut commit = begin_patch(&mut s, &mut c);
        let mut status = Status::default();
        let mut bytes = c.encode().unwrap();
        match case {
            0 => commit[6] = 0,
            1 => commit[5] = 3,
            2 => commit[1] ^= 1,
            3 => status.flags = 1 << 4,
            4 | 5 => {
                c.nkro = !c.nkro;
                if case == 5 {
                    // Even naming the new digest cannot rebase an old patch.
                    commit[7..11].copy_from_slice(&digest(&c.encode().unwrap()).to_le_bytes());
                }
            }
            6 | 7 => {
                // Invalid header and ignored padding both defeat exact readback.
                let i = if case == 6 { 0 } else { SIZE - 1 };
                bytes[i] ^= 1;
                patch(&mut s, &mut c, i, &bytes[i..i + 1]);
                commit[1..5].copy_from_slice(&digest(&bytes).to_le_bytes());
            }
            8 => {
                let mut hello = [0; 32];
                hello[0] = 0xd0;
                assert!(!s.request(&mut c, &mut hello, status, |_| panic!()));
                assert_eq!(hello[28], 7 | isycat::EDGE_PAINT);
            }
            9 => stage(&mut s, &mut c, &bytes),
            _ => commit[0] = 0xd5,
        }
        let before = c.clone();
        assert!(!s.request(&mut c, &mut commit, status, |_| panic!()));
        assert_eq!(
            commit[0],
            match case {
                3 => 0xfe,
                4 | 5 => 0xfd,
                _ => 0xff,
            },
            "case {case}"
        );
        assert_eq!(c, before);
    }
}

#[test]
fn invalid_sparse_chunks_cancel_the_transaction() {
    let mut s = Session::default();
    let mut c = Config::default();
    let bytes = c.encode().unwrap();
    for (offset, len) in [(0, 1), (63, 1), (64, 0), (64, 29), (SIZE - 1, 2)] {
        let mut commit = begin_patch(&mut s, &mut c);
        patch(&mut s, &mut c, 36, &bytes[36..64]);
        let mut p = [0; 32];
        p[0] = 0xd4;
        p[1..3].copy_from_slice(&(offset as u16).to_le_bytes());
        p[3] = len;
        assert!(!s.request(&mut c, &mut p, Status::default(), |_| panic!()));
        assert_eq!(p[0], 0xff);
        assert!(!s.request(&mut c, &mut commit, Status::default(), |_| panic!()));
        assert_eq!(commit[0], 0xff);
    }
}
