# USB keyboard and mouse hot-plug

This document describes M45b direct-port qualification. [M45c hub and
composite input](M45c-USB-HUBS.md) extends these interfaces and the inventory.

Plug a USB boot keyboard or a compatible relative mouse directly into a USB port
on the ThinkPad. Init adds the device to its existing seat. The built-in
keyboard, trackpad, and TrackPoint continue using that seat, including after
the USB device is removed. The compositor cancels an interrupted drag
without completing a click or drop. Reconnecting creates a fresh source in
the same session.

The driver supports one boot keyboard or mouse interface per USB device on a
supported xHCI root port. A keyboard supplies modifiers and ordinary keys
through USB HID boot reports. A mouse supplies relative movement and up to
three buttons. For a descriptor-defined relative X/Y/Wheel report that fits
one interrupt packet, the driver uses report protocol and publishes wheel
events. Other boot mice use the standard three-byte boot report. The driver
supports one boot interface per directly attached device.

## Transport and ownership

The M45a worker detects root-port changes and dispatches either to bulk-only
storage or to USB HID. It configures the selected HID protocol and queues one
interrupt-IN transfer per slot. The controller performs the endpoint's USB
polling. The worker checks completions at 4 ms intervals while USB input
sources are present. Idle ports retain the M45a 200 ms discovery cadence.
This milestone keeps the controller's existing polled event ring.

HID completions can arrive while a storage transfer or command is pending.
The controller records each HID completion by slot and endpoint under the
existing controller gate. The worker copies each completed report from a
slot-specific device-write buffer before rearming the transfer. A pending HID
report never holds the controller gate while the device waits for input.
Disable Slot settles DMA before the endpoint ring and buffer can be reused.
Transfer failure follows the same retirement path as unplug. A failed slot
retirement stops the controller under the existing storage failure policy.

The worker publishes `/dev/hid-usb-NNN` after funding a native input source.
The source ID identifies one connection. The port name can be reused after
disconnect. Init uses its existing input-manager and seat controls to bind
these devices. It checks for additions and retires disconnected opens on its
supervision deadline when the USB worker is available. Publication and source
reports run outside the controller gate. Unlinking a source disconnects its
readers and invalidates seat snapshots through the existing input contract.
Init drops the disconnected raw handle and its retained binding on the next
scan. Temporary publication and allocation failures retry in the worker.

The compositor reconciles a changed inventory against its last delivered
state. It keeps held input that survives in both inventories, releases
departed keyboard state, and cancels a pointer gesture when its held button
disappears. The existing route-change and same-inventory loss recovery paths
continue to discard held state. Input, seat, and filesystem syscall layouts,
error contracts, and the C and Rust wrappers are unchanged.

References for boot reports and xHCI endpoint contexts are the
[USB HID Class Definition](https://www.usb.org/sites/default/files/hid1_11.pdf)
and the [Intel xHCI specification](https://www.intel.com/content/dam/www/public/us/en/documents/technical-specifications/extensible-host-controler-interface-usb-xhci.pdf).

## Device identification

Run `lsusb` for the controller address, root port, VID:PID and usable USB
manufacturer and product strings. The **USB devices** group in
**Control Panel > System > Hardware** uses the same report. Open the
Hardware tab or press F5 there to refresh the list.

`/sys/usb` is a read-only version-2 JSON report with a `devices` array.
The reader visits root ports in ascending order and samples each row
independently. Each row provides `controller` as a segment-zero PCI
address, `port` as the xHCI root-port number, `vendor` and `product` as
unsigned 16-bit identifiers, and `kind` as `storage`, `keyboard`, `mouse`,
or `unbound`. `manufacturer` and `name` are optional strings, taken
from the first advertised USB language. The report contains neither USB
serial numbers nor configurations. USB hosts without native xHCI
ownership yield an empty array.

## Qualification

Run the guest checks against a disposable copy of the production image.

```sh
just qualify-m45b-hid --image build/m45b-usb-final.img --output build/m45b-usb-check
```

On the designated ThinkPad record the keyboard and mouse models, USB
identities, and port locations. Plug both in after desktop sign-in. Type in
Terminal, move the pointer, click, scroll in both directions, and drag a window.
Verify that the mouse appears in Hardware and in `lsusb`. Unplug the keyboard
while holding a modifier and the mouse while dragging. Check that the
modifier releases and the drag stops. Exercise the built-in keyboard,
trackpad, and TrackPoint. Reconnect both USB devices and repeat input in the
same session.
