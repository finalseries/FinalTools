//! The release manifest `FinalTools-update.json`, one per release, published beside the installer and reached through
//! the stable address of the latest release (GitHub Docs, "Linking to releases": `/releases/latest/download/<asset>`).
//! It names the version, the installer file, its size and SHA-256, and carries the owner's signature over exactly
//! those, so the app runs no installer the owner did not sign.
//!
//! The signed line is `v1\n<version>\n<file>\n<size>\n<sha256>\n` as UTF-8; the signature is ECDSA P-256 over the
//! SHA-256 of that line, 64 bytes `r‖s`, in base64. The file name is fixed by the version, so a manifest cannot point
//! at another file, and the download address is built here from the version, never read from the manifest.

use serde::{Deserialize, Serialize};

use crate::version::Version;
use crate::{base64, hex};

pub const FORMAT: u32 = 1;
/// The manifest's file name in a release.
pub const NAME: &str = "FinalTools-update.json";
/// The project's releases on GitHub; every address below hangs off it.
pub const RELEASES: &str = "https://github.com/finalseries/FinalTools/releases";
/// A manifest is a few hundred bytes; anything over this is refused unread.
pub const MAX_MANIFEST: usize = 64 * 1024;
/// The installer is about 4 MB; a manifest naming more than this is refused.
pub const MAX_INSTALLER: u64 = 64 << 20;

/// `FinalTools/<version>`: the one header that names the program (GitHub asks for a User-Agent naming the application).
pub fn user_agent(version: &str) -> String {
    format!("FinalTools/{version}")
}

/// The latest release's manifest.
pub fn manifest_url(releases: &str) -> String {
    format!("{releases}/latest/download/{NAME}")
}

/// `FinalTools-<version>-Setup.exe`, the name `scripts\release.ps1` gives the installer.
pub fn installer_name(version: &Version) -> String {
    format!("FinalTools-{version}-Setup.exe")
}

/// The installer of this version, under its tag.
pub fn installer_url(releases: &str, version: &Version) -> String {
    format!("{releases}/download/{}/{}", version.tag(), installer_name(version))
}

/// The page of this version, or of the latest release when none is known, for the browser.
pub fn release_page(releases: &str, version: Option<&Version>) -> String {
    match version {
        Some(v) => format!("{releases}/tag/{}", v.tag()),
        None => format!("{releases}/latest"),
    }
}

/// The v1 installer fields. Older readers ignore the optional scheduling fields.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Manifest {
    pub v: u32,
    pub version: String,
    pub file: String,
    pub size: u64,
    pub sha256: String,
    pub sig: String,
}

/// The bytes the signature covers.
pub fn signing_line(version: &str, file: &str, size: u64, sha256: &str) -> Vec<u8> {
    format!("v{FORMAT}\n{version}\n{file}\n{size}\n{sha256}\n").into_bytes()
}

pub fn encode(m: &Manifest) -> String {
    serde_json::to_string(m).unwrap_or_default()
}

/// A manifest whose shape passed: what the app goes on with once the signature is checked.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Release {
    pub version: Version,
    pub file: String,
    pub size: u64,
    pub sha256: [u8; 32],
    pub signature: [u8; 64],
    /// The signed line, to hash and check against `signature`.
    pub signed: Vec<u8>,
    /// Signed separately so older clients can still verify the v1 bytes.
    pub minimum: Option<Box<Minimum>>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Minimum {
    pub version: Version,
    pub signature: [u8; 64],
}

#[derive(Deserialize)]
struct WireManifest {
    #[serde(flatten)]
    installer: Manifest,
    minimum_version: Option<String>,
    minimum_sig: Option<String>,
}

impl Release {
    /// Bind the minimum to the exact same installer and version as the v1 signature.
    pub fn minimum_line(&self, minimum: Version) -> Vec<u8> {
        let mut line = self.signed.clone();
        line.extend_from_slice(format!("minimum_version={minimum}\n").as_bytes());
        line
    }

    /// The v1 installer metadata for `update.json`.
    pub fn to_manifest(&self) -> Manifest {
        Manifest { v: FORMAT, version: self.version.to_string(), file: self.file.clone(), size: self.size, sha256: hex::encode(&self.sha256), sig: base64::encode(&self.signature) }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// Not the JSON object of a manifest.
    Json,
    Format(u32),
    Version,
    /// Not the installer name of that version.
    File,
    Size,
    /// Not 32 bytes of hexadecimal.
    Hash,
    /// Not 64 bytes of base64.
    Signature,
}

/// The shape check: every field as it must be. The signature itself is checked by the caller with the platform.
pub fn decode(text: &str) -> Result<Release, Refusal> {
    let WireManifest { installer: m, minimum_version, minimum_sig } = serde_json::from_str(text).map_err(|_| Refusal::Json)?;
    if m.v != FORMAT {
        return Err(Refusal::Format(m.v));
    }
    let version = Version::parse(&m.version).ok_or(Refusal::Version)?;
    if m.file != installer_name(&version) {
        return Err(Refusal::File);
    }
    if m.size == 0 || m.size > MAX_INSTALLER {
        return Err(Refusal::Size);
    }
    let sha256: [u8; 32] = hex::decode(&m.sha256).and_then(|b| b.try_into().ok()).ok_or(Refusal::Hash)?;
    let signature: [u8; 64] = base64::decode(&m.sig).and_then(|b| b.try_into().ok()).ok_or(Refusal::Signature)?;
    let minimum = match (minimum_version, minimum_sig) {
        (None, None) => None,
        (Some(value), Some(sig)) => {
            let version = Version::parse(&value).filter(|v| *v <= version).ok_or(Refusal::Version)?;
            let signature = base64::decode(&sig).and_then(|b| b.try_into().ok()).ok_or(Refusal::Signature)?;
            Some(Box::new(Minimum { version, signature }))
        }
        _ => return Err(Refusal::Signature),
    };
    Ok(Release { version, file: m.file.clone(), size: m.size, sha256, signature, signed: signing_line(&m.version, &m.file, m.size, &m.sha256), minimum })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Manifest {
        Manifest {
            v: 1,
            version: "0.1.1".into(),
            file: "FinalTools-0.1.1-Setup.exe".into(),
            size: 4_433_920,
            sha256: "4567053c6deaee80f8cccbaa8ba256a5930051654f80afa84c5c375138ecea20".into(),
            sig: base64::encode(&[7u8; 64]),
        }
    }

    #[test]
    fn minimum_is_optional_paired_and_ignored_by_v1() {
        let old = sample();
        let mut value = serde_json::to_value(&old).unwrap();
        value["minimum_version"] = "0.1.0".into();
        assert_eq!(decode(&value.to_string()), Err(Refusal::Signature));
        value["minimum_sig"] = old.sig.clone().into();
        assert_eq!(serde_json::from_value::<Manifest>(value.clone()).unwrap(), old);
        let r = decode(&value.to_string()).unwrap();
        assert_eq!(r.signed, decode(&encode(&old)).unwrap().signed);
        assert_eq!(r.minimum.unwrap().version, Version::parse("0.1.0").unwrap());
        for bad in ["0.2.0", "foo", "0.01.0"] {
            value["minimum_version"] = bad.into();
            assert_eq!(decode(&value.to_string()), Err(Refusal::Version));
        }
        value.as_object_mut().unwrap().remove("minimum_version");
        assert_eq!(decode(&value.to_string()), Err(Refusal::Signature));
    }

    #[test]
    fn addresses_hang_off_the_releases_page() {
        let v = Version::parse("0.1.1").unwrap();
        assert_eq!(manifest_url(RELEASES), "https://github.com/finalseries/FinalTools/releases/latest/download/FinalTools-update.json");
        assert_eq!(installer_url(RELEASES, &v), "https://github.com/finalseries/FinalTools/releases/download/v0.1.1/FinalTools-0.1.1-Setup.exe");
        assert_eq!(release_page(RELEASES, Some(&v)), "https://github.com/finalseries/FinalTools/releases/tag/v0.1.1");
        assert_eq!(release_page(RELEASES, None), "https://github.com/finalseries/FinalTools/releases/latest");
        assert_eq!(installer_url("http://127.0.0.1:8/r", &v), "http://127.0.0.1:8/r/download/v0.1.1/FinalTools-0.1.1-Setup.exe");
        assert_eq!(user_agent("0.1.0"), "FinalTools/0.1.0");
    }

    #[test]
    fn the_signed_line_is_the_five_fields_each_on_a_line() {
        assert_eq!(signing_line("0.1.1", "FinalTools-0.1.1-Setup.exe", 42, "ab"), b"v1\n0.1.1\nFinalTools-0.1.1-Setup.exe\n42\nab\n");
    }

    #[test]
    fn decode_takes_a_well_formed_manifest_whole() {
        let m = sample();
        let text = encode(&m);
        assert!(text.starts_with(r#"{"v":1,"version":"0.1.1","file":"FinalTools-0.1.1-Setup.exe","size":4433920,"sha256":""#), "{text}");
        let r = decode(&text).unwrap();
        assert_eq!(r.version, Version::parse("0.1.1").unwrap());
        assert_eq!(r.file, m.file);
        assert_eq!(r.size, m.size);
        assert_eq!(hex::encode(&r.sha256), m.sha256);
        assert_eq!(r.signature, [7u8; 64]);
        assert_eq!(r.signed, signing_line(&m.version, &m.file, m.size, &m.sha256));
        assert_eq!(r.to_manifest(), m, "the manifest comes back whole");
        assert_eq!(decode(&encode(&r.to_manifest())), Ok(r.clone()));
        // Unknown fields and any spacing are taken; the shape is what counts.
        let spaced = format!("{{ \"v\": 1, \"version\": \"0.1.1\", \"file\": \"{}\", \"size\": {}, \"sha256\": \"{}\", \"sig\": \"{}\", \"note\": \"x\" }}", m.file, m.size, m.sha256, m.sig);
        assert_eq!(decode(&spaced).unwrap(), r);
    }

    #[test]
    fn decode_refuses_each_field_off_its_shape() {
        let m = sample();
        let with = |f: &dyn Fn(&mut Manifest)| {
            let mut c = m.clone();
            f(&mut c);
            decode(&encode(&c))
        };
        assert_eq!(decode("not json"), Err(Refusal::Json));
        assert_eq!(decode("[]"), Err(Refusal::Json));
        assert_eq!(decode(r#"{"v":1}"#), Err(Refusal::Json), "a missing field");
        assert_eq!(with(&|c| c.v = 2), Err(Refusal::Format(2)));
        assert_eq!(with(&|c| c.version = "v0.1.1".into()), Err(Refusal::Version));
        assert_eq!(with(&|c| c.version = "0.1.1-rc1".into()), Err(Refusal::Version));
        assert_eq!(with(&|c| c.file = "FinalTools-0.1.2-Setup.exe".into()), Err(Refusal::File), "another version's file");
        assert_eq!(with(&|c| c.file = "..\\FinalTools-0.1.1-Setup.exe".into()), Err(Refusal::File));
        assert_eq!(with(&|c| c.file = "finaltools-0.1.1-setup.exe".into()), Err(Refusal::File), "the case counts");
        assert_eq!(with(&|c| c.size = 0), Err(Refusal::Size));
        assert_eq!(with(&|c| c.size = MAX_INSTALLER + 1), Err(Refusal::Size));
        assert_eq!(with(&|c| c.size = MAX_INSTALLER).map(|r| r.size), Ok(MAX_INSTALLER));
        assert_eq!(with(&|c| c.sha256 = "abcd".into()), Err(Refusal::Hash));
        assert_eq!(with(&|c| c.sha256 = "g".repeat(64)), Err(Refusal::Hash));
        assert_eq!(with(&|c| c.sig = base64::encode(&[1u8; 63])), Err(Refusal::Signature));
        assert_eq!(with(&|c| c.sig = base64::encode(&[1u8; 65])), Err(Refusal::Signature));
        assert_eq!(with(&|c| c.sig = "*".repeat(88)), Err(Refusal::Signature));
    }
}
