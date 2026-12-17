#!/usr/bin/env python3
"""Test personal packaging in disposable repositories and homes."""
import hashlib
import io
import json
import os
from pathlib import Path
import platform
import shutil
import subprocess
import sys
import tarfile
import tempfile
import unittest

SCRIPTS = Path(__file__).resolve().parent


class PersonalPackageTests(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory(prefix="zgx-personal-test-")
        self.addCleanup(self.tmp.cleanup)
        self.root = Path(self.tmp.name)
        self.home = self.root / "home"
        self.home.mkdir()
        self.repo = self.root / "repo"
        (self.repo / "scripts").mkdir(parents=True)
        (self.repo / "apps/zgx/target").mkdir(parents=True)
        for name in ("build-zgx-personal.sh", "zgx-personal-package.py"):
            shutil.copy2(SCRIPTS / name, self.repo / "scripts" / name)
        (self.repo / "Cargo.toml").write_text('[workspace.package]\nversion = "0.0.0"\n')
        self.env = os.environ.copy()
        self.env.update(HOME=str(self.home), PATH="/usr/bin:/bin", PYTHONDONTWRITEBYTECODE="1")
        self.stage = self.root / "stage"
        self.make_package(self.stage)
        self.data = self.home / ".zeron"
        self.data.mkdir()
        (self.data / "keep").write_text("data")

    def make_package(self, stage):
        stage.mkdir(parents=True)
        c = self.root / "version.c"
        c.write_text('#include <stdio.h>\n#include <string.h>\nconst char cli_marker[] = "Multi-device controller for coding agents";\nint main(int argc, char **argv) { (void)argc; puts(strstr(argv[0], "engine") ? "zeron-engine 0.0.0" : "zeron 0.0.0"); return 0; }\n')
        subprocess.run(["gcc", str(c), "-o", str(stage / "zeron")], check=True)
        shutil.copy2(stage / "zeron", stage / "zeron-engine")
        (stage / "zgx-package").write_text("0.0.0\n")
        (stage / "zeron.desktop").write_text("desktop")
        (stage / "zeron.png").write_text("icon")
        for name in ("ui/app.luau", "plugins-builtin/git/init.luau"):
            path = stage / name
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_text("test content")
        digest = hashlib.sha256(b"test content").hexdigest()
        (stage / "package-manifest.json").write_text(json.dumps({
            "engine_version": "0.0.0", "ui": ["app.luau"], "ui_sha256": {"app.luau": digest},
            "builtins": {"git": ["init.luau"]}, "builtins_sha256": {"git": {"init.luau": digest}},
        }))

    def helper(self, *args, succeeds=True):
        result = subprocess.run([sys.executable, str(self.repo / "scripts/zgx-personal-package.py"), *map(str, args)],
                                cwd=self.repo, env=self.env, text=True, capture_output=True)
        if succeeds:
            self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        else:
            self.assertNotEqual(result.returncode, 0, result.stdout + result.stderr)
        return result

    def test_verifier_checks_versions_manifest_hashes_and_symlinks(self):
        self.helper("verify", self.stage, "0.0.0")
        self.helper("verify", self.stage, "1.0.0", succeeds=False)
        ui = self.stage / "ui/app.luau"
        ui.write_text("changed")
        self.helper("verify", self.stage, "0.0.0", succeeds=False)
        ui.write_text("test content")
        (self.stage / "ui/link").symlink_to("app.luau")
        self.helper("verify", self.stage, "0.0.0", succeeds=False)

    def test_install_optional_launcher_and_preserves_previous_version(self):
        root = self.home / ".local/share/zeron-app"
        (root / "0.0.old").mkdir(parents=True)
        (root / "0.0.old/keep").write_text("old")
        (root / "current").symlink_to("0.0.old")
        self.helper("install", self.stage, root)
        self.assertEqual(os.readlink(root / "current"), "0.0.0")
        self.assertEqual((root / "0.0.old/keep").read_text(), "old")
        launcher = self.home / ".local/bin/zeron"
        self.assertFalse(launcher.exists())
        self.helper("install", self.stage, root, "--link-launcher")
        self.assertTrue(launcher.is_symlink())
        self.assertEqual(Path(os.readlink(launcher)), root / "current/zeron")
        self.assertEqual((self.data / "keep").read_text(), "data")

    def test_old_engine_is_refused_before_it_can_start(self):
        started = self.root / "engine-started"
        source = self.root / "old-engine.c"
        source.write_text('#include <stdio.h>\nint main(void) { FILE *f = fopen('
                          + json.dumps(str(started))
                          + ', "w"); if (f) fclose(f); puts("zeron-engine 0.0.0"); return 0; }\n')
        subprocess.run(["gcc", str(source), "-o", str(self.stage / "zeron-engine")], check=True)
        result = self.helper("verify", self.stage, "0.0.0", succeeds=False)
        self.assertIn("predates the shared command line", result.stderr)
        self.assertFalse(started.exists())

    def test_install_rejects_nonlinks_symlink_ancestor_and_same_version_change(self):
        root = self.home / "apps"
        root.mkdir()
        (root / "current").write_text("keep")
        self.helper("install", self.stage, root, succeeds=False)
        self.assertEqual((root / "current").read_text(), "keep")
        (root / "current").unlink()
        launcher = self.home / ".local/bin/zeron"
        launcher.parent.mkdir(parents=True)
        launcher.write_text("old binary")
        self.helper("install", self.stage, root, "--link-launcher", succeeds=False)
        self.assertEqual(launcher.read_text(), "old binary")
        self.assertFalse((root / "0.0.0").exists())
        alias = self.home / "alias"
        alias.symlink_to(root, target_is_directory=True)
        self.helper("install", self.stage, alias, succeeds=False)
        self.helper("install", self.stage, root)
        (self.stage / "zeron.desktop").write_text("changed")
        self.helper("install", self.stage, root, succeeds=False)
        self.assertEqual((root / "0.0.0/zeron.desktop").read_text(), "desktop")
        self.assertEqual(os.readlink(root / "current"), "0.0.0")

    def test_unpack_valid_archive(self):
        archive = self.root / "ok.tar.gz"
        with tarfile.open(archive, "w:gz") as tar:
            tar.add(self.stage, arcname="release")
        dest = self.root / "release"
        self.helper("unpack", archive, dest, "0.0.0")
        self.helper("verify", dest, "0.0.0")

    def test_unpack_rejects_traversal_and_links(self):
        for name, kind, target in (("release/../../escaped", tarfile.REGTYPE, ""),
                                   ("release/link", tarfile.SYMTYPE, "../../escaped"),
                                   ("release/hardlink", tarfile.LNKTYPE, "release/zeron")):
            with self.subTest(name=name):
                archive = self.root / "bad.tar.gz"
                with tarfile.open(archive, "w:gz") as tar:
                    info = tarfile.TarInfo(name)
                    info.type = kind
                    info.linkname = target
                    if kind == tarfile.REGTYPE:
                        info.size = 3
                        tar.addfile(info, io.BytesIO(b"bad"))
                    else:
                        tar.addfile(info)
                self.helper("unpack", archive, self.root / "release", "0.0.0", succeeds=False)
                self.assertFalse((self.root / "release").exists())
                self.assertFalse((self.root / "escaped").exists())

    def test_build_wrapper_uses_isolated_release_engine_and_does_not_install(self):
        prefix = self.root / "envs/zeron-dev"
        (prefix / "bin").mkdir(parents=True)
        (prefix / "share/rustup/toolchains").mkdir(parents=True)
        cargo = prefix / "bin/cargo"
        cargo.write_text('''#!/bin/sh
if [ "$1" = --version ]; then echo 'cargo fake'; exit; fi
printf '%s\\n' "$*" "$LUAU_CXXFLAGS" "$CARGO_BUILD_JOBS" "${CARGO_TARGET_DIR-unset}" "$PKG_CONFIG" > "$TEST_LOG"
mkdir -p target/release
cp "$FAKE_ENGINE" target/release/zeron-engine
''')
        cargo.chmod(0o755)
        rustc = prefix / "bin/rustc"
        rustc.write_text("#!/bin/sh\necho 'rustc fake'\n")
        rustc.chmod(0o755)
        package = self.repo / "scripts/package-linux.sh"
        package.write_text('''#!/bin/sh
set -eu
printf '%s\\n' "$ZGX_VERSION" "$ZGX_ENGINE" "$PROFILE" "$LUAU_CXXFLAGS" >> "$TEST_LOG"
test -x "$ZGX_ENGINE"
name="zeron-$ZGX_VERSION-linux-$(uname -m)"
mkdir -p target/package
tar -czf "target/package/$name.tar.gz" -C "$FAKE_ARCHIVES" "$name"
''')
        fixtures = self.root / "archives"
        fixtures.mkdir()
        archive_name = f"zeron-0.0.0-linux-{platform.machine()}"
        shutil.copytree(self.stage, fixtures / archive_name)
        log = self.root / "build.log"
        env = {**self.env, "CONDA_DEFAULT_ENV": "zeron-dev", "CONDA_PREFIX": str(prefix),
               "CARGO_TARGET_DIR": str(self.root / "should-not-use"), "CARGO_BUILD_JOBS": "20",
               "TEST_LOG": str(log), "FAKE_ENGINE": str(self.stage / "zeron-engine"),
               "FAKE_ARCHIVES": str(fixtures)}
        result = subprocess.run(["bash", str(self.repo / "scripts/build-zgx-personal.sh")],
                                cwd=self.repo, env=env, capture_output=True, text=True)
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        self.assertEqual(log.read_text().splitlines(), [
            "build --release --locked -p zeron --bin zeron-engine -j 8", "-DNDEBUG", "8", "unset",
            "/usr/bin/pkg-config", "0.0.0", str(self.repo / "target/release/zeron-engine"), "release", "-DNDEBUG"])
        self.assertTrue((self.repo / "target/package" / archive_name / "zeron").is_file())
        self.assertFalse((self.home / ".local/share/zeron-app").exists())
        self.assertFalse((self.home / ".local/bin/zeron").exists())
        self.assertEqual((self.data / "keep").read_text(), "data")


if __name__ == "__main__":
    unittest.main(verbosity=2)
