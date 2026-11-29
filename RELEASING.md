# Releasing FactForge

Versions follow `MAJOR.MINOR.PATCH` and live in `Cargo.toml`. The app shows its version top right and checks GitHub Releases on every start. When a newer release is out it offers **Update and restart**: it downloads `FactForge.exe`, checks the minisign (Ed25519) signature against `minisign.pub` built into the app, swaps the exe and restarts.

## One-time setup

1. Install minisign: `winget install jedisct1.minisign`
2. Create the signing key (pick a strong password and keep it in your password manager):
   ```powershell
   mkdir $env:USERPROFILE\.minisign -Force
   minisign -G -p F:\FactForge\app\minisign.pub -s $env:USERPROFILE\.minisign\factforge.key
   ```
3. Commit `minisign.pub` (public, belongs in git). **Never commit `factforge.key`.** Back it up somewhere safe: without it you can't ship updates to installed copies.

## Every release

```powershell
cd F:\FactForge\app
.\release.ps1 0.3.0 "Short note on what changed"
```

The script refuses to run with uncommitted changes or off `main`. It then:
1. bumps the version in `Cargo.toml`
2. runs the unit tests, the release build and the render check
3. signs the exe with the trusted comment `factforge v0.3.0` (asks for your password)
4. verifies the signature against `minisign.pub`
5. commits, tags `v0.3.0`, pushes, and creates the GitHub release with `FactForge.exe` and `FactForge.exe.minisig`

If any step before the commit fails, the version bump is rolled back.

## Which number to bump

- **Patch** (0.2.0 → 0.2.1): bug fixes only
- **Minor** (0.2.1 → 0.3.0): new features
- **Major** (0.x → 1.0.0): when you consider it stable, or a change that breaks saved settings or plans

## Safety notes

- An update only installs if the signature matches the built-in key **and** names that exact version, so an old signed build can't be passed off as new.
- If the folder holding `FactForge.exe` isn't writable (e.g. Program Files), the update fails with a clear message and the current version keeps working.
- The previous exe is kept as `FactForge.old.exe` until the next start, then removed.
