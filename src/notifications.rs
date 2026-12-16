#[cfg(windows)]
mod platform {
    use windows::core::BOOL;
    use windows::Win32::{Foundation::{HWND, LPARAM}, UI::WindowsAndMessaging::*};
    #[link(name="user32")]
    unsafe extern "system" { fn MessageBeep(kind: u32) -> i32; }
    unsafe extern "system" fn find_window(hwnd: HWND, data: LPARAM) -> BOOL {
        let mut pid=0;
        unsafe { GetWindowThreadProcessId(hwnd,Some(&mut pid)); }
        if pid!=std::process::id() || !unsafe{IsWindowVisible(hwnd)}.as_bool() {return BOOL(1);}
        let mut title=[0u16;128];
        let n=unsafe{GetWindowTextW(hwnd,&mut title)};
        if n>0 && String::from_utf16_lossy(&title[..n as usize]).starts_with("Agent Chat") {
            unsafe { *(data.0 as *mut HWND)=hwnd; }
            return BOOL(0);
        }
        BOOL(1)
    }
    fn main_window()->Option<HWND>{
        let mut hwnd=HWND::default();
        let _=unsafe{EnumWindows(Some(find_window),LPARAM(&mut hwnd as *mut HWND as isize))};
        (!hwnd.0.is_null()).then_some(hwnd)
    }
    pub fn sound() {unsafe{MessageBeep(0x00000040);}}
    pub fn attention(active:bool){
        if let Some(hwnd)=main_window(){
            let flags=if active {FLASHW_TRAY|FLASHW_TIMERNOFG}else{FLASHW_STOP};
            let info=FLASHWINFO{cbSize:std::mem::size_of::<FLASHWINFO>() as u32,hwnd,dwFlags:flags,uCount:3,dwTimeout:0};
            unsafe{FlashWindowEx(&info);}
        }
    }
}
#[cfg(not(windows))]
mod platform {pub fn sound(){} pub fn attention(_:bool){}}
pub use platform::{attention,sound};
