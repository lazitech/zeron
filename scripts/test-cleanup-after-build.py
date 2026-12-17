#!/usr/bin/env python3
"""Exercise cleanup only in temporary repositories, homes and Conda prefixes."""
import fcntl
import hashlib
import json
import os
from pathlib import Path
import platform
import shutil
import subprocess
import sys
import tempfile
import time
import unittest

SCRIPTS = Path(__file__).resolve().parent


class CleanupTests(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory(prefix="zgx-cleanup-test-")
        self.addCleanup(self.tmp.cleanup)
        self.root = Path(self.tmp.name)
        self.repo = self.root / "repo"
        self.home = self.root / "home"
        self.target = self.repo / "target"
        self.zgx_target = self.repo / "apps/zgx/target"
        self.prefix = self.root / "envs/zeron-dev"
        (self.repo / "scripts").mkdir(parents=True)
        (self.repo / "apps/zgx").mkdir(parents=True)
        self.home.mkdir()
        for name in ("cleanup-after-build.py", "zgx-personal-package.py"):
            shutil.copy2(SCRIPTS / name, self.repo / "scripts" / name)
        (self.repo / "Cargo.toml").write_text('[workspace.package]\nversion = "0.0.0"\n')
        (self.repo / "apps/zgx/Cargo.toml").write_text('[package]\nname = "test"\n')
        (self.prefix / "conda-meta").mkdir(parents=True)
        (self.prefix / "conda-meta/history").write_text("history")
        for path in ("registry/cache/crate", "git/checkouts/zgx/repo", "git/db/zgx/HEAD",
                     "share/rustup/toolchains/stable/file", "share/rustup/downloads/file",
                     "share/rustup/tmp/file", "share/rustup/update-hashes/file", ".global-cache"):
            p = self.prefix / path
            p.parent.mkdir(parents=True, exist_ok=True)
            p.write_text("cache")
        (self.prefix / "bin").mkdir()
        (self.prefix / "bin/rustup").write_text("entry point")
        (self.prefix / "bin/cargo").symlink_to("rustup")
        (self.prefix / "share/rustup/settings.toml").write_text("settings")
        cli = self.home / ".local/share/zgx-cli/bin/zgx"
        cli.parent.mkdir(parents=True)
        cli.write_text("retained CLI")
        for target in (self.target, self.zgx_target):
            for profile in ("debug", "release"):
                directory = target / profile
                (directory / "deps").mkdir(parents=True)
                (directory / "deps/build").write_text("intermediate")
                for lock in (".cargo-lock", ".cargo-build-lock", ".cargo-artifact-lock"):
                    (directory / lock).touch()
        (self.home / ".zeron").mkdir()
        (self.home / ".zeron/data").write_text("preserve")
        self.stage = self.target / "package" / f"zeron-0.0.0-linux-{platform.machine()}"
        self.package(self.stage)

    def package(self, path):
        path.mkdir(parents=True)
        source = self.root / "fake.c"
        source.write_text('#include <stdio.h>\n#include <string.h>\nconst char cli_marker[] = "Multi-device controller for coding agents";\nint main(int argc, char **argv) { (void)argc; puts(strstr(argv[0], "engine") ? "zeron-engine 0.0.0" : "zeron 0.0.0"); return 0; }\n')
        subprocess.run(["gcc", "-g", str(source), "-o", str(path / "zeron")], check=True)
        shutil.copy2(path / "zeron", path / "zeron-engine")
        (path / "zgx-package").write_text("0.0.0\n")
        (path / "zeron.desktop").write_text("desktop")
        (path / "zeron.png").write_text("icon")
        for rel in ("ui/app.luau", "plugins-builtin/git/init.luau"):
            file = path / rel
            file.parent.mkdir(parents=True, exist_ok=True)
            file.write_text("test data")
        digest = hashlib.sha256(b"test data").hexdigest()
        (path / "package-manifest.json").write_text(json.dumps({
            "engine_version": "0.0.0", "ui": ["app.luau"],
            "ui_sha256": {"app.luau": digest}, "builtins": {"git": ["init.luau"]},
            "builtins_sha256": {"git": {"init.luau": digest}},
        }))

    def run_clean(self, *args, expected=0):
        env = os.environ.copy()
        env.update(HOME=str(self.home), PATH="/usr/bin:/bin")
        env.pop("CONDA_PREFIX", None)
        result = subprocess.run([sys.executable, str(self.repo / "scripts/cleanup-after-build.py"),
                                 "--dev-prefix", str(self.prefix), *args], env=env,
                                cwd=self.repo, text=True, capture_output=True)
        if expected == 0:
            self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        else:
            self.assertNotEqual(result.returncode, 0, result.stdout + result.stderr)
        return result

    def test_staged_package_and_both_targets(self):
        hardlink = self.root / "old-binary"
        os.link(self.stage / "zeron", hardlink)
        self.run_clean()
        self.assertTrue((self.stage / "zeron").is_file())
        self.assertTrue((self.stage / "zeron-engine").is_file())
        for target in (self.target, self.zgx_target):
            self.assertFalse((target / "debug/deps").exists())
            self.assertFalse((target / "release/deps").exists())
            self.assertTrue((target / "debug/.cargo-lock").is_file())
        self.assertFalse((self.prefix / "git").exists())
        self.assertFalse((self.prefix / "registry").exists())
        self.assertFalse((self.prefix / "share/rustup/toolchains").exists())
        for relative in ("downloads", "tmp", "update-hashes"):
            self.assertFalse((self.prefix / "share/rustup" / relative).exists())
        self.assertFalse((self.prefix / ".global-cache").exists())
        self.assertEqual((self.prefix / "bin/rustup").read_text(), "entry point")
        self.assertTrue((self.prefix / "bin/cargo").is_symlink())
        self.assertEqual((self.prefix / "share/rustup/settings.toml").read_text(), "settings")
        self.assertEqual((self.home / ".local/share/zgx-cli/bin/zgx").read_text(), "retained CLI")
        self.assertEqual((self.home / ".zeron/data").read_text(), "preserve")
        sections = subprocess.check_output(["readelf", "-S", self.stage / "zeron"], text=True)
        self.assertNotIn(".debug_info", sections)
        self.assertIn(".debug_info", subprocess.check_output(["readelf", "-S", hardlink], text=True))

    def test_installed_preferred_and_old_version_preserved(self):
        root = self.home / ".local/share/zeron-app"
        self.package(root / "0.0.0")
        (root / "old").mkdir()
        (root / "old/keep").touch()
        (root / "current").symlink_to("0.0.0")
        self.run_clean("--keep-rust", "--keep-debug-symbols")
        self.assertTrue((root / "old/keep").exists())
        self.assertTrue((root / "current/zeron").exists())
        self.assertFalse(self.stage.exists())
        self.assertTrue((self.prefix / "git/checkouts/zgx/repo").exists())
        self.assertTrue((self.prefix / "registry/cache/crate").exists())
        self.assertTrue((self.prefix / "share/rustup/toolchains/stable/file").exists())
        sections = subprocess.check_output(["readelf", "-S", root / "current/zeron"], text=True)
        self.assertIn(".debug_info", sections)

    def test_custom_install_dir(self):
        custom = self.root / "custom"
        self.package(custom / "0.0.0")
        (custom / "current").symlink_to("0.0.0")
        self.run_clean("--install-dir", str(custom))
        self.assertTrue((custom / "current/zeron").exists())

    def test_dry_run_does_not_change_files(self):
        before = {str(p.relative_to(self.root)): (p.lstat().st_ino, p.lstat().st_size) for p in self.root.rglob("*")}
        self.run_clean("--dry-run")
        after = {str(p.relative_to(self.root)): (p.lstat().st_ino, p.lstat().st_size) for p in self.root.rglob("*")}
        self.assertEqual(before, after)

    def snapshot(self):
        result = {}
        for path in self.root.rglob("*"):
            metadata = path.lstat()
            content = (os.readlink(path) if path.is_symlink() else
                       hashlib.sha256(path.read_bytes()).hexdigest() if path.is_file() else None)
            result[str(path.relative_to(self.root))] = (metadata.st_ino, metadata.st_mode, content)
        return result

    def test_launcher_into_deleted_target_is_refused_without_changes(self):
        launcher = self.home / ".local/bin/zeron"
        launcher.parent.mkdir(parents=True)
        for target in (self.target, self.zgx_target):
            executable = target / "debug/zeron"
            shutil.copy2(self.stage / "zeron", executable)
            # Follow an intermediate relative symlink as well as the launcher.
            intermediate = self.home / "old-app"
            intermediate.symlink_to(executable)
            launcher.symlink_to("../../old-app")
            for arguments in ((), ("--dry-run",), ("--keep-rust",)):
                with self.subTest(target=target, arguments=arguments):
                    before = self.snapshot()
                    result = self.run_clean(*arguments, expected=1)
                    self.assertEqual(self.snapshot(), before)
                    for text in (str(launcher), str(executable), "Preserve the GPUI executable",
                                 "rollback", "repoint the launcher", "docs/development/conda.md"):
                        self.assertIn(text, result.stderr)
            launcher.unlink()
            intermediate.unlink()

    def test_launcher_into_kept_package_is_allowed_and_summarized(self):
        root = self.home / ".local/share/zeron-app"
        self.package(root / "0.0.0")
        (root / "current").symlink_to("0.0.0")
        launcher = self.home / ".local/bin/zeron"
        launcher.parent.mkdir(parents=True)
        launcher.symlink_to(root / "current/zeron")
        before = self.snapshot()
        result = self.run_clean("--dry-run")
        self.assertEqual(self.snapshot(), before)
        self.assertIn(f"Launcher: {launcher} -> {root / '0.0.0/zeron'}", result.stdout)
        self.run_clean()
        self.assertTrue(launcher.is_file())
        self.assertFalse(self.stage.exists())

    def test_launcher_chain_through_deleted_path_is_refused_without_changes(self):
        saved = self.home / "saved/zeron"
        saved.parent.mkdir()
        shutil.copy2(self.stage / "zeron", saved)
        launcher = self.home / ".local/bin/zeron"
        launcher.parent.mkdir(parents=True)
        for target in (self.target, self.zgx_target):
            # Both an executable link and a directory link can vanish while
            # the final saved binary remains outside the deletion paths.
            for directory_link in (False, True):
                with self.subTest(target=target, directory_link=directory_link):
                    intermediate = target / "old-launcher"
                    intermediate.symlink_to(os.path.relpath(saved.parent if directory_link else saved,
                                                            intermediate.parent),
                                            target_is_directory=directory_link)
                    launcher.symlink_to(intermediate / "zeron" if directory_link else intermediate)
                    self.assertEqual(launcher.resolve(), saved)
                    for arguments in ((), ("--dry-run",)):
                        before = self.snapshot()
                        result = self.run_clean(*arguments, expected=1)
                        self.assertEqual(self.snapshot(), before)
                        self.assertIn(str(intermediate), result.stderr)
                        self.assertIn("Preserve the GPUI executable", result.stderr)
                    launcher.unlink()
                    intermediate.unlink()

    def test_launcher_cannot_traverse_deleted_directory_with_dotdot(self):
        launcher = self.root / "launcher"
        launcher.symlink_to(self.target / "debug/deps/../../package" / self.stage.name / "zeron")
        self.assertEqual(launcher.resolve(), self.stage / "zeron")
        before = self.snapshot()
        result = self.run_clean("--launcher", str(launcher), expected=1)
        self.assertIn(str(self.target / "debug/deps"), result.stderr)
        self.assertEqual(self.snapshot(), before)

    def test_launcher_symlink_loop_and_hop_limit_refuse_without_changes(self):
        launcher = self.root / "launcher"
        launcher.symlink_to("other-link")
        other = self.root / "other-link"
        other.symlink_to("launcher")
        before = self.snapshot()
        result = self.run_clean("--launcher", str(launcher), expected=1)
        self.assertIn("symlink loop", result.stderr)
        self.assertEqual(self.snapshot(), before)
        other.unlink()
        other.symlink_to("link-0")
        for i in range(40):
            (self.root / f"link-{i}").symlink_to(f"link-{i+1}" if i < 39 else self.stage / "zeron")
        before = self.snapshot()
        result = self.run_clean("--launcher", str(launcher), expected=1)
        self.assertIn("40 symlink hops", result.stderr)
        self.assertEqual(self.snapshot(), before)

    def test_custom_launcher_into_kept_stage_is_allowed(self):
        launcher = self.root / "custom-launcher"
        launcher.symlink_to(self.stage / "zeron")
        result = self.run_clean("--launcher", str(launcher))
        self.assertIn(f"Launcher: {launcher} -> {self.stage / 'zeron'}", result.stdout)
        self.assertTrue(launcher.is_file())

    def test_custom_launcher_into_deleted_target_is_refused(self):
        executable = self.target / "debug/deps/zeron"
        shutil.copy2(self.stage / "zeron", executable)
        launcher = self.root / "custom-launcher"
        launcher.symlink_to(executable)
        before = self.snapshot()
        self.run_clean("--launcher", str(launcher), expected=1)
        self.assertEqual(self.snapshot(), before)

    def test_missing_launcher_is_allowed(self):
        launcher = self.root / "missing-launcher"
        result = self.run_clean("--launcher", str(launcher))
        self.assertIn(f"Launcher: {launcher} -> (missing)", result.stdout)
        self.assertTrue((self.stage / "zeron").is_file())
        self.assertFalse((self.target / "debug/deps").exists())

    def test_invalid_manifest_stops_before_deletion(self):
        (self.stage / "ui/app.luau").write_text("corrupt")
        self.run_clean(expected=1)
        self.assertTrue((self.target / "debug/deps/build").exists())
        self.assertTrue((self.prefix / "registry").exists())

    def test_missing_executable_stops_before_deletion(self):
        (self.stage / "zeron-engine").unlink()
        self.run_clean(expected=1)
        self.assertTrue((self.target / "debug/deps/build").exists())

    def test_install_symlink_cannot_escape_or_traverse_symlink(self):
        install = self.root / "install"
        install.mkdir()
        (install / "current").symlink_to(self.stage)
        self.run_clean("--install-dir", str(install), expected=1)
        (install / "current").unlink()
        (install / "alias").symlink_to(self.stage, target_is_directory=True)
        (install / "current").symlink_to("alias")
        self.run_clean("--install-dir", str(install), expected=1)
        linked_root = self.root / "linked"
        linked_root.symlink_to(install, target_is_directory=True)
        self.run_clean("--install-dir", str(linked_root), expected=1)
        self.assertTrue((self.target / "debug/deps/build").exists())

    def test_wrong_or_symlinked_prefix_rejected(self):
        wrong = self.root / "envs/other"
        wrong.mkdir()
        result = subprocess.run([sys.executable, str(self.repo / "scripts/cleanup-after-build.py"),
                                 "--dev-prefix", str(wrong)], env={**os.environ, "HOME": str(self.home)},
                                capture_output=True)
        self.assertNotEqual(result.returncode, 0)
        linked = self.root / "prefix-link"
        linked.symlink_to(self.prefix.parent, target_is_directory=True)
        result = subprocess.run([sys.executable, str(self.repo / "scripts/cleanup-after-build.py"),
                                 "--dev-prefix", str(linked / "zeron-dev")],
                                env={**os.environ, "HOME": str(self.home)}, capture_output=True)
        self.assertNotEqual(result.returncode, 0)
        self.assertTrue((self.prefix / "registry").exists())

    def test_runtime_library_deleted_or_missing_is_rejected(self):
        fake = self.root / "tools"
        fake.mkdir()
        ldd = fake / "ldd"
        for output in ("libmissing.so => not found", f"libtest.so => {self.prefix}/share/rustup/toolchains/stable/libfoo.so"):
            ldd.write_text("#!/bin/sh\nprintf '%s\\n' '" + output + "'\n")
            ldd.chmod(0o755)
            env = {**os.environ, "HOME": str(self.home), "PATH": f"{fake}:/usr/bin:/bin"}
            result = subprocess.run([sys.executable, str(self.repo / "scripts/cleanup-after-build.py"),
                                     "--dev-prefix", str(self.prefix)], env=env, capture_output=True)
            self.assertNotEqual(result.returncode, 0)
            self.assertTrue((self.target / "debug/deps/build").exists())

    def test_cache_parent_symlink_rejected(self):
        rustup = self.prefix / "share/rustup"
        outside = self.root / "outside-rustup"
        rustup.rename(outside)
        rustup.symlink_to(outside, target_is_directory=True)
        self.run_clean(expected=1)
        self.assertTrue((outside / "toolchains/stable/file").exists())

    def test_symlink_target_rejected(self):
        shutil.rmtree(self.zgx_target)
        outside = self.root / "outside"
        outside.mkdir()
        (outside / "keep").touch()
        self.zgx_target.symlink_to(outside, target_is_directory=True)
        self.run_clean(expected=1)
        self.assertTrue((outside / "keep").exists())
        self.assertTrue((self.target / "debug/deps/build").exists())

    def test_both_workspace_locks_and_cache_lock(self):
        for path in (self.target / "debug/.cargo-lock", self.zgx_target / "release/.cargo-build-lock", self.prefix / ".package-cache"):
            with self.subTest(path=path):
                with path.open("a") as lock:
                    fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
                    self.run_clean(expected=1)
                self.assertTrue((self.target / "debug/deps/build").exists())

    def test_installed_cleanup_lock_blocks_other_worktrees(self):
        root = self.home / ".local/share/zeron-app"
        self.package(root / "0.0.0")
        (root / "current").symlink_to("0.0.0")
        with (root / ".cleanup-after-build.lock").open("a") as lock:
            fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
            self.run_clean("--keep-rust", expected=1)
        self.assertTrue((self.target / "debug/deps/build").exists())

    def test_strip_failure_keeps_everything(self):
        fake = self.root / "tools"
        fake.mkdir()
        (fake / "strip").write_text("#!/bin/sh\nexit 1\n")
        (fake / "strip").chmod(0o755)
        env = os.environ.copy()
        env.update(HOME=str(self.home), PATH=f"{fake}:/usr/bin:/bin")
        result = subprocess.run([sys.executable, str(self.repo / "scripts/cleanup-after-build.py"), "--dev-prefix", str(self.prefix)], env=env, capture_output=True)
        self.assertNotEqual(result.returncode, 0)
        self.assertTrue((self.target / "debug/deps/build").exists())
        self.assertTrue((self.prefix / "registry").exists())

    def test_active_rust_process_blocks_even_when_keeping_rust(self):
        source = self.root / "sleeper.c"
        source.write_text('#include <unistd.h>\nint main(void) { sleep(30); return 0; }\n')
        rustc = self.prefix / "share/rustup/toolchains/stable/bin/rustc"
        rustc.parent.mkdir(parents=True)
        subprocess.run(["gcc", str(source), "-o", str(rustc)], check=True)
        process = subprocess.Popen([str(rustc)])
        try:
            for _ in range(100):
                try:
                    if Path(os.readlink(f"/proc/{process.pid}/exe")) == rustc:
                        break
                except OSError:
                    pass
                time.sleep(0.01)
            else:
                self.fail("test process did not start")
            result = self.run_clean("--keep-rust", expected=1)
            self.assertIn("Rust is still running", result.stderr)
            self.assertTrue((self.target / "debug/deps/build").exists())
        finally:
            process.terminate()
            process.wait(timeout=5)


if __name__ == "__main__":
    unittest.main(verbosity=2)
