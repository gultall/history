# Fedora ACPI battery and adapter observation

The ThinkPad P16s Gen 4 running Fedora exposed the power supply `AC` under
ACPI device `ACPI0003:00` and `BAT0` under `PNP0C0A:00`. Both devices are
children of the firmware-described embedded controller. On December 21,
2026, the read-only `/sys/class/power_supply` attributes reported the
following values.

| Attribute | Value |
| --- | --- |
| `AC/online` | `1` |
| `BAT0/status` | `Not charging` |
| `BAT0/capacity` | `96` percent |
| `BAT0/power_now` | `0` µW |
| `BAT0/energy_now` | `84990000` µWh |
| `BAT0/energy_full` | `88170000` µWh |
| `BAT0/voltage_now` | `17079000` µV |

This observation covers plugged-in status and available battery telemetry.
Charging, discharging, and adapter transitions in Ponderosa require their
own measurements. The [firmware table analysis](firmware/README.md) records
the platform-specific operations behind the ACPI methods.
