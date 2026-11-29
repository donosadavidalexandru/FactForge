//! Self-update from GitHub Releases. On start the app asks GitHub for the latest
//! release. If it is newer, the user can install it: the new exe is downloaded,
//! its minisign (Ed25519) signature is checked against the public key built into
//! this binary, then the running exe is swapped for it and the app restarts.
use anyhow::{bail, Context, Result};
use minisign_verify::{PublicKey, Signature};
use std::path::PathBuf;

const REPO: &str = "donosadavidalexandru/FactForge";
const ASSET: &str = "FactForge.exe";
/// Release signing key. The secret half stays on David's PC (see RELEASING.md).
const PUBLIC_KEY: &str = include_str!("../minisign.pub");

#[derive(Clone)]
pub struct Release {
    pub version: String,
    pub notes: String,
    exe_url: String,
    sig_url: String,
}

/// "1.2.3" or "v1.2.3" → (1, 2, 3). Anything after a '-' (pre-release) is ignored.
fn parse(v: &str) -> Option<(u64, u64, u64)> {
    let v = v.trim().trim_start_matches('v');
    let mut it = v.split('-').next()?.split('.').map(|p| p.parse::<u64>().ok());
    Some((it.next()??, it.next().unwrap_or(Some(0))?, it.next().unwrap_or(Some(0))?))
}

fn is_newer(latest: &str, current: &str) -> bool {
    matches!((parse(latest), parse(current)), (Some(l), Some(c)) if l > c)
}

/// Ask GitHub for the latest release. `Ok(None)` = already up to date.
pub fn check() -> Result<Option<Release>> {
    let url = format!("https://api.github.com/repos/{REPO}/releases/latest");
    let mut resp = crate::tools::agent()
        .get(&url)
        .header("User-Agent", "FactForge-updater")
        .header("Accept", "application/vnd.github+json")
        .call()?;
    if resp.status().as_u16() == 404 {
        return Ok(None); // no releases published yet
    }
    if !resp.status().is_success() {
        bail!("GitHub answered {}", resp.status());
    }
    let j: serde_json::Value = serde_json::from_str(&resp.body_mut().read_to_string()?)?;
    let tag = j["tag_name"].as_str().unwrap_or_default();
    if !is_newer(tag, env!("CARGO_PKG_VERSION")) {
        return Ok(None);
    }
    let asset = |name: &str| {
        j["assets"].as_array().into_iter().flatten().find(|a| a["name"] == name).and_then(|a| a["browser_download_url"].as_str()).map(String::from)
    };
    let (Some(exe_url), Some(sig_url)) = (asset(ASSET), asset(&format!("{ASSET}.minisig"))) else {
        bail!("release {tag} is missing {ASSET} or its signature");
    };
    Ok(Some(Release {
        version: tag.trim_start_matches('v').to_string(),
        notes: j["body"].as_str().unwrap_or_default().trim().to_string(),
        exe_url,
        sig_url,
    }))
}

/// The signature must verify with our key AND its trusted comment must name this
/// exact version, so an old signed build can't be replayed as a "new" release.
fn verify(public_key: &str, exe: &[u8], sig_text: &str, version: &str) -> Result<()> {
    let pk = PublicKey::decode(public_key).context("public key is invalid")?;
    let sig = Signature::decode(sig_text).context("signature file is invalid")?;
    pk.verify(exe, &sig, false).context("signature does not match, update refused")?;
    if sig.trusted_comment() != format!("factforge v{version}") {
        bail!("signature is for “{}”, not v{version}, update refused", sig.trusted_comment());
    }
    Ok(())
}

fn old_exe(exe: &std::path::Path) -> PathBuf {
    exe.with_extension("old.exe")
}

/// Download, verify and swap in the new exe. The caller restarts the app afterwards.
pub fn install(r: &Release, progress: &dyn Fn(f32)) -> Result<PathBuf> {
    let exe = std::env::current_exe()?;
    let new = exe.with_extension("new.exe");
    crate::tools::download(&r.exe_url, &new, progress)?;
    let sig_tmp = exe.with_extension("minisig");
    crate::tools::download(&r.sig_url, &sig_tmp, &|_| {})?;
    let sig = std::fs::read_to_string(&sig_tmp);
    let _ = std::fs::remove_file(&sig_tmp);
    if let Err(e) = verify(PUBLIC_KEY, &std::fs::read(&new)?, &sig?, &r.version) {
        let _ = std::fs::remove_file(&new);
        return Err(e);
    }
    // Windows lets a running exe be renamed but not overwritten.
    let old = old_exe(&exe);
    let _ = std::fs::remove_file(&old);
    std::fs::rename(&exe, &old).context("could not move the current FactForge.exe aside (is the folder writable?)")?;
    if let Err(e) = std::fs::rename(&new, &exe) {
        let _ = std::fs::rename(&old, &exe); // put the working version back
        return Err(e).context("could not put the new version in place");
    }
    Ok(exe)
}

/// Remove the previous version left behind by the last update.
pub fn cleanup() {
    if let Ok(exe) = std::env::current_exe() {
        let _ = std::fs::remove_file(old_exe(&exe));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions() {
        assert!(is_newer("v0.2.0", "0.1.0"));
        assert!(is_newer("0.10.0", "0.9.9"));
        assert!(is_newer("v1.0", "0.9.0"));
        assert!(!is_newer("v0.1.0", "0.1.0"));
        assert!(!is_newer("v0.1.0", "0.2.0"));
        assert!(!is_newer("garbage", "0.1.0"));
        assert!(!is_newer("v0.2.0-beta", "0.2.0"));
    }

    // Throwaway test key (not the release key), made with `minisign -G -W`.
    const TEST_PK: &str = include_str!("../tests/update/test.pub");
    const TEST_SIG: &str = include_str!("../tests/update/payload.bin.minisig");
    const PAYLOAD: &[u8] = include_bytes!("../tests/update/payload.bin");

    #[test]
    fn signature_checks() {
        assert!(verify(TEST_PK, PAYLOAD, TEST_SIG, "9.9.9").is_ok());
        assert!(verify(TEST_PK, PAYLOAD, TEST_SIG, "1.0.0").is_err(), "wrong version must fail");
        let mut tampered = PAYLOAD.to_vec();
        tampered[0] ^= 1;
        assert!(verify(TEST_PK, &tampered, TEST_SIG, "9.9.9").is_err(), "tampered exe must fail");
        // A file signed by the test key must never pass the real release key.
        assert!(verify(PUBLIC_KEY, PAYLOAD, TEST_SIG, "9.9.9").is_err());
    }
}
