import os
import tempfile
import unittest

from tools.check_invariants import (
    check_alpine_images,
    check_line_limits,
    check_markdown_dead_links,
    check_sensitive_files,
)


class DesktopInvariantsTests(unittest.TestCase):
    def test_line_limits_enforce_800_and_600_caps(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            ok_rs = os.path.join(tmp, "ok.rs")
            bad_tsx = os.path.join(tmp, "bad.tsx")
            with open(ok_rs, "w", encoding="utf-8") as fp:
                fp.write("fn main() {}\n" * 800)
            with open(bad_tsx, "w", encoding="utf-8") as fp:
                fp.write("export const x = 1;\n" * 601)

            self.assertEqual(check_line_limits(tmp, ["ok.rs"]), [])
            errs = check_line_limits(tmp, ["bad.tsx"])
            self.assertEqual(len(errs), 1)
            self.assertIn("bad.tsx", errs[0])

    def test_sensitive_files_alpine_and_dead_links_are_rejected(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            dockerfile = os.path.join(tmp, "Dockerfile")
            with open(dockerfile, "w", encoding="utf-8") as fp:
                fp.write("FROM node:22-alpine\n")
            readme = os.path.join(tmp, "README.md")
            with open(readme, "w", encoding="utf-8") as fp:
                fp.write("[broken](./missing.md)\n[valid](https://quota-resets.com)\n")

            self.assertEqual(check_sensitive_files(["README.md", ".env.example"]), [])
            self.assertEqual(len(check_sensitive_files([".env", "secret.key"])), 2)
            self.assertEqual(len(check_alpine_images(tmp, ["Dockerfile"])), 1)
            self.assertEqual(len(check_markdown_dead_links(tmp, ["README.md"])), 1)


if __name__ == "__main__":
    unittest.main()
