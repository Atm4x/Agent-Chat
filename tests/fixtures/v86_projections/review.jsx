state runs=[record({id:'a',name:'Formation',ms:12}),record({id:'b',name:'Serving',ms:8}),record({id:'c',name:'Recovery',ms:18})];
state threshold=15;
state selected='';
state total=0;
state other=0;
state reverse=false;
state picked='';
component Run(){
  state count=0;
  <Row>
    <Text>{run.name}</Text>
    <Value label='Latency' value={run.ms} unit=' ms'/>
    <Value label='Count' value={count}/>
    <Button label={concat('Use ',run.id)} onClick={()=>{setCount(count+1);setTotal(total+run.ms);}}/>
  </Row>
}
<Card title='Reactive R&D projections'>
  <Metrics items={[{label:'Total',value:total},{label:'Unrelated',value:other},{label:'Table selection',value:selected},{label:'Graphic selection',value:picked}]}/>
  <Box style={{direction:'row',wrap:true,gap:8}}>
    <Button onClick={()=>setOther(other+1)}>Unrelated</Button>
    <Button onClick={()=>setReverse(!reverse)}>Reverse</Button>
    <Button onClick={()=>setThreshold(10)}>Narrow</Button>
    <Button onClick={()=>setThreshold(20)}>Widen</Button>
    <Button onClick={()=>setRuns(replace_at(runs,0,with_field(runs[0],'ms',5)))}>Improve A</Button>
  </Box>
  <DataTable each={sort_by(filter(runs,r=>r.ms<=threshold),r=>reverse ? 0-r.ms : r.ms)} capacity={3} columns={[{field:'name',label:'Run'},{field:'ms',label:'Latency',unit:' ms'}]} selection='selected'/>
  <For each={sort_by(filter(runs,r=>r.ms<=threshold),r=>reverse ? 0-r.ms : r.ms)} capacity={3} as='run'>
    <Run key='run'/>
  </For>
  <Graphics>
    <SceneGroup each={sort_by(filter(runs,r=>r.ms<=threshold),r=>reverse ? 0-r.ms : r.ms)} capacity={3} as='item' key={item.id} columns={3} cellSize={[120,56]}>
      <SceneBlock id='run' fill={picked==item.id ? '#173a34' : '#20252d'} onClick={()=>{setPicked(item.id);setTotal(total+item.ms);}}>{concat(item.name,' · ',item.ms,' ms')}</SceneBlock>
    </SceneGroup>
  </Graphics>
</Card>
