#!/usr/bin/env bash
# Regression checks for .github/scripts/validate-semver.sh and its wiring in
# bump.yml and release.yml.
set -euo pipefail

repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
validator="$repo_root/.github/scripts/validate-semver.sh"

failures=0

assert_accept() {
  local mode="$1" value="$2"
  if ! "$validator" "$mode" "$value"; then
    echo "FAIL: expected $mode '$value' to be accepted" >&2
    failures=$((failures + 1))
  fi
}

assert_reject() {
  local mode="$1" value="$2"
  if "$validator" "$mode" "$value"; then
    echo "FAIL: expected $mode '$value' to be rejected" >&2
    failures=$((failures + 1))
  fi
}

valid_versions=(
  "0.0.0"
  "0.12.0"
  "1.2.3"
  "1.2.3-rc.1"
  "1.2.3-rc.1+build.5"
  "1.2.3+build.5"
  "1.2.3+001"
  "1.2.3-0"
  "1.2.3-0a.1"
  "1.2.3-alpha-1.0+exp.sha.5114f85"
)

for v in "${valid_versions[@]}"; do
  assert_accept --version "$v"
  assert_accept --tag "v$v"
done

invalid_versions=(
  ""
  "01.2.3"
  "1.02.3"
  "1.2.03"
  "1.2.3-01"
  "1.2.3-rc.01"
  "1.2.3-"
  "1.2.3-rc."
  "1.2.3-.rc"
  "1.2.3-rc..1"
  "1.2.3+"
  "1.2.3+build."
  "1.2.3+.build"
  "1.2.3+build..5"
  "1.2.3+a+b"
  "1.2"
  "1.2.3.4"
  '0.0.0$(touch${IFS}/tmp/canary)'
  $'1.2.3\nevil=1'
  $'1.2.3\r'
  "--tag"
)

for v in "${invalid_versions[@]}"; do
  assert_reject --version "$v"
  assert_reject --tag "v$v"
done

# Prefix handling between --tag and --version modes
assert_reject --tag "1.2.3"
assert_reject --tag "vv1.2.3"
assert_reject --version "v1.2.3"

# Verify bump.yml and both release.yml checks use the shared validator
if ! grep -Fq './.github/scripts/validate-semver.sh --version "$VERSION"' "$repo_root/.github/workflows/bump.yml"; then
  echo "FAIL: bump.yml does not invoke validate-semver.sh --version" >&2
  failures=$((failures + 1))
fi

release_tag_checks="$(grep -Fc './.github/scripts/validate-semver.sh --tag ' "$repo_root/.github/workflows/release.yml" || true)"
if [ "$release_tag_checks" -lt 2 ]; then
  echo "FAIL: release.yml should invoke validate-semver.sh --tag in both Resolve release metadata and finalize-manifest (found $release_tag_checks)" >&2
  failures=$((failures + 1))
fi

if ! grep -Fq 'TAG: ${{ inputs.tag || github.ref_name }}' "$repo_root/.github/workflows/release.yml"; then
  echo "FAIL: release.yml must pass inputs.tag || github.ref_name via env.TAG" >&2
  failures=$((failures + 1))
fi

if [ "$failures" -ne 0 ]; then
  echo "$failures SemVer validation regression check(s) failed." >&2
  exit 1
fi

echo "All SemVer validation regression checks passed."
