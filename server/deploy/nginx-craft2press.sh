#!/usr/bin/env bash
# Adds https://craft2press.com/daytracker/ -> 127.0.0.1:8787 to the existing public site.
# Backs up the site file, adds one include line, tests nginx, and rolls back if the test fails.
set -euo pipefail

SITE=/etc/nginx/sites-available/craft2press-public
SNIPPET=/etc/nginx/snippets/daytracker.conf
INCLUDE_LINE='    include snippets/daytracker.conf;'

install -d /etc/nginx/snippets
cat > "$SNIPPET" <<'EOF'
# Store Day Tracker sync server (managed by server/deploy/nginx-craft2press.sh)
location = /daytracker { return 301 /daytracker/; }
location /daytracker/ {
    limit_req zone=api_limit burst=50 nodelay;
    proxy_pass         http://127.0.0.1:8787/;
    proxy_http_version 1.1;
    proxy_set_header   Host $host;
    proxy_set_header   X-Real-IP $remote_addr;
    proxy_set_header   X-Forwarded-For $proxy_add_x_forwarded_for;
    proxy_set_header   X-Forwarded-Proto https;
    proxy_read_timeout 30;
    client_max_body_size 5m;
}
EOF

if grep -qF 'include snippets/daytracker.conf;' "$SITE"; then
  echo "==> nginx already includes the daytracker snippet"
else
  BACKUP="$SITE.bak-daytracker-$(date +%Y%m%d%H%M%S)"
  cp -a "$SITE" "$BACKUP"
  echo "==> Backed up $SITE to $BACKUP"
  # Insert before the closing brace of the LAST server block (the HTTPS one).
  last=$(grep -n '^}' "$SITE" | tail -1 | cut -d: -f1)
  sed -i "${last}i\\${INCLUDE_LINE}" "$SITE"
  if ! nginx -t 2>&1; then
    echo "!! nginx config test failed - restoring backup"
    cp -a "$BACKUP" "$SITE"
    exit 1
  fi
fi
nginx -t
systemctl reload nginx
echo "==> nginx reloaded. Sync server: https://craft2press.com/daytracker/health"
