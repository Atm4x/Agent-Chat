//! Bounded, opt-in wall-clock telemetry for the native Rune window.
use std::time::Instant;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(usize)]
enum Stage {
    Redraw, DisplayLink, Acquire, Runtime, View, Commit, Layout, Text, GlyphAtlas,
    Paint, Apply, Upload, Encode, Submit, Present, TextWarm, SystemFontFallback, Unknown,
    ViewKit, ViewChrome, ViewTimeline, ViewComposer, ViewRoot,
    CommitFlatten, CommitPlace, CommitTextFinish, ApplyPrepare, ApplyDiff, ApplyFinalize,
    FlattenWalk, FlattenFinish, FinalizeRetire, FinalizeMemo, FinalizePrune, FinalizeFlags, FinalizeModal, FinalizeLists, FinalizeLive, FinalizeFocus, FinalizeLoops,
}
const STAGES: [Stage; 40] = [
    Stage::Redraw, Stage::DisplayLink, Stage::Acquire, Stage::Runtime, Stage::View,
    Stage::Commit, Stage::Layout, Stage::Text, Stage::GlyphAtlas, Stage::Paint,
    Stage::Apply, Stage::Upload, Stage::Encode, Stage::Submit, Stage::Present,
    Stage::TextWarm, Stage::SystemFontFallback, Stage::Unknown,
    Stage::ViewKit, Stage::ViewChrome, Stage::ViewTimeline, Stage::ViewComposer, Stage::ViewRoot,
    Stage::CommitFlatten, Stage::CommitPlace, Stage::CommitTextFinish, Stage::ApplyPrepare, Stage::ApplyDiff, Stage::ApplyFinalize,
    Stage::FlattenWalk, Stage::FlattenFinish, Stage::FinalizeRetire, Stage::FinalizeMemo, Stage::FinalizePrune, Stage::FinalizeFlags, Stage::FinalizeModal, Stage::FinalizeLists, Stage::FinalizeLive, Stage::FinalizeFocus, Stage::FinalizeLoops,
];
const MAX_DEPTH: usize = 64;
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Sample { calls: u32, inclusive_ns: u64, self_ns: u64 }
#[derive(Clone, Copy)]
struct Entry { stage: Stage, started: Instant }
struct Frame {
    seq: u64,
    samples: [Sample; STAGES.len()],
    stack: [Option<Entry>; MAX_DEPTH],
    depth: usize,
    last: Option<Instant>,
    invalid: bool,
}
impl Frame {
    fn new(seq: u64) -> Self {
        Self { seq, samples: [Sample::default(); STAGES.len()], stack: [None; MAX_DEPTH], depth: 0, last: None, invalid: false }
    }
    fn boundary(&mut self, stage: Stage, begin: bool, at: Instant) {
        if self.invalid { return; }
        if let Some(last) = self.last {
            let Some(delta) = at.checked_duration_since(last) else { self.invalid = true; return; };
            if self.depth > 0 {
                let parent = self.stack[self.depth - 1].unwrap().stage as usize;
                self.samples[parent].self_ns = self.samples[parent].self_ns.saturating_add(ns(delta));
            }
        }
        self.last = Some(at);
        if begin {
            if (self.depth == 0) != (stage == Stage::Redraw) { self.invalid = true; return; }
            if self.depth == MAX_DEPTH { self.invalid = true; return; }
            self.stack[self.depth] = Some(Entry { stage, started: at });
            self.depth += 1;
        } else {
            if self.depth == 0 { self.invalid = true; return; }
            self.depth -= 1;
            let entry = self.stack[self.depth].take().unwrap();
            if entry.stage != stage { self.invalid = true; return; }
            let Some(elapsed) = at.checked_duration_since(entry.started) else { self.invalid = true; return; };
            let sample = &mut self.samples[stage as usize];
            sample.calls = sample.calls.saturating_add(1);
            sample.inclusive_ns = sample.inclusive_ns.saturating_add(ns(elapsed));
        }
    }
    fn complete(&self) -> bool {
        !self.invalid && self.depth == 0 && self.samples[Stage::Redraw as usize].calls > 0
    }
}
fn ns(duration: std::time::Duration) -> u64 { duration.as_nanos().min(u64::MAX as u128) as u64 }

#[cfg(feature="desktop")]
mod native {
    use super::*;
    use rune::{FrameEncoded, FrameOutcome, FrameStage, FrameStageEvent, StageBoundary};
    use std::{cell::RefCell, io::{BufWriter, Write}, rc::{Rc,Weak}};

    thread_local! { static ACTIVE: RefCell<Option<Weak<RefCell<Recorder>>>> = const { RefCell::new(None) }; }
    #[derive(Clone, Copy)]
    pub(crate) enum ViewPart { Kit, Chrome, Timeline, Composer, Root }
    pub(crate) struct PartGuard(Option<(Rc<RefCell<Recorder>>,u64,Stage)>);
    impl Drop for PartGuard {
        fn drop(&mut self) {
            if let Some((recorder,seq,stage)) = &self.0 {
                let mut recorder=recorder.borrow_mut();
                if let Some(frame)=recorder.frame.as_mut().filter(|frame|frame.seq==*seq) {
                    frame.boundary(*stage,false,Instant::now());
                }
            }
        }
    }
    pub(crate) fn view_part(part:ViewPart)->PartGuard {
        let recorder=ACTIVE.with(|active|active.borrow().as_ref().and_then(Weak::upgrade));
        let Some(recorder)=recorder else {return PartGuard(None);};
        let stage=match part {ViewPart::Kit=>Stage::ViewKit,ViewPart::Chrome=>Stage::ViewChrome,ViewPart::Timeline=>Stage::ViewTimeline,ViewPart::Composer=>Stage::ViewComposer,ViewPart::Root=>Stage::ViewRoot};
        let seq={
            let mut recorder=recorder.borrow_mut();
            let Some(frame)=recorder.frame.as_mut() else {return PartGuard(None);};
            if frame.invalid || frame.depth==0 || frame.stack[frame.depth-1].is_none_or(|entry|entry.stage!=Stage::View) {return PartGuard(None);}
            frame.boundary(stage,true,Instant::now());
            frame.seq
        };
        PartGuard(Some((recorder,seq,stage)))
    }

    const MAX_FRAMES: usize = 4096;
    fn stage(value: FrameStage) -> Stage {
        match value {
            FrameStage::Redraw => Stage::Redraw,
            FrameStage::DisplayLink => Stage::DisplayLink,
            FrameStage::Acquire => Stage::Acquire,
            FrameStage::Runtime => Stage::Runtime,
            FrameStage::View => Stage::View,
            FrameStage::Commit => Stage::Commit,
            FrameStage::Layout => Stage::Layout,
            FrameStage::Text => Stage::Text,
            FrameStage::GlyphAtlas => Stage::GlyphAtlas,
            FrameStage::Paint => Stage::Paint,
            FrameStage::Apply => Stage::Apply,
            FrameStage::Upload => Stage::Upload,
            FrameStage::Encode => Stage::Encode,
            FrameStage::Submit => Stage::Submit,
            FrameStage::Present => Stage::Present,
            FrameStage::TextWarm => Stage::TextWarm,
            FrameStage::SystemFontFallback => Stage::SystemFontFallback,
            _ => Stage::Unknown,
        }
    }
    struct Recorder {
        output: Option<BufWriter<std::fs::File>>,
        frame: Option<Frame>,
        remaining: usize,
    }
    impl Recorder {
        fn event(&mut self, event: &FrameStageEvent) {
            if self.output.is_none() { return; }
            let Some(seq) = event.seq() else { return; };
            if self.frame.as_ref().is_none_or(|frame| frame.seq != seq) {
                self.frame = Some(Frame::new(seq));
            }
            self.frame.as_mut().unwrap().boundary(stage(event.stage()), event.boundary() == StageBoundary::Begin, event.at());
        }
        fn encoded(&mut self, event: &FrameEncoded) {
            let Some(output) = self.output.as_mut() else { return; };
            let frame = self.frame.take().filter(|frame| frame.seq == event.seq());
            let outcome = match event.outcome() {
                FrameOutcome::Drawn => "drawn", FrameOutcome::Unchanged => "unchanged",
                FrameOutcome::Skipped => "skipped", _ => "unknown",
            };
            let mut phases = serde_json::Map::new();
            if let Some(frame) = &frame {
                for stage in STAGES {
                    let sample = frame.samples[stage as usize];
                    if sample.calls != 0 {
                        phases.insert(format!("{stage:?}"),serde_json::json!({"calls":sample.calls,"inclusive_ns":sample.inclusive_ns,"self_ns":sample.self_ns}));
                    }
                }
            }
            let row = serde_json::json!({"seq":event.seq(),"wall_end_ns":ns(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default()),"outcome":outcome,
                "complete":frame.as_ref().is_some_and(Frame::complete),"update_ms":event.update_ms(),
                "encode_ms":event.encode_ms(),"phases":phases});
            // Logging is outside the completed frame's stage timestamps. Opt-in
            // diagnostics can still perturb pacing between frames.
            let ok = serde_json::to_writer(&mut *output,&row).is_ok()
                && output.write_all(b"\n").is_ok() && output.flush().is_ok();
            self.remaining -= 1;
            if !ok { eprintln!("Agent Chat: frame profile stopped (write error)"); }
            if !ok || self.remaining == 0 { self.output = None; }
        }
    }
    pub(crate) fn attach<S:'static>(app:rune::App<S>) -> rune::App<S> {
        let Some(path) = std::env::var_os("AGENT_CHAT_FRAME_PROFILE") else { return app; };
        let output = match std::fs::OpenOptions::new().write(true).create_new(true).open(path) {
            Ok(file) => BufWriter::new(file),
            Err(error) => { eprintln!("Agent Chat: cannot open new frame profile: {error}"); return app; }
        };
        let recorder = Rc::new(RefCell::new(Recorder { output: Some(output), frame: None, remaining: MAX_FRAMES }));
        ACTIVE.with(|active|*active.borrow_mut()=Some(Rc::downgrade(&recorder)));
        let stages = recorder.clone();
        app.on_frame_stage(move |event| stages.borrow_mut().event(event))
            .on_frame_encoded(move |event| recorder.borrow_mut().encoded(event))
    }
}
#[cfg(feature="desktop")]
pub(crate) use native::{attach,view_part,ViewPart};

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;
    #[test]
    fn nested_and_repeated_stages_have_exact_exclusive_totals() {
        let t = Instant::now(); let mut frame=Frame::new(19);
        for (stage,begin,offset) in [
            (Stage::Redraw,true,0),(Stage::Runtime,true,1),(Stage::Commit,true,2),
            (Stage::View,true,3),(Stage::View,false,5),(Stage::Layout,true,5),
            (Stage::Text,true,6),(Stage::Text,false,8),(Stage::Text,true,9),
            (Stage::Text,false,10),(Stage::Layout,false,11),(Stage::Commit,false,12),
            (Stage::Paint,true,12),(Stage::Paint,false,15),(Stage::Runtime,false,16),
            (Stage::Encode,true,17),(Stage::Encode,false,19),(Stage::Redraw,false,20),
        ] { frame.boundary(stage,begin,t+Duration::from_nanos(offset)); }
        assert!(frame.complete());assert_eq!(frame.seq,19);
        assert_eq!(frame.samples[Stage::Commit as usize],Sample{calls:1,inclusive_ns:10,self_ns:2});
        assert_eq!(frame.samples[Stage::Layout as usize],Sample{calls:1,inclusive_ns:6,self_ns:3});
        assert_eq!(frame.samples[Stage::Text as usize],Sample{calls:2,inclusive_ns:3,self_ns:3});
        assert_eq!(frame.samples.iter().map(|sample|sample.self_ns).sum::<u64>(),20);
    }
    #[test]
    fn multiple_sequential_redraw_attempts_are_balanced() {
        let t=Instant::now();let mut frame=Frame::new(8);
        for offset in [0,20] {
            frame.boundary(Stage::Redraw,true,t+Duration::from_nanos(offset));
            frame.boundary(Stage::Runtime,true,t+Duration::from_nanos(offset+1));
            frame.boundary(Stage::Runtime,false,t+Duration::from_nanos(offset+4));
            frame.boundary(Stage::Redraw,false,t+Duration::from_nanos(offset+5));
        }
        assert!(frame.complete());assert_eq!(frame.samples[Stage::Redraw as usize].calls,2);
        assert_eq!(frame.samples[Stage::Redraw as usize].inclusive_ns,10);
        assert_eq!(frame.samples.iter().map(|sample|sample.self_ns).sum::<u64>(),10);
    }
    #[test]
    fn incomplete_mismatched_and_excessively_nested_stages_are_not_complete() {
        let t=Instant::now();let mut frame=Frame::new(1);
        frame.boundary(Stage::Redraw,true,t);assert!(!frame.complete());
        frame.boundary(Stage::Layout,false,t);assert!(!frame.complete());assert!(frame.invalid);
        let mut frame=Frame::new(2);
        for _ in 0..=MAX_DEPTH { frame.boundary(Stage::Redraw,true,t); }
        assert!(frame.invalid);assert!(!frame.complete());
        let mut frame=Frame::new(3);
        frame.boundary(Stage::Runtime,true,t);frame.boundary(Stage::Runtime,false,t);
        assert!(!frame.complete());
    }
}
