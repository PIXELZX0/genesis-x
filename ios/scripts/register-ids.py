#!/usr/bin/env python3
"""Registers the app's bundle identifiers and the capabilities they sign with.

Automatic signing on Xcode Cloud makes certificates and profiles, but it does not
register a bundle identifier that is new (the AutoFill extension, the widgets, the watch app) or turn on a
capability that is new on an identifier (AutoFill, associated domains), and the
archive then fails at "Exporting for App Store Distribution". This script does both
through the App Store Connect API, so a build signs without anyone visiting the
developer portal. ci_scripts/ci_post_clone.sh runs it on Xcode Cloud; run it on a Mac
with the same variables to register a new team's identifiers.

Needs an App Store Connect API key (Users and Access › Integrations › App Store Connect
API, role Admin or App Manager):
  ASC_KEY_ID        the key's ID
  ASC_ISSUER_ID     the issuer ID shown above the keys
  ASC_PRIVATE_KEY   the .p8 file's contents (PEM, or the PEM in base64)
Without them it says so and does nothing.

Also reads GX_BUNDLE_ID (default io.genesisx.app) and GX_PASSKEY_DOMAINS, as
scripts/generate.sh does. Only Python's standard library and the openssl command.
"""

import base64
import json
import os
import subprocess
import sys
import tempfile
import time
import urllib.error
import urllib.parse
import urllib.request

API = os.environ.get("ASC_API_URL", "https://api.appstoreconnect.apple.com")


def b64url(data: bytes) -> str:
    return base64.urlsafe_b64encode(data).rstrip(b"=").decode()


def private_key() -> str:
    key = os.environ["ASC_PRIVATE_KEY"].strip().replace("\\n", "\n")
    if "BEGIN" not in key:
        key = base64.b64decode(key).decode()
    return key + "\n"


def der_to_raw(der: bytes) -> bytes:
    """An ECDSA signature from openssl (DER SEQUENCE of r, s) as JWT's r || s."""

    def length(i):
        n = der[i]
        if n < 0x80:
            return n, i + 1
        k = n & 0x7F
        return int.from_bytes(der[i + 1 : i + 1 + k], "big"), i + 1 + k

    if der[0] != 0x30:
        raise ValueError("not a DER signature")
    _, i = length(1)
    out = b""
    for _ in range(2):
        if der[i] != 0x02:
            raise ValueError("not a DER signature")
        n, i = length(i + 1)
        out += der[i : i + n].lstrip(b"\0").rjust(32, b"\0")
        i += n
    return out


def token() -> str:
    header = {"alg": "ES256", "kid": os.environ["ASC_KEY_ID"], "typ": "JWT"}
    now = int(time.time())
    claims = {"iss": os.environ["ASC_ISSUER_ID"], "iat": now, "exp": now + 900, "aud": "appstoreconnect-v1"}
    signing = f"{b64url(json.dumps(header).encode())}.{b64url(json.dumps(claims).encode())}"
    fd, path = tempfile.mkstemp(suffix=".p8")
    try:
        with os.fdopen(fd, "w") as f:
            f.write(private_key())
        der = subprocess.run(
            ["openssl", "dgst", "-sha256", "-sign", path],
            input=signing.encode(),
            capture_output=True,
            check=True,
        ).stdout
    finally:
        os.remove(path)
    return f"{signing}.{b64url(der_to_raw(der))}"


class Api:
    def __init__(self):
        self.auth = "Bearer " + token()

    def call(self, method, path, body=None):
        req = urllib.request.Request(
            API + path,
            method=method,
            data=json.dumps(body).encode() if body is not None else None,
            headers={"Authorization": self.auth, "Content-Type": "application/json"},
        )
        try:
            with urllib.request.urlopen(req, timeout=60) as res:
                text = res.read()
        except urllib.error.HTTPError as e:
            detail = e.read().decode(errors="replace")
            try:
                errors = json.loads(detail).get("errors", [])
                detail = "; ".join(f"{x.get('title')}: {x.get('detail')}" for x in errors) or detail
            except ValueError:
                pass
            raise SystemExit(f"register-ids: {method} {path} answered {e.code}: {detail}")
        return json.loads(text) if text else {}


def ensure(api, identifier, name, platform, capabilities):
    query = urllib.parse.urlencode({"filter[identifier]": identifier, "limit": "200"})
    found = [b for b in api.call("GET", f"/v1/bundleIds?{query}")["data"] if b["attributes"]["identifier"] == identifier]
    if found:
        bundle = found[0]["id"]
    else:
        body = {"data": {"type": "bundleIds", "attributes": {"identifier": identifier, "name": name, "platform": platform}}}
        bundle = api.call("POST", "/v1/bundleIds", body)["data"]["id"]
        print(f"register-ids: registered {identifier}")
    have = {
        c["attributes"]["capabilityType"]
        for c in api.call("GET", f"/v1/bundleIds/{bundle}/bundleIdCapabilities")["data"]
    }
    for cap in capabilities:
        if cap in have:
            continue
        body = {
            "data": {
                "type": "bundleIdCapabilities",
                "attributes": {"capabilityType": cap},
                "relationships": {"bundleId": {"data": {"type": "bundleIds", "id": bundle}}},
            }
        }
        api.call("POST", "/v1/bundleIdCapabilities", body)
        print(f"register-ids: turned on {cap} for {identifier}")
    print(f"register-ids: {identifier} is ready")


def main():
    missing = [v for v in ("ASC_KEY_ID", "ASC_ISSUER_ID", "ASC_PRIVATE_KEY") if not os.environ.get(v)]
    if missing:
        print(
            "register-ids: skipped, " + ", ".join(missing) + " not set. New bundle identifiers and "
            "capabilities must then be registered by hand (see ios/README.md, Xcode Cloud)."
        )
        return
    app = os.environ.get("GX_BUNDLE_ID") or "io.genesisx.app"
    # HealthKit: agent access to Health (App/Device/HealthService.swift). MusicKit is an
    # App Service the API cannot turn on: see ios/README.md.
    app_caps = ["AUTOFILL_CREDENTIAL_PROVIDER", "HEALTHKIT"]
    if os.environ.get("GX_PASSKEY_DOMAINS", "").strip():
        app_caps.append("ASSOCIATED_DOMAINS")
    api = Api()
    # The iOS and Mac apps share the app's identifier; AutoFill is iOS only.
    ensure(api, app, "Genesis X", "IOS", app_caps)
    ensure(api, app + ".autofill", "Genesis X AutoFill", "IOS", ["AUTOFILL_CREDENTIAL_PROVIDER"])
    # The widgets (GenesisXWidgets, and GenesisXMacWidgets in the Mac app) share one
    # identifier. Their keychain group needs no capability.
    ensure(api, app + ".widgets", "Genesis X Widgets", "IOS", [])
    # The Apple Watch app ships inside the iOS app; watch identifiers register as IOS.
    ensure(api, app + ".watchkitapp", "Genesis X Watch", "IOS", [])


if __name__ == "__main__":
    sys.exit(main())
