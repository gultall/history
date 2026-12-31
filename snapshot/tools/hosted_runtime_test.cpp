// Host regression tests for M41b corrective findings:
// - R41A-RET-03: frg::slab_pool::allocate_aligned across small, large, and >= sb_size alignments
// - R41A-RET-04: allocateTcb overflow checks and fault injection at every allocation boundary
// - R41B-06: collision-safe PID and TID rollover and failed-reservation recovery

#include <atomic>
#include <cassert>
#include <cerrno>
#include <climits>
#include <condition_variable>
#include <cstdint>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <mutex>
#include <new>
#include <sys/mman.h>
#include <thread>
#include <vector>

#include "../vendor/mlibc/subprojects/frigg/include/frg/list.hpp"
#include "../vendor/mlibc/subprojects/frigg/include/frg/slab.hpp"
#include "../vendor/mlibc/subprojects/frigg/include/frg/vector.hpp"

extern "C" void frg_panic(const char *msg) {
    fprintf(stderr, "frg_panic: %s\n", msg);
    abort();
}

namespace {

struct HostMutex {
    void lock() {}
    void unlock() {}
};

struct HostVirtualPolicy {
    size_t active_maps = 0;
    size_t active_bytes = 0;

    uintptr_t map(size_t length) {
        void *p = mmap(nullptr, length, PROT_READ | PROT_WRITE,
                       MAP_PRIVATE | MAP_ANONYMOUS, -1, 0);
        if (p == MAP_FAILED)
            return 0;
        ++active_maps;
        active_bytes += length;
        return reinterpret_cast<uintptr_t>(p);
    }

    void unmap(uintptr_t address, size_t length) {
        assert(active_maps > 0);
        assert(active_bytes >= length);
        --active_maps;
        active_bytes -= length;
        int r = munmap(reinterpret_cast<void *>(address), length);
        assert(r == 0);
    }
};

void test_slab_aligned_allocations() {
    HostVirtualPolicy policy;
    frg::slab_pool<HostVirtualPolicy, HostMutex> pool(policy);
    frg::slab_allocator<HostVirtualPolicy, HostMutex> alloc(&pool);

    const size_t alignments[] = {8, 16, 64, 4096, 8192, 32768, 65536, 131072, 262144, 524288, 1048576};
    const size_t sizes[] = {1, 64, 4096, 65536, 300000};

    for (size_t align : alignments) {
        for (size_t sz : sizes) {
            void *p = alloc.allocate_aligned(align, sz);
            assert(p != nullptr);
            assert((reinterpret_cast<uintptr_t>(p) & (align - 1)) == 0);
            assert(alloc.get_size(p) >= sz);
            memset(p, 0xa5, sz);
            if (align >= 65536 && sz == 65536) {
                void *grown = alloc.reallocate(p, sz * 2);
                assert(grown != nullptr);
                assert(static_cast<unsigned char *>(grown)[0] == 0xa5);
                assert(static_cast<unsigned char *>(grown)[sz - 1] == 0xa5);
                p = grown;
            }
            alloc.free(p);
        }
    }

    // Invalid alignments and overflowing sizes must return null cleanly.
    assert(alloc.allocate_aligned(0, 64) == nullptr);
    assert(alloc.allocate_aligned(3, 64) == nullptr);
    assert(alloc.allocate_aligned(65536, SIZE_MAX) == nullptr);
    assert(alloc.allocate_aligned(size_t{1} << 62, size_t{1} << 62) == nullptr);
    assert(pool.numUsedPages() == 0 || policy.active_maps > 0);
}

// Fault-injecting allocator for R41A-RET-04 allocateTcb boundary verification.
struct FaultAllocator {
    size_t fail_on_call = 0; // 1-based; 0 = never fail
    size_t calls = 0;
    size_t live_allocs = 0;

    void *allocate(size_t size) {
        ++calls;
        if (fail_on_call && calls == fail_on_call)
            return nullptr;
        void *p = malloc(size ? size : 1);
        if (p)
            ++live_allocs;
        return p;
    }

    void *allocate_aligned(size_t align, size_t size) {
        ++calls;
        if (fail_on_call && calls == fail_on_call)
            return nullptr;
        size_t eff_align = align < sizeof(void *) ? sizeof(void *) : align;
        void *p = nullptr;
        if (posix_memalign(&p, eff_align, size ? size : 1) != 0)
            return nullptr;
        ++live_allocs;
        return p;
    }

    void free(void *p) {
        if (!p)
            return;
        assert(live_allocs > 0);
        --live_allocs;
        ::free(p);
    }
};

struct FaultAllocatorRef {
    FaultAllocator *impl;
    void *allocate(size_t size) { return impl->allocate(size); }
    void free(void *p) { impl->free(p); }
};

struct MockTlsObj {
    bool dynamic;
    size_t alignment;
    size_t segment_size;
};

struct MockTcb {
    void *raw;
    void *keys;
    void **dtv;
    size_t dtv_count;
};

// Mirrors the exact allocation and rollback sequence in allocateTcb() (linker.cpp).
MockTcb *mock_allocate_tcb(FaultAllocator &alloc,
                           size_t tls_initial_size,
                           size_t align_overhead,
                           const MockTlsObj *objs,
                           size_t dtv_count,
                           frg::vector<MockTcb *, FaultAllocatorRef> &tcbs) {
    size_t alloc_size;
    if (__builtin_add_overflow(tls_initial_size, sizeof(MockTcb), &alloc_size)
            || __builtin_add_overflow(alloc_size, align_overhead, &alloc_size))
        return nullptr;
    void *raw = alloc.allocate(alloc_size);
    if (!raw)
        return nullptr;

    void *keys = alloc.allocate(128 * 16);
    if (!keys) {
        alloc.free(raw);
        return nullptr;
    }

    size_t dtv_bytes;
    if (__builtin_mul_overflow(dtv_count, sizeof(void *), &dtv_bytes)) {
        alloc.free(keys);
        alloc.free(raw);
        return nullptr;
    }
    void **dtv = nullptr;
    if (dtv_count) {
        dtv = static_cast<void **>(alloc.allocate(dtv_bytes));
        if (!dtv) {
            alloc.free(keys);
            alloc.free(raw);
            return nullptr;
        }
        memset(dtv, 0, dtv_bytes);
    }

    memset(raw, 0, alloc_size);
    auto *tcb = new (raw) MockTcb{raw, keys, dtv, dtv_count};

    for (size_t i = 0; i < dtv_count; ++i) {
        if (objs[i].dynamic) {
            void *buf = alloc.allocate_aligned(objs[i].alignment, objs[i].segment_size);
            if (!buf) {
                for (size_t j = 0; j < i; ++j) {
                    if (objs[j].dynamic)
                        alloc.free(dtv[j]);
                }
                if (dtv)
                    alloc.free(dtv);
                alloc.free(keys);
                alloc.free(raw);
                return nullptr;
            }
            dtv[i] = buf;
        }
    }

    if (!tcbs.try_reserve(tcbs.size() + 1)) {
        for (size_t j = 0; j < dtv_count; ++j) {
            if (objs[j].dynamic)
                alloc.free(dtv[j]);
        }
        if (dtv)
            alloc.free(dtv);
        alloc.free(keys);
        alloc.free(raw);
        return nullptr;
    }
    tcbs.push_back(tcb);
    return tcb;
}

void test_tcb_startup_allocation_boundaries() {
    const MockTlsObj objs[2] = {
        {false, 16, 64},
        {true, 64, 128},
    };

    // Size overflow must fail before any allocation.
    {
        FaultAllocator alloc;
        frg::vector<MockTcb *, FaultAllocatorRef> tcbs(FaultAllocatorRef{&alloc});
        assert(mock_allocate_tcb(alloc, SIZE_MAX - 8, 64, objs, 2, tcbs) == nullptr);
        assert(alloc.calls == 0 && alloc.live_allocs == 0);
    }

    // Fail at each of the 5 allocation boundaries:
    // 1: rawAllocation, 2: keysMemory, 3: dtvPointers, 4: dynamic TLS buf, 5: tcbs.try_reserve
    for (size_t boundary = 1; boundary <= 5; ++boundary) {
        FaultAllocator alloc;
        alloc.fail_on_call = boundary;
        frg::vector<MockTcb *, FaultAllocatorRef> tcbs(FaultAllocatorRef{&alloc});
        assert(mock_allocate_tcb(alloc, 256, 64, objs, 2, tcbs) == nullptr);
        assert(alloc.calls == boundary);
        assert(alloc.live_allocs == 0);
        assert(tcbs.empty());
    }

    // Success when no boundary fails.
    {
        FaultAllocator alloc;
        frg::vector<MockTcb *, FaultAllocatorRef> tcbs(FaultAllocatorRef{&alloc});
        MockTcb *tcb = mock_allocate_tcb(alloc, 256, 64, objs, 2, tcbs);
        assert(tcb != nullptr && tcbs.size() == 1);
        alloc.free(tcb->dtv[1]);
        alloc.free(tcb->dtv);
        alloc.free(tcb->keys);
        alloc.free(tcb->raw);
    }
}

// Mirrors the exact PID rollover allocator in vendor/mlibc/sysdeps/gultall/spawn.c.
struct PidTable {
    struct Node {
        Node *next;
        int pid;
    };
    Node *children = nullptr;
    uint32_t next_pid = 1;
    size_t active_children = 0;

    bool in_use(int candidate) const {
        for (const Node *c = children; c; c = c->next) {
            if (c->pid == candidate)
                return true;
        }
        return false;
    }

    int allocate_pid() {
        uint32_t start = next_pid;
        uint32_t candidate = start;
        for (;;) {
            if (!in_use(static_cast<int>(candidate))) {
                next_pid = candidate == static_cast<uint32_t>(INT_MAX) ? 1u : candidate + 1u;
                return static_cast<int>(candidate);
            }
            candidate = candidate == static_cast<uint32_t>(INT_MAX) ? 1u : candidate + 1u;
            if (candidate == start)
                return 0;
        }
    }

    int spawn(bool succeed) {
        if (active_children >= static_cast<size_t>(INT_MAX))
            return -1;
        ++active_children;
        if (!succeed) {
            --active_children;
            return -1;
        }
        int pid = allocate_pid();
        children = new Node{children, pid};
        return pid;
    }

    void reap(int pid) {
        Node **link = &children;
        while (*link && (*link)->pid != pid)
            link = &(*link)->next;
        assert(*link != nullptr);
        Node *dead = *link;
        *link = dead->next;
        --active_children;
        delete dead;
    }
};

// Mirrors the exact TID rollover allocator in vendor/mlibc/sysdeps/gultall/threads.cpp.
struct TidTable {
    static constexpr uint32_t max_tid = static_cast<uint32_t>(INT_MAX) >> 1;
    struct Thread {
        int tid = 0;
        Thread *prev = nullptr;
        Thread *next = nullptr;
    };
    uint32_t next_tid = 2;
    Thread *active = nullptr;

    bool in_use(int candidate) const {
        for (const Thread *t = active; t; t = t->next) {
            if (t->tid == candidate)
                return true;
        }
        return false;
    }

    int reg(Thread *t) {
        uint32_t start = next_tid;
        uint32_t candidate = start;
        for (;;) {
            if (!in_use(static_cast<int>(candidate))) {
                t->tid = static_cast<int>(candidate);
                t->prev = nullptr;
                t->next = active;
                if (active)
                    active->prev = t;
                active = t;
                next_tid = candidate == max_tid ? 2u : candidate + 1u;
                return t->tid;
            }
            candidate = candidate == max_tid ? 2u : candidate + 1u;
            if (candidate == start)
                return 0;
        }
    }

    void unreg(Thread *t, bool rollback) {
        if (t->prev)
            t->prev->next = t->next;
        else if (active == t)
            active = t->next;
        if (t->next)
            t->next->prev = t->prev;
        t->prev = nullptr;
        t->next = nullptr;
        if (rollback && t->tid >= 2) {
            uint32_t id = static_cast<uint32_t>(t->tid);
            uint32_t expected_next = id == max_tid ? 2u : id + 1u;
            if (next_tid == expected_next)
                next_tid = id;
        }
    }
};

void test_identifier_rollover() {
    // PID rollover across INT_MAX -> 1, skipping live child 1, recovering failed launches.
    PidTable pids;
    assert(pids.spawn(true) == 1);
    assert(pids.spawn(true) == 2);
    pids.reap(2);

    pids.next_pid = static_cast<uint32_t>(INT_MAX);
    assert(pids.spawn(false) == -1);
    assert(pids.next_pid == static_cast<uint32_t>(INT_MAX));
    assert(pids.active_children == 1);

    int at_max = pids.spawn(true);
    assert(at_max == INT_MAX);
    assert(pids.next_pid == 1u);

    // 1 is still live, so rollover must skip 1 and reuse reaped 2.
    int wrapped = pids.spawn(true);
    assert(wrapped == 2);
    assert(pids.next_pid == 3u);

    pids.reap(1);
    pids.reap(at_max);
    pids.reap(wrapped);
    assert(pids.active_children == 0);

    // TID rollover across max_tid -> 2, skipping live thread 2, rollback on failure.
    TidTable tids;
    TidTable::Thread t2, t3, t_fail, t_max, t_wrap;
    assert(tids.reg(&t2) == 2);
    assert(tids.reg(&t3) == 3);
    tids.unreg(&t3, false);

    tids.next_tid = TidTable::max_tid;
    assert(tids.reg(&t_fail) == static_cast<int>(TidTable::max_tid));
    assert(tids.next_tid == 2u);
    tids.unreg(&t_fail, true);
    assert(tids.next_tid == TidTable::max_tid);

    assert(tids.reg(&t_max) == static_cast<int>(TidTable::max_tid));
    assert(tids.next_tid == 2u);
    // 2 is still live, so rollover must skip 2 and reuse retired 3.
    assert(tids.reg(&t_wrap) == 3);
    assert(tids.next_tid == 4u);

    tids.unreg(&t2, false);
    tids.unreg(&t_max, false);
    tids.unreg(&t_wrap, false);
    assert(tids.active == nullptr);
}

// R41B-09: Multithreaded ASan/UBSan stress test of the stream list pin/teardown protocol.
struct TestStream {
    frg::default_list_hook<TestStream> list_hook;
    std::mutex stream_lock;
    std::condition_variable pin_cv;
    bool in_global_list = false;
    bool closing = false;
    uint32_t list_pins = 0;
    char *buffer = nullptr;
    size_t dirty_bytes = 0;
    size_t flushed_bytes = 0;

    explicit TestStream(size_t sz) : buffer(new char[sz]) {
        memset(buffer, 0x42, sz);
        dirty_bytes = sz;
    }
    ~TestStream() {
        delete[] buffer;
        buffer = nullptr;
    }
};

void test_stream_list_concurrent_flush_and_close() {
    using stream_list = frg::intrusive_list<
        TestStream,
        frg::locate_member<
            TestStream,
            frg::default_list_hook<TestStream>,
            &TestStream::list_hook
        >
    >;
    stream_list list;
    std::mutex list_mutex;
    std::atomic<bool> stop{false};
    std::atomic<size_t> flush_passes{0};

    auto unlink_stream = [&](TestStream *s) {
        std::unique_lock<std::mutex> lk(list_mutex);
        if (!s->in_global_list)
            return;
        s->closing = true;
        s->pin_cv.wait(lk, [&]() { return s->list_pins == 0; });
        auto it = list.iterator_to(s);
        list.erase(it);
        s->in_global_list = false;
    };

    auto flush_all = [&]() {
        std::unique_lock<std::mutex> lk(list_mutex);
        auto it = list.begin();
        while (it != list.end()) {
            TestStream *s = *it;
            if (s->closing) {
                ++it;
                continue;
            }
            ++s->list_pins;
            lk.unlock();

            {
                std::lock_guard<std::mutex> slk(s->stream_lock);
                if (s->dirty_bytes > 0) {
                    assert(s->buffer != nullptr);
                    assert(s->buffer[0] == 0x42);
                    s->flushed_bytes += s->dirty_bytes;
                    s->dirty_bytes = 0;
                }
            }

            lk.lock();
            it = list.iterator_to(s);
            ++it;
            if (--s->list_pins == 0 && s->closing)
                s->pin_cv.notify_all();
        }
        flush_passes.fetch_add(1, std::memory_order_relaxed);
    };

    std::vector<std::thread> flushers;
    for (int i = 0; i < 2; ++i) {
        flushers.emplace_back([&]() {
            while (!stop.load(std::memory_order_acquire))
                flush_all();
        });
    }

    std::vector<std::thread> churners;
    for (int i = 0; i < 4; ++i) {
        churners.emplace_back([&]() {
            for (int iter = 0; iter < 500; ++iter) {
                auto *s = new TestStream(128);
                {
                    std::lock_guard<std::mutex> lk(list_mutex);
                    list.push_back(s);
                    s->in_global_list = true;
                }
                unlink_stream(s);
                {
                    std::lock_guard<std::mutex> slk(s->stream_lock);
                    if (s->dirty_bytes > 0) {
                        assert(s->buffer != nullptr);
                        s->flushed_bytes += s->dirty_bytes;
                        s->dirty_bytes = 0;
                    }
                    assert(s->flushed_bytes == 128);
                }
                delete s;
            }
        });
    }

    for (auto &t : churners)
        t.join();
    stop.store(true, std::memory_order_release);
    for (auto &t : flushers)
        t.join();
    assert(list.empty());
    assert(flush_passes.load() > 0);
}

// R41B-14: First stdio buffer allocation failure leaves stream valid and retry/close safe.
struct FallibleStreamModel {
    static constexpr size_t kUngetSize = 8;
    static constexpr int kEofBit = 1;
    static constexpr int kErrBit = 2;

    FaultAllocator *alloc = nullptr;
    char *buffer_ptr = nullptr;
    char *unget_ptr = nullptr;
    size_t buffer_size = 4096;
    size_t offset = 0;
    size_t valid_limit = 0;
    size_t dirty_begin = 0;
    size_t dirty_end = 0;
    int status_bits = 0;
    bool unbuffered = false;

    explicit FallibleStreamModel(FaultAllocator *a, bool unbuf = false)
        : alloc(a), unbuffered(unbuf) {}

    ~FallibleStreamModel() {
        if (buffer_ptr)
            alloc->free(buffer_ptr - kUngetSize);
    }

    int ensure_allocation() {
        if (buffer_ptr)
            return 0;
        if (buffer_size > SIZE_MAX - kUngetSize)
            return ENOMEM;
        void *ptr = alloc->allocate(buffer_size + kUngetSize);
        if (!ptr)
            return ENOMEM;
        buffer_ptr = reinterpret_cast<char *>(ptr) + kUngetSize;
        unget_ptr = buffer_ptr;
        return 0;
    }

    int unget(char c) {
        if (!unget_ptr) {
            assert(!buffer_ptr);
            if (int e = ensure_allocation(); e) {
                errno = e;
                return EOF;
            }
            assert(unget_ptr != nullptr);
        }
        if (static_cast<size_t>(buffer_ptr - unget_ptr) + 1 > kUngetSize)
            return EOF;
        *(--unget_ptr) = c;
        status_bits &= ~kEofBit;
        return static_cast<unsigned char>(c);
    }

    int write_buffered(const char *data, size_t n, size_t *actual) {
        if (int e = ensure_allocation(); e) {
            status_bits |= kErrBit;
            return e;
        }
        size_t chunk = (buffer_size - offset < n) ? (buffer_size - offset) : n;
        memcpy(buffer_ptr + offset, data, chunk);
        if (dirty_begin != dirty_end) {
            dirty_begin = (dirty_begin < offset) ? dirty_begin : offset;
            dirty_end = (dirty_end > offset + chunk) ? dirty_end : (offset + chunk);
        } else {
            dirty_begin = offset;
            dirty_end = offset + chunk;
        }
        offset += chunk;
        valid_limit = (offset > valid_limit) ? offset : valid_limit;
        *actual = chunk;
        return 0;
    }

    int read_buffered(char *out, size_t max_size, size_t *actual) {
        size_t unget_len = 0;
        if (unget_ptr != buffer_ptr) {
            unget_len = static_cast<size_t>(buffer_ptr - unget_ptr);
            if (unget_len > max_size)
                unget_len = max_size;
            memcpy(out, unget_ptr, unget_len);
            unget_ptr += unget_len;
            if (unget_len == max_size) {
                *actual = unget_len;
                return 0;
            }
        }
        if (offset == valid_limit) {
            if (int e = ensure_allocation(); e) {
                if (unget_len) {
                    *actual = unget_len;
                    return 0;
                }
                status_bits |= kErrBit;
                return e;
            }
            buffer_ptr[0] = 'Z';
            valid_limit = 1;
        }
        out[unget_len] = buffer_ptr[offset++];
        *actual = unget_len + 1;
        return 0;
    }
};

void test_stdio_first_allocation_failure() {
    // 1. unget on unbuffered stream fails cleanly when first allocation returns null,
    //    leaves stream valid for close and for retry once memory is available.
    {
        FaultAllocator alloc;
        alloc.fail_on_call = 1;
        {
            FallibleStreamModel s(&alloc, true);
            s.status_bits = FallibleStreamModel::kEofBit;
            errno = 0;
            assert(s.unget('A') == EOF);
            assert(errno == ENOMEM);
            assert(s.buffer_ptr == nullptr);
            assert(s.unget_ptr == nullptr);
            assert((s.status_bits & FallibleStreamModel::kEofBit) != 0);
            // Retry succeeds on call 2.
            assert(s.unget(static_cast<char>(0xFF)) == 255);
            assert(s.buffer_ptr != nullptr);
            assert(s.unget_ptr == s.buffer_ptr - 1);
            assert((s.status_bits & FallibleStreamModel::kEofBit) == 0);
            char got = 0;
            size_t actual = 0;
            assert(s.read_buffered(&got, 1, &actual) == 0);
            assert(actual == 1 && static_cast<unsigned char>(got) == 0xFF);
        }
        assert(alloc.live_allocs == 0);
    }

    // 2. Close without retry after failed first unget frees nothing and does not fault.
    {
        FaultAllocator alloc;
        alloc.fail_on_call = 1;
        {
            FallibleStreamModel s(&alloc, true);
            errno = 0;
            assert(s.unget('B') == EOF && errno == ENOMEM);
            assert(s.buffer_ptr == nullptr && s.unget_ptr == nullptr);
        }
        assert(alloc.live_allocs == 0);
    }

    // 3. First buffered write failure returns ENOMEM, sets error bit, and allows retry.
    {
        FaultAllocator alloc;
        alloc.fail_on_call = 1;
        {
            FallibleStreamModel s(&alloc, false);
            size_t actual = 99;
            assert(s.write_buffered("hello", 5, &actual) == ENOMEM);
            assert(s.buffer_ptr == nullptr);
            assert(s.dirty_begin == 0 && s.dirty_end == 0);
            assert((s.status_bits & FallibleStreamModel::kErrBit) != 0);
            assert(s.write_buffered("hello", 5, &actual) == 0);
            assert(actual == 5 && memcmp(s.buffer_ptr, "hello", 5) == 0);
        }
        assert(alloc.live_allocs == 0);
    }

    // 4. First buffered read failure returns ENOMEM, sets error bit, and allows retry.
    {
        FaultAllocator alloc;
        alloc.fail_on_call = 1;
        {
            FallibleStreamModel s(&alloc, false);
            char out[4] = {};
            size_t actual = 99;
            assert(s.read_buffered(out, 1, &actual) == ENOMEM);
            assert(s.buffer_ptr == nullptr);
            assert((s.status_bits & FallibleStreamModel::kErrBit) != 0);
            assert(s.read_buffered(out, 1, &actual) == 0);
            assert(actual == 1 && out[0] == 'Z');
        }
        assert(alloc.live_allocs == 0);
    }
}

// R41B-15: Derived streams are published to the global list only after derived construction completes.
struct BaseStreamModel {
    frg::default_list_hook<BaseStreamModel> list_hook;
    std::mutex stream_lock;
    std::condition_variable pin_cv;
    bool in_global_list = false;
    bool closing = false;
    uint32_t list_pins = 0;

    virtual ~BaseStreamModel() = default;
    virtual int determine_type() = 0;
};

struct DerivedStreamModel final : BaseStreamModel {
    int magic_fd = 0;
    bool derived_ready = false;

    explicit DerivedStreamModel(int fd) : magic_fd(fd), derived_ready(true) {}
    int determine_type() override {
        assert(derived_ready && magic_fd > 0);
        return magic_fd;
    }
};

void test_stream_publish_after_construction() {
    using stream_list = frg::intrusive_list<
        BaseStreamModel,
        frg::locate_member<
            BaseStreamModel,
            frg::default_list_hook<BaseStreamModel>,
            &BaseStreamModel::list_hook
        >
    >;
    stream_list list;
    std::mutex list_mutex;
    std::atomic<bool> stop{false};
    std::atomic<size_t> visits{0};

    auto register_stream = [&](BaseStreamModel *s) {
        std::lock_guard<std::mutex> lk(list_mutex);
        assert(!s->in_global_list && !s->closing);
        list.push_back(s);
        s->in_global_list = true;
    };

    auto unlink_stream = [&](BaseStreamModel *s) {
        std::unique_lock<std::mutex> lk(list_mutex);
        if (!s->in_global_list)
            return;
        s->closing = true;
        s->pin_cv.wait(lk, [&]() { return s->list_pins == 0; });
        auto it = list.iterator_to(s);
        list.erase(it);
        s->in_global_list = false;
    };

    std::thread flusher([&]() {
        while (!stop.load(std::memory_order_acquire)) {
            std::unique_lock<std::mutex> lk(list_mutex);
            auto it = list.begin();
            while (it != list.end()) {
                BaseStreamModel *s = *it;
                if (s->closing) {
                    ++it;
                    continue;
                }
                ++s->list_pins;
                lk.unlock();
                {
                    std::lock_guard<std::mutex> slk(s->stream_lock);
                    assert(s->determine_type() > 0);
                    visits.fetch_add(1, std::memory_order_relaxed);
                }
                lk.lock();
                it = list.iterator_to(s);
                ++it;
                if (--s->list_pins == 0 && s->closing)
                    s->pin_cv.notify_all();
            }
        }
    });

    std::vector<std::thread> openers;
    for (int t = 0; t < 4; ++t) {
        openers.emplace_back([&, t]() {
            for (int i = 1; i <= 500; ++i) {
                auto *s = new DerivedStreamModel(t * 1000 + i);
                register_stream(s);
                unlink_stream(s);
                delete s;
            }
        });
    }
    for (auto &t : openers)
        t.join();
    stop.store(true, std::memory_order_release);
    flusher.join();
    assert(list.empty());
}

} // namespace

int main() {
    test_slab_aligned_allocations();
    test_tcb_startup_allocation_boundaries();
    test_identifier_rollover();
    test_stream_list_concurrent_flush_and_close();
    test_stdio_first_allocation_failure();
    test_stream_publish_after_construction();
    puts("HOSTED RUNTIME REGRESSION TESTS PASS");
    return 0;
}
