# Releasing Tile

Pushing a `v*` tag triggers [`.github/workflows/release.yml`](../.github/workflows/release.yml), which creates a **draft** GitHub Release, builds and verifies the universal macOS `.dmg` and Windows NSIS `-setup.exe`, attaches build provenance attestations, and publishes automatically when all jobs pass. Pre-release tags (`v0.12.0-rc.1`) publish without being marked `latest`.

Updater signing and macOS Developer ID signing + notarization are mandatory (replacing macOS builds with a different signature invalidates Accessibility permissions). Windows builds are Authenticode-signed when all six `AZURE_*` secrets exist; otherwise the workflow publishes an unsigned installer and notes that in the release body.

## Cutting a release

`Cargo.toml`, `apps/tile/tauri.conf.json`, and `apps/tile/ui/package.json` must all match the tag version.

1. **Bump versions via PR** ([`bump.yml`](../.github/workflows/bump.yml)):

   ```sh
   gh workflow run bump.yml -f version=0.12.0
   ```

   > [!NOTE]
   > Requires **Settings ▸ Actions ▸ General ▸ Allow GitHub Actions to create and approve pull requests**. Because `GITHUB_TOKEN` PRs do not run workflows automatically, click **Approve workflows to run** on the PR (or close/reopen it if checks did not queue) before merging.

2. **Merge the PR, then tag `main`:**

   ```sh
   git checkout main && git pull
   git tag v0.12.0
   git push origin v0.12.0
   ```

3. **Monitor the release:**

   ```sh
   gh run list --workflow=release.yml --limit 1
   gh run watch <run-id>
   ```

If a job fails on a transient or credential issue, the release stays a draft and can be re-run via `gh workflow run release.yml -f tag=v0.12.0` (`release.yml` checks out the tag, so source fixes on `main` require a new version bump and tag). Never mutate assets on an already-published release (`latest.json` clients rely on them).

## One-time updater signing setup

Tauri verifies in-app update archives with a dedicated minisign keypair:

1. Generate keys: `apps/tile/ui/node_modules/.bin/tauri signer generate --write-keys ~/.tauri/tile.key`
2. Copy the single-line base64 contents of `tile.key.pub` into `plugins.updater.pubkey` in `apps/tile/tauri.conf.json`.
3. Set repository secrets:
   - `TAURI_SIGNING_PRIVATE_KEY` — full contents of `tile.key`
   - `TAURI_SIGNING_PRIVATE_KEY_PASSWORD` — key password
4. Keep the encrypted `~/.tauri/tile.key` backup (password stored in keychain service `dev.tile.tile.updater-key`) and delete any unencrypted scratch copy. Losing this key breaks in-app updates for existing installs; rotating requires shipping the new public key signed by the old key.

## One-time macOS signing setup

Requires a **Developer ID Application** certificate (not Installer/Distribution) from a paid Apple Developer account and an app-specific password from <https://appleid.apple.com>.

```sh
base64 -i certificate.p12 | pbcopy           # APPLE_CERTIFICATE (single line); delete .p12 afterwards
security find-identity -v -p codesigning     # APPLE_SIGNING_IDENTITY & 10-char APPLE_TEAM_ID
```

| Secret | Value |
| --- | --- |
| `APPLE_CERTIFICATE` | Single-line base64 of the exported `.p12` |
| `APPLE_CERTIFICATE_PASSWORD` | `.p12` export password |
| `APPLE_SIGNING_IDENTITY` | `Developer ID Application: Your Name (ABCDE12345)` |
| `APPLE_ID` | Apple ID email |
| `APPLE_PASSWORD` | App-specific password (`abcd-efgh-ijkl-mnop`) |
| `APPLE_TEAM_ID` | 10-character team ID |

`release.yml` aborts up front if `APPLE_CERTIFICATE`, `APPLE_CERTIFICATE_PASSWORD`, `APPLE_ID`, `APPLE_PASSWORD`, or `APPLE_TEAM_ID` is missing. Certificates expire after 5 years.

## One-time Windows signing setup

Windows builds use [Azure Artifact Signing](https://learn.microsoft.com/azure/artifact-signing/) ([#155](https://github.com/filipmares/tile/issues/155)) on a paid Pay-As-You-Go or Enterprise subscription (free/trial/MSDN subscriptions are rejected; Individual validation requires billing **Account Type = Individual** with a US/Canada address matching government ID).

```sh
az login
az extension add --name artifact-signing
az account set --subscription <subscription-id>
az provider register --namespace Microsoft.CodeSigning
az group create --name tile-signing --location westus2
az artifact-signing create --name <account> --resource-group tile-signing --location westus2 --sku Basic

account_id=$(az artifact-signing show --name <account> -g tile-signing --query id -o tsv)
az artifact-signing show --name <account> -g tile-signing --query accountUri -o tsv # AZURE_ARTIFACT_SIGNING_ENDPOINT
az role assignment create --assignee "$(az ad signed-in-user show --query id -o tsv)" \
  --role "Artifact Signing Identity Verifier" --scope "$account_id"
# Complete Public identity validation in Azure Portal, then create the profile & SP:
az artifact-signing certificate-profile create -g tile-signing --account-name <account> \
  --name <profile> --profile-type PublicTrust --identity-validation-id <validation-id>
az ad sp create-for-rbac --name tile-release-signing --years 1 \
  --role "Artifact Signing Certificate Profile Signer" \
  --scopes "$account_id/certificateProfiles/<profile>"
az role assignment create --assignee <appId> --role Reader --scope "$account_id"
```

Rotate the client secret annually with `az ad app credential reset --id <appId> --years 1` and update `AZURE_CLIENT_SECRET`.

| Secret | Value |
| --- | --- |
| `AZURE_CLIENT_ID` | Service principal `appId` |
| `AZURE_CLIENT_SECRET` | Service principal `password` |
| `AZURE_TENANT_ID` | `tenant` ID |
| `AZURE_ARTIFACT_SIGNING_ENDPOINT` | Account `accountUri` (e.g. `https://wus2.codesigning.azure.net/`) |
| `AZURE_ARTIFACT_SIGNING_ACCOUNT` | Signing account name |
| `AZURE_ARTIFACT_SIGNING_CERTIFICATE_PROFILE` | Certificate profile name |

[`configure-windows-signing`](../.github/actions/configure-windows-signing/action.yml) writes `signCommand` into a temporary `apps/tile/tauri.signing.conf.json` overlay so both the inner `tile.exe` and setup `.exe` are signed in CI without breaking local builds. Deleting any of the six secrets disables Windows signing; once all six are set, run `windows-signing-check.yml` before tagging because signing failures hold the release in draft.

### Validate signing without publishing

[`windows-signing-check.yml`](../.github/workflows/windows-signing-check.yml) runs a read-only build + sign + installer verification without touching GitHub Releases:

```sh
gh workflow run windows-signing-check.yml --ref main
gh run list --workflow=windows-signing-check.yml --limit 1
gh run watch <run-id>
gh run download <run-id> --name tile-signed-installer --dir tile-signed-installer
```

To test SmartScreen locally on the downloaded `installed`-mode artifact (confirming it shows the validated publisher rather than "Unknown publisher"), add Mark of the Web before launching in Explorer:

```powershell
Get-ChildItem tile-signed-installer -Filter *.exe |
  ForEach-Object { Set-Content $_.FullName -Stream Zone.Identifier -Value "[ZoneTransfer]`r`nZoneId=3" }
```

## What the workflow verifies

- **macOS:** `codesign --verify --deep --strict`, hardened runtime flag, `spctl --assess`, separate `notarytool` submission for the `.dmg`, and `xcrun stapler validate` on both `.app` and `.dmg` (also manually test launching a browser-downloaded, quarantined `.dmg` after first setup).
- **Windows ([`verify-windows-installer.ps1`](../.github/scripts/verify-windows-installer.ps1)):** silent `/S` install, Add/Remove Programs metadata matching the tag, `tile.exe` staying alive for 15s, silent uninstall, and (when signed) a valid timestamped Authenticode signature on the installer plus a valid Authenticode signature on installed `tile.exe`.
- **Updater & attestations:** cryptographic `.sig` verification against `tauri.conf.json` pubkey, signed/notarized inner macOS updater `.app`, valid `latest.json` (`darwin-aarch64`, `darwin-x86_64`, `windows-x86_64`) uploaded last, and GitHub build provenance (`gh attestation verify Tile_<version>_x64-setup.exe --repo filipmares/tile`).

## Troubleshooting

### macOS

- **`failed to import keychain certificate`** — Invalid single-line base64 in `APPLE_CERTIFICATE` or wrong `APPLE_CERTIFICATE_PASSWORD`.
- **`No signing identity found` / `Team ID is required`** — `APPLE_SIGNING_IDENTITY` must match `security find-identity` exactly; `APPLE_TEAM_ID` is required alongside `APPLE_ID`/`APPLE_PASSWORD`.
- **Notarization rejected** — Inspect logs with `xcrun notarytool history --apple-id "$APPLE_ID" --password "$APPLE_PASSWORD" --team-id "$APPLE_TEAM_ID"` and `xcrun notarytool log <id> --apple-id "$APPLE_ID" --password "$APPLE_PASSWORD" --team-id "$APPLE_TEAM_ID"`.
- **Accessibility stops working after update** — Moving from unsigned to signed builds invalidates the grant once; remove and re-add Tile in **System Settings ▸ Privacy & Security ▸ Accessibility**.

### Windows

- **Subscription rejected when creating account** — Check `az rest --url "https://management.azure.com/subscriptions/<id>?api-version=2022-12-01" --query subscriptionPolicies.quotaId` (`PayAsYouGo_…` or Enterprise required; `MSDN_…`/`FreeTrial_…` fail).
- **`No subscriptions found` / 403 / profile not found** — Ensure `Reader` is granted on the signing account and `Artifact Signing Certificate Profile Signer` is scoped to the certificate profile itself.
- **`AADSTS7000215: Invalid client secret`** — `AZURE_CLIENT_SECRET` has the secret ID instead of its value, or expired.
- **Installer signed, inner `tile.exe` unsigned** — `tauri.signing.conf.json` overlay was not passed to the build or the inner-binary `signCommand` step failed.
- **Silent install fails or `tile.exe` exits immediately** — Missing WebView2 runtime: blocked access to Microsoft's bootstrapper CDN aborts the installer, while a broken WebView2 runtime causes `tile.exe` to exit right after install.
- **SmartScreen warns on a signed build** — Expected until download reputation builds (Artifact Signing does not issue EV certificates).
