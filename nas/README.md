# FrpUI for fnOS (飞牛 NAS)

This directory builds the headless fnOS package. It is **not** the Windows desktop app.

## Access model

- The only desktop entry uses the fnOS unified gateway (`gatewayPrefix` + `gatewaySocket`).
- There is **no** ordinary `http://NAS:7979` entry.
- The gateway validates the fnOS session and forwards `X-Trim-Userid`, `X-Trim-Username`, `X-Trim-Isadmin`.
- FrpUI requires `X-Trim-Isadmin: true` for write RPCs; read-only users can view state.
- Port `7979` is bound to `127.0.0.1` only for `checkport`/health checks, not as a UI entry.

## Layout

```
nas/fpk/
├── manifest
├── ICON.PNG / ICON_256.PNG
├── app/
│   ├── bin/        # frpui-server, frpc, frps inserted by build
│   └── ui/         # web/dist + config + images
├── cmd/            # start/stop/status + install hooks
└── config/         # privilege / resource
```

## Build (Linux or WSL)

Prerequisites: Node 22+, Rust, `curl`, `tar`, and [fnpack](https://developer.fnnas.com/).

```bash
FRPUI_VERSION=1.0.22 FRP_VERSION=0.72.0 FRP_ARCH=amd64 \
  bash nas/build-fpk.sh
```

Output is an unsigned `.fpk`; signing is required before publishing to the fnOS app store.

## Runtime

`cmd/main` starts:

```text
FRPUI_DATA_DIR=${TRIM_PKGVAR}
FRPUI_UI_DIR=${TRIM_APPDEST}/ui
FRPUI_SOCKET=${TRIM_APPDEST}/app.sock
FRPUI_HEALTH_BIND=127.0.0.1:7979
```

Management data lives in `TRIM_PKGVAR`; frpc/frps versions live under `TRIM_PKGVAR/frpc` and `TRIM_PKGVAR/frps`.

## Gateway entry

`app/ui/config` exposes only:

```json
"frpui.main": {
  "type": "iframe",
  "gatewayPrefix": "/app/frpui",
  "gatewaySocket": "app.sock",
  "url": "/app/frpui"
}
```

No `port` is configured.
