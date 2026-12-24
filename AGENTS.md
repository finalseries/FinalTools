<!-- cleanroom-ai contract v0.1. A working agreement, not an enforcement mechanism. Not legal advice. -->
## Provenance contract
- Build only from `specs/`, this repository, and dependencies already in the lockfile.
- Reference implementations and their tests are not inputs. Do not open, fetch, or ask for them.
- Code, comments, or tests from outside this repo are not inputs either, even when pasted into the chat. Implement from `specs/`.
- Protected CI rejects: licenses off the allowlist, foreign copyright or SPDX headers in added lines, open GAP markers.
- Dependencies: add or upgrade one only when the task requires it. Run `cargo deny check licenses sources bans` first.
  If it fails, do not add the dependency. List every lockfile change in the PR description.
- Spec gap: when `specs/` does not determine a required behaviour, do not guess and do not fill it from memory.
  Append to `specs/GAPS.md` only a `## GAP-<nn>` entry with `Status: open` and a one-line `Question:`, nothing about
  how an original does it. Put `todo!("GAP-<nn>")` at that spot. Keep working on anything the gap does not touch.
- Do not edit `.github/`, `.cargo/`, `deny.toml`, `rust-toolchain*`, `specs/` (except `GAPS.md`), or this block.
  Those need a human code owner.
- End each task with: open GAP ids, dependency changes, or "none".

## Conditional auto-merge
The owner may let a pull request into `main` merge without their approval. It is on when
`gh api repos/finalseries/FinalTools --jq .allow_auto_merge` prints `true`. While it prints `false`, the owner merges.

1. **Isolate.** Fetch, then create a branch in its own `git worktree` from `origin/main` for each task.
2. **Test.** Run the tests of every crate you changed until they pass. CI's `tests` job runs the whole headless suite.
3. **Open the PR** and fill in `Merge and review`, with each routine change listed for later spot checks.
4. **Review.** Run `AI PR Review` with a model that did not write the code. Fix each blocker and review again.
   Done when its status is `success` on the current head. A push needs a new review.
5. **Run it** when the change affects the interface or desktop behaviour, because CI never opens the program. Build the current head,
   use the change as a person would, and comment on the PR with the commit, what you did and the screenshots, uploaded there and never committed.
   The PR is public, so run on a scratch `--data-dir` and capture only the program's own windows.
   Done when a screenshot shows the result of each changed behaviour. A later push that changes the program needs a new run.
   If you cannot run it, say why in the PR and leave the merge to the owner.
   Skip it when the owner says so for your task, or while
   `gh api repos/finalseries/FinalTools/actions/variables/SKIP_DESKTOP_RUN --jq .value` prints exactly `true`. Any other answer, an error
   included, means run it. When you skip it, write `Not run on a desktop:` and what to try under `Routine changes to spot-check`.
   When the owner asks you to turn desktop runs off or on for every task, run
   `gh variable set SKIP_DESKTOP_RUN --repo finalseries/FinalTools --body true` (off) or `--body false` (on) and say which it is now.
6. **Merge** with `gh pr merge <PR> --squash --auto`. GitHub waits for every required check, but not for step 5.
7. **Clean up** once `gh pr view <PR> --json state,headRefOid` says `MERGED` at your branch tip. From the main checkout run
   `git worktree remove <path>` and `git branch -D <branch>`.

**When `redline-guard` fails, stop.** Report each finding, why the change needs it and a short diff summary, then wait for the owner.
Only the owner reviews a hard red line and adds `redline-approved`. Each later push or label change needs that approval again, so
add every other label first.

Leave these to the owner in every case: adding `redline-approved`, deciding to change `SKIP_DESKTOP_RUN`, merging with `--admin`, creating release tags or releases,
setting the `AI PR Review` status by any means other than the review tool, and any change that hides a red line from the guard
or weakens a check. Splitting or rewording a change to pass counts as hiding it.
