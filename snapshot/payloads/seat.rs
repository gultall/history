#![no_std]
#![no_main]
extern crate gultall_syscall as p;
fn check(value: bool) {
    if !value {
        // SAFETY: qualification assertion has no pointed-to arguments.
        unsafe {
            p::raw(0x1ff, 0, 0, 0);
        }
    }
}
#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    unsafe {
        p::raw(0x1ff, 0, 0, 0);
        p::exit()
    }
}
#[unsafe(no_mangle)]
pub extern "C" fn payload_main(startup: &p::Startup) -> i32 {
    // SAFETY: private resident descriptors/outputs; handles come from startup.
    unsafe {
        check(startup.grant_count == 1);
        let grant = &*(startup.grants as *const p::StartupGrant);
        check(
            grant.kind == p::INPUT_MANAGER
                && grant.rights == (9 | p::INPUT_RAW)
                && grant.handle != 0,
        );
        let manager = startup.grant(0);
        let mut d = p::SeatDesc {
            size: 64,
            version: 1,
            operation: 1,
            handle: manager,
            argument: 0,
            rights: 11,
            output: 0,
            output_bytes: 0,
        };
        let seat = p::seat_control(&d);
        check(seat > 0);
        d.operation = 7;
        d.handle = seat as u64;
        d.rights = 4;
        let sub = p::seat_control(&d);
        check(sub > 0);
        check(p::input_set_leds(sub as u64, 0) == -13);
        let mut info = p::SeatInfo {
            size: 64,
            version: 1,
            seat: 0,
            record_bytes: 0,
            capacity: 0,
            inventory_generation: 0,
            stream_sequence: 0,
            flags: 0,
        };
        check(
            p::seat_get_info(sub as u64, &mut info) == 0
                && info.record_bytes == 40
                && info.flags == 2,
        );
        let mut state = p::SeatState {
            size: 80,
            version: 1,
            entries: 0,
            entry_capacity: 0,
            entry_count: 0,
            inventory_generation: 0,
            stream_sequence: 0,
            aggregate_modifiers: 0,
            flags: 0,
            reserved: 0,
        };
        check(p::seat_sync(sub as u64, &mut state) == 0 && state.entry_count == 0);
        d.operation = 7;
        d.rights = p::SEAT_CONSUME | p::SEAT_OUTPUT;
        check(p::seat_control(&d) == -13);
        d.operation = 1;
        d.handle = manager;
        d.rights = p::SEAT_SUBSCRIBE | p::SEAT_OUTPUT;
        let output_control = p::seat_control(&d);
        check(output_control > 0);
        d.operation = 7;
        d.handle = output_control as u64;
        d.rights = p::SEAT_OUTPUT;
        let output_sub = p::seat_control(&d);
        check(output_sub > 0);
        check(p::input_set_leds(output_sub as u64, p::LED_CAPS | p::LED_NUM) == 0);
        check(p::input_set_leds(output_sub as u64, 4) == -22);
        check(p::handle_close(output_sub as u64) == 0);
        check(p::handle_close(output_control as u64) == 0);
        d.operation = 2;
        check(p::seat_control(&d) == -22);
        check(p::handle_close(seat as u64) == 0);
        check(p::seat_sync(sub as u64, &mut state) == 0);
        check(p::handle_close(sub as u64) == 0);
        let message = b"M12D Rust seat ABI PASS\n";
        check(
            p::console_write(message.as_ptr() as u64, message.len() as u64) == message.len() as i64,
        );
        p::raw(0x152, 0, 0, 0);
    }
    0
}
