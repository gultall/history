# The mouse still worked

During M28b testing, rapid typing on the ThinkPad silenced the built-in keyboard in every application the tester tried. The mouse kept working. Nobody had the exact sequence of keystrokes.

By M32a there was a way to ask a narrower question. If the driver lost input, could it get the keyboard back? A diagnostic build let the tester press Shift+F12 to simulate a full input queue.

Recovery worked in QEMU. On November 25 the ThinkPad gave this answer.

[![Terminal recording the keyboard recovery timeout and disconnection.](../photos/keyboard-recovery.jpg)](../photos/keyboard-recovery.jpg)

The last line told the tester the keyboard had disconnected. The third line from the bottom was more useful. The driver had sent `0x02` and was waiting for an acknowledgment that never came.

The keyboard already had its scan code set configured at boot. Losing buffered keystrokes gave the driver no reason to negotiate it again. The revised driver asked the keyboard to echo a command and resume scanning. The controlled test passed on hardware. Later, neither the founder nor his son could make the keyboard fail again in Editor.

That left one question unanswered. What had made the keyboard stop in the first place? The diagnostic build deliberately injected a failure. It could show how recovery broke without proving that the original burst of typing had filled the queue.

[KEYBOARD-002, including the photograph transcript](../snapshot/qualification/debt/KEYBOARD-002.md) · [A separate failure at boot](../snapshot/qualification/debt/KEYBOARD-005.md)

[All stories](README.md) · [Photo album](../photos/README.md)
