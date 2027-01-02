---
status: current
updated: 2027-01-02
---

# A team with names, and three working branches

**Decided:** 2027-01-02, by the user: too many branches were open at once, some two dozen with work `dev` lacked.

**What.**

- At most three working branches. Anything new goes on Mia's list. Exceptions by the user's word only.
- Three to talk to: Stefan (architecture), Lajos (the look), Mia (the list, how things stand, the journal).
- Six skills for the work: `atlas-researcher`, `-artist`, `-planner`, `-implementer`, `-review`, `-optimize`.

**How it was fitted in.** Four of the six were there under other names (`research`, `plan-feature`,
`implement-plan`, and the review inside `finish-feature`), and `next` was half of Mia. They were renamed
and extended, as two sets would soon say different things. What is known of the code stays in `docs/memory/`,
where any agent reads it.

**People are skills, hands are agents.** A skill works in the chat and can talk with the user; an agent starts
from nothing and reports back. So Stefan, Lajos and Mia are skills. `architect`, `artist` and
`optimizer` are new agents: the first must not have written what it judges, the other two fill a context
with work the chat needn't see. Lajos has no agent: he judges what the artist made, so there are two pairs
of eyes already. Agents and skills have different names, as Claude Code's docs don't say
what happens when they are the same.

**The limit is a hook.** A rule in prose is forgotten in the middle of work.

**The notes lie outside the repository,** in one folder for all branches: the list, the journal, and what Stefan
and Lajos remember. The user asked for that. A file in the repository has a copy on every branch, and a line
noted on one isn't seen on the next; the repository is public, too. `docs/memory/` stays in it, as it
describes the code of the branch it is on.

**What this doesn't solve.** The desktop app can make a branch without the hook. The notes don't travel by git: each
machine has its own, without a backup, until they are synced. A branch has the team only once `dev` is merged into it.

**Look again** if the limit gets an exception more than once a month, if the list has more than
forty open lines, or if a skill isn't used for a month.
