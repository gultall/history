# M18b implementation qualification

Source under test is `b7f5b72935e14f989607116807960f423dbacd81`, based on
accepted M18a `9df22f2874615f45362d6fe0d8b9db0f09934b4c`.
The production image hash is
`ee9da576d8daa3381a5837b0926cc7808b53dd734194b71ea00874fa813d97f7`.
QEMU 11.1.3 ran with q35, TCG and 128 MiB. The graphical profile uses
VGA for boot and virtio GPU, keyboard and pointer for the desktop.

| Check | Outcome |
| --- | --- |
| `just build` then `python3 tools/qualify_m18b.py --no-build` | Passed on one and four CPUs. Each test opens two native clients from Menu, switches through both task buttons, moves and resizes Teal, maximizes it, uses Menu, minimizes it, and restores it first to maximized and then to normal geometry. It also checks active-task minimization, Close, surviving-client input and direct-exit cleanup. [One CPU](desktop-cpu1/result.json) · [Four CPUs](desktop-cpu4/result.json) |
| `cmp config/version.jsonc build/version.jsonc` and exact splash glyph comparison | Passed in the production build and both M18b guest runs. The generated boot label is `Milestone 18b`. [Build and guest log](checks/guest.log) |
| `python3 tools/qualify_m18a.py --no-build --label 'Milestone 18b' --output build/m18b/m18a-regression` | Passed on one and four CPUs, including guest resize and input, ordered Close and Menu behavior, compositor replacement and text recovery. [One CPU](m18a/desktop-cpu1.json) · [Four CPUs](m18a/desktop-cpu4.json) |
| `python3 tools/qualify_m17.py --case authority --case transactions --cpus 4` | Both diagnostic profiles passed. Authority verified denial, revocation and replacement. Transactions checked incomplete, malformed and failed allocations while preserving the last image and continuing updates. [Authority](m17/authority-cpu4.json) · [Transactions](m17/transactions-cpu4.json) |
| `python3 tools/qualify_m17.py --case text --cpus 4 --no-build` | Passed on the production image, exercising the shell, pager and plain ELF manual. [Text](m17/text-cpu4.json) |
| Mixed surface-only compatibility boot | Passed on four CPUs. The M17 surface-only clients drew at their fixed positions with the production M18b taskbar and no managed task buttons. [Recipe](m17/legacy_surfaces.py) · [Result](m17/legacy-surface-cpu4.json) |
| `just fmt`, `just lint`, `just test-window-policy` | Passed, including both compositor build profiles and all 11 policy tests. [Formatting](checks/fmt.log) · [Lint](checks/lint.log) · [Policy](checks/window-policy.log) |
| `PYTHONPATH=tools python3 -m unittest test_version test_init_config test_command_metadata test_ponderosa` | All 47 passed. [Host tests](checks/host.log) |

The mixed recipe can be run with `PYTHONPATH=tools python3 <path-to-script>`.
It rebuilds `build/ponderosa.img` with the M17 native demo fixture and production
compositor. The qualified production image was restored after that check.
The two CPU folders retain compressed guest scanout captures, including the
exact splash, and the [manifest](SHA256SUMS) covers the captured artifacts.
Physical desktop qualification remains scheduled for M20.
