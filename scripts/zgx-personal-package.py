#!/usr/bin/env python3
"""Verify, restore and install personal zgx packages without launching the app."""

import argparse
import hashlib
import json
import mmap
import os
from pathlib import Path, PurePosixPath
import re
import shutil
import subprocess
import tarfile
import tempfile


def require(condition, message):
    if not condition:
        raise ValueError(message)


def regular_path(path):
    """Reject symlinks in a mutation path, including ancestors."""
    path = Path(path).absolute()
    require(".." not in path.parts, f"Use a path without '..': {path}")
    for item in (path, *path.parents):
        require(not item.is_symlink(), f"Refusing symlink path: {item}")
    return path


def binary_version(path, name):
    require(path.is_file() and not path.is_symlink(), f"Not a regular executable: {path}")
    with path.open("rb") as source:
        require(source.read(4) == b"\x7fELF", f"Not a Linux ELF executable: {path}")
        if name == "zeron-engine":
            # As in package-linux.sh: older engines ignored --version and
            # started normally. Refuse them before executing anything.
            with mmap.mmap(source.fileno(), 0, access=mmap.ACCESS_READ) as contents:
                require(contents.find(b"Multi-device controller for coding agents") >= 0,
                        f"Engine predates the shared command line: {path}")
    result = subprocess.run([str(path), "--version"], capture_output=True, text=True, timeout=15)
    match = re.fullmatch(re.escape(name) + r" ([0-9]+\.[0-9]+\.[0-9]+(?:-(?:beta|dev)\.[0-9]+)?)", result.stdout.strip())
    require(result.returncode == 0 and match, f"Version check failed for {path}: {result.stdout} {result.stderr}")
    return match.group(1)


def inventory(directory):
    require(directory.is_dir() and not directory.is_symlink(), f"Missing regular directory: {directory}")
    files = {}
    for path in directory.rglob("*"):
        require(not path.is_symlink(), f"Package contains a symlink: {path}")
        require(path.is_dir() or path.is_file(), f"Package contains a special file: {path}")
        if path.is_file():
            with path.open("rb") as source:
                files[path.relative_to(directory).as_posix()] = hashlib.file_digest(source, "sha256").hexdigest()
    return files


def verify_package(path, expected_version=None):
    path = regular_path(path)
    # Check the complete tree before reading metadata or executing its binaries.
    inventory(path)
    app = binary_version(path / "zeron", "zeron")
    engine = binary_version(path / "zeron-engine", "zeron-engine")
    require(expected_version is None or app == expected_version, f"Expected {expected_version}, got {app}")
    require((path / "zgx-package").read_text().strip() == app, "zgx-package version mismatch")
    require(app == engine, f"App/engine version mismatch: {app} / {engine}")
    manifest = json.loads((path / "package-manifest.json").read_text())
    require(isinstance(manifest, dict), "Manifest must be a JSON object")
    require(manifest.get("engine_version") == engine, "Manifest engine_version mismatch")
    ui = inventory(path / "ui")
    require(ui and sorted(manifest.get("ui", [])) == sorted(ui), "Manifest UI inventory mismatch")
    require(manifest.get("ui_sha256") == ui, "Manifest UI hashes mismatch")
    plugins = path / "plugins-builtin"
    require(plugins.is_dir(), "Missing plugins-builtin")
    builtins = {p.name: inventory(p) for p in plugins.iterdir()}
    require(builtins, "Empty plugins-builtin")
    require(isinstance(manifest.get("builtins"), dict), "Manifest builtins must be an object")
    require(all(sorted(manifest.get("builtins", {}).get(name, [])) == sorted(files)
                   for name, files in builtins.items())
            and set(manifest.get("builtins", {})) == set(builtins), "Manifest plugin inventory mismatch")
    require(manifest.get("builtins_sha256") == builtins, "Manifest plugin hashes mismatch")
    for name in ("zeron.desktop", "zeron.png"):
        require((path / name).is_file(), f"Missing package asset: {name}")
    return {"version": app, "engine_version": engine}


def unpack(archive, stage, expected_version):
    stage = regular_path(stage)
    require(not stage.exists(), f"Stage already exists: {stage}")
    with tempfile.TemporaryDirectory(prefix=".personal-stage-", dir=stage.parent) as temporary:
        root = Path(temporary)
        with tarfile.open(archive, "r:gz") as source:
            for member in source:
                relative = PurePosixPath(member.name)
                require(not relative.is_absolute() and ".." not in relative.parts
                        and relative.parts and relative.parts[0] == stage.name,
                        f"Unsafe archive path: {member.name}")
                require(member.isdir() or member.isfile(), f"Unsafe archive member: {member.name}")
                destination = root.joinpath(*relative.parts)
                if member.isdir():
                    destination.mkdir(parents=True, exist_ok=True)
                else:
                    destination.parent.mkdir(parents=True, exist_ok=True)
                    with source.extractfile(member) as content, destination.open("xb") as output:
                        shutil.copyfileobj(content, output)
                    destination.chmod(member.mode & 0o777)
        verify_package(root / stage.name, expected_version)
        os.replace(root / stage.name, stage)
    print(f"Kept verified stage: {stage}")


def replace_link(link, target):
    require(not link.exists() or link.is_symlink(), f"Refusing to replace a non-symlink: {link}")
    with tempfile.TemporaryDirectory(prefix=".personal-link-", dir=link.parent) as temporary:
        candidate = Path(temporary) / "link"
        candidate.symlink_to(target)
        os.replace(candidate, link)


def install(stage, install_dir, link_launcher=False):
    info = verify_package(stage)
    root = regular_path(install_dir)
    home = Path.home()
    data = home / ".zeron"
    require(root != data and not root.is_relative_to(data), "Never install inside ~/.zeron")
    repo = Path(__file__).resolve().parent.parent
    for target in (repo / "target", repo / "apps/zgx/target"):
        require(root != target and not root.is_relative_to(target), "Install outside the build targets so cleanup preserves it")
    destination = regular_path(root / info["version"])
    current = root / "current"
    require(not current.exists() or current.is_symlink(), f"Refusing non-symlink: {current}")
    launcher = home / ".local/bin/zeron"
    if link_launcher:
        regular_path(launcher.parent)
        require(not launcher.exists() or launcher.is_symlink(), f"Refusing non-symlink launcher: {launcher}")
    root.mkdir(parents=True, exist_ok=True)
    if destination.exists():
        verify_package(destination, info["version"])
        require(inventory(destination) == inventory(stage),
                f"Different package already installed at {destination}; keep it for rollback and choose another --install DIR")
        print(f"Reused identical installation: {destination}")
    else:
        with tempfile.TemporaryDirectory(prefix=".personal-install-", dir=root) as temporary:
            copied = Path(temporary) / "app"
            shutil.copytree(stage, copied, symlinks=True)
            verify_package(copied, info["version"])
            os.rename(copied, destination)
        print(f"Installed: {destination}")
    previous = os.readlink(current) if current.is_symlink() else "(none)"
    replace_link(current, info["version"])
    print(f"Changed {current}: {previous} -> {info['version']} (previous version kept)")
    if link_launcher:
        launcher.parent.mkdir(parents=True, exist_ok=True)
        previous = os.readlink(launcher) if launcher.is_symlink() else "(none)"
        replace_link(launcher, current / "zeron")
        print(f"Changed {launcher}: {previous} -> {current / 'zeron'}")
    verify_package(destination, info["version"])


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    commands = parser.add_subparsers(dest="command", required=True)
    check = commands.add_parser("verify")
    check.add_argument("stage", type=Path)
    check.add_argument("version")
    extract = commands.add_parser("unpack")
    extract.add_argument("archive", type=Path)
    extract.add_argument("stage", type=Path)
    extract.add_argument("version")
    publish = commands.add_parser("install")
    publish.add_argument("stage", type=Path)
    publish.add_argument("install_dir", type=Path)
    publish.add_argument("--link-launcher", action="store_true")
    args = parser.parse_args()
    try:
        if args.command == "verify":
            print(f"Verified {args.stage}: {verify_package(args.stage, args.version)}")
        elif args.command == "unpack":
            unpack(args.archive, args.stage, args.version)
        else:
            install(args.stage, args.install_dir, args.link_launcher)
    except (ValueError, OSError, KeyError, TypeError, subprocess.SubprocessError, tarfile.TarError) as error:
        parser.exit(1, f"Personal package stopped: {error}\n")


if __name__ == "__main__":
    main()
