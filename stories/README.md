# Stories from the development records

[Back to the author’s account](../README.md) · [Five ThinkPad photographs](../photos/README.md)

These short accounts follow individual problems through the surviving notes. The milestone numbers tell you where to look in the [original plan](../snapshot/milestones/README.md).

## At the ThinkPad

- [The mouse still worked](the-keyboard.md) · M28b–M32a. A keyboard recovery test passed in QEMU. A photo showed exactly where it stopped on the laptop.
- [The blinking USB stick](the-blinking-usb-stick.md) · M36j–M45a. How do you investigate a blinking light after switching to a drive with no light?
- [The replacement USB stick](the-replacement-usb-stick.md) · M44. A battery indicator had to wait while the team figured out how to save files.
- [Nine rounds of firmware fixes](nine-rounds-of-firmware.md) · M45h. Changing a name in a firmware table broke shutdown.

## At the review desk

- [Could you run one job at login?](the-login-job.md) · M38c. The founder challenged a service manager that accepted only the configuration it shipped with.
- [The disk passed inspection. The file was wrong.](one-bit.md) · M42e. An independent reviewer changed one bit and found a lost write.
- [When the reviewer got it wrong](the-open-file.md) · M45a. Two different meanings of “open” led to a mistaken conclusion about deleting files.

## Following the evidence

The [review reports](../snapshot/MILESTONE_REVIEW.md) and [handoffs](../snapshot/MILESTONE_HANDOFF.md) run newest first. Both files are large. If a link opens a truncated preview, open the file locally and search for the finding number, such as `R42E-02`. The stories are retrospective summaries. The tests described here were run during development.

This collection preserves the accepted M48a tree at `93648597e26b29f69622f53060b984f30f6a869c` on `milestone_48a_dev`. Commit IDs and paths in the records refer to the original development repository. The archive retains written summaries and omits raw results, firmware captures, binary assets and model files. Local account paths, removable media identifiers and selected disk identifiers were replaced with placeholders.
