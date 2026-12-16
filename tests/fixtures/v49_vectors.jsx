state samples = [2, 4, 6];
state index = 1;
derive average = mean(samples);
derive weighted = dot(samples, [1, 2, 3]);
<Card title='Reactive samples'>
  <Value label='Mean' value={average}/>
  <LineChart title='Samples' labels={['A','B','C']} series={[{name:'Measured',values:samples}]} height={160}/>
  <Value label='Weighted sum' value={weighted}/>
  <Row>
    <Button onClick={() => setSamples(replace_at(samples, index, samples[index] + 2))}>Increase B</Button>
    <Button onClick={() => setSamples([2,4,6])}>Reset</Button>
  </Row>
</Card>
