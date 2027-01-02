import http.server, socket, sys, threading, time
socket.getfqdn = lambda *_: "localhost"
site, api = int(sys.argv[1]), int(sys.argv[2])
origin = f"http://localhost:{site}"
page = f"""<!doctype html><title>Site</title><script type="module">
const api = "http://localhost:{api}";
const said = [];
try {{
  await fetch(api + "/login", {{ method: "POST", credentials: "include", redirect: "follow" }}).then(async a => said.push(a.url, await a.text()));
  said.push(await (await fetch(api + "/me", {{ credentials: "include", headers: {{ "x-own": "1" }} }})).text());
  said.push(await new Promise((done, failed) => {{
    const live = new EventSource(api + "/events", {{ withCredentials: true }});
    live.onmessage = event => {{ live.close(); done(event.data); }};
    live.onerror = () => failed("no events");
  }}));
}} catch (error) {{ said.push("failed: " + error); }}
await fetch("/said", {{ method: "POST", body: location.origin + " " + said.join(" ") }});
</script>"""
class Handler(http.server.BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"
    def log_message(self, *_): pass
    def allowed(self):
        if self.headers["Origin"] != origin: return []
        return [("Access-Control-Allow-Origin", origin), ("Access-Control-Allow-Credentials", "true"), ("Access-Control-Allow-Headers", "x-own")]
    def answer(self, status, body=b"", more=()):
        self.send_response(status)
        for name, value in [*more, *self.allowed(), ("Content-Length", str(len(body)))]: self.send_header(name, value)
        self.end_headers()
        self.wfile.write(body)
    def do_OPTIONS(self): self.answer(204)
    def do_POST(self):
        body = self.rfile.read(int(self.headers["Content-Length"] or 0))
        if self.path == "/login":
            return self.answer(303, more=[("Set-Cookie", "session=secret; HttpOnly; SameSite=Lax; Path=/"), ("Location", f"http://localhost:{api}/welcome")])
        if self.path == "/said": open("said", "wb").write(body)
        self.answer(200, str(len(body)).encode())
    def do_GET(self):
        if self.headers["Upgrade"]:
            self.connection.sendall(b"HTTP/1.1 101 x\r\nConnection: Upgrade\r\nUpgrade: websocket\r\n\r\n")
            while data := self.connection.recv(1000): self.connection.sendall(data)
            self.close_connection = True
            return
        if self.path == "/events":
            self.send_response(200)
            for name, value in [("Content-Type", "text/event-stream"), *self.allowed()]: self.send_header(name, value)
            self.end_headers()
            for number in range(1000):
                self.wfile.write(f"data: event{number}\n\n".encode())
                time.sleep(0.1)
        if self.path == "/me":
            return self.answer(200, b"known" if "session=secret" in (self.headers["Cookie"] or "") else b"stranger")
        bodies = {"/": page.encode(), "/big": b"\7" * (32 << 20), "/welcome": b"welcome", "/who": sys.argv[3].encode()}
        self.answer(200, bodies.get(self.path, str(self.headers).encode()), [("Content-Type", "text/html")] if self.path == "/" else [])
# With the usual 5, many connections at once are dropped and only tried again after seconds.
http.server.ThreadingHTTPServer.request_queue_size = 128
servers = [http.server.ThreadingHTTPServer(("127.0.0.1", port), Handler) for port in (site, api)]
threading.Thread(target=servers[0].serve_forever, daemon=True).start()
servers[1].serve_forever()
