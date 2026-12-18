use std::collections::BTreeMap;

use rune::{El, col};
use rune_kit::Kit;

use crate::{
    CompiledPart, TextPreviewHost, code_stack, compile, dsl::{self,Node,Vars},
    environment::{Overlay,VarRead}, md, visual_core, visual_items::HoverSample,
};

/// Compiled by exactly the same JSX/JSON grammar and admission validator as
/// the desktop. This standalone host currently supports the report slice;
/// unsupported nodes return an explicit error, never a look-alike widget.
pub struct ReportPreview(Vec<CompiledPart<Node>>);

#[derive(Default)]
pub struct ReportPreviewHost {
    text: TextPreviewHost,
    hover: BTreeMap<String,HoverSample>,
    bound_report: Option<ReportPreview>,
}
impl ReportPreviewHost {
    pub fn new(report: ReportPreview) -> Self {
        Self { bound_report:Some(report), ..Self::default() }
    }

    pub fn render_bound(&self, message:i64, kit:&Kit)->Result<El,String> {
        self.bound_report.as_ref().ok_or("No standalone report loaded")?.render(message,self,kit)
    }
}
impl crate::Host for ReportPreviewHost {
    fn code_open(&self,key:crate::CodeKey)->bool {self.text.code_open(key)}
    fn toggle_code(&mut self,key:crate::CodeKey) {self.text.toggle_code(key);}
}

impl ReportPreview {
    pub fn compile(source:&str)->Self { Self(compile(source,dsl::parse)) }

    pub fn render(&self,message:i64,host:&ReportPreviewHost,kit:&Kit)->Result<El,String>{
        let mut elements=Vec::new();
        for (i,p) in self.0.iter().enumerate() {
            let item=match p {
                CompiledPart::Markdown(text)=>md::<ReportPreviewHost>(text,kit),
                CompiledPart::Code(files)=>code_stack(files,message,i,host,kit),
                CompiledPart::Visual{result,legacy_block,..}=>{
                    let root=result.as_ref().map_err(Clone::clone)?;
                    render_report(root,&Vars::new(),host,kit,&format!("v-{message}-{legacy_block}-root"))?
                }
            };
            elements.push(item);
        }
        Ok(col().w_full().gap(12.).children(elements))
    }
}

fn render_report(node:&Node,vars:&dyn VarRead,host:&ReportPreviewHost,kit:&Kit,key:&str)->Result<El,String>{
    let children=|nodes:&[Node],vars:&dyn VarRead|{
        nodes.iter().enumerate().map(|(i,node)|render_report(node,vars,host,kit,&format!("{key}-{i}"))).collect::<Result<Vec<_>,_>>()
    };
    Ok(match node {
        Node::Document{state,derived,datasets,children:nodes,..}=>{
            if !derived.is_empty() || !datasets.is_empty(){return Err("Standalone report preview does not support derived state or datasets yet".into());}
            let env=Overlay{parent:vars,local:state};
            visual_core::document(children(nodes,&env)?)
        }
        Node::Section{title,description,children:nodes}=>visual_core::section(title.resolve(vars)?,description.resolve(vars)?,children(nodes,vars)?),
        Node::Text{text,tone}=>visual_core::visual_text(dsl::interpolate(text,vars),tone.as_deref()),
        Node::ComputedText{value,tone}=>visual_core::visual_text(value.eval(vars)?.display(),tone.as_deref()),
        Node::Markdown{text}=>md::<ReportPreviewHost>(&dsl::interpolate(text,vars),kit),
        Node::Metrics{items}=>visual_core::metrics(items,vars)?,
        Node::Bars{title,items}=>{
            let event_key=key.to_owned();
            visual_core::bars(key.to_owned(),title.resolve(vars)?,items,vars,kit,
                |revision|host.hover.get(key).and_then(|sample|sample.index_for(Some(revision))),
                move|host:&mut ReportPreviewHost,index,revision|{
                    if let Some(index)=index {host.hover.insert(event_key.clone(),HoverSample{projection:Some(revision),index});}
                    else {host.hover.remove(&event_key);}
                })?
        }
        _=>return Err("Node needs the desktop rich presentation backend".into()),
    }.key(key))
}
