# syntax=docker/dockerfile:1
#
# ATV Optimizer v1 (Shield-Optimizer.ps1) in a container.
#
# Ubuntu 24.04 + PowerShell 7 LTS + adb (from Ubuntu's `adb` package, which is
# multi-arch, so this image builds for linux/amd64 and linux/arm64 alike).
#
# Build:  docker build -t atv-optimizer .
# Run:    docker run -it --rm --network host -v atvopt-data:/data atv-optimizer
#
# See docs/DOCKER.md for details.

ARG BASE_IMAGE=ubuntu:24.04
FROM ${BASE_IMAGE}

ARG PWSH_VERSION=7.6.10
ARG TARGETARCH

ENV DEBIAN_FRONTEND=noninteractive \
    # Keep adb keys (~/.android) and snapshots on the /data volume so the TV
    # doesn't ask "Allow USB debugging?" again on every run.
    HOME=/data \
    POWERSHELL_TELEMETRY_OPTOUT=1 \
    POWERSHELL_UPDATECHECK=Off \
    DOTNET_CLI_TELEMETRY_OPTOUT=1 \
    # Own adb server port: with --network host, the default 5037 would reuse an adb
    # server already running on the host, with the host's keys instead of /data's.
    ANDROID_ADB_SERVER_PORT=5038 \
    TERM=xterm-256color \
    LANG=C.UTF-8 \
    LC_ALL=C.UTF-8

# adb       - talks to the TV (`adb pair` needs >= 30; Ubuntu 24.04 ships 34)
# iproute2  - `ip route`, used to auto-detect the LAN subnet for scanning
# procps    - `pkill`, used by the script to restart a wedged adb server
# libicu74, ca-certificates, curl - PowerShell runtime deps / download
RUN apt-get update \
 && apt-get install -y --no-install-recommends \
      adb iproute2 procps ca-certificates curl libicu74 less \
 && rm -rf /var/lib/apt/lists/*

RUN set -eux; \
    case "${TARGETARCH:-$(dpkg --print-architecture)}" in \
      amd64) arch=x64 ;; \
      arm64) arch=arm64 ;; \
      arm)   arch=arm32 ;; \
      *) echo "unsupported arch: ${TARGETARCH}" >&2; exit 1 ;; \
    esac; \
    curl -fsSL -o /tmp/pwsh.tar.gz \
      "https://github.com/PowerShell/PowerShell/releases/download/v${PWSH_VERSION}/powershell-${PWSH_VERSION}-linux-${arch}.tar.gz"; \
    mkdir -p /opt/microsoft/powershell/7; \
    tar -xzf /tmp/pwsh.tar.gz -C /opt/microsoft/powershell/7; \
    chmod +x /opt/microsoft/powershell/7/pwsh; \
    ln -s /opt/microsoft/powershell/7/pwsh /usr/local/bin/pwsh; \
    rm /tmp/pwsh.tar.gz; \
    pwsh -NoProfile -Command '$PSVersionTable.PSVersion.ToString()'; \
    adb version

WORKDIR /app
COPY Shield-Optimizer.ps1 /app/Shield-Optimizer.ps1
COPY docker/entrypoint.sh /usr/local/bin/atv-optimizer

# The script writes snapshots next to itself; point that at the volume.
RUN chmod +x /usr/local/bin/atv-optimizer \
 && ln -s /data/snapshots /app/snapshots

VOLUME ["/data"]
WORKDIR /data

ENTRYPOINT ["atv-optimizer"]
