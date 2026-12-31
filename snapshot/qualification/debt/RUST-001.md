# RUST-001 · Hosted Rust file synchronization

**Open.** Resolve before shipping a hosted Rust consumer that relies on
file synchronization for durability, or before M62 release qualification,
whichever comes first.

During M46i review, a Terminal application wrote three bytes to a new
regular file on native ext4. Calling File::sync_all returned Unsupported
(ENOSYS) and printed an internal mlibc missing Fsync diagnostic to stderr.
The pinned Rust Unix backend also routes File::sync_data through fsync on
Gultall. The latter path was inspected only.

The binding in tools/rust_std/libc.rs reaches the generic fsync in
vendor/mlibc/options/posix/generic/unistd.cpp. The Gultall port lacks
the corresponding sysdep. No successful synchronization is reported.
The M46i demonstration and inventory commands require no durability
barrier, so this is safe to defer.

Provide the hosted synchronization path with correct error propagation
and verify both methods in guest, including a writeback failure and
clean stderr. Until supported, document the limitation and return
Unsupported without the internal diagnostic.
