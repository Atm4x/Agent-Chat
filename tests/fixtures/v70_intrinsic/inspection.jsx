state expanded=true;
state picked='';
state clicks=0;
state items=[record({id:'a',label:'Formation basis',detail:'Formation basis: inspect the incremental invariants after every transition, including recovery and replay of the saved graph. Review the reconstructed state before accepting the change.'}),record({id:'b',label:'Delta',detail:'Delta index: inspect IncrementalInverseReferenceIndexEntryWithStableHandle and replay.'}),record({id:'c',label:'Recovery',detail:'Recovery'}),record({id:'d',label:'Serving',detail:'Serving'})];
<Card title="Native kernel inspection">
  <Row>
    <Button onClick={()=>setExpanded(!expanded)}>{expanded ? 'Compact labels' : 'Detailed labels'}</Button>
    <Value label="Selection" value={picked=='' ? 'None' : picked}/>
    <Value label="Clicks" value={clicks}/>
  </Row>
  <Graphics>
    <SceneGroup each={items} capacity={4} as="item" key={item.id}>
      <SceneBlock id="cell" fontSize={15} fill={picked==item.id ? '#173a34' : '#20252d'} onClick={()=>{setPicked(item.id);setClicks(clicks+1);}}>{expanded ? item.detail : item.label}</SceneBlock>
    </SceneGroup>
  </Graphics>
</Card>
