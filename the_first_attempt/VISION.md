# Pingu Operating System: Founding Vision

## Purpose

Pingu is a new general-purpose operating system for modern 64-bit computers. It is intended to be designed by a human (me, the founder) in close collaboration with AI agents and to be largely developed by AI agents. The founder retains the ability to make direct changes to the codebase, and the codebase should be architected to be understandable and editable by a human, but the working assumption should be that development will largely be delegated to AI agents.

The architecture should not depend on the continued availability of a particular AI model, agent framework, or development tool. Its contracts and implementation must remain intelligible independently of the conversations that produced them.

Pingu exists because the founder wants it to exist. It may produce a novel outcome, or use a novel combination of features, or introduce original ideas. But it does not need an architectural thesis that existing system software is inadequate or insufficient. Where existing state of the art exists, Pingu may freely adopt it.

Its ultimate goal is to become a usable, understandable, maintainable operating system, rather than remain a kernel demonstration.

## Intended experience

Pingu should provide a complete graphical personal-computing environment.

A relatively simple, traditional desktop resembling Windows 2000 is perfectly acceptable, and in fact desirable.

For no particular reason, it is especially important that Pingu have a boot-time splash screen resembling classic Mac OS 8, but with a Pingu cartoon character instead of a Happy Mac logo.
Pingu is the codename for the operating system, but it may not be the public name under which it is released, so it should not overly lean into the mascot character, outside of where it is explicitly specified.

The system should support windows, keyboard and mouse interaction, a terminal, a shell, basic file management, a text editor, and ways to run software development tools (compilers, interpreters, ...) for the purpose of local software development.

I should be able to boot Pingu, connect to a network, retrieve source code, edit it, compile or interpret programs, run them, and save work persistently.

Visual sophistication is less important than correctness, responsiveness, and usefulness.

## Hardware

The initial architecture is x86-64, supporting Intel and AMD processors.

QEMU should be the primary automated development environment, but Pingu must also work on a designated commodity PC, initially a ThinkPad P16 Gen 2.
Pingu may also be evaluated against Bochs, CHV, FireCracker, ... or other x86 emulators or virtualizers, but QEMU remains the primary test and dev environment.

The architecture should not fundamentally prevent future ports.

The system should support:

- SMP and multithreaded applications.
- Virtual memory and process isolation.
- Efficient, responsive scheduling.
- Storage devices and persistent filesystems.
- Networking (wired networking is critical, with wireless networking possible even if not initially implemented).
- Sound output should be possible, even if not initially implemented.
- Graphical display and input.
- Interrupt-driven device operation.
- Asynchronous device I/O and DMA where appropriate.
- USB and other devices necessary for the initial workstation.
- Basic platform management, including battery operation.

Native GPU acceleration is not initially essential. Software rendering and firmware-provided framebuffers are acceptable if they can support a usable graphical environment.

Broad hardware compatibility is not an initial goal.

Pingu should eventually be capable of hosting virtual machines using hardware-assisted virtualization on supported processors. Host virtualization need not be implemented in the first release, but the kernel architecture should preserve a credible path to it. The technical lead should identify architectural dependencies and determine whether any foundational decisions must be made early.

## Software and development

Pingu should expose its own coherent native application interfaces.

Source portability from existing software ecosystems is desirable where practical, but adopting Linux's binary ABI is not a goal.

Existing compilers, interpreters, libraries, and software may be reused when technically appropriate.

Pingu should support a meaningful native software-development workflow, including building and running a simple graphical program locally.

Complete self-hosting is a future ambition, not necessarily a first-release requirement.

## Security and reliability

Applications should have meaningful isolation from one another and from the kernel.

The operating system should support multiple user identities and provide a useful application-sandboxing model.

It should define resource ownership, access control, and appropriate privilege boundaries.

Ordinary application crashes must not bring down the operating system.

Resource exhaustion, device failure, storage errors, and unexpected shutdown must have defined behavior.

Persistent data should have sensible durability and recovery guarantees.

The operating system should eventually support dependable system updates and recovery from unsuccessful updates.

Except where otherwise specified, precise architectural mechanisms are not predetermined.

## Engineering principles

Prioritize:

- Correctness.
- Architectural coherence.
- Understandability and maintainability.
- Practical security and reliability.
- Responsive performance.
- A useful end-to-end system.

Prefer established engineering techniques when they fit.

Avoid speculative abstraction and unnecessary complexity.

Novelty is welcome when it is useful, but it is not a requirement.

Choose technologies, languages, and internal architectures based on their suitability for this project.

## Development model

The project is developed by one founder with substantial AI-agent assistance.

There is no large engineering team, dedicated group of subsystem maintainers, or fixed release date.

This makes architectural simplicity, debuggability, reproducible builds, and comprehensible subsystem boundaries particularly important.

## Release expectations

The first meaningful release should be a genuinely usable developer workstation, not merely an OS that boots and displays a screenshot.

It should be achievable through incremental, testable implementation milestones.

Intermediate milestones may be functional and distributable without changing the intended final release contract.

The technical lead should propose a precise definition of the first meaningful release as part of the design process, for founder approval.

## Architectural preferences

These are my initial architectural preferences, not immutable requirements. You should respect them unless you can make a technically persuasive case that an alternative would better satisfy the project's goals and engineering principles. A preference may be challenged because it is infeasible, introduces disproportionate complexity, creates significant architectural constraints, or conflicts with another important objective. Do not challenge preferences merely to introduce novelty or revisit settled matters without a substantive reason.

- Pingu is a monolithic modular kernel;
- The core of Pingu is written in Rust. There may be assembly, unsafe code, a layer of C glue code, or other languages where they make sense. Userspace tools may be ported to Pingu even if not written in Rust;
- Prefer a coherent kernel object model for resources exposed across subsystem or kernel/userspace boundaries. Evaluate whether common lifetime, naming, reference, and access-control mechanisms are appropriate. Do not require every internal kernel entity to participate in a universal object hierarchy;
- Pingu should adopt an ACL model for filesystem security, where files have owners (which are users), users may have zero or more "tags" associated to their identity, and files may have 0 or more tag permissions, and one world permission.

## Your task

Work with me to discover and establish the requirements and architecture needed to realize this vision.

Exercise independent technical judgment.

Ask for my input on consequential or difficult-to-reverse decisions, and on choices that materially affect user or developer experience.

Resolve ordinary technical details yourself.

Produce a coherent architecture that another engineering agent can implement.
