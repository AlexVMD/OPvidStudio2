//! Only a canonical YouTube page may be opened. Login stays in the browser.
use super::*;

fn target(link: Option<&Link>) -> Result<&str> {
    match link {
        None => Ok("https://www.youtube.com/"),
        Some(link)
            if link.youtube
                && link
                    .url
                    .as_str()
                    .starts_with("https://www.youtube.com/watch?v=") =>
        {
            Ok(link.url.as_str())
        }
        _ => Err(BAD_URL),
    }
}

#[cfg(windows)]
fn executable(browser: &str) -> Option<PathBuf> {
    let path = match browser {
        "Chrome" => r"Google\Chrome\Application\chrome.exe",
        "Edge" => r"Microsoft\Edge\Application\msedge.exe",
        "Brave" => r"BraveSoftware\Brave-Browser\Application\brave.exe",
        "Firefox" => r"Mozilla Firefox\firefox.exe",
        _ => return None,
    };
    ["ProgramFiles", "ProgramFiles(x86)", "LOCALAPPDATA"]
        .into_iter()
        .filter_map(std::env::var_os)
        .map(PathBuf::from)
        .filter(|dir| dir.is_absolute())
        .map(|dir| dir.join(path))
        .find(|program| program.is_file())
}

pub(super) fn open(link: Option<&Link>, browser: Option<&str>) -> Result<()> {
    let url = target(link)?;
    const ERROR: &str = "Не удалось открыть YouTube. Проверьте, установлен ли выбранный браузер.";
    #[cfg(windows)]
    {
        use std::ptr;
        use windows_sys::Win32::UI::Shell::ShellExecuteW;
        if let Some(name) = browser {
            let exe = executable(name).ok_or(ERROR)?;
            return std::process::Command::new(exe)
                .arg(url)
                .spawn()
                .map(|_| ())
                .map_err(|_| ERROR);
        }
        let wide: Vec<_> = url.encode_utf16().chain([0]).collect();
        // SAFETY: NUL-terminated HTTPS URL, no shell arguments. Buffer lives until return.
        let handle = unsafe {
            ShellExecuteW(
                ptr::null_mut(),
                windows_sys::w!("open"),
                wide.as_ptr(),
                ptr::null(),
                ptr::null(),
                1,
            )
        };
        if handle as isize > 32 {
            Ok(())
        } else {
            Err(ERROR)
        }
    }
    #[cfg(not(windows))]
    {
        let _ = (browser, url);
        Err(ERROR)
    }
}

#[test]
fn browser_target_cannot_forward_untrusted_hosts_or_private_parameters() {
    assert_eq!(target(None), Ok("https://www.youtube.com/"));
    let video = Link::parse("https://youtu.be/jNQXAC9IVRw?si=private&t=1").unwrap();
    assert_eq!(
        target(Some(&video)),
        Ok("https://www.youtube.com/watch?v=jNQXAC9IVRw")
    );
    let other = Link::parse("https://youtube.com.example.org/watch?v=jNQXAC9IVRw").unwrap();
    assert!(target(Some(&other)).is_err());
}
