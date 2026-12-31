//! Hosted Rust integration probe. Run with "two words" in a writable directory.
use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream, ToSocketAddrs, UdpSocket};
use std::os::unix::fs::PermissionsExt;
use std::process::{Command, Stdio};
use std::sync::{Arc, Barrier, Condvar, Mutex};
use std::time::{Duration, Instant, SystemTime};
use std::{env, fs, thread};

fn check_file_permissions(directory: &str, source: &str) -> io::Result<()> {
    fs::set_permissions(source, fs::Permissions::from_mode(0o644))?;
    let file = fs::File::open(source)?;
    let permissions = file.metadata()?.permissions();
    assert_eq!(permissions.mode(), 0o100604);
    fs::set_permissions(source, permissions.clone())?;
    file.set_permissions(permissions)?;

    for mode in [0o4644, 0o640] {
        assert_eq!(
            fs::set_permissions(source, fs::Permissions::from_mode(mode))
                .unwrap_err()
                .kind(),
            io::ErrorKind::Unsupported
        );
        assert_eq!(
            file.set_permissions(fs::Permissions::from_mode(mode))
                .unwrap_err()
                .kind(),
            io::ErrorKind::Unsupported
        );
    }
    assert_eq!(file.metadata()?.permissions().mode(), 0o100604);

    // Copy must finish writing before installing a mode that revokes write access.
    file.set_permissions(fs::Permissions::from_mode(0o444))?;
    let fresh = format!("{directory}/fresh");
    let existing = format!("{directory}/existing");
    fs::write(&existing, b"old destination with trailing bytes")?;
    for target in [fresh, existing] {
        assert_eq!(fs::copy(source, &target)?, 5);
        assert_eq!(fs::read(&target)?, b"hello");
        assert_eq!(fs::metadata(&target)?.permissions().mode(), 0o100404);
        fs::remove_file(target)?;
    }
    Ok(())
}

fn check_copy_access(directory: &str, source: &str, executable: &str) -> io::Result<()> {
    fs::set_permissions(source, fs::Permissions::from_mode(0o604))?;
    let target = format!("{directory}/copy-target");
    for _ in 0..24 {
        fs::write(&target, b"old private contents")?;
        fs::set_permissions(&target, fs::Permissions::from_mode(0o600))?;
        let file = fs::File::open(&target)?;
        let start = Barrier::new(2);
        thread::scope(|scope| -> io::Result<()> {
            let copy = scope.spawn(|| {
                start.wait();
                fs::copy(source, &target)
            });
            start.wait();
            while !copy.is_finished() {
                let metadata = file.metadata()?;
                if metadata.permissions().mode() & 0o004 != 0 {
                    assert_eq!(metadata.len(), 5, "world read during copy");
                    break;
                }
            }
            assert_eq!(copy.join().unwrap()?, 5);
            Ok(())
        })?;
        assert_eq!(fs::read(&target)?, b"hello");
        assert_eq!(file.metadata()?.permissions().mode(), 0o100604);
    }
    fs::remove_file(&target)?;

    // A live executable lease makes truncation fail after the ACL edit.
    fs::copy(executable, &target)?;
    fs::set_permissions(&target, fs::Permissions::from_mode(0o700))?;
    let mut child = Command::new(&target)
        .arg("hold-copy-target")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()?;
    let mut ready = String::new();
    BufReader::new(child.stdout.take().unwrap()).read_line(&mut ready)?;
    assert_eq!(ready, "ready\n");
    // Verify the open succeeds while the lease is held.
    let file = fs::OpenOptions::new().write(true).open(&target)?;
    let error = fs::copy(source, &target).unwrap_err();
    let permissions = file.metadata()?.permissions().mode();
    drop(child.stdin.take());
    assert!(child.wait()?.success());
    assert_eq!(error.raw_os_error(), Some(26)); // ETXTBSY
    assert_eq!(permissions, 0o100700);
    assert_eq!(fs::read(&target)?, fs::read(executable)?);
    fs::remove_file(target)
}

fn main() -> io::Result<()> {
    let args: Vec<_> = env::args().collect();
    if args.get(1).is_some_and(|s| s == "hold-copy-target") {
        println!("ready");
        assert_eq!(io::stdin().read(&mut [0])?, 0);
        return Ok(());
    }
    if args.get(1).is_some_and(|s| s == "child") {
        assert_eq!(args[2], "child argument");
        assert_eq!(env::var("RUST_CHILD").unwrap(), "yes");
        assert_eq!(env::current_dir()?, std::path::Path::new("/tmp"));
        assert_eq!(io::stdin().read(&mut [0])?, 0);
        io::stderr().write_all(&vec![b'e'; 131072])?;
        println!("child output");
        return Ok(());
    }
    assert_eq!(args[1], "two words");
    assert_eq!(env::consts::OS, "gultall");
    assert!(env::var_os("PATH").is_some());
    #[repr(align(128))]
    struct Aligned(u8);
    let aligned = std::hint::black_box(Box::new(Aligned(7)));
    assert_eq!(std::ptr::from_ref(&*aligned).addr() % 128, 0);
    assert_eq!(aligned.0, 7);
    println!("args env");
    let start = Instant::now();
    let wall = SystemTime::now();
    let directory = format!("rust-{}", std::process::id());
    fs::create_dir(&directory)?;
    let path = format!("{directory}/item");
    fs::write(&path, b"hello")?;
    assert_eq!(fs::read(&path)?, b"hello");
    assert_eq!(fs::metadata(&path)?.len(), 5);
    let entries = fs::read_dir(&directory)?.collect::<io::Result<Vec<_>>>()?;
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].file_name(), "item");
    check_file_permissions(&directory, &path)?;
    check_copy_access(&directory, &path, &args[0])?;
    assert_eq!(
        fs::remove_dir_all(&directory).unwrap_err().kind(),
        io::ErrorKind::Unsupported
    );
    assert_eq!(fs::read(&path)?, b"hello");
    fs::remove_file(&path)?;
    fs::remove_dir(directory)?;
    assert_eq!(
        fs::metadata(path).unwrap_err().kind(),
        io::ErrorKind::NotFound
    );
    println!("fs io");
    let pair = Arc::new((Mutex::new(false), Condvar::new()));
    let other = pair.clone();
    let mut ready = pair.0.lock().unwrap();
    let worker = thread::Builder::new().spawn(move || {
        *other.0.lock().unwrap() = true;
        other.1.notify_one();
        42
    })?;
    while !*ready {
        ready = pair.1.wait(ready).unwrap();
    }
    drop(ready);
    assert_eq!(worker.join().unwrap(), 42);
    thread::sleep(Duration::from_millis(5));
    assert!(start.elapsed() >= Duration::from_millis(5));
    assert!(wall > SystemTime::UNIX_EPOCH && SystemTime::now() >= wall);
    println!("thread sync time");
    let output = Command::new("/tests/rust_std")
        .args(["child", "child argument"])
        .current_dir("/tmp")
        .env("RUST_CHILD", "yes")
        .output()?;
    assert!(output.status.success(), "{:?}", output);
    assert_eq!(output.stdout, b"child output\n");
    assert_eq!(output.stderr, vec![b'e'; 131072]);
    assert_eq!(
        Command::new("/missing-rust-program")
            .output()
            .unwrap_err()
            .kind(),
        io::ErrorKind::NotFound
    );
    assert_eq!(
        Command::new("/bin/true")
            .arg("bad\0argument")
            .spawn()
            .unwrap_err()
            .kind(),
        io::ErrorKind::InvalidInput
    );
    assert_eq!(Command::new("false").status()?.code(), Some(1));
    let mut cat = Command::new("cat")
        .env("PATH", "/bin")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()?;
    cat.stdin.take().unwrap().write_all(b"piped")?;
    let echoed = cat.wait_with_output()?;
    assert!(echoed.status.success());
    assert_eq!(echoed.stdout, b"piped");
    println!("process pipes");
    for error in [
        TcpStream::connect("127.0.0.1:1").unwrap_err(),
        TcpListener::bind("127.0.0.1:1").unwrap_err(),
        UdpSocket::bind("127.0.0.1:1").unwrap_err(),
        "example.invalid:1".to_socket_addrs().err().unwrap(),
    ] {
        assert_eq!(error.kind(), io::ErrorKind::Unsupported);
    }
    println!("net unsupported");
    Ok(())
}
