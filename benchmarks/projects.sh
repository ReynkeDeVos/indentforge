#!/usr/bin/env bash
# projects.sh <indentforge> [project...]: formats ten real projects and compares the rejected files
# with projects.txt. A second pass must not change anything.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
bin=$(realpath "$1")
shift
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
failed=0
while read -r name url revision; do
  [[ $# -eq 0 || " $* " == *" $name "* ]] || continue
  git init -q "$work/$name"
  cd "$work/$name"
  git fetch -q --depth 1 "$url" "$revision"
  git -c core.autocrlf=false -c advice.detachedHead=false checkout -q FETCH_HEAD
  status=0
  "$bin" format --no-cache . >/dev/null 2>"$work/errors" || status=$?
  grep -oP '^indentforge: \./\K[^:]+' "$work/errors" | sort -u >"$work/rejected" || true
  sed -n "s|^! $name/||p" "$here/projects.txt" | sort >"$work/expected"
  "$bin" check --no-cache . >"$work/second" 2>"$work/second-errors" || status=$((status > $? ? status : $?))
  echo "$name: $("$bin" list-files . | wc -l) files, $(wc -l <"$work/rejected") rejected"
  # An error without a file name.
  if grep '^indentforge: [^.]' "$work/errors"; then
    failed=1
  fi
  # `<` was accepted for the first time, `>` is new trouble.
  if ! diff "$work/expected" "$work/rejected" || ! diff "$work/errors" "$work/second-errors" ||
    [[ -s $work/second || $status -gt 2 || $status -ne 0 && ! -s $work/expected ]]; then
    echo "$name: exit status $status"
    cat "$work/errors" "$work/second"
    failed=1
  fi
  cd "$work"
  rm -rf "${work:?}/$name"
done < <(grep '^[A-Za-z]' "$here/projects.txt")
exit "$failed"
