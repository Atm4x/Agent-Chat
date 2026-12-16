state chosen='';
state clicks=0;
<Card title='Release evidence'>
  <Metrics items={[{label:'Selected',value:chosen=='' ? 'None' : chosen},{label:'Actions',value:clicks}]}/>
  <Graphics layout='dag'>
    <SceneBlock id='a' fontSize={15} fill='#18344c' onClick={()=>{setChosen('A');setClicks(clicks+1);}}>Source A</SceneBlock>
    <SceneBlock id='b' fontSize={15} onClick={()=>{setChosen('B');setClicks(clicks+1);}}>Source B</SceneBlock>
    <SceneBlock id='c' fontSize={15} onClick={()=>{setChosen('C');setClicks(clicks+1);}}>Source C</SceneBlock>
    <SceneBlock id='d' fontSize={15} onClick={()=>{setChosen('D');setClicks(clicks+1);}}>Source D</SceneBlock>
    <SceneBlock id='e' fontSize={15} onClick={()=>{setChosen('E');setClicks(clicks+1);}}>Source E</SceneBlock>
    <SceneBlock id='merge' tone='info'>Merge evidence</SceneBlock>
    <SceneBlock id='compile'>Compile report</SceneBlock>
    <SceneBlock id='validate'>Validate invariants</SceneBlock>
    <SceneBlock id='review'>Review results</SceneBlock>
    <SceneBlock id='publish' tone='success' fontSize={15} onClick={()=>{setChosen('Publish');setClicks(clicks+1);}}>Publish verified report</SceneBlock>
    <SceneConnect from='a' to='merge'/><SceneConnect from='b' to='merge'/><SceneConnect from='c' to='merge'/><SceneConnect from='d' to='merge'/><SceneConnect from='e' to='merge'/>
    <SceneConnect from='merge' to='compile'/><SceneConnect from='compile' to='validate'/><SceneConnect from='validate' to='review'/><SceneConnect from='review' to='publish'/>
  </Graphics>
</Card>
