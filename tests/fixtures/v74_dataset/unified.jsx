state chosen='';
state clicks=0;
collection audit={schema:{label:'text',value:'number',reviewed:'boolean'},capacity:4,rows:[{id:'a',values:{label:'Schema',value:12,reviewed:false}},{id:'b',values:{label:'Recovery',value:8,reviewed:false}},{id:'c',values:{label:'Serving',value:5,reviewed:false}}]};
derive ordered=sort_by(audit,r=>r.value);
derive pending=filter(ordered,r=>!r.reviewed);
derive total=reduce(audit,0,(acc,r)=>acc+r.value);
<Card title="Review pipeline">
  <Metrics items={[{label:'Total score',value:total},{label:'Pending',value:length(pending)},{label:'Actions',value:clicks}]}/>
  <Graphics>
    <SceneGroup each={ordered} capacity={4} as="n" key={n.id}>
      <SceneBlock id="target" fill={n.reviewed ? '#173a34' : '#20252d'} onClick={()=>{setChosen(n.id);setClicks(clicks+1);update(audit,n.id,{reviewed:!n.reviewed,value:n.value+1});}}>{n.label}: {n.value}</SceneBlock>
    </SceneGroup>
  </Graphics>
  <Bars title="Score by stage" items={ordered}/>
  <DataTable each={ordered} capacity={4} selection="chosen" columns={[{field:'label',label:'Stage'},{field:'value',label:'Score'},{field:'reviewed',label:'Reviewed'}]}/>
  <Row>
    <Button onClick={()=>insert(audit,'d',{label:'Replication',value:3,reviewed:false})}>Add stage</Button>
    <Button disabled={chosen==''} onClick={()=>{remove(audit,chosen);setChosen('');}}>Remove selected</Button>
  </Row>
</Card>
