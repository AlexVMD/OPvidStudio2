# Stable updates

With automatic checks enabled, OPvid requests the signed release catalog in the background on every launch and once an hour while open. The app and components share one catalog. A full component scan runs every four hours, when the component list changes, or when you choose **Settings → Updates → Check now**. Manual checks work even with automatic checks off.

If GitHub is unreachable, OPvid can show the last verified, unexpired catalog and marks it as saved information in Settings. A failed request does not advance the component timer. **Later** dismisses that release for this session. A manual check can show it again. **Skip this version** also suppresses automatic prompts for that version after a restart.

Installation requires your approval. Save work before accepting. Install over the existing copy to retain the profile and the tools in the selected folder. Read the release notes and any reset warning before proceeding. Back up important work independently.

The client checks [opvid-stable.json](https://github.com/AlexVMD/OPvidStudio2/releases/latest/download/opvid-stable.json), verifies an Ed25519 signature against its embedded public key, checks the release metadata and verifies the setup size and SHA-256. The Windows installer is unsigned. A manual browser download does not perform OPvid’s in-app verification.

Component versions are pinned separately. A newer upstream version requires review before it becomes an approved download. The [weekly audit](../.github/workflows/opvid-components.yml) checks for changes. Models are separate downloads.

## Publisher checklist

1. Update the package version, lockfile and installer version together. Add bilingual [release metadata](releases/2.0.10.json). Increment the sequence, specify the oldest supported client and set the reset flag only when required. Review the migration and recovery plan before a breaking change.
2. Use a clean Windows checkout, a trusted runtime and the [build prerequisites](BUILD.md). From `opvid2`, run the commands below with a new output path. Review upstream changes, the staged manifest, licenses and test logs.
3. Test the actual setup on clean Windows and over the previous release. Include custom folders, MCP, uninstall, user file preservation, signatures and privacy checks. Keep release credentials off CI.
4. Prepare the signed catalog on the publisher machine. The signing key stays outside the checkout. Forks must use their own channel and keys. Do not upload a private key or publish a development channel.
5. Attach the approved files to a draft GitHub Release at the tested tag. Confirm the hashes, publish as latest and verify an anonymous download and a previous client. Keep a known-good recovery installer. To correct a bad rollout, publish a tested higher version and sequence.

```powershell
cargo fetch --locked
.\scripts\new-release.ps1 -Public -Runtime .\target\runtime -Output .\target\delivery
# After verification, use the correct version and a fresh output directory
.\scripts\new-update.ps1 -UnsignedWindows -Installer .\target\delivery\OPvid-Studio-2.0.10-Setup.exe -Notes ..\docs\releases\2.0.10.json -Output .\target\assets
```

**Catalog lifetime is 30 days.** Before expiry publish a newer signed release or refresh the signed catalog with a higher sequence and the same verified installer. The latest release must always include the catalog, the matching installer and its checksum. A stale or missing catalog can interrupt in-app delivery. Manual downloads remain available in [Releases](https://github.com/AlexVMD/OPvidStudio2/releases).
