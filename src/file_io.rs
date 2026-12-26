 //! Bounded IO primitives shared by source reads, patch staging and search.
use std::{fs::{File,Metadata},io::{BufRead,BufReader,Read,Seek,SeekFrom,Write},path::Path};
use crate::store::Result;
pub(crate) const BUFFER:usize=64*1024;

#[derive(Clone,Debug,PartialEq,Eq)]
pub(crate) struct Stamp { len:u64, modified:std::time::SystemTime }
pub(crate) fn stamp(m:&Metadata)->Result<Stamp>{
    Ok(Stamp{len:m.len(),modified:m.modified().map_err(|e|e.to_string())?})
}
#[derive(Default)]
pub(crate) struct Utf8 { tail:Vec<u8> }
impl Utf8 {
    pub(crate) fn push(&mut self,bytes:&[u8])->Result<()> {
        if bytes.contains(&0){return Err("Expected UTF-8 text without NUL bytes".into());}
        // A partial code point is at most three bytes. The buffer is fixed per chunk.
        if self.tail.is_empty(){
            match std::str::from_utf8(bytes){
                Ok(_)=>return Ok(()),
                Err(e) if e.error_len().is_none()=>{self.tail.extend_from_slice(&bytes[e.valid_up_to()..]);return Ok(())},
                Err(_)=>return Err("Expected UTF-8 text".into()),
            }
        }
        let mut joined=std::mem::take(&mut self.tail);
        joined.extend_from_slice(bytes);
        match std::str::from_utf8(&joined){
            Ok(_)=>Ok(()),
            Err(e) if e.error_len().is_none()=>{self.tail.extend_from_slice(&joined[e.valid_up_to()..]);Ok(())},
            Err(_)=>Err("Expected UTF-8 text".into()),
        }
    }
    pub(crate) fn finish(&self)->Result<()>{if self.tail.is_empty(){Ok(())}else{Err("Incomplete UTF-8 code point".into())}}
}
pub(crate) struct Line {
    pub start:u64,
    pub len:u64,
    pub eol:u8,
    pub bare_cr:bool,
    pub captured:Vec<u8>,
}
impl Line {
    pub(crate) fn complete(&self)->bool{self.captured.len() as u64==self.len}
    pub(crate) fn content(&self)->Option<&str>{
        if !self.complete(){return None;}
        std::str::from_utf8(&self.captured[..self.captured.len()-self.eol as usize]).ok()
    }
    /// A captured fragment may end inside the last UTF-8 scalar, but never start there.
    pub(crate) fn fragment(&self)->Result<&str>{
        match std::str::from_utf8(&self.captured){
            Ok(s)=>Ok(s),
            Err(e) if e.error_len().is_none()=>std::str::from_utf8(&self.captured[..e.valid_up_to()]).map_err(|_|"Invalid UTF-8 boundary".into()),
            Err(_)=>Err("File line cursor is not a valid UTF-8 boundary on the requested line".into()),
        }
    }
}
pub(crate) struct Lines { reader:BufReader<File>, pos:u64, since_check:usize }
impl Lines {
    pub(crate) fn new(file:File)->Self{Self{reader:BufReader::with_capacity(BUFFER,file),pos:0,since_check:0}}
    pub(crate) fn seek(&mut self,pos:u64)->Result<()> {self.reader.seek(SeekFrom::Start(pos)).map_err(|e|e.to_string())?;self.pos=pos;Ok(())}
    pub(crate) fn pos(&self)->u64{self.pos}
    pub(crate) fn metadata(&self)->Result<Metadata>{self.reader.get_ref().metadata().map_err(|e|e.to_string())}
    pub(crate) fn next(&mut self,from:u64,cap:usize,admit:&mut impl FnMut()->Result<()>)->Result<Option<Line>>{
        let start=self.pos;let mut len=0u64;let mut captured=Vec::new();let mut utf8=Utf8::default();
        let mut crs=0u64;let mut prev=0;let mut last=0;
        loop {
            let buffer=self.reader.fill_buf().map_err(|e|e.to_string())?;
            if buffer.is_empty(){break;}
            let n=buffer.iter().position(|&b|b==b'\n').map_or(buffer.len(),|i|i+1);
            let chunk=&buffer[..n];utf8.push(chunk)?;
            crs+=chunk.iter().filter(|&&b|b==b'\r').count() as u64;
            if n==1{prev=last;last=chunk[0];}else{prev=chunk[n-2];last=chunk[n-1];}
            let cap_end=from.saturating_add(cap as u64);
            let a=from.max(len);let b=cap_end.min(len+n as u64);
            if a<b{captured.extend_from_slice(&chunk[(a-len)as usize..(b-len)as usize]);}
            self.reader.consume(n);len=len.checked_add(n as u64).ok_or("Line length overflow")?;
            self.pos=self.pos.checked_add(n as u64).ok_or("File offset overflow")?;
            self.since_check+=n;if self.since_check>=BUFFER{admit()?;self.since_check=0;}
            if last==b'\n'{break;}
        }
        if len==0{return Ok(None);}utf8.finish()?;
        let eol=if last==b'\n'{if prev==b'\r'{2}else{1}}else{0};
        Ok(Some(Line{start,len,eol,bare_cr:crs>u64::from(eol==2),captured}))
    }
}
pub(crate) fn copy_range(file:&mut File,out:&mut impl Write,start:u64,len:u64)->Result<()>{
    file.seek(SeekFrom::Start(start)).map_err(|e|e.to_string())?;
    let written=std::io::copy(&mut file.take(len),out).map_err(|e|e.to_string())?;
    if written!=len{return Err("Source changed during streaming copy".into());}Ok(())
}
pub(crate) fn free_bytes(path:&Path)->Result<u64>{
    #[cfg(windows)] {
        use std::os::windows::ffi::OsStrExt;
        use windows::{core::PCWSTR,Win32::Storage::FileSystem::GetDiskFreeSpaceExW};
        let p=path.as_os_str().encode_wide().chain([0]).collect::<Vec<_>>();
        let mut free=0u64;unsafe{GetDiskFreeSpaceExW(PCWSTR(p.as_ptr()),Some(&mut free),None,None)}.map_err(|e|e.to_string())?;return Ok(free);
    }
    #[cfg(unix)]{
        use std::os::unix::ffi::OsStrExt;
        let p=std::ffi::CString::new(path.as_os_str().as_bytes()).map_err(|_|"Invalid disk path")?;
        let mut buf=std::mem::MaybeUninit::<libc::statvfs>::uninit();
        if unsafe{libc::statvfs(p.as_ptr(),buf.as_mut_ptr())}!=0{return Err(std::io::Error::last_os_error().to_string());}
        let b=unsafe{buf.assume_init()};return Ok((b.f_bavail as u64).saturating_mul(b.f_frsize as u64));
    }
    #[cfg(not(any(windows,unix)))]{let _=path;Err("Disk capacity check unavailable on this host".into())}
}
/// Reserve recovery headroom rather than imposing a fixed total file size.
pub(crate) fn require_space(path:&Path,bytes:u64)->Result<()> {
    const RESERVE:u64=64*1024*1024;
    if free_bytes(path)?.saturating_sub(RESERVE)<bytes{return Err("Insufficient disk space for safe staging and recovery (64 MiB free-space reserve)".into());}
    Ok(())
}

pub(crate) fn opaque_text_header(bytes:&[u8])->bool {
    // These are actual rich/binary format signatures, not filename guesses.
    let b=bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes);
    b.starts_with(b"%PDF-")||b.starts_with(b"%!PS")||b.starts_with(b"{\\rtf")||b.starts_with(b"MZ\x90\x00")
}
