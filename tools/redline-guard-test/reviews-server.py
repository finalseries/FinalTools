#!/usr/bin/env python3
"""A stand-in for the GitHub reviews API, for run.sh.

Serves GET /repos/<owner>/<repo>/pulls/<n>/reviews?per_page=<k>&page=<p> from a JSON
file holding the whole list, one page at a time, like GitHub does. Every other path
is 404. A request without a bearer token is 401.

    reviews-server.py --reviews FILE --mode FILE --port-file FILE --log FILE

Binds a free port on 127.0.0.1 and writes it to --port-file. Appends one line per
request to --log. Both --reviews and --mode are read again for every request, so one
server serves every case. The mode file holds ok, error (answers 500) or garbage
(answers 200 with text that is not JSON).
"""
import argparse
import json
import re
import sys
from http.server import BaseHTTPRequestHandler, HTTPServer
from urllib.parse import parse_qs, urlsplit

PATH = re.compile(r"^/repos/[^/]+/[^/]+/pulls/[1-9][0-9]*/reviews$")


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--reviews", required=True)
    ap.add_argument("--mode", required=True)
    ap.add_argument("--port-file", required=True)
    ap.add_argument("--log", required=True)
    args = ap.parse_args()

    def read(path, loader):
        with open(path, encoding="utf-8") as f:
            return loader(f)

    class Handler(BaseHTTPRequestHandler):
        def log_message(self, fmt, *a):  # quiet
            pass

        def _send(self, code, body):
            data = body.encode("utf-8")
            self.send_response(code)
            self.send_header("Content-Type", "application/json")
            self.send_header("Content-Length", str(len(data)))
            self.end_headers()
            self.wfile.write(data)

        def do_GET(self):
            url = urlsplit(self.path)
            with open(args.log, "a", encoding="utf-8") as log:
                log.write(self.path + "\n")
            if not self.headers.get("Authorization", "").startswith("Bearer "):
                return self._send(401, '{"message":"Requires authentication"}')
            if not PATH.match(url.path):
                return self._send(404, '{"message":"Not Found"}')
            mode = read(args.mode, lambda f: f.read().strip())
            if mode == "error":
                return self._send(500, '{"message":"boom"}')
            if mode == "garbage":
                return self._send(200, "<html>not json</html>")
            if mode != "ok":
                return self._send(500, '{"message":"unknown mode in the mode file"}')
            reviews = read(args.reviews, json.load)
            q = parse_qs(url.query)
            per_page = min(int(q.get("per_page", ["30"])[0]), 100)
            page = int(q.get("page", ["1"])[0])
            start = (page - 1) * per_page
            self._send(200, json.dumps(reviews[start:start + per_page]))

    srv = HTTPServer(("127.0.0.1", 0), Handler)
    with open(args.port_file, "w", encoding="utf-8") as f:
        f.write(str(srv.server_address[1]))
    try:
        srv.serve_forever()
    except KeyboardInterrupt:
        pass
    return 0


if __name__ == "__main__":
    sys.exit(main())
