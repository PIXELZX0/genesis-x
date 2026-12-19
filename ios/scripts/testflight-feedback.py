#!/usr/bin/env python3
"""Opens a GitHub issue for each new TestFlight feedback.

.github/workflows/testflight-feedback.yml runs it every 30 minutes. It reads the app's
screenshot feedback and crash feedback through the App Store Connect API and opens one
issue per submission, labelled `testflight` (and `crash` for a crash). Each issue
carries a hidden marker with the submission's ID, so a submission that already has an
issue, open or closed, is never posted again.

The repository is public, so the tester's name and email are never asked for. The
comment, the build, the device and the screenshots are posted: screenshots and crash
logs go to the `testflight-feedback` branch (made on first use, without history from
main) and the issue shows them from there. App Store Connect's own screenshot links
expire.

Needs:
  ASC_KEY_ID, ASC_ISSUER_ID, ASC_PRIVATE_KEY   as for scripts/register-ids.py
  GITHUB_TOKEN, GITHUB_REPOSITORY              issues: write and contents: write
Optional:
  GX_BUNDLE_ID   the app's bundle identifier (default io.genesisx.app; if no app has
                 it and the key sees exactly one app, that app)
  DRY_RUN=1      print the issues instead of opening them
  MAX_NEW        the most issues to open in one run (default 30; the rest wait)
Only Python's standard library and the openssl command.
"""

import base64
import importlib.util
import json
import os
import re
import sys
import urllib.error
import urllib.parse
import urllib.request
from datetime import datetime, timezone
from pathlib import Path

sys.dont_write_bytecode = True  # no __pycache__ beside the scripts
spec = importlib.util.spec_from_file_location("register_ids", Path(__file__).with_name("register-ids.py"))
asc = importlib.util.module_from_spec(spec)
spec.loader.exec_module(asc)

GH_API = os.environ.get("GITHUB_API_URL", "https://api.github.com")
REPO = os.environ.get("GITHUB_REPOSITORY", "")
ASSETS = "testflight-feedback"
MARKER = re.compile(r"<!-- testflight-feedback:([A-Za-z0-9._-]+) -->")
DRY = os.environ.get("DRY_RUN", "") not in ("", "0", "false")
# Everything but the tester and their email: those must not reach a public issue.
FIELDS = (
    "createdDate,comment,deviceModel,osVersion,locale,architecture,connectionType,pairedAppleWatch,"
    "appUptimeInMilliseconds,diskBytesAvailable,diskBytesTotal,batteryPercentage,appPlatform,"
    "devicePlatform,deviceFamily,buildBundleId,build"
)
BODY_LIMIT = 60000  # GitHub refuses an issue body over 65536 characters


def log(msg):
    print(f"testflight-feedback: {msg}", flush=True)


class Asc(asc.Api):
    def get(self, path, params=None):
        if path.startswith("http"):
            path = path[len(asc.API) :]
        if params:
            path += ("&" if "?" in path else "?") + urllib.parse.urlencode(params)
        return self.call("GET", path)

    def all(self, path, params):
        page = self.get(path, params)
        yield page
        while page.get("links", {}).get("next"):
            page = self.get(page["links"]["next"])
            yield page


def gh(method, path, body=None, ok=(200, 201)):
    req = urllib.request.Request(
        GH_API + path,
        method=method,
        data=json.dumps(body).encode() if body is not None else None,
        headers={
            "Authorization": "Bearer " + os.environ["GITHUB_TOKEN"],
            "Accept": "application/vnd.github+json",
            "X-GitHub-Api-Version": "2022-11-28",
            "Content-Type": "application/json",
        },
    )
    try:
        with urllib.request.urlopen(req, timeout=60) as res:
            text = res.read()
            return res.status, (json.loads(text) if text else {})
    except urllib.error.HTTPError as e:
        detail = e.read().decode(errors="replace")
        if e.code in ok:
            return e.code, {}
        raise SystemExit(f"testflight-feedback: GitHub {method} {path} answered {e.code}: {detail}")


def find_app(api):
    bundle = os.environ.get("GX_BUNDLE_ID") or "io.genesisx.app"
    apps = api.get("/v1/apps", {"filter[bundleId]": bundle, "fields[apps]": "bundleId,name"})["data"]
    apps = [a for a in apps if a["attributes"]["bundleId"] == bundle]
    if not apps:
        every = api.get("/v1/apps", {"fields[apps]": "bundleId,name", "limit": "200"})["data"]
        if len(every) != 1:
            names = ", ".join(a["attributes"]["bundleId"] for a in every) or "none"
            raise SystemExit(f"testflight-feedback: no app has {bundle}; set GX_BUNDLE_ID to one of: {names}")
        apps = every
    app = apps[0]
    log(f"app {app['attributes']['name']} ({app['attributes']['bundleId']})")
    return app["id"]


def submissions(api, app, kind):
    """Every submission of one kind, oldest first, with its build's version."""
    plural = {"screenshot": "betaFeedbackScreenshotSubmissions", "crash": "betaFeedbackCrashSubmissions"}[kind]
    fields = FIELDS + (",screenshots" if kind == "screenshot" else ",crashLog")
    params = {
        f"fields[{plural}]": fields,
        "include": "build",
        "fields[builds]": "version,preReleaseVersion",
        "sort": "createdDate",
        "limit": "200",
    }
    out = []
    for page in api.all(f"/v1/apps/{app}/{plural}", params):
        builds = {b["id"]: b for b in page.get("included", []) if b["type"] == "builds"}
        for item in page["data"]:
            rel = (item.get("relationships", {}).get("build") or {}).get("data")
            item["_build"] = builds.get(rel["id"]) if rel else None
            item["_kind"] = kind
            out.append(item)
    return out


versions = {}


def build_name(api, build):
    if not build:
        return "unknown"
    number = build.get("attributes", {}).get("version") or "?"
    if build["id"] not in versions:
        try:
            pre = api.get(f"/v1/builds/{build['id']}/preReleaseVersion", {"fields[preReleaseVersions]": "version"})
            versions[build["id"]] = pre["data"]["attributes"]["version"]
        except SystemExit as e:
            log(f"no version for build {build['id']}: {e}")
            versions[build["id"]] = None
    marketing = versions[build["id"]]
    return f"{marketing} ({number})" if marketing else f"build {number}"


def crash_log(api, item):
    link = ((item.get("relationships", {}).get("crashLog") or {}).get("links") or {}).get("related")
    path = link or f"/v1/betaFeedbackCrashSubmissions/{item['id']}/crashLog"
    try:
        return api.get(path)["data"]["attributes"].get("logText") or ""
    except SystemExit as e:
        log(f"no crash log for {item['id']}: {e}")
        return ""


def existing_ids():
    seen = set()
    page = 1
    while True:
        _, issues = gh("GET", f"/repos/{REPO}/issues?labels=testflight&state=all&per_page=100&page={page}")
        for issue in issues:
            seen.update(MARKER.findall(issue.get("body") or ""))
        if len(issues) < 100:
            return seen
        page += 1


def ensure_labels():
    for name, color, about in (
        ("testflight", "0a84ff", "Feedback sent from TestFlight"),
        ("crash", "d73a4a", "A crash"),
    ):
        gh("POST", f"/repos/{REPO}/labels", {"name": name, "color": color, "description": about}, ok=(201, 422))


def ensure_assets_branch():
    status, _ = gh("GET", f"/repos/{REPO}/branches/{ASSETS}", ok=(200, 404))
    if status == 200:
        return
    readme = (
        "# TestFlight feedback\n\nScreenshots and crash logs for the issues labelled `testflight`, "
        "written by `ios/scripts/testflight-feedback.py`. This branch shares no history with main.\n"
    )
    _, tree = gh("POST", f"/repos/{REPO}/git/trees", {"tree": [{"path": "README.md", "mode": "100644", "type": "blob", "content": readme}]})
    _, commit = gh("POST", f"/repos/{REPO}/git/commits", {"message": "TestFlight feedback assets", "tree": tree["sha"], "parents": []})
    gh("POST", f"/repos/{REPO}/git/refs", {"ref": f"refs/heads/{ASSETS}", "sha": commit["sha"]})
    log(f"made the {ASSETS} branch")


def upload(path, data, message):
    """Puts a file on the assets branch and returns the link that shows it."""
    if DRY:
        return f"https://github.com/{REPO}/raw/{ASSETS}/{path}"
    body = {"message": message, "content": base64.b64encode(data).decode(), "branch": ASSETS}
    status, current = gh("GET", f"/repos/{REPO}/contents/{path}?ref={ASSETS}", ok=(200, 404))
    if status == 200 and current.get("sha"):
        body["sha"] = current["sha"]
    gh("PUT", f"/repos/{REPO}/contents/{path}", body)
    return f"https://github.com/{REPO}/raw/{ASSETS}/{path}"


def download(url):
    # A signed link: App Store Connect's token must not go with it.
    with urllib.request.urlopen(urllib.request.Request(url), timeout=60) as res:
        return res.read(), res.headers.get("Content-Type", "")


def disk(free, total):
    if free is None or total is None:
        return None
    return f"{free / 1e9:.1f} GB of {total / 1e9:.0f} GB"


def uptime(ms):
    if ms is None:
        return None
    s = ms // 1000
    return f"{s // 3600} h {s % 3600 // 60} min" if s >= 3600 else f"{s // 60} min {s % 60} s"


def cell(value):
    return str(value).replace("|", "\\|").replace("\n", " ")


def title_for(item):
    a = item["attributes"]
    first = next((line.strip() for line in (a.get("comment") or "").splitlines() if line.strip()), "")
    head = "TestFlight crash" if item["_kind"] == "crash" else "TestFlight"
    if not first:
        return f"{head}: {'crash' if item['_kind'] == 'crash' else 'feedback'} on {a.get('deviceModel') or 'a device'}"
    return f"{head}: {first[:80]}{'…' if len(first) > 80 else ''}"


def body_for(api, item):
    a = item["attributes"]
    sid = item["id"]
    sent = a.get("createdDate") or ""
    try:
        sent = datetime.fromisoformat(sent.replace("Z", "+00:00")).astimezone(timezone.utc).strftime("%Y-%m-%d %H:%M UTC")
    except ValueError:
        pass
    comment = (a.get("comment") or "").strip()
    quoted = "\n".join("> " + line for line in comment.splitlines()) if comment else "_No comment._"
    platform = " · ".join(x for x in (a.get("appPlatform"), a.get("deviceFamily"), a.get("deviceModel")) if x)
    rows = [
        ("Build", build_name(api, item["_build"])),
        ("Device", platform),
        ("OS", a.get("osVersion")),
        ("Sent", sent),
        ("Locale", a.get("locale")),
        ("Connection", a.get("connectionType")),
        ("Battery", f"{a['batteryPercentage']}%" if a.get("batteryPercentage") is not None else None),
        ("Disk free", disk(a.get("diskBytesAvailable"), a.get("diskBytesTotal"))),
        ("App running for", uptime(a.get("appUptimeInMilliseconds"))),
        ("Paired watch", a.get("pairedAppleWatch")),
    ]
    parts = [quoted, "", "| | |", "|---|---|"] + [f"| {k} | {cell(v)} |" for k, v in rows if v not in (None, "")] + [""]

    for n, shot in enumerate(a.get("screenshots") or [], 1):
        if not shot.get("url"):
            continue
        try:
            data, ctype = (b"", "image/png") if DRY else download(shot["url"])
            ext = "jpg" if "jpeg" in ctype else "png"
            link = upload(f"{sid}/screenshot-{n}.{ext}", data, f"Screenshot {n} of TestFlight feedback {sid}")
            parts.append(f'<img src="{link}" width="320" alt="Screenshot {n}">')
        except (urllib.error.URLError, OSError) as e:
            log(f"screenshot {n} of {sid} not fetched: {e}")
            parts.append(f"_Screenshot {n} could not be fetched; see App Store Connect._")

    if item["_kind"] == "crash":
        text = crash_log(api, item)
        if text:
            link = upload(f"{sid}/crash.txt", text.encode(), f"Crash log of TestFlight feedback {sid}")
            budget = BODY_LIMIT - sum(len(p) + 1 for p in parts) - 500
            shown = text if len(text) <= budget else text[:budget] + "\n… (cut; the whole log is linked above)"
            parts += ["", f"[Crash log]({link})", "", "<details><summary>Crash log</summary>", "", "```text", shown.replace("```", "ʼʼʼ"), "```", "", "</details>"]
        else:
            parts.append("_No crash log came with it; see App Store Connect._")

    parts += ["", f"<!-- testflight-feedback:{sid} -->"]
    return "\n".join(parts)


def main():
    missing = [v for v in ("ASC_KEY_ID", "ASC_ISSUER_ID", "ASC_PRIVATE_KEY") if not os.environ.get(v)]
    if not DRY:
        missing += [v for v in ("GITHUB_TOKEN", "GITHUB_REPOSITORY") if not os.environ.get(v)]
    if missing:
        raise SystemExit("testflight-feedback: " + ", ".join(missing) + " not set")
    limit = int(os.environ.get("MAX_NEW") or 30)
    api = Asc()
    app = find_app(api)
    items = submissions(api, app, "screenshot") + submissions(api, app, "crash")
    items.sort(key=lambda i: i["attributes"].get("createdDate") or "")
    seen = existing_ids() if os.environ.get("GITHUB_TOKEN") and REPO else set()
    new = [i for i in items if i["id"] not in seen]
    log(f"{len(items)} submissions, {len(new)} without an issue")
    if not new:
        return
    if not DRY:
        ensure_labels()
        ensure_assets_branch()
    for item in new[:limit]:
        title, body = title_for(item), body_for(api, item)
        labels = ["testflight"] + (["crash"] if item["_kind"] == "crash" else [])
        if DRY:
            print(f"--- would open: {title} {labels}\n{body}\n")
            continue
        _, issue = gh("POST", f"/repos/{REPO}/issues", {"title": title, "body": body, "labels": labels})
        log(f"opened #{issue['number']} for {item['id']}")
    if len(new) > limit:
        log(f"{len(new) - limit} left for the next run")


if __name__ == "__main__":
    sys.exit(main())
