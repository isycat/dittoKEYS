//! Automatic preparation uses only the in-memory SAM-BA peer.
use super::*;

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
fn automatic_v12_preserves_exact_backup_and_checks_erased_tail() {
    extern crate std;
    let root = std::path::PathBuf::from(std::env::var_os("DITTOKEYS_BUNDLE").unwrap());
    let backup = std::fs::read(std::env::var_os("DITTOKEYS_V12").unwrap()).unwrap();
    assert!(fingerprint::is_v12(&backup));
    for mode in ["native", "both", "via"] {
        let candidate = std::fs::read(root.join(mode).join("isycat.bin")).unwrap();
        let mut installed = Peer::new(&candidate, SECTOR);
        let id = complete(identify(&mut installed)).unwrap();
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
        assert_eq!(
            complete(prepare_auto(&mut peer, id, &candidate)).err(),
            Some(Error::BackupMismatch(tail as u32))
        );
        peer.flash[tail] = 0xff;
        peer.flash[tail - 1] ^= 1;
        assert_eq!(
            complete(prepare_auto(&mut peer, id, &candidate)).err(),
            Some(Error::Recovery)
        );
        assert_eq!(peer.writes, 0);
    }
}
