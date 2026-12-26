//! Geometric observations of the currently mounted live history.
use std::collections::BTreeSet;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ViewToken {
    generation:u64,
    timeline_epoch:u64,
}

impl ViewToken{pub(crate) fn same_generation(self,other:Self)->bool{self.generation==other.generation}}

#[derive(Default, Debug)]
pub(crate) struct HistoryVisibility {
    generation: u64,
    visible: BTreeSet<i64>,
    tail_gap: bool,
    at_bottom: Option<bool>,
}

impl HistoryVisibility {
    pub(crate) fn generation(&self) -> u64 { self.generation }
    pub(crate) fn view_token(&self,timeline_epoch:u64)->ViewToken {
        ViewToken{generation:self.generation,timeline_epoch}
    }
    /// A range from virtual layout can revoke, but cannot create, an observation.
    /// A stale range has no authority over the replacement view or its popup.
    pub(crate) fn retain_in_view(&mut self,token:ViewToken,timeline_epoch:u64,eligible:impl FnMut(i64)->bool)->bool {
        if token!=self.view_token(timeline_epoch){return false;}
        self.retain(eligible);
        true
    }

    pub(crate) fn reset(&mut self) {
        self.generation = self.generation.wrapping_add(1);
        self.visible.clear();
        self.tail_gap = false;
        self.at_bottom = None;
    }
    pub(crate) fn observe(&mut self, generation: u64, id: i64, visible: bool) {
        if generation != self.generation || id <= 0 { return; }
        if visible { self.visible.insert(id); } else { self.visible.remove(&id); }
    }
    pub(crate) fn retain(&mut self, mut eligible: impl FnMut(i64) -> bool) {
        self.visible.retain(|id| eligible(*id));
    }
    pub(crate) fn frontier(&self, eligible: bool) -> Option<i64> {
        if eligible { self.visible.last().copied() } else { None }
    }
    pub(crate) fn preserve_window(&self) -> bool { self.at_bottom == Some(false) }
    pub(crate) fn at_bottom(&self) -> bool { self.at_bottom == Some(true) }
    pub(crate) fn report_at_bottom(&mut self, generation: u64, at: bool) -> bool {
        if generation != self.generation { return false; }
        let changed = self.at_bottom != Some(at);
        self.at_bottom = Some(at);
        changed
    }
    pub(crate) fn tail_gap(&self) -> bool { self.tail_gap }
    pub(crate) fn report_tail_gap(&mut self, generation: u64, far: bool) -> bool {
        if generation != self.generation { return false; }
        let changed = self.tail_gap != far;
        self.tail_gap = far;
        changed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn virtual_view_range_only_revokes_observations_and_rejects_stale_tokens() {
        use crate::{store::Message,tool_timeline::{group,contains_message,rebase_group}};
        let msg=|id,role:&str|Message{reply_to:None,id,role:role.into(),text:String::new(),read:false,delivered:false,signature_check:None,kind:"final".into(),sent_at_local:None,image:None,attachments:vec![],question_answer:None,origin:None,document:None};
        let mut rows=(1..=240).map(|i|msg(i*3,match i%5{0=>"user",1|2=>"tool",_=>"agent"})).collect::<Vec<_>>();
        let mut entries=group(&rows);
        let mut v=HistoryVisibility::default();
        let mut expected=BTreeSet::new();
        let mut epoch=0;
        let mut seed=0x1234_5678_9abc_def0u64;
        let mut next=||{seed=seed.wrapping_mul(6364136223846793005).wrapping_add(1);(seed>>32) as usize};
        for step in 0..4096 {
            let prior=v.view_token(epoch);
            if step%127==0 {v.reset();expected.clear();}
            if step%53==0 {
                let old_keys=entries.iter().map(|e|(e.id(&rows),e.view_key(&rows))).collect::<std::collections::BTreeMap<_,_>>();
                // Move a complete ordinary+tool run out of the window and append one at the end.
                let old_end=rows.last().unwrap().id;
                rows.drain(..5);
                for i in 1..=5 {rows.push(msg(old_end+i*3,match i%5{0=>"user",1|2=>"tool",_=>"agent"}));}
                rebase_group(&mut entries,&rows,&[]);epoch+=1;
                for entry in &entries {if let Some(key)=old_keys.get(&entry.id(&rows)){assert_eq!(&entry.view_key(&rows),key);}}
                v.retain(|id|rows.binary_search_by_key(&id,|m|m.id).is_ok());
                expected.retain(|id|rows.binary_search_by_key(id,|m|m.id).is_ok());
            }
            // Actual on_visible events are independent of the range signal.
            for _ in 0..3 {
                let m=&rows[next()%rows.len()];let on=next()%2==0;
                if m.role=="agent"{v.observe(v.generation(),m.id,on);if on{expected.insert(m.id);}else{expected.remove(&m.id);}}
            }
            let start=next()%(entries.len()+1);let end=(start+next()%21).min(entries.len());
            let visible=&entries[start..end];
            let current=v.view_token(epoch);
            let token=if step%3==0{prior}else{current};
            let oracle=visible.iter().filter_map(|e|match e{crate::tool_timeline::Entry::Message(i)=>Some(rows[*i].id),_=>None}).collect::<BTreeSet<_>>();
            for e in visible {let mid=e.id(&rows);assert_eq!(contains_message(visible,&rows,mid),oracle.contains(&mid));}
            let retained=v.retain_in_view(token,epoch,|mid|contains_message(visible,&rows,mid));
            assert_eq!(retained,token==current);
            if retained{expected.retain(|id|oracle.contains(id));}
            assert_eq!(v.visible,expected);
            assert_eq!(v.frontier(true),expected.last().copied());
            assert_eq!(v.frontier(false),None);
        }
        let current=v.view_token(epoch);
        v.reset();assert!(!v.retain_in_view(current,epoch,|_|panic!("stale range")));
        assert_eq!(v.frontier(true),None);
    }

    #[test]
    fn visibility_is_not_loading_and_never_uses_an_inactive_window() {
        let mut v = HistoryVisibility::default();
        let g = v.generation();
        assert_eq!(v.frontier(true), None);
        v.observe(g, 9, true);
        v.observe(g, 12, true);
        assert_eq!(v.frontier(false), None);
        assert_eq!(v.frontier(true), Some(12));
        v.observe(g, 12, false);
        assert_eq!(v.frontier(true), Some(9));
        v.retain(|id| id > 9);
        assert_eq!(v.frontier(true), None);
    }

    #[test]
    fn retention_uses_bottom_not_the_jump_button_threshold() {
        let mut v = HistoryVisibility::default();
        let g = v.generation();
        assert!(!v.preserve_window());
        assert!(v.report_at_bottom(g, false));
        assert!(v.preserve_window());
        assert!(!v.tail_gap());
        assert!(!v.report_at_bottom(g, false));
        assert!(v.report_at_bottom(g, true));
        assert!(!v.preserve_window());
        v.report_at_bottom(g, false);
        v.reset();
        assert!(!v.report_at_bottom(g, false));
        assert!(!v.preserve_window());
    }

    #[test]
    fn previous_page_callbacks_cannot_observe_a_new_scope() {
        let mut v = HistoryVisibility::default();
        let old = v.generation();
        v.observe(old, 42, true);
        assert!(v.report_tail_gap(old, true));
        v.reset();
        v.observe(old, 99, true);
        assert!(!v.report_tail_gap(old, true));
        assert_eq!(v.frontier(true), None);
        assert!(!v.tail_gap());
        let new = v.generation();
        v.observe(new, 43, true);
        v.observe(old, 43, false);
        assert_eq!(v.frontier(true), Some(43));
        assert!(v.report_tail_gap(new, true));
        assert!(!v.report_tail_gap(new, true));
        assert!(v.report_tail_gap(new, false));
    }
}
