#include <errno.h>
#include <limits.h>
#include <mlibc/all-sysdeps.hpp>
#include <mlibc/tcb.hpp>
#include <mlibc/thread.hpp>
#include <mlibc/thread-types.hpp>
#include <mlibc/threads.hpp>
#include "native.h"

extern "C" Tcb *__rtld_allocateNativeThread(size_t, void **, void **, size_t *);
#if !defined(MLIBC_STATIC_BUILD)
extern "C" void __gultall_rtld_retire_thread(Tcb *);
#endif
extern "C" void __gultall_pthread_entry();

namespace {

struct NativeThread {
    void *mapping;
    size_t bytes;
    void *entry;
    void *argument;
    uint64_t handle;
    unsigned references;
    int phase;
    int tid;
    NativeThread *prev;
    NativeThread *next;
};

// Main owns 1. Mlibc reserves the two high bits of mutex owner identifiers.
constexpr uint32_t max_tid = static_cast<uint32_t>(INT_MAX) >> 1;
constinit uint32_t tid_lock = 0;
constinit uint32_t next_tid = 2;
constinit NativeThread *active_threads = nullptr;

bool tid_in_use(int candidate) {
    for (NativeThread *t = active_threads; t; t = t->next) {
        if (t->tid == candidate)
            return true;
    }
    return false;
}

int register_thread(NativeThread *thread) {
    pd_lock_word(&tid_lock);
    uint32_t start = next_tid;
    uint32_t candidate = start;
    int assigned = 0;
    for (;;) {
        if (!tid_in_use(static_cast<int>(candidate))) {
            assigned = static_cast<int>(candidate);
            thread->tid = assigned;
            thread->prev = nullptr;
            thread->next = active_threads;
            if (active_threads)
                active_threads->prev = thread;
            active_threads = thread;
            next_tid = candidate == max_tid ? 2u : candidate + 1u;
            break;
        }
        candidate = candidate == max_tid ? 2u : candidate + 1u;
        if (candidate == start)
            break;
    }
    pd_unlock_word(&tid_lock);
    return assigned;
}

void unregister_thread(NativeThread *thread, bool rollback_next) {
    pd_lock_word(&tid_lock);
    if (thread->prev)
        thread->prev->next = thread->next;
    else if (active_threads == thread)
        active_threads = thread->next;
    if (thread->next)
        thread->next->prev = thread->prev;
    thread->prev = nullptr;
    thread->next = nullptr;
    if (rollback_next && thread->tid >= 2) {
        uint32_t id = static_cast<uint32_t>(thread->tid);
        uint32_t expected_next = id == max_tid ? 2u : id + 1u;
        if (next_tid == expected_next)
            next_tid = id;
    }
    pd_unlock_word(&tid_lock);
}

void release(NativeThread *thread) {
    if (__atomic_fetch_sub(&thread->references, 1, __ATOMIC_ACQ_REL) == 1) {
        // Retire the TID only after every reference (worker, creator, joiner)
        // has dropped. pd_lock_word uses only native futex calls and no TLS.
        unregister_thread(thread, false);
        void *mapping = thread->mapping;
        size_t bytes = thread->bytes;
        // Detached threads can release their own TLS here. From the VM call
        // onward, this path executes only native calls and uses no TLS.
        if (pd_release(mapping, bytes))
            pd_exit(127);
    }
}

void publish_phase(NativeThread *thread, int phase) {
    __atomic_store_n(&thread->phase, phase, __ATOMIC_RELEASE);
    if (pd_futex_wake(&thread->phase, 1))
        pd_exit(127);
}

void wait_phase(NativeThread *thread, int phase) {
    int seen;
    while ((seen = __atomic_load_n(&thread->phase, __ATOMIC_ACQUIRE)) < phase) {
        if (int e = pd_futex_wait(&thread->phase, seen, nullptr); e && e != EAGAIN)
            pd_exit(127);
    }
}

} // namespace

extern "C" [[noreturn]] void __gultall_pthread_enter(Tcb *tcb, uintptr_t stack_top) {
    if (pd_tcb_set(tcb))
        pd_exit(127);
    auto thread = static_cast<NativeThread *>(tcb->nativeThread);
    tcb->stackAddr = reinterpret_cast<void *>(stack_top - tcb->stackSize);
    publish_phase(thread, 1);
    wait_phase(thread, 2);
    tcb->invokeThreadFunc(thread->entry, thread->argument);
    mlibc::thread_exit(tcb->returnValue);
}

namespace mlibc {

int Sysdeps<ThreadCreateNative>::operator()(__mlibc_thread_data **output,
        const __mlibc_threadattr *attr, void *entry, void *argument, bool returns_int) {
    size_t stack = attr ? attr->__stacksize : default_stacksize;
    if (stack < PTHREAD_STACK_MIN || stack > SIZE_MAX - 4095)
        return EINVAL;
    if (attr && (attr->__stackaddr || attr->__guardsize != default_guardsize ||
            attr->__inheritsched || attr->__scope || attr->__cpuset || attr->__sigmaskset))
        return ENOTSUP;
    stack = (stack + 4095) & ~size_t{4095};

    void *state, *mapping;
    size_t bytes;
    auto tcb = __rtld_allocateNativeThread(sizeof(NativeThread), &state, &mapping, &bytes);
    if (!tcb)
        return EAGAIN;
    bool joinable = !attr || !attr->__detachstate;
    // Creator and running thread each own one reference. A joinable pthread
    // holds an extra reference until join or detach consumes it.
    auto thread = new (state) NativeThread{mapping, bytes, entry, argument, 0,
        joinable ? 3u : 2u, 0, 0, nullptr, nullptr};
    int tid = register_thread(thread);
    if (!tid) {
#if !defined(MLIBC_STATIC_BUILD)
        __gultall_rtld_retire_thread(tcb);
#endif
        pd_release(mapping, bytes);
        return EAGAIN;
    }
    tcb->nativeThread = thread;
    tcb->tid = tid;
    tcb->stackSize = stack;
    tcb->guardSize = default_guardsize;
    tcb->isJoinable = joinable;
    tcb->returnValueType = returns_int ? TcbThreadReturnValue::Integer : TcbThreadReturnValue::Pointer;
    tcb->cancelBits = tcbCancelEnableBit;

    uint64_t handle;
    if (int e = pd_thread_create(__gultall_pthread_entry, tcb, stack, &handle); e) {
        unregister_thread(thread, true);
#if !defined(MLIBC_STATIC_BUILD)
        __gultall_rtld_retire_thread(tcb);
#endif
        pd_release(mapping, bytes);
        return e == ENOMEM ? EAGAIN : e;
    }
    wait_phase(thread, 1);
    if (joinable)
        thread->handle = handle;
    else
        pd_thread_close(handle);
    *output = reinterpret_cast<__mlibc_thread_data *>(tcb);
    publish_phase(thread, 2);
    release(thread);
    return 0;
}

int Sysdeps<ThreadJoinNative>::operator()(__mlibc_thread_data *id, void *result) {
    auto tcb = reinterpret_cast<Tcb *>(id);
    if (tcb == get_current_tcb())
        return EDEADLK;
    auto thread = tcb ? static_cast<NativeThread *>(tcb->nativeThread) : nullptr;
    if (!thread)
        return EINVAL;
    int expected = 1;
    if (!__atomic_compare_exchange_n(&tcb->isJoinable, &expected, 2, false,
                                     __ATOMIC_ACQ_REL, __ATOMIC_ACQUIRE))
        return EINVAL;
    if (int e = pd_thread_join(thread->handle); e) {
        __atomic_store_n(&tcb->isJoinable, 1, __ATOMIC_RELEASE);
        return e;
    }
    // Pair with final publication before inspecting the result written by the worker.
    if (__atomic_load_n(&thread->phase, __ATOMIC_ACQUIRE) != 3) {
        pd_thread_close(thread->handle);
        release(thread);
        return EIO;
    }
    if (result && tcb->returnValueType == TcbThreadReturnValue::Pointer)
        *static_cast<void **>(result) = tcb->returnValue.voidPtr;
    else if (result && tcb->returnValueType == TcbThreadReturnValue::Integer)
        *static_cast<int *>(result) = tcb->returnValue.integer;
    pd_thread_close(thread->handle);
    release(thread);
    return 0;
}

int Sysdeps<ThreadDetachNative>::operator()(__mlibc_thread_data *id) {
    auto tcb = reinterpret_cast<Tcb *>(id);
    auto thread = tcb ? static_cast<NativeThread *>(tcb->nativeThread) : nullptr;
    int expected = 1;
    if (!thread || !__atomic_compare_exchange_n(&tcb->isJoinable, &expected, 0, false,
                                                 __ATOMIC_ACQ_REL, __ATOMIC_ACQUIRE))
        return EINVAL;
    pd_thread_close(thread->handle);
    release(thread);
    return 0;
}

void Sysdeps<ThreadExit>::operator()() {
    if (auto thread = static_cast<NativeThread *>(get_current_tcb()->nativeThread)) {
        __atomic_store_n(&thread->phase, 3, __ATOMIC_RELEASE);
        release(thread);
    }
    pd_thread_exit();
}

} // namespace mlibc
