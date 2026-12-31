//! Only authenticated descriptions can select files to execute. The two
//! built-in standalone tools are pinned to the same artifacts as setup-download.
use super::*;
use ring::signature::{ED25519, UnparsedPublicKey};
use semver::Version;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::HashSet;

pub(crate) fn github_host(url: &url::Url) -> bool {
    url.scheme() == "https"
        && url.port().is_none()
        && url.username().is_empty()
        && url.password().is_none()
        && matches!(
            url.host_str(),
            Some(
                "github.com"
                    | "release-assets.githubusercontent.com"
                    | "objects.githubusercontent.com"
                    | "github-releases.githubusercontent.com"
            )
        )
}
pub(super) const KEY: Option<&str> = match option_env!("OPVID2_UPDATE_KEY") {
    Some(key) => Some(key),
    None => Some("dc8d0d46dccb1639e1721a0b241e21a30ca04466aded260ae7cc0b5e9e86c6a9"),
};
#[cfg(feature = "desktop")]
pub(super) const URL: Option<&str> = match option_env!("OPVID2_UPDATE_URL") {
    Some(url) => Some(url),
    None => {
        Some("https://github.com/AlexVMD/OPvidStudio2/releases/latest/download/opvid-stable.json")
    }
};
pub(super) const BAD: &str = "Каталог обновлений повреждён или несовместим с этой сборкой.";
const TRUST: &str = "Не удалось подтвердить подпись обновления OPvid.";
pub(super) const IDS: [&str; 8] = ["app", "yt", "deno", "ffmpeg", "cpu", "cuda", "llama", "ct2"];
#[cfg(feature = "desktop")]
pub(super) const NAMES: [&str; 8] = [
    "OPvid 2",
    "yt-dlp",
    "Deno",
    "FFmpeg и ffprobe",
    "Whisper CPU",
    "Whisper CUDA",
    "llama.cpp",
    "CTranslate2",
];
pub(super) const BASE: [&str; 8] = [
    env!("CARGO_PKG_VERSION"),
    "2026.12.12",
    "2.9.10",
    "5.1.0-dev.20220601.c6364b711b",
    "5907.0.0",
    "5907.0.0",
    "13810.0.0",
    "4.8.1",
];
#[cfg(feature = "desktop")]
pub(super) const YT_URL: &str =
    "https://github.com/yt-dlp/yt-dlp/releases/download/2026.12.12/yt-dlp.exe";
#[cfg(feature = "desktop")]
pub(super) const DENO_URL: &str =
    "https://github.com/denoland/deno/releases/download/v2.9.10/deno-x86_64-pc-windows-msvc.zip";
#[cfg(feature = "desktop")]
pub(super) const ZIP_HASH: &str =
    "a450f28de01bcad49005eb4a1963883e871c19a0a1f642292882e5d079f3482d";
#[cfg(feature = "desktop")]
pub(super) const ZIP_SIZE: u64 = 44231544;
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Signed {
    pub payload: String,
    pub signature: String,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(super) enum Proof {
    Bundled(String),
    Signed(Signed),
}
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Asset {
    pub name: String,
    pub sha256: String,
    pub size: u64,
}
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Package {
    product: String,
    compat: u32,
    pub id: String,
    pub version: String,
    expires: u64,
    pub files: Vec<Asset>,
}
#[derive(Debug, Clone)]
pub(super) struct Item {
    pub proof: Proof,
    pub package: Package,
}
impl Item {
    #[cfg(feature = "desktop")]
    pub fn bytes(&self) -> u64 {
        if self.proof == Proof::Bundled("deno".into()) {
            ZIP_SIZE
        } else {
            self.package.files.iter().map(|f| f.size).sum()
        }
    }
    pub fn slot(&self, root: &Path) -> PathBuf {
        let bytes = serde_json::to_vec(&self.proof).expect("serializable package");
        root.join(format!("{:x}", Sha256::digest(bytes)))
    }
}
pub(super) fn builtin(id: &str) -> Result<Item> {
    let (version, size, sha256) = match id {
        "yt" => (
            BASE[1],
            23676803,
            "4ecf269cf8d492df9a1e5c8b52658a2b531bb18cb7739045229707fa3d8c76b6",
        ),
        "deno" => (
            BASE[2],
            101156128,
            "428008ea031e5de664a50d321e1f628bde45d6d40d333e861868b1af412340b2",
        ),
        _ => return Err(BAD),
    };
    Ok(Item {
        proof: Proof::Bundled(id.into()),
        package: Package {
            product: "opvid2-windows-x64".into(),
            compat: 1,
            id: id.into(),
            version: version.into(),
            expires: u64::MAX,
            files: vec![Asset {
                name: required(id)[0].into(),
                sha256: sha256.into(),
                size,
            }],
        },
    })
}
pub(super) fn required(id: &str) -> &'static [&'static str] {
    match id {
        "app" => &["opvid2.exe"],
        "yt" => &["yt-dlp.exe"],
        "deno" => &["deno.exe"],
        "ffmpeg" => &["ffmpeg.exe", "ffprobe.exe"],
        "cpu" | "cuda" => &["whisper-cli.exe", "whisper.dll", "ggml.dll"],
        "llama" => &[
            "llama-server.exe",
            "llama-server-impl.dll",
            "llama-common.dll",
            "ggml.dll",
            "ggml-base.dll",
            "ggml-cuda.dll",
            "cublasLt64_12.dll",
            "mtmd.dll",
            "llama.dll",
            "cublas64_12.dll",
            "cudart64_12.dll",
        ],
        "ct2" => &["ct2-bridge.exe", "ctranslate2.dll", "libiomp5md.dll"],
        _ => &[],
    }
}
fn decode<const N: usize>(s: &str) -> Result<[u8; N]> {
    if s.len() != N * 2 || !s.is_ascii() {
        return Err(TRUST);
    }
    let mut data = [0; N];
    for (i, b) in data.iter_mut().enumerate() {
        *b = u8::from_str_radix(&s[2 * i..2 * i + 2], 16).map_err(|_| TRUST)?
    }
    Ok(data)
}
pub(super) fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(u64::MAX, |v| v.as_secs())
}
pub(super) fn validate(proof: Proof, key: Option<&str>, fresh: bool) -> Result<Item> {
    let Proof::Signed(signed) = &proof else {
        let Proof::Bundled(id) = proof else {
            unreachable!()
        };
        return builtin(&id);
    };
    authenticate(signed, key)?;
    parse_signed(proof, fresh)
}
pub(super) fn authenticate(signed: &Signed, key: Option<&str>) -> Result<()> {
    let public = decode::<32>(key.ok_or(TRUST)?)?;
    UnparsedPublicKey::new(&ED25519, public)
        .verify(signed.payload.as_bytes(), &decode::<64>(&signed.signature)?)
        .map_err(|_| TRUST)
}
fn parse_signed(proof: Proof, fresh: bool) -> Result<Item> {
    let Proof::Signed(signed) = &proof else {
        return Err(BAD);
    };
    let p: Package = serde_json::from_str(&signed.payload).map_err(|_| BAD)?;
    let version = Version::parse(&p.version).map_err(|_| BAD)?;
    if p.product != "opvid2-windows-x64"
        || p.compat != 1
        || !IDS.contains(&p.id.as_str())
        || p.version.len() > 48
        || !version.build.is_empty()
        || p.files.len() > 128
    {
        return Err(BAD);
    }
    if fresh && p.expires <= now() {
        return Err("Срок действия каталога истёк. Повторите проверку.");
    }
    let mut seen = HashSet::new();
    let mut size = 0u64;
    for asset in &p.files {
        let name = &asset.name;
        let lower = name.to_ascii_lowercase();
        let dll =
            matches!(p.id.as_str(), "cpu" | "cuda" | "llama" | "ct2") && lower.ends_with(".dll");
        let stem = lower.split('.').next().ok_or(BAD)?;
        if !(dll || required(&p.id).contains(&name.as_str()))
            || name.len() > 100
            || !name
                .as_bytes()
                .first()
                .is_some_and(u8::is_ascii_alphanumeric)
            || !name
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
            || matches!(stem, "con" | "prn" | "aux" | "nul")
            || stem.starts_with("com") && stem[3..].parse::<u8>().is_ok()
            || stem.starts_with("lpt") && stem[3..].parse::<u8>().is_ok()
            || !seen.insert(lower)
            || asset.size == 0
            || asset.sha256.len() != 64
            || !asset
                .sha256
                .bytes()
                .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
        {
            return Err(BAD);
        }
        size = size.checked_add(asset.size).ok_or(BAD)?;
    }
    if size > 4 * 1024 * 1024 * 1024
        || !required(&p.id)
            .iter()
            .all(|name| seen.contains(&name.to_ascii_lowercase()))
    {
        return Err(BAD);
    }
    Ok(Item { proof, package: p })
}

#[cfg(any(feature = "desktop", test))]
pub(super) fn catalog(raw: &[u8], key: Option<&str>) -> Result<Vec<Item>> {
    let signed: Vec<Signed> = serde_json::from_slice(raw).map_err(|_| BAD)?;
    if signed.is_empty() || signed.len() > IDS.len() {
        return Err(BAD);
    }
    let mut seen = HashSet::new();
    signed
        .into_iter()
        .map(|s| {
            let item = validate(Proof::Signed(s), key, true)?;
            if !seen.insert(item.package.id.clone()) {
                return Err(BAD);
            }
            Ok(item)
        })
        .collect()
}
