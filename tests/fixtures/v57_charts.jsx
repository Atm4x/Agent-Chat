state threshold=16;
state mode='Latency';
state runs=[record({name:'Baseline',ms:14,ref:15}),record({name:'Candidate',ms:8,ref:12}),record({name:'Control',ms:11,ref:13})];
derive visible=sort_by(filter(runs,r=>r.ms<=threshold),r=>r.ms);
<Column>
  <Section title='Measured latency' description='Illustrative comparison · lower is better'>
    <Metrics items={[{label:'Included runs',value:length(visible)},{label:'Threshold',value:threshold,unit:' ms'}]}/>
    <LineChart title='Comparison (ms)' labels={map(visible,r=>r.name)} series={[{name:mode,values:map(visible,r=>r.ms)},{name:'Reference measurement',values:map(visible,r=>r.ref)}]} height={165}/>
    <Row>
      <Button onClick={()=>setThreshold(10)}>Filter ≤10</Button>
      <Button onClick={()=>setThreshold(0)}>Empty</Button>
      <Button tone='primary' onClick={()=>setThreshold(16)}>Reset</Button>
    </Row>
    <Input bind={mode} label='Series label'/>
  </Section>
</Column>
