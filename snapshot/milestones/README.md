# Gultall Operating System: Implementation Milestones

Milestones are listed in implementation order under their phase. Each file is named for its milestone ID without the `M` prefix and grouped by its number. For example, M10 is in [`10/10.md`](10/10.md) and M28a is in [`28/28a.md`](28/28a.md).

## Milestone development requirements

The milestones below define a progression from a minimal multiprocessor kernel to a usable graphical developer workstation. Each milestone must leave a bootable system, preserve previously demonstrated behavior, and add a narrowly scoped, observable capability. The founding vision's requirements for correctness, concurrency, resource management, interface documentation, and architectural coherence apply throughout.

Limited early functionality is acceptable; incorrect foundations are not. Temporary policies and scaffolding must be identified explicitly. Arbitrary global resource limits, infallible operations, unsound synchronization, and special-case implementations that undermine the next foreseeable capability are unacceptable.

QEMU is the primary automated test platform. Requirements targeting the designated ThinkPad must be exercised on that machine, rather than inferred from emulation. A host harness may automate or observe a demonstration, but cannot substitute for functionality claimed to exist in the guest.

Starting with M12c, each milestone must update the authoritative OS version configuration to its own milestone identifier (including subdivision suffixes), package that value, and verify agreement with the kernel-rendered splash. M12c defines the source path/schema and early-boot handoff. Version text identifies the development image; only independent review and the published milestone tag establish acceptance.

The technical lead may propose milestone subdivisions or changes in ordering, but may not silently delete or weaken goals. Substantive changes require founder approval. A milestone's completion requires both a working demonstration and review of the underlying implementation.

<a id="boot-time-qualification"></a>

### Milestone metrics

The independent reviewer collects [milestone metrics](../METRICS.md) only
after the implementation has passed review and is ready for publication.
This timing applies to routine boot comparisons mentioned in earlier
milestone demonstrations and design documents. Functional boot, recovery,
and application launch checks remain part of ordinary verification.

### GUI design references

For milestones that introduce, extend, or qualify desktop UI, use the approved appearance and interaction decisions in the [GUI design guardrails](../gui_mockups/GUI-DESIGN.md) during design, implementation, and review. Compare the delivered UI with the applicable [annotated list of visual references](../gui_mockups/GUI-DESIGN.md#visual-reference-files). The written decisions govern where artwork differs. Exact metrics and colors are provisional, and each milestone delivers only its scheduled capabilities. Apply historical UI references according to the design document’s behavioral precedence rules.

## Architecture preparation

Milestones marked `Architecture: Required` must undergo a dedicated technical design phase before implementation. The technical lead must establish the consequential interfaces, invariants, ownership models, and subsystem boundaries required by the milestone, obtaining founder approval for significant decisions.

Milestones marked `Architecture: Focused review` require a bounded design review of the specified concerns, without a separate comprehensive architecture phase unless consequential unresolved decisions are discovered. Unmarked milestones should proceed directly to implementation using accepted architectural contracts. Any milestone may be escalated for architectural review if implementation reveals a material architectural gap or contradiction.

## Phase 1: Kernel foundations and userspace execution

- [M0: Multiprocessor kernel and userspace scheduling](0/0.md)
- [M1: Framebuffer console and ThinkPad boot](1/1.md)
- [M2: Initial graphical boot splash](2/2.md)
- [M3: Userspace virtual-memory allocation](3/3.md)
- [M4: Demand paging and overcommit](4/4.md)
- [M5: Committed memory and OOM recovery](5/5.md)

## Phase 2: Synchronization and IPC

- [M6: Mutexes](6/6.md)
- [M7: Semaphores](7/7.md)
- [M8a: Interprocess byte messages and named rendezvous](8/8a.md)
- [M8b: Interprocess mutexes and semaphores](8/8b.md)
- [M8c: Handle attachments to interprocess messages](8/8c.md)

## Phase 3: VFS and executable loading

- [M9a: Fallible kernel object allocator](9/9a.md)
- [M9b: VFS namespace and ramfs](9/9b.md)
- [M9c: Userspace filesystem integration](9/9c.md)
- [M9d: Slab-backed IPC objects and handles](9/9d.md)
- [M10: Executables from the VFS](10/10.md)

## Phase 4: Input, init, shell, and command documentation

M11–M13c are developed and qualified on QEMU only. M14 integrates and qualifies their end-to-end functionality on the designated ThinkPad. M15a adds text-terminal ANSI escape support, M15b adds command definitions and plain manuals, M15c adds rich manual rendering, M15d adds interactive paging, and M15e establishes proper console and input handling, with QEMU-only acceptance permitted for M15b/M15c and QEMU plus ThinkPad approval required for M15d/M15e; M15a and earlier physical qualification requirements remain unchanged.

- [M11a: VFS device nodes and ioctl](11/11a.md)
- [M11b: Virtio keyboard device sources](11/11b.md)
- [M11c: Userspace keyboard line input and synchronization](11/11c.md)
- [M12a: Userspace `init` and explicit process spawning](12/12a.md)
- [M12b: Initial local-time policy](12/12b.md)
- [M12c: Real startup-stage reporting and OS version display](12/12c.md)
- [M12d: Seats and init input ownership](12/12d.md)
- [M13a: Initial interactive shell](13/13a.md)
- [M13b: Process environments](13/13b.md)
- [M13c: Shell environment commands, grammar, and PATH](13/13c.md)
- [M14: ThinkPad interactive shell and clock](14/14.md)
- [M15a: ANSI escape support in the text terminal](15/15a.md)
- [M15b: Command definitions and plain manuals](15/15b.md)
- [M15c: Rich manual rendering](15/15c.md)
- [M15d: Interactive manual paging](15/15d.md)
- [M15e: Proper console and input handling](15/15e.md)

## Phase 5: Early graphical desktop

These milestones intentionally precede disk persistence, installation, and user authentication. `init` may start an explicitly identified development session directly. The in-memory VFS is sufficient for the first graphical editor; edited files will become persistent when the later disk milestones are completed.

- [M16: Graphical output and pointer input on QEMU](16/16.md)
- [M17: Userspace compositor](17/17.md)
- [M18a: Basic window management and Menu launcher](18/18a.md)
- [M18b: Window states and task buttons](18/18b.md)
- [M19a: TrueType fonts and shared text rendering](19/19a.md)
- [M19b: Graphical Terminal](19/19b.md)
- [M19c: ANSI escape support in the graphical Terminal](19/19c.md)
- [M19d: Responsive software composition and damage tracking](19/19d.md)
- [M20: Early graphical desktop on the ThinkPad](20/20.md)
- [M21: Minimal graphical text editor](21/21.md)

## Phase 6: Disk I/O, system boot, and host-folder sharing on QEMU

- [M22: QEMU block-device access](22/22.md)
- [M23: Read-only on-disk filesystem](23/23.md)
- [M24: Persistent filesystem writes](24/24.md)
- [M25a: Disk-backed boot and system layout](25/25a.md)
- [M25b: Writable virtio-fs host-folder sharing on QEMU](25/25b.md)

## Phase 7: Physical storage and installation

- [M26: Shutdown and reboot](26/26.md)
- [M27: Boot and persist on a USB drive on the ThinkPad](27/27.md)
- [M28a: Native symbolic links](28/28a.md)
- [M28b: System and data volumes, boot, and recovery](28/28b.md)
- [M28c: Live root remount and durability](28/28c.md)
- [M28d: Rust init](28/28d.md)
- [M28e: Layered settings and init overrides](28/28e.md)
- [M29a: Internal NVMe storage](29/29a.md)
- [M29b: Filesystem inspection and repair](29/29b.md)
- [M29c: Multi-partition GPT editor](29/29c.md)
- [M29d: Replace storage administration syscall 49 with device ioctls](29/29d.md)
- [M30a: Graphical `bitblast` installation on QEMU and the ThinkPad](30/30a.md)

## Phase 8: Shell and command-line improvements

For earlier handoffs and reviews, the former M31a maps to M31b (navigation and aliases), the shell decision formerly in M31b moves to M31a, the job-control work formerly in M31b moves to M31c, and the former M32 maps to M31d (pipelines). Former M33 through M63 move down one number to M32 through M62, retaining subdivision letters. Each M31 part follows independent acceptance of its predecessor, starting from accepted M30a. M32a follows accepted M31j.

- [M31a: Shell direction and feasibility](31/31a.md)
- [M31b: Filesystem navigation, management utilities, and shell aliases](31/31b.md)
- [M31c: Shell job control](31/31c.md)
- [M31d: Pipes and redirection](31/31d.md)
- [M31e: Shell scripts and login startup](31/31e.md)
- [M31f: POSIX compatibility and third-party applet ports](31/31f.md)
- [M31g: Suspend and resume shell jobs](31/31g.md)
- [M31h: Filename globbing, command substitution and stderr redirection](31/31h.md)
- [M31i: Persistent history and interactive editing](31/31i.md)
- [M31j: Assess a Dash port through practical scripting](31/31j.md)

## Phase 9: Users and filesystem security

M32a and M32b each require independent acceptance and a suffixed OS version. M32b follows accepted M32a, and M33 follows accepted M32b.

- [M32a: Users and login](32/32a.md)
- [M32b: Login actions and Welcome](32/32b.md)
- [M33: ACLs, tags, and user-management commands](33/33.md)

## Phase 10: Graphical startup and session integration

After M33, accept M34a (launcher), M34b (window switching), M34c (Find), and M34d (session locking) in order. M35 follows accepted M34d. Each subdivision has independent review, acceptance, and a suffixed OS version.

- [M34a: Expanded launcher and Quick Launch](34/34a.md)
- [M34b: Alt+Tab window switching](34/34b.md)
- [M34c: Find files or folders](34/34c.md)
- [M34d: Session locking and unlocking](34/34d.md)
- [M35: Startup progression through graphical login and desktop](35/35.md)

## Phase 11: Desktop applications and shell integration

Apply the [approved dark visual direction](../gui_mockups/GUI-DESIGN.md#approved-visual-direction-dark-windows-2000-inspired-ui) to application windows, menus, and dialogs throughout M36a–M43d. The [dark style reference](../gui_mockups/00-dark-style-reference.png) illustrates their shared appearance.

From M36 onward, acceptance of each new user-facing desktop application includes a working Menu entry and its own custom application icon under the M34a convention. Verify the shipped icon in Programs, Menu search and Quick Launch. This applies to each game in M36b as well as later applications.

The basic editor was delivered in M21. Enhance it as necessary for persistent user files, but do not create a second editor implementation.

M36a through M36j follow M35 and are accepted in order, each with independent review and a suffixed OS version. M37a follows accepted M36j with independent review, acceptance, and a suffixed OS version. M38a follows accepted M37a, and M38b follows accepted M38a. Each has independent review, acceptance, and a suffixed OS version.

- [M36a: A separate graphical desktop shell](36/36a.md)
- [M36b: Application menus and three graphical games](36/36b.md)
- [M36c: Image Viewer](36/36c.md)
- [M36d: Font Viewer](36/36d.md)
- [M36e: Structured JSON and JSONC Editor](36/36e.md)
- [M36f: Calculator](36/36f.md)
- [M36g: Desktop appearance and mockup review](36/36g.md)
- [M36h: Screenshot](36/36h.md)
- [M36i: Paint](36/36i.md)
- [M36j: Shared surface buffers](36/36j.md)
- [M37a: `Administrator` and `runas`](37/37a.md)
- [M38a: System resource monitor and `fetch`](38/38a.md)
- [M38b: Persistent application crash history](38/38b.md)
- [M38c: Host build performance](38/38c.md)
- [M39a: File Manager and permission editing](39/39a.md)
- [M39b: Shared graphical Open and Save dialogs](39/39b.md)
- [M39c: Clipboard and application Edit menus](39/39c.md)
- [M39d: Lazy executable paging from VFS snapshots](39/39d.md)
- [M39e: File-backed userspace mappings](39/39e.md)
- [M39f: File and directory quarantine](39/39f.md)
- [M39g: Folder actions](39/39g.md)
- [M40a: Desktop icons](40/40a.md)
- [M40b: Desktop status and power/session controls](40/40b.md)
- [M40c: Editor Undo and emoji in Editor and graphical Terminal](40/40c.md)
- [M40d: File Manager drag and drop](40/40d.md)
- [M40e: File Association management](40/40e.md)
- [M40f: Markdown editing and preview](40/40f.md)
- [M40g: Checkers and Minesweeper](40/40g.md)
- [M41a: Minimal static mlibc (ANSI and basic POSIX)](41/41a.md)
- [M41b: Full static POSIX mlibc and threading](41/41b.md)
- [M41c: Small quality-of-life command-line utilities](41/41c.md)
- [M41d: Larger text-processing, archive, and scripting command-line utilities](41/41d.md)
- [M42a: File ownership changes](42/42a.md)
- [M42b: Performance tracking](42/42b.md)
- [M42c: User Manager](42/42c.md)
- [M42d: Graphical Run As](42/42d.md)
- [M42e: Durable ext4 commits](42/42e.md)
- [M43a: Control Panel and settings infrastructure](43/43a.md)
- [M43b: System information, input and appearance](43/43b.md)
- [M43c: System time zone and local time](43/43c.md)
- [M43d: SMBIOS hardware identification](43/43d.md)

## Phase 12: Hardware Enablement

M45c and M45d add hubs and USB Attached SCSI before the shared PCI work.
In earlier handoffs, the former M45c, M45d, M45e and M45f correspond to
M45e, M45f, M45g and M45i respectively. Before the M45h/M45i swap,
M45h referred to awake-idle power and M45i to runtime AML. The former
M45i awake-idle power follow-up is now unassigned debt in
[POWER-003](../qualification/debt/POWER-003.md). M46a follows accepted M45h.

- [M44: Battery and AC status on the ThinkPad](44/44.md)
- [M44b: Power preferences](44/44b.md)
- [M44c: ThinkPad battery life](44/44c.md)
- [M44d: Eliminate the physical RAM direct map](44/44d.md)
- [M45a: USB hot-plug and removable storage](45/45a.md)
- [M45b: USB HID keyboard and mouse hot-plug](45/45b.md)
- [M45c: USB 2.0 and USB 3.0 hubs](45/45c.md)
- [M45d: USB Attached SCSI storage](45/45d.md)
- [M45e: Shared PCI and IOMMU ownership at firmware handoff](45/45e.md)
- [M45f: Concurrent commands and queues for NVMe](45/45f.md)
- [M45g: Boot, install and operate Gultall on VMware and VirtualBox](45/45g.md)
- [M45h: Runtime AML firmware operations](45/45h.md)

## Phase 13: Local Development

- [M46a: Shared libraries, dynamic loading, and dynamic mlibc (`ld.so`)](46/46a.md)
- [M46b: Dynamic UI library and desktop consumer migration](46/46b.md)
- [M46c: Share and reclaim clean image pages](46/46c.md)
- [M46d: Compiled-language toolchain](46/46d.md)
- [M46e: TextMate syntax highlighting in Editor](46/46e.md)
- [M46f: Shell predicates, argument shifting, and conditional branches](46/46f.md)
- [M46g: Writable shared mappings on native ext4](46/46g.md)
- [M46h: General writable shared file mappings](46/46h.md)
- [M46i: Rust `std` target over mlibc](46/46i.md)
- [M47a: Native graphical development](47/47a.md)
- [M47b: PDF Viewer](47/47b.md)
- [M47c: Hex and binary viewer/editor](47/47c.md)
- [M47d: Desktop and File Manager refinements](47/47d.md)
- [M47e: Tabs in Editor, Paint, Terminal, and File Manager](47/47e.md)
- [M47f: Taskbar window previews and context menus](47/47f.md)
- [M47g: Optional application actions in taskbar menus](47/47g.md)
- [M48a: Interpreted-language runtime](48/48a.md)
- [M48b: Visual form designer and scripted GUI applications](48/48b.md)

## Phase 14: Networking and collaborative development

- [M49a: Network device and basic IP on QEMU](49/49a.md)
- [M49b: DNS, downloads, and connection recovery](49/49b.md)
- [M49c: mlibc networking, polling, signals, and Rust `std::net`](49/49c.md)
- [M50a: rsync and graphical backup](50/50a.md)
- [M50b: Open ZIP archives in File Manager](50/50b.md)
- [M51a: USB networking and RNDIS tethering](51/51a.md)
- [M51b: CDC-NCM tethering](51/51b.md)
- [M51c: IRC client](51/51c.md)
- [M51d: Direct wired Ethernet on the ThinkPad](51/51d.md)
- [M51e: Native Wi-Fi on the ThinkPad](51/51e.md)
- [M51f: Network Printer access](51/51f.md)
- [M52a: Outbound SSH and file transfer](52/52a.md)
- [M52b: Git version control](52/52b.md)
- [M52c: Inbound SSH login](52/52c.md)

## Phase 15: Multimedia

- [M54a: Audio on QEMU](54/54a.md)
- [M54b: Built-in and USB audio on the ThinkPad](54/54b.md)
- [M54c: MP3, WAV, and OGG media player](54/54c.md)
- [M54d: ISO 9660 filesystem and USB CD/DVD support](54/54d.md)
- [M54e: AMD internal-panel backlight](54/54e.md)

## Phase 16: First-class sandboxing, virtualization and system recovery

- [M56a: Kernel sandbox entity](56/56a.md)
- [M56b: Sandbox management from GUI and CLI](56/56b.md)
- [M57a: Kernel support for virtualization](57/57a.md)
- [M57b: Virtual machine management from GUI and CLI](57/57b.md)
- [M57c: Gultall boots inside Gultall](57/57c.md)
- [M58a: Explicit maintenance boot and recovery keys](58/58a.md)
- [M58b: A/B system updates and fallback](58/58b.md)

## Phase 17: Web and graphical installation

- [M59: Minimal graphical web browser](59/59.md)
- [M60: Live graphical system image](60/60.md)
- [M61a: Graphical installer and installation credentials](61/61a.md)
- [M61b: Install Gultall alongside an existing Linux system](61/61b.md)
- [M62: v0.1 release qualification](62/62.md)
