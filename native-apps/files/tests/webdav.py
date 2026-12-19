"""Serve one disposable folder and file to GNOME's WebDAV backend."""

from http.server import BaseHTTPRequestHandler, HTTPServer

PAYLOAD = b"ALPHA Files WebDAV fixture\n"


class Fixture(BaseHTTPRequestHandler):
    def reply(self, status, content=b"", content_type="text/plain"):
        self.send_response(status)
        self.send_header("DAV", "1")
        self.send_header("Content-Type", content_type)
        self.send_header("Content-Length", str(len(content)))
        self.end_headers()
        if self.command != "HEAD":
            self.wfile.write(content)

    def do_OPTIONS(self):
        self.reply(200)

    def do_GET(self):
        if self.path == "/shared/fixture.txt":
            self.reply(200, PAYLOAD)
        elif self.path in ("/", "/shared", "/shared/"):
            self.reply(200)
        else:
            self.reply(404)

    do_HEAD = do_GET

    def do_PROPFIND(self):
        self.rfile.read(int(self.headers.get("Content-Length", "0")))
        if self.path not in ("/", "/shared", "/shared/", "/shared/fixture.txt"):
            self.reply(404)
            return
        if self.path == "/shared/fixture.txt":
            paths = [(self.path, False)]
        else:
            path = self.path.rstrip("/") + "/"
            paths = [(path, True)]
            if self.headers.get("Depth") != "0":
                paths.append(("/shared/", True) if path == "/" else ("/shared/fixture.txt", False))
        entries = []
        for path, directory in paths:
            resource = "<d:collection/>" if directory else ""
            size = 0 if directory else len(PAYLOAD)
            entries.append(f"""<d:response><d:href>{path}</d:href><d:propstat><d:prop>
                <d:resourcetype>{resource}</d:resourcetype>
                <d:getcontentlength>{size}</d:getcontentlength>
                <d:getcontenttype>text/plain</d:getcontenttype>
                </d:prop><d:status>HTTP/1.1 200 OK</d:status></d:propstat></d:response>""")
        document = f'<d:multistatus xmlns:d="DAV:">{"".join(entries)}</d:multistatus>'
        self.reply(207, document.encode(), "application/xml; charset=utf-8")

    def log_message(self, *args):
        pass


with HTTPServer(("127.0.0.1", 0), Fixture) as server:
    print(f"dav://127.0.0.1:{server.server_port}/shared/", flush=True)
    server.serve_forever()
