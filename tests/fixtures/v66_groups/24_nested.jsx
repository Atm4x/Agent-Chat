state blocks=[record({name:'L',bits:[1,0,1]}),record({name:'R',bits:[0,1,1]})];
<Card title="Nested decomposition">
  <Graphics width={620} height={162} centered={true}>
    <SceneGroup each={blocks} capacity={2} as="block" indexAs="part" columns={2} cellSize={[280,130]} gap={14} translate={[23,16]}>
      <SceneRect at={[0,0]} size={[280,130]} radius={12} fill="#20262d" stroke="#475462"/>
      <SceneLabel at={[12,6]} size={[256,32]}>{concat('Block ',block.name)}</SceneLabel>
      <SceneGroup each={block.bits} capacity={3} as="bit" indexAs="cell" columns={3} cellSize={[76,64]} gap={8} translate={[18,48]}>
        <SceneBlock at={[0,0]} size={[76,64]} fill={bit==1 ? '#173a34' : '#23272f'} stroke={bit==1 ? '#58bf96' : '#526071'}>{bit}</SceneBlock>
        <SceneLabel at={[0,0]} size={[76,18]} fontSize={10} color="muted">{concat(block.name,cell)}</SceneLabel>
      </SceneGroup>
    </SceneGroup>
  </Graphics>
</Card>
