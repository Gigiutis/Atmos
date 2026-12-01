"""Local web form and persistent alert limits."""

import json
import secrets
from http.server import BaseHTTPRequestHandler
from pathlib import Path
from threading import Lock
from urllib.parse import parse_qs

FIELDS = ("temp_min", "temp_max", "rh_min", "rh_max")
DEFAULTS = (25.0, 33.0, 30.0, 65.0)
SETTINGS_PORT = 8766


def validate(values):
    low_t, high_t, low_rh, high_rh = map(float, values)
    if not (-40 <= low_t < high_t <= 85 and 0 <= low_rh < high_rh <= 100):
        raise ValueError("Enter a minimum below each maximum, within the displayed limits.")
    limits = (low_t, high_t, low_rh, high_rh)
    if any(value != round(value, 1) for value in limits):
        raise ValueError("Use at most one decimal place.")
    return limits


class Settings:
    def __init__(self, path):
        self.path = Path(path)
        self.lock = Lock()
        try:
            self.limits = validate(json.loads(self.path.read_text(encoding="utf-8")))
        except FileNotFoundError:
            self.limits = DEFAULTS

    def read(self):
        with self.lock:
            return self.limits

    def save(self, limits):
        with self.lock:
            temporary = self.path.with_suffix(".tmp")
            temporary.write_text(json.dumps(limits) + "\n", encoding="utf-8")
            temporary.replace(self.path)
            self.limits = limits


def settings_handler(settings):
    token = secrets.token_urlsafe(24)
    template = Path(__file__).with_name("settings.html").read_text(encoding="utf-8")
    host = f"127.0.0.1:{SETTINGS_PORT}"

    class Page(BaseHTTPRequestHandler):
        timeout = 5

        def show(self, status=200, message=""):
            values = dict(zip(FIELDS, settings.read()))
            values.update(token=token, message=message)
            html = template
            for name, value in values.items():
                html = html.replace("{{" + name + "}}", str(value))
            body = html.encode()
            self.send_response(status)
            self.send_header("Content-Type", "text/html; charset=utf-8")
            self.send_header("Content-Length", str(len(body)))
            self.send_header("Cache-Control", "no-store")
            self.end_headers()
            self.wfile.write(body)

        def do_GET(self):
            if self.headers.get("Host") != host or self.path != "/":
                self.send_error(404)
                return
            self.show()

        def do_POST(self):
            if self.headers.get("Host") != host or self.path != "/":
                self.send_error(404)
                return
            try:
                length = int(self.headers.get("Content-Length", "0"))
                if not 1 <= length <= 512:
                    raise ValueError
                form = parse_qs(self.rfile.read(length).decode(), max_num_fields=5)
                if not secrets.compare_digest(form["token"][0], token):
                    self.send_error(403)
                    return
                limits = validate([form[name][0] for name in FIELDS])
            except (ValueError, KeyError, TypeError):
                self.show(400, "Enter valid limits. Each minimum must be below its maximum.")
                return
            try:
                settings.save(limits)
            except OSError:
                self.show(500, "Could not save the settings. Check that the relay folder is writable.")
                return
            self.show(message="Saved. The Pico checks for changes every 10 seconds.")

    return Page
