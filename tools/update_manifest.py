"""Sign desktop archive hashes locally. Only the public verification key ships."""
import hashlib
import json
import os
from pathlib import Path
import subprocess
import tempfile

PUBLIC = Path(__file__).resolve().parents[1] / "apps/desktop/src/update/public.der"
FILENAME = "aurestia-update.json"


def signing_key():
    key = os.environ.get("AU_UPDATE_SIGNING_KEY")
    if key:
        return Path(key)
    if os.name == "nt":
        return Path(os.environ["LOCALAPPDATA"]) / "AurestiaPublishing/updates/signing.pem"
    raise ValueError("Set AU_UPDATE_SIGNING_KEY to the private desktop signing key")


def sign(version, paths, key, public=PUBLIC):
    def openssl(*args):
        return subprocess.check_output(["openssl", *args], stdin=subprocess.DEVNULL)

    if openssl("pkey", "-in", key, "-pubout", "-outform", "DER") != public.read_bytes():
        raise ValueError("Desktop signing key does not match the player")
    files = {}
    for path in paths:
        size = path.stat().st_size
        if not 0 < size <= 256 * 1024 * 1024:
            raise ValueError(f"Invalid desktop update size for {path.name}")
        with path.open("rb") as stream:
            files[path.name] = {"size": size, "sha256": hashlib.file_digest(stream, "sha256").hexdigest()}
    signed = json.dumps({"version": version, "files": files}, separators=(",", ":"), sort_keys=True)
    with tempfile.TemporaryDirectory() as directory:
        payload = Path(directory) / "manifest"
        payload.write_bytes(signed.encode())
        signature = openssl("pkeyutl", "-sign", "-rawin", "-inkey", key, "-in", payload)
        if len(signature) != 64:
            raise ValueError("Expected an Ed25519 signature")
    return json.dumps({"signed": signed, "signature": list(signature)}, separators=(",", ":")).encode()

