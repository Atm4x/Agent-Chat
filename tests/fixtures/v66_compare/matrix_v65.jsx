state bits = [1,0,1,1, 0,1,0,1, 1,1,0,0, 0,1,1,0];
<Card title="Boolean support matrix">
  <Graphics width={328} height={256} centered={true}>
    <SceneBlock repeat={16} at={[12+78*(shape_index%4),12+60*floor(shape_index/4)]} size={[70,52]} fill={at(bits,shape_index)==1 ? '#173a34' : '#20252d'} stroke={at(bits,shape_index)==1 ? '#58bf96' : '#475462'}>{at(bits,shape_index)}</SceneBlock>
    <SceneCircle repeat={16} center={[70+78*(shape_index%4),22+60*floor(shape_index/4)]} radius={3} fill={at(bits,shape_index)==1 ? '#58bf96' : '#586576'}/>
  </Graphics>
  <Metrics items={[{label:'Active entries',value:sum(bits)},{label:'Total entries',value:length(bits)}]}/>
</Card>
