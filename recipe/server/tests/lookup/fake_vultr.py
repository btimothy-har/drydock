"""The few calls of Vultr's API that the server recipe's plan and apply make, with a network
described "servers" in each region named on the command line. A server it made is kept in a file,
so that it is still there when this is started again."""

import json
import os
import re
import ssl
import sys
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

MADE = "/tmp/made.json"
NETWORKS = [{"id": f"net-{region}", "region": region, "description": "servers"} for region in sys.argv[1:]]


def made():
    if not os.path.exists(MADE):
        return {}
    with open(MADE) as file:
        return json.load(file)


def instance(body):
    # What the provider reads back of a private server; a field left out reads as a change.
    return {
        "id": "i-" + body["region"],
        "region": body["region"],
        "plan": body["plan"],
        "os_id": 1,
        "label": body["label"],
        "hostname": body["hostname"],
        "status": "active",
        "power_status": "running",
        "server_status": "ok",
        "features": [],
        "tags": [],
        "vpc_only": True,
        "main_ip": "0.0.0.0",
        "user_scheme": "root",
    }


class Vultr(BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def answer(self, code, body):
        data = json.dumps(body).encode()
        self.send_response(code)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(data)))
        self.end_headers()
        self.wfile.write(data)

    def do_GET(self):
        path = self.path.split("?")[0]
        meta = {"total": 1, "links": {"next": "", "prev": ""}}
        if path == "/v2/vpcs":
            return self.answer(200, {"vpcs": NETWORKS, "meta": meta})
        if path == "/v2/os":
            return self.answer(200, {"os": [{"id": 1, "name": "Example OS"}], "meta": meta})
        found = re.match(r"/v2/instances/([^/]+)(/.*)?$", path)
        if found and found[1] in made():
            body = made()[found[1]]
            if found[2] is None:
                return self.answer(200, {"instance": instance(body)})
            if found[2] == "/vpcs":
                on = [{"id": network} for network in body["attach_vpc"]]
                return self.answer(200, {"vpcs": on, "meta": meta})
            if found[2] == "/backup-schedule":
                return self.answer(200, {"backup_schedule": {"enabled": False}})
        print("unknown: GET", self.path, flush=True)
        self.answer(404, {"error": "unknown"})

    def do_POST(self):
        body = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        if self.path != "/v2/instances":
            print("unknown: POST", self.path, flush=True)
            return self.answer(404, {"error": "unknown"})
        # Read before the file is opened for writing, which empties it.
        servers = {**made(), "i-" + body["region"]: body}
        with open(MADE, "w") as file:
            json.dump(servers, file)
        print("server in", body["region"], "on", *body["attach_vpc"], flush=True)
        self.answer(202, {"instance": instance(body)})


context = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
context.load_cert_chain("/tmp/cert.pem", "/tmp/key.pem")
server = ThreadingHTTPServer(("127.0.0.1", 443), Vultr)
server.socket = context.wrap_socket(server.socket, server_side=True)
server.serve_forever()
