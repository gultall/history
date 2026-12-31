# R37A-07 corrective qualification

The production and executable-witness images contain the source correction
at `bcaf1e4187d1b3e92194f122bdcf8a0d9768798c`. The final guest driver and
the clean native qualification ran from
`84a4c1e778e6b2d9fe733ce7870ac50b6262338a`. The intervening commit changes
only the host guest driver. The evidence commit contains this report and
captures.

Fedora Linux 45 with QEMU 11.1.3. The sandboxed KVM read/write test failed.
The escalated device check passed and all guests used KVM. Installed guests
used 4 vCPUs, 1 GiB of RAM and an 800×600 desktop. The native run used 4
vCPUs and 512 MiB. No physical machine was available.

## Builds and checks

The three installed source images were built with
`python3 tools/ponderosa.py build --system --system-image IMAGE`. The release
used default settings. The witness build set `PONDEROSA_M37A_EXECUTABLE_TESTS=1`.
The publication build set `PONDEROSA_M37A_BROKER_TESTS=1` and
`PONDEROSA_M37A_RUNAS_NATIVE_TESTS=1`. Their exact image paths and hashes
are listed in [SHA256SUMS](SHA256SUMS).

`just fmt`, `just lint`, feature-enabled kernel Clippy with
`--features m37a-broker-tests` and `-D warnings`, 90 core tests, 25 Rust
shell tests, Python compilation of the changed driver, and the corrective
diff whitespace check passed. The core integration harness skipped its
external Fedora trackpad fixture.

`python3 tools/ponderosa.py qualify --single --cpus 4 --ram 512` passed
with host vCPU overlap 1.902. Its [manifest](native-manifest.json) records
the actual command, clean source tree, QEMU arguments and component
digests. The image was archived at
`build/m37a-r37a07-native/ponderosa.img` after execution, and the prior
default image and raw qualification directory were restored.

## Installed checks

All inputs used the enrolled fixture `build/m36b-verified-windows/boot.img`.
The table gives arguments in the order
`python3 tools/DRIVER [MODE] SYSTEM ENROLLED OUTPUT --accel kvm [OPTION]`.
Each output directory is under `build/m37a-r37a07-` with the suffix shown.

| Driver and mode | Image | Output suffix | Observed result |
| --- | --- | --- | --- |
| `qualify_m37a_corrections.py prompt-location` | Reviewed `m37a-corrective-release.img` | `negative` | Rejected the original `./pwd` prompt. Expected absolute-path pixel match scored 0.435 against the required 0.60. |
| `qualify_m37a_corrections.py prompt-location` | Release | `location-final` | Matched the complete question for `./pwd` in `/bin` and `/data/etc`, explicit `/bin/pwd`, and a relative script. Each launch returned its distinct expected output. Matched Milestone 37a splash pixels. |
| `qualify_m37a_corrections.py prompt` | Release | `compact` | Captured and inspected the single-line and wrapped questions above the password field. Escape canceled both. |
| `qualify_m37a_runasd_native.py --chained` | Release | `chained` | The nested prompt names Alice and the resolved executable. The origin password failed, the effective caller's password worked, and the linked audit and child exit 37 matched. |
| `qualify_m37a_runasd_native.py --verification` | Release | `verification` | Verified on the trusted desktop, reused the Terminal cache, and required fresh comparisons after forget and lock. |
| `qualify_m37a_executable.py` | Witness | `witness` | Count query, unchanged short buffer, unterminated output, symlink resolution, and script-source identity passed. Symlink replacement, changed image bytes, and interpreter replacement invalidated captures. |
| `qualify_m37a_broker.py` | Publication | `publication` | One-use publication, stale policy and tags, replaced image and script, and a same-byte native rewrite at the publication fence passed. Target ownership, client wait, and delegated Editor save also passed. |
| `qualify_m37a_runasd_native.py --script` | Publication | `script` | Borrowed interpreter read the original staged script despite replacement. The private script source stayed confined and inherited streams and audit matched. |
| `qualify_m37a_corrections.py editor` | Release | `editor` | Delegated Editor saved protected content and held the foreground shell until close. Ordinary overwrite was denied. |
| `qualify_m37a_administrator.py` | Release | `administrator` | Direct sign-in enable and disable, ordinary protection checks, launcher as the next user, and service persistence passed. |

## Production component fingerprints

These were extracted from the EFI or system filesystem in the installed
fixture prepared from the release image.

| Component | SHA-256 |
| --- | --- |
| EFI `/ponderosa` | `cb91f06f5d8c3aea5d146b294fed0fa9913da0e420dec449e3d348218075f3ad` |
| `/bin/init` | `c66ce3889d5d6b0737a825406269c42c81660e13b65adbef220eb2f668f3990b` |
| `/bin/greeter` | `fd423f2f5992cee6057631e46684118599d5fc3a882891d73a54cde9f526e0a2` |
| `/usr/libexec/runasd` | `16f2371fa9fe3d1da98ed333662a68ef9ecdc0b79d771d0e9983fccca47bb348` |
| `/bin/runas` | `7033652881d25534dd27d4b0aa08f0502570fbdaecd583a3ca07593b21a28057` |
| `/etc/version.jsonc` | `d3259215ffe23c6f09ef27d466d543672b6cecfb32b291475571ced5dc7d5378` |
