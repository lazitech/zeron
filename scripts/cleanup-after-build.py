#!/usr/bin/env python3
"""Keep a runnable zgx package; discard build caches and Rust toolchains."""

import argparse
from collections import deque
import contextlib
import fcntl
import importlib.util
import os
from pathlib import Path
import platform
import re
import shutil
import subprocess
import sys
import tempfile
import tomllib

# Dry runs must not create a Python bytecode cache beside the helper.
sys.dont_write_bytecode = True
_spec = importlib.util.spec_from_file_location("zgx_personal_package", Path(__file__).with_name("zgx-personal-package.py"))
_package = importlib.util.module_from_spec(_spec)
_spec.loader.exec_module(_package)


class CleanupError(Exception):
    pass


def require(condition, message):
    if not condition:
        raise CleanupError(message)


def no_symlink_ancestors(path, root):
    require(path.is_relative_to(root), f"Path is outside cleanup root: {path}")
    candidate = root
    require(not candidate.is_symlink(), f"Refusing symlink directory: {candidate}")
    for part in path.relative_to(root).parts[:-1]:
        candidate /= part
        require(not candidate.is_symlink(), f"Refusing symlink directory: {candidate}")


def version(binary):
    require(binary.is_file() and not binary.is_symlink(), f"Not a regular executable: {binary}")
    with binary.open("rb") as source:
        require(source.read(4) == b"\x7fELF", f"Not a Linux ELF executable: {binary}")
    result = subprocess.run(
        [str(binary), "--version"], capture_output=True, text=True, timeout=15
    )
    require(
        result.returncode == 0 and result.stdout.strip().startswith(binary.name + " "),
        f"Executable check failed for {binary}: {result.stderr.strip()}",
    )
    return result.stdout.strip()


def check_runtime(binary, deletions):
    result = subprocess.run(
        ["ldd", str(binary)], capture_output=True, text=True, timeout=15
    )
    # Statically linked executables need no shared libraries.
    if result.returncode:
        require(
            "not a dynamic executable" in result.stderr + result.stdout
            or "statically linked" in result.stderr + result.stdout,
            f"Could not inspect runtime libraries for {binary}: {result.stderr.strip()}",
        )
        return
    require("not found" not in result.stdout, f"Missing runtime library for {binary}")
    for match in re.finditer(r"(?:=>\s*)?(/\S+)", result.stdout):
        library = Path(match.group(1)).resolve()
        for deletion in deletions:
            require(
                library != deletion and not library.is_relative_to(deletion),
                f"A runtime library would be removed: {library}",
            )


def check_launcher(launcher, package, deletions):
    # Resolve components ourselves: Path.resolve() hides intermediate links
    # and directories that cleanup may remove even when the final file stays.
    pending = deque(launcher.parts[1:])
    resolved = Path(launcher.anchor)
    seen = set()
    hops = 0
    while pending:
        part = pending.popleft()
        resolved = resolved.parent if part == ".." else resolved / part
        for deletion in deletions if resolved != package / "zeron" else ():
            require(
                resolved != deletion and not resolved.is_relative_to(deletion),
                f"Refusing cleanup: launcher {launcher} resolves to {resolved}, "
                f"which would be removed ({deletion}). Preserve the GPUI executable "
                "outside both target directories for rollback (for example "
                "~/.local/share/zeron-gpui/zeron), then repoint the launcher to "
                "that saved binary or the kept zgx package's zeron before retrying. "
                "See docs/development/conda.md for the preserve/rollback steps.",
            )
        if resolved.is_symlink():
            state = (resolved, tuple(pending))
            require(state not in seen, f"Refusing cleanup: symlink loop in launcher {launcher} at {resolved}.")
            seen.add(state)
            hops += 1
            require(hops <= 40, f"Refusing cleanup: launcher {launcher} exceeds 40 symlink hops.")
            target = Path(os.readlink(resolved))
            resolved = Path(target.anchor) if target.is_absolute() else resolved.parent
            pending.extendleft(reversed(target.parts[1:] if target.is_absolute() else target.parts))
    return resolved if resolved.exists() else None


@contextlib.contextmanager
def exclusive_locks(paths):
    descriptors = []
    try:
        for path in paths:
            descriptor = os.open(path, os.O_RDWR | os.O_CREAT | os.O_NOFOLLOW, 0o600)
            descriptors.append(descriptor)
            try:
                fcntl.flock(descriptor, fcntl.LOCK_EX | fcntl.LOCK_NB)
            except BlockingIOError as error:
                raise CleanupError(f"Cargo or another cleanup is using {path}; retry after it finishes.") from error
        yield
    finally:
        for descriptor in reversed(descriptors):
            os.close(descriptor)


def allocated_bytes(paths):
    if not paths:
        return 0
    result = subprocess.run(
        ["du", "-s", "--block-size=1", "--", *(str(path) for path in paths)],
        capture_output=True,
        text=True,
        check=True,
    )
    return sum(int(line.split(maxsplit=1)[0]) for line in result.stdout.splitlines())


def remove(path):
    if path.is_symlink() or path.is_file():
        path.unlink()
    elif path.is_dir():
        shutil.rmtree(path)


def dev_environment(value):
    if value:
        prefix = Path(value).absolute()
    else:
        active = Path(os.environ.get("CONDA_PREFIX", ""))
        prefix = active if active.name == "zeron-dev" else Path.home() / "miniconda3/envs/zeron-dev"
    require(".." not in prefix.parts, "Use an environment path without '..' components.")
    for directory in (prefix, *prefix.parents):
        require(not directory.is_symlink(), f"Refusing symlink environment directory: {directory}")
    prefix = prefix.resolve()
    require(
        prefix.name == "zeron-dev" and prefix.parent.name == "envs",
        "--dev-prefix must identify an envs/zeron-dev Conda environment.",
    )
    require((prefix / "conda-meta/history").is_file(), f"Conda environment not found: {prefix}")
    return prefix


def check_rust_processes(prefix):
    rust_home = prefix / "share/rustup/toolchains"
    shims = {prefix / "bin" / name for name in ("cargo", "rustc", "rustup", "rustfmt", "clippy-driver")}
    for entry in Path("/proc").iterdir():
        if not entry.name.isdigit():
            continue
        try:
            executable = Path(os.readlink(entry / "exe"))
        except OSError:
            continue
        require(
            executable not in shims and not executable.is_relative_to(rust_home),
            f"Rust is still running in zeron-dev (PID {entry.name}); retry after it finishes.",
        )


def clean(args):
    require(sys.platform.startswith("linux"), "This script supports the Linux development environment.")
    repo = Path(__file__).resolve().parent.parent
    require((repo / "Cargo.toml").is_file() and (repo / "apps/zgx/Cargo.toml").is_file(),
            "Run the script from its location in the Zeron repository.")
    with (repo / "Cargo.toml").open("rb") as source:
        workspace_version = tomllib.load(source)["workspace"]["package"]["version"]

    target = repo / "target"
    zgx_target = repo / "apps/zgx/target"
    for directory in (target, zgx_target):
        no_symlink_ancestors(directory, repo)
        require(not directory.is_symlink(), f"Refusing symlink target: {directory}")
        require(not directory.exists() or directory.is_dir(), f"Not a target directory: {directory}")

    install_root = _package.regular_path(Path(args.install_dir).expanduser())
    current = install_root / "current"
    if current.is_symlink():
        link_target = Path(os.readlink(current))
        package = _package.regular_path(link_target if link_target.is_absolute() else install_root / link_target)
        require(package.is_dir(), f"Installed package is not a directory: {current}")
        require(package.parent == install_root, f"Installed current must point to a version directory in {install_root}")
        source_kind = "installed"
    else:
        require(not current.exists(), f"Installed current must be a symlink: {current}")
        package = target / "package" / f"zeron-{workspace_version}-linux-{platform.machine()}"
        no_symlink_ancestors(package, target)
        require(not package.is_symlink() and package.is_dir(),
                f"No installed or staged package found: {package}")
        source_kind = "staged"
    # An installation may not alias a directory slated for deletion.
    package = package.resolve(strict=True)
    user_data = (Path.home() / ".zeron").resolve()
    require(package != user_data and not package.is_relative_to(user_data),
            "Refusing to modify a package inside ~/.zeron.")
    expected = _package.verify_package(package, workspace_version if source_kind == "staged" else None)
    binaries = [package / "zeron", package / "zeron-engine"]

    deletions = []
    # Different worktrees may retain the same installed version. Serialize
    # cleanup there too, even when both targets are absent and Rust is kept.
    locks = [install_root / ".cleanup-after-build.lock"] if source_kind == "installed" else []
    lock_names = (".cargo-lock", ".cargo-build-lock", ".cargo-artifact-lock")
    for directory in (target, zgx_target):
        if not directory.exists():
            continue
        locks.append(directory / ".cleanup-after-build.lock")
        for child in sorted(directory.iterdir()):
            if child.name == ".cleanup-after-build.lock":
                continue
            if child.name in ("debug", "release"):
                require(not child.is_symlink() and child.is_dir(), f"Refusing non-directory profile: {child}")
                locks.extend(child / name for name in lock_names)
                deletions.extend(p for p in sorted(child.iterdir()) if p.name not in lock_names)
            elif child.name == "package" and source_kind == "staged":
                require(not child.is_symlink() and child.is_dir(), f"Refusing non-directory package: {child}")
                deletions.extend(p for p in sorted(child.iterdir()) if p.resolve() != package)
            else:
                deletions.append(child)

    prefix = dev_environment(args.dev_prefix)
    if not args.keep_rust:
        rust_home = prefix / "share/rustup"
        cache_paths = [prefix / "registry", prefix / "git"]
        cache_paths.extend(rust_home / name for name in ("toolchains", "downloads", "tmp", "update-hashes"))
        cache_paths.extend(prefix / name for name in (".global-cache", ".global-cache-shm", ".global-cache-wal"))
        for path in cache_paths:
            no_symlink_ancestors(path, prefix)
        deletions.extend(cache_paths)
        locks.extend([prefix / ".package-cache-mutate", prefix / ".package-cache"])
    for deletion in deletions:
        # Resolving a symlink slated for unlinking is intentionally unnecessary;
        # only directories actually removed recursively can contain the package.
        if not deletion.is_symlink():
            real = deletion.resolve()
            require(package != real and not package.is_relative_to(real),
                    f"Kept package is inside a cleanup path: {deletion}")
    launcher = Path(args.launcher).expanduser().absolute()
    launcher_target = check_launcher(launcher, package, deletions)
    versions = {binary: version(binary) for binary in binaries}
    for binary in binaries:
        check_runtime(binary, deletions)
    if not args.keep_debug_symbols:
        require(shutil.which("strip"), "Install binutils (strip), or use --keep-debug-symbols.")
    check_rust_processes(prefix)

    print(f"Keep {source_kind} package: {package} (zeron {expected['version']}, engine {expected['engine_version']})")
    print(f"Launcher: {launcher} -> {launcher_target if launcher_target is not None else '(missing)'}")
    if not args.keep_debug_symbols:
        print("Remove DWARF debug symbols from the kept executables.")
    print("Remove build caches and tools:")
    for path in deletions:
        if path.exists() or path.is_symlink():
            print(f"  {path}")
    if args.dry_run:
        print("Dry run: no files changed.")
        return

    roots = [path for path in (target, zgx_target, prefix if not args.keep_rust else None) if path and path.exists()]
    if source_kind == "installed" and not any(package.is_relative_to(root) for root in roots):
        roots.append(package)
    with exclusive_locks(locks), contextlib.ExitStack() as stack:
        check_launcher(launcher, package, deletions)
        check_rust_processes(prefix)
        require(_package.verify_package(package) == expected, "Package changed during cleanup.")
        before = allocated_bytes(roots)
        prepared = []
        for binary in binaries:
            require(version(binary) == versions[binary], f"Binary changed during cleanup: {binary}")
            check_runtime(binary, deletions)
            if args.keep_debug_symbols:
                continue
            directory = Path(stack.enter_context(tempfile.TemporaryDirectory(prefix=".cleanup-stage-", dir=package)))
            staged = directory / binary.name
            shutil.copy2(binary, staged)
            subprocess.run(["strip", "--strip-debug", "--", str(staged)], check=True)
            require(version(staged) == versions[binary], f"Stripped binary validation failed: {binary}")
            check_runtime(staged, deletions)
            with staged.open("rb") as source:
                os.fsync(source.fileno())
            prepared.append((staged, binary))
        for staged, binary in prepared:
            os.replace(staged, binary)
        for path in deletions:
            remove(path)
        require(_package.verify_package(package) == expected, "Final package validation failed.")
        after = allocated_bytes(roots)

    remaining = allocated_bytes([p for p in (target, zgx_target) if p.exists()])
    freed = max(0, before - after)
    print(f"Freed approximately {freed} bytes ({freed / 1024**3:.2f} GiB).")
    print(f"Remaining targets: {remaining} bytes ({remaining / 1024**3:.2f} GiB).")
    if not args.keep_rust:
        print("Before the next build: activate zeron-dev and run ./scripts/bootstrap-conda-rust.sh.")
    print("A running Zeron may retain its old binary on disk until restarted.")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--dry-run", action="store_true", help="Show the cleanup plan without changing files.")
    parser.add_argument("--keep-rust", action="store_true", help="Keep Rust toolchains and Cargo download caches; only clean target.")
    parser.add_argument("--keep-debug-symbols", action="store_true", help="Keep the executable's debug symbols.")
    parser.add_argument("--dev-prefix", type=Path, help="Explicit envs/zeron-dev path instead of the active/default environment.")
    parser.add_argument("--install-dir", default=Path.home() / ".local/share/zeron-app", type=Path, help="Installation root containing current (default: ~/.local/share/zeron-app).")
    parser.add_argument("--launcher", default=Path.home() / ".local/bin/zeron", type=Path, help="Launcher to protect from deletion (default: ~/.local/bin/zeron).")
    args = parser.parse_args()
    try:
        clean(args)
    except (CleanupError, ValueError, KeyError, TypeError, OSError, subprocess.SubprocessError) as error:
        print(f"Cleanup stopped: {error}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
