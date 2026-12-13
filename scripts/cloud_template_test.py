"""Release handoff tests use throwaway keys and a synthetic template."""
import hashlib
import io
import json
import os
from pathlib import Path
import struct
import tarfile
import unittest
from unittest.mock import Mock, patch

from cloud_template import ABIS, describe, encrypt, manifest, upload


class RuntimeTest(unittest.TestCase):
    def setUp(self):
        self.layout = os.urandom(128)
        self.binary = b"x" + self.layout + hashlib.sha256(self.layout[:64]).digest()
        self.args = (self.layout, "nightly-aaaaaaa", "a" * 40, "linux-x64", "full")

    def test_stripping_or_duplicating_a_region_prevents_publication(self):
        for binary in (self.binary[:-1], self.binary * 2):
            with self.assertRaises(ValueError):
                manifest(binary, *self.args)

    def test_manifest_binds_file_and_regions_and_is_encrypted_before_upload(self):
        data = manifest(self.binary, *self.args)
        parsed = json.loads(data)
        self.assertEqual(parsed["sha256"], hashlib.sha256(self.binary).hexdigest())
        self.assertEqual([s["offset"] for s in parsed["slots"]], [1, 65, 129])
        signing, recipient = os.urandom(32), os.urandom(32)
        first = encrypt(data, signing, recipient)
        self.assertNotEqual(first, encrypt(data, signing, recipient))
        self.assertNotIn(b"nightly-aaaaaaa", first)

    def describe(self, target, binary):
        return json.loads(describe("balaur-runtime-" + target, binary, b"",
                                   *self.args[:3], target, "full"))

    def test_universal_offsets_are_relative_to_each_slice(self):
        n = len(self.binary)
        header = struct.pack(">II", 0xcafebabe, 2)
        header += struct.pack(">IIIII", 0x1000007, 0, 48, n, 0)
        header += struct.pack(">IIIII", 0x100000c, 0, 48 + n, n, 0)
        data = self.describe("macos-universal", header + self.binary * 2)
        self.assertEqual(set(data["parts"]), {"x86_64", "arm64"})
        for image in data["parts"].values():
            self.assertEqual(image["slots"][0]["offset"], 1)
        with self.assertRaises(ValueError):
            self.describe("macos-universal", header + self.binary + self.binary[:-1])

    def test_android_requires_every_abi_and_binds_the_archive(self):
        def bundle(abis):
            output = io.BytesIO()
            with tarfile.open(fileobj=output, mode="w:gz") as archive:
                for abi in abis:
                    entry = tarfile.TarInfo(f"balaur-runtime-android/lib/{abi}/libmain.so")
                    entry.size = len(self.binary)
                    archive.addfile(entry, io.BytesIO(self.binary))
            return output.getvalue()

        archive = bundle(ABIS)
        data = self.describe("android", archive)
        self.assertEqual(data["sha256"], hashlib.sha256(archive).hexdigest())
        self.assertEqual(set(data["parts"]), set(ABIS))
        with self.assertRaises(KeyError):
            self.describe("android", bundle(ABIS[:-1]))


    @patch.dict(os.environ, {"FORGE_RUNTIME_URL": "https://forge.invalid/api/v1/forge/runtimes",
                             "BALAUR_RUNTIME_UPLOAD_TOKEN": "fixture"})
    @patch("cloud_template.time.sleep")
    @patch("cloud_template.http.client.HTTPSConnection")
    @patch("cloud_template.release_files", return_value=(b"template", b"library"))
    @patch.object(Path, "read_bytes", return_value=b"envelope")
    @patch.object(Path, "glob")
    def test_transient_failures_retry_but_invalid_templates_stop(self, glob, _read, _release, connect, sleep):
        targets = "windows-x64 windows-arm64 linux-x64 linux-arm64 ios macos-universal android web"
        glob.return_value = [Path(f"balaur-runtime-{t}{v}.enc") for t in targets.split()
                             for v in ("", "-bare", "-2d", "-3d")]
        conn = connect.return_value
        conn.getresponse.side_effect = [Mock(status=n) for n in (503, 429, 201, 422)]
        with self.assertRaisesRegex(ValueError, "422"):
            upload()
        self.assertEqual(conn.request.call_count, 4)
        self.assertEqual(sleep.call_count, 2)
        self.assertEqual(conn.request.call_args_list[0], conn.request.call_args_list[2])

    @patch.dict(os.environ, {"FORGE_RUNTIME_URL": "https://forge.invalid/api/v1/forge/runtimes",
                             "BALAUR_RUNTIME_UPLOAD_TOKEN": "fixture"})
    @patch("cloud_template.http.client.HTTPSConnection")
    @patch("cloud_template.release_files", return_value=(b"template", b"library"))
    @patch.object(Path, "read_bytes", return_value=b"envelope")
    @patch.object(Path, "glob")
    def test_only_complete_releases_upload(self, glob, _read, _release, connect):
        targets = "windows-x64 windows-arm64 linux-x64 linux-arm64 ios macos-universal android web"
        files = [Path(f"balaur-runtime-{t}{v}.enc") for t in targets.split()
                 for v in ("", "-bare", "-2d", "-3d")]
        glob.return_value = files[:-1]
        with self.assertRaises(ValueError):
            upload()
        connect.assert_not_called()
        glob.return_value = files
        conn = connect.return_value
        conn.getresponse.return_value.status = 201
        upload()
        self.assertEqual(conn.request.call_count, 32)
        self.assertEqual(conn.request.call_args.args[:3],
                         ("POST", "/api/v1/forge/runtimes", b"\0\0\0\x08envelopetemplatelibrary"))


if __name__ == "__main__":
    unittest.main()
