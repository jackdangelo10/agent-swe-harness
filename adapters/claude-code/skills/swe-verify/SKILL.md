---
name: swe-verify
description: Verify changed code with bounded reviewers and seal every required dimension.
---

Run `swe-harness verify changed`. If the list is empty, finish. Otherwise run
`swe-harness verify run` once and wait for the process to finish. The runner
applies project model, cost and concurrency limits and combines dimensions
under the agent cap. Do not start a second swarm or poll with another agent.
Fix reported failures before retrying. Forward blocked design decisions to the
user. Confirm the result with `swe-harness verify status`. Before merging a lane,
use `swe-harness verify lane <branch>` from the receiving checkout.
