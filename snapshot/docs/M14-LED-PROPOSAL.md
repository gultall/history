# M14 keyboard indicator proposal

Status: founder approved implementation on 2026-11-16. The scope below is the
approved extension to the M11b/M12d contracts; implementation and qualification
are recorded in M14-IMPLEMENTATION.md and MILESTONE_HANDOFF.md.
The founder reports Caps/Num behavior works but hardware indicators do not.

The accepted M11b/M12d boundary keeps lock-toggle policy in userspace and grants
ordinary console services only input consumption. The kernel must not invent a
second lock policy or silently broaden consumption authority. Recommended narrow
extension:

- Add explicit seat LED-output right16, distinct from consume4, subscribe2,
  manage1 and delegate8. Existing consume-only handles retain their guarantees.
  Creating an output-capable subscription requires both subscribe and output
  authority on its control. Init explicitly requests output authority and grants
  the normal shell consume|output20, without manage/subscribe/delegate. Old rights
  and layouts remain valid; standalone unchanged echo fixture retains consume4.
- Add ioctl operation0x103 SET_LEDS using existing call37. RDX is an immediate
  desired-state mask: bit0 Num, bit1 Caps; other bits return EINVAL before any
  side effect. The ioctl requires the new output right on a seat subscription,
  or existing CONTROL on a raw source. It requests updates on bound supported
  keyboard sources and returns their accepted count. Unsupported sources are
  skipped; deleted seats fail ENODEV. Hardware completion is asynchronous and
  best effort, with explicit driver diagnostics on failure; partial multi-source
  submission is documented. This does not query authoritative lock state.
- The shell computes the mask from its existing userspace policy after initial
  synchronization, fresh lock toggles and recovery. It resets indicators when
  a new shell resets lock policy. Kernel code transports requested bits only.
  The ordinary echo application remains unchanged and does not acquire LED
  authority; it remains the focused original input verification path.
- i8042's permanent worker owns a bounded, coalescing desired state and serializes
  ED/ACK/mask/ACK with scan delivery. IRQ capture remains the sole data-port reader;
  ACK/RESEND traffic never becomes key input. Timer-based command deadlines do
  not spin or block unrelated input. Explicit RESEND has bounded retries; an
  ambiguous timeout disables LED commands until reboot, diagnoses the fault and
  preserves keyboard input. No per-update allocation or fixed caller population
  is introduced. Virtio output can remain unsupported at this physical milestone.
- Update the living syscall reference, both C/Rust wrapper libraries, grant
  validation and startup/config documentation together. Test invalid masks,
  consume-only denial, forbidden output delegation/escalation, explicit grants,
  ACK/scan interleaving, repeated toggles, errors/timeouts, input preservation
  and hardware indicators. M17 revocation must include this new output authority.

This extension preserves the accepted no-kernel-lock-policy and least-authority
model. The founder explicitly approved this cross-subsystem authority/ABI extension.
Milestone acceptance and physical indicator qualification remain separate.
