#!/usr/bin/env python3
"""Release tooling regressions and opt-in real CLI release acceptance."""

from __future__ import annotations

import argparse
import json
import os
import platform
import shutil
import subprocess
import sys
import tarfile
import tempfile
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


def native_target() -> str:
    arch = {"arm64": "aarch64", "aarch64": "aarch64", "amd64": "x86_64", "x86_64": "x86_64"}[
        platform.machine().lower()
    ]
    vendor_os = {"Darwin": "apple-darwin", "Linux": "unknown-linux-musl", "Windows": "pc-windows-msvc"}
    return f"{arch}-{vendor_os[platform.system()]}"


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
    env = dict(os.environ, HOME=str(home), LOCALAPPDATA=str(home), OWLSPACE_HOME=str(root / "state"))
    executable = home / ("Programs/OwlSpace/owlspace.exe" if os.name == "nt" else ".local/bin/owlspace")
    return env, executable


def run_command(args, env, *, success=True):
    output = subprocess.run(args, capture_output=True, text=True, timeout=40, env=env)
    assert (output.returncode == 0) == success, (args, output.returncode, output.stdout, output.stderr)
    return output


def verify_native_install(root: Path, archive: Path, version: str) -> None:
    env, executable = isolated_install(root)
    mirror = root / "mirror"
    mirror.mkdir()
    asset = mirror / archive.name
    shutil.copyfile(archive, asset)
    pr.generate_checksums(mirror)
    with release_mirror(mirror) as (url, requests):
        command = [*install_command(), "--version", f"v{version}", "--source", "cdn", "--no-daemon", "--base-url", url]
        result = run_command(command, env)
        assert str(executable) in result.stdout and "registration skipped" in result.stdout
        assert run_command([executable, "--version"], env).stdout.strip() == f"owlspace {version}"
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
        repaired = run_command(command, env)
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
        assert requests == [(f"/{name}", None, None) for name in ("SHA256SUMS", archive.name) * attempts]
    assert expected != modified
    assert not Path(env["OWLSPACE_HOME"]).exists()  # Custom mirrors never initialize installation provenance.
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
    daemon) exec sleep 30 ;;
    'daemon install') echo 'install attempted' >> "$FIXTURE_DAEMON_LOG"; exit 1 ;;
    *) exit 2 ;;
esac
''')
        cli.chmod(0o755)
        assets = root / "assets"
        archive = pr.package_cli(REPO, "0.1.0", native_target(), cli, assets)
        verify_native_install(root, archive, "0.1.0")

        managed = root / "Cellar/owlspace/bin"
        managed.mkdir(parents=True)
        shutil.copy2(cli, managed / "owlspace")
        daemon_log = root / "daemon-log"
        env = dict(
            os.environ, HOME=str(root / "home with spaces"),
            PATH=f"{managed}{os.pathsep}{os.environ['PATH']}", FIXTURE_DAEMON_LOG=str(daemon_log),
        )
        pr.generate_checksums(assets)
        with release_mirror(assets) as (url, requests):
            command = [*install_command(), "--base-url", url]
            output = run_command(command, env, success=False)
            assert "Package-managed" in output.stderr and not requests
            output = run_command([*command, "--force"], env)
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
            pr.package_cli(REPO, "0.1.0", native_target(), changed, assets)
            pr.generate_checksums(assets)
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
        latest = f"{GITHUB_URL}/latest/download/{name}"
        tagged = f"{GITHUB_URL}/download/v{version}/{name}"
        objects = f"https://objects.githubusercontent.com/assets/{name}"
        asset = f"https://release-assets.githubusercontent.com/assets/{name}"
        responses.update({
            latest: (302, tagged, ""), tagged: (302, objects, ""),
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
        command = [*install_command(), "--no-daemon"]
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
            candidate = f"{base}/SHA256SUMS"
            mocked, requests = curl_fixture(root, env, {candidate: (302, latest, "")})
            result = run_command([*command, *options], mocked, success=False)
            assert "Unexpected redirect" in result.stderr
            assert requests.read_text().splitlines() == [candidate]
        assert not executable.exists()

        cdn = f"{CDN_URL}/SHA256SUMS"
        mocked, requests = curl_fixture(root, env, {cdn: (503, "", ""), **routes})
        run_command(command, mocked)
        assert requests.read_text().splitlines() == [cdn, *routes]
        assert (root / "record-call").read_text().strip() == "upgrade --record-installed-source github"


def verify_cdn_first_install(root: Path, archive: Path) -> None:
    root.mkdir()
    env, executable = isolated_install(root)
    routes = {
        f"{CDN_URL}/{name}": (200, "", str(archive.parent / name))
        for name in ("SHA256SUMS", archive.name)
    }
    mocked, requests = curl_fixture(root, env, routes)
    command = [*install_command(), "--source", "cdn", "--no-daemon"]
    run_command(command, mocked)
    state = Path(env["OWLSPACE_HOME"])
    assert not list((state / "profiles").iterdir())
    journal = state / "upgrade.json"
    assert json.loads(journal.read_text())["installed_source"] == "cdn"
    inode = executable.stat().st_ino
    journal.unlink()  # An identical rerun can repair missing provenance without overwriting the executable.
    run_command(command, mocked)
    assert executable.stat().st_ino == inode
    assert json.loads(journal.read_text())["installed_source"] == "cdn"
    assert requests.read_text().splitlines() == list(routes) * 2
    run_command([executable, "upgrade", "--record-installed-source", "auto"], mocked, success=False)
    run_command([executable, "upgrade", "--record-installed-source", "github", "--check"], mocked, success=False)
    assert json.loads(journal.read_text())["installed_source"] == "cdn"


def seed_upgrade_state(state: Path) -> dict[Path, bytes]:
    """Seed one real v1 profile and an unclaimed receipt without remote enrollment."""
    profile = state / "profiles/release-acceptance"
    for directory in (state, profile.parent, profile, profile / "credentials"):
        directory.mkdir(mode=0o700)
    org, machine, installation, workspace, delivery, agent = [UUID(int=index) for index in range(1, 7)]
    credential_key = sha256(
        b"owlspace-credential-v1\0https://example.invalid/\0" + org.bytes + machine.bytes + installation.bytes + b"\0"
    ).hexdigest()
    ledger = {"schema_version": 1, "workspaces": {str(workspace): {str(delivery): {"attempts": {"1": {
        "agent_id": str(agent), "pin": {"kind": "greenfield"}, "claim_by": "2030-01-01T00:00:00Z",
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
        first = package_release(root / "initial", "0.1.0", native=old)
        second = package_release(root / "next", "0.1.1", native=new)
        verify_cdn_first_install(root / "official-cdn", first)
        preserved = seed_upgrade_state(Path(env["OWLSPACE_HOME"]))
        with release_mirror(first.parent) as (url, requests):
            command = [*install_command(), "--no-daemon", "--base-url", url]
            run_command(command, env)
            assert run_command([executable, "--version"], env).stdout.strip() == "owlspace 0.1.0"
            assert not (Path(env["OWLSPACE_HOME"]) / "upgrade.json").exists()
            before = executable.stat().st_ino
            assert pr.sha256_file(executable) == pr.sha256_file(old)
            with first.open("ab") as file:
                file.write(b"corrupted first install archive")
            assert "SHA-256 mismatch" in run_command(command, env, success=False).stderr
            assert pr.sha256_file(executable) == pr.sha256_file(old)
            assert executable.stat().st_ino == before
            assert requests == [(f"/{name}", None, None) for name in ("SHA256SUMS", first.name) * 2]
        with release_mirror(second.parent) as (url, requests):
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
            names = ("release-manifest.json", "SHA256SUMS")
            assert requests == [(f"/{name}", None, None) for name in ("SHA256SUMS", second.name, *names, *names, second.name)]
        assert run_command([executable, "--version"], env).stdout.strip() == "owlspace 0.1.1"
        assert pr.sha256_file(executable) == pr.sha256_file(new)
        assert executable.stat().st_ino != before
        assert not list(executable.parent.glob(".owlspace-upgrade-*"))
        for path, original in preserved.items():
            assert path.read_bytes() == original, path
    print("real CLI: CDN provenance, mirror 0.1.0 install, checksum and direct replacement rejection, verified 0.1.1 upgrade with state intact")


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
        print(f"native installer verified for {version}")
        return 0
    if args.upgrade_e2e:
        verify_real_upgrade(*args.upgrade_e2e)
        return 0
    tests = (
        test_validate_release_version,
        test_parse_release_ref_branch_and_tag,
        test_apply_release_version_and_render_compose,
        test_select_previous_tag_channels,
        test_classify_and_render_release_notes,
        test_initial_release_notes,
        test_final_release_assets,
        test_shell_install_and_supervisor_failure,
        test_shell_checks_each_redirect_and_rejects_foreign_hosts,
    )
    for test in tests:
        test()
    print(f"passed {len(tests)} release tooling tests")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
