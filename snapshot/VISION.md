# Gultall Operating System: Founding Vision

## Purpose

Gultall is a new general-purpose operating system for modern 64-bit computers, designed by a human founder in close collaboration with AI agents and implemented primarily by AI agents.

The founder retains full authority over the project's direction, architecture, and implementation, including the ability to modify the code directly. The codebase must therefore remain understandable, maintainable, and editable by a competent human systems engineer.

Gultall must not depend on the continued availability of any particular AI model, agent framework, or development tool. Its architecture, interfaces, documentation, and implementation must remain intelligible independently of the conversations and agents that produced them.

Gultall exists because the founder wants it to exist. It does not need to demonstrate that existing operating systems are inadequate, nor must it introduce novel architecture to justify its existence. It should adopt established state-of-the-art techniques when appropriate and pursue original ideas when they offer meaningful advantages.

The goal is to build a complete, usable, understandable, and maintainable operating system, not merely a kernel demonstration or an academic experiment.

## Intended user experience

### General environment

Gultall should ultimately provide a complete graphical personal-computing environment, suitable for daily use by the founder.

Its desktop should resemble the traditional Windows 95 through Windows 2000 experience: conventional windows, menus, a taskbar, application launching, familiar controls, and straightforward interaction. Modern implementation techniques should be preferred where they improve correctness, maintainability, or performance.

Visual sophistication is less important than correctness, responsiveness, consistency, and practical usefulness.

The system should provide:

- A graphical desktop with movable, resizable windows.
- Keyboard and mouse interaction.
- A terminal and conventional command-line shell.
- File management and a graphical text editor.
- Basic system configuration and management tools.
- Support for running and developing native software.
- Networking and persistent storage.

A normal development workflow should allow the founder to boot Gultall, connect to a network, retrieve or create source code, edit it, compile or interpret programs, execute them, and save work persistently.

The graphical environment should appear early in development. A minimal compositor, working terminal, and basic text editor are preferable to postponing graphical integration until the underlying operating system is otherwise complete.

The compositor must run as a userspace process and use defined kernel interfaces. It must not be implemented as part of the kernel.

### Unix-like user environment

Gultall should provide a familiar Unix-like command-line environment, even though its kernel architecture, native APIs, process model, and security mechanisms need not follow Unix conventions.

The system should expose a coherent hierarchical filesystem namespace rooted at `/`, including conventional absolute and relative paths, working directories, mount points, and file operations.

Executable lookup, directory enumeration, and ordinary file access must operate through the same filesystem namespace, subject to applicable permissions. Executables must not exist in a special namespace that cannot be inspected or navigated through ordinary filesystem operations.

The shell and standard utilities should follow established Unix conventions where practical, including:

- Familiar commands such as `ls`, `cat`, `cp`, `mv`, `rm`, `mkdir`, and `pwd`.
- Conventional path and working-directory semantics.
- Command arguments, environment variables, and exit statuses.
- Pipes, redirection, and background execution.
- Useful shell scripting and command composition.
- Conventional file creation, replacement, and deletion behavior.

Deviations from familiar conventions should be deliberate, justified, and documented. Implementation convenience alone is not sufficient justification.

Native security mechanisms and application sandboxing must not unnecessarily compromise the ordinary interactive user's experience. Sandboxing is an explicit restriction on authority, not an implicit requirement that normal user sessions operate inside artificially restricted filesystem views.

Gultall need not implement every POSIX interface or provide Linux binary compatibility to achieve this experience.

### Boot and graphical identity

Gultall should have a recognizable boot experience inspired by classic Mac OS 8/9, featuring a Gultall cartoon character in place of the Happy Mac logo.

The splash screen should display useful system information and visible progress through boot stages before transitioning to the desktop.

The kernel should launch an initial userspace program, `init`, responsible for starting system services and eventually the graphical environment. The final boot architecture should clearly distinguish kernel initialization, userspace service initialization, and graphical session startup.

The splash screen and basic graphical output should be introduced early, without requiring a complete desktop environment.

Gultall and its native userspace programs should prefer JSONC for human-editable configuration.

### Command discoverability

Gultall should encourage self-documenting command-line programs.

Define a versioned, language-independent command-description format that can be embedded in ELF executable metadata. This description should provide sufficient information to document a program's purpose, invocation syntax, arguments, options, subcommands, and other useful command-line behavior.

Native development libraries should make it straightforward to generate both argument parsers and embedded documentation from a common interface definition, avoiding divergence between the program's actual behavior and its documentation.

A `man` utility should be able to inspect compliant executables and display useful documentation without executing them. The same metadata should be available to graphical documentation tools, potentially resembling the Windows 95 Help experience.

Programs ported from source should include a Gultall-format manual to the extent possible, integrating as much applicable upstream documentation as practical into the Gultall-ported executable. Documentation must describe the behavior and features available in the port and preserve required upstream attribution and licensing. This does not require replacing the upstream argument parser with a generated Gultall parser. Binary-only ports are exempt from embedded-manual integration; conventional external documentation remains an allowed fallback for those programs and for documentation that cannot be integrated.

The design should permit future uses such as command discovery, shell completion, and graphical argument interfaces without requiring all such consumers to be implemented initially.

## Hardware and platform support

### Initial targets

The initial architecture is x86-64, supporting Intel and AMD processors.

Gultall must support both:

- QEMU as its primary automated development and testing environment.
- A designated physical computer, initially a founder-provided ThinkPad P16 Gen 2.

The exact hardware configuration of the designated machine should be documented and used to guide driver development and hardware qualification. The [ThinkPad hardware planning record](docs/THINKPAD-HARDWARE.md) links captured evidence and milestone-specific open questions.

Gultall must boot on physical hardware as early as feasible and preserve that capability throughout subsequent development. Real-hardware support is a continuous requirement, not a final integration exercise.

QEMU should initially use virtio devices where appropriate, including storage, graphics, input, networking, entropy, and audio.

The physical hardware target should eventually support its built-in keyboard, trackpad and TrackPoint, USB storage and pointing devices, internal storage, and wired networking through an appropriate adapter. Wi-Fi and Bluetooth may be deferred.

Broad hardware compatibility is not an initial goal. Supporting one real machine correctly is preferable to implementing broad but incomplete device support.

Other emulators and virtualization environments may be used when useful.

The architecture should not unnecessarily prevent future ports to other processor architectures or hardware platforms.

### Execution and devices

Gultall should support:

- Symmetric multiprocessing and multithreaded applications.
- Virtual memory and process isolation.
- Preemptive, responsive scheduling.
- Interrupt-driven device operation.
- Storage devices and persistent filesystems.
- Graphical display and input devices.
- Networking, with wired networking prioritized.
- Audio output.
- USB and other devices required by the initial workstation.
- Asynchronous I/O and DMA where appropriate.
- Basic platform and power management.

Native GPU acceleration is not initially required. Firmware-provided framebuffers and software rendering are acceptable when they can provide a usable graphical environment.

The operating system should function on both AC power and battery. It need not initially match the battery efficiency of mature commercial operating systems, but should avoid architectural choices that impose unnecessary power consumption, such as persistent busy-waiting when a processor can sleep.

The design should provide for appropriate platform power management and ACPI integration. Suspend and hibernation may be deferred, but should not be made impractical by the driver or power-management architecture.

### Virtualization

Gultall should make isolation a first-class capability that people can use from the shell or desktop. A sandbox lets a user run an individual Gultall process with limited authority. A hardware-assisted virtual machine lets a user run Linux processes under their own guest kernel or boot a separate instance of Gultall. In both cases, the user should be able to see and control which resources the workload receives.

M56a through M57c deliver these capabilities before v0.1 qualification. The technical lead should identify foundational architectural decisions that could materially affect future virtualization support and address them when necessary, without prematurely implementing a hypervisor.

## Software and development environment

Gultall should expose coherent native APIs for applications and system services.

It should support porting existing software from source, using compatibility libraries and targeted modifications where appropriate. Adopting the Linux binary ABI or implementing a complete Linux personality is not a goal.

Existing compilers, interpreters, libraries, and applications should be reused when technically suitable and compatible with the project's licensing requirements.

The operating system should support at least one compiled language and one interpreted language, with the ability to develop both command-line and graphical programs directly on Gultall.

A complete IDE is not required. A practical editor, compiler or interpreter, command-line environment, and supporting development utilities are sufficient initially.

Complete self-hosting is a longer-term ambition rather than a prerequisite for the first meaningful release.

### Filesystems and storage

Gultall should provide a conventional, unified filesystem hierarchy supporting multiple mounted filesystems and storage devices.

It should support exchanging files with other operating systems through common removable-media formats, including FAT32 and exFAT.

The intended native persistent filesystem is ext4, subject to technical evaluation of the implementation and maintenance burden.

The VFS must distinguish filesystem-independent operations from filesystem-specific implementations. An initial in-memory filesystem should remain a legitimate filesystem backend as additional persistent filesystems are introduced.

Early filesystem implementations may expose only a subset of eventual functionality, but their existing operations must be correct and must not depend on arbitrary fixed object populations or special-case path lookup.

Persistent storage must eventually provide defined write, flush, and recovery semantics appropriate for a usable workstation.

## Security and reliability

### General principles

Gultall should provide meaningful isolation between userspace processes and the kernel, and eventually between applications and users.

The operating system should support:

- Multiple user identities and authentication.
- Resource ownership and access control.
- Explicit privilege boundaries.
- First-class application sandboxes.
- Predictable behavior under resource exhaustion and device failure.
- Recovery from ordinary application and service crashes.

Ordinary application failures must not bring down the kernel.

Operations that can fail must represent and handle failure appropriately. Memory exhaustion, invalid inputs, device errors, partial initialization, and ordinary resource exhaustion must not be treated as impossible conditions.

Security and reliability capabilities may be introduced incrementally. Sophisticated policies and recovery mechanisms should not delay unrelated early functionality, but foundational memory safety, isolation, ownership, and concurrency correctness must be established when the corresponding mechanisms are introduced.

### Users and administration

Gultall should support multiple authenticated users, with username/password authentication and protected credential storage.

The graphical login experience should resemble the conventional Windows NT model.

Ordinary sessions should run with the authority of the authenticated user. A privileged `Administrator` identity should exist but be disabled by default.

A `runas` facility should permit launching programs under another user identity after appropriate authentication and authorization, both from the command line and graphical environment.

Administrative authority should not require switching into an unconventional filesystem namespace or an artificial administrative browsing mode.

An initial implementation may support only one authenticated graphical session.

A compositor crash may terminate the graphical session and require the user to log in again, but should not ordinarily require rebooting the operating system.

### Filesystem permissions

Gultall should use a native ACL-based filesystem permission model rather than requiring traditional Unix permission bits to be the fundamental authority mechanism.

Files should have an owning user. Users may have zero or more associated tags. File permissions should be expressible for the owner, associated tags, and other users through a world/default permission category.

Users and tags have stable UUIDs. Native file ownership and tag ACLs use those UUIDs across installations. An ordinary mount enforces each file's ACL. Files created on the same volume may belong to users from different installations.

Directories define default ACLs that are copied to new children at creation. A creator may override the default with an explicit access ACL. Later edits to a directory default apply to future children. Executable files require an explicit execute grant on the file or in the directory default.

The permission model must coexist with conventional Unix-like file navigation and shell behavior.

### First-class sandboxes

Sandboxes should be first-class kernel-managed execution and authority boundaries.

A sandbox should define a coherent set of resources and authority available to processes executing within it, rather than requiring containment to be assembled from unrelated independently configured facilities.

A sandbox should be able to specify:

- Accessible kernel objects, handles, and services.
- Filesystem and namespace visibility.
- Permitted operations on accessible resources.
- Memory and other resource limits.
- CPU affinity and, where supported, CPU allocation constraints.
- Process membership and authority inheritance.
- Controlled delegation of authority.

Sandboxes should be creatable and usable from both command-line and graphical interfaces.

A sandbox need not correspond to a restricted filesystem root. It may expose an ordinary namespace with reduced authority, a restricted namespace, or no filesystem namespace at all.

Processes must not be able to acquire authority outside their sandbox merely by knowing an object name or filesystem path.

The technical lead should define lifecycle, inheritance, delegation, and eventual revocation semantics. The complete implementation may be deferred until a concrete milestone requires it.

## Kernel architecture and engineering requirements

### Architecture

Gultall should use a modular monolithic kernel.

The kernel and core system services should be implemented primarily in Rust. Assembly, carefully justified unsafe Rust, C interoperability, and other languages are acceptable where technically appropriate. Userspace applications may be written or ported in other languages.

The kernel should adopt a coherent object model for resources that cross subsystem or kernel/userspace boundaries.

Common mechanisms for object identity, lifetime, references, handles, and access control should be evaluated where they provide meaningful consistency. Internal implementation details of individual subsystems need not participate in a universal object hierarchy.

The technical lead should evaluate whether a Windows NT-inspired object system is appropriate and present a reasoned recommendation before committing to one.

The kernel architecture should favor understandable, maintainable, established designs without unnecessary generality or speculative abstraction.

### Foundational correctness

Incremental development must not compromise the correctness or extensibility of kernel foundations.

Early implementations should support deliberately limited functionality, but their mechanisms must be sound within their defined scope and capable of reasonable growth.

In particular:

- Do not impose arbitrary fixed limits on processes, threads, handles, files, memory allocations, or other fundamental resources merely for implementation convenience.
- Resource capacities should derive from available resources, justified architectural constraints, or actual hardware limitations.
- Allocation and other fallible operations must expose and handle failure.
- Resource ownership, lifetime, cleanup, and concurrency semantics must be correct from the first implementation.
- Partial initialization and failure paths must be handled explicitly.
- User/kernel isolation and userspace memory validation must be maintained.
- Temporary milestone assumptions must not become permanent architectural constraints.

Fixed-capacity structures are acceptable where their bounds are inherent to hardware, explicitly justified, or part of a sound bounded-resource design. Arbitrary global capacity ceilings that unnecessarily constrain the operating system are not.

The smallest implementation that satisfies a demonstration is not necessarily an acceptable implementation. The standard is the smallest **sound** implementation of the intended capability.

### SMP and synchronization

The kernel must support genuine concurrent execution on multiple processors from its initial implementation.

Do not serialize unrelated kernel operations through a global execution lock or similarly broad synchronization mechanism.

Shared state must have explicit ownership and synchronization rules. Locks may be global where they protect genuinely shared resources, but their scope must be justified and should not unnecessarily prevent independent operations from progressing concurrently.

Synchronization must correctly account for interrupt context, CPU-local state, memory ordering, resource lifetimes, and relevant lock-ordering requirements.

Scheduling and synchronization policies may initially be simple. Correctness is mandatory; advanced optimization and scalability mechanisms may be introduced when justified by actual requirements.

### Simplicity and extensibility

Prefer the simplest correct mechanism that supports the current capability while preserving a credible path to future requirements.

Do not build comprehensive infrastructure for hypothetical workloads before it is exercised by real functionality.

Conversely, do not use temporary shortcuts that make the next foreseeable capability require a fundamental rewrite.

Architectural boundaries should be introduced when they clarify ownership, establish necessary contracts, or permit genuinely independent implementations. They should not exist solely to anticipate speculative extensions.

Optimize for clarity and structural soundness first, then improve performance where measurement or concrete requirements justify it.

## Code quality and documentation

Gultall's implementation must remain readable and understandable to a human systems engineer.

Source code should use conventional formatting, spacing, naming, and organization for its implementation language.

Rust code must pass `rustfmt` and a documented project-wide Clippy lint configuration without unexplained warnings.

Public APIs and significant cross-subsystem interfaces must be documented using appropriate language conventions, including Rust `///` and `//!` comments.

Interface documentation should describe relevant contracts, ownership, lifetimes, errors, concurrency requirements, and invariants.

Private implementation details do not require exhaustive documentation. Comments should explain non-obvious behavior or constraints rather than restating straightforward code.

Unsafe code must document the safety invariants on which its correctness depends.

Subsystem documentation should describe major responsibilities, boundaries, dependencies, and architectural decisions sufficiently for another engineer or agent to understand and modify the implementation.

Documentation must be maintained alongside implementation changes. Architectural knowledge must not exist only in agent conversations or implementation reports.

Prefer clear code and concise, accurate documentation over excessive commentary or complicated code compensated for by extensive explanations.

## Development model

### Project tooling interface

Gultall uses `just` as its project tooling interface. A repository-root `justfile` must provide the documented entry points for building, running, testing, formatting, linting, and milestone qualification. Recipes may invoke Cargo and other underlying tools; contributor-facing workflow documentation must use the corresponding `just` commands.

### Founder and agents

Gultall is developed by one founder with substantial AI-agent assistance.

There is no large engineering team, dedicated group of subsystem maintainers, or fixed delivery date.

The development process should therefore optimize for:

- Rapid, observable progress.
- Small and reviewable changes.
- Correct and maintainable code.
- Clear documentation.
- Reproducible builds.
- Effective diagnostics and debugging.
- Frequent opportunities for architectural correction.

Agents should exercise independent technical judgment and resolve ordinary implementation details without requiring constant founder intervention.

Consequential architectural decisions, difficult-to-reverse choices, significant departures from established operating-system conventions, and changes affecting user or developer experience require founder consultation.

The founder should not need to exhaustively specify conventional behavior to prevent surprising implementation choices.

### Vertical development

Gultall must be built as a succession of small, sound, vertically integrated operating systems, each incrementally more capable than the previous one.

Development should prioritize concrete improvements to the running system over broad horizontal implementation of infrastructure.

Each milestone should introduce a narrowly scoped, observable capability, preserve previously working functionality, and leave the operating system bootable and testable.

Milestones should be organized around what the operating system can demonstrably do, not primarily around the internal subsystems that have been implemented.

Early development should minimize the breadth of functionality, not the correctness or quality of its foundations.

Simplified policies and implementations are acceptable where their limitations are explicit and they do not compromise correctness or create foreseeable architectural problems.

For example, early milestones may use in-memory filesystems, permissive authorization policies, basic scheduling algorithms, software rendering, and limited device support.

Such simplifications must not justify arbitrary resource limits, unsound concurrency, infallible allocation assumptions, missing cleanup, or inconsistent system interfaces.

The system should become progressively more useful to the founder, with an early emphasis on:

- Booting and running on actual hardware.
- Genuine userspace execution and scheduling.
- Filesystem access and familiar command-line tools.
- Keyboard, pointer, and graphical interaction.
- A minimal graphical desktop, terminal, and editor.
- Removable and persistent storage.
- Synchronization and IPC.
- Networking and native software development.

These priorities establish direction rather than a rigid dependency sequence.

### Milestone scope

Each milestone should generally deliver one independently meaningful capability.

When a proposed milestone contains several independently useful features or requires a large integration effort, it should be decomposed into smaller milestones with observable intermediate results.

A milestone may introduce supporting internal mechanisms, but those mechanisms should be limited to what is necessary to deliver its intended capability correctly.

Temporary scaffolding must be disclosed, including its limitations and intended replacement boundary.

Host-side test tools may automate input, observe output, and inspect system state, but must not substitute for functionality claimed to exist within the guest operating system.

The founder should be able to boot the current milestone and directly observe the system's behavior.

### Testing and review

Testing should combine focused implementation tests, integration demonstrations, and deliberate system qualification.

Implementation agents should run tests relevant to their changes during development, including targeted regression tests where appropriate.

Expensive comprehensive tests should normally be reserved for milestone qualification, architectural integration points, releases, and changes whose risk justifies broader validation. Repeatedly running unrelated system-wide tests after every small change should be avoided.

Each milestone must establish:

1. That the new capability works as specified in the running operating system.
2. That previously delivered capabilities continue to work.
3. That the implementation is correct within its defined scope.
4. That ownership, concurrency, error handling, and resource exhaustion have been addressed appropriately.
5. That the implementation provides a sound foundation for foreseeable subsequent development.
6. That limitations, temporary mechanisms, and deferred work have been accurately disclosed.

Independent milestone review should inspect actual code and behavior rather than relying solely on implementation-agent reports.

A successful demonstration does not excuse unsound engineering. Conversely, a technically sophisticated mechanism is not a substitute for delivering the promised user-visible behavior.

Real-hardware tests should be performed at appropriate milestones and qualification checkpoints. Hardware-specific capabilities must be verified on the designated hardware rather than inferred solely from QEMU behavior.

### Reviewability and continuous correction

The development process should maintain short feedback loops between implementation, observation, review, and correction.

Code and documentation should make it straightforward for the founder to inspect a change, understand its purpose, question its design, and redirect subsequent work.

Important architectural decisions and their rationale must be recorded in the project documentation.

Agents must identify significant departures from intended functionality, established conventions, and previously approved architecture. They must not silently reinterpret incomplete implementations or test scaffolding as completed product capabilities.

The project should favor incremental architectural evolution informed by working software over attempting to design every subsystem in its final form before implementation begins.

## Engineering priorities

When making tradeoffs, prioritize:

1. Correctness and sound kernel foundations.
2. Architectural coherence and maintainability.
3. Readability, documentation, and reviewability.
4. Concrete end-to-end functionality.
5. Practical security and reliability.
6. Responsive performance and reasonable scalability.
7. Established engineering techniques and appropriate reuse.

These priorities should be balanced rather than applied as an inflexible numerical ranking.

In particular, architectural completeness must not indefinitely postpone useful functionality, and rapid visible progress must not justify incorrect or structurally unsound implementations.

Novelty is neither required nor inherently valuable. Adopt it when it provides a demonstrable benefit.

## Release expectations

The first meaningful release should be a genuinely usable developer workstation, not merely an operating system that boots or displays a desktop screenshot.

The system should eventually support graphical interaction, persistent storage, networking, software development, ordinary system administration, and practical installation on the designated hardware.

The development process should recognize intermediate levels of usefulness before the complete release contract is satisfied.

Intermediate milestones may produce functional, distributable systems without changing the eventual release goals.

The technical lead may propose changes to milestone sequencing, scope, or release requirements when technically justified. Substantive changes require founder approval.

Gultall's own source code will be licensed under Apache License 2.0. Independently distributed third-party applications and libraries may retain their own compatible distribution terms. The licensing implications of incorporating external code into Gultall components must be evaluated appropriately.

## Architectural authority and initial assignment

This document defines Gultall's product vision, engineering principles, and architectural requirements.

`milestones/` defines the intended development progression, including the capabilities and acceptance criteria of each milestone. The milestone plan is authoritative regarding intended functionality, but its technical details, dependencies, and sequencing may be challenged when justified by sound engineering considerations.

Neither document is intended to prescribe every implementation detail.

### Roles and decision authority

The founder retains final authority over the project's architecture, product behavior, milestone scope, and release requirements.

The technical lead is expected to exercise independent engineering judgment, not merely implement the documents literally.

The technical lead should:

- Respect established requirements and architectural preferences unless there is a substantive technical reason to challenge them.
- Identify consequential ambiguities, contradictions, missing dependencies, and difficult-to-reverse architectural decisions.
- Propose alternatives with clear explanations of their benefits, costs, and consequences.
- Consult the founder on decisions that materially affect architecture, user experience, developer experience, or the approved milestone plan.
- Resolve ordinary implementation details independently.
- Prefer understandable, maintainable, established engineering solutions over unnecessary novelty or complexity.
- Preserve the ability to evolve the system through small, sound, vertically integrated increments.

The technical lead must not silently change product requirements, remove milestone deliverables, or reinterpret incomplete mechanisms as completed functionality.

Proposed changes to the founding vision, milestone requirements, or consequential architectural decisions require founder approval before becoming authoritative.

### Initial assignment

Read `VISION.md` and the [milestone index](milestones/README.md), then read the milestone files in full.

Your initial responsibility is to establish the technical foundation and implementation approach needed to begin developing Gultall.

Proceed as follows:

1. **Review the requirements.** Identify contradictions, important ambiguities, missing dependencies, technically unsound assumptions, and requirements that would introduce unnecessary complexity. Distinguish genuine architectural concerns from ordinary implementation choices.

2. **Evaluate the milestone progression.** Determine whether the milestones can be implemented in the proposed order, whether their acceptance criteria are sufficiently precise, and whether any milestones should be decomposed or reordered. Preserve all intended capabilities and goals. Do not modify the approved milestone plan without founder approval.

3. **Establish the foundational architecture.** Propose the kernel structure, boot approach, execution and memory model, syscall conventions, synchronization foundations, hardware interfaces, and other architectural decisions necessary to implement the initial milestones correctly. Identify architectural constraints imposed by later requirements, but do not design or implement future subsystems in unnecessary detail.

4. **Identify consequential decisions.** Present decisions requiring founder input, together with the recommended choice, alternatives, tradeoffs, and implications. Do not request approval for routine engineering details.

5. **Prepare the initial implementation.** Once consequential decisions are resolved, produce the architecture documentation, implementation conventions, build and test infrastructure requirements, and precise acceptance criteria needed for an engineering agent to implement Milestone 0.

### Scope and execution discipline

Do not attempt to fully design the entire operating system before implementation begins.

Establish enough architecture to ensure the initial implementation is sound and does not foreclose foreseeable requirements. Subsequent architectural details should be refined as concrete milestones require them.

Development must remain vertical and incremental. Each milestone should deliver observable functionality in the running operating system while preserving previously working capabilities.

Do not trade foundational correctness for faster demonstrations. Conversely, do not delay working functionality to implement sophisticated frameworks, policies, or generalizations that are not yet needed.

Keep the architecture and its rationale documented in the repository. Do not rely on conversation history or undocumented agent assumptions as the source of technical decisions.

### Initial deliverables

Before implementation of Milestone 0, provide:

- A concise review of the founding vision and milestone plan, identifying any issues requiring resolution.
- A proposed foundational architecture, with explicit rationale for consequential decisions.
- A record of approved architectural decisions and known deferred questions.
- An implementation-ready specification for Milestone 0, including observable acceptance criteria and appropriate testing.

Present consequential findings and recommendations to the founder before proceeding with implementation.

**Do not begin implementing Milestone 0 until the founder has approved the foundational architecture and authorized implementation.**

The objective is to complete a real, usable operating system through sound engineering, visible incremental progress, and a development process that remains understandable and steerable by its founder.
