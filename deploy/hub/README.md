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
dokku nginx:set $APP client-max-body-size 9g
dokku nginx:set $APP proxy-read-timeout 1800s
dokku git:from-image $APP dokku/my-hub:<tag>
dokku letsencrypt:set $APP email you@example.com && dokku letsencrypt:enable $APP
```

`--cpus` and `--memory` keep renders from starving other apps on a shared host. Tokens are managed afterwards with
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
