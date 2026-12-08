#!/bin/sh
# Genesis X installer, with Docker Compose.
#
# Control plane (PostgreSQL + server, and a node when GX_NODE_TOKEN is set):
#   curl -fsSL https://raw.githubusercontent.com/PIXELZX0/genesis-x/main/install.sh | sh
#
# A node on another host (the panel's Admin > Nodes > Add node shows this command):
#   curl -fsSL https://raw.githubusercontent.com/PIXELZX0/genesis-x/main/install.sh |
#     GX_SERVER=https://genesis.example.com GX_NODE_TOKEN=gxn_... sh -s node
#
# Settings (environment variables):
#   GX_DIR          where to install          default: ~/genesis-x (node: ~/genesis-x-node)
#   GX_VERSION      release, e.g. 0.1.0-beta.1  default: the newest release
#   GX_PUBLIC_URL   URL people open the panel at (control plane)  default: http://localhost:8080
#   GX_NODE_TOKEN   node join token (required for a node; optional for the control plane)
#   GX_SERVER       control plane URL the node dials (node, required)
#   GX_NODE_NAME    node name                 default: this host's name
#   GX_NODE_LABELS  placement labels, e.g. region=seoul,gpu=a10 (node)
#   GX_NODE_MAX_VMS most VMs this node accepts, 0 = no limit (node)
#   GX_AUTO_UPDATE  1 (default) checks for a new release once a day and installs it; 0 turns it off
#   GX_CHANNEL      stable (default): stable releases only; beta: betas too
#
# Run it again to upgrade: it keeps settings and secrets in $GX_DIR/.env, replaces
# docker-compose.yml with the one for the chosen release and restarts.
#
# Auto-update: the installer keeps a copy of itself in $GX_DIR/install.sh and adds a
# daily cron job running "install.sh update". That finds the newest release on the
# channel and, when it is newer than the installed one, runs that release's installer.
# It never moves to an older release, so switching from beta to stable waits until
# stable catches up. "install.sh update" also works by hand. Its output goes to
# $GX_DIR/update.log.
set -eu

REPO=PIXELZX0/genesis-x
MODE=${1:-server}
case "$MODE" in
server) DIR=${GX_DIR:-$HOME/genesis-x} ;;
node) DIR=${GX_DIR:-$HOME/genesis-x-node} ;;
update) DIR=${GX_DIR:-$(cd "$(dirname "$0")" && pwd)} ;;
*) printf 'usage: install.sh [server|node|update]\n' >&2; exit 2 ;;
esac

if [ -t 1 ]; then B='\033[1m' R='\033[31m' N='\033[0m'; else B='' R='' N=''; fi
say() { printf "$B==>$N %s\n" "$*"; }
die() { printf "${R}error:$N %s\n" "$*" >&2; exit 1; }
have() { command -v "$1" >/dev/null 2>&1; }

fetch() { # fetch <url> [file]
	if have curl; then
		if [ $# -eq 2 ]; then curl -fsSL --connect-timeout 15 "$1" -o "$2"; else curl -fsSL --connect-timeout 15 "$1"; fi
	elif have wget; then
		if [ $# -eq 2 ]; then wget -qT 15 -O "$2" "$1"; else wget -qT 15 -O- "$1"; fi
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
# installed <key>: a setting of the existing install in $DIR, if any.
installed() { sed -n "s/^$1=//p" "$DIR/.env" 2>/dev/null | tail -n 1; }

# The update channel: GX_CHANNEL, else the install's, else stable.
CHANNEL=${GX_CHANNEL:-$(installed GX_CHANNEL)}
case "${CHANNEL:=stable}" in
stable | beta) ;;
*) die "GX_CHANNEL must be stable or beta, not '$CHANNEL'." ;;
esac

# newest_release: the newest release on $CHANNEL (stable skips prereleases).
newest_release() {
	if [ "$CHANNEL" = stable ]; then
		url="https://api.github.com/repos/$REPO/releases/latest"
	else
		url="https://api.github.com/repos/$REPO/releases?per_page=1"
	fi
	fetch "$url" | sed -n 's/.*"tag_name": *"v\{0,1\}\([^"]*\)".*/\1/p' | head -n 1
}

# newer <a> <b>: whether version a comes after b (semver: 0.2.0 > 0.2.0-beta.2 > 0.2.0-beta.1).
newer() {
	awk -v a="$1" -v b="$2" '
	function cmp(x, y,   xc, yc, xp, yp, xs, ys, n, m, i, xn, yn) {
		sub(/\+.*/, "", x); sub(/\+.*/, "", y)
		xc = x; xp = ""; if ((i = index(x, "-")) > 0) { xc = substr(x, 1, i - 1); xp = substr(x, i + 1) }
		yc = y; yp = ""; if ((i = index(y, "-")) > 0) { yc = substr(y, 1, i - 1); yp = substr(y, i + 1) }
		n = split(xc, xs, "."); m = split(yc, ys, ".")
		for (i = 1; i <= 3; i++) if (xs[i] + 0 != ys[i] + 0) return xs[i] + 0 > ys[i] + 0 ? 1 : -1
		if (xp == yp) return 0
		if (xp == "") return 1
		if (yp == "") return -1
		n = split(xp, xs, "."); m = split(yp, ys, ".")
		for (i = 1; i <= n && i <= m; i++) {
			if (xs[i] == ys[i]) continue
			xn = xs[i] ~ /^[0-9]+$/; yn = ys[i] ~ /^[0-9]+$/
			if (xn && yn) return xs[i] + 0 > ys[i] + 0 ? 1 : -1
			if (xn != yn) return xn ? -1 : 1
			return xs[i] > ys[i] ? 1 : -1
		}
		return n > m ? 1 : (n < m ? -1 : 0)
	}
	BEGIN { exit !(cmp(a, b) > 0) }'
}

# --- update ---------------------------------------------------------------
if [ "$MODE" = update ]; then
	cd "$DIR" 2>/dev/null && [ -f .env ] || die "nothing is installed in $DIR (set GX_DIR)."
	# One update at a time; a lock left by a run that died is taken over.
	if ! mkdir .update.lock 2>/dev/null; then
		pid=$(cat .update.lock/pid 2>/dev/null || true)
		if [ -n "$pid" ] && kill -0 "$pid" 2>/dev/null; then die "another update is running (pid $pid)."; fi
		rm -rf .update.lock
		mkdir .update.lock
	fi
	echo $$ > .update.lock/pid
	trap 'rm -rf "$DIR/.update.lock"' EXIT
	trap 'exit 1' INT TERM HUP
	printf '\n%s\n' "$(date -u +%Y-%m-%dT%H:%M:%SZ)"
	current=$(get_env GX_VERSION)
	mode=$(get_env GX_MODE)
	if [ -z "$mode" ]; then
		if [ -n "$(get_env POSTGRES_PASSWORD)" ]; then mode=server; else mode=node; fi
	fi
	latest=$(newest_release)
	[ -n "$latest" ] || die "could not find the newest $CHANNEL release."
	if [ -n "$current" ] && ! newer "$latest" "$current"; then
		say "Genesis X $current is up to date ($CHANNEL channel, newest $latest)"
		exit 0
	fi
	say "Updating Genesis X $current -> $latest"
	fetch "https://raw.githubusercontent.com/$REPO/v$latest/install.sh" install.sh.next \
		|| die "could not download the installer of v$latest."
	GX_DIR="$DIR" GX_VERSION="$latest" GX_CHANNEL="$CHANNEL" sh install.sh.next "$mode"
	rm -f install.sh.next
	exit 0
fi

# --- checks ---------------------------------------------------------------
have docker || die "Docker is not installed. See https://docs.docker.com/engine/install/"
docker compose version >/dev/null 2>&1 || die "the Docker Compose plugin is not installed (docker compose)."
docker info >/dev/null 2>&1 || die "cannot talk to Docker. Start it, or run this as a user in the docker group (or with sudo)."

if [ "$MODE" = node ]; then
	[ -n "${GX_SERVER:-}" ] || [ -n "$(cd "$DIR" 2>/dev/null && get_env GX_SERVER)" ] \
		|| die "set GX_SERVER to the control plane URL, e.g. GX_SERVER=https://genesis.example.com"
	[ -n "${GX_NODE_TOKEN:-}" ] || [ -n "$(cd "$DIR" 2>/dev/null && get_env GX_NODE_TOKEN)" ] \
		|| die "set GX_NODE_TOKEN to a join token from Admin > Nodes > Add node"
fi

# --- version --------------------------------------------------------------
if [ -n "${GX_VERSION:-}" ]; then
	VERSION=${GX_VERSION#v}
else
	VERSION=$(newest_release)
	[ -n "$VERSION" ] || die "could not find the newest $CHANNEL release; set GX_VERSION."
	# Never move an install back without being asked: its database may already be migrated.
	current=$(installed GX_VERSION)
	if [ -n "$current" ] && newer "$current" "$VERSION"; then
		say "Keeping $current: it is newer than the newest $CHANNEL release ($VERSION)"
		VERSION=$current
	fi
fi
if [ "$MODE" = node ]; then what="a Genesis X $VERSION node"; else what="Genesis X $VERSION"; fi
say "Installing $what into $DIR"

# --- auto-update ----------------------------------------------------------
# setup_auto_update: keep this release's installer in $DIR and (un)schedule the daily
# "install.sh update". Runs in $DIR after a successful install.
setup_auto_update() {
	want=${GX_AUTO_UPDATE:-$(get_env GX_AUTO_UPDATE)}
	[ "$want" = 0 ] || want=1
	set_env GX_AUTO_UPDATE "$want"
	tag="# genesis-x auto-update $DIR"
	if [ "$want" = 0 ]; then
		if have crontab; then
			(crontab -l 2>/dev/null | grep -vF "$tag" || true) | crontab -
		fi
		AUTO="off (GX_AUTO_UPDATE=0)"
		return 0
	fi
	if ! fetch "https://raw.githubusercontent.com/$REPO/v$VERSION/install.sh" install.sh.new 2>/dev/null \
		|| ! grep -q "GX_AUTO_UPDATE" install.sh.new; then
		rm -f install.sh.new
		AUTO="off: the installer of v$VERSION cannot update itself"
		return 0
	fi
	mv install.sh.new install.sh
	chmod 700 install.sh
	if ! have crontab; then
		AUTO="off: crontab not found; run \"$DIR/install.sh update\" from a timer instead"
		return 0
	fi
	# A random time of day, so hosts do not all update at once.
	n=$(od -An -tu2 -N2 /dev/urandom | tr -d ' ')
	min=$((n % 60))
	hour=$((n / 60 % 24))
	line="$min $hour * * * PATH=/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin GX_DIR='$DIR' sh '$DIR/install.sh' update >> '$DIR/update.log' 2>&1 $tag"
	(crontab -l 2>/dev/null | grep -vF "$tag" || true; echo "$line") | crontab -
	AUTO=$(printf 'daily at %02d:%02d, %s channel (cron); GX_AUTO_UPDATE=0 turns it off' "$hour" "$min" "$CHANNEL")
}

# --- node -----------------------------------------------------------------
# The node's compose file. The node joins gx-net, the network its VMs run on, so it
# reaches them by address; the network is made outside compose so a control plane on
# the same host can share it.
node_compose() {
	cat <<'EOF'
# Written by install.sh: a Genesis X node. Settings live in .env.
services:
  node:
    image: ghcr.io/pixelzx0/genesis-x:${GX_VERSION:-latest}
    command: ["gx-node"]
    environment:
      GX_SERVER: ${GX_SERVER}
      GX_NODE_TOKEN: ${GX_NODE_TOKEN}
      GX_NODE_NAME: ${GX_NODE_NAME:-}
      GX_NODE_LABELS: ${GX_NODE_LABELS:-}
      GX_NODE_MAX_VMS: ${GX_NODE_MAX_VMS:-0}
      GX_NODE_PROVIDER: docker
      GX_NODE_NETWORK: gx-net
      GX_NODE_DATA: /var/lib/genesis-x/node
    volumes:
      - /var/run/docker.sock:/var/run/docker.sock
      - node:/var/lib/genesis-x/node
    networks: [gx-net]
    restart: unless-stopped

networks:
  gx-net:
    external: true

volumes:
  node:
EOF
}

install_node() {
	mkdir -p "$DIR"
	cd "$DIR"
	node_compose > docker-compose.yml
	touch .env
	chmod 600 .env
	set_env GX_MODE node
	set_env GX_CHANNEL "$CHANNEL"
	set_env GX_VERSION "$VERSION"
	[ -z "${GX_SERVER:-}" ] || set_env GX_SERVER "${GX_SERVER%/}"
	[ -z "${GX_NODE_TOKEN:-}" ] || set_env GX_NODE_TOKEN "$GX_NODE_TOKEN"
	if [ -n "${GX_NODE_NAME:-}" ]; then
		set_env GX_NODE_NAME "$GX_NODE_NAME"
	elif [ -z "$(get_env GX_NODE_NAME)" ]; then
		# Inside the container the hostname is the container id, so name it after this host.
		set_env GX_NODE_NAME "$(hostname 2>/dev/null || uname -n)"
	fi
	[ -z "${GX_NODE_LABELS:-}" ] || set_env GX_NODE_LABELS "$GX_NODE_LABELS"
	[ -z "${GX_NODE_MAX_VMS:-}" ] || set_env GX_NODE_MAX_VMS "$GX_NODE_MAX_VMS"

	server=$(get_env GX_SERVER)
	case "$server" in
	*://localhost* | *://127.*) die "GX_SERVER=$server would point at the node container itself; use an address other hosts can reach." ;;
	esac
	fetch "$server/api/healthz" >/dev/null 2>&1 \
		|| die "cannot reach the control plane at $server/api/healthz from this host."

	docker network inspect gx-net >/dev/null 2>&1 || docker network create gx-net >/dev/null
	say "Pulling the node image"
	docker compose pull node
	say "Starting the node"
	start=$(date -u +%Y-%m-%dT%H:%M:%SZ)
	docker compose up -d node

	say "Waiting for the node to register"
	i=0
	until docker compose logs --since "$start" node 2>/dev/null | grep -q "registered with control plane"; do
		i=$((i + 1))
		if [ "$i" -ge 30 ]; then
			docker compose logs --tail 20 node >&2 || true
			die "the node did not register; check GX_SERVER and GX_NODE_TOKEN in $DIR/.env, then run: cd $DIR && docker compose up -d"
		fi
		sleep 2
	done
	say "Node $(get_env GX_NODE_NAME) is connected to $server"
	setup_auto_update
	cat <<EOF

  It shows as online under Admin > Nodes. VM images are pulled the first time a VM starts here.

  Settings:    $DIR/.env
  Logs:        cd $DIR && docker compose logs -f node
  Auto-update: $AUTO
  Upgrade now: $DIR/install.sh update
  Stop:        cd $DIR && docker compose down
EOF
}

if [ "$MODE" = node ]; then
	install_node
	exit 0
fi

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
set_env GX_MODE server
set_env GX_CHANNEL "$CHANNEL"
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

setup_auto_update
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
  Logs:        cd $DIR && docker compose logs -f server
  Auto-update: $AUTO
  Upgrade now: $DIR/install.sh update
  Stop:        cd $DIR && docker compose down
EOF
