state show_all=true;
collection runs={schema:{label:'text',note:'text',active:'boolean'},capacity:3,rows:[{id:'a',values:{label:'Formation',note:'',active:true}},{id:'b',values:{label:'Serving',note:'',active:true}},{id:'c',values:{label:'Recovery',note:'',active:false}}]};
derive active=filter(runs,r=>r.active);
derive visible=show_all?runs:active;
component Editor(){
  state note='';
  <Column>
    <FieldFeedback field='reviews' rowId={run.id}><Input bind={note} label={concat(run.label,' note')} onChange={v=>update(runs,run.id,{note:v})}/></FieldFeedback>
    <Row>
      <Button label={concat('Fill ',run.label)} onClick={()=>{setNote('reviewed');update(runs,run.id,{note:'reviewed'});}}/>
      <Button label={concat('Toggle ',run.label)} onClick={()=>update(runs,run.id,{active:!run.active})}/>
      <Button label={concat('Move ',run.label)} onClick={()=>move(runs,run.id)}/>
      <Button label={concat('Remove ',run.label)} onClick={()=>remove(runs,run.id)}/>
    </Row>
  </Column>
}
<Form title='Review batch' submitLabel='Submit batch' fields={[
  {name:'reviews',value:active,required:true,row_checks:[{valid:form_row.note!='',message:concat(form_row.label,' needs a note')}]}
]}>
  <Checkbox bind={show_all} label='Show inactive'/>
  <For each={visible} capacity={3} keyField='id' as='run'><Editor key='editor'/></For>
</Form>
