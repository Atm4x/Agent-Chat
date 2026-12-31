//! Windows taskbar numeric unread-final badge, independent of sound and receipts.
//! The original executable icon remains unchanged; Explorer owns the overlay.
#[derive(Clone,Copy,Debug,Default,PartialEq,Eq)]
pub(crate) enum Progress {
    #[default]
    None,
    Busy,
    Paused,
    Error,
}
impl Progress {
    fn code(self)->u8{match self{Self::None=>0,Self::Busy=>1,Self::Paused=>2,Self::Error=>3}}
    fn from_code(code:u8)->Self{match code{1=>Self::Busy,2=>Self::Paused,3=>Self::Error,_=>Self::None}}
}
fn digits(count:i64)->String{if count>99{"99+".into()}else{count.max(0).to_string()}}

const GLYPHS:[[u8;5];11]=[
    [7,5,5,5,7],[2,6,2,2,7],[7,1,7,4,7],[7,1,7,1,7],
    [5,5,7,1,1],[7,4,7,1,7],[7,4,7,5,7],[7,1,1,1,1],
    [7,5,7,5,7],[7,5,7,1,7],[0,2,7,2,0],
];
fn pixels(count:i64)->[u8;16*16*4] {
    let mut out=[0u8;16*16*4];if count<=0{return out;}
    let label=digits(count);let cells=label.len()*4-1;
    let scale=match label.len(){1=>2.0,2=>1.5,_=>1.0};
    // The compact 99+ label uses single-pixel strokes. Keep it on integral
    // pixel boundaries: centering on half-pixels would blend every white
    // stroke into the red circle and make the capped count illegible.
    let x0=(16.0-cells as f64*scale)/2.0;let y0=(16.0-5.0*scale)/2.0;
    let (x0,y0)=if label.len()==3{(x0.floor(),y0.floor())}else{(x0,y0)};
    // Supersampled circle with legible white pixel-glyph geometry at 16px.
    for y in 0..16{for x in 0..16{
        let mut alpha=0u32;let mut rgb=[0u32;3];
        for sy in 0..4{for sx in 0..4{
            let px=x as f64+(sx as f64+0.5)/4.0;let py=y as f64+(sy as f64+0.5)/4.0;
            if (px-8.).powi(2)+(py-8.).powi(2)>7.8f64.powi(2){continue;}
            let mut color=[203u32,49,66];
            if px>=x0&&py>=y0{
                let gx=((px-x0)/scale).floor() as usize;let gy=((py-y0)/scale).floor() as usize;
                if gy<5&&gx<cells&&gx%4<3{
                    let ch=label.as_bytes()[gx/4];let glyph=if ch==b'+'{10}else{usize::from(ch-b'0')};
                    if GLYPHS[glyph][gy]&(4>>(gx%4))!=0{color=[255,255,255];}
                }
            }
            alpha+=1;for k in 0..3{rgb[k]+=color[k];}
        }}
        let offset=(y*16+x)*4;
        if alpha>0{for k in 0..3{out[offset+k]=(rgb[k]/alpha) as u8;}out[offset+3]=(alpha*255/16) as u8;}
    }}
    out
}

#[cfg(windows)]
mod win {
    use super::*;
    use std::{cell::Cell,sync::OnceLock,time::{Duration,Instant}};
    use windows::{core::{HSTRING,w},Win32::{Foundation::{HWND,WPARAM,LPARAM,LRESULT,RPC_E_CHANGED_MODE},
        UI::{WindowsAndMessaging::*,Shell::{ITaskbarList3,TaskbarList,TBPFLAG,TBPF_ERROR,TBPF_INDETERMINATE,TBPF_NOPROGRESS,TBPF_PAUSED,SetWindowSubclass,RemoveWindowSubclass,DefSubclassProc}},
        System::Com::{CoCreateInstance,CoInitializeEx,CoUninitialize,COINIT_APARTMENTTHREADED,CLSCTX_INPROC_SERVER}}};
    const SUBCLASS_ID:usize=0xAC84;
    static CREATED:OnceLock<u32>=OnceLock::new();
    thread_local!{
        static WINDOW:Cell<isize>=const{Cell::new(0)};
        static DESIRED:Cell<i64>=const{Cell::new(0)};
        static DESIRED_PROGRESS:Cell<u8>=const{Cell::new(0)};
        static APPLIED:Cell<Option<(i64,u8)>>=const{Cell::new(None)};
        static LAST_ATTEMPT:Cell<Option<Instant>>=const{Cell::new(None)};
    }
    fn flag(progress:Progress)->TBPFLAG{match progress{
        Progress::None=>TBPF_NOPROGRESS,
        Progress::Busy=>TBPF_INDETERMINATE,
        Progress::Paused=>TBPF_PAUSED,
        Progress::Error=>TBPF_ERROR,
    }}
    fn make_icon(count:i64)->windows::core::Result<HICON>{
        // RT_ICON DIB: BITMAPINFOHEADER then bottom-up BGRA XOR data and
        // padded one-bit AND mask. No GDI bitmap handles or font resources.
        let rgba=pixels(count);
        let mut dib=vec![0u8;40+16*16*4+16*4];
        dib[0..4].copy_from_slice(&40u32.to_le_bytes());
        dib[4..8].copy_from_slice(&16i32.to_le_bytes());
        dib[8..12].copy_from_slice(&32i32.to_le_bytes());
        dib[12..14].copy_from_slice(&1u16.to_le_bytes());
        dib[14..16].copy_from_slice(&32u16.to_le_bytes());
        for y in 0..16{for x in 0..16{
            let src=((15-y)*16+x)*4;let dst=40+(y*16+x)*4;
            dib[dst..dst+4].copy_from_slice(&[rgba[src+2],rgba[src+1],rgba[src],rgba[src+3]]);
            if rgba[src+3]==0{dib[40+16*16*4+y*4+x/8]|=0x80>>(x%8);}
        }}
        unsafe{CreateIconFromResourceEx(&dib,true,0x00030000,16,16,LR_DEFAULTCOLOR)}
    }
    struct ComGuard(bool);
    impl Drop for ComGuard{fn drop(&mut self){if self.0{unsafe{CoUninitialize()}}}}
    fn apply(hwnd:HWND,count:i64,progress:Progress)->windows::core::Result<()>{
        unsafe{
            let hr=CoInitializeEx(None,COINIT_APARTMENTTHREADED);
            if hr!=RPC_E_CHANGED_MODE {hr.ok()?;}
            let _guard=ComGuard(hr.is_ok());
            let taskbar:ITaskbarList3=CoCreateInstance(&TaskbarList,None,CLSCTX_INPROC_SERVER)?;
            taskbar.HrInit()?;
            let icon=if count>0{make_icon(count)?}else{HICON::default()};
            let description=HSTRING::from(format!("{count} unread final replies"));
            let result=taskbar.SetOverlayIcon(hwnd,icon,&description);
            if count>0{let _=DestroyIcon(icon);}
            if matches!(progress,Progress::Paused|Progress::Error){let _=taskbar.SetProgressValue(hwnd,1,1);}
            let state=taskbar.SetProgressState(hwnd,flag(progress));
            result.and(state)
        }
    }
    fn retry(hwnd:HWND,force:bool){
        let target=(DESIRED.get(),DESIRED_PROGRESS.get());
        if !force&&APPLIED.get()==Some(target){return;}
        let now=Instant::now();
        if !force&&APPLIED.get().is_none()&&LAST_ATTEMPT.get().is_some_and(|last|last.elapsed()<Duration::from_secs(1)){return;}
        LAST_ATTEMPT.set(Some(now));
        if apply(hwnd,target.0,Progress::from_code(target.1)).is_ok(){APPLIED.set(Some(target));}else{APPLIED.set(None);}
    }
    unsafe extern "system" fn subclass(hwnd:HWND,msg:u32,wparam:WPARAM,lparam:LPARAM,_id:usize,_data:usize)->LRESULT{
        if msg==WM_NCDESTROY{
            WINDOW.set(0);APPLIED.set(None);LAST_ATTEMPT.set(None);
            unsafe{let _=RemoveWindowSubclass(hwnd,Some(subclass),SUBCLASS_ID);}
        }
        let result=unsafe{DefSubclassProc(hwnd,msg,wparam,lparam)};
        // Explorer sends TaskbarButtonCreated again after shell restart.
        if CREATED.get().copied().filter(|x|*x!=0)==Some(msg){APPLIED.set(None);retry(hwnd,true);}
        result
    }
    fn ensure_window(find_window:impl FnOnce()->Option<HWND>)->Option<HWND>{
        let mut raw=WINDOW.get();
        if raw==0{
            let Some(hwnd)=find_window() else{return None;};
            // Caller only supplies own GUI-thread HWND. Register once, then
            // use the actual TaskbarButtonCreated broadcast for shell reset.
            CREATED.get_or_init(||unsafe{RegisterWindowMessageW(w!("TaskbarButtonCreated"))});
            if !unsafe{SetWindowSubclass(hwnd,Some(subclass),SUBCLASS_ID,0)}.as_bool(){return None;}
            raw=hwnd.0 as isize;WINDOW.set(raw);APPLIED.set(None);LAST_ATTEMPT.set(None);
        }
        Some(HWND(raw as *mut _))
    }
    pub(crate) fn update(count:i64,find_window:impl FnOnce()->Option<HWND>){
        DESIRED.set(count.max(0));
        if let Some(hwnd)=ensure_window(find_window){retry(hwnd,false);}
    }
    pub(crate) fn update_progress(progress:Progress,find_window:impl FnOnce()->Option<HWND>){
        DESIRED_PROGRESS.set(progress.code());
        if let Some(hwnd)=ensure_window(find_window){retry(hwnd,false);}
    }
    #[cfg(test)]
    #[test]
    fn badge_creates_real_native_hicon(){
        for count in [1,9,10,99,100]{let icon=make_icon(count).unwrap();assert!(!icon.0.is_null());unsafe{DestroyIcon(icon).unwrap();}}
    }
}
#[cfg(windows)]
pub(crate) use win::{update,update_progress};
#[cfg(not(windows))]
pub(crate) fn update(_count:i64,_find_window:impl FnOnce()->Option<()>){}
#[cfg(not(windows))]
pub(crate) fn update_progress(_progress:Progress,_find_window:impl FnOnce()->Option<()>){}

#[cfg(test)]
mod tests{
    use super::*;
    #[test]
    fn badge_pixels_numeric_and_bounded(){
        assert_eq!(pixels(0),[0;16*16*4]);assert_eq!(pixels(100),pixels(i64::MAX));
        assert_ne!(pixels(1),pixels(2));assert_ne!(pixels(9),pixels(10));assert_ne!(pixels(99),pixels(100));
        for n in [1,9,10,99,100]{let p=pixels(n);assert!(p.chunks_exact(4).any(|px|px==[255,255,255,255]));assert_eq!(p[3],0);}
        if let Some(dir)=std::env::var_os("AGENT_CHAT_BADGE_PNG_DIR"){
            for n in [1,9,10,99,100]{image::save_buffer(std::path::PathBuf::from(&dir).join(format!("badge-{n}.png")),&pixels(n),16,16,image::ColorType::Rgba8).unwrap();}
        }
    }
}
