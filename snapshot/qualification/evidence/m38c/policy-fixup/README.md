# M38c service-policy follow-up

This follow-up addresses the remaining R38C-06 policy paths on
`milestone_38c_dev`. The production runtime is `4ad94688`, based on the
prior corrective handoff `581d4bff`. [Independent finding](../../../../MILESTONE_REVIEW.md#3-findings-and-required-corrections)
· [Configuration and lifecycle contract](../../../../docs/service-authority-proposal.md#configuration-model)

Greeter request retirement had discarded the result of the configured
completion policy. Init now schedules failure recovery using the record's
respawn deadline. The old verifier and confined session retire before the
next launch. Credential and installer requests recheck liveness during the
delay and before launching a replacement. Explicit cancellation does not
schedule a retry. Sign-in and unlock retain their existing bounded recovery
budget even when the greeter record runs once per request.

The parser no longer assigns a wait policy to compositor and legacy client
roles. A legacy client receives the explicit grants in its record. A
compositor uses the fixed grants of the declared trusted protocol. The
shipped desktop record declares one permitted system-desktop replacement.
A signed-in compositor's retirement closes its login generation and returns
to sign-in. Completion policies execute within the remaining scope and
cannot restart a process in a closed generation.

## Verification

The final production and opt-in images built successfully. `just fmt`,
18 init tests, the settings test, and focused production and fixture
Clippy for init and greeter passed.

The KVM prompt test compared byte-identical init, greeter and EFI images.
It changed the greeter's wait policy and used the opt-in F12 failure hook
during actual requests. The times below measure the gap between observed
failure and the next ready marker, including new process startup.

| Request | Once | Respawn with 2.5 s configured delay |
| --- | --- | --- |
| Sign-in | 0.387 s through sign-in recovery | 2.786 s |
| Unlock | 0.376 s through lock recovery | 2.715 s |
| Credential approval | Request returned failure | 2.741 s |

The restarted unlock accepted the owner's credentials. Esc canceled
the restarted credential prompt and the unapproved command failed. The
installer re-presented the same pending plan after 2.779 s. Esc canceled
the replacement prompt, no further prompt appeared, and both disks kept
their original bytes. The native stale and repeated decision assertions
passed. [Once results](greeter-once.json) · [Respawn results](greeter-respawn.json)
· [Guest serial](guest-runs.tar.gz)

The 512 MiB GPT system-desktop fixture reached readiness twice under the
shipped policy and once with the same binaries and `wait: "once"`.
Both restored text routing after exhausting their configured policy.
The historical M17 driver could not build because its
`qualification/fixtures/desktop/icons/surfacedemo.png` input is absent.
The current fixture exercised the replacement contract directly. The
installed lifecycle suite also passed its once, respawn and competing-provider
cases. It observed a signed-in compositor exit return to sign-in with no
replacement inside the ended login.

Five interleaved KVM boots per image measured **9.272 s** for accepted M38b
and **9.388 s** for this revision, an increase of **116 ms (1.25%)**.
This is within the boot regression threshold. [Boot summary](boot-summary.json)
· [Per-run evidence](boot-runs.tar.gz) · [Image fingerprints](images.json)

The founder said the observed 128 MiB pre-kernel boot limit was acceptable.
The follow-up supplies no 128 MiB pressure evidence. Other outstanding
milestone checks remain listed in the earlier handoff. [Prior evidence](../fixup/README.md)
