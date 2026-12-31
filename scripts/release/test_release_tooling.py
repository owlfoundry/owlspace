#!/usr/bin/env python3
"""Release tooling regressions and opt-in real CLI release acceptance."""

from __future__ import annotations

import argparse
import json
import os
import platform
import re
import shutil
import subprocess
import sys
import tarfile
import tempfile
import tomllib
import zipfile
from contextlib import contextmanager
from functools import partial
from hashlib import sha256
from http.server import SimpleHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from threading import Thread
from uuid import UUID

REPO = Path(__file__).resolve().parents[2]
SCRIPTS = Path(__file__).resolve().parent

sys.path.insert(0, str(Path(__file__).resolve().parent))

import generate_changelog as cl
import prepare_release as pr


def _copy_workspace_manifests(destination: Path) -> None:
    shutil.copy2(REPO / "Cargo.lock", destination / "Cargo.lock")
    for rel in pr.CRATE_MANIFESTS.values():
        target = destination / rel
        target.parent.mkdir(parents=True, exist_ok=True)
        shutil.copy2(REPO / rel, target)
    for rel in ("deploy/self-host/compose.yaml", "deploy/self-host/compose.split.yaml"):
        target = destination / rel
        target.parent.mkdir(parents=True, exist_ok=True)
        shutil.copy2(REPO / rel, target)


def test_validate_release_version() -> None:
    assert pr.validate_release_version("0.1.0") == ("0.1.0", False)
    assert pr.validate_release_version("1.2.3-rc.1") == ("1.2.3-rc.1", True)
    assert pr.validate_release_version("2.0.0-rc.12") == ("2.0.0-rc.12", True)

    for invalid in (
        "v0.1.0", "0.1.0-dev", "0.1.0-rc.0", "0.1.0-rc.01", "01.0.0", "0.1", "0.1.18446744073709551616",
    ):
        try:
            pr.validate_release_version(invalid)
        except pr.PrepareError:
            pass
        else:
            raise AssertionError(f"expected PrepareError for {invalid!r}")


def test_parse_release_ref_branch_and_tag() -> None:
    branch_ref = pr.parse_release_ref("branch", "release/v0.2.0")
    assert branch_ref == pr.ReleaseRef(
        version="0.2.0",
        tag="v0.2.0",
        is_prerelease=False,
        ref_type="branch",
        release_branch="release/v0.2.0",
    )

    rc_tag_ref = pr.parse_release_ref("tag", "v0.2.0-rc.3")
    assert rc_tag_ref == pr.ReleaseRef(
        version="0.2.0-rc.3",
        tag="v0.2.0-rc.3",
        is_prerelease=True,
        ref_type="tag",
        release_branch=None,
    )

    for bad_type, bad_name in (
        ("branch", "main"),
        ("branch", "release/0.2.0"),
        ("tag", "0.2.0"),
        ("tag", "release/v0.2.0"),
    ):
        try:
            pr.parse_release_ref(bad_type, bad_name)
        except pr.PrepareError:
            pass
        else:
            raise AssertionError(f"expected PrepareError for ({bad_type!r}, {bad_name!r})")


def test_apply_release_version_and_render_compose() -> None:
    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp)
        _copy_workspace_manifests(root)
        pr.verify_version_state(root, pr.CARGO_DEV_VERSION)
        pr.apply_release_version(root, "0.1.0-rc.1")
        pr.verify_version_state(root, "0.1.0-rc.1")

        # Re-applying must fail because dev sentinels are already replaced.
        try:
            pr.apply_release_version(root, "0.1.0")
        except pr.PrepareError:
            pass
        else:
            raise AssertionError("expected PrepareError when dev sentinels are absent")

        out_dir = root / "dist-compose"
        rendered = pr.render_pinned_compose(root, "0.1.0-rc.1", out_dir)
        assert len(rendered) == 2
        for path in rendered:
            text = path.read_text(encoding="utf-8")
            assert "ghcr.io/owlfoundry/owlspace:${OWLSPACE_IMAGE_TAG:-0.1.0-rc.1}" in text
            assert "${OWLSPACE_IMAGE_TAG:-latest}" not in text


def test_select_previous_tag_channels() -> None:
    tags = ["v0.1.0", "v0.2.0-rc.1", "v0.2.0-rc.2", "v0.2.0", "v0.3.0-rc.1"]
    assert cl.select_previous_tag("0.1.0", []) is None
    assert cl.select_previous_tag("0.2.0", tags) == "v0.1.0"
    assert cl.select_previous_tag("0.2.0-rc.2", tags) == "v0.2.0-rc.1"
    assert cl.select_previous_tag("0.3.0-rc.1", tags) == "v0.2.0"
    assert cl.select_previous_tag("0.3.0-rc.2", tags) == "v0.3.0-rc.1"


def test_classify_and_render_release_notes() -> None:
    changes = [
        cl.ReleaseChange(
            commit="1111111",
            subject="feat(server)!: require explicit token scope (#21)",
            labels=("breaking-change", "chore"),
            authors=("alice",),
            reviewers=("bob",),
        ),
        cl.ReleaseChange(
            commit="2222222",
            subject="feat(cli): add workspace sync command (#22)",
            labels=("enhancement",),
            authors=("bob",),
        ),
        cl.ReleaseChange(
            commit="3333333",
            subject="perf(server): reuse connection pools (#23)",
            labels=("enhancement",),
            authors=("carol",),
        ),
        cl.ReleaseChange(
            commit="4444444",
            subject="fix(worker): preserve wake header on retries (#24)",
            labels=("bug",),
            authors=("alice",),
        ),
        cl.ReleaseChange(
            commit="5555555",
            subject="chore(repo): bump lint tools (#25)",
            labels=("chore",),
            authors=("dependabot[bot]",),
        ),
        cl.ReleaseChange(
            commit="6666666",
            subject="feat(web): hidden experiment (#26)",
            labels=("enhancement", "skip-changelog"),
            authors=("carol",),
        ),
    ]

    notes = cl.render_release_notes(
        version="0.2.0",
        changes=changes,
        previous_tag="v0.1.0",
        actor="wh1isper",
    )

    assert "Release initiated by @wh1isper." in notes
    assert "## Breaking Changes\n\n- **server**: Require explicit token scope ([#21]" in notes
    assert "(by @alice; reviewed by @bob)" in notes
    assert "## Features\n\n- **cli**: Add workspace sync command ([#22]" in notes
    assert "## Performance\n\n- **server**: Reuse connection pools ([#23]" in notes
    assert "## Bug Fixes\n\n- **worker**: Preserve wake header on retries ([#24]" in notes
    assert "Bump lint tools" not in notes
    assert "Hidden experiment" not in notes
    assert "## Contributors\n\n@alice, @bob, @carol, @wh1isper" in notes
    assert "dependabot" not in notes
    assert "**Full Changelog**: https://github.com/owlfoundry/owlspace/compare/v0.1.0...v0.2.0" in notes


def test_initial_release_notes() -> None:
    notes = cl.render_release_notes(
        version="0.1.0",
        changes=[
            cl.ReleaseChange(
                commit="abcdef123456",
                subject="feat(all): initialize walking skeleton (#11)",
                authors=("wh1isper",),
            )
        ],
        previous_tag=None,
        actor="wh1isper",
    )
    assert "Initial release of OwlSpace." in notes
    assert "- Initialize walking skeleton ([#11]" in notes
    assert "**Full Changelog**: https://github.com/owlfoundry/owlspace/commits/v0.1.0" in notes


def package_release(directory: Path, version: str, *, native: Path | None = None) -> Path:
    """Use the production packager; only the native payload runs in loopback tests."""
    placeholder = directory.parent / "unused-other-platform-binary"
    placeholder.write_bytes(b"Not executable on the test platform\n")
    archives = {}
    for target in pr.CLI_TARGETS:
        executable = native if native and target == native_target() else placeholder
        archives[target] = pr.package_cli(REPO, version, target, executable, directory)
    pr.render_pinned_compose(REPO, version, directory)
    for source, name in (
        (".env.example", "owlspace.env.example"),
        ("owlspace.example.toml", "owlspace.example.toml"),
        ("owlspace-gateway.example.toml", "owlspace-gateway.example.toml"),
    ):
        shutil.copyfile(REPO / "deploy/self-host" / source, directory / name)
    for installer in ("install.sh", "install.ps1"):
        shutil.copyfile(SCRIPTS / installer, directory / installer)
    pr.generate_manifest(version, directory)
    pr.generate_checksums(directory)
    return archives[native_target()] if native else directory


def test_final_release_assets() -> None:
    with tempfile.TemporaryDirectory() as tmp:
        directory = Path(tmp) / "assets"
        version = "0.1.2-rc.3"
        package_release(directory, version)
        for plane in ("browser", "machine", "internal", "webhook"):
            (directory / f"owlspace-openapi-{plane}-{version}.json").write_text("{}")
        for arch in ("x86_64", "aarch64"):
            (directory / f"owlspace-server-{version}-{arch}-unknown-linux-gnu.tar.gz").touch()
        pr.generate_checksums(directory)
        paths = sorted(path for path in directory.iterdir() if path.name != "SHA256SUMS")
        sums = (directory / "SHA256SUMS").read_text().splitlines()
        assert sums == [f"{sha256(path.read_bytes()).hexdigest()}  {path.name}" for path in paths]
        assert len(paths) == 20  # Eight archives, two installers, four APIs, five self-host assets, manifest.
        for source, attachment in (
            (".env.example", "owlspace.env.example"),
            ("owlspace-gateway.example.toml", "owlspace-gateway.example.toml"),
        ):
            content = (REPO / "deploy/self-host" / source).read_bytes()
            assert (directory / attachment).read_bytes() == content
            assert f"{sha256(content).hexdigest()}  {attachment}" in sums

        manifest = json.loads((directory / "release-manifest.json").read_text())
        assert set(manifest) == {"version", "breaking", "min_auto_upgrade_from", "targets"}
        assert (manifest["version"], manifest["breaking"], manifest["min_auto_upgrade_from"]) == (version, False, None)
        expected = {
            "x86_64-unknown-linux-musl", "aarch64-unknown-linux-musl",
            "x86_64-apple-darwin", "aarch64-apple-darwin",
            "x86_64-pc-windows-msvc", "aarch64-pc-windows-msvc",
        }
        assert len(manifest["targets"]) == len(expected)
        assert {asset["target"] for asset in manifest["targets"]} == expected
        for asset in manifest["targets"]:
            assert set(asset) == {"target", "archive_name", "sha256"}
            wrapper = f"owlspace-{version}-{asset['target']}"
            is_windows = asset["target"].endswith("-windows-msvc")
            archive = directory / asset["archive_name"]
            assert archive.name == wrapper + (".zip" if is_windows else ".tar.gz")
            assert asset["sha256"] == sha256(archive.read_bytes()).hexdigest()
            if is_windows:
                with zipfile.ZipFile(archive) as payload:
                    assert payload.namelist() == [f"{wrapper}/owlspace.exe", f"{wrapper}/LICENSE"]
            else:
                with tarfile.open(archive) as payload:
                    assert [member.name for member in payload if member.isfile()] == [
                        f"{wrapper}/owlspace", f"{wrapper}/LICENSE",
                    ]
        archive.unlink()
        try:
            pr.generate_manifest(version, directory)
        except pr.PrepareError as error:
            assert archive.name in str(error)
        else:
            raise AssertionError("generating a manifest with an incomplete matrix must fail")


def test_release_manifest_upgrade_gates() -> None:
    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp)
        directory = root / "assets"
        version = "0.17.0"
        package_release(directory, version)
        manifest = directory / "release-manifest.json"
        args = ["--generate-manifest", version, str(directory)]
        policy = root / "policy.json"
        policy.write_text(json.dumps({"0.18.0": {"breaking": True}}))
        assert pr.main([*args, "--upgrade-policy", str(policy)]) == 0
        default = json.loads(manifest.read_text())
        assert (default["breaking"], default["min_auto_upgrade_from"]) == (False, None)

        floor = "0.16.1-dev.0+build.01"
        assert pr.main([*args, "--breaking", "--min-auto-upgrade-from", floor]) == 0
        gated = json.loads(manifest.read_text())
        assert (gated["breaking"], gated["min_auto_upgrade_from"]) == (True, floor)
        assert gated["targets"] == default["targets"]

        policy.write_text(json.dumps({version: {"min_auto_upgrade_from": "0.16.1"}}))
        assert pr.main([*args, "--upgrade-policy", str(policy)]) == 0
        configured = json.loads(manifest.read_text())
        assert (configured["breaking"], configured["min_auto_upgrade_from"]) == (False, "0.16.1")

        for invalid in ("", "v0.16.0", "01.0.0", "0.16", "0.16.0-dev.01", "0.16.0+build.", "0.16.18446744073709551616"):
            assert pr.main([*args, "--min-auto-upgrade-from", invalid]) == 1
        policy.write_text(json.dumps({version: {"breaking": "true"}}))
        assert pr.main([*args, "--upgrade-policy", str(policy)]) == 1
        assert json.loads(manifest.read_text()) == configured


def test_check_dev_validates_all_upgrade_policy_entries() -> None:
    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp)
        _copy_workspace_manifests(root)
        policy = root / "scripts/release/upgrade-policy.json"
        policy.parent.mkdir(parents=True)
        args = ["--root", str(root), "--check-dev"]
        for key, invalid in (
            ("v0.18.0", {"breaking": True}),
            ("0.18.0", []),
            ("0.18.0", {"broken": True}),
            ("0.18.0", {"breaking": "true"}),
            ("0.18.0", {"min_auto_upgrade_from": False}),
            ("0.18.0", {"min_auto_upgrade_from": "0.16.0-dev.01"}),
        ):
            policy.write_text(json.dumps({"0.17.0": {"breaking": True}, key: invalid}))
            assert pr.main(args) == 1, (key, invalid)
        policy.write_text('{}')
        assert pr.main(args) == 0


def test_repository_upgrade_policy_blocks_unattended_v017() -> None:
    assert pr.main(["--root", str(REPO), "--check-dev"]) == 0
    with tempfile.TemporaryDirectory() as tmp:
        directory = Path(tmp) / "assets"
        package_release(directory, "0.17.0")
        assert pr.main([
            "--generate-manifest", "0.17.0", str(directory),
            "--upgrade-policy", str(SCRIPTS / "upgrade-policy.json"),
        ]) == 0
        manifest = json.loads((directory / "release-manifest.json").read_text())
        assert manifest["breaking"] is True
        assert manifest["min_auto_upgrade_from"] is None


def test_binstall_metadata_matches_packaged_cli() -> None:
    manifest = tomllib.loads((REPO / "crates/owlspace-cli/Cargo.toml").read_text(encoding="utf-8"))
    metadata = manifest["package"]["metadata"]["binstall"]
    workspace = tomllib.loads((REPO / "Cargo.toml").read_text(encoding="utf-8"))["workspace"]["package"]
    package = manifest["package"]
    repo = workspace["repository"] if package["repository"] == {"workspace": True} else package["repository"]
    version = "0.1.0-rc.1"
    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp)
        payload = b"binstall fixture\n"
        fixture = root / "fixture"
        fixture.write_bytes(payload)
        for index, target in enumerate(pr.CLI_TARGETS):
            options = {**metadata, **metadata.get("overrides", {}).get(target, {})}
            is_windows = target.endswith("-windows-msvc")
            assert options["pkg-fmt"] == ("zip" if is_windows else "tgz"), target
            values = {
                "repo": repo, "version": version, "target": target, "bin": manifest["bin"][0]["name"],
                "binary-ext": ".exe" if is_windows else "",
            }
            url, member = (
                re.sub(r"\{\s*([\w-]+)\s*\}", lambda match: values[match[1]], options[key])
                for key in ("pkg-url", "bin-dir")
            )
            assets = root / target
            if index == 0:
                subprocess.run([
                    sys.executable, str(SCRIPTS / "prepare_release.py"), "--root", str(REPO),
                    "--package-cli", version, target, str(fixture), str(assets),
                ], check=True, timeout=10)
            else:
                pr.package_cli(REPO, version, target, fixture, assets)
            archive, = assets.iterdir()
            assert url == f"{GITHUB_URL}/download/v{version}/{archive.name}", target
            if is_windows:
                with zipfile.ZipFile(archive) as zipped:
                    assert zipped.read(member) == payload
            else:
                with tarfile.open(archive, "r:gz") as tarball:
                    binary = tarball.extractfile(member)
                    assert binary is not None and binary.read() == payload


def native_target() -> str:
    arch = {"arm64": "aarch64", "aarch64": "aarch64", "amd64": "x86_64", "x86_64": "x86_64"}[
        platform.machine().lower()
    ]
    vendor_os = {"Darwin": "apple-darwin", "Linux": "unknown-linux-musl", "Windows": "pc-windows-msvc"}
    return f"{arch}-{vendor_os[platform.system()]}"


def publish_mirror(root: Path, assets: Path, version: str) -> Path:
    """Publish the versioned directory before updating the latest metadata."""
    tagged = shutil.copytree(assets, root / f"v{version}")
    latest = root / "latest"
    latest.mkdir(exist_ok=True)
    for name in ("release-manifest.json", "SHA256SUMS"):
        if (tagged / name).exists():
            shutil.copy2(tagged / name, latest / name)
    return tagged


@contextmanager
def release_mirror(directory: Path):
    requests = []

    class Handler(SimpleHTTPRequestHandler):
        def log_message(self, _format, *_args):
            pass

        def do_GET(self):
            requests.append((self.path, self.headers.get("Authorization"), self.headers.get("Cookie")))
            super().do_GET()

    with ThreadingHTTPServer(("127.0.0.1", 0), partial(Handler, directory=directory)) as server:
        thread = Thread(target=server.serve_forever)
        thread.start()
        try:
            yield f"http://127.0.0.1:{server.server_port}", requests
        finally:
            server.shutdown()
            thread.join()


def install_command() -> list[str]:
    if os.name == "nt":
        shell = shutil.which("pwsh") or shutil.which("powershell")
        assert shell, "PowerShell not available"
        return [shell, "-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-File", str(SCRIPTS / "install.ps1")]
    return ["sh", str(SCRIPTS / "install.sh")]


def isolated_install(root: Path) -> tuple[dict[str, str], Path]:
    home = root / "home with spaces"
    home.mkdir()
    env = dict(os.environ, HOME=str(home), LOCALAPPDATA=str(home), OWLSPACE_HOME=str(root / "state"), SHELL="/bin/sh")
    env.pop("OWLSPACE_INSTALL_SOURCE", None)
    executable = home / ("Programs/OwlSpace/owlspace.exe" if os.name == "nt" else ".local/bin/owlspace")
    return env, executable


def run_command(args, env, *, success=True):
    output = subprocess.run(args, capture_output=True, text=True, timeout=40, env=env)
    assert (output.returncode == 0) == success, (args, output.returncode, output.stdout, output.stderr)
    return output


def verify_native_install(root: Path, archive: Path, version: str, *, real_cli: bool = True) -> None:
    env, executable = isolated_install(root)
    mirror = root / "mirror"
    assets = root / "native-assets"
    assets.mkdir()
    shutil.copyfile(archive, assets / archive.name)
    pr.generate_checksums(assets)
    asset = publish_mirror(mirror, assets, version) / archive.name
    with release_mirror(mirror) as (url, requests):
        version_flag = "-Version" if os.name == "nt" else "--version"
        if os.name == "nt":
            command = [*install_command(), version_flag, f"v{version}", "-Source", "cdn", "-NoDaemon", "-BaseUrl", url, "-NoModifyPath"]
        else:
            command = [*install_command(), version_flag, f"v{version}", "--source", "cdn", "--no-daemon", "--base-url", url]
        result = run_command(command, env)
        assert str(executable) in result.stdout and "registration skipped" in result.stdout
        assert run_command([executable, "--version"], env).stdout.strip() == f"owlspace {version}"
        if real_cli:
            configure = [executable, "upgrade", "--configure", "--json"]
            policy = json.loads(run_command(configure, env).stdout)["data"]
            assert policy["mode"] == "off" and policy["resolved_source"] == f"{url}/"
            run_command([*configure, "--mode", "notify"], env)
        original = executable.read_bytes()
        expected = pr.sha256_file(executable)
        inode = executable.stat().st_ino
        attempts = 4
        if os.name != "nt":
            executable.chmod(0o644)
            assert not os.access(executable, os.X_OK)
            denied_path = root / "denied-chmod"
            denied_path.mkdir()
            chmod_stub = denied_path / "chmod"
            chmod_stub.write_text("#!/bin/sh\nexit 1\n")
            chmod_stub.chmod(0o755)
            denied_env = dict(env, PATH=f"{denied_path}{os.pathsep}{env['PATH']}")
            denied = run_command(command, denied_env, success=False)
            assert "is not executable" in denied.stderr and "Restore its execute permissions" in denied.stderr
            assert "Verified existing" not in denied.stdout and "source was not recorded" not in denied.stderr
            assert executable.stat().st_ino == inode and not os.access(executable, os.X_OK)
            attempts += 1
        latest_command = [arg for arg in command if arg not in (version_flag, f"v{version}")]
        auto_flag = "-AutoUpgrade" if os.name == "nt" else "--auto-upgrade"
        repaired = run_command([*latest_command, auto_flag], env)
        if real_cli:
            assert json.loads(run_command(configure, env).stdout)["data"]["mode"] == "notify"
        assert "Verified existing" in repaired.stdout and "registration skipped" in repaired.stdout
        assert executable.stat().st_ino == inode
        assert run_command([executable, "--version"], env).stdout.strip() == f"owlspace {version}"
        with executable.open("ab") as file:
            file.write(b"different installed bytes")
        modified = pr.sha256_file(executable)
        output = run_command(command, env, success=False)
        assert "owlspace upgrade" in output.stderr and f"--base-url '{url}'" in output.stderr
        assert "drain and uninstall" in output.stderr
        assert executable.stat().st_ino == inode and pr.sha256_file(executable) == modified
        with asset.open("ab") as file:
            file.write(b"corruption after checksums were generated")
        output = run_command(command, env, success=False)
        assert "SHA-256 mismatch" in output.stderr
        assert executable.stat().st_ino == inode and pr.sha256_file(executable) == modified
        assert not list(executable.parent.glob(".owlspace-install*"))
        expected_paths = [path for _ in range(attempts) for path in (
            f"/v{version}/SHA256SUMS", f"/v{version}/{archive.name}",
        )]
        expected_paths[(attempts - 3) * 2] = "/latest/SHA256SUMS"
        assert requests == [(path, None, None) for path in expected_paths]
    assert expected != modified
    # A custom mirror changes the policy but never claims official provenance.
    assert not (Path(env["OWLSPACE_HOME"]) / "upgrade.json").exists()
    executable.write_bytes(original)


def test_shell_install_and_supervisor_failure() -> None:
    if os.name == "nt":
        return  # The native release job exercises install.ps1 with a real executable.
    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp).resolve()
        cli = root / "fixture"
        cli.write_text('''#!/bin/sh
case "$*" in
    --version) echo 'owlspace 0.1.0' ;;
    'upgrade --help') echo --configure ;;
    'upgrade --apply-install-defaults'*)
        [ -z "${FIXTURE_INSTALL_ARGS:-}" ] || printf '%s\\n' "$*" > "$FIXTURE_INSTALL_ARGS" ;;
    daemon) exec sleep 30 ;;
    'daemon install') echo 'install attempted' >> "$FIXTURE_DAEMON_LOG"; exit 1 ;;
    *) exit 2 ;;
esac
''')
        cli.chmod(0o755)
        assets = root / "assets"
        archive = pr.package_cli(REPO, "0.1.0", native_target(), cli, assets)
        verify_native_install(root, archive, "0.1.0", real_cli=False)

        managed = root / "Cellar/owlspace/bin"
        managed.mkdir(parents=True)
        shutil.copy2(cli, managed / "owlspace")
        daemon_log = root / "daemon-log"
        env = dict(
            os.environ, HOME=str(root / "home with spaces"),
            PATH=f"{managed}{os.pathsep}{os.environ['PATH']}", FIXTURE_DAEMON_LOG=str(daemon_log),
            FIXTURE_INSTALL_ARGS=str(root / "policy-args"),
        )
        pr.generate_checksums(assets)
        mirror = root / "supervisor-mirror"
        tagged = publish_mirror(mirror, assets, "0.1.0")
        with release_mirror(mirror) as (url, requests):
            command = [*install_command(), "--base-url", url, "--no-modify-path"]
            output = run_command(command, env, success=False)
            assert "Package-managed" in output.stderr and not requests
            output = run_command([*command, "--force", "--auto-upgrade"], env)
            assert (root / "policy-args").read_text().strip() == f"upgrade --apply-install-defaults --base-url {url} --auto-upgrade"
            assert "shadowing" in output.stderr and str(managed / "owlspace") in output.stderr
            assert "binary is ready" in output.stderr and "did not start" in output.stderr
            assert "Retry:" in output.stderr and "Foreground:" in output.stderr
            assert (managed / "owlspace").read_bytes() == cli.read_bytes()
            original = root / "home with spaces/.local/bin/owlspace"
            inode = original.stat().st_ino
            old_bytes = original.read_bytes()
            assert daemon_log.read_text().splitlines() == ["install attempted"]
            changed = root / "changed-fixture"
            changed.write_bytes(old_bytes + b"\n# Same version, different verified bytes.\n")
            # A changed archive under the same version is deliberate for this conflict test.
            pr.package_cli(REPO, "0.1.0", native_target(), changed, tagged)
            pr.generate_checksums(tagged)
            shutil.copy2(tagged / "SHA256SUMS", mirror / "latest/SHA256SUMS")
            running = subprocess.Popen([original, "daemon"], env=env)
            try:
                output = run_command([*command, "--force"], env, success=False)
                assert "owlspace upgrade" in output.stderr
                assert running.poll() is None
                assert original.stat().st_ino == inode and original.read_bytes() == old_bytes
                assert daemon_log.read_text().splitlines() == ["install attempted"]
            finally:
                running.terminate()
                running.wait(timeout=10)
            original.unlink()
            original.symlink_to(managed / "owlspace")
            output = run_command([*command, "--force"], env, success=False)
            assert "owlspace upgrade" in output.stderr and original.is_symlink()
            assert (managed / "owlspace").read_bytes() == cli.read_bytes()
            original.unlink()
            output = run_command([*command, "--force", "--version", "1.2.3"], env, success=False)
            assert "Release unavailable" in output.stderr


def test_shell_updates_known_profiles_idempotently() -> None:
    if os.name == "nt":
        return
    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp).resolve()
        cli = root / "fixture"
        cli.write_text("#!/bin/sh\ncase \"$*\" in\n  --version) echo 'owlspace 0.1.0';;\n  'upgrade --apply-install-defaults'*) exit 0;;\n  *) exit 1;;\nesac\n", encoding="utf-8")
        cli.chmod(0o755)
        assets = root / "assets"
        pr.package_cli(REPO, "0.1.0", native_target(), cli, assets)
        pr.generate_checksums(assets)
        mirror = root / "mirror"
        publish_mirror(mirror, assets, "0.1.0")
        marker = b"# Added by OwlSpace installer"
        with release_mirror(mirror) as (url, _requests):
            command = [*install_command(), "--no-daemon", "--base-url", url]
            for shell, profiles in (
                ("bash", (".bashrc", ".bash_profile")), ("zsh", ("zsh/.zshenv",)),
                ("zsh", ("zsh/.zshrc",)), ("fish", ("config/fish/config.fish",)), ("sh", (".profile",)),
            ):
                case_root = root / Path(profiles[0]).name
                case_root.mkdir()
                env, executable = isolated_install(case_root)
                home = Path(env["HOME"])
                env.update(PATH=os.defpath, SHELL=f"/bin/{shell}", ZDOTDIR=str(home / "zsh"), XDG_CONFIG_HOME=str(home / "config"))
                (home / "zsh").mkdir()  # Existing non-default zsh configuration directory.
                if shell == "bash" or profiles[0].endswith(".zshrc"):
                    (home / profiles[-1]).write_bytes(b"# Existing profile without a final newline")
                before = {p.relative_to(home): p.read_bytes() for p in home.rglob("*") if p.is_file()}
                run_command([*command, "--no-modify-path"], env)
                assert before == {p.relative_to(home): p.read_bytes() for p in home.rglob("*") if p.is_file() and p != executable}
                result = run_command(command, env)
                hint = "fish_add_path" if shell == "fish" else "export PATH="
                assert hint in result.stdout and "PATH resolves owlspace to nothing" in result.stderr
                for relative in profiles:
                    data = (home / relative).read_bytes()
                    assert data.startswith(before.get(Path(relative), b"")) and data.count(marker) == 1
                run_command(command, env)
                for relative in profiles:
                    assert (home / relative).read_bytes().count(marker) == 1
                if shell != "fish":
                    profile = home / profiles[0]
                    output = run_command([
                        "sh", "-c", '. "$1"; . "$1"; printf "%s\\n" "$PATH"', "sh", profile,
                    ], env)
                    assert output.stdout.strip() == f"{env['PATH']}{os.pathsep}{executable.parent}"

            case_root = root / "existing"
            case_root.mkdir()
            env, executable = isolated_install(case_root)
            profile = Path(env["HOME"]) / ".profile"
            env["PATH"] = f"{os.defpath}{os.pathsep}{executable.parent}"
            result = run_command(command, env)
            assert not profile.exists() and f"PATH resolves owlspace to {executable}" in result.stdout
            env["PATH"] = env["PATH"].rsplit(os.pathsep, 1)[0]
            for existing in (
                b'export PATH="$PATH:$HOME/.local/bin"\n',
                b'export PATH="${HOME}/.local/bin:${PATH}"  # Existing export\n',
            ):
                profile.write_bytes(existing)
                run_command(command, env)
                assert profile.read_bytes() == existing
            for ignored in (
                b'# export PATH="$HOME/.local/bin:$PATH"\n'
                b'alias foo="$HOME/.local/bin/foo"\n'
                b'PATH="$PATH"; alias bar="$HOME/.local/bin"\n'
                b'export PATH="$PATH:$HOME/.local/bin-tools" # ~/.local/bin\n',
                b'export PATH="$PATH:~/.local/bin"\n',
                b'PATH="$HOME/.local/bin:$PATH" true\n',
            ):
                profile.write_bytes(ignored)
                run_command(command, env)
                patched = profile.read_bytes()
                assert patched.startswith(ignored) and patched.count(marker) == 1
                run_command(command, env)
                assert profile.read_bytes() == patched
                output = run_command([
                    "sh", "-c", '. "$1"; . "$1"; printf "%s\\n" "$PATH"', "sh", profile,
                ], env)
                assert output.stdout.strip().split(os.pathsep).count(str(executable.parent)) == 1
            profile.unlink()
            destination = root / "symlink-target"
            destination.write_bytes(b"# User-owned file\n")
            profile.symlink_to(destination)
            result = run_command(command, env)
            assert "Skipped non-regular shell profile" in result.stderr and profile.is_symlink()
            assert destination.read_bytes() == b"# User-owned file\n"

            external = root / "outside-config"
            external.mkdir()
            (external / "config.fish").write_bytes(b"# External fish config\n")
            (external / ".zshrc").write_bytes(b"# External zsh config\n")
            before = {path.name: path.read_bytes() for path in external.iterdir()}
            for shell, relative, variables in (
                ("fish", ".config/fish", {}),
                ("fish", ".config", {}),
                ("fish", "custom-config", {"XDG_CONFIG_HOME": "custom-config"}),
                ("zsh", "dotfiles", {"ZDOTDIR": "dotfiles"}),
            ):
                case_root = root / Path(relative).name
                case_root.mkdir()
                env, _executable = isolated_install(case_root)
                env.pop("XDG_CONFIG_HOME", None)
                home = Path(env["HOME"])
                env.update({key: str(home / value) for key, value in variables.items()})
                env["SHELL"] = f"/bin/{shell}"
                link = home / relative
                link.parent.mkdir(parents=True, exist_ok=True)
                link.symlink_to(external, target_is_directory=True)
                result = run_command(command, env)
                assert "Skipped unsafe shell profile directory" in result.stderr
                assert "Configure PATH manually" in result.stderr and link.is_symlink()
                assert {path.name: path.read_bytes() for path in external.iterdir()} == before

            case_root = root / "contains:path-separator"
            case_root.mkdir()
            env, executable = isolated_install(case_root)
            result = run_command(command, env)
            assert "PATH separator ':'" in result.stderr and f"Run: '{executable}'" in result.stderr
            assert "export PATH" not in result.stdout + result.stderr and "Add " not in result.stderr
            assert not (Path(env["HOME"]) / ".profile").exists()
            assert run_command([executable, "--version"], env).stdout.strip() == "owlspace 0.1.0"


def curl_fixture(root: Path, env: dict[str, str], responses: dict) -> tuple[dict[str, str], Path]:
    """Feed exact URL responses to install.sh without contacting official hosts."""
    bin_dir = root / "fixture-bin"
    bin_dir.mkdir(exist_ok=True)
    curl = bin_dir / "curl"
    curl.write_text(f"#!{sys.executable}\n" + '''import json, os, shutil, sys
from pathlib import Path
args = sys.argv[1:]
assert not any(arg in args for arg in ('-L', '--location', '--location-trusted')), args
url = args[-1]
with open(os.environ['FIXTURE_CURL_REQUESTS'], 'a', encoding='utf-8') as log:
    print(url, file=log)
status, location, body = json.loads(os.environ['FIXTURE_CURL_RESPONSES'])[url]
assert args[args.index('--write-out') + 1] == '%{http_code} %{redirect_url}'
output = Path(args[args.index('--output') + 1])
if body:
    shutil.copyfile(body, output)
print(f'{status} {location}', end='')
raise SystemExit(22 if status >= 400 else 0)
''', encoding="utf-8")
    curl.chmod(0o755)
    requests = root / "fixture-curl-requests"
    requests.write_text("")
    return dict(
        env, PATH=f"{bin_dir}{os.pathsep}{env['PATH']}",
        FIXTURE_CURL_RESPONSES=json.dumps(responses), FIXTURE_CURL_REQUESTS=str(requests),
    ), requests


CDN_URL = "https://dl.owlspace.app/cli"
GITHUB_URL = "https://github.com/owlfoundry/owlspace/releases"


def github_fixture(archive: Path, version: str) -> dict:
    responses = {}
    for name in ("SHA256SUMS", archive.name):
        tagged = f"{GITHUB_URL}/download/v{version}/{name}"
        objects = f"https://objects.githubusercontent.com/assets/{name}"
        asset = f"https://release-assets.githubusercontent.com/assets/{name}"
        if name == "SHA256SUMS":
            responses[f"{GITHUB_URL}/latest/download/{name}"] = (302, tagged, "")
        responses.update({
            tagged: (302, objects, ""),
            objects: (307, asset, ""), asset: (200, "", str(archive.parent / name)),
        })
    return responses


def test_shell_checks_each_redirect_and_rejects_foreign_hosts() -> None:
    if os.name == "nt":
        return
    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp).resolve()
        env, executable = isolated_install(root)
        cli = root / "fixture"
        cli.write_text('''#!/bin/sh
if [ "$1" = --version ]; then echo 'owlspace 0.1.0'; else printf '%s\\n' "$*" > "$FIXTURE_RECORD_CALL"; fi
''')
        cli.chmod(0o755)
        archive = pr.package_cli(REPO, "0.1.0", native_target(), cli, root / "assets")
        pr.generate_checksums(archive.parent)
        env["FIXTURE_RECORD_CALL"] = str(root / "record-call")
        command = [*install_command(), "--no-daemon", "--no-modify-path"]
        routes = github_fixture(archive, "0.1.0")
        latest = f"{GITHUB_URL}/latest/download/SHA256SUMS"
        first_asset = f"https://objects.githubusercontent.com/assets/SHA256SUMS"
        for untrusted in (
            "https://evil.invalid/file", "https://release-assets.githubusercontent.com.evil.invalid/file",
            "https://objects.githubusercontent.com@evil.invalid/file", "http://github.com/owlfoundry/owlspace/releases/download/v0.1.0/SHA256SUMS",
            "https://github.com/other/repo/releases/download/v0.1.0/SHA256SUMS",
        ):
            modified = {**routes, first_asset: (302, untrusted, "")}
            mocked, requests = curl_fixture(root, env, modified)
            result = run_command([*command, "--source", "github"], mocked, success=False)
            assert "Untrusted GitHub Releases redirect" in result.stderr
            assert requests.read_text().splitlines() == list(routes)[:3]
            assert not executable.exists()

        mocked, requests = curl_fixture(root, env, {**routes, first_asset: (302, first_asset, "")})
        result = run_command([*command, "--source", "github"], mocked, success=False)
        assert "Too many GitHub Releases redirects" in result.stderr
        assert requests.read_text().splitlines() == [*list(routes)[:2], *([first_asset] * 4)]

        for options, base in ((["--source", "cdn"], CDN_URL), (["--base-url", "https://mirror.invalid"], "https://mirror.invalid")):
            candidate = f"{base}/latest/SHA256SUMS"
            mocked, requests = curl_fixture(root, env, {candidate: (302, latest, "")})
            result = run_command([*command, *options], mocked, success=False)
            assert "Unexpected redirect" in result.stderr
            assert requests.read_text().splitlines() == [candidate]
        assert not executable.exists()

        cdn = f"{CDN_URL}/latest/SHA256SUMS"
        mocked, requests = curl_fixture(root, env, {cdn: (503, "", ""), **routes})
        result = run_command([*command, "--source", "cdn"], mocked, success=False)
        assert "Release unavailable" in result.stderr and requests.read_text().splitlines() == [cdn]
        assert not executable.exists()

        for args, install_env, expected in (
            ([], env, list(routes)),
            (["--version", "0.1.0"], env, list(routes)[1:]),
            (["--source", "auto"], dict(env, OWLSPACE_INSTALL_SOURCE="cdn"), list(routes)),
        ):
            mocked, requests = curl_fixture(root, install_env, routes)
            run_command([*command, *args], mocked)
            assert requests.read_text().splitlines() == expected
            assert (root / "record-call").read_text().strip() == "upgrade --apply-install-defaults --source github"


def verify_cdn_first_install(root: Path, archive: Path) -> None:
    root.mkdir()
    env, executable = isolated_install(root)
    tagged = f"{CDN_URL}/v0.1.0"
    latest_sums = f"{CDN_URL}/latest/SHA256SUMS"
    routes = {
        latest_sums: (200, "", str(archive.parent / "SHA256SUMS")),
        f"{tagged}/SHA256SUMS": (200, "", str(archive.parent / "SHA256SUMS")),
        f"{tagged}/{archive.name}": (200, "", str(archive)),
    }
    mocked, requests = curl_fixture(root, dict(env, OWLSPACE_INSTALL_SOURCE="cdn"), routes)
    command = [*install_command(), "--no-daemon", "--no-modify-path"]
    run_command(command, mocked)
    state = Path(env["OWLSPACE_HOME"])
    assert not list((state / "profiles").iterdir())
    journal = state / "upgrade.json"
    assert json.loads(journal.read_text())["installed_source"] == "cdn"
    inode = executable.stat().st_ino
    journal.unlink()  # An identical rerun can repair missing provenance without overwriting the executable.
    run_command([*command, "--source", "cdn", "--version", "0.1.0"], mocked)
    assert executable.stat().st_ino == inode
    assert json.loads(journal.read_text())["installed_source"] == "cdn"
    assert requests.read_text().splitlines() == [latest_sums, f"{tagged}/{archive.name}",
                                                f"{tagged}/SHA256SUMS", f"{tagged}/{archive.name}"]


def seed_upgrade_state(state: Path) -> dict[Path, bytes]:
    """Seed a profile and a current-schema unclaimed receipt without remote enrollment."""
    profile = state / "profiles/release-acceptance"
    for directory in (state, profile.parent, profile, profile / "credentials"):
        directory.mkdir(mode=0o700)
    org, machine, installation, workspace, delivery, agent = [UUID(int=index) for index in range(1, 7)]
    credential_key = sha256(
        b"owlspace-credential-v1\0https://example.invalid/\0" + org.bytes + machine.bytes + installation.bytes + b"\0"
    ).hexdigest()
    ledger = {"schema_version": 3, "workspaces": {str(workspace): {str(delivery): {"invocation": None, "attempts": {"1": {
        "agent_id": str(agent), "claim_by": "2030-01-01T00:00:00Z", "settled": False, "settled_at": None,
    }}}}}}
    documents = {
        state / "config.toml": 'schema_version = 1\nactive_profile = "release-acceptance"\n[upgrade]\nmode = "off"\n',
        profile / "profile.toml": f'''schema_version = 1
origin = "https://example.invalid/"
organization_id = "{org}"
machine_id = "{machine}"
installation_id = "{installation}"
kind = "local_daemon"
name = "Release acceptance"
credential_backend = "file"
''',
        profile / "credentials" / f"{credential_key}.json": json.dumps({
            "schema_version": 1, "secret": "owls_machine_release_acceptance_fixture",
        }),
        profile / "ledger.json": json.dumps(ledger),
    }
    for path, document in documents.items():
        path.write_text(document, encoding="utf-8")
        path.chmod(0o600)
    return {path: path.read_bytes() for path in documents}


def verify_real_upgrade(old: Path, new: Path) -> None:
    assert os.name != "nt", "The v1 state fixture uses Unix permission modes"
    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp).resolve()
        env, executable = isolated_install(root)
        initial = package_release(root / "initial", "0.1.0", native=old)
        next_asset = package_release(root / "next", "0.1.1", native=new)
        mirror = root / "mirror"
        first = publish_mirror(mirror, initial.parent, "0.1.0") / initial.name
        verify_cdn_first_install(root / "official-cdn", first)
        preserved = seed_upgrade_state(Path(env["OWLSPACE_HOME"]))
        with release_mirror(mirror) as (url, requests):
            command = [*install_command(), "--no-daemon", "--base-url", url]
            run_command(command, env)
            assert run_command([executable, "--version"], env).stdout.strip() == "owlspace 0.1.0"
            state = Path(env["OWLSPACE_HOME"])
            assert not (state / "upgrade.json").exists()
            config = state / "config.toml"
            saved = tomllib.loads(config.read_text(encoding="utf-8"))
            assert saved["active_profile"] == "release-acceptance"
            assert saved["upgrade"] == {"mode": "off", "base_url": url}
            preserved[config] = config.read_bytes()
            before = executable.stat().st_ino
            assert pr.sha256_file(executable) == pr.sha256_file(old)
            with first.open("ab") as file:
                file.write(b"corrupted first install archive")
            assert "SHA-256 mismatch" in run_command(command, env, success=False).stderr
            assert pr.sha256_file(executable) == pr.sha256_file(old)
            assert executable.stat().st_ino == before
            assert requests == [(path, None, None) for path in ("/latest/SHA256SUMS", f"/v0.1.0/{first.name}") * 2]
        second = publish_mirror(mirror, next_asset.parent, "0.1.1") / next_asset.name
        with release_mirror(mirror) as (url, requests):
            reinstall = [*install_command(), "--no-daemon", "--base-url", url]
            assert "owlspace upgrade" in run_command(reinstall, env, success=False).stderr
            assert executable.stat().st_ino == before and pr.sha256_file(executable) == pr.sha256_file(old)
            command = [executable, "upgrade", "--yes", "--json", "--base-url", url]
            checksums = second.parent / "SHA256SUMS"
            original = checksums.read_text(encoding="utf-8")
            checksums.write_text(original.replace(pr.sha256_file(second), "0" * 64), encoding="utf-8")
            output = run_command(command, env, success=False)
            assert "SHA-256 do not match" in output.stdout + output.stderr
            assert executable.stat().st_ino == before
            assert pr.sha256_file(executable) == pr.sha256_file(old)
            checksums.write_text(original, encoding="utf-8")
            data = json.loads(run_command(command, env).stdout)["data"]
            assert data == {"state": "upgraded", "version": "0.1.1", "service_restarted": False}
            upgrade_paths = ("/latest/release-manifest.json", "/v0.1.1/SHA256SUMS")
            archive_path = f"/v0.1.1/{second.name}"
            assert requests == [(path, None, None) for path in (
                "/latest/SHA256SUMS", archive_path, *upgrade_paths, *upgrade_paths, archive_path,
            )]
        assert run_command([executable, "--version"], env).stdout.strip() == "owlspace 0.1.1"
        assert pr.sha256_file(executable) == pr.sha256_file(new)
        assert executable.stat().st_ino != before
        assert not list(executable.parent.glob(".owlspace-upgrade-*"))
        for path, original in preserved.items():
            assert path.read_bytes() == original, path
    print("real CLI: CDN provenance, mirror 0.1.0 install, checksum and direct replacement rejection, verified 0.1.1 upgrade with state intact")


def test_powershell_installer_uses_named_arguments_only() -> None:
    installer = (SCRIPTS / "install.ps1").read_text(encoding="utf-8")
    assert "[CmdletBinding(PositionalBinding = $false)]\nparam(" in installer
    assert "$args" not in installer


def verify_windows_path() -> None:
    command = install_command()
    command[-1] = str(SCRIPTS / "test_install_path.ps1")
    result = run_command(command, os.environ)
    assert "Windows PATH verified" in result.stdout


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    group = parser.add_mutually_exclusive_group()
    group.add_argument("--installer-smoke", nargs=2, metavar=("VERSION", "ARCHIVE"))
    group.add_argument("--upgrade-e2e", nargs=2, type=Path, metavar=("OLD_BINARY", "NEW_BINARY"))
    args = parser.parse_args()
    if args.installer_smoke:
        version, archive = args.installer_smoke
        with tempfile.TemporaryDirectory() as tmp:
            verify_native_install(Path(tmp).resolve(), Path(archive), version)
        if os.name == "nt":
            verify_windows_path()
        print(f"native installer verified for {version}")
        return 0
    if args.upgrade_e2e:
        verify_real_upgrade(*args.upgrade_e2e)
        return 0
    tests = (
        test_binstall_metadata_matches_packaged_cli,
        test_validate_release_version,
        test_parse_release_ref_branch_and_tag,
        test_apply_release_version_and_render_compose,
        test_select_previous_tag_channels,
        test_classify_and_render_release_notes,
        test_initial_release_notes,
        test_final_release_assets,
        test_release_manifest_upgrade_gates,
        test_check_dev_validates_all_upgrade_policy_entries,
        test_repository_upgrade_policy_blocks_unattended_v017,
        test_powershell_installer_uses_named_arguments_only,
        test_shell_install_and_supervisor_failure,
        test_shell_updates_known_profiles_idempotently,
        test_shell_checks_each_redirect_and_rejects_foreign_hosts,
    )
    for test in tests:
        test()
    print(f"passed {len(tests)} release tooling tests")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
