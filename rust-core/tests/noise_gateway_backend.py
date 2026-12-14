#!/usr/bin/env python3
"""Loopback-only TLS stub to exercise the certificate-free mobile gateway in CI."""
import http.server
import json
import struct
import ssl
import sys
import time

class Handler(http.server.BaseHTTPRequestHandler):
    def log_message(self, *unused):
        pass

    def do_GET(self):
        if self.path == "/api/v1/video/fixture/live?stream=main&hevc=false":
            if self.headers.get("Authorization") != "Bearer " + "A"*43:
                self.send_error(403)
                return
            data=b"first-media-fragment"+bytes(range(256))*512
            self.send_response(200)
            self.send_header("Content-Type","video/mp4")
            self.send_header("Content-Length",str(len(data)))
            self.end_headers()
            self.wfile.write(data[:32768]);self.wfile.flush()
            time.sleep(3)
            self.wfile.write(data[32768:]);self.wfile.flush()
            return
        if self.path == "/api/v1/video/fixture/live-clip?stream=main&hevc=false":
            if self.headers.get("Authorization") != "Bearer " + "A"*43:
                self.send_error(401)
                return
            def box(name,payload):return struct.pack("!I",8+len(payload))+name+payload
            data=box(b"ftyp",b"isom0000")+box(b"moov",b"x")+box(b"mdat",bytes(range(256))*512)
            self.send_response(200)
            self.send_header("Content-Type","video/mp4")
            self.send_header("Content-Length",str(len(data)))
            self.end_headers();self.wfile.write(data);return
        if self.path != "/api/v1/health":
            self.send_error(404)
            return
        data = json.dumps({"status": "ok", "api_version": 1}, separators=(",", ":")).encode()
        self.send_response(200)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(data)))
        self.end_headers()
        self.wfile.write(data)

    def do_POST(self):
        if self.headers.get("X-Tuya-Request") != "1":
            self.send_error(403)
            return
        self.do_GET()

if __name__ == "__main__":
    server = http.server.HTTPServer(("127.0.0.1", 8080), Handler)
    context = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
    context.load_cert_chain(sys.argv[1], sys.argv[2])
    server.socket = context.wrap_socket(server.socket, server_side=True)
    server.serve_forever()
