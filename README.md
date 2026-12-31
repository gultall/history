# How some agents, my son, and I built Gultall

Gultall is both an operating system and an experiment in artificial intelligence engineering.

If what you care about is the OS itself, head on to the [current development tree](https://github.com/gultall/gultall/). This repository is an archive of the early development history. It contains both an actual snapshot of the source code and historical evidence of the development, and some annotations on particularly interesting development phases.

[Seven engineering stories](stories/README.md) · [Five ThinkPad photos](photos/README.md) · [Source snapshot through M48a](snapshot/)

## The beginning

In the beginning, there was codename [Pingu](https://en.wikipedia.org/wiki/Pingu). Because, of course, what better animal for an operating system project than a [penguin](https://en.wikipedia.org/wiki/Tux_\(mascot\)). It just so happens that this particular penguin is an especially mischievous five-year-old. Make of that what you will.

The [vision](https://github.com/gultall/history/blob/main/snapshot/VISION.md) for Gultall was the first thing I wrote. I appointed myself founder, put down some ideas of what I wanted, and then spent time discussing the ideas with an agent.

I gave this a few tries. The agent oscillated between quizzing me about every little detail long before I could meaningfully envision what would make sense and spitting out an "operating system" that was borderline not usable. Finally, I settled on the current vision and that seemed to work. Those early detours also helped me figure out some obvious pitfalls, where to provide more direction and where to let the agents run more independently.

The lines in the vision doc about

> The system should expose a coherent hierarchical filesystem namespace rooted at /, including conventional absolute and relative paths, working directories, mount points, and file operations.
>
> Executable lookup, directory enumeration, and ordinary file access must operate through the same filesystem namespace, subject to applicable permissions. Executables must not exist in a special namespace that cannot be inspected or navigated through ordinary filesystem operations.

are very much battle scars. So is the requirement that the agent produce a concrete outcome at every incremental milestone.

In my [previous attempt](the_first_attempt/README.md), I didn't focus  as heavily on those things, and I ended up with an OS that booted over a serial console (ok fine), where common userspace programs were implemented as one single "job runner" (not fine but probably fixable) and the filesystem was an optical illusion that you couldn't really access (not fine at all).

It looked like this

```
pingu> cd /
pingu> ls
job: admitted; foreground monitored process=837518622759 job=163
.
..
note
job: exit=0 resources=reclaimedpingu> cd ..
pingu> ls
job: admitted; foreground monitored process=124554051630 job=168
.
..
note
job: exit=0 resources=reclaimedpingu> cd /system
shell: command rejected/failed status=15pingu> ls
job: admitted; foreground monitored process=459561500720 job=173
.
..
note
job: exit=0 resources=reclaimedpingu> cd .
pingu> pwd
cwd: scoped to the authenticated user files; cd / returns to that scope root
```

If that makes sense to you, be my guest.

So, I tried again. And the result is Gultall. At least you can `cd /` this time!

The milestones doc evolved a lot over the next several weeks, and at one point it became so large, I split it into a directory of milestones. This was to avoid the agent ingesting an increasing amount of "complete" work into its context window.

## How did I debug this?

A combination of factors made debugging this especially interesting. For a while, I had no real filesystem, so there was nowhere to store logs. The system booted to a console shell. Or to a panic. Or hung. I didn't even have `dmesg` for a while.

So, a lot of times, the agent made the USB stick [print out](https://github.com/gultall/history/blob/main/snapshot/kernel/src/m27_handoff.rs#L153) the information it needed in the boot log. I took a lot of photos with my phone, and uploaded them to `codex`.

<a href="photos/photograph-these-lines.jpg"><img src="photos/photograph-these-lines.jpg" width="420" alt="The M27 boot log ends with instructions to photograph the screen and power off."></a>

*M27, November 19. “Photograph these lines, then power off.”*

Depending on what went wrong, I had a terminal screen. Or a minimal GUI. Like, here, I was testing the [trackpad](https://github.com/gultall/history/blob/main/snapshot/docs/M21-IMPLEMENTATION.md?plain=1#L93) so I collected event logs and took photos of them. The editor saved files in a RAM VFS, hence the picture. I won't lie, once I got a real filesystem things got a lot nicer.

<a href="photos/trackpad-trace.jpg"><img src="photos/trackpad-trace.jpg" width="420" alt="Editor displaying ELAN finger contacts and pointer movement during a drag."></a>

*M21, November 18. The trackpad log lived in RAM.*

In hindsight, if I had been lazier, I would have made network access and SSH a much earlier milestone, so I could tell the agent "here's an IP address, have fun". I think that would have made for a worse operating system. The fact that the agent only had logs and specs to work with, I think helped build a more generally valid system.

Plus, some of the early bugs still required physical interaction. For example, at one point my son smashed enough keys to disable the built-in keyboard! Before I had USB HID! Oops, that does not a usable system make. There was [a lot](https://github.com/gultall/history/blob/main/snapshot/qualification/debt/KEYBOARD-002.md) of investigation around that.

<a href="photos/keyboard-recovery.jpg"><img src="photos/keyboard-recovery.jpg" width="720" alt="Terminal showing a keyboard reply timeout followed by disconnection. A partition identifier is covered."></a>

*M32a, November 25. [The controlled recovery test](stories/the-keyboard.md) passed in QEMU and failed here.*

I still don't think the keyboard code is perfect. But it's definitely [a lot more robust](https://github.com/gultall/history/blob/main/snapshot/qualification/debt/KEYBOARD-005.md). This was one of those things where it was either working or it was very obviously wrong and unusable. So it was easy to focus on.

## Some fun side quests

[M44](https://github.com/gultall/history/blob/main/snapshot/milestones/44/44.md) was about getting battery status. So, I wanted the little icon that tells you whether you're plugged in or not, and how much battery percentage you have left. Easy enough, right? I probably lost my original USB stick, or something along those lines. So I grabbed another one. And it failed to boot. [Oops](stories/the-replacement-usb-stick.md). The new stick had write caching disabled and it turns out the implementation agent had figured that it could safely reject that because, well, the only USB stick it had seen had caching enabled. So, that took a turn.

One thing that I had to do quite a bit of was understand many aspects of the system at once. One minute I thought I was working through [ACPI](stories/nine-rounds-of-firmware.md). The next moment I was discovering how pen drives communicate their caching support to the OS. I didn't necessarily need to know enough to implement any of it, but enough to tell the agent "ok you're right" or "no, don't do that". Often, it helped to ground the discussion in other operating systems. I asked "what about Linux?" and "what would Windows do here?" a lot.

For things where the hardware behaves a certain way, being able to point to other environments was invaluable.

At one point, I started thinking that - for virtualization - I may want huge pages. So I asked the agent `How does the virtual memory management work on this OS? does it allow 2M pages? 1G? is it only 4K? describe this to me`. And the agent did. And deep into the bowels of its explanation, it stuck `The kernel’s direct map lets it access mapped physical memory through a fixed virtual offset`. This was one of those cases where I think having experience in what you're doing helps a lot.

First of all, I had enough experience to want larger pages. And then I had enough experience to look at the agent's writeup and recognize that it had just confessed to a "direct map" and to hold an opinion on that fact.

So I said `Wait, what - there is a direct map in this thing?`. And the agent confessed. So then I said `I need the direct map to be completely and absolutely nuked from orbit with extreme prejudice`. Ok maybe that was a bit dramatic. But I definitely [did **not**](https://lwn.net/Articles/1064090/) want a direct map in my operating system. My bad. The words "direct map" appear zero times in the founding doc. We could argue as to whether my preference is righteous and the agent was lazy in taking a shortcut that obviously no human TL would have taken. Or it did the simplest, most performant thing that met my requirements, and it was on me to ask it to incur extra cost to avoid it. But, anyway, here we were, with a direct map that I didn't want and had not realized was there.

Removing it became a [milestone](https://github.com/gultall/history/blob/main/snapshot/milestones/44/44d.md) all of its own. I definitely had a moment of inner panic. After more than 40 milestones, was the entire thing going to come crumbling down because the direct map was too deeply entrenched and impossible to surgically remove by now? Turns out, the answer was no.

Some milestones just happened like that. I figured out something was a bad idea, or the agent hinted to me it had gone in a direction that was a bad idea, and I just went ahead and said "fix it".

I am sure more bad ideas are hidden in the code.

## One fun thing

The testing department, i.e. my son, asked for a sandbox-style game. So I built one. And then he asked for more elements. One of his ideas was a "backpack tree", whatever that is. It exists. He was delighted.

Many of the games are his own wishlist items. The classic FreeCell and Minesweeper clones are obviously inspired by Windows. Scopa is a Neapolitan classic. And I used it to force the agent to optimize the compositor animations. This spanned two conversations with the agent across two days and a dedicated [spike](https://github.com/gultall/history/blob/main/snapshot/qualification/evidence/m36i-spikes/README.md). This is one thing that agents make extremely easy to do. Go test out a theory, come back with a feasibility result. You can get an answer in minutes. It made curiosity cheaper.

## So, now what?

I set out to learn how to use agents and to get an operating system built. Two months and some 16 billions of tokens later, I have an operating system. And I think I understand how to use agents at least a little bit.

I don't claim that my technique is flawless, or that my operating system is bug-free. I can, however, claim that the operating system exists and boots (at least on two machines in the world!) and that I produced it without writing a single line of source code for it. In my mind, that's noteworthy.

I wrote an OS by hand [before](https://github.com/egranata/puppy). I spent over a year on it. It doesn't have SMP. It doesn't have USB. It uses FAT32 and FAT32 alone. It has MicroPython, but not a C++ compiler. It doesn't have a GUI. Gultall is the result of two months of development. It is leaps and bounds more realistic. Once I got the rhythm going, the progress was incredibly fast. Even on the milestones where I had to put in multiple review cycles or course-correct the agents, things improved each step of the way. Results came quickly and I was impressed.

The agents operated at an interesting intersection of capable yet lazy and sometimes lost the big picture in the weeds of details. Things like "[go reconcile the entire user interface so it's somewhat consistent](snapshot/milestones/47/47a.md)" are a result of that. Sometimes your buttons are blue, sometimes they are black. You say you want filesystem coherency and to minimize data loss, and your agent goes and inserts 11 journal flushes per data write. Oops.

I suspect that being a manager by day helped here. I knew to stop worrying about every detail, but I knew where to probe deeper and ask questions.

Performance was an area where I probed a lot. The agents made it work functionally, and passed the tests, but they didn't feel the inconvenience of dragging a brush across a canvas and it responding in bursts, or that it would take 13 hours to copy a directory that Linux copied in 15 minutes. So I did three things:

- I deliberately set up experiments where poor performance would hit home (the Scopa animations for example);

- I quizzed the agents about the performance of their work, the comparison with Linux, and I was relentless in demanding performance improvements until I deemed the outcome acceptable (I suspected removing the direct map would cost some cycles, so I kept hammering the point, ok this seems slow, ok this is still slow and so on);

- I made "time to boot" and "time to first Editor frame" metrics that the agent had to produce on every milestone merge.

The first two helped. The last one, not so much. I wonder if they will help more once I have SSH and can automatically collect them on real hardware.

As I said, overall, curiosity got cheaper. If I have a theory, I know I can spin a bunch of agents, a vision, and a set of milestones, and I can quickly find out if the theory is right or wrong. That's hard to ignore and I think it's going to change things.

## How to use this

This repository is not intended to be a buildable, bootable version of the OS. If it so happens to boot, great. I did not try. What this is, is a backup of a particular moment in time, right before I open-sourced Gultall.

As I said, Gultall is two things. The OS. And the agentic development experiment. This repository is about the latter. It's a hands-on walkthrough on how the experiment unfolded over about 2 months.

To start, read the [founding vision](snapshot/VISION.md) and [milestone index](snapshot/milestones/README.md) for the goals and sequence of work. This will tell you what I set out to do and why I set out to do those things.

Read through the [critique](snapshot/CRITIQUE_AGENT.md), [implementation](snapshot/IMPL_AGENT.md), [review](snapshot/REVIEW_AGENT.md) and [correction](snapshot/FIXUP_AGENT.md) instructions to see how I built the roster of agents that did my bidding. I had an explicit goal that the agents had conflicting incentives, so that each of them could call out the other on a sloppy job. Sometimes it worked. The [independent review records](stories/README.md#at-the-review-desk) will tell you how well.

I did not fix everything right away. Maybe I could have. I thought that I would lose interest if I went too deep into the weeds on everything, and I also thought it didn't match the reality of the job, where bug backlogs are a reality. So, I came up with [technical debt records](snapshot/qualification/debt/). This served both as:

- ok good bug, I don't want it fixed now;

- I tried something and it didn't work, make a note of it.

I tried to avoid the "never" backlog. Often, I assigned bugs to milestones (for example, saying - "milestone XX is not accepted until bug YY is fixed"). Other times, I let the agents pick the right milestones. And periodically I did a sweep of the entire registry for things that had fallen through the cracks.

## Legalese

Gultall's own work is covered by the [Apache License 2.0](LICENSE). Third-party components retain their respective terms. The [toolchain patch index](PATCH-NOTICES/README.md) links all 18 original patches to their upstream versions, licenses and file notices.
