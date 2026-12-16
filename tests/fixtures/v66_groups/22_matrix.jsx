state bits = [1,0,1,1, 0,1,0,1, 1,1,0,0, 0,1,1,0];
<Card title="Boolean support matrix">
  <Graphics centered={true}>
    <SceneGroup each={bits} capacity={16} as="bit" columns={4} cellSize={[70,52]} gap={8}>
      <SceneBlock fill={bit==1 ? '#173a34' : '#20252d'} stroke={bit==1 ? '#58bf96' : '#475462'}>{bit}</SceneBlock>
      <SceneCircle center={[58,10]} radius={3} fill={bit==1 ? '#58bf96' : '#586576'}/>
    </SceneGroup>
  </Graphics>
  <Metrics items={[{label:'Active entries',value:sum(bits)},{label:'Total entries',value:length(bits)}]}/>
</Card>
