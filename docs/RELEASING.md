# Releasing Tile

Releases are cut by pushing a `v*` tag. [`.github/workflows/release.yml`](../.github/workflows/release.yml)
creates a **draft** GitHub Release, builds a universal macOS `.dmg` and a Windows
NSIS setup `.exe`, verifies both, attaches a build provenance attestation, and —
once every platform job is green — publishes the release automatically. A tag
carrying a semver pre-release suffix (`v0.2.0-rc.1`) is published but never
marked `latest`.

Updater signing is mandatory on both platforms. macOS Developer ID signing and
notarization are also mandatory because replacing the app with an unsigned or
differently signed build invalidates its Accessibility grant. Windows
Authenticode signing remains opt-in; unsigned Windows builds still publish with
an "Unknown publisher" warning.

- [Cutting a release](#cutting-a-release)
- [One-time updater signing setup](#one-time-updater-signing-setup)
- [One-time macOS signing setup](#one-time-macos-signing-setup)
- [One-time Windows signing setup](#one-time-windows-signing-setup)
- [What the workflow verifies](#what-the-workflow-verifies)
- [Troubleshooting](#troubleshooting)

## Cutting a release

The version lives in three files — `Cargo.toml`, `apps/tile/tauri.conf.json` and
`apps/tile/ui/package.json` — and all three must equal the tag or the workflow
stops before publishing anything.

1. **Bump them together** with the
   [`Bump version`](../.github/workflows/bump.yml) workflow, which edits all
   three, refreshes `Cargo.lock` and opens a PR:

   ```sh
   gh workflow run bump.yml -f version=0.2.0
   ```

2. Review and merge the PR.

   > [!NOTE]
   > The PR is opened by `GITHUB_TOKEN`, and GitHub deliberately does not start
   > workflow runs for events raised by that token — so CI does not run on the
   > bump PR on its own and the required checks sit there unfilled. Close and
   > reopen the PR (or push an empty commit to its branch) to start them. The
   > repository setting **Settings ▸ Actions ▸ General ▸ Allow GitHub Actions to
   > create and approve pull requests** must also be enabled, or the workflow
   > pushes the branch and then fails to open the PR at all.

3. Tag `main` and push:

   ```sh
   git checkout main && git pull
   git tag v0.2.0
   git push origin v0.2.0
   ```

4. Watch the run: `gh run watch --workflow=release.yml`. The macOS job is the
   slow one — notarization typically takes a few minutes.
5. The release publishes itself when both platform jobs succeed. If one fails,
   the release stays a draft: fix the cause and re-run.

To repair a **draft** release without re-tagging, run:
`gh workflow run release.yml -f tag=v0.2.0`. Assets are uploaded with
`--clobber`. Once a release is published its assets are immutable because
clients may be reading `latest.json`; fix a published release by bumping the
version and cutting a new tag.

The first updater-enabled release is a one-time manual install for users on
v0.2.0 or earlier. Those versions do not contain the updater plugin or its trust
key. From the following release onward, use Tile's tray or Settings window to
update in place.

## One-time updater signing setup

Tauri verifies updater archives with a dedicated minisign keypair. This is
separate from Apple Developer ID and Windows Authenticode signing.

1. Generate the keypair with the Tauri CLI:

   ```sh
   apps/tile/ui/node_modules/.bin/tauri signer generate --write-keys ~/.tauri/tile.key
   ```

2. Copy the exact contents of the generated `tile.key.pub` file into
   `plugins.updater.pubkey` in `apps/tile/tauri.conf.json`. This is the
   single-line base64-encoded value emitted by Tauri; do not decode it or paste
   the underlying two-line minisign key.
3. Add the private key and password as repository secrets:

   | Secret | Value |
   | ------ | ----- |
   | `TAURI_SIGNING_PRIVATE_KEY` | Complete contents of `tile.key` |
   | `TAURI_SIGNING_PRIVATE_KEY_PASSWORD` | Password chosen during generation |

4. Retain the password-encrypted key at `~/.tauri/tile.key` as the recoverable
   backup outside GitHub. Its password is stored separately in the login
   keychain under service `dev.tile.tile.updater-key`.
   Losing this key prevents future in-app updates for every existing
   installation. A rotation must ship the new public key in an update signed by
   the old key.
5. Delete any unencrypted scratch copy or export after secret provisioning.
   Keep the encrypted `~/.tauri/tile.key` backup.

The public key is safe to commit. Never commit or print the private key or its
password.

## One-time macOS signing setup

Signing and notarization require a paid **Apple Developer Program** membership
($99/year). They are mandatory for updater-enabled releases: without the complete
Developer ID and notarization secret set, the workflow stops before creating or
publishing release assets.

Everything below is done once. The workflow detects the secrets automatically —
no workflow edit is needed to turn signing on.

### 1. Create a Developer ID Application certificate

A *Developer ID Application* certificate is the only kind that allows
distribution outside the App Store. **Developer ID Installer**, *Apple
Development* and *Apple Distribution* certificates will not work.

1. On a Mac, open **Keychain Access ▸ Certificate Assistant ▸ Request a
   Certificate From a Certificate Authority…**. Enter your Apple ID e-mail,
   choose **Saved to disk**, and save the `.certSigningRequest` file.
2. Go to <https://developer.apple.com/account/resources/certificates/add>,
   choose **Developer ID Application**, upload the request, and download the
   resulting `.cer`.
3. Double-click the `.cer` to import it into your login keychain.

### 2. Export it as a `.p12` and base64-encode it

In Keychain Access, find the certificate under **My Certificates**, expand it to
confirm a private key is attached, then right-click ▸ **Export…** and save as
`.p12` with a password. That password becomes `APPLE_CERTIFICATE_PASSWORD`.

```sh
# The value for APPLE_CERTIFICATE — a single line, no wrapping.
base64 -i certificate.p12 | pbcopy
```

Delete the `.p12` from disk afterwards; it contains your private key.

### 3. Find the signing identity and team ID

```sh
security find-identity -v -p codesigning
# 1) A1B2C3... "Developer ID Application: Your Name (ABCDE12345)"
#                ^ APPLE_SIGNING_IDENTITY is this whole quoted string
#                                          ^ APPLE_TEAM_ID is this 10-char id
```

### 4. Create an app-specific password for notarization

Your real Apple ID password will not work. Generate a dedicated one at
<https://appleid.apple.com> ▸ **Sign-In and Security ▸ App-Specific Passwords**.
It looks like `abcd-efgh-ijkl-mnop` and becomes `APPLE_PASSWORD`.

### 5. Add the repository secrets

**Settings ▸ Secrets and variables ▸ Actions ▸ New repository secret:**

| Secret | Value |
| ------ | ----- |
| `APPLE_CERTIFICATE` | Base64 of the `.p12` from step 2 |
| `APPLE_CERTIFICATE_PASSWORD` | Password used when exporting the `.p12` |
| `APPLE_SIGNING_IDENTITY` | `Developer ID Application: Your Name (ABCDE12345)` |
| `APPLE_ID` | Apple ID e-mail of the developer account |
| `APPLE_PASSWORD` | App-specific password from step 4 |
| `APPLE_TEAM_ID` | 10-character team ID, e.g. `ABCDE12345` |

`APPLE_ID`, `APPLE_PASSWORD` and `APPLE_TEAM_ID` are all-or-nothing: the Tauri
bundler fails the build when the first two are set without the third, so the
workflow rejects a partial set up front with a clearer message. The same applies
to `APPLE_CERTIFICATE` without its password.

The workflow only describes a build as signed and notarized once
`APPLE_CERTIFICATE`, `APPLE_CERTIFICATE_PASSWORD`, `APPLE_ID`, `APPLE_PASSWORD`
and `APPLE_TEAM_ID` are all present. Any missing value aborts the release before
the build matrix starts. `APPLE_SIGNING_IDENTITY` is not part of that presence
check because the bundler derives the identity from the imported `.p12`, but
setting it is still recommended: it makes the build fail loudly if the
certificate is ever replaced with the wrong kind.

Developer ID certificates expire after five years. Builds notarized before
expiry keep working, but new builds need a fresh certificate.

## One-time Windows signing setup

> [!NOTE]
> **Status: not enabled.** Windows releases currently ship unsigned. That is a
> supported state, not a broken one — the build succeeds, the release notes say
> the installer is unsigned, and the signature assertions are skipped rather than
> passing vacuously. The cost is an "Unknown publisher" SmartScreen warning and
> more exposure to Defender false positives: 0.9.0 was quarantined as
> `Behavior:Win32/Persistence.A!ml` for registering itself to run at login.

Windows builds are signed with
[Azure Artifact Signing](https://learn.microsoft.com/azure/artifact-signing/)
(formerly Trusted Signing), tracked in
[#133](https://github.com/filipmares/tile/issues/133). It needs no hardware
token, so it works unattended in CI, and the workflow is already wired for it:
adding the six `AZURE_*` secrets turns signing on with no code change, and
removing any one of them turns it off again.

### Before you start

- **A paid Azure subscription** — pay-as-you-go or an Enterprise Agreement.
  Free, trial, sponsored, Visual Studio subscriber and other credit-based
  subscriptions are rejected; removing a Visual Studio subscription's spending
  limit does not change its offer type. The signing account cannot move to
  another subscription later, so create it in the one you will keep.
- **An eligible identity.** Individual developers must be in the United States
  or Canada, and the subscription's *billing account* must be of type
  **Individual**, because the certificate's name and address come from it. Its
  legal name and sold-to address must match a government ID. Organizations can
  validate in
  [more countries](https://learn.microsoft.com/azure/artifact-signing/overview).
- **About US$10 a month** for the Basic SKU.
- **What users will see.** SmartScreen and UAC show the validated identity as
  the publisher — for an individual, the developer's own name, not "Tile".
  SmartScreen reputation starts at zero and builds with downloads. Artifact
  Signing does not issue EV certificates, so nothing skips that wait.

Identity validation has to happen in the portal. Everything else below uses the
Azure CLI and its `artifact-signing` extension:

```sh
az extension add --name artifact-signing
az login
az account set --subscription <subscription-id>
```

### 1. Create the signing account

```sh
az provider register --namespace Microsoft.CodeSigning
az group create --name tile-signing --location westus2
az artifact-signing create --name <account> --resource-group tile-signing \
  --location westus2 --sku Basic
az artifact-signing show --name <account> --resource-group tile-signing \
  --query accountUri --output tsv
```

The account name is 3–24 characters and globally unique. The last command
prints the account's **endpoint**, such as `https://wus2.codesigning.azure.net/`.

### 2. Validate your identity

Even a subscription owner needs the **Artifact Signing Identity Verifier** role
to start a validation:

```sh
az role assignment create \
  --assignee "$(az ad signed-in-user show --query id --output tsv)" \
  --role "Artifact Signing Identity Verifier" \
  --scope "$(az artifact-signing show --name <account> --resource-group tile-signing --query id --output tsv)"
```

Then, in the portal, open the account ▸ **Identity validations** ▸ **New
identity** ▸ **Public**, choose **Individual** (or **Organization**), and follow
the prompts. Individual validation checks a government ID with Microsoft
Authenticator on a phone. When the status reaches **Completed**, copy the
validation's **ID**.

### 3. Create the certificate profile

```sh
az artifact-signing certificate-profile create --resource-group tile-signing \
  --account-name <account> --name <profile> \
  --profile-type PublicTrust --identity-validation-id <validation-id>
```

The profile name is 5–100 characters.

### 4. Create the service principal GitHub Actions signs as

```sh
account_id=$(az artifact-signing show --name <account> --resource-group tile-signing --query id --output tsv)
az ad sp create-for-rbac --name tile-release-signing --years 1 \
  --role "Artifact Signing Certificate Profile Signer" \
  --scopes "$account_id/certificateProfiles/<profile>"
az role assignment create --assignee <appId> --role Reader --scope "$account_id"
```

`create-for-rbac` prints `appId`, `password` and `tenant`; the `password` is
shown only once. The signer role must be scoped to the certificate profile.
Reader on the account lets the signing CLI's `az login` see the subscription.

> The signing CLI authenticates with a client secret, not OIDC, which is why a
> secret is created here rather than a federated credential. It expires after a
> year: rotate it with `az ad app credential reset --id <appId> --years 1` and
> update `AZURE_CLIENT_SECRET`. Moving to OIDC would mean replacing
> `artifact-signing-cli` with `azure/login` driving Microsoft's signing dlib.

### 5. Add the repository secrets

| Secret | Value |
| ------ | ----- |
| `AZURE_CLIENT_ID` | `appId` from step 4 |
| `AZURE_CLIENT_SECRET` | `password` from step 4 |
| `AZURE_TENANT_ID` | `tenant` from step 4 |
| `AZURE_ARTIFACT_SIGNING_ENDPOINT` | Endpoint from step 1 |
| `AZURE_ARTIFACT_SIGNING_ACCOUNT` | Account name |
| `AZURE_ARTIFACT_SIGNING_CERTIFICATE_PROFILE` | Certificate profile name |

Run `gh secret set <NAME>` for each; it prompts for the value, which keeps it out
of your shell history.

All six are required together, and once all six exist **the next tag is
signed** — so run step 6 before tagging. With any of them missing the workflow
builds an unsigned installer, says so in the release notes, and skips the
signature assertions; it never ships an unsigned build while claiming
otherwise.

### 6. Validate signing without publishing

[`windows-signing-check.yml`](../.github/workflows/windows-signing-check.yml)
builds, signs and verifies the Windows installer the way a release does, without
going near a GitHub Release:

```sh
gh workflow run windows-signing-check.yml --ref main
gh run list --workflow=windows-signing-check.yml --limit 1   # note the run ID
gh run watch <run-id>
gh run download <run-id> --name tile-signed-installer --dir tile-signed-installer
```

It is non-publishing by construction: its token is read-only, so it cannot
create or edit a release even by mistake. It fails if any secret is missing,
signs through the same composite action as `release.yml`, runs the same
verification script with signatures required, and keeps the signed installer as
a run artifact for three days. Updater artifacts are switched off, so the
updater key is not needed.

`gh run download` does not add the Mark of the Web, and Windows only runs its
downloaded-file checks on files that carry it. Mark the installer as coming from
the Internet zone, as a browser download would, before you launch it:

```powershell
Get-ChildItem tile-signed-installer -Filter *.exe |
  ForEach-Object { Set-Content $_.FullName -Stream Zone.Identifier -Value "[ZoneTransfer]`r`nZoneId=3" }
```

Run the marked installer from Explorer and confirm the security prompt names
your validated identity rather than "Unknown publisher". Then cut the next
release as usual. Once a signed release has shipped, remove the "unsigned"
caveats from `README.md` and `PRODUCT.md`.

### Turning signing off

Delete any one secret, for example `gh secret delete AZURE_CLIENT_SECRET`. The
next tag builds unsigned again. A release whose signing *fails* does not fall
back to unsigned: it stays a draft until the cause is fixed.

### How it is wired

The [`configure-windows-signing`](../.github/actions/configure-windows-signing/action.yml)
action installs a pinned `artifact-signing-cli` and writes Tauri's
`bundle > windows > signCommand` into a generated
`apps/tile/tauri.signing.conf.json` overlay, which the build passes with
`--config`. That indirection is deliberate: a `signCommand` committed to
`tauri.conf.json` would make every local `tauri build` fail on a missing tool.
Going through `signCommand` rather than signing the finished `.exe` afterwards
also means the `tile.exe` *inside* the installer is signed, which is where the
publisher name in the SmartScreen and Defender prompts comes from.
## What the workflow verifies

Silent signing failures are the main hazard: an unsigned build looks identical
to a signed one until a user downloads it. Because the release now publishes
itself, both platform jobs assert their end state rather than trusting the
bundler, and a failed assertion leaves the release as a draft.

**macOS:**

- `codesign --verify --deep --strict` on the `.app` and the `.dmg`
- the hardened runtime flag is present (notarization requires it)
- `spctl --assess` reports `accepted` / `source=Notarized Developer ID`
- `xcrun stapler validate` passes on both the `.app` and the `.dmg`

The Tauri bundler notarizes and staples the `.app` but only *signs* the `.dmg`,
so the workflow submits the `.dmg` to `notarytool` and staples it separately.
Without that, mounting a quarantined disk image forces Gatekeeper into an online
check that fails outright when the user is offline.

**Windows** — the job runs the installer the way a user would, using
[`verify-windows-installer.ps1`](../.github/scripts/verify-windows-installer.ps1),
which the [signing check](#6-validate-signing-without-publishing) runs too:

- silent install (`/S`) exits cleanly
- an Add/Remove Programs entry named `Tile` exists, carries an
  `InstallLocation` that exists on disk, and its `DisplayVersion` matches the
  tag
- launching `tile.exe` leaves it running after 15 seconds — Tile is tray-only
  and never exits on its own, so an early exit means a broken bundle or a
  missing WebView2 runtime
- silent uninstall exits cleanly

Two further assertions run **only when Windows signing is configured**, since
there is nothing to assert otherwise:

- the installer's Authenticode signature is `Valid` and timestamped
- the installed `tile.exe` is itself signed — catching the case where the
  installer was signed but the binary inside it was not

The installed `uninstall.exe` signature is also reported, but an unsigned one is
only a warning: users never launch it from a download, so it does not change
what SmartScreen shows them.

**Both** — every uploaded artifact gets a
[build provenance attestation](https://docs.github.com/en/actions/security-for-github-actions/using-artifact-attestations),
which anyone can check:

```sh
gh attestation verify Tile_0.2.0_x64-setup.exe --repo filipmares/tile
```

**Updater** — the workflow also verifies that:

- macOS and Windows each produced an updater archive and non-empty `.sig`
- the `Tile.app` inside the macOS updater archive is Developer ID signed, uses
  the hardened runtime, and carries a valid stapled notarization ticket
- `latest.json` matches the tag version, has an RFC 3339 publication date, and
  contains complete `darwin-aarch64`, `darwin-x86_64`, and `windows-x86_64`
  entries
- `latest.json` is uploaded only after every referenced asset is present

Inspect the published manifest:

```sh
curl -fsSL https://github.com/filipmares/tile/releases/latest/download/latest.json | jq .
```

The release page also contains `.app.tar.gz`, `.sig`, and `latest.json` updater
assets. They are not manual installers; users should download the `.dmg` on
macOS or `-setup.exe` on Windows.

### Verifying the download by hand

Worth doing at least once per platform, on a machine that has never run Tile.

macOS:

```sh
# Simulate a downloaded file — this is the attribute Gatekeeper reacts to.
xattr -w com.apple.quarantine "0081;00000000;Safari;" Tile_0.2.0_universal.dmg
open Tile_0.2.0_universal.dmg
```

It should mount and the app should launch with no security dialog beyond the
standard "downloaded from the internet" confirmation and the Accessibility
permission prompt.

Windows:

```powershell
Get-AuthenticodeSignature .\Tile_0.2.0_x64-setup.exe | Format-List Status, SignerCertificate
```

Then run the installer from Explorer and confirm the publisher name in the
SmartScreen dialog is the identity from your certificate profile, not "Unknown
publisher".

## Troubleshooting

### macOS

**`failed to import keychain certificate`** — `APPLE_CERTIFICATE` is not valid
base64 of a `.p12`, or `APPLE_CERTIFICATE_PASSWORD` is wrong. Re-export and
re-encode, and make sure the base64 is pasted as one line.

**`No signing identity found`** — `APPLE_SIGNING_IDENTITY` must match the
certificate's common name exactly, including the parenthesised team ID.

**`Team ID is required`** — `APPLE_TEAM_ID` is missing. Tauri v2 requires it
alongside `APPLE_ID`/`APPLE_PASSWORD`.

**Notarization is rejected** — ask Apple why:

```sh
xcrun notarytool history --apple-id "$APPLE_ID" --password "$APPLE_PASSWORD" --team-id "$APPLE_TEAM_ID"
xcrun notarytool log <submission-id> --apple-id "$APPLE_ID" --password "$APPLE_PASSWORD" --team-id "$APPLE_TEAM_ID"
```

The usual causes are a missing hardened runtime or a nested binary signed with a
different team ID. Tile bundles no sidecars, so neither should occur.

**Users report "Tile is damaged and can't be opened"** — the signature does not
validate on their machine, usually because the artifact was modified after
signing. Re-download and re-check with `spctl --assess`.

**Accessibility permission stops working after an update** — macOS keys the
grant to the code signature. Consistent signing across releases keeps it stable;
moving from unsigned to signed builds invalidates it once, and the user has to
remove and re-add Tile under **System Settings ▸ Privacy & Security ▸
Accessibility**.

### Windows

**Creating the signing account fails because the subscription is not
supported** — Artifact Signing rejects free, trial, sponsored and Visual Studio
subscriptions. Check the offer:

```sh
az rest --url "https://management.azure.com/subscriptions/<subscription-id>?api-version=2022-12-01" \
  --query subscriptionPolicies.quotaId
```

A `PayAsYouGo_…` quota ID is eligible; `MSDN_…` or `FreeTrial_…` is not, and the
fix is a new pay-as-you-go subscription.

**Identity validation offers no Individual option, or rejects the details** —
the subscription's billing account is not of type Individual, is outside the
United States or Canada, or its legal name and sold-to address do not match the
government ID. Check them under **Cost Management + Billing ▸ Properties**.

**`No subscriptions found` from the signing CLI** — the service principal can
sign but cannot see the subscription. Grant it Reader on the signing account
(step 4).

**A 403 or "certificate profile not found" from the signing CLI** — the service
principal is missing the *Artifact Signing Certificate Profile Signer* role, or
it was assigned at the wrong scope. It must be granted on the certificate
profile itself, not only on the resource group.

**`AADSTS7000215: Invalid client secret provided`** — `AZURE_CLIENT_SECRET` holds
the secret's *ID* rather than its *value*, or the secret has expired. The value is
shown only once, immediately after creation.

**The installer is signed but `tile.exe` inside it is not** — the build ran
without the generated `tauri.signing.conf.json` overlay, so Tauri never invoked
`signCommand`. Check that all six Azure secrets are present; the workflow skips
the whole signing path if any is missing.

**The launch smoke test fails with an immediate exit** — most often a WebView2
problem. The installer uses `downloadBootstrapper`, so the runtime is fetched at
install time; a machine without outbound access to Microsoft's CDN installs Tile
successfully and then fails to start it.

**SmartScreen still warns on a signed build** — expected for a new certificate.
Reputation accrues with download volume. It cannot be bought, only waited out; an
EV certificate is the only way to skip the wait, and Azure Artifact Signing does
not issue those.
