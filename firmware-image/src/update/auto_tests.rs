//! Automatic preparation uses only the in-memory SAM-BA peer.
use super::*;

#[test]
fn export_checks_the_entire_image_and_its_erased_padding() {
    let mut small = image(1100, 0x31);
    small[1099] = 0xff;
    let mut memory = small.clone();
    memory.resize(SECTOR, 0xff);
    memory.extend_from_slice(&[0x72; 256]);
    let mut peer = Peer::new(&memory, SECTOR);
    let id = complete(identify(&mut peer)).unwrap();
    assert_eq!(
        complete(backup_matching(&mut peer, id, &[&small])).unwrap(),
        small
    );
    for offset in [900, 1101, SECTOR - 1] {
        peer.flash[START + offset] ^= 1;
        let bytes = complete(backup_matching(&mut peer, id, &[&small])).unwrap();
        assert!(bytes == peer.flash[START..START + memory.len()]);
        peer.flash[START + offset] ^= 1;
    }
    assert_eq!(peer.writes, 0);
}

#[test]
#[ignore = "requires DITTOKEYS_BUNDLE"]
fn export_after_switching_from_combined_to_single_protocol() {
    extern crate std;
    let root = std::path::PathBuf::from(std::env::var_os("DITTOKEYS_BUNDLE").unwrap());
    let [both, via, native] = ["both", "via", "native"]
        .map(|mode| std::fs::read(root.join(mode).join("isycat.bin")).unwrap());
    let bundled: &[&[u8]] = &[&native, &both, &via];
    for single in [&via, &native] {
        let span = single.len().next_multiple_of(SECTOR);
        assert!(both.len() > span);
        let mut peer = Peer::new(&both, span);
        let id = complete(identify(&mut peer)).unwrap();
        let original = peer.flash.clone();
        let plan = complete(prepare_auto(&mut peer, id, single)).unwrap();
        let record = plan.record().to_vec();
        complete(plan.install(&mut peer, &record, |_| {})).unwrap();
        assert!(peer.flash[START + span..] == original[START + span..]);
        assert!(complete(backup_matching(&mut peer, id, bundled)).unwrap() == *single);
        let mut cold = Peer::new(&[], span);
        cold.flash = peer.flash;
        let id = complete(identify(&mut cold)).unwrap();
        complete(recover(&mut cold, id, &record, |_| {})).unwrap();
        assert!(cold.flash == original);
    }
}

// Keep the owner's readback outside version control. The local fixture is
// the whole application region, without the loader or settings sectors.
#[test]
#[ignore = "requires DITTOKEYS_CTRL_DUMP, DITTOKEYS_BUNDLE and DITTOKEYS_V12"]
fn captured_ctrl_update_fallback_and_cold_restore() {
    extern crate std;
    let dump = std::fs::read(std::env::var_os("DITTOKEYS_CTRL_DUMP").unwrap()).unwrap();
    assert_eq!(dump.len(), APPLICATION.len());
    let root = std::path::PathBuf::from(std::env::var_os("DITTOKEYS_BUNDLE").unwrap());
    let new = std::fs::read(root.join("both/isycat.bin")).unwrap();
    let fallback = std::fs::read(std::env::var_os("DITTOKEYS_V12").unwrap()).unwrap();
    let old_len = dump.iter().rposition(|&b| b != 0xff).unwrap() + 1;
    for (candidate, use_fallback) in [(&new, false), (&fallback, true)] {
        let span = candidate.len().next_multiple_of(SECTOR);
        let mut peer = Peer::owner(&dump, span);
        let id = complete(identify(&mut peer)).unwrap();
        let original = peer.flash.clone();
        assert!(complete(backup(&mut peer, id)).unwrap() == dump[..old_len]);
        // Reproduce the old error when comparing the installed Rust
        // image to QMK v12, then use the actual automatic snapshot.
        assert_eq!(
            complete(prepare(&mut peer, id, &new, &fallback)).err(),
            Some(Error::BackupMismatch(START as u32))
        );
        let plan = if use_fallback {
            complete(prepare_fallback(&mut peer, id, candidate))
        } else {
            complete(prepare_auto(&mut peer, id, candidate))
        }
        .unwrap();
        assert_eq!(peer.writes, 0);
        let record = plan.record().to_vec();
        complete(plan.install(&mut peer, &record, |_| {})).unwrap();
        assert!(complete(backup(&mut peer, id)).unwrap() == *candidate);
        assert!(peer.flash[..START] == original[..START]);
        assert!(peer.flash[peer.end..] == original[peer.end..]);
        let mut cold = Peer::owner(&[], span);
        cold.flash = peer.flash;
        let cold_id = complete(identify(&mut cold)).unwrap();
        complete(recover(&mut cold, cold_id, &record, |_| {})).unwrap();
        assert!(cold.flash == original);
    }
}

#[test]
fn automatic_matches_manual_through_last_mapped_application_byte() {
    let candidate = image(1000, 0x23);
    for (sblk, length) in [(1, 933), (1, 0x38000 - START), (7, 0x24000 - START)] {
        let backup = image(length, 0x41);
        let mut peer = Peer::new(&backup, SECTOR);
        let mut id = complete(identify(&mut peer)).unwrap();
        id.sblk = sblk;
        let manual = complete(prepare(&mut peer, id, &candidate, &backup)).unwrap();
        let auto = complete(prepare_auto(&mut peer, id, &candidate)).unwrap();
        assert!(manual.record() == auto.record());
        assert_eq!(peer.writes, 0);
    }
}

#[test]
fn automatic_rejects_erased_unknown_and_incompatible_images_without_writes() {
    let candidate = image(999, 0x31);
    let mut unknown = image(2000, 0x41);
    unknown[700] ^= 1; // valid vectors, wrong CTRL marker
    let mut invalid = image(2000, 0x41);
    invalid[4] &= !1; // valid markers, invalid reset vector
    for backup in [vec![], unknown, invalid] {
        let mut peer = Peer::new(&backup, SECTOR);
        let id = complete(identify(&mut peer)).unwrap();
        assert_eq!(
            complete(prepare_auto(&mut peer, id, &candidate)).err(),
            Some(Error::Recovery)
        );
        assert_eq!(peer.writes, 0);
    }
    let mut peer = Peer::new(&candidate, SECTOR);
    let id = complete(identify(&mut peer)).unwrap();
    assert_eq!(
        complete(prepare_auto(&mut peer, id, &[])).err(),
        Some(Error::Candidate)
    );
    peer.uid[0] ^= 1;
    assert_eq!(
        complete(prepare_auto(&mut peer, id, &candidate)).err(),
        Some(Error::Device)
    );
    assert_eq!(peer.writes, 0);
}

#[test]
#[ignore = "requires DITTOKEYS_BUNDLE and the owner's DITTOKEYS_V12 backup"]
fn automatic_v12_preserves_exact_backup_and_captures_stale_tail() {
    extern crate std;
    let root = std::path::PathBuf::from(std::env::var_os("DITTOKEYS_BUNDLE").unwrap());
    let backup = std::fs::read(std::env::var_os("DITTOKEYS_V12").unwrap()).unwrap();
    assert!(fingerprint::is_v12(&backup));
    for mode in ["native", "both", "via"] {
        let candidate = std::fs::read(root.join(mode).join("isycat.bin")).unwrap();
        let mut installed = Peer::new(&candidate, SECTOR);
        let id = complete(identify(&mut installed)).unwrap();
        assert_eq!(
            complete(super::backup(&mut installed, id)).unwrap(),
            candidate
        );
        let smaller = image(1000, 0x13);
        let auto = complete(prepare_auto(&mut installed, id, &smaller)).unwrap();
        assert!(!auto.plan.recovery_is_v12());
        let mut interrupted = auto.plan.flash().to_vec();
        interrupted[START..START + SECTOR].fill(0xff);
        let mut restored =
            Simulator::cold_recover(auto.record(), id.uid, id.sblk, &interrupted).unwrap();
        restored.run().unwrap();
        assert!(restored.flash() == auto.plan.flash());
        assert_eq!(installed.writes, 0);

        let mut peer = Peer::new(&backup, candidate.len().next_multiple_of(SECTOR));
        let id = complete(identify(&mut peer)).unwrap();
        let manual = complete(prepare(&mut peer, id, &candidate, &backup)).unwrap();
        let auto = complete(prepare_auto(&mut peer, id, &candidate)).unwrap();
        assert!(auto.plan.recovery_is_v12());
        assert!(manual.record() == auto.record());
        let tail = START + backup.len();
        peer.flash[tail] = 0;
        peer.flash[peer.end - 1] = 0x17;
        assert_eq!(complete(super::backup(&mut peer, id)).unwrap(), backup);
        assert_eq!(
            complete(prepare(&mut peer, id, &candidate, &backup)).err(),
            Some(Error::BackupMismatch(tail as u32))
        );
        let stale = peer.flash.clone();
        let captured = complete(prepare_auto(&mut peer, id, &candidate)).unwrap();
        assert!(captured.plan.recovery_is_v12());
        let record = captured.record().to_vec();
        assert!(record.len() > manual.record().len());
        complete(captured.install(&mut peer, &record, |_| {})).unwrap();
        assert_eq!(
            &peer.flash[START..START + candidate.len()],
            candidate.as_slice()
        );
        let mut cold = Peer::new(&[], peer.end - START);
        cold.flash = peer.flash;
        let cold_id = complete(identify(&mut cold)).unwrap();
        complete(recover(&mut cold, cold_id, &record, |_| {})).unwrap();
        assert_eq!(cold.flash, stale);
        let mut peer = Peer::new(&backup, SECTOR);
        peer.flash[tail - 1] ^= 1;
        assert_eq!(
            complete(prepare_auto(&mut peer, id, &candidate)).err(),
            Some(Error::Recovery)
        );
        assert_eq!(peer.writes, 0);
    }
}

#[test]
fn export_and_preparation_stop_on_conflicting_vector_reads() {
    let current = image(1000, 0x83);
    let alternative = image(1115, 0x34);
    let mut peer = Peer::owner(&current, SECTOR);
    let id = complete(identify(&mut peer)).unwrap();
    for at in [0, 4, START, START + 4] {
        peer.wrong_word = Some(at);
        let error = Error::ReadConflict(at as u32);
        assert_eq!(complete(backup(&mut peer, id)), Err(error));
        assert_eq!(
            complete(prepare_auto(&mut peer, id, &alternative)).err(),
            Some(error)
        );
        assert_eq!(
            complete(prepare_fallback(&mut peer, id, &alternative)).err(),
            Some(error)
        );
        assert_eq!(
            complete(prepare(&mut peer, id, &alternative, &current)).err(),
            Some(error)
        );
    }
    peer.wrong_word = None;
    peer.stale_chunk = true;
    assert_eq!(
        complete(backup(&mut peer, id)),
        Err(Error::ReadConflict(0x4008))
    );
    assert_eq!(peer.writes, 0);
}

#[test]
fn selected_fallback_is_the_new_application() {
    let current = image(1000, 0x83);
    let alternative = image(1115, 0x34);
    let mut peer = Peer::owner(&current, SECTOR);
    let original = peer.flash.clone();
    let id = complete(identify(&mut peer)).unwrap();
    assert_eq!(complete(backup(&mut peer, id)).unwrap(), current);
    let plan = complete(prepare_fallback(&mut peer, id, &alternative)).unwrap();
    let record = plan.record().to_vec();
    assert_eq!(peer.writes, 0);
    complete(plan.install(&mut peer, &record, |_| {})).unwrap();
    assert_eq!(complete(backup(&mut peer, id)).unwrap(), alternative);
    complete(recover(&mut peer, id, &record, |_| {})).unwrap();
    assert_eq!(peer.flash, original);
}

#[test]
#[ignore = "requires DITTOKEYS_BUNDLE and the owner's DITTOKEYS_V12 backup"]
fn explicit_qmk_fallback_and_cold_restore() {
    extern crate std;
    let root = std::path::PathBuf::from(std::env::var_os("DITTOKEYS_BUNDLE").unwrap());
    let v12 = std::fs::read(std::env::var_os("DITTOKEYS_V12").unwrap()).unwrap();
    let current = std::fs::read(root.join("both").join("isycat.bin")).unwrap();
    let span = v12.len().next_multiple_of(SECTOR);
    let mut peer = Peer::owner(&current, span);
    let original = peer.flash.clone();
    let id = complete(identify(&mut peer)).unwrap();
    let mut altered = v12.clone();
    altered[1000] ^= 1;
    assert_eq!(
        complete(prepare_auto(&mut peer, id, &v12)).err(),
        Some(Error::Candidate)
    );
    assert_eq!(
        complete(prepare_fallback(&mut peer, id, &altered)).err(),
        Some(Error::Candidate)
    );
    let plan = complete(prepare_fallback(&mut peer, id, &v12)).unwrap();
    let record = plan.record().to_vec();
    assert_eq!(peer.writes, 0);
    complete(plan.install(&mut peer, &record, |_| {})).unwrap();
    assert_eq!(complete(backup(&mut peer, id)).unwrap(), v12);
    assert_eq!(&peer.flash[peer.end..], &original[peer.end..]);
    let mut cold = Peer::owner(&[], span);
    cold.flash = peer.flash;
    let cold_id = complete(identify(&mut cold)).unwrap();
    complete(recover(&mut cold, cold_id, &record, |_| {})).unwrap();
    assert_eq!(cold.flash, original);
}
