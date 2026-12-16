state scale = 2;
state updates = 0;
derive factor = scale + 1;
collection groups = {schema:{weight:'number'},capacity:2,rows:[{id:'A',values:{weight:2}},{id:'B',values:{weight:5}}]};
collection runs = {schema:{cost:'number'},capacity:2,rows:[{id:'X',values:{cost:3}},{id:'Y',values:{cost:4}}]};

component Run() {
  state enabled = false;
  state count = 0;
  derive cost = group.weight * run.cost * factor;
  derive score = cost + count;
  <Box style={{background:'panel',padding:10,radius:8,gap:5}}>
    <Text tone='heading'>{{item_group_id}} / {{item_run_id}}</Text>
    <Value label='Score' value={score}/>
    <Checkbox bind={enabled} label='Accumulate' onChange={() => {setCount(score); setUpdates(updates + 1);}}/>
    <Button onClick={() => setCount(score)}>Add score</Button>
  </Box>
}

<Document>
  <Slider bind={scale} label='Scale' min={1} max={4} step={1}/>
  <Value label='Changes' value={updates}/>
  <For each={groups} as='group' style={{direction:'grid',columns:2,gap:10}}>
    <Card title='Group {{item_group_id}}'>
      <For each={runs} as='run'>
        <Run key='cell'/>
      </For>
      <Row>
        <Button onClick={() => move(groups, group.id)}>Move group</Button>
        <Button onClick={() => remove(groups, group.id)}>Remove group</Button>
      </Row>
    </Card>
  </For>
  <Button onClick={() => insert(groups, 'A', {weight:2})}>Restore A</Button>
</Document>
