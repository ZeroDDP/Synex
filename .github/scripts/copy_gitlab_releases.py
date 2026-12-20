"""Copy published Synex releases and their original files to CodeLab."""

import argparse
import hashlib
import json
import os
import re
import subprocess
import tempfile
from pathlib import Path
from urllib.error import HTTPError
from urllib.parse import quote
from urllib.request import HTTPRedirectHandler, Request, build_opener

REPO = "ZeroDDP/Synex"
PROJECT = "https://codelab.tpu.ru/api/v4/projects/7789"
PACKAGE = f"{PROJECT}/packages/generic/synex"
TAG = re.compile(r"v\d+\.\d+\.\d+(?:[-+][0-9A-Za-z.+-]+)?")
FILENAME = re.compile(r"[0-9A-Za-z_.-]+")


class NoRedirect(HTTPRedirectHandler):
    def redirect_request(self, req, fp, code, msg, headers, newurl):
        return None  # Never send PRIVATE-TOKEN to a redirected host.


def github_releases(tag):
    pages = subprocess.check_output(
        ["gh", "api", "--paginate", "--slurp", f"repos/{REPO}/releases?per_page=100"],
        encoding="utf-8",
    )
    releases = [
        item
        for page in json.loads(pages)
        for item in page
        if not item["draft"] and (not tag or item["tag_name"] == tag)
    ]
    if not releases:
        raise SystemExit(f"No published GitHub releases match {tag or 'the request'}.")
    return sorted(releases, key=lambda release: release["published_at"])


def gitlab_json(url, token, method="GET", data=None, *, missing=None):
    headers = {"PRIVATE-TOKEN": token}
    content = None
    if data is not None:
        content = json.dumps(data).encode("utf-8")
        headers["Content-Type"] = "application/json"
    request = Request(url, data=content, headers=headers, method=method)
    try:
        with build_opener(NoRedirect()).open(request, timeout=60) as response:
            return json.load(response)
    except HTTPError as error:
        if error.code == 404 and missing is not None:
            return missing
        raise RuntimeError(
            f"CodeLab API returned HTTP {error.code} for {method} {url}"
        ) from None


def package_exists(url, token):
    request = Request(url, headers={"PRIVATE-TOKEN": token, "Range": "bytes=0-0"})
    try:
        with build_opener(NoRedirect()).open(request, timeout=60) as response:
            return response.status in (200, 206)
    except HTTPError as error:
        if error.code == 404:
            return False
        if error.code in (302, 303, 307, 308):
            return True  # CodeLab can delegate package downloads to object storage.
        raise RuntimeError(f"Could not check {url}: HTTP {error.code}") from None


def upload_asset(url, token, release_tag, asset):
    name = asset["name"]
    with tempfile.TemporaryDirectory(prefix="synex-release-") as directory:
        subprocess.run(
            [
                "gh",
                "release",
                "download",
                release_tag,
                "-R",
                REPO,
                "-D",
                directory,
                "-p",
                name,
            ],
            check=True,
        )
        path = Path(directory) / name
        if path.stat().st_size != asset["size"]:
            raise RuntimeError(f"Incorrect size for {release_tag}/{name}")
        with path.open("rb") as file:
            digest = "sha256:" + hashlib.file_digest(file, "sha256").hexdigest()
            if asset.get("digest") and digest != asset["digest"]:
                raise RuntimeError(f"SHA-256 mismatch for {release_tag}/{name}")
            file.seek(0)
            request = Request(
                url,
                method="PUT",
                data=file,
                headers={
                    "PRIVATE-TOKEN": token,
                    "Content-Length": str(asset["size"]),
                    "Content-Type": "application/octet-stream",
                },
            )
            try:
                with build_opener(NoRedirect()).open(request, timeout=180) as response:
                    if response.status != 201:
                        raise RuntimeError(
                            f"Unexpected upload response for {name}: {response.status}"
                        )
            except HTTPError as error:
                raise RuntimeError(
                    f"Could not upload {release_tag}/{name}: HTTP {error.code}"
                ) from None


def copy_release(release, token):
    tag = release["tag_name"]
    encoded_tag = quote(tag, safe="")
    url = f"{PROJECT}/releases/{encoded_tag}"
    existing = gitlab_json(url, token, missing={})
    links = {link["name"]: link for link in existing.get("assets", {}).get("links", [])}
    if not existing:
        # Omitting ref keeps GitLab from creating a tag at the wrong commit.
        gitlab_json(f"{PROJECT}/repository/tags/{encoded_tag}", token)
    assets = []
    for asset in release["assets"]:
        name = asset["name"]
        package = f"{PACKAGE}/{encoded_tag}"
        asset_url = f"{package}/{asset['id']}-{quote(name, safe='')}"
        link = links.get(name)
        if link and link["url"] == asset_url:
            continue
        if link and not link["url"].startswith(package + "/"):
            raise RuntimeError(f"CodeLab already has a different link for {tag}/{name}")
        if not package_exists(asset_url, token):
            print(f"Uploading {tag}/{name}", flush=True)
            upload_asset(asset_url, token, tag, asset)
        assets.append(
            (
                link,
                {
                    "name": name,
                    "url": asset_url,
                    "direct_asset_path": f"/{name}",
                    "link_type": "package",
                },
            )
        )
    if not existing:
        kind = "GitHub pre-release" if release["prerelease"] else "GitHub release"
        source = f"Source [{kind}]({release['html_url']})."
        gitlab_json(
            f"{PROJECT}/releases",
            token,
            "POST",
            {
                "tag_name": tag,
                "name": release["name"] or tag,
                "description": f"{release['body'] or ''}\n\n{source}",
                "released_at": release["published_at"],
                "assets": {"links": [params for _, params in assets]},
            },
        )
    else:
        for link, params in assets:
            endpoint = f"{url}/assets/links"
            if link:
                gitlab_json(f"{endpoint}/{link['id']}", token, "PUT", params)
            else:
                gitlab_json(endpoint, token, "POST", params)
    print(
        f"{tag}: {len(release['assets'])} published assets, {len(assets)} links updated",
        flush=True,
    )


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--tag", default=os.environ.get("SYNEX_RELEASE_TAG", ""))
    parser.add_argument(
        "--plan", action="store_true", help="List files without sending them to CodeLab"
    )
    args = parser.parse_args()
    token = os.environ.get("GITLAB_RELEASE_TOKEN")
    if not args.plan and not token:
        raise SystemExit("Set GITLAB_RELEASE_TOKEN to a CodeLab token with api access.")
    releases = github_releases(args.tag.strip())
    for release in releases:
        tag = release["tag_name"]
        if not TAG.fullmatch(tag):
            raise SystemExit(f"Invalid Synex release tag: {tag}")
        for asset in release["assets"]:
            name = asset["name"]
            if (
                not FILENAME.fullmatch(name)
                or name in (".", "..")
                or asset["state"] != "uploaded"
            ):
                raise SystemExit(f"Invalid or incomplete asset for {tag}: {name!r}")
    for release in releases:
        if args.plan:
            files = release["assets"]
            print(
                f"{release['tag_name']}: {len(files)} assets, "
                f"{sum(asset['size'] for asset in files):,} bytes"
            )
        else:
            copy_release(release, token)
    if args.plan:
        files = [asset for release in releases for asset in release["assets"]]
        print(
            f"Total: {len(releases)} releases, {len(files)} assets, {sum(a['size'] for a in files):,} bytes"
        )


if __name__ == "__main__":
    main()
