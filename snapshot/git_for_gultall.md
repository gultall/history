# Git workflow for Gultall

## Purpose and authority

Gultall uses ordinary Git for local development, independent milestone review, and publication. This document is authoritative for Git operations performed by implementation and review agents. `milestones/` defines milestone scope and acceptance criteria; this document defines how completed work becomes accepted repository history.

**Only approved milestones are pushed to the remote.** Implementation branches and unapproved commits remain local. A local commit is a checkpoint, not approval or a reason to stop working.

## Naming and history

- The accepted integration branch is `master`. Use a different mainline branch name only if the founder explicitly specifies an exception. All references to `master` below refer to the accepted integration branch.
- Implementation of milestone `NN` occurs on a **local** branch named `milestone_NN_dev`. Zero-pad the numeric part of the milestone ID to at least two digits (for example, `milestone_00_dev`, `milestone_16_dev`).
- An accepted milestone is recorded with an **annotated** tag named `milestone_NN` (for example, `milestone_00`). The tag refers to the accepted commit on the integration branch, never to an unreviewed branch tip.
- For the founder-approved M8 subdivision, use local implementation branches `milestone_08a_dev`, `milestone_08b_dev`, and `milestone_08c_dev`, and independently accepted annotated tags `milestone_08a`, `milestone_08b`, and `milestone_08c`, in that order. Each implementation starts from its accepted predecessor. M9a follows accepted M8c; no aggregate `milestone_08` tag is required. The existing `milestone_08_dev` holds the preimplementation design work and must not be mistaken for accepted implementation history. The same review and no-publication rules apply to each part.
- For the founder-approved M9 subdivision, use local implementation branches `milestone_09a_dev`, `milestone_09b_dev`, `milestone_09c_dev`, and `milestone_09d_dev`, and independently accepted annotated tags `milestone_09a`, `milestone_09b`, `milestone_09c`, and `milestone_09d`, in that order. M9a starts from accepted M8c; each later part starts from its accepted predecessor. The founder added M9d after M9c acceptance to resolve ALLOC-001. M10 follows accepted M9d; no aggregate `milestone_09` tag is required. The existing `milestone_09_dev` holds preimplementation design work and the subdivision record, not accepted implementation history; preserve and carry the relevant design documents into the implementation branches without treating that branch tip as an accepted base. The same review and no-publication rules apply to each part.
- For the founder-approved M11 subdivision, use local branches `milestone_11a_dev`, `milestone_11b_dev`, and `milestone_11c_dev`, with independently accepted annotated tags `milestone_11a`, `milestone_11b`, and `milestone_11c`, in that order. M11a starts from accepted M10; each later stage starts from its accepted predecessor. M12a follows accepted M11c. The unapproved `milestone_11_dev` branch was deleted at the founder's request without publication; it is not an accepted base or design authority. No aggregate `milestone_11` tag is required. The same review and no-publication rules apply to each stage.
- For the founder-approved M12 subdivision, use local implementation branches `milestone_12a_dev`, `milestone_12b_dev`, `milestone_12c_dev`, and `milestone_12d_dev`, and independently accepted annotated tags `milestone_12a`, `milestone_12b`, `milestone_12c`, and `milestone_12d`, in that order. M12a starts from accepted M11c; each later part starts from its accepted predecessor. M13a follows accepted M12d; no aggregate `milestone_12` tag is required. The same independent review and no-publication rules apply to each part.
- For the founder-approved M13 subdivision, use local implementation branches `milestone_13a_dev`, `milestone_13b_dev`, and `milestone_13c_dev`, with independently accepted annotated tags `milestone_13a`, `milestone_13b`, and `milestone_13c`, in that order. M13a starts from accepted M12d; each later part starts from its accepted predecessor. M14 follows accepted M13c; no aggregate `milestone_13` tag is required. The same independent review and no-publication rules apply to each part.
- For the founder-directed M15 subdivision, use local implementation branches `milestone_15a_dev`, `milestone_15b_dev`, `milestone_15c_dev`, `milestone_15d_dev` and `milestone_15e_dev`, with independently accepted annotated tags `milestone_15a`, `milestone_15b`, `milestone_15c`, `milestone_15d` and `milestone_15e`. M15a starts from accepted M14; each later part starts from its accepted predecessor; M16 follows accepted M15e. M15b covers command definitions/plain manuals, M15c rich rendering, M15d paging and M15e proper console/input handling. No aggregate `milestone_15` tag is required. The same independent review and no-publication rules apply to each part. The founder subsequently approved the M15b/M15c/M15d designs for implementation but explicitly placed implementation on hold until a subsequent start instruction. The founder subsequently released M15b in the 2026-11-16 implementation session; The founder subsequently released M15c in its 2026-11-16 implementation session; M15d was subsequently released by the founder in the 2026-11-16 implementation session. M15b/M15c may be independently accepted on QEMU only; M15d/M15e require QEMU qualification and ThinkPad physical validation/approval. The founder subsequently approved M15e and released its implementation in the implementation session. Design approval is not milestone acceptance or publication authorization.
- For the founder-authorized M19 subdivision, use local implementation branches `milestone_19a_dev`, `milestone_19b_dev`, `milestone_19c_dev`, and `milestone_19d_dev`, with independently accepted annotated tags `milestone_19a`, `milestone_19b`, `milestone_19c`, and `milestone_19d`. M19a starts from accepted M18b. M19b, M19c, and M19d follow in order, each from its accepted predecessor. M20 follows accepted M19d. No aggregate `milestone_19` tag is required. The same independent review and publication rules apply to each part.
- Accepted milestones form an ordered history. Do not move, delete, reuse, or replace a published milestone tag.
- For the founder-approved M25 subdivision, use local implementation branches `milestone_25a_dev` and `milestone_25b_dev`, with independently accepted annotated tags `milestone_25a` and `milestone_25b`. M25a starts from accepted M24, M25b follows accepted M25a, and M26 follows accepted M25b. The suffixed tags record M25 acceptance.
- For M28a through M28e, use the corresponding suffixed development branches and annotated tags (for example, `milestone_28a_dev` and `milestone_28a`). Start M28a from accepted M27 and each following part from its independently accepted predecessor. The five suffixed tags record M28 acceptance.
- For M29a through M29d, use the corresponding local implementation branches and independently accepted annotated tags (for example, `milestone_29d_dev` and `milestone_29d`). M29a starts from accepted M28e, each subsequent part starts from its accepted predecessor, and M30a follows accepted M29d. The four suffixed tags record M29 acceptance.
- The accepted M30a installer retains its annotated tag `milestone_30a` on the history following M29d. M61b covers installing Gultall alongside an existing Linux system.
- For M31a through M31j, use the corresponding suffixed development branches and independently accepted annotated tags (for example, `milestone_31a_dev` and `milestone_31a`). M31a starts from accepted M30a, each subsequent part follows its accepted predecessor, and M32a follows accepted M31j. The ten suffixed tags record M31 acceptance.
- For M32a and M32b, use the corresponding suffixed development branches and annotated acceptance tags. M32b follows accepted M32a, and M33 follows accepted M32b.
- After accepted M33, the acceptance order is M34a, M34b, M34c, M34d, M35, M36a through M36j, M37a, M38a, M38b, then M38c. Start each milestone from its accepted predecessor. Use the corresponding local development branch and independently accepted annotated tag for each part (for example, `milestone_34a_dev` and `milestone_34a`).
- The founder approved publishing M36h (Screenshot) immediately after M36f as a one-time order exception. M36g (Desktop Appearance) follows M36h. M36i follows acceptance of both M36g and M36h.
- For the founder-approved M38 subdivision, use local implementation branches `milestone_38a_dev`, `milestone_38b_dev`, and `milestone_38c_dev`, with corresponding independently accepted annotated tags `milestone_38a`, `milestone_38b`, and `milestone_38c`. M38a starts from accepted M37a and each later part starts from its accepted predecessor.
- For the founder-approved M39 subdivision, use local implementation branches `milestone_39a_dev` through `milestone_39g_dev`, with corresponding independently accepted annotated tags `milestone_39a` through `milestone_39g`. M39a starts from accepted M38c and each part follows its accepted predecessor. M40a follows accepted M39g. The seven suffixed tags record M39 acceptance. The same independent review and no-publication rules apply to each part.
- For M40a through M40g, M41a through M41d, and M42a through M42e, use the corresponding suffixed local implementation branches and independently accepted annotated tags (for example, `milestone_40a_dev` and `milestone_40a`). M40a starts from accepted M39g. Each subsequent part starts from its accepted predecessor, with M41a following M40g, M42a following M41d, and M43a following M42e. No aggregate M40, M41, or M42 tag is required.
- For M43a through M43d, use local branches `milestone_43a_dev` through `milestone_43d_dev` and independently accepted annotated tags `milestone_43a` through `milestone_43d`. Start each part from its accepted predecessor. No aggregate M43 tag is required.
- Start M44 from accepted M43d. Use local branch `milestone_44_dev` and annotated tag `milestone_44` for the power milestone.
- Start M44b from accepted M44. Use local branch `milestone_44b_dev` and annotated tag `milestone_44b` for Power preferences.
- Start M44c from accepted M44b. Use local branch `milestone_44c_dev` and annotated tag `milestone_44c` for ThinkPad battery life.
- Start M44d from accepted M44c. Use local branch `milestone_44d_dev` and annotated tag `milestone_44d` for physical RAM direct-map removal.
- For M45a through M45h, use the corresponding local development branches and independently accepted annotated tags (for example, `milestone_45c_dev` and `milestone_45c`). M45a starts from accepted M44d and each subsequent part follows its accepted predecessor. The M44, M44b, M44c, M44d and eight M45 tags record Phase 12 acceptance.
- For the founder-approved M46 subdivision, use local implementation branches `milestone_46a_dev` through `milestone_46i_dev` and independently accepted annotated tags `milestone_46a` through `milestone_46i`. The planned order starts M46a from accepted M45h and each following part from its accepted predecessor. M47a follows accepted M46i. Follow any revised sequence approved by the founder after the M46d shell dependency review. No aggregate `milestone_46` tag is required. The same independent review and no-publication rules apply to each part.
- For M47a through M47g, use local implementation branches `milestone_47a_dev` through `milestone_47g_dev` and independently accepted annotated tags `milestone_47a` through `milestone_47g`. Each part follows its accepted predecessor.
- Accept M48a and M48b in order after M47g. Use the corresponding local development branches and independent annotated tags for each part (for example, `milestone_48b_dev` and `milestone_48b`).
- Accept M49a through M49c, M50a, M50b, then M51a through M51f in order, starting from accepted M48b. Use the corresponding local development branches and annotated tags (for example, `milestone_50a_dev` and `milestone_50a`). Each part requires independent acceptance and publication.
- For M52a through M52c, use local branches `milestone_52a_dev`, `milestone_52b_dev` and `milestone_52c_dev` and annotated tags `milestone_52a`, `milestone_52b` and `milestone_52c`, respectively. M52a starts from accepted M51f, each subsequent part follows its accepted predecessor, and M54a follows accepted M52c.
- For M54a through M54e, use local branches `milestone_54a_dev` through `milestone_54e_dev` and corresponding annotated tags `milestone_54a` through `milestone_54e`. Review and accept each part independently in order.
- After accepted M54e, the acceptance order is M56a, M56b, M57a, M57b, M57c, M58a, then M58b. For each suffixed milestone use its corresponding local development branch and annotated tag (for example, `milestone_57a_dev` and `milestone_57a`), starting from its accepted predecessor.
- After accepted M60, accept M61a and M61b in order using local branches `milestone_61a_dev` and `milestone_61b_dev` and independent annotated tags `milestone_61a` and `milestone_61b`. M62 follows accepted M61b.
- M50 and M61 use only their suffixed acceptance tags.
- The authoritative record of acceptance is the tag on the integration history and the matching remote publication, not a commit message or an agent's completion claim.

## Starting milestone implementation

1. Fetch remote refs and inspect the state of `master`, local branches, existing milestone tags, and uncommitted work. Do not discard or overwrite unrelated changes.
2. Determine the next milestone from the [milestone index](milestones/README.md) and the latest **accepted** `milestone_NN` tag. Confirm the designated base commit is the accepted integration tip and that no previous milestone is awaiting publication.
3. Create or select the local `milestone_NN_dev` branch from that accepted base. If an existing branch has unrelated or ambiguous work, stop and resolve ownership instead of resetting it.
4. Record the base commit in the handoff. Do not create the accepted milestone tag.

Illustrative commands (replace `NN` and verify repository-specific conventions):

```sh
git fetch origin --tags
git status --short --branch
git switch master
git switch -c milestone_NN_dev
```

These are examples, not instructions to reset a dirty worktree or blindly switch away from work in progress. Avoid unnecessary rebases or history rewrites after review has begun.

## Local implementation and commits

Implementation agents own their local `milestone_NN_dev` branch. They should **commit frequently, in small coherent increments**, using Git's explicit staging and meaningful commit messages.

- Inspect the diff and staged file set before each commit.
- Run an appropriate curated set of fast checks for the change before committing when practical; choose tests based on the code and invariants affected.
- **Do not pause for approval, request a new assignment, or hand off at each commit.** Continue implementing the assigned milestone until the whole milestone is ready for independent review.
- A commit is a recoverable, reviewable engineering checkpoint, not a miniature milestone or a publication event.
- Keep the implementation branch local. Do not push it to `origin`, open a publication path, or create a milestone tag.
- Commit all intended files before handoff and leave a clean worktree. Disclose any deliberate uncommitted state rather than hiding it.

Do not merge directly into `master`, force-push, or rewrite accepted milestone history. If review requests fixes, commit corrections on the local development branch and resubmit it.

## Testing and qualification responsibilities

Implementation agents should test continuously but selectively: build the affected code, run curated unit and subsystem tests, targeted regressions, and the smallest useful guest/QEMU integration demonstration. Choose tests based on changed behavior, shared invariants, and risk; do not run the whole system test suite after each local commit merely because a commit occurred.

Run broader integration tests when warranted by cross-cutting changes or major integration boundaries, and perform the required end-to-end milestone demonstration before handoff. The independent review agent performs acceptance qualification, including broader checks when necessary. Neither role may claim tests ran unless their results were observed. Hardware-specific criteria are not satisfied solely by QEMU results.

## Review and handoff

At the end of implementation, supply the independent reviewer with:

- Milestone number, title, local branch, accepted base commit, and final commit.
- Commit sequence, scope summary, changed interfaces, and any architectural decisions.
- Actual builds/tests/demonstrations performed, their results, and unverified acceptance criteria.
- Known limitations, temporary scaffolding, relevant technical debt, and remaining risks.

The independent reviewer validates the code and observed behavior against `VISION.md`, `milestones/`, accepted architecture, and the milestone's definition of done. Review may reject work or request further changes; only the reviewer may approve an accepted milestone for publication. Implementation agents must not publish their own work.

## Approval and remote publication

Following independent approval, the review agent is responsible for integrating the approved changes into the accepted `master` history, creating the annotated `milestone_NN` tag, and pushing both the accepted branch update and tag to the remote.

The review agent collects [milestone metrics](METRICS.md) after independent
review has passed and the milestone is otherwise ready to publish. Include the
results in the final review report before integration, tagging, and publication.

### Fast-forward integration

Gultall requires linear Git history on all branches. Merge commits are prohibited. After acceptance, advance `master` by fast-forward only. Verify that `git merge-base --is-ancestor master milestone_NN_dev` succeeds and that `git rev-list --merges master..milestone_NN_dev` is empty. The `git merge --ff-only` command below advances the branch pointer without creating a commit.

If the branches diverge, fetch and inspect both histories. Under an approved reconciliation plan, replay the unpublished milestone commits in order onto the current mainline tip with rebase or cherry-pick. Preserve accepted commits and published tags. Compare the replayed series and resulting tree against the reviewed work, record the new commit identities, and revalidate any affected evidence before integration.

### Review report immutability

Finalize and commit `MILESTONE_REVIEW.md` **before** creating the milestone tag and publishing it. The reviewed, accepted report should be included in the tagged milestone history. Do not keep modifying `MILESTONE_REVIEW.md` after publication, as that would produce new commits outside the accepted tagged state.

Record the outcome of remote publication separately, such as in the reviewer's final handoff or an external publication log. Do not amend, replace, or retag the published milestone merely to append a push confirmation. Distinguish the independent review verdict from the subsequent publication status.

Before publication, verify that:

1. The accepted integration commit contains precisely the reviewed changes.
2. All required milestone acceptance checks and prior accepted capabilities have been addressed.
3. The new tag points to the accepted integration commit, and the previous tags remain unchanged.
4. The local integration branch is based on the actual current remote integration tip; a remote advance or conflict requires reconciliation and, where appropriate, renewed validation.
5. `MILESTONE_REVIEW.md` is finalized and committed, and the exact integrated tree has been validated.

Publish only the accepted integration branch and the corresponding milestone tag. Prefer a single atomic push where the remote supports it:

```sh
# Illustrative fast-forward integration, only after approval and preflight checks.
git switch master
git merge --ff-only milestone_NN_dev
```

```sh
# Illustrative only: run after review approval and integration.
git tag -a milestone_NN -m "Accept milestone NN: <title>" <accepted-commit>
git push --atomic origin master refs/tags/milestone_NN
```

If the remote does not support atomic pushes, use a documented recovery procedure that avoids falsely reporting a partially published milestone as accepted. Do not automatically force-push or move the tag. Verify the remote branch and tag after publication, and only then report success.

## Failed review, interrupted work, and exceptional cases

- **Review rejected:** Keep the work on `milestone_NN_dev`, make and commit corrections locally, then return it for independent review. No remote push or milestone tag.
- **Work interrupted:** Leave coherent local commits and a short state handoff. Resume on the same branch; a commit does not require stopping.
- **Ambiguous base or tag state:** Investigate and escalate rather than guessing the next milestone or rewriting history.
- **Reviewer and implementer in separate clones:** The default no-push rule still applies. Arrange an explicitly approved local transfer mechanism (for example, a bundle) rather than pushing unapproved branches to the authoritative remote.
- **Publication failure:** Do not claim success until both the accepted integration commit and the milestone tag are verified on the remote.

The central invariant is simple: **development happens locally and continuously; only independently accepted milestones become remote history.**
