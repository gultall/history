# Gultall mlibc port

mlibc v7.0.0, commit `7c2a178142625cc9852e59a1a090468c61a62d3b`, from
[Managarm](https://github.com/managarm/mlibc/tree/v7.0.0). The source archive
SHA-256 was `56d62366a6a15bc3fd8741bebcb311ca543553f7b734b1e780aeae33691bd621`.
The [upstream licenses](LICENSE) include the MIT license and attribution
for incorporated code. Build-relevant directories and source notices are
retained. The port is in `abis/gultall` and `sysdeps/gultall`.

The build takes its header-only subprojects from these upstream archives.
The revisions match the vendored Meson wrap files.

| Subproject | Revision | Archive SHA-256 |
| --- | --- | --- |
| frigg | `b0dbea66bc19f7c5546f0039a3be842feb02678c` | `10cbee1dab6e7b0a1ca8d6d59d9eeffab1ed3cf6b0031551fd63a6861cc07a41` |
| libsmarter | `f7d061bc37d485418344452c7ceb28d5df3ba85d` | `1426e24f3c3c2a08983fad71d461faa415f0ccc1ca432dd80bebe1dac9cc7bce` |
| freestnd-c-hdrs | `d33711241b46ecb8f2ad33927fcefdcb3ac0162e` | `d3f0c1e0720dec9da97175eebdc51ac4b9bdd776b5687b2a1ccd97f6e861498e` |
| freestnd-cxx-hdrs | `a6b351e0ab3e74e5789b01fa1447e4cd62373da7` | `dc4a44daef5d50a6f9aea0cb7bd2164c208f159d273c51f3ff8334b5bd65ef95` |

The freestanding header projects supply only the x86-64 headers and
upstream license files. Their Meson files are copied from mlibc's own
`subprojects/packagefiles`. Gultall uses the demo port's public type and
constant definitions as the starting point for its own ABI directory.
Those userspace constants serve the static C ABI.

Three complex multiplication builtins come from
[LLVM compiler-rt 20.1.8](https://github.com/llvm/llvm-project/tree/llvmorg-20.1.8/compiler-rt/lib/builtins).
They link with mlibc's ANSI complex functions without introducing a host
library dependency. Their source notices and license are in
`sysdeps/gultall/compiler-rt`.
