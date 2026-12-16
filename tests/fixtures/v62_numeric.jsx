state sample = 8;
state limit = 10;
state count = 0;
state previous = 0;
derive step = limit > 5 ? 1 : 0.5;
derive domain = [0-limit,limit];
derive height = limit > 5 ? 245 : 150;
<Card title='Reactive sampling range'>
  <Text tone='muted'>Adjust the sampling range without changing the saved sample.</Text>
  <Row>
    <Button onClick={()=>setLimit(4)}>Narrow</Button>
    <Button onClick={()=>setLimit(0)}>Invalid range</Button>
    <Button tone='primary' onClick={()=>setLimit(10)}>Reset range</Button>
  </Row>
  <Metrics items={[{label:'Saved sample',value:sample},{label:'Upper bound',value:limit},{label:'Changes',value:count}]}/>
  <Slider bind={sample} label='Sample position' min={0} max={limit} step={step} onChange={(v,p)=>{setCount(count+1);setPrevious(p);}}/>
  <Progress label='Range utilization' value={sample} max={limit}/>
  <Plot title='Sine wave' xLabel='x' yLabel='sin(x)' domain={domain} height={height} series={[{name:'sin(x)',value:sin(x)}]}/>
</Card>
