collection runs={schema:{label:'text'},capacity:2,rows:[{id:'a',values:{label:'Formation'}},{id:'b',values:{label:'Serving'}}]};
component Frame(){<Column><Slot/></Column>}
component Review(){
  state note='';
  state active=true;
  <Form title={run.label} submitLabel='Submit review' fields={[
    {name:'run',value:run.id},
    {name:'note',value:note,when:active,checks:[{valid:note!='',message:concat(run.label,' needs a note')}]}
  ]}>
    <Checkbox bind={active} label={concat('Include ',run.label)}/>
    <Button label={concat('Fill ',run.label)} onClick={()=>setNote('reviewed')}/>
    <Frame key='frame'><FieldFeedback field='note'><Input bind={note} label={concat(run.label,' note')}/></FieldFeedback></Frame>
  </Form>
}
<For each={runs} as='run'><Review key='review'/></For>
