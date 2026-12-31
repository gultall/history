# Oniguruma

The archive is [Oniguruma 6.9.10](https://github.com/kkos/oniguruma/tree/v6.9.10)
from GitHub's tag archive. The build checks its SHA-256 and compiles only the
UTF-8 regex engine and its required tables into Editor. The binary distribution
includes the [upstream BSD-2-Clause notice](LICENSE).

The host and native builds apply [region-allocation.patch](region-allocation.patch)
to preserve capture-array ownership if initial allocation or growth fails.
The archive remains the original upstream release.
