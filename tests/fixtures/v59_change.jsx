state count = 0;
state threshold = 2;
state previous = 0;
state enabled = false;
state note = '';
state sorting = '';
state query = '';
state selected = '';
collection rows = {schema:{score:'number',label:'text'},capacity:3,rows:[{id:'a',values:{score:2,label:'Baseline'}},{id:'b',values:{score:5,label:'Candidate'}}]};
<Card title='Review controls'>
  <Slider bind={threshold} label='Threshold' min={0} max={10} step={1} onChange={(v,p)=>{setCount(count+1);setPrevious(p);update(rows,'a',{score:v});move(rows,'a');}}/>
  <Checkbox bind={enabled} label='Reject this change' onChange={v=>{setCount(count+100);update(rows,'b',{score:9});remove(rows,'missing');}}/>
  <Input bind={note} label='Note' onChange={v=>update(rows,'a',{label:v})}/>
  <Metrics items={[{label:'Accepted edits',value:count},{label:'Previous threshold',value:previous}]}/>
  <DataTable each={rows} query='query' sort='sorting' selection='selected' columns={[{field:'label',label:'Run'},{field:'score',label:concat('Score · ',threshold),unit:' pts'}]}/>
</Card>
