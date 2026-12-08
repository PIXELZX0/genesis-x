#!/bin/sh
# Genesis X installer: runs PostgreSQL, the control plane and (optionally) a node on
# this host with Docker Compose.
#
#   curl -fsSL https://raw.githubusercontent.com/PIXELZX0/genesis-x/main/install.sh | sh
#
# Settings (environment variables, all optional):
#   GX_DIR         where to install                     default: ~/genesis-x
#   GX_VERSION     release to install, e.g. 0.1.0-beta.1  default: the newest release
#   GX_PUBLIC_URL  URL people open the panel at          default: http://localhost:8080
#   GX_NODE_TOKEN  node join token; when set, also starts a node on this host
#
# Run it again to upgrade: it keeps deploy settings and secrets in $GX_DIR/.env,
# replaces docker-compose.yml with the one from the chosen release and restarts.
set -eu

REPO=PIXELZX0/genesis-x
DIR=${GX_DIR:-$HOME/genesis-x}

say() { printf '\033[1m==>\033[0m %s\n' "$*"; }
die() { printf '\033[31merror:\033[0m %s\n' "$*" >&2; exit 1; }
have() { command -v "$1" >/dev/null 2>&1; }

fetch() { # fetch <url> [file]
	if have curl; then
		if [ $# -eq 2 ]; then curl -fsSL "$1" -o "$2"; else curl -fsSL "$1"; fi
	elif have wget; then
		if [ $# -eq 2 ]; then wget -qO "$2" "$1"; else wget -qO- "$1"; fi
	else
		die "curl or wget is needed"
	fi
}

random_hex() { od -An -tx1 -N"$1" /dev/urandom | tr -d ' \n'; }
random_b64() { head -c "$1" /dev/urandom | base64 | tr -d '\n'; }

# set_env <key> <value>: set a key in .env, keeping every other line.
set_env() {
	if grep -q "^$1=" .env 2>/dev/null; then
		grep -v "^$1=" .env > .env.tmp || true
		cat .env.tmp > .env
		rm -f .env.tmp
	fi
	printf '%s=%s\n' "$1" "$2" >> .env
}

get_env() { sed -n "s/^$1=//p" .env 2>/dev/null | tail -n 1; }

# --- checks ---------------------------------------------------------------
have docker || die "Docker is not installed. See https://docs.docker.com/engine/install/"
docker compose version >/dev/null 2>&1 || die "the Docker Compose plugin is not installed (docker compose)."
docker info >/dev/null 2>&1 || die "cannot talk to Docker. Start it, or run this as a user in the docker group (or with sudo)."

# --- version --------------------------------------------------------------
if [ -n "${GX_VERSION:-}" ]; then
	VERSION=${GX_VERSION#v}
else
	VERSION=$(fetch "https://api.github.com/repos/$REPO/releases?per_page=1" \
		| sed -n 's/.*"tag_name": *"v\{0,1\}\([^"]*\)".*/\1/p' | head -n 1)
	[ -n "$VERSION" ] || die "could not find the newest release; set GX_VERSION."
fi
say "Installing Genesis X $VERSION into $DIR"

# --- files ----------------------------------------------------------------
mkdir -p "$DIR"
cd "$DIR"
fetch "https://raw.githubusercontent.com/$REPO/v$VERSION/deploy/docker-compose.yml" docker-compose.yml.new \
	|| die "release v$VERSION not found."
# This compose file runs released images only; building from source needs the repository.
sed '/^ *build: /d' docker-compose.yml.new > docker-compose.yml
rm -f docker-compose.yml.new

touch .env
chmod 600 .env
# Secrets are made once and kept on upgrade: changing them later locks you out of the
# database (POSTGRES_PASSWORD) or of stored provider keys (GX_MASTER_KEY).
[ -n "$(get_env POSTGRES_PASSWORD)" ] || set_env POSTGRES_PASSWORD "$(random_hex 24)"
[ -n "$(get_env GX_MASTER_KEY)" ] || set_env GX_MASTER_KEY "$(random_b64 32)"
set_env GX_VERSION "$VERSION"
if [ -n "${GX_PUBLIC_URL:-}" ]; then
	set_env GX_PUBLIC_URL "$GX_PUBLIC_URL"
elif [ -z "$(get_env GX_PUBLIC_URL)" ]; then
	set_env GX_PUBLIC_URL http://localhost:8080
fi
[ -z "${GX_NODE_TOKEN:-}" ] || set_env GX_NODE_TOKEN "$GX_NODE_TOKEN"

# --- start ----------------------------------------------------------------
SERVICES="postgres server"
[ -z "$(get_env GX_NODE_TOKEN)" ] || SERVICES="$SERVICES node"
say "Pulling images"
# shellcheck disable=SC2086
docker compose pull $SERVICES
say "Starting $SERVICES"
# shellcheck disable=SC2086
docker compose up -d $SERVICES

say "Waiting for the server"
url=http://localhost:8080/api/healthz
i=0
until fetch "$url" >/dev/null 2>&1; do
	i=$((i + 1))
	[ "$i" -lt 60 ] || die "the server did not come up; see: cd $DIR && docker compose logs server"
	sleep 2
done

PUBLIC=$(get_env GX_PUBLIC_URL)
say "Genesis X $VERSION is running at $PUBLIC"
cat <<EOF

  1. Open $PUBLIC and sign up. The first account becomes the system administrator.
EOF
if [ -z "$(get_env GX_NODE_TOKEN)" ]; then
	cat <<EOF
  2. Get a join token from Admin > Nodes > Add node, then start a node on this host:
       cd $DIR && echo GX_NODE_TOKEN=gxn_... >> .env && docker compose up -d node
EOF
fi
cat <<EOF

  Settings and secrets: $DIR/.env (keep GX_MASTER_KEY; it encrypts stored provider keys)
  Logs:     cd $DIR && docker compose logs -f server
  Upgrade:  run this installer again (GX_VERSION=<version> to pick one)
  Stop:     cd $DIR && docker compose down
EOF
