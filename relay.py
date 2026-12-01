"""Forward authenticated Atmos alerts from the local network to ntfy."""

import argparse
import hmac
import os
import re
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from urllib.error import URLError
from urllib.request import Request, urlopen


def handler(relay_token, topic_url, ntfy_token):
    class Relay(BaseHTTPRequestHandler):
        timeout = 5

        def do_POST(self):
            if self.path != "/alert":
                self.send_error(404)
                return
            key = self.headers.get("X-Atmos-Key", "").encode()
            if not hmac.compare_digest(key, relay_token.encode()):
                self.send_error(403)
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
    relay = handler(token, url, os.environ.get("ATMOS_NTFY_TOKEN"))
    with ThreadingHTTPServer((args.bind, 8765), relay) as server:
        print(f"Atmos relay listening on {args.bind}:8765")
        server.serve_forever()


if __name__ == "__main__":
    main()
