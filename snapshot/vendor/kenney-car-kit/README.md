# Kenney Car Kit

Car Kit 3.1 by Kenney is released under CC0 1.0. See the original
[license notice](License.txt) and [upstream asset page](https://kenney.nl/assets/car-kit).

The `Models/` directory preserves the upstream FBX, GLB, and OBJ exports
of all 50 models, including vehicles, wheels, debris, and props. Keep each
format's `Textures/` directory alongside its models so relative texture paths
resolve. OBJ models also use the accompanying MTL files.

The models and license were extracted unchanged from Kenney's
`kenney_car-kit.zip`, retrieved from a [pinned archive copy](https://huggingface.co/datasets/bailuyucha/differentiable-render-camouflage-data/blob/728380aa539116af6a671a9d15d153b5c0701beb/stage44/20260823/stage44e0_kenney_car_kit_acquisition_v1/archive/kenney_car-kit.zip).
The ZIP's SHA-256 is
`fac7dacac5c7874348cf19729af3ef205f3d366493edaf0a827d93f4fdf3d0c4`.

Gultall installs the OBJ set and shared [overhead sprites](../../config/car-kit/README.md)
under `/usr/share/car-kit`. Sunday Drive loads the sprites at startup.
Run `python3 tools/render_sunday_drive.py` with Pillow to regenerate the
vehicle atlas from eight OBJ models, the original boat and barricade sprites,
and the game's launcher icon.
