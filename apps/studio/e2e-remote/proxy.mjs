// Test-only reverse proxy for the remote-mode e2e: what the Caddy site in docs/studio/REMOTE.md does, in plain Node.
//   <base>             -> Studio host (STUDIO_PORT)
//   p<port>[-<n>].<base> -> 127.0.0.1:<port> when <port> is inside the range
// The Host header is forwarded unchanged (the host checks use the public names). HTTP and WebSocket.
import { createServer, request } from "node:http";
import { connect } from "node:net";

const base = process.env.REMOTE_BASE ?? "studio.localhost";
const listenPort = Number(process.env.PROXY_PORT ?? 8443);
const studioPort = Number(process.env.STUDIO_PORT ?? 4310);
const [from, to] = (process.env.PORT_RANGE ?? "4311-4330").split("-").map(Number);
const re = new RegExp(`^p(\\d{1,5})(?:-\\d{1,9})?\\.${base.replace(/\./g, "\\.")}(?::\\d+)?$`);
const own = new RegExp(`^${base.replace(/\./g, "\\.")}(?::\\d+)?$`);

function target(host = "") {
  if (own.test(host)) return studioPort;
  const m = re.exec(host.toLowerCase());
  const p = m ? Number(m[1]) : 0;
  return p >= from && p <= to ? p : null;
}

const server = createServer((req, res) => {
  const port = target(req.headers.host);
  if (!port) return void res.writeHead(404).end("no route");
  const up = request({ host: "127.0.0.1", port, method: req.method, path: req.url, headers: req.headers }, (r) => {
    res.writeHead(r.statusCode ?? 502, r.headers);
    r.pipe(res);
  });
  up.on("error", () => res.headersSent || res.writeHead(502).end("bad gateway"));
  req.pipe(up);
});
server.on("upgrade", (req, socket, head) => {
  const port = target(req.headers.host);
  if (!port) return void socket.end("HTTP/1.1 404 Not Found\r\n\r\n");
  const up = connect(port, "127.0.0.1", () => {
    up.write(`${req.method} ${req.url} HTTP/1.1\r\n${req.rawHeaders.reduce((a, v, i) => a + (i % 2 ? `${v}\r\n` : `${v}: `), "")}\r\n`);
    up.write(head);
    socket.pipe(up).pipe(socket);
  });
  up.on("error", () => socket.destroy());
  socket.on("error", () => up.destroy());
});
server.listen(listenPort, "127.0.0.1", () => console.log(`proxy ${base}:${listenPort}`));
