# Collect the M36j comparison on the ThinkPad P16 Gen 2

Allow three boots, one per profile. You can reuse one disposable USB stick. Each image boots an enrolled desktop directly from USB and includes the same 1200 × 900 image and 180-line text file in Alice's home. All measurements go to the USB. Leave the internal installation alone.

## Prepare the USB on Linux

Run from the Ponderosa repository root. The prepared kit is in `build/m36j-thinkpad/`. If transferring the zip to another checkout of the reviewed revision, unpack it in the repository root. The collection helper uses the checkout's analyzer, Python with Pillow, and Linux e2fsprogs.

```sh
(cd build/m36j-thinkpad && sha256sum -c SHA256SUMS)
ls -l /dev/disk/by-id/usb-*
```

Choose the **whole disposable USB stick** by model and serial. Set the variable below to its actual by-ID path. Unmount any mounted partitions on that stick. Flashing erases the entire selected stick. Check its model, serial and image hash at the confirmation prompt.

```sh
stick=/dev/disk/by-id/usb-REPLACE_WITH_THE_STICK_ID
profile=copied
just flash-image "$stick" "build/m36j-thinkpad/$profile.img"
```

After readback verification, eject the stick, select it in the ThinkPad's F12 UEFI boot menu, and look for **Milestone 36j**. Sign in as **alice** with the fixture password **Second 2!**. Close Welcome. Use the same pointing device, display mode and power conditions for all three runs. Record the actual resolution (a full-desktop screenshot's pixel dimensions also establish it), pointing device and AC/battery state.

## Exercise each profile

1. Open Paint with a blank canvas. Pause a few seconds, then draw a short stroke and a continuous rapid zigzag. Release the pointer and leave the finished strokes visible for two seconds. Use similar motions on each boot. Press **Ctrl+Alt+F12** while idle to export the compositor records. If the top row controls media functions, use the keyboard's F12 function.
2. In the same Paint window press **Ctrl+O**, confirm discarding the test strokes, and open `~/m36j-workload.png`. This first Open marks the end of the timed stroke interval. Scroll the striped image with Down several times. Make a small mark on one stripe, press **Ctrl+Z** once, then move or uncover the window. Record whether the stripe was restored and stayed restored after exposure. Press **Ctrl+Alt+F12** while idle.
3. Open `~/m36j-workload.txt` in Editor, maximize it, scroll several pages and move the caret. Record whether scrolling and caret movement stayed responsive.
4. Open Terminal, then Scopa. Arrange them so that part of Scopa stays visible when Terminal is in front. Play a card and immediately Alt+Tab to Terminal. Type `echo pace` and press Enter. Watch whether the keystrokes appear during the animation and whether Terminal prints `pace`. Repeat the play if the first animation ended before typing. Record what actually happened.
5. Press **Ctrl+Alt+F12** again after the animation. Leave the desktop idle briefly. Use **Ctrl+Alt+Del → Shut down** and wait for shutdown before removing the USB.

## Retrieve the measurements before reflashing

Reconnect the stick to Linux. Unmount its data partition if the desktop mounted it. From the repository root, run the helper with the matching profile, the same whole-device by-ID path, and a fresh output directory. The helper checks the GPT disk ID, opens partition 3 read-only with debugfs, saves the raw records and runs the analyzer.

```sh
mkdir -p build/m36j-physical-results
bash build/m36j-thinkpad/collect.sh "$profile" "$stick" "build/m36j-physical-results/$profile"
```

In that output directory add `notes.txt` with the machine model, profile, resolution, pointer, power, splash label, Paint Undo/expose result, Editor result and what happened in Terminal while Scopa animated. The firmware backend measures completed GOP framebuffer writes. Keep both raw files even if analysis fails. For a failed boot or export, retain the stick and report the last visible screen or error before reusing it.

Repeat from the flash step with **profile=staging**, then **profile=direct**. Use a fresh flash for each run because the trace files use exclusive creation. Return the entire `build/m36j-physical-results/` directory. Each profile should contain `paint-trace.log`, `output-trace.log`, `image.sha256`, `timing.json` and your `notes.txt`. The reviewer will check the actual path, input matches, frame counts, latency, copied bytes, residency and foreground observations before deciding the default.
