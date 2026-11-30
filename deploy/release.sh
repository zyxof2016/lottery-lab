#!/usr/bin/env bash
set -euo pipefail

cd -- "$(dirname -- "$0")/.."
if (( $# > 1 )); then
  printf 'Usage: %s ["commit message"]\n' "$0" >&2
  exit 2
fi
message=''
if (( $# == 1 )); then
  message=$1
fi
if [[ $(git branch --show-current) != main ]]; then
  printf '%s\n' 'Run a production release from main.' >&2
  exit 2
fi
if ! git diff --quiet || [[ -n $(git ls-files --others --exclude-standard) ]]; then
  printf '%s\n' 'Stage the intended release changes and use a clean checkout for other work.' >&2
  exit 2
fi
if ! git diff --cached --quiet && [[ -z $message ]]; then
  printf '%s\n' 'Supply a commit message for the staged changes.' >&2
  exit 2
fi

git diff --cached --check
cargo fmt --check
cargo test --locked
npm --prefix web ci --prefer-offline --no-audit --no-fund
npm --prefix web run build
cargo build --release --locked

if ! git diff --cached --quiet; then
  git commit -m "$message"
fi
if [[ -n $(git status --porcelain) ]]; then
  printf '%s\n' 'The checkout changed while building. Release stopped.' >&2
  exit 2
fi
commit=$(git rev-parse HEAD)
GIT_TERMINAL_PROMPT=0 git push origin main
test "$(GIT_TERMINAL_PROMPT=0 git ls-remote --exit-code origin refs/heads/main | cut -f 1)" = "$commit"

target=ubuntu@1.14.208.189
host=1.14.208.189
version="$(date -u +%Y%m%dT%H%M%SZ)-$commit"
stage=$(mktemp -d /tmp/lottery-lab-publish.XXXXXX)
socket="$stage/ssh"
cleanup() {
  ssh -S "$socket" -O exit "$target" >/dev/null 2>&1 || :
  rm -rf -- "$stage"
}
trap cleanup EXIT

mkdir -p "$stage/payload/web"
install -m 0755 target/release/lottery-lab "$stage/payload/lottery-lab"
cp -a web/dist "$stage/payload/web/dist"
cp -a deploy "$stage/payload/deploy"
printf '%s\n' "$commit" > "$stage/payload/BUILD_COMMIT"
archive="lottery-lab-$version.tar.gz"
tar -C "$stage/payload" -czf "$stage/$archive" lottery-lab BUILD_COMMIT web deploy
checksum=$(sha256sum "$stage/$archive" | cut -d ' ' -f 1)

connected=0
for timeout in 6 8 10; do
  if ssh -M -S "$socket" -fN -o ControlPersist=120 -o BatchMode=yes \
    -o StrictHostKeyChecking=yes -o ConnectTimeout="$timeout" "$target"; then
    connected=1
    break
  fi
done
test "$connected" -eq 1
scp -o "ControlPath=$socket" -o BatchMode=yes "$stage/$archive" "$target:/tmp/$archive"
ssh -S "$socket" -o BatchMode=yes "$target" \
  "bash -s -- '$version' '$commit' '$checksum' '$host'" < deploy/install-release.sh
curl --noproxy '*' -fsS --connect-timeout 5 --max-time 8 --retry 2 --retry-all-errors \
  "https://$host/lottery-lab/api/health" | grep -Fq '{"ok":true}'
printf 'Published %s at https://%s/lottery-lab/\n' "$commit" "$host"
