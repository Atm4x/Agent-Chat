from pathlib import Path
import difflib,hashlib,json,sys
root=Path(sys.argv[1]); r=root/'vendor-rune/rune/src'; changes={}
def edit(p, fn):
    p=root/p
    old,new=changes.get(p,(p.read_text(),p.read_text()))
    changes[p]=(old,fn(new))
def rep(s,a,b):
    assert s.count(a)==1,(a[:120],s.count(a));return s.replace(a,b,1)
def stage(p,name,a,b):
    def f(s):
        s=rep(s,a,f'        let mut rnd_{name.lower()} = crate::frame::stage::StageGuard::enter(crate::frame::stage::FrameStage::{name});\n'+a)
        return rep(s,b,f'        rnd_{name.lower()}.end();\n'+b)
    edit(p,f)
base='vendor-rune/rune/src/runtime/'
names=['FlattenWalk','FlattenFinish','FinalizeRetire','FinalizeMemo','FinalizePrune','FinalizeFlags','FinalizeModal','FinalizeLists','FinalizeLive','FinalizeFocus','FinalizeLoops']
edit('vendor-rune/rune/src/frame/stage.rs',lambda s:rep(s,'    ApplyFinalize,\n','    ApplyFinalize,\n'+''.join('    /// Experimental commit attribution.\n    '+n+',\n' for n in names)))
edit('src/frame_profile.rs',lambda s:rep(rep(rep(s,'ApplyPrepare, ApplyDiff, ApplyFinalize,\n}','ApplyPrepare, ApplyDiff, ApplyFinalize,\n    '+', '.join(names)+',\n}'),'const STAGES: [Stage; 29]','const STAGES: [Stage; 40]'),'Stage::ApplyPrepare, Stage::ApplyDiff, Stage::ApplyFinalize,\n];','Stage::ApplyPrepare, Stage::ApplyDiff, Stage::ApplyFinalize,\n    '+', '.join('Stage::'+n for n in names)+',\n];').replace('            FrameStage::ApplyFinalize => Stage::ApplyFinalize,\n','            FrameStage::ApplyFinalize => Stage::ApplyFinalize,\n'+''.join(f'            FrameStage::{n} => Stage::{n},\n' for n in names)))
edit('src/frame_profile.rs', lambda s: rep(s, 'samples: Default::default(),', 'samples: [Sample::default(); STAGES.len()],'))
# Coarse probes around whole regions, not each retained memo node.
p=base+'commit/measure.rs'
edit(p,lambda s:rep(rep(s,'                let (root_id, _) = flatten::flatten_with_buf(','                let mut walk = crate::frame::stage::StageGuard::enter(crate::frame::stage::FrameStage::FlattenWalk);\n                let (root_id, _) = flatten::flatten_with_buf('),'                let (pending, reused, taken_paths, missed) =','                walk.end();\n                let (pending, reused, taken_paths, missed) ='))
edit(p,lambda s:rep(rep(s,'            if self.committing { release_kept_layouts','            let mut finish = crate::frame::stage::StageGuard::enter(crate::frame::stage::FrameStage::FlattenFinish);\n            if self.committing { release_kept_layouts'),'            flatten_stage.end();','            finish.end();\n            flatten_stage.end();'))
p=base+'commit/apply.rs'
stage(p,'FinalizeRetire','        let present_len = nodes.len();','        self.tree.spare_nodes = old_nodes;')
stage(p,'FinalizeMemo','        self.commit.memo.commit_flattened(','        skip_spans.clear();')
stage(p,'FinalizePrune','        let any_loop = self.prune_detached_tables(true);','        if self.tree.nodes.len() > present_len')
stage(p,'FinalizeLive','        self.subscribe_live();','        if let Some(path) = rebound_press')
stage(p,'FinalizeFocus','        let modal_cb = self.sync_modals(app);','        self.motion.sync_loops(')
stage(p,'FinalizeLoops','        self.motion.sync_loops(','        taffy.compact_if_sparse(')
p=base+'node_lists.rs'
def lists(s):
    s=rep(s,'    pub(in crate::runtime) live: Vec<usize>,\n','    pub(in crate::runtime) live: Vec<usize>,\n    pub(in crate::runtime) modals: Vec<usize>,\n')
    s=s.replace('[&Vec<usize>; 9]','[&Vec<usize>; 10]').replace('[&mut Vec<usize>; 9]','[&mut Vec<usize>; 10]').replace('at_bottom, live }','at_bottom, live, modals }').replace('at_bottom, live]','at_bottom, live, modals]').replace('[0usize; 9]','[0usize; 10]')
    a=s.index('    fn sort(nodes:');b=s.index('    /// Whether these are the lists',a)
    old=s[a:b]; start=old.index('            if n.scroll');end=old.index('\n        }\n    }',start)
    inner=old[start:end];inner='\n'.join(line[4:] for line in inner.splitlines())
    inner=rep(inner,'            if h.on_layout.is_some() { put(1, i); }','            if h.on_layout.is_some() { put(1, i); }\n            if h.modal.is_some() { put(9, i); }')
    s=s[:a]+'''    #[inline(always)]
    fn sort_node(i: usize, n: &Node, mut put: impl FnMut(usize, usize)) {
'''+inner+'''
    }

    #[cfg(test)]
    fn sort(nodes: &[Node], mut put: impl FnMut(usize, usize)) {
        for (i, n) in nodes.iter().enumerate() {
            Self::sort_node(i, n, &mut put);
        }
    }

    fn fill(&mut self, nodes: &[Node]) {
        self.fill_with(nodes, |_, _| {});
    }

    fn fill_with(&mut self, nodes: &[Node], mut visit: impl FnMut(usize, &Node)) {
        let mut lists = self.lists_mut();
        for list in &mut lists { list.clear(); }
        for (i, n) in nodes.iter().enumerate() {
            visit(i, n);
            Self::sort_node(i, n, |k, i| lists[k].push(i));
        }
    }

'''+s[b:]
    s=rep(s,'impl types::TreeState {\n','''// Experimental selection is fixed for the process; both arms use identical probes.
pub(in crate::runtime) fn projection_candidate() -> bool {
    static CANDIDATE: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *CANDIDATE.get_or_init(|| std::env::var_os("AC96_PROJECTION").is_some_and(|v| v == "1"))
}

impl types::TreeState {
    pub(in crate::runtime) fn rebuild_node_lists(&mut self, commit: u64, visit: impl FnMut(usize, &Node)) {
        let made = MadeFrom { commit, nodes_gen: self.nodes_gen(), len: self.nodes.len(), at: self.nodes.as_ptr() };
        let kept = &mut self.lists;
        kept.made = None;
        let lists = kept.lists.get_or_insert_with(Rc::default);
        match Rc::get_mut(lists) {
            Some(lists) => lists.fill_with(&self.nodes, visit),
            None => {
                let mut next = NodeLists::default();
                next.fill_with(&self.nodes, visit);
                *lists = Rc::new(next);
            }
        }
        kept.made = Some(made);
    }

''')
    s=rep(s,'        if !fresh {\n','        if !fresh {\n            let _stage = crate::frame::stage::StageGuard::enter(crate::frame::stage::FrameStage::FinalizeLists);\n')
    return s
edit(p,lists)
p=base+'commit/prune.rs'
def prune(s):
    s=rep(s,'        for n in &self.tree.nodes {\n','        let mut visit = |_: usize, n: &Node| {\n')
    s=rep(s,'        }\n        self.tree.has_dissolve = dissolve;','''        };
        if crate::runtime::node_lists::projection_candidate() {
            self.tree.rebuild_node_lists(self.commit.commit_gen(), visit);
        } else {
            for (i, n) in self.tree.nodes.iter().enumerate() { visit(i, n); }
        }
        self.tree.has_dissolve = dissolve;''')
    s=rep(s,'        let any_loop = self.refresh_node_flags();','        let any_loop = {\n            let _stage = crate::frame::stage::StageGuard::enter(crate::frame::stage::FrameStage::FinalizeFlags);\n            self.refresh_node_flags()\n        };')
    return s
edit(p,prune)
p=base+'input/focus/mod.rs'
def modal(s):
    s=rep(s,'fn build(nodes: &[Node], is_exiting:','fn build(nodes: &[Node], modal_indices: Option<&[usize]>, is_exiting:')
    s=rep(s,'''        for (i, n) in nodes.iter().enumerate() {
            if is_exiting(i) || is_unmounted(i) { continue; }
            let Some(m) = n.handlers.get().and_then(|h| h.modal.as_ref()) else { continue };
            let host = m.scope.as_deref().and_then(|k| resolve_modal_host(nodes, i, k, &is_exiting, &is_unmounted));
            all.push((i, host));
        }
''','''        let mut visit = |i: usize, n: &Node| {
            if is_exiting(i) || is_unmounted(i) { return; }
            let Some(m) = n.handlers.get().and_then(|h| h.modal.as_ref()) else { return };
            let host = m.scope.as_deref().and_then(|k| resolve_modal_host(nodes, i, k, &is_exiting, &is_unmounted));
            all.push((i, host));
        };
        if let Some(indices) = modal_indices {
            for &i in indices { visit(i, &nodes[i]); }
        } else {
            for (i, n) in nodes.iter().enumerate() { visit(i, n); }
        }
''')
    return s
edit(p,modal)
p=base+'input/focus/sync.rs'
edit(p,lambda s:rep(s,'        let scope = ModalScope::build(&self.tree.nodes, |i| self.subtree_exiting(i), |i| self.subtree_unmounted(i));','''        let _stage = crate::frame::stage::StageGuard::enter(crate::frame::stage::FrameStage::FinalizeModal);
        let lists = crate::runtime::node_lists::projection_candidate().then(|| self.tree.node_lists(self.commit.commit_gen()));
        let scope = ModalScope::build(&self.tree.nodes, lists.as_ref().map(|l| l.modals.as_slice()), |i| self.subtree_exiting(i), |i| self.subtree_unmounted(i));
        #[cfg(test)]
        if lists.is_some() {
            let reference = ModalScope::build(&self.tree.nodes, None, |i| self.subtree_exiting(i), |i| self.subtree_unmounted(i));
            assert_eq!(scope.is_some(), reference.is_some());
            if let (Some(a), Some(b)) = (&scope, &reference) {
                assert_eq!(a.members, b.members);
                assert_eq!(a.has_window_modal, b.has_window_modal);
                assert_eq!(a.layers.len(), b.layers.len());
                for (a, b) in a.layers.iter().zip(&b.layers) {
                    assert_eq!((a.index, a.host, &a.own, &a.host_nodes), (b.index, b.host, &b.own, &b.host_nodes));
                }
            }
        }'''))
# Candidate patch generation only. No mutation of the running baseline build.
out=Path(sys.argv[2]);out.mkdir(parents=True,exist_ok=True)
manifest={};parts=[]
for p,(a,b) in changes.items():
    rel=p.relative_to(root).as_posix();assert a!=b
    # Preserve the exact bytes; sources in this vendor use LF.
    assert p.read_bytes()==a.encode(),rel
    manifest[rel]={'before':hashlib.sha256(a.encode()).hexdigest(),'after':hashlib.sha256(b.encode()).hexdigest()}
    parts.extend(difflib.unified_diff(a.splitlines(True),b.splitlines(True),'a/'+rel,'b/'+rel))
(out/'commit-projection-rnd.patch').write_text(''.join(parts));(out/'commit-projection-rnd.json').write_text(json.dumps(manifest,indent=2)+'\n')
print('Generated',len(manifest),'files')
