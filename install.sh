#!/bin/sh
# Genesis X installer, with Docker Compose.
#
# Control plane (PostgreSQL + server, and a node when GX_LOCAL_NODE=1 or GX_NODE_TOKEN is set):
#   curl -fsSL https://raw.githubusercontent.com/PIXELZX0/genesis-x/main/install.sh | sh
#
# A node on another host (the panel's Admin > Nodes > Add node shows this command):
#   curl -fsSL https://raw.githubusercontent.com/PIXELZX0/genesis-x/main/install.sh |
#     GX_SERVER=https://genesis.example.com GX_NODE_TOKEN=gxn_... sh -s node
#
# Settings (environment variables):
#   GX_DIR          where to install          default: ~/genesis-x (node: ~/genesis-x-node)
#   GX_VERSION      release, e.g. 0.1.0-beta.1  default: the newest release
#   GX_ADDRESS      host address the panel listens on, e.g. 127.0.0.1 (control plane)  default: every address
#   GX_PORT         host port the panel listens on (control plane)  default: 8080
#   GX_PUBLIC_URL   URL people open the panel at (control plane)  default: http://localhost:$GX_PORT
#
# On a terminal, a first install asks for the address, port and URL, whether to run a
# node on this host, and whether its computers are containers or virtual machines;
# settings given above are not asked. Works with "curl ... | sh" too: the answers are read from the terminal.
#   GX_LOCAL_NODE   1: also run a node on this host (control plane; asked on a terminal)  0: not
#   GX_NODE_TOKEN   node join token (required for a node; optional for the control plane)
#   GX_SERVER       control plane URL the node dials (node, required)
#   GX_NODE_NAME    node name                 default: this host's name
#   GX_NODE_LABELS  placement labels, e.g. region=seoul,gpu=a10 (node)
#   GX_NODE_MAX_VMS most computers this node accepts, 0 = no limit (node)
#   GX_NODE_PROVIDER how the node makes computers (asked on a terminal):
#                   docker (default): containers  qemu: QEMU virtual machines, each with its own kernel
#   GX_QEMU_DISK_GB disk size of each computer with qemu, in GB  default: 40
#   GX_AUTO_UPDATE  1 (default) checks for a new release once a day and installs it; 0 turns it off
#   GX_CHANNEL      stable (default): stable releases only; beta: betas too
#   GX_INSTALL_DOCKER 1 (default): install Docker (get.docker.com) or its Compose plugin when missing; 0: do not
#
# Run it again to upgrade: it keeps settings and secrets in $GX_DIR/.env, replaces
# docker-compose.yml with the one for the chosen release and restarts.
#
# Auto-update: the installer keeps a copy of itself in $GX_DIR/install.sh and adds a
# daily cron job running "install.sh update". That finds the newest release on the
# channel and, when it is newer than the installed one, runs that release's installer.
# It never moves to an older release, so switching from beta to stable waits until
# stable catches up. "install.sh update" also works by hand.
#
# The panel: $GX_DIR/update/ is mounted into the containers. The installer writes
# update/info there (channel, schedule), the updater writes update/status and
# update/update.log, and the panel's "Update" button writes update/request. A cron job
# running "install.sh watch" every minute starts the update when that file appears.
set -eu

REPO=PIXELZX0/genesis-x
MODE=${1:-server}
case "$MODE" in
server) DIR=${GX_DIR:-$HOME/genesis-x} ;;
node) DIR=${GX_DIR:-$HOME/genesis-x-node} ;;
update | watch) DIR=${GX_DIR:-$(cd "$(dirname "$0")" && pwd)} ;;
*) printf 'usage: install.sh [server|node|update]\n' >&2; exit 2 ;;
esac

if [ -t 1 ]; then B='\033[1m' R='\033[31m' N='\033[0m'; else B='' R='' N=''; fi
say() { printf "$B==>$N %s\n" "$*"; }
die() { printf "${R}error:$N %s\n" "$*" >&2; exit 1; }
have() { command -v "$1" >/dev/null 2>&1; }
# ask <question> <default>: read an answer from the terminal into ANSWER.
ask() {
	printf '    %s [%s]: ' "$1" "$2" > /dev/tty
	IFS= read -r ANSWER < /dev/tty || ANSWER=
	ANSWER=$(printf '%s' "$ANSWER" | tr -d ' \t\r')
	[ -n "$ANSWER" ] || ANSWER=$2
}
# tell <text>: a line for the person answering the questions.
tell() { printf '    %s\n' "$*" > /dev/tty; }
# on_terminal: whether questions can be asked (a first install, not an update).
on_terminal() { [ -z "${GX_UPDATING:-}" ] && (: </dev/tty) 2>/dev/null; }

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
unset_env() {
	grep -v "^$1=" .env > .env.tmp || true
	cat .env.tmp > .env
	rm -f .env.tmp
}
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

# write_status <state> <from> <to> [message]: what the panel shows about the last update.
write_status() {
	mkdir -p "$DIR/update"
	printf 'state=%s\nfrom=%s\nto=%s\nat=%s\nmessage=%s\n' "$1" "$2" "$3" \
		"$(date -u +%Y-%m-%dT%H:%M:%SZ)" "$(printf '%s' "${4:-}" | tr '\n' ' ')" > "$DIR/update/status.tmp"
	mv "$DIR/update/status.tmp" "$DIR/update/status"
}

# --- watch: run an update the panel asked for -----------------------------
if [ "$MODE" = watch ]; then
	[ -f "$DIR/update/request" ] || exit 0
	rm -f "$DIR/update/request"
	echo "update requested from the panel"
	MODE=update
fi

# --- update ---------------------------------------------------------------
if [ "$MODE" = update ]; then
	cd "$DIR" 2>/dev/null && [ -f .env ] || die "nothing is installed in $DIR (set GX_DIR)."
	# Keep the log from growing without end.
	log=update/update.log
	if [ -f "$log" ] && [ "$(wc -c < "$log")" -gt 1048576 ]; then
		tail -n 2000 "$log" > "$log.tmp" && mv "$log.tmp" "$log"
	fi
	# One update at a time; a lock left by a run that died is taken over.
	if ! mkdir .update.lock 2>/dev/null; then
		pid=$(cat .update.lock/pid 2>/dev/null || true)
		if [ -n "$pid" ] && kill -0 "$pid" 2>/dev/null; then die "another update is running (pid $pid)."; fi
		rm -rf .update.lock
		mkdir .update.lock
	fi
	echo $$ > .update.lock/pid
	running=
	# A run that dies midway is reported as failed, not left "running".
	trap 'if [ -n "$running" ]; then write_status failed "$current" "$latest" "the update stopped midway; see update.log"; fi; rm -rf "$DIR/.update.lock"' EXIT
	trap 'exit 1' INT TERM HUP
	printf '\n%s\n' "$(date -u +%Y-%m-%dT%H:%M:%SZ)"
	current=$(get_env GX_VERSION)
	mode=$(get_env GX_MODE)
	if [ -z "$mode" ]; then
		if [ -n "$(get_env POSTGRES_PASSWORD)" ]; then mode=server; else mode=node; fi
	fi
	latest=$(newest_release)
	if [ -z "$latest" ]; then
		write_status failed "$current" "" "could not find the newest $CHANNEL release"
		die "could not find the newest $CHANNEL release."
	fi
	# A failed update already wrote the new version to .env; try it again.
	last=$(sed -n 's/^state=//p' update/status 2>/dev/null || true)
	if [ "$last" = failed ]; then
		prev=$(sed -n 's/^from=//p' update/status)
		[ -z "$prev" ] || current=$prev
	fi
	if [ -n "$current" ] && ! newer "$latest" "$current" && [ "$last" != failed ]; then
		say "Genesis X $current is up to date ($CHANNEL channel, newest $latest)"
		write_status current "$current" "$latest"
		exit 0
	fi
	say "Updating Genesis X $current -> $latest"
	running=1
	write_status running "$current" "$latest"
	if ! fetch "https://raw.githubusercontent.com/$REPO/v$latest/install.sh" install.sh.next; then
		running=
		write_status failed "$current" "$latest" "could not download the installer of v$latest"
		die "could not download the installer of v$latest."
	fi
	if GX_DIR="$DIR" GX_VERSION="$latest" GX_CHANNEL="$CHANNEL" GX_UPDATING=1 sh install.sh.next "$mode"; then
		running=
		write_status done "$current" "$latest"
	else
		code=$?
		running=
		write_status failed "$current" "$latest" "the installer of v$latest exited with $code; see update.log"
	fi
	rm -f install.sh.next
	exit 0
fi

# --- checks ---------------------------------------------------------------
# as_root <command...>: run a command as root, through sudo when this is not root.
as_root() {
	if [ "$(id -u)" = 0 ]; then
		"$@"
	elif have sudo; then
		sudo "$@"
	else
		die "this needs root: run the script as root, or install sudo."
	fi
}
start_docker() {
	if have systemctl && [ -d /run/systemd/system ]; then
		as_root systemctl enable --now docker >/dev/null 2>&1 || as_root systemctl start docker
	elif have service; then
		as_root service docker start
	fi
}
# install_docker: Docker Engine and the Compose plugin, with Docker's install script.
install_docker() {
	[ "$(uname -s)" = Linux ] || die "Docker is not installed. Install Docker Desktop and run this again: https://docs.docker.com/get-docker/"
	[ "${GX_INSTALL_DOCKER:-1}" != 0 ] || die "Docker is not installed. Install it (https://docs.docker.com/engine/install/), or run this without GX_INSTALL_DOCKER=0."
	say "Docker is not installed; installing it with Docker's script (https://get.docker.com)"
	script=$(mktemp)
	fetch https://get.docker.com "$script" || { rm -f "$script"; die "could not download Docker's install script."; }
	if ! as_root sh "$script"; then
		rm -f "$script"
		die "Docker's install script failed (see above). Install Docker by hand: https://docs.docker.com/engine/install/"
	fi
	rm -f "$script"
	start_docker || true
	have docker || die "Docker was installed but the docker command is not on PATH; open a new shell and run this again."
	INSTALLED_DOCKER=1
}
# install_compose: only the Compose plugin, for a Docker without it (such as distribution packages).
install_compose() {
	[ "$(uname -s)" = Linux ] || die "the Docker Compose plugin is not installed (docker compose)."
	[ "${GX_INSTALL_DOCKER:-1}" != 0 ] || die "the Docker Compose plugin is not installed (docker compose)."
	case "$(uname -m)" in
	x86_64 | amd64) arch=x86_64 ;;
	aarch64 | arm64) arch=aarch64 ;;
	armv7l | armv7*) arch=armv7 ;;
	*) die "the Docker Compose plugin is not installed, and there is no build for $(uname -m); see https://docs.docker.com/compose/install/" ;;
	esac
	say "Installing the Docker Compose plugin"
	plugin=$(mktemp)
	fetch "https://github.com/docker/compose/releases/latest/download/docker-compose-linux-$arch" "$plugin" \
		|| { rm -f "$plugin"; die "could not download the Docker Compose plugin."; }
	as_root mkdir -p /usr/local/lib/docker/cli-plugins
	as_root install -m 0755 "$plugin" /usr/local/lib/docker/cli-plugins/docker-compose
	rm -f "$plugin"
}

INSTALLED_DOCKER=
have docker || install_docker
docker compose version >/dev/null 2>&1 || install_compose
docker compose version >/dev/null 2>&1 || die "the Docker Compose plugin is not installed (docker compose)."
if ! err=$(docker info 2>&1 >/dev/null); then
	case "$err" in
	*"permission denied"* | *"Permission denied"*)
		if [ -n "$INSTALLED_DOCKER" ] && [ "$(id -u)" != 0 ] && have sudo; then
			# Docker was just installed. This user gets the docker group, which takes effect at
			# the next login (and in the update cron jobs); until then this run uses sudo.
			as_root usermod -aG docker "$(id -un)" || true
			docker() { sudo docker "$@"; }
			docker info >/dev/null 2>&1 || die "cannot talk to Docker; see: sudo systemctl status docker"
			say "Added $(id -un) to the docker group; it takes effect at your next login."
		else
			die "$(id -un) may not use Docker. Run the script as root, with sudo in front of sh (not curl):
  curl -fsSL https://raw.githubusercontent.com/$REPO/main/install.sh | sudo sh
or add yourself to the docker group, log in again, and rerun:
  sudo usermod -aG docker $(id -un)"
		fi ;;
	*)
		# Installed but stopped: start it once.
		start_docker >/dev/null 2>&1 || true
		i=0
		until docker info >/dev/null 2>&1; do
			i=$((i + 1))
			[ "$i" -lt 10 ] || die "cannot talk to Docker; is it running? (sudo systemctl start docker)
$err"
			sleep 1
		done ;;
	esac
fi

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
# setup_auto_update: keep this release's installer in $DIR, schedule "install.sh watch"
# (updates asked for in the panel) and, unless GX_AUTO_UPDATE=0, the daily
# "install.sh update", and write update/info for the panel. Runs in $DIR after a
# successful install.
setup_auto_update() {
	want=${GX_AUTO_UPDATE:-$(get_env GX_AUTO_UPDATE)}
	[ "$want" = 0 ] || want=1
	set_env GX_AUTO_UPDATE "$want"
	tag="# genesis-x auto-update <$DIR>"
	# drop_ours: crontab lines without this install's jobs (including those of
	# installers that tagged them without the brackets).
	drop_ours() {
		crontab -l 2>/dev/null | awk -v a="# genesis-x auto-update $DIR" -v b="$tag" '
			{ n = length($0) - length(a) + 1 }
			n > 0 && substr($0, n) == a { next }
			index($0, b) { next }
			{ print }' || true
	}
	unschedule() { if have crontab; then drop_ours | crontab -; fi; }
	rm -f update/info
	if ! fetch "https://raw.githubusercontent.com/$REPO/v$VERSION/install.sh" install.sh.new 2>/dev/null \
		|| ! grep -q "install.sh watch" install.sh.new; then
		rm -f install.sh.new
		unschedule
		AUTO="off: the installer of v$VERSION cannot update itself"
		return 0
	fi
	mv install.sh.new install.sh
	chmod 700 install.sh
	if ! have crontab; then
		AUTO="off: crontab not found; run \"$DIR/install.sh update\" from a timer instead"
		return 0
	fi
	cron="PATH=/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin GX_DIR='$DIR' sh '$DIR/install.sh'"
	logto=">> '$DIR/update/update.log' 2>&1 $tag"
	lines="* * * * * $cron watch $logto"
	schedule=
	if [ "$want" = 1 ]; then
		# A random time of day, so hosts do not all update at once.
		n=$(od -An -tu2 -N2 /dev/urandom | tr -d ' ')
		min=$((n % 60))
		hour=$((n / 60 % 24))
		schedule=$(printf '%02d:%02d' "$hour" "$min")
		lines="$lines
$min $hour * * * $cron update $logto"
		AUTO="daily at $schedule, $CHANNEL channel (cron); GX_AUTO_UPDATE=0 turns it off"
	else
		AUTO="off (GX_AUTO_UPDATE=0); the panel can still update"
	fi
	(drop_ours; echo "$lines") | crontab -
	printf 'channel=%s\nauto_update=%s\nschedule=%s\nmode=%s\nversion=%s\n' \
		"$CHANNEL" "$want" "$schedule" "$MODE" "$VERSION" > update/info
}

# --- computers: containers or virtual machines -----------------------------
# choose_provider: GX_NODE_PROVIDER, else the install's, else asked on a terminal, else
# docker. Sets PROVIDER, keeps it in .env and writes the Compose override. Runs in $DIR.
choose_provider() {
	PROVIDER=${GX_NODE_PROVIDER:-$(get_env GX_NODE_PROVIDER)}
	if [ -z "$PROVIDER" ] && on_terminal; then
		say "How should the node on this host make computers?"
		tell "docker: containers. Light and quick to start; they share this host's kernel."
		tell "qemu:   virtual machines, each with its own kernel. Stronger isolation, more memory."
		if [ ! -e /dev/kvm ]; then
			tell "This host has no /dev/kvm (KVM), so QEMU would emulate the CPU: much slower."
		fi
		while :; do
			ask "Computers (docker/qemu)" docker
			case "$ANSWER" in
			docker | qemu) break ;;
			esac
			tell "Answer docker or qemu."
		done
		PROVIDER=$ANSWER
	fi
	case "${PROVIDER:=docker}" in
	docker) ;;
	qemu)
		case "$(uname -m)" in
		x86_64 | amd64 | aarch64 | arm64) ;;
		*) die "QEMU computers run on x86_64 and aarch64 hosts, not $(uname -m); use GX_NODE_PROVIDER=docker." ;;
		esac
		[ -e /dev/kvm ] || say "No /dev/kvm on this host: QEMU computers will be emulated, and slow." ;;
	*) die "GX_NODE_PROVIDER must be docker or qemu, not '$PROVIDER'." ;;
	esac
	set_env GX_NODE_PROVIDER "$PROVIDER"
	if [ -n "${GX_QEMU_DISK_GB:-}" ]; then
		case "$GX_QEMU_DISK_GB" in '' | *[!0-9]*) die "GX_QEMU_DISK_GB must be a number of GB, not '$GX_QEMU_DISK_GB'." ;; esac
		set_env GX_QEMU_DISK_GB "$GX_QEMU_DISK_GB"
	fi
	write_override
}

# ours <file>: whether the installer wrote the file.
ours() { head -n 1 "$1" 2>/dev/null | grep -q '^# Written by install.sh'; }

# write_override: with qemu, docker-compose.override.yml (which Compose reads by itself)
# turns the node service into a QEMU node. Otherwise the installer's override goes.
write_override() {
	if [ "$PROVIDER" != qemu ]; then
		if ours docker-compose.override.yml; then rm -f docker-compose.override.yml; fi
		return 0
	fi
	if [ -f docker-compose.override.yml ] && ! ours docker-compose.override.yml; then
		die "$DIR/docker-compose.override.yml is not the installer's; move it away to use GX_NODE_PROVIDER=qemu."
	fi
	{
		cat <<'EOF'
# Written by install.sh: the node makes computers as QEMU virtual machines
# (GX_NODE_PROVIDER=qemu in .env). Run the installer again to change that.
services:
  node:
    image: ghcr.io/pixelzx0/genesis-x:qemu-${GX_VERSION:-latest}
    # QEMU runs detached from gx-node; the init reaps it.
    init: true
    environment:
      GX_NODE_PROVIDER: qemu
      GX_QEMU_DISK_GB: ${GX_QEMU_DISK_GB:-40}
EOF
		if [ -e /dev/kvm ]; then
			printf '    devices: ["/dev/kvm:/dev/kvm"]\n'
		fi
	} > docker-compose.override.yml
}

# pull_node: pull the node image, and say so when a release has no QEMU node.
pull_node() {
	if ! docker compose pull node; then
		[ "$PROVIDER" != qemu ] || die "could not pull ghcr.io/pixelzx0/genesis-x:qemu-$VERSION; release $VERSION may have no QEMU node. Use a newer release, or GX_NODE_PROVIDER=docker."
		die "could not pull the node image."
	fi
}

# --- node -----------------------------------------------------------------
# The node's compose file. The node joins gx-net, the network its computers run on, so it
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
      GX_VERSION: ${GX_VERSION:-}
      # The panel asks for updates through this folder (see install.sh).
      GX_UPDATE_DIR: /var/lib/genesis-x/update
    volumes:
      - /var/run/docker.sock:/var/run/docker.sock
      - node:/var/lib/genesis-x/node
      - ./update:/var/lib/genesis-x/update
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
	mkdir -p update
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
	choose_provider

	server=$(get_env GX_SERVER)
	case "$server" in
	*://localhost* | *://127.*) die "GX_SERVER=$server would point at the node container itself; use an address other hosts can reach." ;;
	esac
	fetch "$server/api/healthz" >/dev/null 2>&1 \
		|| die "cannot reach the control plane at $server/api/healthz from this host."

	docker network inspect gx-net >/dev/null 2>&1 || docker network create gx-net >/dev/null
	say "Pulling the node image"
	pull_node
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
	if [ "$PROVIDER" = qemu ]; then
		images="Computers are QEMU virtual machines; each image's disk is pulled the first time a computer of it starts here."
	else
		images="Computer images are pulled the first time a computer starts here."
	fi
	cat <<EOF

  It shows as online under Admin > Nodes. $images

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

# --- listening ------------------------------------------------------------
check_port() {
	case "$1" in '' | *[!0-9]*) return 1 ;; esac
	[ "$1" -ge 1 ] && [ "$1" -le 65535 ]
}
# check_address <address>: empty (every address), IPv4 or IPv6.
check_address() {
	case "$1" in
	"") return 0 ;;
	*:*) case "$1" in *[!0-9a-fA-F:.]*) return 1 ;; esac ;;
	*) printf '%s\n' "$1" | grep -Eq '^(25[0-5]|2[0-4][0-9]|1?[0-9]?[0-9])(\.(25[0-5]|2[0-4][0-9]|1?[0-9]?[0-9])){3}$' ;;
	esac
}
# port_taken <port>: whether something on this host listens on the port (TCP).
port_taken() {
	if have ss; then
		ss -Htln 2>/dev/null | awk '{print $4}' | grep -q "[:.]$1\$"
	elif have netstat; then
		netstat -tln 2>/dev/null | awk '{print $4}' | grep -q "[:.]$1\$"
	else
		return 1
	fi
}
# free_port <port>: the next port after it that nothing listens on.
free_port() {
	p=$(($1 + 1))
	while port_taken "$p" && [ "$p" -lt 65535 ]; do p=$((p + 1)); done
	echo "$p"
}
own_server_running() {
	[ -f docker-compose.yml ] && [ -n "$(docker compose ps -q --status running server 2>/dev/null)" ]
}
# default_url: the panel's URL at this host's main address.
default_url() {
	if [ -n "$ADDRESS" ] && [ "$ADDRESS" != 0.0.0.0 ] && [ "$ADDRESS" != :: ]; then
		case "$ADDRESS" in
		127.* | ::1) host=localhost ;;
		*:*) host="[$ADDRESS]" ;;
		*) host=$ADDRESS ;;
		esac
	else
		# The address of the route to the internet, else the first one.
		host=$(ip -4 route get 1.1.1.1 2>/dev/null | sed -n 's/.* src \([^ ]*\).*/\1/p')
		[ -n "$host" ] || host=$(hostname -I 2>/dev/null | awk '{print $1}')
		[ -n "$host" ] || host=localhost
	fi
	echo "http://$host:$PORT"
}
taken_message() {
	echo "port $1 on this host is in use by another program (see: sudo ss -ltnp 'sport = :$1').
Stop it, or choose another port: run the install command again on a terminal and answer the questions,
or give the port, for example:
  curl -fsSL https://raw.githubusercontent.com/$REPO/main/install.sh | sudo GX_PORT=$(free_port "$1") sh"
}

# --- files ----------------------------------------------------------------
mkdir -p "$DIR"
cd "$DIR"
fetch "https://raw.githubusercontent.com/$REPO/v$VERSION/deploy/docker-compose.yml" docker-compose.yml.new \
	|| die "release v$VERSION not found."
# This compose file runs released images only; building from source needs the repository.
# Compose files before 0.1.3 have the port fixed at 8080; let GX_ADDRESS/GX_PORT set it there too.
sed -e '/^ *build: /d' -e 's/"8080:8080"/"${GX_PUBLISH:-8080}:8080"/' docker-compose.yml.new > docker-compose.yml
rm -f docker-compose.yml.new

mkdir -p update
touch .env
chmod 600 .env
# Secrets are made once and kept on upgrade: changing them later locks you out of the
# database (POSTGRES_PASSWORD) or of stored provider keys (GX_MASTER_KEY).
[ -n "$(get_env POSTGRES_PASSWORD)" ] || set_env POSTGRES_PASSWORD "$(random_hex 24)"
[ -n "$(get_env GX_MASTER_KEY)" ] || set_env GX_MASTER_KEY "$(random_b64 32)"
set_env GX_MODE server
set_env GX_CHANNEL "$CHANNEL"
set_env GX_VERSION "$VERSION"
# Where the panel listens on this host: GX_ADDRESS and GX_PORT, else the install's,
# else asked on a terminal, else every address and port 8080.
OLD_ADDRESS=$(get_env GX_ADDRESS)
OLD_PORT=$(get_env GX_PORT)
OLD_URL=$(get_env GX_PUBLIC_URL)
# Installs before 0.1.3 have no GX_PORT and listen on 8080.
[ -n "$OLD_PORT" ] || [ -z "$(get_env GX_MODE)" ] || OLD_PORT=8080
ADDRESS=${GX_ADDRESS-$OLD_ADDRESS}
PORT=${GX_PORT:-$(get_env GX_PORT)}

if [ -z "$PORT" ] && on_terminal; then
	say "Where should the panel listen? (Enter keeps the value in brackets)"
	while :; do
		ask "Address (0.0.0.0: every network, 127.0.0.1: this host only)" "${ADDRESS:-0.0.0.0}"
		check_address "$ANSWER" && break
		tell "Give an IP address of this host, such as 0.0.0.0 or 127.0.0.1."
	done
	ADDRESS=$ANSWER
	[ "$ADDRESS" != 0.0.0.0 ] || ADDRESS=
	suggest=${OLD_PORT:-8080}
	while :; do
		ask "Port" "$suggest"
		if ! check_port "$ANSWER"; then
			tell "Give a port number from 1 to 65535."
			continue
		fi
		if port_taken "$ANSWER"; then
			tell "Port $ANSWER is in use by another program."
			suggest=$(free_port "$ANSWER")
			continue
		fi
		break
	done
	PORT=$ANSWER
	if [ -z "${GX_PUBLIC_URL:-}" ]; then
		url=$OLD_URL
		case "$url" in "" | http://localhost:*) url=$(default_url) ;; esac
		ask "URL people open the panel at" "$url"
		GX_PUBLIC_URL=$ANSWER
	fi
fi
PORT=${PORT:-${OLD_PORT:-8080}}
check_port "$PORT" || die "GX_PORT must be a port number from 1 to 65535, not '$PORT'."
check_address "$ADDRESS" || die "GX_ADDRESS must be an IP address of this host, not '$ADDRESS'."
case "$ADDRESS" in
"") PUBLISH=$PORT ;;
*:*) PUBLISH="[$ADDRESS]:$PORT" ;;
*) PUBLISH="$ADDRESS:$PORT" ;;
esac
# Catch a taken port before pulling images, unless it is this install's own server.
if [ "$PORT" != "$OLD_PORT" ] || ! own_server_running; then
	port_taken "$PORT" && die "$(taken_message "$PORT")"
fi
set_env GX_ADDRESS "$ADDRESS"
set_env GX_PORT "$PORT"
set_env GX_PUBLISH "$PUBLISH"
if [ -n "${GX_PUBLIC_URL:-}" ]; then
	set_env GX_PUBLIC_URL "$GX_PUBLIC_URL"
elif [ -z "$OLD_URL" ] || [ "$OLD_URL" = "http://localhost:${OLD_PORT:-8080}" ]; then
	# The default URL follows the port.
	set_env GX_PUBLIC_URL "http://localhost:$PORT"
fi
[ -z "${GX_NODE_TOKEN:-}" ] || set_env GX_NODE_TOKEN "$GX_NODE_TOKEN"
[ -z "${GX_NODE_NAME:-}" ] || set_env GX_NODE_NAME "$GX_NODE_NAME"

# A node on this host: GX_LOCAL_NODE, else the install's choice, else asked on a terminal.
# The installer makes its join token, and the server registers it when it starts, so the
# node joins before anyone has signed in. Compose files before 0.1.4 cannot do that.
LOCAL=${GX_LOCAL_NODE:-$(get_env GX_LOCAL_NODE)}
grep -q GX_LOCAL_NODE_TOKEN docker-compose.yml && CAN_LOCAL=1 || CAN_LOCAL=
if [ -z "$LOCAL" ] && [ -n "$CAN_LOCAL" ] && [ -z "$(get_env GX_NODE_TOKEN)" ] \
	&& on_terminal; then
	say "Run a node on this host too? Computers then run here. (Nodes on other hosts can be added later.)"
	while :; do
		ask "Node on this host (y/n)" y
		case "$ANSWER" in
		y | Y | yes) LOCAL=1 && break ;;
		n | N | no) LOCAL=0 && break ;;
		esac
		tell "Answer y or n."
	done
fi
case "$LOCAL" in
"" | 0 | 1) ;;
*) die "GX_LOCAL_NODE must be 1 or 0, not '$LOCAL'." ;;
esac
LOCAL_TOKEN=$(get_env GX_LOCAL_NODE_TOKEN)
if [ "$LOCAL" = 1 ] && [ -z "$LOCAL_TOKEN" ] && [ -z "$(get_env GX_NODE_TOKEN)" ]; then
	[ -n "$CAN_LOCAL" ] || die "release $VERSION cannot set up a node by itself (0.1.4 and later can).
Add one from Admin > Nodes > Add node instead, or install without GX_LOCAL_NODE."
	LOCAL_TOKEN=gxn_$(random_hex 24)
	set_env GX_LOCAL_NODE_TOKEN "$LOCAL_TOKEN"
	set_env GX_NODE_TOKEN "$LOCAL_TOKEN"
	if [ -z "$(get_env GX_NODE_NAME)" ]; then
		name=$(hostname 2>/dev/null || uname -n)
		name=$(printf '%s' "$name" | tr -c 'A-Za-z0-9._-' '-')
		set_env GX_NODE_NAME "${name:-local-docker}"
	fi
elif [ "$LOCAL" = 0 ] && [ -n "$LOCAL_TOKEN" ]; then
	# Turned off: stop the node this installer set up. It stays listed as offline
	# under Admin > Nodes until it is deleted there.
	[ "$(get_env GX_NODE_TOKEN)" != "$LOCAL_TOKEN" ] || unset_env GX_NODE_TOKEN
	unset_env GX_LOCAL_NODE_TOKEN
	if [ -f docker-compose.yml ]; then docker compose rm -sf node >/dev/null 2>&1 || true; fi
fi
[ -z "$LOCAL" ] || set_env GX_LOCAL_NODE "$LOCAL"
if [ -n "$(get_env GX_NODE_TOKEN)" ]; then
	choose_provider
else
	PROVIDER=docker
	write_override
fi

# --- start ----------------------------------------------------------------
SERVICES="postgres server"
[ -z "$(get_env GX_NODE_TOKEN)" ] || SERVICES="$SERVICES node"
say "Pulling images"
docker compose pull postgres server
case "$SERVICES" in *node) pull_node ;; esac
say "Starting $SERVICES"
# shellcheck disable=SC2086
if ! docker compose up -d $SERVICES 2>.up.err; then
	cat .up.err >&2
	if grep -q 'address already in use\|port is already allocated' .up.err; then
		rm -f .up.err
		die "$(taken_message "$PORT")"
	fi
	rm -f .up.err
	die "docker compose could not start $SERVICES."
fi
rm -f .up.err

say "Waiting for the server"
url=http://localhost:$PORT/api/healthz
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
if [ -n "$(get_env GX_LOCAL_NODE_TOKEN)" ]; then
	cat <<EOF
  2. Node $(get_env GX_NODE_NAME) runs on this host; it shows under Admin > Nodes. Add nodes on
     other hosts there too (Add node).
EOF
elif [ -z "$(get_env GX_NODE_TOKEN)" ]; then
	echo "  2. Add a node to run computers on: Admin > Nodes > Add node."
	[ -z "$CAN_LOCAL" ] || cat <<EOF
     For one on this host, run:
       curl -fsSL https://raw.githubusercontent.com/$REPO/main/install.sh | sudo GX_LOCAL_NODE=1 sh
EOF
fi
cat <<EOF

  Settings and secrets: $DIR/.env (keep GX_MASTER_KEY; it encrypts stored provider keys)
  Logs:        cd $DIR && docker compose logs -f server
  Auto-update: $AUTO
  Upgrade now: $DIR/install.sh update
  Stop:        cd $DIR && docker compose down
EOF
