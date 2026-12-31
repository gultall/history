# Car Kit

The files in `/usr/share/car-kit` are shared game assets.

Each sprite is 48 × 48 pixels, stored as 9,216 bytes of uncompressed RGBA
with no header or row padding. Pixels run left to right from the top row
down. Each channel is one byte and alpha is straight. Vehicles face north.

- `vehicles.rgba` contains ten consecutive sprites, in order from index
  zero to nine. They are the sports sedan, taxi, police car, ambulance,
  fire engine, tow truck, delivery van, kart, Blue Rally and Corvette.
- `boat.rgba` contains one motorboat.
- `roadblock.rgba` contains one horizontal barricade. Rotate it a quarter
  turn for a road running east to west.

The `models` directory contains all 50 Wavefront OBJ models from Kenney
Car Kit 3.1, including the original MTL files and `Textures/colormap.png`.
See `License.txt` for Kenney's CC0 notice. Gultall renders the vehicle
sprites from eight of these models and adds the tow boom and lights.
Blue Rally, Corvette, the boat and the barricade are original Gultall
artwork under Apache-2.0.
