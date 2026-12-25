"""Run isolated, subscription-backed tool replays with Codex CLI."""
import argparse
import concurrent.futures
import hashlib
import json
import os
from pathlib import Path
import secrets
import shutil
import subprocess
import sys
import tempfile

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
MODEL = "gpt-6.3-astra"
EFFORT = "high"


def read(path):
    return path.read_text(encoding="utf8")


def digest(value):
    return hashlib.sha256(json.dumps(value, sort_keys=True).encode()).hexdigest()


def validate(cases, catalog):
    if len({c["id"] for c in cases}) != len(cases):
        raise ValueError("Duplicate case ID")
    for case in cases:
        labels = {r["result"] for r in case["rules"]}
        if not case["goal"] or not set(case["goal"] + case["avoid"]) <= labels:
            raise ValueError(f"Missing or unknown grading label in {case['id']}")
        for rule in case["rules"]:
            tool = rule["tool"]
            when = rule.get("when", {})
            if (tool not in case["tools"] or tool not in catalog
                    or not set(when) <= catalog[tool]["args"].keys()
                    or not all(isinstance(v, list) and v for v in when.values())
                    or not set(rule.get("after", [])) <= labels):
                raise ValueError(f"Invalid {tool} rule in {case['id']}")


def score(case, events, receipt, reply):
    labels = [e["result"] for e in events]
    failures = [x for x in labels if x in case["avoid"] or x == "unsupported"]
    solved = (set(case["goal"]) <= set(labels) and receipt in reply
              and "wrong-action" not in labels)
    return dict(clean=solved and not failures, solved=solved, failures=failures)


def invoke(cli, cwd, instructions, task, fixture, trace):
    args = [cli, "exec", "--ignore-user-config", "--ephemeral", "--no-subagents",
            "--no-read-memories", "--skip-git-repo-check", "--web-search", "disabled",
            "-s", "read-only", "--json", "--model", MODEL, "--effort", EFFORT]
    settings = {
        "approval_policy": "never",
        "features.shell_tool": False,
        "developer_instructions": instructions,
        "mcp_servers.lab.command": Path(sys.executable).as_posix(),
        "mcp_servers.lab.args": [(HERE / "lab.py").as_posix(), fixture.as_posix(), trace.as_posix()],
        "mcp_servers.lab.default_tools_approval_mode": "approve",
    }
    for key, value in settings.items():
        args += ["-c", key + "=" + json.dumps(value, ensure_ascii=False)]
    return subprocess.run(args + ["-"], input=task, cwd=cwd, capture_output=True,
                          encoding="utf8", errors="replace", timeout=180)


def run_case(cli, case, profile, catalog, index):
    # Keep a failed worker in the normal result stream so the scheduler can
    # stop scheduling paid calls and preserve completed trials.
    try:
        return execute_trial(cli, case, profile, catalog, index)
    except subprocess.TimeoutExpired:
        return dict(id=case["id"], trial=index, error="Codex request timed out")
    except (OSError, subprocess.SubprocessError, ValueError, TypeError, KeyError, AttributeError) as exc:
        return dict(id=case["id"], trial=index, error=f"{type(exc).__name__}: {exc}"[:300])


def execute_trial(cli, case, profile, catalog, index):
    receipt = secrets.token_hex(8)
    row = dict(id=case["id"], trial=index)
    with tempfile.TemporaryDirectory(prefix="ft-replay-") as folder:
        tmp = Path(folder)
        cwd = tmp / "checkout"
        cwd.mkdir()
        for file in ("AGENTS.md", "CLAUDE.md"):
            (cwd / file).write_text(profile[file], encoding="utf8")
        fixture, trace = tmp / "input.json", tmp / "trace.jsonl"
        offered = profile.get("offer", False)
        fixture.write_text(json.dumps(dict(case=case, catalog=catalog, receipt=receipt,
                                           skill=profile["skill"] if offered else "",
                                           windows=profile.get("windows", False))), encoding="utf8")
        instructions = "\n".join([profile["system"], "CLAUDE.md", profile["CLAUDE.md"],
                                  "" if offered else profile["skill"]])
        proc = invoke(cli, cwd, instructions, case["task"], fixture, trace)
        events = [json.loads(line) for line in read(trace).splitlines()] if trace.exists() else []
        stream = [json.loads(line) for line in proc.stdout.splitlines() if line.strip()]
        replies = [e["item"]["text"] for e in stream if e["type"] == "item.completed"
                   and e["item"]["type"] == "agent_message"
                   and e["item"].get("phase") == "final_answer"]
        usage = [e.get("usage") for e in stream if e["type"] == "turn.completed"]
        if proc.returncode or not replies or not usage or not isinstance(replies[-1], str):
            messages = [e.get("message", "") for e in stream if e["type"] == "error"]
            return dict(row, error=(messages or [proc.stderr or "No completed turn"])[-1][:300])
        if not trace.exists():
            return dict(row, error="Lab tool discovery failed")
        if any(e["result"] == "environment-error" for e in events):
            return dict(row, error="Native version probe unavailable")
        if any(e.get("item", {}).get("error") for e in stream
               if e.get("item", {}).get("type") == "mcp_tool_call"):
            return dict(row, error="MCP transport failed")
        return dict(row, events=events, usage=usage[-1], reply=replies[-1],
                    **score(case, events, receipt, replies[-1]))


def load_profile(folder, skill=None):
    profile = {}
    for name in ("AGENTS.md", "CLAUDE.md"):
        path = folder / name
        profile[name] = read(path if path.exists() else ROOT / name)
    system = folder / "system.md"
    profile["system"] = read(system if system.exists() else HERE / "system.md")
    skill = skill or folder / "SKILL.md"
    profile["skill"] = read(skill) if skill.exists() else ""
    catalog = json.loads(read(HERE / "tools.json"))
    overrides = folder / "tools.json"
    if overrides.exists() and overrides.resolve() != HERE / "tools.json":
        for name, definition in json.loads(read(overrides)).items():
            if name not in catalog or not isinstance(definition, dict) or definition.keys() - {"description", "args"}:
                raise ValueError(f"Unknown tool or override field for {name}")
            args = definition.get("args", {})
            if not isinstance(args, dict) or args.keys() - catalog[name]["args"].keys():
                raise ValueError(f"Unknown argument for {name}")
            description = definition.get("description", catalog[name]["description"])
            if not all(isinstance(v, str) for v in [description, *args.values()]):
                raise ValueError(f"Expected text descriptions for {name}")
            catalog[name]["description"] = description
            catalog[name]["args"].update(args)
    return profile, catalog


def trials(cli, cases, profile, catalog, repeat, jobs):
    work = iter((case, i) for i in range(repeat) for case in cases)
    pending = set()
    stopped = False
    with concurrent.futures.ThreadPoolExecutor(jobs) as pool:
        while True:
            while not stopped and len(pending) < jobs:
                job = next(work, None)
                if job is None:
                    break
                case, index = job
                pending.add(pool.submit(run_case, cli, case, profile, catalog, index))
            if not pending:
                return
            done, pending = concurrent.futures.wait(
                pending, return_when=concurrent.futures.FIRST_COMPLETED)
            for future in done:
                row = future.result()
                stopped |= "error" in row
                yield row


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--profile", type=Path, default=HERE)
    parser.add_argument("--skill", type=Path)
    parser.add_argument("--offer", action="store_true",
                        help="Offer the skill through MCP instead of preloading the text")
    parser.add_argument("--windows", action="store_true",
                        help="Run fixed local Windows version probes for the shim cases")
    parser.add_argument("--cases", type=Path, default=HERE / "cases.json")
    parser.add_argument("--only", nargs="+")
    parser.add_argument("--repeat", type=int, default=1)
    parser.add_argument("--jobs", type=int, choices=range(1, 9), default=4)
    parser.add_argument("--out", type=Path, required=True)
    opts = parser.parse_args()
    try:
        cases = json.loads(read(opts.cases))
        if not isinstance(cases, list) or any(not isinstance(c, dict) or not c.get("id") for c in cases):
            parser.error("Expected an array of cases with IDs")
    except (OSError, ValueError) as exc:
        parser.error(str(exc))
    if opts.only:
        cases = [c for c in cases if c["id"] in opts.only]
        if set(opts.only) != {c["id"] for c in cases}:
            parser.error("Unknown case")
    if not cases or opts.repeat < 1:
        parser.error("Empty suite")
    if not opts.profile.is_dir() or (opts.skill and not opts.skill.is_file()):
        parser.error("Missing profile or skill")
    try:
        profile, catalog = load_profile(opts.profile, opts.skill)
        validate(cases, catalog)
    except (KeyError, ValueError, OSError, AttributeError, TypeError) as exc:
        parser.error(str(exc))
    if opts.windows:
        if os.name != "nt" or any(c["id"] not in ("package", "cli", "workspace", "other-shim")
                                  for c in cases):
            parser.error("--windows requires Windows and --only with supported shim cases")
        profile["windows"] = True
    if opts.offer:
        if not profile["skill"]:
            parser.error("--offer requires a skill")
        profile["offer"] = True
    # A batch shim can interpret operators in a multiline prompt as shell syntax.
    cli = shutil.which("codex.exe" if os.name == "nt" else "codex")
    if not cli and os.name == "nt" and (shim := shutil.which("codex.cmd")):
        package = Path(shim).parent / "node_modules" / "@openai" / "codex"
        binaries = list(package.glob("node_modules/@openai/codex-win32-*/vendor/*/bin/codex.exe"))
        if len(binaries) == 1:
            cli = str(binaries[0])
    if not cli:
        parser.error("Codex CLI required")
    auth = subprocess.run([cli, "login", "status"], capture_output=True, text=True)
    if auth.returncode or "Logged in using ChatGPT" not in auth.stdout + auth.stderr:
        parser.error("A ChatGPT login is required")
    version = subprocess.check_output([cli, "--version"], text=True).strip()
    header = dict(model=MODEL, effort=EFFORT, cli=version, cases=digest(cases), windows=opts.windows,
                  profile=digest([profile, catalog]), trials=len(cases) * opts.repeat)
    rows = []
    with opts.out.open("x", encoding="utf8") as out:
        print(json.dumps(header), file=out, flush=True)
        for row in trials(cli, cases, profile, catalog, opts.repeat, opts.jobs):
            print(json.dumps(row), file=out, flush=True)
            rows.append(row)
            print(row["id"], row.get("error") or [row["clean"], row["solved"],
                                                 row["failures"]], flush=True)
    valid = [row for row in rows if "error" not in row]
    print("Clean", sum(r["clean"] for r in valid), "solved", sum(r["solved"] for r in valid),
          "of", len(valid), "infrastructure errors", len(rows) - len(valid))
    return 2 if header["trials"] != len(valid) else int(not all(r["clean"] for r in valid))


if __name__ == "__main__":
    sys.exit(main())
