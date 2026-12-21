# Studio remote mode (behind a TLS reverse proxy)

By default the Studio host, the SDK bridge of every open project and every preview origin listen on `127.0.0.1` and
check the loopback `Host`. **Remote mode** lets you serve Studio on a domain behind a TLS reverse proxy (Caddy, nginx,
Traefik, a cloud load balancer). It is off unless you pass the flags below; without them nothing changes.

Remote mode is a deployment aid, not a multi-user product: one role, one Studio process, and **no login of its own**
(the login of the old Node host was removed). **Put an IP allowlist or an SSO gateway in front of every name it uses (the
Studio name and all preview names); this is required, not optional** (see "What is protected by what"). The host
itself is `mosio studio -- <flags>`, part of the `mosio` binary.

## Recommended setup

- Studio on `studio.example.com`, previews on a **separate registrable domain**, for example `*.example-preview.net`:
  `--public-url https://studio.example.com --public-subdomain-pattern 'p{port}.example-preview.net'`.
  Preview documents are untrusted code. On their own domain they are a different *site* from Studio (no sibling-subdomain
  cookie tricks, and the browser can isolate them in their own process, as it does on loopback).
- A **wildcard certificate** (DNS-01) for the preview domain. Each scene document gets a fresh name (`p<Q>-1`, `p<Q>-2`, ...),
  so per-name certificates would be requested without bound. Do **not** use on-demand TLS for the preview names: a
  certificate is requested at TLS handshake time, before any allowlist runs, so anyone could make the proxy exhaust the
  CA's issuance limit for the domain (and then renewals fail too).
- Run the container as an unprivileged user with only the data directory mounted, and keep `--allow-core-override` off.

## Flags

```sh
mosio studio -- \
  --no-login \
  --public-url https://studio.example.com \
  --public-subdomain-pattern 'p{port}.example-preview.net' \
  --bind 0.0.0.0 --port-range 4311-4330 \
  --port 4310 --workspace /data/workspace --state /data/state
```

| Flag (env) | Meaning |
|---|---|
| `--public-url` (`STUDIO_PUBLIC_URL`) | The origin of the Studio page, no path. The Host check accepts exactly this host (plus `:port` when it is not the scheme default); API and agent Origin checks use this origin. Must be `https` (see `--insecure-http`). |
| `--public-subdomain-pattern` (`STUDIO_PUBLIC_SUBDOMAIN_PATTERN`) | One host name per extra server. Contains `{port}` once, at the end of a label: `p{port}.example-preview.net`. A pattern under the Studio domain works but the host prints a warning: previews then share a site with Studio. |
| `--no-login` (`STUDIO_NO_LOGIN=1`) | Required in remote mode: the host has no login, a gateway in front guards every name. Prints a `LOGIN DISABLED` warning. See "Without a login". `--auth-secret-file` is an error (the login was removed). |
| `--trusted-proxy` | Accepted and ignored with a warning (it only fed the removed login backoff). |
| `--bind` | Listen address for all servers. Default `127.0.0.1`; use `0.0.0.0` in a container. |
| `--port-range` | Ports the bridges and preview origins may use, default `4311-4330`. It must not contain `--port` or the agent host's port. Each open project uses two ports (bridge and preview origin), so `4311-4330` serves ten projects; opening one more fails with `E_NO_PORT`. |
| `--insecure-http` | Allow a plain `http` public URL. Only `localhost` and `*.localhost` need no override. Tests only. |

`--public-url` and `--public-subdomain-pattern` go together; every other remote flag is only valid with them (a stray
`--bind 0.0.0.0` alone exits with an error instead of opening a port). The host prints one JSON line without the token
(`{"ok":true,"url":...,"remote":true,"listen":...}`).

## Names and routing

| Server | Listens on | Public name | Answers to Host |
|---|---|---|---|
| Studio page, API, Agent panel | `--port` (4310) | `studio.example.com` | exactly `studio.example.com` |
| Bridge of a project (WebSocket `/rpc`, `/files`, `/media`) | first free port `P` of the range | `p<P>.example-preview.net` | exactly that name |
| Preview origin of a project | next free port `Q` | `p<Q>.example-preview.net` | that name, and one extra name per scene document: `p<Q>-<n>.example-preview.net` (n = 1, 2, ...) |

The proxy forwards **the original Host unchanged** (the servers check it) and routes by the port in the first label:
`p<P>` and `p<P>-<n>` go to port `P`. Nothing outside the range is routed.

The page then receives `wss://p<P>.example-preview.net/rpc` and `https://p<Q>-<n>.example-preview.net/...` URLs. Loopback
Host values are refused in remote mode (a container health check must send the public Host:
`curl -H 'Host: studio.example.com' http://127.0.0.1:4310/__studio/health`).

Malformed request targets (`GET // HTTP/1.1` and similar) get `400` on every server, in local mode too.

## Without a login

The page, its per-process API token, the API and the Agent panel are served to **every request that reaches the Studio
name**. The gateway is the only thing between the internet and host-level power. The Host check (exactly the public
name), the Origin check (exactly the public origin, `Sec-Fetch-Site` same-origin) and the API token stay in force.
`/__studio/login` and `/__studio/logout` do not exist (`404`). The JSON ready line says `"login":false`.

### What is protected by what

- **Anyone who reaches the Studio name has host-level power.** Through the API they can open any directory the Studio process can read,
  create projects in the workspace, and change settings (the Core binary only with `--allow-core-override`; keep that off).
  Run the process as an unprivileged user that can see only `/data`.
- **Preview and bridge names are separate sites.** Scene documents run untrusted code there. A preview origin serves only files its project declares (scene
  sources, `shared`, `assets`, pinned libraries), GET only, with a restrictive CSP, `Cross-Origin-Resource-Policy:
  same-origin` and `frame-ancestors` set to the Studio origin; anyone who can reach that name can read those files. The
  bridge WebSocket needs its per-project token (given only to the Studio page) plus an allowed Origin, but a non-browser
  client sends no Origin, so the token is then the only factor. `/files/<uuid>` and `/media/<token>/...` are capability URLs.
  **Therefore the IP allowlist or SSO gateway must cover the preview domain too.**
- **Same domain for previews (not recommended).** Sibling subdomains are the same site: a scene document can set cookies
  for the parent domain (a cookie bomb makes Studio answer 431 until cookies are cleared), and `SameSite=Strict` does not
  separate them. Studio still refuses `Sec-Fetch-Site: same-site` requests, checks the exact Origin and needs the token
  header, but use a separate domain and the problem does not arise. Previews also get `Origin-Agent-Cluster: ?1` and the
  Player's watchdog handles a hung composition, but process isolation is only guaranteed for separate sites. Full Chromium
  (not `chrome-headless-shell`) is still required.

The gateway is **required**: it must cover the Studio name **and** every preview name (`*.example-preview.net`), deny by
default, and be the only route to ports 4310-4330 (do not publish them on the host). If it can be bypassed (a second DNS
name, a direct IP, a forgotten port mapping), do not run remote mode.

## Vite dev server in front of a remote host

For UI work against a remote-mode host, the TLS proxy can route the public Studio name to the Vite dev server instead of
the host; Vite serves the page and forwards `/__studio` (API, Agent panel and its WebSocket) to the host.

```sh
# the host: remote mode as above, with a fixed token so the dev server can inject it
node apps/studio/dist-host/studio-host.mjs --public-url https://studio.example.com \
  --public-subdomain-pattern 'p{port}.example-preview.net' --no-login --token "$TOKEN"
# the dev server: keep the public Host on the way to the host
STUDIO_DEV_PUBLIC_HOST=studio.example.com STUDIO_TOKEN="$TOKEN" npm run dev -w @mosio/studio
```

- The dev proxy must **keep the original Host** (`changeOrigin: false`). The remote host answers only to
  `studio.example.com`; a proxy that rewrites Host to `127.0.0.1:4310` gets `421` on every request. Setting
  `STUDIO_DEV_PUBLIC_HOST` does this in `apps/studio/vite.config.ts` and also lets Vite accept that Host. Without it, the
  proxy rewrites Host to the host's loopback address, which is what a local-mode host needs.
- Point the TLS proxy's Studio site at the dev server (`reverse_proxy 127.0.0.1:5174`); the preview names still go to the
  host's port range.
- The dev server hands the token to whoever loads the page, so the gateway is what
  protects the API.

## Caddy

Studio and the bridges run in one container `studio`; the proxy reaches them on its network. Wildcard certificates need a
Caddy build with your DNS provider's module.

```caddyfile
{
    # when this proxy itself sits behind a CDN or load balancer, make remote_ip/client_ip the real client:
    # servers {
    #     trusted_proxies static <cdn cidrs>
    #     client_ip_headers X-Forwarded-For
    # }
}

(guard) {
    @blocked not client_ip 203.0.113.10 198.51.100.0/24
    handle @blocked {
        respond "Forbidden" 403
    }
}

studio.example.com {
    import guard
    reverse_proxy studio:4310
}

# previews: the separate domain, one wildcard certificate (DNS-01)
*.example-preview.net {
    tls {
        dns <your-dns-provider> {env.DNS_API_TOKEN}
    }
    import guard
    @port header_regexp sub Host ^p(43(?:1[1-9]|2[0-9]|30))(?:-[0-9]+)?\.example-preview\.net$
    handle @port {
        reverse_proxy studio:{re.sub.1}
    }
    handle {
        respond "Not found" 404
    }
}
```

The regex is the range `4311-4330` written out; change both together. `reverse_proxy` keeps the original Host and
upgrades WebSockets without further settings. `guard` runs before anything is proxied; TLS itself is not guarded, which
is fine with wildcard certificates (no certificate is issued on demand).

If you must keep previews under the Studio domain, use `*.studio.example.com` with the same pattern
(`--public-subdomain-pattern 'p{port}.studio.example.com'`) and a wildcard certificate for it; still no on-demand TLS.

### Container

```sh
docker run -d --name studio --network proxy --user 10001 \
  -v studio-data:/data \
  mosio-studio mosio studio -- --no-login --port 4310 --bind 0.0.0.0 --port-range 4311-4330 \
    --public-url https://studio.example.com --public-subdomain-pattern 'p{port}.example-preview.net' \
    --workspace /data/workspace --state /data/state
```

Do not publish ports 4310-4330 on the host: only the proxy should reach them. If you do, firewall them to the proxy.

## nginx (sketch)

```nginx
map $http_upgrade $connection_upgrade { default upgrade; "" close; }
map $http_host $studio_port {
    default "";
    "~^p(?<p>43(?:1[1-9]|2[0-9]|30))(?:-\d+)?\.example-preview\.net$" $p;
}
geo $allowed { default 0; 203.0.113.10/32 1; 198.51.100.0/24 1; }

# anything else (unknown SNI / Host) is refused
server { listen 443 ssl default_server; ssl_reject_handshake on; }

server {
    listen 443 ssl;
    server_name studio.example.com;
    ssl_certificate     /etc/ssl/studio.pem;
    ssl_certificate_key /etc/ssl/studio.key;
    if ($allowed = 0) { return 403; }
    location / {
        proxy_pass http://studio:4310;
        proxy_set_header Host $http_host;
        proxy_set_header X-Forwarded-For $remote_addr;   # overwrite, never append a client-supplied value
        proxy_http_version 1.1;
        proxy_set_header Upgrade $http_upgrade;
        proxy_set_header Connection $connection_upgrade;
        proxy_read_timeout 1h;                           # idle WebSockets
    }
}
server {
    listen 443 ssl;
    server_name *.example-preview.net;
    ssl_certificate     /etc/ssl/preview-wildcard.pem;
    ssl_certificate_key /etc/ssl/preview-wildcard.key;
    resolver 127.0.0.11;                                 # Docker's resolver; needed because proxy_pass uses a variable
    if ($allowed = 0) { return 403; }
    if ($studio_port = "") { return 404; }
    location / {
        proxy_pass http://studio:$studio_port;
        proxy_set_header Host $http_host;
        proxy_http_version 1.1;
        proxy_set_header Upgrade $http_upgrade;
        proxy_set_header Connection $connection_upgrade;
        proxy_read_timeout 1h;
    }
}
```

## Verifying

- `curl -si https://studio.example.com/__studio/health` answers `200`; a request with a foreign `Host` is refused with `421`.
- The Network panel shows the project WebSocket on `wss://p<port>.example-preview.net/rpc` and the scene documents on
  `https://p<port>-<n>.example-preview.net/`, never on `127.0.0.1`.
- `curl -si --request-target // https://studio.example.com/` is answered `400` and the host keeps running.
- The Rust host's unit tests cover the host checks, URL emission and malformed targets, and a Playwright run behind a
  local reverse proxy (`playwright.studio-remote.config.ts`, `apps/studio/e2e-remote/`) covers the whole flow.
