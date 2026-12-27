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

## Local development
- In trusted worktrees, use `.\scripts\cargo-local.ps1` by default for local `check`, `test` and `clippy` runs
  on named packages. Run it from the repository root in PowerShell, e.g. `.\scripts\cargo-local.ps1 test ft-common`.
  It passes `--locked`. Use Cargo directly for untrusted branches, workspace-wide runs, custom flags or profiles.
- Prefer the runner's completion event for background jobs. If you must watch a fresh, append-only
  local UTF-8 log, use `.\scripts\wait-log.ps1 -Path $log -Marker 'job complete' -TimeoutSeconds 120` instead of
  a sleep loop. Use the job's exact, case-sensitive marker. Always check the job's exit status separately.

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
6. **Merge** only when `gh pr checks <PR>` shows `pass` for all of `tests`, `AI PR Review`, `redline-guard`, `cleanroom-diff` and `cleanroom-deps`
   on the head you reviewed, and step 5 is done. One that is missing, pending or red means do not merge. Then run
   `gh pr merge <PR> --squash --match-head-commit <full head SHA>`. Never use `--auto`: GitHub does not require `tests`, `AI PR Review` or
   `redline-guard`, so it would merge before they finish, or while they are red. When `tests` fails for a reason your change did not cause,
   say so in the PR and rerun it with `gh run rerun <run id> --failed`; it still has to pass.
7. **Clean up** once `gh pr view <PR> --json state,headRefOid` says `MERGED` at your branch tip. From the main checkout run
   `git worktree remove <path>` and `git branch -D <branch>`.

**When `redline-guard` fails, stop.** Report each finding, why the change needs it and a short diff summary, then wait for the owner.
Only the owner reviews a hard red line, and approves it with one review approval of that head. The approval does not start a run:
rerun the failed one with `gh run rerun <run id> --failed`, the command the job log prints, within 30 days of it. The rerun checks
the same head against the same `main` commit as the original run, so if `main` changed `.github/` since, update the branch instead
(see below). Each later push makes a new head, which needs its own approval, so push everything else first. Its `release:` lines do
not stop a merge: the owner reads them before the next release.

Leave these to the owner in every case: approving a red line, deciding to change `SKIP_DESKTOP_RUN`, merging with `--admin`, creating release tags or releases,
setting the `AI PR Review` status by any means other than the review tool, and any change that hides a red line from the guard
or weakens a check. Splitting or rewording a change to pass counts as hiding it.

## When `main` moves
Being behind `main` is normal and not a reason to update a branch: updating for every merge never ends. Keep working, and
right before you merge, or tell the owner that the pull request is ready, fetch and read `git diff HEAD...origin/main`.

- **Update the branch**, then test and review the new head, when there is a conflict, both sides changed the same file, or `main`
  changed `.github/`. Do it before the owner approves a red line, because the approval is for one head and a later push throws it
  away; a rerun of `redline-guard` after a change to `.github/` would also check with the old rules, not the current ones.
  Also after you edit the title or description while behind: that runs `cleanroom-diff` again, which rejects a head without the
  current `main` and is required. So finish both before your last push.
- **Test the merge result**, without a push, when `main` changed something your change depends on, or something that depends on
  your change: code, a dependency version, a file format. Merge `origin/main` on a detached `HEAD` in your worktree and run the
  tests of the crates involved. Go on when they pass; otherwise update the branch and fix it there.
- **Otherwise merge** as it is.

After your merge, watch the `tests` run of that commit on `main`. If your change broke it, fixing or reverting it comes before other work.
