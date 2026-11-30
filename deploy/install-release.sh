#!/usr/bin/env bash
set -euo pipefail

version=$1
commit=$2
checksum=$3
host=$4
app=/data/apps/lottery-lab
archive="/tmp/lottery-lab-$version.tar.gz"
release="$app/releases/$version"
unit=/etc/systemd/system/lottery-lab.service
snippet=/etc/nginx/snippets/lottery-lab.locations.conf
backup="$app/shared/deploy-history/$version"

[[ $version =~ ^[0-9]{8}T[0-9]{6}Z-[0-9a-f]{40}$ ]]
[[ $commit =~ ^[0-9a-f]{40}$ && $checksum =~ ^[0-9a-f]{64}$ && $host =~ ^[0-9.]+$ ]]
exec 9>"$app/shared/deploy.lock"
flock -x 9

previous=$(readlink "$app/current")
test -d "$app/$previous"
test -f "$unit"
test -f "$snippet"
printf '%s  %s\n' "$checksum" "$archive" | sha256sum -c -

staging=$(mktemp -d "$app/releases/.staging.XXXXXX")
switched=0
unit_changed=0
snippet_changed=0
complete=0

finish() {
  status=$?
  trap - EXIT
  set +e
  if [[ $complete == 0 ]]; then
    if [[ $switched == 1 ]]; then
      ln -s "$previous" "$app/.rollback-$version" &&
        mv -Tf "$app/.rollback-$version" "$app/current"
    fi
    if [[ $unit_changed == 1 ]]; then
      sudo -n install -m 0644 "$backup/lottery-lab.service" "$unit"
      sudo -n systemctl daemon-reload
    fi
    if [[ $switched == 1 ]]; then
      sudo -n systemctl restart lottery-lab.service
    fi
    if [[ $snippet_changed == 1 ]]; then
      sudo -n install -m 0644 "$backup/nginx.locations.conf" "$snippet"
      sudo -n nginx -t && sudo -n systemctl reload nginx
    fi
  fi
  rm -f -- "$archive"
  if [[ -d $staging ]]; then
    rm -rf -- "$staging"
  fi
  exit "$status"
}
trap finish EXIT

tar --no-same-owner -xzf "$archive" -C "$staging"
test "$(cat "$staging/BUILD_COMMIT")" = "$commit"
test -x "$staging/lottery-lab"
test -f "$staging/web/dist/index.html"
test ! -e "$release"
chmod 0755 "$staging"
mv -T "$staging" "$release"
install -d -m 0755 "$backup"

if ! cmp -s "$release/deploy/lottery-lab.service" "$unit"; then
  cp -- "$unit" "$backup/lottery-lab.service"
  unit_changed=1
  sudo -n install -m 0644 "$release/deploy/lottery-lab.service" "$unit"
fi
if ! cmp -s "$release/deploy/nginx.locations.conf" "$snippet"; then
  cp -- "$snippet" "$backup/nginx.locations.conf"
  snippet_changed=1
  sudo -n install -m 0644 "$release/deploy/nginx.locations.conf" "$snippet"
  sudo -n nginx -t
fi

ln -s "releases/$version" "$app/.next-$version"
mv -Tf "$app/.next-$version" "$app/current"
switched=1
if [[ $unit_changed == 1 ]]; then
  sudo -n systemctl daemon-reload
fi
sudo -n systemctl restart lottery-lab.service
if [[ $snippet_changed == 1 ]]; then
  sudo -n systemctl reload nginx
fi

request() {
  curl -fsS --connect-timeout 3 --max-time 6 \
    --connect-to "$host:443:127.0.0.1:443" "https://$host/lottery-lab/$1"
}
for attempt in {1..12}; do
  if request api/health 2>/dev/null | grep -Fq '{"ok":true}'; then
    page=$(request '')
    asset=$(sed -n 's/.*src="\.\/\(assets\/[^"]*\.js\)".*/\1/p' <<< "$page")
    test -n "$asset"
    request "$asset" >/dev/null
    systemctl is-active --quiet lottery-lab.service
    complete=1
    printf 'Active release %s\n' "$version"
    exit 0
  fi
  sleep 0.5
done
sudo -n journalctl -u lottery-lab.service -n 25 --no-pager >&2
exit 1
