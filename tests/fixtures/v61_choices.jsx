state selected = 'a';
state threshold = 20;
state reverse = false;
state count = 0;
state previous = '';
state runs = [
  record({value:'a',label:'Baseline',description:'Original implementation · 12 ms',ms:12}),
  record({value:'b',label:'Candidate',description:'Reduced allocation · 8 ms',ms:8}),
  record({value:'c',label:'Optimized',description:'Fast path · 5 ms',ms:5})
];
derive visible = sort_by(filter(runs, r => r.ms <= threshold), r => reverse ? 0-r.ms : r.ms);
<Card title='Choose an implementation'>
  <Row>
    <Button onClick={()=>setThreshold(8)}>Filter</Button>
    <Button onClick={()=>setReverse(!reverse)}>Reverse</Button>
    <Button onClick={()=>setThreshold(0)}>Empty</Button>
    <Button tone='primary' onClick={()=>setThreshold(20)}>Reset</Button>
  </Row>
  <Radio bind={selected} label='Available implementations' options={visible} onChange={(v,p)=>{setCount(count+1);setPrevious(p);}}/>
  <Select bind={selected} label='Quick selection' options={visible} onChange={(v,p)=>{setCount(count+1);setPrevious(p);}}/>
  <Metrics items={[{label:'Selected ID',value:selected},{label:'Previous ID',value:previous},{label:'Changes',value:count}]}/>
</Card>
