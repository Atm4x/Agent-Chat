collection runs={schema:{score:'number',label:'text'},capacity:4,rows:[{id:'a',values:{score:1,label:'Alpha'}},{id:'b',values:{score:2,label:'Beta'}}]};
state other=0;
state threshold=0;
state selected='';
state query='';
state sort='';
state unit=' pts';
<Card title='Retained views'>
  <Box style={{direction:'row',wrap:true,gap:8}}>
    <Button onClick={()=>setOther(other+1)}>Unrelated</Button>
    <Button onClick={()=>setThreshold(2)}>Repeat filter</Button>
    <Button onClick={()=>update(runs,'a',{score:3})}>Update A</Button>
    <Button onClick={()=>setQuery('Alpha')}>Table filter</Button>
    <Button onClick={()=>setQuery('')}>All rows</Button>
    <Button onClick={()=>setUnit(' ticks')}>Change unit</Button>
    <Button onClick={()=>remove(runs,'b')}>Remove B</Button>
  </Box>
  <Value label='Unrelated count' value={other}/>
  <DataTable each={runs} columns={[{field:'label',label:'Run'},{field:'score',label:'Score',unit:unit}]} selection='selected' sort='sort' query='query'/>
  <For each={runs} as='run' filter={run.score>=threshold}>
    <Value label={run.label} value={run.score} unit=' pts'/>
  </For>
</Card>
