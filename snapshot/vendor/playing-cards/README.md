# Playing card artwork

- `french.deck` contains the standard 52 faces and the blue back from Austin
  Gabriel's *Public Domain Playing Cards*. `neapolitan.deck` uses its red back.
  The repository lists the original public-domain and CC0 sources and releases
  its own work under CC0 1.0. The included `LICENSE-french.txt` is from that
  repository. [Upstream revision 3765067](https://github.com/AustinGabriel/Public-Domain-and-CC0-Playing-Cards/tree/3765067c32fcef42a30e87022332db729658e7cd)
- `neapolitan.deck` contains the 40 individual scans by Trocche100. The
  author released all forty files into the public domain worldwide. Where
  that dedication is unavailable, the author grants unrestricted use.
  `neapolitan-sources.tsv` lists each exact input thumbnail and its SHA-256.
  [Naples deck category](https://commons.wikimedia.org/wiki/Category:Naples_deck) ·
  [Asso di denari release](https://commons.wikimedia.org/wiki/File:01_Asso_di_denari.jpg)

The Gultall system image installs the two decks and this credit under
`/usr/share/cards/`. The game validates the size, then reads the selected
deck once on startup. The files are independent of the executable.

To regenerate the decks, check out the French revision above and save
the Neapolitan thumbnails with the local names listed in the TSV. Run
`python3 tools/pack_card_decks.py FRENCH_CHECKOUT NEAPOLITAN_IMAGES vendor/playing-cards`
with Pillow. The packer fits each face to 96 × 144 on white with a Lanczos
filter, then quantizes to at most 256 colors with no dithering.
Each record contains a 768-byte RGB palette followed by 13,824 one-byte
pixel indices in top-to-bottom row order. Records are ordered by rank,
then suit, with the back last. French suit order is hearts, diamonds,
clubs, spades. Neapolitan suit order is denari, coppe, spade, bastoni.
