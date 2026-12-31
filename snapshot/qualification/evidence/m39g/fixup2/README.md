# M39g corrective qualification evidence (R-M39g-04)

The corrective production system image was built from final production runtime
commit `0d2dc9080cf8206d73d6db479776edb0471ec896` (following review return
`587d0717`). Image digests are recorded in [images.sha256](images.sha256):

- Production system image (`build/m39g-fixup2-system.img`):
  `956e4945db42802c574e8d22a69df935a70258173b31298e648052ca74a5ebdd`
- Reference boot image (`build/m39g-boot-reference/boot.img`, M39f
  `9bd041136884818fc164a024f395d0059b41b209`):
  `c661f497f272c42d8bfb2fa00edbe35b08e28f35092b761267df8b620ca3da92`
- Candidate boot image (`build/m39g-fixup2-boot-cand/boot.img`, M39g
  `0d2dc9080cf8206d73d6db479776edb0471ec896`):
  `e270b07cab02647cfd5a5c5a5915e2b902a45ab8fcde8d71ec462bd804fb171d`

All installed guest runs used Linux KVM, QEMU 11.1.3, OVMF, four vCPUs, and
1 GiB RAM on disposable disk copies.

- [Terminal capture](terminal-action-stdout.png) shows Alice's foreground
  Terminal executing `folder-action execute --name Print /home/alice/folder-actions/recorder`
  unredirected, displaying `stream inherited` and exiting `0`.
- [Installed results](installed-results.tar.gz) contain the CLI and GUI
  witnesses from `tools/qualify_m39g.py`, including:
  - Foreground Terminal stdout (`action-fg-stdout-status` = `0`,
    `terminal-action-stdout.png`)
  - Foreground Terminal stdin with redirected stdout (`action-fg-stdin` =
    `terminal stdin ok\n`, `action-fg-stdin-status` = `0`)
  - Redirected stdout (`action-stdout` = `stream inherited\n`)
  - Piped stdin with redirected stdout (`action-pipe-stdin` = `piped-input\n`)
  - Background job console-lease restriction (`bg-stream-ok` = `ok\n`:
    `ponderosa_stdin_is_console() == 1`, `ponderosa_stdin_read == -13`,
    stdout/stderr writes succeed)
  - File Manager absent-stream preservation (`absent-stream-ok` = `ok\n`:
    stdin/stdout/stderr and console query all return `-13`)
  - Full M39g installed suite (album navigation, GUI/CLI parity, preferences,
    directory `.folder.jsonc` browsing, Call 50 partial-page `EFAULT` atomicity,
    Call 27 v4 / Call 36 v2 / Call 50 ABI negatives, stale confirmation, late
    quarantine mark, large-argv OOM recovery, splash **Milestone 39g**, and
    `fetch`/`/sys/summary` **0.39.7**).
- [Boot summary](boot-summary.json) and [per-boot records](boot-runs.tar.gz)
  compare accepted M39f (`9bd041136884818fc164a024f395d0059b41b209`) against
  `0d2dc9080cf8206d73d6db479776edb0471ec896` across five interleaved KVM boots
  each: medians **9,317.276 ms** vs **9,309.855 ms** (**−7.421 ms /
  −0.080%**, `within_threshold`).
- Prior unchanged evidence for `--query-fault`, `--removable`, and M39d paging
  remains retained in `qualification/evidence/m39g/fixup/`.
