state runs=[record({id:'a',name:'Baseline',ms:12}),record({id:'b',name:'Candidate',ms:8}),record({id:'c',name:'Control',ms:18})];
state threshold=15;
state selected='';
state total=0;
derive visible=sort_by(filter(runs, row => row.ms <= threshold), row => row.ms);
component Run() {
  state count=0;
  <Row>
    <Text>{run.name}</Text>
    <Value label='ms' value={run.ms}/>
    <Value label='Count' value={count}/>
    <Button onClick={()=>{setCount(count+1);setTotal(total+run.ms);}}>Accumulate</Button>
  </Row>
}
<Card title='Expression rows'>
  <>
    <Value label='Total' value={total}/>
    <Value label='Selection' value={selected}/>
  </>
  <DataTable each={visible} capacity={3} columns={[{field:'name',label:'Name'},{field:'ms',label:'Latency',unit:' ms'}]} selection='selected'/>
  <For each={visible} capacity={3} as='run'>
    <Run key='run'/>
  </For>
  <Row>
    <Button onClick={()=>setThreshold(10)}>Narrow</Button>
    <Button onClick={()=>setThreshold(20)}>Widen</Button>
    <Button onClick={()=>setRuns(replace_at(runs,0,with_field(runs[0],'ms',5)))}>Improve</Button>
  </Row>
</Card>
