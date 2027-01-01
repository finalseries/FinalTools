//! `index.json`, the list of plug-ins the store offers, and `index.json.sig`, the owner's signature over it. Both are
//! assets of the fixed `store-index` release of the plug-in repository (a release per plug-in moves `latest`, so
//! the index is not under it), replaced whenever the index changes. The signature is ECDSA P-256 over the SHA-256
//! of the index file's bytes as served, byte for byte, with the key that signs `FinalTools-update.json`
//! (`ft_update_core::key`); the platform does the hashing and the check, this module fixes what is hashed and what
//! the signature file holds.
//!
//! An entry names a plug-in with the same fields and the same rules as its `plugin.json`
//! (`ft_plugin_core::manifest::check` is the one rule set), plus where its package is, how large it is and its
//! SHA-256. The package's manifest must say the same as the entry word for word before anything is installed
//! ([`crate::package::matches`]), so what the store page showed is what gets installed.

use std::borrow::Cow;
use std::fmt;

use ft_common::lang;
use ft_plugin_core::manifest::{self, App, English, Manifest, Plugin};
use ft_plugin_core::url;
use ft_plugin_core::version::Version;
use ft_update_core::{base64, hex};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::json;
use crate::news::{Collection, Kind, MAX_COLLECTIONS, MAX_OWN, News};
use crate::page::Page;

pub const FORMAT: u32 = 1;
pub const INDEX_NAME: &str = "index.json";
pub const SIGNATURE_NAME: &str = "index.json.sig";
/// The release whose assets the index and its signature are.
pub const INDEX_TAG: &str = "store-index";
/// The index is a few hundred bytes per plug-in; anything over this is refused unread.
pub const MAX_INDEX: usize = 1 << 20;
/// A signature file is 88 bytes of base64 and a line break.
pub const MAX_SIGNATURE: usize = 1024;
pub const MAX_ENTRIES: usize = 500;
/// A package's largest size.
pub const MAX_PACKAGE: u64 = 64 << 20;
pub const MAX_ICON: u64 = 1 << 20;
/// Each of the two path segments of an asset address.
pub const MAX_SEGMENT: usize = 128;

pub fn index_url(releases: &str) -> String {
    format!("{releases}/download/{INDEX_TAG}/{INDEX_NAME}")
}

pub fn signature_url(releases: &str) -> String {
    format!("{releases}/download/{INDEX_TAG}/{SIGNATURE_NAME}")
}

/// Whether `url` is a release asset of the plug-in repository: `<releases>/download/<tag>/<file>`, exactly two
/// segments of 1 to 128 bytes of ASCII letters, digits, `.`, `_` and `-`, neither starting with `.`, nothing after.
/// Both addresses are read by [`url::parse`], the parser requests go out with; the scheme, the host and the port as
/// written must be `releases`' own.
pub fn is_asset(releases: &str, url: &str) -> bool {
    let (Some(u), Some(r)) = (url::parse(url), url::parse(releases)) else { return false };
    if (u.secure, &u.host, u.port) != (r.secure, &r.host, r.port) {
        return false;
    }
    let Some(rest) = u.path.strip_prefix(r.path.as_str()).and_then(|p| p.strip_prefix("/download/")) else { return false };
    let mut parts = rest.split('/');
    let (Some(tag), Some(file), None) = (parts.next(), parts.next(), parts.next()) else { return false };
    let segment = |s: &str| !s.is_empty() && s.len() <= MAX_SEGMENT && !s.starts_with('.') && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'_' || b == b'-');
    segment(tag) && segment(file)
}

/// The hosts a download of the store may be redirected to: GitHub itself and the two hosts its release assets are
/// served from. Every hop of a redirect is checked against these before it is requested.
pub const REDIRECT_HOSTS: [&str; 3] = ["github.com", "objects.githubusercontent.com", "release-assets.githubusercontent.com"];
/// The most redirects one download follows (GitHub uses one for a release asset).
pub const MAX_REDIRECTS: u32 = 5;

/// Whether a redirect to `url` may be followed: an address [`manifest::plugin_url`] takes (`https`, no user name, no
/// port, a lower-case host) whose host is one of [`REDIRECT_HOSTS`] exactly; anything else, `http` among it, is
/// refused.
pub fn may_redirect_to(url: &str) -> bool {
    manifest::plugin_url(url).is_some_and(|u| REDIRECT_HOSTS.contains(&u.host.as_str()))
}

/// The file as written.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct File {
    pub v: u32,
    #[serde(default)]
    pub generated: u64,
    pub plugins: Vec<EntryFile>,
    /// What is new in FinalTools itself ([`News`]), a list as written: one that is off its shape is left out by itself.
    #[serde(default, skip_serializing_if = "Value::is_null")]
    pub news: Value,
    /// Plug-ins that go together ([`Collection`]), in the same way.
    #[serde(default, skip_serializing_if = "Value::is_null")]
    pub collections: Value,
}

fn yes() -> bool {
    true
}

fn is_yes(b: &bool) -> bool {
    *b
}

fn is_no(b: &bool) -> bool {
    !*b
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct EntryFile {
    pub id: String,
    pub name: String,
    pub version: String,
    pub author: String,
    #[serde(default)]
    pub description: String,
    pub api: u32,
    pub keywords: Vec<String>,
    /// As in `plugin.json`: a plug-in of this build's host API lists none. One of another's may, and it is not looked at.
    #[serde(default, skip_serializing_if = "Value::is_null")]
    pub permissions: Value,
    #[serde(default = "yes", skip_serializing_if = "is_yes")]
    pub panel: bool,
    #[serde(default, skip_serializing_if = "is_no")]
    pub background: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    /// As in `plugin.json`: 应用 lists the entries that have it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub app: Option<App>,
    /// As in `plugin.json`.
    #[serde(default, deserialize_with = "manifest::object", skip_serializing_if = "Option::is_none")]
    pub en: Option<English>,
    /// What the store's page of it shows ([`Page`]), as written: one that is off its shape leaves the entry without a page.
    #[serde(default, skip_serializing_if = "Value::is_null")]
    pub page: Value,
    pub package: PackageFile,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PackageFile {
    pub url: String,
    pub size: u64,
    pub sha256: String,
}

/// An entry that passed: what the store page shows and what the installer checks the package against.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub id: String,
    pub name: String,
    pub version: Version,
    pub author: String,
    pub description: String,
    pub api: u32,
    pub keywords: Vec<String>,
    /// What an entry for another host API says of permissions, as it says it: not looked at here.
    pub permissions: Value,
    pub panel: bool,
    pub background: bool,
    pub icon: Option<String>,
    pub app: Option<App>,
    pub en: Option<English>,
    pub page: Option<Page>,
    pub url: String,
    pub size: u64,
    pub sha256: [u8; 32],
}

impl Entry {
    /// Whether this build can run the plug-in: its host API is this one's.
    pub fn runnable(&self) -> bool {
        self.api == ft_plugin_core::API
    }

    /// Its name in the language in use.
    pub fn shown_name(&self) -> &str {
        English::of(&self.en, lang::current().tag()).map_or(&self.name, |en| &en.name)
    }

    /// Its description, in the same way.
    pub fn shown_description(&self) -> &str {
        English::of(&self.en, lang::current().tag()).map_or(&self.description, |en| &en.description)
    }

    /// The one line of its page, in the same way, or what it says of itself where it has no page.
    pub fn shown_summary(&self) -> &str {
        let Some(page) = &self.page else { return self.shown_description() };
        page.en.as_ref().filter(|_| lang::current() != lang::Lang::Zh).map_or(&page.summary, |en| &en.summary)
    }

    /// Its page, in the same way: `page` itself has both.
    pub fn shown_page(&self) -> Option<Cow<'_, Page>> {
        let page = self.page.as_ref()?;
        Some(if lang::current() == lang::Lang::Zh { Cow::Borrowed(page) } else { page.in_english() })
    }

    /// The entry as written again.
    pub fn to_file(&self) -> EntryFile {
        EntryFile {
            id: self.id.clone(),
            name: self.name.clone(),
            version: self.version.to_string(),
            author: self.author.clone(),
            description: self.description.clone(),
            api: self.api,
            keywords: self.keywords.clone(),
            permissions: self.permissions.clone(),
            panel: self.panel,
            background: self.background,
            icon: self.icon.clone(),
            app: self.app.clone(),
            en: self.en.clone(),
            page: self.page.as_ref().and_then(|p| serde_json::to_value(p).ok()).unwrap_or_default(),
            package: PackageFile { url: self.url.clone(), size: self.size, sha256: hex::encode(&self.sha256) },
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Index {
    pub generated: u64,
    pub plugins: Vec<Entry>,
    pub news: Vec<News>,
    pub collections: Vec<Collection>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refusal {
    TooLong,
    /// Not the JSON object of an index.
    Json,
    Format(u32),
    TooMany,
    /// An entry is off its shape: the manifest rule it broke, by the plug-in's position and id.
    Entry { at: usize, id: String, why: EntryRefusal },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EntryRefusal {
    /// One of the manifest's rules, as `plugin.json` would be refused.
    Manifest(manifest::Refusal),
    /// The id is another entry's too.
    Repeated,
    /// Not a release asset of the plug-in repository.
    Url,
    Size,
    /// Not 64 lower-case hexadecimal digits.
    Hash,
    /// Not a `.png` release asset.
    Icon,
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Refusal::TooLong => write!(f, "the index is longer than {MAX_INDEX} bytes"),
            Refusal::Json => write!(f, "the index is not the JSON object of an index"),
            Refusal::Format(v) => write!(f, "the index has format {v}; this build reads {FORMAT}"),
            Refusal::TooMany => write!(f, "the index lists more than {MAX_ENTRIES} plug-ins"),
            Refusal::Entry { at, id, why } => write!(f, "entry {at} ({id:?}): {why}"),
        }
    }
}

impl fmt::Display for EntryRefusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            EntryRefusal::Manifest(r) => write!(f, "{r}"),
            EntryRefusal::Repeated => write!(f, "the id is listed twice"),
            EntryRefusal::Url => write!(f, "the package address is not a release asset of the plug-in repository"),
            EntryRefusal::Size => write!(f, "the package size is 0 or over {MAX_PACKAGE} bytes"),
            EntryRefusal::Hash => write!(f, "the sha256 is not 64 lower-case hexadecimal digits"),
            EntryRefusal::Icon => write!(f, "the icon is not a .png release asset of the plug-in repository"),
        }
    }
}

impl std::error::Error for Refusal {}

pub fn encode(file: &File) -> String {
    serde_json::to_string_pretty(file).unwrap_or_default()
}

/// A stand-in for the two fields the index does not carry, so the manifest's check can run on an entry.
const ENTRY_STAND_IN: &str = "plugin.exe";

/// The manifest rules over an entry's fields; the entry and the icon are not the index's to say.
fn as_manifest(e: &EntryFile) -> Manifest {
    Manifest {
        api: e.api,
        id: e.id.clone(),
        name: e.name.clone(),
        version: e.version.clone(),
        author: e.author.clone(),
        description: e.description.clone(),
        keywords: e.keywords.clone(),
        amounts: Vec::new(),
        entry: ENTRY_STAND_IN.into(),
        permissions: e.permissions.clone(),
        panel: e.panel,
        background: e.background,
        may_stay: false,
        large: false,
        lines: false,
        gauges: false,
        strip: false,
        settings: false,
        previews: false,
        answers: None,
        hosted: false,
        icon: None,
        app: e.app.clone(),
        account: None,
        close_first: false,
        memory: None,
        // The index says nothing of a removal but here.
        removal: e.en.as_ref().and_then(|en| en.removal.clone()),
        en: e.en.clone(),
    }
}

/// The manifest's checks over an entry, with the API left to the entry: a plug-in for another host is listed, not
/// refused, and [`Entry::runnable`] says it cannot be installed here. What such a one says of permissions is its own
/// host's to read.
fn check_entry(e: &EntryFile, releases: &str, seen: &[Entry]) -> Result<Entry, EntryRefusal> {
    let mut m = Manifest { api: ft_plugin_core::API, ..as_manifest(e) };
    if e.api != ft_plugin_core::API {
        m.permissions = Value::Null;
    }
    let p: Plugin = manifest::check(&m).map_err(EntryRefusal::Manifest)?;
    if seen.iter().any(|s| s.id == p.id) {
        return Err(EntryRefusal::Repeated);
    }
    if !is_asset(releases, &e.package.url) {
        return Err(EntryRefusal::Url);
    }
    if e.package.size == 0 || e.package.size > MAX_PACKAGE {
        return Err(EntryRefusal::Size);
    }
    let sha256 = sha256_of(&e.package.sha256).ok_or(EntryRefusal::Hash)?;
    if let Some(icon) = &e.icon {
        if !is_asset(releases, icon) || !icon.ends_with(".png") {
            return Err(EntryRefusal::Icon);
        }
    }
    Ok(Entry {
        id: p.id,
        name: p.name,
        version: p.version,
        author: p.author,
        description: p.description,
        api: e.api,
        keywords: p.keywords,
        permissions: e.permissions.clone(),
        panel: p.panel,
        background: p.background,
        icon: e.icon.clone(),
        app: p.app,
        en: p.en,
        page: page_of(e, releases),
        url: e.package.url.clone(),
        size: e.package.size,
        sha256,
    })
}

/// What is shown of an entry's page: nothing when it breaks a rule, and none of `news`, `category` and `online` when only
/// that one does.
fn page_of(e: &EntryFile, releases: &str) -> Option<Page> {
    let asset = |url: &str| is_asset(releases, url);
    let mut page = e.page.as_object()?.clone();
    let news = page.remove("news").and_then(|news| told::<News>(&news)).and_then(|news| news.held(&asset, Some(&e.version)));
    let category = page.remove("category").filter(Value::is_string).and_then(|name| serde_json::from_value(name).ok());
    let online = page.remove("online").and_then(|online| online.as_bool());
    let page: Page = serde_json::from_value(Value::Object(page)).ok()?;
    page.check(&asset).ok()?;
    Some(Page { news, category, online, ..page })
}

/// What an object tells, without its English when only that cannot be read.
fn told<T: DeserializeOwned>(v: &Value) -> Option<T> {
    // A list would be read as the fields in their order.
    let fields = v.as_object()?;
    T::deserialize(v).ok().or_else(|| {
        let mut rest = fields.clone();
        rest.remove("en")?;
        T::deserialize(&Value::Object(rest)).ok()
    })
}

/// The first `most` of a list that can be read and that `held` keeps.
fn kept<T: DeserializeOwned>(list: &Value, most: usize, held: impl Fn(T) -> Option<T>) -> Vec<T> {
    list.as_array().into_iter().flatten().filter_map(|v| told(v).and_then(&held)).take(most).collect()
}

/// The whole check of an index whose signature the caller has verified (or is about to: the shape check does not
/// depend on it). `releases` is the repository's releases address the package addresses must hang off.
pub fn decode(text: &str, releases: &str) -> Result<Index, Refusal> {
    if text.len() > MAX_INDEX {
        return Err(Refusal::TooLong);
    }
    let file: File = json::read(text).and_then(|file| serde_json::from_value(file).ok()).ok_or(Refusal::Json)?;
    if file.v != FORMAT {
        return Err(Refusal::Format(file.v));
    }
    if file.plugins.len() > MAX_ENTRIES {
        return Err(Refusal::TooMany);
    }
    let mut plugins: Vec<Entry> = Vec::with_capacity(file.plugins.len());
    for (at, e) in file.plugins.iter().enumerate() {
        let entry = check_entry(e, releases, &plugins).map_err(|why| Refusal::Entry { at, id: e.id.clone(), why })?;
        plugins.push(entry);
    }
    let asset = |url: &str| is_asset(releases, url);
    let news = kept(&file.news, MAX_OWN, |n: News| n.held(&asset, None).filter(|n| n.kind == Kind::Feature));
    let collections = kept(&file.collections, MAX_COLLECTIONS, |c: Collection| c.held(&|id| plugins.iter().any(|p| p.id == id)));
    Ok(Index { generated: file.generated, plugins, news, collections })
}

/// The 32 bytes of a package's `sha256`: exactly 64 lower-case hexadecimal digits, as the store format writes it.
pub fn sha256_of(text: &str) -> Option<[u8; 32]> {
    if text.len() != 64 || !text.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)) {
        return None;
    }
    hex::decode(text).and_then(|b| b.try_into().ok())
}

/// The signature file's 64 bytes: the base64 and at most one line feed after it; any other white space, a carriage
/// return among it, is refused.
pub fn decode_signature(text: &str) -> Option<[u8; 64]> {
    if text.len() > MAX_SIGNATURE {
        return None;
    }
    let line = text.strip_suffix('\n').unwrap_or(text);
    if line.bytes().any(|b| b.is_ascii_whitespace()) {
        return None;
    }
    base64::decode(line).and_then(|b| b.try_into().ok())
}

pub fn encode_signature(signature: &[u8; 64]) -> String {
    format!("{}\n", base64::encode(signature))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    const R: &str = crate::RELEASES;

    pub(crate) fn entry(id: &str, version: &str) -> EntryFile {
        EntryFile {
            id: id.into(),
            name: id.to_ascii_uppercase(),
            version: version.into(),
            author: "FinalTools".into(),
            description: "A test plug-in.".into(),
            api: ft_plugin_core::API,
            keywords: vec![id.into()],
            permissions: Value::Null,
            panel: true,
            background: false,
            icon: None,
            app: None,
            en: None,
            page: Value::Null,
            package: PackageFile { url: format!("{R}/download/{id}-v{version}/{id}-{version}.zip"), size: 1234, sha256: "ab".repeat(32) },
        }
    }

    fn file(plugins: Vec<EntryFile>) -> File {
        File { v: FORMAT, generated: 1_766_100_000, plugins, ..File::default() }
    }

    #[test]
    fn the_addresses_hang_off_the_store_index_release() {
        assert_eq!(index_url(R), "https://github.com/finalseries/FinalTools-plugins/releases/download/store-index/index.json");
        assert_eq!(signature_url(R), "https://github.com/finalseries/FinalTools-plugins/releases/download/store-index/index.json.sig");
        assert_eq!(index_url("http://127.0.0.1:9/r"), "http://127.0.0.1:9/r/download/store-index/index.json");
    }

    #[test]
    fn an_entry_of_an_app_says_so_and_is_held_to_the_manifests_rules() {
        let app = |tools: &[&str]| Some(App { service: "gmail".into(), tools: tools.iter().map(|t| t.to_string()).collect() });
        let with = |tools: &[&str]| decode(&encode(&file(vec![EntryFile { app: app(tools), ..entry("gmail", "0.1.0") }])), R);
        let listed = with(&["GMAIL_FETCH_EMAILS"]).unwrap().plugins.remove(0);
        assert_eq!(listed.app, app(&["GMAIL_FETCH_EMAILS"]));
        assert_eq!(listed.to_file().app, listed.app);
        assert_eq!(with(&[]), Err(Refusal::Entry { at: 0, id: "gmail".into(), why: EntryRefusal::Manifest(manifest::Refusal::App) }));
        assert!(!encode(&file(vec![entry("echo", "0.1.0")])).contains("\"app\""));
    }

    #[test]
    fn an_asset_is_two_plain_segments_under_download() {
        assert!(is_asset(R, &format!("{R}/download/echo-v0.1.0/echo-0.1.0.zip")));
        assert!(is_asset(R, &format!("{R}/download/store-index/index.json")));
        assert!(is_asset("http://127.0.0.1:9/r", "http://127.0.0.1:9/r/download/t/f.zip"));
        assert!(!is_asset("http://127.0.0.1:9/r", "http://127.0.0.1:19/r/download/t/f.zip"), "another port");
        assert!(!is_asset("http://127.0.0.1:9/r", "https://127.0.0.1:9/r/download/t/f.zip"), "another scheme");
        for bad in [
            format!("{R}/download/echo-v0.1.0/echo-0.1.0.zip?x=1"),
            format!("{R}/download/echo-v0.1.0/echo-0.1.0.zip#f"),
            format!("{R}/download/echo-v0.1.0/"),
            format!("{R}/download/echo-v0.1.0"),
            format!("{R}/download/a/b/c.zip"),
            format!("{R}/download/../x/f.zip"),
            format!("{R}/download/.hidden/f.zip"),
            format!("{R}/download/t/.f.zip"),
            format!("{R}/download/t/f zip"),
            format!("{R}/download/t/{}", "f".repeat(MAX_SEGMENT + 1)),
            format!("{R}/latest/download/f.zip"),
            "https://github.com/finalseries/FinalTools/releases/download/v0.1.0/f.zip".to_string(),
            "https://evil.example/finalseries/FinalTools-plugins/releases/download/t/f.zip".to_string(),
            "http://github.com/finalseries/FinalTools-plugins/releases/download/t/f.zip".to_string(),
            "https://github.com:443/finalseries/FinalTools-plugins/releases/download/t/f.zip".to_string(),
            "https://user@github.com/finalseries/FinalTools-plugins/releases/download/t/f.zip".to_string(),
            "https://GitHub.com/finalseries/FinalTools-plugins/releases/download/t/f.zip".to_string(),
            "https://github.com/finalseries/FinalTools-plugins/releases/download/t/f%2Ezip".to_string(),
            String::new(),
        ] {
            assert!(!is_asset(R, &bad), "{bad:?}");
        }
    }

    #[test]
    fn a_redirect_is_followed_only_to_githubs_hosts_over_https() {
        for ok in [
            "https://github.com/finalseries/FinalTools-plugins/releases/download/t/f.zip",
            "https://objects.githubusercontent.com/github-production-release-asset/1/2?X-Amz-Signature=a&b=c",
            "https://release-assets.githubusercontent.com/github-production-release-asset/1/2?sp=r&sig=x",
            "https://github.com",
        ] {
            assert!(may_redirect_to(ok), "{ok}");
        }
        for bad in [
            "http://objects.githubusercontent.com/x",
            "http://github.com/x",
            "https://evil.example/x",
            "https://githubusercontent.com/x",
            "https://raw.githubusercontent.com/x",
            "https://objects.githubusercontent.com.evil.example/x",
            "https://evil.example/objects.githubusercontent.com",
            "https://user@github.com/x",
            "https://github.com:8443/x",
            "https://GitHub.com/x",
            "ftp://github.com/x",
            "/relative",
            "",
        ] {
            assert!(!may_redirect_to(bad), "{bad}");
        }
    }

    #[test]
    fn a_good_index_decodes_and_its_entries_write_back_the_same() {
        let f = file(vec![entry("echo", "0.1.0"), EntryFile { icon: Some(format!("{R}/download/unit-v1.2.3/icon.png")), api: ft_plugin_core::API + 1, background: true, ..entry("unit", "1.2.3") }]);
        let text = encode(&f);
        let index = decode(&text, R).unwrap();
        assert_eq!(index.generated, 1_766_100_000);
        assert_eq!(index.plugins.len(), 2);
        let e = &index.plugins[0];
        assert_eq!((e.id.as_str(), e.version.to_string().as_str(), e.panel, e.background, e.size), ("echo", "0.1.0", true, false, 1234));
        assert_eq!(e.sha256, [0xab; 32]);
        assert!(e.runnable());
        assert!(!index.plugins[1].runnable(), "a plug-in for a later host is listed, not installable");
        assert_eq!(index.plugins.iter().map(Entry::to_file).collect::<Vec<_>>(), f.plugins);
        // Unknown fields and any spacing are taken.
        let spaced = text.replace("\"v\": 1,", "\"v\": 1, \"note\": \"x\",");
        assert_eq!(decode(&spaced, R).unwrap(), index);
        // An empty index is an index.
        assert_eq!(decode(&encode(&file(vec![])), R).unwrap().plugins, []);
    }

    #[test]
    fn the_shape_is_refused_where_it_is_off() {
        assert_eq!(decode("nope", R), Err(Refusal::Json));
        assert_eq!(decode("[]", R), Err(Refusal::Json));
        assert_eq!(decode(r#"{"v":1}"#, R), Err(Refusal::Json), "plugins is required");
        assert_eq!(decode(r#"{"v":1,"plugins":[],"plugins":[]}"#, R), Err(Refusal::Json), "and is said once");
        assert_eq!(decode(r#"{"v":2,"plugins":[]}"#, R), Err(Refusal::Format(2)));
        assert_eq!(decode(&" ".repeat(MAX_INDEX + 1), R), Err(Refusal::TooLong));
        let many: Vec<EntryFile> = (0..=MAX_ENTRIES).map(|i| entry(&format!("p{i}"), "0.1.0")).collect();
        assert_eq!(decode(&encode(&file(many)), R), Err(Refusal::TooMany));
    }

    #[test]
    fn an_entry_for_an_earlier_host_is_written_again_as_it_was() {
        let old = EntryFile { api: ft_plugin_core::API - 1, permissions: serde_json::json!({"files": ["read"], "net": ["a.example"]}), ..entry("echo", "0.1.0") };
        let text = encode(&file(vec![old.clone()]));
        let read = decode(&text, R).unwrap().plugins.remove(0);
        assert!(!read.runnable());
        assert_eq!(read.to_file(), old);
        assert_eq!(encode(&file(vec![read.to_file()])), text);
    }

    #[test]
    fn each_entry_is_held_to_the_manifest_rules_and_its_own() {
        let with = |f: &dyn Fn(&mut EntryFile)| {
            let mut e = entry("echo", "0.1.0");
            f(&mut e);
            decode(&encode(&file(vec![e])), R).map(|_| ())
        };
        let entry_err = |why: EntryRefusal| Err(Refusal::Entry { at: 0, id: "echo".into(), why });
        let rule = |r: manifest::Refusal| entry_err(EntryRefusal::Manifest(r));
        assert_eq!(with(&|e| e.name = String::new()), rule(manifest::Refusal::Name));
        assert_eq!(with(&|e| e.version = "1.0".into()), rule(manifest::Refusal::Version));
        assert_eq!(with(&|e| e.author = " x".into()), rule(manifest::Refusal::Author));
        assert_eq!(with(&|e| e.description = "a\nb".into()), rule(manifest::Refusal::Description));
        assert_eq!(with(&|e| e.keywords = vec![]), rule(manifest::Refusal::Keywords));
        assert_eq!(with(&|e| e.keywords = vec!["a b".into()]), rule(manifest::Refusal::Keyword("a b".into())));
        let read = || serde_json::json!({ "files": ["read"], "net": ["api.example.com"] });
        assert_eq!(with(&|e| e.permissions = read()), rule(manifest::Refusal::Permissions));
        assert_eq!(with(&|e| e.permissions = serde_json::json!({ "files": [], "net": [] })), rule(manifest::Refusal::Permissions));
        assert_eq!(with(&|e| e.permissions = serde_json::json!({})), Ok(()));
        assert_eq!(with(&|e| (e.api, e.permissions) = (1, read())), Ok(()), "one of the sandbox's stays listed");
        assert_eq!(with(&|e| e.package.url = "https://example.com/f.zip".into()), entry_err(EntryRefusal::Url));
        assert_eq!(with(&|e| e.package.size = 0), entry_err(EntryRefusal::Size));
        assert_eq!(with(&|e| e.package.size = MAX_PACKAGE + 1), entry_err(EntryRefusal::Size));
        assert_eq!(with(&|e| e.package.sha256 = "ab".into()), entry_err(EntryRefusal::Hash));
        assert_eq!(with(&|e| e.package.sha256 = "zz".repeat(32)), entry_err(EntryRefusal::Hash));
        assert_eq!(with(&|e| e.package.sha256 = "AB".repeat(32)), entry_err(EntryRefusal::Hash), "upper case");
        assert_eq!(with(&|e| e.package.sha256 = format!("{}Ab", "ab".repeat(31))), entry_err(EntryRefusal::Hash), "one upper-case digit");
        assert_eq!(with(&|e| e.package.sha256 = "ab".repeat(33)), entry_err(EntryRefusal::Hash), "33 bytes");
        assert_eq!(with(&|e| e.package.sha256 = format!(" {}", "ab".repeat(32))), entry_err(EntryRefusal::Hash));
        assert_eq!(with(&|e| e.package.sha256 = "0123456789abcdef".repeat(4)), Ok(()));
        assert_eq!(with(&|e| e.icon = Some(format!("{R}/download/t/icon.jpg"))), entry_err(EntryRefusal::Icon));
        assert_eq!(with(&|e| e.icon = Some("https://example.com/icon.png".into())), entry_err(EntryRefusal::Icon));
        assert_eq!(with(&|e| e.api = 0), Ok(()), "another API is listed, not refused");
        // A bad id is told by position; a repeated id is the second entry's refusal.
        let mut bad = entry("Echo", "0.1.0");
        bad.id = "Echo".into();
        assert_eq!(decode(&encode(&file(vec![bad])), R), Err(Refusal::Entry { at: 0, id: "Echo".into(), why: EntryRefusal::Manifest(manifest::Refusal::Id) }));
        let twice = file(vec![entry("echo", "0.1.0"), entry("echo", "0.2.0")]);
        assert_eq!(decode(&encode(&twice), R), Err(Refusal::Entry { at: 1, id: "echo".into(), why: EntryRefusal::Repeated }));
    }

    #[test]
    fn news_that_is_off_costs_nothing_but_itself() {
        let at = |v: Value| serde_json::from_str::<Value>(&v.to_string().replace("https://a.example", &format!("{R}/download/store-index"))).unwrap();
        let (new, feature) = (at(crate::news::tests::new()), at(crate::news::tests::feature()));
        let page = |news: &Value| {
            let page = serde_json::json!({ "summary": "一句话", "category": "media", "news": news });
            decode(&encode(&file(vec![EntryFile { page, ..entry("echo", "0.3.0") }])), R).unwrap().plugins.remove(0).page.unwrap()
        };
        assert_eq!(page(&new).news.unwrap().kind, Kind::New);
        let off = page(&feature);
        assert_eq!((off.summary.as_str(), off.category.is_some(), off.news), ("一句话", true, None), "it is of 0.4.0, which is not listed");

        let long = at(serde_json::json!({ "kind": "feature", "since": "1" }));
        let both = |plugins: &[&str]| serde_json::json!({ "title": "一起用", "lead": "两个扩展", "background": "#000000", "ink": "light", "plugins": plugins });
        let of = |news: Value, collections: Value| decode(&encode(&File { news, collections, ..file(vec![entry("a", "0.1.0"), entry("b", "0.1.0")]) }), R).unwrap();
        let index = of(Value::Array(vec![new, long, feature.clone(), Value::Null, feature.clone()]), Value::Array(vec![both(&["a", "gone"]), Value::from(3), both(&["b", "gone", "a"])]));
        assert_eq!((index.plugins.len(), index.news.len(), index.collections.len()), (2, 2, 1), "a new plug-in is not FinalTools' own");
        assert_eq!(index.collections[0].plugins, ["b", "a"]);
        let many = of(Value::Array(vec![feature.clone(); 7]), Value::Array(vec![both(&["a", "b"]); 6]));
        assert_eq!((many.news.len(), many.collections.len()), (MAX_OWN, MAX_COLLECTIONS));
        let mut pictured = feature.clone();
        pictured["en"]["sections"][0]["image"] = feature["sections"][0]["image"].clone();
        let mut listed = both(&["a", "b"]);
        listed["en"] = serde_json::json!(["Together", "Two"]);
        let chinese = of(Value::Array(vec![pictured]), Value::Array(vec![listed]));
        assert_eq!((&chinese.news[0].en, &chinese.collections[0].en), (&None, &None), "only the English is off");
        let none = of(feature, Value::from("x"));
        assert_eq!((none.plugins.len(), none.news, none.collections), (2, vec![], vec![]), "what is no list is none");
    }

    #[test]
    fn what_cannot_be_read_costs_nothing_but_itself() {
        let feature = crate::news::tests::feature().to_string().replace("https://a.example", &format!("{R}/download/store-index"));
        let both = r##"{"title":"一起用","lead":"两个扩展","background":"#000000","ink":"light","plugins":["a","b"]}"##;
        let written = |page: &str| serde_json::to_string(&entry("a", "0.4.0")).unwrap().replacen('{', &format!(r#"{{"page":{page},"#), 1);
        let own = |key: &str| format!(r#"{{"{key}serde_json::private::RawValue":"false"}}"#);
        let other = ["null", r#"["files",false]"#, r#"{"files":null}"#].map(String::from);
        for off in json::tests::unreadables().into_iter().chain([own("$"), own("\\u0024")]) {
            let page = |page: &str| {
                let text = format!(r#"{{"v":1,"plugins":[{}]}}"#, written(page));
                decode(&text, R).unwrap().plugins.remove(0).page
            };
            assert_eq!(page(&off), None);
            let asks = serde_json::to_string(&entry("a", "0.4.0")).unwrap().replacen('{', &format!(r#"{{"permissions":{off},"#), 1);
            let why = decode(&format!(r#"{{"v":1,"plugins":[{asks}]}}"#), R);
            assert_eq!(why, Err(Refusal::Entry { at: 0, id: "a".into(), why: EntryRefusal::Manifest(manifest::Refusal::Permissions) }), "it is not as if it asked for none");
            for off in other.iter().chain([&off]) {
                let bad = page(&format!(r#"{{"summary":"一句话","later":{off},"category":{off},"online":{off},"news":{{"kind":"feature","since":{off}}}}}"#)).unwrap();
                assert_eq!((bad.summary.as_str(), bad.category, bad.online, bad.news), ("一句话", None, None, None), "{off}");
                assert_eq!(page(&format!(r#"{{"summary":"一句话","news":{off}}}"#)).unwrap().news, None, "{off}");
            }
            for part in ["features", "needs", "icon", "shots", "en"] {
                assert_eq!(page(&format!(r#"{{"summary":"一句话","{part}":{off}}}"#)), None, "{part} is not as if it were not said");
            }
            for at in ["/sections/0/image", "/points", "/before", "/cover"] {
                let mut card: Value = serde_json::from_str(&feature).unwrap();
                *card.pointer_mut(at).unwrap() = "HERE".into();
                let held = page(&format!(r#"{{"summary":"一句话","news":{}}}"#, card.to_string().replace(r#""HERE""#, &off))).unwrap();
                assert_eq!(held.news, None, "{at}");
            }
            let english = page(&format!(r#"{{"summary":"一句话","news":{}}}"#, feature.replace(r#""Drop a game in, and it finds the console""#, &off)));
            assert_eq!(english.unwrap().news.map(|n| n.en), Some(None), "only the English is left out");

            let text = format!(r#"{{"v":1,"later":{off},"later":1,"$serde_json::private::RawValue":"x","news":[{off},{{"kind":"feature","since":{off}}},{feature}],"collections":[{both},{{"title":{off}}}],"plugins":[{},{}]}}"#, written("null"), serde_json::to_string(&entry("b", "0.1.0")).unwrap());
            let index = decode(&text, R).unwrap();
            assert_eq!((index.news.len(), index.collections.len()), (1, 1), "the good ones are kept");
        }
    }

    #[test]
    fn a_page_is_shown_when_it_is_whole_and_never_costs_the_entry() {
        let icon = |url: &str| serde_json::json!({"summary": "一句话", "icon": {"url": url, "size": 10, "sha256": "ab".repeat(32)}});
        let read = |page: Value| decode(&encode(&file(vec![EntryFile { page, ..entry("echo", "0.1.0") }])), R).unwrap().plugins.remove(0);
        let good = icon(&format!("{R}/download/store-index/echo-icon.png"));
        let listed = read(good.clone());
        assert_eq!(listed.page.as_ref().unwrap().summary, "一句话");
        assert_eq!(listed.to_file().page, good);
        for off in [Value::Null, serde_json::json!("text"), serde_json::json!(["一句话"]), serde_json::json!({}), serde_json::json!({"summary": 1}), serde_json::json!({"summary": "一句话", "en": ["One line"]}), icon("https://evil.example/icon.png")] {
            assert_eq!(read(off).page, None);
        }
    }

    #[test]
    fn an_entry_is_shown_in_the_language_in_use() {
        let english = |removal: Option<&str>| English { name: "Echo Tool".into(), description: "Shows what you drop on it.".into(), removal: removal.map(str::to_string) };
        let page = serde_json::json!({ "summary": "一句话", "en": { "summary": "One line" } });
        // The index does not say what is told before a removal but in English, which is not looked at here.
        for removal in [None, Some("It keeps its notes.")] {
            let written = EntryFile { en: Some(english(removal)), page: page.clone(), ..entry("echo", "0.1.0") };
            let e = decode(&encode(&file(vec![written.clone()])), R).unwrap().plugins.remove(0);
            assert_eq!(e.to_file(), written);
            let shown = || (e.shown_name().to_string(), e.shown_description().to_string(), e.shown_page().unwrap().summary.clone());
            assert_eq!(lang::with(lang::Lang::En, || e.shown_summary().to_string()), "One line");
            assert_eq!(e.shown_summary(), "一句话");
            assert_eq!(shown(), ("ECHO".into(), "A test plug-in.".into(), "一句话".into()));
            assert_eq!(lang::with(lang::Lang::En, shown), ("Echo Tool".into(), "Shows what you drop on it.".into(), "One line".into()));
        }
        let alone = decode(&encode(&file(vec![entry("echo", "0.1.0")])), R).unwrap().plugins.remove(0);
        assert_eq!(lang::with(lang::Lang::En, || (alone.shown_name().to_string(), alone.shown_page().is_none())), ("ECHO".into(), true));
        assert_eq!(alone.shown_summary(), "A test plug-in.");
        let off = EntryFile { en: Some(English { name: String::new(), ..english(None) }), ..entry("echo", "0.1.0") };
        let why = EntryRefusal::Manifest(manifest::Refusal::English);
        assert_eq!(decode(&encode(&file(vec![off])), R), Err(Refusal::Entry { at: 0, id: "echo".into(), why }));
    }

    #[test]
    fn the_signature_file_is_one_base64_line() {
        let sig = [7u8; 64];
        let text = encode_signature(&sig);
        assert!(text.ends_with('\n') && text.len() == 89);
        assert_eq!(decode_signature(&text), Some(sig));
        assert_eq!(decode_signature(text.trim()), Some(sig));
        // One line feed at the end and nothing else: no other white space anywhere.
        let bare = text.trim_end().to_string();
        for bad in [format!("{bare}\n\n"), format!("{bare}\r\n"), format!(" {bare}"), format!("{bare} "), format!("{bare}\t"), format!("\n{bare}"), format!("{}\n{}", &bare[..40], &bare[40..])] {
            assert_eq!(decode_signature(&bad), None, "{bad:?}");
        }
        assert_eq!(decode_signature(&base64::encode(&[1u8; 63])), None);
        assert_eq!(decode_signature(&base64::encode(&[1u8; 65])), None);
        assert_eq!(decode_signature("*".repeat(88).as_str()), None);
        assert_eq!(decode_signature(&" ".repeat(MAX_SIGNATURE + 1)), None);
        assert_eq!(decode_signature(""), None);
    }
}
