#![no_std]
#![no_main]
extern crate gultall_syscall as p;
#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    p::exit_status(1)
}
fn check(value: bool) {
    if !value {
        p::exit_status(1);
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn payload_main(startup: *const p::Startup) -> i32 {
    // SAFETY: the common entry shim validates the kernel-provided, private
    // startup record. Stack descriptors and counted slices remain live through
    // each call; the child receives copies and independently installed handles.
    unsafe {
        let s = &*startup;
        let argv = s.argv as *const u64;
        check(argv.add(s.argc as usize).read() == 0);
        if s.argc == 0 {
            check(s.grant_count == 0);
            return 17;
        }
        if s.argc >= 3 && argument(argv, 1, b"child") {
            check(argument(argv, 0, b"process_probe"));
            if argument(argv, 2, b"strings") {
                check(s.argc == 6 && s.grant_count == 0);
                check(
                    argument(argv, 3, b"")
                        && argument(argv, 4, b"\xff x")
                        && argument(argv, 5, b"\xc3\xa9"),
                );
            } else {
                check(argument(argv, 2, b"many") && s.argc == 520 && s.grant_count == 300);
                let grants = s.grants as *const p::StartupGrant;
                for i in 0..300 {
                    let g = &*grants.add(i);
                    check(g.kind == 1 && g.rights == 6 && g.handle != 0);
                }
                for i in 3..520 {
                    let text = argv.add(i).read() as *const u8;
                    for j in 0..8193 {
                        check(text.add(j).read_volatile() == b'z');
                    }
                    check(text.add(8193).read_volatile() == 0);
                }
            }
            return 17;
        }
        check((*startup).size == 80 && (*startup).version == 3 && (*startup).grant_count == 0);
        check(p::process_spawn(0) == -14 && p::process_wait(0) == -14);
        check(p::power_transition(p::POWER_REBOOT) == -13);
        check(p::power_transition(p::POWER_REMOUNT_ROOT) == -13);
        let mutex = p::mutex_create(&p::MutexDesc {
            size: 32,
            version: 1,
            flags: 0,
            reserved: 0,
        } as *const _ as u64);
        check(mutex > 0);
        let strings: [&[u8]; 3] = [b"process_probe", b"child", b"closed_mutex"];
        let args = strings.map(|s| p::Arg {
            address: s.as_ptr() as u64,
            bytes: s.len() as u64,
        });
        let grants = [p::Attachment {
            handle: mutex as u64,
            rights: 6,
        }];
        let spawn = p::SpawnEnvironmentDesc {
            size: 88,
            version: 2,
            flags: 0,
            path: b"/tests/process_probe".as_ptr() as u64,
            path_bytes: 20,
            arguments: args.as_ptr() as u64,
            argument_count: 3,
            grants: grants.as_ptr() as u64,
            grant_count: 1,
            environment: 0,
            environment_count: 0,
        };
        let h = p::process_spawn(&spawn as *const _ as u64);
        check(h > 0);
        check(p::handle_close(mutex as u64) == 0);
        let mut result = p::WaitResult::default();
        let wait = p::WaitDesc {
            size: 64,
            version: 1,
            flags: 0,
            handles: &h as *const _ as u64,
            count: 1,
            deadline_ns: 0,
            result: &mut result as *mut _ as u64,
            reserved: 0,
        };
        check(p::process_wait(&wait as *const _ as u64) == 0);
        check(
            result.size == 64
                && result.version == 1
                && result.kind == 1
                && result.status == 17
                && result.index == 0
                && result.process_id != 0
                && result.reserved == 0,
        );
        check(p::process_wait(&wait as *const _ as u64) == 0 && p::handle_close(h as u64) == 0);
        let now = p::monotonic_time();
        check(p::monotonic_time() >= now);
        check(p::console_write(b"M12A Rust process ABI PASS\n".as_ptr() as u64, 27) == 27);
        p::raw(0x150, 0, 0, 0);
    }
    0
}

/// # Safety
/// argv and the selected NUL-terminated startup string are child-owned mappings.
unsafe fn argument(argv: *const u64, index: usize, expected: &[u8]) -> bool {
    // SAFETY: the caller validated the startup index and kernel-supplied pointers.
    unsafe {
        let mut text = argv.add(index).read() as *const u8;
        for &byte in expected {
            if text.read_volatile() != byte {
                return false;
            }
            text = text.add(1);
        }
        text.read_volatile() == 0
    }
}
