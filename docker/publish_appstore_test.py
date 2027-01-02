#!/usr/bin/env python3
"""Tests for publish_appstore.py's calls to Apple, against a stand-in clock and Apple.

    python3 -I docker/publish_appstore_test.py

The stand-in takes no more calls until its limit lifts (429), and no token
past its life (401), which it reads from the token itself. The tokens are
signed by openssl with a key made for the run.
"""

import contextlib
import importlib.util
import io
import json
import os
import subprocess
import tempfile
import unittest
import urllib.error
from base64 import urlsafe_b64decode
from unittest import mock

HERE = os.path.dirname(os.path.abspath(__file__))
SPEC = importlib.util.spec_from_file_location("publish_appstore", os.path.join(HERE, "publish_appstore.py"))
publish = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(publish)

MINUTE = 60


class Clock:
    def __init__(self):
        self.now = 1_800_000_000.0

    def time(self):
        return self.now

    def sleep(self, seconds):
        self.now += seconds


class Apple:
    """Answers 429 for `minutes`, then takes a call whose token still lives."""

    def __init__(self, clock, minutes):
        self.clock, self.lifts = clock, clock.now + minutes * MINUTE
        self.requests = []

    def urlopen(self, request, timeout):
        self.requests.append(request)
        if self.clock.now < self.lifts:
            self.refuse(request, 429, "RATE_LIMIT_EXCEEDED")
        bearer = request.get_header("Authorization")
        if bearer:
            claims = bearer.removeprefix("Bearer ").split(".")[1]
            if json.loads(urlsafe_b64decode(claims + "=" * (-len(claims) % 4)))["exp"] < self.clock.now:
                self.refuse(request, 401, "NOT_AUTHORIZED")
        return io.BytesIO(b'{"data": "taken"}')

    def refuse(self, request, status, code):
        said = io.BytesIO(json.dumps({"errors": [{"code": code}]}).encode())
        raise urllib.error.HTTPError(request.full_url, status, code, {}, said)


class LimitTest(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.folder = tempfile.TemporaryDirectory()
        cls.addClassCleanup(cls.folder.cleanup)
        cls.key = os.path.join(cls.folder.name, "key.p8")
        making = ["openssl", "genpkey", "-algorithm", "EC", "-pkeyopt", "ec_paramgen_curve:P-256", "-out", cls.key]
        subprocess.run(making, check=True, capture_output=True)

    def ask(self, minutes, call):
        """What `call` answers when the limit lifts after `minutes`, what it printed, and what Apple was sent."""
        clock = Clock()
        apple = Apple(clock, minutes)
        said = io.StringIO()
        with (
            mock.patch.object(publish, "time", clock),
            mock.patch.object(publish.urllib.request, "urlopen", apple.urlopen),
            contextlib.redirect_stdout(said),
            contextlib.redirect_stderr(said),
        ):
            try:
                answer = call(publish.Session("issuer", "key", self.key))
            except SystemExit:
                answer = None
        return answer, said.getvalue(), apple.requests

    def test_a_call_waits_out_the_limit_however_long_it_takes(self):
        for minutes in (0, 10, 19, 21, 30, 55, 64):
            with self.subTest(minutes=minutes):
                answer, said, sent = self.ask(minutes, lambda session: session.call("POST", "/things", {"a": 1}))
                self.assertEqual(answer, {"data": "taken"}, said)
                self.assertEqual({request.data for request in sent}, {b'{"a": 1}'})
                self.assertEqual(sent[-1].get_header("Content-type"), "application/json")

    def test_a_limit_that_never_lifts_ends_the_run_with_what_apple_said(self):
        answer, said, _ = self.ask(600, lambda session: session.call("GET", "/things"))
        self.assertIsNone(answer)
        self.assertIn("Apple answered 429 to GET /v1/things: RATE_LIMIT_EXCEEDED", said)

    def test_the_upload_host_is_sent_its_own_headers_and_no_token(self):
        put = lambda _: publish.http("PUT", "https://upload.example/part", b"bytes", {"X-Part": "1"}, "the upload host")
        answer, said, sent = self.ask(30, put)
        self.assertEqual(answer, {"data": "taken"}, said)
        self.assertEqual({request.get_header("X-part") for request in sent}, {"1"})
        self.assertEqual({request.get_header("Authorization") for request in sent}, {None})


if __name__ == "__main__":
    unittest.main()
