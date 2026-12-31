# M44c recurring idle USB reads

The ThinkPad P16 Gen 2 attribution samples recorded 256 USB reads in
120.043 s with the lid closed and 258 in 120.045 s with the display lit.
Process and file attribution came from a QEMU/KVM reproduction with
Ponderosa booted from emulated USB mass storage through its USB and VT-d
drivers. The compositor and desktop shell produced the same alternating
read pattern in a separate virtio-blk guest.

The USB guest counted 86 device reads in 30.069 s. The filtered
[`bitmap-reads.log`](bitmap-reads.log) shows 30 reads from each of the
two callers, or 2.00 reads/s combined. The [start](start) and
[stop](stop) counters include I/O from the capture script.

| Caller | File | Device LBA | ext4 block | Metadata |
| --- | --- | ---: | ---: | --- |
| Compositor | `/etc/compositor.jsonc` | 133136 | 2 | Group 0 block allocation bitmap |
| Desktop Shell | `/usr/share/zoneinfo/America/Denver` | 395280 | 32770 | Group 1 block allocation bitmap |

The filesystem starts at LBA 133120 and uses eight 512-byte sectors per
4 KiB block. `dumpe2fs -g` identifies the allocation bitmaps. The clock
calls `Zone::load` once a second, including reopening the selected zone
file. The compositor refreshes input preferences on its 250 ms
maintenance heartbeat and reads `compositor.jsonc` for the
natural-scrolling default.

When ext4 resolves the file's data block, it validates its allocation bit
and the bitmap checksum. The volume's clean cache currently maps one
entry to each slot based on the low 11 bits of the block number. Blocks
2 and 32770 both map to set 2, slot 0, so every alternating access evicts
the other bitmap.

## Fix and verification

The cache now folds high block bits into the index, so the two bitmaps
can coexist. The compositor and desktop shell retain their input and
power settings and timezone rules across polls. They resolve the
settings path and sample its native file revision before deciding
whether to reload. Resolving the path detects replacement, creation
and deletion. The revision detects in-place edits even when the file
keeps its original size and modification time.

In the fixed USB guest, the 30.058 s measurement contained zero reads
of either bitmap. All 19 logged device reads fell within one second of
the capture script's endpoints. The interior of the interval contained
zero USB reads. See the [fixed trace](fixed-reads.log) and its
[start](fixed-start) and [stop](fixed-stop) counters.

A guest probe using the compositor's input settings loader verified an
in-place, same-size overwrite with the original timestamp restored,
atomic replacement, and removal. An unrelated write did not invalidate
the cached input settings. A second probe using the taskbar's timezone
loader observed GMT change to CET after a same-size edit through a
writable alias in the test fixture. The fixture preserved the standard
write protection on the machine settings directory.

## ThinkPad P16 Gen 2 verification

The fixed diagnostic image recorded zero reads of either bitmap over
30.035 s on the designated laptop. The USB counters rose by 18 reads
(67,584 bytes), all accounted for in the trace. Eight reads landed in
the first 200 ms and ten in the final 30 ms, around the capture script's
counter snapshots. The intervening 29.8 s had zero USB reads. Neither
internal NVMe drive recorded I/O during its sample window. See the
[hardware trace](p16-fixed/reads.log) and its
[start](p16-fixed/start) and [stop](p16-fixed/stop) counters.

## ThinkPad lid-closed battery comparison

Both captures used HLT, battery power, and a selected brightness of
24.70%. The lid-close sequence was one at both endpoints. Starting
charge was 95% in the earlier HLT run and 98% in the fixed run.

| Metric | Earlier HLT | HLT with USB fix |
| --- | ---: | ---: |
| Battery draw | 41.32 W | 41.02 W |
| CPU package draw | 9.30 W | 9.37 W |
| Arc package draw | 10.60 W | 10.57 W |
| USB reads in 120.05 s | 259 | 19 |
| USB writes in 120.05 s | 35 | 35 |
| CPU package C2–C10 residency | 0% | 0% |

The battery samples span about 121.12 s in each run. Reported energy use
was 1.390 Wh earlier and 1.380 Wh with the fix. The 0.30 W difference
from one short pair does not establish a battery saving. The USB read
count fell by 93%, with no measured change in deep package idle.
See the [earlier HLT run](../mwait/README.md) and the fixed run's
[start](p16-fixed-lid/start) and [stop](p16-fixed-lid/stop) captures.

## Reproduce

```sh
PONDEROSA_M44C_ATTRIBUTION=1 PONDEROSA_M44C_IO_TRACE=1 \
  python3 tools/ponderosa.py build --firmware-desktop --system-image build/m44c-usb-system.img
python3 tools/prepare_m44c_trials.py --attribution --io-trace \
  build/m44c-usb-system.img build/m44c-usb-trace.img
```

Sign into the guest desktop, close Welcome, open Terminal, and follow
[`USB-TRACE.txt`](../../../fixtures/m44c/USB-TRACE.txt). Filter trace
records to the interval between the two disk `sampled_at_ns` values.
The script's file creation and writes can contribute I/O at the ends
of the interval.
