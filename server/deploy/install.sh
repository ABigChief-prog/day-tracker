#!/usr/bin/env bash
# Installs / updates the Day Tracker sync server on Ubuntu (run with sudo from the repo checkout).
#   sudo PUBLIC_URL=https://example.com/daytracker bash server/deploy/install.sh
# Safe to re-run for updates: rebuilds, replaces the binary, restarts the service. Data is kept.
set -euo pipefail

PUBLIC_URL="${PUBLIC_URL:?Set PUBLIC_URL, e.g. https://example.com/daytracker}"
APP_ORIGIN="${APP_ORIGIN:-https://abigchief-prog.github.io}"
APP_URL="${APP_URL:-https://abigchief-prog.github.io/day-tracker/}"
PORT="${PORT:-8787}"
SRC_DIR="$(cd "$(dirname "$0")/../.." && pwd)"
BUILD_USER="${SUDO_USER:-$(id -un)}"

echo "==> Build tools"
apt-get update -qq
apt-get install -y -qq build-essential pkg-config curl >/dev/null

echo "==> Rust toolchain for $BUILD_USER"
if ! sudo -u "$BUILD_USER" bash -lc 'command -v cargo' >/dev/null 2>&1; then
  sudo -u "$BUILD_USER" bash -lc 'curl --proto "=https" --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y --profile minimal'
fi

echo "==> Building server (first build takes a few minutes)"
sudo -u "$BUILD_USER" bash -lc "cd '$SRC_DIR' && cargo build --release -p day_tracker_server"

echo "==> Installing"
id daytracker >/dev/null 2>&1 || useradd --system --home /var/lib/daytracker --shell /usr/sbin/nologin daytracker
install -d -o daytracker -g daytracker -m 750 /var/lib/daytracker
install -d -m 755 /opt/daytracker
install -m 755 "$SRC_DIR/target/release/day_tracker_server" /opt/daytracker/day_tracker_server

cat > /etc/daytracker.env <<EOF
DAYTRACKER_DB=/var/lib/daytracker/daytracker.db
DAYTRACKER_ADDR=127.0.0.1:$PORT
DAYTRACKER_ORIGINS=$APP_ORIGIN
DAYTRACKER_APP_URL=$APP_URL
DAYTRACKER_PUBLIC_URL=$PUBLIC_URL
EOF
chmod 644 /etc/daytracker.env

install -m 644 "$SRC_DIR/server/deploy/daytracker.service" /etc/systemd/system/daytracker.service

# Admin helper: runs commands as the service user with the same settings.
cat > /usr/local/bin/daytracker-admin <<'EOF'
#!/usr/bin/env bash
# Usage: sudo daytracker-admin add-store --region 147 --name "R-Store" --number 4473
set -a; . /etc/daytracker.env; set +a
exec sudo -E -u daytracker /opt/daytracker/day_tracker_server "$@"
EOF
chmod 755 /usr/local/bin/daytracker-admin

systemctl daemon-reload
systemctl enable --now daytracker
systemctl restart daytracker
sleep 1
curl -fsS "http://127.0.0.1:$PORT/health" >/dev/null && echo "==> Server is running on 127.0.0.1:$PORT"
echo
echo "Next: add the nginx location from server/deploy/nginx-location.conf to the HTTPS site,"
echo "      run 'sudo nginx -t && sudo systemctl reload nginx', then create codes with:"
echo "      sudo daytracker-admin add-rm --region 147 --name \"Your RM\""
