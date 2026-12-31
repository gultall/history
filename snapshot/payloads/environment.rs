#![no_std]
#![no_main]
extern crate gultall_syscall as p;
#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    p::exit_status(98)
}
fn check(v: bool) {
    if !v {
        p::exit_status(99);
    }
}
unsafe fn ctl(op: u64, value: u64) -> u64 {
    // SAFETY: qualification hook, no user pointers.
    unsafe { p::raw(0x150, op, value, 0) as u64 }
}
unsafe fn completed(h: u64) {
    let mut r = p::WaitResult::default();
    let d = p::WaitDesc {
        size: 64,
        version: 1,
        flags: 0,
        handles: &h as *const _ as u64,
        count: 1,
        deadline_ns: 0,
        result: &mut r as *mut _ as u64,
        reserved: 0,
    };
    // SAFETY: private resident descriptor/output, live completion handle.
    unsafe {
        check(p::process_wait(&d as *const _ as u64) == 0 && r.kind == 1 && r.status == 17);
        check(p::handle_close(h) == 0);
    }
}
const POPULATION: usize = 512;
const fn entries() -> [[u8; 36]; POPULATION] {
    let mut all = [[b'a'; 36]; POPULATION];
    let mut i = 0;
    while i < POPULATION {
        let name = i * 137 % POPULATION;
        all[i][29] = b'0' + (name / 100) as u8;
        all[i][30] = b'0' + (name / 10 % 10) as u8;
        all[i][31] = b'0' + (name % 10) as u8;
        all[i][32] = b'=';
        all[i][33] = 0xff;
        all[i][34] = b'=';
        all[i][35] = 0;
        i += 1;
    }
    all
}
static ENTRIES: [[u8; 36]; POPULATION] = entries();

fn sample(count: usize, sort: usize, lookup: usize) {
    use core::fmt::Write;
    struct Console;
    impl Write for Console {
        fn write_str(&mut self, text: &str) -> core::fmt::Result {
            // SAFETY: immutable counted bytes pinned through synchronous output.
            let n = unsafe { p::console_write(text.as_ptr() as u64, text.len() as u64) };
            if n == text.len() as i64 {
                Ok(())
            } else {
                Err(core::fmt::Error)
            }
        }
    }
    check(
        writeln!(
            Console,
            "M31D Rust entries={count} import-comparisons={sort} lookup-comparisons={lookup}"
        )
        .is_ok(),
    );
}

unsafe fn indexed_runtime() {
    const DESCRIPTORS: u64 = 8192;
    // SAFETY: new private RW mapping for the initialized descriptor array.
    let address = unsafe { p::allocate(0, DESCRIPTORS, 3) };
    check(address > 0);
    let pointer = address as *mut &[u8];
    for (index, entry) in ENTRIES.iter().enumerate() {
        // SAFETY: 512 disjoint pairs within the 8192-byte aligned mapping.
        unsafe { pointer.add(index).write(&entry[..35]) };
    }
    {
        // SAFETY: all 512 pairs were initialized and pin static input strings.
        let descriptors = unsafe { core::slice::from_raw_parts_mut(pointer, POPULATION) };
        let mut env = p::Environment::new();
        let mut missing = [b'a'; 32];
        missing[29..].copy_from_slice(b"999");
        for n in [16usize, 64, 256, POPULATION] {
            let mut sort = 0;
            check(env.measured_import(&descriptors[..n], &mut sort).is_ok());
            let mut lookup = 0;
            check(
                env.measured_get(&descriptors[n - 1][..32], &mut lookup) == Ok(Some(&b"\xff="[..])),
            );
            check(env.measured_get(&missing, &mut lookup) == Ok(None));
            let bits = (usize::BITS - n.leading_zeros()) as usize;
            check((2..=2 * (bits + 1)).contains(&lookup));
            check((n - 1..=4 * n * bits).contains(&sort));
            sample(n, sort, lookup);
        }
        descriptors[POPULATION - 1] = descriptors[0];
        check(env.import(descriptors) == Err(-22));
        check(env.len() == POPULATION);
        descriptors[POPULATION - 1] = &ENTRIES[POPULATION - 1][..35];

        // SAFETY: qualification hooks inspect exact backing after each rollback.
        unsafe {
            ctl(3, 0);
            for site in 0.. {
                ctl(1, site);
                let result = env.import(&descriptors[..256]);
                ctl(2, 0);
                if result.is_ok() {
                    break;
                }
                check(result == Err(-12) && env.len() == POPULATION);
                ctl(4, 0);
            }
        }
        check(env.len() == 256);
    }
    let addresses = address as *mut u64;
    for (index, entry) in ENTRIES.iter().enumerate() {
        // SAFETY: counted descriptor borrows ended; these initialized address
        // entries and their null sentinel fit in the same private mapping.
        unsafe { addresses.add(index).write(entry.as_ptr() as u64) };
    }
    // SAFETY: the mapping has 8192 bytes and the sentinel is word 512.
    unsafe { addresses.add(POPULATION).write(0) };
    let argv = [0u64];
    let startup = p::StartupEnvironment {
        base: p::Startup {
            size: 80,
            version: 3,
            flags: 0,
            argc: 0,
            argv: argv.as_ptr() as u64,
            grant_count: 0,
            grants: 0,
            reserved: 0,
        },
        environment_count: POPULATION as u64,
        envp: address as u64,
    };
    {
        let mut env = p::Environment::new();
        check(env.set(b"KEEP", b"old").is_ok());
        // SAFETY: the descriptor, address array and all strings stay mapped
        // throughout import. The qualification hooks have no pointer inputs.
        unsafe {
            ctl(3, 0);
            for site in 0.. {
                ctl(1, site);
                let result = env.from_startup(&startup.base);
                ctl(2, 0);
                if result.is_ok() {
                    break;
                }
                check(result == Err(-12) && env.get(b"KEEP") == Ok(Some(&b"old"[..])));
                ctl(4, 0);
            }
        }
        check(env.len() == POPULATION);
        check(env.entries().eq(ENTRIES.iter().map(|entry| &entry[..35])));
    }
    // SAFETY: this exact mapping has no remaining borrows.
    check(unsafe { p::release(address as u64, DESCRIPTORS) } == 0);
}

extern "C" fn independent(value: u64) -> ! {
    let mut env = p::Environment::new();
    let value = [value as u8];
    for entry in &ENTRIES[..32] {
        check(env.set(&entry[..32], &value).is_ok());
    }
    for entry in &ENTRIES[..32] {
        check(env.get(&entry[..32]) == Ok(Some(value.as_slice())));
    }
    env.clear();
    // SAFETY: this worker has released its private environment.
    unsafe { p::thread_exit(0) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn payload_main(startup: &p::Startup) -> i32 {
    // SAFETY: common entry validates private kernel startup; all raw calls below
    // borrow resident private buffers/handles through return without remapping.
    unsafe {
        let mut env = p::Environment::new();
        check(env.from_startup(startup).is_ok());
        let argv = core::slice::from_raw_parts(startup.argv as *const u64, startup.argc as usize);
        if argv.len() == 2 && *(argv[0] as *const u8) == b'e' {
            ctl(5, 0);
            check(env.len() == 1 && env.get(b"ONLY") == Ok(Some(&b"replacement"[..])));
            check(env.set(b"ONLY", b"child").is_ok());
            return 17;
        }
        check(env.is_empty() && startup.version == 3);
        check(env.set(b"A", b"").is_ok() && env.get(b"A") == Ok(Some(&b""[..])));
        check(env.get(b"ABSENT") == Ok(None));
        check(env.set(b"A", b"old").is_ok());
        check(env.set(b"B", b"\xff==").is_ok());
        check(env.set(b"A", b"new").is_ok());
        check(env.entries().eq([&b"A=new"[..], &b"B=\xff=="[..]]));
        check(env.set(b"bad-name", b"x") == Err(-22));
        check(env.set(b"A", b"x\0") == Err(-22));
        check(env.import(&[b"X=x", b"X=y"]) == Err(-22));
        check(env.get(b"A") == Ok(Some(&b"new"[..])));
        ctl(1, 0);
        check(env.remove(b"A") == Err(-12));
        ctl(2, 0);
        check(env.get(b"A") == Ok(Some(&b"new"[..])));
        ctl(1, 0);
        check(env.import(&[b"NEW=value"]) == Err(-12));
        ctl(2, 0);
        check(env.get(b"A") == Ok(Some(&b"new"[..])));
        check(env.remove(b"B") == Ok(()) && env.remove(b"missing") == Ok(()));
        // All eager VM funding failures preserve the instance and recover exactly.
        static VALUE: [u8; 8193] = [b'v'; 8193];
        ctl(2, 0);
        ctl(3, 0);
        let mut site = 0;
        loop {
            ctl(1, site);
            let result = env.set(b"LONG", &VALUE);
            ctl(2, 0);
            if result.is_ok() {
                break;
            }
            check(result == Err(-12));
            check(env.get(b"A") == Ok(Some(&b"new"[..])));
            ctl(4, 0);
            site += 1;
        }
        check(site > 2);
        env.clear();
        check(env.import(&[b"ONLY=replacement"]).is_ok());
        let args = [
            p::Arg {
                address: b"environment".as_ptr() as u64,
                bytes: 11,
            },
            p::Arg {
                address: b"replace".as_ptr() as u64,
                bytes: 7,
            },
        ];
        let h = env.spawn(b"/tests/environment_probe", &args, &[]).unwrap();
        completed(h);
        let h = env.spawn(b"/tests/environment_rust", &args, &[]).unwrap();
        completed(h);
        env.clear();
        check(env.is_empty());
        indexed_runtime();
        let mut workers = [0; 2];
        for (index, handle) in workers.iter_mut().enumerate() {
            let call = p::ThreadDesc {
                size: 48,
                version: 1,
                flags: 0,
                entry: independent as *const () as u64,
                argument: index as u64 + 1,
                stack_bytes: 4096,
            };
            let worker = p::thread_create(&call as *const _ as u64);
            check(worker > 0);
            *handle = worker as u64;
        }
        for handle in workers {
            check(p::thread_join(handle) == 0);
            check(p::handle_close(handle) == 0);
        }
        let message = b"M13B Rust runtime/import/spawn/rollback PASS\n";
        check(
            p::console_write(message.as_ptr() as u64, message.len() as u64) == message.len() as i64,
        );
        ctl(0, 0);
    }
    0
}
