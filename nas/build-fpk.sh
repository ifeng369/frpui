#!/usr/bin/env bash
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
VERSION="${FRPUI_VERSION:-1.0.22}"
FRP_VERSION="${FRP_VERSION:-0.72.0}"
FRP_ARCH="${FRP_ARCH:-amd64}"
STAGE="${ROOT}/nas/build/frpui"

case "${FRP_ARCH}" in
  amd64|arm64) ;;
  *) echo "FRP_ARCH must be amd64 or arm64" >&2; exit 2 ;;
esac

echo "==> build frontend"
npm --prefix "${ROOT}/web" ci
npm --prefix "${ROOT}/web" run build

echo "==> build headless server"
cargo build --release --manifest-path "${ROOT}/src-server/Cargo.toml"

echo "==> download frp ${FRP_VERSION} linux-${FRP_ARCH}"
TMP="$(mktemp -d)"
trap 'rm -rf "${TMP}"' EXIT
URL="https://github.com/fatedier/frp/releases/download/v${FRP_VERSION}/frp_${FRP_VERSION}_linux_${FRP_ARCH}.tar.gz"
curl -fL "${URL}" -o "${TMP}/frp.tar.gz"
tar -xzf "${TMP}/frp.tar.gz" -C "${TMP}"
FRP_DIR="${TMP}/frp_${FRP_VERSION}_linux_${FRP_ARCH}"

echo "==> assemble ${STAGE}"
rm -rf "${STAGE}"
mkdir -p "${STAGE}"
cp -a "${ROOT}/nas/fpk/." "${STAGE}/"
cp -a "${ROOT}/web/dist/." "${STAGE}/app/ui/"
mkdir -p "${STAGE}/app/bin"
cp "${ROOT}/src-server/target/release/frpui-server" "${STAGE}/app/bin/frpui-server"
cp "${FRP_DIR}/frpc" "${STAGE}/app/bin/frpc"
cp "${FRP_DIR}/frps" "${STAGE}/app/bin/frps"
printf '%s\n' "${VERSION}" > "${STAGE}/app/bin/version"
chmod +x "${STAGE}/app/bin/"* "${STAGE}/cmd/"*

if [ -n "${VERSION}" ]; then
  sed -i "s/^version=.*/version=${VERSION}/" "${STAGE}/manifest"
fi

echo "==> build fpk"
cd "${STAGE}"
if command -v fnpack >/dev/null 2>&1; then
  FNPACK_BIN="$(command -v fnpack)"
else
  mkdir -p "${ROOT}/nas/build"
  FNPACK_BIN="${ROOT}/nas/build/fnpack"
  echo "==> fnpack not found, downloading 1.2.3"
  curl -fL "https://static2.fnnas.com/fnpack/fnpack-1.2.3-linux-amd64" -o "${FNPACK_BIN}"
  chmod +x "${FNPACK_BIN}"
fi
"${FNPACK_BIN}" build
find . -maxdepth 1 -name '*.fpk' -print
