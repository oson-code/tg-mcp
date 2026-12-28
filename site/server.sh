#!/bin/sh
# Installs tg-mcp on a server with Docker, from the latest release. Nothing is compiled.
#
#   curl -fsSL https://tg-mcp.osoncode.uz/server.sh | sh
#   curl -fsSL https://tg-mcp.osoncode.uz/server.sh | sh -s tg.example.com
#
# It downloads the Compose file into ./tg-mcp (or $TG_MCP_DIR), creates .env with two random
# passcodes, starts the containers and prints the passcodes. It changes nothing else.
# docs/hosting.md has the same steps one by one.
set -eu

release="https://github.com/oson-code/tg-mcp/releases/latest/download"
guide="https://github.com/oson-code/tg-mcp/blob/main/docs/hosting.md"
bundle="tg-mcp-server.tar.gz"
dir="${TG_MCP_DIR:-tg-mcp}"
domain="${1:-}"

say() { printf '%s\n' "$*"; }
fail() { printf 'server.sh: %s\n' "$*" >&2; exit 1; }

command -v docker >/dev/null 2>&1 ||
  fail "Docker is not installed. Install it first: https://docs.docker.com/engine/install/"
docker compose version >/dev/null 2>&1 ||
  fail "the Docker Compose plugin is missing: https://docs.docker.com/compose/install/linux/"
docker info >/dev/null 2>&1 ||
  fail "cannot reach Docker. Start it, or run this as a user who may use it (root, or in the docker group)."
[ ! -e "$dir" ] ||
  fail "$dir exists already. To update it: cd $dir && docker compose pull && docker compose up -d"

if command -v curl >/dev/null 2>&1; then
  fetch() { curl -fsSL --retry 3 -o "$2" "$1"; }
elif command -v wget >/dev/null 2>&1; then
  fetch() { wget -q -O "$2" "$1"; }
else
  fail "needs curl or wget"
fi

if [ -z "$domain" ]; then
  # The script itself arrives on standard input, so the question goes to the terminal.
  (: < /dev/tty) 2>/dev/null || fail "say which domain points at this server: ... | sh -s tg.example.com"
  printf 'Domain name that points at this server, such as tg.example.com: ' > /dev/tty
  read -r domain < /dev/tty
fi

tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT INT TERM
say "Downloading $bundle"
fetch "$release/SHA256SUMS" "$tmp/SHA256SUMS" || fail "download failed: $release/SHA256SUMS"
fetch "$release/$bundle" "$tmp/$bundle" || fail "download failed: $release/$bundle"
want="$(awk -v f="$bundle" '$2 == f || $2 == "*"f {print $1}' "$tmp/SHA256SUMS")"
[ -n "$want" ] || fail "the latest release has no $bundle; see $guide"
[ "$(sha256sum "$tmp/$bundle" | cut -d' ' -f1)" = "$want" ] ||
  fail "checksum mismatch for $bundle; nothing was installed"
tar -xzf "$tmp/$bundle" -C "$tmp"

# Checks the domain and creates .env, before anything is put in place.
passcodes="$("$tmp/tg-mcp/deploy/setup.sh" "$domain")"
mkdir -p "$(dirname "$dir")"
mv "$tmp/tg-mcp" "$dir"
cd "$dir"

started=yes
docker compose up -d --quiet-pull || started=no

say ""
say "$passcodes" | sed '/^Next: /d'
if [ "$started" = no ]; then
  say "The containers did not all start; the message above says why. If ports 80 or 443 are in use,"
  say "keep your own proxy: $guide#behind-a-proxy-you-already-run"
  say "Then run, in $(pwd): docker compose up -d"
  exit 1
fi
say "Running, from $(pwd). Open https://$domain/ now, enter the setup passcode and"
say "scan the QR code with an authenticator app, such as Google Authenticator."
say "Write down the backup codes it shows next: they let you in when the phone is lost."
