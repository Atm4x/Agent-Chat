state show_a=true;
state extra='not submitted';
collection runs={schema:{label:'text',score:'number'},capacity:2,rows:[{id:'a',values:{label:'Formation',score:4}},{id:'b',values:{label:'Serving',score:7}}]};
component ReviewFrame(title){
  <Card title={title}>
    <Slot name='summary'/>
    <Slot/>
  </Card>
}
component Review(){
  state note='review';
  state confirmed=false;
  state picked='';
  state page='review';
  <ReviewFrame key='frame' title={run.label}>
    <Fill name='summary'><Value label='Score' value={run.score}/></Fill>
    <Tabs bind={page}>
      <Tab label='Review' value='review'>
        <Form title={concat('Review ',run.label)} submitLabel='Submit review' fields={[
          {name:'run_id',value:run.id,label:'Run ID'},
          {name:'selected_id',value:picked,label:'Comparison run',required:true},
          {name:'note',value:note,label:'Review note',required:true},
          {name:'confirmed',value:confirmed,label:'Confirmation',required:true},
          {name:'score',value:run.score/3,label:'Normalized score',min:0,max:10}
        ]}>
          <DataTable each={runs} selection={bind('picked')} columns={[{field:'label',label:'Comparison run'}]}/>
          <Input bind={note} label='Review note'/>
          <Checkbox bind={confirmed} label='Confirm review'/>
        </Form>
      </Tab>
      <Tab label='Details' value='details'><Value label='Current score' value={run.score}/></Tab>
    </Tabs>
  </ReviewFrame>
}
<Column>
  <Checkbox bind={show_a} label='Show Formation'/>
  <For each={runs} as='run' filter={show_a || run.id!='a'}><Review key='review'/></For>
</Column>
