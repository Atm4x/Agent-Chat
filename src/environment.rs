//! Read-only lexical environments. Mutable/persisted values remain ordinary Vars.
use crate::runtime_value::{RuntimeValue, Vars};
use std::sync::Arc;

pub(crate) trait VarRead {
    fn get(&self, name: &str) -> Option<&RuntimeValue>;
    /// Visits outer bindings first. Inner bindings may shadow an outer name.
    fn visit(&self, f: &mut dyn FnMut(&str, &RuntimeValue));
    #[cfg(test)]
    fn materialize(&self) -> Vars {
        let mut result = Vars::new();
        self.visit(&mut |name, value| { result.insert(name.to_owned(), value.clone()); });
        result
    }
}
impl VarRead for Vars {
    fn get(&self, name: &str) -> Option<&RuntimeValue> { Vars::get(self, name) }
    fn visit(&self, f: &mut dyn FnMut(&str, &RuntimeValue)) {
        for (name, value) in self { f(name, value); }
    }
    #[cfg(test)]
    fn materialize(&self) -> Vars { self.clone() }
}
impl<T: VarRead + ?Sized> VarRead for Arc<T> {
    fn get(&self, name: &str) -> Option<&RuntimeValue> { self.as_ref().get(name) }
    fn visit(&self, f: &mut dyn FnMut(&str, &RuntimeValue)) { self.as_ref().visit(f); }
}

/// Small bounded bindings, normally on the stack. Names are borrowed from the
/// compiled expression or static vocabulary, not copied per occurrence.
pub(crate) struct InlineBindings<'a, const N: usize>(pub(crate) [(&'a str, RuntimeValue); N]);
impl<const N: usize> VarRead for InlineBindings<'_, N> {
    fn get(&self, name: &str) -> Option<&RuntimeValue> {
        self.0.iter().rev().find(|(key, _)| *key == name).map(|(_, value)| value)
    }
    fn visit(&self, f: &mut dyn FnMut(&str, &RuntimeValue)) {
        for (name, value) in &self.0 { f(name, value); }
    }
}

pub(crate) struct Overlay<'a> {
    pub(crate) parent: &'a dyn VarRead,
    pub(crate) local: &'a dyn VarRead,
}
impl VarRead for Overlay<'_> {
    fn get(&self, name: &str) -> Option<&RuntimeValue> {
        self.local.get(name).or_else(|| self.parent.get(name))
    }
    fn visit(&self, f: &mut dyn FnMut(&str, &RuntimeValue)) {
        self.parent.visit(f);
        self.local.visit(f);
    }
}

/// A shared scene group owns only its local bindings. The root is borrowed
/// for the duration of a projection, and parent groups are shared by children.
pub(crate) struct SceneFrame<'a> {
    pub(crate) root: &'a dyn VarRead,
    pub(crate) parent: Option<Arc<SceneFrame<'a>>>,
    pub(crate) item: InlineBindings<'a, 2>,
    pub(crate) cell: Option<InlineBindings<'static, 2>>,
}
impl SceneFrame<'_> {
    fn outer(&self) -> &dyn VarRead { self.parent.as_deref().map(|p| p as &dyn VarRead).unwrap_or(self.root) }
}
impl VarRead for SceneFrame<'_> {
    fn get(&self, name: &str) -> Option<&RuntimeValue> {
        self.cell.as_ref().and_then(|b| b.get(name)).or_else(|| self.item.get(name)).or_else(|| self.outer().get(name))
    }
    fn visit(&self, f: &mut dyn FnMut(&str, &RuntimeValue)) {
        self.outer().visit(f);
        self.item.visit(f);
        if let Some(cell) = &self.cell { cell.visit(f); }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn overlay_reads_shadowed_names_and_materializes_exactly() {
        let root = Vars::from([("outer".into(), RuntimeValue::Num(7.)), ("x".into(), RuntimeValue::Num(0.))]);
        let local = InlineBindings([("x", RuntimeValue::Num(-0.)), ("other", RuntimeValue::Bool(true))]);
        let env = Overlay { parent: &root, local: &local };
        assert_eq!(env.get("outer").unwrap().num(), Some(7.));
        assert!(env.get("x").unwrap().same_bits(&RuntimeValue::Num(-0.)));
        assert!(env.get("missing").is_none());
        let flat = env.materialize();
        assert_eq!(flat.len(), 3);
        assert!(flat["x"].same_bits(&RuntimeValue::Num(-0.)));
        assert!(root["x"].same_bits(&RuntimeValue::Num(0.)));
    }
    #[test]
    fn nested_scene_frames_share_parent_and_preserve_local_precedence(){
        let root=Vars::from([("outer".into(),RuntimeValue::Text("root".into())),("index".into(),RuntimeValue::Num(99.))]);
        let parent=Arc::new(SceneFrame{root:&root,parent:None,item:InlineBindings([("item",RuntimeValue::Text("parent".into())),("index",RuntimeValue::Num(1.))]),cell:Some(InlineBindings([("width",RuntimeValue::Num(30.)),("height",RuntimeValue::Num(20.))]))});
        let child=SceneFrame{root:&root,parent:Some(parent.clone()),item:InlineBindings([("child",RuntimeValue::Num(3.)),("index",RuntimeValue::Num(2.))]),cell:None};
        let leaf=InlineBindings([("shape_index",RuntimeValue::Num(4.))]);let env=Overlay{parent:&child,local:&leaf};
        assert!(Arc::ptr_eq(child.parent.as_ref().unwrap(),&parent));assert!(std::ptr::eq(env.get("outer").unwrap(),&root["outer"]));assert_eq!(env.get("item"),Some(&RuntimeValue::Text("parent".into())));assert_eq!(env.get("index").unwrap().num(),Some(2.));assert_eq!(env.get("width").unwrap().num(),Some(30.));assert_eq!(env.get("shape_index").unwrap().num(),Some(4.));assert_eq!(parent.get("index").unwrap().num(),Some(1.));
        let flat=env.materialize();assert_eq!(flat.len(),7);assert!(flat.iter().all(|(k,v)|v.same_bits(env.get(k).unwrap())));
    }

}
