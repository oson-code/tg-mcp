#!/bin/sh
# Creates .env for compose.yaml with two random passcodes.
# Usage: deploy/setup.sh tg.example.com
set -eu

cd "$(dirname "$0")/.."
domain=${1:-}

case $domain in
  '' | *[!a-zA-Z0-9.-]* | .* | -*)
    echo "Usage: deploy/setup.sh DOMAIN, for example deploy/setup.sh tg.example.com" >&2
    exit 2
    ;;
esac
if [ -e .env ]; then
  echo ".env exists already; edit it, or move it away to start over." >&2
  exit 1
fi

passcode() {
  # 24 characters of A-Z, a-z, 0-9, - and _: 144 random bits.
  head -c 18 /dev/urandom | base64 | tr '+/' '-_'
}
web=$(passcode)
app=$(passcode)

umask 077
sed -e "s|^DOMAIN=.*|DOMAIN=$domain|" \
  -e "s|^TELEGRAM_MCP_WEB_PASSCODE=.*|TELEGRAM_MCP_WEB_PASSCODE=$web|" \
  -e "s|^TELEGRAM_MCP_PASSCODE=.*|TELEGRAM_MCP_PASSCODE=$app|" \
  .env.example > .env

cat <<EOF
Created .env. Keep these two passcodes in your password manager:

  Setup passcode (opens https://$domain/):         $web
  App passcode   (connects AI apps to /mcp):       $app

The first time you open the setup page you connect an authenticator app, such as Google
Authenticator. From then on both passcodes need a code from it as well. Write down the backup
codes it shows next: they let you in when the phone is lost.

Next: docker compose up -d
EOF
