state count = 2;
state total = 0;
state show = true;
derive squared = count * count;

<Card title='Reactive experiment'>
  <Text tone='heading'>Count: {count} · squared: {squared}</Text>
  <Slider bind={count} min={0} max={10} step={1} label='Count'
          onChange={(next, previous) => setTotal(total + next - previous)}/>
  <Value label='Accumulated delta' value={total}/>
  <Row>
    <Button onClick={() => setCount(count + 1)} disabled={count >= 10}>Increment</Button>
    <Button onClick={() => {setCount(2); setTotal(0);}}>Reset values</Button>
  </Row>
  <Checkbox bind={show} label='Show details'/>
  {show ? <Text>Details: {count + total}</Text> : <Text tone='muted'>Details hidden</Text>}
  {count >= 5 && <Text tone='success'>Threshold reached</Text>}
</Card>
