# ACPICA

The archive contains unmodified interpreter sources and headers from upstream
[ACPICA commit 2627fccee60688dbde2e5bce3d976385d3be815a](https://github.com/acpica/acpica/tree/2627fccee60688dbde2e5bce3d976385d3be815a).
Gultall uses the BSD-3-Clause option for dual-licensed interpreter components.
Individual files retain their upstream copyright and license notices.

Archive SHA-256 is `ecdb00cc55aa824052816a3f2bd851e5641eb17893b5912302ff133217eb3025`.
The kernel build adds a platform-header selector in its extracted copy.
`kernel/acpica/` contains the Gultall platform header and OS services.
