state threshold = 20;
state reverse = false;
state runs = [
  record({id:'baseline',label:'Baseline',value:12,unit:'ms',tone:'neutral',name:'Baseline',values:[12,11,12]}),
  record({id:'candidate',label:'Candidate',value:8,unit:'ms',tone:'success',name:'Candidate',values:[9,8,7]}),
  record({id:'optimized',label:'Optimized',value:5,unit:'ms',tone:'success',name:'Optimized',values:[6,5,4]})
];
derive visible = sort_by(filter(runs, r => r.value <= threshold), r => reverse ? 0-r.value : r.value);
<Card title='Stable chart identity'>
  <Slider bind={threshold} label='Maximum latency (ms)' min={0} max={20} step={1}/>
  <Row>
    <Button onClick={()=>setThreshold(6)}>Filter</Button>
    <Button onClick={()=>setReverse(!reverse)}>Reverse</Button>
    <Button tone='primary' onClick={()=>setThreshold(20)}>Reset</Button>
  </Row>
  <Bars title='Latency by implementation' items={visible}/>
  <Donut title='Relative latency' items={visible}/>
  <LineChart title='Trial history' labels={['Run 1','Run 2','Run 3']} series={visible} height={120}/>
</Card>
