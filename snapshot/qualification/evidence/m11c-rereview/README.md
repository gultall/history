# Independent M11c corrective re-review evidence

Reviewed implementation dd57dcef3abd66104f7956a46757b18e759130e3, accepted base
ed17e02c168d22626f9afe6c4aacfb15bd3fd7c8. All guest runs used a clean submitted
tree. The authoritative disposition is ../../../MILESTONE_REVIEW.md (repository
root report); historical review and implementation evidence remain unchanged.

Executed from repository root, sequentially for shared-image builds:

```
just test
just fmt
just lint
rustfmt --check payloads/lib/ponderosa.rs
python3 tools/qualify_m11c.py --cpus 1
python3 tools/qualify_m11c.py --cpus 4 --no-build
python3 tools/ponderosa.py qualify --single --cpus 1 --ram 128
python3 tools/ponderosa.py qualify --single --cpus 4 --ram 128
python3 tools/qualify_m11c.py --normal --cpus 1
python3 tools/qualify_m11c.py --normal --cpus 4 --no-build
python3 tools/qualify_m11c.py --normal --cpus 4 --no-keyboard --no-build
clang -std=c11 -Wall -Wextra -Werror -fno-builtin -fsanitize=address,undefined -g -Ipayloads qualification/evidence/m11c-review/loss_after_oom.c -o /tmp/m11c-independent/loss-probe
ASAN_OPTIONS=detect_leaks=0 UBSAN_OPTIONS=halt_on_error=1 /tmp/m11c-independent/loss-probe
```

All checks passed. The first standalone reproducer invocation with default leak
sanitizer failed because this sandbox disallows its ptrace check; rerun explicitly
disabled leak detection, as the project's sanitizer harness does. ASan/UBSan
remained enabled. Exact allocation cleanup is separately asserted by the consumer
and guest tests. Initial ordinary git fetch failed on read-only .git; authorized
escalated fetch succeeded. Local QMP runs used approved socket access.

checks/ retains command output. preservation/ retains each run's JSON, serial,
stderr and manifest (including toolchain, firmware/image hashes and SMP overlap).
keyboard/ retains complete manifests, serial, decoded framebuffer text and lossless
PNG conversions of actual QMP PPM captures; raw hashes are recorded beside them.
The reviewer viewed focused allocation-loss/recovered-line and normal editing/
absence images. All captures underwent harness font/pixel assertions.

source-sha256.json identifies all 118 verified submitted inputs. review-state.json
records implementation/base, complete diff file scope and verified submission
manifest counts. evidence-sha256.json hashes this re-review archive. The last
built image is normal Ponderosa. No hardware execution or independent benchmark rerun
is claimed. No implementation files were modified by this reviewer.
