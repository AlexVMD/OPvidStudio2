//! Offline publisher for OPvid 2 Windows x64. Keep the private key outside
//! the package tree in a directory accessible only to the publisher.
//! cargo run --example update_feed -- keygen <new-keyfile>
//! cargo run --example update_feed -- sign <keyfile> <input-dir> <new-output-dir>

use ring::{
    rand::SystemRandom,
    signature::{Ed25519KeyPair, KeyPair},
};
use semver::Version;
use serde::Serialize;
use std::{
    collections::HashSet,
    env,
    fmt::Write as _,
    fs::{self, File, OpenOptions},
    io::{Read, Write},
    path::Path,
    time::{SystemTime, UNIX_EPOCH},
};
use tempfile::NamedTempFile;
use zeroize::Zeroizing;

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
const MAX_BYTES: u64 = 4 * 1024 * 1024 * 1024;
const BAD_KEY: &str = "Нужен закрытый ключ Ed25519 в формате PKCS#8.";
const BAD_FILE: &str = "Ожидается обычный файл без ссылок.";

#[derive(Serialize)]
struct Payload<'a> {
    product: &'static str,
    compat: u32,
    id: &'a str,
    version: &'a str,
    expires: u64,
    files: Vec<Binary>,
}

#[derive(Serialize)]
struct Binary {
    name: String,
    size: u64,
    sha256: String,
}

#[derive(Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Signed {
    payload: String,
    signature: String,
}

fn hex(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        write!(out, "{byte:02x}").expect("writing to a String");
    }
    out
}

#[cfg(windows)]
fn sealed(input: &[u8], encrypt: bool) -> Result<Zeroizing<Vec<u8>>> {
    use std::ptr::{null, null_mut};
    use windows_sys::Win32::{
        Foundation::LocalFree,
        Security::Cryptography::{
            CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData, CryptUnprotectData,
        },
    };
    use zeroize::Zeroize;
    let blob = CRYPT_INTEGER_BLOB {
        cbData: input.len().try_into()?,
        pbData: input.as_ptr().cast_mut(),
    };
    let mut out = CRYPT_INTEGER_BLOB::default();
    // SAFETY: DPAPI reads the bounded input, owns the returned buffer and
    // never presents UI. Wipe the single output allocation before LocalFree.
    unsafe {
        let ok = if encrypt {
            CryptProtectData(
                &blob,
                null(),
                null(),
                null(),
                null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut out,
            )
        } else {
            CryptUnprotectData(
                &blob,
                null_mut(),
                null(),
                null(),
                null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut out,
            )
        };
        if ok == 0 || out.pbData.is_null() {
            return Err("Windows DPAPI unavailable.".into());
        }
        let bytes = std::slice::from_raw_parts_mut(out.pbData, out.cbData as usize);
        let result = Zeroizing::new(bytes.to_vec());
        bytes.zeroize();
        LocalFree(out.pbData.cast());
        Ok(result)
    }
}
#[cfg(not(windows))]
fn sealed(_: &[u8], _: bool) -> Result<Zeroizing<Vec<u8>>> {
    Err("Only available on Windows.".into())
}
fn protected(path: &Path) -> bool {
    path.extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("dpapi"))
}
fn open_key(path: &Path) -> Result<Ed25519KeyPair> {
    let mut der = Zeroizing::new(Vec::with_capacity(4096));
    open_file(path)?.take(4096).read_to_end(&mut der)?;
    if protected(path) {
        der = sealed(&der, false)?
    }
    Ed25519KeyPair::from_pkcs8(&der).map_err(|_| BAD_KEY.into())
}
fn keygen(path: &Path) -> Result<()> {
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let der = Ed25519KeyPair::generate_pkcs8(&SystemRandom::new())
        .map_err(|_| "Не удалось создать ключ Ed25519.")?;
    let key = Ed25519KeyPair::from_pkcs8(der.as_ref()).map_err(|_| BAD_KEY)?;
    let mut file = options.open(path)?;
    if protected(path) {
        file.write_all(&sealed(der.as_ref(), true)?)?
    } else {
        file.write_all(der.as_ref())?
    }
    file.sync_all()?;
    println!("{}", hex(key.public_key().as_ref()));
    Ok(())
}

fn plain_metadata(path: &Path) -> Result<fs::Metadata> {
    let meta = fs::symlink_metadata(path)?;
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        use windows_sys::Win32::Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT;
        if meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
            return Err("Недопустимая точка повторной обработки.".into());
        }
    }
    if meta.is_symlink() {
        return Err("Символические ссылки недопустимы.".into());
    }
    Ok(meta)
}

fn open_file(path: &Path) -> Result<File> {
    if !plain_metadata(path)?.is_file() {
        return Err(BAD_FILE.into());
    }
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        use windows_sys::Win32::Storage::FileSystem::{
            FILE_FLAG_OPEN_REPARSE_POINT, FILE_SHARE_READ,
        };
        options
            .share_mode(FILE_SHARE_READ)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT);
    }
    let file = options.open(path)?;
    #[cfg(windows)]
    {
        use std::os::windows::io::AsRawHandle;
        use windows_sys::Win32::Storage::FileSystem::{
            BY_HANDLE_FILE_INFORMATION, FILE_ATTRIBUTE_REPARSE_POINT, GetFileInformationByHandle,
        };
        let mut info = BY_HANDLE_FILE_INFORMATION::default();
        // SAFETY: file owns the live handle and info is writable for this call.
        if unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut info) } == 0
            || info.nNumberOfLinks != 1
            || info.dwFileAttributes & FILE_ATTRIBUTE_REPARSE_POINT != 0
        {
            return Err(BAD_FILE.into());
        }
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if file.metadata()?.nlink() != 1 {
            return Err(BAD_FILE.into());
        }
    }
    Ok(file)
}

fn entries(dir: &Path, limit: usize) -> Result<Vec<String>> {
    if !plain_metadata(dir)?.is_dir() {
        return Err("Ожидается папка пакета.".into());
    }
    let mut names = Vec::new();
    for item in fs::read_dir(dir)? {
        if names.len() == limit {
            return Err("Превышено число пакетов, версий или файлов.".into());
        }
        names.push(
            item?
                .file_name()
                .into_string()
                .map_err(|_| "Недопустимое имя.")?,
        );
    }
    if names.is_empty() {
        return Err("Пустая папка в наборе обновлений.".into());
    }
    names.sort_unstable();
    Ok(names)
}

// Mirror the receiver's required files in src/updates/package.rs. Windows
// compares DLL names case-insensitively. Keep original names in the payload.
fn validate_files(id: &str, names: &[String]) -> Result<()> {
    let required: &[&str] = match id {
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
        _ => return Err("Неизвестный компонент.".into()),
    };
    let dlls = matches!(id, "cpu" | "cuda" | "llama" | "ct2");
    let mut seen = HashSet::new();
    for name in names {
        let lower = name.to_ascii_lowercase();
        let stem = lower.split('.').next().unwrap_or_default();
        let device = matches!(stem, "con" | "prn" | "aux" | "nul")
            || ["com", "lpt"].iter().any(|&prefix| {
                stem.strip_prefix(prefix)
                    .is_some_and(|n| n.parse::<u8>().is_ok())
            });
        if name.len() > 100
            || device
            || !name
                .as_bytes()
                .first()
                .is_some_and(u8::is_ascii_alphanumeric)
            || !name
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
            || !(required.contains(&name.as_str()) || dlls && lower.ends_with(".dll"))
            || !seen.insert(lower)
        {
            return Err(format!("Недопустимый или повторяющийся файл в пакете {id}.").into());
        }
    }
    if required
        .iter()
        .any(|name| !seen.contains(&name.to_ascii_lowercase()))
    {
        return Err(format!("Неполный состав пакета {id}.").into());
    }
    Ok(())
}

fn copy_blob(dir: &Path, name: String, blobs: &Path, remaining: u64) -> Result<Binary> {
    use sha2::{Digest, Sha256};
    let mut source = open_file(&dir.join(&name))?;
    let size = source.metadata()?.len();
    if size == 0 || size > remaining {
        return Err("Пустой файл или размер пакета превышает 4 ГиБ.".into());
    }
    let mut tmp = NamedTempFile::new_in(blobs)?;
    let mut digest = Sha256::new();
    let mut buffer = vec![0u8; 256 * 1024];
    let mut copied = 0;
    loop {
        let n = source.read(&mut buffer)?;
        if n == 0 {
            break;
        }
        copied += n as u64;
        if copied > size {
            break;
        }
        tmp.write_all(&buffer[..n])?;
        digest.update(&buffer[..n]);
    }
    if copied != size {
        return Err("Размер файла изменился во время упаковки.".into());
    }
    let sha256 = format!("{:x}", digest.finalize());
    let dest = blobs.join(&sha256);
    // The private staging directory can already contain a byte-identical
    // dependency shared by several packages.
    if !dest.try_exists()? {
        tmp.as_file().sync_all()?;
        tmp.persist_noclobber(dest)?;
    }
    Ok(Binary { name, size, sha256 })
}

fn sign(keyfile: &Path, input: &Path, output: &Path) -> Result<()> {
    let ids = entries(input, 8)?;
    let input = input.canonicalize()?;
    let parent = output
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    if output.try_exists()?
        || parent.canonicalize()?.starts_with(&input)
        || keyfile.canonicalize()?.starts_with(&input)
    {
        return Err("Укажите новый каталог вывода и храните ключ вне входной папки.".into());
    }
    let key = open_key(keyfile)?;
    let expires = SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs() + 30 * 86400;
    let staging = tempfile::tempdir_in(parent)?;
    let blobs = staging.path().join("blobs");
    fs::create_dir(&blobs)?;
    let mut catalog = Vec::new();
    for id in ids {
        let package = input.join(&id);
        let versions = entries(&package, 1)?;
        let version = &versions[0];
        if version.len() > 48 || !Version::parse(version).is_ok_and(|v| v.build.is_empty()) {
            return Err("Нужна версия SemVer длиной до 48 символов без метаданных сборки.".into());
        }
        let dir = package.join(version);
        let names = entries(&dir, 128)?;
        validate_files(&id, &names)?;
        let mut files = Vec::new();
        let mut remaining = MAX_BYTES;
        for name in names {
            let file = copy_blob(&dir, name, &blobs, remaining)?;
            remaining -= file.size;
            files.push(file);
        }
        let payload = serde_json::to_string(&Payload {
            product: "opvid2-windows-x64",
            compat: 1,
            id: &id,
            version,
            expires,
            files,
        })?;
        let signature = hex(key.sign(payload.as_bytes()).as_ref());
        catalog.push(Signed { payload, signature });
    }
    let manifest = staging.path().join("catalog.json");
    let mut file = File::create_new(&manifest)?;
    file.write_all(&serde_json::to_vec(&catalog)?)?;
    file.sync_all()?;
    drop(file);
    // Reserve a fresh destination, then publish the catalog last.
    fs::create_dir(output)?;
    fs::rename(blobs, output.join("blobs"))?;
    fs::rename(manifest, output.join("catalog.json"))?;
    Ok(())
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Notes {
    version: String,
    minimum: String,
    sequence: u64,
    ru: String,
    en: String,
    reset: bool,
}

// A flat directory of assets for a draft GitHub Release. The caller picks
// exactly one installer and, optionally, the input directory used by sign().
fn release(
    keyfile: &Path,
    notes: &Path,
    installer: &Path,
    output: &Path,
    components: Option<&Path>,
) -> Result<()> {
    let spec: Notes = serde_json::from_reader(open_file(notes)?)?;
    let version = Version::parse(&spec.version)?;
    let min = Version::parse(&spec.minimum)?;
    let expected = format!("OPvid-Studio-{version}-Setup.exe");
    if spec.sequence == 0
        || min > version
        || [min, version]
            .iter()
            .any(|v| !v.pre.is_empty() || !v.build.is_empty() || v.to_string().len() > 48)
        || installer.file_name() != Some(std::ffi::OsStr::new(&expected))
        || [&spec.ru, &spec.en].iter().any(|s| {
            s.trim().is_empty()
                || s.chars().count() > 700
                || s.chars().any(|c| c.is_control() && c != '\n')
        })
    {
        return Err(
            "Проверьте версию, имя установщика, порядковый номер и описание выпуска.".into(),
        );
    }
    let key = open_key(keyfile)?;
    if let Some(public) = option_env!("OPVID2_UPDATE_KEY")
        && public != hex(key.public_key().as_ref())
    {
        return Err("Ключ не соответствует ключу программы.".into());
    }
    let parent = output
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    if output.try_exists()? {
        return Err("Папка выпуска уже существует.".into());
    }
    let tmp = tempfile::tempdir_in(parent)?;
    let assets = tmp.path().join("assets");
    fs::create_dir(&assets)?;
    let mut list = Vec::<Signed>::new();
    let expires = SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs() + 30 * 86400;
    if let Some(input) = components {
        if input.join("app").exists() {
            return Err("Приложение обновляется только установщиком.".into());
        }
        let catalog = tmp.path().join("packages");
        sign(keyfile, input, &catalog)?;
        list = serde_json::from_reader(open_file(&catalog.join("catalog.json"))?)?;
        for entry in fs::read_dir(catalog.join("blobs"))? {
            let entry = entry?;
            fs::rename(entry.path(), assets.join(entry.file_name()))?;
        }
    }
    let setup = copy_blob(
        installer.parent().ok_or(BAD_FILE)?,
        expected,
        &assets,
        512 * 1024 * 1024,
    )?;
    fs::rename(assets.join(&setup.sha256), assets.join(&setup.name))?;
    fs::write(
        assets.join(format!("{}.sha256", setup.name)),
        format!("{}  {}\n", setup.sha256, setup.name),
    )?;
    let payload=serde_json::json!({"product":"opvid2-windows-x64","channel":"stable","sequence":spec.sequence,"version":spec.version,"minimum":spec.minimum,"expires":expires,"reset":spec.reset,"ru":spec.ru,"en":spec.en,"setup":setup,"components":list}).to_string();
    let signed = Signed {
        signature: hex(key.sign(payload.as_bytes()).as_ref()),
        payload,
    };
    let mut f = File::create_new(assets.join("opvid-stable.json"))?;
    f.write_all(&serde_json::to_vec(&signed)?)?;
    f.sync_all()?;
    drop(f);
    fs::rename(&assets, output)?;
    Ok(())
}

fn main() -> Result<()> {
    let args = env::args_os().skip(1).collect::<Vec<_>>();
    match args.as_slice() {
        [cmd,key,notes,installer,output,rest @ ..] if cmd=="release" && rest.len()<=1=>release(Path::new(key),Path::new(notes),Path::new(installer),Path::new(output),rest.first().map(Path::new)),
        [cmd,key] if cmd=="public"=>{println!("{}",hex(open_key(Path::new(key))?.public_key().as_ref()));Ok(())}
        [cmd, key] if cmd == "keygen" => keygen(Path::new(key)),
        [cmd, key, input, output] if cmd == "sign" => {
            sign(Path::new(key), Path::new(input), Path::new(output))
        }
        _ => Err(
            "update_feed keygen <new-keyfile> | sign <keyfile> <input-dir> <new-output-dir> | release <key> <notes.json> <installer> <new-output-dir> [components]".into(),
        ),
    }
}
