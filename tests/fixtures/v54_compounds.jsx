state runs = [record({name:'Baseline',ms:12,ok:true}),record({name:'Candidate',ms:8,ok:true}),record({name:'Control',ms:8,ok:false})];
state threshold = 10;
state saved = typed_array('text', []);
derive selected = filter(runs, row => row.ok && row.ms <= threshold);
derive ordered = sort_by(selected, row => row.ms);
derive times = map(runs, row => row.ms);
derive names = map(ordered, row => row.name);
derive total = reduce(selected, 0, (acc,row) => acc + row.ms);
derive emptyNames = map(filter(runs, row => row.ms < 0), row => row.name);
<Card title='Benchmark query'>
  <Value label='Qualified runs' value={length(selected)}/>
  <Value label='Total ms' value={total}/>
  <Value label='Ordered names' value={names}/>
  <LineChart title='Measured latency' labels={['Baseline','Candidate','Control']} series={[{name:'ms',values:times}]} height={160}/>
  <Value label='Saved names' value={saved}/>
  <Row>
    <Button onClick={() => setRuns(replace_at(runs,0,with_field(runs[0],'ms',8)))}>Improve baseline</Button>
    <Button onClick={() => setSaved(names)}>Save result</Button>
    <Button onClick={() => setSaved(emptyNames)}>Clear saved</Button>
  </Row>
</Card>
