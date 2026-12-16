state show_a=true;
collection runs={schema:{label:'text',score:'number'},capacity:2,rows:[{id:'a',values:{label:'Formation',score:4}},{id:'b',values:{label:'Serving',score:7}}]};
component Review(){
  state picked='';
  state sorting='';
  state query='';
  state note='review';
  <Form title={concat('Review ',run.label)} submitLabel='Submit review' fields={[{var:'item_run_id'},{var:bind('picked'),required:true},{var:bind('note')}]}>
    <Input bind={query} label='Filter'/>
    <DataTable each={runs} query={bind('query')} sort={bind('sorting')} selection={bind('picked')} columns={[{field:'id',label:'ID'},{field:'label',label:'Run'},{field:'score',label:'Score'}]}/>
    <Input bind={note} label='Note'/>
  </Form>
}
<Card title='Scoped reviews'>
  <Checkbox bind={show_a} label='Show Formation'/>
  <For each={runs} as='run' filter={show_a || run.id!='a'}>
    <Review key='review'/>
  </For>
</Card>
