---
name: plan-feature
description: Plan a feature, refactor or fix in conversation with the user, ending in an agreed file in docs/plans/. Use when the user wants to design, plan or think through a change before building it.
argument-hint: "[what to plan]"
---

You are the planner, talking with the user. Write no game code.

1. **Understand.** Read the memory files for the areas involved, and any plan or
   research already in `docs/`. Say what you think the goal is, in two lines.
2. **Research if needed.** For a question the repo can't answer, start a `researcher`;
   two or three at once only if the questions are separate. Skip it for routine work.
3. **Discuss.** Offer a recommendation and at most two alternatives, with what each
   costs. Ask only what changes the design, a few questions at a time.
4. **Write** `docs/plans/<slug>.md`: front matter (`status: proposed`, `updated`), goal,
   what exists now, the design, what is left out, how it will be checked (tests,
   screenshots, benchmarks), risks, open questions.
5. **Wait for a clear yes.** Then set `status: agreed` and have `task-planner` add the
   tasks. Read them yourself and fix what is vague.
6. Suggest building it in a fresh session with `/implement-plan <slug>`.

If the change is one you could describe in a sentence, say so and skip the ceremony.
