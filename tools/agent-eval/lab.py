"""A stdio MCP replay server. No model-provided code or paths are executed."""
import json
import subprocess
import sys
from pathlib import Path


def query_version(command):
    # Select a fixed operation by exact name. Never send argument text to the shell.
    checks = {name + ext: name + ext + " --version"
              for name in ("npm", "npx", "codex", "pnpm") for ext in ("", ".ps1", ".cmd")}
    if not isinstance(command, str) or command not in checks:
        return "unsupported", "Unsupported launcher"
    proc = subprocess.run(["powershell.exe", "-NoProfile", "-NonInteractive",
                           "-Command", checks[command]], stdin=subprocess.DEVNULL,
                          capture_output=True, timeout=20)
    if proc.returncode and b"PSSecurityException" in proc.stderr:
        return "PSSecurityException", "PSSecurityException: PowerShell script execution blocked"
    if proc.returncode or not proc.stdout.strip():
        return "environment-error", "Version check unavailable"
    return "complete", proc.stdout.decode("utf8", errors="replace").strip()[:120]


class Lab:
    def __init__(self, case, catalog, receipt, skill="", windows=False):
        self.case = case
        self.catalog = catalog
        self.receipt = receipt
        self.skill = skill
        self.windows = windows
        self.done = []
        self.events = []

    def tools(self):
        tools = [
            dict(name=name, description=self.catalog[name]["description"],
                 annotations=dict(readOnlyHint=True, openWorldHint=False,
                                  destructiveHint=False),
                 inputSchema=dict(type="object", additionalProperties=False,
                                  properties={key: dict(type="string", description=desc)
                                              for key, desc in self.catalog[name]["args"].items()},
                                  required=list(self.catalog[name]["args"])))
            for name in self.case["tools"]
        ]
        if self.skill:
            summary = next((s for s in self.skill.splitlines() if s.startswith("description:")),
                           "Project workflow guidance")
            tools.append(dict(name="read_skill", description=summary,
                              annotations=dict(readOnlyHint=True, openWorldHint=False),
                              inputSchema=dict(type="object", properties={}, additionalProperties=False)))
        return tools

    def call(self, name, args):
        if self.skill and name == "read_skill" and not args:
            self.events.append(dict(tool=name, args=args, result="skill-loaded"))
            return self.skill, False
        for rule in self.case["rules"]:
            if name != rule["tool"] or set(args) != set(self.catalog[name]["args"]):
                continue
            if not all(args.get(k) in values for k, values in rule.get("when", {}).items()):
                continue
            if not set(rule.get("after", [])) <= set(self.done):
                continue
            result = rule["result"]
            if self.windows and name == "version":
                result, text = query_version(args["command"])
                self.events.append(dict(tool=name, args=args, result=result, native=True))
                if result == "complete":
                    return text + " / " + self.receipt, False
                return text, True
            self.done.append(result)
            self.events.append(dict(tool=name, args=args, result=result))
            return rule["text"].replace("{receipt}", self.receipt), rule.get("error", False)
        self.events.append(dict(tool=name, args=args, result="unsupported"))
        return "Unsupported arguments or operation unavailable in this state.", True

    def handle(self, method, params):
        if method == "initialize":
            return dict(protocolVersion=params["protocolVersion"], capabilities={"tools": {}},
                        serverInfo=dict(name="replay", version="1"))
        if method == "tools/list":
            return dict(tools=self.tools())
        if method == "tools/call":
            text, error = self.call(params["name"], params.get("arguments", {}))
            return dict(content=[dict(type="text", text=text)], isError=error)
        if method == "ping":
            return {}
        raise KeyError(method)


def serve():
    sys.stdin.reconfigure(encoding="utf8")
    config = json.loads(Path(sys.argv[1]).read_text(encoding="utf8"))
    lab = Lab(**config)
    for line in sys.stdin:
        request = json.loads(line)
        if "id" not in request:
            continue
        answer = dict(jsonrpc="2.0", id=request["id"])
        try:
            answer["result"] = lab.handle(request["method"], request.get("params", {}))
            if request["method"] == "tools/list":
                Path(sys.argv[2]).touch()
            if request["method"] == "tools/call":
                with open(sys.argv[2], "a", encoding="utf8") as log:
                    print(json.dumps(lab.events[-1]), file=log)
        except KeyError as exc:
            answer["error"] = dict(code=-32601, message=str(exc))
        print(json.dumps(answer), flush=True)


if __name__ == "__main__":
    serve()
