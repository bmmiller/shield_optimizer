# Running ATV Optimizer in Docker (web app)

The Docker image runs the ATV Optimizer desktop app as a **web app**: you open it in a browser on
any computer, phone or tablet, and the container does the work. It's the same interface and the
same Rust command layer as the desktop app (devices, health, debloat, optimize, launchers,
snapshots, sideloading, files, remote, shell). Only the window is replaced by a browser tab.

Images are built for `linux/amd64` and `linux/arm64` (Raspberry Pi 4/5, most NAS boxes).

Set up network or wireless debugging on the TV first: see
[Before you start](../README.md#before-you-start).

## Quick start (Docker Compose)

`docker-compose.yml`:

```yaml
services:
  atv-optimizer:
    image: ghcr.io/bmmiller/atv-optimizer:latest
    container_name: atv-optimizer
    restart: unless-stopped
    network_mode: host                 # find TVs on the LAN; see "Networking"
    environment:
      ATVOPT_PORT: "8080"              # the port the web UI listens on
      ATVOPT_PASSWORD: "change-me"     # require a password (recommended)
      TZ: "America/New_York"
    volumes:
      - ./atvopt-data:/data
```

```sh
docker compose up -d
```

Open `http://<docker-host>:8080`, sign in with the password, and use it like the
desktop app: **Scan LAN**, **Add by IP** or **Pair PIN**, then pick a TV. The first time, the TV
asks to allow debugging: tick **Always allow from this computer** and choose **Allow**. The key it
remembers lives in `./atvopt-data`, so keep that folder.

Update with `docker compose pull && docker compose up -d`.

## Without Compose

```sh
docker run -d --name atv-optimizer --restart unless-stopped \
  --network host \
  -e ATVOPT_PORT=8080 -e ATVOPT_PASSWORD=change-me \
  -v atvopt-data:/data \
  ghcr.io/bmmiller/atv-optimizer:latest
```

## Settings

| Variable | Default | What it does |
|---|---|---|
| `ATVOPT_PORT` | `8080` | Port the web UI listens on |
| `ATVOPT_PASSWORD` | *(none)* | Require this password to sign in (**Sign out** is in the header) |
| `ATVOPT_HOST` | `0.0.0.0` | Address to listen on; `127.0.0.1` keeps it to the Docker host |
| `ATV_OPTIMIZER_SUBNET` | *(auto)* | Subnet for Scan LAN's port sweep, e.g. `192.168.1` |
| `TZ` | `UTC` | Time zone for log and snapshot timestamps |
| `RUST_LOG` | `info` | Log detail on the container's output (`debug` for more) |

## Networking

**Use `network_mode: host` (Linux).** Scan LAN finds TVs by mDNS and by sweeping your subnet, and
both need the container on your LAN. With host networking Docker ignores `ports:`, so set the
port with `ATVOPT_PORT`.

**Bridge networking** works if you add TVs yourself with **Add by IP** / **Pair PIN** (outgoing
connections to the TV are fine), but Scan LAN won't find anything:

```yaml
    ports:
      - "8080:8080"
    # no network_mode
```

On **Docker Desktop (macOS/Windows)** host networking doesn't reach your LAN the same way; use
bridge networking and Add by IP, or run the desktop app instead.

## Security

Anyone who can open the page can do anything the app can do to your TVs: disable apps, change
the launcher, install APKs, and run shell commands from the Shell tab. So:

- Set `ATVOPT_PASSWORD`, or bind to `127.0.0.1` and reach it through something you trust.
- Don't expose the port to the internet. For remote access put it behind a VPN or a reverse
  proxy with TLS. The password and the sign-in cookie are only private over HTTPS.
- Sign-ins last 30 days. Changing `ATVOPT_PASSWORD` signs everyone out. Scripts can send the
  password by HTTP Basic auth (any user name) instead of signing in.

## Files

Everything lives in the `/data` volume:

| Path | Contents |
|---|---|
| `/data/ATVOptimizer/` | App data: snapshots, the built-in ADB key, settings, logs |
| `/data/.android/` | Key for the Google platform-tools engine (Settings › ADB) |
| `/data/apks/` | APK folder: **Sideload › Choose folder** lists the APKs here |
| `/data/uploads/` | Files you pick in the browser (APKs, files to push to the TV) |
| `/data/downloads/` | Files pulled from the TV and app backups, before your browser downloads them |

How the desktop app's file dialogs work in the browser:

- **Picking a file** (an APK to sideload, a file to upload to the TV) opens your browser's file
  picker and uploads the file to the container.
- **Picking a folder to save into** (Files › Download, app backups) saves into a new folder under
  `/data/downloads/`, then your browser downloads the result: the file itself, or a `.zip` when
  there's more than one.
- **Sideload › Choose folder** uses `/data/apks/`. Copy APKs there to sideload several at once.
- **Show screenshot / reveal in folder** downloads the file.

`uploads/` and `downloads/` aren't cleaned up automatically; delete old ones whenever you like.

## Differences from the desktop app

- On phones and narrow windows the interface uses a compact layout (device and app lists as
  cards, the remote's D-pad first). It lives in `v2/src/lib/web-mobile.css`, so the desktop app
  and upstream's files are untouched.
- No auto-update: pull a new image instead. Settings says so in the Updates section.
- No drag and drop of files onto the window; use the pickers.
- Settings › Logs has **Download logs** (a `.zip` of `/data/ATVOptimizer/logs/`) instead of
  opening the folder. The container output (`docker logs atv-optimizer`) has the same lines.
- No anonymous error reports are sent (the image is built without a report endpoint).
- USB-connected TVs aren't supported unless you pass the USB device through to the container and
  switch Settings › ADB to Google platform-tools.

## Versions and releases

There are two version numbers, and they never mix:

- **The app version** is the upstream project's, and it's what the web interface shows (for
  example *v2.6.0*). This fork adds Docker and the web interface, not features, so it doesn't
  change it: pulling upstream updates moves it along.
- **The image version** is this fork's own, from `web-vX.Y.Z` tags, numbered independently of
  upstream (starting at 1.0.0). It never reuses upstream's tag families (`vX.Y.Z` for the v1
  script, `v2-X.Y.Z` for the desktop app, `mobile-vX.Y.Z`), so tags can't collide and upstream's
  release workflows never run for them. The container log and `/api/info` report both.

The header shows both, plus the newest upstream release: **Update Available!** (orange, linking
to that release) when upstream is ahead of the app version in the image, **Up to Date** (green)
otherwise. The container checks upstream's GitHub releases at most every six hours.

| Image tag | What it is |
|---|---|
| `latest` | The newest `web-v*` release |
| `1.2.3`, `1.2`, `1` | A release, and the newest release in that minor/major line |
| `app-2.6.0` | The newest release built from ATV Optimizer 2.6.0 |
| `edge` | The newest commit on `main` (not a release) |
| `sha-abc1234` | One commit |

To publish a release, run `docker/release.sh` on an up-to-date `main` (`--minor` or `--major`
to bump more than the patch number, `--set X.Y.Z` for an exact one). It pushes the `web-vX.Y.Z`
tag; the Docker workflow then builds both architectures, publishes the tags above and creates
a GitHub release naming the app version inside.

You can also release from github.com: **Releases › Draft a new release**, type a new tag such as
`web-v1.0.1` (target `main`), and publish. The workflow builds it and fills in the release's
title and notes.

## Pulling in upstream updates

When upstream ships changes or a release, merge them into this fork's `main`:

```sh
docker/sync-upstream.sh --push     # needs git and cargo; omit --push to review first
docker/release.sh --minor          # optional: publish them as a new image release
```

The script merges upstream's `main` without fetching upstream's tags, and fixes the
`v2/Cargo.lock` conflict that most upstream releases cause (it takes upstream's lock file and
lets cargo add back what the web server needs). Any other conflict stops it with a list of
files to resolve. Conflicts can only come from the few upstream files this fork touches:
`.gitignore`, `.github/workflows/v2-tests.yml`, `README.md`, `docs/LEGACY-V1.md`, `v2/Cargo.toml`, `v2/src-tauri/src/lib.rs`,
`v2/src/routes/+layout.ts`, `v2/src/routes/+layout.svelte`, `v2/src/routes/settings/+page.svelte` and `v2/vite.config.js`.

GitHub's **Sync fork** button works too when nothing conflicts, but it can't fix the lock file.
Don't push upstream's tags to this fork (`git push --tags` after fetching them): pushing a
`v2-*` or `mobile-v*` tag would start upstream's release workflows here.

Upstream's *v2 Tests* also run here on pushes that change `v2/`, except its *Mobile frontend
type check*, which this fork skips: it tests the Android app, which the fork doesn't ship, and one
of its layout tests fails intermittently on CI. The *Rust tests on macos-latest* are skipped too:
the fork ships only the Linux image, and GitHub kept cancelling that job for want of a macOS
runner. Upstream's release workflows only start on their
own tags, which this fork never pushes.

## Building the image yourself

```sh
git clone https://github.com/bmmiller/shield_optimizer
cd shield_optimizer
docker compose build        # or: docker build -t atv-optimizer .
docker compose up -d
```

The build compiles the Rust backend, so allow 10-20 minutes and a few GB of disk the first time.

## Troubleshooting

- **Scan LAN finds nothing**: use host networking (above), check debugging is on, or use Add by
  IP. Newer Google TV devices need **Pair PIN** first.
- **The TV asks to allow debugging every time**: `/data` isn't persisted; mount a volume.
- **Port already in use**: change `ATVOPT_PORT`.
- **"The built-in engine couldn't set up its key"** (Settings › ADB): the built-in engine only uses
  its key when `ATVOptimizer/`, `ATVOptimizer/native-adb/` and the key file are owned by the
  container's user with private permissions. The container puts these back at startup (the log
  says what it changed), so restart it. If the warning stays, the folder is on a filesystem that
  doesn't keep Unix owners and permissions (an NFS or SMB share): put `/data` on a local disk, or
  use Google platform-tools, which works there.
- **Logs**: `docker logs atv-optimizer`, or the files in `atvopt-data/ATVOptimizer/logs/`.

## How it works

`v2/crates/web-server` builds the desktop app's command layer (`atv_optimizer_lib::invoke_handler`,
with the state from `atv_optimizer_lib::headless_state`) on Tauri's windowless runtime and serves
it over HTTP next to the built interface. The interface is built with `VITE_WEB=1`, which installs
`v2/src/lib/web-bridge.ts`: every command goes to `POST /api/invoke`, progress messages come back
as server-sent events from `/api/channel`, and the desktop file dialogs become uploads and
downloads (`/api/upload`, `/api/folder`, `/api/download`, confined to the data folder).

To run it outside Docker for development:

```sh
cd v2
VITE_WEB=1 npm run build
cargo run -p web-server          # http://localhost:8080, data in ~/.local/share
```
