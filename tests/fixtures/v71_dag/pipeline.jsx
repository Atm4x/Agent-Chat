state expanded=true;
state picked='';
state clicks=0;
<Card title="Recovery verification">
  <Row>
    <Button onClick={()=>setExpanded(!expanded)}>{expanded ? 'Compact labels' : 'Detailed labels'}</Button>
    <Value label="Selected stage" value={picked=='' ? 'None' : picked}/>
    <Value label="Clicks" value={clicks}/>
  </Row>
  <Graphics layout="dag" centered={true}>
    <SceneBlock id="history" fontSize={15} tone="info">{expanded ? 'Replay the immutable transaction history and reconstruct the exact state at the recovery frontier before publishing a new version.' : 'Replay history'}</SceneBlock>
    <SceneBlock id="checks" fontSize={15} tone="warning">{expanded ? 'Check all persistent invariants' : 'Check invariants'}</SceneBlock>
    <SceneBlock id="merge" fontSize={15} tone="info" fill={picked=='Validate' ? '#173a34' : '#162a3d'} onClick={()=>{setPicked('Validate');setClicks(clicks+1);}}>Validate recovered state</SceneBlock>
    <SceneBlock id="publish" fontSize={15} tone="success" onClick={()=>{setPicked('Publish');setClicks(clicks+1);}}>Publish verified version</SceneBlock>
    <SceneConnect from="history" to="merge" tone="info"/>
    <SceneConnect from="checks" to="merge" tone="warning"/>
    <SceneConnect from="merge" to="publish"/>
  </Graphics>
</Card>
