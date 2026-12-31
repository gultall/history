# The blinking USB stick

The desktop was idle. The light on the USB stick kept blinking.

The founder noticed it during M36j. A light can tell you to look. It can’t tell you whether the computer is reading a file, flushing a write, or doing anything at all. A flash drive can keep itself busy.

One early suspect was the desktop checking the appearance settings every 400 milliseconds. By M45a the team could count the commands reaching each drive. With File Manager open, one trace showed **78 reads in 15 seconds** on the secondary stick.

The stick in the later test had no light.

That time, the operator left File Manager closed for two minutes, then left a USB folder open for another two. The secondary drive received zero commands during both intervals. As a check, the same log recorded thousands of requests when the operator actually worked with files.

The result was consistent with a change in how Gultall watched FAT directories. The earlier setup also had three mounted partitions and the later one had one. The founder closed the issue with evidence that the repeated reads were gone in the tested setup. The cause of the original blinking remains open to interpretation.

[Original report and decision](../snapshot/qualification/debt/FS-010.md) · [Measurements on the ThinkPad](../snapshot/qualification/evidence/m45a/thinkpad-usb-idle.md#usb-activity)

[All stories](README.md)
