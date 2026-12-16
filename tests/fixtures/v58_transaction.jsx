state total = 0;
state selected = '';
state show = true;
collection runs = {schema:{score:'number'},capacity:3,rows:[{id:'a',values:{score:2}},{id:'b',values:{score:5}}]};

<Card title='Review queue'>
  <Metrics items={[{label:'Processed score',value:total},{label:'Last selected',value:selected}]}/>
  <For each={runs} as='run'>
    <Box style={{background:'panel',padding:12,radius:12,gap:8}}>
      <Text>{run.id}: {run.score}</Text>
      {show && <Button label={concat('Advance ',run.id)} onClick={()=>{setTotal(total+run.score);setSelected(run.id);update(runs,run.id,{score:run.score+total+1});move(runs,run.id);}}/>}
    </Box>
  </For>
  <Row>
    <Button onClick={()=>{setTotal(total+100);remove(runs,'a');remove(runs,'missing');}}>Invalid transaction</Button>
    <Button onClick={()=>{setTotal(total+10);remove(runs,'a');}}>Remove A</Button>
    <Button onClick={()=>setShow(!show)}>Toggle actions</Button>
  </Row>
</Card>
