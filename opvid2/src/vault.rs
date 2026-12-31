//! Profile-local secrets. Vault files contain only DPAPI ciphertext.
use crate::provider::Service;
use sha2::{Digest, Sha256};
use std::{
    fmt,
    fs::{self, File},
    io::{ErrorKind, Read, Write},
    path::Path,
};
use tempfile::NamedTempFile;
use zeroize::Zeroizing;

type Result<T> = std::result::Result<T, &'static str>;

fn filename(service: Service) -> &'static str {
    match service {
        Service::OpenAi => "openai.key.dpapi",
        Service::OpenRouter => "openrouter.key.dpapi",
        Service::Polza => "polza.key.dpapi",
        Service::DeepSeek => "deepseek.key.dpapi",
        Service::Qwen => "qwen.session.dpapi",
    }
}

const MAX_BLOB: u64 = 64 * 1024;
const INVALID: &str = "Введите ключ API из 20–512 печатных символов ASCII без пробелов.";
const UNREADABLE: &str =
    "Не удалось прочитать ключ API. Введите его заново в своём профиле Windows.";
const CHANGED: &str = "Ключ API изменён или удалён. Проверьте настройки перевода.";
const WRITE_ERROR: &str = "Не удалось сохранить ключ API. Проверьте доступ к папке профиля.";

#[derive(Clone, Default)]
pub struct Secret(Zeroizing<String>);

impl From<String> for Secret {
    fn from(text: String) -> Self {
        Self::new(text)
    }
}
impl From<&str> for Secret {
    fn from(text: &str) -> Self {
        Self::new(text.to_owned())
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Secret([скрыто])")
    }
}

impl Secret {
    pub fn new(input: String) -> Self {
        Self(Zeroizing::new(input))
    }

    pub fn expose(&self) -> &str {
        self.0.as_str()
    }

    pub fn checked(&self) -> Result<Self> {
        validated(self.expose().trim()).map(|text| Self::new(text.to_owned()))
    }
}

fn validated(text: &str) -> Result<&str> {
    if (20..=512).contains(&text.len()) && text.bytes().all(|b| b.is_ascii_graphic()) {
        Ok(text)
    } else {
        Err(INVALID)
    }
}

fn validate_file(service: Service, text: &str) -> Result<&str> {
    if service == Service::Qwen {
        crate::qwen::identity(text)?;
        Ok(text)
    } else {
        validated(text)
    }
}

pub fn save(root: &Path, service: Service, key: &Secret) -> Result<()> {
    let text = validate_file(service, key.expose().trim())?;
    let encrypted = dpapi::protect(service, text.as_bytes())?;
    write_blob(root, filename(service), &encrypted)
}

fn write_blob(root: &Path, name: &str, encrypted: &[u8]) -> Result<()> {
    fs::create_dir_all(root).map_err(|_| WRITE_ERROR)?;
    let mut tmp = NamedTempFile::new_in(root).map_err(|_| WRITE_ERROR)?;
    tmp.write_all(encrypted).map_err(|_| WRITE_ERROR)?;
    tmp.as_file().sync_all().map_err(|_| WRITE_ERROR)?;
    tmp.persist(root.join(name)).map_err(|_| WRITE_ERROR)?;
    Ok(())
}

fn read_encrypted(root: &Path, service: Service) -> Result<Option<Vec<u8>>> {
    read_blob(root, filename(service))
}

fn read_blob(root: &Path, name: &str) -> Result<Option<Vec<u8>>> {
    let file = match File::open(root.join(name)) {
        Ok(file) => file,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
        Err(_) => return Err(UNREADABLE),
    };
    let mut encrypted = Vec::new();
    file.take(MAX_BLOB + 1)
        .read_to_end(&mut encrypted)
        .map_err(|_| UNREADABLE)?;
    if encrypted.is_empty() || encrypted.len() as u64 > MAX_BLOB {
        return Err(UNREADABLE);
    }
    Ok(Some(encrypted))
}

// MCP may apply this locally only with an explicit grant. Never return the text.
pub(crate) mod instruction {
    use super::*;

    pub const LIMIT: usize = 3000;
    const NAME: &str = "translation.instruction.dpapi";
    const READ: &str = "Windows не удалось прочитать инструкцию. Введите её заново или удалите.";
    #[cfg(any(test, feature = "desktop"))]
    const WRITE: &str = "Не удалось сохранить инструкцию. Проверьте доступ к профилю Windows.";
    pub type Revision = [u8; 32];

    fn validate(text: &str) -> Result<()> {
        if text.chars().count() > LIMIT {
            return Err("В инструкции допускается до 3 000 символов. Сократите текст.");
        }
        if text.contains('\0') {
            return Err("Удалите нулевой символ из инструкции.");
        }
        Ok(())
    }

    pub fn load(root: &Path) -> Result<Option<(Secret, Revision)>> {
        let Some(bytes) = read_blob(root, NAME).map_err(|_| READ)? else {
            return Ok(None);
        };
        let text = dpapi::open_instruction(&bytes).map_err(|_| READ)?;
        validate(text.expose()).map_err(|_| READ)?;
        if text.expose().trim().is_empty() {
            return Err(READ);
        }
        Ok(Some((text, Sha256::digest(bytes).into())))
    }

    #[cfg(any(test, feature = "desktop"))]
    pub fn save(root: &Path, text: &str) -> Result<Option<Revision>> {
        if text.trim().is_empty() {
            return match fs::remove_file(root.join(NAME)) {
                Ok(()) => Ok(None),
                Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
                Err(_) => Err("Не удалось удалить инструкцию. Проверьте доступ к профилю."),
            };
        }
        validate(text)?;
        let bytes = dpapi::seal_instruction(text.as_bytes()).map_err(|_| WRITE)?;
        write_blob(root, NAME, &bytes).map_err(|_| WRITE)?;
        Ok(Some(Sha256::digest(bytes).into()))
    }

    #[cfg(windows)]
    #[test]
    fn instruction_is_encrypted_bounded_and_separated_from_provider_keys() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let file = root.join(NAME);
        let sample = "synthetic-instruction-not-a-key";
        assert!(load(root).unwrap().is_none());
        let first = save(root, sample).unwrap().unwrap();
        let ciphertext = fs::read(&file).unwrap();
        assert!(!String::from_utf8_lossy(&ciphertext).contains(sample));
        assert!(dpapi::unprotect(Service::OpenAi, &ciphertext).is_err());
        assert!(save(root, &"ю".repeat(LIMIT + 1)).is_err());
        assert_eq!(load(root).unwrap().unwrap().1, first);
        let full = format!("{}\n{}", "я".repeat(1499), "🍊".repeat(1500));
        let other = full.as_str();
        assert_eq!(other.chars().count(), 3000);
        let second = save(root, other).unwrap().unwrap();
        assert_ne!(first, second);
        let (value, revision) = load(root).unwrap().unwrap();
        assert_eq!(revision, second);
        assert_eq!(value.expose(), other);
        assert!(save(root, &format!("{other}!")).is_err());
        assert_eq!(load(root).unwrap().unwrap().0.expose(), other);
        assert!(!format!("{value:?}").contains(other));
        fs::write(
            &file,
            dpapi::protect(Service::OpenAi, sample.as_bytes()).unwrap(),
        )
        .unwrap();
        assert!(load(root).is_err());
        fs::write(&file, b"invalid").unwrap();
        assert!(load(root).is_err());
        save(root, "").unwrap();
        assert!(load(root).unwrap().is_none());
    }
}

/// Source addresses may contain private parameters. Only this Windows user can read them.
#[cfg(feature = "desktop")]
pub(crate) mod link {
    use super::*;
    pub fn seal(url: &str) -> Option<Vec<u8>> {
        dpapi::seal_link(url.as_bytes()).ok()
    }
    pub fn open(bytes: &[u8]) -> Option<Secret> {
        if bytes.is_empty() || bytes.len() as u64 > MAX_BLOB {
            return None;
        }
        dpapi::open_link(bytes).ok()
    }
    #[cfg(windows)]
    #[test]
    fn links_are_encrypted_and_separated_from_keys() {
        let url = "https://example.org/clip?signature=private";
        let bytes = seal(url).unwrap();
        assert!(!String::from_utf8_lossy(&bytes).contains("private"));
        assert_eq!(open(&bytes).unwrap().expose(), url);
        assert!(dpapi::open_instruction(&bytes).is_err());
        assert!(open(b"").is_none());
    }
}

fn fingerprint(encrypted: &[u8]) -> String {
    format!("{:x}", Sha256::digest(encrypted))
}

pub fn revision(root: &Path, service: Service) -> Result<Option<String>> {
    let Some(bytes) = read_encrypted(root, service)? else {
        return Ok(None);
    };
    if service == Service::Qwen {
        return crate::qwen::identity(dpapi::unprotect(service, &bytes)?.expose()).map(Some);
    }
    Ok(Some(fingerprint(&bytes)))
}

pub fn load_bound(root: &Path, service: Service, revision: &str) -> Result<Secret> {
    let encrypted = read_encrypted(root, service)?.ok_or(CHANGED)?;
    if service == Service::Qwen {
        let session = dpapi::unprotect(service, &encrypted)?;
        return (crate::qwen::identity(session.expose())? == revision)
            .then_some(session)
            .ok_or(CHANGED);
    }
    if fingerprint(&encrypted) != revision {
        return Err(CHANGED);
    }
    // Use the very same bytes, even if the file was replaced after the read.
    dpapi::unprotect(service, &encrypted)
}

#[cfg(test)]
fn load(root: &Path, service: Service) -> Result<Option<Secret>> {
    read_encrypted(root, service)?
        .as_deref()
        .map(|bytes| dpapi::unprotect(service, bytes))
        .transpose()
}

#[cfg(any(test, feature = "desktop"))]
pub fn remove(root: &Path, service: Service) -> Result<()> {
    match fs::remove_file(root.join(filename(service))) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(()),
        Err(_) => Err("Не удалось удалить ключ API. Проверьте доступ к папке профиля."),
    }
}

#[cfg(windows)]
mod dpapi {
    use super::{Result, Secret, Service, UNREADABLE, validate_file};
    use std::{ptr, slice};
    use windows_sys::Win32::{
        Foundation::LocalFree,
        Security::Cryptography::{
            CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData, CryptUnprotectData,
        },
    };
    use zeroize::Zeroize;

    const PROTECT_ERROR: &str =
        "Windows не удалось защитить ключ API. Проверьте профиль пользователя.";

    // Construct only from a successful DPAPI call. The allocation belongs to LocalFree.
    struct Output(CRYPT_INTEGER_BLOB);

    impl Output {
        fn bytes(&mut self) -> &mut [u8] {
            // SAFETY: the OS returned this non-null buffer and its length. Only this
            // owner has access to the allocation until it is wiped and released.
            unsafe { slice::from_raw_parts_mut(self.0.pbData, self.0.cbData as usize) }
        }
    }

    impl Drop for Output {
        fn drop(&mut self) {
            self.bytes().zeroize();
            // SAFETY: DPAPI allocates this buffer once, and Output is not Clone.
            unsafe { LocalFree(self.0.pbData.cast()) };
        }
    }

    fn input(bytes: &[u8]) -> CRYPT_INTEGER_BLOB {
        // Callers bound the length before entering DPAPI. The Win32 input
        // struct uses a mutable pointer type but both APIs only read the buffer.
        CRYPT_INTEGER_BLOB {
            cbData: bytes.len() as u32,
            pbData: bytes.as_ptr().cast_mut(),
        }
    }

    // Stable domains, independent of localized labels and model names. OpenAI
    // keeps its original format (no entropy) for existing OPvid 2 profiles.
    fn entropy(service: Service) -> Option<CRYPT_INTEGER_BLOB> {
        let domain: &'static [u8] = match service {
            Service::OpenAi => return None,
            Service::OpenRouter => b"opvid2/vault/v1/openrouter",
            Service::Polza => b"opvid2/vault/v1/polza",
            Service::DeepSeek => b"opvid2/vault/v1/deepseek",
            Service::Qwen => b"opvid2/vault/v1/qwen",
        };
        Some(input(domain))
    }

    #[test]
    fn existing_openai_profiles_use_no_entropy() {
        assert!(entropy(Service::OpenAi).is_none());
    }

    pub(super) fn protect(service: Service, bytes: &[u8]) -> Result<Vec<u8>> {
        seal(bytes, entropy(service))
    }

    const INSTRUCTION: &[u8] = b"opvid2/vault/v1/translation-instruction";
    #[cfg(any(test, feature = "desktop"))]
    pub(super) fn seal_instruction(bytes: &[u8]) -> Result<Vec<u8>> {
        seal(bytes, Some(input(INSTRUCTION)))
    }
    pub(super) fn open_instruction(bytes: &[u8]) -> Result<Secret> {
        open(bytes, Some(input(INSTRUCTION)))
    }

    #[cfg(feature = "desktop")]
    const LINK: &[u8] = b"opvid2/vault/v1/material-link";
    #[cfg(feature = "desktop")]
    pub(super) fn seal_link(bytes: &[u8]) -> Result<Vec<u8>> {
        seal(bytes, Some(input(LINK)))
    }
    #[cfg(feature = "desktop")]
    pub(super) fn open_link(bytes: &[u8]) -> Result<Secret> {
        open(bytes, Some(input(LINK)))
    }

    fn seal(bytes: &[u8], domain: Option<CRYPT_INTEGER_BLOB>) -> Result<Vec<u8>> {
        let mut out = CRYPT_INTEGER_BLOB::default();
        // SAFETY: bytes and domain stay live for the entire synchronous call.
        // No UI and no CRYPTPROTECT_LOCAL_MACHINE flag.
        let ok = unsafe {
            CryptProtectData(
                &input(bytes),
                ptr::null(),
                domain.as_ref().map_or(ptr::null(), ptr::from_ref),
                ptr::null(),
                ptr::null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut out,
            )
        };
        if ok == 0 || out.pbData.is_null() {
            return Err(PROTECT_ERROR);
        }
        Ok(Output(out).bytes().to_vec())
    }

    pub(super) fn unprotect(service: Service, bytes: &[u8]) -> Result<Secret> {
        let key = open(bytes, entropy(service))?;
        validate_file(service, key.expose()).map_err(|_| UNREADABLE)?;
        Ok(key)
    }

    fn open(bytes: &[u8], domain: Option<CRYPT_INTEGER_BLOB>) -> Result<Secret> {
        let mut out = CRYPT_INTEGER_BLOB::default();
        // SAFETY: as above. Passing null for the description requests no second allocation.
        let ok = unsafe {
            CryptUnprotectData(
                &input(bytes),
                ptr::null_mut(),
                domain.as_ref().map_or(ptr::null(), ptr::from_ref),
                ptr::null(),
                ptr::null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut out,
            )
        };
        if ok == 0 || out.pbData.is_null() {
            return Err(UNREADABLE);
        }
        let mut plain = Output(out);
        let text = std::str::from_utf8(plain.bytes()).map_err(|_| UNREADABLE)?;
        Ok(Secret::new(text.to_owned()))
    }
}

#[cfg(not(windows))]
mod dpapi {
    use super::{Result, Secret, Service};

    const UNSUPPORTED: &str = "Для хранения ключа API требуется Windows DPAPI.";

    pub(super) fn protect(_: Service, _: &[u8]) -> Result<Vec<u8>> {
        Err(UNSUPPORTED)
    }

    pub(super) fn unprotect(_: Service, _: &[u8]) -> Result<Secret> {
        Err(UNSUPPORTED)
    }
    #[cfg(any(test, feature = "desktop"))]
    pub(super) fn seal_instruction(_: &[u8]) -> Result<Vec<u8>> {
        Err(UNSUPPORTED)
    }
    #[cfg(feature = "desktop")]
    pub(super) fn seal_link(_: &[u8]) -> Result<Vec<u8>> {
        Err(super::UNREADABLE)
    }
    #[cfg(feature = "desktop")]
    pub(super) fn open_link(_: &[u8]) -> Result<Secret> {
        Err(super::UNREADABLE)
    }
    pub(super) fn open_instruction(_: &[u8]) -> Result<Secret> {
        Err(UNSUPPORTED)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = "synthetic:example-01";

    #[test]
    fn input_keeps_spaces_and_debug_always_redacts() {
        let raw = format!(" \r\n{SAMPLE}\t ");
        let key = Secret::new(raw.clone());
        assert_eq!(key.expose(), raw);
        assert_eq!(key.checked().unwrap().expose(), SAMPLE);
        assert_eq!(key.clone().expose(), raw);
        assert_eq!(format!("{key:?}"), "Secret([скрыто])");
        assert_eq!(format!("{key:#?}"), format!("{:?}", Secret::default()));
    }

    #[test]
    fn validate_visible_ascii_without_assuming_a_prefix() {
        for length in [20, 512] {
            assert!(Secret::new("~".repeat(length)).checked().is_ok());
        }
        for invalid in [
            String::new(),
            "a".repeat(19),
            "a".repeat(513),
            format!("x {SAMPLE}"),
            format!("x\n{SAMPLE}"),
            format!("{SAMPLE}\0"),
            format!("{SAMPLE}\x7f"),
            format!("{SAMPLE}я"),
        ] {
            assert_eq!(Secret::new(invalid).checked().unwrap_err(), INVALID);
        }
    }

    #[test]
    fn missing_corrupt_or_plaintext_files_are_distinct() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join(filename(Service::OpenAi));
        assert!(load(root.path(), Service::OpenAi).unwrap().is_none());
        for bytes in [
            vec![],
            SAMPLE.as_bytes().to_vec(),
            vec![1; MAX_BLOB as usize + 1],
        ] {
            fs::write(&path, &bytes).unwrap();
            assert!(load(root.path(), Service::OpenAi).is_err());
            assert_eq!(fs::read(&path).unwrap(), bytes);
        }
        remove(root.path(), Service::OpenAi).unwrap();
        remove(root.path(), Service::OpenAi).unwrap();
        assert!(load(root.path(), Service::OpenAi).unwrap().is_none());
    }

    #[test]
    fn revision_binds_the_exact_file_bytes_before_decrypting() {
        let root = tempfile::tempdir().unwrap();
        let expected = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
        assert_eq!(revision(root.path(), Service::OpenAi).unwrap(), None);
        assert_eq!(
            load_bound(root.path(), Service::OpenAi, expected).unwrap_err(),
            CHANGED
        );
        fs::write(root.path().join(filename(Service::OpenAi)), b"abc").unwrap();
        assert_eq!(
            revision(root.path(), Service::OpenAi).unwrap().as_deref(),
            Some(expected)
        );
        assert_eq!(
            load_bound(root.path(), Service::OpenAi, "different").unwrap_err(),
            CHANGED
        );
        assert!(load_bound(root.path(), Service::OpenAi, expected).is_err());
    }

    #[cfg(windows)]
    #[test]
    fn dpapi_replaces_only_after_success_and_never_stores_plaintext() {
        use std::os::windows::fs::OpenOptionsExt;

        let dir = tempfile::tempdir().unwrap();
        let root = &dir.path().join("профиль");
        let path = root.join(filename(Service::OpenAi));
        save(root, Service::OpenAi, &Secret::new(format!(" {SAMPLE}\n"))).unwrap();
        let first = fs::read(&path).unwrap();
        let first_revision = revision(root, Service::OpenAi).unwrap().unwrap();
        assert_eq!(
            load_bound(root, Service::OpenAi, &first_revision)
                .unwrap()
                .expose(),
            SAMPLE
        );
        assert!(!first.windows(SAMPLE.len()).any(|w| w == SAMPLE.as_bytes()));
        assert_eq!(
            load(root, Service::OpenAi).unwrap().unwrap().expose(),
            SAMPLE
        );
        assert_eq!(
            save(root, Service::OpenAi, &Secret::default()),
            Err(INVALID)
        );
        assert_eq!(fs::read(&path).unwrap(), first);
        let other = Secret::new("different-synthetic-example".into());
        // Deny FILE_SHARE_DELETE so the final replacement fails after encryption.
        let locked = File::options()
            .read(true)
            .share_mode(1)
            .open(&path)
            .unwrap();
        assert_eq!(save(root, Service::OpenAi, &other), Err(WRITE_ERROR));
        drop(locked);
        assert_eq!(fs::read(&path).unwrap(), first);
        assert_eq!(root.read_dir().unwrap().count(), 1);
        save(root, Service::OpenAi, &other).unwrap();
        let second = fs::read(&path).unwrap();
        assert_ne!(first, second);
        assert_eq!(
            load_bound(root, Service::OpenAi, &first_revision).unwrap_err(),
            CHANGED
        );
        let second_revision = revision(root, Service::OpenAi).unwrap().unwrap();
        assert_eq!(
            load_bound(root, Service::OpenAi, &second_revision)
                .unwrap()
                .expose(),
            other.expose()
        );
        assert_eq!(
            load(root, Service::OpenAi).unwrap().unwrap().expose(),
            other.expose()
        );
        assert_eq!(root.read_dir().unwrap().count(), 1);
        fs::write(&path, &second[..second.len() / 2]).unwrap();
        assert_eq!(
            load_bound(root, Service::OpenAi, &second_revision).unwrap_err(),
            CHANGED
        );
        assert_eq!(load(root, Service::OpenAi).unwrap_err(), UNREADABLE);
        remove(root, Service::OpenAi).unwrap();
        assert_eq!(root.read_dir().unwrap().count(), 0);
    }

    #[cfg(windows)]
    const SERVICES: [Service; 4] = [
        Service::OpenAi,
        Service::OpenRouter,
        Service::Polza,
        Service::DeepSeek,
    ];

    #[cfg(windows)]
    #[test]
    fn key_files_and_revisions_are_independent() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        assert_eq!(filename(Service::OpenAi), "openai.key.dpapi");
        let entries = SERVICES.map(|service| {
            let key = Secret::new(format!("{SAMPLE}-{service:?}"));
            save(root, service, &key).unwrap();
            (service, key, revision(root, service).unwrap().unwrap())
        });
        assert_eq!(root.read_dir().unwrap().count(), SERVICES.len());
        for (service, key, id) in &entries {
            assert_eq!(
                load_bound(root, *service, id).unwrap().expose(),
                key.expose()
            );
        }
        save(root, Service::Polza, &Secret::new(SAMPLE.into())).unwrap();
        remove(root, Service::DeepSeek).unwrap();
        for (service, key, id) in &entries {
            match service {
                Service::Polza => {
                    assert_eq!(load_bound(root, *service, id).unwrap_err(), CHANGED);
                    assert_eq!(load(root, *service).unwrap().unwrap().expose(), SAMPLE);
                }
                Service::DeepSeek => assert!(revision(root, *service).unwrap().is_none()),
                _ => assert_eq!(
                    load_bound(root, *service, id).unwrap().expose(),
                    key.expose()
                ),
            }
        }
    }

    #[cfg(windows)]
    #[test]
    fn copied_ciphertext_fails_even_with_the_copied_revision() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        for source in SERVICES {
            save(root, source, &Secret::new(SAMPLE.into())).unwrap();
            let id = revision(root, source).unwrap().unwrap();
            for target in SERVICES {
                if source == target {
                    continue;
                }
                fs::copy(root.join(filename(source)), root.join(filename(target))).unwrap();
                assert_eq!(
                    revision(root, target).unwrap().as_deref(),
                    Some(id.as_str())
                );
                assert_eq!(
                    load_bound(root, target, &id).unwrap_err(),
                    UNREADABLE,
                    "{source:?} -> {target:?}"
                );
            }
            assert_eq!(load_bound(root, source, &id).unwrap().expose(), SAMPLE);
        }
    }
}
