state runs=[record({name:'Baseline',score:12}),record({name:'Candidate',score:8}),record({name:'Optimized',score:5})];
state threshold=15;
derive visible=sort_by(filter(runs,r=>r.score<=threshold),r=>r.score);
<Card title="Reactive partitions">
  <Slider bind={threshold} label="Maximum score" min={0} max={15}/>
  <Row><Button onClick={()=>setThreshold(8)}>Filter to 8</Button><Button onClick={()=>setThreshold(0)}>Empty</Button><Button onClick={()=>setThreshold(15)}>Reset</Button></Row>
  <Graphics width={620} height={142} centered={true}>
    <SceneGroup each={visible} capacity={3} as="run" columns={3} cellSize={[188,112]} gap={10} translate={[18,14]}>
      <SceneBlock at={[0,0]} size={[188,112]} tone="neutral">{run.name}</SceneBlock>
      <SceneRect at={[12,82]} size={[run.score*12,12]} radius={6} tone="success"/>
      <SceneLabel at={[0,4]} size={[188,30]} color="muted">{concat(run.score,' ms')}</SceneLabel>
    </SceneGroup>
    <SceneLabel at={[10,50]} size={[600,42]} visible={length(visible)==0} color="muted">No matching partitions</SceneLabel>
  </Graphics>
  <Value label="Visible" value={length(visible)}/>
</Card>
