//! Sparse, fixed-height wrapped text rows over the existing authenticated artifact page
//! reader. Build once on a worker thread; never retain the complete source or
//! bypass per-chunk verification for later viewport requests.
use super::{ArtifactKind,ChatArtifact,Result,Store};
use std::sync::{Arc,atomic::{AtomicBool,Ordering}};

const SCAN_PAGE:usize=1024*1024; // aligned with persisted artifact chunks
const CONTENT_BYTES:usize=512;
const MIN_COLUMNS:usize=4;
const MAX_COLUMNS:usize=512;
const TAB_STOP:usize=4;
const RAW_ROW_BYTES:usize=CONTENT_BYTES+2; // at most one actual LF/CRLF
const STRIDE:usize=64;
const MAX_CHECKPOINTS:usize=8*1024*1024; // at most 64MiB offsets on 64-bit
const MAX_READ_ROWS:usize=1024;
const MAX_COPY_BYTES:usize=4*1024*1024;

#[derive(Clone)]
pub(crate) struct ChatArtifactTextIndex(Arc<Inner>);
struct Inner {
    store:Store,
    chat:String,
    meta:ChatArtifact,
    offsets:Vec<usize>,
    rows:usize,
    max_row:usize,
    columns:usize,
}

fn same_artifact(current:&ChatArtifact,expected:&ChatArtifact)->Result<()> {
    if current.id!=expected.id || current.size!=expected.size || current.sha256!=expected.sha256
        || current.kind!=expected.kind || current.storage!=expected.storage {
        return Err("Artifact changed since the text index was built".into());
    }
    Ok(())
}

// Use Unicode East Asian/terminal widths (ambiguous characters narrow),
// with four-column tab stops. The policy is independent of UI shaping;
// caller reserves fallback glyph slack. Preserve exact source bytes.
fn cell_width(ch:char,column:usize)->usize{
    if ch=='\t'{TAB_STOP-column%TAB_STOP}
    else{unicode_width::UnicodeWidthChar::width(ch).unwrap_or(1)}
}

// Content is capped at both the viewport's logical cell width and 512 source
// UTF-8 bytes. The actual LF/CRLF is indivisible and retained only at its true
// physical line end. Concatenating the virtual rows reconstructs exact bytes.
fn row_end(bytes:&[u8],eof:bool,columns:usize)->Result<Option<usize>> {
    if bytes.is_empty(){return Ok(None);}
    let look=bytes.len().min(RAW_ROW_BYTES);
    let next_lf=bytes[..look].iter().position(|b|*b==b'\n');
    if next_lf.is_none()&&!eof&&bytes.len()<RAW_ROW_BYTES{return Ok(None);}
    let content_end=next_lf.map(|i|i-usize::from(i>0&&bytes[i-1]==b'\r'));
    let mut hard_end=content_end.unwrap_or(bytes.len()).min(CONTENT_BYTES);
    while hard_end>0&&hard_end<bytes.len()&&bytes[hard_end]&0xc0==0x80{hard_end-=1;}
    let content=std::str::from_utf8(&bytes[..hard_end]).map_err(|_|"Invalid UTF-8 in artifact text")?;
    let mut end=0usize;let mut width=0usize;
    for (i,ch) in content.char_indices(){
        let advance=cell_width(ch,width);
        if width+advance>columns{break;}
        width+=advance;end=i+ch.len_utf8();
    }
    if content_end==Some(end){
        // The entire physical line fits, including its original newline.
        end=next_lf.expect("physical line end requires LF")+1;
    }
    if end==0{return Err("Invalid UTF-8 or zero-width artifact text row".into());}
    Ok(Some(end))
}

impl ChatArtifactTextIndex {
    pub(crate) fn row_count(&self)->usize{self.0.rows}
    pub(crate) fn max_row_bytes(&self)->usize{self.0.max_row}
    pub(crate) fn columns(&self)->usize{self.0.columns}

    /// Cheap current scope and reference-stamp check for a cached viewport.
    /// Actual row fetches always verify the requested source chunks as well.
    pub(crate) fn verify(&self)->Result<()> {
        let (current,_)=self.0.store.chat_artifact_page(&self.0.chat,&self.0.meta.id,0,0)?;
        same_artifact(&current,&self.0.meta)
    }

    /// Absolute source byte start of a virtual row (EOF is row_count).
    /// Resolve from the nearest sparse checkpoint, not a full scan.
    pub(crate) fn row_source_offset(&self,row:usize)->Result<usize>{
        let inner=&*self.0;
        if row>inner.rows{return Err("Artifact text row is outside the index".into());}
        if row==inner.rows{self.verify()?;return Ok(inner.meta.size);}
        let block=row/STRIDE;
        let checkpoint=inner.offsets.get(block).copied().ok_or("Artifact text index checkpoint unavailable")?;
        if row%STRIDE==0{self.verify()?;return Ok(checkpoint);}
        let max=(row%STRIDE+1)*RAW_ROW_BYTES+2;
        let (current,bytes)=inner.store.chat_artifact_page(&inner.chat,&inner.meta.id,checkpoint,max)?;
        same_artifact(&current,&inner.meta)?;
        let eof=checkpoint.checked_add(bytes.len())==Some(inner.meta.size);
        let mut pos=0usize;
        for _ in block*STRIDE..row {
            pos+=row_end(&bytes[pos..],eof,inner.columns)?.ok_or("Artifact text row index no longer matches registered data")?;
        }
        self.verify()?;
        Ok(checkpoint+pos)
    }

    /// Virtual row containing an original source-byte anchor after reflow.
    /// EOF maps to the last row (or zero for an empty document).
    pub(crate) fn row_at_source_offset(&self,offset:usize)->Result<usize>{
        let inner=&*self.0;
        if offset>inner.meta.size{return Err("Artifact text source offset exceeds original size".into());}
        if inner.rows==0 || offset==inner.meta.size{self.verify()?;return Ok(inner.rows.saturating_sub(1));}
        let block=inner.offsets.partition_point(|p|*p<=offset).saturating_sub(1);
        let checkpoint=inner.offsets.get(block).copied().ok_or("Artifact text index checkpoint unavailable")?;
        let (current,bytes)=inner.store.chat_artifact_page(&inner.chat,&inner.meta.id,checkpoint,STRIDE*RAW_ROW_BYTES+2)?;
        same_artifact(&current,&inner.meta)?;
        let eof=checkpoint.checked_add(bytes.len())==Some(inner.meta.size);
        let mut pos=0usize;let mut row=block*STRIDE;
        while row<inner.rows&&row<(block+1)*STRIDE{
            let len=row_end(&bytes[pos..],eof,inner.columns)?.ok_or("Artifact text row index no longer matches registered data")?;
            if offset<checkpoint+pos+len{self.verify()?;return Ok(row);}
            pos+=len;row+=1;
        }
        Err("Artifact text source offset no longer matches row index".into())
    }

    /// Fetch at most 1024 rows, decoding only the nearest sparse checkpoint
    /// through the requested range. Strings contain the exact row bytes,
    /// including a real line terminator. The UI can trim it for display.
    pub(crate) fn read_rows(&self,start:usize,end_exclusive:usize)->Result<Vec<String>> {
        self.read_rows_with_offset(start,end_exclusive).map(|(_,rows)|rows)
    }

    /// The first returned row's absolute source-byte start, plus exact rows.
    pub(crate) fn read_rows_with_offset(&self,start:usize,end_exclusive:usize)->Result<(usize,Vec<String>)> {
        let inner=&*self.0;
        if start>end_exclusive || end_exclusive>inner.rows || end_exclusive-start>MAX_READ_ROWS {
            return Err("Artifact text row range is outside the bounded index/read window".into());
        }
        if start==end_exclusive{return Ok((self.row_source_offset(start)?,Vec::new()));}
        let block=start/STRIDE;
        let checkpoint=*inner.offsets.get(block).ok_or("Artifact text index checkpoint unavailable")?;
        let mut row=block*STRIDE;
        let max=(end_exclusive-row).checked_mul(RAW_ROW_BYTES).and_then(|n|n.checked_add(2))
            .ok_or("Artifact text row window overflow")?;
        let (current,bytes)=inner.store.chat_artifact_page(&inner.chat,&inner.meta.id,checkpoint,max)?;
        same_artifact(&current,&inner.meta)?;
        let eof=checkpoint.checked_add(bytes.len())==Some(inner.meta.size);
        let mut pos=0usize;
        let mut out=Vec::with_capacity(end_exclusive-start);
        let mut first_offset=None;
        while row<end_exclusive {
            let len=row_end(&bytes[pos..],eof,inner.columns)?.ok_or("Artifact text row index no longer matches registered data")?;
            if row>=start{
                if first_offset.is_none(){first_offset=Some(checkpoint+pos);}
                let text=std::str::from_utf8(&bytes[pos..pos+len]).map_err(|_|"Invalid UTF-8 in artifact text")?;
                out.push(text.to_owned());
            }
            pos+=len;
            row+=1;
        }
        // Scope and reference stamp are checked again after decoding. If the
        // source was retired while we were reading, do not publish stale rows.
        self.verify()?;
        Ok((first_offset.ok_or("Artifact text first row offset unavailable")?,out))
    }

    /// The clipboard provider uses source offsets, not rendered separators.
    /// Each endpoint byte is relative to the raw displayed row without its
    /// terminal LF/CRLF. Reversed selections work; reject split UTF-8.
    fn copy_endpoint(&self,row:usize,byte:usize)->Result<usize>{
        if row==self.row_count()&&byte==0{return self.row_source_offset(row);}
        let (offset,mut rows)=self.read_rows_with_offset(row,row.checked_add(1).ok_or("Artifact text row overflow")?)?;
        let row=rows.pop().ok_or("Artifact selection row unavailable")?;
        let display=row.strip_suffix("\r\n").or_else(||row.strip_suffix('\n')).unwrap_or(&row);
        if byte>display.len()||!display.is_char_boundary(byte){return Err("Artifact selection cuts a UTF-8 character or exceeds the displayed row".into());}
        Ok(offset+byte)
    }
    /// Exact contiguous original bytes for an explicit clipboard selection.
    /// Soft wraps do not introduce newlines. Real LF/CRLF is retained when
    /// it lies between the endpoints. Maximum 4MiB per user copy operation.
    pub(crate) fn copy_range(&self,start_row:usize,start_byte:usize,end_row:usize,end_byte:usize)->Result<String>{
        let a=self.copy_endpoint(start_row,start_byte)?;
        let b=self.copy_endpoint(end_row,end_byte)?;
        let (start,end)=if a<=b{(a,b)}else{(b,a)};
        let length=end-start;
        if length>MAX_COPY_BYTES{return Err("Artifact selection exceeds the 4 MiB clipboard limit; export the original for larger selections".into());}
        let (current,bytes)=self.0.store.chat_artifact_page(&self.0.chat,&self.0.meta.id,start,length)?;
        same_artifact(&current,&self.0.meta)?;
        if bytes.len()!=length{return Err("Artifact selection source is incomplete".into());}
        let text=String::from_utf8(bytes).map_err(|_|"Artifact selection is not complete UTF-8")?;
        self.verify()?;
        Ok(text)
    }
}

impl Store {
    pub(crate) fn build_chat_artifact_text_index(&self,chat:&str,id:&str)->Result<ChatArtifactTextIndex> {
        self.build_chat_artifact_text_index_cancelled(chat,id,&AtomicBool::new(false))
    }
    pub(crate) fn build_chat_artifact_text_index_cancelled(
        &self,chat:&str,id:&str,cancel:&AtomicBool,
    )->Result<ChatArtifactTextIndex> {
        self.build_chat_artifact_text_index_wrapped(chat,id,MAX_COLUMNS,cancel)
    }
    pub(crate) fn build_chat_artifact_text_index_wrapped(
        &self,chat:&str,id:&str,columns:usize,cancel:&AtomicBool,
    )->Result<ChatArtifactTextIndex> {
        if !(MIN_COLUMNS..=MAX_COLUMNS).contains(&columns){return Err("Artifact text wrap columns outside bounded range (4..512)".into());}
        let check=||if cancel.load(Ordering::Acquire){Err("Artifact text index cancelled".to_owned())}else{Ok(())};
        check()?;
        let meta=self.chat_artifact_metadata(chat,id)?;
        if !matches!(meta.kind,ArtifactKind::Markdown|ArtifactKind::Text){
            return Err("Artifact is not a validated text or Markdown file".into());
        }
        let mut buf=Vec::with_capacity(SCAN_PAGE+RAW_ROW_BYTES);
        let mut offsets=Vec::new();
        let mut base=0usize;
        let mut read=0usize;
        let mut rows=0usize;
        let mut max_row=0usize;

        while read<meta.size {
            check()?;
            // Existing Store page admission verifies exact chat/id, checked
            // source stamp and persisted hash of each touched 1MiB chunk.
            // No lock is held for the whole scan.
            let (current,bytes)=self.chat_artifact_page(chat,id,read,SCAN_PAGE)?;
            same_artifact(&current,&meta)?;
            if bytes.len()!=(meta.size-read).min(SCAN_PAGE){
                return Err("Artifact text index encountered an incomplete page".into());
            }
            read+=bytes.len();
            buf.extend_from_slice(&bytes);
            let mut pos=0usize;
            while let Some(len)=row_end(&buf[pos..],read==meta.size,columns)?{
                if rows%STRIDE==0{
                    check()?;
                    if offsets.len()>=MAX_CHECKPOINTS {
                        return Err("Artifact text row index exceeds the bounded checkpoint budget; use original export".into());
                    }
                    offsets.push(base+pos);
                }
                rows=rows.checked_add(1).ok_or("Artifact text row count overflow")?;
                max_row=max_row.max(len);
                pos+=len;
            }
            // One compaction per MiB, retaining at most 513 bytes of UTF-8
            // and newline lookahead; never drain per layout row.
            if pos>0{buf.drain(..pos);base+=pos;}
        }
        if !buf.is_empty() || base!=meta.size{return Err("Artifact text row index is incomplete".into());}
        check()?;
        let index=ChatArtifactTextIndex(Arc::new(Inner{store:self.clone(),chat:chat.to_owned(),meta,offsets,rows,max_row,columns}));
        index.verify()?;
        Ok(index)
    }
}

#[cfg(test)]
mod tests{
    use super::*;
    use std::{fs,path::Path};
    fn independent_rows(text:&str)->Vec<String>{
        if text.is_empty(){return Vec::new();}
        let mut out=Vec::new();
        for line in text.split_inclusive('\n'){
            let (mut content,suffix)=if let Some(s)=line.strip_suffix("\r\n"){(s,"\r\n")}
                else if let Some(s)=line.strip_suffix('\n'){(s,"\n")}else{(line,"")};
            while content.len()>CONTENT_BYTES{
                let end=content.char_indices().map(|(i,_)|i).take_while(|i|*i<=CONTENT_BYTES).last().unwrap();
                out.push(content[..end].to_owned());
                content=&content[end..];
            }
            out.push(format!("{content}{suffix}"));
        }
        out
    }

    #[test]
    fn artifact_text_index_sparse_ranges_utf8_crlf_and_revocation(){
        let store=Store::open_with_desktop(Path::new(":memory:"),true).unwrap();
        let chat=store.create_pool_chat("Synthetic lazy artifact index",false).unwrap();
        let foreign=store.create_pool_chat("Synthetic other chat",false).unwrap();
        let (_,worker)=store.connect_fresh_worker("fixture",None,None,None).unwrap();
        let assignment=store.assign_pool_runtime(&worker.run_id,&chat).unwrap();
        let mut text="x".repeat(SCAN_PAGE-1);text.push_str("\r\n"); // CRLF crosses storage chunk
        text.push_str(&"y".repeat(SCAN_PAGE-2));text.push_str("\u{1f600}\n"); // UTF-8 scalar crosses next chunk
        text.push_str(&format!("{}\r\n{}\u{1f600}\n\nend", "z".repeat(CONTENT_BYTES),"a".repeat(CONTENT_BYTES-1)));
        let expected=independent_rows(&text);
        let root=std::env::current_dir().unwrap().join("target");
        let file=root.join(format!("artifact-index-fixture-{}.txt",uuid::Uuid::new_v4()));
        struct Cleanup(std::path::PathBuf);impl Drop for Cleanup{fn drop(&mut self){let _=fs::remove_file(&self.0);}}
        let _cleanup=Cleanup(file.clone());fs::write(&file,&text).unwrap();
        let draft=super::super::ArtifactDraft::from_path(&file).unwrap();
        let mid=store.send_user_composed_with_artifacts(&chat,Some(&assignment.id),"Synthetic row index",&[],None,&[draft]).unwrap();
        let meta=store.list_message_artifacts(&chat,mid).unwrap().pop().unwrap();

        let index=store.build_chat_artifact_text_index(&chat,&meta.id).unwrap();
        assert_eq!(index.row_count(),expected.len());
        assert_eq!(index.max_row_bytes(),expected.iter().map(String::len).max().unwrap());
        assert!(index.max_row_bytes()<=RAW_ROW_BYTES);
        assert_eq!(index.0.offsets.len(),expected.len().div_ceil(STRIDE));
        assert_eq!(index.read_rows(61,131).unwrap(),expected[61..131]);
        assert_eq!(index.read_rows(expected.len()-8,expected.len()).unwrap(),expected[expected.len()-8..]);
        let narrow=store.build_chat_artifact_text_index_wrapped(&chat,&meta.id,17,&AtomicBool::new(false)).unwrap();
        let wide=store.build_chat_artifact_text_index_wrapped(&chat,&meta.id,71,&AtomicBool::new(false)).unwrap();
        assert_eq!(narrow.columns(),17);assert!(narrow.row_count()>wide.row_count());
        let anchor=narrow.row_source_offset(100).unwrap();
        let reflow=wide.row_at_source_offset(anchor).unwrap();
        assert!(wide.row_source_offset(reflow).unwrap()<=anchor && wide.row_source_offset(reflow+1).unwrap()>anchor);
        let (offset,window)=narrow.read_rows_with_offset(61,131).unwrap();
        assert_eq!(offset,narrow.row_source_offset(61).unwrap());
        assert_eq!(window.concat(),text[offset..narrow.row_source_offset(131).unwrap()]);
        let start=narrow.row_source_offset(100).unwrap()+2;
        let end=narrow.row_source_offset(108).unwrap()+3;
        assert_eq!(narrow.copy_range(100,2,108,3).unwrap(),text[start..end]);
        assert_eq!(narrow.copy_range(108,3,100,2).unwrap(),text[start..end]);
        let line=narrow.row_at_source_offset(SCAN_PAGE-1).unwrap();
        let raw=narrow.read_rows(line,line+1).unwrap().pop().unwrap();
        assert!(raw.ends_with("\r\n"));
        assert_eq!(narrow.copy_range(line,raw.len()-2,line+1,0).unwrap(),"\r\n");
        let emoji_offset=2*SCAN_PAGE-1;
        let emoji_row=narrow.row_at_source_offset(emoji_offset).unwrap();
        let emoji_start=narrow.row_source_offset(emoji_row).unwrap();
        assert!(narrow.copy_range(emoji_row,emoji_offset-emoji_start+1,emoji_row,emoji_offset-emoji_start+2).is_err());
        assert_eq!(narrow.row_at_source_offset(text.len()).unwrap(),narrow.row_count()-1);
        assert!(narrow.copy_range(0,0,narrow.row_count()+1,0).is_err());
        let mut actual=String::new();
        for start in (0..index.row_count()).step_by(94){
            actual.push_str(&index.read_rows(start,(start+94).min(index.row_count())).unwrap().concat());
        }
        assert_eq!(actual,text);
        assert!(index.read_rows(0,MAX_READ_ROWS+1).is_err());
        assert!(index.read_rows(index.row_count(),index.row_count()+1).is_err());
        assert!(store.build_chat_artifact_text_index(&foreign,&meta.id).is_err());
        assert!(store.build_chat_artifact_text_index_cancelled(&chat,&meta.id,&AtomicBool::new(true)).is_err());

        // Scope and changing bytes invalidate both cached-view checks and
        // actual bounded reads; no cached old bytes are returned after edit.
        let mut changed=text.into_bytes();changed[0]=b'q';
        fs::write(&file,&changed).unwrap();
        assert!(index.read_rows(0,1).is_err());
        fs::remove_file(&file).unwrap();
        assert!(index.verify().is_err());assert!(index.read_rows(0,1).is_err());
    }

    #[test]
    fn artifact_wrapped_rows_preserve_tabs_whitespace_long_utf8(){
        assert_eq!(cell_width('A',0),1);
        assert_eq!(cell_width('\u{042f}',0),1); // Cyrillic
        assert_eq!(cell_width('\u{03a9}',0),1); // Greek
        assert_eq!(cell_width('\u{4e00}',0),2); // CJK
        assert_eq!(cell_width('\u{1f600}',0),2); // emoji
        assert_eq!(cell_width('\u{301}',0),0);  // combining accent
        assert_eq!(cell_width('\t',1),3);
        let text=format!("  \talpha \tbeta\r\n{}  \t  \n{}", "\u{042f}\u{03a9}\u{4e00}\u{1f600}e\u{301}".repeat(300), "unbroken".repeat(300));
        for columns in [4,13,38,127]{
            let mut rows=Vec::new();let mut offset=0;
            while let Some(n)=row_end(&text.as_bytes()[offset..],true,columns).unwrap(){
                let row=&text[offset..offset+n];
                let content=row.strip_suffix("\r\n").or_else(||row.strip_suffix('\n')).unwrap_or(row);
                let mut width=0;
                for ch in content.chars(){width+=cell_width(ch,width);}
                assert!(width<=columns,"row width {width} exceeds {columns}");
                rows.push(row);offset+=n;
            }
            assert_eq!(rows.concat(),text);
        }
    }

    #[test]
    fn artifact_text_rows_empty_terminal_and_multibyte_edges(){
        for value in ["","\n","\r\n","a\n","a","\n\n","😀\n","\r"]{
            let mut pos=0;let mut rows=Vec::new();
            while let Some(n)=row_end(&value.as_bytes()[pos..],true,MAX_COLUMNS).unwrap(){
                rows.push(value[pos..pos+n].to_owned());pos+=n;
            }
            assert_eq!(rows,independent_rows(value));assert_eq!(rows.concat(),value);
        }
        let full=format!("{}\r\n","x".repeat(CONTENT_BYTES));
        assert_eq!(row_end(&full.as_bytes()[..CONTENT_BYTES+1],false,MAX_COLUMNS).unwrap(),None);
        assert_eq!(row_end(full.as_bytes(),true,MAX_COLUMNS).unwrap(),Some(RAW_ROW_BYTES));
    }
}
