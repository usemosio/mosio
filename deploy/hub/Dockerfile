# The Hub as a container: the render image (deploy/cloudrun/Dockerfile: mosio, the pinned Chromium, FFmpeg and fonts)
# serving `mosio remote serve --hub` on port 7878, with the project stores and access.json on a volume at /data.
# Renders run inside this container (one at a time); see README.md for the Cloud Run executor instead.
ARG BASE=mosio-render:latest
FROM ${BASE}
ENTRYPOINT []
EXPOSE 7878
# the Hub renders other people's projects: keep the Chromium sandbox on (it is off by default in mosio)
ENV MOSIO_SANDBOX=1 MOSIO_HUB_RENDER_WORKERS=1 MOSIO_WORKERS=3
CMD ["sh", "-c", "exec mosio remote serve /data/root --hub --listen 0.0.0.0:7878"]
