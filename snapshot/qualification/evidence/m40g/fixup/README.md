# M40g corrective qualification evidence (R40G-01 and R40G-02)

- **Runtime commit:** `b4d8701f3398d915c4e06716732ddbc809c2688a`
- **Production system image:** `build/m40g-fixup-system.img`
  (`58b949ce836d966b1a80afe60fa7e3909a32cd5a0c4c85973cdd16f4c06e4746`)
- **Installed Checkers ELF:** `build/checkers.elf`
  (`5a9128ce684913cf0c5f14dc296036434fbc9281e617e96ecf2d95f446e726fc`)
- **Installed Minesweeper ELF:** `build/minesweeper.elf`
  (`2e9bdaf89df80397cd262255de3e6c285f1a6c72d4e887062253a098d1878163`)

## Shipped playfield artwork assets (`payloads/board_games/art/`)

All 14 playfield sprites are embedded uncompressed straight-alpha RGBA8888
buffers composited by `payloads/board_games/sprites.rs`:

- **Checkers (`48×48` RGBA):** `checkers-light.rgba`, `checkers-dark.rgba`,
  `checkers-ivory.rgba`, `checkers-ivory-king.rgba`, `checkers-crimson.rgba`,
  `checkers-crimson-king.rgba`, `checkers-selected.rgba`, `checkers-legal.rgba`
- **Minesweeper (`32×32` RGBA):** `mines-covered.rgba`, `mines-open.rgba`,
  `mines-detonated.rgba`, `mines-flag.rgba`, `mines-wrong-flag.rgba`,
  `mines-mine.rgba`

## Retained captures and logs

- `checkers-selection.png`: ordinary ivory and crimson pieces, selection frame,
  and legal-destination target ring.
- `checkers-king.png`: promoted ivory king with ordinary pieces.
- `checkers-crimson-king.png`: promoted crimson king with ordinary pieces.
- `checkers-scores.png`: Checkers High Scores view.
- `mines-expert-full.png`: Expert board at 690×462 (`tile = 22`) with flag,
  raised covered tiles, recessed open tiles, and legible numbered clues.
- `mines-expert-min-playable.png`: Expert board resized to 446×462 (`tile = 14`,
  playable floor) with all numbered clues and flag still legible.
- `mines-expert-narrow-notice.png`: Expert board resized to 294×462 (`tile = 9`,
  below playable floor) displaying the resize notice while suspending board
  input and preserving game state.
- `mines-chord.png`: Beginner board (`tile = 30`) after flagging and chording.
- `mines-mine-revealed.png`: Expert loss showing authored naval mines,
  detonated crimson tile, and crossed-out wrong-flag marker.
- `mines-best-times-relaunched.png`: Best Times after relaunch (`Beginner 3 s`).
- `fetch.txt`, `sys-summary.json`: guest-reported `Milestone 40g` / `0.40.7`.
- `games-serial.log.gz`: serial log from `just qualify-m40g --accel kvm`.
- `boot-summary.json`, `boot-runs.tar.gz`: five interleaved KVM boots per image
  comparing accepted M40f (`16dd7e94`) and corrected M40g (`b4d8701f`),
  medians **9,344.27 ms** vs **9,316.55 ms** (**−27.72 ms / −0.30%**,
  `within_threshold`).
- `images.sha256`: SHA-256 digests of the candidate and reference images,
  byte-identical enrolled partitions, and both game ELFs.
