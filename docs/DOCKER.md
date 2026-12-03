# Running ATV Optimizer v1 in Docker

The [v1 PowerShell tool](LEGACY-V1.md) ships as a container image with PowerShell 7 LTS, `adb`
and everything the script needs. Nothing to install on the host but Docker. Images are built for
`linux/amd64` and `linux/arm64` (Raspberry Pi 4/5, Apple Silicon).

Set up wireless debugging on the TV first: see [Before you start](../README.md#before-you-start).

## Quick start

```bash
# Pull the published image (or build it yourself: see below)
docker pull ghcr.io/bmmiller/atv-optimizer:latest

docker run -it --rm --network host \
  -v atvopt-data:/data \
  ghcr.io/bmmiller/atv-optimizer:latest
```


- `-it` is required: the tool is an interactive terminal UI.
- `--network host` lets it auto-detect your subnet and scan the LAN for TVs.
- `-v atvopt-data:/data` keeps the adb key, so the TV's **"Allow debugging?"** prompt (tick
  *Always allow from this computer*) only shows up once, not every run.

## Build it yourself

```bash
git clone https://github.com/bmmiller/shield_optimizer
cd shield_optimizer
docker build -t atv-optimizer .
docker run -it --rm --network host -v atvopt-data:/data atv-optimizer
```

Or with Compose (keeps data in `./atvopt-data`):

```bash
docker compose build
docker compose run --rm atv-optimizer
```

Use `docker compose run`, not `up`: `up` doesn't attach an interactive terminal.

## Options

| Environment variable | Example | What it does |
|---|---|---|
| `ATVOPT_SUBNET` | `192.168.1` | Scan this /24 instead of auto-detecting (same as `-Subnet`) |
| `ATVOPT_CONNECT` | `192.168.1.50 192.168.1.51:5555` | `adb connect` these before the menu opens |

Script flags pass straight through:

```bash
docker run -it --rm --network host -v atvopt-data:/data atv-optimizer -Subnet 10.0.0 -LightMode
```

Other entry points:

```bash
docker run -it --rm --network host -v atvopt-data:/data atv-optimizer adb devices   # plain adb
docker run -it --rm --network host -v atvopt-data:/data atv-optimizer bash          # a shell
```

## What lives in `/data`

| Path | Contents |
|---|---|
| `/data/.android/` | adb key pair. Delete it and every TV asks to authorize again. The container runs its own adb server on port 5038, so an adb already running on the host (port 5037) is left alone |
| `/data/snapshots/` | Device snapshots the tool saves before changes, for restore |
| `/data/apks/` | Put APKs here to sideload; at the *APK Path* prompt enter `/data/apks/name.apk` |

With a named volume, copy APKs in with
`docker run --rm -v atvopt-data:/data -v "$PWD":/src alpine cp /src/app.apk /data/apks/`, or use a
bind mount (`-v "$PWD/atvopt-data:/data"`, which is what the Compose file does).

## macOS and Windows (Docker Desktop)

Docker Desktop runs containers in a VM, so `--network host` doesn't put the container on your LAN
the way it does on Linux. Outbound connections to the TV still work, so either:

- set the subnet: `docker run -it --rm -e ATVOPT_SUBNET=192.168.1 -v atvopt-data:/data atv-optimizer`
- or skip scanning and use **[C]onnect IP** / **[P]air Device (PIN)**, or `-e ATVOPT_CONNECT=<tv-ip>`

On those platforms, running the script natively with `pwsh` (see [LEGACY-V1.md](LEGACY-V1.md)) is
usually simpler.

## Troubleshooting

- **"ATV Optimizer is interactive: run the container with -it"**: add `-it`.
- **No devices found**: check *Wireless/Network debugging* is on, the TV and Docker host are on the
  same network, and try `ATVOPT_SUBNET` or *Connect IP*. Android 11+ Google TV devices need
  *Pair Device (PIN)* first.
- **TV keeps asking to allow debugging**: you're not keeping `/data` between runs; add the `-v`.
- **Stuck adb**: use *Rest[a]rt ADB* in the main menu.
