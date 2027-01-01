---
status: current
updated: 2027-01-01
---

# Chunks of half the resolution

**Decided:** 2027-01-01, by the user. **Commit:** `857fec7`.

A chunk covers the ground it did, 60 units at level 0, with 30 cells of 2 units a side where it had 60 of 1.

**Why.** Memory. Ground meshes went from some 91 to 20 MB over a cliff and from 124 to 28 MB in flight over hills
(*measured*, [the plan](../plans/done/half-chunks.md)).

**What it costs.** Rock near by and mountains far off have less shape, materials meet in coarser steps, and nothing under
2 units can be dug or built. Light in caves, a level a sample, reaches twice as far.

**What else was offered.** Full detail close by and half further out (`SPLIT` at 0.5): 24 to 42 % less ground instead of some
77. The user chose the same coarseness everywhere.

**Not coarser still.** 15 cells of 4 units (19 samples) was tried on `experiment/quarter-chunks`, and the user stayed with this
one: ground goes from 27 to 6 MB over the cliff and from 30 to 7 in the hills (*measured*, one run each), main memory not surely at all, but
mountains lose their peaks, small rock goes, and a pit is 12 units wide at least. 15 cells don't halve between two levels either.

**34 samples, not 32:** two on each side are the neighbours' (`APRON`), and 28 cells don't divide 60 units.
