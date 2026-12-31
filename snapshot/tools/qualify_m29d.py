#!/usr/bin/env python3
"""Qualify production storage commands and the block ioctl ABI in a booted guest."""

import argparse
from pathlib import Path

import gultall
import qualify_m29b
import qualify_m29c

VERSION = "Milestone 29d"


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--image", type=Path, default=gultall.BUILD / "gultall-system.img")
    parser.add_argument("--probe-image", type=Path, required=True,
                        help="image built with GULTALL_M29A_CONTROL_TESTS=1 and GULTALL_M29B_TESTS=1")
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("--accel", choices=("kvm", "tcg"), default="kvm")
    args = parser.parse_args()
    output, image, probe = args.output.resolve(), args.image.resolve(), args.probe_image.resolve()

    qualify_m29c.run(output / "gpt", image, args.accel, probe,
                     version=VERSION, require_ioctl=True)
    filesystem = output / "filesystem"
    filesystem.mkdir()
    qualify_m29b.run_checks(filesystem, image, args.accel, version=VERSION)
    qualify_m29b.run_abi_probe(filesystem, probe, args.accel, version=VERSION)


if __name__ == "__main__":
    main()
