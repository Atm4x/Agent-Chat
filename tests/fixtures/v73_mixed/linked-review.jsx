state chosen='';
state clicks=0;
state nodes=[record({id:'Schema',label:'Schema'}),record({id:'Recovery',label:'Recovery'}),record({id:'Serving',label:'Serving'})];
collection audit={schema:{status:'text',revision:'number'},capacity:3,rows:[{id:'Schema',values:{status:'Pending',revision:0}},{id:'Recovery',values:{status:'Pending',revision:0}},{id:'Serving',values:{status:'Pending',revision:0}}]};
<Card title="Review pipeline">
  <Metrics items={[{label:'Selected stage',value:chosen=='' ? 'None' : chosen},{label:'Actions',value:clicks}]}/>
  <Graphics>
    <SceneGroup each={nodes} capacity={3} as="n" key={n.id}>
      <SceneBlock id="target" fill={chosen==n.id ? '#173a34' : '#20252d'} onClick={()=>{setChosen(n.id);setClicks(clicks+1);update(audit,n.id,{status:'Reviewed',revision:clicks+1});}}>{n.label}</SceneBlock>
    </SceneGroup>
  </Graphics>
  <DataTable each={audit} selection="chosen" columns={[{field:'id',label:'Stage'},{field:'status',label:'Status'},{field:'revision',label:'Revision'}]}/>
  <Button onClick={()=>{setChosen('');setClicks(0);update(audit,'Schema',{status:'Pending',revision:0});update(audit,'Recovery',{status:'Pending',revision:0});update(audit,'Serving',{status:'Pending',revision:0});}}>Reset review</Button>
</Card>
