# Intel ThinkPad P16 Gen 2 live USB handoff

The founder's boot photograph shows M45e entering the kernel on the Intel
ThinkPad with the Core i7-13850HX. ACPI CPU discovery, the embedded input
routes, and the Intel panel probe had already run. The native storage path
reported an unaccounted bus master at `00:14.0`, PCI `8086:7a60`, class
`0c0330`. It stopped before native USB enumeration, and mounting the
configured GPT root failed because no native device exposed it.

The same controller was observed in the earlier M27 handoff with PCI Memory
Space Enable and Bus Master Enable both set. It has a usable xHCI interface
even though the PCIe Transactions Pending status used for the generic handoff
is unavailable on that function. [Earlier capture](../m27/thinkpad-handoff.md)

The corrective path identifies xHCI by PCI class and obtains its assigned
BAR through UEFI PCI I/O. It requests ownership when the legacy capability
exists and verifies the controller is halted before disabling bus
mastering. The covering VT-d unit provides the read and write drain for
requesters without PCIe status. The AMD-Vi route for PCIe devices continues
to use PCIe transaction state.

In the KVM regression, the fixture re-enabled firmware-assigned MMIO and bus
mastering at kernel entry on a PCIe xHCI boot controller and a second xHCI
controller on a conventional bus. The guest confirmed both controllers
halted before clearing bus mastering. It mounted the USB root under VT-d and
left the secondary controller without a DMA domain because of its aliased
bridge path. See `build/m45e-dev/dual-handoff-final`. The new image still
needs a cold boot on the physical Intel and AMD machines.

## Follow-up boot photograph

The next photograph shows the DMA admission check flagging the audio/DSP
function `00:1f.3`, PCI ID `8086:7a50`, class `040380`. The screenshot shows
GPT disk `ARCHIVE-ID-067` and system PARTUUID
`ARCHIVE-ID-068`. Both IDs match the intermediate
`hardware-dual-thinkpad.img` build. That build's eligibility check matched
the full audio class including a zero programming interface. The final
`hardware-dual-thinkpad-v3.img` uses the PCI device ID and class/subclass
for this function and still requires the covering VT-d unit to drain it.
The final image's disk GUID is `ARCHIVE-ID-069`.
