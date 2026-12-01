"""Forward authenticated Atmos alerts from the local network to ntfy."""

import argparse
import hmac
import os
import re
import struct
from pathlib import Path
from threading import Thread
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from urllib.error import URLError
from urllib.request import Request, urlopen


from settings import SETTINGS_PORT, Settings, settings_handler


def handler(relay_token, topic_url, ntfy_token, settings):
    class Relay(BaseHTTPRequestHandler):
        timeout = 5

        def log_request(self, code="-", size="-"):
            if not (self.command == "GET" and self.path == "/settings" and code == 200):
                super().log_request(code, size)

        def authorized(self):
            key = self.headers.get("X-Atmos-Key", "").encode()
            if not hmac.compare_digest(key, relay_token.encode()):
                self.send_error(403)
                return False
            return True

        def do_GET(self):
            if self.path != "/settings":
                self.send_error(404)
                return
            if not self.authorized():
                return
            body = struct.pack("<4h", *(round(value * 10) for value in settings.read()))
            self.send_response(200)
            self.send_header("Content-Type", "application/octet-stream")
            self.send_header("Content-Length", str(len(body)))
            self.end_headers()
            self.wfile.write(body)

        def do_POST(self):
            if self.path != "/alert":
                self.send_error(404)
                return
            if not self.authorized():
                return
            try:
                length = int(self.headers.get("Content-Length", "0"))
            except ValueError:
                length = 0
            if not 1 <= length <= 128:
                self.send_error(400)
                return
            try:
                message = self.rfile.read(length)
                if len(message) != length:
                    self.send_error(400)
                    return
                request = Request(
                    topic_url,
                    data=message,
                    headers={"Title": "Atmos", "Content-Type": "text/plain"},
                    method="POST",
                )
                if ntfy_token:
                    request.add_header("Authorization", f"Bearer {ntfy_token}")
                with urlopen(request, timeout=4) as response:
                    if not 200 <= response.status < 300:
                        self.send_error(502)
                        return
            except (URLError, OSError):
                self.send_error(502)
                return
            self.send_response(204)
            self.end_headers()

    return Relay


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--bind", required=True, help="Windows PC's Wi-Fi IPv4 address")
    args = parser.parse_args()
    token = os.environ.get("ATMOS_RELAY_TOKEN", "")
    topic = os.environ.get("ATMOS_NTFY_TOPIC", "")
    if not re.fullmatch(r"[A-Za-z0-9]{16,64}", token):
        parser.error("Set ATMOS_RELAY_TOKEN to 16–64 alphanumeric characters")
    if not re.fullmatch(r"[A-Za-z0-9_-]{1,64}", topic):
        parser.error("Set ATMOS_NTFY_TOPIC to the topic name you subscribed to")
    url = "https://ntfy.sh/" + topic
    settings = Settings(Path(__file__).with_name("atmos-settings.json"))
    relay = handler(token, url, os.environ.get("ATMOS_NTFY_TOKEN"), settings)
    with (
        ThreadingHTTPServer((args.bind, 8765), relay) as server,
        ThreadingHTTPServer(("127.0.0.1", SETTINGS_PORT), settings_handler(settings)) as page,
    ):
        thread = Thread(target=page.serve_forever, daemon=True)
        thread.start()
        print(f"Atmos relay listening on {args.bind}:8765")
        print(f"Alert settings: http://127.0.0.1:{SETTINGS_PORT}/")
        try:
            server.serve_forever()
        finally:
            page.shutdown()
            thread.join()



if __name__ == "__main__":
    main()
