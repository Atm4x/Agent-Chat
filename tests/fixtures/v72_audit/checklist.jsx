state checks = [
  record({label:'Schema agreement',done:false}),
  record({label:'Recovery receipts',done:false}),
  record({label:'Persistent root consistency',done:false}),
  record({label:'Native inverse reference index',done:false}),
  record({label:'Replica admission budget',done:false}),
  record({label:'Allocator accounting',done:false}),
  record({label:'Snapshot isolation',done:false}),
  record({label:'History replay order',done:false}),
  record({label:'Exact bag multiplicity',done:false}),
  record({label:'Range boundary routing',done:false}),
  record({label:'Stable reference handles',done:false}),
  record({label:'Transaction atomicity',done:false}),
  record({label:'Finite ingress',done:false}),
  record({label:'Concurrent reader isolation',done:false}),
  record({label:'Serving index freshness',done:false}),
  record({label:'Arbitrary query rewrite',done:false}),
  record({label:'Durable restart verification',done:false}),
  record({label:'Final publication audit',done:false})
];
state pendingOnly=false;
derive visible=filter(checks,c=>!pendingOnly || !c.done);
<Card title="Release verification">
  <Progress label="Verified checks" value={sum(map(checks,c=>c.done ? 1 : 0))} max={length(checks)}/>
  <Checkbox bind={pendingOnly} label="Pending only"/>
  <Graphics>
    <SceneGroup each={visible} capacity={18} as="item" key={item.label}>
      <SceneBlock id="check" fontSize={15} fill={item.done ? '#173a34' : '#20252d'} onClick={()=>setChecks(map(checks,c=>record({label:c.label,done:c.label==item.label ? !c.done : c.done})))}>{item.label}</SceneBlock>
    </SceneGroup>
  </Graphics>
</Card>
