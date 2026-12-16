state changes=0;
state show_a=true;
collection runs={schema:{label:'text',score:'number'},capacity:2,rows:[{id:'a',values:{label:'Formation',score:4}},{id:'b',values:{label:'Serving',score:7}}]};
component Detail(){
  state taps=0;
  <Box background='panel' padding={10} gap={6}>
    <Text tone='heading'>{run.label}</Text>
    <Value label='Local clicks' value={taps}/>
    <Graphics width={200} height={72}>
      <SceneBlock id='adjust' at={[8,8]} size={[184,56]} tone='info' onClick={()=>{setTaps(taps+1);setChanges(changes+1);update(runs,run.id,{score:run.score+1});}}>Score: {run.score}</SceneBlock>
    </Graphics>
  </Box>
}
<Card title='Review modules'>
  <Metrics items={[{label:'Total score',value:reduce(runs,0,(acc,r)=>acc+r.score)},{label:'Actions',value:changes}]}/>
  <Checkbox bind={show_a} label='Show Formation'/>
  <Button onClick={()=>move(runs,'a')}>Move Formation to end</Button>
  <For each={runs} as='run' filter={show_a || run.id!='a'} style={{direction:'grid',columns:2,gap:10}}>
    <Detail key='detail'/>
  </For>
</Card>
