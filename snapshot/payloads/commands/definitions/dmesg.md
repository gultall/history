Print public kernel messages retained when the command opens /dev/klog,
oldest first. Early boot messages use timestamp zero until the shared clock
becomes available. Later timestamps show seconds since the boot clock epoch.
With `-w`, read the retained messages and wait for new records until stopped.
If concurrent logging evicts unread messages, dmesg reports the loss and
continues with the surviving messages. Eviction, output errors and device
errors set exit status 1.
