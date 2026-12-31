/* R12D-01: deterministic production-boundary schedules. Each wait has an
 * observed kernel boundary; a registration counter alone is not a schedule. */
struct window_work {
    uint64_t h, source, stage, action;
    int64_t result;
};
THREAD_ENTRY(window_reader) {
    struct window_work *w = (void *)argument;
    gultall_raw(0x152, 11, w->stage | (w->action << 32), w->source);
    gultall_input_event e;
    w->result = read_one(w->h, &e);
    return 0;
}
struct binding_work {
    uint64_t seat, source, stage, operation, armed;
    int64_t result;
};
THREAD_ENTRY(binding_thread) {
    struct binding_work *w = (void *)argument;
    gultall_raw(0x14e, 8, w->stage, 0);
    __atomic_store_n(&w->armed, 1, __ATOMIC_RELEASE);
    if (w->operation == 0) w->result = gultall_seat_bind(w->seat, w->source);
    else if (w->operation == 1) w->result = gultall_seat_unbind(w->seat, w->source);
    else w->result = gultall_handle_close(w->seat);
    return 0;
}
static void barrier_ready(uint64_t *armed) {
    while (!__atomic_load_n(armed, __ATOMIC_ACQUIRE)) pause_cpu();
    gultall_raw(0x14e, 9, 0, 0);
}
static void barrier_join(uint64_t th) {
    gultall_raw(0x14e, 10, 0, 0);
    check(gultall_thread_join(th) == 0);
    check(gultall_handle_close(th) == 0);
}
struct sync_waiter { uint64_t go, h; };
THREAD_ENTRY(sync_without_barrier) {
    struct sync_waiter *w = (void *)argument;
    while (!__atomic_load_n(&w->go, __ATOMIC_ACQUIRE)) pause_cpu();
    gultall_seat_entry entries[2];
    sync_seat(w->h, entries, 2);
    return 0;
}
static int64_t spawn_variant(uint64_t h, uint64_t rights, const char *mode) {
    gultall_attachment grant = {h, rights};
    gultall_arg args[] = {{PTR("seat_probe"), 10}, {PTR(mode), 1}};
    gultall_spawn_environment_desc d={88,2, 0, PTR("/tests/seat_probe"), 17,
                         PTR(args), 2, PTR(&grant), 1,0,0};
    return gultall_process_spawn(PTR(&d));
}
static void wait_child(uint64_t h) {
    gultall_wait_result result = {0};
    gultall_wait_desc d = {64, 1, 0, PTR(&h), 1, 0, PTR(&result), 0};
    check(gultall_process_wait(PTR(&d)) == 0);
    check(result.kind == 1 && result.status == 0);
    check(gultall_handle_close(h) == 0);
}
static void seat_grant_races(uint64_t manager, uint64_t raw, uint64_t source) {
    int64_t management_child = spawn_variant(manager, 1, "4");
    check(management_child > 0);
    wait_child(management_child);
    check(spawn_variant(manager, 16, "4") == -13);
    uint64_t seat = gultall_seat_create(manager, 11);
    int64_t control_child = spawn_variant(seat, 2, "5");
    check(control_child > 0);
    wait_child(control_child);
    check(spawn_variant(seat, 4, "5") == -13);
    uint64_t restricted = gultall_seat_create(manager, 3);
    check(restricted > 0 && spawn_variant(restricted, 0, "5") == -13);
    gultall_handle_close(restricted);
    SAY("M12D manager/control reduced startup grants PASS delegation-denial=1\n");
    check(gultall_seat_bind(seat, raw) == 0);
    gultall_seat_entry entries[2];
    gultall_input_event e;
    /* An authorized parent retains an old partially consumed subscription while
     * a fresh replacement child establishes an independent boundary. This is a
     * production-API lifetime fixture, separate from the actual init respawn. */
    uint64_t old = gultall_seat_subscribe(seat, 12);
    sync_seat(old, entries, 2);
    post(raw, 2, 30, 1);
    check(read_one(old, &e) == 40 && e.type == 1);
    for (unsigned overflow = 0; overflow < 2; overflow++) {
        uint64_t sub = gultall_seat_subscribe(seat, 12);
        check(sub > 0);
        post(raw, overflow ? 64 : 2, 30, 1);
        if (overflow) post(raw, 2, 30, 0);
        check(read_one(sub, &e) == -75);
        int64_t queued = gultall_raw(0x152, 2, sub, 0);
        int64_t generation = gultall_raw(0x152, 27, sub, 0);
        gultall_raw(0x152, 17, 0, 0);
        int64_t child = spawn_variant(sub, 4, "2");
        check(child > 0);
        gultall_raw(0x152, 20, 0, 0); /* child reached its pre-consumption gate */
        check(gultall_raw(0x152, 2, sub, 0) == queued);
        check(gultall_raw(0x152, 27, sub, 0) == generation);
        check(read_one(sub, &e) == -75);
        if (overflow) {
            post(raw, 2, 30, 0);
            check(gultall_raw(0x152, 2, sub, 0) == queued);
            check(gultall_raw(0x152, 27, sub, 0) > generation);
        }
        gultall_raw(0x152, 19, 0, 0);
        wait_child(child);
        check(gultall_raw(0x152, 2, sub, 0) == 0);
        post(raw, 2, 30, 0);
        report(sub, source, 0);
        if (!overflow) {
            check(read_one(old, &e) == 40 && e.type == 0);
            check(gultall_raw(0x152, 2, old, 0) == 4);
        }
        gultall_handle_close(sub);
    }
    gultall_handle_close(old);
    SAY("M12D delayed child UNSYNCHRONIZED/OVERFLOWED grant PASS retained-old=1 independent-boundary=1\n");
    uint64_t sub = gultall_seat_subscribe(seat, 12);
    for (uint64_t n = 0;; n++) {
        gultall_raw(0x150, 3, 0, 0);
        gultall_raw(0x150, 1, n, 0);
        int64_t child = spawn_variant(sub, 4, "3");
        gultall_raw(0x150, 2, 0, 0);
        if (child > 0) wait_child(child);
        else check(child == -12);
        gultall_raw(0x150, 4, 0, 0);
        if (child > 0) break;
    }
    gultall_handle_close(sub);
    gultall_handle_close(seat);
    SAY("M12D seat grant spawn allocation rollback PASS exact=1\n");
}
static void removal_races(uint64_t manager) {
    gultall_seat_entry entries[2];
    gultall_input_event e;
    for (uint64_t stage = 3; stage <= 12; stage += 9) {
        uint64_t seat = gultall_seat_create(manager, 11);
        uint64_t source = gultall_raw(0x152, 24, seat, 0);
        gultall_raw(0x152, 26, seat, source);
        uint64_t sub = gultall_seat_subscribe(seat, 4);
        check(sync_seat(sub, entries, 2).aggregate_modifiers == 1);
        struct sync_work w = {.h=sub, .stage=stage};
        uint64_t th = spawn(sync_thread_entry, PTR(&w));
        barrier_ready(&w.armed);
        gultall_raw(0x152, 25, seat, source);
        barrier_join(th);
        check(w.result == (stage == 3 ? -11 : 0));
        check(read_one(sub, &e) == -75);
        gultall_seat_state s = sync_seat(sub, entries, 2);
        check(s.entry_count == 0 && !s.aggregate_modifiers);
        gultall_handle_close(sub);
        gultall_handle_close(seat);
    }
    SAY("M12D deterministic removal SYNC commit PASS winners=2 withdrawn-state=1\n");
}
static void records(uint64_t sub, uint64_t source, unsigned count) {
    uint64_t sequence = 0;
    for (unsigned i = 0; i < count; i++) {
        gultall_input_event e;
        check(read_one(sub, &e) == 40 && e.source == source);
        if (!i) sequence = e.sequence;
        check(e.sequence == sequence && e.type == (i + 1 == count ? 0 : 1));
    }
}
THREAD_ENTRY(sync_cancel_thread) {
    struct sync_work *w = (void *)argument;
    w->state = (gultall_seat_state){.size=80, .version=1,
                               .entries=PTR(w->entries), .entry_capacity=2};
    gultall_raw(0x152, 11, w->stage | (2ULL << 32), 0);
    w->result = gultall_seat_sync(w->h, &w->state);
    return 0;
}
static void loss_races(uint64_t manager, uint64_t raw, uint64_t source) {
    uint64_t second = open_key("/dev/keyboard1", 41);
    gultall_input_info info = {.size=64, .version=1};
    check(gultall_input_get_info(second, &info) == 0);
    uint64_t seat = gultall_seat_create(manager, 11);
    check(gultall_seat_bind(seat, raw) == 0 && gultall_seat_bind(seat, second) == 0);
    uint64_t sub = gultall_seat_subscribe(seat, 4);
    uint64_t fast = gultall_seat_subscribe(seat, 4);
    gultall_seat_entry entries[2];
    gultall_input_event e;
    sync_seat(sub, entries, 2);
    sync_seat(fast, entries, 2);
    post(raw, 50, 30, 1);
    records(fast, source, 50);
    int64_t old = gultall_raw(0x152, 28, sub, 0);
    post(second, 20, 30, 0);
    check(gultall_raw(0x152, 2, sub, 0) == 50);
    check(gultall_raw(0x152, 28, sub, 0) == old);
    records(fast, info.source, 20);
    int64_t generation = gultall_raw(0x152, 27, sub, 0);
    for (unsigned i = 0; i < 3; i++) check(read_one(sub, &e) == -75);
    post(raw, 2, 30, 0); /* fitting input does not clear old loss */
    records(fast, source, 2);
    check(gultall_raw(0x152, 2, sub, 0) == 52);
    check(gultall_raw(0x152, 27, sub, 0) == generation);
    check(read_one(sub, &e) == -75);
    struct sync_work w = {.h=sub};
    uint64_t th = spawn(sync_thread_entry, PTR(&w));
    barrier_ready(&w.armed);
    post(second, 64, 30, 1); /* new loss while already OVERFLOWED, from B */
    barrier_join(th);
    check(w.result == -11 && gultall_raw(0x152, 2, sub, 0) == 52);
    records(fast, info.source, 64);
    sync_seat(sub, entries, 2);
    post(raw, 64, 30, 1); /* exact-fit report including its terminator */
    records(sub, source, 64);
    records(fast, source, 64);
    for (uint64_t stage = 4; stage <= 5; stage++) {
        post(raw, 2, 30, 0);
        struct read_work rw = {.h=sub, .stage=stage};
        th = spawn(read_thread_entry, PTR(&rw));
        barrier_ready(&rw.armed);
        post(second, 64, 30, 1);
        barrier_join(th);
        check(rw.result == (stage == 4 ? -75 : 40));
        check(read_one(sub, &e) == -75);
        check(gultall_raw(0x152, 2, sub, 0) == (stage == 4 ? 2 : 1));
        sync_seat(sub, entries, 2);
    }
    SAY("M12D whole-report independent loss/exact-fit/prefix PASS repeated-loss-during-SYNC=1 second-source=1\n");
    for (uint64_t stage = 6; stage <= 7; stage++) {
        sync_seat(sub, entries, 2);
        post(raw, 2, 30, 0);
        struct sync_work cancelled = {.h=sub, .stage=stage};
        th = spawn(sync_cancel_thread_entry, PTR(&cancelled));
        check(gultall_thread_join(th) == 0);
        check(cancelled.result == (stage == 6 ? -125 : 0));
        check(gultall_raw(0x152, 2, sub, 0) == (stage == 6 ? 2 : 0));
        gultall_handle_close(th);
        gultall_raw(0x152, 14, sub, 0);
    }
    SAY("M12D deterministic SYNC cancellation commit PASS winners=2 preserved-position=1\n");
    gultall_handle_close(sub);
    gultall_handle_close(fast);
    gultall_handle_close(seat);
    gultall_handle_close(second);
}
static void seat_races(uint64_t manager) {
    uint64_t raw = open_key("/dev/keyboard0", 41);
    gultall_input_info info = {.size=64, .version=1};
    check(gultall_input_get_info(raw, &info) == 0);
    gultall_seat_entry entries[2];
    gultall_input_event e;

    uint64_t invalid_seat = gultall_seat_create(manager, 11);
    uint64_t invalid_sub = gultall_seat_subscribe(invalid_seat, 4);
    gultall_seat_desc bad = {63, 1, 1, manager, 0, 0, 0, 0};
    check(gultall_seat_control(&bad) == -22);
    bad.size = 64; bad.output = 1;
    check(gultall_seat_control(&bad) == -22);
    bad.output = 0; bad.argument = 1;
    check(gultall_seat_control(&bad) == -22);
    bad.argument = 0; bad.handle = 0;
    check(gultall_seat_control(&bad) == -9);
    check(gultall_raw(42, 0xdead000, 0, 0) == -14);
    check(gultall_ioctl(invalid_sub, 0xffff, 0) == -25);
    check(gultall_ioctl(invalid_sub, 0x200, 0xdead000) == -14);
    gultall_fs_io_desc bad_read = {56, 1, 8, invalid_sub, PTR(&e), 40, 0};
    check(gultall_fs_read(PTR(&bad_read)) == -95);
    bad_read.flags = 0; bad_read.offset = 1;
    check(gultall_fs_read(PTR(&bad_read)) == -22);
    bad_read.offset = 0; bad_read.bytes = 41;
    check(gultall_fs_read(PTR(&bad_read)) == -22);
    gultall_seat_state bad_sync = {.size=80, .version=1, .entry_capacity=UINT64_MAX};
    check(gultall_seat_sync(invalid_sub, &bad_sync) == -22);
    gultall_handle_close(invalid_sub);
    gultall_handle_close(invalid_seat);
    SAY("M12D malformed seat descriptors/ranges/ioctls PASS\n");

    /* Before predicate, after linkage before trap, and observed BLOCKED.
     * The one-shot action runs inline only outside the queue condition. */
    for (uint64_t action = 1; action <= 4; action++) {
        for (uint64_t schedule = 0; schedule < (action == 2 ? 4 : 3); schedule++) {
            uint64_t seat = gultall_seat_create(manager, 11);
            check(seat > 0 && gultall_seat_bind(seat, raw) == 0);
            uint64_t sub = gultall_seat_subscribe(seat, 4);
            check(sub > 0);
            sync_seat(sub, entries, 2);
            if (action == 4) {
                post(raw, 2, 30, 1);
                gultall_raw(0x152, 22, sub, 0);
            }
            struct window_work w = {sub, raw, schedule == 0 ? 1 : 3, action, 0};
            /* Cancellation immediately before prepare exercises the exact
             * cancellation check added to the common park helper. */
            if (action == 2 && schedule == 1) w.stage = 2;
            if (schedule == 2) w.stage = 0;
            uint64_t th = spawn(window_reader_entry, PTR(&w));
            if (schedule == 2) {
                gultall_raw(0x152, 13, sub, 0);
                if (action == 3) gultall_raw(0x152, 7, sub, 0);
                if (action == 4) gultall_raw(0x152, 23, 0, 0);
                else if (action == 2) {
                    /* The kernel fixture cancels the condition-pinned waiter. */
                    gultall_raw(0x152, 15, sub, 0);
                } else post(raw, 2, 30, 1);
            }
            int64_t expected = (action == 1 || action == 4) ? 40 : action == 2 ? -125 : -19;
            check(gultall_thread_join(th) == 0);
            int64_t result = w.result;
            gultall_raw(0x152, 16, (action << 32) | schedule, result);
            check(result == expected);
            check(gultall_raw(0x152, 12, 0, 0) == (schedule == 0 ? 0 : 1));
            check(gultall_handle_close(th) == 0);
            check(gultall_raw(0x152, 14, sub, 0) == 0);
            check(gultall_handle_close(sub) == 0);
            check(gultall_handle_close(seat) == 0);
        }
    }
    SAY("M12D deterministic wait report/release/terminal/cancellation PASS schedules=13 exact-publications=1\n");

    /* Cancellation before and after a real READ record commit. */
    for (uint64_t stage = 4; stage <= 5; stage++) {
        uint64_t seat = gultall_seat_create(manager, 11);
        check(gultall_seat_bind(seat, raw) == 0);
        uint64_t sub = gultall_seat_subscribe(seat, 4);
        sync_seat(sub, entries, 2);
        post(raw, 2, 30, 0);
        struct window_work w = {sub, raw, stage, 2, 0};
        uint64_t th = spawn(window_reader_entry, PTR(&w));
        check(gultall_thread_join(th) == 0);
        check(w.result == (stage == 4 ? -125 : 40));
        gultall_handle_close(th);
        check(gultall_raw(0x152, 2, sub, 0) == (stage == 4 ? 2 : 1));
        gultall_raw(0x152, 14, sub, 0);
        gultall_handle_close(sub);
        gultall_handle_close(seat);
    }
    SAY("M12D deterministic read cancellation commit PASS winners=2\n");

    /* Two competing seats, with each assignment winner forced. A source held
     * before the binding open must be captured without replay. */
    post(raw, 2, 42, 1);
    uint64_t binding_open = open_key("/dev/keyboard0", 41);
    for (uint64_t stage = 20; stage <= 21; stage++) {
        uint64_t first = gultall_seat_create(manager, 11);
        uint64_t second = gultall_seat_create(manager, 11);
        struct binding_work w = {first, binding_open, stage, 0, 0, 0};
        uint64_t th = spawn(binding_thread_entry, PTR(&w));
        barrier_ready(&w.armed);
        int64_t rival = gultall_seat_bind(second, binding_open);
        check(rival == (stage == 20 ? 0 : -16));
        barrier_join(th);
        check(w.result == (stage == 20 ? -16 : 0));
        uint64_t winner = stage == 20 ? second : first;
        uint64_t sub = gultall_seat_subscribe(winner, 4);
        gultall_seat_state s = sync_seat(sub, entries, 2);
        check(s.entry_count == 1 && s.aggregate_modifiers == 1);
        check(entries[0].keys[42/8] & (1u << (42%8)));
        check(gultall_raw(0x152, 2, sub, 0) == 0);
        gultall_handle_close(sub);
        gultall_handle_close(first);
        gultall_handle_close(second);
    }
    gultall_handle_close(binding_open);
    SAY("M12D deterministic competing binding PASS winners=2 held-before-open=1\n");

    /* Report release before capture or after publication. The latter must
     * route to an already registered subscriber, not disappear into a later SYNC. */
    for (uint64_t stage = 20; stage <= 21; stage++) {
        post(raw, 2, 42, 1);
        uint64_t seat = gultall_seat_create(manager, 11);
        uint64_t sub = gultall_seat_subscribe(seat, 4);
        sync_seat(sub, entries, 2);
        struct binding_work w = {seat, raw, stage, 0, 0, 0};
        uint64_t th = spawn(binding_thread_entry, PTR(&w));
        barrier_ready(&w.armed);
        if (stage == 21) {
            gultall_seat_state s = sync_seat(sub, entries, 2);
            check(s.entry_count == 1 && s.aggregate_modifiers == 1);
            check(entries[0].sequence == (uint64_t)gultall_raw(0x152, 21, raw, 0));
            post(raw, 2, 42, 0);
            check(read_one(sub, &e) == 40 && e.code == 42 && e.value == 0);
            check(e.sequence == s.stream_sequence + 1 && !e.modifiers);
            check(read_one(sub, &e) == 40 && e.type == 0);
        } else post(raw, 2, 42, 0);
        barrier_join(th);
        check(w.result == 0);
        gultall_seat_state s = sync_seat(sub, entries, 2);
        check(s.entry_count == 1 && !s.aggregate_modifiers);
        check(entries[0].sequence == (uint64_t)gultall_raw(0x152, 21, raw, 0));
        check(gultall_raw(0x152, 2, sub, 0) == 0);
        gultall_handle_close(sub);
        gultall_handle_close(seat);
    }
    SAY("M12D deterministic report binding boundary PASS winners=2 exact-sequence=1 routed-suffix=1\n");

    /* Input before UNBIND commits remains readable; input after unlink cannot
     * enter the detached seat. Rebinding captures exactly the observed source. */
    for (uint64_t stage = 22; stage <= 23; stage++) {
        post(raw, 2, 42, 1);
        uint64_t owner = gultall_seat_create(manager, 11);
        check(gultall_seat_bind(owner, raw) == 0);
        uint64_t reader = gultall_seat_subscribe(owner, 4);
        sync_seat(reader, entries, 2);
        struct binding_work w = {owner, info.source, stage, 1, 0, 0};
        uint64_t th = spawn(binding_thread_entry, PTR(&w));
        barrier_ready(&w.armed);
        if (stage == 23) check(sync_seat(reader, entries, 2).entry_count == 0);
        post(raw, 2, 42, 0);
        if (stage == 22) {
            check(read_one(reader, &e) == 40 && e.code == 42 && e.value == 0);
            check(read_one(reader, &e) == 40 && !e.type);
        } else check(gultall_raw(0x152, 2, reader, 0) == 0);
        barrier_join(th);
        check(w.result == 0);
        check(sync_seat(reader, entries, 2).entry_count == 0);
        check(gultall_seat_bind(owner, raw) == 0);
        check(sync_seat(reader, entries, 2).aggregate_modifiers == 0);
        check(entries[0].sequence == (uint64_t)gultall_raw(0x152, 21, raw, 0));
        gultall_handle_close(reader);
        gultall_handle_close(owner);
    }
    SAY("M12D deterministic report unbind boundary PASS winners=2 no-post-unlink-delivery=1\n");

    /* Membership invalidates tentative SYNC, but cannot retroactively fail a
     * committed SYNC. Neither result permits a post-invalidation READ. */
    for (uint64_t stage = 3; stage <= 12; stage += 9) {
        uint64_t seat = gultall_seat_create(manager, 11);
        check(gultall_seat_bind(seat, raw) == 0);
        uint64_t sub = gultall_seat_subscribe(seat, 4);
        sync_seat(sub, entries, 2);
        struct sync_work w = {.h=sub, .stage=stage};
        uint64_t th = spawn(sync_thread_entry, PTR(&w));
        barrier_ready(&w.armed);
        check(gultall_seat_unbind(seat, info.source) == 0);
        barrier_join(th);
        check(w.result == (stage == 3 ? -11 : 0));
        check(read_one(sub, &e) == -75);
        check(sync_seat(sub, entries, 2).entry_count == 0);
        gultall_handle_close(sub);
        gultall_handle_close(seat);
    }
    for (uint64_t stage = 3; stage <= 12; stage += 9) {
        uint64_t seat = gultall_seat_create(manager, 11);
        check(gultall_seat_bind(seat, raw) == 0);
        uint64_t sub = gultall_seat_subscribe(seat, 4);
        sync_seat(sub, entries, 2);
        struct sync_work w = {.h=sub, .stage=stage};
        uint64_t th = spawn(sync_thread_entry, PTR(&w));
        barrier_ready(&w.armed);
        gultall_raw(0x152, 7, sub, 0);
        post(raw, 2, 30, 1);
        barrier_join(th);
        // Terminal delivery invalidates an in-flight snapshot generation.
        check(w.result == (stage == 3 ? -11 : 0));
        gultall_seat_state terminal = {.size=80, .version=1, .entries=PTR(entries), .entry_capacity=2};
        check(gultall_seat_sync(sub, &terminal) == -19);
        check(read_one(sub, &e) == -19);
        gultall_handle_close(sub);
        gultall_handle_close(seat);
    }
    SAY("M12D deterministic SYNC membership/terminal commit PASS winners=4\n");

    /* A shared READ owns the reservation while a SYNC actually parks. Releasing
     * it must wake SYNC; later reports remain an exact post-snapshot suffix. */
    uint64_t seat = gultall_seat_create(manager, 11);
    check(gultall_seat_bind(seat, raw) == 0);
    uint64_t sub = gultall_seat_subscribe(seat, 4);
    sync_seat(sub, entries, 2);
    post(raw, 2, 30, 0);
    struct sync_waiter sw = {.h=sub};
    uint64_t waiter = spawn(sync_without_barrier_entry, PTR(&sw));
    struct read_work rw = {.h=sub, .stage=5};
    uint64_t reader = spawn(read_thread_entry, PTR(&rw));
    barrier_ready(&rw.armed);
    __atomic_store_n(&sw.go, 1, __ATOMIC_RELEASE);
    gultall_raw(0x152, 13, sub, 0);
    barrier_join(reader);
    check(rw.result == 80 && gultall_thread_join(waiter) == 0);
    gultall_handle_close(waiter);
    gultall_raw(0x152, 14, sub, 0);
    check(gultall_raw(0x152, 2, sub, 0) == 0);
    post(raw, 2, 30, 1);
    report(sub, info.source, 0);
    SAY("M12D shared READ SYNC reservation release PASS blocked=1\n");

    /* Successful consumption and final detachment require no allocation. */
    post(raw, 2, 30, 0);
    gultall_raw(0x14e, 4, 0, 0);
    gultall_raw(0x150, 1, 0, 0);
    report(sub, info.source, 0);
    check(gultall_seat_unbind(seat, info.source) == 0);
    check(gultall_handle_close(sub) == 0);
    check(gultall_handle_close(seat) == 0);
    gultall_raw(0x150, 2, 0, 0);
    gultall_raw(0x14e, 5, 0, 0);
    seat = gultall_seat_create(manager, 11);
    check(gultall_seat_bind(seat, raw) == 0);
    gultall_raw(0x14e, 4, 0, 0);
    gultall_raw(0x150, 1, 0, 0);
    check(gultall_handle_close(seat) == 0);
    gultall_raw(0x150, 2, 0, 0);
    gultall_raw(0x14e, 5, 0, 0);
    SAY("M12D allocation-disabled read/unbind/final-retirement PASS\n");
    /* Final owner retirement cannot expose an assignable source before unlink.
     * Report before unlink is permitted; after it, a fresh binding owns delivery. */
    seat = gultall_seat_create(manager, 11);
    uint64_t replacement = gultall_seat_create(manager, 11);
    check(gultall_seat_bind(seat, raw) == 0);
    struct binding_work closing = {seat, 0, 24, 2, 0, 0};
    uint64_t closer = spawn(binding_thread_entry, PTR(&closing));
    barrier_ready(&closing.armed);
    check(gultall_seat_bind(replacement, raw) == -16);
    post(raw, 2, 30, 1);
    barrier_join(closer);
    check(closing.result == 0 && gultall_seat_bind(replacement, raw) == 0);
    sub = gultall_seat_subscribe(replacement, 4);
    sync_seat(sub, entries, 2);
    post(raw, 2, 30, 0);
    report(sub, info.source, 0);
    gultall_handle_close(sub);
    gultall_handle_close(replacement);
    SAY("M12D deterministic final retirement/reassignment/report PASS\n");
    removal_races(manager);
    loss_races(manager, raw, info.source);
    seat_grant_races(manager, raw, info.source);
    gultall_handle_close(raw);
}

/* Keep this sizeable test family on an explicitly funded thread stack rather
 * than the bootstrap program's single-page initial stack. */
THREAD_ENTRY(run_seat_races) {
    seat_races(argument);
    return 0;
}

/* Destructive removal runs last, after the ordinary two-source tests. */
static void removal_before_binding(uint64_t manager) {
    uint64_t raw = open_key("/dev/keyboard1", 41);
    uint64_t seat = gultall_seat_create(manager, 11);
    uint64_t sub = gultall_seat_subscribe(seat, 4);
    gultall_seat_entry entries[2];
    sync_seat(sub, entries, 2);
    struct binding_work w = {seat, raw, 20, 0, 0, 0};
    uint64_t th = spawn(binding_thread_entry, PTR(&w));
    barrier_ready(&w.armed);
    gultall_raw(0x152, 3, raw, 0);
    barrier_join(th);
    check(w.result == -19);
    check(sync_seat(sub, entries, 2).entry_count == 0);
    check(gultall_raw(0x152, 2, sub, 0) == 0);
    gultall_handle_close(sub);
    gultall_handle_close(seat);
    gultall_handle_close(raw);
    SAY("M12D removal before binding capture PASS no-partial-publication=1\n");
}
