# M8 design index

Status: the founder requested a three-part split of M8. This index supersedes the
former combined design and does not record milestone acceptance. M8a implementation
was subsequently requested; see [its implementation contracts](M8a-IMPLEMENTATION.md)
for delivered behavior, qualification and the approved handle-only unlink amendment.
M8a was independently accepted. M8b implementation was subsequently requested;
see [its contracts](M8b-IMPLEMENTATION.md). M8b was independently accepted; M8c implementation was subsequently assigned.
See [M8c contracts](M8c-IMPLEMENTATION.md) for the local implementation.

| Order | Design | Observable result |
| --- | --- | --- |
| M8a | [Byte messages and named rendezvous](M8a-DESIGN.md) | Independent processes exchange byte messages through bounded kernel queues; authorized directory handles provide exclusive publication, typed open and unlink. |
| M8b | [Interprocess mutexes and semaphores](M8b-DESIGN.md) | Independent processes publish/open the existing synchronization objects and contend through their existing syscalls. |
| M8c | [Message handle attachments](M8c-DESIGN.md) | Messages delegate exact objects with reduced rights, including unpublished reply endpoints, with transactional allocation-free receive and explicit cycle rejection. |

Each part depends on independent acceptance of its predecessor, has its own
running-guest demonstration and failure/concurrency qualification, and preserves
prior capabilities. M9 and subsequent milestone numbers remain unchanged.

M8a establishes the common naming and authority mechanism; M8b extends supported
object types rather than introducing another directory API. M8c adds copy-style
handle delegation and defines in-transit authority, receiver installation backing
and cycle prevention. Its initial supported attachment types are endpoints,
mutexes and semaphores; directory and thread completion attachments are explicitly
unsupported. The assigned M8c design rejects queue-reference cycles explicitly; reference
counting alone would not reclaim them.

M12 independently requires userspace spawn with explicit startup handle grants at
equal or reduced rights, including directory handles. It should reuse applicable
M8c grant/installation machinery. No part of M8 implements spawn, shared user
memory, identity ACLs, sandbox policy, RPC, durable messaging or timeouts.

The split designs retain the previous review feedback: explicit slot states,
reservation storage ownership and shutdown behavior, finite preemptible copies
without external waits while reserved, publication-time immutable rights ceilings,
and allocation-free receive into resident writable buffers. M8c explicitly extends
the last-receiver rule to count in-transit RECEIVE grants.

Design work remains on local `milestone_08_dev`, based on accepted integration
`fdceea44afd87324365a25c04cf788c2de44284a`; accepted M7 is
`22e2be5ea6a774a8e52c302b9910ccb3295c51fe`. No executable code changed and no
build, guest or hardware qualification was run during preparation of these proposals. Implementation
branches/tags follow the suffix convention in git_for_gultall.md; this design-only
branch is not an accepted M8 tag or implementation handoff. Nothing is published.
