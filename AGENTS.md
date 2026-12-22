## Working rules
- Protected CI rejects: licenses off the allowlist, foreign copyright or SPDX headers in added lines, open GAP markers.
- Dependencies: add or upgrade one only when the task requires it. Run `cargo deny check licenses sources bans` first.
  If it fails, do not add the dependency. List every lockfile change in the PR description.
- Spec gap: when `specs/` does not determine a required behaviour, do not guess and do not fill it from memory.
  Append to `specs/GAPS.md` only a `## GAP-<nn>` entry with `Status: open` and a one-line `Question:`.
  Put `todo!("GAP-<nn>")` at that spot. Keep working on anything the gap does not touch.
- Do not edit `.github/`, `.cargo/`, `deny.toml`, `rust-toolchain*`, `specs/` (except `GAPS.md`), or this file.
  Those need a human code owner.
- End each task with: open GAP ids, dependency changes, or "none".
