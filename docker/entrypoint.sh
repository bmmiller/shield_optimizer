#!/bin/sh
# Entrypoint for the ATV Optimizer v1 container.
#
#   docker run ... atv-optimizer                 -> interactive TUI
#   docker run ... atv-optimizer -Subnet 10.0.0  -> pass flags to the script
#   docker run ... atv-optimizer adb devices     -> run adb directly
#   docker run ... atv-optimizer pwsh | bash | sh  -> shell for debugging
#
# Environment:
#   ATVOPT_SUBNET   first three octets to scan, e.g. 192.168.1 (same as -Subnet)
#   ATVOPT_CONNECT  space-separated host[:port] list to `adb connect` before start
set -e

mkdir -p /data/snapshots /data/apks

case "$1" in
  adb|pwsh|bash|sh) exec "$@" ;;
esac

if [ ! -t 0 ] || [ ! -t 1 ]; then
  echo "ATV Optimizer is interactive: run the container with -it" >&2
  echo "  docker run -it --rm --network host -v atvopt-data:/data atv-optimizer" >&2
  exit 1
fi

# Start the adb server up front so keys under /data/.android get created/used.
adb start-server >/dev/null 2>&1 || true

for target in ${ATVOPT_CONNECT:-}; do
  case "$target" in *:*) ;; *) target="$target:5555" ;; esac
  echo "adb connect $target"
  adb connect "$target" || true
done

set -- "$@"
if [ -n "${ATVOPT_SUBNET:-}" ]; then
  case " $* " in
    *" -Subnet "*) ;;
    *) set -- -Subnet "$ATVOPT_SUBNET" "$@" ;;
  esac
fi

exec pwsh -NoProfile -File /app/Shield-Optimizer.ps1 "$@"
