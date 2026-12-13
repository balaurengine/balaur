"""Private release handoff for game runtimes."""
import base64
import hashlib
import json
import os
from pathlib import Path
import struct
import subprocess
import sys
import tarfile
import time
import http.client
from urllib.parse import urlsplit


def digest(data):
    return hashlib.sha256(data).hexdigest()


def manifest(binary, layout, build, commit, target, variant):
    if len(layout) != 128:
        raise ValueError("invalid layout")
    slots = []
    left = layout[:64]
    for role, value in [("mask", left), ("masked_key", layout[64:]),
                        ("fingerprint", hashlib.sha256(left).digest())]:
        if binary.count(value) != 1:
            raise ValueError("missing or duplicate runtime region")
        slots.append(dict(role=role, offset=binary.index(value), length=len(value),
                          sha256=digest(value)))
    return json.dumps(dict(schema=1, build_id=build, commit=commit, target=target,
                           variant=variant, size=len(binary), sha256=digest(binary),
                           slots=slots), sort_keys=True, separators=(",", ":")).encode()


def encrypt(data, signing, recipient):
    from cryptography.hazmat.primitives.asymmetric import x25519, ed25519
    from cryptography.hazmat.primitives.ciphers.aead import AESGCM
    from cryptography.hazmat.primitives.serialization import Encoding, PublicFormat
    from cryptography.hazmat.primitives.kdf.hkdf import HKDF
    from cryptography.hazmat.primitives.hashes import SHA256

    signed = ed25519.Ed25519PrivateKey.from_private_bytes(signing).sign(data) + data
    ephemeral = x25519.X25519PrivateKey.generate()
    public = ephemeral.public_key().public_bytes(Encoding.Raw, PublicFormat.Raw)
    shared = ephemeral.exchange(x25519.X25519PublicKey.from_public_bytes(recipient))
    nonce = os.urandom(12)
    key = HKDF(SHA256(), 32, nonce, b"forge-runtime-v1").derive(shared)
    return public + nonce + AESGCM(key).encrypt(nonce, signed, public)


def release_files(name):
    if name.startswith("balaur-runtime-web"):
        archive = Path("dist", name + ".tar.gz")
        with tarfile.open(archive, "r:gz") as bundle:
            module = bundle.extractfile(name + "/balaur_bg.wasm").read()
        return module, archive.read_bytes()
    if name.startswith(("balaur-runtime-ios", "balaur-runtime-android")):
        return Path("dist", name + ".tar.gz").read_bytes(), b""
    windows = name.startswith("balaur-runtime-windows")
    binary = Path("dist", name + (".exe" if windows else "")).read_bytes()
    if name.startswith("balaur-runtime-windows-arm64"):
        return binary, b""
    library = "steam_api64.dll" if windows else (
        "libsteam_api.dylib" if name.startswith("balaur-runtime-macos") else "libsteam_api.so")
    return binary, Path("dist", name + "." + library).read_bytes()


ABIS = ("arm64-v8a", "armeabi-v7a", "x86", "x86_64")


def parts(binary, target, name):
    if target == "macos-universal":
        magic, count = struct.unpack_from(">II", binary)
        if magic != 0xcafebabe or count != 2:
            raise ValueError("invalid universal runtime")
        for i in range(count):
            cpu, _, start, size, _ = struct.unpack_from(">IIIII", binary, 8 + 20 * i)
            arch = {0x1000007: "x86_64", 0x100000c: "arm64"}[cpu]
            yield arch, binary[start:start + size]
    elif target in ("ios", "android"):
        import io
        with tarfile.open(fileobj=io.BytesIO(binary), mode="r:gz") as bundle:
            if target == "ios":
                root = "" if name == "balaur-runtime-ios" else name + "/"
                yield "ios", bundle.extractfile(root + "Balaur.app/Balaur").read()
            else:
                for abi in ABIS:
                    path = f"{name}/lib/{abi}/libmain.so"
                    yield abi, bundle.extractfile(path).read()


def describe(name, binary, companion, layout, build, commit, target, variant):
    def describe_one(data):
        return json.loads(manifest(data, layout, build, commit, target, variant))

    if target in ("ios", "android", "macos-universal"):
        entries = {}
        for arch, data in parts(binary, target, name):
            item = describe_one(data)
            entries[arch] = {k: item[k] for k in ("size", "sha256", "slots")}
        if len(entries) != {"ios": 1, "android": 4, "macos-universal": 2}[target]:
            raise ValueError("incomplete runtime")
        result = dict(schema=2, build_id=build, commit=commit, target=target,
                      variant=variant, size=len(binary), sha256=digest(binary), parts=entries)
    else:
        result = describe_one(binary)
    if companion:
        result["archive" if target == "web" else "steam"] = digest(companion)
    return json.dumps(result, sort_keys=True, separators=(",", ":")).encode()


def prepare(target, variant):
    suffix = "" if variant == "full" else "-" + variant
    name = "balaur-runtime-" + target + suffix
    binary, companion = release_files(name)
    layout = Path(os.environ["BALAUR_TEMPLATE_LAYOUT"])
    commit = subprocess.check_output(["git", "-c", f"safe.directory={Path.cwd()}", "rev-parse", "HEAD"], text=True).strip()
    ref = os.environ["GITHUB_REF"]
    build = ref[10:] if ref.startswith("refs/tags/") else "nightly-" + commit[:7]
    data = describe(name, binary, companion, layout.read_bytes(), build, commit, target, variant)
    layout.unlink()
    out = encrypt(data, base64.b64decode(os.environ["RUNTIME_SIGNING_KEY"]),
                  base64.b64decode(os.environ["FORGE_PUBLIC_KEY"]))
    Path(name + ".enc").write_bytes(out)


def upload():
    url = urlsplit(os.environ["FORGE_RUNTIME_URL"])
    if url.scheme != "https" or not url.hostname or url.username:
        raise ValueError("invalid Forge endpoint")
    headers = {"Authorization": "Bearer " + os.environ["BALAUR_RUNTIME_UPLOAD_TOKEN"],
               "Content-Type": "application/octet-stream"}
    files = sorted(Path("envelopes").glob("*.enc"))
    targets = ("linux-x64", "linux-arm64", "windows-x64", "windows-arm64",
               "macos-universal", "ios", "android", "web")
    expected = {f"balaur-runtime-{t}{v}" for t in targets for v in ("", "-2d", "-3d", "-bare")}
    if {path.stem for path in files} != expected:
        raise ValueError("missing runtime envelopes")
    for path in files:
        envelope = path.read_bytes()
        binary, companion = release_files(path.stem)
        body = len(envelope).to_bytes(4, "big") + envelope + binary + companion
        for attempt in range(3):
            conn = http.client.HTTPSConnection(url.hostname, url.port, timeout=120)
            try:
                conn.request("POST", url.path, body, headers)
                status = conn.getresponse().status
                if status in (200, 201):
                    break
                if status < 500 and status not in (408, 429):
                    raise ValueError(f"Forge rejected runtime ({status})")
            except (OSError, http.client.HTTPException):
                pass
            finally:
                conn.close()
            if attempt < 2:
                time.sleep(2 ** attempt)
        else:
            raise RuntimeError("runtime upload failed")


if __name__ == "__main__":
    if sys.argv[1] == "prepare":
        prepare(*sys.argv[2:])
    elif sys.argv[1] == "upload":
        upload()
    else:
        raise ValueError("unknown runtime operation")
