---
name: finaltools-windows
description: Use when checking FinalTools on Windows PowerShell 5.1, searching tracked files, or recovering from shell and editor errors.
---

# Windows workspace checks

Check the working directory and shell before reusing commands from another worktree. Run independent reads in parallel. For dependent native commands on Windows PowerShell 5.1, test `$LASTEXITCODE` before continuing. This shell cannot parse `&&`.

- When a Node tool has both a PowerShell shim and a batch launcher, use the installed `.cmd` launcher. For an unfamiliar command, check `Get-Command -All <name>` first. Leave execution policy alone.
- When capturing Python text on Windows, set UTF-8 at the producer with `python -X utf8`. Specify the file encoding independently. Check the actual output before calling it successful.
- Find tracked paths with `git ls-files` or `rg --files`. Resolve skill paths from the active skill catalog. A path from an earlier checkout is a hint. Inspect the current file before editing. If it changes, read again and preserve concurrent edits.
- Spell out paths separately instead of relying on Bash brace expansion. Use structured match data to keep drive letters separate from line numbers. Give ripgrep file filters through `-g '*.rs'`. Single-quote a literal PowerShell pattern, use `-F` for fixed text and verify what the native program received if the text contains quotes.

Before querying a pull request, confirm the checkout remote. For complex filters with embedded quotes, fetch structured output and filter it locally. Check a timed-out process by its handle before starting another one.

If a command fails, identify which layer reported it before retrying. Fix a parse error in the invoking shell, a path error in the checkout, or an encoding error at the stream boundary. Report any verification that remains blocked.
