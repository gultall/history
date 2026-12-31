#!/usr/bin/env bash
# Collect Linux observations for one directly attached USB boot candidate.
set -euo pipefail

if [[ $# != 1 || $EUID != 0 ]]; then
    echo "Usage: sudo bash $0 /dev/WHOLE_USB_DISK" >&2
    exit 2
fi
for command in lsblk lsusb lspci journalctl; do
    command -v "$command" >/dev/null || { echo "Required command: $command" >&2; exit 2; }
done
disk=$(realpath -e -- "$1")
if [[ ! -b $disk || $(lsblk -dnro TYPE,TRAN -- "$disk") != 'disk usb' ]]; then
    echo 'Select the directly attached whole USB boot candidate.' >&2
    exit 2
fi
block=$(realpath -e "/sys/class/block/${disk##*/}")
usb=$block
while [[ ! -r $usb/idVendor && $usb != / ]]; do
    usb=$(dirname "$usb")
done
if [[ ! -r $usb/devnum || ! -r $usb/busnum ]]; then
    echo 'No USB device found in the disk ancestry.' >&2
    exit 2
fi

out=$(mktemp -d "./m27-thinkpad-XXXXXX")
echo "Writing evidence to $out"
{
    date -u
    uname -r
    cat /sys/class/dmi/id/{sys_vendor,product_name,bios_version}
    if [[ -d /sys/firmware/efi ]]; then echo 'UEFI boot'; fi
} > "$out/system.txt"
lsblk -d -b -o NAME,TYPE,TRAN,MODEL,SIZE,RO,LOG-SEC,PHY-SEC -- "$disk" > "$out/disk.txt"
for property in logical_block_size physical_block_size write_cache fua max_hw_sectors_kb; do
    if [[ -r $block/queue/$property ]]; then
        printf '%s=%s\n' "$property" "$(cat "$block/queue/$property")"
    fi
done > "$out/queue.txt"
printf '%s\n' "$block" "$usb" > "$out/usb-path.txt"
lsusb -t > "$out/usb-topology.txt"
lsusb -v -s "$(cat "$usb/busnum"):$(cat "$usb/devnum")" > "$out/usb-descriptors.txt" 2>&1
lspci -Dnnvvk -d '::0c03' > "$out/usb-pci.txt"
for table in DMAR ECDT FACP; do
    if [[ -r /sys/firmware/acpi/tables/$table ]]; then
        cp "/sys/firmware/acpi/tables/$table" "$out/$table.bin"
    fi
done
journalctl -k -b --no-pager -o cat | \
    sed -nE '/DMAR|IOMMU|remapping|xhci|usb-storage|uas|ACPI: EC:|ACPI:.*(S5|PM1)/Ip' \
    > "$out/kernel-excerpts.txt"
echo 'Capture complete. Add the physical port description to notes.txt in that directory.'
