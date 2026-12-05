"""Inspect the public registry and GitHub before publishing the checked-out crate."""
import hashlib
import io
import json
import os
import re
from pathlib import Path
import subprocess
import sys
import tarfile
import tomllib
from urllib.error import HTTPError
from urllib.request import Request, urlopen


def fetch(url, *, missing_ok=False, token=None):
    request = Request(url, headers={"User-Agent": "codixor-sys-geo-release", "Cache-Control": "no-cache"})
    if token:
        request.add_header("Authorization", f"Bearer {token}")
    try:
        with urlopen(request, timeout=30) as response:
            return response.read()
    except HTTPError as error:
        if missing_ok and error.code == 404:
            return None
        raise


def registry_commit(name, version):
    metadata = fetch(f"https://crates.io/api/v1/crates/{name}/{version}", missing_ok=True)
    if metadata is None:
        return None
    published = json.loads(metadata)["version"]
    if published["yanked"]:
        raise SystemExit(f"{name} {version} has been yanked")
    archive = fetch(f"https://static.crates.io/crates/{name}/{name}-{version}.crate")
    if hashlib.sha256(archive).hexdigest() != published["checksum"]:
        raise SystemExit("Registry archive checksum mismatch")
    with tarfile.open(fileobj=io.BytesIO(archive), mode="r:gz") as crate:
        with crate.extractfile(f"{name}-{version}/.cargo_vcs_info.json") as info:
            git = json.load(info)["git"]
    if git.get("dirty"):
        raise SystemExit("Registry archive was built from a modified working tree")
    if not re.fullmatch(r"[0-9a-f]{40}", git["sha1"]):
        raise SystemExit("Registry archive has an invalid Git commit")
    return git["sha1"]


def verify_source(tag):
    """Check the event, live tag and main history before accessing the registry."""
    ref = f"refs/tags/{tag}"
    if os.environ.get("GITHUB_EVENT_NAME") != "push" or os.environ.get("GITHUB_REF") != ref:
        raise SystemExit(f"Push the tag matching Cargo.toml ({tag}) to release")

    def git(*args):
        try:
            return subprocess.check_output(
                ["git", *args], text=True, stderr=subprocess.PIPE
            ).strip()
        except subprocess.CalledProcessError as error:
            raise SystemExit(f"Cannot verify release refs: {error.stderr.strip()}") from error

    head = git("rev-parse", "HEAD")
    if head != os.environ.get("GITHUB_SHA"):
        raise SystemExit("Checkout differs from the triggering commit")
    # Refresh both refs after any environment wait. A deleted tag must fail
    # even when the checkout still contains the original local tag.
    git("fetch", "--quiet", "--no-tags", "origin",
        "+refs/heads/main:refs/remotes/origin/main", f"+{ref}:refs/verify/release")
    if git("rev-parse", "refs/verify/release^{commit}") != head:
        raise SystemExit(f"Live tag {tag} differs from the triggering commit")
    if subprocess.run(["git", "merge-base", "--is-ancestor", head, "refs/remotes/origin/main"]).returncode:
        raise SystemExit("Release commit must be on main")
    return head


def checked_package():
    with Path("Cargo.toml").open("rb") as manifest:
        package = tomllib.load(manifest)["package"]
    name, version = package["name"], package["version"]
    tag = f"v{version}"
    head = verify_source(tag)
    return name, version, tag, head


def inspect():
    name, version, tag, head = checked_package()
    published = registry_commit(name, version)
    if published is not None and published != head:
        raise SystemExit(f"Published {name} {version} came from {published}, but {tag} points to {head}")

    repo = os.environ["GITHUB_REPOSITORY"]
    release = fetch(f"https://api.github.com/repos/{repo}/releases/tags/{tag}",
                    missing_ok=True, token=os.environ.get("GH_TOKEN"))
    if release is not None and json.loads(release)["draft"]:
        raise SystemExit(f"An existing draft release needs review: {tag}")
    return {
        "version": version,
        "publish": str(published is None).lower(),
        "create_release": str(release is None).lower(),
        "required": str(published is None or release is None).lower(),
    }


if __name__ == "__main__":
    if sys.argv[1:] == ["--verify-source"]:
        checked_package()
        raise SystemExit(0)
    if sys.argv[1:]:
        raise SystemExit("Expected no arguments or --verify-source")
    with Path(os.environ["GITHUB_OUTPUT"]).open("a", encoding="utf-8") as output:
        for key, value in inspect().items():
            print(f"{key}={value}", file=output)
