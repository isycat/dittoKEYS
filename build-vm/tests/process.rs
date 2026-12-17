//! This executable doubles as a controlled child process. No QEMU installation,
//! shell, source compilation, or actual guest image is used by these tests.
use build_vm::{Backend, Error, MAX_FRAME, READY, Vm, guest};
use std::{
    env, fs,
    io::{self, Write},
    path::{Path, PathBuf},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

const START: Duration = Duration::from_secs(10);

fn mock(args: &[String]) {
    let value = |flag: &str| args[args.iter().position(|a| a == flag).unwrap() + 1].as_str();
    assert_eq!(value("-nic"), "none");
    assert_eq!(value("-display"), "none");
    assert_eq!(value("-monitor"), "none");
    assert_eq!(value("-serial"), "none");
    assert_eq!(
        value("-drive"),
        "file=root.raw,if=none,id=root,format=raw,readonly=on"
    );
    assert_eq!(value("-chardev"), "stdio,id=link,signal=off,mux=off");
    assert!(
        args.iter()
            .any(|a| a == "virtserialport,chardev=link,name=ditto.build")
    );
    assert!(args.iter().all(|a| !a.contains(",-")
        && !a.contains("hostfwd")
        && !a.contains("fsdev")
        && !a.contains("virtfs")));
    assert!(env::var_os("CARGO_MANIFEST_DIR").is_none());
    let backend = value("-accel");
    let scenario = fs::read_to_string("kernel").unwrap();
    // Holding this lock lets the parent verify shutdown on every return path.
    let guard = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open("lock")
        .unwrap();
    guard.try_lock().unwrap();
    if scenario == "fallback" && backend != "tcg" {
        return;
    }
    if scenario == "bad" {
        io::stdout().write_all(b"NOBOOT").unwrap();
        return;
    }
    if scenario == "stalled" {
        std::thread::sleep(Duration::from_secs(30));
        return;
    }
    if scenario == "snapshot" {
        assert_eq!(value("-incoming"), format!("file:resume-{backend}.bin"));
    } else {
        assert!(!args.iter().any(|a| a == "-incoming"));
    }
    let mut out = io::stdout().lock();
    out.write_all(READY).unwrap();
    out.flush().unwrap();
    if scenario == "blocked" {
        std::thread::sleep(Duration::from_secs(30));
        return;
    }
    while let Some(data) = guest::read_frame(io::stdin().lock()).unwrap() {
        if scenario == "large" {
            out.write_all(&u32::MAX.to_le_bytes()).unwrap();
            out.flush().unwrap();
            return;
        }
        guest::write_frame(&mut out, &data).unwrap();
    }
}

fn released(dir: &Path) {
    let lock = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(dir.join("lock"))
        .unwrap();
    lock.try_lock().expect("orphan VM process");
}

fn run(dir: PathBuf) {
    let preferred = match env::consts::OS {
        "windows" => Backend::Whpx,
        "linux" => Backend::Kvm,
        "macos" => Backend::Hvf,
        _ => return,
    };
    if !matches!(env::consts::ARCH, "aarch64" | "x86_64") {
        return;
    }
    fs::create_dir(&dir).unwrap();
    assert!(matches!(Vm::launch(&dir, START), Err(Error::Missing(_))));
    let exe = dir.join(format!(
        "qemu-system-{}{}",
        env::consts::ARCH,
        env::consts::EXE_SUFFIX
    ));
    fs::copy(env::current_exe().unwrap(), &exe).unwrap();
    fs::create_dir(dir.join("firmware")).unwrap();
    let kernel = dir.join("kernel");
    let scenario = |name: &str| fs::write(&kernel, name).unwrap();
    scenario("normal");
    assert!(matches!(Vm::launch(&dir, START), Err(Error::Missing(_))));
    fs::write(dir.join("root.raw"), []).unwrap();
    assert!(matches!(
        Vm::launch(&dir, START),
        Err(Error::InvalidAsset(_))
    ));
    fs::write(dir.join("root.raw"), [0; 512]).unwrap();
    fs::write(dir.join("lock"), [0]).unwrap();
    {
        let mut vm = Vm::launch(&dir, START).unwrap();
        assert_eq!(vm.backend(), preferred);
        assert!(!vm.resumed());
        assert!(matches!(
            vm.exchange(&vec![0; MAX_FRAME + 1], START),
            Err(Error::TooLarge)
        ));
        for data in [vec![], vec![0, 255, 1, 13, 10, 26], vec![85; MAX_FRAME]] {
            assert_eq!(vm.exchange(&data, START).unwrap(), data);
        }
    }
    released(&dir);
    // The preferred backend would work here. Qualification must still
    // exercise software emulation, without needing a host settings change.
    assert!(matches!(
        Vm::launch_software(&dir, Duration::ZERO),
        Err(Error::Timeout)
    ));
    {
        let mut vm = Vm::launch_software(&dir, START).unwrap();
        assert_eq!(vm.backend(), Backend::Tcg);
        assert_eq!(vm.exchange(b"software", START).unwrap(), b"software");
    }
    released(&dir);
    scenario("fallback");
    let mut vm = Vm::launch(&dir, START).unwrap();
    assert_eq!(vm.backend(), Backend::Tcg);
    vm.shutdown();
    vm.shutdown();
    assert!(matches!(vm.exchange(b"", START), Err(Error::Stopped)));
    released(&dir);
    scenario("snapshot");
    let snapshot = dir.join(format!("resume-{}.bin", preferred.name()));
    fs::write(&snapshot, "state").unwrap();
    let vm = Vm::launch(&dir, START).unwrap();
    assert!(vm.resumed());
    drop(vm);
    released(&dir);
    fs::remove_file(snapshot).unwrap();
    scenario("bad");
    assert!(matches!(Vm::launch(&dir, START), Err(Error::Protocol)));
    released(&dir);
    scenario("stalled");
    assert!(matches!(
        Vm::launch(&dir, Duration::from_millis(350)),
        Err(Error::Timeout)
    ));
    released(&dir);
    scenario("large");
    let mut vm = Vm::launch(&dir, START).unwrap();
    assert!(vm.exchange(b"x", START).is_err());
    released(&dir);
    scenario("blocked");
    let mut vm = Vm::launch(&dir, START).unwrap();
    assert!(matches!(
        vm.exchange(&vec![1; MAX_FRAME], Duration::from_millis(100)),
        Err(Error::Timeout)
    ));
    released(&dir);
    for path in [exe, kernel, dir.join("lock"), dir.join("root.raw")] {
        fs::remove_file(path).unwrap();
    }
    fs::remove_dir(dir.join("firmware")).unwrap();
    fs::remove_dir(dir).unwrap();
    println!("Passed launch, fallback, snapshot, framing, rejection, timeouts and process cleanup");
}

fn main() {
    let args: Vec<_> = env::args().skip(1).collect();
    if args.first().is_some_and(|s| s == "-no-user-config") {
        return mock(&args);
    }
    run(env::temp_dir().join(format!(
        "ditto vm,{}-{}",
        std::process::id(),
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    )));
}
