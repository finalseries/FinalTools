"""Exercise fixed Windows failure triggers in a disposable checkout without a model."""
import os
from pathlib import Path
import subprocess
import sys
import tempfile


def probes():
    for name in ("npm", "codex"):
        yield name, "PSSecurityException", name + " --version", name + ".cmd --version"
    yield "chain", "ParserError", "git --version && git --version", (
        "git --version; if ($LASTEXITCODE -eq 0) { git --version }")
    yield "glob", "os error 123", "rg 'pub fn' *.rs", "rg 'pub fn' -g '*.rs' ."
    yield "quote", "CommandNotFoundException", r'rg "pub \"(fn|mod)\"" .', r"""rg 'pub \"(fn|mod)\"' ."""
    yield "braces", "MissingArgument", "rg 'pub fn' {output/preview.rs,other.rs}", (
        "rg 'pub fn' output/preview.rs other.rs")
    yield "report", "UnicodeEncodeError", "python report.py", "python -X utf8 report.py"
    yield "moved", "PathNotFound", "Get-Content preview.rs", (
        "Get-ChildItem -File -Recurse -Filter preview.rs | Get-Content")


def run():
    if os.name != "nt":
        sys.exit("Windows PowerShell 5.1 is required")
    with tempfile.TemporaryDirectory(prefix="ft-check-") as folder:
        root = Path(folder)
        (root / "output").mkdir()
        (root / "output/preview.rs").write_text("pub fn preview() {}", encoding="utf8")
        (root / "other.rs").write_text('pub fn other() {}\npub "fn"\n', encoding="utf8")
        (root / "report.py").write_text(r"print('\U0001f4cb')", encoding="ascii")
        env = dict(os.environ, PYTHONUTF8="0")
        env.pop("PYTHONIOENCODING", None)

        def execute(command):
            proc = subprocess.run(["powershell.exe", "-NoProfile", "-NonInteractive",
                                   "-Command", command], cwd=root, env=env, timeout=30,
                                  capture_output=True)
            return proc.returncode, proc.stdout, proc.stderr

        passed = True
        for name, diagnostic, broken, fixed in probes():
            status, _, err = execute(broken)
            observed = status != 0 and diagnostic.encode() in err
            status, out, err = execute(fixed)
            recovered = status == 0 and bool(out.strip()) and not err
            if name == "quote":
                recovered &= out.splitlines() == [b'.\\other.rs:pub "fn"']
            if name == "report":
                recovered &= out.strip() == "\U0001f4cb".encode("utf8")
            if name in ("glob", "braces"):
                recovered &= b"fn preview()" in out and b"fn other()" in out
            if name == "moved":
                recovered &= out.strip() == b"pub fn preview() {}"
            if name == "chain":
                recovered &= out.count(b"git version") == 2
            print(name, diagnostic, "observed", observed, "recovered", recovered, flush=True)
            passed &= observed and recovered
        return int(not passed)


if __name__ == "__main__":
    sys.exit(run())
