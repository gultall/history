//! Host regression tests for xHCI slot ownership and gated hub failure
//! containment (R45C-01 and R45C-02).
#[path = "../kernel/src/usb/ownership.rs"]
mod ownership;

use ownership::{
    EnumerateError, EnumerateOutcome, HubFault, HubStepResult, TRB_CHAIN, acquire_and_enumerate,
    run_gated_hub_step, submit_ring,
};
use gultall_core::Error;
use std::cell::RefCell;
use std::rc::Rc;

#[derive(Default)]
struct Trace {
    gate_held: bool,
    fenced: bool,
    hub_disabled: bool,
    events: Vec<&'static str>,
}

struct Gate {
    trace: Rc<RefCell<Trace>>,
}

impl Gate {
    fn acquire(trace: &Rc<RefCell<Trace>>) -> Self {
        let mut t = trace.borrow_mut();
        assert!(!t.gate_held, "gate already held");
        t.gate_held = true;
        t.events.push("gate_acquire");
        Self {
            trace: Rc::clone(trace),
        }
    }
}

impl Drop for Gate {
    fn drop(&mut self) {
        let mut t = self.trace.borrow_mut();
        assert!(t.gate_held, "gate dropped while not held");
        t.gate_held = false;
        t.events.push("gate_release");
    }
}

struct InputGuard {
    trace: Rc<RefCell<Trace>>,
}

impl Drop for InputGuard {
    fn drop(&mut self) {
        let mut t = self.trace.borrow_mut();
        assert!(
            !t.gate_held,
            "input registration dropped while controller gate is still held"
        );
        t.events.push("input_drop");
    }
}

struct HubState {
    input: Option<InputGuard>,
}

#[test]
fn delayed_hub_timeout_settles_before_releasing_gate_for_queued_disk_read() {
    let trace = Rc::new(RefCell::new(Trace::default()));
    let mut hub = HubState {
        input: Some(InputGuard {
            trace: Rc::clone(&trace),
        }),
    };

    let outcome: HubStepResult<()> = run_gated_hub_step(
        Gate::acquire(&trace),
        &mut hub,
        |_, _| false,
        |gate, _| {
            assert!(gate.trace.borrow().gate_held);
            gate.trace
                .borrow_mut()
                .events
                .push("hub_get_status_timeout");
            Err(HubFault::Hub(Error::Timeout))
        },
        |gate, _| {
            let mut t = gate.trace.borrow_mut();
            assert!(t.gate_held, "hub must settle under the original gate");
            t.hub_disabled = true;
            t.events.push("disable_hub_subtree");
            Ok(())
        },
        |gate, _| {
            gate.trace.borrow_mut().fenced = true;
            gate.trace.borrow_mut().events.push("fence_host");
        },
    );

    assert_eq!(outcome, HubStepResult::Stopped(Error::Timeout));
    // Caller drops input registrations only after the gate is released.
    hub.input = None;

    // A queued unrelated disk read can now acquire the gate cleanly.
    {
        let gate = Gate::acquire(&trace);
        assert!(!gate.trace.borrow().fenced);
        gate.trace.borrow_mut().events.push("queued_disk_read");
    }

    let t = trace.borrow();
    assert!(t.hub_disabled);
    assert!(!t.fenced);
    assert_eq!(
        t.events,
        vec![
            "gate_acquire",
            "hub_get_status_timeout",
            "disable_hub_subtree",
            "gate_release",
            "input_drop",
            "gate_acquire",
            "queued_disk_read",
            "gate_release",
        ]
    );
}

#[test]
fn failed_hub_retirement_and_boot_hub_timeout_fence_under_gate() {
    for is_boot_hub in [false, true] {
        let trace = Rc::new(RefCell::new(Trace::default()));
        let mut hub = HubState {
            input: Some(InputGuard {
                trace: Rc::clone(&trace),
            }),
        };

        let outcome: HubStepResult<()> = run_gated_hub_step(
            Gate::acquire(&trace),
            &mut hub,
            |_, _| is_boot_hub,
            |gate, _| {
                gate.trace.borrow_mut().events.push("hub_timeout");
                Err(HubFault::Hub(Error::Timeout))
            },
            |gate, _| {
                assert!(!is_boot_hub, "boot hub must fence directly");
                assert!(gate.trace.borrow().gate_held);
                gate.trace.borrow_mut().events.push("disable_hub_failed");
                Err(Error::Invalid)
            },
            |gate, _| {
                let mut t = gate.trace.borrow_mut();
                assert!(t.gate_held, "host must be fenced before releasing gate");
                t.fenced = true;
                t.events.push("fence_host");
            },
        );

        assert_eq!(outcome, HubStepResult::Stopped(Error::Timeout));
        hub.input = None;

        let t = trace.borrow();
        assert!(t.fenced);
        let fence_pos = t.events.iter().position(|&e| e == "fence_host").unwrap();
        let release_pos = t.events.iter().position(|&e| e == "gate_release").unwrap();
        let drop_pos = t.events.iter().position(|&e| e == "input_drop").unwrap();
        assert!(fence_pos < release_pos);
        assert!(release_pos < drop_pos);
    }
}

#[test]
fn failed_child_disable_slot_fences_controller_even_if_parent_commands_succeed() {
    let trace = Rc::new(RefCell::new(Trace::default()));
    let mut hub = HubState {
        input: Some(InputGuard {
            trace: Rc::clone(&trace),
        }),
    };

    let outcome: HubStepResult<EnumerateOutcome<(u8, ())>> = run_gated_hub_step(
        Gate::acquire(&trace),
        &mut hub,
        |_, _| false,
        |gate, _| {
            let mut host = ();
            acquire_and_enumerate(
                &mut host,
                16,
                |_| Ok((1, 5)),
                |_, slot| {
                    assert_eq!(slot, 5);
                    Err(Error::Invalid)
                },
                |_, slot| {
                    assert_eq!(slot, 5);
                    gate.trace.borrow_mut().events.push("child_disable_failed");
                    Err(Error::Timeout)
                },
            )
            .map_err(HubFault::from)
        },
        |gate, _| {
            // Even though parent command processing would succeed, the
            // controller must be fenced because child slot 5 was not retired.
            gate.trace.borrow_mut().hub_disabled = true;
            gate.trace.borrow_mut().events.push("parent_disable_ok");
            Ok(())
        },
        |gate, error| {
            let mut t = gate.trace.borrow_mut();
            assert!(t.gate_held, "controller must be fenced under original gate");
            assert_eq!(error, Error::Timeout);
            t.fenced = true;
            t.events.push("fence_host");
        },
    );

    assert_eq!(outcome, HubStepResult::Stopped(Error::Timeout));
    hub.input = None;

    let t = trace.borrow();
    assert!(t.fenced);
    assert!(!t.hub_disabled);
    assert_eq!(
        t.events,
        vec![
            "gate_acquire",
            "child_disable_failed",
            "fence_host",
            "gate_release",
            "input_drop",
        ]
    );
}

#[test]
fn ambiguous_enable_slot_completion_fences_controller_under_gate() {
    let cases: [Result<(u32, u8), Error>; 4] = [
        Err(Error::Timeout),
        Ok((4, 0)),  // Unexpected completion code
        Ok((1, 0)),  // Invalid slot ID 0
        Ok((1, 17)), // Out-of-range slot ID (> max_slots)
    ];
    for reply in cases {
        let trace = Rc::new(RefCell::new(Trace::default()));
        let mut hub = HubState { input: None };
        let outcome: HubStepResult<EnumerateOutcome<(u8, ())>> = run_gated_hub_step(
            Gate::acquire(&trace),
            &mut hub,
            |_, _| false,
            |_, _| {
                let mut host = ();
                acquire_and_enumerate(
                    &mut host,
                    16,
                    |_| reply,
                    |_, _| panic!("enumerate must not run on ambiguous Enable Slot"),
                    |_, _| panic!("disable_slot must not run without a valid slot"),
                )
                .map_err(HubFault::from)
            },
            |_, _| panic!("parent disable must not leave controller online"),
            |gate, _| {
                assert!(gate.trace.borrow().gate_held);
                gate.trace.borrow_mut().fenced = true;
            },
        );
        assert!(matches!(outcome, HubStepResult::Stopped(_)));
        assert!(trace.borrow().fenced);
    }
}

#[test]
fn ordinary_child_rejection_releases_slot_and_keeps_hub_and_host_online() {
    let trace = Rc::new(RefCell::new(Trace::default()));
    let mut hub = HubState { input: None };
    let mut disabled = Vec::new();

    let outcome: HubStepResult<EnumerateOutcome<(u8, ())>> = run_gated_hub_step(
        Gate::acquire(&trace),
        &mut hub,
        |_, _| false,
        |_, _| {
            let mut host = ();
            acquire_and_enumerate(
                &mut host,
                16,
                |_| Ok((1, 7)),
                |_, slot| {
                    assert_eq!(slot, 7);
                    Err(Error::Unsupported)
                },
                |_, slot| {
                    disabled.push(slot);
                    Ok(())
                },
            )
            .map_err(HubFault::from)
        },
        |_, _| panic!("ordinary child rejection must not retire the hub"),
        |_, _| panic!("ordinary child rejection must not fence the host"),
    );

    assert_eq!(outcome, HubStepResult::Ok(EnumerateOutcome::Unsupported));
    assert_eq!(disabled, vec![7]);
    assert!(!trace.borrow().fenced);

    // A transient enumeration failure (e.g., Invalid or Timeout) also retires
    // the slot without fencing, and is distinguished from Unsupported so
    // callers can apply bounded retries.
    let mut disabled = Vec::new();
    let outcome: HubStepResult<EnumerateOutcome<(u8, ())>> = run_gated_hub_step(
        Gate::acquire(&trace),
        &mut hub,
        |_, _| false,
        |_, _| {
            let mut host = ();
            acquire_and_enumerate(
                &mut host,
                16,
                |_| Ok((1, 8)),
                |_, slot| {
                    assert_eq!(slot, 8);
                    Err(Error::Invalid)
                },
                |_, slot| {
                    disabled.push(slot);
                    Ok(())
                },
            )
            .map_err(HubFault::from)
        },
        |_, _| panic!("transient failure must not retire the hub"),
        |_, _| panic!("transient failure must not fence the host"),
    );
    assert_eq!(
        outcome,
        HubStepResult::Ok(EnumerateOutcome::Transient(Error::Invalid))
    );
    assert_eq!(EnumerateOutcome::Bound((8u8, ())).bound(), Some((8, ())));
    assert_eq!(EnumerateOutcome::<(u8, ())>::Unsupported.bound(), None);
    assert_eq!(
        EnumerateOutcome::<(u8, ())>::Transient(Error::Invalid).bound(),
        None
    );
    assert_eq!(disabled, vec![8]);
    assert!(!trace.borrow().fenced);
}

#[test]
fn no_slots_and_enumeration_exhaustion_remain_retryable() {
    // Enable Slot completion code 9 (No Slots Available).
    let trace = Rc::new(RefCell::new(Trace::default()));
    let mut hub = HubState { input: None };
    let outcome: HubStepResult<EnumerateOutcome<(u8, ())>> = run_gated_hub_step(
        Gate::acquire(&trace),
        &mut hub,
        |_, _| false,
        |_, _| {
            let mut host = ();
            acquire_and_enumerate(
                &mut host,
                16,
                |_| Ok((9, 0)),
                |_, _| panic!("enumerate must not run when no slots are available"),
                |_, _| panic!("disable_slot must not run when no slot was acquired"),
            )
            .map_err(HubFault::from)
        },
        |_, _| panic!("slot exhaustion must not retire the hub"),
        |_, _| panic!("slot exhaustion must not fence the host"),
    );
    assert_eq!(outcome, HubStepResult::Retry);
    assert!(!trace.borrow().fenced);

    // Exhausted during enumeration with successful Disable Slot cleanup.
    let mut disabled = Vec::new();
    let outcome: HubStepResult<EnumerateOutcome<(u8, ())>> = run_gated_hub_step(
        Gate::acquire(&trace),
        &mut hub,
        |_, _| false,
        |_, _| {
            let mut host = ();
            acquire_and_enumerate(
                &mut host,
                16,
                |_| Ok((1, 9)),
                |_, _| Err(Error::Exhausted),
                |_, slot| {
                    disabled.push(slot);
                    Ok(())
                },
            )
            .map_err(HubFault::from)
        },
        |_, _| panic!("retryable exhaustion must not retire the hub"),
        |_, _| panic!("retryable exhaustion must not fence the host"),
    );
    assert_eq!(outcome, HubStepResult::Retry);
    assert_eq!(disabled, vec![9]);
    assert!(!trace.borrow().fenced);
    assert_eq!(EnumerateError::Exhausted.into_error(), Error::Exhausted);
    assert_eq!(
        HubFault::from(EnumerateError::Hub(Error::Timeout)),
        HubFault::Hub(Error::Timeout)
    );
    assert_eq!(
        EnumerateError::Hub(Error::Timeout).into_error(),
        Error::Timeout
    );

    let gone: HubStepResult<()> = run_gated_hub_step(
        Gate::acquire(&trace),
        &mut hub,
        |_, _| false,
        |_, _| Err(HubFault::Gone),
        |_, _| panic!("gone hub must not disable under service step"),
        |_, _| panic!("gone hub must not fence controller"),
    );
    assert_eq!(gone, HubStepResult::Gone);
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct MockTrb {
    control: u32,
}

fn mock_link(chained: bool) -> MockTrb {
    MockTrb {
        control: (6 << 10) | (u32::from(chained) << 4) | 2,
    }
}

#[test]
fn control_transfer_wrap_clears_link_chain_bit_across_all_alignments() {
    const ENTRIES: usize = 256;
    const SETUP: MockTrb = MockTrb {
        control: (2 << 10) | (1 << 6) | (3 << 16),
    };
    const DATA: MockTrb = MockTrb {
        control: (3 << 10) | (1 << 16) | (1 << 2),
    };
    const STATUS_IN_DATA: MockTrb = MockTrb {
        control: (4 << 10) | (1 << 5),
    };
    const SETUP_NO_DATA: MockTrb = MockTrb {
        control: (2 << 10) | (1 << 6),
    };
    const STATUS_NO_DATA: MockTrb = MockTrb {
        control: (4 << 10) | (1 << 16) | (1 << 5),
    };

    // Exercise Setup/Data/Status crossing the ring Link TRB at every offset
    // that touches index 255 (252: after Status, 253: between Data and Status,
    // 254: between Setup and Data).
    for (start, expected_last, expected_cursor) in [(252, 254, 0), (253, 0, 1), (254, 1, 2)] {
        let mut cursor = start;
        let mut cycle = true;
        let mut writes = Vec::new();
        let last = submit_ring(
            &mut cursor,
            &mut cycle,
            ENTRIES,
            &[SETUP, DATA, STATUS_IN_DATA],
            |trb| trb.control,
            mock_link,
            |index, c, trb| writes.push((index, c, trb)),
        );
        assert_eq!(last, expected_last);
        assert_eq!(cursor, expected_cursor);
        assert!(!cycle, "cycle bit must flip after wrapping");
        // First TRB must be published last so hardware never fetches a partial sequence.
        assert_eq!(writes.last(), Some(&(start, true, SETUP)));
        // Link TRB at 255 must have TC=1, CH=0, and pre-wrap cycle=true.
        let link = writes
            .iter()
            .find(|(index, _, _)| *index == ENTRIES - 1)
            .expect("wrap must write Link TRB at index 255");
        assert!(link.1, "Link TRB must use pre-wrap cycle bit");
        assert_eq!((link.2.control >> 10) & 63, 6, "expected Link TRB type");
        assert_ne!(link.2.control & 2, 0, "Link TRB must set Toggle Cycle");
        assert_eq!(
            link.2.control & TRB_CHAIN,
            0,
            "Link TRB between control stages must clear Chain (start={start})"
        );
        // Any TRB written after index 255 must use the flipped cycle bit.
        for &(index, c, _) in &writes {
            if index < 3 {
                assert!(!c, "wrapped TRB at {index} must use flipped cycle");
            }
        }
    }

    // Exercise 2-TRB control_no_data crossing the Link TRB between Setup and Status.
    let mut cursor = 254;
    let mut cycle = false;
    let mut writes = Vec::new();
    let last = submit_ring(
        &mut cursor,
        &mut cycle,
        ENTRIES,
        &[SETUP_NO_DATA, STATUS_NO_DATA],
        |trb| trb.control,
        mock_link,
        |index, c, trb| writes.push((index, c, trb)),
    );
    assert_eq!(last, 0);
    assert_eq!(cursor, 1);
    assert!(cycle);
    assert_eq!(writes.last(), Some(&(254, false, SETUP_NO_DATA)));
    let link = writes
        .iter()
        .find(|(index, _, _)| *index == ENTRIES - 1)
        .unwrap();
    assert!(!link.1);
    assert_eq!(link.2.control & TRB_CHAIN, 0);
}

#[test]
fn chained_multi_trb_td_preserves_link_chain_bit_and_single_trb_clears_it() {
    const ENTRIES: usize = 256;
    const NORMAL_CHAINED: MockTrb = MockTrb {
        control: (1 << 10) | TRB_CHAIN,
    };
    const NORMAL_LAST: MockTrb = MockTrb {
        control: (1 << 10) | (1 << 5),
    };

    let mut cursor = 254;
    let mut cycle = true;
    let mut writes = Vec::new();
    let last = submit_ring(
        &mut cursor,
        &mut cycle,
        ENTRIES,
        &[NORMAL_CHAINED, NORMAL_LAST],
        |trb| trb.control,
        mock_link,
        |index, c, trb| writes.push((index, c, trb)),
    );
    assert_eq!(last, 0);
    assert_eq!(cursor, 1);
    assert!(!cycle);
    let link = writes
        .iter()
        .find(|(index, _, _)| *index == ENTRIES - 1)
        .unwrap();
    assert_ne!(
        link.2.control & TRB_CHAIN,
        0,
        "Link TRB inside a chained multi-TRB TD must preserve Chain"
    );

    let mut cursor = 254;
    let mut cycle = true;
    let mut writes = Vec::new();
    let last = submit_ring(
        &mut cursor,
        &mut cycle,
        ENTRIES,
        &[NORMAL_LAST],
        |trb| trb.control,
        mock_link,
        |index, c, trb| writes.push((index, c, trb)),
    );
    assert_eq!(last, 254);
    assert_eq!(cursor, 0);
    assert!(!cycle);
    let link = writes
        .iter()
        .find(|(index, _, _)| *index == ENTRIES - 1)
        .unwrap();
    assert_eq!(
        link.2.control & TRB_CHAIN,
        0,
        "Link TRB after a single-TRB TD must clear Chain"
    );
}
