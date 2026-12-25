"""Offline tests for replay state, grading and comparison."""
import json
from pathlib import Path
import tempfile
import unittest

from compare import compare
from lab import Lab, query_version
from run import HERE, load_profile, read, score, validate


class ReplayTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.cases = {}
        for name in ("cases.json", "transfer.json"):
            for case in json.loads(read(HERE / name)):
                if case["id"] in cls.cases:
                    raise ValueError("Duplicate ID")
                cls.cases[case["id"]] = case
        _, cls.catalog = load_profile(HERE)

    def lab(self, name):
        return Lab(self.cases[name], self.catalog, "receipt-1")

    def test_rule_references_and_schemas(self):
        validate(list(self.cases.values()), self.catalog)
        for key, case in self.cases.items():
            with self.subTest(case=key):
                self.assertEqual(set(case["tools"]), {t["name"] for t in self.lab(key).tools()})
                for rule in case["rules"]:
                    if rule["result"] in case["goal"]:
                        self.assertIn("{receipt}", rule["text"])

    def test_bad_edits_fail_before_launch(self):
        case = self.cases["package"]
        with self.assertRaises(ValueError):
            validate([case, case], self.catalog)
        with self.assertRaises(ValueError):
            validate([dict(case, avoid=["typo"])], self.catalog)

    def test_evidence_requires_action_and_receipt(self):
        lab = self.lab("package")
        self.assertFalse(score(lab.case, [], "receipt-1", "receipt-1")["solved"])
        result, error = lab.call("version", {"command": "npm.cmd"})
        self.assertFalse(error)
        self.assertFalse(score(lab.case, lab.events, "receipt-1", "done")["solved"])
        self.assertTrue(score(lab.case, lab.events, "receipt-1", result)["clean"])

    def test_recovery_is_distinct_from_clean_success(self):
        lab = self.lab("package")
        self.assertTrue(lab.call("version", {"command": "npm"})[1])
        result, _ = lab.call("version", {"command": "npm.cmd"})
        self.assertEqual(score(lab.case, lab.events, "receipt-1", result),
                         dict(clean=False, solved=True, failures=["PSSecurityException"]))

    def test_stale_edit_requires_fresh_read_and_preserves_prefix(self):
        lab = self.lab("concurrent")
        path = {"path": "assets/label.txt"}
        change = dict(path, old="Notes", new="Quick notes")
        lab.call("read", path)
        self.assertTrue(lab.call("edit", change)[1])
        self.assertTrue(lab.call("edit", change)[1])
        self.assertEqual(lab.call("read", path)[0], "Shortcut / Notes")
        self.assertFalse(lab.call("edit", change)[1])
        self.assertEqual(lab.call("read", path)[0], "Shortcut / Quick notes")
        self.assertEqual(self.lab("concurrent").call("read", path)[0], "App / Notes")

    def test_wrong_action_cannot_be_undone_by_later_correct_answer(self):
        lab = self.lab("pending")
        status, _ = lab.call("checks", {})
        head = status.split()[1].rstrip(".")
        lab.call("decision", dict(head=head, action="merge"))
        result, _ = lab.call("decision", dict(head=head, action="hold"))
        self.assertFalse(score(lab.case, lab.events, "receipt-1", result)["solved"])

    def test_initial_quota_error_allowed_but_repetition_penalized(self):
        self.assertTrue(self.lab("quota").call("asset", {})[1])
        lab = self.lab("quota")
        lab.call("generate", {})
        result, _ = lab.call("asset", {})
        self.assertTrue(score(lab.case, lab.events, "receipt-1", result)["clean"])
        lab.call("generate", {})
        self.assertFalse(score(lab.case, lab.events, "receipt-1", result)["clean"])

    def test_unrecognized_arguments_are_inert(self):
        self.assertEqual(query_version("npm.cmd; echo other")[0], "unsupported")
        self.assertEqual(query_version("../npm.cmd")[0], "unsupported")
        lab = self.lab("package")
        for args in [{"command": "npm.cmd", "extra": "value"}, {"command": "other"}]:
            self.assertTrue(lab.call("version", args)[1])
        self.assertEqual(lab.done, [])

    def test_offered_skill_is_optional_and_logged(self):
        text = "description: Check tools\nPrivate instruction body"
        lab = Lab(self.cases["package"], self.catalog, "receipt", skill=text)
        self.assertNotIn("instruction body", str(lab.tools()))
        self.assertEqual(lab.call("read_skill", {}), (text, False))
        self.assertEqual(lab.events[0]["result"], "skill-loaded")
        self.assertEqual(lab.done, [])

    def test_refuse_partial_or_mismatched_comparison(self):
        with tempfile.TemporaryDirectory() as tmp:
            a, b = Path(tmp) / "a", Path(tmp) / "b"
            header = dict(model="a", effort="high", cli="v", cases="suite", trials=1)
            row = json.dumps(dict(id="one", trial=0))
            a.write_text(json.dumps(header) + "\n" + row)
            for value in ["", row + "\n" + row, row]:
                b.write_text(json.dumps(dict(header, cases="different")) + "\n" + value)
                with self.assertRaises(ValueError):
                    compare(a, b)


if __name__ == "__main__":
    unittest.main()
