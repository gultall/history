import contextlib
import io
import json
from pathlib import Path
import tempfile
from types import SimpleNamespace
import unittest
from unittest.mock import patch

import qualify_boot_time as boot


def samples(total, kernel=500):
    return [{"sign_in_ms": total, "kernel_ms": kernel} for _ in range(5)]


class BootComparisonTests(unittest.TestCase):
    def test_editor_interleaves_both_images_and_excludes_failed_launches(self):
        args = SimpleNamespace(editor_only=True, runs=5, retries=1)
        images = {"reference": "old", "candidate": "new"}
        before = {"empty_ms": 80, "typed_ms": 100}
        after = {"empty_ms": 100, "typed_ms": 110}
        attempts = [before, {"empty_ms": 50, "error": "input missing"},
                    after, before, before, after, after, before, before, after, after]
        with patch.object(boot, "run_boot", side_effect=attempts) as run:
            report = boot.series("editor", images, None, args)
        self.assertEqual([call.args[0] for call in run.call_args_list],
                         ["old", "new", "new", "old", "old", "new",
                          "new", "old", "old", "new", "new"])
        self.assertEqual(report["successes"], {"reference": 5, "candidate": 5})
        self.assertEqual(report["delta"], {"empty_ms": 20, "typed_ms": 10})
        self.assertEqual(report["delta_percent"], {"empty_ms": 25, "typed_ms": 10})
        with patch.object(boot, "run_boot", side_effect=attempts[:-1] + [{"error": "timeout"}]):
            incomplete = boot.series("editor", images, None, args)
        self.assertEqual(incomplete["successes"]["candidate"], 4)
        self.assertNotIn("delta", incomplete)

    def test_both_thresholds_and_phase_deltas(self):
        for reference, candidate, expected in ((1000, 1249, False), (1000, 1250, True),
                                                 (3000, 3299, False), (3000, 3300, True)):
            with self.subTest(reference=reference, candidate=candidate):
                report = boot.compare(samples(reference), samples(candidate, kernel=501))
                self.assertEqual(report["potential_regression"], expected)
                self.assertEqual(report["delta"]["firmware_and_loader_ms"], 1)
                self.assertEqual(report["delta"]["kernel_and_services_ms"], candidate - reference - 1)

    def test_median_uses_successful_individual_runs(self):
        reference = samples(1100)
        reference[0]["sign_in_ms"] = 10000
        reference[1]["sign_in_ms"] = 900
        report = boot.compare(reference, samples(1000))
        self.assertEqual(report["reference_median"]["total_ms"], 1100)
        self.assertEqual(report["delta"]["total_ms"], -100)

    def test_fresh_confirmation_and_failed_attempts(self):
        for next_candidate, expected_status, expected_code in (
            (1400, "confirmed_regression", 2),
            (1000, "regression_not_confirmed", 0),
            (None, "potential_regression", 1),
        ):
            with self.subTest(expected_status=expected_status), tempfile.TemporaryDirectory() as tmp:
                root = Path(tmp)
                reference, candidate, firmware = (root / name for name in ("ref", "new", "fw"))
                for path in reference, candidate, firmware:
                    path.write_bytes(b"fixture")
                output = root / "evidence"
                calls = []

                def fake_boot(image, directory, name, args):
                    calls.append((image, name))
                    total = 1000
                    if image == candidate:
                        total = 1400 if name.startswith("initial") else next_candidate
                    return {"error": "guest stopped before sign-in"} if total is None else samples(total)[0]

                with (patch.object(boot.gultall, "FIRMWARE", firmware),
                      patch.object(boot.gultall, "BUILD", root / "build"),
                      patch.object(boot.subprocess, "check_output", return_value="QEMU\n"),
                      patch.object(boot, "run_boot", side_effect=fake_boot),
                      patch("sys.argv", ["boot", str(reference), str(candidate), str(output),
                                         "--reference-commit", "1" * 40, "--candidate-commit", "2" * 40]),
                      contextlib.redirect_stdout(io.StringIO())):
                    self.assertEqual(boot.main(), expected_code)
                report = json.loads((output / "summary.json").read_text())
                self.assertEqual(report["status"], expected_status)
                self.assertEqual(report["initial"]["successes"], {"reference": 5, "candidate": 5})
                self.assertEqual(calls[10:14], [(reference, "confirmation-reference-01"),
                                               (candidate, "confirmation-candidate-01"),
                                               (candidate, "confirmation-candidate-02"),
                                               (reference, "confirmation-reference-02")])
                if next_candidate is None:
                    self.assertEqual(report["confirmation"]["attempts"], {"reference": 5, "candidate": 7})
                    self.assertEqual(report["confirmation"]["successes"]["candidate"], 0)


if __name__ == "__main__":
    unittest.main()
