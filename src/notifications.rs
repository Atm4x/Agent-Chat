// The user-supplied PCM WAV is immutable for the entire process so asynchronous
// WinMM playback can safely retain its address without a temporary file.
#[cfg(any(windows,test))]
static NOTIFICATION_WAV: &[u8] = include_bytes!("../assets/notification.wav");

fn sound_if_final_with(final_count:i64,enabled:bool,play:impl FnOnce()) {
    if enabled && final_count>0 {play();}
}
pub fn sound_if_final(final_count:i64,enabled:bool){sound_if_final_with(final_count,enabled,platform::sound)}

#[cfg(windows)]
mod platform {
    use windows::core::BOOL;
    use windows::Win32::{Foundation::{HWND, LPARAM}, UI::WindowsAndMessaging::*};
    #[link(name="winmm")]
    unsafe extern "system" { fn PlaySoundW(sound:*const u16,module:*mut core::ffi::c_void,flags:u32)->i32; }
    const SND_ASYNC:u32=0x0001;
    const SND_NODEFAULT:u32=0x0002;
    const SND_MEMORY:u32=0x0004;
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
    pub fn sound() {
        unsafe{PlaySoundW(super::NOTIFICATION_WAV.as_ptr().cast(),std::ptr::null_mut(),SND_MEMORY|SND_ASYNC|SND_NODEFAULT);}
    }
    pub fn badge(count:i64){crate::taskbar_badge::update(count,main_window)}
    pub fn progress(progress:crate::taskbar_badge::Progress){crate::taskbar_badge::update_progress(progress,main_window)}

}
#[cfg(not(windows))]
mod platform {pub fn sound(){} pub fn badge(_:i64){} pub fn progress(_:crate::taskbar_badge::Progress){}}
pub use platform::{badge,progress};

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn embedded_notification_is_exact_pcm_and_final_mute_gate_is_checked_without_playback(){
        let digest=crate::approval::hash(NOTIFICATION_WAV).iter().map(|b|format!("{b:02x}")).collect::<String>();
        assert_eq!(digest,"b4bbf54be056b3126779c979c771d197f70efac7b5671ced63768f281dceaec2");
        let bytes=NOTIFICATION_WAV;
        assert_eq!(&bytes[..4],b"RIFF");assert_eq!(&bytes[8..12],b"WAVE");
        let mut i=12;let mut pcm=None;let mut sample_bytes=None;
        while i+8<=bytes.len(){let n=u32::from_le_bytes(bytes[i+4..i+8].try_into().unwrap()) as usize;
            let end=i+8+n;assert!(end<=bytes.len());let chunk=&bytes[i+8..end];
            match &bytes[i..i+4]{b"fmt "=>{assert!(n>=16);pcm=Some((u16::from_le_bytes(chunk[..2].try_into().unwrap()),u16::from_le_bytes(chunk[2..4].try_into().unwrap()),u32::from_le_bytes(chunk[4..8].try_into().unwrap()),u16::from_le_bytes(chunk[14..16].try_into().unwrap())));},b"data"=>sample_bytes=Some(chunk),_=>{}}
            i=end+(n&1);
        }
        assert_eq!(pcm,Some((1,2,48000,16)));
        let pcm=sample_bytes.expect("PCM data");
        assert_eq!(pcm.len(),172800); // 900 ms: stereo PCM16 at 48 kHz
        let (preroll,original)=pcm.split_at(38400); // exactly 200 ms
        let original_digest=crate::approval::hash(original).iter().map(|b|format!("{b:02x}")).collect::<String>();
        assert_eq!(original_digest,"3c6b35be87f4d06a0130b725c5137637bc2351d47a841bca6d994b38e5287c08","original 700 ms PCM frames are unchanged");
        let samples=preroll.chunks_exact(2).map(|p|i16::from_le_bytes(p.try_into().unwrap())).collect::<Vec<_>>();
        assert!(samples.iter().filter(|v|**v!=0).count()>18000,"preroll must not be silence");
        assert_eq!(samples.iter().map(|v|v.unsigned_abs()).max(),Some(130)); // -48 dBFS peak
        assert_eq!(&samples[..2],&[0,0]);assert_eq!(&samples[samples.len()-2..],&[0,0]); // 5 ms fades
        let mut calls=0;
        for (final_count,enabled) in [(0,true),(1,false),(0,false)]{sound_if_final_with(final_count,enabled,||calls+=1);}
        assert_eq!(calls,0,"append and mute must not invoke audio backend");
        sound_if_final_with(1,true,||calls+=1);sound_if_final_with(3,true,||calls+=1);
        assert_eq!(calls,2,"one sound per final-reply poll, not per intermediate event");
    }
}
