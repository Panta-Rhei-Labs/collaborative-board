"""Exercise the real S3 client against a gated loopback endpoint and disposable board.

python3 -B tests/slow_storage.py target/debug/collaborative-board-server
"""

import secrets
import subprocess
import sys
import tempfile
import unittest
from concurrent.futures import ThreadPoolExecutor
from contextlib import contextmanager
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from threading import Event, Thread
from urllib.parse import urlsplit

from acceptance import Client, reserve


class Bucket(ThreadingHTTPServer):
    def __init__(self):
        super().__init__(("127.0.0.1", 0), ObjectHandler)
        self.objects = {}
        self.deleted = Event()
        self.blocked = Event()
        self.release = Event()


class ObjectHandler(BaseHTTPRequestHandler):
    server: Bucket

    def log_message(self, *args):
        pass

    def reply(self, status=200, body=b""):
        self.send_response(status)
        self.send_header("Content-Length", str(len(body)))
        self.send_header("ETag", '"fixture"')
        self.send_header("Last-Modified", self.date_time_string())
        self.end_headers()
        self.wfile.write(body)

    def wait_for_release(self):
        self.server.blocked.set()
        if not self.server.release.wait(8):
            raise TimeoutError("storage gate timed out")

    def do_PUT(self):
        body = self.rfile.read(int(self.headers["Content-Length"]))
        self.wait_for_release()
        self.server.objects[self.path] = body
        self.reply()

    def do_GET(self):
        self.wait_for_release()
        self.reply(body=self.server.objects[self.path])

    def do_DELETE(self):
        self.server.objects.pop(self.path, None)
        self.server.deleted.set()
        self.reply(204)


class SlowStorage(unittest.TestCase):
    def setUp(self):
        self.bucket = Bucket()
        self.addCleanup(self.bucket.server_close)
        Thread(target=self.bucket.serve_forever, daemon=True).start()
        self.addCleanup(self.bucket.shutdown)
        directory = tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        token = secrets.token_hex(32)
        server = subprocess.Popen(
            [binary],
            stderr=subprocess.PIPE,
            text=True,
            env={
                "DATABASE_URL": f"sqlite://{directory.name}/board.sqlite3",
                "BOARD_MIGRATE": "true",
                "BOARD_BIND": "127.0.0.1:0",
                "BOARD_ADMIN_TOKEN": token,
                "BOARD_S3_ENDPOINT": f"http://127.0.0.1:{self.bucket.server_port}",
                "BOARD_S3_BUCKET": "fixture",
                "BOARD_S3_REGION": "local",
                "BOARD_S3_ACCESS_KEY_ID": "local",
                "BOARD_S3_SECRET_ACCESS_KEY": "local",
            },
        )
        self.addCleanup(server.stderr.close)
        self.addCleanup(server.wait, timeout=5)
        self.addCleanup(server.terminate)
        address = server.stderr.readline().strip()
        self.assertTrue(address.startswith("Listening on http://127.0.0.1:"), address)
        self.owner = Client(urlsplit(address.split()[-1]).port, token).provision("Lab")
        self.channel = (
            "/channels/" + self.owner.api("/channels", {"name": "files"})["id"]
        )
        self.other = "/channels/" + self.owner.api("/channels", {"name": "chat"})["id"]
        self.data = b"evidence"
        self.file = "/artifacts/" + reserve(self.owner, self.channel, "note", self.data)
        self.workers = ThreadPoolExecutor(2)
        self.addCleanup(self.workers.shutdown)

    @contextmanager
    def paused(self, action, *args, **kwargs):
        self.bucket.blocked.clear()
        self.bucket.release.clear()
        request = self.workers.submit(action, *args, **kwargs)
        try:
            self.assertTrue(self.bucket.blocked.wait(4), "missing S3 request")
            yield
        finally:
            self.bucket.release.set()
        request.result(timeout=4)

    def test_writer_available_during_put_and_finalize(self):
        for action, payload in [
            (self.file + "/content", self.data),
            (self.file + "/finalize", {}),
        ]:
            method = "PUT" if isinstance(payload, bytes) else "POST"
            with self.paused(self.owner.api, action, payload, method=method):
                result = self.workers.submit(
                    self.owner.api, self.other + "/messages", {"body": "concurrent"}
                ).result(timeout=4)
                self.assertEqual(result["body"], "concurrent")
        self.assertEqual(self.owner.api(self.file)["status"], "ready")

    def test_delete_while_put_in_flight(self):
        with self.paused(
            self.owner.api,
            self.file + "/content",
            self.data,
            method="PUT",
            status=(404,),
        ):
            deletion = self.workers.submit(
                self.owner.api,
                self.channel,
                {"confirm_name": "files", "expected_cursor": 1},
                method="DELETE",
            ).result(timeout=4)
            self.assertEqual(deletion["files_queued"], 1)
            self.assertFalse(self.bucket.deleted.is_set())
        self.assertTrue(self.bucket.deleted.wait(4), "S3 deletion did not run")
        self.assertEqual(self.bucket.objects, {})


if __name__ == "__main__":
    binary = Path(sys.argv.pop(1)).resolve()
    unittest.main(verbosity=2)
