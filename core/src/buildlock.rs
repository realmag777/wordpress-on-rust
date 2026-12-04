//! `build.lock`: fingerprint of the build (compiler, core version, plugin
//! hashes). The loader refuses to start when it does not match ("rebuild").

use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::Path;

pub const CORE_VERSION: &str = env!("CARGO_PKG_VERSION");
pub const RUSTC_VERSION: &str = env!("WPRUST_RUSTC");
/// Version of the contracts (roles, hooks, pipelines, template functions, MCP tools).
pub const CONTRACTS_VERSION: &str = "0.1";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BuildLock {
    pub generated: String,
    pub toolchain: String,
    pub core: CoreLock,
    pub contracts: String,
    pub profile: String,
    #[serde(default)]
    pub plugins: BTreeMap<String, ArtifactLock>,
    #[serde(default)]
    pub themes: BTreeMap<String, ArtifactLock>,
    #[serde(default)]
    pub migrations: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CoreLock {
    pub version: String,
    /// sha256 of the installed `wprust` binary (release builds only).
    #[serde(default)]
    pub sha256: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ArtifactLock {
    pub version: String,
    pub artifact: String,
    pub sha256: String,
    /// sha256 over plugin.json/theme.json, so a manifest edit also requires a rebuild.
    pub manifest_sha256: String,
    /// Hash of the source tree the artifact was built from (26.6); checked at every start.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tree_sha256: Option<String>,
    /// The review report the sources passed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub review: Option<String>,
}

impl BuildLock {
    pub fn load(root: &Path) -> Result<BuildLock> {
        let p = root.join("build.lock");
        let raw = std::fs::read_to_string(&p)
            .with_context(|| "build.lock not found: the site was never built. Run `wprust build`.".to_string())?;
        serde_json::from_str(&raw).context("build.lock is corrupted. Run `wprust build`.")
    }

    pub fn save(&self, root: &Path) -> Result<()> {
        std::fs::write(root.join("build.lock"), serde_json::to_string_pretty(self)? + "\n")?;
        Ok(())
    }

    /// Checks compiler and core version. Plugin artifacts are checked by the loader.
    pub fn verify_core(&self, dev: bool) -> Result<()> {
        if self.toolchain != RUSTC_VERSION {
            bail!(
                "build.lock was made with '{}' but this core was compiled with '{}'. Rebuild: `wprust build`.",
                self.toolchain,
                RUSTC_VERSION
            );
        }
        if self.core.version != CORE_VERSION {
            bail!("build.lock is for core {} but this is core {CORE_VERSION}. Rebuild: `wprust build`.", self.core.version);
        }
        if !dev {
            if let (Some(h), Ok(exe)) = (&self.core.sha256, std::env::current_exe()) {
                if let Ok(actual) = crate::util::sha256_file(&exe) {
                    if &actual != h {
                        bail!("the core binary differs from build.lock. Rebuild: `wprust build`.");
                    }
                }
            }
        }
        Ok(())
    }
}

/// Simple semver range check: ">=0.1.0 <0.2.0", "^0.1", "0.1.x", "*".
pub fn version_matches(range: &str, version: &str) -> bool {
    let v = parse_ver(version);
    for part in range.split_whitespace() {
        let ok = if part == "*" {
            true
        } else if let Some(r) = part.strip_prefix(">=") {
            v >= parse_ver(r)
        } else if let Some(r) = part.strip_prefix("<=") {
            v <= parse_ver(r)
        } else if let Some(r) = part.strip_prefix('>') {
            v > parse_ver(r)
        } else if let Some(r) = part.strip_prefix('<') {
            v < parse_ver(r)
        } else if let Some(r) = part.strip_prefix('^') {
            let b = parse_ver(r);
            v >= b && if b.0 > 0 { v.0 == b.0 } else { v.1 == b.1 }
        } else if part.contains('x') {
            let pre = part.trim_end_matches(".x").trim_end_matches('x');
            version.starts_with(pre)
        } else if let Some(r) = part.strip_prefix('=') {
            v == parse_ver(r)
        } else {
            v == parse_ver(part)
        };
        if !ok {
            return false;
        }
    }
    true
}

fn parse_ver(s: &str) -> (u64, u64, u64) {
    let mut it = s.trim().split(['.', '-', '+']).map(|x| x.parse::<u64>().unwrap_or(0));
    (it.next().unwrap_or(0), it.next().unwrap_or(0), it.next().unwrap_or(0))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn ranges() {
        assert!(version_matches(">=0.1.0 <0.2.0", "0.1.5"));
        assert!(!version_matches(">=0.1.0 <0.2.0", "0.2.0"));
        assert!(version_matches("^0.1", "0.1.9"));
        assert!(!version_matches("^0.1", "0.2.0"));
        assert!(version_matches("*", "9.9.9"));
    }
}
