//! Only for the `qa` feature, which no release build enables. Checks post input
//! messages to a window on a separate desktop, so the pointer of the user stays
//! free. Windows then reports at once that the real pointer is elsewhere.
use std::sync::atomic::{AtomicIsize, Ordering};
use windows_sys::Win32::{
    Foundation::{HWND, LPARAM, LRESULT, WPARAM},
    UI::WindowsAndMessaging::{CallWindowProcW, GWLP_WNDPROC, SetWindowLongPtrW},
};

const WM_MOUSELEAVE: u32 = 0x02A3;
static ORIGINAL: AtomicIsize = AtomicIsize::new(0);

unsafe extern "system" fn filter(window: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    if message == WM_MOUSELEAVE {
        return 0;
    }
    // SAFETY: ORIGINAL holds the procedure that this filter has replaced.
    unsafe {
        let next = std::mem::transmute::<isize, windows_sys::Win32::UI::WindowsAndMessaging::WNDPROC>(
            ORIGINAL.load(Ordering::Acquire),
        );
        CallWindowProcW(next, window, message, w, l)
    }
}
pub fn keep_pointer(window: u64) {
    // SAFETY: the window belongs to this process and lives until it closes.
    let old = unsafe {
        SetWindowLongPtrW(
            window as usize as HWND,
            GWLP_WNDPROC,
            filter as *const () as isize,
        )
    };
    ORIGINAL.store(old, Ordering::Release);
}
