state chosen='';
state clicks=0;
state nodes=[record({id:'a',label:'Schema'}),record({id:'b',label:'Recovery'}),record({id:'c',label:'Serving'})];
collection audit={schema:{status:'text',revision:'number'},capacity:3,rows:[{id:'a',values:{status:'Pending',revision:0}},{id:'b',values:{status:'Pending',revision:0}},{id:'c',values:{status:'Pending',revision:0}}]};
<Card title="Review pipeline">
  <Metrics items={[{label:'Reviewed target',value:chosen},{label:'Actions',value:clicks}]}/>
  <Graphics>
    <SceneGroup each={nodes} capacity={3} as="n" key={n.id}>
      <SceneBlock id="target" fill={chosen==n.id ? '#173a34' : '#20252d'} onClick={()=>{setChosen(n.id);setClicks(clicks+1);update(audit,n.id,{status:'Reviewed',revision:clicks+1});}}>{n.label}</SceneBlock>
    </SceneGroup>
  </Graphics>
  <DataTable each={audit} columns={[{field:'status',label:'Status'},{field:'revision',label:'Revision'}]}/>
  <Button onClick={()=>{setChosen('');setClicks(0);update(audit,'a',{status:'Pending',revision:0});update(audit,'b',{status:'Pending',revision:0});update(audit,'c',{status:'Pending',revision:0});}}>Reset review</Button>
</Card>
