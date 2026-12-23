---
name: research
description: Research a question and keep the answer in docs/research/. Use when the user asks what others do, what the literature says, or to compare techniques, engines or crates.
argument-hint: "[question]"
---

1. Check `docs/research/` and `docs/memory/` first. If it is answered there, say so.
2. Put the question so it has an answer. If it is really several, split it into at most
   three that don't overlap.
3. Start one `researcher` per question, together. Give each: the question, why atlas
   needs it, what is already known, what is out of scope, the file to write.
4. Read what comes back. Open the sources behind any claim a decision would rest on.
5. Tell the user the answer, how sure it is, and where the note is. If it calls for a
   change, offer `/plan-feature`.
