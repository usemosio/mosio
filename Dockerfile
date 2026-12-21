# Reproducible Mosio environment (outside any sandbox service).
#   docker build -t mosio .
#   docker run --rm -it -v "$PWD:/src" -w /src mosio scripts/acceptance/toolchain.sh
# Versions come from toolchain.lock.json; bootstrap.sh fails if a pinned version is unavailable.
FROM debian:trixie-slim
ENV DEBIAN_FRONTEND=noninteractive MOSIO_HOME=/opt/mosio
RUN apt-get update -qq && apt-get install -y -qq --no-install-recommends jq ca-certificates curl && rm -rf /var/lib/apt/lists/*
COPY toolchain.lock.json rust-toolchain.toml /tmp/mosio/
COPY scripts/bootstrap.sh /tmp/mosio/scripts/bootstrap.sh
RUN /tmp/mosio/scripts/bootstrap.sh && rm -rf /var/lib/apt/lists/* /opt/mosio/downloads
ENV PATH=/root/.cargo/bin:$PATH
