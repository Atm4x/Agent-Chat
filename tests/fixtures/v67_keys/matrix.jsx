state bits=[1,0,1,1,0,1,0,0,1];
<Card title="Editable binary matrix">
  <Value label="Hamming weight" value={sum(bits)}/>
  <Graphics centered={true} flow={false}>
    <SceneGroup each={bits} capacity={9} as="bit" indexAs="i" key={i} columns={3} cellSize={[56,44]} gap={6}>
      <SceneBlock id="bit" fill={bit==1 ? '#173a34' : '#20252d'} onClick={()=>setBits(replace_at(bits,i,1-bit))}>{bit}</SceneBlock>
    </SceneGroup>
  </Graphics>
  <Button onClick={()=>setBits([1,0,1,1,0,1,0,0,1])}>Reset</Button>
</Card>
