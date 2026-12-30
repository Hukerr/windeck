"""Disposable Sunshine HTTP contract. Never targets an installed host or writes to its files."""
import base64
import json
import os
from pathlib import Path
import shutil
import ssl
import subprocess
import tempfile
import threading
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer


class Fixture(BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"
    auth = ""
    apps = [{"name": "Existing", "cmd": "sensitive"}]
    clients = [{"uuid": "one", "name": "Other Deck", "enabled": False}]
    waiting = [{"id": "1" * 32, "name": "Deck", "address": "192.168.1.2"},
               {"id": "7" * 32, "name": "Outside", "address": "203.0.113.2"}]
    approvals = 0

    def handle(self):
        try:
            super().handle()
        except ConnectionResetError:
            # Schannel closes the test connection on a pin mismatch before HTTP.
            if getattr(self, "requestline", ""):
                raise

    def log_message(self, *_):
        pass

    def send(self, code, value):
        text = value if isinstance(value, str) else json.dumps(value)
        body = text.encode()
        self.send_response(code)
        if code == 307:
            self.send_header("Location", "/welcome")
        self.send_header("Content-Length", str(len(body)))
        self.send_header("Connection", "close")
        self.end_headers()
        self.wfile.write(body)

    def do_GET(self):
        if self.path == "/serverinfo" and self.server is info:
            return self.send(200, '<root status_code="200"><state>SUNSHINE_SERVER_FREE</state>'
                                  '<currentgame>0</currentgame></root>')
        assert self.server is api
        if not self.auth:
            return self.send(307, "")
        if self.headers.get("Authorization") != self.auth:
            return self.send(401, "")
        body = {
            "/api/config": {"status": True, "version": "2026.914.233613", "ignored": "sensitive"},
            "/api/csrf-token": {"csrf_token": "fixture-token"},
            "/api/pin": {"pairings": self.waiting},
            "/api/clients/list": {"named_certs": self.clients, "status": True},
            "/api/virtual-input/status": {"vigembus": {"installed": True, "version_compatible": True},
                                          "virtualhid": {"installed": True, "version_compatible": True}},
            "/api/virtual-input/license": {"licensed": False, "customer_email": "sensitive"},
            "/api/apps": {"env": {}, "apps": self.apps},
        }
        self.send(200, body[self.path])

    def do_POST(self):
        assert self.server is api
        assert self.headers.get("Content-Type") == "application/json"
        if self.auth:
            assert self.headers.get("Authorization") == self.auth
            assert self.headers.get("X-CSRF-Token") == "fixture-token"
        data = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        if self.path == "/api/password":
            assert data["newPassword"] and data["newPassword"] == data["confirmNewPassword"]
            if self.auth:
                assert self.auth == auth(data["currentUsername"], data["currentPassword"])
            Fixture.auth = auth(data["newUsername"], data["newPassword"])
        elif self.path == "/api/pin":
            assert data == {"pairing_id": "1" * 32, "pin": "0201", "name": "Deck"}
            self.waiting.pop(0)
            Fixture.approvals += 1
            self.clients.append({"uuid": "two", "name": data["name"], "enabled": True})
        elif self.path == "/api/clients/unpair":
            assert data == {"uuid": "one"}
            self.clients.pop(0)
        elif self.path == "/api/clients/unpair-all":
            assert len(self.clients) == 1
            self.clients.clear()
        elif self.path == "/api/apps":
            assert data["index"] == -1 and not data.get("elevated")
            self.apps.append(data)
        else:
            self.send(404, "")
            return
        self.send(200, {"status": True})


def auth(user, secret):
    return "Basic " + base64.b64encode((user + ":" + secret).encode()).decode()


def listeners():
    for _ in range(100):
        first = ThreadingHTTPServer(("127.0.0.1", 0), Fixture)
        try:
            return first, ThreadingHTTPServer(("127.0.0.1", first.server_port + 1), Fixture)
        except (OSError, OverflowError):
            first.server_close()
    raise RuntimeError("No temporary loopback ports")


if __name__ == "__main__":
    with tempfile.TemporaryDirectory(prefix="windeck-test-host-") as folder:
        root = Path(folder)
        (root / "fixture-only").touch()
        cert = root / "config/credentials/cacert.pem"
        cert.parent.mkdir(parents=True)
        key = root / "fixture.key"
        openssl = shutil.which("openssl") or r"C:\Program Files\Git\usr\bin\openssl.exe"
        subprocess.run([openssl, "req", "-x509", "-nodes", "-newkey", "rsa:2048", "-days", "1",
                        "-subj", "/CN=Temporary Local Fixture", "-keyout", key, "-out", cert],
                       check=True, stderr=subprocess.PIPE)
        context = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
        context.load_cert_chain(cert, key)
        info, api = listeners()
        with info, api:
            api.socket = context.wrap_socket(api.socket, server_side=True)
            for instance in (info, api):
                threading.Thread(target=instance.serve_forever, daemon=True).start()
            try:
                subprocess.run(["cargo", "test", "--locked", "--manifest-path", "src-tauri/Cargo.toml",
                                "--lib", "streaming::tests::isolated_management", "--", "--ignored", "--exact"],
                               env={**os.environ, "WINDECK_ISOLATED_TLS": folder,
                                    "WINDECK_ISOLATED_PORT": str(info.server_port)}, check=True)
                assert Fixture.approvals == 1 and len(Fixture.apps) == 3
            finally:
                api.shutdown()
                info.shutdown()
