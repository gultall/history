# Gultall battery tray artwork

`battery.png` is a transparent PNG strip of seven 32×32 tiles. In order,
they are empty, one green cell, two green cells, three green cells, four
green cells, one amber cell, and the plug overlay. The shell draws the
appropriate gauge, composites the plug on AC, and sets the live percentage
in its UI font.

The built-in ImageGen tool generated the raster artwork, using the Gultall
tray mockups and the existing USB icon as style references. The prompts
requested a horizontal, front-on, silver battery with four luminous emerald
cells and an isolated blue two-prong plug with a short cord. The battery edits
kept the casing and changed the cell contents to the requested green fill
level, an empty gauge, or a single amber cell. The generated PNGs were
cropped, scaled and packed into the strip for native-size display.
