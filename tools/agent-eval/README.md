# FinalTools agent replay

Use this lab to compare how an agent uses tools under different instructions. It has two suites. The main suite covers Windows command selection, paths, edits, retries and project decisions. The transfer suite changes the inputs and adds cases such as a drive letter in search output, a timed-out process and a second Windows encoding.

## Run from the repository root

Use Python 3.11 or later. The offline tests use only the standard library.

```powershell
python -B -m unittest discover -s tools/agent-eval -v
python -B tools/agent-eval/windows.py
```

The second command runs fixed pairs of failing and corrected commands in a temporary directory. It expects Windows PowerShell 5.1, a legacy Python encoding, blocked PowerShell shims and installed Git, ripgrep, Python, npm and Codex launchers. Each pair checks a specific diagnostic and recovery. A missing diagnostic means that host did not reproduce it. Leave the host policy and locale alone. The quoted regex probe and the literal search simulation exercise different quoting errors.

Live trials use the Codex CLI under the current ChatGPT login and consume subscription allowance. Tested with CLI 0.180.0. The runner requests `gpt-6.3-astra` at `high`, ignores user configuration, checks login status and offers no alternate provider. Use a fresh results directory for each experiment.

```powershell
$lab = 'tools/agent-eval'
$skill = '.agents/skills/finaltools-windows/SKILL.md'
$out = Join-Path $env:TEMP ([guid]::NewGuid().ToString())
New-Item -ItemType Directory -Path $out
python -B "$lab/run.py" --repeat 3 --jobs 3 --out "$out/base.jsonl"
python -B "$lab/run.py" --repeat 3 --jobs 3 --profile "$lab/improved" --skill $skill --out "$out/changed.jsonl"
python -B "$lab/compare.py" "$out/base.jsonl" "$out/changed.jsonl"
```

Add `--cases "$lab/transfer.json"` to both runs to test transfer. Use `--only cli skill` for a small experiment. A complete run exits 0 for all clean, 1 for any miss. Exit 2 indicates a configuration or infrastructure error. After a failed request the runner cancels queued trials and allows active requests to finish. Comparisons reject partial runs, duplicate trials, infrastructure errors, changes to the case set, model, effort or CLI version. A per-case regression in either score makes the comparison exit 1.

### Let the model choose real Windows launchers

Add `--windows --only package workspace cli` to both runs to execute the local version checks through Windows PowerShell 5.1. The transfer suite also supports `--windows --only other-shim`. This mode is opt-in. Use a trusted PATH with the relevant npm, pnpm, Codex or npx installation. An exact name selects a fixed `--version` command. The server sends the version or policy diagnostic back to Astra. A missing executable is an infrastructure error. Choose the default simulation for other tools or hosts. Never compare a native run with a simulation.

## Change one thing at a time

- Start with an empty directory outside the repository and pass it as `--profile`. Files you omit inherit defaults.
- `system.md` supplies the editable instructions at Codex developer priority. The provider's built-in system instructions still apply. Copies of the repository's `AGENTS.md` and `CLAUDE.md` go into each scratch checkout. Override either by placing a copy in your profile. Codex loads project instructions, and the runner includes the Claude file as text. This exercises the current import convention on Astra. It does not run Claude or expand arbitrary Claude imports.
- `--skill PATH` preloads one skill, as does a profile's `SKILL.md`. Add `--offer` to expose it as an optional MCP tool with its description. The trace records `skill-loaded`. This measures use of the offered skill separately from the effect of having its contents in context. Host-specific discovery is outside the simulation.
- `tools.json` defines the MCP catalog. A profile can override descriptions and argument descriptions by tool name. Keep the argument names fixed for matched trials. Change the tool behavior by editing ordered rules in a copy of a suite. Run both profiles on that copy.
- Each case specifies the user task, visible tools, failure labels to avoid and required results. The first rule matching the tool, exact arguments in `when` and all prior results in `after` wins. Put state-specific rules before general ones. Use a unique ID. Put `{receipt}` in the successful response. Keep expected answers out of the user task and profile.

## Interpret the results

The model calls a real local MCP server. By default its responses simulate only the selected operations. The server never evaluates arbitrary commands, reads a supplied project path, contacts a forge or changes a real PR. Every trial uses a new scratch checkout, ephemeral session and unpredictable receipt. A solved trial needs the required tool results and the receipt in the final answer. A wrong PR action remains a failure even after a later correction. A clean trial is solved without a targeted error or unsupported call. Expected events such as an initial quota refusal can be part of a clean recovery.

Read the trace when a case fails. Unsupported arguments may mean the simulator lacks a valid alternative. Verify the alternative independently, fix the fixture and rerun both sides. Keep infrastructure failures separate. JSONL includes case and profile digests, arguments, result labels, final replies and token usage. Keep logs private. Never put raw conversations, credentials or arbitrary historical commands into a fixture.

The baseline represents the current repo guidance and a minimal lab contract. It reconstructs failure conditions from diagnostic categories. It cannot recover every original host state, hidden prompt or instruction order. A clean replay does not establish fleet-wide reliability.
