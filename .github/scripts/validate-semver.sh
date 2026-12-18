#!/usr/bin/env bash
# Validates a SemVer 2.0.0 version (--version) or v-prefixed release tag (--tag).
# Shared by bump.yml and release.yml so bump, release metadata, and
# finalize-manifest all enforce the exact same SemVer 2.0.0 grammar.
set -euo pipefail

if [ "$#" -ne 2 ]; then
  echo "Usage: $0 (--version|--tag) <value>" >&2
  exit 2
fi

mode="$1"
value="$2"

case "$mode" in
  --version) ;;
  --tag)
    case "$value" in
      v*) value="${value#v}" ;;
      *) exit 1 ;;
    esac
    ;;
  *)
    echo "Usage: $0 (--version|--tag) <value>" >&2
    exit 2
    ;;
esac

# Reject embedded newlines/CR explicitly before regex matching.
case "$value" in
  *$'\n'*|*$'\r'*) exit 1 ;;
esac

# Official SemVer 2.0.0 grammar in POSIX ERE:
# - MAJOR.MINOR.PATCH: non-negative integers without leading zeros
# - Optional -PRERELEASE: dot-separated identifiers; numeric identifiers cannot have leading zeros
# - Optional +BUILD: dot-separated [0-9A-Za-z-]+ identifiers
semver_re='^(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)(-(0|[1-9][0-9]*|[0-9]*[A-Za-z-][0-9A-Za-z-]*)(\.(0|[1-9][0-9]*|[0-9]*[A-Za-z-][0-9A-Za-z-]*))*)?(\+[0-9A-Za-z-]+(\.[0-9A-Za-z-]+)*)?$'

[[ "$value" =~ $semver_re ]]
