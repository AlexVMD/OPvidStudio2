//! Outline icons (24×24, one colour) and neutral covers, embedded in the program.
use iced::widget::svg::Handle;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Icon {
    Link,
    Folder,
    File,
    Gear,
    Find,
    Video,
    Mute,
    Audio,
    Cc,
    Image,
    Text,
    Lang,
    Ok,
    Alert,
    Info,
    Close,
    More,
    Broom,
    Trash,
    Copy,
    Down,
    Again,
    Stop,
    Play,
    Key,
    Chip,
    Plug,
    Pulse,
    Box,
    Open,
    Help,
    Back,
    User,
    Panel,
}
impl Icon {
    pub fn handle(self) -> Handle {
        Handle::from_memory(match self {
            Self::Panel => r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#fff" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><rect x="3.5" y="4.5" width="17" height="15" rx="2.5"/><path d="M9.5 4.5v15M6 8.5h1M6 11.5h1"/></svg>"##.as_bytes(),
            Self::Link => r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#fff" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M10 14a4 4 0 0 0 6 .4l3-3a4 4 0 0 0-5.7-5.7l-1.2 1.2M14 10a4 4 0 0 0-6-.4l-3 3a4 4 0 0 0 5.7 5.7l1.2-1.2"/></svg>"##.as_bytes(),
            Self::Folder => r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#fff" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M3 7a2 2 0 0 1 2-2h4l2 2.5h8a2 2 0 0 1 2 2V17a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2z"/></svg>"##.as_bytes(),
            Self::File => r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#fff" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M6 3h8l4 4v14H6zM14 3v5h4"/></svg>"##.as_bytes(),
            Self::Gear => r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#fff" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M4 7h9M17 7h3M4 17h3M11 17h9"/><circle cx="15" cy="7" r="2.2"/><circle cx="9" cy="17" r="2.2"/></svg>"##.as_bytes(),
            Self::Find => r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#fff" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><circle cx="11" cy="11" r="6.5"/><path d="m16 16 4.5 4.5"/></svg>"##.as_bytes(),
            Self::Video => r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#fff" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><rect x="3" y="5" width="18" height="14" rx="2.5"/><path d="m10 9 5 3-5 3z"/></svg>"##.as_bytes(),
            Self::Mute => r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#fff" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><rect x="3" y="5" width="18" height="14" rx="2.5"/><path d="m9 9.5 5 5m0-5-5 5"/></svg>"##.as_bytes(),
            Self::Audio => r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#fff" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M4 10v4M8 7v10M12 4v16M16 8v8M20 10.5v3"/></svg>"##.as_bytes(),
            Self::Cc => r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#fff" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><rect x="3" y="5" width="18" height="14" rx="2.5"/><path d="M7 14h5M15 14h2M7 10.5h2M12 10.5h5"/></svg>"##.as_bytes(),
            Self::Image => r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#fff" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><rect x="3" y="4" width="18" height="16" rx="2.5"/><circle cx="8.5" cy="9.5" r="1.6"/><path d="m4 18 5.5-5 4 3.5 3-2.5 4 3.5"/></svg>"##.as_bytes(),
            Self::Text => r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#fff" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M5 6h14M5 10.5h14M5 15h9M5 19h6"/></svg>"##.as_bytes(),
            Self::Lang => r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#fff" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><circle cx="12" cy="12" r="8.5"/><path d="M3.5 12h17M12 3.5c5 5 5 12 0 17M12 3.5c-5 5-5 12 0 17"/></svg>"##.as_bytes(),
            Self::Ok => r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#fff" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="m5 12.5 4.5 4.5L19 7.5"/></svg>"##.as_bytes(),
            Self::Alert => r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#fff" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M12 4 2.800 20h18.400zM12 10v4.5M12 17.300v.1"/></svg>"##.as_bytes(),
            Self::Info => r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#fff" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><circle cx="12" cy="12" r="8.5"/><path d="M12 11v5M12 7.800v.1"/></svg>"##.as_bytes(),
            Self::Close => r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#fff" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="m6 6 12 12M18 6 6 18"/></svg>"##.as_bytes(),
            Self::More => r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#fff" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M5 12h.01M12 12h.01M19 12h.01" stroke-width="3.2"/></svg>"##.as_bytes(),
            Self::Broom => r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#fff" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M21 3l-7 7M9 11l2-2a2 2 0 0 1 2.8 0l1.2 1.2a2 2 0 0 1 0 2.8l-2 2M9 11l4 4c-.5 2.5-1.5 4.5-3 6H2c4-3 2-7 7-10ZM7 21l2-4"/></svg>"##.as_bytes(),
            Self::Trash => r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#fff" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M4 7h16M9 7V4h6v3M6.5 7l1 13h9l1-13M10 11v5M14 11v5"/></svg>"##.as_bytes(),
            Self::Copy => r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#fff" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><rect x="8" y="8" width="12" height="12" rx="2"/><path d="M16 8V4H4v12h4"/></svg>"##.as_bytes(),
            Self::Down => r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#fff" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M12 4v11m-4.5-4.5L12 15l4.5-4.5M4 20h16"/></svg>"##.as_bytes(),
            Self::Again => r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#fff" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M19.5 12a7.5 7.5 0 1 1-2.300-5.400M20 3.5v4h-4"/></svg>"##.as_bytes(),
            Self::Stop => r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#fff" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><rect x="6" y="6" width="12" height="12" rx="1.5"/></svg>"##.as_bytes(),
            Self::Play => r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#fff" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M7 5v14l12-7z"/></svg>"##.as_bytes(),
            Self::Key => r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#fff" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><circle cx="8" cy="15" r="4"/><path d="m11 12 8-8M16 7l3 3"/></svg>"##.as_bytes(),
            Self::Chip => r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#fff" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><rect x="6" y="6" width="12" height="12" rx="2"/><path d="M9 2.5V6M15 2.5V6M9 18v3.5M15 18v3.5M2.5 9H6M2.5 15H6M18 9h3.5M18 15h3.5"/></svg>"##.as_bytes(),
            Self::Plug => r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#fff" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M9 3v5M15 3v5M6 8h12v3a6 6 0 0 1-12 0zM12 17v4"/></svg>"##.as_bytes(),
            Self::Pulse => r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#fff" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M3 12h4l2.5-6 4.5 12 2.5-6H21"/></svg>"##.as_bytes(),
            Self::Box => r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#fff" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M3.5 5h17v4h-17zM5 9v11h14V9M10 13h4"/></svg>"##.as_bytes(),
            Self::Open => r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#fff" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M14 4h6v6M20 4l-9 9M18 14v6H4V6h6"/></svg>"##.as_bytes(),
            Self::Help => r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#fff" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><circle cx="12" cy="12" r="8.5"/><path d="M9.5 9.5a2.5 2.5 0 1 1 3.5 2.300c-.7.300-1 .8-1 1.700M12 16.800v.1"/></svg>"##.as_bytes(),
            Self::Back => r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#fff" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M20 12H5m6-6-6 6 6 6"/></svg>"##.as_bytes(),
            Self::User => r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#fff" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><circle cx="12" cy="8" r="4"/><path d="M4.5 20.5c1-4 4-6 7.5-6s6.5 2 7.5 6"/></svg>"##.as_bytes(),
        })
    }
}

/// Shown when the source has no picture of its own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cover {
    Voice,
    Doc,
    Video,
}
impl Cover {
    pub fn handle(self) -> Handle {
        Handle::from_memory(match self {
            Self::Voice => r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 160 90"><defs><clipPath id="r"><rect width="160" height="90" rx="11"/></clipPath></defs><g clip-path="url(#r)"><rect width="160" height="90" fill="#1f4a46"/><g fill="#a9dccb"><rect x="14" y="38" width="5" height="14"/><rect x="25" y="30" width="5" height="30"/><rect x="36" y="20" width="5" height="50"/><rect x="47" y="34" width="5" height="22"/><rect x="58" y="14" width="5" height="62"/><rect x="69" y="26" width="5" height="38"/><rect x="80" y="36" width="5" height="18"/><rect x="91" y="22" width="5" height="46"/><rect x="102" y="10" width="5" height="70"/><rect x="113" y="30" width="5" height="30"/><rect x="124" y="24" width="5" height="42"/><rect x="135" y="38" width="5" height="14"/></g></g></svg>"##.as_bytes(),
            Self::Doc => r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 160 90"><defs><clipPath id="r"><rect width="160" height="90" rx="11"/></clipPath></defs><g clip-path="url(#r)"><rect width="160" height="90" fill="#4a4f63"/><rect x="50" y="10" width="60" height="74" rx="3" fill="#f0eee8"/><path d="M59 24h42M59 34h42M59 44h30M59 54h42M59 64h36" stroke="#8b8fa1" stroke-width="4"/></g></svg>"##.as_bytes(),
            Self::Video => r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 160 90"><defs><clipPath id="r"><rect width="160" height="90" rx="11"/></clipPath></defs><g clip-path="url(#r)"><rect width="160" height="90" fill="#4a423d"/><path d="M68 28v34l28-17z" fill="#8a8079"/></g></svg>"##.as_bytes(),
        })
    }
}
