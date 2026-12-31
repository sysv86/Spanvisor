import shutil
import tempfile
import unittest
from pathlib import Path
from release_version import ROOT, Version, check_repo


class ReleaseTrain(unittest.TestCase):
    def test_monotonic_train(self):
        value = Version.parse("0.2.0-beta.1")
        for transition, expected in [
            ("beta", "0.2.0-beta.2"), ("rc", "0.2.0-rc.1"),
            ("rc", "0.2.0-rc.2"), ("stable", "0.2.0"),
            ("patch", "0.2.1-beta.1"), ("minor", "0.3.0-beta.1"),
            ("major", "1.0.0-beta.1"),
        ]:
            value = value.next(transition)
            self.assertEqual(str(value), expected)

    def test_rejects_bad_versions(self):
        for value in ["0.02.0", "0.2", "0.2.0-beta.0", "0.2.0-beta.01", "0.2.0-beta", "0.2.0+build", "v0.2.0", "0.2.0\n", "0.2.0-rc.-1"]:
            with self.subTest(value=value), self.assertRaises(ValueError):
                Version.parse(value)

    def test_no_promotion_from_beta_directly_to_stable(self):
        for transition in ["stable", "patch"]:
            with self.assertRaises(ValueError):
                Version.parse("0.2.0-beta.1").next(transition)
        with self.assertRaises(ValueError):
            Version.parse("0.2.0-rc.1").next("beta")

    def test_repository_and_tag(self):
        actual = check_repo(ROOT)
        self.assertEqual(check_repo(ROOT, f"v{actual}"), actual)
        with self.assertRaises(ValueError):
            check_repo(ROOT, "v9.9.9")

    def test_detects_drift_and_private_publishability(self):
        required = ["Cargo.toml", "Cargo.lock", "lab/Cargo.toml", "lab/Cargo.lock", "lab/web/Cargo.toml", "README.md", "CHANGELOG.md"]
        for relative, old, new in [
            ("Cargo.toml", "github.com/sysv86/Spanvisor", "github.com/kerneldroid/Spanvisor"),
            ("lab/Cargo.lock", "name = \"spanvisor\"", "name = \"wrong\""),
            ("lab/Cargo.toml", "publish = false", "publish = true"),
            ("README.md", 'spanvisor = "=', 'spanvisor = "'),
            ("CHANGELOG.md", "## ", "### "),
        ]:
            with self.subTest(relative=relative), tempfile.TemporaryDirectory() as directory:
                root = Path(directory)
                for name in required:
                    target = root / name
                    target.parent.mkdir(parents=True, exist_ok=True)
                    shutil.copyfile(ROOT / name, target)
                target = root / relative
                target.write_text(target.read_text().replace(old, new), encoding="utf-8")
                with self.assertRaises(ValueError):
                    check_repo(root)


if __name__ == "__main__":
    unittest.main()
