state items = [record({id:'a',label:'Alpha',score:4}),record({id:'b',label:'Beta',score:8}),record({id:'c',label:'Gamma',score:12})];
state limit = 20;
state reverse = false;
state picked = '';
state selected = '';
state total = 0;
state clicks = 0;
derive visible = sort_by(filter(items,r=>r.score<=limit),r=>reverse ? 0-r.score : r.score);
<Card title="Interactive benchmark cells">
  <Metrics items={[{label:'Last selection',value:picked},{label:'Total score',value:total},{label:'Clicks',value:clicks}]}/>
  <Row>
    <Button onClick={()=>setReverse(!reverse)}>Reverse order</Button>
    <Button onClick={()=>setLimit(6)}>Filter</Button>
    <Button onClick={()=>setLimit(20)}>Show all</Button>
  </Row>
  <Graphics selection="selected" centered={true}>
    <SceneGroup each={visible} capacity={3} as="item" key={item.id} columns={3} cellSize={[120,76]} gap={12}>
      <SceneBlock id="cell" selectable={true} fill={picked==item.id ? '#173a34' : '#20252d'} onClick={()=>{setPicked(item.id);setTotal(total+item.score);setClicks(clicks+1);}}>{concat(item.label,concat(': ',item.score))}</SceneBlock>
    </SceneGroup>
  </Graphics>
  <Text>Selected: {picked}</Text>
</Card>
