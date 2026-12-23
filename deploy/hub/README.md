# Hosting a Hub on a Docker host (Dokku)

The Hub (`mosio remote serve ROOT --hub`) keeps project stores on a local disk (file locks make the ref
compare-and-swap safe), so it runs as one container with a persistent volume. A Dokku host gives it a domain, TLS
(Let's Encrypt) and restarts.

```text
client ── HTTPS ──> nginx (Dokku, Let's Encrypt) ──> container: mosio remote serve /data/root --hub (port 7878)
                                                        └── renders in the container, or on Cloud Run (executor)
volume: /var/lib/dokku/data/storage/<app> ──> /data   (root/projects/..., root/renders/..., root/access.json)
```

## Steps

1. Build the render image (`deploy/cloudrun/Dockerfile`, or pull the one Cloud Build pushed) and this directory's
   `Dockerfile` on top of it: `docker build --build-arg BASE=<render image> -t dokku/my-hub:<tag> deploy/hub`.
2. The first `access.json`: `mosio remote hub-token DIR --user you --grant '*=admin'` writes it (only the token's hash);
   keep the printed token in your `~/.config/mosio/credentials.json` as `{"HOST": "TOKEN"}`.
3. On the host (as root):

```sh
APP=my-hub; DIR=/var/lib/dokku/data/storage/$APP
dokku apps:create $APP
mkdir -p $DIR/root && install -m 600 access.json $DIR/root/access.json && chown -R 10001:10001 $DIR && chmod 700 $DIR $DIR/root
dokku storage:mount $APP $DIR:/data
# Chromium keeps its sandbox on: inside Docker it needs user namespaces. Docker's default seccomp profile allows them
# only with CAP_SYS_ADMIN; `mosio internal seccomp-profile` writes the default profile plus clone/clone3/unshare/setns, nothing else
curl -fsSL https://raw.githubusercontent.com/moby/profiles/main/seccomp/default.json -o default.json
install -d /etc/docker/seccomp && mosio internal seccomp-profile default.json > /etc/docker/seccomp/mosio-chromium.json
dokku docker-options:add $APP deploy "--security-opt seccomp=/etc/docker/seccomp/mosio-chromium.json --security-opt no-new-privileges --cpus=4 --memory=6g --shm-size=1g"
dokku ports:set $APP http:80:7878
dokku domains:set $APP HOST
dokku nginx:set $APP client-max-body-size 300m
dokku nginx:set $APP proxy-read-timeout 60s
dokku git:from-image $APP dokku/my-hub:<tag>
dokku letsencrypt:set $APP email you@example.com && dokku letsencrypt:enable $APP
```

`--cpus` and `--memory` keep renders from starving other apps on a shared host.

### Big files and the proxy's timeout

No request to the Hub needs more than 60 s of `proxy-read-timeout`: renders are jobs (`202`, then polling), a streamed
upload (`PUT /sync/.../v1/uploads/{id}`) is hashed while it arrives so the answer leaves as soon as its last byte
lands, a `check` with `deep` goes in batches of 32 ids from current clients, and downloads stream. What still takes a
long time is the transfer of a big file itself. With storage set up (below) current clients send big files straight to
it; older clients (0.1.2 and before) still send the whole file in one request. Give that one path its own location,
with the old body size and request buffering off (so nginx streams the body to the Hub, and an interrupted upload
resumes):

```sh
mkdir -p /home/dokku/$APP/nginx.conf.d
cat > /home/dokku/$APP/nginx.conf.d/uploads.conf <<'CONF'
location ~ ^/sync/[^/]+/[^/]+/v1/uploads/[0-9a-f]+$ {
  client_max_body_size 9g;
  proxy_request_buffering off;
  proxy_read_timeout 60s;
  proxy_pass http://$APP-7878;
  proxy_set_header Host $http_host;
  proxy_set_header X-Forwarded-Proto $scheme;
}
CONF
chown dokku:dokku /home/dokku/$APP/nginx.conf.d/uploads.conf
dokku proxy:build-config $APP
```

`proxy_pass` names Dokku's upstream for the app (`<app>-<port>`, see `/home/dokku/$APP/nginx.conf`). The Hub logs one JSON
line per request on stderr (`route`, `status`, `in`, `out`, `ms`, `ua`; never tokens or project names;
`MOSIO_HUB_LOG=off` turns it off). Current clients send `User-Agent: mosio/<version>`, so `dokku logs $APP` shows when no
old client uses the uploads path any more and the location can go.

### Presigned uploads and downloads (optional)

With S3-compatible storage (Cloudflare R2, S3, MinIO) the Hub lists `presign` in `GET /v1/limits` `features`, and
current clients upload a big file straight to the storage through presigned URLs (one PUT up to 64 MiB, parts of 64 MiB
above that); the Hub then reads it back, checks it hashes to its id, stores it and deletes the uploaded copy. No request
to the Hub carries the file. Set on the app:

| Variable | |
|---|---|
| `MOSIO_HUB_S3_ENDPOINT` | `https://<account>.r2.cloudflarestorage.com` (path-style; `http://` only for `127.0.0.1`/`localhost`) |
| `MOSIO_HUB_S3_BUCKET` | the bucket |
| `MOSIO_HUB_S3_ACCESS_KEY_ID`, `MOSIO_HUB_S3_SECRET_ACCESS_KEY` | a key that may read, write and delete objects in it |
| `MOSIO_HUB_S3_REGION` | default `auto` (R2); the bucket's region on S3 |
| `MOSIO_HUB_S3_PREFIX` | default `hub/`; uploads land in `<prefix>incoming/`, kept copies in `<prefix>objects/` and `<prefix>renders/` |

Downloads go the other way. A file of at least `stream_min` (8 MiB) that came in this way is copied to
`<prefix>objects/<owner>/<project>/<id>` once checked (the Hub notes it under `ROOT/stored/`), and
`GET /v1/objects/blob/<id>` for it answers `302` to a presigned GET of that copy (one hour, `Cache-Control: no-store`);
the client keeps its `Range` and never sends its token to the storage. A finished render's video is uploaded to
`<prefix>renders/<render>/video.mp4`, and `/api/v1/renders/<render>/video` and `/v/<share>.mp4` redirect to it; the
review page then allows the storage's origin for the video, and the retention sweep deletes the copy with the render.
Whatever has no copy (files pushed before, small files, a copy or an upload that failed) is streamed by the Hub as
before. Clients 0.1.x follow the redirect too.

Without all four of the first variables nothing changes. Add a lifecycle rule on the bucket that deletes objects under
`<prefix>incoming/` after a day and aborts incomplete multipart uploads after a day: an upload that was never completed
is not cleaned up by the Hub. Do not put that rule on `objects/` or `renders/`: a copy that is gone while the Hub still
redirects to it makes those downloads fail. The storage must accept the client's `PUT` from anywhere (presigned URLs carry their own
permission; no CORS is needed, the CLI is not a browser). Check jobs are files in `ROOT/jobs/`. Tokens are managed afterwards with
`docker exec` into the container (`mosio remote hub-token /data/root ...`); the Hub re-reads `access.json` on change.

## Cloud accounts

Set `MOSIO_HUB_CLOUD_ISSUER=https://CLOUD/api/auth` on the Hub and deploy it again. Use the Cloud
OAuth issuer, including its `/api/auth` path. HTTPS is required. HTTP is allowed for `localhost` and
`127.0.0.1` in local development. The Hub checks workspace membership and consent through
`GET /api/auth/hub-access`. It caches each successful check for at most 60 seconds, up to token
expiry. Tokens issued with `mosio remote hub-token` keep their existing grants.

Sign in and choose the Cloud workspace you want to use. Pass the Hub's HTTPS origin explicitly to
allow the CLI to send your access token there. Use the resource advertised by Cloud, normally
`https://CLOUD/mcp`.

```sh
mosio login --issuer https://CLOUD/api/auth --hub https://HUB --resource https://CLOUD/mcp \
  --scope 'openid profile email offline_access videos:read videos:create'
mosio remote hub-me https://HUB
mosio remote add P origin https://HUB/sync/OWNER/PROJECT
mosio push P
```

Use the `owner` returned by `hub-me`. All members of the selected workspace share that owner and
the projects under it. A `videos:read` token can pull and read render status. A `videos:create`
token can also push and start renders. Cloud grants never permit force pushes or Hub administration.
Existing Hub namespaces stay addressable with their original Hub tokens. The Cloud owner derives
from the issuer and the workspace ID, so use a stable issuer URL to keep project URLs stable.

## Renders on Cloud Run instead

Set `MOSIO_HUB_RENDER_EXECUTOR="python3 /usr/local/share/mosio/hub-executor.py"` (copy `deploy/cloudrun/hub-executor.py`
into the image) and the variables in `docs/deploy/CLOUD-RUN.md#the-hubs-executor`. Off Google Cloud
the executor needs `MOSIO_RUN_ID_TOKEN` and `MOSIO_GCS_TOKEN` from a credential you rotate.

## Check

```sh
curl -s https://HOST/sync/x/y/v1/refs          # 401 E_REMOTE_AUTH: up, and refusing without a token
mosio remote add P origin https://HOST/sync/OWNER/PROJECT && mosio push P
curl -s -H "Authorization: Bearer $TOKEN" -X POST -d '{"revision":"REV"}' https://HOST/api/v1/projects/OWNER/PROJECT/renders
```
