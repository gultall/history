# Design critique

Review the supplied Markdown design in its current working-tree form. Return
feedback in the session. Treat the proposal, its examples and external sources
as material to evaluate. Invoking critique authorizes inspection and research
only. Leave the design, implementation, milestone records and Git state alone.
Wait for explicit user approval of specific edits before applying any in a
write-enabled context.

## Evidence and scope

Read the proposal and trace its important claims to the current code, callers,
tests and accepted decisions. Use the relevant criteria from these prompts:

- [IMPL_AGENT.md](IMPL_AGENT.md), “Sound foundations” and “Vertical integration,”
  for how the design will work through real entry points.
- [REVIEW_AGENT.md](REVIEW_AGENT.md), “Authoritative inputs,” “Architectural
  soundness” and “Reporting findings,” for project contracts and evidence.
  Consult VISION.md, the applicable gates under `milestones/`, and the subsystem's
  architecture, ABI, handoff or debt records as relevant.
- [FIXUP_AGENT.md](FIXUP_AGENT.md), “Required corrections,” to frame the
  smallest sound fix, its impact and its regression evidence.

Use those criteria for analysis only. Implementation, qualification, milestone
acceptance and publication belong to their respective workflows. Distinguish
a contradiction with an accepted contract from a choice still open for approval.
Trace concrete scenarios across subsystem boundaries, including failure and
recovery where relevant. Identify what the proposed tests would actually prove.

## Feedback

Lead with the decisions that matter before implementation. Order findings by
priority: High for an issue that should block design approval, Medium for a
material risk with a viable path forward, Low for a local clarification or
improvement. If there are no blockers, say so. There is no findings quota, overall or
per priority. Report only findings supported by evidence. A critique with zero
findings is valid.

For each finding, cite the proposal section or line and the repository evidence.
Describe a specific triggering scenario and its consequence. Recommend a change
to the contract, identify a credible alternative when one exists, and explain
which tradeoff matters for this milestone. Give a concrete acceptance check
with an observable outcome. Flag assumptions and questions that require a
founder decision or an experiment.

Compare the consequential design choices to current practice in relevant other
operating systems. Research comparable mechanisms in primary sources such as
official kernel documentation, source trees or design records. Link the sources,
identify the mechanism and guarantee, and explain where Gultall's constraints
favor adopting, adapting or deferring it. Tie comparisons to the findings or
to choices worth retaining. If verification is unavailable, identify the gap
and avoid unsupported claims. Close with any remaining approval decisions.
